//! Port of `src/core/FruityVocoder.{h,cpp}`: FL Studio's Fruity Vocoder.
//!
//! The left input is the modulator and the right input the carrier (swapped by the "swap"
//! option). The modulator goes through an analysis bank of 4…128 band-passes (1…3 identical
//! biquads in cascade), each followed by an envelope follower; the carrier goes through a
//! synthesis bank built from the same band edges (shifted by Formant, mirrored by Invert); the
//! output is the sum of the filtered carrier bands times their envelopes, plus the modulator and
//! carrier levels of the MIX section. It is mono: the same signal leaves on both sides.
//!
//! The plug-in's operation order and roundings are reproduced: no fused multiply-adds. The
//! biquads run in double with float buffers between the cascaded stages and flush their state
//! below 2^-24; the follower and the product sums run in the x87's extended precision in the
//! original. Stable Rust has no 80-bit float, so those stages use `f64` (the same approximation
//! `lynx-dsp` documents for the x87 precision control). `DelphiMath` is reused from `lynx-fx`
//! (`delphi_math`), and the flush-to-zero scope from `lynx-dsp` (`denormals`).

use lynx_dsp::denormals::ScopedFlushDenormals;
use lynx_fx::delphi_math as dmath;

pub const MAX_BANDS: usize = 128;
pub const MAX_ORDER: usize = 3;
pub const CONTROLS: usize = 12;
pub const BLOCK_FRAMES: usize = 512;

const MINIMUM: [i32; CONTROLS] = [0, 0, 0, 0, -1200, 5, 10, 10, 0, 0, 0, 0];
const MAXIMUM: [i32; CONTROLS] = [65536, 65536, 128, 1, 1200, 200, 1000, 1000, 1, 160, 160, 160];
// The plugin keeps whatever raw value a saved state or ProcessParam gives it (no clamp to the
// knob ranges above). These wider bounds only keep the arithmetic finite and defined.
const GUARD_MIN: [i32; CONTROLS] =
    [0, 0, 0, i32::MIN, -120000, 1, 1, 1, i32::MIN, -1280, -1280, -1280];
const GUARD_MAX: [i32; CONTROLS] =
    [262144, 262144, 512, i32::MAX, 120000, 2000, 1000000, 1000000, i32::MAX, 1280, 1280, 1280];

const INV128: f32 = 0.0078125;
const SILENT_BITS: u32 = 0x33800000; // 2^-24 as float bits
const STATE_FLOOR: f64 = 5.9604644775390625e-08; // 2^-24

fn ln2_per_1200() -> f64 {
    dmath::ln(2.0) / 1200.0
}
fn half_ln2() -> f64 {
    dmath::ln(2.0) / 2.0
}

/// FL's raw parameter values
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    FreqMin = 0,
    FreqMax = 1,
    FreqScale = 2,
    Invert = 3,
    Formant = 4,
    Bandwidth = 5,
    Attack = 6,
    Release = 7,
    Hold = 8,
    ModLevel = 9,
    CarLevel = 10,
    WetLevel = 11,
}

/// FL's saved state.
#[derive(Clone, Debug, PartialEq)]
pub struct State {
    pub bands: i32,
    pub order: i32,
    pub listen: i32,
    pub swap: bool,
    pub levels: [f32; MAX_BANDS],
    pub c: [i32; CONTROLS],
}

impl Default for State {
    fn default() -> Self {
        Self {
            bands: 16,
            order: 2,
            listen: 2,
            swap: false,
            levels: [1.0; MAX_BANDS],
            c: [0, 65536, 64, 0, 0, 50, 20, 100, 0, 0, 0, 128],
        }
    }
}

pub fn control_min(c: i32) -> i32 {
    if (0..CONTROLS as i32).contains(&c) {
        MINIMUM[c as usize]
    } else {
        0
    }
}

pub fn control_max(c: i32) -> i32 {
    if (0..CONTROLS as i32).contains(&c) {
        MAXIMUM[c as usize]
    } else {
        0
    }
}

pub fn control_default(c: i32) -> i32 {
    if (0..CONTROLS as i32).contains(&c) {
        State::default().c[c as usize]
    } else {
        0
    }
}

/// The raw control a 0…1 knob stands for.
pub fn raw_from_knob(knob: f32, c: i32, saved_raw: i32) -> i32 {
    let lo = control_min(c);
    let hi = control_max(c);
    let raw = lo + (knob.clamp(0.0, 1.0) * (hi - lo) as f32).round() as i32;
    if raw == saved_raw.clamp(lo, hi) {
        saved_raw
    } else {
        raw
    }
}

pub fn valid_bands(n: i32) -> bool {
    matches!(n, 4 | 8 | 16 | 32 | 64 | 128)
}

fn read_i32(d: &[u8], o: usize) -> i32 {
    i32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]])
}

fn put32(d: &mut Vec<u8>, v: i32) {
    d.extend_from_slice(&v.to_le_bytes());
}

pub fn parse(d: &[u8]) -> Option<State> {
    if d.len() < 17 || read_i32(d, 0) < 2 {
        return None;
    }
    let mut s = State::default();
    s.bands = read_i32(d, 4);
    if !valid_bands(s.bands) || d.len() < 17 + 4 * s.bands as usize + 4 * CONTROLS {
        return None;
    }
    s.order = read_i32(d, 8).clamp(1, MAX_ORDER as i32);
    s.listen = read_i32(d, 12).clamp(0, 2);
    s.swap = d[16] != 0;
    for k in 0..s.bands as usize {
        s.levels[k] = f32::from_le_bytes([d[17 + 4 * k], d[18 + 4 * k], d[19 + 4 * k], d[20 + 4 * k]]);
        if !s.levels[k].is_finite() {
            s.levels[k] = 1.0;
        }
    }
    for c in 0..CONTROLS {
        s.c[c] = read_i32(d, 17 + 4 * s.bands as usize + 4 * c);
    }
    Some(s)
}

pub fn serialise(s: &State) -> Vec<u8> {
    let mut d = Vec::new();
    put32(&mut d, 2);
    put32(&mut d, s.bands);
    put32(&mut d, s.order);
    put32(&mut d, s.listen);
    d.push(if s.swap { 1 } else { 0 });
    for k in 0..s.bands as usize {
        d.extend_from_slice(&s.levels[k].to_le_bytes());
    }
    for c in 0..CONTROLS {
        put32(&mut d, s.c[c]);
    }
    d
}

// FL's band edge (Hz) → cents (0 = C at 16.35 Hz) and back
fn cents_of(hz: f32) -> f32 {
    (dmath::ln((hz / 440.0f32) as f64) / ln2_per_1200() + 5700.0) as f32
}

fn hz_of(cents: f32) -> f32 {
    (dmath::exp((cents - 5700.0) as f64 * ln2_per_1200()) * 440.0) as f32
}

/// Frequency (Hz) of FreqMin / FreqMax for a raw control value.
pub fn edge_hz(raw: i32) -> f32 {
    let t = raw as f64 * (1.0 / 65536.0);
    let e = dmath::exp(t * dmath::ln(101.0));
    ((e - 1.0) as f32 as f64 * 159.9 + 10.0) as f32
}

/// Level of the MIX section for a raw 0…160 value.
pub fn mix_level(raw: i32) -> f32 {
    let x = raw as f32 * INV128;
    if x == 1.0 {
        return 1.0;
    }
    let ln11f = dmath::ln(11.0) as f32;
    ((dmath::exp((x * ln11f) as f64) - 1.0) * 0.1f32 as f64) as f32
}

/// analysis band `band`'s centre (Hz)
pub fn band_hz(s: &State, band: i32) -> f32 {
    let mut lo = edge_hz(s.c[0]);
    let hi = edge_hz(s.c[1]);
    if lo > hi {
        lo = hi - 1.0;
    }
    let sv = s.c[2] as f32 / 128.0;
    let scale = ((dmath::exp(sv as f64 * dmath::ln(10000.0)) - 1.0) as f32 as f64)
        .round_ties_even() as i64 as f32
        + 1.0;
    let ln_scale = dmath::ln((scale + 1.0f32) as f64);
    let edge = |i: i32| {
        let t = (i as f64 / s.bands.max(1) as f64) as f32;
        let u = (dmath::exp(t as f64 * ln_scale) - 1.0) as f32 / scale;
        cents_of(lo + u * (hi - lo))
    };
    hz_of((edge(band) + edge(band + 1)) * 0.5)
}

#[derive(Clone, Copy, Default)]
struct Biquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
}

#[derive(Clone, Copy)]
struct Band {
    hz: f32,
    octaves: f32,
    k: Biquad,
    z: [[f64; 4]; MAX_ORDER],
    env: f32,
    gain: f32,
    silent: bool,
    active: bool,
}

impl Default for Band {
    fn default() -> Self {
        Self {
            hz: 0.0,
            octaves: 0.0,
            k: Biquad::default(),
            z: [[0.0; 4]; MAX_ORDER],
            env: 0.0,
            gain: 0.0,
            silent: false,
            active: false,
        }
    }
}

fn filter_band(b: &mut Band, order: i32, input: &[f32], out: &mut [f32], n: usize) {
    let k = b.k;
    let mut tmp = [0.0f32; BLOCK_FRAMES];
    for s in 0..order as usize {
        if s > 0 {
            tmp[..n].copy_from_slice(&out[..n]);
        }
        let z = &mut b.z[s];
        let (mut x1, mut x2, mut y1, mut y2) = (z[0], z[1], z[2], z[3]);
        for i in 0..n {
            let x = if s == 0 { input[i] } else { tmp[i] } as f64;
            let y = x * k.b0 + (((x1 * k.b1 - y2 * k.a2) + x2 * k.b2) - y1 * k.a1);
            out[i] = y as f32;
            x2 = x1;
            x1 = x;
            y2 = y1;
            y1 = y;
        }
        *z = [x1, x2, y1, y2];
        for v in z.iter_mut() {
            if v.abs() < STATE_FLOOR {
                *v = 0.0;
            }
        }
    }
}

/// FL's own I/O: stereo in place, L = modulator and R = carrier (or swapped), mono result on
/// both sides.
pub struct Engine {
    st: State,
    rate: i32,
    rad_per_hz: f64,
    f_min: f32,
    f_max: f32,
    scale: f32,
    top: f32,
    bw_per_cent: f32,
    band_gain: f32,
    g_mod: f32,
    g_car: f32,
    g_wet: f32,
    coef: [f32; 2],
    analysis: [Band; MAX_BANDS],
    synthesis: [Band; MAX_BANDS],
    work: [f32; BLOCK_FRAMES + 1],
    car_work: [f32; BLOCK_FRAMES + 1],
    acc: [f32; BLOCK_FRAMES + 1],
    mod_buf: [f32; BLOCK_FRAMES],
    car_buf: [f32; BLOCK_FRAMES],
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

impl Engine {
    pub fn new() -> Self {
        Self {
            st: State::default(),
            rate: 44100,
            rad_per_hz: 0.0,
            f_min: 10.0,
            f_max: 16000.0,
            scale: 100.0,
            top: 20000.0,
            bw_per_cent: 0.0,
            band_gain: 30.0,
            g_mod: 0.0,
            g_car: 0.0,
            g_wet: 1.0,
            coef: [0.0; 2],
            analysis: std::array::from_fn(|_| Band::default()),
            synthesis: std::array::from_fn(|_| Band::default()),
            work: [0.0; BLOCK_FRAMES + 1],
            car_work: [0.0; BLOCK_FRAMES + 1],
            acc: [0.0; BLOCK_FRAMES + 1],
            mod_buf: [0.0; BLOCK_FRAMES],
            car_buf: [0.0; BLOCK_FRAMES],
        }
    }

    pub fn prepare(&mut self, sample_rate: f64) {
        self.rate = (sample_rate.round() as i32).max(1);
        self.rad_per_hz = 2.0 * std::f64::consts::PI / self.rate as f64;
        self.configure();
    }

    pub fn reset(&mut self) {
        for bank in [&mut self.analysis, &mut self.synthesis] {
            for b in bank.iter_mut() {
                for z in &mut b.z {
                    z.fill(0.0);
                }
                b.env = 0.0;
            }
        }
    }

    pub fn set_state(&mut self, s: &State) {
        let clear = s.bands != self.st.bands || s.order != self.st.order;
        self.st = s.clone();
        self.st.bands = if valid_bands(s.bands) { s.bands } else { 16 };
        self.st.order = s.order.clamp(1, MAX_ORDER as i32);
        self.st.listen = s.listen.clamp(0, 2);
        for c in 0..CONTROLS {
            self.st.c[c] = s.c[c].clamp(GUARD_MIN[c], GUARD_MAX[c]);
        }
        if clear {
            self.reset();
        }
        self.configure();
    }

    pub fn state(&self) -> &State {
        &self.st
    }

    /// analysis band k's envelope over the bank's common gain (1 = 0 dB)
    pub fn band_meter(&self, k: i32) -> f32 {
        if k >= 0 && k < self.st.bands && self.band_gain > 0.0 {
            self.analysis[k as usize].env / self.band_gain
        } else {
            0.0
        }
    }

    fn configure(&mut self) {
        if self.st.listen == 0 {
            self.g_mod = 1.0;
            self.g_car = 0.0;
            self.g_wet = 0.0;
        } else if self.st.listen == 1 {
            self.g_mod = 0.0;
            self.g_car = 1.0;
            self.g_wet = 0.0;
        } else {
            self.g_mod = mix_level(self.st.c[9]);
            self.g_car = mix_level(self.st.c[10]);
            self.g_wet = mix_level(self.st.c[11]);
        }
        self.f_min = edge_hz(self.st.c[0]);
        self.f_max = edge_hz(self.st.c[1]);
        if self.f_min > self.f_max {
            self.f_min = self.f_max - 1.0;
        }
        let bw = self.st.c[5] as f32;
        self.band_gain = (self.g_wet * 1500.0) / bw;
        self.bw_per_cent = (bw * self.st.order as f32) / 120000.0;
        let sv = self.st.c[2] as f32 * INV128;
        let e = dmath::exp(sv as f64 * dmath::ln(10000.0));
        self.scale = ((e - 1.0) as f32 as f64).round_ties_even() as i64 as f32 + 1.0;
        self.top = (self.rate as f64 * 20000.0 / 44100.0) as f32;
        let (n, scale, f_min, f_max, top) = (self.st.bands, self.scale, self.f_min, self.f_max, self.top);
        let shift = self.st.c[4] as f32;
        let mirrored = self.st.c[3] > 0;
        let bw_per_cent = self.bw_per_cent;
        let band_gain = self.band_gain;
        let levels = self.st.levels;
        let rad = self.rad_per_hz;
        build_bank(
            &mut self.synthesis, &mut self.analysis, true, n, scale, f_min, f_max, top, shift,
            mirrored, bw_per_cent, band_gain, &levels, rad,
        );
        build_bank(
            &mut self.analysis, &mut self.synthesis, false, n, scale, f_min, f_max, top, shift,
            mirrored, bw_per_cent, band_gain, &levels, rad,
        );
        let ms_scale = self.rate as f64 * 0.001;
        let ln001 = dmath::ln(0.01) as f32;
        for i in 0..2 {
            self.coef[i] =
                dmath::exp((ln001 / (self.st.c[6 + i] as f32 * ms_scale as f32)) as f64) as f32;
        }
    }

    /// mono modulator and carrier in, mono out; any n
    pub fn process(&mut self, modulator: &[f32], carrier: &[f32], out: &mut [f32], n: usize) {
        let _ftz = ScopedFlushDenormals::new();
        let mut done = 0;
        while done < n {
            let len = BLOCK_FRAMES.min(n - done);
            self.block(&modulator[done..], &carrier[done..], &mut out[done..], len);
            done += len;
        }
    }

    /// FL's own I/O: stereo in place, L = modulator and R = carrier (or swapped)
    pub fn process_stereo(&mut self, left: &mut [f32], right: &mut [f32], n: usize) {
        let _ftz = ScopedFlushDenormals::new();
        let mut done = 0;
        while done < n {
            let len = BLOCK_FRAMES.min(n - done);
            self.mod_buf[..len].copy_from_slice(&left[done..done + len]);
            self.car_buf[..len].copy_from_slice(&right[done..done + len]);
            if self.st.swap {
                let (m, c) = (self.car_buf, self.mod_buf);
                self.block(&m[..len], &c[..len], &mut left[done..], len);
            } else {
                let (m, c) = (self.mod_buf, self.car_buf);
                self.block(&m[..len], &c[..len], &mut left[done..], len);
            }
            right[done..done + len].copy_from_slice(&left[done..done + len]);
            done += len;
        }
    }

    fn block(&mut self, modulator: &[f32], carrier: &[f32], out: &mut [f32], n: usize) {
        for v in self.acc[..n].iter_mut() {
            *v = 0.0;
        }
        let holding = self.st.c[8] != 0;
        let att = self.coef[0] as f64;
        let rel = self.coef[1] as f64;
        for k in 0..self.st.bands as usize {
            let a = &mut self.analysis[k];
            if a.silent && !(a.gain > 0.0) {
                continue;
            }
            if !holding {
                filter_band(a, self.st.order, modulator, &mut self.work, n);
                self.work[n] = 0.0;
                let g = a.gain as f64;
                let mut env = a.env as f64;
                let mut count = n as i32;
                for i in 0..n {
                    let x = (self.work[i].abs() as f64) * g;
                    env = (env - x) * (if x > env { att } else { rel }) + x;
                    self.work[i] = env as f32;
                    let lo = self.work[i].to_bits();
                    let hi = self.work[i + 1].to_bits();
                    if hi == 0 && lo < SILENT_BITS {
                        self.work[i] = 0.0;
                        self.work[i + 1] = 0.0;
                        env = 0.0;
                        count -= 1;
                    }
                }
                a.env = env as f32;
                a.silent = count == 0;
                if !a.silent {
                    let s = &mut self.synthesis[k];
                    filter_band(s, self.st.order, carrier, &mut self.car_work, n);
                    for i in 0..n {
                        self.acc[i] = (self.car_work[i] as f64 * self.work[i] as f64
                            + self.acc[i] as f64) as f32;
                    }
                }
            } else if !a.silent {
                let s = &mut self.synthesis[k];
                filter_band(s, self.st.order, carrier, &mut self.car_work, n);
                let e = a.env;
                for i in 0..n {
                    self.acc[i] = self.car_work[i] * e + self.acc[i];
                }
            }
        }
        for i in 0..n {
            self.acc[i] = modulator[i] * self.g_mod + self.acc[i];
        }
        for i in 0..n {
            self.acc[i] = carrier[i] * self.g_car + self.acc[i];
        }
        out[..n].copy_from_slice(&self.acc[..n]);
    }
}

#[allow(clippy::too_many_arguments)]
fn build_bank(
    bank: &mut [Band; MAX_BANDS],
    other: &mut [Band; MAX_BANDS],
    synth: bool,
    n: i32,
    scale: f32,
    f_min: f32,
    f_max: f32,
    top: f32,
    shift: f32,
    mirrored: bool,
    bw_per_cent: f32,
    band_gain: f32,
    levels: &[f32; MAX_BANDS],
    rad_per_hz: f64,
) {
    let ln_scale = dmath::ln((scale + 1.0f32) as f64);
    let mut prev = 0.0f32;
    for i in 0..=n {
        let t = (i as f64 / n as f64) as f32;
        let u = (dmath::exp(t as f64 * ln_scale) - 1.0) as f32 / scale;
        let mut edge = cents_of(f_min + u * (f_max - f_min));
        let mut index = i - 1;
        if synth {
            edge += shift;
            if mirrored {
                index = n - index - 1;
            }
        }
        if i > 0 {
            let b = &mut bank[index as usize];
            b.hz = hz_of((prev + edge) * 0.5);
            b.active = b.hz >= 10.0 && top > b.hz;
            if !synth && !other[index as usize].active {
                b.active = false;
            }
            if !b.active {
                b.silent = true;
                b.gain = 0.0;
                b.env = 0.0;
                for z in &mut b.z {
                    z.fill(0.0);
                }
                for z in &mut other[index as usize].z {
                    z.fill(0.0);
                }
            } else {
                b.octaves = bw_per_cent * (edge - prev);
                design(b, rad_per_hz);
                b.gain = (if synth { 1.0 } else { levels[index as usize] }) * band_gain;
            }
        }
        prev = edge;
    }
}

fn design(b: &mut Band, rad_per_hz: f64) {
    let w = b.hz as f64 * rad_per_hz;
    let (s, c) = dmath::sin_cos(w);
    let alpha = s * dmath::sinh(half_ln2() * b.octaves as f64 * w / s);
    let d = 1.0 / (alpha + 1.0);
    b.k.a1 = d * c * -2.0;
    b.k.a2 = d * (1.0 - alpha);
    b.k.b0 = d * alpha;
    b.k.b1 = 0.0;
    b.k.b2 = d * -alpha;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_round_trips() {
        let mut s = State::default();
        s.bands = 32;
        s.order = 3;
        s.listen = 1;
        s.swap = true;
        s.levels[3] = 0.25;
        s.c[0] = 1234;
        let d = serialise(&s);
        let back = parse(&d).unwrap();
        assert_eq!(back, s);
    }

    #[test]
    fn parse_rejects_bad_data() {
        assert!(parse(&[]).is_none());
        assert!(parse(&[12, 0, 0, 0, 16, 0, 0, 0, 2, 0, 0, 0, 2, 0, 0, 0, 0]).is_none()); // 16 not a band count? it is valid but truncated
        let mut d = serialise(&State::default());
        d[4] = 5; // invalid band count
        assert!(parse(&d).is_none());
    }

    #[test]
    fn edges_and_levels_are_sane() {
        assert!((edge_hz(0) - 10.0).abs() < 1e-4);
        assert!(edge_hz(65536) > 1000.0);
        assert_eq!(mix_level(128), 1.0);
        assert!((mix_level(0)).abs() < 1e-6);
    }

    #[test]
    fn processes_and_is_deterministic() {
        let n = 4096;
        let modulator: Vec<f32> = (0..n).map(|i| 0.5 * (i as f32 * 0.03).sin()).collect();
        let carrier: Vec<f32> = (0..n).map(|i| 0.5 * (i as f32 * 0.11).sin()).collect();
        let mut e = Engine::new();
        e.prepare(48000.0);
        e.set_state(&State::default());
        let mut a = vec![0.0f32; n];
        e.process(&modulator, &carrier, &mut a, n);
        let mut e2 = Engine::new();
        e2.prepare(48000.0);
        e2.set_state(&State::default());
        let mut b = vec![0.0f32; n];
        e2.process(&modulator, &carrier, &mut b, n);
        assert_eq!(a, b);
        assert!(a.iter().all(|v| v.is_finite()));
        assert!(a.iter().any(|v| *v != 0.0));
    }

    #[test]
    fn stereo_output_is_mono() {
        let n = 1024;
        let mut l: Vec<f32> = (0..n).map(|i| 0.3 * (i as f32 * 0.05).sin()).collect();
        let mut r: Vec<f32> = (0..n).map(|i| 0.3 * (i as f32 * 0.07).cos()).collect();
        let mut e = Engine::new();
        e.prepare(44100.0);
        e.set_state(&State::default());
        e.process_stereo(&mut l, &mut r, n);
        assert_eq!(l, r);
    }

    /// `tests/tests.cpp` (`fruity_vocoder_engine`): the DLL's goldens for three states,
    /// sample-exact over 4096 frames, plus the state layout and the knob law.
    #[test]
    fn engine_goldens_match_the_dll() {
        let in_l: Vec<f32> = (0..4096)
            .map(|i| if i < 3000 { (((i * 37) % 200) as f32 - 100.0) / 128.0 } else { 0.0 })
            .collect();
        let in_r: Vec<f32> = (0..4096).map(|i| if (i * 13) % 64 < 32 { 0.5 } else { -0.5 }).collect();
        let make = |bands: i32, order: i32, listen: i32, swap: bool, levels: &[f32], c: [i32; CONTROLS]| {
            let mut s = State::default();
            s.bands = bands;
            s.order = order;
            s.listen = listen;
            s.swap = swap;
            for (k, v) in levels.iter().enumerate() {
                s.levels[k] = *v;
            }
            s.c = c;
            s
        };
        let run = |s: &State, rate: f64, block: usize, hold_at: i32| {
            let mut l = in_l.clone();
            let mut r = in_r.clone();
            let mut e = Engine::new();
            e.set_state(s);
            e.prepare(rate);
            let mut i = 0;
            while i < 4096 {
                let mut len = block.min(4096 - i);
                if hold_at > i as i32 && hold_at < (i + len) as i32 {
                    len = hold_at as usize - i;
                }
                if i as i32 == hold_at {
                    let mut t = e.state().clone();
                    t.c[Control::Hold as usize] = 1;
                    e.set_state(&t);
                }
                e.process_stereo(&mut l[i..i + len], &mut r[i..i + len], len);
                i += len;
            }
            (l, r)
        };
        let check = |out: &(Vec<f32>, Vec<f32>), golden: &[(usize, f32)]| {
            for &(i, g) in golden {
                assert_eq!(out.0[i], g, "left[{i}]");
                assert_eq!(out.1[i], g, "right[{i}]");
            }
        };

        // 16 bands, order 2, edited band levels, modulator and carrier levels in the mix
        let a = make(
            16, 2, 2, false,
            &[1.0, 0.5, 1.5, 1.0, 0.25, 2.0, 1.0, 1.0, 0.75, 1.25, 1.0, 0.0, 1.0, 1.0, 1.75, 1.0],
            [0, 65536, 64, 0, 0, 50, 20, 100, 0, 20, 10, 128],
        );
        check(&run(&a, 44100.0, 512, -1), &[
            (100, -0.23145467042922974),
            (1000, 0.2901436686515808),
            (2047, 0.03407000005245209),
            (2500, 0.8314149379730225),
            (3000, 0.606562614440918),
            (3500, 0.2637328505516052),
            (4095, -0.001206810586154461),
        ]);

        // 64 bands, order 3, inverted synthesis bank shifted by −300 cents, 48 kHz in blocks of 300, Hold from frame 2048
        let b = make(64, 3, 2, false, &[], [2000, 60000, 90, 1, -300, 120, 15, 300, 0, 0, 5, 150]);
        check(&run(&b, 48000.0, 300, 2048), &[
            (100, 0.005184958688914776),
            (1000, -0.0008608861826360226),
            (2047, -0.026466617360711098),
            (2500, -0.009371745400130749),
            (3000, -0.018949978053569794),
            (3500, -0.02667868137359619),
            (4095, -0.021947938948869705),
        ]);

        // 4 bands, order 1, swapped inputs, narrow 30000…50000 range with the linear scale, 22.05 kHz in blocks of 77
        let c = make(4, 1, 2, true, &[1.0, 0.8, 1.2, 1.0], [30000, 50000, 0, 0, 700, 180, 300, 40, 0, 64, 0, 160]);
        check(&run(&c, 22050.0, 77, -1), &[
            (100, 0.31434211134910583),
            (1000, -1.953513264656067),
            (2047, 1.4135023355484009),
            (2500, 1.539392352104187),
            (3000, -0.27189597487449646),
            (3500, -0.11583124846220016),
            (4095, -0.11583124846220016),
        ]);

        // FL's state layout, its fields and an invalid band count
        let bytes = serialise(&a);
        assert_eq!(bytes.len(), 17 + 16 * 4 + 12 * 4);
        let parsed = parse(&bytes).unwrap();
        assert_eq!(parsed.bands, 16);
        assert_eq!(parsed.levels[5], 2.0);
        assert_eq!(parsed.c[Control::Release as usize], 100);
        assert!(parse(&[2, 0, 0, 0, 12, 0, 0, 0]).is_none());
        // a raw control outside the knob range survives while the knob shows it, clamped
        assert_eq!(raw_from_knob(0.0, Control::Attack as i32, 5), 5);
        assert_eq!(raw_from_knob(0.5, Control::Attack as i32, 5), 505);
        assert_eq!(raw_from_knob(1.0, Control::WetLevel as i32, 250), 250);
        assert_eq!(raw_from_knob(0.5, Control::FreqScale as i32, 64), 64);
    }
}

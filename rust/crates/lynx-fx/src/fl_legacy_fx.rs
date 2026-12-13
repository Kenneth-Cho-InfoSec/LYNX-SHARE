//! Port of `src/core/FlLegacyFx.{h,cpp}`.
//!
//! FL Studio's small legacy Fruity effects: Phase Inverter, Center, Bass Boost, 7 Band EQ and
//! Delay (v1). Every control is FL's raw value mapped to 0..1 = (raw - min) / (max - min); the
//! kernels run in the plug-ins' precision (the x87's 64-bit mantissa = f64 here) so the output is
//! bit-identical on x86.

use std::any::Any;

use lynx_dsp::effects::{Effect, EffectParams};

use crate::delphi_math as dmath;

pub const PHASE_INVERTER_PARAMS: usize = 1;
pub const CENTER_PARAMS: usize = 1;
pub const BASS_BOOST_PARAMS: usize = 2;
pub const EQ7_PARAMS: usize = 7;
pub const DELAY1_PARAMS: usize = 6;
pub const EQ7_BANDS: usize = 7;

const TINY: f32 = 5.9604644775390625e-08; // 2^-24
const ENGINE_BLOCK: usize = 512;

// --------------------------------------------------------------------------------- state readers

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PhaseInverterState {
    pub invert: i32,
}
impl Default for PhaseInverterState {
    fn default() -> Self {
        Self { invert: 1024 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CenterState {
    pub on: i32,
}
impl Default for CenterState {
    fn default() -> Self {
        Self { on: 1 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BassBoostState {
    pub freq: i32,
    pub amount: i32,
}
impl Default for BassBoostState {
    fn default() -> Self {
        Self { freq: 512, amount: 768 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Eq7State {
    pub gain: [i32; EQ7_BANDS],
}
impl Default for Eq7State {
    fn default() -> Self {
        Self { gain: [0; EQ7_BANDS] }
    }
}

/// input, feedback, cutoff, tempo, time, mode
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Delay1State {
    pub raw: [i32; DELAY1_PARAMS],
}
impl Default for Delay1State {
    fn default() -> Self {
        Self { raw: [338, 512, 1024, 0, 3, 0] }
    }
}

fn i32_at(d: &[u8], o: usize) -> i32 {
    i32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]])
}

fn raw_from(v: f32, lo: i32, hi: i32) -> i32 {
    lo + ((v.clamp(0.0, 1.0) as f64) * (hi - lo) as f64).round_ties_even() as i32
}

fn norm(raw: i32, lo: i32, hi: i32) -> f32 {
    (((raw - lo) as f64) / (hi - lo) as f64).clamp(0.0, 1.0) as f32
}

/// a control's value as the plug-ins' ProcessParam computes it
fn unit(raw: i32, lo: i32, hi: i32) -> f32 {
    (((raw - lo) as f64) * (1.0 / (hi - lo) as f64)).clamp(0.0, 1.0) as f32
}

pub fn parse_phase_inverter(d: &[u8]) -> Option<PhaseInverterState> {
    if d.len() < 8 || i32_at(d, 0) > 1 {
        return None;
    }
    Some(PhaseInverterState { invert: i32_at(d, 4) })
}

pub fn parse_center(d: &[u8]) -> Option<CenterState> {
    if d.len() < 8 || i32_at(d, 0) > 1 {
        return None;
    }
    Some(CenterState { on: i32_at(d, 4) })
}

pub fn parse_bass_boost(d: &[u8]) -> Option<BassBoostState> {
    if d.len() < 12 || i32_at(d, 0) > 1 {
        return None;
    }
    Some(BassBoostState { freq: i32_at(d, 4), amount: i32_at(d, 8) })
}

pub fn parse_eq7(d: &[u8]) -> Option<Eq7State> {
    if d.len() < 32 || i32_at(d, 0) > 1 {
        return None;
    }
    let mut s = Eq7State::default();
    for b in 0..EQ7_BANDS {
        s.gain[b] = i32_at(d, 4 + 4 * b);
    }
    Some(s)
}

pub fn parse_delay1(d: &[u8]) -> Option<Delay1State> {
    if d.len() < 4 + 4 * DELAY1_PARAMS || i32_at(d, 0) > 1 {
        return None;
    }
    let mut s = Delay1State::default();
    for k in 0..DELAY1_PARAMS {
        s.raw[k] = i32_at(d, 4 + 4 * k);
    }
    Some(s)
}

const DELAY1_LO: [i32; DELAY1_PARAMS] = [0, 0, 0, 0, 1, 0];
const DELAY1_HI: [i32; DELAY1_PARAMS] = [1024, 1024, 1024, 1024, 16, 1024];

pub fn to_params_phase_inverter(s: &PhaseInverterState, p: &mut [f32]) {
    p[0] = norm(s.invert, 0, 1024);
}
pub fn to_params_center(s: &CenterState, p: &mut [f32]) {
    p[0] = if s.on != 0 { 1.0 } else { 0.0 };
}
pub fn to_params_bass_boost(s: &BassBoostState, p: &mut [f32]) {
    p[0] = norm(s.freq, 0, 1024);
    p[1] = norm(s.amount, 0, 1024);
}
pub fn to_params_eq7(s: &Eq7State, p: &mut [f32]) {
    for b in 0..EQ7_BANDS {
        p[b] = norm(s.gain[b], -1800, 1800);
    }
}
pub fn to_params_delay1(s: &Delay1State, p: &mut [f32]) {
    for k in 0..DELAY1_PARAMS {
        p[k] = norm(s.raw[k], DELAY1_LO[k], DELAY1_HI[k]);
    }
}

pub fn phase_inverter_from_params(p: &[f32]) -> PhaseInverterState {
    PhaseInverterState { invert: raw_from(p[0], 0, 1024) }
}
pub fn center_from_params(p: &[f32]) -> CenterState {
    CenterState { on: if p[0] >= 0.5 { 1 } else { 0 } }
}
pub fn bass_boost_from_params(p: &[f32]) -> BassBoostState {
    BassBoostState { freq: raw_from(p[0], 0, 1024), amount: raw_from(p[1], 0, 1024) }
}
pub fn eq7_from_params(p: &[f32]) -> Eq7State {
    let mut s = Eq7State::default();
    for b in 0..EQ7_BANDS {
        s.gain[b] = raw_from(p[b], -1800, 1800);
    }
    s
}
pub fn delay1_from_params(p: &[f32]) -> Delay1State {
    let mut s = Delay1State::default();
    for k in 0..DELAY1_PARAMS {
        s.raw[k] = raw_from(p[k], DELAY1_LO[k], DELAY1_HI[k]);
    }
    s
}

pub const EQ7_BAND_HZ: [f32; EQ7_BANDS] = [63.0, 250.0, 500.0, 1500.0, 3000.0, 5000.0, 8000.0];

// --------------------------------------------------------------------------------- value texts

pub fn phase_inverter_mode(raw: i32) -> i32 {
    let x = unit(raw, 0, 1024);
    ((x * 3.0 - 0.5) as f64).round_ties_even() as i32
}

pub fn phase_inverter_param_text(param: usize, v01: f32) -> String {
    if param != 0 {
        return String::new();
    }
    const NAMES: [&str; 3] = ["None", "Left", "Right"];
    NAMES[phase_inverter_mode(raw_from(v01, 0, 1024)).clamp(0, 2) as usize].into()
}

pub fn center_param_text(param: usize, v01: f32) -> String {
    if param == 0 { if v01 >= 0.5 { "On".into() } else { "Off".into() } } else { String::new() }
}

fn bass_hz(raw: i32) -> i32 {
    ((unit(raw, 0, 1024) * 80.0 + 20.0) as f64).round_ties_even() as i32
}

fn bass_gain(raw: i32) -> f32 {
    let v = unit(raw, 0, 1024) as f64;
    ((dmath::exp(v * dmath::ln(11.0)) - 1.0) as f32) * 0.5
}

pub fn bass_boost_param_text(param: usize, v01: f32) -> String {
    match param {
        0 => format!("{} Hz", bass_hz(raw_from(v01, 0, 1024))),
        1 => format!("{}%", (v01.clamp(0.0, 1.0) * 100.0).round() as i32),
        _ => String::new(),
    }
}

fn eq7_db(raw: i32) -> f32 {
    unit(raw, -1800, 1800) * 36.0 - 18.0
}

pub fn eq7_param_text(param: usize, v01: f32) -> String {
    if param >= EQ7_BANDS {
        return String::new();
    }
    format!("{:+.1} dB", eq7_db(raw_from(v01, -1800, 1800)))
}

fn delay_tempo(v: f32) -> i32 {
    ((v * 220.0 + 60.0) as f64).round_ties_even() as i32
}

fn delay_mode(v: f32) -> i32 {
    ((v * 3.0 - 0.5) as f64).round_ties_even() as i32
}

pub fn delay1_param_text(param: usize, v01: f32) -> String {
    if param >= DELAY1_PARAMS {
        return String::new();
    }
    let raw = raw_from(v01, DELAY1_LO[param], DELAY1_HI[param]);
    let v = unit(raw, DELAY1_LO[param], DELAY1_HI[param]);
    match param {
        3 => {
            if raw == 0 {
                "Host".into()
            } else {
                format!("{} BPM", delay_tempo(v))
            }
        }
        4 => format!("{}/16", raw),
        5 => {
            const NAMES: [&str; 3] = ["Normal", "Inverted stereo", "Ping-pong"];
            NAMES[delay_mode(v).clamp(0, 2) as usize].into()
        }
        _ => format!("{}%", (v * 100.0).round() as i32),
    }
}

// --------------------------------------------------------------------------------- helpers

/// the plug-ins' end-of-call guard on an x87 state: |s| <= 2^-24 -> 0, stored as a double
fn guard(s: f64) -> f64 {
    if s.abs() > TINY as f64 { s } else { 0.0 }
}

/// Delphi's Power (Single, Single) for the arguments these plug-ins pass
fn int_power_single(base: f32, n: i32) -> f32 {
    let mut k = n.abs();
    let mut b = base as f64;
    let mut r = 1.0f32;
    while k > 0 {
        while (k & 1) == 0 {
            k >>= 1;
            b *= b;
        }
        k -= 1;
        r = (r as f64 * b) as f32;
    }
    if n < 0 { (1.0 / r as f64) as f32 } else { r }
}

fn power_single(base: f32, e: f32) -> f32 {
    if e as f64 == 0.0 {
        return 1.0;
    }
    if base as f64 == 0.0 && e as f64 > 0.0 {
        return 0.0;
    }
    let ed = e as f64;
    if ed - ed.trunc() == 0.0 && ed.abs() <= 2147483647.0 {
        return int_power_single(base, ed.trunc() as i32);
    }
    if base < 0.0 {
        return f32::NAN;
    }
    dmath::exp(e as f64 * dmath::ln(base as f64)) as f32
}

// --------------------------------------------------------------------------------- Fruity Center

#[derive(Clone, Debug)]
pub struct CenterEngine {
    on: bool,
    c: f32,
    q: f32,
    st: [f64; 4], // low-pass L/R, velocity L/R
}

impl Default for CenterEngine {
    fn default() -> Self {
        Self { on: true, c: 4.567e-06, q: 0.96, st: [0.0; 4] }
    }
}

impl CenterEngine {
    /// FL's sample-rate notification: coefficient, filter cleared
    pub fn prepare(&mut self, sample_rate: i32) {
        self.c = (4.567e-06 * (44100.0 / sample_rate.max(1) as f64)) as f32;
        self.q = 0.96;
        self.st = [0.0; 4];
    }

    pub fn set(&mut self, s: &CenterState) {
        self.on = s.on != 0;
    }

    /// one FL render call
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize) {
        if !self.on || n == 0 {
            return;
        }
        let (mut l0, mut l1, mut v0, mut v1) = (self.st[0], self.st[1], self.st[2], self.st[3]);
        let cc = self.c as f64;
        let qq = self.q as f64;
        for i in 0..n {
            let xl = left[i] as f64;
            v0 += (xl - l0) * cc;
            l0 += v0;
            left[i] = (xl - l0) as f32;
            v0 *= qq;
            let xr = right[i] as f64;
            v1 += (xr - l1) * cc;
            l1 += v1;
            right[i] = (xr - l1) as f32;
            v1 *= qq;
        }
        self.st = [guard(l0), guard(l1), guard(v0), guard(v1)];
    }
}

// --------------------------------------------------------------------------------- Fruity Bass Boost

#[derive(Clone, Debug, Default)]
pub struct BassBoostEngine {
    rate: i32,
    c: f32,
    r: f32,
    gain: f32,
    st: [f64; 4],
}

impl BassBoostEngine {
    pub fn prepare(&mut self, sample_rate: i32) {
        self.rate = sample_rate;
    }

    /// FL's ProcessParam for both controls
    pub fn set(&mut self, s: &BassBoostState) {
        let hz = bass_hz(s.freq);
        let w = (hz as f64 * 6.283185307179586) / self.rate as f64;
        let cs = dmath::cos(w) as f32;
        self.c = 2.0 - cs * 2.0;
        let root2 = 2.0f64.sqrt();
        let m = cs - 1.0;
        let p3 = power_single(m, 3.0);
        let num = root2 * (-(p3 as f64)).sqrt() + (m * 0.5) as f64;
        self.r = (num / (m * 0.5) as f64) as f32;
        self.gain = bass_gain(s.amount);
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize) {
        if n == 0 {
            return;
        }
        let (mut l0, mut v0, mut l1, mut v1) = (self.st[0], self.st[1], self.st[2], self.st[3]);
        let cc = self.c as f64;
        let g = self.gain as f64;
        let rr = self.r as f64;
        for i in 0..n {
            let xl = left[i];
            v0 += (xl as f64 - l0) * cc;
            l0 += v0;
            left[i] = (l0 * g + xl as f64) as f32;
            v0 *= rr;
            let xr = right[i];
            v1 += (xr as f64 - l1) * cc;
            l1 += v1;
            right[i] = (l1 * g + xr as f64) as f32;
            v1 *= rr;
        }
        self.st = [guard(l0), guard(v0), guard(l1), guard(v1)];
    }
}

// --------------------------------------------------------------------------------- Fruity 7 Band EQ

const BAND_BW: [f32; EQ7_BANDS] = [0.5, 2.0, 2.0, 2.0, 1.0, 1.0, 0.5];
const BAND_TYPE: [i32; EQ7_BANDS] = [5, 6, 6, 6, 6, 6, 7]; // low shelf, peaks, high shelf
const TAIL_CALLS: i32 = 48;

#[derive(Clone, Debug)]
struct Band {
    r#type: i32,
    freq: f32,
    bw: f32,
    gain: f32,
    co: [f32; 5], // b0 b1 b2 a1 a2
    h: [f32; 8],  // x1 L/R, x2 L/R, y1 L/R, y2 L/R
    counter: i32, // > 0: calls left before it stops; -1: running; 0: skipped
}

impl Band {
    fn new() -> Self {
        Self { r#type: 6, freq: 0.0, bw: 0.0, gain: 0.0, co: [0.0; 5], h: [0.0; 8], counter: 0 }
    }
}

#[derive(Clone, Debug)]
pub struct Eq7Engine {
    bands: [Band; EQ7_BANDS],
}

impl Default for Eq7Engine {
    fn default() -> Self {
        Self::new()
    }
}

impl Eq7Engine {
    /// a fresh plug-in: every band at 0 dB, not running
    pub fn new() -> Self {
        let mut bands = std::array::from_fn(|_| Band::new());
        for k in 0..EQ7_BANDS {
            let b = &mut bands[k];
            b.r#type = BAND_TYPE[k];
            b.freq = EQ7_BAND_HZ[k];
            b.bw = BAND_BW[k];
            b.gain = 0.0;
            Self::design(b);
            b.counter = 0;
        }
        Self { bands }
    }

    /// FL's ProcessParam for one band (designs it, restarts its tail count)
    pub fn set_band(&mut self, band: i32, raw: i32) {
        if !(0..EQ7_BANDS as i32).contains(&band) {
            return;
        }
        let b = &mut self.bands[band as usize];
        b.gain = eq7_db(raw);
        b.counter = if b.gain == 0.0 { TAIL_CALLS } else { -1 };
        Self::design(b);
    }

    fn design(b: &mut Band) {
        // the design rate is fixed: the plug-ins' 44.1 kHz
        let w = (6.28318548f32 * b.freq) / 44100.0;
        let (sd, cd) = dmath::sin_cos(w as f64);
        let sn = sd as f32;
        let cs = cd as f32;
        let a = power_single(10.0, b.gain / 40.0);
        let alpha;
        if b.r#type == 6 {
            let arg = ((0.34657359027997264 * b.bw as f64) * w as f64) / sn as f64;
            alpha = (sn as f64 * dmath::sinh(arg)) as f32;
        } else {
            let mut t = a * a;
            t += 1.0;
            t /= b.bw;
            let am = a - 1.0;
            t -= am * am;
            alpha = (t as f64).sqrt() as f32;
        }
        let a = a as f64;
        let al = alpha as f64;
        let s = sn as f64;
        let c = cs as f64;
        let co = &mut b.co;
        if b.r#type == 6 {
            let q = al / a;
            let inv = 1.0 / (q + 1.0);
            co[3] = ((inv * c) * -2.0) as f32;
            co[4] = (inv * (1.0 - q)) as f32;
            co[1] = co[3];
            let t = al * a;
            co[0] = (inv * (t + 1.0)) as f32;
            co[2] = (inv * (1.0 - t)) as f32;
        } else if b.r#type == 5 {
            // low shelf
            let x0 = (a - 1.0) * c;
            let x2 = al * s;
            let inv = 1.0 / (((a + 1.0) + x0) + x2);
            co[3] = ((inv * ((a - 1.0) + (a + 1.0) * c)) * -2.0) as f32;
            co[4] = (inv * (((a + 1.0) + x0) - x2)) as f32;
            co[1] = (inv * ((a * 2.0) * ((a - 1.0) - (a + 1.0) * c))) as f32;
            co[0] = (inv * (a * (((a + 1.0) - x0) + x2))) as f32;
            co[2] = (inv * (a * (((a + 1.0) - x0) - x2))) as f32;
        } else {
            // 7: high shelf
            let x0 = (a - 1.0) * c;
            let x2 = al * s;
            let inv = 1.0 / (((a + 1.0) - x0) + x2);
            co[3] = ((inv * ((a - 1.0) - (a + 1.0) * c)) * 2.0) as f32;
            co[4] = (inv * (((a + 1.0) - x0) - x2)) as f32;
            co[1] = (inv * ((a * -2.0) * ((a - 1.0) + (a + 1.0) * c))) as f32;
            co[0] = (inv * (a * (((a + 1.0) + x0) + x2))) as f32;
            co[2] = (inv * (a * (((a + 1.0) + x0) - x2))) as f32;
        }
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize) {
        if n == 0 {
            return;
        }
        for b in self.bands.iter_mut() {
            if b.counter == 0 {
                continue;
            }
            if b.counter > 0 {
                b.counter -= 1;
                if b.counter == 0 {
                    b.h = [0.0; 8]; // the tail is over: cleared, this call still runs
                }
            }
            let (b0, b1, b2, a1, a2) =
                (b.co[0] as f64, b.co[1] as f64, b.co[2] as f64, b.co[3] as f64, b.co[4] as f64);
            for i in 0..n {
                for ch in 0..2 {
                    let io = if ch == 0 { &mut *left } else { &mut *right };
                    let h = &mut b.h[ch..];
                    // h[0] x1, h[2] x2, h[4] y1, h[6] y2
                    let x = io[i];
                    let acc = ((h[0] as f64 * b1 + h[2] as f64 * b2)
                        - h[4] as f64 * a1)
                        - h[6] as f64 * a2;
                    let y = (acc + x as f64 * b0) as f32;
                    h[2] = h[0];
                    h[0] = x;
                    h[6] = h[4];
                    h[4] = y;
                    io[i] = y;
                }
            }
            for v in b.h.iter_mut() {
                if (v.abs() as f64) < TINY as f64 {
                    *v = 0.0;
                }
            }
        }
    }
}

// --------------------------------------------------------------------------------- Fruity Delay (v1)

fn bits_of_f(f: f32) -> u32 {
    f.to_bits()
}

/// the plug-ins' per-call parameter glide
fn glide(slope: &mut f32, cur: &mut f32, start: &mut f32, target: f32, limit: f32, n: usize) {
    *start = *cur;
    *slope = target - *start;
    if bits_of_f(*slope) == 0 {
        return;
    }
    *cur = target;
    *slope /= n as f32;
    if slope.abs() > limit {
        *slope = limit.copysign(*slope);
        *cur = *start + *slope * n as f32;
        if (bits_of_f(*cur) & 0x7fff_ffff) < 0x3380_0000 {
            *cur = 0.0;
            *slope = -*start / n as f32;
        }
    }
}

/// dst += src · g over m frames, the gain gliding by d per frame
fn deposit_glide(l: &[f32], r: &[f32], dst: &mut [f32], m: usize, g: f32, d: f32) {
    let mut a = g;
    let mut b = g + d;
    let d2 = d + d;
    let groups = m >> 3;
    let mut i = 0;
    for _ in 0..groups * 4 {
        dst[2 * i] = l[i] * a + dst[2 * i];
        dst[2 * i + 1] = r[i] * a + dst[2 * i + 1];
        i += 1;
        dst[2 * i] = l[i] * b + dst[2 * i];
        dst[2 * i + 1] = r[i] * b + dst[2 * i + 1];
        i += 1;
        a += d2;
        b += d2;
    }
    while i < m {
        dst[2 * i] = l[i] * a + dst[2 * i];
        dst[2 * i + 1] = r[i] * a + dst[2 * i + 1];
        a += d;
        i += 1;
    }
}

#[derive(Clone, Debug)]
pub struct Delay1Engine {
    v: [f32; DELAY1_PARAMS],
    rate: i32,
    extra: usize,
    host_tempo: f32,
    limit: f32,
    tempo_bpm: i32,
    sixteenth: i32,
    steps: i32,
    mode: i32,
    in_target: f32,
    in_cur: f32,
    fb_target: f32,
    fb_cur: f32,
    cutoff: f32,
    z28: f64,
    z30: f64, // the feedback low-pass states
    buf: Vec<f32>, // interleaved stereo ring: (delay + maxBlock) frames
    rd: usize,
    wr: usize,
}

impl Default for Delay1Engine {
    fn default() -> Self {
        Self {
            v: [0.0; DELAY1_PARAMS],
            rate: 44100,
            extra: 512,
            host_tempo: 140.0,
            limit: 0.001,
            tempo_bpm: 0,
            sixteenth: 4725,
            steps: 3,
            mode: 0,
            in_target: 0.0,
            in_cur: 0.0,
            fb_target: 0.0,
            fb_cur: 0.0,
            cutoff: 1.0,
            z28: 0.0,
            z30: 0.0,
            buf: Vec::new(),
            rd: 0,
            wr: 0,
        }
    }
}

impl Delay1Engine {
    /// a fresh plug-in at this rate (its default controls), at most max_block frames per call
    pub fn prepare(&mut self, sample_rate: i32, max_block: usize) {
        *self = Delay1Engine::default();
        self.rate = sample_rate.max(1);
        self.extra = max_block.max(1);
        self.limit = (44.1 / self.rate as f64) as f32;
        let defaults = Delay1State::default();
        for k in 0..DELAY1_PARAMS {
            self.set_param(k as i32, defaults.raw[k]);
        }
        self.in_cur = self.in_target;
        self.fb_cur = self.fb_target;
    }

    /// the host's tempo (used while Tempo is 0)
    pub fn set_host_tempo(&mut self, bpm: f32) {
        self.host_tempo = bpm;
        if self.tempo_bpm == 0 {
            self.sixteenth = ((self.rate * 15) as f32 / self.host_tempo).round_ties_even() as i32;
            self.set_length();
        }
    }

    /// FL's ProcessParam for one control
    pub fn set_param(&mut self, k: i32, raw: i32) {
        if !(0..DELAY1_PARAMS as i32).contains(&k) {
            return;
        }
        let k = k as usize;
        let x = unit(raw, DELAY1_LO[k], DELAY1_HI[k]);
        self.v[k] = x;
        match k {
            0 => self.in_target = x,
            1 => self.fb_target = (x as f64 * 0.99) as f32,
            2 => {
                let e = (dmath::exp(x as f64 * dmath::ln(21.0)) - 1.0) as f32;
                self.cutoff = (e as f64 * 0.05) as f32;
            }
            3 => {
                if x == 0.0 {
                    self.tempo_bpm = 0;
                    self.sixteenth =
                        ((self.rate * 15) as f32 / self.host_tempo).round_ties_even() as i32;
                } else {
                    self.tempo_bpm = delay_tempo(x);
                    self.sixteenth = ((self.rate * 15) as f32 / self.tempo_bpm as f32)
                        .round_ties_even() as i32;
                }
                self.set_length();
            }
            4 => {
                self.steps = (x * 15.0 + 1.0).round_ties_even() as i32;
                self.set_length();
            }
            _ => self.mode = delay_mode(x),
        }
    }

    fn set_length(&mut self) {
        // the delay line holds the delay plus one host block
        let len = (self.sixteenth * self.steps).max(1);
        let total = self.extra + len as usize;
        if self.buf.len() == 2 * total {
            return;
        }
        self.buf = vec![0.0; 2 * total];
        self.fb_cur = self.fb_target;
        let _ = len;
        self.rd = 0;
        self.wr = len as usize;
    }

    /// one FL render call (n <= max_block), in place
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize) {
        if n == 0 || self.buf.is_empty() {
            return;
        }
        let total = self.buf.len() / 2;
        // 1. the input, at the Input level (gliding), added into the line at the write position
        {
            let (mut slope, mut start) = (0.0f32, 0.0f32);
            glide(&mut slope, &mut self.in_cur, &mut start, self.in_target, self.limit, n);
            let first = n.min(total - self.wr);
            if bits_of_f(slope) == 0 {
                if (bits_of_f(start) as i32) > 0 {
                    let put = |from: usize, at: usize, m: usize, buf: &mut [f32]| {
                        for i in 0..m {
                            let d = 2 * (at + i);
                            buf[d] = left[from + i] * start + buf[d];
                            buf[d + 1] = right[from + i] * start + buf[d + 1];
                        }
                    };
                    put(0, self.wr, first, &mut self.buf);
                    if n > first {
                        put(first, 0, n - first, &mut self.buf);
                    }
                }
            } else {
                deposit_glide(left, right, &mut self.buf[2 * self.wr..], first, start, slope);
                if n > first {
                    deposit_glide(
                        &left[first..],
                        &right[first..],
                        &mut self.buf,
                        n - first,
                        start + slope * first as f32,
                        slope,
                    );
                }
            }
        }
        if !(0..=2).contains(&self.mode) {
            return;
        }
        // 2. the delayed signal out (added to the dry input) and fed back through the low-pass
        let (mut slope, mut g) = (0.0f32, 0.0f32);
        glide(&mut slope, &mut self.fb_cur, &mut g, self.fb_target, self.limit, n);
        let k = self.cutoff as f64;
        let mut z0 = self.z28;
        let mut z1 = self.z30;
        let mut gg = g as f64;
        let ss = slope as f64;
        let thr = TINY as f64;
        let swap_out = self.mode != 0;
        let cross = self.mode == 2;
        fn lp(z: &mut f64, d: f32, w: f32, gg: f64, k: f64, thr: f64) -> f32 {
            *z = ((d as f64 * gg + w as f64) - *z) * k + *z;
            if !(z.abs() > thr) { 0.0 } else { *z as f32 }
        }
        for i in 0..n {
            let (rd2, wr2) = (2 * self.rd, 2 * self.wr);
            let dl = self.buf[rd2];
            let dr = self.buf[rd2 + 1];
            let xl = left[i];
            let xr = right[i];
            left[i] = (if swap_out { dr } else { dl } as f64 + xl as f64) as f32;
            right[i] = (if swap_out { dl } else { dr } as f64 + xr as f64) as f32;
            self.buf[rd2] = 0.0;
            self.buf[rd2 + 1] = 0.0;
            let w0 = self.buf[wr2];
            let w1 = self.buf[wr2 + 1];
            self.buf[wr2] = lp(&mut z0, if cross { dr } else { dl }, w0, gg, k, thr);
            self.buf[wr2 + 1] = lp(&mut z1, if cross { dl } else { dr }, w1, gg, k, thr);
            gg += ss;
            self.rd += 1;
            if self.rd >= total {
                self.rd = 0;
            }
            self.wr += 1;
            if self.wr >= total {
                self.wr = 0;
            }
        }
        self.z28 = z0;
        self.z30 = z1;
    }
}

// --------------------------------------------------------------------------------- effects

fn in_blocks(left: &mut [f32], right: &mut [f32], n: usize, mut f: impl FnMut(&mut [f32], &mut [f32], usize)) {
    let mut done = 0;
    while done < n {
        let m = ENGINE_BLOCK.min(n - done);
        f(&mut left[done..done + m], &mut right[done..done + m], m);
        done += m;
    }
}

#[derive(Default)]
pub struct PhaseInverterEffect;

impl Effect for PhaseInverterEffect {
    fn prepare(&mut self, _sample_rate: f64) {}
    fn reset(&mut self) {}
    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, params: &EffectParams, _bpm: f64) {
        let mode = phase_inverter_mode(phase_inverter_from_params(params).invert);
        let side = match mode {
            1 => left,
            2 => right,
            _ => return,
        };
        for v in side[..n].iter_mut() {
            *v = f32::from_bits(v.to_bits() ^ 0x8000_0000); // the plug-in flips the sign bit
        }
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

#[derive(Default)]
pub struct CenterEffect {
    engine: CenterEngine,
    rate: i32,
    ready: bool,
}

impl Effect for CenterEffect {
    fn prepare(&mut self, sample_rate: f64) {
        self.rate = sample_rate.round() as i32;
        self.ready = false;
    }
    fn reset(&mut self) {}
    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, params: &EffectParams, _bpm: f64) {
        if !self.ready {
            self.engine = CenterEngine::default();
            self.engine.prepare(self.rate);
            self.ready = true;
        }
        self.engine.set(&center_from_params(params));
        let engine = &mut self.engine;
        in_blocks(left, right, n, |l, r, m| engine.process(l, r, m));
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

#[derive(Default)]
pub struct BassBoostEffect {
    engine: BassBoostEngine,
    current: BassBoostState,
    rate: i32,
    ready: bool,
}

impl Effect for BassBoostEffect {
    fn prepare(&mut self, sample_rate: f64) {
        self.rate = sample_rate.round() as i32;
        self.ready = false;
    }
    fn reset(&mut self) {}
    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, params: &EffectParams, _bpm: f64) {
        let s = bass_boost_from_params(params);
        if !self.ready || s.freq != self.current.freq || s.amount != self.current.amount {
            if !self.ready {
                self.engine = BassBoostEngine::default();
                self.engine.prepare(self.rate);
                self.ready = true;
            }
            self.engine.set(&s);
            self.current = s;
        }
        let engine = &mut self.engine;
        in_blocks(left, right, n, |l, r, m| engine.process(l, r, m));
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

#[derive(Default)]
pub struct Eq7Effect {
    engine: Eq7Engine,
    current: Eq7State,
    ready: bool,
}

impl Effect for Eq7Effect {
    fn prepare(&mut self, _sample_rate: f64) {
        self.ready = false;
    }
    fn reset(&mut self) {}
    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, params: &EffectParams, _bpm: f64) {
        let s = eq7_from_params(params);
        if !self.ready {
            self.engine = Eq7Engine::new(); // a fresh plug-in, then the state's controls
        }
        for b in 0..EQ7_BANDS {
            if !self.ready || s.gain[b] != self.current.gain[b] {
                self.engine.set_band(b as i32, s.gain[b]);
            }
        }
        self.ready = true;
        self.current = s;
        let engine = &mut self.engine;
        in_blocks(left, right, n, |l, r, m| engine.process(l, r, m));
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

#[derive(Default)]
pub struct Delay1Effect {
    engine: Delay1Engine,
    current: Delay1State,
    host_tempo: f32,
    rate: i32,
    ready: bool,
}

impl Effect for Delay1Effect {
    fn prepare(&mut self, sample_rate: f64) {
        self.rate = sample_rate.round() as i32;
        self.ready = false;
    }
    fn reset(&mut self) {}
    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, params: &EffectParams, bpm: f64) {
        let s = delay1_from_params(params);
        let tempo = if bpm > 0.0 { bpm as f32 } else { 140.0 };
        if !self.ready {
            self.engine.prepare(self.rate, ENGINE_BLOCK);
            self.engine.set_host_tempo(tempo);
            for k in 0..DELAY1_PARAMS {
                self.engine.set_param(k as i32, s.raw[k]);
            }
            self.current = s;
            self.host_tempo = tempo;
            self.ready = true;
        }
        if tempo != self.host_tempo {
            self.engine.set_host_tempo(tempo);
            self.host_tempo = tempo;
        }
        for k in 0..DELAY1_PARAMS {
            if s.raw[k] != self.current.raw[k] {
                self.engine.set_param(k as i32, s.raw[k]);
            }
        }
        self.current = s;
        let engine = &mut self.engine;
        in_blocks(left, right, n, |l, r, m| engine.process(l, r, m));
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

pub fn make_phase_inverter() -> Box<dyn Effect> {
    Box::new(PhaseInverterEffect)
}
pub fn make_center() -> Box<dyn Effect> {
    Box::new(CenterEffect::default())
}
pub fn make_bass_boost() -> Box<dyn Effect> {
    Box::new(BassBoostEffect::default())
}
pub fn make_eq7() -> Box<dyn Effect> {
    Box::new(Eq7Effect::default())
}
pub fn make_delay1() -> Box<dyn Effect> {
    Box::new(Delay1Effect::default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::delphi_math as dm;

    // Golden vectors from the C++ oracle (`src/core/FlLegacyFx.cpp` and `DelphiMath.cpp`
    // linked into a small harness); floats compare by bit pattern.

    pub const DMATH_EXP: [u64; 8] = [0x3f7b993fe00d5376, 0x3fd78b56362cef38, 0x3fe8ebef9eac820b, 0x3ff0000000000000, 0x3ffa61298e1e069c, 0x4005bf0a8b145769, 0x40285d6fd931e0bb, 0x40d5829dcf950560, ];
    pub const DMATH_LN: [u64; 8] = [0xbff62e42fefa39ef, 0xbff62e42fefa39ef, 0xbff62e42fefa39ef, 0xfff0000000000000, 0xbfe62e42fefa39ef, 0x0000000000000000, 0x3fed5240f0e0e078, 0x40026bb1bbb55516, ];
    pub const DMATH_SIN: [u64; 8] = [0x3feeaf81f5e09933, 0xbfeaed548f090cee, 0xbfcfaaeed4f31577, 0x0000000000000000, 0x3fdeaee8744b05f0, 0x3feaed548f090cee, 0x3fe326af0dcfcab0, 0xbfe1689ef5f34f52, ];
    pub const DMATH_COS: [u64; 8] = [0x3fd22785706b4ad9, 0x3fe14a280fb5068c, 0x3fef01549f7deea1, 0x3ff0000000000000, 0x3fec1528065b7d50, 0x3fe14a280fb5068c, 0xbfe9a2f7ef858b7d, 0xbfead9ac890c6b1f, ];
    pub const DMATH_SINH: [u64; 8] = [0xc0528d0166f07374, 0xbff2cd9fc44eb982, 0xbfd02accd9d08101, 0x0000000000000000, 0x3fe0acd00fe63b97, 0x3ff2cd9fc44eb982, 0x40183368cdb0b6d3, 0x40c5829dced69992, ];
    pub const DMATH_POW: [u64; 8] = [0x3fb8406003b2ae5d, 0x3fb8406003b2ae5d, 0x3fb8406003b2ae5d, 0x0000000000000000, 0x3fd3b2c47bff8329, 0x3ff0000000000000, 0x4012fdcf53f3e6f3, 0x40490f3253c017a2, ];
    pub const CENTER_L: [u32; 32] = [0xbf638dfa, 0x3f0e3938, 0x3de39138, 0xbeaaa9a5, 0xbf471b96, 0x3f2aabad, 0x3e639294, 0xbe63894f, 0xbf2aa91f, 0x3f471e15, 0x3eaaadef, 0xbde380f3, 0xbf0e370e, 0x3f638ffc, 0x3ee3915d, 0x37b15e3a, 0xbee38b90, 0xbf638cb4, 0x3f0e3a71, 0x3de39aa1, 0xbeaaa763, 0xbf471a81, 0x3f2aacb7, 0x3e639693, 0xbe638579, 0xbf2aa834, 0x3f471ef7, 0x3eaaafa1, 0xbde37a70, 0xbf0e3646, 0x3f6390bc, 0x3ee392ce, ];
    pub const CENTER_R: [u32; 32] = [0xbf36db3c, 0x3e9249c2, 0xbe92482a, 0x3f36dbe7, 0x3e124acc, 0xbedb6cc4, 0x3f124986, 0x369136ac, 0xbf1248cb, 0x3edb6e4f, 0xbe124801, 0xbf36daf6, 0x3e924a49, 0xbe9247a8, 0x3f36dc25, 0x3e124bba, 0xbedb6c51, 0x3f1249bc, 0x36fa9f06, 0xbf124899, 0x3edb6eb0, 0xbe124746, 0xbf36dac9, 0x3e924a9f, 0xbe924756, 0x3f36dc4c, 0x3e124c52, 0xbedb6c09, 0x3f1249df, 0x371ee1d6, 0xbf124878, 0x3edb6eee, ];
    pub const BASS_L: [u32; 32] = [0xbf63a644, 0x3f0e1859, 0x3de25f6b, 0xbeab12c8, 0xbf477370, 0x3f2a4388, 0x3e61ca8e, 0xbe659029, 0xbf2b4c67, 0x3f466f39, 0x3ea94bd1, 0xbde932c4, 0xbf0f017f, 0x3f62ca12, 0x3ee226bb, 0xbb23ac49, 0xbee4ce1d, 0xbf64428b, 0x3f0d7fad, 0x3dddb666, 0xbeac3610, 0xbf4801a6, 0x3f29b8b1, 0x3e5fac78, 0xbe67a134, 0xbf2bcd75, 0x3f45f152, 0x3ea85636, 0xbdecf0d0, 0xbf0f7642, 0x3f625842, 0x3ee148e3, ];
    pub const BASS_R: [u32; 32] = [0xbf36eec0, 0x3e920c27, 0xbe92ab77, 0x3f36ab55, 0x3e119c64, 0xbedbd1a9, 0x3f121fff, 0xba0208e2, 0xbf1270a7, 0x3edb2833, 0xbe12d106, 0xbf370ff2, 0x3e91cb48, 0xbe92ead6, 0x3f368c62, 0x3e11237e, 0xbedc0caf, 0x3f12032f, 0xba7286e0, 0xbf128c19, 0x3edaf2a4, 0xbe133987, 0xbf37296d, 0x3e919996, 0xbe931b49, 0x3f3674c5, 0x3e10c770, 0xbedc3987, 0x3f11ed58, 0xbaa3cdce, 0xbf12a0ce, 0x3edaca53, ];
    pub const EQ7_L: [u32; 32] = [0xc07ad653, 0x409f265f, 0xbf8fdf8f, 0xbf88494a, 0xc032c98e, 0x4099144f, 0xbf821225, 0xbf881bef, 0xc02d8695, 0x409e1179, 0xbf47d513, 0xbf48c1bb, 0xc01b8fb1, 0x40a60190, 0xbf14298a, 0xbf1f1cc7, 0xc0126650, 0xc03fc734, 0x409e2a66, 0xbf069c07, 0xbf1fe24e, 0xc024102c, 0x40969fa8, 0xbfa6c048, 0xbfb3e6d7, 0xc03d7b08, 0x409b7ec0, 0xbf341a06, 0xbf1fd4a7, 0xc011e4fb, 0x40a875f2, 0xbf17fc0d, ];
    pub const EQ7_R: [u32; 32] = [0xc04990cc, 0x40526ca2, 0xc0066c71, 0x40910ee2, 0xbfc4bdce, 0xc00ecec7, 0x403b9aaf, 0xc00770cc, 0xc00ea457, 0x405cdad6, 0xbfc3d1c8, 0xbff628d9, 0x40536c90, 0xc0048feb, 0x408902e5, 0xbfe94651, 0xc01ca012, 0x403754a7, 0xc002d8e2, 0xc005562d, 0x40659e56, 0xbfbaf0c5, 0xbff7fdc9, 0x404eb2a7, 0xc00a3b39, 0x408707ab, 0xbfeb1f69, 0xc01ac735, 0x403a8dd7, 0xbfffd529, 0xc003dc62, 0x40655e7f, ];
    pub const EQ7_TAIL_L: [u32; 64] = [0xbeecd939, 0xbda0163d, 0xbdb6b94d, 0x3e5e8a53, 0x3ee2f0d5, 0x3f0c4d8c, 0x3ef8d087, 0x3ea0768a, 0x3defa283, 0xbcbfa05b, 0xbd8ec8c8, 0xbd035edf, 0x3d3db30b, 0x3dec0857, 0x3e102f63, 0x3dee245a, 0x3d716489, 0xbb3eb72f, 0xbd36e2ac, 0xbd6261dd, 0xbd203eb4, 0xbc2f0620, 0x3c63bb1f, 0x3cc52f8e, 0x3c944ccf, 0x3aebcfc5, 0xbc8113ee, 0xbcdc54e2, 0xbce89275, 0xbcb325b9, 0xbc454401, 0xbb826b68, 0xba62ad71, 0xbb46b4f0, 0xbc0ae14a, 0xbc6959f5, 0xbc92beb8, 0xbc97cd3d, 0xbc88a25f, 0xbc63791b, 0xbc405209, 0xbc3777b7, 0xbc49ad33, 0xbc6bcc3d, 0xbc871d74, 0xbc925058, 0xbc953c94, 0xbc919fae, 0xbc8b8e49, 0xbc8728e8, 0xbc86d01c, 0xbc8a81c6, 0xbc90630c, 0xbc95f791, 0xbc9958ac, 0xbc99e62c, 0xbc98429d, 0xbc95c526, 0xbc93bd92, 0xbc92e5c9, 0xbc93342a, 0xbc940c83, 0xbc94a56d, 0xbc946a3d, ];
    pub const EQ7_TAIL_R: [u32; 64] = [0xbf82f8b4, 0x3f3fdd9f, 0xbdbfb2e2, 0xbe24a6f4, 0xbe9b8636, 0xbe7abe5c, 0xbdea7dc4, 0x3cfee208, 0x3df8421f, 0x3e06d710, 0x3d9d1f57, 0xbb7712ad, 0xbd8b57d2, 0xbdba03ef, 0xbd90bdfa, 0xbcce61f7, 0x3caa99fc, 0x3d439836, 0x3d468458, 0x3ceaa5ca, 0x3abfad2c, 0xbca1cb6c, 0xbcdf843d, 0xbcacd5a8, 0xbbe89062, 0x3bdd603f, 0x3c6b1bc5, 0x3c5f9f68, 0x3bda2404, 0xbb1a311c, 0xbc16a00c, 0xbc3d3bcb, 0xbc1c9555, 0xbbaa0f4e, 0xba828aae, 0x3a9475e5, 0x3a250b81, 0xbaebe5bb, 0xbb9c43a2, 0xbbe41f95, 0xbbfbdb72, 0xbbe6685b, 0xbbb95496, 0xbb8f510e, 0xbb770ea0, 0xbb83089a, 0xbb9dcc5c, 0xbbbd1d05, 0xbbd37466, 0xbbda103e, 0xbbd25997, 0xbbc37443, 0xbbb5e183, 0xbbaf86f3, 0xbbb1ba40, 0xbbb9b58d, 0xbbc2b760, 0xbbc8837f, 0xbbc919f4, 0xbbc51436, 0xbbbece48, 0xbbb8fd71, 0xbbb571d5, 0xbbb4826c, ];
    pub const DELAY1_B0_L: [u32; 64] = [0xbf666666, 0xbf19999a, 0xbe99999a, 0x00000000, 0x3e99999a, 0x3f19999a, 0x3f666666, 0xbf333333, 0xbecccccd, 0xbdcccccd, 0x3e4ccccd, 0x3f000000, 0x3f4ccccd, 0xbf4ccccd, 0xbf000000, 0xbe4ccccd, 0x3dcccccd, 0x3ecccccd, 0x3f333333, 0xbf666666, 0xbf19999a, 0xbe99999a, 0x00000000, 0x3e99999a, 0x3f19999a, 0x3f666666, 0xbf333333, 0xbecccccd, 0xbdcccccd, 0x3e4ccccd, 0x3f000000, 0x3f4ccccd, 0xbf4ccccd, 0xbf000000, 0xbe4ccccd, 0x3dcccccd, 0x3ecccccd, 0x3f333333, 0xbf666666, 0xbf19999a, 0xbe99999a, 0x00000000, 0x3e99999a, 0x3f19999a, 0x3f666666, 0xbf333333, 0xbecccccd, 0xbdcccccd, 0x3e4ccccd, 0x3f000000, 0x3f4ccccd, 0xbf4ccccd, 0xbf000000, 0xbe4ccccd, 0x3dcccccd, 0x3ecccccd, 0x3f333333, 0xbf666666, 0xbf19999a, 0xbe99999a, 0x00000000, 0x3e99999a, 0x3f19999a, 0x3f666666, ];
    pub const DELAY1_B0_R: [u32; 64] = [0xbf400000, 0xbe000000, 0x3f000000, 0xbf000000, 0x3e000000, 0x3f400000, 0xbe800000, 0x3ec00000, 0xbf200000, 0x00000000, 0x3f200000, 0xbec00000, 0x3e800000, 0xbf400000, 0xbe000000, 0x3f000000, 0xbf000000, 0x3e000000, 0x3f400000, 0xbe800000, 0x3ec00000, 0xbf200000, 0x00000000, 0x3f200000, 0xbec00000, 0x3e800000, 0xbf400000, 0xbe000000, 0x3f000000, 0xbf000000, 0x3e000000, 0x3f400000, 0xbe800000, 0x3ec00000, 0xbf200000, 0x00000000, 0x3f200000, 0xbec00000, 0x3e800000, 0xbf400000, 0xbe000000, 0x3f000000, 0xbf000000, 0x3e000000, 0x3f400000, 0xbe800000, 0x3ec00000, 0xbf200000, 0x00000000, 0x3f200000, 0xbec00000, 0x3e800000, 0xbf400000, 0xbe000000, 0x3f000000, 0xbf000000, 0x3e000000, 0x3f400000, 0xbe800000, 0x3ec00000, 0xbf200000, 0x00000000, 0x3f200000, 0xbec00000, ];
    pub const DELAY1_B1_L: [u32; 64] = [0xbf333333, 0xbecccccd, 0xbdcccccd, 0x3e4ccccd, 0x3f000000, 0x3f4ccccd, 0xbf4ccccd, 0xbf000000, 0xbe4ccccd, 0x3dcccccd, 0x3ecccccd, 0x3f333333, 0xbf666666, 0xbf19999a, 0xbe99999a, 0x00000000, 0x3e99999a, 0x3f19999a, 0x3f666666, 0xbf333333, 0xbecccccd, 0xbdcccccd, 0x3e4ccccd, 0x3f000000, 0x3f4ccccd, 0xbf4ccccd, 0xbf000000, 0xbe4ccccd, 0x3dcccccd, 0x3ecccccd, 0x3f333333, 0xbf666666, 0xbf19999a, 0xbe99999a, 0x00000000, 0x3e99999a, 0x3f19999a, 0x3f666666, 0xbf333333, 0xbecccccd, 0xbdcccccd, 0x3e4ccccd, 0x3f000000, 0x3f4ccccd, 0xbf4ccccd, 0xbf000000, 0xbe4ccccd, 0x3dcccccd, 0x3ecccccd, 0x3f333333, 0xbf666666, 0xbf19999a, 0xbe99999a, 0x00000000, 0x3e99999a, 0x3f19999a, 0x3f666666, 0xbf333333, 0xbecccccd, 0xbdcccccd, 0x3e4ccccd, 0x3f000000, 0x3f4ccccd, 0xbf4ccccd, ];
    pub const DELAY1_B1_R: [u32; 64] = [0x3e800000, 0xbf400000, 0xbe000000, 0x3f000000, 0xbf000000, 0x3e000000, 0x3f400000, 0xbe800000, 0x3ec00000, 0xbf200000, 0x00000000, 0x3f200000, 0xbec00000, 0x3e800000, 0xbf400000, 0xbe000000, 0x3f000000, 0xbf000000, 0x3e000000, 0x3f400000, 0xbe800000, 0x3ec00000, 0xbf200000, 0x00000000, 0x3f200000, 0xbec00000, 0x3e800000, 0xbf400000, 0xbe000000, 0x3f000000, 0xbf000000, 0x3e000000, 0x3f400000, 0xbe800000, 0x3ec00000, 0xbf200000, 0x00000000, 0x3f200000, 0xbec00000, 0x3e800000, 0xbf400000, 0xbe000000, 0x3f000000, 0xbf000000, 0x3e000000, 0x3f400000, 0xbe800000, 0x3ec00000, 0xbf200000, 0x00000000, 0x3f200000, 0xbec00000, 0x3e800000, 0xbf400000, 0xbe000000, 0x3f000000, 0xbf000000, 0x3e000000, 0x3f400000, 0xbe800000, 0x3ec00000, 0xbf200000, 0x00000000, 0x3f200000, ];
    pub const DELAY1_B2_L: [u32; 64] = [0xbf000000, 0xbe4ccccd, 0x3dcccccd, 0x3ecccccd, 0x3f333333, 0xbf666666, 0xbf19999a, 0xbe99999a, 0x00000000, 0x3e99999a, 0x3f19999a, 0x3f666666, 0xbf333333, 0xbecccccd, 0xbdcccccd, 0x3e4ccccd, 0x3f000000, 0x3f4ccccd, 0xbf4ccccd, 0xbf000000, 0xbe4ccccd, 0x3dcccccd, 0x3ecccccd, 0x3f333333, 0xbf666666, 0xbf19999a, 0xbe99999a, 0x00000000, 0x3e99999a, 0x3f19999a, 0x3f666666, 0xbf333333, 0xbecccccd, 0xbdcccccd, 0x3e4ccccd, 0x3f000000, 0x3f4ccccd, 0xbf4ccccd, 0xbf000000, 0xbe4ccccd, 0x3dcccccd, 0x3ecccccd, 0x3f333333, 0xbf666666, 0xbf19999a, 0xbe99999a, 0x00000000, 0x3e99999a, 0x3f19999a, 0x3f666666, 0xbf333333, 0xbecccccd, 0xbdcccccd, 0x3e4ccccd, 0x3f000000, 0x3f4ccccd, 0xbf4ccccd, 0xbf000000, 0xbe4ccccd, 0x3dcccccd, 0x3ecccccd, 0x3f333333, 0xbf666666, 0xbf19999a, ];
    pub const DELAY1_B2_R: [u32; 64] = [0xbec00000, 0x3e800000, 0xbf400000, 0xbe000000, 0x3f000000, 0xbf000000, 0x3e000000, 0x3f400000, 0xbe800000, 0x3ec00000, 0xbf200000, 0x00000000, 0x3f200000, 0xbec00000, 0x3e800000, 0xbf400000, 0xbe000000, 0x3f000000, 0xbf000000, 0x3e000000, 0x3f400000, 0xbe800000, 0x3ec00000, 0xbf200000, 0x00000000, 0x3f200000, 0xbec00000, 0x3e800000, 0xbf400000, 0xbe000000, 0x3f000000, 0xbf000000, 0x3e000000, 0x3f400000, 0xbe800000, 0x3ec00000, 0xbf200000, 0x00000000, 0x3f200000, 0xbec00000, 0x3e800000, 0xbf400000, 0xbe000000, 0x3f000000, 0xbf000000, 0x3e000000, 0x3f400000, 0xbe800000, 0x3ec00000, 0xbf200000, 0x00000000, 0x3f200000, 0xbec00000, 0x3e800000, 0xbf400000, 0xbe000000, 0x3f000000, 0xbf000000, 0x3e000000, 0x3f400000, 0xbe800000, 0x3ec00000, 0xbf200000, 0x00000000, ];
    pub const DELAY1_P0_L: [u32; 32] = [0x3f4ccccd, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, ];
    pub const DELAY1_P0_R: [u32; 32] = [0x00000000, 0xbf19999a, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, ];
    pub const DELAY1_P1_L: [u32; 32] = [0x3f4ccccd, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, ];
    pub const DELAY1_P1_R: [u32; 32] = [0x00000000, 0xbf19999a, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, ];
    pub const DELAY1_PARAMS: [u32; 6] = [0x3dc80000, 0x3e480000, 0x3e960000, 0x3ec80000, 0x3e888889, 0x3f160000, ];

    fn to_f32(bits: &[u32]) -> Vec<f32> {
        bits.iter().map(|b| f32::from_bits(*b)).collect()
    }
    fn to_f64(bits: &[u64]) -> Vec<f64> {
        bits.iter().map(|b| f64::from_bits(*b)).collect()
    }
    fn bits(v: &[f32]) -> Vec<u32> {
        v.iter().map(|x| x.to_bits()).collect()
    }

    #[test]
    fn delphi_math_matches_the_cpp() {
        let xs = [-5.0, -1.0, -0.25, 0.0, 0.5, 1.0, 2.5, 10.0];
        let exp: Vec<f64> = xs.iter().map(|&x| dm::exp(x)).collect();
        assert_eq!(exp.iter().map(|v| v.to_bits()).collect::<Vec<_>>(), to_f64(&DMATH_EXP).iter().map(|v| v.to_bits()).collect::<Vec<_>>());
        let ln: Vec<f64> = xs.iter().map(|&x| dm::ln(if x < 0.0 { 0.25 } else { x })).collect();
        assert_eq!(ln, to_f64(&DMATH_LN));
        let sin: Vec<f64> = xs.iter().map(|&x| dm::sin(x)).collect();
        assert_eq!(sin, to_f64(&DMATH_SIN));
        let cos: Vec<f64> = xs.iter().map(|&x| dm::cos(x)).collect();
        assert_eq!(cos, to_f64(&DMATH_COS));
        let sinh: Vec<f64> = xs.iter().map(|&x| dm::sinh(x)).collect();
        assert_eq!(sinh, to_f64(&DMATH_SINH));
        let pow: Vec<f64> = xs.iter().map(|&x| dm::power(if x < 0.0 { 0.25 } else { x }, 1.7)).collect();
        assert_eq!(pow, to_f64(&DMATH_POW));
    }

    fn ramp(n: usize) -> (Vec<f32>, Vec<f32>) {
        let l = (0..n).map(|i| ((i * 13 % 17) as i32 - 8) as f32 / 9.0).collect();
        let r = (0..n).map(|i| ((i * 7 % 11) as i32 - 5) as f32 / 7.0).collect();
        (l, r)
    }

    #[test]
    fn center_matches_the_cpp() {
        let mut e = CenterEngine::default();
        e.prepare(48000);
        e.set(&CenterState { on: 1 });
        let (mut l, mut r) = ramp(32);
        e.process(&mut l, &mut r, 32);
        assert_eq!(bits(&l), to_f32(&CENTER_L).iter().map(|v| v.to_bits()).collect::<Vec<_>>());
        assert_eq!(bits(&r), to_f32(&CENTER_R).iter().map(|v| v.to_bits()).collect::<Vec<_>>());
    }

    #[test]
    fn bass_boost_matches_the_cpp() {
        let mut e = BassBoostEngine::default();
        e.prepare(44100);
        e.set(&BassBoostState { freq: 700, amount: 900 });
        let (mut l, mut r) = ramp(32);
        e.process(&mut l, &mut r, 32);
        assert_eq!(bits(&l), to_f32(&BASS_L).iter().map(|v| v.to_bits()).collect::<Vec<_>>());
        assert_eq!(bits(&r), to_f32(&BASS_R).iter().map(|v| v.to_bits()).collect::<Vec<_>>());
    }

    #[test]
    fn eq7_matches_the_cpp_including_the_tail() {
        let mut e = Eq7Engine::new();
        for (k, g) in [-1800, 900, 0, 450, -900, 1200, 1800].iter().enumerate() {
            e.set_band(k as i32, *g);
        }
        let (mut l, mut r) = ramp(32);
        e.process(&mut l, &mut r, 32);
        assert_eq!(bits(&l), to_f32(&EQ7_L).iter().map(|v| v.to_bits()).collect::<Vec<_>>());
        assert_eq!(bits(&r), to_f32(&EQ7_R).iter().map(|v| v.to_bits()).collect::<Vec<_>>());
        e.set_band(3, 0); // back to 0 dB: 48 calls of tail
        let (mut l, mut r) = (vec![0.0f32; 64], vec![0.0f32; 64]);
        e.process(&mut l, &mut r, 64);
        assert_eq!(bits(&l), to_f32(&EQ7_TAIL_L).iter().map(|v| v.to_bits()).collect::<Vec<_>>());
        assert_eq!(bits(&r), to_f32(&EQ7_TAIL_R).iter().map(|v| v.to_bits()).collect::<Vec<_>>());
    }

    #[test]
    fn delay1_normal_mode_matches_the_cpp() {
        let mut e = Delay1Engine::default();
        e.prepare(44100, 64);
        e.set_host_tempo(120.0);
        for (k, raw) in [400, 700, 800, 0, 3, 1].iter().enumerate() {
            e.set_param(k as i32, *raw);
        }
        for blk in 0..3 {
            let mut l: Vec<f32> = (0..64).map(|i| (((blk * 64 + i) * 3 % 19) as i32 - 9) as f32 / 10.0).collect();
            let mut r: Vec<f32> = (0..64).map(|i| (((blk * 64 + i) * 5 % 13) as i32 - 6) as f32 / 8.0).collect();
            e.process(&mut l, &mut r, 64);
            let (gl, gr) = match blk {
                0 => (&DELAY1_B0_L[..], &DELAY1_B0_R[..]),
                1 => (&DELAY1_B1_L[..], &DELAY1_B1_R[..]),
                _ => (&DELAY1_B2_L[..], &DELAY1_B2_R[..]),
            };
            assert_eq!(bits(&l), to_f32(gl).iter().map(|v| v.to_bits()).collect::<Vec<_>>(), "block {blk} L");
            assert_eq!(bits(&r), to_f32(gr).iter().map(|v| v.to_bits()).collect::<Vec<_>>(), "block {blk} R");
        }
    }

    #[test]
    fn delay1_ping_pong_with_glide_matches_the_cpp() {
        let mut e = Delay1Engine::default();
        e.prepare(48000, 32);
        e.set_host_tempo(140.0);
        for (k, raw) in [900, 512, 300, 600, 2, 2].iter().enumerate() {
            e.set_param(k as i32, *raw);
        }
        for blk in 0..2 {
            let mut l = vec![0.0f32; 32];
            let mut r = vec![0.0f32; 32];
            l[0] = 0.8;
            r[1] = -0.6;
            e.set_param(0, if blk == 0 { 900 } else { 200 });
            e.process(&mut l, &mut r, 32);
            let (gl, gr) = if blk == 0 { (&DELAY1_P0_L[..], &DELAY1_P0_R[..]) } else { (&DELAY1_P1_L[..], &DELAY1_P1_R[..]) };
            assert_eq!(bits(&l), to_f32(gl).iter().map(|v| v.to_bits()).collect::<Vec<_>>(), "block {blk} L");
            assert_eq!(bits(&r), to_f32(gr).iter().map(|v| v.to_bits()).collect::<Vec<_>>(), "block {blk} R");
        }
    }

    #[test]
    fn state_readers_and_param_mapping() {
        let mut d = vec![0u8; 4 + 4 * 6];
        d[0..4].copy_from_slice(&1i32.to_le_bytes());
        for (k, raw) in [100i32, 200, 300, 400, 5, 600].iter().enumerate() {
            d[4 + 4 * k..8 + 4 * k].copy_from_slice(&raw.to_le_bytes());
        }
        let s = parse_delay1(&d).unwrap();
        let mut p = [0.0f32; 6];
        to_params_delay1(&s, &mut p);
        assert_eq!(bits(&p), to_f32(&DELAY1_PARAMS).iter().map(|v| v.to_bits()).collect::<Vec<_>>());
        assert_eq!(delay1_from_params(&p).raw, [100, 200, 300, 400, 5, 600]);
        assert!(parse_delay1(&[0u8; 4]).is_none());
        assert!(parse_eq7(&[0u8; 8]).is_none());
    }

    #[test]
    fn value_texts_match_the_cpp() {
        let modes: Vec<i32> = [0, 100, 341, 512, 700, 1024].iter().map(|&r| phase_inverter_mode(r)).collect();
        assert_eq!(modes, vec![0, 0, 0, 1, 2, 2]);
        assert_eq!(eq7_param_text(0, 0.0), "-18.0 dB");
        assert_eq!(eq7_param_text(3, 0.75), "+9.0 dB");
        assert_eq!(eq7_param_text(6, 0.9), "+14.4 dB");
        assert_eq!(delay1_param_text(3, 0.0), "Host");
        assert_eq!(delay1_param_text(3, 0.5), "170 BPM");
        assert_eq!(delay1_param_text(4, 0.2), "4/16");
        assert_eq!(delay1_param_text(5, 0.9), "Ping-pong");
        assert_eq!(bass_boost_param_text(0, 0.5), "60 Hz");
        assert_eq!(bass_boost_param_text(1, 0.75), "75%");
    }
}

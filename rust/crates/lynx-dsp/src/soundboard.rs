//! Port of `src/core/Soundboard.h` - LYNX's resonant body.
//!
//! The input rings a bank of tuned modes laid out like one of seven objects (beam, marimba
//! bar, string, membrane, plate, pipe, tube). Clean-room from rendered impulse responses;
//! header-only DSP.

use std::f64::consts::PI;

pub const TYPE: usize = 0;
pub const QUALITY: usize = 1;
pub const TUNE: usize = 2;
pub const DECAY: usize = 3;
pub const MATERIAL: usize = 4;
pub const BRIGHTNESS: usize = 5;
pub const INHARMONICS: usize = 6;
pub const RADIUS: usize = 7;
pub const OPENING: usize = 8;
pub const RATIO: usize = 9;
pub const HIT: usize = 10;
pub const LISTEN_L: usize = 11;
pub const LISTEN_R: usize = 12;
pub const SPREAD: usize = 13;
pub const GAIN: usize = 14;
pub const BLEED: usize = 15;
pub const DRY_WET: usize = 16;
pub const WIDTH: usize = 17;
pub const FILTER_ON: usize = 18;
pub const FILTER_HZ: usize = 19;
pub const FILTER_WIDTH: usize = 20;
pub const COUNT: usize = 21;

pub const KINDS: usize = 7;
pub const MAX_MODES: usize = 160;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Beam,
    Marimba,
    String,
    Membrane,
    Plate,
    Pipe,
    Tube,
}

pub fn kind_of(v: f32) -> Kind {
    match ((v.clamp(0.0, 1.0) * 6.0).round() as i32).clamp(0, 6) {
        0 => Kind::Beam,
        1 => Kind::Marimba,
        2 => Kind::String,
        3 => Kind::Membrane,
        4 => Kind::Plate,
        5 => Kind::Pipe,
        _ => Kind::Tube,
    }
}
pub fn kind_value(k: Kind) -> f32 { k as i32 as f32 / 6.0 }
pub fn kind_name(k: Kind) -> &'static str {
    const NAMES: [&str; KINDS] = ["Beam", "Marimba", "String", "Membrane", "Plate", "Pipe", "Tube"];
    NAMES[k as usize]
}
pub fn quality_of(v: f32) -> i32 { ((v.clamp(0.0, 1.0) * 3.0).round() as i32).clamp(0, 3) }
pub fn quality_value(q: i32) -> f32 { q.clamp(0, 3) as f32 / 3.0 }
pub fn mode_count(q: i32) -> usize {
    const COUNTS: [usize; 4] = [4, 16, 31, 72];
    COUNTS[q.clamp(0, 3) as usize]
}
pub fn tune_hz(v: f32) -> f64 {
    const AT: [f64; 7] = [0.0, 0.125, 0.25, 0.375, 0.5, 0.75, 1.0];
    const HZ: [f64; 7] = [16.07, 32.6, 66.1, 132.9, 261.7, 1058.0, 4186.0];
    let x = v.clamp(0.0, 1.0) as f64;
    let mut k = 0;
    while k < 5 && x > AT[k + 1] {
        k += 1;
    }
    let f = (x - AT[k]) / (AT[k + 1] - AT[k]);
    (HZ[k].ln() + f * (HZ[k + 1].ln() - HZ[k].ln())).exp()
}
pub fn bipolar(v: f32) -> f64 { v.clamp(0.0, 1.0) as f64 * 2.0 - 1.0 }
pub fn bipolar_value(x: f64) -> f32 { ((x + 1.0) * 0.5).clamp(0.0, 1.0) as f32 }
pub fn filter_hz_of(v: f32) -> f64 { 50.0 * 360.0f64.powf(v.clamp(0.0, 1.0) as f64) }
pub fn filter_hz_value(hz: f64) -> f32 { ((hz.max(1.0) / 50.0).ln() / 360.0f64.ln()).clamp(0.0, 1.0) as f32 }
pub fn filter_octaves(v: f32) -> f64 { 0.5 + 8.5 * v.clamp(0.0, 1.0) as f64 }
pub fn filter_octaves_value(o: f64) -> f32 { ((o - 0.5) / 8.5).clamp(0.0, 1.0) as f32 }
pub fn gain_db(v: f32) -> f64 { 30.0 * v.clamp(0.0, 1.0) as f64 }
pub fn on(v: f32) -> bool { v >= 0.5 }

pub fn decay_seconds(d: f64) -> f64 {
    const AT: [f64; 5] = [0.0, 0.25, 0.5, 0.75, 1.0];
    const T60: [f64; 5] = [0.10, 0.20, 1.25, 7.0, 31.0];
    let x = d.clamp(0.0, 1.0);
    let mut k = 0;
    while k < 3 && x > AT[k + 1] {
        k += 1;
    }
    let f = (x - AT[k]) / (AT[k + 1] - AT[k]);
    (T60[k].ln() + f * (T60[k + 1].ln() - T60[k].ln())).exp()
}

pub fn material_rate(ratio: f64, m: f64) -> f64 {
    let r = ratio.max(1.0);
    let slope = if m < 0.0 { 0.04 - 0.96 * m } else { 0.04 - 0.61 * m };
    let first = if m > 0.0 { 8.9f64.powf(m) } else { 1.0 };
    first * r.powf(slope)
}

pub fn pipe_pitch(radius: f64, tube: bool) -> f64 {
    let r = radius.clamp(0.0, 1.0);
    if tube { 0.869 + 0.319 * r - 0.194 * r * r } else { 0.931 + 0.170 * r - 0.104 * r * r }
}
pub fn pipe_rolloff_db(k: f64) -> f64 { 30.0 * (1.0 - (-((k.max(1.0) - 1.0) / 18.0)).exp()) }

pub const KIND_GAIN_DB: [f64; KINDS] = [-16.5, -17.9, -16.8, -8.8, -15.4, -17.65, -15.3];

pub fn membrane_tune_db(hz: f64) -> f64 {
    const OCT: [f64; 7] = [-2.0, -1.0, 0.0, 1.0, 2.0, 4.0, 6.0];
    const DBS: [f64; 7] = [10.15, 5.43, 0.0, -5.37, -7.13, -10.6, -11.03];
    let x = (hz.max(1.0) / 66.1).log2().clamp(-2.0, 6.0);
    let mut k = 0;
    while k < 5 && x > OCT[k + 1] {
        k += 1;
    }
    DBS[k] + (DBS[k + 1] - DBS[k]) * (x - OCT[k]) / (OCT[k + 1] - OCT[k])
}

/// the mode ratios of an object (sorted, the first = 1), Inharmonics not applied
pub fn base_ratios(
    kind: Kind,
    ratio_param: f64,
    open_tube: bool,
    out: &mut [f64; MAX_MODES],
    index: &mut [(i32, i32); MAX_MODES],
) -> usize {
    let beam_ratio = |k: usize| {
        const BETA: [f64; 5] = [4.7300408, 7.8532046, 10.9956078, 14.1371655, 17.2787597];
        let b = if k < 5 { BETA[k] } else { (2.0 * k as f64 + 3.0) * 1.5707963267948966 };
        (b / BETA[0]) * (b / BETA[0])
    };
    match kind {
        Kind::Beam => {
            for n in 0..MAX_MODES {
                out[n] = beam_ratio(n);
                index[n] = (n as i32 + 1, 1);
            }
        }
        Kind::Marimba => {
            const FIRST: [f64; 4] = [1.0, 3.962, 10.673, 19.177];
            for n in 0..MAX_MODES {
                out[n] = if n < 4 { FIRST[n] } else { 2.0 * beam_ratio(n) };
                index[n] = (n as i32 + 1, 1);
            }
        }
        Kind::String => {
            for n in 0..MAX_MODES {
                out[n] = n as f64 + 1.0;
                index[n] = (n as i32 + 1, 1);
            }
        }
        Kind::Membrane | Kind::Plate => {
            let r = 1.0 / (1.0 + 7.0 * ratio_param.clamp(0.0, 1.0));
            let sq = kind == Kind::Plate;
            let mut all: Vec<(f64, (i32, i32))> = Vec::with_capacity(256);
            for m in 1..=16 {
                for j in 1..=16 {
                    let e = m as f64 * m as f64 + (r * j as f64) * (r * j as f64);
                    all.push((if sq { e } else { e.sqrt() }, (m, j)));
                }
            }
            all.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
            for n in 0..MAX_MODES {
                out[n] = all[n].0 / all[0].0;
                index[n] = all[n].1;
            }
        }
        Kind::Pipe => {
            for n in 0..MAX_MODES {
                out[n] = n as f64 + 1.0;
                index[n] = (n as i32 + 1, 1);
            }
        }
        Kind::Tube => {
            for n in 0..MAX_MODES {
                out[n] = if open_tube { 2.0 * (n as f64 + 1.0) } else { 2.0 * n as f64 + 1.0 };
                index[n] = (if open_tube { 2 * (n as i32 + 1) } else { 2 * n as i32 + 1 }, 1);
            }
        }
    }
    MAX_MODES
}

/// a double-precision complex number (the modes' poles and state)
#[derive(Clone, Copy, Debug, Default)]
struct Cd {
    re: f64,
    im: f64,
}

impl Cd {
    fn polar(r: f64, theta: f64) -> Self {
        Self { re: r * theta.cos(), im: r * theta.sin() }
    }
    fn mul(self, o: Self) -> Self {
        Self { re: self.re * o.re - self.im * o.im, im: self.re * o.im + self.im * o.re }
    }
    fn add_real(self, x: f64) -> Self {
        Self { re: self.re + x, im: self.im }
    }
}

#[derive(Clone, Copy, Debug)]
struct Biquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
}

impl Default for Biquad {
    fn default() -> Self {
        Self { b0: 1.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0 }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct State {
    s1: f64,
    s2: f64,
}

fn biquad(s: &mut State, c: &Biquad, x: f64) -> f64 {
    let y = c.b0 * x + s.s1;
    s.s1 = c.b1 * x - c.a1 * y + s.s2;
    s.s2 = c.b2 * x - c.a2 * y;
    y
}

#[derive(Clone)]
struct Bank {
    pole: [Cd; MAX_MODES],
    state: [Cd; MAX_MODES],
    weight: [f64; MAX_MODES],
}

impl Default for Bank {
    fn default() -> Self {
        Self {
            pole: [Cd::default(); MAX_MODES],
            state: [Cd::default(); MAX_MODES],
            weight: [0.0; MAX_MODES],
        }
    }
}

pub struct Engine {
    rate: f64,
    banks: [Bank; 2],
    modes: usize,
    last: [f32; COUNT],
    dirty: bool,
    out_gain: f64,
    bleed_gain: f64,
    dry_gain: f64,
    wet_gain: f64,
    width_amount: f64,
    use_filter: bool,
    bleed_c: Biquad,
    filter_c: Biquad,
    in_filter: [State; 2],
    bleed_filter: [State; 2],
    fade: i32,
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

impl Engine {
    pub fn new() -> Self {
        let mut e = Self {
            rate: 48000.0,
            banks: [Bank::default(), Bank::default()],
            modes: 0,
            last: [0.0; COUNT],
            dirty: true,
            out_gain: 0.05,
            bleed_gain: 0.0,
            dry_gain: 0.0,
            wet_gain: 1.0,
            width_amount: 1.0,
            use_filter: false,
            bleed_c: Biquad::default(),
            filter_c: Biquad::default(),
            in_filter: [State::default(); 2],
            bleed_filter: [State::default(); 2],
            fade: 0,
        };
        e.reset();
        e.dirty = true;
        e.fade = 0;
        e
    }

    pub fn prepare(&mut self, sample_rate: f64) {
        self.rate = if sample_rate > 0.0 { sample_rate } else { 48000.0 };
        self.reset();
        self.dirty = true;
        self.fade = 0;
    }

    pub fn reset(&mut self) {
        for b in &mut self.banks {
            for z in &mut b.state {
                *z = Cd::default();
            }
        }
        self.in_filter = [State::default(); 2];
        self.bleed_filter = [State::default(); 2];
    }

    pub fn process(&mut self, l: &mut [f32], r: &mut [f32], n: usize, p: &[f32; COUNT]) {
        if self.dirty || !self.same(p) {
            let structural = !self.dirty
                && (kind_of(p[TYPE]) != kind_of(self.last[TYPE])
                    || quality_of(p[QUALITY]) != quality_of(self.last[QUALITY])
                    || (p[OPENING] < 0.5) != (self.last[OPENING] < 0.5));
            if structural && self.fade <= 0 {
                self.fade = self.fade_length();
            }
            if self.fade <= 0 {
                self.design(p);
            }
        }
        for i in 0..n {
            let mut fade_gain = 1.0;
            if self.fade > 0 {
                let len = self.fade_length();
                if self.fade > len / 2 {
                    fade_gain = (self.fade - len / 2) as f64 / (len / 2) as f64;
                } else {
                    if self.fade == len / 2 {
                        self.reset();
                        self.design(p);
                    }
                    fade_gain = 1.0 - self.fade as f64 / (len / 2) as f64;
                }
                self.fade -= 1;
            }
            let mut wet = [0.0f64; 2];
            let mut dry = [0.0f64; 2];
            for ch in 0..2 {
                let io = if ch == 0 { &mut *l } else { &mut *r };
                dry[ch] = io[i] as f64;
                let mut x = dry[ch];
                if self.use_filter {
                    x = biquad(&mut self.in_filter[ch], &self.filter_c, x);
                }
                let bank = &mut self.banks[ch];
                let mut acc = 0.0;
                for k in 0..self.modes {
                    let z = bank.pole[k].mul(bank.state[k]).add_real(x);
                    bank.state[k] = z;
                    acc += bank.weight[k] * z.im;
                }
                wet[ch] = acc * self.out_gain * fade_gain;
                if self.bleed_gain > 0.0 {
                    wet[ch] += self.bleed_gain * biquad(&mut self.bleed_filter[ch], &self.bleed_c, dry[ch]);
                }
            }
            let mid = 0.5 * (wet[0] + wet[1]);
            let side = 0.5 * (wet[0] - wet[1]) * self.width_amount;
            for ch in 0..2 {
                let io = if ch == 0 { &mut *l } else { &mut *r };
                let mut y = (if ch == 0 { mid + side } else { mid - side }) * self.wet_gain + dry[ch] * self.dry_gain;
                let a = y.abs();
                if a > 0.891 {
                    y = (0.891 + 0.109 * ((a - 0.891) / 0.109).tanh()).copysign(y);
                }
                io[i] = y as f32;
            }
        }
    }

    fn fade_length(&self) -> i32 { 2 * (((0.005 * self.rate) as i32).max(8)) }

    fn same(&self, p: &[f32; COUNT]) -> bool {
        (0..COUNT).all(|k| p[k] == self.last[k])
    }

    fn design(&mut self, p: &[f32; COUNT]) {
        self.dirty = false;
        self.last = *p;
        let kind = kind_of(p[TYPE]);
        let inh = bipolar(p[INHARMONICS]);
        let mut ratios = [0.0f64; MAX_MODES];
        let mut index = [(0i32, 0i32); MAX_MODES];
        base_ratios(kind, p[RATIO] as f64, p[OPENING] < 0.5, &mut ratios, &mut index);
        let tube_like = kind == Kind::Pipe || kind == Kind::Tube;
        let f1 = tune_hz(p[TUNE]) * if tube_like { pipe_pitch(p[RADIUS] as f64, kind == Kind::Tube) } else { 1.0 };
        let t60 = decay_seconds(p[DECAY] as f64) * if kind == Kind::Pipe { 2.0 } else { 1.0 };
        let m = bipolar(p[MATERIAL]);
        let b = bipolar(p[BRIGHTNESS]);
        let sp = bipolar(p[SPREAD]);
        let shift = [2.0f64.powf(sp / 12.0), 2.0f64.powf(-sp / 12.0)];
        let hit_pos = 0.5 + 0.225 * p[HIT].clamp(0.0, 1.0) as f64;
        let listen_pos = [
            0.5 + 0.225 * p[LISTEN_L].clamp(0.0, 1.0) as f64,
            0.5 + 0.225 * p[LISTEN_R].clamp(0.0, 1.0) as f64,
        ];
        let wanted = if tube_like && quality_of(p[QUALITY]) == 3 { MAX_MODES } else { mode_count(quality_of(p[QUALITY])) };
        let rad = p[RADIUS].clamp(0.0, 1.0) as f64;
        self.modes = 0;
        let mut energy = [0.0f64; 2];
        for k in 0..wanted {
            let rk = ratios[k].powf(1.0 + inh);
            let (mi, ni) = index[k];
            let mut shape = [0.0f64; 2];
            for ch in 0..2 {
                let (s, rf);
                if !tube_like {
                    let mut ss = (mi as f64 * PI * hit_pos).sin().abs() * (mi as f64 * PI * listen_pos[ch]).sin().abs();
                    if kind == Kind::Membrane || kind == Kind::Plate {
                        ss *= (ni as f64 * PI * hit_pos).sin().abs() * (ni as f64 * PI * listen_pos[ch]).sin().abs();
                    }
                    s = ss;
                    rf = ss;
                } else {
                    let mut ss = 10.0f64.powf(-pipe_rolloff_db(mi as f64) * (1.0 - rad) / 0.5 / 20.0);
                    if kind == Kind::Pipe && mi == 1 {
                        ss *= (2.0 * (1.0 - rad)).clamp(0.0, 1.0);
                    }
                    s = ss;
                    rf = 10.0f64.powf(-pipe_rolloff_db(mi as f64) * (1.5 - rad) / 2.0 / 0.5 / 20.0);
                }
                let tilt = rk.max(1.0e-3).powf(b);
                shape[ch] = s * tilt;
                let e = rf * if b < 0.0 { tilt } else { tilt.sqrt() };
                if f1 * rk < 0.45 * self.rate {
                    energy[ch] += e * e;
                }
            }
            let mut any = false;
            for ch in 0..2 {
                let hz = f1 * rk * shift[ch];
                let bank = &mut self.banks[ch];
                if hz >= 0.45 * self.rate || hz <= 1.0 {
                    bank.pole[self.modes] = Cd::default();
                    bank.weight[self.modes] = 0.0;
                    continue;
                }
                any = true;
                let t = t60 / material_rate(rk, m);
                let radius_pole = (-6.907755278982137 / (t.max(0.002) * self.rate)).exp();
                bank.pole[self.modes] = Cd::polar(radius_pole, 2.0 * PI * hz / self.rate);
                bank.weight[self.modes] = shape[ch];
            }
            if any {
                self.modes += 1;
            }
        }
        for ch in 0..2 {
            let norm = if energy[ch] > 1.0e-12 { 1.0 / energy[ch].sqrt() } else { 0.0 };
            for k in 0..self.modes {
                self.banks[ch].weight[k] *= norm;
            }
        }
        let open_db = if tube_like { 10.0 * (1.0 - p[OPENING].clamp(0.0, 1.0) as f64) } else { 0.0 };
        self.out_gain = 0.05
            * 10.0f64.powf(
                (KIND_GAIN_DB[kind as usize]
                    + if kind == Kind::Membrane { membrane_tune_db(f1) } else { 0.0 }
                    + open_db
                    + gain_db(p[GAIN]))
                    / 20.0,
            );
        let bl = p[BLEED].clamp(0.0, 1.0) as f64;
        self.bleed_gain = if bl > 0.0 { 10.0f64.powf((-35.0 + 40.0 * (bl - 1.0)) / 20.0) } else { 0.0 };
        self.bleed_c = self.high_pass(4000.0, 2.0);
        let w = p[DRY_WET].clamp(0.0, 1.0) as f64;
        self.dry_gain = (1.0 - w).powf(0.236);
        self.wet_gain = w.powf(0.191);
        self.width_amount = p[WIDTH].clamp(0.0, 1.0) as f64;
        self.use_filter = on(p[FILTER_ON]);
        self.filter_c = self.band_pass(filter_hz_of(p[FILTER_HZ]), filter_octaves(p[FILTER_WIDTH]));
    }

    fn high_pass(&self, hz: f64, q: f64) -> Biquad {
        let w0 = 2.0 * PI * hz.min(0.45 * self.rate) / self.rate;
        let c = w0.cos();
        let al = w0.sin() / (2.0 * q);
        let a0 = 1.0 + al;
        Biquad {
            b0: (1.0 + c) / 2.0 / a0,
            b1: -(1.0 + c) / a0,
            b2: (1.0 + c) / 2.0 / a0,
            a1: -2.0 * c / a0,
            a2: (1.0 - al) / a0,
        }
    }

    fn band_pass(&self, hz: f64, octaves: f64) -> Biquad {
        let w0 = 2.0 * PI * hz.min(0.45 * self.rate) / self.rate;
        let sn = w0.sin();
        let cs = w0.cos();
        let al = sn * (0.34657359027997264 * octaves * w0 / sn.max(1.0e-9)).sinh();
        let a0 = 1.0 + al;
        Biquad {
            b0: al / a0,
            b1: 0.0,
            b2: -al / a0,
            a1: -2.0 * cs / a0,
            a2: (1.0 - al) / a0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knob_laws_and_modes() {
        assert_eq!(kind_of(0.0), Kind::Beam);
        assert_eq!(kind_of(1.0), Kind::Tube);
        for k in 0..KINDS {
            let kind = kind_of(kind_value(kind_of(k as f32 / 6.0)));
            assert_eq!(kind as usize, k);
        }
        assert_eq!(mode_count(0), 4);
        assert_eq!(mode_count(3), 72);
        assert!((tune_hz(0.5) - 261.7).abs() < 1e-6);
        assert!((decay_seconds(0.5) - 1.25).abs() < 1e-12);
        assert!((bipolar_value(bipolar(0.3)) - 0.3).abs() < 1e-6);
    }

    #[test]
    fn mode_ratios_are_sorted_and_start_at_one() {
        let mut out = [0.0f64; MAX_MODES];
        let mut idx = [(0i32, 0i32); MAX_MODES];
        for kind in [Kind::Beam, Kind::Marimba, Kind::String, Kind::Membrane, Kind::Plate, Kind::Pipe, Kind::Tube] {
            base_ratios(kind, 0.5, false, &mut out, &mut idx);
            assert!((out[0] - 1.0).abs() < 1e-12, "{kind:?}");
            assert!(out.windows(2).all(|w| w[0] <= w[1] + 1e-12), "{kind:?}");
        }
    }

    #[test]
    fn engine_rings_and_is_finite() {
        let mut e = Engine::new();
        e.prepare(48000.0);
        let mut p = [0.0f32; COUNT];
        p[TYPE] = 0.5;
        p[QUALITY] = 1.0;
        p[GAIN] = 0.5;
        p[DRY_WET] = 1.0;
        let n = 8192;
        let mut l = vec![0.0f32; n];
        let mut r = vec![0.0f32; n];
        l[10] = 0.8;
        e.process(&mut l, &mut r, n, &p);
        assert!(l.iter().chain(r.iter()).all(|v| v.is_finite()));
        assert!(l.iter().any(|v| v.abs() > 1e-5));
        // Width 0 sums the banks: a left-only input still reaches both channels through the mid signal
        assert!(r.iter().any(|v| v.abs() > 1e-6));
    }
}

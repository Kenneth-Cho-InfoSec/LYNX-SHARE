//! Port of `src/core/SpaceVerb.h`: LuxeVerb's "Space" engine (round tp172b), an algorithmic room for
//! the Pro-R role.
//!
//! Built from public literature only: a 16-line feedback delay network with a Hadamard matrix and
//! per-line absorption filters set from the wanted decay time per band (Jot & Chaigne 1991; Jot
//! 1992), input all-pass diffusion (Schroeder 1962; Dattorro 1997 for the plate), a tapped
//! early-reflection stage (Moorer 1979) and delay-line modulation. Its controls are perceptual and
//! their curves were matched black-box to the reference's measured impulse responses.
//!
//! Header-only in the C++: allocation happens in prepare(); process() is real-time safe.

use std::f64::consts::PI;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Modern,
    Vintage,
    Plate,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub style: Style,
    /// mid-band RT60 at 100 % decay rate (the "Space")
    pub decay_sec: f64,
    /// decay-rate multiplier (0.25 … 4)
    pub rate: f64,
    /// 0 near … 1 far
    pub distance: f64,
    /// −1 … +1: tilt of the reverb's colour
    pub brightness: f64,
    /// 0 … 1: modulation of the tail
    pub character: f64,
    /// −1 … +1: level of the late body against the early field
    pub thickness: f64,
    /// 0 mono … 1 full
    pub width: f64,
    pub predelay_ms: f64,
    pub mix: f64,
    pub low_mult: f64,
    pub low_hz: f64,
    pub high_mult: f64,
    pub high_hz: f64,
    /// round 190it: ducking, 0 … 1
    pub ducking: f64,
    /// round 190kw: 0 = tp172b / 190it, 1 = the Pro-R 2 laws
    pub revision: i32,
    pub space_knob: f64,
    pub width_raw: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            style: Style::Modern,
            decay_sec: 2.5,
            rate: 1.0,
            distance: 0.5,
            brightness: 0.0,
            character: 0.3,
            thickness: 0.0,
            width: 1.0,
            predelay_ms: 0.0,
            mix: 0.3,
            low_mult: 1.0,
            low_hz: 200.0,
            high_mult: 1.0,
            high_hz: 4000.0,
            ducking: 0.0,
            revision: 0,
            space_knob: 0.5,
            width_raw: 0.7,
        }
    }
}

const LINES: usize = 16;

// line lengths in ms at size 1 (mutually prime once in samples; spread 1 : 2.9)
const LINE_MS: [f64; LINES] =
    [29.7, 33.1, 37.3, 41.1, 43.7, 47.9, 53.3, 57.1, 61.7, 66.1, 69.9, 73.7, 77.9, 81.1, 84.7, 87.7];

#[derive(Clone, Copy)]
struct Tap {
    ms: f64,
    gain: f64,
}

const ER_MODERN: [Tap; 12] = [
    Tap { ms: 1.65, gain: 0.9 },
    Tap { ms: 2.31, gain: 0.8 },
    Tap { ms: 4.31, gain: 0.7 },
    Tap { ms: 4.67, gain: 0.6 },
    Tap { ms: 5.83, gain: 0.55 },
    Tap { ms: 7.71, gain: 0.5 },
    Tap { ms: 9.9, gain: 0.45 },
    Tap { ms: 12.7, gain: 0.4 },
    Tap { ms: 15.3, gain: 0.35 },
    Tap { ms: 19.1, gain: 0.3 },
    Tap { ms: 23.9, gain: 0.25 },
    Tap { ms: 29.3, gain: 0.2 },
];
const ER_VINTAGE: [Tap; 12] = [
    Tap { ms: 0.6, gain: 0.7 },
    Tap { ms: 1.2, gain: 0.65 },
    Tap { ms: 1.7, gain: 0.6 },
    Tap { ms: 2.1, gain: 0.55 },
    Tap { ms: 2.7, gain: 0.5 },
    Tap { ms: 3.1, gain: 0.48 },
    Tap { ms: 3.5, gain: 0.45 },
    Tap { ms: 4.0, gain: 0.42 },
    Tap { ms: 5.3, gain: 0.38 },
    Tap { ms: 6.9, gain: 0.33 },
    Tap { ms: 8.8, gain: 0.28 },
    Tap { ms: 11.2, gain: 0.24 },
];
const ER_PLATE: [Tap; 12] = [
    Tap { ms: 0.02, gain: 0.6 },
    Tap { ms: 0.08, gain: 0.55 },
    Tap { ms: 1.4, gain: 0.5 },
    Tap { ms: 1.46, gain: 0.48 },
    Tap { ms: 1.6, gain: 0.45 },
    Tap { ms: 1.67, gain: 0.42 },
    Tap { ms: 2.77, gain: 0.4 },
    Tap { ms: 2.83, gain: 0.38 },
    Tap { ms: 3.9, gain: 0.34 },
    Tap { ms: 4.6, gain: 0.3 },
    Tap { ms: 5.7, gain: 0.26 },
    Tap { ms: 6.8, gain: 0.22 },
];

// round 190lp (revision 1): the fixed early taps measured on Pro-R 2 impulse captures
#[derive(Clone, Copy)]
struct ETap {
    ms: f64,
    sign: f64,
    db: f64,
}

const TAPS_L: [ETap; 43] = [
    ETap { ms: 6.6667, sign: 1.0, db: -7.42 }, ETap { ms: 8.9583, sign: 1.0, db: -21.57 },
    ETap { ms: 11.3125, sign: -1.0, db: -6.84 }, ETap { ms: 14.3542, sign: -1.0, db: -30.47 },
    ETap { ms: 14.6042, sign: -1.0, db: -33.94 }, ETap { ms: 18.1250, sign: 1.0, db: -13.03 },
    ETap { ms: 18.3333, sign: -1.0, db: -4.82 }, ETap { ms: 20.6875, sign: 1.0, db: -21.99 },
    ETap { ms: 20.8958, sign: 1.0, db: -22.71 }, ETap { ms: 22.8125, sign: -1.0, db: -25.89 },
    ETap { ms: 23.6042, sign: 1.0, db: -23.57 }, ETap { ms: 25.4167, sign: -1.0, db: -49.54 },
    ETap { ms: 28.4375, sign: 1.0, db: -9.79 }, ETap { ms: 28.5000, sign: -1.0, db: -20.33 },
    ETap { ms: 32.2500, sign: -1.0, db: -25.04 }, ETap { ms: 34.3542, sign: 1.0, db: -16.18 },
    ETap { ms: 36.5208, sign: -1.0, db: -24.59 }, ETap { ms: 38.3542, sign: -1.0, db: -19.64 },
    ETap { ms: 39.8333, sign: -1.0, db: -25.38 }, ETap { ms: 40.7500, sign: 1.0, db: -28.31 },
    ETap { ms: 42.8542, sign: 1.0, db: -21.84 }, ETap { ms: 43.8333, sign: -1.0, db: -20.01 },
    ETap { ms: 46.1667, sign: 1.0, db: -21.26 }, ETap { ms: 46.5625, sign: -1.0, db: -18.96 },
    ETap { ms: 48.2083, sign: 1.0, db: -20.26 }, ETap { ms: 49.0833, sign: -1.0, db: -28.68 },
    ETap { ms: 50.9583, sign: -1.0, db: -26.50 }, ETap { ms: 55.4792, sign: -1.0, db: -19.45 },
    ETap { ms: 61.8750, sign: 1.0, db: -28.77 }, ETap { ms: 64.8750, sign: 1.0, db: -20.17 },
    ETap { ms: 66.7292, sign: 1.0, db: -22.45 }, ETap { ms: 68.8958, sign: -1.0, db: -21.91 },
    ETap { ms: 70.4167, sign: -1.0, db: -30.99 }, ETap { ms: 72.3542, sign: 1.0, db: -20.53 },
    ETap { ms: 74.2292, sign: 1.0, db: -24.31 }, ETap { ms: 78.8125, sign: -1.0, db: -18.96 },
    ETap { ms: 82.8958, sign: -1.0, db: -21.41 }, ETap { ms: 83.7708, sign: 1.0, db: -21.14 },
    ETap { ms: 87.5417, sign: 1.0, db: -19.92 }, ETap { ms: 89.5625, sign: 1.0, db: -20.57 },
    ETap { ms: 94.5625, sign: 1.0, db: -22.86 }, ETap { ms: 96.2708, sign: 1.0, db: -22.57 },
    ETap { ms: 102.9792, sign: 1.0, db: -22.00 },
];

const TAPS_R: [ETap; 36] = [
    ETap { ms: 8.2917, sign: 1.0, db: -6.74 }, ETap { ms: 10.9583, sign: -1.0, db: -29.36 },
    ETap { ms: 12.4792, sign: 1.0, db: -8.33 }, ETap { ms: 15.8958, sign: 1.0, db: -22.94 },
    ETap { ms: 16.1458, sign: 1.0, db: -26.47 }, ETap { ms: 18.7917, sign: 1.0, db: -19.74 },
    ETap { ms: 21.0417, sign: -1.0, db: -10.18 }, ETap { ms: 21.1250, sign: -1.0, db: -10.19 },
    ETap { ms: 24.8125, sign: -1.0, db: -18.48 }, ETap { ms: 25.6042, sign: 1.0, db: -21.99 },
    ETap { ms: 30.6875, sign: 1.0, db: -21.56 }, ETap { ms: 32.3958, sign: -1.0, db: -7.87 },
    ETap { ms: 32.8542, sign: -1.0, db: -25.07 }, ETap { ms: 36.4583, sign: 1.0, db: -17.50 },
    ETap { ms: 36.5625, sign: 1.0, db: -16.46 }, ETap { ms: 39.3750, sign: 1.0, db: -26.13 },
    ETap { ms: 39.8958, sign: -1.0, db: -29.72 }, ETap { ms: 44.3958, sign: 1.0, db: -29.60 },
    ETap { ms: 47.7083, sign: 1.0, db: -19.12 }, ETap { ms: 55.3333, sign: 1.0, db: -18.88 },
    ETap { ms: 56.6250, sign: 1.0, db: -20.94 }, ETap { ms: 57.7917, sign: 1.0, db: -22.99 },
    ETap { ms: 58.9167, sign: 1.0, db: -21.96 }, ETap { ms: 62.5625, sign: -1.0, db: -24.64 },
    ETap { ms: 67.6250, sign: -1.0, db: -19.09 }, ETap { ms: 68.9792, sign: 1.0, db: -21.98 },
    ETap { ms: 72.3125, sign: -1.0, db: -21.32 }, ETap { ms: 75.6250, sign: 1.0, db: -22.49 },
    ETap { ms: 82.3958, sign: -1.0, db: -26.66 }, ETap { ms: 84.4375, sign: 1.0, db: -22.66 },
    ETap { ms: 89.1042, sign: -1.0, db: -23.82 }, ETap { ms: 89.6667, sign: -1.0, db: -23.27 },
    ETap { ms: 95.5000, sign: 1.0, db: -22.36 }, ETap { ms: 95.8333, sign: -1.0, db: -22.55 },
    ETap { ms: 97.9792, sign: 1.0, db: -30.23 }, ETap { ms: 104.8958, sign: -1.0, db: -22.83 },
];

#[derive(Clone, Copy)]
struct StyleDef {
    base_predelay_ms: f64,
    size_min: f64,
    size_max: f64,
    diffusers: i32,
    diffuser_gain: f64,
    lf_half: f64,
    hf_slope: f64,
    mod_depth_ms: f64,
    mod_hz: f64,
    er_level: f64,
    late_level: f64,
    rt_scale: f64,
    wet_db: f64,
    tone_db: f64,
    lp_hz: f64,
}

const STYLE_DEFS: [StyleDef; 3] = [
    // Modern: clean, slowly building
    StyleDef { base_predelay_ms: 5.05, size_min: 0.55, size_max: 1.35, diffusers: 2, diffuser_gain: 0.55, lf_half: 0.25, hf_slope: 0.045, mod_depth_ms: 0.12, mod_hz: 0.9, er_level: 0.55, late_level: 1.0, rt_scale: 1.07, wet_db: 1.9, tone_db: -7.0, lp_hz: 14000.0 },
    // Vintage: denser early field, dark long tails
    StyleDef { base_predelay_ms: 13.1, size_min: 0.45, size_max: 1.10, diffusers: 3, diffuser_gain: 0.60, lf_half: 0.80, hf_slope: 0.085, mod_depth_ms: 0.08, mod_hz: 0.7, er_level: 0.85, late_level: 1.0, rt_scale: 0.95, wet_db: 3.4, tone_db: -4.0, lp_hz: 9000.0 },
    // Plate: dense at once, long low end
    StyleDef { base_predelay_ms: 0.1, size_min: 0.35, size_max: 0.85, diffusers: 4, diffuser_gain: 0.70, lf_half: 0.95, hf_slope: 0.045, mod_depth_ms: 0.02, mod_hz: 1.1, er_level: 0.35, late_level: 1.0, rt_scale: 1.12, wet_db: -0.3, tone_db: -3.0, lp_hz: 10000.0 },
];

fn clamp01(v: f64) -> f64 {
    v.clamp(0.0, 1.0)
}

#[derive(Clone, Copy, Debug, Default)]
struct Shelf {
    b0: f64,
    b1: f64,
    a1: f64,
    z: f64,
}

impl Shelf {
    fn new() -> Self {
        Self { b0: 1.0, b1: 0.0, a1: 0.0, z: 0.0 }
    }
    // low shelf H(s) = (s + g·w) / (s + w): gain g at DC, 1 at the top
    fn set_low(&mut self, g: f64, fc: f64, sr: f64) {
        let k = (PI * fc.min(sr * 0.45) / sr).tan();
        self.b0 = (1.0 + g * k) / (1.0 + k);
        self.b1 = (g * k - 1.0) / (1.0 + k);
        self.a1 = (k - 1.0) / (1.0 + k);
    }
    // high shelf H(s) = (g·s + w) / (s + w): gain 1 at DC, g at the top
    fn set_high(&mut self, g: f64, fc: f64, sr: f64) {
        let k = (PI * fc.min(sr * 0.45) / sr).tan();
        self.b0 = (g + k) / (1.0 + k);
        self.b1 = (k - g) / (1.0 + k);
        self.a1 = (k - 1.0) / (1.0 + k);
    }
    fn run(&mut self, x: f64) -> f64 {
        let y = self.b0 * x + self.z;
        self.z = self.b1 * x - self.a1 * y;
        y
    }
    fn clear(&mut self) {
        self.z = 0.0;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BqKind {
    LowPass,
    LowShelf,
    HighShelf,
    Peak,
}

#[derive(Clone, Copy, Debug)]
struct Bq {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    z1: f64,
    z2: f64,
}

impl Default for Bq {
    fn default() -> Self {
        Self { b0: 1.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0, z1: 0.0, z2: 0.0 }
    }
}

impl Bq {
    fn set(&mut self, kind: BqKind, fc: f64, q: f64, db: f64, sr: f64) {
        let w = 2.0 * PI * fc.clamp(10.0, sr * 0.49) / sr;
        let cw = w.cos();
        let sw = w.sin();
        let al = sw / (2.0 * q.max(0.05));
        let a = 10.0f64.powf(db / 40.0);
        let sa = 2.0 * a.sqrt() * al;
        let (c0, c1, c2, d0, d1, d2);
        match kind {
            BqKind::LowPass => {
                c0 = (1.0 - cw) / 2.0;
                c2 = c0;
                c1 = 1.0 - cw;
                d0 = 1.0 + al;
                d1 = -2.0 * cw;
                d2 = 1.0 - al;
            }
            BqKind::Peak => {
                c0 = 1.0 + al * a;
                c1 = -2.0 * cw;
                d1 = c1;
                c2 = 1.0 - al * a;
                d0 = 1.0 + al / a;
                d2 = 1.0 - al / a;
            }
            BqKind::LowShelf => {
                c0 = a * ((a + 1.0) - (a - 1.0) * cw + sa);
                c1 = 2.0 * a * ((a - 1.0) - (a + 1.0) * cw);
                c2 = a * ((a + 1.0) - (a - 1.0) * cw - sa);
                d0 = (a + 1.0) + (a - 1.0) * cw + sa;
                d1 = -2.0 * ((a - 1.0) + (a + 1.0) * cw);
                d2 = (a + 1.0) + (a - 1.0) * cw - sa;
            }
            BqKind::HighShelf => {
                c0 = a * ((a + 1.0) + (a - 1.0) * cw + sa);
                c1 = -2.0 * a * ((a - 1.0) + (a + 1.0) * cw);
                c2 = a * ((a + 1.0) + (a - 1.0) * cw - sa);
                d0 = (a + 1.0) - (a - 1.0) * cw + sa;
                d1 = 2.0 * ((a - 1.0) - (a + 1.0) * cw);
                d2 = (a + 1.0) - (a - 1.0) * cw - sa;
            }
        }
        self.b0 = c0 / d0;
        self.b1 = c1 / d0;
        self.b2 = c2 / d0;
        self.a1 = d1 / d0;
        self.a2 = d2 / d0;
    }
    fn run(&mut self, x: f64) -> f64 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
    fn clear(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }
}

#[derive(Clone, Debug, Default)]
struct Delay {
    buf: Vec<f32>,
    pos: usize,
    mask: usize,
}

impl Delay {
    fn new() -> Self {
        Self::default()
    }
    fn allocate(&mut self, max_samples: usize) {
        let mut n = 1usize;
        while n < max_samples + 4 {
            n <<= 1;
        }
        self.buf = vec![0.0; n];
        self.mask = n - 1;
        self.pos = 0;
    }
    fn push(&mut self, x: f64) {
        self.buf[self.pos] = x as f32;
        self.pos = (self.pos + 1) & self.mask;
    }
    // 1 = the last pushed sample
    fn read(&self, samples_back: f64) -> f64 {
        let rp = self.pos as f64 - samples_back;
        let fl = rp.floor();
        let i = fl as i64;
        let fr = rp - fl;
        // 4-point Hermite: a linear read would low-pass the tail a little on every pass round the loop
        let at = |back: i64| self.buf[(i.wrapping_add(back) as usize) & self.mask] as f64;
        let xm = at(-1);
        let x0 = at(0);
        let x1 = at(1);
        let x2 = at(2);
        let c1 = 0.5 * (x1 - xm);
        let c2 = xm - 2.5 * x0 + 2.0 * x1 - 0.5 * x2;
        let c3 = 0.5 * (x2 - xm) + 1.5 * (x0 - x1);
        ((c3 * fr + c2) * fr + c1) * fr + x0
    }
    fn tap(&self, samples_back: usize) -> f64 {
        self.buf[self.pos.wrapping_sub(samples_back) & self.mask] as f64
    }
    fn clear(&mut self) {
        self.buf.fill(0.0);
    }
}

#[derive(Clone, Debug)]
struct Allpass {
    d: Delay,
    len: usize,
    g: f64,
}

impl Allpass {
    fn new() -> Self {
        Self { d: Delay::new(), len: 1, g: 0.6 }
    }
    fn run(&mut self, x: f64) -> f64 {
        let v = self.d.tap(self.len);
        let w = x + self.g * v;
        self.d.push(w);
        v - self.g * w
    }
}

/// The decay time per band the network is set to (also what the editor's decay display draws).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BandDecay {
    pub low: f64,
    pub mid: f64,
    pub high: f64,
}

pub fn band_decay(s: &Settings) -> BandDecay {
    let st = STYLE_DEFS[s.style as usize];
    // measured: the plate never rings shorter than ~0.7 s
    let mid = (s.decay_sec * s.rate * st.rt_scale).clamp(if s.style == Style::Plate { 0.7 } else { 0.1 }, 60.0);
    // measured: longer decays grow a longer low end (plate most) and lose top (vintage most)
    let lf = 1.0 + (mid - 1.0).max(0.0) * st.lf_half * 0.15;
    // a dark setting also shortens the top
    let dark = (-s.brightness.clamp(-1.0, 0.0)).max(0.0);
    let hf = ((1.0 - (mid - 0.5).max(0.0) * st.hf_slope) * (1.0 - 0.25 * dark)).clamp(0.3, 1.0);
    BandDecay { low: mid * lf * s.low_mult, mid, high: mid * hf * s.high_mult }
}

struct Fit1 {
    late: f64,
    late_exp: f64,
    late_s: f64,
    late_s2: f64,
    late_sr: f64,
    late_r: f64,
    late_d: f64,
    late_d2: f64,
    late_ch: f64,
    two: f64,
    two_s: f64,
    two_d: f64,
    two_d2: f64,
    early: f64,
    early_s: f64,
    early_d: f64,
    early_d2: f64,
    early_decay: f64,
    er: f64,
    er_s: f64,
    er_d: f64,
    er_d2: f64,
    tap_s: f64,
    tap_r: f64,
    tap_d: f64,
    tap_t: f64,
    tap_main_d: f64,
    tap_main_ch: f64,
    tap_far0: f64,
    tap_far1: f64,
    tap_trim: f64,
    tap_hi_ch0: f64,
    tap_unit: bool,
    dist_db: [f64; 5],
    dist_ch: f64,
    thick_neg_db: f64,
    thick_pos_db: f64,
    thick_lo: f64,
    thick_hi: f64,
    thick_att: f64,
    thick_rel: f64,
    cross: f64,
    tone_db: f64,
    lp_octaves: f64,
    shelf_db: f64,
    dark_db: f64,
    tap_eq_db: f64,
    tap_eq_hz: f64,
    tap_eq_q: f64,
    tap_eq_hi_db: f64,
    tap_eq_trim: f64,
    eq_r0: f64,
    eq_r1: f64,
    space_db: [f64; 5],
    style_late: [f64; 3],
    style_early: [f64; 3],
    style_low_db: [f64; 3],
    style_high_db: [f64; 3],
    style_lp_hz: [f64; 3],
}

impl Default for Fit1 {
    fn default() -> Self {
        Self {
            late: 0.3376,
            late_exp: -0.944,
            late_s: 28.81,
            late_s2: 1.57,
            late_sr: 1.71,
            late_r: 5.16,
            late_d: 3.02,
            late_d2: -8.51,
            late_ch: -1.59,
            two: 0.14579,
            two_s: 6.7,
            two_d: -2.3,
            two_d2: -1.5,
            early: 0.08906,
            early_s: -6.88,
            early_d: -9.87,
            early_d2: -6.14,
            early_decay: 0.3,
            er: 0.2367,
            er_s: -14.04,
            er_d: 0.59,
            er_d2: -4.57,
            tap_s: -2.823,
            tap_r: -0.536,
            tap_d: -5.865,
            tap_t: -3.163,
            tap_main_d: -6.81,
            tap_main_ch: 2.24,
            tap_far0: 0.5,
            tap_far1: 0.75,
            tap_trim: 0.0,
            tap_hi_ch0: 0.55,
            tap_unit: false,
            dist_db: [-0.2, -1.17, 0.26, 0.36, 1.0],
            dist_ch: 1.3,
            thick_neg_db: 13.2,
            thick_pos_db: 5.68,
            thick_lo: -38.0,
            thick_hi: -28.0,
            thick_att: 0.02,
            thick_rel: 0.3,
            cross: 0.5,
            tone_db: -3.0,
            lp_octaves: -0.75,
            shelf_db: 0.0,
            dark_db: 18.0,
            tap_eq_db: -3.0,
            tap_eq_hz: 700.0,
            tap_eq_q: 0.5,
            tap_eq_hi_db: 1.5,
            tap_eq_trim: 0.0,
            eq_r0: 1.0,
            eq_r1: 4.0,
            space_db: [0.0, 0.0, 1.3, 0.0, 0.0],
            style_late: [1.0, 0.95, 0.6],
            style_early: [1.0, 1.145, 1.145],
            style_low_db: [0.0, -2.0, -1.0],
            style_high_db: [0.0, 0.0, -3.0],
            style_lp_hz: [0.0, 0.0, 9000.0],
        }
    }
}

fn hadamard(v: &mut [f64; LINES]) {
    let mut h = 1;
    while h < LINES {
        let mut i = 0;
        while i < LINES {
            for j in i..i + h {
                let a = v[j];
                let b = v[j + h];
                v[j] = a + b;
                v[j + h] = a - b;
            }
            i += h << 1;
        }
        h <<= 1;
    }
    for x in v.iter_mut() {
        *x *= 0.25; // 1/sqrt(16): orthogonal (lossless) mixing
    }
}

const LINES1: usize = 8;
const EARLY_LINES: usize = 8;

fn hadamard8(v: &mut [f64; LINES1]) {
    let mut h = 1;
    while h < LINES1 {
        let mut i = 0;
        while i < LINES1 {
            for j in i..i + h {
                let a = v[j];
                let b = v[j + h];
                v[j] = a + b;
                v[j + h] = a - b;
            }
            i += h << 1;
        }
        h <<= 1;
    }
    for x in v.iter_mut() {
        *x *= 0.35355339059327376; // 1 / √8
    }
}

#[derive(Clone, Copy)]
struct TapBoost {
    ch: usize,
    ms: f64,
    a: [f64; 6],
    d: f64,
}

const TAP_KAPPA: [f64; 6] = [0.0, 5.0, 6.0, 10.0, 13.0, 14.0];
const TAP_BOOSTS: [TapBoost; 15] = [
    TapBoost { ch: 0, ms: 6.6667, a: [10.96, -0.86, -1.78, -4.53, -3.36, -2.80], d: -10.28 },
    TapBoost { ch: 0, ms: 11.3125, a: [13.24, 5.07, 4.34, -10.63, -6.98, -6.00], d: -10.30 },
    TapBoost { ch: 0, ms: 18.3333, a: [2.52, -5.21, -3.78, 1.71, 1.28, 1.91], d: -10.27 },
    TapBoost { ch: 0, ms: 25.4167, a: [40.00, 0.00, 0.00, 0.00, 0.00, 0.00], d: 0.00 },
    TapBoost { ch: 0, ms: 28.4375, a: [2.04, 12.31, -8.53, -2.86, -1.74, -0.92], d: -5.09 },
    TapBoost { ch: 0, ms: 49.0833, a: [-2.11, 2.79, 7.75, -0.00, -4.50, -3.14], d: 15.97 },
    TapBoost { ch: 0, ms: 50.9583, a: [-0.49, 2.31, 9.58, -5.36, -2.62, -1.27], d: 16.41 },
    TapBoost { ch: 0, ms: 70.4167, a: [-3.04, 4.78, 5.66, -0.00, -4.15, -2.13], d: 18.28 },
    TapBoost { ch: 1, ms: 8.2917, a: [13.29, -1.47, -2.34, -5.25, -3.88, -3.30], d: -10.27 },
    TapBoost { ch: 1, ms: 12.4792, a: [11.99, 14.58, -12.77, -7.02, -4.71, -3.90], d: -10.17 },
    TapBoost { ch: 1, ms: 21.1250, a: [8.39, -2.48, 11.96, -8.66, -5.15, -3.98], d: -10.20 },
    TapBoost { ch: 1, ms: 32.3958, a: [3.46, -3.40, -2.01, 5.65, 12.45, -19.50], d: -10.26 },
    TapBoost { ch: 1, ms: 36.5625, a: [3.29, -0.10, -1.13, -1.32, -1.01, -0.45], d: 4.44 },
    TapBoost { ch: 1, ms: 55.3333, a: [0.45, -5.27, -0.52, -1.05, -3.22, 9.83], d: -1.98 },
    TapBoost { ch: 1, ms: 97.9792, a: [-8.31, 3.32, 9.01, -1.53, 0.12, 1.02], d: 16.90 },
];

const DIFF_MS: [f64; 4] = [4.77, 3.59, 2.73, 1.91];

pub struct Engine {
    sr: f64,
    cur: Settings,
    dirty: bool,
    line: [Delay; LINES],
    len_s: [f64; LINES],
    mid_gain: [f64; LINES],
    low_shelf: [Shelf; LINES],
    high_shelf: [Shelf; LINES],
    diff: [[Allpass; 4]; 2],
    tone: [Shelf; 2],
    tone_lp: [Shelf; 2],
    pre: Delay,
    er: Delay,
    pre_s: f64,
    mod_depth: f64,
    mod_inc: f64,
    phase: f64,
    er_gain: f64,
    er_spread: f64,
    late_gain: f64,
    side: f64,
    dry_gain: f64,
    wet_gain: f64,
    norm: f64,
    duck_env: f64,
    duck_db: f64,
    // revision 1
    net1: [[Delay; LINES1]; 2],
    two1: [[Delay; 2]; 2],
    early1: [[Delay; EARLY_LINES]; 2],
    len_e: [[i32; EARLY_LINES]; 2],
    g_e: [[f64; EARLY_LINES]; 2],
    pre1: [Delay; 2],
    er1: [Delay; 2],
    len_s1: [[f64; LINES1]; 2],
    mid1: [[f64; LINES1]; 2],
    abs1: [[Shelf; 2 * LINES1]; 2],
    len2: [[f64; 2]; 2],
    g2: [[f64; 2]; 2],
    tw: [[f64; 2]; 2],
    mod_off: [[[f64; 2]; LINES1]; 2],
    out1: [[Bq; 6]; 2],
    tap_eq: bool,
    tap1: [[Bq; 2]; 2],
    side_in: f64,
    out_x: f64,
    out_y: f64,
    rot_c: f64,
    rot_s: f64,
    rot2_c: f64,
    rot2_s: f64,
    cross_in: f64,
    two_gain: f64,
    early_gain: f64,
    thick_db: f64,
    th_env: f64,
    th_a: f64,
    th_r: f64,
    nets_idle: bool,
    tap_g: [[f64; 48]; 2],
    tap_n: [[i32; 48]; 2],
    n_taps: [i32; 2],
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

impl Engine {
    pub fn new() -> Self {
        let mut mod_off = [[[0.0; 2]; LINES1]; 2];
        for (c, row) in mod_off.iter_mut().enumerate() {
            for (j, o) in row.iter_mut().enumerate() {
                o[0] = (0.39 * j as f64 + 1.3 * c as f64).cos();
                o[1] = (0.39 * j as f64 + 1.3 * c as f64).sin();
            }
        }
        Self {
            sr: 48000.0,
            cur: Settings::default(),
            dirty: true,
            line: std::array::from_fn(|_| Delay::new()),
            len_s: [0.0; LINES],
            mid_gain: [0.0; LINES],
            low_shelf: [Shelf::new(); LINES],
            high_shelf: [Shelf::new(); LINES],
            diff: std::array::from_fn(|_| std::array::from_fn(|_| Allpass::new())),
            tone: [Shelf::new(); 2],
            tone_lp: [Shelf::new(); 2],
            pre: Delay::new(),
            er: Delay::new(),
            pre_s: 0.0,
            mod_depth: 0.0,
            mod_inc: 0.0,
            phase: 0.0,
            er_gain: 1.0,
            er_spread: 1.0,
            late_gain: 1.0,
            side: 1.0,
            dry_gain: 0.89,
            wet_gain: 0.45,
            norm: 0.3,
            duck_env: 0.0,
            duck_db: 0.0,
            net1: std::array::from_fn(|_| std::array::from_fn(|_| Delay::new())),
            two1: std::array::from_fn(|_| std::array::from_fn(|_| Delay::new())),
            early1: std::array::from_fn(|_| std::array::from_fn(|_| Delay::new())),
            len_e: [[0; EARLY_LINES]; 2],
            g_e: [[0.0; EARLY_LINES]; 2],
            pre1: std::array::from_fn(|_| Delay::new()),
            er1: std::array::from_fn(|_| Delay::new()),
            len_s1: [[0.0; LINES1]; 2],
            mid1: [[0.0; LINES1]; 2],
            abs1: [[Shelf::new(); 2 * LINES1]; 2],
            len2: [[0.0; 2]; 2],
            g2: [[0.0; 2]; 2],
            tw: [[0.0; 2]; 2],
            mod_off,
            out1: [[Bq::default(); 6]; 2],
            tap_eq: false,
            tap1: [[Bq::default(); 2]; 2],
            side_in: 1.0,
            out_x: 1.0,
            out_y: 1.0,
            rot_c: 1.0,
            rot_s: 0.0,
            rot2_c: 1.0,
            rot2_s: 0.0,
            cross_in: 0.0,
            two_gain: 0.0,
            early_gain: 0.0,
            thick_db: 0.0,
            th_env: 0.0,
            th_a: 0.0,
            th_r: 0.0,
            nets_idle: true,
            tap_g: [[0.0; 48]; 2],
            tap_n: [[0; 48]; 2],
            n_taps: [0; 2],
        }
    }

    pub fn prepare(&mut self, sample_rate: f64) {
        self.sr = if sample_rate > 0.0 { sample_rate } else { 48000.0 };
        let max_line = (LINE_MS[LINES - 1] * 0.001 * self.sr * 1.6).ceil() as usize + 64;
        for l in &mut self.line {
            l.allocate(max_line);
        }
        // revision 1: two 8-line networks, two 2-line networks, a pre-delay and an early-reflection line per channel
        let max_line1 = (0.6 * self.sr).ceil() as usize + 64;
        for c in &mut self.net1 {
            for l in c {
                l.allocate(max_line1);
            }
        }
        for c in &mut self.two1 {
            for l in c {
                l.allocate((0.08 * self.sr).ceil() as usize + 64);
            }
        }
        for d in &mut self.pre1 {
            d.allocate((0.52 * self.sr).ceil() as usize + 8);
        }
        for c in &mut self.early1 {
            for l in c {
                l.allocate((0.2 * self.sr).ceil() as usize + 8);
            }
        }
        for d in &mut self.er1 {
            d.allocate((0.65 * self.sr).ceil() as usize + 8);
        }
        self.pre.allocate((0.52 * self.sr).ceil() as usize + 8);
        self.er.allocate((0.045 * self.sr).ceil() as usize + 8);
        for c in 0..2 {
            for k in 0..4 {
                self.diff[c][k].d.allocate((0.012 * self.sr).ceil() as usize + 8);
                self.diff[c][k].len = 1.max((DIFF_MS[k] * if c == 0 { 1.0 } else { 1.13 } * 0.001 * self.sr).round() as usize);
            }
        }
        self.dirty = true;
        self.reset();
    }

    pub fn reset(&mut self) {
        for l in &mut self.line {
            l.clear();
        }
        self.pre.clear();
        self.er.clear();
        for c in &mut self.diff {
            for a in c {
                a.d.clear();
            }
        }
        for f in &mut self.low_shelf {
            f.clear();
        }
        for f in &mut self.high_shelf {
            f.clear();
        }
        for f in &mut self.tone {
            f.clear();
        }
        for f in &mut self.tone_lp {
            f.clear();
        }
        self.phase = 0.0;
        self.duck_env = 0.0;
        self.duck_db = 0.0;
        self.th_env = 0.0;
        for c in &mut self.net1 {
            for l in c {
                l.clear();
            }
        }
        for c in &mut self.two1 {
            for l in c {
                l.clear();
            }
        }
        for d in &mut self.pre1 {
            d.clear();
        }
        for d in &mut self.er1 {
            d.clear();
        }
        for c in &mut self.early1 {
            for l in c {
                l.clear();
            }
        }
        for c in &mut self.abs1 {
            for f in c {
                f.clear();
            }
        }
        for c in &mut self.out1 {
            for f in c {
                f.clear();
            }
        }
        for c in &mut self.tap1 {
            for f in c {
                f.clear();
            }
        }
    }

    pub fn set(&mut self, s: &Settings) {
        if !self.dirty && *s == self.cur {
            return;
        }
        self.cur = *s;
        self.dirty = false;
        if s.revision >= 1 {
            self.set1(s);
            return;
        }
        let st = STYLE_DEFS[s.style as usize];
        let bd = band_decay(s);
        // line lengths grow with the decay (a bigger room), between the style's limits
        let sz = st.size_min + (st.size_max - st.size_min) * clamp01((bd.mid.max(0.2) / 0.3).ln() / (8.0f64 / 0.3).ln());
        for i in 0..LINES {
            let len = LINE_MS[i] * sz * 0.001 * self.sr;
            self.len_s[i] = len.max(8.0);
            // Jot: per-line gain for −60 dB after T seconds: g = 10^(−3 · len / (sr · T)), per band via the shelves
            let g_of = |t: f64| 10.0f64.powf(-3.0 * len / (self.sr * t.max(0.05)));
            let gm = g_of(bd.mid);
            let gl = g_of(bd.low);
            let gh = g_of(bd.high);
            self.mid_gain[i] = gm;
            self.low_shelf[i].set_low(gl / gm, s.low_hz.clamp(40.0, 2000.0), self.sr);
            self.high_shelf[i].set_high(gh / gm, s.high_hz.clamp(500.0, self.sr * 0.45), self.sr);
        }
        self.mod_depth = st.mod_depth_ms * (0.15 + 2.6 * clamp01(s.character)) * 0.001 * self.sr;
        self.mod_inc = 2.0 * PI * st.mod_hz * (0.6 + 0.8 * clamp01(s.character)) / self.sr;
        // past half distance the source moves into the room's own field: the style's pre-delay shrinks (to 15 %)
        let far_pre = if s.distance > 0.5 { 1.0 - 1.7 * (s.distance.min(1.0) - 0.5) } else { 1.0 };
        self.pre_s = ((st.base_predelay_ms * far_pre + s.predelay_ms.max(0.0)) * 0.001 * self.sr).clamp(0.0, 0.5 * self.sr);
        for c in 0..2 {
            for k in 0..4 {
                self.diff[c][k].g = if (k as i32) < st.diffusers { st.diffuser_gain } else { 0.0 };
            }
        }
        // distance: near = strong sparse early reflections, far = softer, more of them, closer together
        let near = 1.0 - clamp01(s.distance);
        self.er_gain = st.er_level * (0.6 + 4.4 * near * near * near) * (1.0 + 0.8 * s.thickness.max(0.0));
        self.er_spread = 0.55 + 0.9 * near;
        let th = s.thickness.clamp(-1.0, 1.0);
        self.late_gain = st.late_level * 10.0f64.powf((if th >= 0.0 { 6.0 * th } else { 13.0 * th }) / 20.0) * (1.15 - 0.4 * clamp01(s.distance));
        // brightness: a high shelf at 2.5 kHz (±12 dB) and, when dark, a low pass coming down from 18 kHz
        let br = s.brightness.clamp(-1.0, 1.0);
        for f in &mut self.tone {
            f.set_high(10.0f64.powf((st.tone_db + 12.0 * br) / 20.0), 2500.0, self.sr);
        }
        let lp_hz = (st.lp_hz * if br < 0.0 { 0.08f64.powf(-br) } else { 1.6f64.powf(br) }).min(self.sr * 0.45);
        let x = (-2.0 * PI * lp_hz / self.sr).exp();
        for f in &mut self.tone_lp {
            f.b0 = 1.0 - x;
            f.b1 = 0.0;
            f.a1 = -x;
        }
        self.side = 1.0f64.min(clamp01(s.width) / 0.7);
        // equal-power dry/wet
        self.dry_gain = (clamp01(s.mix) * PI * 0.5).cos();
        self.wet_gain = (clamp01(s.mix) * PI * 0.5).sin();
        // level: measured, the reference's wet energy grows slowly with the decay
        self.norm = 0.143 * bd.mid.max(0.1).powf(-0.16) * 10.0f64.powf(st.wet_db / 20.0);
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize) {
        if self.cur.revision >= 1 {
            self.process1(left, right, n);
            return;
        }
        let er_taps: &[Tap; 12] = match self.cur.style {
            Style::Modern => &ER_MODERN,
            Style::Vintage => &ER_VINTAGE,
            Style::Plate => &ER_PLATE,
        };
        let duck = self.cur.ducking > 0.0;
        let duck_depth_db = 0.71 * 48.0 * clamp01(self.cur.ducking);
        let env_a = (-1.0 / (0.001 * self.sr)).exp();
        let env_r = (-1.0 / (0.005 * self.sr)).exp();
        let att_a = (-1.0 / (0.01 * self.sr)).exp();
        let att_r = (-1.0 / (0.115 * self.sr)).exp();
        for i in 0..n {
            let in_l = left[i] as f64;
            let in_r = right[i] as f64;
            let mut duck_gain = 1.0;
            if duck {
                // the input's envelope (peak, 1 / 5 ms) keys the dip in full from −40 dBFS up
                let a = in_l.abs().max(in_r.abs());
                self.duck_env = if a > self.duck_env { a + env_a * (self.duck_env - a) } else { a + env_r * (self.duck_env - a) };
                let key = clamp01((20.0 * (self.duck_env + 1e-12).log10() + 50.0) / 10.0);
                let target = duck_depth_db * key;
                self.duck_db = if target > self.duck_db { target + att_a * (self.duck_db - target) } else { target + att_r * (self.duck_db - target) };
                duck_gain = 10.0f64.powf(-self.duck_db / 20.0);
            }
            self.pre.push(0.5 * (in_l + in_r));
            let x = if self.pre_s >= 1.0 { self.pre.read(self.pre_s) } else { 0.5 * (in_l + in_r) };
            self.er.push(x);
            // early reflections (two mirrored tap sets)
            let mut e_l = 0.0;
            let mut e_r = 0.0;
            for (k, tap) in er_taps.iter().enumerate() {
                let d = 1.max((tap.ms * self.er_spread * 0.001 * self.sr).round() as usize);
                let v = self.er.tap(d) * tap.gain;
                if k & 1 != 0 {
                    e_l += v;
                    e_r -= 0.6 * v;
                } else {
                    e_r += v;
                    e_l -= 0.6 * v;
                }
            }
            // input diffusion
            let mut dl = x;
            let mut dr = x;
            for k in 0..4 {
                if self.diff[0][k].g == 0.0 {
                    break;
                }
                dl = self.diff[0][k].run(dl);
                dr = self.diff[1][k].run(dr);
            }
            // the network: read the lines (modulated), absorb, mix with a Hadamard matrix, feed back
            self.phase += self.mod_inc;
            if self.phase > 2.0 * PI {
                self.phase -= 2.0 * PI;
            }
            let mut v = [0.0f64; LINES];
            for j in 0..LINES {
                let m = self.mod_depth * (self.phase + 0.39 * j as f64).sin();
                let r = self.line[j].read(self.len_s[j] + m + self.mod_depth + 1.0);
                let lo = self.low_shelf[j].run(r * self.mid_gain[j]);
                v[j] = self.high_shelf[j].run(lo);
            }
            let mut o_l = 0.0;
            let mut o_r = 0.0;
            for j in 0..LINES {
                o_l += if j & 1 != 0 { -v[j] } else { v[j] };
                o_r += (if (j >> 1) & 1 != 0 { -v[j] } else { v[j] }) * if j & 4 != 0 { -1.0 } else { 1.0 };
            }
            hadamard(&mut v);
            for j in 0..LINES {
                let feed = v[j] + (if j & 1 != 0 { dr } else { dl }) * if j < 8 { 1.0 } else { -1.0 };
                self.line[j].push(feed);
            }
            let mut w_l = (o_l * self.late_gain + e_l * self.er_gain) * self.norm;
            let mut w_r = (o_r * self.late_gain + e_r * self.er_gain) * self.norm;
            w_l = self.tone_lp[0].run(self.tone[0].run(w_l));
            w_r = self.tone_lp[1].run(self.tone[1].run(w_r));
            let mid = 0.5 * (w_l + w_r) * duck_gain;
            let sd = 0.5 * (w_l - w_r) * self.side * duck_gain;
            left[i] = (in_l * self.dry_gain + (mid + sd) * self.wet_gain) as f32;
            right[i] = (in_r * self.dry_gain + (mid - sd) * self.wet_gain) as f32;
        }
    }

    fn set1(&mut self, s: &Settings) {
        let f = Fit1::default();
        let st = STYLE_DEFS[s.style as usize];
        let bd = band_decay(s);
        let sp = clamp01(s.space_knob);
        let d = clamp01(s.distance);
        // line lengths: L_j = 5.18 ms × 1.12402^(k + n0 + j), the second channel half a step longer
        let k = (14.0 * (0.5 * PI * sp.powf(0.8)).sin()).floor();
        let n0 = if d < 0.25 { 9.0 } else if d <= 0.75 { 10.0 } else { 11.0 };
        let g_of = |len: f64, t: f64| 10.0f64.powf(-3.0 * len / (self.sr * t.max(0.02)));
        for c in 0..2 {
            for j in 0..LINES1 {
                let len = (5.18e-3 * 1.12402f64.powf(k + n0 + 2.0 * j as f64 + c as f64) * self.sr).max(8.0);
                self.len_s1[c][j] = len;
                let gm = g_of(len, bd.mid);
                let gl = g_of(len, bd.low);
                let gh = g_of(len, bd.high);
                self.mid1[c][j] = gm;
                self.abs1[c][j].set_low(gl / gm, s.low_hz.clamp(40.0, 2000.0), self.sr);
                self.abs1[c][j + LINES1].set_high(gh / gm, s.high_hz.clamp(500.0, self.sr * 0.45), self.sr);
            }
        }
        // the 2-line network rings ≈ (200 ms + 0.00088 · (T − 200 ms)) × rate
        let t_ms = 1000.0 * bd.mid;
        let t2 = 0.001 * (200.0 + 0.00088 * (t_ms - 200.0)) * s.rate;
        for c in 0..2 {
            for j in 0..2 {
                let len = ((if j == 0 { 17.3 } else { 23.9 }) * if c == 0 { 1.0 } else { 1.061 } * 0.001 * self.sr).max(8.0);
                self.len2[c][j] = len;
                self.g2[c][j] = g_of(len, t2);
            }
        }
        // the early network: lines without a feedback matrix, decaying at 1.15 × the displayed time
        let t_early = 1.15 * s.decay_sec * f.early_decay;
        for c in 0..2 {
            for j in 0..EARLY_LINES {
                let len = (5.18e-3 * 1.12402f64.powf(k + 2.0 * j as f64 + c as f64) * self.sr).clamp(8.0, 0.19 * self.sr);
                self.len_e[c][j] = len.round() as i32;
                self.g_e[c][j] = g_of(len.round(), t_early);
            }
        }
        self.mod_depth = st.mod_depth_ms * (0.15 + 2.6 * clamp01(s.character)) * 0.001 * self.sr;
        self.mod_inc = 2.0 * PI * st.mod_hz * (0.6 + 0.8 * clamp01(s.character)) / self.sr;
        let far_pre = if s.distance > 0.5 { 1.0 - 1.7 * (s.distance.min(1.0) - 0.5) } else { 1.0 };
        self.pre_s = ((st.base_predelay_ms * far_pre + s.predelay_ms.max(0.0)) * 0.001 * self.sr).clamp(0.0, 0.5 * self.sr);
        for c in 0..2 {
            for q in 0..4 {
                self.diff[c][q].g = if (q as i32) < st.diffusers { st.diffuser_gain } else { 0.0 };
            }
        }
        let near = 1.0 - d;
        self.er_gain = st.er_level * (0.6 + 4.4 * near * near * near) * (1.0 + 0.8 * s.thickness.max(0.0)) * f.er;
        self.er_spread = (0.55 + 0.9 * near) * (0.5 + 0.5 * sp);
        // stereo width W (0 … 1.2)
        let width = s.width_raw.clamp(0.0, 1.2);
        let v = (width - 1.0).abs().sqrt();
        self.side_in = ((2.0 * width.min(1.0) - 0.8).powi(2) + 0.21).min(1.0);
        if width < 0.7 {
            let u = width / 0.7;
            self.out_y = u;
            self.out_x = 1.0 + 0.8 * ((2.0 - u * u).sqrt() - 1.0);
        } else {
            let e = (width - 1.0).max(0.0);
            self.out_x = 1.0 - 1.25 * e;
            self.out_y = 1.0 + 0.5 * e;
        }
        self.rot_c = (1.0 - 0.5 * v * v).sqrt();
        self.rot_s = v / 2.0f64.sqrt();
        self.rot2_c = (1.0 - 0.5 * v).sqrt();
        self.rot2_s = v.sqrt() / 2.0f64.sqrt();
        self.cross_in = 0.5477 * f.cross * (v / 0.5477).min(1.0).powi(2);
        // brightness B (0 … 1): darkness d = 1 − min(B / 0.7, 1), extra e = max(2.5 (B − 0.6), 0)
        let b = clamp01(0.5 * (s.brightness + 1.0));
        let dk = 1.0 - (b / 0.7).min(1.0);
        let ex = (2.5 * (b - 0.6)).max(0.0);
        // late level
        let f4 = (0.9 * (3.33 * clamp01(s.character)).min(1.0) + 0.1) * (sp + 0.1).min(0.85);
        let sd = d.sqrt();
        let f10 = 1.0 - ((0.045 * sd + 0.0375) * f4 * sd + (0.0375 * sd + 0.03125) * f4) * f4;
        let th = s.thickness.clamp(-1.0, 1.0);
        self.thick_db = if th >= 0.0 { f.thick_pos_db * (1.0 - (1.0 - th) * (1.0 - th)) } else { f.thick_neg_db * th };
        let si = s.style as usize;
        // the fitted surfaces (dB) over Space, decay rate, Distance and Character, and the whole wet by Distance
        let lr2 = s.rate.max(1e-6).log2();
        let sc = sp - 0.5;
        let dc = d - 0.5;
        let ch = clamp01(s.character);
        let d4 = 4.0 * d;
        let di = ((d4 as usize).min(3)) as usize;
        let dist_db = f.dist_db[di] + (f.dist_db[di + 1] - f.dist_db[di]) * (d4 - di as f64) + f.dist_ch * (ch - 0.5) * (2.0 * d).min(1.0);
        let s4 = 4.0 * sp;
        let si4 = (s4 as usize).min(3);
        let sp_db = f.space_db[si4] + (f.space_db[si4 + 1] - f.space_db[si4]) * (s4 - si4 as f64);
        let late_db = sp_db + f.late_s * sc + f.late_s2 * sc * sc + f.late_sr * sc * lr2 + f.late_r * lr2 + f.late_d * dc + f.late_d2 * dc * dc
            + f.late_ch * (ch - 0.3)
            + dist_db;
        let dbg = |db: f64| 10.0f64.powf(db / 20.0);
        self.late_gain = f.late * f.style_late[si] * bd.mid.max(0.05).powf(f.late_exp)
            * ((250.0 / t_ms.max(1.0)).powf(0.7) + 1.3)
            * (1.0 + 0.5 * dk)
            * f10
            * dbg(late_db);
        // the early and 2-line networks fade in as the fixed taps fade out
        let fu = clamp01((f.tap_far1 - d) / (f.tap_far1 - f.tap_far0).max(1e-6));
        let near_w = fu * fu * (3.0 - 2.0 * fu);
        self.two_gain = (1.0 - near_w) * f.two * (1.0 + 0.5 * dk) * dbg(sp_db + f.two_s * sc + f.two_d * dc + f.two_d2 * dc * dc + dist_db);
        self.early_gain = (1.0 - near_w) * f.early * f.style_early[si] * (1.0 + 0.5 * dk) * dbg(sp_db + f.early_s * sc + f.early_d * dc + f.early_d2 * dc * dc + dist_db);
        self.er_gain *= dbg(dist_db + f.er_s * sc + f.er_d * dc + f.er_d2 * dc * dc);
        self.set_taps(s, sp, d);
        // the taps' tone, weighted by the decay rate
        {
            let ur = clamp01((f.eq_r1.log2() - lr2) / (f.eq_r1.log2() - f.eq_r0.log2()).max(1e-6));
            let wr = ur * ur * (3.0 - 2.0 * ur);
            self.tap_eq = wr > 0.0 && (f.tap_eq_db != 0.0 || f.tap_eq_hi_db != 0.0 || f.tap_eq_trim != 0.0);
            let tt = dbg(f.tap_eq_trim * wr);
            for c in 0..2 {
                self.tap1[c][0].set(BqKind::Peak, f.tap_eq_hz, f.tap_eq_q, f.tap_eq_db * wr, self.sr);
                self.tap1[c][1].set(BqKind::HighShelf, 4000.0, 0.5, f.tap_eq_hi_db * wr, self.sr);
                self.tap1[c][0].b0 *= tt;
                self.tap1[c][0].b1 *= tt;
                self.tap1[c][0].b2 *= tt;
            }
        }
        let w_term = 0.5 * (1.25 * f.cross).min(1.5) * v;
        let lp_hz = 2.0f64.powf(14.136 - 4.0 * dk + f.lp_octaves);
        let sh_hz = 2.0f64.powf(13.873 - 2.0 * dk);
        for c in 0..2 {
            let o = &mut self.out1[c];
            o[0].set(BqKind::LowShelf, 200.0, 0.3, -8.0 * ex * ex - 6.0 * w_term, self.sr);
            // the brightness low pass: one pole
            let x = (-2.0 * PI * lp_hz.min(self.sr * 0.45) / self.sr).exp();
            o[1].b0 = 1.0 - x;
            o[1].b1 = 0.0;
            o[1].b2 = 0.0;
            o[1].a1 = -x;
            o[1].a2 = 0.0;
            o[2].set(BqKind::HighShelf, sh_hz, 0.5, f.shelf_db - f.dark_db * dk, self.sr);
            o[3].set(BqKind::HighShelf, 2500.0, 0.5, f.tone_db + f.style_high_db[si], self.sr);
            // the style's own colour
            o[4].set(BqKind::LowShelf, 500.0, 0.5, f.style_low_db[si], self.sr);
            let y = if f.style_lp_hz[si] > 0.0 { (-2.0 * PI * f.style_lp_hz[si].min(self.sr * 0.45) / self.sr).exp() } else { 0.0 };
            o[5].b0 = 1.0 - y;
            o[5].b1 = 0.0;
            o[5].b2 = 0.0;
            o[5].a1 = -y;
            o[5].a2 = 0.0;
        }
        self.dry_gain = (clamp01(s.mix) * PI * 0.5).cos();
        self.wet_gain = (clamp01(s.mix) * PI * 0.5).sin();
        self.th_a = (-1.0 / (f.thick_att * self.sr)).exp();
        self.th_r = (-1.0 / (f.thick_rel * self.sr)).exp();
    }

    fn set_taps(&mut self, s: &Settings, sp: f64, d: f64) {
        let f = Fit1::default();
        let lr2 = s.rate.max(1e-6).log2();
        let ch = clamp01(s.character);
        let t = band_decay(s).mid.max(0.02);
        let bg = f.tap_s * sp + f.tap_r * lr2 + f.tap_d * d;
        let fu = clamp01((f.tap_far1 - d) / (f.tap_far1 - f.tap_far0).max(1e-6));
        let far = fu * fu * (3.0 - 2.0 * fu);
        // Character lifts the standing-out taps from Distance ¼ on
        let ch_u = clamp01((ch - 0.25) / 0.25);
        let ch_d = clamp01(d / 0.25);
        let main_db = f.tap_main_d * d + f.tap_main_ch * ch_u * ch_u * (3.0 - 2.0 * ch_u) * ch_d * ch_d * (3.0 - 2.0 * ch_d);
        let hi_u = clamp01((ch - f.tap_hi_ch0) / 0.2);
        let hi_ch = hi_u * hi_u * (3.0 - 2.0 * hi_u);
        let kk = (14.0 * (0.5 * PI * sp.powf(0.8)).sin()).floor();
        let pre = s.predelay_ms.max(0.0);
        for c in 0..2 {
            let t0: &[ETap] = if c == 0 { &TAPS_L } else { &TAPS_R };
            self.n_taps[c] = if far > 0.0 || f.tap_unit { t0.len() as i32 } else { 0 }; // faded out: not read at all
            for q in 0..t0.len() {
                let mut db = t0[q].db + bg + f.tap_t * 0.001 * t0[q].ms / t;
                for b in &TAP_BOOSTS {
                    if b.ch == c && (b.ms - t0[q].ms).abs() < 0.001 {
                        let mut bump = 0.0;
                        for (j, kap) in TAP_KAPPA.iter().enumerate() {
                            bump += b.a[j] * (-(kk - kap) * (kk - kap)).exp();
                        }
                        db += if t0[q].ms > 20.0 { bump * (1.0 - hi_ch) } else { bump };
                        db += main_db + b.d * d;
                    }
                }
                let g = if f.tap_unit { 1.0 } else { 10.0f64.powf((db + f.tap_trim) / 20.0) * far };
                self.tap_g[c][q] = t0[q].sign * g;
                self.tap_n[c][q] = 1 + ((t0[q].ms + pre) * 0.001 * self.sr).round() as i32; // tap (1) = no delay
            }
        }
    }

    fn process1(&mut self, left: &mut [f32], right: &mut [f32], n: usize) {
        let duck = self.cur.ducking > 0.0;
        let duck_depth_db = 0.71 * 48.0 * clamp01(self.cur.ducking);
        let env_a = (-1.0 / (0.001 * self.sr)).exp();
        let env_r = (-1.0 / (0.005 * self.sr)).exp();
        let att_a = (-1.0 / (0.01 * self.sr)).exp();
        let att_r = (-1.0 / (0.115 * self.sr)).exp();
        // the early and 2-line networks only run while they are heard
        let nets = self.early_gain != 0.0 || self.two_gain != 0.0;
        if nets && self.nets_idle {
            for c in &mut self.two1 {
                for l in c {
                    l.clear();
                }
            }
            for c in &mut self.early1 {
                for l in c {
                    l.clear();
                }
            }
            self.tw = [[0.0; 2]; 2];
        }
        self.nets_idle = !nets;
        for i in 0..n {
            let in_l = left[i] as f64;
            let in_r = right[i] as f64;
            let mut duck_gain = 1.0;
            if duck {
                let a = in_l.abs().max(in_r.abs());
                self.duck_env = if a > self.duck_env { a + env_a * (self.duck_env - a) } else { a + env_r * (self.duck_env - a) };
                let key = clamp01((20.0 * (self.duck_env + 1e-12).log10() + 50.0) / 10.0);
                let target = duck_depth_db * key;
                self.duck_db = if target > self.duck_db { target + att_a * (self.duck_db - target) } else { target + att_r * (self.duck_db - target) };
                duck_gain = 10.0f64.powf(-self.duck_db / 20.0);
            }
            // true stereo
            let m = 0.5 * (in_l + in_r);
            let sd = 0.5 * (in_l - in_r) * self.side_in;
            let a0 = m + sd;
            let a1 = m - sd;
            let x = [a0 + self.cross_in * a1, a1 + self.cross_in * a0];
            let mut e = [0.0f64; 2];
            let mut d_in = [0.0f64; 2];
            for c in 0..2 {
                self.pre1[c].push(x[c]);
                let xc = if self.pre_s >= 1.0 { self.pre1[c].read(self.pre_s) } else { x[c] };
                // the fixed taps read the channel's input before the network's pre-delay
                self.er1[c].push(x[c]);
                let mut ec = 0.0;
                let nt = self.n_taps[c];
                for q in 0..nt as usize {
                    ec += self.er1[c].tap(self.tap_n[c][q] as usize) * self.tap_g[c][q];
                }
                e[c] = ec;
                let mut dd = xc;
                for q in 0..4 {
                    if self.diff[c][q].g == 0.0 {
                        break;
                    }
                    dd = self.diff[c][q].run(dd);
                }
                d_in[c] = dd;
            }
            self.phase += self.mod_inc;
            if self.phase > 2.0 * PI {
                self.phase -= 2.0 * PI;
            }
            let mut v = [[0.0f64; LINES1]; 2];
            let mut o = [0.0f64; 2];
            let mut t = [0.0f64; 2];
            let mut eo = [0.0f64; 2];
            let sp = self.phase.sin();
            let cp = self.phase.cos();
            for c in 0..2 {
                for j in 0..LINES1 {
                    let oc = self.mod_off[c][j];
                    let md = self.mod_depth * (sp * oc[0] + cp * oc[1]);
                    let rr = self.net1[c][j].read(self.len_s1[c][j] + md + self.mod_depth + 1.0);
                    let lo = self.abs1[c][j].run(rr * self.mid1[c][j]);
                    v[c][j] = self.abs1[c][j + LINES1].run(lo);
                    o[c] += if j & 1 != 0 { -v[c][j] } else { v[c][j] };
                }
                hadamard8(&mut v[c]);
                if !nets {
                    continue;
                }
                // the 2-line network (Hadamard 2)
                let pp = self.two1[c][0].tap(self.len2[c][0] as usize) * self.g2[c][0];
                let qq = self.two1[c][1].tap(self.len2[c][1] as usize) * self.g2[c][1];
                t[c] = pp - qq;
                self.tw[c][0] = (pp + qq) * 0.70710678118654752;
                self.tw[c][1] = (pp - qq) * 0.70710678118654752;
                // the early network
                let mut ea = 0.0;
                for j in 0..EARLY_LINES {
                    let y = self.early1[c][j].tap(self.len_e[c][j] as usize) * self.g_e[c][j];
                    ea += if j & 1 != 0 { -y } else { y };
                    self.early1[c][j].push(y + d_in[c]);
                }
                eo[c] = ea;
            }
            // the width rotation links the two channels' networks (orthogonal: lossless)
            for j in 0..LINES1 {
                let a = v[0][j];
                let b = v[1][j];
                let sgn = if (j & 3) == 1 || (j & 3) == 2 { -1.0 } else { 1.0 };
                self.net1[0][j].push(self.rot_c * a + self.rot_s * b + sgn * d_in[0]);
                self.net1[1][j].push(self.rot_c * b - self.rot_s * a + sgn * d_in[1]);
            }
            for j in 0..(if nets { 2 } else { 0 }) {
                let a = self.tw[0][j];
                let b = self.tw[1][j];
                self.two1[0][j].push(self.rot2_c * a + self.rot2_s * b + d_in[0]);
                self.two1[1][j].push(self.rot2_c * b - self.rot2_s * a + if j == 0 { d_in[1] } else { -d_in[1] });
            }
            let mut w = [0.0f64; 2];
            // thickness: the body × the gain the wet's level allows
            let mut th_g = 1.0;
            let mut th_e = 1.0;
            if self.thick_db != 0.0 {
                let f = Fit1::default();
                let lv = 10.0 * (self.th_env + 1e-30).log10();
                let wv = ((f.thick_hi - lv) / (f.thick_hi - f.thick_lo)).clamp(0.0, 1.0);
                th_g = (self.thick_db * wv * 0.11512925464970229).exp();
                if self.thick_db < 0.0 {
                    th_e = th_g;
                }
            }
            for c in 0..2 {
                let body = o[c] * self.late_gain + t[c] * self.two_gain + eo[c] * self.early_gain;
                let mut et = e[c];
                if self.tap_eq {
                    let inner = self.tap1[c][0].run(et);
                    et = self.tap1[c][1].run(inner);
                }
                let mut y = body * th_g + et * th_e;
                for fl in &mut self.out1[c] {
                    y = fl.run(y);
                }
                w[c] = y;
            }
            let wm = 0.5 * (w[0] + w[1]) * self.out_x * duck_gain;
            let ws = 0.5 * (w[0] - w[1]) * self.out_y * duck_gain;
            if self.thick_db != 0.0 {
                let e2 = wm * wm + ws * ws; // (l² + r²) / 2 of the wet
                self.th_env = if e2 > self.th_env { e2 + self.th_a * (self.th_env - e2) } else { e2 + self.th_r * (self.th_env - e2) };
            }
            left[i] = (in_l * self.dry_gain + (wm + ws) * self.wet_gain) as f32;
            right[i] = (in_r * self.dry_gain + (wm - ws) * self.wet_gain) as f32;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn band_decay_follows_the_style() {
        let s = Settings::default();
        let bd = band_decay(&s);
        assert!(bd.low >= bd.mid && bd.high <= bd.mid);
        let plate = Settings { style: Style::Plate, decay_sec: 0.01, ..Settings::default() };
        assert_eq!(band_decay(&plate).mid, 0.7);
        let loud = Settings { low_mult: 2.0, high_mult: 0.5, ..Settings::default() };
        let b2 = band_decay(&loud);
        assert!((b2.low - 2.0 * bd.low).abs() < 1e-12 && (b2.high - 0.5 * bd.high).abs() < 1e-12);
    }

    fn render(rev: i32, n: usize) -> (Vec<f32>, Vec<f32>) {
        let mut e = Engine::new();
        e.prepare(48000.0);
        let mut s = Settings { revision: rev, ..Settings::default() };
        s.space_knob = 0.6;
        e.set(&s);
        let mut l = vec![0.0f32; n];
        let mut r = vec![0.0f32; n];
        l[10] = 1.0;
        r[10] = 1.0;
        e.process(&mut l, &mut r, n);
        (l, r)
    }

    #[test]
    fn impulse_response_is_finite_and_decays() {
        for rev in [0, 1] {
            let (l, r) = render(rev, 48000);
            assert!(l.iter().chain(r.iter()).all(|v| v.is_finite()));
            let energy = |x: &[f32], from: usize, to: usize| x[from..to].iter().map(|v| (*v as f64) * (*v as f64)).sum::<f64>();
            let early = energy(&l, 0, 2400) + energy(&r, 0, 2400);
            let late = energy(&l, 24000, 48000) + energy(&r, 24000, 48000);
            assert!(early > 1e-12, "rev {rev}: no early energy");
            assert!(late < early, "rev {rev}: tail does not decay ({early} -> {late})");
        }
    }

    #[test]
    fn render_is_deterministic_and_settings_change_it() {
        let (a, _) = render(0, 8192);
        let (b, _) = render(0, 8192);
        assert_eq!(a, b);
        let (c, _) = render(1, 8192);
        assert_ne!(a, c);
    }
}

//! Port of `src/core/PocketFxE.cpp`: Pocket EQ (FLM module 3),
//! Pocket Graphic EQ (module 7) and Pocket Filter (module 9).
//!
//! FLM runs these as small four-lane filter pipelines in single precision. The
//! pipelines are part of the sound: a band hands its output to the next one a
//! step later, so the delays are kept exactly as FLM has them.

use std::any::Any;

use lynx_dsp::effects::{Effect, EffectParams};

pub const EQ_PARAMS: usize = 20;
pub const GRAPHIC_EQ_PARAMS: usize = 8;
pub const FILTER_PARAMS: usize = 4;

const TINY: f64 = 1.0e-30;

fn flush_small(c: f32) -> f32 {
    if c < 1e-9 && c > -1e-9 {
        0.0
    } else {
        c
    }
}

// FLM stops calling a module once its input has been silent for longer than its tail, lets the buffer through
// untouched, and clears the module's state when the input comes back.
#[derive(Clone, Copy, Default)]
struct SilenceGate {
    count: i64,
    tail: i64,
    pending_reset: bool,
}

impl SilenceGate {
    fn prepare(&mut self, fs: f64, seconds: f64) {
        self.tail = (fs * seconds) as i64;
        self.count = self.tail + 1;
        self.pending_reset = false;
    }

    fn run(&mut self, l: &[f32], r: &[f32], n: usize, clear: &mut bool) -> bool {
        *clear = self.pending_reset;
        self.pending_reset = false;
        let mut active = false;
        for i in 0..n {
            if l[i] != 0.0 || r[i] != 0.0 {
                active = true;
                break;
            }
        }
        if active {
            self.count = 0;
            return true;
        }
        if self.count > self.tail {
            return false;
        }
        self.count += n as i64;
        if self.count <= self.tail {
            return true;
        }
        self.pending_reset = true;
        false
    }
}

#[derive(Clone, Copy)]
pub struct Coefs {
    pub b0: f32,
    pub b1: f32,
    pub b2: f32,
    pub a1: f32,
    pub a2: f32,
}

impl Default for Coefs {
    fn default() -> Self {
        Self { b0: 1.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0 }
    }
}

fn design_band(kind: i32, hz: f32, db: f32, octaves: f32, rate: f32) -> Coefs {
    let a = 10.0f32.powf(db * 0.05);
    let mut w = (hz * 6.283185f32) / rate;
    if w >= 3.0 {
        w = 3.0;
    }
    if w <= 0.0 {
        w = 0.0;
    }
    let s = w.sin();
    let sh = ((octaves as f64 * 0.3465736f32 as f64 * w as f64) / s as f64).sinh();
    let two_sh = (sh + sh) as f32;
    let k = a.sqrt() * two_sh;
    let mut c = Coefs::default();
    let a0: f32;
    if kind == 0 {
        let cs = w.cos();
        let two_root_alpha = s * k;
        let am = a - 1.0;
        let ap = a + 1.0;
        let m = ap - am * cs;
        let p = am * cs + ap;
        let apc = ap * cs;
        a0 = two_root_alpha + p;
        c.b2 = (m - two_root_alpha) * a;
        c.b0 = (m + two_root_alpha) * a;
        c.a1 = am * -2.0 - (apc + apc);
        c.b1 = (a + a) * (am - apc);
        c.a2 = p - s * k;
    } else if kind == 1 {
        let alpha = s * two_sh * 0.5;
        let alpha_a = alpha * a;
        let alpha_over_a = alpha / a;
        a0 = alpha_over_a + 1.0;
        c.b0 = alpha_a + 1.0;
        let cs = w.cos();
        c.a1 = cs * -2.0;
        c.b1 = cs * -2.0;
        c.a2 = 1.0 - alpha_over_a;
        c.b2 = 1.0 - alpha_a;
    } else {
        let cs = w.cos();
        let two_root_alpha = s * k;
        let am = a - 1.0;
        let ap = a + 1.0;
        let p = am * cs + ap;
        let m = ap - am * cs;
        a0 = m + two_root_alpha;
        c.b0 = (two_root_alpha + p) * a;
        let q = am - ap * cs;
        c.b2 = (p - two_root_alpha) * a;
        c.b1 = (ap * cs + am) * a * -2.0;
        c.a1 = q + q;
        c.a2 = m - s * k;
    }
    let inv = 1.0 / a0;
    c.b0 = flush_small(inv * c.b0);
    c.b1 = flush_small(inv * c.b1);
    c.b2 = flush_small(inv * c.b2);
    c.a1 = flush_small(inv * c.a1);
    c.a2 = flush_small(inv * c.a2);
    c
}

#[inline]
fn biquad(c: &Coefs, x0: f32, x1: f32, x2: f32, y1: f32, y2: f32) -> f32 {
    ((x0 * c.b0 + x1 * c.b1 + c.b2 * x2) - c.a1 * y1) - c.a2 * y2
}

// -----------------------------------------------------------------------------------------------------------------
// Equalizer (FLM module 3)

#[derive(Clone, Copy, Default)]
struct Lanes {
    x1: [f32; 4],
    x2: [f32; 4],
    y1: [f32; 4],
    y2: [f32; 4],
}

pub struct Equalizer {
    fs: f64,
    st: [Lanes; 2],
    coef: [[Coefs; 4]; 2],
    last: [f32; EQ_PARAMS],
    dirty: bool,
    gate: SilenceGate,
}

impl Default for Equalizer {
    fn default() -> Self {
        Self::new()
    }
}

impl Equalizer {
    pub fn new() -> Self {
        Self {
            fs: 44100.0,
            st: [Lanes::default(); 2],
            coef: [[Coefs::default(); 4]; 2],
            last: [0.0; EQ_PARAMS],
            dirty: true,
            gate: SilenceGate::default(),
        }
    }

    fn step(s: &mut Lanes, c: &[Coefs; 4], x: f32) -> f32 {
        let input = [s.y1[1], s.y1[2], s.y1[3], x];
        let mut y = [0.0f32; 4];
        for k in 0..4 {
            y[k] = biquad(&c[k], input[k], s.x1[k], s.x2[k], s.y1[k], s.y2[k]);
        }
        s.x2 = s.x1;
        s.x1 = input;
        s.y2 = s.y1;
        s.y1 = y;
        y[0]
    }

    fn design(&mut self, p: &EffectParams) {
        self.dirty = false;
        for k in 0..EQ_PARAMS {
            self.last[k] = p[k];
        }
        let rate = (self.fs + self.fs) as f32;
        for b in 0..4 {
            let kind = ((p[4 * b + 3] * 2.0) as i32).clamp(0, 2);
            let mut hz = 2.0f64.powf(p[4 * b + 1] as f64 * 9.25 + 5.0) as f32;
            if hz <= 0.0 {
                hz = 0.0;
            }
            let mut oct = p[4 * b + 2] * 7.0 + 0.25;
            if oct <= 0.0001 {
                oct = 0.0001;
            }
            let db = (p[4 * b] - 0.5) * 24.0;
            let mode = (p[16 + b] * 4.0) as i32;
            let mut gl = 1.0f32;
            let mut gr = 1.0f32;
            match mode {
                1 => gr = 0.0,
                2 => gl = 0.0,
                3 => gr = -1.0,
                4 => gl = -1.0,
                _ => {}
            }
            self.coef[0][b] = design_band(kind, hz, db * gl, oct, rate);
            self.coef[1][b] = design_band(kind, hz, db * gr, oct, rate);
        }
    }
}

impl Effect for Equalizer {
    fn prepare(&mut self, sample_rate: f64) {
        self.fs = if sample_rate > 0.0 { sample_rate } else { 44100.0 };
        self.gate.prepare(self.fs, 10.0);
        self.reset();
    }

    fn reset(&mut self) {
        self.st = [Lanes::default(); 2];
        self.dirty = true;
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, p: &EffectParams, _bpm: f64) {
        for k in 0..EQ_PARAMS {
            if p[k] != self.last[k] {
                self.dirty = true;
            }
        }
        let mut clear = false;
        let on = self.gate.run(left, right, n, &mut clear);
        if clear {
            self.st = [Lanes::default(); 2];
        }
        if !on {
            return;
        }
        if self.dirty {
            self.design(p);
        }
        let stereo = right.len() >= n;
        for i in 0..n {
            let xl = (left[i] as f64 + TINY) as f32;
            let xr = (if stereo { right[i] } else { left[i] } as f64 + TINY) as f32;
            Self::step(&mut self.st[0], &self.coef[0], xl);
            Self::step(&mut self.st[1], &self.coef[1], xr);
            left[i] = Self::step(&mut self.st[0], &self.coef[0], xl);
            let yr = Self::step(&mut self.st[1], &self.coef[1], xr);
            if stereo {
                right[i] = yr;
            }
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

// -----------------------------------------------------------------------------------------------------------------
// Graphic EQ (FLM module 7)

pub const GRAPHIC_CENTRES: [f32; 8] = [80.0, 160.0, 375.0, 750.0, 1500.0, 3000.0, 6000.0, 12000.0];

#[derive(Clone, Copy, Default)]
struct Pair {
    x1: [f32; 2],
    x2: [f32; 2],
    y1: [f32; 2],
    y2: [f32; 2],
}

pub struct GraphicEq {
    fs: f64,
    st: [[Pair; 4]; 2],
    coef: [Coefs; 8],
    last: [f32; GRAPHIC_EQ_PARAMS],
    dirty: bool,
    gate: SilenceGate,
}

impl Default for GraphicEq {
    fn default() -> Self {
        Self::new()
    }
}

impl GraphicEq {
    pub fn new() -> Self {
        Self {
            fs: 44100.0,
            st: [[Pair::default(); 4]; 2],
            coef: [Coefs::default(); 8],
            last: [0.0; GRAPHIC_EQ_PARAMS],
            dirty: true,
            gate: SilenceGate::default(),
        }
    }

    fn run(s: &mut [Pair; 4], coef: &[Coefs; 8], mut x: f32) -> f32 {
        for g in 0..4 {
            let q = &mut s[g];
            let in1 = q.y2[0];
            let y0 = biquad(&coef[2 * g], x, q.x1[0], q.x2[0], q.y1[0], q.y2[0]);
            let y1 = biquad(&coef[2 * g + 1], in1, q.x1[1], q.x2[1], q.y1[1], q.y2[1]);
            q.x2 = q.x1;
            q.x1 = [x, in1];
            q.y2 = q.y1;
            q.y1 = [y0, y1];
            x = y1;
        }
        x
    }
}

impl Effect for GraphicEq {
    fn prepare(&mut self, sample_rate: f64) {
        self.fs = if sample_rate > 0.0 { sample_rate } else { 44100.0 };
        self.gate.prepare(self.fs, 10.0);
        self.reset();
    }

    fn reset(&mut self) {
        self.st = [[Pair::default(); 4]; 2];
        self.dirty = true;
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, p: &EffectParams, _bpm: f64) {
        for k in 0..GRAPHIC_EQ_PARAMS {
            if p[k] != self.last[k] {
                self.dirty = true;
            }
        }
        let mut clear = false;
        let on = self.gate.run(left, right, n, &mut clear);
        if clear {
            self.st = [[Pair::default(); 4]; 2];
        }
        if !on {
            return;
        }
        if self.dirty {
            self.dirty = false;
            for b in 0..8 {
                self.last[b] = p[b];
                let kind = if b == 0 { 0 } else if b == 7 { 2 } else { 1 };
                self.coef[b] = design_band(kind, GRAPHIC_CENTRES[b], p[b] * 24.0 - 12.0, 1.0, self.fs as f32);
            }
        }
        let stereo = right.len() >= n;
        for i in 0..n {
            let xl = (left[i] as f64 + TINY) as f32;
            let xr = (if stereo { right[i] } else { left[i] } as f64 + TINY) as f32;
            left[i] = Self::run(&mut self.st[0], &self.coef, xl);
            let yr = Self::run(&mut self.st[1], &self.coef, xr);
            if stereo {
                right[i] = yr;
            }
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

// -----------------------------------------------------------------------------------------------------------------
// Filter (FLM module 9)

pub struct Filter {
    fs: f64,
    st: [[Pair; 4]; 2],
    c: Coefs,
    zero: f32,
    level: f32,
    kind: i32,
    pairs: usize,
    last: [f32; 3],
    dirty: bool,
    gate: SilenceGate,
}

impl Default for Filter {
    fn default() -> Self {
        Self::new()
    }
}

impl Filter {
    pub fn new() -> Self {
        Self {
            fs: 44100.0,
            st: [[Pair::default(); 4]; 2],
            c: Coefs::default(),
            zero: 2.0,
            level: 0.8,
            kind: 0,
            pairs: 2,
            last: [-1.0; 3],
            dirty: true,
            gate: SilenceGate::default(),
        }
    }

    fn run(s: &mut [Pair; 4], pairs: usize, kind: i32, c: &Coefs, zero: f32, mut x: f32) -> f32 {
        for g in 0..pairs {
            let q = &mut s[g];
            let input = [x, q.y1[0]];
            let mut y = [0.0f32; 2];
            for k in 0..2 {
                if kind == 1 {
                    y[k] = ((input[k] - q.x2[k]) * c.b0 + c.a1 * q.y1[k]) - c.a2 * q.y2[k];
                } else {
                    y[k] = ((zero * q.x1[k] + input[k] + q.x2[k]) * c.b0 - c.a1 * q.y1[k]) - c.a2 * q.y2[k];
                }
            }
            q.x2 = q.x1;
            q.x1 = input;
            q.y2 = q.y1;
            q.y1 = y;
            x = y[1];
        }
        x
    }

    fn design(&mut self, p: &EffectParams) {
        self.dirty = false;
        for k in 0..3 {
            self.last[k] = p[k];
        }
        let hz = 2.0f64.powf(p[0] as f64 * 10.3 + 4.0) as f32;
        let q = p[1] * p[1] + p[1] * p[1] + 0.8;
        self.kind = (p[2] + p[2]) as i32;
        let rate = self.fs as f32;
        if self.kind == 1 {
            let w = hz as f64 * 6.283185307179586 / rate as f64;
            let s = w.sin();
            let cs = w.cos();
            let inv = 1.0 / ((0.5 / q as f64) * s + 1.0);
            self.c.b0 = flush_small((((s * 0.5) as f32) as f64 * inv) as f32);
            self.c.a1 = flush_small((((cs + cs) as f32) as f64 * inv) as f32);
            self.c.a2 = flush_small(((1.0 - s / (q as f64 + q as f64)) as f32 as f64 * inv) as f32);
            self.level = 1.0;
        } else if self.kind == 0 || self.kind == 2 {
            let w = hz * 6.2831855 / rate;
            let s = w.sin();
            let cs = w.cos();
            let inv = 1.0 / (s + q);
            self.c.b0 = flush_small((if self.kind == 0 { 1.0 - cs } else { cs + 1.0 }) / (s / q + 2.0));
            self.c.a1 = flush_small(cs * inv * q * -2.0);
            self.c.a2 = flush_small((q - s) * inv);
            self.zero = if self.kind == 0 { 2.0 } else { -2.0 };
            self.level = if self.kind == 0 { 0.8f64.powf(self.pairs as f64) as f32 } else { 1.0 };
        }
    }
}

impl Effect for Filter {
    fn prepare(&mut self, sample_rate: f64) {
        self.fs = if sample_rate > 0.0 { sample_rate } else { 44100.0 };
        self.gate.prepare(self.fs, 6.0);
        self.reset();
    }

    fn reset(&mut self) {
        self.st = [[Pair::default(); 4]; 2];
        self.dirty = true;
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, p: &EffectParams, _bpm: f64) {
        if p[0] != self.last[0] || p[1] != self.last[1] || p[2] != self.last[2] {
            self.dirty = true;
        }
        let slope = (p[3] + p[3]) as i32;
        self.pairs = if slope == 0 {
            1
        } else if slope == 1 {
            2
        } else if slope == 2 {
            4
        } else {
            self.pairs
        };
        let mut clear = false;
        let on = self.gate.run(left, right, n, &mut clear);
        if clear {
            self.st = [[Pair::default(); 4]; 2];
        }
        if !on {
            return;
        }
        if self.dirty {
            self.design(p);
        }
        let stereo = right.len() >= n;
        for i in 0..n {
            let xl = (left[i] as f64 + TINY) as f32;
            let xr = (if stereo { right[i] } else { left[i] } as f64 + TINY) as f32;
            left[i] = Self::run(&mut self.st[0], self.pairs, self.kind, &self.c, self.zero, xl) * self.level;
            let yr = Self::run(&mut self.st[1], self.pairs, self.kind, &self.c, self.zero, xr) * self.level;
            if stereo {
                right[i] = yr;
            }
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

// -----------------------------------------------------------------------------------------------------------------
// factories, laws, texts

pub fn make_eq() -> Box<dyn Effect> {
    Box::new(Equalizer::new())
}
pub fn make_graphic_eq() -> Box<dyn Effect> {
    Box::new(GraphicEq::new())
}
pub fn make_filter() -> Box<dyn Effect> {
    Box::new(Filter::new())
}

pub fn eq_kind(v: f32) -> i32 {
    ((v * 2.0) as i32).clamp(0, 2)
}
pub fn eq_channel_mode(v: f32) -> i32 {
    ((v * 4.0) as i32).clamp(0, 4)
}
pub fn eq_hz(v: f32) -> f64 {
    2.0f64.powf(v as f64 * 9.25 + 5.0)
}
pub fn eq_octaves(v: f32) -> f64 {
    ((v * 7.0 + 0.25) as f64).max(0.0001)
}
pub fn filter_hz_of(v: f32) -> f64 {
    2.0f64.powf(v as f64 * 10.3 + 4.0)
}
pub fn filter_q_of(v: f32) -> f64 {
    (v * v + v * v + 0.8) as f64
}
pub fn filter_type(v: f32) -> i32 {
    ((v + v) as i32).clamp(0, 2)
}
pub fn filter_pairs(v: f32) -> usize {
    let s = (v + v) as i32;
    if s <= 0 {
        1
    } else if s == 1 {
        2
    } else {
        4
    }
}

pub fn eq_band_coefficients(kind: i32, hz: f64, shown_db: f64, octaves: f64, rate: f64) -> [f64; 5] {
    let c = design_band(kind, hz as f32, shown_db as f32, octaves as f32, rate as f32);
    [c.b0 as f64, c.b1 as f64, c.b2 as f64, c.a1 as f64, c.a2 as f64]
}

fn hz_text(hz: f64) -> String {
    if hz < 1000.0 {
        format!("{hz:.1} Hz")
    } else {
        format!("{:.2} kHz", hz * 0.001)
    }
}

pub fn eq_param_text(param: i32, v: f32) -> String {
    if param < 0 || param >= EQ_PARAMS as i32 {
        return String::new();
    }
    if param >= 16 {
        const NAMES: [&str; 5] = ["Both", "Left", "Right", "Left + / right -", "Left - / right +"];
        return NAMES[eq_channel_mode(v) as usize].into();
    }
    match param % 4 {
        0 => format!("{:.1} dB", (v * 24.0 - 12.0) as f64),
        1 => hz_text(eq_hz(v)),
        2 => format!("{:.2} oct", eq_octaves(v)),
        _ => {
            const NAMES: [&str; 3] = ["Low shelf", "Peak", "High shelf"];
            NAMES[eq_kind(v) as usize].into()
        }
    }
}

pub fn graphic_eq_param_text(param: i32, v: f32) -> String {
    if param < 0 || param >= GRAPHIC_EQ_PARAMS as i32 {
        return String::new();
    }
    format!("{:.1} dB", (v * 24.0 - 12.0) as f64)
}

pub fn filter_param_text(param: i32, v: f32) -> String {
    match param {
        0 => format!("{:.1} Hz", filter_hz_of(v)),
        1 => format!("{:.2}", filter_q_of(v)),
        2 => {
            const NAMES: [&str; 3] = ["LP", "BP", "HP"];
            NAMES[filter_type(v) as usize].into()
        }
        3 => {
            const NAMES: [&str; 3] = ["24 dB/O", "48 dB/O", "96 dB/O"];
            let p = filter_pairs(v);
            NAMES[if p == 1 { 0 } else if p == 2 { 1 } else { 2 }].into()
        }
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f64, b: f64, tol: f64) -> bool {
        (a - b).abs() <= tol
    }

    #[test]
    fn laws_and_texts() {
        assert!(near(eq_hz(0.0), 32.0, 1e-9));
        assert!(near(eq_hz(1.0), 2.0f64.powf(14.25), 1e-6));
        assert!(near(eq_hz(0.07), 50.0, 1.0));
        assert!(near(eq_octaves(0.5), 3.75, 1e-6));
        assert!(near(eq_octaves(0.0), 0.25, 1e-9));
        assert_eq!(eq_kind(0.0), 0);
        assert_eq!(eq_kind(0.51), 1);
        assert_eq!(eq_kind(1.0), 2);
        assert_eq!(eq_channel_mode(0.0), 0);
        assert_eq!(eq_channel_mode(0.3), 1);
        assert_eq!(eq_channel_mode(0.5), 2);
        assert_eq!(eq_channel_mode(0.75), 3);
        assert_eq!(eq_channel_mode(1.0), 4);
        assert!(near(filter_hz_of(0.0), 16.0, 1e-9));
        assert!(near(filter_hz_of(1.0), 2.0f64.powf(14.3), 1e-6));
        assert!(near(filter_q_of(0.0), 0.8, 1e-6));
        assert!(near(filter_q_of(1.0), 2.8, 1e-6));
        assert_eq!(filter_type(0.0), 0);
        assert_eq!(filter_type(0.5), 1);
        assert_eq!(filter_type(1.0), 2);
        assert_eq!(filter_pairs(0.0), 1);
        assert_eq!(filter_pairs(0.5), 2);
        assert_eq!(filter_pairs(1.0), 4);
        let c = eq_band_coefficients(1, 1000.0, 6.0, 1.0, 88200.0);
        let w = 2.0 * std::f64::consts::PI * 1000.0 / 88200.0;
        let (c1, s1) = ((-w).cos(), (-w).sin());
        let (c2, s2) = (c1 * c1 - s1 * s1, 2.0 * c1 * s1);
        let (nr, ni) = (c[0] + c[1] * c1 + c[2] * c2, c[1] * s1 + c[2] * s2);
        let (dr, di) = (1.0 + c[3] * c1 + c[4] * c2, c[3] * s1 + c[4] * s2);
        let db = 20.0 * ((nr * nr + ni * ni).sqrt() / (dr * dr + di * di).sqrt()).log10();
        assert!(near(db, 12.0, 0.001));
        assert_eq!(eq_param_text(0, 0.75), "6.0 dB");
        assert_eq!(eq_param_text(1, 0.0), "32.0 Hz");
        assert_eq!(eq_param_text(3, 0.0), "Low shelf");
        assert_eq!(eq_param_text(16, 0.3), "Left");
        assert_eq!(graphic_eq_param_text(0, 1.0), "12.0 dB");
        assert_eq!(filter_param_text(2, 1.0), "HP");
        assert_eq!(filter_param_text(3, 0.5), "48 dB/O");
    }

    fn ir(mut fx: Box<dyn Effect>, values: &[f32], n: usize, fs: f64) -> (Vec<f32>, Vec<f32>) {
        fx.prepare(fs);
        let mut p = [0.0f32; 192];
        p[..values.len()].copy_from_slice(values);
        let mut l = vec![0.0f32; n];
        let mut r = vec![0.0f32; n];
        l[0] = 1.0;
        r[0] = 1.0;
        let mut at = 0;
        while at < n {
            let m = 512.min(n - at);
            fx.process(&mut l[at..at + m], &mut r[at..at + m], m, &p, 120.0);
            at += m;
        }
        (l, r)
    }

    #[test]
    fn equalizer_flat_is_one_sample_late() {
        const EQ_DEFAULTS: [f32; 20] = [
            0.5, 0.2, 0.5, 0.51, 0.5, 0.4, 0.5, 0.51, 0.5, 0.6, 0.5, 0.51, 0.5, 0.8, 0.5, 0.51, 0.0, 0.0, 0.0, 0.0,
        ];
        let (l, _) = ir(make_eq(), &EQ_DEFAULTS, 64, 44100.0);
        assert!(l[0].abs() < 1e-6);
        assert!((l[1] - 1.0).abs() < 1e-6);
        assert!(l[2].abs() < 1e-6);
    }

    #[test]
    fn silence_gate_passes_silence_and_restarts() {
        for make in [make_eq as fn() -> Box<dyn Effect>, make_graphic_eq, make_filter] {
            let mut fx = make();
            fx.prepare(44100.0);
            let p = [0.0f32; 192];
            let mut l = vec![0.0f32; 512];
            let mut r = vec![0.0f32; 512];
            for _ in 0..20 {
                fx.process(&mut l, &mut r, 512, &p, 120.0);
                assert!(l.iter().all(|v| *v == 0.0) && r.iter().all(|v| *v == 0.0));
            }
            let mut first = vec![0.0f32; 512];
            first[0] = 1.0;
            let mut rr = first.clone();
            fx.process(&mut first, &mut rr, 512, &p, 120.0);
            for _ in 0..(((11.0 * 44100.0) / 512.0) as usize + 2) {
                l.fill(0.0);
                r.fill(0.0);
                fx.process(&mut l, &mut r, 512, &p, 120.0);
            }
            let mut again = vec![0.0f32; 512];
            again[0] = 1.0;
            let mut rr = again.clone();
            fx.process(&mut again, &mut rr, 512, &p, 120.0);
            assert_eq!(first, again);
        }
    }

    #[test]
    fn extremes_stay_finite() {
        for fs in [44100.0, 48000.0, 96000.0] {
            for make in [make_eq as fn() -> Box<dyn Effect>, make_graphic_eq, make_filter] {
                for x in [0.0f32, 1.0] {
                    let mut fx = make();
                    fx.prepare(fs);
                    let mut p = [0.0f32; 192];
                    p[..20].fill(x);
                    let mut l: Vec<f32> = (0..4096).map(|i| (i as f32 * 0.37).sin() * 2.0 - 1.0).collect();
                    let mut r: Vec<f32> = (0..4096).map(|i| (i as f32 * 0.61).cos() * 2.0 - 1.0).collect();
                    let mut at = 0;
                    while at < 4096 {
                        fx.process(&mut l[at..at + 512], &mut r[at..at + 512], 512, &p, 120.0);
                        at += 512;
                    }
                    assert!(l.iter().chain(&r).all(|v| v.is_finite() && v.abs() < 1e7));
                }
            }
        }
    }
}

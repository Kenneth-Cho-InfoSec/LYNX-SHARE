//! Port of `src/core/FruityFilters.{h,cpp}` (FL Studio's small filters): Fruity Fast LP, Fruity Free
//! Filter and Fruity Filter — saved states, parameter texts and audio engines.
//!
//! Every parameter is FL's control over its range (value = (raw − min) / (max − min)). The x87 kernels
//! of the C++ run in 80-bit `long double`; here they run in `f64`, the crate's established stand-in for
//! the x87's 64-bit mantissa (see `fl_legacy_fx`), with the plug-ins' end-of-call tiny-value guards
//! applied at the same points. Engine calls are 512 frames, as the mixer wrappers split them.

use std::any::Any;

use lynx_dsp::effects::{Effect, EffectParams};

pub const FAST_LP_PARAMS: usize = 2;
pub const FREE_FILTER_PARAMS: usize = 5;
pub const FILTER_PARAMS: usize = 7;

const ENGINE_BLOCK: usize = 512;
const TINY: f32 = 5.9604644775390625e-08_f32; // 2^-24

fn i32_at(d: &[u8], o: usize) -> i32 {
    i32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]])
}

fn raw_from(v: f32, lo: i32, hi: i32) -> i32 {
    lo + ((v.clamp(0.0, 1.0) as f64) * (hi - lo) as f64).round() as i32
}

fn norm(raw: i32, lo: i32, hi: i32) -> f32 {
    (((raw - lo) as f64) / (hi - lo) as f64).clamp(0.0, 1.0) as f32
}

/// A control's value as the plug-ins' ProcessParam computes it: (raw − min) · (1/range) in double,
/// clamped to 0…1.
fn unit(raw: i32, lo: i32, scale: f64) -> f32 {
    (((raw - lo) as f64) * scale).clamp(0.0, 1.0) as f32
}

/// The plug-ins' end-of-call guard on an x87 state: |s| ≤ 2^-24 (or NaN) → 0, stored as a double.
fn guard(s: f64) -> f64 {
    if s.abs() > TINY as f64 { s } else { 0.0 }
}

fn round_even(v: f64) -> i32 {
    v.round_ties_even() as i32
}

const LN_601_F: f32 = 601f64.ln() as f32;
const INV_600_F: f32 = 1.0 / 600.0;

// =========================================================================== Fruity Fast LP

/// FL's raw controls; cutoff and resonance, each 0…1024.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FastLpState {
    pub cutoff: i32,
    pub reso: i32,
}

impl Default for FastLpState {
    fn default() -> Self {
        Self { cutoff: 1024, reso: 0 }
    }
}

/// i32 version (< 2), then the two raw controls, unclamped.
pub fn parse_fast_lp(d: &[u8]) -> Option<FastLpState> {
    if d.len() < 12 || i32_at(d, 0) >= 2 {
        return None;
    }
    Some(FastLpState { cutoff: i32_at(d, 4), reso: i32_at(d, 8) })
}

pub fn fast_lp_to_params(s: &FastLpState, p: &mut [f32]) {
    p[0] = norm(s.cutoff, 0, 1024);
    p[1] = norm(s.reso, 0, 1024);
}

pub fn fast_lp_from_params(p: &[f32]) -> FastLpState {
    FastLpState { cutoff: raw_from(p[0], 0, 1024), reso: raw_from(p[1], 0, 1024) }
}

pub fn fast_lp_param_text(param: i32, v01: f32) -> String {
    if param != 0 && param != 1 {
        return String::new();
    }
    format!("{}%", (v01.clamp(0.0, 1.0) * 100.0).round() as i32)
}

/// The Fast LP engine: a one-pole low-pass per channel with feedback resonance, run in f64.
#[derive(Clone, Debug)]
pub struct FastLpEngine {
    raw: FastLpState,
    c: f32,
    q: f32,
    cur: f32,
    lp: [f64; 2],
    v: [f64; 2],
}

impl Default for FastLpEngine {
    fn default() -> Self {
        Self { raw: FastLpState::default(), c: 1.0, q: 0.0, cur: 1.0, lp: [0.0; 2], v: [0.0; 2] }
    }
}

impl FastLpEngine {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set(&mut self, s: FastLpState) {
        self.raw = s;
        // cutoff: x' = (x + 1/63)·(63/64), coefficient (601^x' − 1)/600 between 0 and 1
        let x = (unit(s.cutoff, 0, 1.0 / 1024.0) + 0.0158730168f32) * 0.984375f32;
        if x >= 1.0 {
            self.c = 1.0;
        } else if !(x > 0.0) {
            self.c = 0.0;
        } else {
            self.c = (((x * LN_601_F) as f64).exp() - 1.0) as f32 * INV_600_F as f64;
            self.c = ((((x * LN_601_F) as f64).exp() - 1.0) * INV_600_F as f64) as f32;
        }
        // resonance: feedback 1 − (601^(1 − 0.625·y) − 1)/600
        let mut y = unit(s.reso, 0, 1.0 / 1024.0) * 0.625f32;
        if !(y > 0.0) {
            self.q = 0.0;
        } else {
            if y as f64 > 0.625 {
                y = 0.625f32;
            }
            self.q = 1.0 - ((((1.0f32 - y) * LN_601_F) as f64).exp() - 1.0) as f32 * (INV_600_F as f64) as f32;
            self.q = 1.0 - (((((1.0f32 - y) * LN_601_F) as f64).exp() - 1.0) * INV_600_F as f64) as f32;
        }
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize) {
        if n == 0 {
            return;
        }
        let start = self.cur;
        let mut slope = 0.0f32;
        if self.cur != self.c {
            if n >= 128 {
                slope = (self.c - self.cur) / n as f32;
                self.cur = self.c;
            } else {
                slope = (((self.c - self.cur) as f64) * (1.0 / 128.0)) as f32;
                self.cur += slope * n as f32;
                if TINY > self.cur {
                    self.cur = 0.0;
                    slope = (((-start) as f64) * (1.0 / 128.0)) as f32;
                }
            }
        }
        if self.c.to_bits() == 0x3f80_0000 && self.q.to_bits() == 0 && slope.to_bits() == 0 {
            // fully open and settled: the input passes untouched and the filter follows it
            self.lp[0] = left[n - 1] as f64;
            self.lp[1] = right[n - 1] as f64;
            return;
        }
        let (mut l0, mut l1) = (self.lp[0], self.lp[1]);
        let (mut v0, mut v1) = (self.v[0], self.v[1]);
        let mut cc = start as f64;
        let (qq, ss) = (self.q as f64, slope as f64);
        for i in 0..n {
            v0 += (left[i] as f64 - l0) * cc;
            l0 += v0;
            left[i] = l0 as f32;
            v0 *= qq;
            v1 += (right[i] as f64 - l1) * cc;
            l1 += v1;
            right[i] = l1 as f32;
            v1 *= qq;
            cc += ss;
        }
        self.v[0] = guard(v0);
        self.lp[0] = guard(l0);
        self.v[1] = guard(v1);
        self.lp[1] = guard(l1);
    }
}

// =========================================================================== Fruity Free Filter

const W44: f64 = 0.000_142_475_857_305_659_55; // 2π/44100: the design rate, fixed
const FREE_TYPES: [&str; 7] =
    ["Low pass", "Band pass", "High pass", "Notch", "Low shelf", "Peaking", "High shelf"];

/// Delphi Power (10, e): exactly 1 for e = 0, otherwise exp(e·ln 10).
fn power10(e: f64) -> f64 {
    if e == 0.0 {
        1.0
    } else {
        (e * 10f64.ln()).exp()
    }
}

fn free_freq_hz(x: f32) -> f32 {
    let e = ((x as f64) * 101f64.ln()).exp();
    (((e - 1.0) as f32) as f64 * 159.9 + 10.0) as f32
}

/// FL's raw controls: type 100…700, frequency/Q/gain 0…1024, CENTER.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FreeFilterState {
    pub ty: i32,
    pub freq: i32,
    pub q: i32,
    pub gain: i32,
    pub center: bool,
}

impl Default for FreeFilterState {
    fn default() -> Self {
        Self { ty: 100, freq: 512, q: 169, gain: 676, center: false }
    }
}

/// i32 version (< 3), 4 raw controls, then (version ≥ 2) the CENTER byte; a type below 100 is an
/// old layout (type·10) converted to the current scale.
pub fn parse_free_filter(d: &[u8]) -> Option<FreeFilterState> {
    if d.len() < 20 {
        return None;
    }
    let version = i32_at(d, 0);
    if version >= 3 {
        return None;
    }
    let mut s = FreeFilterState { ty: i32_at(d, 4), freq: i32_at(d, 8), q: i32_at(d, 12), gain: i32_at(d, 16), center: false };
    if version > 1 {
        if d.len() < 21 {
            return None;
        }
        s.center = d[20] & 1 != 0;
    }
    if s.ty < 100 {
        s.ty = 100 + round_even((((s.ty / 10) as f64 - 0.5) / 7.0) * 600.0);
    }
    Some(s)
}

pub fn free_filter_to_params(s: &FreeFilterState, p: &mut [f32]) {
    p[0] = norm(s.ty, 100, 700);
    p[1] = norm(s.freq, 0, 1024);
    p[2] = norm(s.q, 0, 1024);
    p[3] = norm(s.gain, 0, 1024);
    p[4] = if s.center { 1.0 } else { 0.0 };
}

pub fn free_filter_from_params(p: &[f32]) -> FreeFilterState {
    FreeFilterState {
        ty: raw_from(p[0], 100, 700),
        freq: raw_from(p[1], 0, 1024),
        q: raw_from(p[2], 0, 1024),
        gain: raw_from(p[3], 0, 1024),
        center: p[4] >= 0.5,
    }
}

fn free_type_index(x: f32) -> i32 {
    (round_even((x * 7.0f32) as f64 - 0.5) + 1).clamp(1, 7)
}

pub fn free_filter_param_text(param: i32, v01: f32) -> String {
    let x = v01.clamp(0.0, 1.0);
    match param {
        0 => FREE_TYPES[(free_type_index(x) - 1) as usize].to_string(),
        1 => format!("{} Hz", free_freq_hz(x).round() as i32),
        2 => format!("{}%", (x * 100.0).round() as i32),
        3 => format!("{:+.1} dB", (x * 36.0f32 - 18.0f32) as f64),
        4 => if x >= 0.5 { "On".into() } else { "Off".into() },
        _ => String::new(),
    }
}

/// The Free Filter engine: a biquad (always designed for 44.1 kHz) plus the optional CENTER
/// DC blocker. A fresh engine carries the default controls.
#[derive(Clone, Debug)]
pub struct FreeFilterEngine {
    raw: FreeFilterState,
    ty: i32,
    freq: f32,
    q: f32,
    gain: f32,
    co: [f32; 5],
    st: [f32; 8],
    dc_c: f32,
    dc_q: f32,
    dc: [f64; 4],
}

impl Default for FreeFilterEngine {
    fn default() -> Self {
        let mut e = Self {
            raw: FreeFilterState::default(),
            ty: 1,
            freq: 0.0,
            q: 0.0,
            gain: 0.0,
            co: [0.0; 5],
            st: [0.0; 8],
            dc_c: 0.0,
            dc_q: 0.96,
            dc: [0.0; 4],
        };
        let d = FreeFilterState::default();
        e.param(0, d.ty);
        e.param(1, d.freq);
        e.param(2, d.q);
        e.param(3, d.gain);
        e
    }
}

impl FreeFilterEngine {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn prepare(&mut self, sample_rate: i32) {
        self.dc_c = (1.007_023_499_999_999_8 / f64::from(sample_rate.max(1))) as f32;
        self.dc_q = 0.96;
        self.dc = [0.0; 4];
    }

    pub fn set(&mut self, s: FreeFilterState) {
        self.raw.center = s.center;
        if s.ty != self.raw.ty {
            self.param(0, s.ty);
        }
        if s.freq != self.raw.freq {
            self.param(1, s.freq);
        }
        if s.q != self.raw.q {
            self.param(2, s.q);
        }
        if s.gain != self.raw.gain {
            self.param(3, s.gain);
        }
    }

    fn param(&mut self, k: i32, v: i32) {
        match k {
            0 => {
                self.raw.ty = v;
                let t = free_type_index(unit(v, 100, 1.0 / 600.0));
                if t != self.ty {
                    self.ty = t;
                    self.st = [0.0; 8]; // a new type starts from a cleared filter
                }
            }
            1 => {
                self.raw.freq = v;
                self.freq = free_freq_hz(unit(v, 0, 1.0 / 1024.0));
            }
            2 => {
                self.raw.q = v;
                self.q = unit(v, 0, 1.0 / 1024.0);
            }
            _ => {
                self.raw.gain = v;
                self.gain = unit(v, 0, 1.0 / 1024.0) * 36.0f32 + -18.0f32;
            }
        }
        self.design();
    }

    fn design(&mut self) {
        if self.freq > 22000.0 {
            self.freq = 22000.0;
        }
        let mut w = self.freq as f64 * W44;
        if w < 0.0004 {
            w = 0.0004;
        }
        let (sn, cs) = (w.sin(), w.cos());
        let a_amp;
        let al;
        if self.ty == 6 {
            a_amp = power10(self.gain as f64 * 0.025);
            let e = ((self.q as f64) * 1001f64.ln()).exp();
            al = sn / ((((e - 1.0) as f32) as f64 * 0.0999 + 0.1) * 2.0);
        } else if self.ty == 5 || self.ty == 7 {
            a_amp = power10(self.gain as f64 * 0.025);
            al = ((a_amp * a_amp + 1.0) / (self.q as f64 * 1.9 + 0.1) - (a_amp - 1.0) * (a_amp - 1.0)).sqrt();
        } else {
            a_amp = 0.0;
            al = sn / (self.q as f64 * 18.9 + 0.1) / 2.0;
            al = sn / (((self.q as f64) * 18.9 + 0.1) * 2.0);
        }
        let (b0, b1, b2, a1, a2) = (&mut self.co[0], &mut self.co[1], &mut self.co[2], &mut self.co[3], &mut self.co[4]);
        if self.ty == 5 || self.ty == 7 {
            let a = a_amp;
            let k = (a - 1.0) * cs;
            let be = al * sn;
            if self.ty == 5 {
                // low shelf
                let d = 1.0 / (a + 1.0 + k + be);
                *a1 = (d * ((a - 1.0) + (a + 1.0) * cs) * -2.0) as f32;
                *a2 = (d * ((a + 1.0 + k) - be)) as f32;
                *b1 = (d * a * 2.0 * ((a - 1.0) - (a + 1.0) * cs)) as f32;
                *b0 = (d * a * (((a + 1.0) - k) + be)) as f32;
                *b2 = (d * a * (((a + 1.0) - k) - be)) as f32;
            } else {
                // high shelf
                let d = 1.0 / (((a + 1.0) - k) + be);
                *a1 = (d * ((a - 1.0) - (a + 1.0) * cs) * 2.0) as f32;
                *a2 = (d * (((a + 1.0) - k) - be)) as f32;
                *b1 = (d * a * -2.0 * ((a - 1.0) + (a + 1.0) * cs)) as f32;
                *b0 = (d * a * (a + 1.0 + k + be)) as f32;
                *b2 = (d * a * ((a + 1.0 + k) - be)) as f32;
            }
            return;
        }
        if self.ty == 6 {
            // peaking
            let a = a_amp;
            let d = 1.0 / (al / a + 1.0);
            *a1 = (d * cs * -2.0) as f32;
            *a2 = (d * (1.0 - al / a)) as f32;
            *b1 = *a1;
            *b0 = (d * (al * a + 1.0)) as f32;
            *b2 = (d * (1.0 - al * a)) as f32;
            return;
        }
        let d = 1.0 / (al + 1.0);
        *a1 = (d * cs * -2.0) as f32;
        *a2 = (d * (1.0 - al)) as f32;
        if self.ty == 1 {
            // low pass
            *b1 = (d * (1.0 - cs)) as f32;
            *b0 = *b1 * 0.5f32;
            *b2 = *b0;
        } else if self.ty == 2 {
            // band pass
            *b1 = 0.0;
            *b0 = (d * al) as f32;
            *b2 = (d * -al) as f32;
        } else if self.ty == 3 {
            // high pass
            *b1 = (d * -(cs + 1.0)) as f32;
            *b0 = -*b1 * 0.5f32;
            *b2 = *b0;
        } else {
            // notch
            *b1 = *a1;
            *b0 = d as f32;
            *b2 = d as f32;
        }
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize) {
        if n == 0 {
            return;
        }
        let (b0, b1, b2, a1, a2) =
            (self.co[0] as f64, self.co[1] as f64, self.co[2] as f64, self.co[3] as f64, self.co[4] as f64);
        for i in 0..n {
            for ch in 0..2 {
                let io = if ch == 0 { left } else { right };
                let x2 = self.st[2 + ch] as f64;
                let x1 = self.st[ch] as f64;
                self.st[2 + ch] = self.st[ch];
                let mut acc = x1 * b1 + x2 * b2;
                let y2 = self.st[6 + ch] as f64;
                let y1 = self.st[4 + ch] as f64;
                self.st[6 + ch] = self.st[4 + ch];
                acc -= y1 * a1;
                acc -= y2 * a2;
                let x = io[i];
                self.st[ch] = x;
                acc += x as f64 * b0;
                self.st[4 + ch] = acc as f32;
                io[i] = self.st[4 + ch];
            }
        }
        for v in &mut self.st {
            if v.abs() < TINY {
                *v = 0.0;
            }
        }
        if !self.raw.center {
            return;
        }
        self.center_dc(left, right, n);
    }

    fn center_dc(&mut self, left: &mut [f32], right: &mut [f32], n: usize) {
        let (mut l0, mut l1, mut v0, mut v1) = (self.dc[0], self.dc[1], self.dc[2], self.dc[3]);
        let (c, qq) = (self.dc_c as f64, self.dc_q as f64);
        for i in 0..n {
            let xl = left[i] as f64;
            v0 += (xl - l0) * c;
            l0 += v0;
            v0 *= qq;
            left[i] = (xl - l0) as f32;
            let xr = right[i] as f64;
            v1 += (xr - l1) * c;
            l1 += v1;
            v1 *= qq;
            right[i] = (xr - l1) as f32;
        }
        self.dc[0] = guard(l0);
        self.dc[1] = guard(l1);
        self.dc[2] = guard(v0);
        self.dc[3] = guard(v1);
    }
}

// =========================================================================== Fruity Filter

/// FL's raw controls: cutoff, resonance, LP/BP/HP gains (0…1024), ×2 flag, CENTER.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FilterState {
    pub raw: [i32; 6],
    pub center: bool,
}

impl Default for FilterState {
    fn default() -> Self {
        Self { raw: [1024, 205, 1024, 0, 512, 0], center: false }
    }
}

/// i32 version (< 3), 6 raw controls, then (version ≥ 2) the CENTER byte.
pub fn parse_filter(d: &[u8]) -> Option<FilterState> {
    if d.len() < 28 {
        return None;
    }
    let version = i32_at(d, 0);
    if version >= 3 {
        return None;
    }
    let mut s = FilterState::default();
    for i in 0..6 {
        s.raw[i] = i32_at(d, 4 + 4 * i);
    }
    if version > 1 {
        if d.len() < 29 {
            return None;
        }
        s.center = d[28] & 1 != 0;
    }
    Some(s)
}

pub fn filter_to_params(s: &FilterState, p: &mut [f32]) {
    for i in 0..5 {
        p[i] = norm(s.raw[i], 0, 1024);
    }
    p[5] = if s.raw[5] == 1 { 1.0 } else { 0.0 };
    p[6] = if s.center { 1.0 } else { 0.0 };
}

pub fn filter_from_params(p: &[f32]) -> FilterState {
    let mut s = FilterState::default();
    for i in 0..5 {
        s.raw[i] = raw_from(p[i], 0, 1024);
    }
    s.raw[5] = if p[5] >= 0.5 { 1 } else { 0 };
    s.center = p[6] >= 0.5;
    s
}

pub fn filter_param_text(param: i32, v01: f32) -> String {
    let x = v01.clamp(0.0, 1.0);
    if param == 0 {
        // the SVF coefficient f gives fc = fs/π · asin(f/2), shown at 44.1 kHz
        let f = (((x as f64) * 26f64.ln()).exp() - 1.0) as f32 as f64 * 0.04;
        let f = ((((x as f64) * 26f64.ln()).exp() - 1.0) as f32 as f64 * 0.04) as f32 as f64;
        let _ = f;
        let f = (((((x as f64) * 26f64.ln()).exp() - 1.0) as f32) as f64 * 0.04) as f32 as f64;
        format!("{} Hz", (44100.0 / std::f64::consts::PI * (f / 2.0).min(1.0).asin()).round() as i32)
    } else if param == 1 || (2..=4).contains(&param) {
        format!("{}%", (x * 100.0).round() as i32)
    } else if param == 5 || param == 6 {
        if x >= 0.5 {
            "On".into()
        } else {
            "Off".into()
        }
    } else {
        String::new()
    }
}

const RAMP24: f32 = f32::from_bits(0x3380_0001); // the smoothers' floor: the float just above 2^-24

/// The plugin's parameter smoother over one call: start value and per-sample step (FL's 128-sample glide).
fn glide(cur: &mut f32, target: f32, n: usize, start: &mut f32, step: &mut f32) {
    *start = *cur;
    if *cur == target {
        *step = 0.0;
    } else if n < 128 {
        *step = (((target - *cur) as f64) * (1.0 / 128.0)) as f32;
        *cur += *step * n as f32;
        if RAMP24 > *cur {
            *cur = 0.0;
            *step = (((-*start) as f64) * (1.0 / 128.0)) as f32;
        }
    } else {
        *step = (target - *cur) / n as f32;
        *cur = target;
    }
}

/// The Fruity Filter engine: a stereo state-variable filter with LP/BP/HP output mix, an optional
/// second section (×2) and the CENTER DC blocker. A fresh engine has its smoothers settled.
#[derive(Clone, Debug)]
pub struct FilterEngine {
    raw: FilterState,
    twice: bool,
    target: [f32; 5],
    cur: [f32; 5],
    st: [f32; 12],
    dc_c: f32,
    dc_q: f32,
    dc: [f64; 4],
}

impl Default for FilterEngine {
    fn default() -> Self {
        let mut e = Self {
            raw: FilterState::default(),
            twice: false,
            target: [0.0; 5],
            cur: [0.0; 5],
            st: [0.0; 12],
            dc_c: 0.0,
            dc_q: 0.96,
            dc: [0.0; 4],
        };
        let d = FilterState::default();
        for k in 0..6 {
            e.param(k, d.raw[k]);
        }
        e.cur = e.target;
        e
    }
}

impl FilterEngine {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn prepare(&mut self, sample_rate: i32) {
        self.dc_c = (1.007_023_499_999_999_8 / f64::from(sample_rate.max(1))) as f32;
        self.dc_q = 0.96;
        self.dc = [0.0; 4];
    }

    pub fn set(&mut self, s: FilterState) {
        self.raw.center = s.center;
        for k in 0..6 {
            if s.raw[k] != self.raw.raw[k] {
                self.param(k, s.raw[k]);
            }
        }
    }

    fn param(&mut self, k: usize, v: i32) {
        self.raw.raw[k] = v;
        if k == 5 {
            if self.twice != (v == 1) {
                self.twice = v == 1;
                self.st = [0.0; 12];
            }
            return;
        }
        let x = unit(v, 0, 1.0 / 1024.0);
        if k == 0 {
            // f = (26^x − 1)·0.04
            self.target[0] = ((((x as f64) * 26f64.ln()).exp() - 1.0) as f32 as f64 * 0.04) as f32;
        } else if k == 1 {
            // damping 1 − 0.8x
            self.target[1] = (1.0 - x as f64 * 0.8) as f32;
        } else {
            // output gains (11^x − 1)/10
            self.target[k] = (((x as f64) * 11f64.ln()).exp() - 1.0) as f32 / 10.0f32;
        }
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize) {
        if n == 0 {
            return;
        }
        let mut c = [0.0f32; 5];
        let mut step = [0.0f32; 5];
        let mut moving = false;
        for k in 0..5 {
            glide(&mut self.cur[k], self.target[k], n, &mut c[k], &mut step[k]);
            moving = moving || step[k].to_bits() != 0;
        }
        for i in 0..n {
            if moving {
                for k in 0..5 {
                    c[k] += step[k];
                }
            }
            let (f, q, g1, g2, g3) = (c[0], c[1], c[2], c[3], c[4]);
            for ch in 0..2 {
                let io = if ch == 0 { left } else { right };
                let lo = &mut self.st[ch];
                let ba = &mut self.st[4 + ch];
                let hi = &mut self.st[8 + ch];
                *lo = *lo + f * *ba;
                *hi = (io[i] - *lo) - q * *ba;
                *ba = f * *hi + *ba;
                let mut o = (*lo * g1 + *ba * g2) + *hi * g3;
                if self.twice {
                    // a second section, damping 1, on the first one's mix
                    let mut l2v = self.st[2 + ch];
                    let mut b2v = self.st[6 + ch];
                    let mut h2v = self.st[10 + ch];
                    l2v += f * b2v;
                    h2v = (o - l2v) - b2v;
                    b2v = f * h2v + b2v;
                    o = (l2v * g1 + b2v * g2) + h2v * g3;
                    self.st[2 + ch] = l2v;
                    self.st[6 + ch] = b2v;
                    self.st[10 + ch] = h2v;
                }
                io[i] = o;
            }
        }
        for k in 0..12 {
            if (self.twice || k < 6) && self.st[k].to_bits() & 0x7fff_ffff < 0x3380_0000 {
                self.st[k] = 0.0;
            }
        }
        if !self.raw.center {
            return;
        }
        self.center_dc(left, right, n);
    }

    fn center_dc(&mut self, left: &mut [f32], right: &mut [f32], n: usize) {
        let (mut l0, mut l1, mut v0, mut v1) = (self.dc[0], self.dc[1], self.dc[2], self.dc[3]);
        let (cc, qq) = (self.dc_c as f64, self.dc_q as f64);
        for i in 0..n {
            let xl = left[i] as f64;
            v0 += (xl - l0) * cc;
            l0 += v0;
            v0 *= qq;
            left[i] = (xl - l0) as f32;
            let xr = right[i] as f64;
            v1 += (xr - l1) * cc;
            l1 += v1;
            v1 *= qq;
            right[i] = (xr - l1) as f32;
        }
        self.dc[0] = guard(l0);
        self.dc[1] = guard(l1);
        self.dc[2] = guard(v0);
        self.dc[3] = guard(v1);
    }
}

// =========================================================================== mixer effects

fn run_blocks(engine: &mut dyn FnMut(&mut [f32], &mut [f32], usize), left: &mut [f32], right: &mut [f32], n: usize) {
    let mut done = 0;
    while done < n {
        let m = ENGINE_BLOCK.min(n - done);
        engine(&mut left[done..], &mut right[done..], m);
        done += m;
    }
}

/// The `Effect` wrapper for Fruity Fast LP: a fresh plugin (default controls), then the state's.
pub struct FastLpEffect {
    engine: FastLpEngine,
    current: FastLpState,
    ready: bool,
}

impl Default for FastLpEffect {
    fn default() -> Self {
        Self { engine: FastLpEngine::default(), current: FastLpState::default(), ready: false }
    }
}

impl Effect for FastLpEffect {
    fn prepare(&mut self, _sample_rate: f64) {
        self.ready = false;
    }

    fn reset(&mut self) {} // the plugin has no flush

    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, params: &EffectParams, _bpm: f64) {
        let s = fast_lp_from_params(params);
        if !self.ready {
            self.engine = FastLpEngine::default();
            self.engine.set(FastLpState::default());
            self.ready = true;
            self.engine.set(s);
            self.current = s;
        } else if s.cutoff != self.current.cutoff || s.reso != self.current.reso {
            self.engine.set(s);
            self.current = s;
        }
        let mut done = 0;
        while done < n {
            let m = ENGINE_BLOCK.min(n - done);
            self.engine.process(&mut left[done..], &mut right[done..], m);
            done += m;
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

pub fn make_fast_lp() -> Box<dyn Effect> {
    Box::new(FastLpEffect::default())
}

/// The `Effect` wrapper for the Free Filter.
pub struct FreeFilterEffect {
    engine: FreeFilterEngine,
    rate: i32,
    ready: bool,
}

impl Default for FreeFilterEffect {
    fn default() -> Self {
        Self { engine: FreeFilterEngine::default(), rate: 44100, ready: false }
    }
}

impl Effect for FreeFilterEffect {
    fn prepare(&mut self, sample_rate: f64) {
        self.rate = sample_rate.round() as i32;
        self.ready = false;
    }

    fn reset(&mut self) {} // the plugin's flush leaves the filter as it is

    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, params: &EffectParams, _bpm: f64) {
        let s = free_filter_from_params(params);
        if !self.ready {
            self.engine = FreeFilterEngine::default();
            self.engine.prepare(self.rate);
            self.ready = true;
        }
        self.engine.set(s);
        let mut done = 0;
        while done < n {
            let m = ENGINE_BLOCK.min(n - done);
            self.engine.process(&mut left[done..], &mut right[done..], m);
            done += m;
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

pub fn make_free_filter() -> Box<dyn Effect> {
    Box::new(FreeFilterEffect::default())
}

/// The `Effect` wrapper for Fruity Filter.
pub struct FilterEffect {
    engine: FilterEngine,
    rate: i32,
    ready: bool,
}

impl Default for FilterEffect {
    fn default() -> Self {
        Self { engine: FilterEngine::default(), rate: 44100, ready: false }
    }
}

impl Effect for FilterEffect {
    fn prepare(&mut self, sample_rate: f64) {
        self.rate = sample_rate.round() as i32;
        self.ready = false;
    }

    fn reset(&mut self) {} // the plugin's flush leaves the filter as it is

    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, params: &EffectParams, _bpm: f64) {
        let s = filter_from_params(params);
        if !self.ready {
            self.engine = FilterEngine::default();
            self.engine.prepare(self.rate);
            self.ready = true;
        }
        self.engine.set(s);
        let mut done = 0;
        while done < n {
            let m = ENGINE_BLOCK.min(n - done);
            self.engine.process(&mut left[done..], &mut right[done..], m);
            done += m;
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

pub fn make_filter() -> Box<dyn Effect> {
    Box::new(FilterEffect::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn i32s(v: &[i32]) -> Vec<u8> {
        let mut out = Vec::new();
        for x in v {
            out.extend_from_slice(&x.to_le_bytes());
        }
        out
    }

    fn hex_state(h: &str) -> Vec<u8> {
        (0..h.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&h[i..i + 2], 16).unwrap())
            .collect()
    }

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() <= 2.0e-5 * b.abs().max(1.0)
    }

    /// The C++ `fruity_fast_lp_free_filter_filter` test's own input (tests.cpp): blocks of
    /// 1024 + 1024 + 2048 through the 512-frame wrapper.
    fn via_effect(fx: &mut dyn Effect, params: &EffectParams) -> (Vec<f32>, Vec<f32>) {
        let mut l: Vec<f32> = (0..4096).map(|n| (((n as i32 * 37) % 200 - 100) as f64 / 60.0) as f32).collect();
        let mut r: Vec<f32> = (0..4096).map(|n| (((n as i32 * 53) % 170 - 85) as f64 / 50.0) as f32).collect();
        fx.prepare(44100.0);
        fx.process(&mut l, &mut r, 1024, params, 120.0);
        fx.process(&mut l[1024..], &mut r[1024..], 1024, params, 120.0);
        fx.process(&mut l[2048..], &mut r[2048..], 2048, params, 120.0);
        (l, r)
    }

    fn check_gold(l: &[f32], r: &[f32], gold: &[(usize, f32, f32)]) {
        for (i, gl, gr) in gold {
            assert!(near(l[*i], *gl) && near(r[*i], *gr), "frame {i}: ({}, {}) != ({gl}, {gr})", l[*i], r[*i]);
        }
    }

    fn params_of(p: &[f32]) -> EffectParams {
        let mut out = [0.0f32; lynx_dsp::effects::MAX_EFFECT_PARAMS];
        out[..p.len()].copy_from_slice(p);
        out
    }

    // ---- C++ goldens (tests.cpp `fruity_fast_lp_free_filter_filter`, DLL outputs at 44.1 kHz) ----

    #[test]
    fn fast_lp_goldens() {
        let s = parse_fast_lp(&hex_state("01000000e0010000bc020000")).unwrap();
        assert_eq!(s, FastLpState { cutoff: 480, reso: 700 });
        let mut p = [0.0; FAST_LP_PARAMS];
        fast_lp_to_params(&s, &mut p);
        let (l, r) = via_effect(&mut make_fast_lp(), &params_of(&p));
        check_gold(
            &l,
            &r,
            &[
                (100, -2.87620616, 1.54139066),
                (1000, 0.12972254, 0.02936629),
                (2047, -0.22621231, -0.15169914),
                (3000, 0.12972258, -0.07984681),
                (4095, 0.00111618, -0.08101501),
            ],
        );

        let s = parse_fast_lp(&hex_state("01000000890000008a000000")).unwrap();
        assert_eq!(s, FastLpState { cutoff: 137, reso: 138 });
        fast_lp_to_params(&s, &mut p);
        let (l, r) = via_effect(&mut make_fast_lp(), &params_of(&p));
        check_gold(
            &l,
            &r,
            &[
                (100, -0.77488959, -0.23101829),
                (1000, -0.01256703, -0.00869134),
                (2047, -0.01022530, -0.01470024),
                (3000, -0.01271299, -0.00891605),
                (4095, -0.00891805, -0.02028003),
            ],
        );
    }

    #[test]
    fn free_filter_goldens() {
        let cases: [(&str, &[(usize, f32, f32)]); 3] = [
            (
                // low shelf, CENTER
                "02000000c2010000200300002c0100008403000001",
                &[
                    (100, -0.61784446, -0.13762975),
                    (1000, -1.65577030, 0.89697719),
                    (2047, 0.65399665, -0.21659434),
                    (3000, -1.64043450, 0.42869475),
                    (4095, -1.22721517, -0.52194858),
                ],
            ),
            (
                // high shelf
                "020000008a02000058020000bc020000c800000000",
                &[
                    (100, -0.06996861, -0.11112016),
                    (1000, -0.47636136, 0.31258222),
                    (2047, 0.16288537, -0.31695825),
                    (3000, -0.47636136, -0.22028093),
                    (4095, -0.09752981, 0.05710025),
                ],
            ),
            (
                // low pass 16 kHz, CENTER
                "020000006400000000040000a9000000a402000001",
                &[
                    (100, 1.30325246, -0.00795394),
                    (1000, 0.18662988, 2.15509939),
                    (2047, 0.58240145, 0.05704557),
                    (3000, 0.18981599, -0.63620114),
                    (4095, 1.26244760, 2.49781632),
                ],
            ),
        ];
        for (hex, gold) in cases {
            let s = parse_free_filter(&hex_state(hex)).unwrap();
            let mut p = [0.0; FREE_FILTER_PARAMS];
            free_filter_to_params(&s, &mut p);
            assert_eq!(free_filter_from_params(&p), s);
            let (l, r) = via_effect(&mut make_free_filter(), &params_of(&p));
            check_gold(&l, &r, gold);
        }
    }

    #[test]
    fn filter_goldens() {
        let s = parse_filter(&hex_state("020000004b01000076000000000400002c010000580200000100000001")).unwrap();
        assert_eq!(s.raw, [331, 118, 1024, 300, 600, 1]);
        assert!(s.center);
        let mut p = [0.0; FILTER_PARAMS];
        filter_to_params(&s, &mut p);
        assert_eq!(filter_from_params(&p), s);
        let (l, r) = via_effect(&mut make_filter(), &params_of(&p));
        check_gold(
            &l,
            &r,
            &[
                (100, 0.26856318, 0.16885951),
                (1000, -0.20637311, 0.13557640),
                (2047, 0.07038643, -0.15532610),
                (3000, -0.20311756, -0.09958366),
                (4095, 0.08275681, 0.01079249),
            ],
        );

        let s = parse_filter(&hex_state("01000000bc020000f401000000000000000400000000000000000000")).unwrap();
        assert_eq!(s.raw, [700, 500, 0, 1024, 0, 0]);
        assert!(!s.center);
        filter_to_params(&s, &mut p);
        let (l, r) = via_effect(&mut make_filter(), &params_of(&p));
        check_gold(
            &l,
            &r,
            &[
                (100, -0.43688437, -0.12492841),
                (1000, -0.33621284, -0.09686881),
                (2047, 0.21920711, 0.32138330),
                (3000, -0.33621284, 0.40162033),
                (4095, -0.14230487, -0.22842440),
            ],
        );
    }

    // ---- state / parameter laws ----

    #[test]
    fn fast_lp_state_and_text() {
        assert_eq!(parse_fast_lp(&i32s(&[1, 512, 256])), Some(FastLpState { cutoff: 512, reso: 256 }));
        assert_eq!(parse_fast_lp(&i32s(&[2, 0, 0])), None);
        assert_eq!(parse_fast_lp(&i32s(&[1, 512])), None);
        // unclamped on read, clamped on the way to params
        let s = parse_fast_lp(&i32s(&[1, 4096, -8])).unwrap();
        let mut p = [0.0; FAST_LP_PARAMS];
        fast_lp_to_params(&s, &mut p);
        assert_eq!(p, [1.0, 0.0]);
        assert_eq!(fast_lp_from_params(&[0.5, 1.0]), FastLpState { cutoff: 512, reso: 1024 });
        assert_eq!(fast_lp_param_text(0, 0.333), "33%");
        assert_eq!(fast_lp_param_text(1, 1.7), "100%");
        assert_eq!(fast_lp_param_text(2, 0.5), "");
        assert_eq!(fast_lp_param_text(-1, 0.5), "");
    }

    #[test]
    fn free_filter_state_and_text() {
        // version 2, CENTER set
        let mut d = i32s(&[2, 450, 800, 300, 900]);
        d.push(3); // only bit 0 counts
        assert_eq!(
            parse_free_filter(&d),
            Some(FreeFilterState { ty: 450, freq: 800, q: 300, gain: 900, center: true })
        );
        // version 1 has no CENTER byte
        assert_eq!(
            parse_free_filter(&i32s(&[1, 200, 0, 0, 0])),
            Some(FreeFilterState { ty: 200, freq: 0, q: 0, gain: 0, center: false })
        );
        assert_eq!(parse_free_filter(&i32s(&[3, 200, 0, 0, 0, 0])), None);
        assert_eq!(parse_free_filter(&i32s(&[2, 200, 0, 0])), None);
        assert_eq!(parse_free_filter(&i32s(&[2, 200, 0, 0, 0])), None); // CENTER byte missing

        // tests.cpp: an old layout (type·10) converts to the current scale, and reads as Peaking
        let old = parse_free_filter(&hex_state("010000003c00000000020000a9000000a4020000")).unwrap();
        assert_eq!(old.ty, 100 + ((5.5 / 7.0) * 600.0).round_ties_even() as i32);
        let mut p = [0.0; FREE_FILTER_PARAMS];
        free_filter_to_params(&old, &mut p);
        assert_eq!(free_filter_param_text(0, p[0]), "Peaking");
        assert_eq!(free_filter_from_params(&p).ty, old.ty);

        // tests.cpp parameter texts
        assert_eq!(free_filter_param_text(1, 1.0), "16000 Hz");
        assert_eq!(free_filter_param_text(1, 0.0), "10 Hz");
        assert_eq!(free_filter_param_text(0, 0.0), "Low pass");
        assert_eq!(free_filter_param_text(0, 1.0), "High shelf");
        assert_eq!(free_filter_param_text(2, 0.5), "50%");
        assert_eq!(free_filter_param_text(3, 0.5), "+0.0 dB");
        assert_eq!(free_filter_param_text(3, 1.0), "+18.0 dB");
        assert_eq!(free_filter_param_text(3, 0.0), "-18.0 dB");
        assert_eq!(free_filter_param_text(4, 0.5), "On");
        assert_eq!(free_filter_param_text(4, 0.49), "Off");
        assert_eq!(free_filter_param_text(5, 0.5), "");
    }

    #[test]
    fn filter_state_and_text() {
        let mut d = i32s(&[2, 331, 118, 1024, 300, 600, 1]);
        d.push(1);
        let s = parse_filter(&d).unwrap();
        assert_eq!(s, FilterState { raw: [331, 118, 1024, 300, 600, 1], center: true });
        let mut p = [0.0; FILTER_PARAMS];
        filter_to_params(&s, &mut p);
        assert_eq!(p[5], 1.0);
        assert_eq!(p[6], 1.0);
        assert_eq!(filter_from_params(&p), s);

        let s1 = parse_filter(&i32s(&[1, 700, 500, 0, 1024, 0, 0])).unwrap();
        assert!(!s1.center);
        assert_eq!(parse_filter(&i32s(&[3, 0, 0, 0, 0, 0, 0, 0])), None);
        assert_eq!(parse_filter(&i32s(&[2, 0, 0, 0, 0, 0, 0])), None); // CENTER byte missing
        // the ×2 param is exactly 0/1 from the raw flag
        let mut s2 = s1;
        s2.raw[5] = 7;
        filter_to_params(&s2, &mut p);
        assert_eq!(p[5], 0.0);
        assert_eq!(filter_from_params(&[0.0, 0.0, 0.0, 0.0, 0.0, 0.5, 0.5]).raw[5], 1);

        // tests.cpp parameter text
        assert_eq!(filter_param_text(0, 1.0), "7350 Hz");
        assert_eq!(filter_param_text(1, 0.25), "25%");
        assert_eq!(filter_param_text(4, 0.0), "0%");
        assert_eq!(filter_param_text(5, 0.5), "On");
        assert_eq!(filter_param_text(6, 0.0), "Off");
        assert_eq!(filter_param_text(7, 0.5), "");
    }

    // ---- engine behaviour laws ----

    #[test]
    fn fast_lp_fully_open_passes_through() {
        let mut e = FastLpEngine::new();
        e.set(FastLpState::default());
        // settled fully-open: the input is untouched, the state follows the last frame
        let mut l = [0.25f32, -0.5, 0.75];
        let mut r = [1.0f32, 0.0, -1.0];
        e.process(&mut l, &mut r, 3);
        assert_eq!(l, [0.25, -0.5, 0.75]);
        assert_eq!(r, [1.0, 0.0, -1.0]);
        assert_eq!(e.lp, [0.75, -1.0]);
        // a closed cutoff on silence stays silent (and the guard keeps states at 0)
        e.set(FastLpState { cutoff: 0, reso: 0 });
        let mut l = [0.0f32; 16];
        let mut r = [0.0f32; 16];
        e.process(&mut l, &mut r, 16);
        assert!(l.iter().all(|v| *v == 0.0) && r.iter().all(|v| *v == 0.0));
    }

    #[test]
    fn free_filter_type_change_clears_state() {
        let mut e = FreeFilterEngine::new();
        assert_eq!(e.ty, 1); // default type 100 -> Low pass
        e.st = [0.5; 8];
        e.set(FreeFilterState { ty: 200, ..FreeFilterState::default() }); // still Low pass (index 1)
        assert_eq!(e.st, [0.5; 8]);
        e.set(FreeFilterState { ty: 400, ..FreeFilterState::default() }); // -> High pass (index 3)
        assert_eq!(e.ty, 3);
        assert_eq!(e.st, [0.0; 8]);
    }

    #[test]
    fn filter_engine_settles_and_glides() {
        let mut e = FilterEngine::new();
        assert_eq!(e.cur, e.target); // a fresh plugin's smoothers are settled
        // short block (<128): the smoother moves only step*n of the way
        e.set(FilterState { raw: [512, 205, 1024, 0, 512, 0], center: false });
        assert!(e.target[0] < e.cur[0]); // 26^1 * 0.04 = 1.0 -> 26^0.5… smaller
        let before = e.cur;
        let mut l = [0.0f32; 64];
        let mut r = [0.0f32; 64];
        e.process(&mut l, &mut r, 64);
        assert!(e.cur[0] > e.target[0] && e.cur[0] < before[0]);
        // long block (>=128): the smoother lands on the target
        e.process(&mut l, &mut r, 64);
        let mut l = [0.0f32; 128];
        let mut r = [0.0f32; 128];
        e.process(&mut l, &mut r, 128);
        assert_eq!(e.cur, e.target);
    }

    #[test]
    fn empty_blocks_are_noops() {
        let mut l: [f32; 0] = [];
        let mut r: [f32; 0] = [];
        FastLpEngine::new().process(&mut l, &mut r, 0);
        FreeFilterEngine::new().process(&mut l, &mut r, 0);
        FilterEngine::new().process(&mut l, &mut r, 0);
    }
}

//! Port of `src/core/FrequencySplitter.{h,cpp}`: FL Studio's Frequency Splitter as an exact LYNX
//! engine (docs/analise/REA_rodada62.md). The plug-in is a thin wrapper around a VST2 engine
//! ("HQ 3-Band Splitter") with 26 parameters, each 0…1. The LYNX slot carries those 26 engine
//! values plus three LYNX-only output flags ([26…28] which band sends form the output; all off =
//! the summed output, FL's main output).
//!
//! Bit-exactness needs every product and sum rounded on its own (no fused multiply-add), which
//! Rust's plain float arithmetic gives. The FFT mode's convolvers are `parametric_eq_fl`'s
//! `FftConvolver` (the same shared engine the C++ uses).

use std::any::Any;

use crate::denormals::ScopedFlushDenormals;
use crate::effects::{Effect, EffectInfo, EffectParamInfo, EffectParams};
use crate::parametric_eq_fl::FftConvolver;

pub const ENGINE_PARAMS: usize = 26;
pub const OUTPUT_LOW: usize = 26;
pub const OUTPUT_MID: usize = 27;
pub const OUTPUT_HIGH: usize = 28;
pub const SLOT_PARAMS: usize = 29;

const SLOPES: [i32; 8] = [6, 12, 18, 24, 36, 48, 72, 96];
const MAX_BLOCK: usize = 2048;

fn i32_at(d: &[u8], offset: usize) -> i32 {
    if offset + 4 <= d.len() {
        i32::from_le_bytes([d[offset], d[offset + 1], d[offset + 2], d[offset + 3]])
    } else {
        0
    }
}

/// Parameters 2/3: the first k with v below the float running sum (k + 1)·0.125, else 96 dB/oct.
fn slope_of(v: f32) -> i32 {
    let mut edge = 0.0f32;
    for k in 0..8 {
        edge += 0.125f32;
        if v < edge {
            return SLOPES[k];
        }
    }
    96
}

fn frequency_of(v: f32) -> f32 {
    (2.0f64.powf((v * 9.058894157f32) as f64)) as f32 * 30.0f32
}

/// Levels: 0.5 = unity, 1 = +18 dB.
fn level_of(v: f32) -> f32 {
    if v < 0.5f32 {
        v + v
    } else {
        (v - 0.5f32) * 13.886564255f32 + 1.0f32
    }
}

// ------------------------------------------------------------------------------------------------ IIR crossover

/// Four float lanes: low-pass L, R, high-pass L, R. `y = b0·x + b1·x1 + b2·x2 + a1·y1 + a2·y2`
/// (the recursive coefficients are stored negated).
#[derive(Clone, Copy, Debug, Default)]
struct Section {
    b0: [f32; 4],
    b1: [f32; 4],
    b2: [f32; 4],
    a1: [f32; 4],
    a2: [f32; 4],
    y1: [f32; 4],
    y2: [f32; 4],
    x1: [f32; 4],
    x2: [f32; 4],
}

impl Section {
    fn set_half(&mut self, half: usize, c: &[f32; 5]) {
        for lane in 2 * half..2 * half + 2 {
            self.b0[lane] = c[0];
            self.b1[lane] = c[1];
            self.b2[lane] = c[2];
            self.a1[lane] = c[3];
            self.a2[lane] = c[4];
        }
    }
    fn clear(&mut self) {
        self.y1 = [0.0; 4];
        self.y2 = [0.0; 4];
        self.x1 = [0.0; 4];
        self.x2 = [0.0; 4];
    }
}

/// The engine's biquad design: 0 low-pass, 1 high-pass (RBJ forms with α = sin ω·0.5/Q),
/// 9/10 first-order low/high-pass from tan(π f/rate).
fn design(ty: i32, f: f64, rate: f64, q: f64, c: &mut [f32; 5]) {
    if ty == 9 || ty == 10 {
        let t = ((f * 3.141592653589793) / rate).tan() as f32;
        let d = 1.0 / (t + 1.0f32) as f64;
        let n0 = if ty == 9 { t as f64 } else { 1.0 };
        let n1 = if ty == 9 { t as f64 } else { -1.0 };
        c[0] = (d * n0) as f32;
        c[1] = (d * n1) as f32;
        c[2] = (d * 0.0) as f32;
        c[3] = -((d * (t - 1.0f32) as f64) as f32);
        c[4] = -((d * 0.0) as f32);
        return;
    }
    let w = (f * 6.283185307179586) / rate;
    let s = w.sin();
    let cs = w.cos();
    let alpha = (0.5 / q) * s;
    let d = 1.0 / (alpha + 1.0);
    let b1 = if ty == 0 { 1.0 - cs } else { -(cs + 1.0) };
    let b0 = if ty == 0 { (1.0 - cs) * 0.5 } else { (cs + 1.0) * 0.5 };
    c[0] = (d * b0) as f32;
    c[1] = (d * b1) as f32;
    c[2] = (d * b0) as f32;
    c[3] = -((d * (cs * -2.0)) as f32);
    c[4] = -((d * (1.0 - alpha)) as f32);
}

#[derive(Clone, Copy, Debug, Default)]
struct Crossover {
    sec: [Section; 8],
    sections: usize,
    invert_high: bool,
    all_pass: bool,
    // 18 dB/oct: a first-order all-pass (c1) and a second-order all-pass (k1, k2) on the halved input
    c1: f32,
    k1: f32,
    k2: f32,
    ap1: [f32; 4],      // y L, y R, x L, x R
    ap2: [[f32; 4]; 2], // per channel y1, y2, x1, x2
}

impl Crossover {
    fn clear(&mut self) {
        for s in &mut self.sec {
            s.clear();
        }
        self.ap1 = [0.0; 4];
        self.ap2 = [[0.0; 4]; 2];
    }

    fn set(&mut self, slope: i32, f: f32, rate: f64) {
        self.sections = 0;
        self.invert_high = false;
        self.all_pass = false;
        let fd = f as f64;
        let mut c = [0.0f32; 5];
        let mut pair = |sec: &mut [Section; 8], i: usize, q: f64, lp: i32, hp: i32, c: &mut [f32; 5]| {
            design(lp, fd, rate, q, c);
            sec[i].set_half(0, c);
            design(hp, fd, rate, q, c);
            sec[i].set_half(1, c);
        };
        match slope {
            6 => {
                self.sections = 1;
                pair(&mut self.sec, 0, 0.0, 9, 10, &mut c);
            }
            12 => {
                self.invert_high = true;
                self.sections = 1;
                pair(&mut self.sec, 0, 0.5, 0, 1, &mut c);
            }
            18 => {
                self.all_pass = true;
                let w = fd * 6.283185307179586;
                let s1 = (w / rate).sin();
                let cs1 = (w / rate).cos();
                self.c1 = (cs1 / (s1 + 1.0)) as f32;
                let s2 = (w / rate).sin();
                let cs2 = (w / rate).cos();
                let t = cs2 / (s2 + 1.0);
                let x = ((t + 1.0) / (1.0 - t)) * 0.5 * (1.0 - cs2);
                self.k1 = ((1.0 - x) / (x + 1.0)) as f32;
                self.k2 = (((self.k1 + 1.0f32) as f64) * cs2) as f32;
            }
            24 => {
                self.sections = 2;
                pair(&mut self.sec, 0, 0.7070000171661377, 0, 1, &mut c);
                self.sec[1] = self.sec[0];
            }
            36 => {
                self.invert_high = true;
                self.sections = 3;
                pair(&mut self.sec, 0, 0.5411959886550903, 0, 1, &mut c);
                pair(&mut self.sec, 1, 1.3065630197525024, 0, 1, &mut c);
                pair(&mut self.sec, 2, 0.7070000171661377, 0, 1, &mut c);
            }
            48 => {
                self.sections = 4;
                pair(&mut self.sec, 0, 0.5411959886550903, 0, 1, &mut c);
                pair(&mut self.sec, 1, 1.3065630197525024, 0, 1, &mut c);
                self.sec[2] = self.sec[0];
                self.sec[3] = self.sec[1];
            }
            72 => {
                self.sections = 6;
                pair(&mut self.sec, 0, 0.517638087272644, 0, 1, &mut c);
                pair(&mut self.sec, 1, 0.7071067690849304, 0, 1, &mut c);
                pair(&mut self.sec, 2, 1.9318517446517944, 0, 1, &mut c);
                self.sec[3] = self.sec[0];
                self.sec[4] = self.sec[1];
                self.sec[5] = self.sec[2];
            }
            _ => {
                // 96
                self.sections = 8;
                pair(&mut self.sec, 0, 0.509795606136322, 0, 1, &mut c);
                pair(&mut self.sec, 1, 0.601344883441925, 0, 1, &mut c);
                pair(&mut self.sec, 2, 0.8999761939048767, 0, 1, &mut c);
                pair(&mut self.sec, 3, 2.562915325164795, 0, 1, &mut c);
                self.sec[4] = self.sec[0];
                self.sec[5] = self.sec[1];
                self.sec[6] = self.sec[2];
                self.sec[7] = self.sec[3];
            }
        }
    }

    /// (low L, low R, high L, high R)
    fn run(&mut self, l: f32, r: f32, out: &mut [f32; 4]) {
        if self.all_pass {
            let x = [l * 0.5f32, r * 0.5f32];
            let mut a = [0.0f32; 2];
            let mut b = [0.0f32; 2];
            for ch in 0..2 {
                let y = (self.ap1[ch] - x[ch]) * self.c1 + self.ap1[2 + ch];
                self.ap1[2 + ch] = x[ch];
                self.ap1[ch] = y;
                a[ch] = y;
                let s = &mut self.ap2[ch];
                let z = ((s[0] - s[2]) * self.k2 + (x[ch] - s[1]) * self.k1) + s[3];
                s[1] = s[0];
                s[0] = z;
                s[3] = s[2];
                s[2] = x[ch];
                b[ch] = z;
            }
            out[0] = b[0] + a[0];
            out[1] = b[1] + a[1];
            out[2] = a[0] - b[0];
            out[3] = a[1] - b[1];
            return;
        }
        let mut v = [l, r, l, r];
        for i in 0..self.sections {
            let s = &mut self.sec[i];
            for k in 0..4 {
                let y = (((s.x1[k] * s.b1[k] + v[k] * s.b0[k]) + s.b2[k] * s.x2[k]) + s.y1[k] * s.a1[k]) + s.a2[k] * s.y2[k];
                s.x2[k] = s.x1[k];
                s.x1[k] = v[k];
                s.y2[k] = s.y1[k];
                s.y1[k] = y;
                v[k] = y;
            }
        }
        out[0] = v[0];
        out[1] = v[1];
        out[2] = if self.invert_high { -v[2] } else { v[2] };
        out[3] = if self.invert_high { -v[3] } else { v[3] };
    }
}

// ------------------------------------------------------------------------------------------------ FFT mode

/// The engine's log2 approximation: exponent plus a polynomial in the mantissa bits taken as an integer.
fn log2_approx(x: f32) -> f32 {
    let b = x.to_bits();
    let m = (b & 0x007f_ffff) as f32;
    let u = 1.0f32 - m * 1.1920928955e-07f32;
    let mut a = 0.1556500942f32 - m * 1.8554937142e-08f32;
    a = a - (u * m) * 1.8554937142e-08f32;
    a = a + (0.1063157022f32 - m * 1.2673819327e-08f32);
    a = a * u;
    a = a + (0.7390000224f32 - m * 8.8095667650e-08f32);
    (1.0f32 - a) + ((b >> 23) as i32 - 127) as f32
}

/// 2^y by a cubic on the fraction (float), negative arguments as the reciprocal.
fn pow2_approx(y: f32) -> f32 {
    fn power(v: f32) -> f32 {
        let i = v as i32;
        let f = v - i as f32;
        let p = ((f * 0.07906465977f32 + 0.2243280858f32) * f + 0.6965985298f32) * f + 0.9998621941f32;
        p * f32::from_bits(((i + 127) as u32) << 23)
    }
    if y > 0.0f32 {
        power(y)
    } else if y < 0.0f32 {
        1.0f32 / power(-y)
    } else {
        1.0f32
    }
}

fn fft_size(quality: i32, rate: f32) -> i32 {
    let base = 512i32 << quality.clamp(0, 7);
    if rate < 44100.0f32 {
        return base / 2;
    }
    let e = ((rate as f64 * 2.2675736961451248e-05).ln() * 1.4426950408889634 + 0.5) as i32;
    (base << e.clamp(0, 7)).min(65536)
}

/// Magnitude of the low band (high = false: from f_c on it falls at `slope` dB/oct, −6 dB at f_c,
/// complementary below) or of the high band (mirrored), on the grid k·rate/n.
fn magnitudes(n: i32, rate: f32, fc: f32, slope: f32, high: bool) -> Vec<f32> {
    let mut t = vec![0.0f32; (n / 2 + 1) as usize];
    let step = (rate as f64 / n as f64) as f32;
    let inv = 1.0f32 / fc;
    for k in 0..=n / 2 {
        let f = k as f32 * step;
        if f == 0.0f32 {
            t[k as usize] = if high { 0.0 } else { 1.0 };
            continue;
        }
        let mut lg = log2_approx(inv * f);
        if high {
            lg = -lg;
        }
        let mut v = slope * lg;
        let amp;
        if lg >= 0.0f32 {
            v = -6.0f32 - v;
            amp = if v >= -120.0f32 { pow2_approx(v * 0.1666666716f32) } else { 0.0f32 };
        } else {
            v = v - 6.0f32;
            amp = if v >= -120.0f32 { 1.0f32 - pow2_approx(v * 0.1666666716f32) } else { 1.0f32 };
        }
        t[k as usize] = amp;
    }
    t
}

// -------------------------------------------------------------------------------------------------------- state

/// FL's saved state (record 0xD5, version 4): the 17 controls as the wrapper keeps them, the mute
/// bits and the engine values the wrapper derives from them.
#[derive(Clone, Debug, PartialEq)]
pub struct State {
    pub words: [i32; 17],
    pub mute_bits: i32,
    pub params: [f32; ENGINE_PARAMS],
}

impl State {
    pub fn destinations(&self) -> [i32; 3] {
        [self.words[14], self.words[15], self.words[16]]
    }
}

pub fn parse_state(d: &[u8]) -> Option<State> {
    // record 0xD5: u32 version (< 5), 17 × i32 (the wrapper's controls), i32 UI value, i32
    // (unused), i32 editor bits, i32 mute bits, options byte, version-dependent UI fields
    if d.len() < 0x48 {
        return None;
    }
    let version = i32_at(d, 0);
    if version < 0 || version >= 5 {
        return None;
    }
    let mut s = State { words: [0; 17], mute_bits: 0, params: [0.0; ENGINE_PARAMS] };
    for i in 0..17 {
        s.words[i] = i32_at(d, 4 + 4 * i);
    }
    s.mute_bits = if d.len() >= 0x58 { i32_at(d, 0x54) & 0x3f } else { 0 };

    // the wrapper's ProcessParam: (raw − min)/(max − min) clamped, frequencies sorted, slopes /7,
    // quality /5, mode and band count as they are; the mute bits become parameters 14…19, solos off
    let unit = |v: f64| v.clamp(0.0, 1.0) as f32;
    let w = &s.words;
    let lo = w[0].min(w[1]);
    let hi = w[0].max(w[1]);
    let p = &mut s.params;
    p[0] = unit(lo as f64 * (1.0 / 65536.0));
    p[1] = unit(hi as f64 * (1.0 / 65536.0));
    p[2] = (w[2] as f64 / 7.0) as f32;
    p[3] = (w[3] as f64 / 7.0) as f32;
    p[4] = w[4] as f32;
    p[5] = w[5] as f32;
    p[6] = (w[6] as f64 / 5.0) as f32;
    p[7] = unit(w[7] as f64 * (1.0 / 65536.0));
    for i in 0..6 {
        p[8 + i] = unit((w[8 + i] as f64 + 1800.0) * (1.0 / 3600.0));
    }
    for i in 0..6 {
        p[14 + i] = if (s.mute_bits >> i) & 1 != 0 { 1.0 } else { 0.0 };
    }
    Some(s)
}

pub fn bus_used(s: &State, bus: i32) -> bool {
    if bus == 0 {
        return true;
    }
    s.destinations().iter().any(|&d| d == bus)
}

/// The slot's parameters for the summed output (bus 0) or for FL bus `bus` (the bands sent to it).
pub fn to_params(s: &State, params: &mut [f32], bus: i32) {
    for i in 0..ENGINE_PARAMS.min(params.len()) {
        params[i] = s.params[i];
    }
    let dest = s.destinations();
    for b in 0..3 {
        if OUTPUT_LOW + b < params.len() {
            params[OUTPUT_LOW + b] = if bus > 0 && dest[b] == bus { 1.0 } else { 0.0 };
        }
    }
}

pub fn info() -> EffectInfo {
    // defaults: FL's "Default" preset (3 bands at 200 Hz / 4 kHz, 24 dB/oct, unity levels)
    let d = |name: &'static str, default_value: f32| EffectParamInfo { name, default_value };
    EffectInfo {
        name: "Frequency Splitter",
        params: vec![
            d("Low/mid freq.", 19800.0 / 65536.0),
            d("Mid/high freq.", 48065.0 / 65536.0),
            d("Low/mid slope", 3.0 / 7.0),
            d("Mid/high slope", 3.0 / 7.0),
            d("FFT mode", 0.0),
            d("3 bands", 1.0),
            d("FFT quality", 0.4),
            d("FFT fade", 45820.0 / 65536.0),
            d("Low send", 0.5),
            d("Mid send", 0.5),
            d("High send", 0.5),
            d("Low level", 0.5),
            d("Mid level", 0.5),
            d("High level", 0.5),
            d("Low send mute", 0.0),
            d("Mid send mute", 0.0),
            d("High send mute", 0.0),
            d("Low mute", 0.0),
            d("Mid mute", 0.0),
            d("High mute", 0.0),
            d("Low send solo", 0.0),
            d("Mid send solo", 0.0),
            d("High send solo", 0.0),
            d("Low solo", 0.0),
            d("Mid solo", 0.0),
            d("High solo", 0.0),
            d("Out: low", 0.0),
            d("Out: mid", 0.0),
            d("Out: high", 0.0),
        ],
    }
}

pub fn param_text(param: i32, v: f32) -> String {
    if param == 0 || param == 1 {
        format!("{:.1} Hz", frequency_of(v) as f64)
    } else if param == 2 || param == 3 {
        format!("{} dB/oct", slope_of(v))
    } else if param == 4 {
        if (v * 1.998f32) as i32 == 0 {
            "Normal".to_string()
        } else {
            "FFT".to_string()
        }
    } else if param == 5 {
        if v < 0.5f32 {
            "2".to_string()
        } else {
            "3".to_string()
        }
    } else if param == 6 {
        const NAMES: [&str; 6] = ["Lowest", "Low", "Medium", "High", "Higher", "Highest"];
        let q = ((v * 5.994f32) as i32).clamp(0, 5);
        format!("{} ({} samples)", NAMES[q as usize], fft_size(q, 44100.0))
    } else if param == 7 {
        format!("{:.1} ms", ((10.0f32.powf(v + v)) * 2.0f32) as f64)
    } else if (8..14).contains(&param) {
        let g = level_of(v);
        if g == 0.0f32 {
            "-inf dB".to_string()
        } else {
            format!("{:.1} dB", 20.0 * (g as f64).log10())
        }
    } else if v >= 0.5f32 {
        "On".to_string()
    } else {
        "Off".to_string()
    }
}

// ------------------------------------------------------------------------------------------------------- engine

struct Impl {
    rate: f32,
    p: [f32; ENGINE_PARAMS],
    mode: i32,
    quality: i32,
    two_bands: bool,
    dirty: bool,
    slope: [i32; 2],
    freq: [f32; 2],
    fade_time: f32,
    smooth: f32,
    flag: [bool; 12], // send mutes, sum mutes, send solos, sum solos
    factor: [f32; 6],
    target: [f32; 6],
    gain: [f32; 6], // sends low/mid/high, then sums
    xo: [Crossover; 3],
    // FFT mode
    n: i32,
    active: usize,
    hist_pos: usize,
    fade_pos: i32,
    fade_length: i32,
    delay_pos: usize,
    hist: [Vec<f32>; 2],
    delay: [Vec<f32>; 2],
    conv: [FftConvolver; 4], // [set·2 + 0] low, [set·2 + 1] high
}

impl Impl {
    fn factors(&mut self, group: usize) {
        // group 0: sends (mutes 0…2, solos 6…8), 1: sums (mutes 3…5, solos 9…11)
        let m = 3 * group;
        let s = 6 + 3 * group;
        let solo = self.flag[s] || self.flag[s + 1] || self.flag[s + 2];
        for i in 0..3 {
            self.factor[m + i] = if solo {
                if self.flag[s + i] { 1.0 } else { 0.0 }
            } else if self.flag[m + i] {
                0.0
            } else {
                1.0
            };
        }
    }

    fn retarget(&mut self, i: usize) {
        self.target[i] = level_of(self.p[8 + i]) * self.factor[i];
    }

    fn set(&mut self, index: i32, v: f32) {
        if index < 0 || index >= ENGINE_PARAMS as i32 {
            return;
        }
        let index = index as usize;
        self.p[index] = v;
        if index >= 14 {
            let f = index - 14; // 0…2 send mutes, 3…5 sum mutes, 6…8 send solos, 9…11 sum solos
            self.flag[f] = v >= 0.5f32;
            let group = (f / 3) % 2;
            self.factors(group);
            if f < 6 {
                self.retarget(f); // a mute updates its own band only
            } else {
                for i in 0..3 {
                    self.retarget(3 * group + i);
                }
            }
            return;
        }
        if index >= 8 {
            self.retarget(index - 8);
            return;
        }
        match index {
            0 | 1 => {
                let f = frequency_of(v);
                if f != self.freq[index] {
                    self.freq[index] = f;
                    self.dirty = true;
                }
            }
            2 | 3 => {
                let s = slope_of(v);
                if s != self.slope[index - 2] {
                    self.slope[index - 2] = s;
                    self.dirty = true;
                }
            }
            4 => {
                let m = (v * 1.998f32) as i32;
                if self.mode != m {
                    self.mode = m;
                    self.dirty = true;
                }
            }
            5 => {
                if self.two_bands != (v < 0.5f32) {
                    self.two_bands = v < 0.5f32;
                    self.dirty = true;
                }
            }
            6 => {
                let q = (v * 5.994f32) as i32;
                if self.quality != q {
                    self.quality = q;
                    self.dirty = true;
                }
            }
            7 => {
                self.fade_time = (10.0f32.powf(v + v)) * 0.002f32;
            }
            _ => {}
        }
    }

    fn design_iir(&mut self) {
        if self.two_bands {
            self.xo[0].set(self.slope[0], self.freq[0], self.rate as f64);
        } else {
            self.xo[0].set(self.slope[0], self.freq[0], self.rate as f64);
            self.xo[1].set(self.slope[1], self.freq[1], self.rate as f64);
            self.xo[2].set(self.slope[1], self.freq[1], self.rate as f64);
        }
    }

    /// A new response goes to the idle convolver set, primed with the last n input samples.
    fn load_fft(&mut self) {
        let size = fft_size(self.quality, self.rate);
        if size != self.n {
            self.n = size;
            self.hist_pos = 0;
            self.active = 0;
            for h in &mut self.hist {
                *h = vec![0.0; size as usize];
            }
            for c in &mut self.conv {
                c.init(size);
                c.set_kernel(&vec![0.0; (size / 2 + 1) as usize]);
            }
        }
        let active = self.active;
        let low_table = magnitudes(self.n, self.rate, self.freq[0], self.slope[0] as f32, false);
        self.conv[2 * active].set_kernel(&low_table);
        if !self.two_bands {
            let high_table = magnitudes(self.n, self.rate, self.freq[1], self.slope[1] as f32, true);
            self.conv[2 * active + 1].set_kernel(&high_table);
        }
        self.dirty = false;
        self.fade_pos = 0;
        self.fade_length = (self.fade_time * self.rate) as i32;
        self.conv[2 * active].clear();
        self.conv[2 * active + 1].clear();
        let n = self.n as usize;
        let mut i = self.hist_pos;
        for _ in 0..n {
            let (mut l, mut r) = (self.hist[0][i], self.hist[1][i]);
            self.conv[2 * active].step(&mut l, &mut r);
            let (mut l, mut r) = (self.hist[0][i], self.hist[1][i]);
            self.conv[2 * active + 1].step(&mut l, &mut r);
            i += 1;
            if i == n {
                i = 0;
            }
        }
        self.active = if active == 0 { 1 } else { 0 };
    }

    /// One convolver set: low, mid, high per channel from the input and the input delayed by 3n/4.
    fn split(&mut self, set: usize, l: f32, r: f32, dl: f32, dr: f32, v: &mut [f32; 6]) {
        let (mut ll, mut lr) = (l, r);
        self.conv[2 * set].step(&mut ll, &mut lr);
        v[0] = ll;
        v[1] = lr;
        if !self.two_bands {
            let (mut hl, mut hr) = (l, r);
            self.conv[2 * set + 1].step(&mut hl, &mut hr);
            v[4] = hl;
            v[5] = hr;
            v[2] = (dl - ll) - hl;
            v[3] = (dr - lr) - hr;
        } else {
            v[4] = dl - ll;
            v[5] = dr - lr;
            v[2] = 0.0;
            v[3] = 0.0;
        }
    }

    fn smooth_gains(&mut self) {
        for i in 0..6 {
            self.gain[i] = (self.target[i] - self.gain[i]) * self.smooth + self.gain[i];
        }
    }

    fn output(&self, b: &[f32; 6], out: &mut [Option<&mut [f32]>; 8], i: usize) {
        let g = &self.gain;
        for k in 0..3 {
            if let Some(o) = out[2 * k].as_deref_mut() {
                if i < o.len() {
                    o[i] = b[2 * k] * g[k];
                }
            }
            if let Some(o) = out[2 * k + 1].as_deref_mut() {
                if i < o.len() {
                    o[i] = b[2 * k + 1] * g[k];
                }
            }
        }
        if let Some(o) = out[6].as_deref_mut() {
            if i < o.len() {
                o[i] = (b[0] * g[3] + b[2] * g[4]) + b[4] * g[5];
            }
        }
        if let Some(o) = out[7].as_deref_mut() {
            if i < o.len() {
                o[i] = (b[1] * g[3] + b[3] * g[4]) + b[5] * g[5];
            }
        }
    }
}

/// The engine, block by block. Outputs: band sends (low, mid, high) and the summed output, each
/// stereo (any may be `None`).
pub struct Engine {
    m: Impl,
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

impl Engine {
    pub fn new() -> Self {
        let mut e = Self {
            m: Impl {
                rate: 44100.0,
                p: [0.0; ENGINE_PARAMS],
                mode: -1,
                quality: 0,
                two_bands: true,
                dirty: true,
                slope: [6, 6],
                freq: [0.0, 0.0],
                fade_time: 0.0,
                smooth: 1.0,
                flag: [false; 12],
                factor: [1.0, 1.0, 1.0, 1.0, 1.0, 1.0],
                target: [0.0; 6],
                gain: [0.0; 6],
                xo: [Crossover::default(); 3],
                n: 0,
                active: 0,
                hist_pos: 0,
                fade_pos: 4096,
                fade_length: 4096,
                delay_pos: 0,
                hist: [Vec::new(), Vec::new()],
                delay: [vec![0.0; 65536], vec![0.0; 65536]],
                conv: [FftConvolver::new(), FftConvolver::new(), FftConvolver::new(), FftConvolver::new()],
            },
        };
        // the engine's defaults, set in its constructor in parameter order
        for i in 0..ENGINE_PARAMS {
            let v = if i == 0 {
                0.05
            } else if i == 1 {
                0.25
            } else if i == 8 {
                1.0
            } else {
                0.0
            };
            e.m.set(i as i32, v);
        }
        e
    }

    pub fn prepare(&mut self, sample_rate: f64) {
        let m = &mut self.m;
        m.rate = sample_rate as f32;
        m.smooth = (1.0 - 0.09999999999999998f64.powf(200.0 / m.rate as f64)) as f32;
        m.dirty = true;
        m.n = 0;
    }

    /// settled = true: as an instance that has been running (gains at their targets, the FFT
    /// response loaded without a fade-in); false: as the plug-in right after it was created
    /// (gains from 0, FFT faded in from an empty response).
    pub fn reset(&mut self, settled: bool) {
        let m = &mut self.m;
        for x in &mut m.xo {
            x.clear();
        }
        for d in &mut m.delay {
            d.fill(0.0);
        }
        m.delay_pos = 0;
        m.n = 0;
        m.active = 0;
        m.dirty = true;
        m.gain = if settled { m.target } else { [0.0; 6] };
        m.fade_pos = 4096;
        m.fade_length = 4096;
        if settled {
            if m.mode == 1 {
                m.load_fft();
                m.fade_pos = m.fade_length;
            } else {
                m.design_iir();
                m.dirty = false;
            }
        }
    }

    pub fn set_parameter(&mut self, index: i32, value: f32) {
        self.m.set(index, value);
    }

    pub fn parameter(&self, index: i32) -> f32 {
        if index >= 0 && (index as usize) < ENGINE_PARAMS {
            self.m.p[index as usize]
        } else {
            0.0
        }
    }

    pub fn latency_samples(&self) -> i32 {
        let m = &self.m;
        if m.mode == 1 {
            3 * fft_size(m.quality, m.rate) / 4
        } else {
            0
        }
    }

    pub fn process(&mut self, in_l: &[f32], in_r: &[f32], out: &mut [Option<&mut [f32]>; 8], n: usize) {
        let _ftz = ScopedFlushDenormals::new();
        let n = n.min(in_l.len()).min(in_r.len());
        let m = &mut self.m;
        if m.mode == 0 && m.dirty {
            m.design_iir();
            m.dirty = false;
        }
        if m.mode == 1 {
            for i in 0..n {
                m.smooth_gains();
                if m.dirty && m.fade_pos >= m.fade_length {
                    m.load_fft();
                }
                let l = in_l[i];
                let r = in_r[i];
                m.hist[0][m.hist_pos] = l;
                m.hist[1][m.hist_pos] = r;
                m.hist_pos += 1;
                if m.hist_pos == m.n as usize {
                    m.hist_pos = 0;
                }
                m.delay[0][m.delay_pos] = l;
                m.delay[1][m.delay_pos] = r;
                let back = (m.delay_pos as i32 - 3 * m.n / 4) & 0xffff;
                let dl = m.delay[0][back as usize];
                let dr = m.delay[1][back as usize];
                m.delay_pos = (m.delay_pos + 1) & 0xffff;
                let mut b = [0.0f32; 6];
                if m.fade_pos < m.fade_length {
                    let mut a = [0.0f32; 6];
                    let mut c = [0.0f32; 6];
                    m.split(0, l, r, dl, dr, &mut a);
                    m.split(1, l, r, dl, dr, &mut c);
                    let f = m.fade_pos as f32 / m.fade_length as f32;
                    let w = if m.active == 0 { 1.0f32 - f } else { f };
                    let w1 = 1.0f32 - w;
                    for k in 0..6 {
                        b[k] = c[k] * w1 + a[k] * w;
                    }
                } else {
                    m.split(if m.active == 0 { 1 } else { 0 }, l, r, dl, dr, &mut b);
                }
                m.output(&b, out, i);
                if m.fade_pos < m.fade_length {
                    m.fade_pos += 1;
                }
            }
            return;
        }
        for i in 0..n {
            m.smooth_gains();
            let mut x0 = [0.0f32; 4];
            m.xo[0].run(in_l[i], in_r[i], &mut x0);
            let mut b = [0.0f32; 6];
            if m.two_bands {
                b[0] = x0[0];
                b[1] = x0[1];
                b[2] = 0.0;
                b[3] = 0.0;
                b[4] = x0[2];
                b[5] = x0[3];
            } else {
                let mut x1 = [0.0f32; 4];
                let mut x2 = [0.0f32; 4];
                m.xo[1].run(x0[2], x0[3], &mut x1);
                m.xo[2].run(x0[0], x0[1], &mut x2);
                b[0] = x2[0] + x2[2];
                b[1] = x2[1] + x2[3];
                b[2] = x1[0];
                b[3] = x1[1];
                b[4] = x1[2];
                b[5] = x1[3];
            }
            m.output(&b, out, i);
        }
    }
}

// --------------------------------------------------------------------------------------------------- the effect

/// The `Effect` wrapper (`fsplit::make()` in C++).
pub struct SplitterEffect {
    rate: f64,
    expected: EffectParams,
    has_expected: bool,
    engine: Engine,
    last: [f32; ENGINE_PARAMS],
    applied: bool,
    bands: [Vec<f32>; 8],
}

impl Default for SplitterEffect {
    fn default() -> Self {
        Self::new()
    }
}

impl SplitterEffect {
    pub fn new() -> Self {
        Self::with_expected(None)
    }

    /// `initial`: the slot's parameters, so the latency (linear-phase mode) is known before the
    /// first block.
    pub fn with_params(params: &EffectParams) -> Self {
        Self::with_expected(Some(params))
    }

    fn with_expected(expected: Option<&EffectParams>) -> Self {
        let mut bands: [Vec<f32>; 8] = Default::default();
        for b in &mut bands {
            *b = vec![0.0; MAX_BLOCK];
        }
        Self {
            rate: 44100.0,
            expected: expected.copied().unwrap_or([0.0; 192]),
            has_expected: expected.is_some(),
            engine: Engine::new(),
            last: [0.0; ENGINE_PARAMS],
            applied: false,
            bands,
        }
    }
}

pub fn make() -> SplitterEffect {
    SplitterEffect::new()
}

pub fn make_with_params(params: &EffectParams) -> SplitterEffect {
    SplitterEffect::with_params(params)
}

impl Effect for SplitterEffect {
    fn prepare(&mut self, sr: f64) {
        self.rate = sr;
        self.engine.prepare(sr);
        self.engine.reset(true);
    }

    fn reset(&mut self) {
        self.engine.reset(true);
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], n: usize, params: &EffectParams, _bpm: f64) {
        let n = n.min(l.len()).min(r.len());
        let changed = self.last.iter().zip(params.iter()).take(ENGINE_PARAMS).any(|(a, b)| a.to_bits() != b.to_bits());
        if !self.applied || changed {
            let first = !self.applied;
            for i in 0..ENGINE_PARAMS {
                if first || params[i] != self.last[i] {
                    self.engine.set_parameter(i as i32, params[i]);
                }
            }
            self.last.copy_from_slice(&params[..ENGINE_PARAMS]);
            self.applied = true;
            if first {
                self.engine.reset(true);
            }
        }
        let sel = [params[OUTPUT_LOW] >= 0.5f32, params[OUTPUT_MID] >= 0.5f32, params[OUTPUT_HIGH] >= 0.5f32];
        let sends = sel[0] || sel[1] || sel[2];
        let mut done = 0usize;
        while done < n {
            let len = MAX_BLOCK.min(n - done);
            {
                let [b0, b1, b2, b3, b4, b5, b6, b7] = &mut self.bands;
                let mut out: [Option<&mut [f32]>; 8] = [None, None, None, None, None, None, None, None];
                if sends {
                    if sel[0] {
                        out[0] = Some(&mut b0[..len]);
                        out[1] = Some(&mut b1[..len]);
                    }
                    if sel[1] {
                        out[2] = Some(&mut b2[..len]);
                        out[3] = Some(&mut b3[..len]);
                    }
                    if sel[2] {
                        out[4] = Some(&mut b4[..len]);
                        out[5] = Some(&mut b5[..len]);
                    }
                } else {
                    out[6] = Some(&mut b6[..len]);
                    out[7] = Some(&mut b7[..len]);
                }
                self.engine.process(&l[done..done + len], &r[done..done + len], &mut out, len);
            }
            if sends {
                // FL adds every band sent to the destination into its buffer, low, mid, high
                l[done..done + len].fill(0.0);
                r[done..done + len].fill(0.0);
                for k in 0..3 {
                    if sel[k] {
                        for i in 0..len {
                            l[done + i] += self.bands[2 * k][i];
                            r[done + i] += self.bands[2 * k + 1][i];
                        }
                    }
                }
            } else {
                l[done..done + len].copy_from_slice(&self.bands[6][..len]);
                r[done..done + len].copy_from_slice(&self.bands[7][..len]);
            }
            done += len;
        }
    }

    fn latency_samples(&self) -> i32 {
        if !self.applied && self.has_expected {
            if (self.expected[4] * 1.998f32) as i32 == 1 {
                3 * fft_size((self.expected[6] * 5.994f32) as i32, self.rate as f32) / 4
            } else {
                0
            }
        } else {
            self.engine.latency_samples()
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effects::Effect as _;

    fn stereo_fx_input() -> (Vec<f32>, Vec<f32>) {
        let mut l = vec![0.0f32; 4096];
        let mut r = vec![0.0f32; 4096];
        for i in 0..4096 {
            l[i] = (1.5 * (2.0 * std::f64::consts::PI * 440.0 * i as f64 / 44100.0).sin() * (1.0f64).min(i as f64 / 400.0)) as f32;
            r[i] = (1.2 * (2.0 * std::f64::consts::PI * 660.0 * i as f64 / 44100.0).sin()) as f32;
        }
        (l, r)
    }

    fn state_bytes(words_in: &[i32; 17], mute: i32) -> Vec<u8> {
        let mut words = vec![4];
        words.extend_from_slice(words_in);
        words.extend_from_slice(&[0, 0, 0, mute]);
        let mut st = Vec::new();
        for w in &words {
            st.extend_from_slice(&w.to_le_bytes());
        }
        st.push(0);
        st.resize(st.len() + 24, 0);
        st
    }

    struct Case { words: [i32; 17], mute: i32, latency: i32, gold: [[(usize, f32, f32); 5]; 4] }
    const CASES: [Case; 7] = [
        Case { words: [19800, 48065, 3, 3, 0, 1, 2, 45820, 0, 0, 0, 300, -600, 0, 1, 2, 3], mute: 0, latency: 0, gold: [
            [(100, 0.0090178391, 0.0807745308), (1000, 0.0443177596, 0.000449771265), (2047, -0.0277729966, -0.00895843748), (3000, 0.0306171384, -0.00373467989), (4095, 0.00322337216, 0.00886098202)],
            [(100, 0.121696919, -0.131051332), (1000, 1.03903234, 0.0533506982), (2047, -0.651134431, -1.06304717), (3000, 0.717791438, -0.443113774), (4095, 0.0754866973, 1.05140531)],
            [(100, 1.72075161e-05, -0.00040520617), (1000, 0.000452454377, 0.000117809883), (2047, -0.000283558591, -0.00234806887), (3000, 0.000312690681, -0.00097864517), (4095, 3.28165661e-05, 0.00232247845)],
            [(100, 0.100601904, 0.0864751786), (1000, 0.788743436, 0.0366551876), (2047, -0.494284719, -0.730370402), (3000, 0.544887185, -0.304443926), (4095, 0.0573106967, 0.722373366)],
        ] },
        Case { words: [30000, 48065, 2, 3, 0, 0, 2, 45820, -900, 0, 0, 0, 0, 900, 1, 2, 3], mute: 8, latency: 0, gold: [
            [(100, -0.06870462, 0.0430903696), (1000, -0.581374586, -0.0143744675), (2047, 0.450544685, 0.249298006), (3000, -0.47477895, 0.101792879), (4095, -0.220592439, -0.244846866)],
            [(100, 0.0, 0.0), (1000, 0.0, 0.0), (2047, 0.0, 0.0), (3000, 0.0, 0.0), (4095, 0.0, 0.0)],
            [(100, -0.0655785128, 0.674460888), (1000, -0.335665613, -1.06249368), (2047, 0.535273552, 0.467255145), (3000, -0.507586002, -0.989780664), (4095, -0.696575642, 0.500667155)],
            [(100, -0.293243587, 3.01594687), (1000, -1.50097573, -4.7510891), (2047, 2.39354587, 2.08939266), (3000, -2.26973724, -4.42593384), (4095, -3.11482906, 2.23879886)],
        ] },
        Case { words: [40000, 10000, 0, 7, 0, 1, 2, 45820, 0, 200, 0, 0, 0, 0, 1, 2, 3], mute: 0, latency: 0, gold: [
            [(100, 0.0171653964, 0.0719543025), (1000, 0.260783046, -0.0546497703), (2047, -0.236395031, -0.087237671), (3000, 0.242068797, -0.103661537), (4095, 0.169910118, 0.140984371)],
            [(100, 0.00201279344, -1.5109539), (1000, 0.290754616, 1.94614983), (2047, -1.13570976, -1.65917897), (3000, 1.00995052, 1.43215704), (4095, 1.99373484, -0.085176453)],
            [(100, -0.000444336678, -0.000979390694), (1000, -5.45688827e-08, 7.50747904e-06), (2047, 3.00044505e-08, -6.34059734e-06), (3000, 6.5076847e-08, 5.3382596e-06), (4095, -2.39666864e-08, -2.14470973e-07)],
            [(100, 0.0178572834, -0.781959713), (1000, 0.424914241, 1.04396117), (2047, -0.877504408, -1.02385247), (3000, 0.812187135, 0.704798162), (4095, 1.2953757, 0.0929019526)],
        ] },
        Case { words: [15000, 45000, 1, 4, 0, 1, 2, 45820, 0, 0, 0, -1800, 0, 1800, 1, 2, 3], mute: 2, latency: 0, gold: [
            [(100, -0.00273601874, 0.0286290813), (1000, 0.0418281667, 0.0362898856), (2047, -0.0745894462, 0.00119503727), (3000, 0.069945626, 0.0419373475), (4095, 0.103130348, -0.0348644778)],
            [(100, 0.0, 0.0), (1000, 0.0, 0.0), (2047, 0.0, 0.0), (3000, 0.0, 0.0), (4095, 0.0, 0.0)],
            [(100, 1.42701356e-05, -0.000351782364), (1000, 2.80272197e-05, 0.000625129556), (2047, -4.9891918e-05, 2.06105178e-05), (3000, 4.68442995e-05, 0.000722356897), (4095, 6.91349633e-05, -0.000600588392)],
            [(100, 0.0475500524, -0.553698778), (1000, 0.508395135, 0.997257531), (2047, -0.906660676, 0.0328744054), (3000, 0.850252867, 1.15249836), (4095, 1.25358307, -0.958129764)],
        ] },
        Case { words: [22000, 50000, 6, 5, 0, 1, 2, 45820, 0, 0, 0, 0, 0, 0, 1, 2, 3], mute: 0, latency: 0, gold: [
            [(100, 3.86351439e-06, 0.000115638592), (1000, -0.00223262212, -4.85793389e-05), (2047, 0.000411115587, -2.57531383e-06), (3000, -0.000485932804, 7.87844056e-06), (4095, 0.000189639119, -4.06740628e-06)],
            [(100, -0.00987921655, -0.683375061), (1000, -0.876032948, 1.17169452), (2047, 0.424173862, -0.340972483), (3000, -0.499300569, 1.1738565), (4095, 0.195038065, -0.732422411)],
            [(100, -2.29351427e-09, -9.91509751e-07), (1000, 2.00191561e-08, 1.13525857e-06), (2047, 2.50544758e-07, -4.20314734e-07), (3000, 1.65429199e-07, 1.16024421e-06), (4095, -7.31824983e-08, -5.04818445e-07)],
            [(100, -0.00987535529, -0.683260441), (1000, -0.87826556, 1.17164707), (2047, 0.424585223, -0.340975463), (3000, -0.499786317, 1.17386556), (4095, 0.195227623, -0.732426941)],
        ] },
        Case { words: [25000, 48065, 3, 3, 1, 0, 1, 30000, 0, 0, 0, 0, 0, 0, 1, 2, 3], mute: 0, latency: 768, gold: [
            [(100, 0.0, 0.0), (1000, 0.119619228, 0.00655745994), (2047, -0.258448333, 0.0300254505), (3000, 0.257131875, 0.0218825918), (4095, 0.243620604, -0.0373107828)],
            [(100, 0.0, 0.0), (1000, 0.0, 0.0), (2047, 0.0, 0.0), (3000, 0.0, 0.0), (4095, 0.0, 0.0)],
            [(100, 0.0, 0.0), (1000, 0.679369271, 0.20265615), (2047, -1.23796761, 0.901739538), (3000, 1.23174798, 0.658331215), (4095, 1.16627932, -1.12146437)],
            [(100, 0.0, 0.0), (1000, 0.798988521, 0.209213614), (2047, -1.49641597, 0.93176496), (3000, 1.48887992, 0.680213809), (4095, 1.40989995, -1.15877521)],
        ] },
        Case { words: [20000, 45000, 2, 6, 1, 1, 1, 10000, 0, 0, 0, 0, 0, 0, 1, 2, 3], mute: 0, latency: 768, gold: [
            [(100, 0.0, 0.0), (1000, 0.0390846208, 0.00320863165), (2047, -0.0802573487, 0.0139643671), (3000, 0.0798483118, 0.0101885898), (4095, 0.0756546259, -0.0173618793)],
            [(100, 0.0, 0.0), (1000, 0.75990212, 0.206010818), (2047, -1.41615629, 0.91779983), (3000, 1.40902948, 0.670024157), (4095, 1.33424342, -1.14141202)],
            [(100, 0.0, 0.0), (1000, 1.7614849e-06, -5.86210172e-06), (2047, -2.34208687e-06, 7.51287303e-07), (3000, 2.19281083e-06, 1.06230493e-06), (4095, 1.8608597e-06, -1.35364621e-06)],
            [(100, 0.0, 0.0), (1000, 0.798988521, 0.2092136), (2047, -1.49641597, 0.93176496), (3000, 1.48887992, 0.680213809), (4095, 1.40989995, -1.15877521)],
        ] },
    ];

    #[test]
    fn engine_matches_fl_goldens() {
        // `tests.cpp` `frequency_splitter_engine` (REA_rodada62): our own states through
        // Frequency Splitter_x64.dll from its creation (gains ramping up from 0, FFT response
        // faded in), blocks of 512 at 44.1 kHz; every band sent to its own destination.
        // IIR modes are bit-exact; the FFT mode's residual is the plug-in's single-precision FFT.
        let (l, r) = stereo_fx_input();
        for c in &CASES {
            let st = state_bytes(&c.words, c.mute);
            let s = parse_state(&st).expect("state parses");
            let mut e = Engine::new();
            for i in 0..ENGINE_PARAMS {
                e.set_parameter(i as i32, s.params[i]);
            }
            e.prepare(44100.0);
            e.reset(false);
            let mut o: [Vec<f32>; 8] = Default::default();
            for v in &mut o {
                *v = vec![0.0; 4096];
            }
            for b in (0..4096).step_by(512) {
                let [o0, o1, o2, o3, o4, o5, o6, o7] = &mut o;
                let mut out: [Option<&mut [f32]>; 8] = [
                    Some(&mut o0[b..b + 512]),
                    Some(&mut o1[b..b + 512]),
                    Some(&mut o2[b..b + 512]),
                    Some(&mut o3[b..b + 512]),
                    Some(&mut o4[b..b + 512]),
                    Some(&mut o5[b..b + 512]),
                    Some(&mut o6[b..b + 512]),
                    Some(&mut o7[b..b + 512]),
                ];
                e.process(&l[b..b + 512], &r[b..b + 512], &mut out, 512);
            }
            assert_eq!(e.latency_samples(), c.latency);
            let tol = if c.latency > 0 { 2e-5f32 } else { 2e-6f32 };
            for k in 0..4 {
                for &(i, gl, gr) in &c.gold[k] {
                    assert!(
                        (o[2 * k][i] - gl).abs() <= tol * 1.0f32.max(gl.abs())
                            && (o[2 * k + 1][i] - gr).abs() <= tol * 1.0f32.max(gr.abs()),
                        "case words={:?} band={} i={} got ({}, {}) want ({}, {})",
                        c.words,
                        k,
                        i,
                        o[2 * k][i],
                        o[2 * k + 1][i],
                        gl,
                        gr
                    );
                }
            }

            // the mixer effect: the summed output of an instance that has been running, and a
            // Patcher bus = the bands sent to it
            for bus in [0i32, 3] {
                let mut params: EffectParams = [0.0; 192];
                to_params(&s, &mut params, bus);
                if bus == 3 {
                    assert_eq!(params[OUTPUT_HIGH], 1.0);
                    assert_eq!(params[OUTPUT_LOW], 0.0);
                }
                let mut settled = Engine::new();
                for i in 0..ENGINE_PARAMS {
                    settled.set_parameter(i as i32, s.params[i]);
                }
                settled.prepare(44100.0);
                settled.reset(true);
                let (mut sl, mut sr, mut hl, mut hr) = (vec![0.0f32; 4096], vec![0.0f32; 4096], vec![0.0f32; 4096], vec![0.0f32; 4096]);
                {
                    let (a, b2, c2, d) = (hl.as_mut_slice(), hr.as_mut_slice(), sl.as_mut_slice(), sr.as_mut_slice());
                    let mut out: [Option<&mut [f32]>; 8] = [None, None, None, None, Some(a), Some(b2), Some(c2), Some(d)];
                    settled.process(&l, &r, &mut out, 4096);
                }
                let mut fx = make_with_params(&params);
                fx.prepare(44100.0);
                assert_eq!(fx.latency_samples(), c.latency, "bus={bus}");
                let (mut ml, mut mr) = (l.clone(), r.clone());
                for b in (0..4096).step_by(300) {
                    let m = 300.min(4096 - b);
                    fx.process(&mut ml[b..b + m], &mut mr[b..b + m], m, &params, 120.0);
                }
                let (wl, wr) = if bus == 0 { (&sl, &sr) } else { (&hl, &hr) };
                assert_eq!(&ml, wl, "bus={bus} words={:?}", c.words);
                assert_eq!(&mr, wr, "bus={bus} words={:?}", c.words);
            }
        }
        assert!(parse_state(&vec![0x58u8; 0]).is_none());
        assert!(parse_state(&[0x58, 0]).is_none());
        assert_eq!(param_text(2, 3.0 / 7.0), "24 dB/oct");
        assert_eq!(param_text(11, 0.5), "0.0 dB");
        assert_eq!(param_text(0, 0.0), "30.0 Hz");
        assert_eq!(param_text(4, 1.0), "FFT");
    }

    #[test]
    fn state_parse_laws_and_info() {
        let s = parse_state(&state_bytes(&CASES[0].words, 0)).expect("parses");
        assert_eq!(s.destinations(), [1, 2, 3]);
        assert!(bus_used(&s, 0));
        assert!(bus_used(&s, 2));
        assert!(!bus_used(&s, 3) == false);
        let mut params: EffectParams = [0.0; 192];
        to_params(&s, &mut params, 0);
        assert_eq!(params[OUTPUT_LOW], 0.0);
        assert_eq!(params[OUTPUT_MID], 0.0);
        // unsorted frequencies are sorted by the wrapper, levels mapped from -1800..1800
        let mut w = CASES[0].words;
        w[0] = 48065;
        w[1] = 19800;
        let s2 = parse_state(&state_bytes(&w, 0)).expect("parses");
        assert_eq!(s2.params[0], s.params[0]);
        assert_eq!(s2.params[1], s.params[1]);
        let inf = info();
        assert_eq!(inf.name, "Frequency Splitter");
        assert_eq!(inf.params.len(), SLOT_PARAMS);
        assert_eq!(inf.params[5].default_value, 1.0);
        // slope edges and frequency law
        assert_eq!(scope_slope(0.0), 6);
        assert_eq!(scope_slope(0.125), 12);
        assert_eq!(scope_slope(0.999), 96);
        assert!((frequency_of(0.0) - 30.0).abs() < 1e-6);
        assert_eq!(level_of(0.5), 1.0);
        assert_eq!(level_of(0.0), 0.0);
    }

    fn scope_slope(v: f32) -> i32 {
        slope_of(v)
    }
}

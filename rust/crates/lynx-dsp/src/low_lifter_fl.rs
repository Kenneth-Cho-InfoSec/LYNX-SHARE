//! Port of `src/core/LowLifterFl.{h,cpp}`: FL Studio's Low Lifter as a LYNX mixer effect — the
//! plug-in's own bass enhancer (a Faust program in FL's shared DSP library), rebuilt in
//! docs/analise/REA_rodada154.md §5.
//!
//! Per channel: a 24 dB/oct crossover (two TPT state-variable filters) splits off the low band; in
//! multiband mode it is split again into four bands around the crossover (½, ¼ of it). Each band,
//! times the pre gain, goes through a look-ahead peak limiter (4 hold stages, envelope bounded
//! below at 1, 4 attack / release stages) and the Chebyshev enhancer `u + a·T₂(u) + a²·T₃(u)`
//! normalised by `1 + 2a` (`a = 10^(slope/20)`), then a 20 Hz high-pass. The bands are summed,
//! faded in over the first second, optionally diffused by four rotation all-passes, scaled by the
//! low gain and the polarity, added to the delayed high band, high-passed at the low cut; the dry
//! signal runs through matching all-passes and the same delay; Dry/Wet mixes them. Parameters are
//! FL's controls over their range, value = raw / max.
//!
//! Float32 like the library; the order of every sum and product follows the library's build (the
//! two channels were compiled with different groupings in a few places, kept here).

use std::any::Any;

use crate::bass_harmonics;
use crate::delphi_math;
use crate::denormals::ScopedFlushDenormals;
use crate::effects::{Effect, EffectParams};
use crate::ildsp_math;

pub const NUM_PARAMS: usize = 15;
/// Round 190mm (sub-round dyn), hidden after the named ones: the psycho-acoustic bass law
/// (`bass_harmonics`; 1 = on) and its values.
pub const BASS_LAW: usize = NUM_PARAMS; // 15
pub const BASS_MAXX: usize = 16;
pub const BASS_FREQ: usize = 17;
pub const BASS_INPUT: usize = 18;
pub const BASS_ORIG: usize = 19;
pub const BASS_HARM: usize = 20;
pub const BASS_OUT: usize = 21;
pub const BASS_END: usize = 22;

pub const RAW_MAX: [i32; NUM_PARAMS] = [1, 10000, 10000, 10000, 1, 1, 10000, 10000, 10000, 10000, 10000, 10000, 1, 1, 1];

const SQRT2: f32 = 1.4142135;
const TWO_SQRT2: f32 = 2.828427;

/// The library's `tanf` for |x| ≤ π/4 (the engine's arguments): x below 2⁻²⁷, x + x³/3 below 2⁻¹³,
/// else a rational fit, evaluated in double with fused multiply-adds when the CPU has them (as the
/// library dispatches), then rounded to float.
fn tanf(xf: f32) -> f32 {
    let x = xf as f64;
    let ax = x.abs();
    if ax > 0.7853981633974483 {
        return x.tan() as f32;
    }
    if ax < 7.450580596923828e-09 {
        return xf;
    }
    let fma = ildsp_math::use_fma();
    if ax < 1.220703125e-04 {
        let x3 = (x * x) * x;
        return ildsp_math::d2f(if fma {
            ildsp_math::fma_d(x3, 0.3333333333333333, x)
        } else {
            x3 * 0.3333333333333333 + x
        });
    }
    let x2 = x * x;
    let (p, q) = if fma {
        (
            ildsp_math::fma_d(-0.017203248047148168, x2, 0.3852960712639954),
            ildsp_math::fma_d(ildsp_math::fma_d(0.01844239256901656, x2, -0.5139650547885454), x2, 1.1558882143468838),
        )
    } else {
        (
            -0.017203248047148168 * x2 + 0.3852960712639954,
            (0.01844239256901656 * x2 + -0.5139650547885454) * x2 + 1.1558882143468838,
        )
    };
    let r = p / q;
    let x3 = x2 * x;
    ildsp_math::d2f(if fma { ildsp_math::fma_d(x3, r, x) } else { x3 * r + x })
}

fn i32_at(d: &[u8], o: usize) -> i32 {
    i32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]])
}

/// The engine value the front end sends for control k at raw value v (dB / Hz / amounts, the
/// switches as their raw).
pub fn engine_value(k: i32, raw: i32) -> f32 {
    let x = ((raw as f64) * (1.0 / RAW_MAX[(k.clamp(0, NUM_PARAMS as i32 - 1)) as usize] as f64)).clamp(0.0, 1.0) as f32;
    let lerp = |a: f64, b: f64, c: f64| -> f32 {
        let p = if x > 0.0f32 { delphi_math::exp(delphi_math::ln(x as f64) / c) } else { 0.0 };
        (a + (b - a) * p) as f32
    };
    match k {
        1 | 7 => x,
        2 => lerp(-120.0, 12.0, 7.275),
        3 => lerp(-60.0, 0.0, 3.105),
        6 => lerp(0.0, 18.0, 1.0),
        8 => lerp(-0.99, 0.99, 1.0),
        9 => lerp(-120.0, 0.0, 5.0),
        10 | 11 => lerp(20.0, 120.0, 0.498918),
        _ => raw as f32,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct State {
    pub raw: [i32; NUM_PARAMS],
}

impl Default for State {
    fn default() -> Self {
        Self { raw: [1, 10000, 4999, 6993, 1, 0, 4998, 0, 5000, 10000, 8920, 0, 0, 1, 1] }
    }
}

/// FL's state (0xD5): i32 version (6) + 15 × i32 controls + UI bytes.
pub fn parse(d: &[u8]) -> Option<State> {
    if d.len() < 4 + 4 * NUM_PARAMS {
        return None;
    }
    let v = i32_at(d, 0);
    if v != 6 {
        return None;
    }
    let mut s = State { raw: [0; NUM_PARAMS] };
    for k in 0..NUM_PARAMS {
        s.raw[k] = i32_at(d, 4 + 4 * k).clamp(0, RAW_MAX[k]);
    }
    Some(s)
}

pub fn to_params(s: &State, params: &mut [f32]) {
    for k in 0..NUM_PARAMS.min(params.len()) {
        params[k] = (s.raw[k] as f64 / RAW_MAX[k] as f64) as f32;
    }
}

fn lround(x: f32) -> i32 {
    x.round() as i32
}

pub fn param_text(param: i32, v01: f32) -> String {
    let raw = lround(v01.clamp(0.0, 1.0) * RAW_MAX[param.clamp(0, NUM_PARAMS as i32 - 1) as usize] as f32);
    match param {
        1 | 7 => format!("{:.0}%", raw as f64 / 100.0),
        2 | 3 | 6 | 9 => format!("{:.1} dB", engine_value(param, raw) as f64),
        8 => format!("{:.2}", engine_value(param, raw) as f64),
        10 | 11 => format!("{:.0} Hz", engine_value(param, raw) as f64),
        _ => {
            if raw != 0 {
                "On".to_string()
            } else {
                "Off".to_string()
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Svf {
    s1: f32,
    s2: f32,
}

#[derive(Clone, Copy, Debug, Default)]
struct Smooth {
    s: f32,
}

/// One TPT state-variable step: returns v = (x − (s1·k + s2))·g·inv; bp = s1 + v; lp = bp·g + s2;
/// the states advance.
#[derive(Clone, Copy, Debug)]
struct Step {
    v: f32,
    lp: f32,
    bp: f32,
}

fn svf(s: &mut Svf, x: f32, g: f32, k: f32, inv: f32) -> Step {
    let v = ((x - (s.s1 * k + s.s2)) * g) * inv;
    let bp = s.s1 + v;
    let t = bp * g;
    let lp = t + s.s2;
    s.s1 = (v + v) + s.s1;
    s.s2 = (t + t) + s.s2;
    Step { v, lp, bp }
}

fn smooth(s: &mut Smooth, target: f32, k: f32, k2: f32) -> f32 {
    let d = target - s.s;
    let o = k * d + s.s;
    s.s = k2 * d + s.s;
    o
}

fn ap_length(xo_inv: f32, len: f32) -> f32 {
    let mut r = xo_inv * len - 1.0f32;
    if r <= 0.0f32 {
        r = 0.0f32;
    }
    if 48000.0f32 <= r {
        r = 48000.0f32;
    }
    r
}

struct Harmonics {
    buf: Vec<f32>,
    count: [i32; 4],
    hold: [f32; 4],
    env: [f32; 4],
    dc: Svf,
}

impl Harmonics {
    fn new() -> Self {
        Self { buf: vec![0.0; 2048], count: [0; 4], hold: [0.0; 4], env: [0.0; 4], dc: Svf::default() }
    }
}

struct Channel {
    a: Svf,
    b: Svf,
    c: Svf,
    d: Svf,
    e: Svf,
    f: Svf,
    g: Svf,
    h: Svf,
    i: Svf,
    j: Svf,
    low_cut: Svf,
    dry_a: Svf,
    dry_b: Svf,
    dry_c: Svf,
    dry1: f32,
    high: Vec<f32>,
    dry_buf: Vec<f32>,
    band: [Harmonics; 4],
    ap0: Vec<f32>,
    ap1: Vec<f32>,
    ap2: Vec<f32>,
    ap3: Vec<f32>,
    z: [f32; 4],
}

impl Channel {
    fn new() -> Self {
        Self {
            a: Svf::default(),
            b: Svf::default(),
            c: Svf::default(),
            d: Svf::default(),
            e: Svf::default(),
            f: Svf::default(),
            g: Svf::default(),
            h: Svf::default(),
            i: Svf::default(),
            j: Svf::default(),
            low_cut: Svf::default(),
            dry_a: Svf::default(),
            dry_b: Svf::default(),
            dry_c: Svf::default(),
            dry1: 0.0,
            high: vec![0.0; 2048],
            dry_buf: vec![0.0; 2048],
            band: [Harmonics::new(), Harmonics::new(), Harmonics::new(), Harmonics::new()],
            ap0: vec![0.0; 8192],
            ap1: vec![0.0; 2048],
            ap2: vec![0.0; 2048],
            ap3: vec![0.0; 2048],
            z: [0.0; 4],
        }
    }
}

// `#[allow(clippy::too_many_arguments)]` is avoided by keeping the C++'s parameter list in order.
#[allow(clippy::too_many_arguments)]
fn run_harmonics(
    h: &mut Harmonics,
    index: i32,
    inp: f32,
    delay: i32,
    hold_len: f32,
    k_attack: f32,
    k_release: f32,
    a: f32,
    b: f32,
    norm: f32,
    g0_twice: f32,
    g0_half: f32,
    g0_two: f32,
    k0: f32,
) -> f32 {
    h.buf[(index & 0x7ff) as usize] = inp;
    let mut x = inp.abs();
    let xd = h.buf[(index.wrapping_sub(delay) & 0x7ff) as usize];
    for k in 0..4 {
        let keep = (h.count[k] as f32) < hold_len && x < h.hold[k];
        h.count[k] = if keep { h.count[k] + 1 } else { 0 };
        if keep {
            x = h.hold[k];
        }
        h.hold[k] = x;
    }
    if x <= 1.0f32 {
        x = 1.0f32;
    }
    for k in 0..4 {
        let c = if x <= h.env[k] { k_release } else { k_attack };
        h.env[k] = (1.0f32 - c) * x + c * h.env[k];
        x = h.env[k];
    }
    let e = x;
    let t2 = (xd * xd) / (e * e);
    let t2 = (t2 + t2) - 1.0f32;
    let y = (((((t2 + t2) - 1.0f32) * b + 1.0f32) * xd) / e + t2 * a) * norm;
    let w = y - (h.dc.s1 * k0 + h.dc.s2);
    let s1 = h.dc.s1;
    h.dc.s1 = w * g0_twice + s1;
    h.dc.s2 = (w * g0_half + s1) * g0_two + h.dc.s2;
    w
}

pub struct Engine {
    fs: f32,
    kg: f32,
    kg2: f32,
    pi_fs: f32,
    quarter_pi_fs: f32,
    half_pi_fs: f32,
    g0: f32,
    k0: f32,
    g0_inv: f32,
    g0_half: f32,
    g0_twice: f32,
    g0_two: f32,
    hold_base: f32,
    k_release: f32,
    attack_base: f32,
    k_slope: f32,
    k_slope2: f32,
    k_fade: f32,
    k_fade2: f32,
    ap_len: [f32; 4],
    on: f32,
    dry_wet: f32,
    low_cut_hz: f32,
    high_switch: f32,
    high_gain_db: f32,
    multiband: f32,
    crossover_hz: f32,
    lookahead: f32,
    invert: f32,
    low_switch: f32,
    low_gain_db: f32,
    diff_mix: f32,
    diff_depth: f32,
    pre_gain_db: f32,
    slope_db: f32,
    mix: Smooth,
    low_cut: Smooth,
    hi_sw: Smooth,
    hi_gain: Smooth,
    mb: Smooth,
    xover: Smooth,
    pol: Smooth,
    lo_sw: Smooth,
    lo_gain: Smooth,
    d_mix: Smooth,
    d_depth: Smooth,
    pre_gain: Smooth,
    slope: Smooth,
    fade: Smooth,
    index: i32,
    ch: [Channel; 2],
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

impl Engine {
    pub fn new() -> Self {
        let mut e = Self {
            fs: 44100.0,
            kg: 0.0,
            kg2: 0.0,
            pi_fs: 0.0,
            quarter_pi_fs: 0.0,
            half_pi_fs: 0.0,
            g0: 0.0,
            k0: 0.0,
            g0_inv: 0.0,
            g0_half: 0.0,
            g0_twice: 0.0,
            g0_two: 0.0,
            hold_base: 0.0,
            k_release: 0.0,
            attack_base: 0.0,
            k_slope: 0.0,
            k_slope2: 0.0,
            k_fade: 0.0,
            k_fade2: 0.0,
            ap_len: [0.0; 4],
            on: 1.0,
            dry_wet: 1.0,
            low_cut_hz: 20.0,
            high_switch: 1.0,
            high_gain_db: 0.0,
            multiband: 0.0,
            crossover_hz: 60.0,
            lookahead: 0.0,
            invert: 0.0,
            low_switch: 1.0,
            low_gain_db: 0.0,
            diff_mix: 0.0,
            diff_depth: 0.0,
            pre_gain_db: 0.0,
            slope_db: -60.0,
            mix: Smooth::default(),
            low_cut: Smooth::default(),
            hi_sw: Smooth::default(),
            hi_gain: Smooth::default(),
            mb: Smooth::default(),
            xover: Smooth::default(),
            pol: Smooth::default(),
            lo_sw: Smooth::default(),
            lo_gain: Smooth::default(),
            d_mix: Smooth::default(),
            d_depth: Smooth::default(),
            pre_gain: Smooth::default(),
            slope: Smooth::default(),
            fade: Smooth::default(),
            index: 0,
            ch: [Channel::new(), Channel::new()],
        };
        e.init(44100);
        e
    }

    pub fn init(&mut self, sample_rate: i32) {
        let mut r = sample_rate as f32;
        if r <= 1.0f32 {
            r = 1.0f32;
        }
        self.fs = if r < 192000.0f32 { r } else { 192000.0f32 };
        let inv = 1.0f32 / self.fs;
        self.g0 = tanf(inv * 62.831852f32);
        self.kg = self.g0 / (self.g0 + 1.0f32);
        self.kg2 = self.kg + self.kg;
        self.pi_fs = inv * 3.1415927f32;
        self.quarter_pi_fs = inv * 0.7853982f32;
        self.half_pi_fs = inv * 1.5707964f32;
        self.k0 = self.g0 + SQRT2;
        let d0 = self.k0 * self.g0 + 1.0f32;
        self.g0_inv = 1.0f32 / d0;
        self.g0_half = self.g0_inv * self.g0;
        self.g0_twice = self.g0_half + self.g0_half;
        self.g0_two = self.g0 + self.g0;
        self.hold_base = self.fs * 0.25f32;
        self.k_release = ildsp_math::expf(inv * -144.44786f32);
        self.attack_base = inv * 14.444787f32;
        {
            let t = tanf(inv * 15.707963f32);
            self.k_slope = t / (t + 1.0f32);
            self.k_slope2 = self.k_slope + self.k_slope;
        }
        {
            let t = tanf(self.pi_fs);
            self.k_fade = t / (t + 1.0f32);
            self.k_fade2 = self.k_fade + self.k_fade;
        }
        self.ap_len[0] = self.fs * 0.5f32;
        self.ap_len[1] = self.fs * 0.20710678f32;
        self.ap_len[2] = self.fs * 0.15891862f32;
        self.ap_len[3] = self.fs * 0.1339746f32;
        for s in [
            &mut self.mix, &mut self.low_cut, &mut self.hi_sw, &mut self.hi_gain, &mut self.mb, &mut self.xover,
            &mut self.pol, &mut self.lo_sw, &mut self.lo_gain, &mut self.d_mix, &mut self.d_depth, &mut self.pre_gain,
            &mut self.slope, &mut self.fade,
        ] {
            s.s = 0.0f32;
        }
        self.index = 0;
        self.ch = [Channel::new(), Channel::new()];
    }

    pub fn set_control(&mut self, k: i32, v: f32) {
        match k {
            0 => self.on = v,
            1 => self.dry_wet = v,
            2 => self.low_gain_db = v,
            3 => self.slope_db = v,
            4 => self.lookahead = v,
            5 => self.invert = v,
            6 => self.pre_gain_db = v,
            7 => self.diff_mix = v,
            8 => self.diff_depth = v,
            9 => self.high_gain_db = v,
            10 => self.crossover_hz = v,
            11 => self.low_cut_hz = v,
            12 => self.multiband = v,
            13 => self.high_switch = v,
            14 => self.low_switch = v,
            _ => {}
        }
    }

    /// C++ `process(const float* inL, const float* inR, float* outL, float* outR, int n)`: copied
    /// to the output buffers first when they differ, which is sample-identical because every
    /// sample is read before that sample is written.
    pub fn process(&mut self, in_l: &[f32], in_r: &[f32], out_l: &mut [f32], out_r: &mut [f32], n: usize) {
        let n = n.min(in_l.len()).min(in_r.len()).min(out_l.len()).min(out_r.len());
        out_l[..n].copy_from_slice(&in_l[..n]);
        out_r[..n].copy_from_slice(&in_r[..n]);
        self.process_in_place(&mut out_l[..n], &mut out_r[..n], n);
    }

    pub fn process_in_place(&mut self, in_l: &mut [f32], in_r: &mut [f32], n: usize) {
        let _ftz = ScopedFlushDenormals::new();
        let n = n.min(in_l.len()).min(in_r.len());
        let t_mix = if (self.on as i32) == 0 { 1.0f32 } else { 1.0f32 - self.dry_wet };
        let t_low_cut = self.low_cut_hz;
        let t_hi_sw = self.high_switch;
        let t_hi_gain = ildsp_math::powf(10.0f32, self.high_gain_db * 0.05f32);
        let t_mb = self.multiband;
        let t_xover = self.crossover_hz;
        let la = if (self.lookahead as i32) == 0 { 0.0f32 } else { 0.01f32 };
        let delay = (la * self.fs) as i32;
        let t_pol = if (self.invert as i32) == 0 { 1.0f32 } else { -1.0f32 };
        let t_lo_sw = self.low_switch;
        let t_lo_gain = ildsp_math::powf(10.0f32, self.low_gain_db * 0.05f32);
        let t_d_mix = self.diff_mix;
        let t_d_depth = self.diff_depth;
        let t_pre = ildsp_math::powf(10.0f32, self.pre_gain_db * 0.05f32);
        let hold_len = ((la + 0.05f32) * self.hold_base).round_ties_even();
        let k_attack = ildsp_math::expf(-(self.attack_base / la));
        let t_slope = self.slope_db;

        for i in 0..n {
            // --- shared controls
            let dry_g = smooth(&mut self.mix, t_mix, self.kg, self.kg2);
            let wet_g = 1.0f32 - dry_g;
            let w_lc = tanf(smooth(&mut self.low_cut, t_low_cut, self.kg, self.kg2) * self.pi_fs);
            let hs = smooth(&mut self.hi_sw, t_hi_sw, self.kg, self.kg2);
            let hg = smooth(&mut self.hi_gain, t_hi_gain, self.kg, self.kg2);
            let hi_g = hg * hs;
            let mb_o = smooth(&mut self.mb, t_mb, self.kg, self.kg2);
            let mb1 = 1.0f32 - mb_o;
            let mut xo = smooth(&mut self.xover, t_xover, self.kg, self.kg2);
            if xo <= 20.0f32 {
                xo = 20.0f32;
            }
            let g1 = tanf(self.pi_fs * xo);
            let k1 = g1 + SQRT2;
            let d1 = k1 * g1 + 1.0f32;
            let inv1 = 1.0f32 / d1;
            let g2 = tanf(xo * self.quarter_pi_fs);
            let g3 = tanf(xo * self.half_pi_fs);
            let k3 = g3 + SQRT2;
            let d3 = k3 * g3 + 1.0f32;
            let inv3 = 1.0f32 / d3;
            let k2 = g2 + SQRT2;
            let d2 = k2 * g2 + 1.0f32;
            let inv2 = 1.0f32 / d2;
            let pol_o = smooth(&mut self.pol, t_pol, self.kg, self.kg2);
            let ls_o = smooth(&mut self.lo_sw, t_lo_sw, self.kg, self.kg2);
            let lg_o = smooth(&mut self.lo_gain, t_lo_gain, self.kg, self.kg2);
            let low_chain = lg_o * (ls_o * pol_o);
            let dm = smooth(&mut self.d_mix, t_d_mix, self.kg, self.kg2);
            let mut c = smooth(&mut self.d_depth, t_d_depth, self.kg, self.kg2);
            if 0.99f32 <= c {
                c = 0.99f32;
            }
            if c <= -0.99f32 {
                c = -0.99f32;
            }
            let s = (1.0f32 - c * c).sqrt();
            let pre = smooth(&mut self.pre_gain, t_pre, self.kg, self.kg2);
            let sl_o = smooth(&mut self.slope, t_slope, self.k_slope, self.k_slope2);
            let a_ch = ildsp_math::powf(10.0f32, sl_o * 0.05f32);
            let b_ch = ildsp_math::powf(10.0f32, sl_o * 0.1f32);
            let norm = 1.0f32 / ((a_ch + a_ch) + 1.0f32);
            let xo_inv = 1.0f32 / xo;
            let fd = smooth(&mut self.fade, 1.0f32, self.k_fade, self.k_fade2);
            let len = [
                ap_length(xo_inv, self.ap_len[0]) as i32,
                ap_length(xo_inv, self.ap_len[1]) as i32,
                ap_length(xo_inv, self.ap_len[2]) as i32,
                ap_length(xo_inv, self.ap_len[3]) as i32,
            ];
            let k_lc = w_lc + SQRT2;
            let inv_lc = 1.0f32 / (w_lc * k_lc + 1.0f32);
            let w_lc1 = w_lc + 1.0f32;
            let index = self.index;

            for side in 0..2 {
                let x = if side == 0 { in_l[i] } else { in_r[i] };
                let ch = &mut self.ch[side];
                // crossover: 24 dB low band (A -> B), and the split around 1/2 / 1/4 of it (C, D, E) and back (F, G)
                let a = svf(&mut ch.a, x, g1, k1, inv1);
                let b = svf(&mut ch.b, a.lp, g1, k1, inv1);
                let cc = svf(&mut ch.c, x, g3, k3, inv3);
                let h_c = x - cc.bp * TWO_SQRT2;
                let d = svf(&mut ch.d, cc.lp, g3, k3, inv3);
                let e_step = {
                    let ev = ((h_c - ((ch.e.s1 * k2 + d.lp) + ch.e.s2)) * g2) * inv2;
                    let ebp = ch.e.s1 + ev;
                    let et = ebp * g2;
                    ch.e.s1 = (ev + ev) + ch.e.s1;
                    ch.e.s2 = (et + et) + ch.e.s2;
                    // `lp` of the E step is never read by the C++ (only `bp` is).
                    Step { v: ev, lp: 0.0, bp: ebp }
                };
                let h_e = h_c - (e_step.bp * TWO_SQRT2 + d.lp);
                let f = svf(&mut ch.f, h_e, g1, k1, inv1);
                let g = svf(&mut ch.g, f.lp, g1, k1, inv1);
                ch.high[(index & 0x7ff) as usize] =
                    ((h_e - f.bp * TWO_SQRT2) - g.lp) * mb_o + ((x - a.bp * TWO_SQRT2) - b.lp) * mb1;
                // the four bands into the enhancers
                let h_step = svf(&mut ch.h, d.lp, g1, k1, inv1);
                let h_h = d.lp - h_step.bp * TWO_SQRT2;
                let i_step = svf(&mut ch.i, h_h, g2, k2, inv2);
                let j_step = svf(&mut ch.j, i_step.lp, g2, k2, inv2);
                let (g0_inv, g0_twice, g0_half, g0_two, k0) =
                    (self.g0_inv, self.g0_twice, self.g0_half, self.g0_two, self.k0);
                let y1 = run_harmonics(
                    &mut ch.band[0], index, pre * j_step.lp, delay, hold_len, k_attack, self.k_release, a_ch, b_ch, norm,
                    g0_twice, g0_half, g0_two, k0,
                );
                let y2 = run_harmonics(
                    &mut ch.band[1], index, ((h_h - i_step.bp * TWO_SQRT2) - j_step.lp) * pre, delay, hold_len, k_attack,
                    self.k_release, a_ch, b_ch, norm, g0_twice, g0_half, g0_two, k0,
                );
                let y3 = run_harmonics(
                    &mut ch.band[2], index, pre * g.lp, delay, hold_len, k_attack, self.k_release, a_ch, b_ch, norm,
                    g0_twice, g0_half, g0_two, k0,
                );
                let y4 = run_harmonics(
                    &mut ch.band[3], index, pre * b.lp, delay, hold_len, k_attack, self.k_release, a_ch, b_ch, norm,
                    g0_twice, g0_half, g0_two, k0,
                );
                let sum = ((y2 * g0_inv + y1 * g0_inv) + y3 * g0_inv) * mb_o;
                let low_band;
                if side == 0 {
                    let hf = (sum + mb1 * (y4 * g0_inv)) * fd;
                    ch.ap0[(index & 0x1fff) as usize] = s * hf - c * ch.z[0];
                    let z0 = ch.ap0[(index.wrapping_sub(len[0]) & 0x1fff) as usize];
                    let out0 = c * hf + s * ch.z[0];
                    ch.z[0] = z0;
                    let mut o = out0;
                    for k in 1..4 {
                        let buf: &mut Vec<f32> = match k {
                            1 => &mut ch.ap1,
                            2 => &mut ch.ap2,
                            _ => &mut ch.ap3,
                        };
                        buf[(index & 0x7ff) as usize] = s * o - c * ch.z[k];
                        let zk = buf[(index.wrapping_sub(len[k]) & 0x7ff) as usize];
                        o = c * o + s * ch.z[k];
                        ch.z[k] = zk;
                    }
                    low_band = ((o * dm + (1.0f32 - dm) * hf) * low_chain)
                        + hi_g * ch.high[(index.wrapping_sub(delay) & 0x7ff) as usize];
                } else {
                    let s0 = sum + (y4 * g0_inv) * mb1;
                    ch.ap0[(index & 0x1fff) as usize] = (s0 * fd) * s - c * ch.z[0];
                    let z0 = ch.ap0[(index.wrapping_sub(len[0]) & 0x1fff) as usize];
                    let out0 = (c * fd) * s0 + s * ch.z[0];
                    ch.z[0] = z0;
                    let mut o = out0;
                    for k in 1..4 {
                        let buf: &mut Vec<f32> = match k {
                            1 => &mut ch.ap1,
                            2 => &mut ch.ap2,
                            _ => &mut ch.ap3,
                        };
                        buf[(index & 0x7ff) as usize] = s * o - c * ch.z[k];
                        let zk = buf[(index.wrapping_sub(len[k]) & 0x7ff) as usize];
                        o = c * o + s * ch.z[k];
                        ch.z[k] = zk;
                    }
                    low_band = ((o * dm + ((1.0f32 - dm) * fd) * s0) * low_chain)
                        + hi_g * ch.high[(index.wrapping_sub(delay) & 0x7ff) as usize];
                }
                // low cut (TPT high-pass)
                let e = low_band - (ch.low_cut.s1 * k_lc + ch.low_cut.s2);
                {
                    let v = (w_lc * e) * inv_lc;
                    let s1 = ch.low_cut.s1;
                    ch.low_cut.s1 = (v + v) + s1;
                    let t = (v + s1) * w_lc;
                    ch.low_cut.s2 = (t + t) + ch.low_cut.s2;
                }
                let wet_out = inv_lc * e;
                // dry path: the matching all-passes
                let mut ap;
                {
                    let s1 = ch.dry_a.s1;
                    let v = if side == 0 {
                        ((((s1 * k1 + x) + ch.dry_a.s2) * g1) * inv1)
                    } else {
                        ((((s1 * k1 + x) + ch.dry_a.s2) * g1) / d1)
                    };
                    ch.dry_a.s1 = s1 - (v + v);
                    let t = (s1 - v) * g1;
                    ch.dry_a.s2 = (t + t) + ch.dry_a.s2;
                    ap = -x - (s1 - v) * TWO_SQRT2;
                }
                {
                    let mut w = ((ap - ch.dry1) * w_lc) / w_lc1;
                    w = w + w;
                    let z = ch.dry1;
                    ch.dry1 = w + z;
                    ap = ((z + z) + w) - ap;
                }
                let ap3;
                {
                    let s1 = ch.dry_b.s1;
                    let v = if side == 0 {
                        ((ap - (k2 * s1 + ch.dry_b.s2)) * g2) * inv2
                    } else {
                        ((ap - (s1 * k2 + ch.dry_b.s2)) * g2) / d2
                    };
                    ch.dry_b.s1 = (v + v) + s1;
                    let t = (v + s1) * g2;
                    ap3 = ap - (v + s1) * TWO_SQRT2;
                    ch.dry_b.s2 = (t + t) + ch.dry_b.s2;
                }
                {
                    let s1 = ch.dry_c.s1;
                    let v = if side == 0 {
                        (((ap3 - (s1 * k3 + ch.dry_c.s2)) * g3) * inv3)
                    } else {
                        (((ap3 - (s1 * k3 + ch.dry_c.s2)) * g3) / d3)
                    };
                    ch.dry_c.s1 = (v + v) + s1;
                    let bp2 = (v + s1) * TWO_SQRT2;
                    let t = (v + s1) * g3;
                    ch.dry_c.s2 = (t + t) + ch.dry_c.s2;
                    ch.dry_buf[(index & 0x7ff) as usize] = (ap3 - bp2) * mb_o + ap * mb1;
                }
                let out = dry_g * ch.dry_buf[(index.wrapping_sub(delay) & 0x7ff) as usize] + wet_out * wet_g;
                if side == 0 {
                    in_l[i] = out;
                } else {
                    in_r[i] = out;
                }
            }
            self.index = self.index.wrapping_add(1);
        }
    }
}

pub fn bass_level_value(db: f64) -> f32 {
    if db <= -71.9 { 0.0f32 } else { ((db + 72.0) / 96.0).clamp(1.0e-4, 1.0) as f32 }
}
pub fn bass_level_db(v: f32) -> f64 {
    if v <= 0.0f32 { -200.0 } else { (v.clamp(0.0, 1.0) as f64) * 96.0 - 72.0 }
}
pub fn bass_freq_value(hz: f64) -> f32 {
    ((hz.max(16.0) / 16.0).ln() / (1000.0f64 / 16.0).ln()).clamp(1.0e-4, 1.0) as f32
}
pub fn bass_freq_hz(v: f32) -> f64 {
    16.0 * (1000.0f64 / 16.0).powf(v.clamp(0.0, 1.0) as f64)
}

/// The `Effect` wrapper (`lowlifter::make()` in C++).
pub struct LowLifterEffect {
    engine: Option<Box<Engine>>,
    bass: bass_harmonics::Engine,
    bass_on: bool,
    current: [i32; NUM_PARAMS],
    rate: i32,
    silent: i32,
    tail: i32,
    ready: bool,
    lookahead: bool,
}

impl Default for LowLifterEffect {
    fn default() -> Self {
        Self::new(true)
    }
}

impl LowLifterEffect {
    pub fn new(lookahead: bool) -> Self {
        Self {
            engine: None,
            bass: bass_harmonics::Engine::new(),
            bass_on: false,
            current: [0; NUM_PARAMS],
            rate: 44100,
            silent: 0,
            tail: 44100,
            ready: false,
            lookahead,
        }
    }

    // FL's host gate: after a second of input below 10^-6 the engine is skipped (the input passes)
    fn run(&mut self, l: &mut [f32], r: &mut [f32], m: usize) {
        let mut quiet = true;
        for i in 0..m {
            if !(l[i].abs() <= 1.0e-6f32 && r[i].abs() <= 1.0e-6f32) {
                quiet = false;
                break;
            }
        }
        if !quiet {
            self.silent = self.tail;
        } else {
            self.silent -= m as i32;
        }
        if -(m as i32) < self.silent {
            if let Some(engine) = self.engine.as_mut() {
                let (ll, rr) = (l, r);
                engine.process_in_place(ll, rr, m);
            }
        } else {
            self.silent = -0x3fffffff;
        }
    }
}

pub fn make(lookahead: bool) -> LowLifterEffect {
    LowLifterEffect::new(lookahead)
}

impl Effect for LowLifterEffect {
    fn prepare(&mut self, sample_rate: f64) {
        self.rate = sample_rate.round() as i32;
        self.ready = false;
        self.bass_on = false;
    }

    fn reset(&mut self) {}

    fn latency_samples(&self) -> i32 {
        if self.lookahead {
            (self.rate as f64 * 0.01).round_ties_even() as i32
        } else {
            0
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, params: &EffectParams, _bpm: f64) {
        let n = n.min(left.len()).min(right.len());
        if params[BASS_LAW] >= 0.5f32 {
            // round 190mm (dyn): the psycho-acoustic bass law (set only by the Renaissance Bass /
            // MaxxBass translators)
            let st = bass_harmonics::Settings {
                freq_hz: bass_freq_hz(params[BASS_FREQ]),
                input_db: bass_level_db(params[BASS_INPUT]).max(-72.0),
                orig_gain: (params[BASS_ORIG] as f64).clamp(0.0, 4.0),
                harm_db: bass_level_db(params[BASS_HARM]),
                out_db: bass_level_db(params[BASS_OUT]).max(-72.0),
            };
            if !self.bass_on {
                self.bass.prepare(self.rate as f64);
                self.bass_on = true;
            }
            self.bass.process(left, right, n, &st);
            return;
        }
        self.bass_on = false;
        let mut raw = [0i32; NUM_PARAMS];
        for k in 0..NUM_PARAMS {
            raw[k] = lround(params[k].clamp(0.0, 1.0) * RAW_MAX[k] as f32);
        }
        if !self.ready {
            if self.engine.is_none() {
                self.engine = Some(Box::new(Engine::new()));
            }
            let engine = self.engine.as_mut().expect("low lifter engine");
            engine.init(self.rate);
            for k in 0..NUM_PARAMS {
                engine.set_control(k as i32, engine_value(k as i32, raw[k]));
            }
            self.current = raw;
            self.lookahead = raw[4] != 0;
            self.silent = 0;
            self.tail = self.rate;
            self.ready = true;
        } else {
            let engine = self.engine.as_mut().expect("low lifter engine");
            for k in 0..NUM_PARAMS {
                if raw[k] != self.current[k] {
                    engine.set_control(k as i32, engine_value(k as i32, raw[k]));
                    self.current[k] = raw[k];
                }
            }
        }
        self.lookahead = raw[4] != 0;
        for done in (0..n).step_by(512) {
            let m = 512.min(n - done);
            self.run(&mut left[done..done + m], &mut right[done..done + m], m);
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

    fn fnv1a(l: &[f32], r: &[f32]) -> u64 {
        let mut h: u64 = 0xcbf29ce484222325;
        for i in 0..l.len() {
            for v in [l[i], r[i]] {
                h = (h ^ v.to_bits() as u64).wrapping_mul(0x100000001b3);
            }
        }
        h
    }

    #[test]
    fn matches_fl_engine_goldens() {
        // `tests.cpp` `fl_low_lifter_matches_fl_engine` (REA_rodada154 §5): FL's Low Lifter
        // (import -> slot -> effect, 512-frame calls) against goldens of the installation's
        // engine; FNV-1a of the output.
        struct Case {
            raw: [i32; 15],
            rate: f64,
            hash: u64,
        }
        let cases = [
            Case { raw: [1, 10000, 4999, 7210, 1, 0, 0, 0, 5000, 10000, 7750, 0, 0, 1, 1], rate: 44100.0, hash: 0xcbb7eae8f31ca6d9 },
            Case { raw: [1, 7506, 5000, 3277, 1, 0, 6757, 5053, 9608, 10000, 7778, 5281, 1, 1, 1], rate: 44100.0, hash: 0xdb2d3712d4fb16c5 },
            Case { raw: [1, 5095, 6737, 5109, 1, 1, 541, 1479, 5451, 8197, 690, 6833, 1, 1, 1], rate: 48000.0, hash: 0x273c262202984447 },
        ];
        for c in &cases {
            let mut state = vec![0u8; 4 + 60 + 18];
            state[0..4].copy_from_slice(&6i32.to_le_bytes());
            for k in 0..15 {
                state[4 + 4 * k..8 + 4 * k].copy_from_slice(&c.raw[k].to_le_bytes());
            }
            let s = parse(&state).expect("state parses");
            assert_eq!(s.raw, c.raw);
            let mut params: EffectParams = [0.0; 192];
            to_params(&s, &mut params);
            let mut fx = make(true);
            fx.prepare(c.rate);
            let mut l = vec![0.0f32; 24000];
            let mut r = vec![0.0f32; 24000];
            let mut seed: u32 = 12345;
            let amps = [0.3f32, 1.5, 0.05, 3.0, 0.8, 0.0, 2.0, 0.4];
            for i in 0..24000 {
                let a = amps[(i / 3000) % 8];
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                l[i] = ((seed >> 8) as f64 / 8388608.0 - 1.0) as f32 * a;
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                r[i] = ((seed >> 8) as f64 / 8388608.0 - 1.0) as f32 * a;
            }
            for off in (0..24000).step_by(512) {
                let m = 512.min(24000 - off);
                fx.process(&mut l[off..off + m], &mut r[off..off + m], m, &params, 120.0);
            }
            assert_eq!(fnv1a(&l, &r), c.hash, "rate={}", c.rate);
        }
        assert_eq!(param_text(10, 0.775), "80 Hz");
        assert_eq!(param_text(3, 0.721), "-6.0 dB");
    }

    #[test]
    fn state_parse_and_param_laws() {
        let mut d = vec![0u8; 82];
        d[0..4].copy_from_slice(&6i32.to_le_bytes());
        for k in 0..15 {
            d[4 + 4 * k..8 + 4 * k].copy_from_slice(&State::default().raw[k].to_le_bytes());
        }
        let s = parse(&d).expect("v6 parses");
        assert_eq!(s, State::default());
        d[0..4].copy_from_slice(&5i32.to_le_bytes());
        assert!(parse(&d).is_none());
        d[0..4].copy_from_slice(&6i32.to_le_bytes());
        d.truncate(63);
        assert!(parse(&d).is_none());
        // engine values at the ends of each law
        assert_eq!(engine_value(1, 5000), 0.5);
        assert_eq!(engine_value(2, 0), -120.0);
        assert_eq!(engine_value(3, 0), -60.0);
        assert!((engine_value(10, 0) - 20.0).abs() < 1e-6);
        assert!((engine_value(10, 10000) - 120.0).abs() < 1e-4);
        assert_eq!(engine_value(0, 1), 1.0);
        assert_eq!(engine_value(99, 7), 7.0);
        // bass-law value <-> dB / Hz round trips
        assert!((bass_level_db(bass_level_value(-6.0)) + 6.0).abs() < 1e-4);
        assert_eq!(bass_level_db(0.0), -200.0);
        // the value is an f32, so the round trip is only accurate to ~0.01 Hz
        assert!((bass_freq_hz(bass_freq_value(80.0)) - 80.0).abs() < 0.01);
    }

    #[test]
    fn bass_law_through_the_effect_is_all_pass_at_default() {
        // `Parity190mmDynTests.inc`: MaxxBass default (80 Hz, harmonics off) through the bass law:
        // the crossover's sum is an all-pass (steady gain 0.0 dB).
        let sr = 48000.0;
        let mut fx = make(true);
        fx.prepare(sr);
        let mut params: EffectParams = [0.0; 192];
        params[BASS_LAW] = 1.0;
        params[BASS_FREQ] = bass_freq_value(80.0);
        params[BASS_INPUT] = bass_level_value(0.0);
        params[BASS_ORIG] = 1.0;
        params[BASS_HARM] = 0.0;
        params[BASS_OUT] = bass_level_value(0.0);
        let mut gain_err = 0.0f64;
        for hz in [40.0, 80.0, 1000.0] {
            let n = (0.8 * sr) as usize;
            let amp = 10f64.powf(-12.0 / 20.0);
            let x: Vec<f32> = (0..n).map(|i| (amp * (2.0 * std::f64::consts::PI * hz * i as f64 / sr).sin()) as f32).collect();
            let mut l = x.clone();
            let mut r = x.clone();
            for off in (0..n).step_by(256) {
                let m = 256.min(n - off);
                fx.process(&mut l[off..off + m], &mut r[off..off + m], m, &params, 120.0);
            }
            let (mut ey, mut ex) = (0.0, 0.0);
            for i in n - 9600..n {
                ey += l[i] as f64 * l[i] as f64;
                ex += x[i] as f64 * x[i] as f64;
            }
            gain_err = gain_err.max((10.0 * (ey / ex).log10()).abs());
        }
        assert!(gain_err < 0.02, "gain_err={gain_err}");
    }

    #[test]
    fn latency_is_the_lookahead() {
        let mut fx = make(true);
        fx.prepare(44100.0);
        assert_eq!(fx.latency_samples(), 441);
        let mut fx = make(false);
        fx.prepare(48000.0);
        assert_eq!(fx.latency_samples(), 0);
    }
}

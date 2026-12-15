//! The parameter texts and routing/param laws of `src/core/PocketMultiFx.cpp`
//! (Pocket MultiFX).
//!
//! The C++ dispatches on the parameter index inside `multiFxParamText`; this port
//! keeps the same indices and the same integer truncation of the dial values.
//! Also ported here, as pure laws: the kind → sub-effect type routing, the
//! `setParams` reading of the six slot parameters, the song-locked LFO step,
//! and each kind's derived coefficients (delay loop filter and tap length,
//! the reverb plate settings, the LP/HP biquad law, flanger/phaser/panner
//! coefficients and the Vox formant blend). The eight audio engines are
//! ported further down (`MultiFx`), including the Reeverb 2
//! engine and host wrapper the Reverb kind hosts (`Reverb2Engine`/`Reverb2Effect`,
//! with the hidden direct-law path) and Fruity Reeverb 1 (`Reverb1Engine`).

use std::any::Any;

/// The other texts' kind names (C++ `multiFxKindName`).
pub fn kind_name(kind: i32) -> &'static str {
    const NAMES: [&str; 8] = ["Delay", "Reverb", "LP Filter", "HP Filter", "Flanger", "Phaser", "Panner", "Vox"];
    NAMES[kind.clamp(0, 7) as usize]
}

/// The selected kind from the selector value (C++ `multiFxKind`).
pub fn kind(v: f32) -> i32 {
    ((v * 7.0) as i32).clamp(0, 7)
}

/// The axis names of a MultiFX kind (C++ `multiFxAxisName`): x = `false`, y = `true`.
pub fn axis_name(kind: i32, y_axis: bool) -> &'static str {
    const XS: [&str; 8] = ["Feedback", "Decay", "Frequency", "Frequency", "Frequency", "Frequency", "Panning", "Vowel"];
    const YS: [&str; 8] = ["Filter", "Filter", "Resonance", "Resonance", "Feedback", "Feedback", "Distance", "Size"];
    let k = kind.clamp(0, 7) as usize;
    if y_axis { YS[k] } else { XS[k] }
}

/// Pocket MultiFX's parameter text (C++ `multiFxParamText`).
pub fn param_text(param: i32, v: f32) -> String {
    match param {
        0 => kind_name(kind(v)).into(),
        3 => {
            const RATES: [&str; 10] = ["1/8", "1/4", "3/8", "1/2", "3/4", "beat", "2 beats", "bar", "2 bars", "4 bars"];
            RATES[((v * 9.0) as i32).clamp(0, 9) as usize].into()
        }
        5 => {
            const SHAPES: [&str; 3] = ["Sine", "Saw", "Square"];
            SHAPES[((v * 2.0) as i32).clamp(0, 2) as usize].into()
        }
        _ => format!("{}", (v * 100.0) as i32),
    }
}

// -----------------------------------------------------------------------------------------------------
// Routing and parameter laws (the `MultiFx` class in PocketMultiFx.cpp).

/// The sub-effect engine types (C++ `enum Type`; 8, the ring modulator, is
/// never selectable in MultiFX).
pub const TYPE_FLANGER: i32 = 1;
pub const TYPE_PHASER: i32 = 2;
pub const TYPE_LOW_PASS: i32 = 3;
pub const TYPE_HIGH_PASS: i32 = 4;
pub const TYPE_DELAY: i32 = 5;
pub const TYPE_REVERB: i32 = 6;
pub const TYPE_PANNER: i32 = 7;
pub const TYPE_VOX: i32 = 9;

/// Kind → engine type (the effects run in type order, not kind order).
pub fn kind_to_type(kind: i32) -> i32 {
    const TYPES: [i32; 8] = [TYPE_DELAY, TYPE_REVERB, TYPE_LOW_PASS, TYPE_HIGH_PASS, TYPE_FLANGER, TYPE_PHASER, TYPE_PANNER, TYPE_VOX];
    TYPES[kind.clamp(0, 7) as usize]
}

/// The LFO rate table in beats (C++ `beatsTable`), indexed by param 3.
pub const BEATS_TABLE: [f64; 10] = [0.125, 0.25, 0.375, 0.5, 0.75, 1.0, 2.0, 4.0, 8.0, 16.0];

/// The slot parameters as `MultiFx::setParams` reads them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Params {
    pub kind: i32,
    pub x: f32,
    pub y: f32,
    pub rate_beats: f64,
    pub amount: f32,
    pub shape: i32,
}

/// `setParams`: kind from p[0], the clamped X/Y pad from p[1]/p[2], the rate
/// beats from p[3], amount p[4]² (unclamped), shape from p[5] clamped to 0…3.
pub fn set_params(p: &[f32]) -> Params {
    let at = |i: usize, d: f32| p.get(i).copied().unwrap_or(d);
    Params {
        kind: kind(at(0, 0.0)),
        x: at(1, 0.5).clamp(0.0, 1.0),
        y: at(2, 0.5).clamp(0.0, 1.0),
        rate_beats: BEATS_TABLE[((at(3, 0.0) * 9.0) as i32).clamp(0, 9) as usize] as f32 as f64,
        amount: at(4, 0.0) * at(4, 0.0),
        shape: ((at(5, 0.0) * 2.0) as i32).clamp(0, 3),
    }
}

fn frac(x: f64) -> f64 {
    x - x.trunc()
}

/// One LFO step (C++ `lfo`): sine reads the phase then advances; saw advances
/// then reads 1 − 2·phase; square (shape ≥ 2) reads ±1 by phase > ½, then
/// advances. Returns (value × amount, new phase).
pub fn lfo_step(shape: i32, ph: f64, inc: f64, amount: f32) -> (f32, f64) {
    let (v, ph) = if shape == 0 {
        ((6.283185307179586 * ph).sin(), frac(ph + inc))
    } else if shape == 1 {
        let ph = frac(ph + inc);
        (1.0 - 2.0 * ph, ph)
    } else {
        (if ph > 0.5 { -1.0 } else { 1.0 }, frac(ph + inc))
    };
    (v as f32 * amount, ph)
}

/// A sub-effect's fade level step: 0.5 % of the way to its target per sample.
pub fn fade_level(a: f32, target: f32) -> f32 {
    a + (target - a) * 0.005
}

/// The delay line length in samples: about 1.5 s at the device rate.
pub fn delay_buffer_len(fs: f64) -> i32 {
    i32::max((fs * 1.5) as i32, 2)
}

/// The panner's delay line length: about 2 ms at the device rate.
pub fn pan_buffer_len(fs: f64) -> i32 {
    i32::max((fs * 0.002) as i32, 5)
}

/// Delay loop laws: feedback = X²; Y below ½ sets the one-pole low-pass
/// coefficient (Y→1 at ½), above ½ opens the high-pass instead. Returns
/// (feedback, c_lp, c_hp).
pub fn delay_coeffs(x: f32, y: f32) -> (f32, f32, f32) {
    let mut yy = 2.0 * y;
    let mut hp_amount = 0.0f32;
    if yy > 1.0 {
        hp_amount = yy - 1.0;
        yy = 1.0;
    }
    (x * x, yy * 0.99 + 0.01, hp_amount * 0.45)
}

/// The delay tap: a third of the LFO period (the doubled delay rate), halved
/// until it fits 1 s, as a fraction of the line. Returns (length, clamped dc).
pub fn delay_tap(period_sec: f32, delay_len: i32) -> (i32, i32) {
    let mut d = (period_sec * 0.33333334) as f64;
    while d > 1.0 {
        d *= 0.5;
    }
    let length = ((delay_len - 1) as f64 * d) as i32;
    (length, length.clamp(1, (delay_len - 1).max(1)))
}

fn raw_control(v: f32, lo: i32, hi: i32) -> i32 {
    ((hi - lo) as f32 * v.clamp(0.0, 1.0) + lo as f32 + 0.5).floor() as i32
}

/// Reverb kind: the plate settings (the `st.p` array of `runReverb`): decay
/// 0.75·X³ (0.1…15 s in tenths), damping Y², wet level 0.5 + 0.2·decay mapped
/// to the plate's wet parameter, a full room and diffusion, low cut 317 Hz.
pub fn reverb_plate_params(x: f32, y: f32) -> [i32; 15] {
    let dv = 0.75 * x * x * x;
    let wet_tenths = raw_control(0.5 + 0.2 * dv, -361, 60);
    let gain = if wet_tenths <= -361 { 0.0 } else { (10.0f64).powf(wet_tenths as f64 / 200.0) * 0.3 };
    let wet = if gain <= 0.0 { 0 } else { (256.0 * (10.0 * gain + 1.0).ln() / 2.3978953).round() as i32 }.clamp(0, 160);
    [
        raw_control(0.1, 19, 3000),
        221,
        0,
        100,
        100,
        raw_control(dv, 1, 200),
        raw_control(y * y, 5, 221),
        100,
        500,
        0,
        0,
        0,
        wet,
        684,
        0,
    ]
}

/// LP/HP filter frequency: LP 2^(8.28v + 6) Hz, HP 2^(7.424v + 5) Hz.
pub fn filter_hz(v: f32, high: bool) -> f32 {
    if high { (2.0f32).powf(7.424 * v + 5.0) } else { (2.0f32).powf(8.28 * v + 6.0) }
}

/// Filter Q = 2Y² + 1.
pub fn filter_q(y: f32) -> f32 {
    2.0 * y * y + 1.0
}

/// FLM's low-/high-pass biquad coefficients (the cookbook's at Q/2, gain
/// normalised for Q): (b0, a1, a2).
pub fn biquad(hz: f64, q: f64, fs: f64, high: bool) -> (f32, f32, f32) {
    let w = (6.283185307179586 * hz / fs) as f32;
    let (s, c) = (w.sin(), w.cos());
    let fq = q as f32;
    let b0 = (if high { 1.0 + c } else { 1.0 - c }) / (s / fq + 2.0);
    let a1 = -2.0 * fq * c / (s + fq);
    let a2 = (fq - s) / (s + fq);
    (b0, a1, a2)
}

/// Flanger tape feedback: −0.96·Y (computed in double, stored single).
pub fn flanger_feedback(y: f32) -> f32 {
    (y as f64 * -0.96) as f32
}

/// Flanger delay fraction: (1 − u)⁴ of the tape, NaN-guarded to 0, capped at 1.
pub fn flanger_dd(u: f32) -> f32 {
    let t = 1.0 - u;
    let dd = t * t * t * t;
    if !(dd >= 0.0) { 0.0 } else { dd.min(1.0) }
}

/// Phaser coefficients: six allpasses swept 50 Hz…20 kHz by X²·(LFO + 1),
/// feedback 0.98·(0.6Y)^⅓. Returns (allpass k, feedback g).
pub fn phaser_coeffs(x: f32, y: f32, lfo: f32, fs: f64) -> (f32, f32) {
    let h = 0.5 / fs;
    let (lo, hi) = ((h * 100.0) as f32, (h * 40000.0) as f32);
    let g = (0.98 * ((0.6 * y).powf(0.33333334) as f64)) as f32;
    let mut p = x * x * (lfo + 1.0) * (hi - lo) + lo;
    if (p as f64) < 0.001 {
        p = 0.001;
    } else if p > 0.499 {
        p = 0.499;
    }
    ((1.0 - p) / (1.0 + p), g)
}

/// Panner distance law: √Y.
pub fn pan_dist(y: f32) -> f32 {
    y.sqrt()
}

/// Panner side gains from the (clamped) pan: (left, right) =
/// (max(1 − 2p, 0), max(2p − 1, 0)).
pub fn pan_gains(pan: f32) -> (f32, f32) {
    let pc = pan.clamp(0.0, 1.0);
    ((1.0 - 2.0 * pc).max(0.0), (2.0 * pc - 1.0).max(0.0))
}

/// Panner delay lengths in samples: each side delays by the *far* side's gain
/// fraction of (pan_len − 4), plus one. Returns (left, right).
pub fn pan_delays(pan_len: i32, pan: f32) -> (f32, f32) {
    let (gl, gr) = pan_gains(pan);
    ((pan_len - 4) as f32 * gr + 1.0, (pan_len - 4) as f32 * gl + 1.0)
}

/// The three Vox vowels' formant tables (Hz), eight band-passes (Q 12) each.
pub const VOWELS: [[f32; 8]; 3] = [
    [250.0, 700.0, 2500.0, 3500.0, 4200.0, 8500.0, 10000.0, 12000.0],
    [700.0, 1250.0, 2500.0, 3500.0, 4200.0, 8500.0, 10000.0, 12000.0],
    [250.0, 2500.0, 2700.0, 3500.0, 4200.0, 8500.0, 10000.0, 12000.0],
];

/// Vox formants for blend position v (X + LFO), scaled by 2^(1.7(Y − ½))
/// ("Size"): returns (the 8 formant Hz, the output gain 1 − seg/8).
pub fn vox_formants(v: f32, y: f32) -> ([f32; 8], f32) {
    let v = v.clamp(0.0, 1.0);
    let sv = 3.0 * v;
    let e = sv as i32;
    let fr = sv - e as f32;
    let seg = if e < 3 { e } else { 0 } as usize;
    let scale = (2.0f32).powf((y - 0.5) * 1.7);
    let mut hz = [0.0f32; 8];
    for k in 0..8 {
        let (from, to) = (VOWELS[seg][k], VOWELS[(seg + 1) % 3][k]);
        hz[k] = (from * (1.0 - fr) + to * fr) * scale;
    }
    (hz, 1.0 - 0.125 * seg as f32)
}

/// A Vox band-pass's coefficients (Q 12): (b0, a1, a2), with FLM's flush of
/// sub-1e-9 coefficients to zero.
pub fn vox_biquad(hz: f64, fs: f64) -> (f32, f32, f32) {
    let w = 6.283185307179586 * hz / fs;
    let (sn, cs) = (w.sin(), w.cos());
    let norm = 1.0 / (1.0 + sn / 24.0);
    let clean = |c: f64| if c.abs() < 1e-9 { 0.0f32 } else { c as f32 };
    (
        clean((sn / 2.0) as f32 as f64 * norm),
        clean((2.0 * cs) as f32 as f64 * norm),
        clean((1.0 - sn / 24.0) * norm),
    )
}

// -----------------------------------------------------------------------------------------------------
// The eight audio engines (PocketMultiFx.cpp's MultiFx) and the Reeverb 2 engine its Reverb
// kind hosts (Reeverb2.cpp's reeverb2::Engine, non-direct path: MultiFX's parameter block
// never sets the hidden direct-law parameter, so it is always off here).

use lynx_dsp::effects::{Effect, EffectParams};

use crate::pocket_fx::tape::Tape;
use crate::pocket_fx_a::grid::TickGrid;

const PPQ: f64 = 960.0;

fn flush(x: f32) -> f32 { if x > -1e-9 && x < 1e-9 { 0.0 } else { x } }
fn round_even(x: f64) -> i32 { x.round_ties_even() as i32 }

// --- Reeverb 2 (Reeverb2.cpp) -----------------------------------------------------------------------

/// FL's control ranges for Reeverb 2's 17 parameters (Reeverb2.cpp `ranges`).
pub const REVERB2_RANGES: [(i32, i32); 17] = [
    (19, 3000), (5, 221), (0, 384), (1, 100), (0, 100), (1, 200), (5, 221), (20, 300), (25, 2000),
    (-64, 64), (0, 160), (0, 160), (0, 160), (0, 2048), (0, 2048), (0, 1), (0, 1),
];

/// Reeverb 2's settings (Reeverb2.h `Settings`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reverb2Settings {
    pub p: [i32; 15],
    pub tempo_predelay: bool,
    pub mid_side: bool,
}
impl Default for Reverb2Settings {
    fn default() -> Self {
        Reverb2Settings { p: [75, 40, 0, 50, 100, 15, 40, 100, 500, 0, 128, 64, 64, 684, 0], tempo_predelay: false, mid_side: false }
    }
}

/// Reeverb 2 parameters from slot values (C++ `reeverb2::fromParams`).
pub fn reverb2_from_params(params: &EffectParams) -> Reverb2Settings {
    let raw = |k: usize| {
        let (lo, hi) = REVERB2_RANGES[k];
        lo + (params[k].clamp(0.0, 1.0) * (hi - lo) as f32).round_ties_even() as i32
    };
    let mut s = Reverb2Settings::default();
    for k in 0..15 { s.p[k] = raw(k); }
    s.tempo_predelay = raw(15) != 0;
    s.mid_side = raw(16) != 0;
    s
}

/// Slot values from Reeverb 2 settings (C++ `reeverb2::toParams`).
pub fn reverb2_to_params(s: &Reverb2Settings, params: &mut EffectParams) {
    let mut put = |k: usize, v: i32, params: &mut EffectParams| {
        let (lo, hi) = REVERB2_RANGES[k];
        params[k] = (v.clamp(lo, hi) - lo) as f32 / (hi - lo) as f32;
    };
    for k in 0..15 { put(k, s.p[k], params); }
    put(15, if s.tempo_predelay { 1 } else { 0 }, params);
    put(16, if s.mid_side { 1 } else { 0 }, params);
}

/// The LFO's sine (C++ `reeverb2::lfoSine`): an odd polynomial to r^23, exact against
/// `(float) sin(ph * 2pi)` for every float phase in [0, 1).
pub fn reverb2_lfo_sine(ph: f32) -> f32 {
    let x = ph as f64 * 6.283185307179586;
    if !(x >= 0.0 && x < 6.283185307179586) {
        return x.sin() as f32;
    }
    const PI: f64 = 3.141592653589793;
    const HALF_PI: f64 = 1.5707963267948966;
    let mut r = if x > PI { x - 6.283185307179586 } else { x };
    r = if r > HALF_PI { PI - r } else if r < -HALF_PI { -PI - r } else { r };
    let r2 = r * r;
    const C: [f64; 12] = [
        1.0, -1.0 / 6.0, 1.0 / 120.0, -1.0 / 5040.0, 1.0 / 362880.0, -1.0 / 39916800.0,
        1.0 / 6227020800.0, -1.0 / 1307674368000.0, 1.0 / 355687428096000.0,
        -1.0 / 121645100408832000.0, 1.0 / 51090942171709440000.0, -1.0 / 25852016738884976640000.0,
    ];
    let mut q = C[11];
    for k in (0..11).rev() { q = q * r2 + C[k]; }
    let v = q * r;
    let lo = (v - 1.0e-14) as f32;
    let hi = (v + 1.0e-14) as f32;
    if lo == hi { lo } else { x.sin() as f32 }
}

const LINE_N: [i32; 12] = [142, 107, 379, 277, 672, 4453, 1800, 3720, 908, 4217, 2656, 3163];
const TAP_LN: [i32; 7] = [266, 2974, 1913, 2496, 1690, 187, 1566];
const TAP_RN: [i32; 7] = [353, 3627, 1728, 3173, 1811, 335, 621];
const ER_LN: [i32; 8] = [1102, 2904, 3784, 4873, 5878, 7470, 9062, 9263];
const ER_RN: [i32; 8] = [837, 1423, 2865, 3938, 5278, 5978, 7532, 9263];
const MOD_SIZE: i32 = 4096;

fn level_gain(v: i32, scale: f32) -> f32 {
    let x = v as f32 * scale;
    if x == 1.0 { return 1.0; }
    ((((x * 2.39789534f32) as f64).exp() - 1.0) * (0.1f32 as f64)) as f32
}
fn gain_matrix(gain: f32, sep: f32, mid_side: bool) -> [f32; 4] {
    let mut m = [0.0f32; 4];
    if sep == 0.0 {
        m = [gain, gain, 0.0, 0.0];
    } else if gain == 0.0 {
        m = [0.0; 4];
    } else {
        let a = 0.7853981633974483f64;
        let g = gain as f64 * 1.41421354f32 as f64;
        m[0] = (a.cos() * g) as f32;
        m[1] = (a.sin() * g) as f32;
        let mut k = sep;
        if sep > 0.0 {
            k = (((sep as f64) * (5.0f64).ln()).exp() - 1.0) as f32 * 0.25;
        }
        let fa = k.min(1.0);
        let fb = k.min(1.0);
        m[2] = m[0] * fa * 0.5;
        m[0] = m[0] * (1.0 - fa * 0.5);
        m[3] = m[1] * fb * 0.5;
        m[1] = m[1] * (1.0 - fb * 0.5);
    }
    if mid_side { m[1] = -m[1]; m[3] = -m[3]; }
    m
}

#[derive(Clone, Copy)]
struct Ramp { start: f32, inc: f32 }
fn ramp_param(current: &mut f32, target: f32, n: usize) -> Ramp {
    const MAX_STEP: f32 = 0.001;
    let r = Ramp { start: *current, inc: 0.0 };
    let mut inc = target - r.start;
    if inc != 0.0 {
        *current = target;
        inc /= n as f32;
        if inc.abs() > MAX_STEP {
            inc = MAX_STEP.copysign(inc);
            *current = r.start + inc * n as f32;
        }
    }
    Ramp { start: r.start, inc }
}

/// The Reeverb 2 engine (Reeverb2.cpp `reeverb2::Engine`).
pub struct Reverb2Engine {
    fs: i32,
    s_hc: f32, s_lc_h: f32, s_lc_x: f32, c_lc: f32, g: f32, c_t1: f32, c_t2: f32, c_in: f32, c_hc: f32, c_damp: f32,
    damp_a: f32, damp_b: f32, c44: f32, c48: f32, lf_a1: f32, lf_a2: f32, lf_b1: f32, lf_b2: f32,
    line: Vec<Vec<f32>>,
    lens: [i32; 12],
    pos: [i32; 12],
    pre: Vec<f32>,
    er: Vec<f32>,
    pre_p: i32,
    er_p: i32,
    er_size: i32,
    tl: [i32; 7],
    tr: [i32; 7],
    er_l: [i32; 8],
    er_r: [i32; 8],
    er_wl: [f32; 8],
    er_wr: [f32; 8],
    stored_room: i32,
    mods: Vec<Vec<f32>>,
    mod_w: [i32; 2],
    mod_speed: f32,
    mod_depth: f32,
    lfo_phase: f32,
    mod_amount: f32,
    low_cut: f32,
    high_cut: f32,
    damping: f32,
    decay: f32,
    bass: f32,
    xover: f32,
    predelay: i32,
    room: i32,
    diffusion: i32,
    speed_in: f32,
    depth_in: f32,
    dirty: bool,
    set: Reverb2Settings,
    bpm: f32,
    dry: f32,
    dry_now: f32,
    sep: f32,
    m_er: [f32; 4],
    m_er_now: [f32; 4],
    m_wet: [f32; 4],
    m_wet_now: [f32; 4],
    mono: Vec<f32>,
    wet: Vec<f32>,
    er_buf: Vec<f32>,
    inter: Vec<f32>,
}

impl Default for Reverb2Engine {
    fn default() -> Self {
        Reverb2Engine {
            fs: 44100, s_hc: 0.0, s_lc_h: 0.0, s_lc_x: 0.0, c_lc: 0.0, g: 0.0, c_t1: 0.0, c_t2: 0.0,
            c_in: 0.0, c_hc: 1.0, c_damp: 1.0, damp_a: 0.0, damp_b: 0.0, c44: 0.0, c48: 0.0,
            lf_a1: 0.0, lf_a2: 0.0, lf_b1: 0.0, lf_b2: 0.0,
            line: vec![Vec::new(); 12], lens: [0; 12], pos: [0; 12],
            pre: Vec::new(), er: Vec::new(), pre_p: 0, er_p: 0, er_size: 1,
            tl: [0; 7], tr: [0; 7], er_l: [0; 8], er_r: [0; 8], er_wl: [0.0; 8], er_wr: [0.0; 8],
            stored_room: 0, mods: vec![Vec::new(), Vec::new()], mod_w: [0, 0],
            mod_speed: 0.0, mod_depth: 0.0, lfo_phase: 0.0, mod_amount: 0.0,
            low_cut: 0.0, high_cut: 0.0, damping: 0.0, decay: 0.0, bass: 1.0, xover: 500.0,
            predelay: 1, room: 50, diffusion: 100, speed_in: 0.0, depth_in: 0.0, dirty: true,
            set: Reverb2Settings::default(), bpm: 120.0, dry: 1.0, dry_now: 0.0, sep: 0.0,
            m_er: [0.0; 4], m_er_now: [0.0; 4], m_wet: [0.0; 4], m_wet_now: [0.0; 4],
            mono: Vec::new(), wet: Vec::new(), er_buf: Vec::new(), inter: Vec::new(),
        }
    }
}

impl Reverb2Engine {
    pub fn new() -> Self { Self::default() }

    fn reinit(&mut self) {
        for k in 0..12 {
            self.pos[k] = 0;
            self.lens[k] = ((LINE_N[k] as i64 * self.fs as i64) / 20000) as i32;
            let n = self.lens[k].max(1) as usize;
            self.line[k] = vec![0.0; n];
        }
        self.pre_p = 0;
        self.er_p = 0;
        self.pre = vec![0.0; self.predelay.max(1) as usize];
        let mut r = round_even(self.fs as f64 * 0.3163265306122449);
        let mut bits = 0i32;
        while r > 0 { r >>= 1; bits += 1; }
        self.er_size = 1 << (bits + 1);
        self.er = vec![0.0; self.er_size as usize];
        for k in 0..7 {
            self.tl[k] = ((TAP_LN[k] as i64 * self.fs as i64) / 20000) as i32;
            self.tr[k] = ((TAP_RN[k] as i64 * self.fs as i64) / 20000) as i32;
        }
        for m in 0..2 {
            if self.mods[m].len() != MOD_SIZE as usize {
                self.mods[m] = vec![0.0; MOD_SIZE as usize];
            }
        }
        self.clear();
    }

    fn clear(&mut self) {
        for b in &mut self.line { b.fill(0.0); }
        self.pre.fill(0.0);
        self.er.fill(0.0);
        self.s_hc = 0.0; self.s_lc_h = 0.0; self.s_lc_x = 0.0;
        self.damp_a = 0.0; self.damp_b = 0.0;
        self.lf_a1 = 0.0; self.lf_a2 = 0.0; self.lf_b1 = 0.0; self.lf_b2 = 0.0;
        for m in &mut self.mods { m.fill(0.0); }
    }

    fn update(&mut self) {
        self.mod_speed = self.speed_in;
        self.mod_depth = self.depth_in;
        let fs_f = self.fs as f32;
        let inv = (1.0 / self.fs as f64) as f32;
        let nyq = (fs_f as f64 * 0.5) as f32;
        fn one_pole(f0: f32, nyq: f32, inv: f32) -> f32 {
            if f0 == 0.0 { return 1.0; }
            let f = if nyq <= f0 { nyq } else { f0 };
            let y = (2.0 - (f as f64 * 628.3185307179587 * inv as f64).cos()) as f32;
            let s = ((y as f64) * (y as f64) - 1.0).sqrt();
            (1.0 - ((y as f64) - s)) as f32
        }
        if self.low_cut == 0.0 {
            self.c_lc = 0.0;
        } else {
            let f = if nyq <= self.low_cut { nyq } else { self.low_cut };
            let t = ((f as f64 * 3.141592653589793 * inv as f64).tan()) as f32;
            self.c_lc = (((t as f64) - 1.0) / ((t as f64) + 1.0)) as f32;
        }
        self.c_hc = one_pole(self.high_cut, nyq, inv);

        let room_s = ((self.fs as i64 * (self.room + 15) as i64) / 115) as i32;
        for k in 0..12 {
            let len = ((LINE_N[k] as i64 * room_s as i64) / 20000) as i32;
            self.lens[k] = len.max(1);
            self.pos[k] %= self.lens[k];
        }
        for k in 0..7 {
            self.tl[k] = ((TAP_LN[k] as i64 * room_s as i64) / 20000) as i32;
            self.tr[k] = ((TAP_RN[k] as i64 * room_s as i64) / 20000) as i32;
        }
        if self.room != self.stored_room {
            self.stored_room = self.room;
            for k in 0..12 {
                let n = self.lens[k] as usize;
                self.line[k][..n].fill(0.0);
            }
            self.er.fill(0.0);
        }

        let ln1e3 = (0.001f64).ln();
        let d = (self.diffusion as f64 * 0.01) as f32;
        let h = (inv as f64 * 0.5) as f32;
        let a0 = (self.lens[0] + self.lens[1]) as f32 * h;
        let a2 = (self.lens[4] + self.lens[8]) as f32 * h;
        let a3 = (self.lens[6] + self.lens[10]) as f32 * h;
        if d == 0.0 {
            self.c_in = 0.0; self.c_t1 = 0.0; self.c_t2 = 0.0;
        } else {
            self.c_in = (ln1e3 * a0 as f64 / (d as f64 * 0.07)).exp() as f32;
            self.c_t1 = (ln1e3 * a2 as f64 / (d as f64 * 0.35)).exp() as f32;
            self.c_t2 = (ln1e3 * a3 as f64 / (d as f64 * 0.51)).exp() as f32;
        }
        let sum = (self.lens[5] + self.lens[7] + self.lens[9] + self.lens[11]) as f32;
        let power025 = |x: f64| (0.25 * x.ln()).exp();
        self.g = power025((ln1e3 * sum as f64 / self.decay as f64).exp()) as f32;
        self.c_damp = one_pole(self.damping, nyq, inv);
        let mut rho = (power025((ln1e3 * sum as f64 / (self.decay * self.bass) as f64).exp()) as f32) / self.g;
        self.c48 = ((rho as f64 - 1.0) * 0.5) as f32;
        if rho as f64 > 1.0 { rho = 1.0; }
        let t = ((self.xover as f64 * 3.141592653589793 * inv as f64).tan()) as f32;
        self.c44 = (t - rho) / (t + rho);

        let x6 = ((self.fs * (self.room + 3)) as f64 * 3.3022917905026087e-07) as f32;
        for k in 0..8 {
            self.er_l[k] = round_even((ER_LN[k] as f32 * x6) as f64);
            self.er_r[k] = round_even((ER_RN[k] as f32 * x6) as f64);
            let m = if k == 0 { self.er_l[0].min(self.er_r[0]) as f32 } else { 0.0 };
            self.er_wl[k] = ((m as f64 * 0.5) / self.er_l[k] as f64) as f32;
            self.er_wr[k] = ((m as f64 * 0.36) / self.er_r[k] as f64) as f32;
        }
        self.dirty = false;
    }

    fn reverb(&mut self, x: &[f32], wet_out: &mut [f32], mut er_out: Option<&mut [f32]>, n: usize) {
        if self.dirty { self.update(); }
        let fs_f = self.fs as f32;
        let g = self.g;
        let t1 = 1.0f32 - g;
        let w25 = t1 * 0.25 + g;
        let w60 = t1 * 0.6 + g;
        let w70 = t1 * 0.7 + g;
        let w20 = t1 * 0.2 + g;
        let w50 = t1 * 0.5 + g;
        let target = self.mod_depth * 0.004535147454589605f32 * fs_f;
        let inc = (self.mod_speed * self.mod_speed * self.mod_speed * 9.89999962f32 + 0.100000001f32) / fs_f;
        let smooth = 1.0f32 - 0.01f32.powf((1.0 / (fs_f as f64 * 0.1)) as f32);
        let er_mask = self.er_size - 1;
        let pre_last = self.pre.len() as i32 - 1;
        let er_last = self.er_size - 1;
        let (k_hc, k_lc, k_in, k_t1, k_t2, k44, k48, k_damp) =
            (self.c_hc, self.c_lc, self.c_in, self.c_t1, self.c_t2, self.c44, self.c48, self.c_damp);
        let tl = self.tl;
        let tr = self.tr;
        let el = self.er_l;
        let er_ = self.er_r;
        let ewl = self.er_wl;
        let ewr = self.er_wr;
        let lens = self.lens;
        let mut p = self.pos;
        let mut er_pos = self.er_p;
        let mut pre_pos = self.pre_p;
        let mut mw = self.mod_w;
        let mut phase = self.lfo_phase;
        let mut amount = self.mod_amount;
        let mut hc = self.s_hc;
        let mut lc_h = self.s_lc_h;
        let mut lc_x = self.s_lc_x;
        let (mut a1, mut a2, mut b1, mut b2, mut d_a, mut d_b) =
            (self.lf_a1, self.lf_a2, self.lf_b1, self.lf_b2, self.damp_a, self.damp_b);

        for i in 0..n {
            let ph = phase;
            let mut nx = ph + inc;
            nx -= nx as i32 as f32;
            phase = nx;
            let diff = target - amount;
            amount = if diff.abs() as f64 >= 0.01 { diff * smooth + amount + 1.0e-30 } else { target };
            let s = if amount != 0.0 { reverb2_lfo_sine(ph) } else { 0.0 };
            let dly = amount * ((s + 1.0) * 0.5);

            let mut a = ((x[i] + 1.0e-30) - hc) * k_hc + hc;
            hc = a;
            let hh = (a - lc_h) * k_lc + lc_x;
            lc_x = a;
            lc_h = hh;
            if k_lc != 0.0 { a = (a - hh) * 0.5 + 1.0e-30; }

            if let Some(er_o) = er_out.as_deref_mut() {
                let e = |off: i32| self.er[((off + er_pos) & er_mask) as usize];
                er_o[2 * i] = ((((((e(el[0]) * ewl[0] + e(el[1]) * ewl[1]) - e(el[2]) * ewl[2]) + e(el[3]) * ewl[3])
                                   + e(el[4]) * ewl[4]) + e(el[5]) * ewl[5]) + e(el[6]) * ewl[6]);
                er_o[2 * i + 1] = ((((((e(er_[0]) * ewr[0] - e(er_[1]) * ewr[1]) + e(er_[2]) * ewr[2]) + e(er_[3]) * ewr[3])
                                      - e(er_[4]) * ewr[4]) + e(er_[5]) * ewr[5]) + e(er_[6]) * ewr[6]) - e(er_[7]) * ewr[7];
            }

            // input diffusion; the early-reflection line takes the first diffuser's output
            let y0 = self.all_pass_at(0, &mut p, &lens, a, k_in);
            let y1 = self.all_pass_at(1, &mut p, &lens, y0, k_in);
            self.er[er_pos as usize] = y0;
            er_pos -= 1;
            if er_pos < 0 { er_pos = er_last; }
            let y2 = self.all_pass_at(2, &mut p, &lens, y1, k_in);
            let y3 = self.all_pass_at(3, &mut p, &lens, y2, k_in);
            let mut z = self.pre[pre_pos as usize];
            self.pre[pre_pos as usize] = y3;
            pre_pos -= 1;
            if pre_pos < 0 { pre_pos = pre_last; }
            z += 1.0e-20;

            // tank, half A
            let mut u = self.line[11][p[11] as usize] * g;
            let mut f = (u - a2) * k44 + a1;
            a1 = u; a2 = f;
            let mut v = ((((f + u) * k48 + u) + z) - d_a) * k_damp + d_a;
            d_a = v;
            self.mod_write_at(0, &mut mw, v);
            let mut w = self.all_pass_at(4, &mut p, &lens, self.mod_read_at(0, &mw, dly), k_t1);
            let mut r = self.line[5][p[5] as usize];
            self.line[5][p[5] as usize] = w;
            p[5] -= 1;
            if p[5] < 0 { p[5] = lens[5] - 1; }
            w = self.all_pass_at(6, &mut p, &lens, r * g, k_t2);
            self.line[7][p[7] as usize] = w;
            p[7] -= 1;
            if p[7] < 0 { p[7] = lens[7] - 1; }
            // tank, half B
            u = self.line[7][p[7] as usize] * g;
            f = (u - b2) * k44 + b1;
            b1 = u; b2 = f;
            v = ((((f + u) * k48 + u) + z) - d_b) * k_damp + d_b;
            d_b = v;
            self.mod_write_at(1, &mut mw, v);
            w = self.all_pass_at(8, &mut p, &lens, self.mod_read_at(1, &mw, dly), k_t1);
            r = self.line[9][p[9] as usize];
            self.line[9][p[9] as usize] = w;
            p[9] -= 1;
            if p[9] < 0 { p[9] = lens[9] - 1; }
            w = self.all_pass_at(10, &mut p, &lens, r * g, k_t2);
            self.line[11][p[11] as usize] = w;
            p[11] -= 1;
            if p[11] < 0 { p[11] = lens[11] - 1; }

            wet_out[2 * i] = ((((self.tap_at(9, &p, &lens, tl[0]) - w25 * self.tap_at(9, &p, &lens, tl[1]))
                                - w70 * self.tap_at(10, &p, &lens, tl[2])) - w20 * self.tap_at(11, &p, &lens, tl[3]))
                               + w60 * self.tap_at(5, &p, &lens, tl[4]) + self.tap_at(6, &p, &lens, tl[5]))
                              + w50 * self.tap_at(7, &p, &lens, tl[6]);
            wet_out[2 * i + 1] = (((((w25 * self.tap_at(5, &p, &lens, tr[1]) + self.tap_at(5, &p, &lens, tr[0]))
                                     - w70 * self.tap_at(6, &p, &lens, tr[2])) - w20 * self.tap_at(7, &p, &lens, tr[3]))
                                   - w60 * self.tap_at(9, &p, &lens, tr[4])) + self.tap_at(10, &p, &lens, tr[5]))
                                  + w50 * self.tap_at(11, &p, &lens, tr[6]);
        }

        self.pos = p;
        self.er_p = er_pos;
        self.pre_p = pre_pos;
        self.mod_w = mw;
        self.lfo_phase = phase;
        self.mod_amount = amount;
        self.s_hc = hc;
        self.s_lc_h = lc_h;
        self.s_lc_x = lc_x;
        self.lf_a1 = a1; self.lf_a2 = a2; self.lf_b1 = b1; self.lf_b2 = b2;
        self.damp_a = d_a; self.damp_b = d_b;
    }

    fn all_pass_at(&mut self, k: usize, p: &mut [i32; 12], lens: &[i32; 12], x: f32, c: f32) -> f32 {
        let q = p[k] as usize;
        let y = self.line[k][q] - c * x;
        self.line[k][q] = c * y + x;
        p[k] -= 1;
        if p[k] < 0 { p[k] = lens[k] - 1; }
        y
    }
    fn tap_at(&self, k: usize, p: &[i32; 12], lens: &[i32; 12], off: i32) -> f32 {
        let mut j = off + p[k];
        if j >= lens[k] { j -= lens[k]; }
        self.line[k][j as usize]
    }
    fn mod_write_at(&mut self, k: usize, mw: &mut [i32; 2], v: f32) {
        self.mods[k][mw[k] as usize] = v;
        mw[k] = (mw[k] + 1) & (MOD_SIZE - 1);
    }
    fn mod_read_at(&self, k: usize, mw: &[i32; 2], dly: f32) -> f32 {
        let j = mw[k] - dly as i32;
        let fr = dly - dly as i32 as f32;
        (1.0 - fr) * self.mods[k][((j - 1) & (MOD_SIZE - 1)) as usize]
            + fr * self.mods[k][((j - 2) & (MOD_SIZE - 1)) as usize]
    }

    fn apply_reverb_params(&mut self) {
        let iv = self.set.p[2] * self.fs;
        let pd = if self.set.tempo_predelay {
            (iv as f64 * 0.3125 / self.bpm as f64) as f32
        } else {
            iv as f32 / 384.0
        };
        let old = self.predelay;
        self.predelay = round_even(pd as f64);
        if self.predelay != old { self.reinit(); }
        self.dirty = true;
        self.decay = (self.set.p[5] * self.fs) as f32 * 0.100000001f32;
        self.room = self.set.p[3];
        self.diffusion = self.set.p[4];
        self.bass = self.set.p[7] as f32 * 0.00999999978f32;
        self.xover = self.set.p[8] as f32;
        self.low_cut = if self.set.p[0] != 19 { self.set.p[0] as f32 } else { 0.0 };
        self.high_cut = if self.set.p[1] != 221 { self.set.p[1] as f32 } else { 0.0 };
        self.damping = if self.set.p[6] != 221 { self.set.p[6] as f32 } else { 0.0 };
        self.speed_in = (self.set.p[13] as f64 / 2048.0) as f32;
        self.depth_in = (self.set.p[14] as f64 / 2048.0) as f32;
    }

    fn apply_gains(&mut self) {
        self.dry = level_gain(self.set.p[10], 0.0078125);
        self.sep = self.set.p[9] as f32 * 0.015625;
        self.m_er = gain_matrix(level_gain(self.set.p[11], 0.00390625), self.sep, self.set.mid_side);
        self.m_wet = gain_matrix(level_gain(self.set.p[12], 0.00390625), self.sep, self.set.mid_side);
    }

    fn change(&mut self, s: Reverb2Settings, new_bpm: f64) {
        let old = self.set;
        let old_bpm = self.bpm;
        self.set = s;
        self.bpm = new_bpm as f32;
        let mut rev = false;
        for k in [0usize, 1, 2, 3, 4, 5, 6, 7, 8, 13, 14] {
            rev = rev || old.p[k] != s.p[k];
        }
        rev = rev || old.tempo_predelay != s.tempo_predelay || (s.tempo_predelay && old_bpm != self.bpm);
        if rev { self.apply_reverb_params(); }
        self.apply_gains();
    }

    pub fn flush(&mut self) {
        self.dry_now = self.dry;
        self.m_er_now = self.m_er;
        self.m_wet_now = self.m_wet;
        self.clear();
    }

    fn add_matrix(src: &[f32], dst: &mut [f32], n: usize, m0: [f32; 4], rp: &[Ramp; 4]) {
        let ramping = rp.iter().any(|r| r.inc != 0.0);
        let mut m = m0;
        if !ramping {
            if m[2] == 0.0 && m[3] == 0.0 {
                if m[0] == 0.0 && m[1] == 0.0 { return; }
                for i in 0..n {
                    dst[2 * i] = src[2 * i] * m[0] + dst[2 * i];
                    dst[2 * i + 1] = src[2 * i + 1] * m[1] + dst[2 * i + 1];
                }
                return;
            }
            for i in 0..n {
                let (a, b) = (src[2 * i], src[2 * i + 1]);
                dst[2 * i] = a * m[0] + b * m[2] + dst[2 * i];
                dst[2 * i + 1] = b * m[1] + a * m[3] + dst[2 * i + 1];
            }
            return;
        }
        let mut i = 0usize;
        while i + 1 < n {
            let mut m1 = [0.0f32; 4];
            for k in 0..4 { m1[k] = m[k] + rp[k].inc; }
            let (a, b) = (src[2 * i], src[2 * i + 1]);
            dst[2 * i] = a * m[0] + b * m[2] + dst[2 * i];
            dst[2 * i + 1] = b * m[1] + a * m[3] + dst[2 * i + 1];
            let (a, b) = (src[2 * i + 2], src[2 * i + 3]);
            dst[2 * i + 2] = a * m1[0] + b * m1[2] + dst[2 * i + 2];
            dst[2 * i + 3] = b * m1[1] + a * m1[3] + dst[2 * i + 3];
            for k in 0..4 { m[k] = m1[k] + rp[k].inc; }
            i += 2;
        }
        if i < n {
            let (a, b) = (src[2 * i], src[2 * i + 1]);
            dst[2 * i] = a * m[0] + b * m[2] + dst[2 * i];
            dst[2 * i + 1] = b * m[1] + a * m[3] + dst[2 * i + 1];
        }
    }

    fn render(&mut self, io: &mut [f32], n: usize) {
        if self.mono.len() < n {
            self.mono.resize(n, 0.0);
            self.wet.resize(2 * n, 0.0);
            self.er_buf.resize(2 * n, 0.0);
        }
        let er_on = self.m_er.iter().any(|v| *v != 0.0) || self.m_er_now.iter().any(|v| *v != 0.0);
        for i in 0..n {
            self.mono[i] = if self.set.mid_side { io[2 * i] - io[2 * i + 1] } else { io[2 * i] + io[2 * i + 1] };
        }
        let mut mono = std::mem::take(&mut self.mono);
        let mut wet = std::mem::take(&mut self.wet);
        let mut er_buf = std::mem::take(&mut self.er_buf);
        if er_on {
            self.reverb(&mono, &mut wet, Some(&mut er_buf), n);
        } else {
            self.reverb(&mono, &mut wet, None, n);
        }
        self.mono = mono;
        self.wet = wet;
        self.er_buf = er_buf;

        let dr = ramp_param(&mut self.dry_now, self.dry, n);
        if dr.inc == 0.0 {
            if dr.start == 0.0 {
                io[..2 * n].fill(0.0);
            } else if dr.start != 1.0 {
                for v in io[..2 * n].iter_mut() { *v *= dr.start; }
            }
        } else {
            let mut even = dr.start;
            let mut odd = dr.start + dr.inc;
            let inc2 = dr.inc + dr.inc;
            let mut i = 0usize;
            while i + 8 <= n {
                for j in (0..8).step_by(2) {
                    io[2 * (i + j)] *= even;
                    io[2 * (i + j) + 1] *= even;
                    io[2 * (i + j + 1)] *= odd;
                    io[2 * (i + j + 1) + 1] *= odd;
                    even += inc2;
                    odd += inc2;
                }
                i += 8;
            }
            while i < n {
                io[2 * i] *= even;
                io[2 * i + 1] *= even;
                even += dr.inc;
                i += 1;
            }
        }

        if er_on {
            let mut rp = [Ramp { start: 0.0, inc: 0.0 }; 4];
            let mut st = [0.0f32; 4];
            for k in 0..4 {
                rp[k] = ramp_param(&mut self.m_er_now[k], self.m_er[k], n);
                st[k] = rp[k].start;
            }
            let er_buf = std::mem::take(&mut self.er_buf);
            Self::add_matrix(&er_buf, io, n, st, &rp);
            self.er_buf = er_buf;
        }
        let mut rp = [Ramp { start: 0.0, inc: 0.0 }; 4];
        let mut st = [0.0f32; 4];
        for k in 0..4 {
            rp[k] = ramp_param(&mut self.m_wet_now[k], self.m_wet[k], n);
            st[k] = rp[k].start;
        }
        let wet_buf = std::mem::take(&mut self.wet);
        Self::add_matrix(&wet_buf, io, n, st, &rp);
        self.wet = wet_buf;
    }

    pub fn prepare(&mut self, sample_rate: i32, s: Reverb2Settings, bpm: f64, flushed: bool) {
        self.fs = sample_rate.max(1);
        self.set = s;
        self.bpm = bpm as f32;
        self.predelay = 1;
        self.stored_room = 0;
        self.lfo_phase = 0.0;
        self.mod_amount = 0.0;
        self.mod_w = [0, 0];
        self.reinit();
        self.apply_reverb_params();
        self.apply_gains();
        if flushed { self.flush(); }
    }

    pub fn set(&mut self, s: Reverb2Settings, bpm: f64) {
        if s != self.set || bpm as f32 != self.bpm {
            self.change(s, bpm);
        }
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize) {
        if self.inter.len() < 2 * n {
            self.inter.resize(2 * n, 0.0);
        }
        for i in 0..n {
            self.inter[2 * i] = left[i];
            self.inter[2 * i + 1] = right[i];
        }
        let mut inter = std::mem::take(&mut self.inter);
        self.render(&mut inter, n);
        self.inter = inter;
        for i in 0..n {
            left[i] = self.inter[2 * i];
            right[i] = self.inter[2 * i + 1];
        }
    }
}

/// The hidden direct-law parameter index (17; `reeverb2DirectLaw`): when ≥ 0.5, a measured direct
/// path `a·x − b·Σ ρ^(k−1)·x[n−k]` (a, b, ρ in the next three parameters) is added to the output.
pub const REVERB2_DIRECT_LAW: usize = 17;

/// The Reeverb 2 host wrapper (C++ `Reeverb2Effect`): created at the first block with the current
/// rate and tempo, then flushed only through `reset`. MultiFX uses it too; its parameter block
/// never raises the hidden direct-law parameter, so there it runs the plain engine path.
pub struct Reverb2Effect {
    engine: Reverb2Engine,
    rate: i32,
    ready: bool,
    direct_z: [f64; 2],
}
impl Default for Reverb2Effect {
    fn default() -> Self { Self::new() }
}
impl Reverb2Effect {
    pub fn new() -> Self {
        Reverb2Effect { engine: Reverb2Engine::new(), rate: 44100, ready: false, direct_z: [0.0; 2] }
    }
    pub fn prepare(&mut self, fs: f64) {
        self.rate = fs.round() as i32; // lround
        self.ready = false;
    }
    pub fn reset(&mut self) {
        if self.ready { self.engine.flush(); }
        self.direct_z = [0.0; 2];
    }
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, params: &EffectParams, bpm: f64) {
        let s = reverb2_from_params(params);
        let bpm = if bpm > 0.0 { bpm } else { 120.0 };
        if !self.ready {
            self.engine.prepare(self.rate, s, bpm, true);
            self.ready = true;
        } else {
            self.engine.set(s, bpm);
        }
        if params[REVERB2_DIRECT_LAW] < 0.5f32 {
            self.engine.process(left, right, n);
            return;
        }
        // the measured direct path (TrueVerb's), added to the engine's output block by block
        let a = params[REVERB2_DIRECT_LAW + 1] as f64;
        let b = params[REVERB2_DIRECT_LAW + 2] as f64;
        let rho = (params[REVERB2_DIRECT_LAW + 3] as f64).clamp(0.0, 0.999);
        let mut dry_l = [0.0f32; 1024];
        let mut dry_r = [0.0f32; 1024];
        let mut done = 0usize;
        while done < n {
            let m = (n - done).min(1024);
            dry_l[..m].copy_from_slice(&left[done..done + m]);
            dry_r[..m].copy_from_slice(&right[done..done + m]);
            self.engine.process(&mut left[done..done + m], &mut right[done..done + m], m);
            for i in 0..m {
                let xl = dry_l[i] as f64;
                let xr = dry_r[i] as f64;
                left[done + i] += (a * xl - b * self.direct_z[0]) as f32;
                right[done + i] += (a * xr - b * self.direct_z[1]) as f32;
                self.direct_z[0] = xl + rho * self.direct_z[0];
                self.direct_z[1] = xr + rho * self.direct_z[1];
            }
            done += m;
        }
    }
}

impl Effect for Reverb2Effect {
    fn prepare(&mut self, sample_rate: f64) {
        self.prepare(sample_rate);
    }
    fn reset(&mut self) {
        self.reset();
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, p: &EffectParams, bpm: f64) {
        self.process(left, right, n, p, bpm);
    }
    fn as_any(&self) -> &dyn Any { self }
    fn as_any_mut(&mut self) -> &mut dyn Any { self }
}

// --- Pocket MultiFX (PocketMultiFx.cpp) -----------------------------------------------------------------

#[derive(Clone)]
struct Sub {
    deselected: bool,
    a: f32,
    target: f32,
    w: f32,
    ph: f64,
    inc: f64,
    period_sec: f32,
    held_lfo: f32,
    count: i32,
    x1: [[f32; 4]; 2],
    x2: [[f32; 4]; 2],
    y1: [[f32; 4]; 2],
    y2: [[f32; 4]; 2],
    vx1: [[f32; 8]; 2],
    vx2: [[f32; 8]; 2],
    vy1: [[f32; 8]; 2],
    vy2: [[f32; 8]; 2],
    ap: [[f32; 6]; 2],
    fbk: [f32; 2],
    lp: [f32; 2],
    hp: [f32; 2],
    lp_prev: [f32; 2],
    wp: i32,
    stored_d: i32,
    dc: i32,
    pan_s: f32,
    dist_s: f32,
    vb0: [f32; 8],
    va1: [f32; 8],
    va2: [f32; 8],
    vhz: [f32; 8],
}
impl Default for Sub {
    fn default() -> Self {
        Sub {
            deselected: true, a: 0.0, target: 0.0, w: 0.0, ph: 0.0, inc: 0.0, period_sec: 0.0, held_lfo: 0.0,
            count: 0, x1: [[0.0; 4]; 2], x2: [[0.0; 4]; 2], y1: [[0.0; 4]; 2], y2: [[0.0; 4]; 2],
            vx1: [[0.0; 8]; 2], vx2: [[0.0; 8]; 2], vy1: [[0.0; 8]; 2], vy2: [[0.0; 8]; 2],
            ap: [[0.0; 6]; 2], fbk: [0.0; 2], lp: [0.0; 2], hp: [0.0; 2], lp_prev: [0.0; 2],
            wp: 0, stored_d: -1, dc: 1, pan_s: -1.0, dist_s: -1.0,
            vb0: [0.0; 8], va1: [0.0; 8], va2: [0.0; 8], vhz: [0.0; 8],
        }
    }
}

/// Pocket MultiFX (FLM module 4): eight effects on an X/Y pad with a song-locked LFO.
pub struct MultiFx {
    fs: f64,
    song_beats: f64,
    rate_beats: f64,
    held: bool,
    grid: TickGrid,
    x: f32,
    y: f32,
    amount: f32,
    shape: i32,
    last_kind: i32,
    started: bool,
    subs: [Sub; 10],
    delay_length: i32,
    pan_length: i32,
    delay_buf: [Vec<f32>; 2],
    pan_buf: [Vec<f32>; 2],
    scratch: [Vec<f32>; 2],
    flanger_tape: Tape,
    reverb: Reverb2Effect,
    reverb_params: EffectParams,
}

impl Default for MultiFx {
    fn default() -> Self { Self::new() }
}

impl MultiFx {
    pub fn new() -> Self {
        MultiFx {
            fs: 44100.0, song_beats: -1.0, rate_beats: 1.0, held: false,
            grid: TickGrid::default(),
            x: 0.5, y: 0.5, amount: 0.0, shape: 0, last_kind: -1, started: false,
            subs: std::array::from_fn(|_| Sub::default()),
            delay_length: 2, pan_length: 5,
            delay_buf: [Vec::new(), Vec::new()], pan_buf: [Vec::new(), Vec::new()],
            scratch: [Vec::new(), Vec::new()],
            flanger_tape: Tape::default(),
            reverb: Reverb2Effect::new(),
            reverb_params: [0.0; 192],
        }
    }

    pub fn prepare(&mut self, sample_rate: f64) {
        self.fs = if sample_rate > 0.0 { sample_rate } else { 44100.0 };
        self.delay_length = delay_buffer_len(self.fs);
        for b in &mut self.delay_buf { *b = vec![0.0; self.delay_length as usize]; }
        self.pan_length = pan_buffer_len(self.fs);
        for b in &mut self.pan_buf { *b = vec![0.0; self.pan_length as usize]; }
        self.flanger_tape.allocate(((self.fs * 0.005) as i32).max(4));
        self.reverb = Reverb2Effect::new();
        self.reverb.prepare(self.fs);
        for b in &mut self.scratch { *b = vec![0.0; 2048]; }
        for t in 0..10 { self.reset_sub(t); }
    }

    pub fn reset(&mut self) {
        for t in 0..10 { self.reset_sub(t); }
        self.grid.reset();
    }

    fn set_params_engine(&mut self, p: &EffectParams) {
        let pr = set_params(&p[..]);
        if pr.kind != self.last_kind {
            self.last_kind = pr.kind;
            for t in 0..10 {
                let chosen = t as i32 == kind_to_type(pr.kind);
                self.subs[t].deselected = !chosen;
                self.subs[t].target = if chosen { 1.0 } else { 0.0 };
            }
            if !self.started {
                self.started = true;
                for s in &mut self.subs { s.a = s.target; }
            }
        }
        self.x = pr.x;
        self.y = pr.y;
        self.rate_beats = pr.rate_beats;
        self.amount = pr.amount;
        self.shape = pr.shape;
    }

    fn reset_sub(&mut self, t: usize) {
        let (deselected, target, ph) = {
            let s = &self.subs[t];
            (s.deselected, s.target, s.ph)
        };
        let mut ns = Sub::default();
        ns.deselected = deselected;
        ns.target = target;
        ns.a = target;
        ns.ph = ph;
        ns.count = (self.fs * 10.0) as i32;
        self.subs[t] = ns;
        if t == TYPE_DELAY as usize {
            for b in &mut self.delay_buf { b.fill(0.0); }
        }
        if t == TYPE_PANNER as usize {
            for b in &mut self.pan_buf { b.fill(0.0); }
        }
        if t == TYPE_FLANGER as usize {
            self.flanger_tape.clear();
            self.flanger_tape.fb = 0.0;
        }
        if t == TYPE_REVERB as usize {
            self.reverb.reset();
        }
    }

    fn gate_open(&self, t: usize) -> bool {
        if t == 8 { return false; } // FLM's ring modulator: never selectable in MultiFX
        let s = &self.subs[t];
        !s.deselected || s.a > 0.0
            || (t == TYPE_DELAY as usize && s.count >= 0 && (s.count as f64) <= 1.5 * self.fs)
            || (t == TYPE_REVERB as usize && s.count >= 0 && (s.count as f64) <= 0.25 * self.fs)
    }

    fn prep_sub(&mut self, t: usize, beats: f64, bpm: f64, continuing: bool) -> bool {
        self.held = continuing;
        let rate = if t == TYPE_DELAY as usize { 2.0 * self.rate_beats } else { self.rate_beats };
        if beats >= 0.0 && !continuing {
            let ph = if rate > 0.0 { (beats * 4.0) as f32 as f64 * (0.25 / rate) } else { self.subs[t].ph };
            self.subs[t].ph = frac(ph);
        }
        if self.fs < 1.0 || bpm < 1.0 { return false; }
        let period_sec = (rate * 60.0 / bpm) as f32;
        self.subs[t].inc = if period_sec == 0.0 { 0.0 } else { (1.0f32 / (period_sec * self.fs as f32)) as f64 };
        self.subs[t].period_sec = period_sec;
        true
    }

    fn lfo(&mut self, t: usize) -> f32 {
        let (v, ph) = lfo_step(self.shape, self.subs[t].ph, self.subs[t].inc, self.amount);
        self.subs[t].ph = ph;
        v
    }

    /// One value per chunk: the phase then moves on by the chunk.
    fn block_lfo(&mut self, t: usize, n: usize) -> f32 {
        if self.held {
            let s = &mut self.subs[t];
            s.ph = frac(s.ph + n as f64 * s.inc);
            return s.held_lfo;
        }
        let v = self.lfo(t);
        let s = &mut self.subs[t];
        s.ph = frac(s.ph + (n as i32 - 1) as f64 * s.inc);
        s.held_lfo = v;
        v
    }

    fn fade(&mut self, t: usize) {
        let s = &mut self.subs[t];
        s.a = fade_level(s.a, s.target);
    }
    fn count_sample(&mut self, t: usize, a: f32, b: f32) {
        let s = &mut self.subs[t];
        s.count = if a.abs() > 1e-4 || b.abs() > 1e-4 { 0 } else { s.count + 1 };
    }

    fn run_sub(&mut self, t: usize, l: &mut [f32], r: &mut [f32], n: usize, active: bool) -> bool {
        let limit = if t == TYPE_DELAY as usize { 1.5 * self.fs }
            else if t == TYPE_LOW_PASS as usize || t == TYPE_HIGH_PASS as usize || t == TYPE_PANNER as usize { self.fs }
            else { 0.25 * self.fs };
        if !active && (self.subs[t].count as f64) > limit {
            self.subs[t].a = self.subs[t].target;
            return false;
        }
        if t != TYPE_DELAY as usize && t != TYPE_REVERB as usize {
            self.subs[t].count = if active { 0 } else { self.subs[t].count + n as i32 };
        }
        match t {
            t if t == TYPE_FLANGER as usize => self.run_flanger(t, l, r, n),
            t if t == TYPE_PHASER as usize => self.run_phaser(t, l, r, n),
            t if t == TYPE_LOW_PASS as usize || t == TYPE_HIGH_PASS as usize => {
                self.run_filter(t, l, r, n, t == TYPE_HIGH_PASS as usize)
            }
            t if t == TYPE_DELAY as usize => self.run_delay(t, l, r, n),
            t if t == TYPE_REVERB as usize => self.run_reverb(t, l, r, n),
            t if t == TYPE_PANNER as usize => self.run_panner(t, l, r, n),
            _ => self.run_vox(t, l, r, n),
        }
        // end of block
        if t == TYPE_DELAY as usize {
            if self.subs[t].a >= 1e-4 { return true; }
            if (self.subs[t].count as f64) > 1.5 * self.fs {
                self.reset_sub(t);
                return false;
            }
            return true;
        }
        if t == TYPE_REVERB as usize {
            if !self.subs[t].deselected || self.subs[t].a >= 1e-4 || (self.subs[t].count as f64) <= 0.25 * self.fs {
                return true;
            }
            self.reset_sub(t);
            return false;
        }
        if t == TYPE_PANNER as usize {
            if self.subs[t].count as f64 <= self.fs { return true; }
            self.reset_sub(t);
            return false;
        }
        if self.subs[t].deselected && self.subs[t].a < 1e-4 {
            self.reset_sub(t);
            return false;
        }
        true
    }

    fn run_delay(&mut self, t: usize, l: &mut [f32], r: &mut [f32], n: usize) {
        let (fb, c_lp, c_hp) = delay_coeffs(self.x, self.y);
        let length = delay_tap(self.subs[t].period_sec, self.delay_length).0;
        if self.subs[t].stored_d != -1 && self.subs[t].stored_d != length {
            self.reset_sub(t);
        }
        self.subs[t].stored_d = length;
        self.subs[t].dc = length.clamp(1, (self.delay_length - 1).max(1));
        let dc = self.subs[t].dc;
        let mut wp = self.subs[t].wp;
        for i in 0..n {
            self.fade(t);
            let a = self.subs[t].a;
            let v = self.lfo(t);
            let mut wet = [0.0f32; 2];
            for c in 0..2 {
                let dl = self.delay_buf[c][wp as usize];
                let s = &mut self.subs[t];
                let u = fb * dl;
                s.lp[c] += (u - s.lp[c]) * c_lp;
                s.hp[c] += (s.lp_prev[c] - s.hp[c]) * c_hp;
                wet[c] = s.lp_prev[c] - s.hp[c];
                s.lp_prev[c] = s.lp[c];
                let io = if c == 0 { l[i] } else { r[i] };
                self.delay_buf[c][wp as usize] = a * io + wet[c];
            }
            wp += 1;
            if wp >= dc { wp = 0; }
            self.subs[t].wp = wp;
            self.count_sample(t, wet[0], wet[1]);
            l[i] += (1.0 + v) * wet[0];
            r[i] += (1.0 - v) * wet[1];
        }
    }

    fn run_reverb(&mut self, t: usize, l: &mut [f32], r: &mut [f32], n: usize) {
        let st = Reverb2Settings {
            p: reverb_plate_params(self.x, self.y),
            tempo_predelay: false,
            mid_side: false,
        };
        reverb2_to_params(&st, &mut self.reverb_params);
        let mut done = 0usize;
        while done < n {
            let m = (n - done).min(2048);
            for i in 0..m {
                self.fade(t);
                let a = self.subs[t].a;
                self.scratch[0][i] = a * l[done + i];
                self.scratch[1][i] = a * r[done + i];
            }
            let (s0halves, s1halves) = self.scratch.split_at_mut(1);
            let s0 = &mut s0halves[0][..m];
            let s1 = &mut s1halves[0][..m];
            self.reverb.process(s0, s1, m, &self.reverb_params, 120.0);
            for i in 0..m {
                l[done + i] += self.scratch[0][i];
                r[done + i] += self.scratch[1][i];
                self.count_sample(t, l[done + i], r[done + i]);
            }
            done += m;
        }
    }

    fn run_filter(&mut self, t: usize, l: &mut [f32], r: &mut [f32], n: usize, high: bool) {
        let v = (self.block_lfo(t, n) + self.x).clamp(0.0, 1.0);
        let hz = filter_hz(v, high);
        let (b0, a1, a2) = biquad(hz as f64, filter_q(self.y) as f64, self.fs, high);
        let sign = if high { -2.0f32 } else { 2.0f32 };
        let mut outs = [0.0f32; 2];
        for i in 0..n {
            self.fade(t);
            let a = self.subs[t].a;
            for c in 0..2 {
                let io: &mut f32 = if c == 0 { &mut l[i] } else { &mut r[i] };
                let xin = *io + 1e-30;
                for k in (0..4).rev() {
                    // borrow the state row without holding it across the shift below
                    let inp = if k == 0 { xin } else { self.subs[t].y1[c][k - 1] };
                    let (yk, x1old) = {
                        let s = &mut self.subs[t];
                        let yk = b0 * (inp + sign * s.x1[c][k] + s.x2[c][k]) - a1 * s.y1[c][k] - a2 * s.y2[c][k];
                        (yk, s.x1[c][k])
                    };
                    let s = &mut self.subs[t];
                    s.x2[c][k] = x1old;
                    s.x1[c][k] = inp;
                    s.y2[c][k] = s.y1[c][k];
                    s.y1[c][k] = yk;
                }
                let out = (1.0 - a) * xin + a * self.subs[t].y1[c][3];
                *io = out;
                outs[c] = out;
            }
            if high { self.count_sample(t, outs[0], outs[1]); }
        }
    }

    fn run_flanger(&mut self, t: usize, l: &mut [f32], r: &mut [f32], n: usize) {
        self.flanger_tape.fb = flanger_feedback(self.y);
        let u = 0.5 * self.block_lfo(t, n) + self.x;
        let dd = flanger_dd(u);
        self.flanger_tape.target = 1.0 / (dd as f64 * (self.flanger_tape.n - 2) as f64 + 2.0);
        for i in 0..n {
            self.fade(t);
            let a = self.subs[t].a;
            let inp = (-0.5 * r[i] - 0.5 * l[i]) * a;
            let yv = self.flanger_tape.tick(inp);
            l[i] += yv;
            r[i] += yv;
        }
    }

    fn run_phaser(&mut self, t: usize, l: &mut [f32], r: &mut [f32], n: usize) {
        let lv = self.block_lfo(t, n);
        let (k, g) = phaser_coeffs(self.x, self.y, lv, self.fs);
        for i in 0..n {
            self.fade(t);
            let a = self.subs[t].a;
            self.subs[t].w += (1.0 - self.subs[t].w) * 0.005;
            let w = self.subs[t].w;
            for c in 0..2 {
                let io: &mut f32 = if c == 0 { &mut l[i] } else { &mut r[i] };
                let xin = (a as f64 * *io as f64 + 1.0e-30) as f32;
                let mut z = xin + g * self.subs[t].fbk[c];
                for kk in 0..6 {
                    let st = self.subs[t].ap[c][kk];
                    let yv = -k * z + st;
                    self.subs[t].ap[c][kk] = k * yv + z;
                    z = yv;
                }
                self.subs[t].fbk[c] = z;
                *io = *io + w * z;
            }
        }
    }

    fn run_panner(&mut self, t: usize, l: &mut [f32], r: &mut [f32], n: usize) {
        let dist = pan_dist(self.y);
        let pan = self.block_lfo(t, n) + self.x;
        if self.subs[t].pan_s < 0.0 { self.subs[t].pan_s = pan; }
        if self.subs[t].dist_s < 0.0 { self.subs[t].dist_s = dist; }
        let mut wp = self.subs[t].wp;
        for i in 0..n {
            self.pan_buf[0][wp as usize] = l[i];
            self.pan_buf[1][wp as usize] = r[i];
            self.fade(t);
            let s = &mut self.subs[t];
            s.pan_s += (pan - s.pan_s) * 0.005;
            s.dist_s += (dist - s.dist_s) * 0.005;
            let pc = s.pan_s.clamp(0.0, 1.0);
            let g_r = (2.0 * pc - 1.0).max(0.0);
            let g_l = (1.0 - 2.0 * pc).max(0.0);
            let a = s.a;
            let dist_s = s.dist_s;
            let d = [(self.pan_length - 4) as f32 * g_r + 1.0, (self.pan_length - 4) as f32 * g_l + 1.0];
            let gfar = [g_r, g_l];
            for c in 0..2 {
                let whole = d[c] as i32;
                let f = d[c] - whole as f32;
                let at = |back: i32| -> f32 {
                    let mut kk = wp - back;
                    while kk < 0 { kk += self.pan_length; }
                    self.pan_buf[c][kk as usize]
                };
                let val = f * at(whole + 1) + (1.0 - f) * at(whole);
                let io: &mut f32 = if c == 0 { &mut l[i] } else { &mut r[i] };
                let xc = *io;
                *io = val * a * (1.0 - dist_s * gfar[c]) + (xc - a * xc);
            }
            wp += 1;
            if wp >= self.pan_length { wp = 0; }
            // subs[t] is not borrowed here; wp is written back below
            self.subs[t].wp = wp;
        }
    }

    fn run_vox(&mut self, t: usize, l: &mut [f32], r: &mut [f32], n: usize) {
        let v = (self.block_lfo(t, n) + self.x).clamp(0.0, 1.0);
        let (hz_arr, gg) = vox_formants(v, self.y);
        for k in 0..8 {
            if hz_arr[k] != self.subs[t].vhz[k] {
                self.subs[t].vhz[k] = hz_arr[k];
                let (b0, a1, a2) = vox_biquad(hz_arr[k] as f64, self.fs);
                self.subs[t].vb0[k] = b0;
                self.subs[t].va1[k] = a1;
                self.subs[t].va2[k] = a2;
            }
        }
        for i in 0..n {
            self.fade(t);
            self.subs[t].w += (1.0 - self.subs[t].w) * 0.005;
            let mm = self.subs[t].a * self.subs[t].w;
            for c in 0..2 {
                let io: &mut f32 = if c == 0 { &mut l[i] } else { &mut r[i] };
                let xc = *io;
                let xin = flush(xc);
                let mut sum = 0.0f32;
                for k in 0..8 {
                    let (vb0, va1, va2, vx1_old) = {
                        let s = &self.subs[t];
                        (s.vb0[k], s.va1[k], s.va2[k], s.vx1[c][k])
                    };
                    let yv = flush((xin - self.subs[t].vx2[c][k]) * vb0 + va1 * self.subs[t].vy1[c][k] - va2 * self.subs[t].vy2[c][k]);
                    let s = &mut self.subs[t];
                    s.vx2[c][k] = vx1_old;
                    s.vx1[c][k] = xin;
                    s.vy2[c][k] = s.vy1[c][k];
                    s.vy1[c][k] = yv;
                    sum += gg * yv;
                }
                *io = (1.0 - mm) * xc + mm * sum;
            }
        }
    }

    fn process_inner(&mut self, left: &mut [f32], right: Option<&mut [f32]>, n: usize, p: &EffectParams, bpm: f64) {
        if self.delay_buf[0].is_empty() {
            self.prepare(self.fs);
        }
        let Some(right) = right else { return; }; // (C++ returns on a null right channel)
        self.set_params_engine(p);
        let block = self.grid.begin(self.song_beats, bpm, self.fs, n);
        let mut plan: Vec<(usize, usize, f64, bool)> = Vec::new();
        block.for_each(|at, m, beats, continuing| plan.push((at, m, beats, continuing)));
        for t in 1..10usize {
            if !self.gate_open(t) { continue; }
            if t == TYPE_REVERB as usize {
                if self.prep_sub(t, -1.0, bpm, false) {
                    self.run_sub(t, left, right, n, true);
                }
                continue;
            }
            for &(at, m, beats, continuing) in &plan {
                if self.prep_sub(t, beats, bpm, continuing) && self.gate_open(t) {
                    let (lc, rc) = (&mut left[at..at + m], &mut right[at..at + m]);
                    self.run_sub(t, lc, rc, m, true);
                }
            }
        }
    }

    /// Mono input: the C++ returns without processing on a null right channel
    /// (after re-preparing an unprepared engine).
    pub fn process_mono(&mut self, _left: &mut [f32], _n: usize, _p: &EffectParams, _bpm: f64) {
        if self.delay_buf[0].is_empty() {
            self.prepare(self.fs);
        }
    }
}

impl Effect for MultiFx {
    fn prepare(&mut self, sample_rate: f64) {
        self.prepare(sample_rate);
    }
    fn reset(&mut self) {
        self.reset();
    }
    fn set_song_position(&mut self, ticks: f64) {
        self.song_beats = ticks / PPQ;
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, p: &EffectParams, bpm: f64) {
        self.process_inner(left, Some(right), n, p, bpm);
    }
    fn as_any(&self) -> &dyn Any { self }
    fn as_any_mut(&mut self) -> &mut dyn Any { self }
}


// --- Fruity Reeverb 1 (Reeverb2.cpp `reeverb1`) -------------------------------------------------------
// Its own copy of the shared plate without early reflections or modulation. The parameter texts and
// FL-state maxima live in lynx-effect-registry (`reeverb::v1`); this is the audio engine and its host
// wrapper, plus the FL-state → slot-parameters halves of the two `fromFl` readers.

/// FL's control maxima for Fruity Reeverb's 10 controls (`reeverb1::maxima`).
pub const REVERB1_MAXIMA: [i32; 10] = [65536, 65536, 250, 65536, 65536, 40, 65536, 65536, 65536, 65536];

/// Fruity Reeverb 1 raw controls from slot values (C++ `reeverb1::fromParams`).
pub fn reverb1_from_params(params: &EffectParams) -> [i32; 10] {
    let mut raw = [0i32; 10];
    for k in 0..10 {
        raw[k] = (params[k].clamp(0.0, 1.0) * REVERB1_MAXIMA[k] as f32).round_ties_even() as i32;
    }
    raw
}

fn i32_at(state: &[u8], at: usize) -> i32 {
    i32::from_le_bytes([state[at], state[at + 1], state[at + 2], state[at + 3]])
}

/// Fruity Reeverb 1 FL state → slot parameters (C++ `reeverb1FromFl`, returning the params half of the
/// slot): version (written as 1; anything ≥ 2 ignored), then the 10 controls as raw/maxima.
pub fn reverb1_from_fl(state: &[u8]) -> Option<EffectParams> {
    if state.len() < 44 || i32_at(state, 0) >= 2 {
        return None;
    }
    let mut params: EffectParams = [0.0; 192];
    for k in 0..10 {
        let v = i32_at(state, 4 + 4 * k).clamp(0, REVERB1_MAXIMA[k]);
        params[k] = v as f32 / REVERB1_MAXIMA[k] as f32;
    }
    Some(params)
}

/// Fruity Reeverb 2 FL state → slot parameters (C++ `reeverb2FromFl`, params half): version 10001
/// (15 controls) or 10000 (13), then the tempo and Mid/Side bytes; older unversioned states (0x35
/// bytes: 13 controls + 1 byte) read with both options off.
pub fn reverb2_from_fl(state: &[u8]) -> Option<EffectParams> {
    if state.len() < 4 {
        return None;
    }
    let version = i32_at(state, 0);
    let (mut at, mut count) = (4usize, 15usize);
    if version == 10000 {
        count = 13;
    } else if version < 10000 {
        at = 0;
        count = 13;
    } else if version != 10001 {
        return None;
    }
    if state.len() < at + 4 * count + if version < 10000 { 1 } else { 2 } {
        return None;
    }
    let mut s = Reverb2Settings::default();
    for k in 0..count {
        s.p[k] = i32_at(state, at + 4 * k);
    }
    if count == 13 {
        s.p[13] = 684;
        s.p[14] = 0;
    }
    s.tempo_predelay = version >= 10000 && state[at + 4 * count] != 0;
    s.mid_side = version >= 10000 && state[at + 4 * count + 1] != 0;
    for k in 0..15 {
        let (lo, hi) = REVERB2_RANGES[k];
        s.p[k] = s.p[k].clamp(lo, hi);
    }
    let mut params: EffectParams = [0.0; 192];
    reverb2_to_params(&s, &mut params);
    Some(params)
}

/// Fruity Reeverb 1's plate engine (`reeverb1::Engine`): the shared line/tap tables, no early
/// reflections, no modulation, no gain ramps.
pub struct Reverb1Engine {
    fs: i32,
    raw: [i32; 10],
    low_cut: i32,
    high_cut: i32,
    predelay_ms: i32,
    room: i32,
    diffusion: i32,
    colour: i32,
    decay: i32,
    damping: i32,
    dry: f32,
    wet: f32,
    dirty: bool,
    c_lc: f32,
    c_hc: f32,
    c_damp: f32,
    c_in: f32,
    c_t1: f32,
    c_t2: f32,
    g: f32,
    c1ac: f32,
    c1b0: f32,
    g_dry: f32,
    g_wet: f32,
    s178: f32,
    s17c: f32,
    s180: f32,
    d_a: f32,
    d_b: f32,
    lf_a1: f32,
    lf_a2: f32,
    lf_b1: f32,
    lf_b2: f32,
    line: [Vec<f32>; 12],
    len: [i32; 12],
    pos: [i32; 12],
    pre: Vec<f32>,
    pre_len: i32,
    pre_p: i32,
    stored_room: i32,
    tl: [i32; 7],
    tr: [i32; 7],
}

impl Default for Reverb1Engine {
    fn default() -> Self { Self::new() }
}

impl Reverb1Engine {
    pub fn new() -> Self {
        Reverb1Engine {
            fs: 44100, raw: [0; 10],
            low_cut: 19, high_cut: 221, predelay_ms: 0, room: 1, diffusion: 0, colour: 0,
            decay: 1, damping: 221, dry: 0.0, wet: 0.0, dirty: true,
            c_lc: 0.0, c_hc: 1.0, c_damp: 1.0, c_in: 0.0, c_t1: 0.0, c_t2: 0.0,
            g: 0.0, c1ac: 0.0, c1b0: 0.0, g_dry: 0.0, g_wet: 0.0,
            s178: 0.0, s17c: 0.0, s180: 0.0, d_a: 0.0, d_b: 0.0,
            lf_a1: 0.0, lf_a2: 0.0, lf_b1: 0.0, lf_b2: 0.0,
            line: std::array::from_fn(|_| Vec::new()), len: [0; 12], pos: [0; 12],
            pre: Vec::new(), pre_len: 1, pre_p: 0, stored_room: 0,
            tl: [0; 7], tr: [0; 7],
        }
    }

    fn convert(&mut self) {
        let x = |k: usize| (self.raw[k] as f64 / REVERB1_MAXIMA[k] as f64).clamp(0.0, 1.0) as f32;
        let trunc = |v: f32| v as i32; // (int)(double)v
        self.low_cut = trunc(x(0) * 2981.0f32 + 19.0f32);
        self.high_cut = trunc(x(1) * 216.0f32 + 5.0f32);
        self.predelay_ms = self.raw[2];
        self.room = trunc(x(3) * 99.0f32 + 1.0f32);
        self.diffusion = trunc(x(4) * 100.0f32);
        self.colour = round_even((self.raw[5] as f32 * 0.100000001f32) as f64);
        self.decay = trunc(x(6) * 199.0f32 + 1.0f32);
        self.damping = trunc(x(7) * 216.0f32 + 5.0f32);
        self.dry = x(8);
        self.wet = x(9);
        self.dirty = true;
    }

    fn allocate(&mut self) {
        for k in 0..12 {
            self.pos[k] = 0;
            self.len[k] = (LINE_N[k] as i64 * self.fs as i64 / 20000) as i32;
            self.line[k] = vec![0.0; self.len[k].max(1) as usize];
        }
        self.pre_p = 0;
        self.pre_len = (250i64 * self.fs as i64 / 1000) as i32;
        self.pre = vec![0.0; self.pre_len.max(1) as usize];
        self.stored_room = 0;
        self.dirty = true;
    }

    pub fn flush(&mut self) {
        let fill = f32::from_bits(0x0da24260); // what the plugin's flush writes into every line
        for b in &mut self.line { b.fill(fill); }
        self.pre.fill(fill);
        self.s178 = 0.0;
        self.s17c = 0.0;
        self.s180 = 0.0;
        self.lf_a1 = 0.0;
        self.lf_a2 = 0.0;
        self.lf_b1 = 0.0;
        self.lf_b2 = 0.0;
        self.d_a = 0.0;
        self.d_b = 0.0;
    }

    fn update(&mut self) {
        let fs_f = self.fs as f32;
        let mut lc = self.low_cut as f32;
        if lc <= 19.0f32 {
            self.c_lc = 0.0;
        } else {
            if fs_f * 0.5f32 <= lc { lc = fs_f * 0.5f32; }
            let t = (lc as f64 * 3.141592653589793 / fs_f as f64).tan() as f32;
            self.c_lc = (t - 1.0f32) / (t + 1.0f32);
        }
        let one_pole = |f: i32, fs_f: f32| -> f32 {
            if 221.0f32 <= f as f32 { return 1.0; }
            let y = (2.0 - (f as f32 as f64 * 628.3185307179587 / fs_f as f64).cos()) as f32;
            let sq = (y as f64 * y as f64 - 1.0).sqrt();
            (1.0 - (y as f64 - sq)) as f32
        };
        self.c_hc = one_pole(self.high_cut, fs_f);
        self.pre_len = (self.predelay_ms as i64 * self.fs as i64 / 1000).max(1) as i32;
        if (self.pre.len() as i32) < self.pre_len {
            self.pre.resize(self.pre_len as usize, 0.0);
        }
        self.pre_p %= self.pre_len;
        let r = (self.fs as i64 * (self.room + 15) as i64 / 115) as i32;
        for k in 0..12 {
            self.len[k] = ((LINE_N[k] as i64 * r as i64 / 20000) as i32).max(1);
            if (self.line[k].len() as i32) < self.len[k] {
                self.line[k].resize(self.len[k] as usize, 0.0);
            }
            self.pos[k] %= self.len[k];
        }
        for k in 0..7 {
            self.tl[k] = (TAP_LN[k] as i64 * r as i64 / 20000) as i32;
            self.tr[k] = (TAP_RN[k] as i64 * r as i64 / 20000) as i32;
        }
        if self.room != self.stored_room {
            self.stored_room = self.room;
            for k in 0..12 {
                let len = self.len[k] as usize;
                self.line[k][..len].fill(0.0);
            }
        }
        let d = (self.diffusion as f64 / 100.0) as f32;
        let half = |a: usize, b: usize, len: &[i32; 12]| -> f32 {
            ((len[a] + len[b]) as f64 * 0.5 / fs_f as f64) as f32
        };
        let ln = (0.001f64).ln() as f32;
        if d == 0.0f32 {
            self.c_in = 0.0;
            self.c_t1 = 0.0;
            self.c_t2 = 0.0;
        } else {
            self.c_in = ((ln * half(0, 1, &self.len)) as f64 / (d as f64 * 0.07)).exp() as f32;
            self.c_t1 = ((ln * half(4, 8, &self.len)) as f64 / (d as f64 * 0.35)).exp() as f32;
            self.c_t2 = ((ln * half(6, 10, &self.len)) as f64 / (d as f64 * 0.51)).exp() as f32;
        }
        let sum = (self.len[5] + self.len[7] + self.len[9] + self.len[11]) as f32 / fs_f;
        let dec = self.decay as f32 * 0.100000001f32;
        let power025 = |v: f64| (0.25 * v.ln()).exp();
        self.g = power025((((ln * sum) / dec) as f64).exp()) as f32;
        const FACTORS: [f32; 5] = [0.200000003, 0.600000024, 1.0, 1.5, 3.0];
        let cf = if (0..=4).contains(&self.colour) { FACTORS[self.colour as usize] } else { 1.0f32 };
        let mut rho = (power025((((ln * sum) / (dec * cf)) as f64).exp()) as f32) / self.g;
        self.c1b0 = ((rho as f64 - 1.0) * 0.5) as f32;
        if rho as f64 > 1.0 { rho = 1.0; }
        let t = ((500.0f32 as f64 * 3.141592653589793 / fs_f as f64).tan()) as f32;
        self.c1ac = (t - rho) / (t + rho);
        self.c_damp = one_pole(self.damping, fs_f);
        self.g_dry = self.dry;
        self.g_wet = self.wet;
        self.dirty = false;
    }

    fn all_pass(line: &mut [f32], p: &mut i32, len: i32, x: f32, c: f32) -> f32 {
        let y = line[*p as usize] - c * x;
        line[*p as usize] = x + c * y;
        *p -= 1;
        if *p < 0 { *p = len - 1; }
        y
    }

    #[inline]
    fn tap(&self, k: usize, off: i32) -> f32 {
        let mut i = self.pos[k] + off;
        if self.len[k] <= i { i -= self.len[k]; }
        self.line[k][i as usize]
    }

    #[inline]
    fn dec_pos(pos: &mut i32, len: i32) {
        *pos -= 1;
        if *pos < 0 { *pos = len - 1; }
    }

    /// Creation, rate, state and FL's flush (C++ `Engine::prepare`).
    pub fn prepare(&mut self, sample_rate: i32, raw: [i32; 10]) {
        self.fs = sample_rate.max(1);
        self.raw = raw;
        self.allocate();
        self.convert();
        self.flush();
    }

    /// The buffers for that rate, ahead of prepare (C++ `Engine::reserve`; capacity-only there).
    pub fn reserve(&mut self, sample_rate: i32) {
        self.fs = sample_rate.max(1);
        self.allocate();
    }

    pub fn set(&mut self, raw: [i32; 10]) {
        if raw != self.raw {
            self.raw = raw;
            self.convert();
        }
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize) {
        if self.dirty { self.update(); }
        let hash_w = |c: f64| (self.g as f64 + (1.0 - self.g as f64) * c) as f32;
        let (w60, w25, w70, w50, w20) = (hash_w(0.6), hash_w(0.25), hash_w(0.7), hash_w(0.5), hash_w(0.2));
        for i in 0..n {
            let xl = left[i];
            let xr = right[i];
            self.s178 += ((((xl + xr) * 0.5f32) as f64 + 1e-30) as f32 - self.s178) * self.c_hc;
            self.s17c = (self.s178 - self.s17c) * self.c_lc + self.s180;
            self.s180 = self.s178;
            let a = if self.c_lc == 0.0 { self.s178 } else { (((self.s178 - self.s17c) as f64 * 0.5) + 1e-30) as f32 };
            let mut y = Self::all_pass(&mut self.line[0], &mut self.pos[0], self.len[0], a, self.c_in);
            y = Self::all_pass(&mut self.line[1], &mut self.pos[1], self.len[1], y, self.c_in);
            y = Self::all_pass(&mut self.line[2], &mut self.pos[2], self.len[2], y, self.c_in);
            y = Self::all_pass(&mut self.line[3], &mut self.pos[3], self.len[3], y, self.c_in);
            let z = self.pre[self.pre_p as usize];
            self.pre[self.pre_p as usize] = y;
            Self::dec_pos(&mut self.pre_p, self.pre_len);

            let mut u = self.line[11][self.pos[11] as usize] * self.g;
            self.lf_a2 = (u - self.lf_a2) * self.c1ac + self.lf_a1;
            self.lf_a1 = u;
            self.d_a += (((u + (u + self.lf_a2) * self.c1b0) + z) - self.d_a) * self.c_damp;
            let mut v = Self::all_pass(&mut self.line[4], &mut self.pos[4], self.len[4], self.d_a, self.c_t1);
            let r = self.line[5][self.pos[5] as usize];
            self.line[5][self.pos[5] as usize] = v;
            Self::dec_pos(&mut self.pos[5], self.len[5]);
            v = Self::all_pass(&mut self.line[6], &mut self.pos[6], self.len[6], r * self.g, self.c_t2);
            self.line[7][self.pos[7] as usize] = v;
            Self::dec_pos(&mut self.pos[7], self.len[7]);

            u = self.line[7][self.pos[7] as usize] * self.g;
            self.lf_b2 = (u - self.lf_b2) * self.c1ac + self.lf_b1;
            self.lf_b1 = u;
            self.d_b += (((u + (u + self.lf_b2) * self.c1b0) + z) - self.d_b) * self.c_damp;
            v = Self::all_pass(&mut self.line[8], &mut self.pos[8], self.len[8], self.d_b, self.c_t1);
            let r = self.line[9][self.pos[9] as usize];
            self.line[9][self.pos[9] as usize] = v;
            Self::dec_pos(&mut self.pos[9], self.len[9]);
            v = Self::all_pass(&mut self.line[10], &mut self.pos[10], self.len[10], r * self.g, self.c_t2);
            self.line[11][self.pos[11] as usize] = v;
            Self::dec_pos(&mut self.pos[11], self.len[11]);

            let tl = self.tl;
            let tr = self.tr;
            let sl = ((((self.tap(9, tl[0]) - self.tap(9, tl[1]) * w25) - self.tap(10, tl[2]) * w70) - self.tap(11, tl[3]) * w20)
                + self.tap(5, tl[4]) * w60 + self.tap(6, tl[5])) + self.tap(7, tl[6]) * w50;
            let sr = (((((self.tap(5, tr[0]) + self.tap(5, tr[1]) * w25) - self.tap(6, tr[2]) * w70) - self.tap(7, tr[3]) * w20)
                - self.tap(9, tr[4]) * w60) + self.tap(10, tr[5])) + self.tap(11, tr[6]) * w50;
            left[i] = xl * self.g_dry + sl * self.g_wet;
            right[i] = xr * self.g_dry + sr * self.g_wet;
        }
    }
}

/// Fruity Reeverb 1 host wrapper (C++ `Reeverb1Effect`): created at the first block with the current
/// rate, then flushed only through `reset`.
pub struct Reeverb1Effect {
    engine: Reverb1Engine,
    rate: i32,
    ready: bool,
}

impl Default for Reeverb1Effect {
    fn default() -> Self { Self::new() }
}

impl Reeverb1Effect {
    pub fn new() -> Self {
        Reeverb1Effect { engine: Reverb1Engine::new(), rate: 44100, ready: false }
    }
}

impl Effect for Reeverb1Effect {
    fn prepare(&mut self, sample_rate: f64) {
        self.rate = sample_rate.round() as i32;
        self.ready = false;
        self.engine.reserve(self.rate);
    }
    fn reset(&mut self) {
        if self.ready { self.engine.flush(); }
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, p: &EffectParams, _bpm: f64) {
        let raw = reverb1_from_params(p);
        if !self.ready {
            self.engine.prepare(self.rate, raw);
            self.ready = true;
        } else {
            self.engine.set(raw);
        }
        self.engine.process(left, right, n);
    }
    fn as_any(&self) -> &dyn Any { self }
    fn as_any_mut(&mut self) -> &mut dyn Any { self }
}


#[cfg(test)]
mod tests {
    use super::*;

    // C++ oracle: lynx::pocket::multiFxParamText (PocketMultiFx.cpp, liblynx_core.a)
    #[test]
    fn oracle_texts() {
        for (p, v, want) in [
            (0, 0.0, "Delay"), (0, 0.25, "Reverb"), (0, 0.5, "HP Filter"), (0, 1.0, "Vox"),
            (1, 0.333332986, "33"), (1, 0.5, "50"), (1, 1.0, "100"),
            (3, 0.0, "1/8"), (3, 0.5, "3/4"), (3, 1.0, "4 bars"),
            (5, 0.0, "Sine"), (5, 0.5, "Saw"), (5, 1.0, "Square"),
            (7, 0.618034005, "61"),
        ] {
            assert_eq!(param_text(p, v), want, "param {p} at {v}");
        }
        assert_eq!(axis_name(0, false), "Feedback");
        assert_eq!(axis_name(0, true), "Filter");
        assert_eq!(axis_name(7, false), "Vowel");
        assert_eq!(axis_name(7, true), "Size");
        assert_eq!(axis_name(9, false), "Vowel");
    }

    // Laws from PocketMultiFx.cpp, with the FlmImport188hTests oracle values.
    #[test]
    fn kind_routing_and_set_params() {
        let types: Vec<i32> = (0..8).map(kind_to_type).collect();
        assert_eq!(types, [TYPE_DELAY, TYPE_REVERB, TYPE_LOW_PASS, TYPE_HIGH_PASS, TYPE_FLANGER, TYPE_PHASER, TYPE_PANNER, TYPE_VOX]);
        assert_eq!(kind_to_type(99), TYPE_VOX);

        let p = set_params(&[0.0, 0.7, 0.5, 0.61, 0.0, 0.0]);
        assert_eq!(p.kind, 0);
        assert_eq!(p.x, 0.7);
        assert_eq!(p.rate_beats, 1.0); // p[3] = 0.61 → index 5 = "beat"
        assert_eq!(p.amount, 0.0);
        assert_eq!(p.shape, 0);

        let p = set_params(&[1.0, 1.4, -0.2, 0.0, 0.5, 1.0]);
        assert_eq!((p.kind, p.x, p.y, p.rate_beats, p.amount, p.shape), (7, 1.0, 0.0, 0.125, 0.25, 2));

        let p = set_params(&[]);
        assert_eq!((p.kind, p.x, p.y, p.rate_beats), (0, 0.5, 0.5, 0.125)); // member defaults
    }

    #[test]
    fn lfo_step_shapes() {
        // sine: reads then advances
        let (v, ph) = lfo_step(0, 0.25, 0.01, 0.5);
        assert!((v - 0.5).abs() < 1e-6 && (ph - 0.26).abs() < 1e-12);
        // saw: advances then reads 1 − 2·phase
        let (v, ph) = lfo_step(1, 0.25, 0.01, 1.0);
        assert!((v - (1.0 - 2.0 * 0.26) as f32).abs() < 1e-6 && (ph - 0.26).abs() < 1e-12);
        // square: sign by phase > ½, then advances (wraps)
        let (v, ph) = lfo_step(2, 0.99, 0.02, 0.25);
        assert_eq!(v, -0.25);
        assert!((ph - 0.01).abs() < 1e-12);
        assert_eq!(lfo_step(3, 0.5, 0.0, 1.0).0, 1.0); // shape 3 takes the square branch too
        assert!((fade_level(0.0, 1.0) - 0.005).abs() < 1e-9);
    }

    #[test]
    fn delay_laws_match_the_oracle() {
        // FlmImport188h: rate 1 beat doubled = 1 s at 120 BPM, delay line
        // 72000 at 48 kHz → tap 23999; X 0.7 → feedback/echo 0.49; Y 0.5 open.
        assert_eq!(delay_buffer_len(48000.0), 72000);
        assert_eq!(delay_tap(1.0, delay_buffer_len(48000.0)), (23999, 23999));
        let (fb, clp, chp) = delay_coeffs(0.7, 0.5);
        assert!((fb - 0.49).abs() < 1e-7 && (clp - 1.0).abs() < 1e-7 && chp == 0.0);
        let (fb, clp, chp) = delay_coeffs(0.5, 1.0);
        assert!((fb - 0.25).abs() < 1e-7 && (clp - 1.0).abs() < 1e-7 && (chp - 0.45).abs() < 1e-7);
        let (fb, clp, chp) = delay_coeffs(0.0, 0.0);
        assert_eq!((fb, clp, chp), (0.0, 0.01, 0.0));
        // a long period halves until it fits 1 s: 4 s → d = 4/3 halved to 2/3
        assert_eq!(delay_tap(4.0, 72000).0, (71999.0 * (4.0 * 0.33333334) / 2.0) as i32);
    }

    #[test]
    fn reverb_plate_params_law() {
        // X = 1, Y = 0.5 (the oracle run): decay 0.75 → control 150, damping
        // 0.25 → 59, wet tenths −87 → plate wet 79.
        let st = reverb_plate_params(1.0, 0.5);
        assert_eq!(st, [317, 221, 0, 100, 100, 150, 59, 100, 500, 0, 0, 0, 79, 684, 0]);
        let st = reverb_plate_params(0.0, 0.0);
        assert_eq!(st[5], 1); // decay control at its floor
        assert_eq!(st[6], 5);
    }

    #[test]
    fn filter_flanger_phaser_laws() {
        // LP at v = 0.5: 2^10.14 Hz, Q = 1.5; DC gain per biquad
        // (1 + s/Q)/(1 + s/2Q) (the oracle's dc law, to the fourth power).
        let hz = filter_hz(0.5, false) as f64;
        assert!((hz - 1128.3508).abs() < 0.01);
        assert_eq!(filter_q(0.5), 1.5);
        let (b0, a1, a2) = biquad(hz, 1.5, 48000.0, false);
        let s = (6.283185307179586 * hz / 48000.0).sin();
        let dc = (((1.0 + s / 1.5) / (1.0 + s / 3.0)).powi(4));
        let ours = (b0 as f64 * 4.0 / (1.0 + a1 as f64 + a2 as f64)).powi(4);
        assert!((ours - dc).abs() < 1e-3, "{ours} vs {dc}");

        assert!((flanger_feedback(1.0) + 0.96).abs() < 1e-7);
        assert_eq!(flanger_dd(0.0), 1.0);
        assert_eq!(flanger_dd(1.0), 0.0);
        assert_eq!(flanger_dd(2.0), 1.0); // (−1)⁴, capped
        assert_eq!(flanger_dd(f32::NAN), 0.0);

        // Phaser at X = 0: p sits at lo (50 Hz·h), k = (1−p)/(1+p); g at Y = 0.5.
        let (k, g) = phaser_coeffs(0.0, 0.5, 0.0, 48000.0);
        let p = (0.5f64 / 48000.0 * 100.0) as f32;
        assert!((k - (1.0 - p) / (1.0 + p)).abs() < 1e-7);
        assert!((g - 0.6560443).abs() < 1e-5);
        assert_eq!(phaser_coeffs(1.0, 0.0, 10.0, 48000.0).0, (1.0 - 0.499) / (1.0 + 0.499)); // clamped sweep
    }

    // Engine tests from FlmImport188hTests.inc (flm188h_pocket_multifx) and
    // FlmImport189hTests.inc (tick chunks), one process call at 48 kHz / 120 BPM.
    fn run_multifx(values: [f32; 6], l: Vec<f32>, r: Vec<f32>) -> (Vec<f32>, Vec<f32>) {
        let mut fx = MultiFx::new();
        fx.prepare(48000.0);
        let mut p: EffectParams = [0.0; 192];
        p[..6].copy_from_slice(&values);
        let (mut l, mut r) = (l, r);
        let n = l.len();
        fx.process(&mut l, &mut r, n, &p, 120.0);
        (l, r)
    }
    fn near(a: f32, b: f64, tol: f64) -> bool { (a as f64 - b).abs() <= tol }

    #[test]
    fn engine_delay_law_188h() {
        // Delay (kind 0), rate 1 beat doubled: tap 23999, X 0.7 -> echo 0.49 at 24000
        let n = 50000;
        let mut l = vec![0.0; n];
        let mut r = vec![0.0; n];
        l[0] = 1.0; r[0] = 1.0;
        let (l, r) = run_multifx([0.0, 0.7, 0.5, 0.61, 0.0, 0.0], l, r);
        assert_eq!(l[0], 1.0);
        assert!(l[23999].abs() < 1e-7, "{}", l[23999]);
        assert!(near(l[24000], 0.49, 1e-5) && near(r[24000], 0.49, 1e-5));
        assert!(near(l[48000], 0.49 * 0.49, 1e-5));
    }

    #[test]
    fn engine_lp_filter_dc_188h() {
        let n = 40000;
        let (l, _r) = run_multifx([2.0 / 7.0 + 1e-4, 0.5, 0.5, 0.61, 0.0, 0.0], vec![0.5; n], vec![0.5; n]);
        let hz = (2.0f64).powf(8.28 * 0.5 + 6.0);
        let q = 1.5f64;
        let s = (6.283185307179586 * hz / 48000.0).sin();
        let dc = ((1.0 + s / q) / (1.0 + s / (2.0 * q))).powi(4);
        assert!(near(*l.last().unwrap(), 0.5 * dc, 1e-3), "{} vs {}", l.last().unwrap(), 0.5 * dc);
    }

    #[test]
    fn engine_panner_centre_188h() {
        let mut l = vec![0.0; 64];
        let mut r = vec![0.0; 64];
        l[0] = 1.0; r[0] = -1.0;
        let (l, r) = run_multifx([6.0 / 7.0 + 1e-4, 0.5, 0.5, 0.61, 0.0, 0.0], l, r);
        assert!(l[0].abs() < 1e-7);
        assert!(near(l[1], 1.0, 1e-6) && near(r[1], -1.0, 1e-6));
    }

    #[test]
    fn engine_reverb_tail_188h() {
        let n = 24000;
        let mut l = vec![0.0; n];
        let mut r = vec![0.0; n];
        l[0] = 1.0; r[0] = 1.0;
        let (l, _r) = run_multifx([1.0 / 7.0 + 1e-4, 1.0, 0.5, 0.61, 0.0, 0.0], l, r);
        assert!(near(l[0], 1.0, 0.05), "{}", l[0]);
        let tail: f64 = l[4800..].iter().map(|v| (*v as f64).abs()).sum();
        assert!(tail > 1.0, "tail {tail}");
    }

    #[test]
    fn engine_all_kinds_finite_188h() {
        for k in 0..8 {
            let n = 9600;
            let l: Vec<f32> = (0..n).map(|i| 0.3 * (0.03 * i as f64).sin() as f32).collect();
            let r: Vec<f32> = (0..n).map(|i| 0.3 * (0.017 * i as f64).cos() as f32).collect();
            let (l, r) = run_multifx([k as f32 / 7.0 + 1e-4, 0.8, 0.7, 0.3, 0.5, 0.0], l, r);
            assert!(l.iter().chain(&r).all(|v| v.is_finite() && v.abs() < 10.0), "kind {k}");
        }
    }

    fn square_hp(block: usize) -> Vec<f32> {
        let mut fx = MultiFx::new();
        fx.prepare(48000.0);
        let mut p: EffectParams = [0.0; 192];
        p[0] = 3.0 / 7.0 + 1e-4;
        p[1] = 0.5; p[2] = 0.5; p[3] = 0.61; p[4] = 1.0; p[5] = 1.0;
        let n = 30000usize;
        let mut l: Vec<f32> = (0..n).map(|i| 0.5 * (6.283185307179586 * 1000.0 * i as f64 / 48000.0).sin() as f32).collect();
        let mut r = l.clone();
        let mut at = 0usize;
        while at < n {
            let m = (if block > 0 { block } else { 250 }).min(n - at);
            fx.set_song_position(at as f64 * 0.04);
            fx.process(&mut l[at..at + m], &mut r[at..at + m], m, &p, 120.0);
            at += m;
        }
        l
    }
    fn peak(x: &[f32], from: usize, to: usize) -> f32 {
        x[from..to].iter().map(|v| v.abs()).fold(0.0f32, f32::max)
    }

    #[test]
    fn engine_tick_chunks_189h() {
        let ticks = square_hp(0);
        assert!(peak(&ticks, 2000, 12250) < 1e-3, "{}", peak(&ticks, 2000, 12250));
        assert!(peak(&ticks, 12300, 24000) > 0.4);
        assert!(peak(&ticks, 24300, 30000) < 1e-3);
        for block in [64usize, 100, 256, 1000, 4096] {
            assert_eq!(square_hp(block), ticks, "block {block}");
        }
    }

    // Fruity Reeverb 1 (Reeverb2.cpp `reeverb1`): conversion laws from the C++ formulas,
    // RA_rodada49 §6 defaults, and hand-derived engine behaviour (no C++ audio test exists).
    #[test]
    fn reverb1_from_params_law() {
        let p: EffectParams = [0.5; 192];
        assert_eq!(reverb1_from_params(&p), [32768, 32768, 125, 32768, 32768, 20, 32768, 32768, 32768, 32768]);
        let mut p: EffectParams = [0.0; 192];
        p[0] = -1.0;
        p[2] = 2.0;
        let raw = reverb1_from_params(&p);
        assert_eq!(raw[0], 0);
        assert_eq!(raw[2], 250);
    }

    #[test]
    fn reverb1_convert_defaults() {
        // REA_rodada49 §6 defaults: 1250, 10800, 0, 26000, 65536, 20, 4700, 10800, 65536, 13120
        let mut e = Reverb1Engine::new();
        e.prepare(44100, [1250, 10800, 0, 26000, 65536, 20, 4700, 10800, 65536, 13120]);
        assert_eq!(e.low_cut, 75);
        assert_eq!(e.high_cut, 40);
        assert_eq!(e.predelay_ms, 0);
        assert_eq!(e.room, 40);
        assert_eq!(e.diffusion, 100);
        assert_eq!(e.colour, 2);
        assert_eq!(e.decay, 15);
        assert_eq!(e.damping, 40);
        assert_eq!(e.dry, 1.0);
        assert!(near(e.wet, 0.2001953125, 1e-9));
    }

    fn state_i32s(vals: &[i32]) -> Vec<u8> {
        let mut v = Vec::new();
        for x in vals { v.extend_from_slice(&x.to_le_bytes()); }
        v
    }

    #[test]
    fn reverb1_from_fl_law() {
        let mut vals = vec![1i32];
        vals.extend_from_slice(&[1250, 10800, 0, 26000, 65536, 20, 4700, 10800, 65536, 13120]);
        let p = reverb1_from_fl(&state_i32s(&vals)).unwrap();
        assert!(near(p[3], 26000.0 / 65536.0, 1e-7));
        assert!(near(p[8], 1.0, 1e-9));
        assert!(near(p[9], 13120.0 / 65536.0, 1e-7));
        let mut bad = vals.clone();
        bad[0] = 2;
        assert!(reverb1_from_fl(&state_i32s(&bad)).is_none());
        assert!(reverb1_from_fl(&[0u8; 43]).is_none());
    }

    #[test]
    fn reverb2_from_fl_laws() {
        // version 10001: 15 controls + tempo/mid-side bytes
        let mut vals = vec![10001i32];
        vals.extend_from_slice(&[75, 40, 0, 50, 100, 15, 40, 100, 500, 0, 128, 64, 64, 684, 0]);
        let mut st = state_i32s(&vals);
        st.extend_from_slice(&[1, 0]);
        let p = reverb2_from_fl(&st).unwrap();
        assert!(near(p[15], 1.0, 1e-9));
        assert!(near(p[16], 0.0, 1e-9));
        // version 10000: 13 controls, defaults 684/0 for the last two
        let mut vals = vec![10000i32];
        vals.extend_from_slice(&[75, 40, 0, 50, 100, 15, 40, 100, 500, 0, 128, 64, 64]);
        let mut st = state_i32s(&vals);
        st.extend_from_slice(&[0, 1]);
        let p = reverb2_from_fl(&st).unwrap();
        assert!(near(p[15], 0.0, 1e-9));
        assert!(near(p[16], 1.0, 1e-9));
        assert!(near(p[13], 684.0 / 2048.0, 1e-7));
        // unversioned 0x35-byte state: 13 controls at offset 0, no option bytes
        let mut vals = vec![75i32, 40, 0, 50, 100, 15, 40, 100, 500, 0, 128, 64, 64];
        let mut st = state_i32s(&vals);
        st.push(0);
        assert_eq!(st.len(), 53);
        let p = reverb2_from_fl(&st).unwrap();
        assert!(near(p[15], 0.0, 1e-9));
        assert!(near(p[13], 684.0 / 2048.0, 1e-7));
        vals[0] = 10002;
        assert!(reverb2_from_fl(&state_i32s(&vals)).is_none());
        assert!(reverb2_from_fl(&[0u8; 3]).is_none());
    }

    fn run_reverb1(params: &EffectParams, l: Vec<f32>, r: Vec<f32>, fs: f64) -> (Vec<f32>, Vec<f32>) {
        let mut fx = Reeverb1Effect::new();
        fx.prepare(fs);
        let (mut l, mut r) = (l, r);
        let n = l.len();
        fx.process(&mut l, &mut r, n, params, 120.0);
        (l, r)
    }
    fn reverb1_params(dry: f32, wet: f32, predelay01: f32) -> EffectParams {
        let mut p: EffectParams = [0.0; 192];
        p[1] = 0.165; // high cut ~40 (off would be 1.0)
        p[2] = predelay01;
        p[3] = 0.397; // room ~40
        p[4] = 1.0; // diffusion 100
        p[5] = 0.5; // colour raw 20 -> factor 1
        p[6] = 0.072; // decay ~15 (1.5 s)
        p[7] = 0.165;
        p[8] = dry;
        p[9] = wet;
        p
    }

    #[test]
    fn reverb1_dry_only_is_exact_passthrough() {
        let n = 8192;
        let l: Vec<f32> = (0..n).map(|i| 0.4 * (0.11 * i as f64).sin() as f32).collect();
        let r: Vec<f32> = (0..n).map(|i| 0.4 * (0.07 * i as f64).cos() as f32).collect();
        let (ol, orr) = run_reverb1(&reverb1_params(1.0, 0.0, 0.0), l.clone(), r.clone(), 44100.0);
        assert_eq!(ol, l);
        assert_eq!(orr, r);
    }

    #[test]
    fn reverb1_silence_stays_silent() {
        let n = 16384;
        let (l, r) = run_reverb1(&reverb1_params(1.0, 1.0, 0.0), vec![0.0; n], vec![0.0; n], 44100.0);
        let peak = l.iter().chain(&r).map(|v| v.abs()).fold(0.0f32, f32::max);
        assert!(peak < 1e-20, "peak {peak}");
    }

    #[test]
    fn reverb1_impulse_tail_and_predelay() {
        let fs = 48000.0;
        let n = 48000usize;
        let mut l = vec![0.0; n];
        let mut r = vec![0.0; n];
        l[0] = 1.0;
        r[0] = 1.0;
        let (l, _r) = run_reverb1(&reverb1_params(0.0, 1.0, 0.4), l, r, fs); // 100 ms predelay
        let early = peak(&l, 0, 4000);
        assert!(early < 1e-20, "early {early}");
        let tail: f64 = l[6000..].iter().map(|v| (*v as f64).abs()).sum();
        assert!(tail > 0.1, "tail {tail}");
        assert!(l.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn reverb1_extremes_finite() {
        for fs in [22050.0, 44100.0, 96000.0] {
            for (dry, wet) in [(0.0f32, 0.0f32), (1.0, 1.0), (0.0, 1.0)] {
                let n = 8192usize;
                let l: Vec<f32> = (0..n).map(|i| 0.5 * (0.13 * i as f64).sin() as f32).collect();
                let r: Vec<f32> = (0..n).map(|i| 0.5 * (0.09 * i as f64).cos() as f32).collect();
                let (l, r) = run_reverb1(&reverb1_params(dry, wet, 0.0), l, r, fs);
                assert!(l.iter().chain(&r).all(|v| v.is_finite()), "fs {fs} dry {dry} wet {wet}");
            }
        }
    }

    // Reeverb 2 direct law: Parity190lfVerbTests.inc (parity190lf_reeverb2_direct_law_is_hidden_and_exact)
    fn direct_law_params(direct: f32) -> EffectParams {
        let mut s = Reverb2Settings::default();
        s.p[10] = 0;
        s.p[11] = 0;
        s.p[12] = 0;
        let mut p: EffectParams = [0.0; 192];
        reverb2_to_params(&s, &mut p);
        p[REVERB2_DIRECT_LAW] = direct;
        p[REVERB2_DIRECT_LAW + 1] = 0.88;
        p[REVERB2_DIRECT_LAW + 2] = 0.075;
        p[REVERB2_DIRECT_LAW + 3] = 0.7;
        p
    }
    fn impulse_reverb2(p: &EffectParams, n: usize) -> (Vec<f32>, Vec<f32>) {
        let mut fx = Reverb2Effect::new();
        fx.prepare(48000.0);
        let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
        l[0] = 1.0;
        let mut off = 0usize;
        while off < n {
            let m = (n - off).min(256);
            fx.process(&mut l[off..off + m], &mut r[off..off + m], m, p, 120.0);
            off += m;
        }
        (l, r)
    }

    #[test]
    fn reverb2_direct_law_exact_190lf() {
        let (h, right) = impulse_reverb2(&direct_law_params(1.0), 4096);
        assert!(near(h[0], 0.88, 1e-5), "{}", h[0]);
        assert!(near(h[1], -0.075, 1e-5), "{}", h[1]);
        assert!(near(h[3], -0.075 * 0.49, 1e-5), "{}", h[3]);
        assert!(right[0].abs() < 1e-9);
    }

    #[test]
    fn reverb2_direct_off_and_reset() {
        // gains all zero and the direct law off: silence out
        let (h, r) = impulse_reverb2(&direct_law_params(0.0), 512);
        assert!(h.iter().chain(&r).all(|v| *v == 0.0));
        // reset clears the direct-path state: a second impulse repeats the first response
        let p = direct_law_params(1.0);
        let mut fx = Reverb2Effect::new();
        fx.prepare(48000.0);
        let run = |fx: &mut Reverb2Effect| -> Vec<f32> {
            let (mut l, mut r) = (vec![0.0; 256], vec![0.0; 256]);
            l[0] = 1.0;
            fx.process(&mut l, &mut r, 256, &p, 120.0);
            l
        };
        let first = run(&mut fx);
        fx.reset();
        assert_eq!(run(&mut fx), first);
    }

    #[test]
    fn panner_and_vox_laws() {
        // Centre: one-sample delay on both sides (the oracle panner run).
        assert_eq!(pan_buffer_len(48000.0), 96);
        assert_eq!(pan_delays(96, 0.5), (1.0, 1.0));
        assert_eq!(pan_gains(0.5), (0.0, 0.0));
        assert_eq!(pan_gains(1.0), (0.0, 1.0));
        assert_eq!(pan_gains(0.25), (0.5, 0.0));
        assert!((pan_dist(0.25) - 0.5).abs() < 1e-7);

        // Vox at v = 0, size 1: the first vowel verbatim, gain 1.
        let (hz, g) = vox_formants(0.0, 0.5);
        assert_eq!(hz, VOWELS[0]);
        assert_eq!(g, 1.0);
        // v = 1 wraps to segment 0 with fr = 0 (e = 3 → seg 0).
        assert_eq!(vox_formants(1.0, 0.5).0, VOWELS[0]);
        // halfway through the pad: segment 1, fr = 0.5, blending vowel 1 → 2;
        // the size scale at Y = 1 is 2^0.85.
        let (hz, g) = vox_formants(0.5, 1.0);
        let scale = (2.0f32).powf(0.85);
        assert!((hz[0] - (700.0 * 0.5 + 250.0 * 0.5) * scale).abs() < 1e-3);
        assert!((hz[1] - (1250.0 * 0.5 + 2500.0 * 0.5) * scale).abs() < 1e-3);
        assert_eq!(g, 0.875); // segment 1

        let (b0, a1, a2) = vox_biquad(250.0, 48000.0);
        assert!(b0 > 0.0 && a1.abs() < 2.0 && a2.abs() < 1.0);
    }
}

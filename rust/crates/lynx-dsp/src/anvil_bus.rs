//! Port of `src/core/AnvilBus.h` and the Anvil Bus `Effect` wrapper of `core/AnvilSuite.inc`.
//!
//! Anvil Bus (round 190fk): LYNX's drum-bus processor - one device that colours, drives,
//! shapes and glues a drum group. Clean-room: every law comes from LYNX's own measurements
//! of Live 12.4's output on test signals; nothing of Live's code or content is used.
//!
//! Signal flow (one stereo path, every stage per channel):
//!   Trim -> Comp -> colour pre-emphasis -> Drive (the type's curve, 4x oversampled) ->
//!   Damp -> colour / type / Crunch EQ and Boom's resonant peak -> Transients -> Output ->
//!   Dry/Wet against the raw input (delayed by the oversampler's latency).
//!
//! The magnitude-matched sections come from `facet_eq` (the FacetEq slice this engine uses).

use std::any::Any;
use std::sync::atomic::{AtomicU32, Ordering};

use crate::biquad::Biquad;
use crate::effects::{Effect, EffectInfo, EffectParamInfo, EffectParams, MAX_EFFECT_PARAMS};
use crate::facet_eq::{self, Section, MAX_SECTIONS};
use crate::mixsuite::Meters;
use crate::oversampler::Oversampler;
use crate::strike_shaper::{self, Shaper};

const PI: f64 = 3.141592653589793;

/// The parameter indices (`anvil::Param`).
pub mod param {
    pub const DRIVE: usize = 0;
    pub const DRIVE_TYPE: usize = 1;
    pub const CRUNCH: usize = 2;
    pub const DAMP: usize = 3;
    pub const TRANSIENTS: usize = 4;
    pub const BOOM: usize = 5;
    pub const BOOM_FREQ: usize = 6;
    pub const BOOM_DECAY: usize = 7;
    pub const COMP: usize = 8;
    pub const TRIM: usize = 9;
    pub const OUTPUT: usize = 10;
    pub const DRY_WET: usize = 11;
    pub const COUNT: usize = 12;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Type {
    Soft = 0,
    Medium = 1,
    Hard = 2,
}

impl Type {
    pub fn index(self) -> usize {
        self as usize
    }
}

// ---- the knob laws (all parameters 0..1) ------------------------------------------------

pub fn type_of(v: f32) -> Type {
    match ((v.clamp(0.0, 1.0) * 2.0).round() as i32).clamp(0, 2) {
        0 => Type::Soft,
        1 => Type::Medium,
        _ => Type::Hard,
    }
}

pub fn type_value(t: Type) -> f32 {
    t.index() as f32 * 0.5
}

pub fn type_name(t: Type) -> &'static str {
    ["Soft", "Medium", "Hard"][t.index()]
}

/// 500 Hz ... 20 kHz (log).
pub fn damp_hz(v: f32) -> f64 {
    500.0 * 40.0f64.powf(v.clamp(0.0, 1.0) as f64)
}

pub fn damp_value(hz: f64) -> f32 {
    ((hz.max(1.0) / 500.0).ln() / 40.0f64.ln()).clamp(0.0, 1.0) as f32
}

/// -1 ... +1.
pub fn transients_amount(v: f32) -> f64 {
    (v as f64 * 2.0 - 1.0).clamp(-1.0, 1.0)
}

pub fn transients_value(t: f64) -> f32 {
    ((t + 1.0) * 0.5).clamp(0.0, 1.0) as f32
}

/// 30 ... 90 Hz.
pub fn boom_hz(v: f32) -> f64 {
    30.0 + 60.0 * v.clamp(0.0, 1.0) as f64
}

pub fn boom_hz_value(hz: f64) -> f32 {
    ((hz - 30.0) / 60.0).clamp(0.0, 1.0) as f32
}

/// Trim -70 ... 0 dB, finer near 0 dB (0.5 = -17.5 dB).
pub fn trim_db(v: f32) -> f64 {
    let u = 1.0 - v.clamp(0.0, 1.0) as f64;
    -70.0 * u * u
}

pub fn trim_value(db: f64) -> f32 {
    (1.0 - ((-db).clamp(0.0, 70.0) / 70.0).sqrt()).clamp(0.0, 1.0) as f32
}

/// Output -40 ... +12 dB, linear in dB (0 dB at 40 / 52).
pub fn output_db(v: f32) -> f64 {
    -40.0 + 52.0 * v.clamp(0.0, 1.0) as f64
}

pub fn output_value(db: f64) -> f32 {
    ((db + 40.0) / 52.0).clamp(0.0, 1.0) as f32
}

pub fn on(v: f32) -> bool {
    v >= 0.5
}

// ---- the measured / fitted laws ---------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bell {
    pub hz: f64,
    pub db: f64,
    pub q: f64,
}

pub const AMOUNT_KNOTS: usize = 5;
pub const DRIVE_AMOUNTS: [f64; AMOUNT_KNOTS] = [0.0, 0.25, 0.5, 0.75, 1.0];
/// the drive per type (Soft, Medium, Hard) and amount: the small-signal gain into the curve, dB
pub const DRIVE_DB_TABLE: [[f64; AMOUNT_KNOTS]; 3] = [
    [1.97, 3.92, 8.91, 10.16, 11.52],
    [1.97, 5.73, 9.48, 13.23, 16.98],
    [1.97, 5.94, 7.75, 10.99, 14.23],
];

/// Every constant the engine runs on, in one place (the defaults are the fitted values).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tuning {
    pub pre: Bell,
    pub low: Bell,
    pub high: Bell,
    pub dip: Bell,
    pub colour_gain_db: f64,
    pub colour_at_1khz_db: f64,
    pub stage_out_db: f64,
    pub type_eq_db: [f64; 3],
    pub type_eq_hz: [f64; 3],
    pub type_eq_q: [f64; 3],
    pub curve_m: [[f64; AMOUNT_KNOTS]; 3],
    pub curve_k: [[f64; AMOUNT_KNOTS]; 3],
    pub type_eq_exp: [f64; 3],
    pub drive_db: [[f64; AMOUNT_KNOTS]; 3],
    pub crunch_k: f64,
    pub crunch_low_hz: f64,
    pub crunch_low_q: f64,
    pub crunch_high_hz: f64,
    pub crunch_high_q: f64,
    pub crunch_grit: f64,
    pub crunch_pre: i32,
    pub crunch_drive_db: f64,
    pub boom_bell_db02: f64,
    pub boom_bell_db10: f64,
    pub boom_bell_q02: f64,
    pub boom_bell_q10: f64,
    pub boom_cut_q02: f64,
    pub boom_cut_q10: f64,
    pub boom_cut_at02: f64,
    pub boom_cut_at10: f64,
    pub boom_bell_db00: f64,
    pub boom_bell_q00: f64,
    pub boom_cut_q00: f64,
    pub boom_cut_at00: f64,
    pub boom_bell_db05: f64,
    pub boom_bell_q05: f64,
    pub boom_cut_q05: f64,
    pub boom_cut_at05: f64,
    pub boom_cut_amt_exp: f64,
    pub boom_gs25: f64,
    pub boom_gs100: f64,
    pub boom_qs25: f64,
    pub boom_qs100: f64,
    pub damp_kind: i32,
    pub damp_scale: f64,
    pub comp_threshold_db: f64,
    pub comp_ratio: f64,
    pub comp_knee_db: f64,
    pub comp_attack_ms: f64,
    pub comp_release_ms: f64,
    pub comp_makeup_db: f64,
    pub comp_pre: i32,
    pub t_attack_pos: f64,
    pub t_sustain_pos: f64,
    pub t_attack_neg: f64,
    pub t_sustain_neg: f64,
    pub t_split_hz: f64,
    pub t_level_pos: f64,
    pub t_level_neg: f64,
    pub low_cut_hz: f64,
    pub ceiling: f64,
    pub ceiling_knee: f64,
}

impl Default for Tuning {
    fn default() -> Self {
        Self {
            pre: Bell { hz: 100.0, db: 2.5, q: 0.8 },
            low: Bell { hz: 96.1, db: 11.03, q: 0.288 },
            high: Bell { hz: 4578.3, db: 8.14, q: 0.262 },
            dip: Bell { hz: 89.0, db: -6.37, q: 0.711 },
            colour_gain_db: -2.63,
            colour_at_1khz_db: 2.17,
            stage_out_db: -0.04,
            type_eq_db: [-4.196, -16.41, 13.98],
            type_eq_hz: [37.21, 180.6, 119.5],
            type_eq_q: [2.229, 0.8927, 0.9781],
            curve_m: [
                [0.0, 0.1911, 0.28, 0.8045, 0.82],
                [0.0, 0.40, 0.18, 0.14605, 0.1121],
                [0.0, 0.1740, 0.0587, 0.06655, 0.0744],
            ],
            curve_k: [
                [1.0, 1.5246, 1.40, 1.1705, 1.12],
                [1.0, 1.26, 1.36, 1.26805, 1.1761],
                [1.0, 1.4394, 1.491, 1.3283, 1.1656],
            ],
            type_eq_exp: [8.0, 8.0, 1.0],
            drive_db: DRIVE_DB_TABLE,
            crunch_k: 2.14,
            crunch_low_hz: 95.2,
            crunch_low_q: 0.743,
            crunch_high_hz: 9041.0,
            crunch_high_q: 0.826,
            crunch_grit: 0.0,
            crunch_pre: 0,
            crunch_drive_db: 0.0,
            boom_bell_db02: 13.75,
            boom_bell_db10: 18.65,
            boom_bell_q02: 3.32,
            boom_bell_q10: 2.18,
            boom_cut_q02: 0.581,
            boom_cut_q10: 0.476,
            boom_cut_at02: 1.470,
            boom_cut_at10: 0.816,
            boom_bell_db00: 14.055,
            boom_bell_q00: 2.807,
            boom_cut_q00: 0.5143,
            boom_cut_at00: 1.659,
            boom_bell_db05: 17.582,
            boom_bell_q05: 2.384,
            boom_cut_q05: 0.4297,
            boom_cut_at05: 1.191,
            boom_cut_amt_exp: 1.0,
            boom_gs25: 0.1145,
            boom_gs100: 5.502,
            boom_qs25: 0.6161,
            boom_qs100: 2.138,
            damp_kind: 1,
            damp_scale: 1.0604,
            comp_threshold_db: -19.70,
            comp_ratio: 2.903,
            comp_knee_db: 5.353,
            comp_attack_ms: 1.498,
            comp_release_ms: 283.8,
            comp_makeup_db: 11.11,
            comp_pre: 1,
            t_attack_pos: 22.96,
            t_sustain_pos: 17.18,
            t_attack_neg: 15.49,
            t_sustain_neg: -15.47,
            t_split_hz: 330.5,
            t_level_pos: 0.80,
            t_level_neg: -0.633,
            low_cut_hz: 0.0,
            ceiling: 0.0,
            ceiling_knee: 0.7,
        }
    }
}

/// A value of a per-amount table (0, 25, 50, 75, 100 %), piecewise linear in the amount.
pub fn by_amount(ys: &[f64], amount: f64) -> f64 {
    let x = amount.clamp(0.0, 1.0);
    for i in 1..AMOUNT_KNOTS {
        if x <= DRIVE_AMOUNTS[i] {
            return ys[i - 1] + (ys[i] - ys[i - 1]) * (x - DRIVE_AMOUNTS[i - 1]) / (DRIVE_AMOUNTS[i] - DRIVE_AMOUNTS[i - 1]);
        }
    }
    ys[AMOUNT_KNOTS - 1]
}

/// The curve's small-signal drive gain (dB) for a type and amount.
pub fn drive_gain_db(t: Type, amount: f64) -> f64 {
    by_amount(&DRIVE_DB_TABLE[t.index()], amount)
}

/// Crunch's lift of its band, dB.
pub fn crunch_db(t: &Tuning, amount: f64) -> f64 {
    20.0 * (1.0 + t.crunch_k * amount.clamp(0.0, 1.0)).log10()
}

/// Boom's bands for an amount, frequency and decay.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoomBands {
    pub hz: f64,
    pub bell_db: f64,
    pub bell_q: f64,
    pub cut_hz: f64,
    pub cut_q: f64,
}

impl Default for BoomBands {
    fn default() -> Self {
        Self { hz: 50.0, bell_db: 0.0, bell_q: 2.0, cut_hz: 10.0, cut_q: 0.5 }
    }
}

/// A value at decay 0 / 0.2 / 0.5 / 1.0, piecewise linear in the decay.
pub fn by_decay(d0: f64, d02: f64, d05: f64, d10: f64, decay: f64) -> f64 {
    let d = decay.clamp(0.0, 1.0);
    if d <= 0.2 {
        return d0 + (d02 - d0) * d / 0.2;
    }
    if d <= 0.5 {
        return d02 + (d05 - d02) * (d - 0.2) / 0.3;
    }
    d05 + (d10 - d05) * (d - 0.5) / 0.5
}

pub fn boom_bands(t: &Tuning, amount: f64, hz: f64, decay: f64) -> BoomBands {
    let mut b = BoomBands::default();
    let a = amount.clamp(0.0, 1.0);
    b.hz = hz.clamp(30.0, 90.0);
    let at_half = 10.0f64.powf(by_decay(t.boom_bell_db00, t.boom_bell_db02, t.boom_bell_db05, t.boom_bell_db10, decay) / 20.0) - 1.0;
    let rel = a / 0.5;
    // the amount's scale of the lift and of the Q (1 at 0.5; knots at 0.25 and 1.0; the lift -> 0 at 0)
    let by_amt = |at25: f64, at100: f64, to_zero: bool| {
        if a <= 0.25 {
            if to_zero {
                at25 * a / 0.25
            } else {
                at25
            }
        } else if a <= 0.5 {
            at25 + (1.0 - at25) * (a - 0.25) / 0.25
        } else {
            1.0 + (at100 - 1.0) * (a - 0.5) / 0.5
        }
    };
    b.bell_db = (20.0 * (1.0 + at_half * by_amt(t.boom_gs25, t.boom_gs100, true)).log10()).clamp(0.0, 40.0);
    b.bell_q = (by_decay(t.boom_bell_q00, t.boom_bell_q02, t.boom_bell_q05, t.boom_bell_q10, decay) * by_amt(t.boom_qs25, t.boom_qs100, false)).clamp(0.5, 80.0);
    b.cut_q = by_decay(t.boom_cut_q00, t.boom_cut_q02, t.boom_cut_q05, t.boom_cut_q10, decay).clamp(0.3, 1.5);
    let follow = if rel <= 1.0 {
        rel
    } else if t.boom_cut_amt_exp == 1.0 {
        1.0
    } else {
        rel.powf(t.boom_cut_amt_exp - 1.0)
    };
    b.cut_hz = 10.0f64.max(b.hz * by_decay(t.boom_cut_at00, t.boom_cut_at02, t.boom_cut_at05, t.boom_cut_at10, decay).clamp(0.5, 2.0) * follow);
    b
}

/// The transient shaper's attack / sustain gains (dB) for an amount -1 ... +1.
pub fn transient_gains_db(t: &Tuning, amount: f64) -> (f64, f64) {
    let a = amount.clamp(-1.0, 1.0);
    if a >= 0.0 {
        (t.t_attack_pos * a, t.t_sustain_pos * a)
    } else {
        (t.t_attack_neg * -a, t.t_sustain_neg * -a)
    }
}

/// The base curve: a gentle symmetric saturation, unit slope at 0.
pub fn soft_curve(u: f32) -> f32 {
    u / (1.0 + u * u).sqrt()
}

/// sin (x) for the folder, without the library call: x reduced to [-pi/2, pi/2], then a
/// 9th-order Taylor polynomial (error under 4e-6 there).
pub fn fast_sin(x: f32) -> f32 {
    const TWO_PI: f32 = 6.28318530718;
    const PI_F: f32 = 3.14159265359;
    const HALF_PI: f32 = 1.57079632679;
    let mut x = x;
    x -= TWO_PI * (x * (1.0 / TWO_PI)).round_ties_even();
    if x > HALF_PI {
        x = PI_F - x;
    } else if x < -HALF_PI {
        x = -PI_F - x;
    }
    let x2 = x * x;
    x * (1.0 + x2 * (-1.0 / 6.0 + x2 * (1.0 / 120.0 + x2 * (-1.0 / 5040.0 + x2 * (1.0 / 362880.0)))))
}

fn curve(u: f32, fold_mix: f64, fold_kf: f32, fold_inv: f32, fold_mixf: f32) -> f32 {
    let y = soft_curve(u);
    if fold_mix <= 0.0 {
        return y;
    }
    let f = fast_sin(fold_kf * u) * fold_inv;
    y + (f - y) * fold_mixf
}

/// complex helpers in f64 for the type EQ's 1 kHz normalisation
type Cd = (f64, f64);

fn cmul(a: Cd, b: Cd) -> Cd {
    (a.0 * b.0 - a.1 * b.1, a.0 * b.1 + a.1 * b.0)
}

fn cadd(a: Cd, b: Cd) -> Cd {
    (a.0 + b.0, a.1 + b.1)
}

fn cdiv(a: Cd, b: Cd) -> Cd {
    let d = b.0 * b.0 + b.1 * b.1;
    ((a.0 * b.0 + a.1 * b.1) / d, (a.1 * b.0 - a.0 * b.1) / d)
}

fn cnorm(a: Cd) -> f64 {
    a.0 * a.0 + a.1 * a.1
}

/// One Facet-style band (the analog prototype and magnitude-matched section) into `dst[k..]`.
fn band(sr: f64, dst: &mut [Biquad], mut k: usize, shape: facet_eq::Shape, hz: f64, db: f64, q: f64) -> usize {
    let cap = dst.len();
    let mut p: EffectParams = [0.0; MAX_EFFECT_PARAMS];
    p[facet_eq::SCALE_PARAM] = 0.5; // 100 %
    p[facet_eq::param(0, 0)] = facet_eq::shape_value(shape);
    p[facet_eq::param(0, 1)] = facet_eq::hz_value(hz);
    p[facet_eq::param(0, 2)] = facet_eq::gain_value(if facet_eq::has_gain(shape) { db } else { 0.0 });
    let shelf = matches!(shape, facet_eq::Shape::LowShelf | facet_eq::Shape::HighShelf);
    // textbook Q -> Facet's Q (bell and 12 dB cut: Qfacet / sqrt2; shelf: cookbook Q = 0.7071 * Qfacet^0.4697)
    p[facet_eq::param(0, 3)] = facet_eq::q_value(if shelf { (q / 0.7071).powf(1.0 / 0.4697) } else { 2.0f64.sqrt() * q });
    p[facet_eq::param(0, 4)] = facet_eq::slope_value(12);
    let mut s = [Section::default(); MAX_SECTIONS];
    let count = facet_eq::design(&p, 0, sr, &mut s, 0.0);
    let mut i = 0;
    while i < count && k < cap {
        let b = &mut dst[k];
        b.b0 = s[i].b0;
        b.b1 = s[i].b1;
        b.b2 = s[i].b2;
        b.a1 = s[i].a1;
        b.a2 = s[i].a2;
        i += 1;
        k += 1;
    }
    k
}

const MAX_BLOCK: usize = 256;
const MAX_DRY: usize = 512; // a power of two (the ring's index is masked)

#[derive(Clone, Copy, Debug, PartialEq)]
struct Settings {
    type_: Type,
    drive: f32,
    crunch: f32,
    damp: f32,
    boom: f32,
    boom_freq: f32,
    boom_decay: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self { type_: Type::Soft, drive: -1.0, crunch: -1.0, damp: -1.0, boom: -1.0, boom_freq: -1.0, boom_decay: -1.0 }
    }
}

pub struct Engine {
    pub tune: Tuning,

    /// last block's gain reduction of Comp (dB, >= 0) and the transient gains (dB), for the editor
    pub last_comp_db: f64,
    pub last_attack_db: f64,
    pub last_sustain_db: f64,

    sr: f64,
    os: [Oversampler; 2],
    pre: Biquad,
    damp_lp: Biquad,
    eq: [Biquad; 12],
    eq_count: usize,
    boom_bell: Biquad,
    boom_on: bool,
    crunch_eq: [Biquad; 4],
    crunch_count: usize,
    last_crunch_count: usize,
    crunch_pre_gain: f64,
    crunch_post_gain: f64,
    dc_hp: Biquad,
    shaper: Shaper,
    split_low: [f64; 2],
    drive_gain: f64,
    stage_gain: f64,
    colour_gain: f64,
    fold_mix: f64,
    fold_k: f64,
    crunch_amount: f64,
    fold_kf: f32,
    fold_inv: f32,
    fold_mixf: f32,
    damp_on: bool,
    configured: bool,
    ramps_ready: bool,
    gr_db: f64,
    attack_coef: f64,
    release_coef: f64,
    trim_gain: f32,
    out_gain: f32,
    wet: f32,
    level_gain: f32,
    level_ready: bool,
    last: Settings,
    dry_l: [f32; MAX_DRY],
    dry_r: [f32; MAX_DRY],
    dry_pos: usize,
}

impl Default for Engine {
    fn default() -> Self {
        Self {
            tune: Tuning::default(),
            last_comp_db: 0.0,
            last_attack_db: 0.0,
            last_sustain_db: 0.0,
            sr: 48000.0,
            os: [Oversampler::new(), Oversampler::new()],
            pre: Biquad::new(),
            damp_lp: Biquad::new(),
            eq: [Biquad::new(); 12],
            eq_count: 0,
            boom_bell: Biquad::new(),
            boom_on: false,
            crunch_eq: [Biquad::new(); 4],
            crunch_count: 0,
            last_crunch_count: 0,
            crunch_pre_gain: 1.0,
            crunch_post_gain: 1.0,
            dc_hp: Biquad::new(),
            shaper: Shaper::new(),
            split_low: [0.0; 2],
            drive_gain: 1.0,
            stage_gain: 1.0,
            colour_gain: 1.0,
            fold_mix: 0.0,
            fold_k: 0.0,
            crunch_amount: 0.0,
            fold_kf: 1.0,
            fold_inv: 1.0,
            fold_mixf: 0.0,
            damp_on: false,
            configured: false,
            ramps_ready: false,
            gr_db: 0.0,
            attack_coef: 0.0,
            release_coef: 0.0,
            trim_gain: 1.0,
            out_gain: 1.0,
            wet: 1.0,
            level_gain: 1.0,
            level_ready: false,
            last: Settings::default(),
            dry_l: [0.0; MAX_DRY],
            dry_r: [0.0; MAX_DRY],
            dry_pos: 0,
        }
    }
}

impl Engine {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn latency() -> i32 {
        Oversampler::latency()
    }

    pub fn prepare(&mut self, rate: f64) {
        self.sr = if rate > 0.0 { rate } else { 48000.0 };
        for o in &mut self.os {
            o.set_factor(4);
        }
        self.shaper.prepare(self.sr);
        {
            // the DC guard after the curve: a first-order high pass at 8 Hz (bilinear)
            let k = (PI * 8.0 / self.sr).tan();
            self.dc_hp.set(1.0, -1.0, 0.0, 1.0 + k, k - 1.0, 0.0);
        }
        self.attack_coef = (-1.0 / (self.tune.comp_attack_ms * 0.001 * self.sr)).exp();
        self.release_coef = (-1.0 / (self.tune.comp_release_ms * 0.001 * self.sr)).exp();
        self.configured = false;
        self.reset();
    }

    pub fn reset(&mut self) {
        for o in &mut self.os {
            o.reset();
        }
        self.pre.reset();
        for b in &mut self.eq {
            b.reset();
        }
        for b in &mut self.crunch_eq {
            b.reset();
        }
        self.damp_lp.reset();
        self.boom_bell.reset();
        self.dc_hp.reset();
        self.split_low = [0.0; 2];
        self.shaper.reset();
        self.gr_db = 0.0;
        self.dry_pos = 0;
        self.dry_l.fill(0.0);
        self.dry_r.fill(0.0);
        self.ramps_ready = false;
        self.level_ready = false;
    }

    pub fn process(&mut self, l: &mut [f32], r: &mut [f32], n: usize, p: &EffectParams) {
        let mut at = 0;
        while at < n {
            let m = MAX_BLOCK.min(n - at);
            self.chunk(&mut l[at..at + m], &mut r[at..at + m], m, p);
            at += m;
        }
    }

    fn configure(&mut self, s: &Settings) {
        let t = self.tune;
        let ti = s.type_.index();
        let d = (s.drive as f64).clamp(0.0, 1.0);
        // the curve's input and output gains
        self.drive_gain = 10.0f64.powf(by_amount(&t.drive_db[ti], d) / 20.0);
        let eq_db = t.type_eq_db[ti] * if t.type_eq_exp[ti] == 1.0 { d } else { d.powf(t.type_eq_exp[ti]) };
        // the type's EQ at 1 kHz (analog prototype), so the measured 1 kHz levels hold
        let mut type_at_1k = 0.0;
        if eq_db.abs() > 1e-9 {
            let sj: Cd = (0.0, 1000.0 / t.type_eq_hz[ti]);
            let qv = t.type_eq_q[ti];
            let a = 10.0f64.powf(eq_db / 40.0);
            let h = if ti == 2 {
                let num = cadd(cadd(cmul(sj, sj), cmul((a.sqrt() / qv, 0.0), sj)), (a, 0.0));
                let den = cadd(cadd(cmul((a, 0.0), cmul(sj, sj)), cmul((a.sqrt() / qv, 0.0), sj)), (1.0, 0.0));
                cmul((a, 0.0), cdiv(num, den))
            } else {
                let num = cadd(cadd(cmul(sj, sj), cmul((a / qv, 0.0), sj)), (1.0, 0.0));
                let den = cadd(cadd(cmul(sj, sj), cmul((1.0 / (a * qv), 0.0), sj)), (1.0, 0.0));
                cdiv(num, den)
            };
            type_at_1k = 20.0 * cnorm(h).sqrt().log10();
        }
        self.stage_gain = 10.0f64.powf((t.stage_out_db - t.colour_at_1khz_db - type_at_1k) / 20.0);
        // the type's curve at this amount
        self.fold_mix = by_amount(&t.curve_m[ti], d).clamp(0.0, 1.0);
        self.fold_k = by_amount(&t.curve_k[ti], d).max(0.05);
        self.fold_kf = self.fold_k as f32;
        self.fold_inv = (1.0 / self.fold_k) as f32;
        self.fold_mixf = self.fold_mix as f32;
        // Damp
        let dhz = damp_hz(s.damp) * t.damp_scale;
        self.damp_on = s.damp < 0.9999;
        if self.damp_on {
            let f = dhz.min(self.sr * 0.45);
            if t.damp_kind == 1 {
                let a = 1.0 - (-2.0 * PI * f / self.sr).exp();
                self.damp_lp.set(a, 0.0, 0.0, 1.0, a - 1.0, 0.0);
            } else {
                let k = (PI * f / self.sr).tan();
                self.damp_lp.set(k, k, 0.0, 1.0 + k, k - 1.0, 0.0);
            }
        }
        // the colour, the type's band, Crunch's shelves and Boom's bands
        self.pre.peaking(self.sr, t.pre.hz, t.pre.q, t.pre.db);
        let mut k = 0;
        k = band(self.sr, &mut self.eq, k, facet_eq::Shape::Bell, t.low.hz, t.low.db, t.low.q);
        k = band(self.sr, &mut self.eq, k, facet_eq::Shape::Bell, t.high.hz, t.high.db, t.high.q);
        k = band(self.sr, &mut self.eq, k, facet_eq::Shape::Bell, t.dip.hz, t.dip.db, t.dip.q);
        if t.low_cut_hz > 0.0 {
            k = band(self.sr, &mut self.eq, k, facet_eq::Shape::LowCut, t.low_cut_hz, 0.0, 0.7071);
        }
        if eq_db.abs() > 1e-9 {
            k = band(
                self.sr,
                &mut self.eq,
                k,
                if s.type_ == Type::Hard { facet_eq::Shape::LowShelf } else { facet_eq::Shape::Bell },
                t.type_eq_hz[ti],
                eq_db,
                t.type_eq_q[ti],
            );
        }
        let c_db = crunch_db(&t, s.crunch as f64);
        self.crunch_amount = (s.crunch as f64).clamp(0.0, 1.0);
        self.crunch_count = 0;
        self.crunch_pre_gain = 1.0;
        self.crunch_post_gain = 1.0;
        if c_db > 1e-9 && t.crunch_pre == 0 {
            k = band(self.sr, &mut self.eq, k, facet_eq::Shape::LowShelf, t.crunch_low_hz, -c_db, t.crunch_low_q);
            k = band(self.sr, &mut self.eq, k, facet_eq::Shape::HighShelf, t.crunch_high_hz, -c_db, t.crunch_high_q);
        } else if c_db > 1e-9 {
            // the lift before the curve, its make-up gain there too
            self.crunch_count = band(self.sr, &mut self.crunch_eq, 0, facet_eq::Shape::LowShelf, t.crunch_low_hz, -c_db, t.crunch_low_q);
            self.crunch_count = band(
                self.sr,
                &mut self.crunch_eq,
                self.crunch_count,
                facet_eq::Shape::HighShelf,
                t.crunch_high_hz,
                -c_db,
                t.crunch_high_q,
            );
            let extra = t.crunch_drive_db * self.crunch_amount;
            self.crunch_pre_gain = 10.0f64.powf((c_db + extra) / 20.0);
            self.crunch_post_gain = 10.0f64.powf(-extra / 20.0);
        }
        if !self.configured || self.crunch_count != self.last_crunch_count {
            for b in &mut self.crunch_eq {
                b.reset();
            }
        }
        self.last_crunch_count = self.crunch_count;
        // Boom: its bell, and its resonant high pass - there at every setting
        {
            let b = boom_bands(&t, s.boom as f64, boom_hz(s.boom_freq), s.boom_decay as f64);
            let bell_on = s.boom > 1.0e-4;
            if bell_on {
                self.boom_bell.peaking(self.sr, b.hz, b.bell_q, b.bell_db);
            }
            if bell_on != self.boom_on || !self.configured {
                self.boom_bell.reset();
            }
            self.boom_on = bell_on;
            k = band(self.sr, &mut self.eq, k, facet_eq::Shape::LowCut, b.cut_hz, 0.0, b.cut_q);
        }
        self.eq_count = k;
        self.colour_gain = 10.0f64.powf((t.colour_gain_db + if t.crunch_pre == 0 { c_db } else { 0.0 }) / 20.0) * self.crunch_post_gain;
        if !self.configured {
            for b in &mut self.eq {
                b.reset();
            }
        }
        self.configured = true;
    }

    fn chunk(&mut self, l: &mut [f32], r: &mut [f32], n: usize, p: &EffectParams) {
        let mut s = Settings::default();
        s.type_ = type_of(p[param::DRIVE_TYPE]);
        s.drive = p[param::DRIVE];
        s.crunch = p[param::CRUNCH];
        s.damp = p[param::DAMP];
        s.boom = p[param::BOOM];
        s.boom_freq = p[param::BOOM_FREQ];
        s.boom_decay = p[param::BOOM_DECAY];
        if !self.configured || s != self.last {
            self.configure(&s);
            self.last = s;
        }
        let trim_target = 10.0f64.powf(trim_db(p[param::TRIM]) / 20.0) as f32;
        let out_target = 10.0f64.powf(output_db(p[param::OUTPUT]) / 20.0) as f32;
        let wet_target = p[param::DRY_WET].clamp(0.0, 1.0);
        if !self.ramps_ready {
            self.trim_gain = trim_target;
            self.out_gain = out_target;
            self.wet = wet_target;
            self.ramps_ready = true;
        }
        let t = self.tune;

        // the raw input, for Dry/Wet (delayed by the oversampler's latency)
        let mut in_l = [0f32; MAX_BLOCK];
        let mut in_r = [0f32; MAX_BLOCK];
        in_l[..n].copy_from_slice(&l[..n]);
        in_r[..n].copy_from_slice(&r[..n]);

        // Trim
        let trim_step = (trim_target - self.trim_gain) / n as f32;
        for i in 0..n {
            self.trim_gain += trim_step;
            l[i] *= self.trim_gain;
            r[i] *= self.trim_gain;
        }
        self.trim_gain = trim_target;

        let comp_on = on(p[param::COMP]);
        if comp_on && t.comp_pre != 0 {
            self.compress(l, r, n);
        }

        // pre-emphasis, (Crunch's lift when it sits before the curve), drive, the curve
        // (oversampled), the DC guard, the stage's output
        self.pre.process_block(l, r, n);
        for k in 0..self.crunch_count {
            self.crunch_eq[k].process_block(l, r, n);
        }
        let g = (self.drive_gain * self.crunch_pre_gain) as f32;
        for i in 0..n {
            l[i] *= g;
            r[i] *= g;
        }
        let (fold_mix, fold_kf, fold_inv, fold_mixf) = (self.fold_mix, self.fold_kf, self.fold_inv, self.fold_mixf);
        self.os[0].process(l, n, |u| curve(u, fold_mix, fold_kf, fold_inv, fold_mixf));
        self.os[1].process(r, n, |u| curve(u, fold_mix, fold_kf, fold_inv, fold_mixf));
        let sg = self.stage_gain as f32;
        self.dc_hp.process_block(l, r, n);
        for i in 0..n {
            l[i] *= sg;
            r[i] *= sg;
        }
        if self.damp_on {
            self.damp_lp.process_block(l, r, n);
        }

        // the EQ
        for k in 0..self.eq_count {
            self.eq[k].process_block(l, r, n);
        }
        if self.boom_on {
            self.boom_bell.process_block(l, r, n);
        }
        let cg = self.colour_gain as f32;
        for i in 0..n {
            l[i] *= cg;
            r[i] *= cg;
        }

        if comp_on && t.comp_pre == 0 {
            self.compress(l, r, n);
        }

        // Transients
        let amount = transients_amount(p[param::TRANSIENTS]);
        self.last_attack_db = 0.0;
        self.last_sustain_db = 0.0;
        if amount.abs() > 1.0e-4 {
            self.shape(l, r, n, amount);
        } else {
            self.idle_split(l, r, n);
        }
        {
            let level_db = if amount >= 0.0 { t.t_level_pos * amount } else { t.t_level_neg * -amount };
            let target = 10.0f64.powf(level_db / 20.0) as f32;
            if !self.level_ready {
                self.level_gain = target;
                self.level_ready = true;
            }
            if target != 1.0 || self.level_gain != 1.0 {
                let step = (target - self.level_gain) / n as f32;
                for i in 0..n {
                    self.level_gain += step;
                    l[i] *= self.level_gain;
                    r[i] *= self.level_gain;
                }
            }
            self.level_gain = target;
        }

        // Output, the ceiling, Dry/Wet
        let out_step = (out_target - self.out_gain) / n as f32;
        let wet_step = (wet_target - self.wet) / n as f32;
        let lat = Self::latency() as usize;
        for i in 0..n {
            self.out_gain += out_step;
            self.wet += wet_step;
            let mut a = l[i] * self.out_gain;
            let mut b = r[i] * self.out_gain;
            if t.ceiling > 0.0 {
                a = self.ceil(a);
                b = self.ceil(b);
            }
            self.dry_l[self.dry_pos] = in_l[i];
            self.dry_r[self.dry_pos] = in_r[i];
            let rd = (self.dry_pos + MAX_DRY - lat) & (MAX_DRY - 1);
            self.dry_pos = (self.dry_pos + 1) & (MAX_DRY - 1);
            let dl = self.dry_l[rd];
            let dr = self.dry_r[rd];
            l[i] = dl + (a - dl) * self.wet;
            r[i] = dr + (b - dr) * self.wet;
        }
        self.out_gain = out_target;
        self.wet = wet_target;
    }

    fn ceil(&self, x: f32) -> f32 {
        let c = self.tune.ceiling as f32;
        let knee = self.tune.ceiling_knee as f32 * c;
        let room = c - knee;
        let a = x.abs();
        if a <= knee {
            return x;
        }
        let y = knee + room * ((a - knee) / room).tanh();
        if x < 0.0 {
            -y
        } else {
            y
        }
    }

    /// the fixed compressor: stereo-linked peak level in dB, hard or soft knee, attack / release
    fn compress(&mut self, l: &mut [f32], r: &mut [f32], n: usize) {
        let t = self.tune;
        let slope = 1.0 - 1.0 / t.comp_ratio.max(1.0);
        let makeup = 10.0f64.powf(t.comp_makeup_db / 20.0);
        let mut most = 0.0f64;
        for i in 0..n {
            let x = (l[i].abs() as f64).max(r[i].abs() as f64);
            let lv = 20.0 * (x + 1.0e-12).log10();
            let over = lv - t.comp_threshold_db;
            let mut want = 0.0;
            if t.comp_knee_db > 0.0 && over.abs() < t.comp_knee_db * 0.5 {
                want = slope * (over + t.comp_knee_db * 0.5) * (over + t.comp_knee_db * 0.5) / (2.0 * t.comp_knee_db);
            } else if over > 0.0 {
                want = slope * over;
            }
            self.gr_db = if want > self.gr_db {
                want + (self.gr_db - want) * self.attack_coef
            } else {
                want + (self.gr_db - want) * self.release_coef
            };
            if self.gr_db < 1.0e-9 {
                self.gr_db = 0.0;
            }
            most = most.max(self.gr_db);
            let gain = (makeup * (-self.gr_db * 0.11512925464970229).exp()) as f32;
            l[i] *= gain;
            r[i] *= gain;
        }
        self.last_comp_db = most;
    }

    /// Transients: the band above the split (a one-pole complement) through the attack / sustain detector
    fn shape(&mut self, l: &mut [f32], r: &mut [f32], n: usize, amount: f64) {
        let (a_db, s_db) = transient_gains_db(&self.tune, amount);
        self.last_attack_db = a_db;
        self.last_sustain_db = s_db;
        let mut low_l = [0f32; MAX_BLOCK];
        let mut low_r = [0f32; MAX_BLOCK];
        let c = 1.0 - (-2.0 * PI * self.tune.t_split_hz / self.sr).exp();
        for i in 0..n {
            self.split_low[0] += c * (l[i] as f64 - self.split_low[0]);
            self.split_low[1] += c * (r[i] as f64 - self.split_low[1]);
            low_l[i] = self.split_low[0] as f32;
            low_r[i] = self.split_low[1] as f32;
            l[i] -= low_l[i];
            r[i] -= low_r[i];
        }
        let mut sp = [0f32; strike_shaper::param::COUNT];
        sp[strike_shaper::param::ATTACK] = strike_shaper::attack_value(a_db.clamp(-15.0, 15.0));
        sp[strike_shaper::param::SUSTAIN] = strike_shaper::sustain_value(s_db.clamp(-24.0, 24.0));
        sp[strike_shaper::param::OUTPUT] = 0.5;
        sp[strike_shaper::param::GUARD] = 0.0;
        sp[strike_shaper::param::MIX] = 1.0;
        sp[strike_shaper::param::LINK] = 1.0;
        sp[strike_shaper::param::DETECT_HP] = 0.0;
        self.shaper.process(l, r, n, &sp);
        for i in 0..n {
            l[i] += low_l[i];
            r[i] += low_r[i];
        }
    }

    /// keeps the split's low pass running while Transients is at 0 (a later move starts clean)
    fn idle_split(&mut self, l: &[f32], r: &[f32], n: usize) {
        let c = 1.0 - (-2.0 * PI * self.tune.t_split_hz / self.sr).exp();
        for i in 0..n {
            self.split_low[0] += c * (l[i] as f64 - self.split_low[0]);
            self.split_low[1] += c * (r[i] as f64 - self.split_low[1]);
        }
        if self.split_low[0].abs() < 1e-20 {
            self.split_low[0] = 0.0;
        }
        if self.split_low[1].abs() < 1e-20 {
            self.split_low[1] = 0.0;
        }
    }
}

// ---- the Effect wrapper (`AnvilSuite.inc`) --------------------------------------------

fn atomic_load(a: &AtomicU32) -> f32 {
    f32::from_bits(a.load(Ordering::Relaxed))
}

fn atomic_store(a: &AtomicU32, v: f32) {
    a.store(v.to_bits(), Ordering::Relaxed);
}

pub struct AnvilBusFx {
    engine: Engine,
    in_peak: AtomicU32,
    out_peak: AtomicU32,
    comp_lamp: AtomicU32,
    shape_lamp: AtomicU32,
}

impl Default for AnvilBusFx {
    fn default() -> Self {
        Self {
            engine: Engine::new(),
            in_peak: AtomicU32::new(0),
            out_peak: AtomicU32::new(0),
            comp_lamp: AtomicU32::new(0),
            shape_lamp: AtomicU32::new(0.5f32.to_bits()),
        }
    }
}

impl AnvilBusFx {
    pub fn new() -> Self {
        Self::default()
    }
}

impl Effect for AnvilBusFx {
    fn prepare(&mut self, sample_rate: f64) {
        self.engine.prepare(sample_rate);
    }

    fn reset(&mut self) {
        self.engine.reset();
    }

    fn latency_samples(&self) -> i32 {
        Engine::latency()
    }

    /// 0 / 1 the input / output peaks, 2 Comp's gain reduction (0..1 = 0..24 dB),
    /// 3 the transient gain now (0.5 = 0 dB, +-24 dB)
    fn control_output(&self, k: usize) -> f32 {
        match k {
            0 => atomic_load(&self.in_peak),
            1 => atomic_load(&self.out_peak),
            2 => atomic_load(&self.comp_lamp),
            3 => atomic_load(&self.shape_lamp),
            _ => 0.0,
        }
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], n: usize, p: &EffectParams, _bpm: f64) {
        atomic_store(&self.in_peak, Meters::peak(l, r, n));
        self.engine.process(l, r, n, p);
        atomic_store(&self.out_peak, Meters::peak(l, r, n));
        atomic_store(&self.comp_lamp, (self.engine.last_comp_db / 24.0).clamp(0.0, 1.0) as f32);
        atomic_store(&self.shape_lamp, (0.5 + (self.engine.last_attack_db + self.engine.last_sustain_db) / 96.0).clamp(0.0, 1.0) as f32);
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

pub fn make_anvil() -> Box<dyn Effect> {
    Box::new(AnvilBusFx::new())
}

/// a fresh device: 20 % of Soft drive (the colour always on), everything else neutral, fully wet
pub fn anvil_info() -> EffectInfo {
    EffectInfo {
        name: "Anvil Bus",
        params: vec![
            EffectParamInfo { name: "Drive", default_value: 0.2 },
            EffectParamInfo { name: "Drive type", default_value: 0.0 },
            EffectParamInfo { name: "Crunch", default_value: 0.0 },
            EffectParamInfo { name: "Damp", default_value: 1.0 },
            EffectParamInfo { name: "Transients", default_value: 0.5 },
            EffectParamInfo { name: "Boom", default_value: 0.0 },
            EffectParamInfo { name: "Boom freq.", default_value: 1.0 / 3.0 },
            EffectParamInfo { name: "Boom decay", default_value: 0.5 },
            EffectParamInfo { name: "Comp", default_value: 0.0 },
            EffectParamInfo { name: "Trim", default_value: 1.0 },
            EffectParamInfo { name: "Output", default_value: 40.0 / 52.0 },
            EffectParamInfo { name: "Dry/Wet", default_value: 1.0 },
        ],
    }
}

fn hz_text(f: f64) -> String {
    if f >= 1000.0 {
        format!("{:.2} kHz", f / 1000.0)
    } else {
        format!("{:.0} Hz", f)
    }
}

pub fn anvil_param_text(param: usize, v: f32) -> String {
    match param {
        param::DRIVE | param::CRUNCH | param::BOOM | param::BOOM_DECAY | param::DRY_WET => format!("{:.0}%", v as f64 * 100.0),
        param::DRIVE_TYPE => type_name(type_of(v)).to_string(),
        param::DAMP => hz_text(damp_hz(v)),
        param::TRANSIENTS => format!("{:+.0}%", transients_amount(v) * 100.0),
        param::BOOM_FREQ => format!("{:.1} Hz", boom_hz(v)),
        param::COMP => if v >= 0.5 { "On".to_string() } else { "Off".to_string() },
        param::TRIM => {
            let db = trim_db(v);
            if db <= -69.95 {
                "-70.0 dB".to_string()
            } else if db > -0.05 {
                "0.0 dB".to_string()
            } else {
                format!("{:.1} dB", db)
            }
        }
        param::OUTPUT => format!("{:+.1} dB", output_db(v)),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effects::MAX_EFFECT_PARAMS;

    /// The slot's parameters as `makeEffectSlot` builds them (the EffectInfo defaults), with
    /// Live's "all-zero" device: Drive at 0 unless a test sets it.
    fn params(values: &[(usize, f32)]) -> EffectParams {
        let mut p = [0.0f32; MAX_EFFECT_PARAMS];
        for (i, info) in anvil_info().params.iter().enumerate() {
            p[i] = info.default_value;
        }
        p[param::DRIVE] = 0.0;
        for &(k, v) in values {
            p[k] = v;
        }
        p
    }

    /// the level (dBFS) of the `hz` component of the engine's output for a sine of `peak_db`
    /// dBFS at `hz` (lock-in over the last half of 0.6 s; the engine runs in 256-sample blocks)
    fn sine_out(p: &EffectParams, peak_db: f64, hz: f64, probe_hz: f64) -> f64 {
        let mut e = Engine::new();
        e.prepare(48000.0);
        let n = 28800;
        let block = 256;
        let mut l = vec![0f32; n];
        let mut r = vec![0f32; n];
        let a = 10.0f64.powf(peak_db / 20.0);
        for i in 0..n {
            l[i] = (a * (2.0 * PI * hz * i as f64 / 48000.0).sin()) as f32;
            r[i] = l[i];
        }
        let mut at = 0;
        while at < n {
            let m = block.min(n - at);
            e.process(&mut l[at..at + m], &mut r[at..at + m], m, p);
            at += m;
        }
        let f = if probe_hz > 0.0 { probe_hz } else { hz };
        let (mut re, mut im, mut w) = (0.0, 0.0, 0.0);
        for i in (n / 2)..n {
            let win = 0.5 - 0.5 * (2.0 * PI * (i - n / 2) as f64 / (n / 2) as f64).cos();
            re += l[i] as f64 * win * (2.0 * PI * f * i as f64 / 48000.0).cos();
            im += l[i] as f64 * win * (2.0 * PI * f * i as f64 / 48000.0).sin();
            w += win;
        }
        20.0 * (2.0 * (re * re + im * im).sqrt() / w + 1.0e-15).log10()
    }

    /// the small-signal gain (dB) at `hz` relative to the all-zero device
    fn rel_gain(p: &EffectParams, hz: f64) -> f64 {
        sine_out(p, -40.0, hz, 0.0) - sine_out(&params(&[]), -40.0, hz, 0.0)
    }

    // --- Round 190fk: Anvil Bus, LYNX's drum-bus engine, and Live's Drum Buss imported onto it ---

    #[test]
    fn anvil190fk_knob_laws_round_trip() {
        assert!((damp_hz(damp_value(1000.0)) - 1000.0).abs() < 0.01 && (damp_hz(0.0) - 500.0).abs() < 1e-9 && (damp_hz(1.0) - 20000.0).abs() < 1e-6);
        assert!((trim_db(trim_value(-12.0)) + 12.0).abs() < 1e-4 && trim_db(1.0) == 0.0 && (trim_db(0.0) + 70.0).abs() < 1e-9);
        assert!(output_db(output_value(0.0)).abs() < 1e-5 && (output_db(1.0) - 12.0).abs() < 1e-9 && (output_db(0.0) + 40.0).abs() < 1e-9);
        assert!((transients_amount(transients_value(-0.5)) + 0.5).abs() < 1e-6 && transients_amount(0.5) == 0.0);
        assert!((boom_hz(boom_hz_value(80.0)) - 80.0).abs() < 1e-4);
        for t in [Type::Soft, Type::Medium, Type::Hard] {
            assert_eq!(type_of(type_value(t)), t);
        }
        // the measured drive gains
        assert!((drive_gain_db(Type::Soft, 1.0) - 11.52).abs() < 1e-9 && (drive_gain_db(Type::Medium, 0.25) - 5.73).abs() < 1e-9);
        assert!((drive_gain_db(Type::Hard, 0.75) - (7.75 + 14.23) / 2.0).abs() < 1e-9 && drive_gain_db(Type::Hard, 0.0) == 1.97);
    }

    #[test]
    fn anvil190fk_holds_lives_measured_levels() {
        // the all-zero device is not transparent: +1.97 dB at 1 kHz, a 0 dBFS sine comes out at -0.93 dBFS
        let zero = params(&[]);
        assert!((sine_out(&zero, -60.0, 1000.0, 0.0) - (-58.03)).abs() < 0.15);
        assert!((sine_out(&zero, 0.0, 1000.0, 0.0) - (-0.93)).abs() < 0.6);
        // its colour: +4.4 dB at 100 Hz, +5.2 dB at 4 kHz
        assert!((sine_out(&zero, -40.0, 100.0, 0.0) - (-40.0 + 4.4)).abs() < 0.7 && (sine_out(&zero, -40.0, 4000.0, 0.0) - (-40.0 + 5.2)).abs() < 0.7);
        // the drive per type at 100 % (small signal, -60 dBFS)
        assert!((sine_out(&params(&[(param::DRIVE, 1.0), (param::DRIVE_TYPE, type_value(Type::Soft))]), -60.0, 1000.0, 0.0) - (-60.0 + 11.52)).abs() < 0.15);
        assert!((sine_out(&params(&[(param::DRIVE, 1.0), (param::DRIVE_TYPE, type_value(Type::Medium))]), -60.0, 1000.0, 0.0) - (-60.0 + 16.98)).abs() < 0.15);
        assert!((sine_out(&params(&[(param::DRIVE, 1.0), (param::DRIVE_TYPE, type_value(Type::Hard))]), -60.0, 1000.0, 0.0) - (-60.0 + 14.23)).abs() < 0.15);
        // Soft folds: at 100 % a 0 dBFS sine's fundamental all but vanishes, 50 % at 0 dBFS: -2.0 dBFS
        assert!(sine_out(&params(&[(param::DRIVE, 1.0)]), 0.0, 1000.0, 0.0) < -25.0);
        assert!((sine_out(&params(&[(param::DRIVE, 0.5)]), 0.0, 1000.0, 0.0) - (-1.99)).abs() < 0.6);
        // Medium / Hard at 100 %: -12 dBFS in -> -0.52 / -1.34 dBFS
        assert!((sine_out(&params(&[(param::DRIVE, 1.0), (param::DRIVE_TYPE, 0.5)]), -12.0, 1000.0, 0.0) - (-0.52)).abs() < 0.8);
        assert!((sine_out(&params(&[(param::DRIVE, 1.0), (param::DRIVE_TYPE, 1.0)]), -12.0, 1000.0, 0.0) - (-1.34)).abs() < 0.8);
        // Comp: +13.1 dB at low level, about 4 : 1 above -19 dBFS
        let comp = params(&[(param::COMP, 1.0)]);
        assert!((sine_out(&comp, -60.0, 1000.0, 0.0) - (-46.90)).abs() < 0.3);
        assert!((sine_out(&comp, -12.0, 1000.0, 0.0) - (-4.96)).abs() < 0.5 && (sine_out(&comp, 0.0, 1000.0, 0.0) - (-2.04)).abs() < 0.6);
        // Trim -12 dB: -10.03 dB at low level
        assert!((sine_out(&params(&[(param::TRIM, trim_value(-12.0))]), -60.0, 1000.0, 0.0) - (-70.03)).abs() < 0.15);
        // Damp: a first-order low pass, -3 dB at 1 kHz and -12.1 dB at 4 kHz for 1 kHz
        let damp = params(&[(param::DAMP, damp_value(1000.0))]);
        assert!((rel_gain(&damp, 1000.0) + 3.0).abs() < 0.6 && (rel_gain(&damp, 4000.0) + 12.1).abs() < 1.0);
        // Boom 0.5 at 50 Hz, decay 1.0: +14.1 dB at 50 Hz; Crunch 0.5: +6.3 dB at 1 kHz
        let boom = params(&[(param::BOOM, 0.5), (param::BOOM_FREQ, boom_hz_value(50.0)), (param::BOOM_DECAY, 1.0)]);
        assert!((rel_gain(&boom, 50.0) - 14.1).abs() < 2.0);
        assert!((rel_gain(&params(&[(param::CRUNCH, 0.5)]), 1000.0) - 6.3).abs() < 0.5);
        // Dry/Wet 0.5: a linear blend with the raw input
        let dry = -24.0;
        let wet_db = sine_out(&params(&[(param::DRIVE, 1.0)]), -24.0, 1000.0, 0.0);
        let mix_db = sine_out(&params(&[(param::DRIVE, 1.0), (param::DRY_WET, 0.5)]), -24.0, 1000.0, 0.0);
        assert!((10.0f64.powf(mix_db / 20.0) - 0.5 * (10.0f64.powf(dry / 20.0) + 10.0f64.powf(wet_db / 20.0))).abs() < 0.01);
    }

    #[test]
    fn anvil190fk_transients_follow_the_measured_direction() {
        // a hit every 0.5 s (a 1 kHz burst, 2 ms attack, 120 ms decay): + lifts the attack and
        // the tail, - cuts the tail
        let run = |t: f32, from: f64, to: f64| {
            let mut e = Engine::new();
            e.prepare(48000.0);
            let p = params(&[(param::TRANSIENTS, t)]);
            let n = 48000 * 2;
            let mut l = vec![0f32; n];
            let mut r = vec![0f32; n];
            for i in 0..n {
                let s = (i % 24000) as f64 / 48000.0;
                let env = (s / 0.002).min(1.0) * (-s / 0.12).exp();
                l[i] = (0.3 * env * (2.0 * PI * 1000.0 * i as f64 / 48000.0).sin()) as f32;
                r[i] = l[i];
            }
            let mut at = 0;
            while at < n {
                let m = 256.min(n - at);
                e.process(&mut l[at..at + m], &mut r[at..at + m], m, &p);
                at += m;
            }
            let mut sum = 0.0;
            let mut count = 0;
            let lat = Engine::latency() as i64;
            for hit in 1..4i64 {
                let a = ((hit as f64 * 0.5 + from) * 48000.0) as i64 + lat;
                let b = ((hit as f64 * 0.5 + to) * 48000.0) as i64 + lat;
                for i in a..b {
                    sum += l[i as usize] as f64 * l[i as usize] as f64;
                    count += 1;
                }
            }
            10.0 * (sum / count.max(1) as f64 + 1e-30).log10()
        };
        let attack0 = run(0.5, 0.0, 0.005);
        let tail0 = run(0.5, 0.2, 0.45);
        let attack_up = run(1.0, 0.0, 0.005);
        let tail_up = run(1.0, 0.2, 0.45);
        let tail_down = run(0.25, 0.2, 0.45);
        assert!(attack_up - attack0 > 6.0 && tail_up - tail0 > 4.0);
        assert!(tail_down - tail0 < -1.5);
    }

    #[test]
    fn anvil190fk_safe_at_the_extremes() {
        // every control at its ends, a +12 dBFS square wave then silence: finite, no denormals
        // left, reset clean (ten seconds of silence - Boom at 1.0 rings for seconds)
        for v in [0.0f32, 1.0] {
            let mut p: EffectParams = [0.0; MAX_EFFECT_PARAMS];
            for k in 0..param::COUNT {
                p[k] = v;
            }
            let mut e = Engine::new();
            e.prepare(44100.0);
            let mut l = vec![0f32; 4096];
            let mut r = vec![0f32; 4096];
            let mut finite = true;
            for b in 0..128 {
                for i in 0..4096 {
                    l[i] = if b < 20 { if (i / 50) % 2 == 1 { 4.0 } else { -4.0 } } else { 0.0 };
                    r[i] = l[i];
                }
                e.process(&mut l, &mut r, 4096, &p);
                for i in 0..4096 {
                    finite = finite && l[i].is_finite() && r[i].is_finite();
                }
            }
            assert!(finite);
            assert!(l.last().unwrap().abs() < 1.0e-6);
            e.reset();
            l.fill(0.0);
            r.fill(0.0);
            e.process(&mut l, &mut r, 4096, &p);
            assert_eq!(*l.last().unwrap(), 0.0);
        }
    }

    #[test]
    fn anvil190fk_registered_built_in_parts() {
        // the parts of the C++ test that live in this crate: the info, the latency and the texts
        // (the presets / plugin layout / Live import need Song.h and the ALS translator)
        let info = anvil_info();
        assert_eq!(info.name, "Anvil Bus");
        assert_eq!(info.params.len(), param::COUNT);
        let mut fx = make_anvil();
        fx.prepare(48000.0);
        assert_eq!(fx.latency_samples(), Engine::latency());
        assert!(fx.latency_samples() > 0 && fx.latency_samples() < 188);
        let slot = params(&[]);
        assert_eq!(anvil_param_text(param::DRIVE_TYPE, slot[param::DRIVE_TYPE]), "Soft");
        assert_eq!(anvil_param_text(param::BOOM_FREQ, slot[param::BOOM_FREQ]), "50.0 Hz");
        assert_eq!(anvil_param_text(param::OUTPUT, slot[param::OUTPUT]), "+0.0 dB");
        assert_eq!(anvil_param_text(param::TRANSIENTS, slot[param::TRANSIENTS]), "+0%");
        assert_eq!(anvil_param_text(param::COMP, 1.0), "On");
    }

    // --- Round 190gx: Anvil Bus refitted on Live 12.4's second Drum Buss render set ---

    /// the engine on a stereo-identical signal (256-sample blocks) at `rate`; the output,
    /// latency removed
    fn run(p: &EffectParams, x: &[f32], rate: f64) -> Vec<f32> {
        let mut e = Engine::new();
        e.prepare(rate);
        let mut l = x.to_vec();
        let mut r = x.to_vec();
        let mut at = 0;
        while at < l.len() {
            let m = 256.min(l.len() - at);
            e.process(&mut l[at..at + m], &mut r[at..at + m], m, p);
            at += m;
        }
        l.drain(..Engine::latency() as usize);
        l
    }

    fn rms_db(x: &[f32], from: usize, to: usize) -> f64 {
        let mut s = 0.0;
        for i in from..to.min(x.len()) {
            s += x[i] as f64 * x[i] as f64;
        }
        10.0 * (s / (to - from).max(1) as f64 + 1e-30).log10()
    }

    /// a sustained chord of detuned band-limited saws (A3 / C#4 / E4), peak about 0.5
    fn pad(rate: f64, seconds: f64) -> Vec<f32> {
        let n = (rate * seconds) as usize;
        let roots = [220.0, 277.18, 329.63];
        let detune = [0.997, 1.0, 1.003];
        let mut x = vec![0f32; n];
        for i in 0..n {
            let mut v = 0.0;
            for f0 in roots {
                for d in detune {
                    for h in 1..=20 {
                        v += (2.0 * PI * f0 * d * h as f64 * i as f64 / rate).sin() / h as f64;
                    }
                }
            }
            x[i] = (0.02 * v) as f32;
        }
        x
    }

    #[test]
    fn anvil190gx_comp_sits_before_the_curve() {
        assert_eq!(Tuning::default().comp_pre, 1);
        // Comp + Drive 50 % (Soft), the 1 kHz staircase
        let p = params(&[(param::COMP, 1.0), (param::DRIVE, 0.5)]);
        assert!((sine_out(&p, -36.0, 1000.0, 0.0) - (-16.03)).abs() < 0.5);
        assert!((sine_out(&p, -24.0, 1000.0, 0.0) - (-5.03)).abs() < 0.5);
        assert!((sine_out(&p, -12.0, 1000.0, 0.0) - (-1.16)).abs() < 0.5);
        // Comp + Trim -12 dB
        let t = params(&[(param::COMP, 1.0), (param::TRIM, trim_value(-12.0))]);
        assert!((sine_out(&t, -36.0, 1000.0, 0.0) - (-34.90)).abs() < 0.3 && (sine_out(&t, -12.0, 1000.0, 0.0) - (-11.08)).abs() < 0.3 && (sine_out(&t, 0.0, 1000.0, 0.0) - (-4.96)).abs() < 0.4);
    }

    #[test]
    fn anvil190gx_dry_wet_blends_the_raw_input_with_comp_on() {
        let n = 48000;
        let mut x = vec![0f32; n];
        for i in 0..n {
            x[i] = (0.4 * (2.0 * PI * 1000.0 * i as f64 / 48000.0).sin() * (i as f64 / 4800.0).min(1.0)) as f32;
        }
        let wet = run(&params(&[(param::COMP, 1.0)]), &x, 48000.0);
        let half = run(&params(&[(param::COMP, 1.0), (param::DRY_WET, 0.5)]), &x, 48000.0);
        let mut worst = 0.0f64;
        for i in 1000..half.len() {
            worst = worst.max((half[i] as f64 - (0.5 * x[i] as f64 + 0.5 * wet[i] as f64)).abs());
        }
        assert!(worst < 1.0e-5);
    }

    #[test]
    fn anvil190gx_boom_amount_sets_the_ring() {
        // small-signal lift at 50 Hz (decay 1.0) grows with the amount
        let at = |amount: f32| rel_gain(&params(&[(param::BOOM, amount), (param::BOOM_FREQ, boom_hz_value(50.0)), (param::BOOM_DECAY, 1.0)]), 50.0);
        let g25 = at(0.25);
        let g50 = at(0.5);
        let g100 = at(1.0);
        assert!(g25 > 2.0 && g25 < 7.0);
        assert!((g50 - 14.1).abs() < 2.5);
        assert!(g100 > 20.0);
        // the ring after an impulse lasts at 1.0
        let mut x = vec![0f32; 48000 * 2];
        x[4800] = 1.0;
        let y = run(&params(&[(param::BOOM, 1.0), (param::BOOM_FREQ, boom_hz_value(50.0)), (param::BOOM_DECAY, 1.0)]), &x, 48000.0);
        let early = rms_db(&y, 4800 + 960, 4800 + 960 + 2400);
        let late = rms_db(&y, 4800 + 14400, 4800 + 14400 + 2400);
        assert!(early - late < 25.0);
    }

    #[test]
    fn anvil190gx_soft_75_and_type_eq_depth() {
        // Soft 75 %: small signal +10.22 dB, 0 dBFS folds below -5 dBFS
        let s75 = params(&[(param::DRIVE, 0.75)]);
        assert!((sine_out(&s75, -60.0, 1000.0, 0.0) - (-60.0 + 10.22)).abs() < 0.15);
        assert!(sine_out(&s75, 0.0, 1000.0, 0.0) < -5.0);
        // Medium 50 %: no dip around 180 Hz yet
        let m50 = params(&[(param::DRIVE, 0.5), (param::DRIVE_TYPE, 0.5)]);
        let m0 = params(&[(param::DRIVE_TYPE, 0.5)]);
        let dip = (rel_gain(&m50, 180.0) - rel_gain(&m0, 180.0)) - (rel_gain(&m50, 1000.0) - rel_gain(&m0, 1000.0));
        assert!(dip.abs() < 1.5);
    }

    #[test]
    fn anvil190gx_rate_independent() {
        // the same settings on the pad at 44.1 / 48 / 96 kHz agree within 0.25 dB
        let p = params(&[(param::DRIVE, 0.5), (param::COMP, 1.0), (param::BOOM, 0.5), (param::TRANSIENTS, transients_value(-0.5))]);
        let rates = [44100.0, 48000.0, 96000.0];
        let mut level = [0.0f64; 3];
        for (k, rate) in rates.iter().enumerate() {
            let y = run(&p, &pad(*rate, 1.5), *rate);
            level[k] = rms_db(&y, (*rate * 0.5) as usize, (*rate * 1.4) as usize);
        }
        assert!((level[0] - level[1]).abs() < 0.25 && (level[2] - level[1]).abs() < 0.25);
    }

    #[test]
    fn anvil190gx_transients_move_a_steady_pad() {
        // a sustained pad's rms re the neutral device: -1.0 -> -3.92 dB, +0.25 -> +1.15 dB;
        // Anvil Bus holds the direction with part of the depth
        let x = pad(48000.0, 1.5);
        let level = |t: f64| {
            let y = run(&params(&[(param::TRANSIENTS, transients_value(t))]), &x, 48000.0);
            rms_db(&y, 24000, 67200)
        };
        let neutral = level(0.0);
        assert!(level(-1.0) - neutral < -0.4);
        assert!(level(0.25) - neutral > 0.3);
    }

    // Not portable in this crate: `anvil190fk_live_drum_buss_imports_onto_anvil_bus` (the ALS
    // translator, Song.h slots and the rack), `presets::factory` and `plugui::layoutFor` of
    // `anvil190fk_is_a_registered_built_in` (the preset / plugin-layout subsystems).
}

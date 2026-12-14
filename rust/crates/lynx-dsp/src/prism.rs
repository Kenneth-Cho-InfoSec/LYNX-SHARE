//! Port of the Prism Multiband engine of `src/core/DynamicsSuite.{h,cpp}` (REA_rodada108,
//! rounds 128–190mg): 4–6-band dynamics (compress / expand, downward or upward by the sign of
//! the range), crossovers 12/24/48 dB/oct (per-crossover and free-layout continuous slopes),
//! transparent at rest, per-band level/pan/solo/look-ahead, the three phase modes (linear FIR,
//! classic dynamic, minimum phase), the measured Dynamic-phase engine on `MinPhaseBand`
//! (round 147), the measured detector (round 150/152), audition, external/free side chains,
//! oversampling, revision 1's Pro-MB detector graph (round 190lg) and the C4/C6 law engine
//! (round 190mg/mm). Parameters are 0..1 in the model; hidden revision indices (157+) are
//! included as constants though they have no `info()` entry, exactly as in the C++.
//!
//! The C++ lab-only `LYNX_MBLAB` scaling hooks are omitted (never in a product build).

use crate::biquad::Biquad;
use crate::dynamics_suite::crest::{v2_step, SlidingMax, V2Cache, V2Follow};
use crate::dynamics_suite::{
    block_peak, coef, hz_text, knee_curve, ms_text, pick, ratio_law, ratio_text, LiveMeters, MonoDelay,
    StereoDelay,
};
use crate::effects::{Effect, EffectInfo, EffectParamInfo, EffectParams};
use crate::fast_math;
use crate::lr_crossover::LrSplit;
use crate::minphase::{band_magnitude_m, dynamic_side_code, warp, Band};
use crate::mixsuite::{db_to_gain, gain_to_db, lin, log_map, on, PI};
use crate::oversampler::Oversampler;
use crate::parametric_eq_fl::FftConvolver;
use std::any::Any;

pub const BANDS: usize = 6;
pub const LEGACY_BANDS: usize = 4;
pub const FIELDS_PER_BAND: usize = 10;
// band fields
pub const F_THRESHOLD: usize = 0;
pub const F_RATIO: usize = 1;
pub const F_RANGE: usize = 2;
pub const F_MODE: usize = 3;
pub const F_KNEE: usize = 4;
pub const F_ATTACK: usize = 5;
pub const F_RELEASE: usize = 6;
pub const F_LEVEL: usize = 7;
pub const F_ENABLED: usize = 8;
pub const F_SOLO: usize = 9;
// globals
pub const XOVER1: usize = 40;
pub const XOVER2: usize = 41;
pub const XOVER3: usize = 42;
pub const SLOPE: usize = 43;
pub const LOOKAHEAD: usize = 44;
pub const MIX: usize = 45;
pub const INPUT: usize = 46;
pub const OUTPUT: usize = 47;
pub const BAND_LOOKAHEAD0: usize = 48;
pub const BAND5: usize = 52;
pub const XOVER4: usize = 72;
pub const XOVER5: usize = 73;
pub const BAND_LOOKAHEAD4: usize = 74;
pub const BAND_LOOKAHEAD5: usize = 75;
pub const BAND_COUNT_PARAM: usize = 76;
pub const BAND_PAN0: usize = 77;
pub const SC_EXTERNAL: usize = 83;
pub const PROCESSING_MODE: usize = 84;
pub const OVERSAMPLING: usize = 85;
pub const PAN_MODE: usize = 86;
pub const DYNAMIC_ENGINE: usize = 87;
pub const BAND_LINK0: usize = 88;
pub const BAND_LINK_MODE0: usize = 94;
pub const BAND_SC_FREE0: usize = 100;
pub const BAND_SC_LOW0: usize = 106;
pub const BAND_SC_HIGH0: usize = 112;
pub const XOVER_SLOPE0: usize = 118;
pub const BAND_LAYOUT: usize = 123;
pub const BAND_LO0: usize = 124;
pub const BAND_HI0: usize = 130;
pub const BAND_LO_SLOPE0: usize = 136;
pub const BAND_HI_SLOPE0: usize = 142;
pub const BAND_SC_INPUT0: usize = 148;
pub const DETECTOR_LAW: usize = 154;
pub const REV152: usize = 155;
pub const AUDITION: usize = 156;
pub const COUNT: usize = 157;
pub const REVISION: usize = 157;
pub const LOOKAHEAD_SWITCH: usize = 158;
pub const C4_LAW: usize = 159;
pub const C4Q: usize = 160;
pub const C6_FLOAT0: usize = 161;
pub const C6_ON: usize = 0;
pub const C6_FREQ: usize = 1;
pub const C6_WIDTH: usize = 2;
pub const C6_THR: usize = 3;
pub const C6_RANGE: usize = 4;
pub const C6_GAIN: usize = 5;
pub const C6_ATT: usize = 6;
pub const C6_REL: usize = 7;
pub const C6_FIELDS: usize = 8;
pub const MAX_SEGMENTS: usize = 2 * BANDS + 1;

pub fn param(band: usize, field: usize) -> usize {
    if band < LEGACY_BANDS {
        band * FIELDS_PER_BAND + field
    } else {
        BAND5 + (band - LEGACY_BANDS) * FIELDS_PER_BAND + field
    }
}
pub fn crossover_param(k: usize) -> usize {
    if k < 3 { XOVER1 + k } else { XOVER4 + (k - 3) }
}
pub fn band_lookahead_param(b: usize) -> usize {
    if b < LEGACY_BANDS { BAND_LOOKAHEAD0 + b } else { BAND_LOOKAHEAD4 + (b - LEGACY_BANDS) }
}
pub fn band_pan_param(b: usize) -> usize {
    BAND_PAN0 + b
}
pub fn band_meter(b: usize) -> usize {
    if b < LEGACY_BANDS { b } else { 6 + (b - LEGACY_BANDS) }
}
pub fn band_level_meter(b: usize) -> usize {
    8 + b
}
pub fn c6_param(band: usize, field: usize) -> usize {
    C6_FLOAT0 + C6_FIELDS * band + field
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Linear = 0,
    Dynamic = 1,
    Minimum = 2,
}

pub fn threshold_db(v: f32) -> f64 {
    -90.0 * (1.0 - (v.clamp(0.0, 1.0) as f64).sqrt())
}
pub fn threshold_value(db: f64) -> f32 {
    let u = 1.0 - (-db / 90.0).clamp(0.0, 1.0);
    (u * u) as f32
}
pub fn ratio_of(v: f32) -> f64 {
    ratio_law(v)
}
pub fn is_infinite_ratio(v: f32) -> bool {
    v >= 1.0
}
pub fn audition_band(p: &EffectParams) -> i32 {
    ((p[AUDITION].clamp(0.0, 1.0) as f64) * (BANDS as f64)).round_ties_even() as i32 - 1
}
pub fn level_meter_value(db: f64) -> f32 {
    ((db + 120.0) / 120.0).clamp(0.0, 1.0) as f32
}
pub fn level_meter_db(v: f32) -> f64 {
    (v as f64) * 120.0 - 120.0
}
pub fn range_db(v: f32) -> f64 {
    lin(v, -30.0, 30.0)
}
pub fn knee_db(v: f32) -> f64 {
    lin(v, 0.0, 48.0)
}
pub fn attack_ms(v: f32) -> f64 {
    0.11 + 89.0 * (v.clamp(0.0, 1.0) as f64).powf(3.9)
}
pub fn release_ms(v: f32) -> f64 {
    130.0 + 3500.0 * (v.clamp(0.0, 1.0) as f64).powf(3.0)
}
pub fn level_db(v: f32) -> f64 {
    lin(v, -30.0, 30.0)
}
pub fn crossover_hz(v: f32) -> f64 {
    log_map(v, 30.0, 18000.0)
}
pub fn crossover_value(hz: f64) -> f32 {
    log_value(hz.clamp(30.0, 18000.0), 30.0, 18000.0)
}
fn log_value(x: f64, lo: f64, hi: f64) -> f32 {
    ((x / lo).ln() / (hi / lo).ln()).clamp(0.0, 1.0) as f32
}
pub fn slope_db_oct(v: f32) -> i32 {
    const S: [i32; 3] = [12, 24, 48];
    S[pick(v, 3) as usize]
}
pub fn lookahead_ms(v: f32) -> f64 {
    lin(v, 0.0, 20.0)
}
pub fn trim_db(v: f32) -> f64 {
    lin(v, -36.0, 36.0)
}
pub fn phase_of(v: f32) -> Phase {
    match pick(v, 3) {
        0 => Phase::Linear,
        1 => Phase::Dynamic,
        _ => Phase::Minimum,
    }
}
pub fn measured_dynamic(p: &EffectParams) -> bool {
    on(p[DYNAMIC_ENGINE])
}
pub fn link_amount(v: f32) -> f64 {
    (2.0 * (v as f64)).clamp(0.0, 1.0)
}
pub fn link_only(v: f32) -> f64 {
    (2.0 * (v as f64) - 1.0).clamp(0.0, 1.0)
}
pub fn sc_filter_hz(v: f32) -> f64 {
    30.0 * 1000.0f64.powf(v.clamp(0.0, 1.0) as f64)
}
pub fn crossover_slope_db_oct(p: &EffectParams, k: i32) -> i32 {
    const OWN: [i32; 4] = [0, 12, 24, 48];
    let idx = (XOVER_SLOPE0 + (k.clamp(0, (BANDS - 2) as i32) as usize)) as usize;
    let s = OWN[pick(p[idx], 4) as usize];
    if s > 0 { s } else { slope_db_oct(p[SLOPE]) }
}
pub fn crossover_slope_value(db_oct: i32) -> f32 {
    if db_oct <= 0 {
        0.0
    } else if db_oct <= 12 {
        1.0 / 3.0
    } else if db_oct <= 24 {
        2.0 / 3.0
    } else {
        1.0
    }
}
pub fn sc_filter_value(hz: f64) -> f32 {
    ((hz.max(1.0) / 30.0).ln() / 1000.0f64.ln()).clamp(0.0, 1.0) as f32
}
pub fn oversampling_of(v: f32) -> i32 {
    1 << pick(v, 3)
}
pub fn linear_fft_size(sample_rate: f64) -> i32 {
    let mut n = 4096;
    let mut r = 50000.0;
    while sample_rate > r && n < 16384 {
        n *= 2;
        r *= 2.0;
    }
    n
}
pub fn linear_latency(sample_rate: f64) -> i32 {
    3 * linear_fft_size(sample_rate) / 4
}
pub fn free_layout(p: &EffectParams) -> bool {
    on(p[BAND_LAYOUT])
}
pub fn edge_hz(v: f32) -> f64 {
    30.0 * 1000.0f64.powf(v.clamp(0.0, 1.0) as f64)
}
pub fn edge_value(hz: f64) -> f32 {
    ((hz.max(1.0) / 30.0).ln() / 1000.0f64.ln()).clamp(0.0, 1.0) as f32
}
pub fn slope_of_value(v: f32) -> f64 {
    let x = v.clamp(0.0, 1.0) as f64;
    if x < 0.25 { 6.0 + 24.0 * x } else { 48.0 * x }
}
pub fn slope_value(db_oct: f64) -> f32 {
    let d = db_oct.clamp(6.0, 48.0);
    (if d < 12.0 { (d - 6.0) / 24.0 } else { d / 48.0 }) as f32
}
pub fn iir_slope(db_oct: f64) -> i32 {
    const S: [i32; 5] = [6, 12, 24, 36, 48];
    let code = dynamic_side_code(db_oct);
    S[if code == 1 { 0 } else { (code / 2) as usize }]
}
pub fn measured_detector(p: &EffectParams) -> bool {
    on(p[DETECTOR_LAW])
}
pub fn c4_law_value(opto: bool) -> f32 {
    if opto { 0.25 } else { 0.125 }
}
pub fn c4_active(p: &EffectParams) -> bool {
    ((p[C4_LAW].clamp(0.0, 1.0) as f64) * 8.0).round_ties_even() as i32 >= 1
}
pub fn c4_opto(p: &EffectParams) -> bool {
    ((p[C4_LAW].clamp(0.0, 1.0) as f64) * 8.0).round_ties_even() as i32 == 2
}
pub fn c4_q_value(q: f64) -> f32 {
    ((q - 0.1) / 0.65).clamp(0.0, 1.0) as f32
}
pub fn c4_q_of(p: &EffectParams) -> f64 {
    if p[C4Q] <= 0.0 { 0.6 } else { 0.1 + 0.65 * (p[C4Q].clamp(0.0, 1.0) as f64) }
}
pub fn c6_freq_value(hz: f64) -> f32 {
    ((hz.max(16.0) / 16.0).ln() / (21357.0f64 / 16.0).ln()).clamp(0.0, 1.0) as f32
}
pub fn c6_width_value(q: f64) -> f32 {
    ((q.max(0.35) / 0.35).ln() / (60.0f64 / 0.35).ln()).clamp(0.0, 1.0) as f32
}
pub fn c4_attack_value(ms: f64) -> f32 {
    ((ms.max(0.5) / 0.5).ln() / 1000.0f64.ln()).clamp(0.0, 1.0) as f32
}
pub fn c4_release_value(ms: f64) -> f32 {
    ((ms.max(5.0) / 5.0).ln() / 1000.0f64.ln()).clamp(0.0, 1.0) as f32
}
pub fn c4_lookahead(sample_rate: f64) -> i32 {
    if sample_rate <= 50000.0 { 64 } else if sample_rate <= 100000.0 { 128 } else { 256 }
}
pub fn band_count(p: &EffectParams) -> i32 {
    1 + pick(p[BAND_COUNT_PARAM], BANDS as i32)
}
pub fn band_count_value(n: i32) -> f32 {
    ((n.clamp(1, BANDS as i32) - 1) as f32) / ((BANDS - 1) as f32)
}
pub fn pan_of(v: f32) -> f64 {
    ((v as f64) * 2.0 - 1.0).clamp(-1.0, 1.0)
}
pub fn crossovers(p: &EffectParams) -> [f64; BANDS - 1] {
    let mut f = [0.0f64; BANDS - 1];
    for k in 0..BANDS - 1 {
        f[k] = crossover_hz(p[crossover_param(k)]);
        if k > 0 {
            f[k] = f[k].max(f[k - 1] * 1.05);
        }
    }
    f
}
pub fn slope_order(db_oct: i32) -> i32 {
    if db_oct <= 12 { 1 } else if db_oct <= 24 { 2 } else { 4 }
}

#[derive(Clone, Debug)]
pub struct Layout {
    pub segments: i32,
    pub xover_hz: [f64; MAX_SEGMENTS - 1],
    pub xover_slope: [f64; MAX_SEGMENTS - 1],
    pub band_of: [i32; MAX_SEGMENTS],
    pub segment_of: [i32; BANDS],
    pub lo_hz: [f64; BANDS],
    pub hi_hz: [f64; BANDS],
    pub lo_slope: [f64; BANDS],
    pub hi_slope: [f64; BANDS],
}
impl Default for Layout {
    fn default() -> Self {
        Self {
            segments: 1,
            xover_hz: [0.0; MAX_SEGMENTS - 1],
            xover_slope: [0.0; MAX_SEGMENTS - 1],
            band_of: [0; MAX_SEGMENTS],
            segment_of: [-1; BANDS],
            lo_hz: [0.0; BANDS],
            hi_hz: [0.0; BANDS],
            lo_slope: [0.0; BANDS],
            hi_slope: [0.0; BANDS],
        }
    }
}

pub fn layout_of(p: &EffectParams) -> Layout {
    let mut l = Layout::default();
    let nb = band_count(p);
    if !free_layout(p) {
        let f = crossovers(p);
        l.segments = nb;
        for k in 0..(nb - 1) {
            l.xover_hz[k as usize] = f[k as usize];
            l.xover_slope[k as usize] = crossover_slope_db_oct(p, k) as f64;
        }
        for b in 0..nb {
            let b = b as usize;
            l.band_of[b] = b as i32;
            l.segment_of[b] = b as i32;
            l.lo_hz[b] = if b > 0 { f[b - 1] } else { 0.0 };
            l.hi_hz[b] = if (b as i32) < nb - 1 { f[b] } else { 0.0 };
            l.lo_slope[b] = if b > 0 { l.xover_slope[b - 1] } else { 24.0 };
            l.hi_slope[b] = if (b as i32) < nb - 1 { l.xover_slope[b] } else { 24.0 };
        }
        return l;
    }
    let mut order: Vec<usize> = (0..nb).map(|b| b as usize).collect();
    order.sort_by(|&a, &c| {
        edge_hz(p[BAND_LO0 + a])
            .partial_cmp(&edge_hz(p[BAND_LO0 + c]))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut seg = 0usize;
    let mut nx = 0usize;
    let mut cursor = 0.0f64;
    let mut open = false;
    for &b in order.iter() {
        if open {
            break;
        }
        let mut lo = edge_hz(p[BAND_LO0 + b]);
        let mut hi = edge_hz(p[BAND_HI0 + b]);
        let ls = slope_of_value(p[BAND_LO_SLOPE0 + b]);
        let hs = slope_of_value(p[BAND_HI_SLOPE0 + b]);
        if lo <= 30.5 {
            lo = 0.0;
        }
        if cursor > 0.0 {
            lo = lo.max(cursor);
        }
        let has_hi = hi < 29500.0;
        if has_hi && lo > 0.0 {
            hi = hi.max(lo * (if on(p[REV152]) { 1.7411011265922482 } else { 1.05 }));
        }
        if lo > 0.0 && (seg == 0 || lo > cursor * 1.0001) {
            l.band_of[seg] = -1;
            seg += 1;
            l.xover_hz[nx] = lo;
            l.xover_slope[nx] = ls;
            nx += 1;
        }
        l.segment_of[b] = seg as i32;
        l.band_of[seg] = b as i32;
        seg += 1;
        l.lo_hz[b] = lo;
        l.lo_slope[b] = ls;
        l.hi_slope[b] = hs;
        if has_hi {
            l.hi_hz[b] = hi;
            l.xover_hz[nx] = hi;
            l.xover_slope[nx] = hs;
            nx += 1;
            cursor = hi;
        } else {
            open = true;
        }
    }
    if !open {
        l.band_of[seg] = -1;
        seg += 1;
    }
    l.segments = (seg as i32).max(1);
    l
}

fn soft_range(x: f64, range: f64) -> f64 {
    let w = 12.0f64.min(2.0 * range);
    if w <= 0.0 {
        return 0.0;
    }
    if x <= range - 0.5 * w {
        return x;
    }
    if x >= range + 0.5 * w {
        return range;
    }
    let d = x - range + 0.5 * w;
    x - d * d / (2.0 * w)
}

#[derive(Clone, Copy, Debug)]
pub struct CurveParams {
    pub thr: f64,
    pub r: f64,
    pub rng: f64,
    pub kn: f64,
    pub squeeze: f64,
    pub expand: bool,
}
impl Default for CurveParams {
    fn default() -> Self {
        Self { thr: 0.0, r: 1.0, rng: 0.0, kn: 0.0, squeeze: 0.0, expand: false }
    }
}

pub fn curve_params(p: &EffectParams, b: usize) -> CurveParams {
    let at = |f: usize| p[param(b, f)];
    let mut c = CurveParams::default();
    c.thr = threshold_db(at(F_THRESHOLD));
    c.r = ratio_of(at(F_RATIO));
    c.rng = range_db(at(F_RANGE));
    c.kn = knee_db(at(F_KNEE));
    c.expand = on(at(F_MODE));
    c.squeeze = if is_infinite_ratio(at(F_RATIO)) { 1.0 } else { 1.0 - 1.0 / c.r };
    c
}

pub fn band_curve(c: &CurveParams, x: f64, soft: bool) -> f64 {
    let (thr, r, rng, kn, squeeze) = (c.thr, c.r, c.rng, c.kn, c.squeeze);
    if rng.abs() < 0.01 {
        return 0.0;
    }
    let limit = |v: f64| if soft { soft_range(v, rng.abs()) } else { rng.abs().min(v) };
    if !c.expand {
        if rng < 0.0 {
            return -limit(knee_curve(x - thr, squeeze, kn));
        }
        return limit(knee_curve(thr - x, squeeze, kn));
    }
    if rng < 0.0 {
        return -limit(knee_curve(thr - x, r - 1.0, kn));
    }
    limit(knee_curve(x - thr, squeeze, kn))
}

pub fn band_curve_p(p: &EffectParams, b: usize, x: f64, soft: bool) -> f64 {
    band_curve(&curve_params(p, b), x, soft)
}

fn measured_law(table: &[f64; 7], v: f32) -> f64 {
    const AT: [f64; 7] = [0.0, 0.1, 0.2, 0.35, 0.5, 0.75, 1.0];
    let x = (v.clamp(0.0, 1.0)) as f64;
    let mut k = 0usize;
    while k < 5 && x > AT[k + 1] {
        k += 1;
    }
    let t = (x - AT[k]) / (AT[k + 1] - AT[k]);
    (table[k].ln() + (table[k + 1].ln() - table[k].ln()) * t).exp()
}
const MEASURED_ATTACK: [f64; 7] = [0.065, 0.081, 0.166, 1.22, 8.35, 35.2, 99.4];
const MEASURED_ATTACK_LEVEL: [f64; 7] = [0.012, 0.012, 0.022, 0.092, 0.418, 0.539, 1.302];
const MEASURED_GAIN_ATTACK: [f64; 7] = [0.134, 0.166, 0.695, 6.95, 30.3, 115.6, 271.3];
const MEASURED_GAIN_ATTACK_K: [f64; 7] = [0.0, 0.0, 0.0, 0.66, 0.84, 0.36, 0.0];
fn measured_linear(table: &[f64; 7], v: f32) -> f64 {
    const AT: [f64; 7] = [0.0, 0.1, 0.2, 0.35, 0.5, 0.75, 1.0];
    let x = (v.clamp(0.0, 1.0)) as f64;
    let mut k = 0usize;
    while k < 5 && x > AT[k + 1] {
        k += 1;
    }
    table[k] + (table[k + 1] - table[k]) * (x - AT[k]) / (AT[k + 1] - AT[k])
}
const MEASURED_RELEASE1: [f64; 7] = [8.5, 9.2, 56.0, 123.0, 172.0, 298.0, 905.0];
const MEASURED_RELEASE2: [f64; 7] = [103.0, 104.0, 125.0, 176.0, 243.0, 681.0, 2449.0];

fn linear_share(wl: f64, wh: f64, ml: f64, mh: f64, w: f64) -> f64 {
    let mut a = 1.0;
    if wh > 0.0 {
        a /= 1.0 + (w / wh).powf(mh);
    }
    if wl > 0.0 {
        let x = (w / wl).powf(ml);
        a *= x / (1.0 + x);
    }
    a
}

fn analog_bin(w: f64, fc_hz: f64, sr: f64) -> f64 {
    let wc = 2.0 * PI * fc_hz.min(sr * 0.45) / sr;
    2.0 * (w / wc * (0.5 * wc).tan()).atan()
}

pub fn band_static_db(p: &EffectParams, b: i32, input_db: f64) -> f64 {
    if !on(p[param(b as usize, F_ENABLED)]) {
        return 0.0;
    }
    band_curve_p(p, b as usize, input_db, measured_detector(p))
        + level_db(p[param(b as usize, F_LEVEL)])
}

type Cx = (f64, f64);
fn cx_mul(a: Cx, b: Cx) -> Cx {
    (a.0 * b.0 - a.1 * b.1, a.0 * b.1 + a.1 * b.0)
}
fn cx_abs(a: Cx) -> f64 {
    (a.0 * a.0 + a.1 * a.1).sqrt()
}

pub fn response_db(p: &EffectParams, band_gain_db: &[f64; BANDS], sample_rate: f64, hz: f64) -> f64 {
    let l = layout_of(p);
    let ns = l.segments;
    let w = 2.0 * PI * hz / sample_rate;
    let seg_gain = |k: usize| -> f64 {
        if l.band_of[k] >= 0 {
            band_gain_db[l.band_of[k] as usize]
        } else {
            0.0
        }
    };
    let mut band: [Cx; MAX_SEGMENTS] = [(0.0, 0.0); MAX_SEGMENTS];
    let mut rest: Cx = (1.0, 0.0);
    for k in 0..(ns - 1) {
        let k = k as usize;
        let mut s = LrSplit::default();
        s.design(sample_rate, l.xover_hz[k], iir_slope(l.xover_slope[k]));
        let rl = s.response(false, w);
        band[k] = cx_mul(rest, (rl.re, rl.im));
        let rh = s.response(true, w);
        rest = cx_mul(rest, (rh.re, rh.im));
    }
    band[(ns - 1) as usize] = rest;
    let mode = phase_of(p[PROCESSING_MODE]);
    let nb = band_count(p) as usize;
    let mut solo = false;
    for b in 0..nb {
        solo = solo || on(p[param(b, F_SOLO)]);
    }
    let om = warp(hz, sample_rate);
    let w_of = |edge: f64| if edge > 0.0 { warp(edge.min(sample_rate * 0.45), sample_rate) } else { 0.0 };
    if mode == Phase::Linear && free_layout(p) {
        let mut y: Cx = if solo { (0.0, 0.0) } else { (1.0, 0.0) };
        for b in 0..nb {
            if l.segment_of[b] < 0 {
                continue;
            }
            let a = linear_share(
                l.lo_hz[b].max(0.0),
                l.hi_hz[b].max(0.0),
                l.lo_slope[b] / 6.0,
                l.hi_slope[b] / 6.0,
                hz,
            );
            let g = db_to_gain(band_gain_db[b]);
            if solo {
                if on(p[param(b, F_SOLO)]) {
                    y.0 += g * a;
                }
            } else {
                y.0 += (g - 1.0) * a;
            }
        }
        return gain_to_db(cx_abs(y)) + trim_db(p[OUTPUT]);
    }
    if mode == Phase::Linear {
        let mut restm = 1.0f64;
        for k in 0..(ns - 1) {
            let k = k as usize;
            let mut s = LrSplit::default();
            s.design(sample_rate, l.xover_hz[k], iir_slope(l.xover_slope[k]));
            let wk = analog_bin(w, l.xover_hz[k], sample_rate);
            let rl = s.response(false, wk);
            let rh = s.response(true, wk);
            band[k] = (restm * rl.norm(), 0.0);
            restm *= rh.norm();
        }
        band[(ns - 1) as usize] = (restm, 0.0);
    } else if mode == Phase::Minimum {
        for k in 0..(ns - 2) {
            for j in (k + 1)..(ns - 1) {
                let (k, j) = (k as usize, j as usize);
                let mut s = LrSplit::default();
                s.design(sample_rate, l.xover_hz[j], iir_slope(l.xover_slope[j]));
                let rl = s.response(false, w);
                let rh = s.response(true, w);
                let sum = (rl.re + rh.re, rl.im + rh.im);
                band[k] = cx_mul(band[k], sum);
            }
        }
    }
    if mode == Phase::Dynamic && measured_dynamic(p) && !solo {
        let mut m = 1.0f64;
        for b in 0..nb {
            if l.segment_of[b] < 0 {
                continue;
            }
            m *= band_magnitude_m(
                w_of(l.lo_hz[b]),
                w_of(l.hi_hz[b]),
                dynamic_side_code(l.lo_slope[b]),
                dynamic_side_code(l.hi_slope[b]),
                db_to_gain(band_gain_db[b]),
                om,
                on(p[REV152]),
            );
        }
        return gain_to_db(m.abs()) + trim_db(p[OUTPUT]);
    }
    let mut y: Cx = if solo || mode == Phase::Minimum { (0.0, 0.0) } else { (1.0, 0.0) };
    for k in 0..ns {
        let k = k as usize;
        let bi = l.band_of[k];
        let g = db_to_gain(seg_gain(k));
        if solo {
            if bi >= 0 && on(p[param(bi as usize, F_SOLO)]) {
                let t = cx_mul(band[k], (g, 0.0));
                y.0 += t.0;
                y.1 += t.1;
            }
        } else if mode == Phase::Minimum {
            let t = cx_mul(band[k], (g, 0.0));
            y.0 += t.0;
            y.1 += t.1;
        } else {
            let t = cx_mul(band[k], (g - 1.0, 0.0));
            y.0 += t.0;
            y.1 += t.1;
        }
    }
    gain_to_db(cx_abs(y)) + trim_db(p[OUTPUT])
}

// ---- revision 1 (round 190lg) ----
pub fn mb_release_s(v: f32) -> f64 {
    let x = (v.clamp(0.0, 1.0)) as f64;
    let step = |t: f64| 1.0 / (1.0 + (-(t - 0.878) / 0.044).exp());
    let (lo, hi) = (step(0.0), step(1.0));
    0.005 + 1.64 * x.powf(1.87) + (4.995 - 1.64) * (step(x) - lo) / (hi - lo)
}
pub fn mb_lead_ms(lo_hz: f64, hi_hz: f64, own_ms: f64) -> f64 {
    let lo = if lo_hz > 0.0 { lo_hz } else { 20.0 };
    let hi = if hi_hz > 0.0 { hi_hz } else { 30000.0 };
    (500.0 / (lo * hi).sqrt().max(100.0) + own_ms).clamp(0.1, 20.0)
}
pub fn mb_reduction(over: f64, squeeze: f64, knee: f64, range: f64, soft: f64) -> f64 {
    let mut g = knee_curve(over, squeeze, knee);
    if soft > 1.1920928955078125e-07 {
        let v = range - g;
        if v >= -0.5 * soft && v <= 0.5 * soft {
            g = range - (0.5 * soft + v) / soft * ((0.5 * soft + v) / soft) * (0.5 * soft);
        }
    }
    g.max(0.0).min(range)
}
pub fn mb_below(under: f64, slope: f64, knee: f64) -> f64 {
    if under <= 0.0 {
        return 0.0;
    }
    let mut v = under - 0.5 * knee;
    if knee > 1.1920928955078125e-07 && v <= 0.5 * knee {
        v = under / knee * (under / knee) * (0.5 * knee);
    }
    mb_reduction(v * slope, 1.0, 0.0, 36.0, knee)
}

#[derive(Clone, Debug)]
pub struct MbDetector {
    pub hold: SlidingMax,
    pub lp1: f64,
    pub lp2: f64,
    pub a: f64,
    pub b: f64,
    pub ka: V2Cache,
    pub kb: V2Cache,
}
impl Default for MbDetector {
    fn default() -> Self {
        Self { hold: SlidingMax::default(), lp1: 0.0, lp2: 0.0, a: 0.0, b: 0.0, ka: V2Cache::default(), kb: V2Cache::default() }
    }
}
impl MbDetector {
    pub fn reset(&mut self) {
        self.hold.clear();
        self.lp1 = 0.0;
        self.lp2 = 0.0;
        self.a = 0.0;
        self.b = 0.0;
        self.ka = V2Cache::default();
        self.kb = V2Cache::default();
    }
}

#[derive(Clone, Copy, Debug)]
pub struct MbBand {
    pub on: bool,
    pub inverted: bool,
    pub sign: f64,
    pub thr: f64,
    pub squeeze: f64,
    pub knee: f64,
    pub range: f64,
    pub soft: f64,
    pub slope: f64,
    pub scale: f64,
    pub rel_a: f64,
    pub rel: f64,
    pub hold_n: i32,
    pub lp_order: i32,
    pub lp: [f64; 5],
    pub fa: V2Follow,
    pub fb: V2Follow,
}
impl Default for MbBand {
    fn default() -> Self {
        Self {
            on: false,
            inverted: false,
            sign: -1.0,
            thr: 0.0,
            squeeze: 0.0,
            knee: 0.0,
            range: 0.0,
            soft: 12.0,
            slope: 1.0,
            scale: 1.0,
            rel_a: 0.0,
            rel: 0.0,
            hold_n: 0,
            lp_order: 2,
            lp: [1.0, 0.0, 0.0, 0.0, 0.0],
            fa: V2Follow::default(),
            fb: V2Follow::default(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct LongDelay {
    pub l: Vec<f32>,
    pub r: Vec<f32>,
    pub pos: i32,
    pub len: i32,
}
impl Default for LongDelay {
    fn default() -> Self {
        Self { l: Vec::new(), r: Vec::new(), pos: 0, len: 0 }
    }
}
impl LongDelay {
    pub fn allocate(&mut self, n: i32) {
        self.l = vec![0.0; (n + 1) as usize];
        self.r = vec![0.0; (n + 1) as usize];
        self.len = n;
        self.pos = 0;
    }
    pub fn reset(&mut self) {
        self.l.iter_mut().for_each(|v| *v = 0.0);
        self.r.iter_mut().for_each(|v| *v = 0.0);
        self.pos = 0;
    }
    pub fn process(&mut self, a: &mut f32, b: &mut f32) {
        if self.len == 0 || self.l.is_empty() {
            return;
        }
        let size = self.l.len() as i32;
        self.l[self.pos as usize] = *a;
        self.r[self.pos as usize] = *b;
        let mut rd = self.pos - self.len;
        if rd < 0 {
            rd += size;
        }
        *a = self.l[rd as usize];
        *b = self.r[rd as usize];
        self.pos += 1;
        if self.pos == size {
            self.pos = 0;
        }
    }
}

pub struct ScFilter {
    pub s: [Biquad; 4],
    pub bell: Biquad,
    pub lo: f64,
    pub hi: f64,
    pub rate: f64,
    pub use_hp: bool,
    pub use_lp: bool,
    pub use_bell: bool,
    pub law: bool,
}
impl Default for ScFilter {
    fn default() -> Self {
        Self { s: [Biquad::new(), Biquad::new(), Biquad::new(), Biquad::new()], bell: Biquad::new(), lo: -1.0, hi: -1.0, rate: 0.0, use_hp: false, use_lp: false, use_bell: false, law: false }
    }
}
impl ScFilter {
    fn narrow_law(octaves: f64) -> (f64, f64, f64) {
        const W: [f64; 5] = [0.32, 0.58, 1.0, 1.58, 3.0];
        const AV: [f64; 5] = [0.993, 0.992, 1.058, 0.984, 1.0];
        const GV: [f64; 5] = [16.94, 12.63, 4.85, 1.36, 0.0];
        const QV: [f64; 5] = [4.811, 2.567, 0.762, 0.195, 0.195];
        let x = octaves.clamp(W[0], W[4]);
        let mut k = 0usize;
        while k < 3 && x > W[k + 1] {
            k += 1;
        }
        let t = (x - W[k]) / (W[k + 1] - W[k]);
        (
            AV[k] + (AV[k + 1] - AV[k]) * t,
            GV[k] + (GV[k + 1] - GV[k]) * t,
            (QV[k].ln() + (QV[k + 1].ln() - QV[k].ln()) * t).exp(),
        )
    }
    pub fn design(&mut self, sample_rate: f64, lo_hz: f64, hi_hz: f64, measured: bool) {
        if lo_hz == self.lo && hi_hz == self.hi && sample_rate == self.rate && measured == self.law {
            return;
        }
        self.lo = lo_hz;
        self.hi = hi_hz;
        self.rate = sample_rate;
        self.law = measured;
        const BW: [f64; 2] = [0.54119610, 1.30656296];
        self.use_hp = lo_hz > 30.5;
        self.use_lp = hi_hz < sample_rate * 0.45;
        self.use_bell = false;
        let mut scale = 1.25f64;
        if measured {
            let oct = if self.use_hp && self.use_lp {
                ((hi_hz.max(lo_hz * 1.001)) / lo_hz).log2()
            } else {
                3.0
            };
            let (a, g, bq) = Self::narrow_law(oct);
            scale = a;
            if self.use_hp && self.use_lp && g > 0.01 {
                self.use_bell = true;
                self.bell.peaking(sample_rate, (lo_hz * hi_hz).sqrt().min(sample_rate * 0.45), bq, g);
            }
        }
        for k in 0..2 {
            self.s[k].filter(sample_rate, 1, lo_hz, BW[k] * scale);
            self.s[2 + k].filter(sample_rate, 0, hi_hz, BW[k] * scale);
        }
    }
    pub fn reset(&mut self) {
        for b in self.s.iter_mut() {
            b.reset();
        }
        self.bell.reset();
    }
    pub fn run(&mut self, l: &mut f32, r: &mut f32) {
        for k in 0..4 {
            if if k < 2 { self.use_hp } else { self.use_lp } {
                *l = self.s[k].process(*l, 0);
                *r = self.s[k].process(*r, 1);
            }
        }
        if self.use_bell {
            *l = self.bell.process(*l, 0);
            *r = self.bell.process(*r, 1);
        }
    }
}

// ---- the C4 law (round 190mg/mm) ----
pub mod c4 {
    use super::*;

    pub const BANDS_N: usize = 4;
    const KNEE_R: [f64; 9] = [-24.0, -18.0, -12.0, -6.0, -3.0, 3.0, 6.0, 12.0, 18.0];
    const KNEE_S: [f64; 9] = [0.1608, 0.2068, 0.2601, 0.3216, 0.3525, 0.4330, 0.4737, 0.5603, 0.6567];
    #[derive(Clone, Copy)]
    struct TimeLaw {
        attack_scale: f64,
        release_scale: f64,
        d: f64,
        pe: f64,
        q_fall_ms: f64,
        q_rise_ms: f64,
        vpow: f64,
        vexp: f64,
    }
    const C4_TIME: TimeLaw = TimeLaw {
        attack_scale: 0.999677,
        release_scale: 0.998302,
        d: 0.003912,
        pe: 0.005823,
        q_fall_ms: 149.78441,
        q_rise_ms: 56.044957,
        vpow: 4.015778,
        vexp: 4.006325,
    };
    pub const C6_Q_SCALE: f64 = 0.67;
    pub const C6_THR_DB: f64 = 0.0;
    const BOX_A: i32 = 27;
    const BOX_B: i32 = 38;

    pub fn k_of(range_db: f64, knee: f64) -> f64 {
        let r = range_db.clamp(KNEE_R[0], KNEE_R[8]);
        let mut i = 0usize;
        while i < 7 && r > KNEE_R[i + 1] {
            i += 1;
        }
        let t = (r - KNEE_R[i]) / (KNEE_R[i + 1] - KNEE_R[i]);
        let s = KNEE_S[i] + (KNEE_S[i + 1] - KNEE_S[i]) * t;
        0.5 * 2.0f64.powf(-range_db / 12.0) * (if knee > 0.0 { (s * (knee / 0.5).powf(0.78)).exp() } else { 1.0 })
    }

    #[derive(Clone, Copy, Debug)]
    pub struct Bq {
        pub b0: f64,
        pub b1: f64,
        pub b2: f64,
        pub a1: f64,
        pub a2: f64,
        pub z: [f64; 4],
    }
    impl Default for Bq {
        fn default() -> Self {
            Self { b0: 1.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0, z: [0.0; 4] }
        }
    }
    impl Bq {
        pub fn run(&mut self, x: f64) -> f64 {
            let y = self.b0 * x + self.b1 * self.z[0] + self.b2 * self.z[1] - self.a1 * self.z[2] - self.a2 * self.z[3];
            self.z[1] = self.z[0];
            self.z[0] = x;
            self.z[3] = self.z[2];
            self.z[2] = y;
            y
        }
        pub fn reset(&mut self) {
            self.z = [0.0; 4];
        }
    }

    #[derive(Clone, Copy, Debug, Default)]
    pub struct Crossover {
        pub lp_a: Bq,
        pub lp_b: Bq,
        pub ap: Bq,
    }
    impl Crossover {
        pub fn design(&mut self, fc: f64, q: f64, sr: f64) {
            let b = 1.0 / (q * q) - 2.0;
            let l2 = 0.5 * (-b + (b * b + 4.0).sqrt());
            let kk = 2.0 * sr;
            let w = kk * (PI * fc.clamp(10.0, 0.49 * sr) / sr).tan() / l2.sqrt();
            let al = kk / (q * w);
            let be = (kk / w) * (kk / w);
            let p0 = 1.0 + al + be;
            let p1 = (2.0 - 2.0 * be) / p0;
            let p2 = (1.0 - al + be) / p0;
            for s in [&mut self.lp_a, &mut self.lp_b] {
                s.a1 = p1;
                s.a2 = p2;
                s.b0 = 1.0 / p0;
                s.b1 = 2.0 / p0;
                s.b2 = 1.0 / p0;
            }
            self.ap.a1 = p1;
            self.ap.a2 = p2;
            self.ap.b0 = p2;
            self.ap.b1 = p1;
            self.ap.b2 = 1.0;
        }
        pub fn reset(&mut self) {
            self.lp_a.reset();
            self.lp_b.reset();
            self.ap.reset();
        }
    }

    const ONE: i64 = 1 << 40;
    const MAX_LA: usize = 256;
    const QCAP: usize = MAX_LA + 2;
    const MAX_BOX: usize = 160;
    const FLOAT_N: usize = 2;

    pub struct Engine {
        sr: f64,
        la: i32,
        box_len_a: i32,
        box_len_b: i32,
        dpos: i32,
        bpos_a: i32,
        bpos_b: i32,
        tick: i64,
        key: [f64; 4],
        xo: [[Crossover; 3]; 2],
        comp: [[Crossover; 3]; 2],
        delay: [[[f64; MAX_LA]; BANDS_N]; 2],
        s1: [f64; BANDS_N],
        s2: [f64; BANDS_N],
        gr: [f64; BANDS_N],
        inv_t: [f64; BANDS_N],
        kb: [f64; BANDS_N],
        c_knee: [f64; BANDS_N],
        mk: [f64; BANDS_N],
        c_att: [f64; BANDS_N],
        rel_ms: [f64; BANDS_N],
        opto: bool,
        active: [bool; BANDS_N],
        solo: [bool; BANDS_N],
        solo_any: bool,
        cq_fall: f64,
        cq_rise: f64,
        mix: f64,
        in_gain: f64,
        out_gain: f64,
        q_val: [[f64; QCAP]; BANDS_N],
        q_time: [[i64; QCAP]; BANDS_N],
        q_head: [i32; BANDS_N],
        q_tail: [i32; BANDS_N],
        box1: [[i64; MAX_BOX]; BANDS_N],
        box2: [[i64; MAX_BOX]; BANDS_N],
        acc1: [i64; BANDS_N],
        acc2: [i64; BANDS_N],
        float_any: bool,
        f_on: [bool; FLOAT_N],
        f_hz: [f64; FLOAT_N],
        f_q: [f64; FLOAT_N],
        fs1: [f64; FLOAT_N],
        fs2: [f64; FLOAT_N],
        fgr: [f64; FLOAT_N],
        f_inv_t: [f64; FLOAT_N],
        fkb: [f64; FLOAT_N],
        f_c_knee: [f64; FLOAT_N],
        fmk: [f64; FLOAT_N],
        f_att: [f64; FLOAT_N],
        f_rel: [f64; FLOAT_N],
        f_bp: [[Bq; FLOAT_N]; 2],
        f_delay: [[[f64; MAX_LA]; FLOAT_N]; 2],
        fq_val: [[f64; QCAP]; FLOAT_N],
        fq_time: [[i64; QCAP]; FLOAT_N],
        fq_head: [i32; FLOAT_N],
        fq_tail: [i32; FLOAT_N],
        fbox1: [[i64; MAX_BOX]; FLOAT_N],
        fbox2: [[i64; MAX_BOX]; FLOAT_N],
        facc1: [i64; FLOAT_N],
        facc2: [i64; FLOAT_N],
    }
    impl Default for Engine {
        fn default() -> Self {
            Self {
                sr: 48000.0,
                la: 64,
                box_len_a: BOX_A,
                box_len_b: BOX_B,
                dpos: 0,
                bpos_a: 0,
                bpos_b: 0,
                tick: 0,
                key: [0.0; 4],
                xo: [[Crossover::default(); 3]; 2],
                comp: [[Crossover::default(); 3]; 2],
                delay: [[[0.0; MAX_LA]; BANDS_N]; 2],
                s1: [0.0; BANDS_N],
                s2: [0.0; BANDS_N],
                gr: [0.0; BANDS_N],
                inv_t: [0.0; BANDS_N],
                kb: [0.0; BANDS_N],
                c_knee: [0.0; BANDS_N],
                mk: [0.0; BANDS_N],
                c_att: [0.0; BANDS_N],
                rel_ms: [0.0; BANDS_N],
                opto: false,
                active: [false; BANDS_N],
                solo: [false; BANDS_N],
                solo_any: false,
                cq_fall: 0.0,
                cq_rise: 0.0,
                mix: 1.0,
                in_gain: 1.0,
                out_gain: 1.0,
                q_val: [[0.0; QCAP]; BANDS_N],
                q_time: [[0; QCAP]; BANDS_N],
                q_head: [0; BANDS_N],
                q_tail: [0; BANDS_N],
                box1: [[0; MAX_BOX]; BANDS_N],
                box2: [[0; MAX_BOX]; BANDS_N],
                acc1: [0; BANDS_N],
                acc2: [0; BANDS_N],
                float_any: false,
                f_on: [false; FLOAT_N],
                f_hz: [0.0; FLOAT_N],
                f_q: [0.0; FLOAT_N],
                fs1: [0.0; FLOAT_N],
                fs2: [0.0; FLOAT_N],
                fgr: [0.0; FLOAT_N],
                f_inv_t: [0.0; FLOAT_N],
                fkb: [0.0; FLOAT_N],
                f_c_knee: [0.0; FLOAT_N],
                fmk: [0.0; FLOAT_N],
                f_att: [0.0; FLOAT_N],
                f_rel: [0.0; FLOAT_N],
                f_bp: [[Bq::default(); FLOAT_N]; 2],
                f_delay: [[[0.0; MAX_LA]; FLOAT_N]; 2],
                fq_val: [[0.0; QCAP]; FLOAT_N],
                fq_time: [[0; QCAP]; FLOAT_N],
                fq_head: [0; FLOAT_N],
                fq_tail: [0; FLOAT_N],
                fbox1: [[0; MAX_BOX]; FLOAT_N],
                fbox2: [[0; MAX_BOX]; FLOAT_N],
                facc1: [0; FLOAT_N],
                facc2: [0; FLOAT_N],
            }
        }
    }
    impl Engine {
        pub fn prepare(&mut self, rate: f64) {
            self.sr = rate;
            self.la = c4_lookahead(rate);
            self.box_len_a = BOX_A * self.la / 64;
            self.box_len_b = self.la + 1 - self.box_len_a;
            self.key.fill(-1.0);
            self.reset();
        }
        pub fn latency(&self) -> i32 {
            self.la
        }
        pub fn reset(&mut self) {
            for ch in self.xo.iter_mut() {
                for x in ch.iter_mut() {
                    x.reset();
                }
            }
            for ch in self.comp.iter_mut() {
                for x in ch.iter_mut() {
                    x.reset();
                }
            }
            for ch in self.delay.iter_mut() {
                for d in ch.iter_mut() {
                    d.fill(0.0);
                }
            }
            self.dpos = 0;
            for b in 0..BANDS_N {
                self.s1[b] = 1.0;
                self.s2[b] = 1.0;
                self.q_head[b] = 0;
                self.q_tail[b] = 0;
                for v in self.box1[b].iter_mut() {
                    *v = ONE;
                }
                for v in self.box2[b].iter_mut() {
                    *v = ONE;
                }
                self.acc1[b] = ONE * (self.box_len_a as i64);
                self.acc2[b] = ONE * (self.box_len_b as i64);
            }
            self.bpos_a = 0;
            self.bpos_b = 0;
            self.tick = 0;
            self.f_on = [false; FLOAT_N];
        }

        pub fn process(&mut self, l: &mut [f32], r: &mut [f32], n: usize, p: &EffectParams, extreme: &mut [f64; BANDS]) {
            self.configure(p);
            let la = self.la as usize;
            for i in 0..n {
                let mut band_s = [[0.0f64; BANDS_N]; 2];
                let inp = [(l[i] as f64) * self.in_gain, (r[i] as f64) * self.in_gain];
                // crossover tree (per channel, states in xo/comp)
                for c in 0..2 {
                    let v = inp[c];
                    let x0 = &mut self.xo[c][0];
                    let l1 = {
                        let a = x0.lp_a.run(v);
                        x0.lp_b.run(a)
                    };
                    let h1 = {
                        let a = x0.ap.run(v);
                        a - l1
                    };
                    let x1 = &mut self.xo[c][1];
                    let l2 = {
                        let a = x1.lp_a.run(h1);
                        x1.lp_b.run(a)
                    };
                    let h2 = {
                        let a = x1.ap.run(h1);
                        a - l2
                    };
                    let x2 = &mut self.xo[c][2];
                    let l3 = {
                        let a = x2.lp_a.run(h2);
                        x2.lp_b.run(a)
                    };
                    let h3 = {
                        let a = x2.ap.run(h2);
                        a - l3
                    };
                    let kc = &mut self.comp[c];
                    band_s[c][0] = {
                        let a = kc[0].ap.run(l1);
                        kc[1].ap.run(a)
                    };
                    band_s[c][1] = kc[2].ap.run(l2);
                    band_s[c][2] = l3;
                    band_s[c][3] = h3;
                }
                let mut y = [0.0f64; 2];
                for b in 0..BANDS_N {
                    let lev = band_s[0][b].abs().max(band_s[1][b].abs());
                    let mut g = 1.0 / (1.0 + self.kb[b] * lev * self.inv_t[b]);
                    g = (g + self.c_knee[b] * g * g * (1.0 - g)).min(1.0);
                    // sliding minimum over the look-ahead
                    let cap = QCAP as i32;
                    let tick = self.tick;
                    let la_i = self.la as i64;
                    {
                        let mut t = self.q_tail[b];
                        let h = self.q_head[b];
                        while t != h && self.q_val[b][((t + cap - 1) % cap) as usize] >= g {
                            t = (t + cap - 1) % cap;
                        }
                        self.q_val[b][t as usize] = g;
                        self.q_time[b][t as usize] = tick;
                        t = (t + 1) % cap;
                        self.q_tail[b] = t;
                        let mut h = h;
                        while self.q_time[b][h as usize] + la_i <= tick {
                            h = (h + 1) % cap;
                        }
                        self.q_head[b] = h;
                    }
                    let m = self.q_val[b][self.q_head[b] as usize];
                    let mut co = self.c_att[b];
                    if m >= self.s1[b] {
                        let q = self.s2[b];
                        let qv8 = (q * 255.0).floor() / 256.0;
                        let mv8 = (self.s1[b].min(q) * 255.0).floor() / 255.0;
                        let qq = (q * 255.0).floor() / 255.0;
                        let v = (if self.opto { 1.0 - qv8 } else { qv8 }).clamp(0.0, 1.0);
                        let tau = (self.rel_ms[b] * (1.0 - v.powf(C4_TIME.vpow)).powf(C4_TIME.vexp)).max(0.002);
                        co = (-1.0 / (tau * 1.0e-3 * self.sr)).exp()
                            * (-C4_TIME.d * (1.0 / (mv8 + C4_TIME.pe) - 1.0 / (qq + C4_TIME.pe))).exp2();
                    }
                    self.s1[b] = (self.s1[b] - m) * co + m;
                    self.s2[b] = (self.s2[b] - self.s1[b]) * (if self.s1[b] < self.s2[b] { self.cq_fall } else { self.cq_rise }) + self.s1[b];
                    let qn = ((self.s1[b].min(self.s2[b]) * (ONE as f64)).round_ties_even()) as i64;
                    self.acc1[b] += qn - self.box1[b][self.bpos_a as usize];
                    self.box1[b][self.bpos_a as usize] = qn;
                    let v1 = self.acc1[b] / (self.box_len_a as i64);
                    self.acc2[b] += v1 - self.box2[b][self.bpos_b as usize];
                    self.box2[b][self.bpos_b as usize] = v1;
                    let gs = (self.acc2[b] as f64) / (self.box_len_b as f64) / (ONE as f64);
                    let gg = if self.active[b] { self.gr[b] + (1.0 - self.gr[b]) * gs } else { 1.0 } * self.mk[b];
                    extreme[b] = extreme[b].min((gg / self.mk[b]).max(1.0e-6).log10() * 20.0);
                    let w = if self.solo_any && !self.solo[b] { 0.0 } else { self.mix * gg + (1.0 - self.mix) };
                    for c in 0..2 {
                        let dpos = self.dpos as usize;
                        let old = self.delay[c][b][dpos];
                        self.delay[c][b][dpos] = band_s[c][b];
                        y[c] += old * w;
                    }
                }
                if self.float_any {
                    self.floating(&band_s, &mut y);
                }
                self.dpos = ((self.dpos + 1) % (self.la.max(1))) as i32;
                self.bpos_a = ((self.bpos_a + 1) % self.box_len_a.max(1)) as i32;
                self.bpos_b = ((self.bpos_b + 1) % self.box_len_b.max(1)) as i32;
                self.tick += 1;
                let _ = la;
                l[i] = (y[0] * self.out_gain) as f32;
                r[i] = (y[1] * self.out_gain) as f32;
            }
        }

        fn floating(&mut self, band_s: &[[f64; BANDS_N]; 2], y: &mut [f64; 2]) {
            let cap = QCAP as i32;
            for f in 0..FLOAT_N {
                if !self.f_on[f] {
                    continue;
                }
                let mut bp = [0.0f64; 2];
                for c in 0..2 {
                    bp[c] = self.f_bp[c][f].run(band_s[c][0] + band_s[c][1] + band_s[c][2] + band_s[c][3]);
                }
                let lev = bp[0].abs().max(bp[1].abs());
                let mut g = 1.0 / (1.0 + self.fkb[f] * lev * self.f_inv_t[f]);
                g = (g + self.f_c_knee[f] * g * g * (1.0 - g)).min(1.0);
                let tick = self.tick;
                {
                    let mut t = self.fq_tail[f];
                    let mut h = self.fq_head[f];
                    while t != h && self.fq_val[f][((t + cap - 1) % cap) as usize] >= g {
                        t = (t + cap - 1) % cap;
                    }
                    self.fq_val[f][t as usize] = g;
                    self.fq_time[f][t as usize] = tick;
                    t = (t + 1) % cap;
                    self.fq_tail[f] = t;
                    while self.fq_time[f][h as usize] + (self.la as i64) <= tick {
                        h = (h + 1) % cap;
                    }
                    self.fq_head[f] = h;
                }
                let m = self.fq_val[f][self.fq_head[f] as usize];
                let mut co = self.f_att[f];
                if m >= self.fs1[f] {
                    let q = self.fs2[f];
                    let qv8 = (q * 255.0).floor() / 256.0;
                    let mv8 = (self.fs1[f].min(q) * 255.0).floor() / 255.0;
                    let qq = (q * 255.0).floor() / 255.0;
                    let v = (if self.opto { 1.0 - qv8 } else { qv8 }).clamp(0.0, 1.0);
                    let tau = (self.f_rel[f] * (1.0 - v.powf(C4_TIME.vpow)).powf(C4_TIME.vexp)).max(0.002);
                    co = (-1.0 / (tau * 1.0e-3 * self.sr)).exp()
                        * (-C4_TIME.d * (1.0 / (mv8 + C4_TIME.pe) - 1.0 / (qq + C4_TIME.pe))).exp2();
                }
                self.fs1[f] = (self.fs1[f] - m) * co + m;
                self.fs2[f] = (self.fs2[f] - self.fs1[f]) * (if self.fs1[f] < self.fs2[f] { self.cq_fall } else { self.cq_rise }) + self.fs1[f];
                let qn = ((self.fs1[f].min(self.fs2[f]) * (ONE as f64)).round_ties_even()) as i64;
                self.facc1[f] += qn - self.fbox1[f][self.bpos_a as usize];
                self.fbox1[f][self.bpos_a as usize] = qn;
                let v1 = self.facc1[f] / (self.box_len_a as i64);
                self.facc2[f] += v1 - self.fbox2[f][self.bpos_b as usize];
                self.fbox2[f][self.bpos_b as usize] = v1;
                let gs = (self.facc2[f] as f64) / (self.box_len_b as f64) / (ONE as f64);
                let gg = (self.fgr[f] + (1.0 - self.fgr[f]) * gs) * self.fmk[f];
                for c in 0..2 {
                    let dpos = self.dpos as usize;
                    let old = self.f_delay[c][f][dpos];
                    self.f_delay[c][f][dpos] = bp[c];
                    y[c] += old * (gg - 1.0) * self.mix;
                }
            }
        }

        fn configure_floating(&mut self, p: &EffectParams) {
            self.float_any = false;
            for f in 0..FLOAT_N {
                let at = |field: usize| p[c6_param(f, field)];
                let was = self.f_on[f];
                self.f_on[f] = at(C6_ON) >= 0.5;
                if !self.f_on[f] {
                    continue;
                }
                self.float_any = true;
                if !was {
                    self.fs1[f] = 1.0;
                    self.fs2[f] = 1.0;
                    self.fq_head[f] = 0;
                    self.fq_tail[f] = 0;
                    for v in self.fbox1[f].iter_mut() {
                        *v = ONE;
                    }
                    for v in self.fbox2[f].iter_mut() {
                        *v = ONE;
                    }
                    self.facc1[f] = ONE * (self.box_len_a as i64);
                    self.facc2[f] = ONE * (self.box_len_b as i64);
                    for c in 0..2 {
                        self.f_bp[c][f].reset();
                        self.f_delay[c][f].fill(0.0);
                    }
                }
                let hz = 16.0 * (21357.0f64 / 16.0).powf((at(C6_FREQ).clamp(0.0, 1.0)) as f64);
                let q = C6_Q_SCALE * 0.35 * (60.0f64 / 0.35).powf((at(C6_WIDTH).clamp(0.0, 1.0)) as f64);
                if hz != self.f_hz[f] || q != self.f_q[f] {
                    self.f_hz[f] = hz;
                    self.f_q[f] = q;
                    let w0 = 2.0 * PI * hz.clamp(10.0, 0.49 * self.sr) / self.sr;
                    let al = w0.sin() / (2.0 * q);
                    let a0 = 1.0 + al;
                    for c in 0..2 {
                        let b = &mut self.f_bp[c][f];
                        b.b0 = al / a0;
                        b.b1 = 0.0;
                        b.b2 = -al / a0;
                        b.a1 = -2.0 * w0.cos() / a0;
                        b.a2 = (1.0 - al) / a0;
                    }
                }
                let rng = ((at(C6_RANGE) as f64) * 60.0 - 30.0).clamp(-30.0, 30.0);
                let knee = knee_db(p[param(0, F_KNEE)]) / 64.0;
                self.fgr[f] = db_to_gain(rng);
                self.f_inv_t[f] = 1.0 / db_to_gain(threshold_db(at(C6_THR)) + C6_THR_DB);
                self.fkb[f] = k_of(rng, knee);
                self.f_c_knee[f] = 2.0 * knee;
                self.fmk[f] = db_to_gain((at(C6_GAIN) as f64) * 60.0 - 30.0);
                let att_ms = 0.5 * 1000.0f64.powf((at(C6_ATT).clamp(0.0, 1.0)) as f64);
                let rel_ms0 = 5.0 * 1000.0f64.powf((at(C6_REL).clamp(0.0, 1.0)) as f64);
                self.f_att[f] = (-1.0 / (C4_TIME.attack_scale * att_ms * 1.0e-3 * self.sr)).exp();
                self.f_rel[f] = C4_TIME.release_scale * rel_ms0;
            }
        }

        fn configure(&mut self, p: &EffectParams) {
            let mut k = [0.0f64; 4 + 6 * BANDS_N + 4];
            let xs = crossovers(p);
            for j in 0..3 {
                k[j] = xs[j];
            }
            k[3] = c4_q_of(p);
            if k[0] != self.key[0] || k[1] != self.key[1] || k[2] != self.key[2] || k[3] != self.key[3] {
                for c in 0..2 {
                    for j in 0..3 {
                        self.xo[c][j].design(xs[j], k[3], self.sr);
                    }
                    self.comp[c][0].design(xs[1], k[3], self.sr);
                    self.comp[c][1].design(xs[2], k[3], self.sr);
                    self.comp[c][2].design(xs[2], k[3], self.sr);
                }
                for j in 0..4 {
                    self.key[j] = k[j];
                }
            }
            let at = |b: usize, f: usize| p[param(b, f)];
            self.opto = c4_opto(p);
            self.solo_any = false;
            for b in 0..BANDS_N {
                let rng = range_db(at(b, F_RANGE));
                let knee = knee_db(at(b, F_KNEE)) / 64.0;
                self.gr[b] = db_to_gain(rng);
                self.inv_t[b] = 1.0 / db_to_gain(threshold_db(at(b, F_THRESHOLD)));
                self.kb[b] = k_of(rng, knee);
                self.c_knee[b] = 2.0 * knee;
                self.mk[b] = db_to_gain(level_db(at(b, F_LEVEL)));
                self.active[b] = on(at(b, F_ENABLED));
                self.solo[b] = on(at(b, F_SOLO));
                self.solo_any = self.solo_any || self.solo[b];
                let att_ms = 0.5 * 1000.0f64.powf((at(b, F_ATTACK).clamp(0.0, 1.0)) as f64);
                let rel_ms0 = 5.0 * 1000.0f64.powf((at(b, F_RELEASE).clamp(0.0, 1.0)) as f64);
                self.c_att[b] = (-1.0 / (C4_TIME.attack_scale * att_ms * 1.0e-3 * self.sr)).exp();
                self.rel_ms[b] = C4_TIME.release_scale * rel_ms0;
            }
            self.cq_fall = (-1.0 / (C4_TIME.q_fall_ms * 1.0e-3 * self.sr)).exp();
            self.cq_rise = (-1.0 / (C4_TIME.q_rise_ms * 1.0e-3 * self.sr)).exp();
            self.mix = (p[MIX] as f64).clamp(0.0, 1.0);
            self.in_gain = db_to_gain(trim_db(p[INPUT]));
            self.out_gain = db_to_gain(trim_db(p[OUTPUT]));
            self.configure_floating(p);
        }
    }
}

const CHUNK: usize = 256;
const MAX_FACTOR: usize = 4;

pub struct Multiband {
    pub engine_rev: i32,
    sr: f64,
    la_ms: f64,
    latency: i32,
    c4e: c4::Engine,
    c4_on: bool,
    last_params: EffectParams,
    split: [LrSplit; MAX_SEGMENTS - 1],
    sc_split: [LrSplit; MAX_SEGMENTS - 1],
    comp: [[LrSplit; MAX_SEGMENTS - 1]; MAX_SEGMENTS - 1],
    last_f: [f64; MAX_SEGMENTS - 1],
    sc_l: Vec<f32>,
    sc_r: Vec<f32>,
    last_slope: [i32; MAX_SEGMENTS - 1],
    last_kernel_key: [f64; 4 * BANDS + 2],
    designed: bool,
    kernels_dirty: bool,
    mode: i32,
    os_factor: i32,
    lin_size: i32,
    last_ns: i32,
    lin: [FftConvolver; BANDS],
    lin_table: [Vec<f32>; BANDS],
    lin_dry: LongDelay,
    lin_sc: LongDelay,
    delay: StereoDelay,
    audition_delay: StereoDelay,
    audition_buffer: [[f32; CHUNK]; 2],
    audition_valid: bool,
    detector_peak: [f64; BANDS],
    band_delay: [StereoDelay; MAX_SEGMENTS],
    gain_delay: [MonoDelay; BANDS],
    gain_delay_b: [MonoDelay; BANDS],
    link_a: [f64; BANDS],
    link_m: [f64; BANDS],
    link_side: [bool; BANDS],
    full_link: [bool; BANDS],
    band_ms: [bool; BANDS],
    sc_free: [bool; BANDS],
    pan_a: [f32; BANDS],
    pan_b: [f32; BANDS],
    sc_filter: [ScFilter; BANDS],
    la_samples: i32,
    env: [f64; BANDS],
    env2: [f64; BANDS],
    extreme: [f64; BANDS],
    held: [f64; BANDS],
    held2: [f64; BANDS],
    mb: [MbBand; BANDS],
    mb_det: [[MbDetector; 2]; BANDS],
    gains: [f32; BANDS],
    dry: [[f32; CHUNK]; 2],
    band: [[[f32; CHUNK]; 2]; MAX_SEGMENTS],
    gain: [[f32; CHUNK]; BANDS],
    gain_b: [[f32; CHUNK]; BANDS],
    hi_dry: [[f32; CHUNK * MAX_FACTOR]; 2],
    hi_band: [[[f32; CHUNK * MAX_FACTOR]; 2]; MAX_SEGMENTS],
    hi_gain: [[f32; CHUNK * MAX_FACTOR]; BANDS],
    hi_gain_b: [[f32; CHUNK * MAX_FACTOR]; BANDS],
    up_dry: [Oversampler; 2],
    down: [Oversampler; 2],
    up_band: [[Oversampler; 2]; MAX_SEGMENTS],
    up_gain: [Oversampler; BANDS],
    up_gain_b: [Oversampler; BANDS],
    dyn_band: [[Band; 2]; BANDS],
    dyn_gain: [[f64; 2]; BANDS],
    dyn_works: [bool; BANDS],
    dyn_lo: [f64; BANDS],
    dyn_hi: [f64; BANDS],
    dyn_lo_s: [f64; BANDS],
    dyn_hi_s: [f64; BANDS],
    dyn_nb: i32,
    dyn_os: i32,
    dyn_ms: [bool; BANDS],
    meters: LiveMeters,
}

fn default_os() -> Oversampler {
    Oversampler::new()
}

impl Default for Multiband {
    fn default() -> Self {
        Self::new(None)
    }
}

impl Multiband {
    pub fn new(initial: Option<&EffectParams>) -> Self {
        let mut m = Multiband {
            engine_rev: 0,
            sr: 48000.0,
            la_ms: -1.0,
            latency: 0,
            c4e: c4::Engine::default(),
            c4_on: false,
            last_params: default_params(),
            split: std::array::from_fn(|_| LrSplit::default()),
            sc_split: std::array::from_fn(|_| LrSplit::default()),
            comp: std::array::from_fn(|_| std::array::from_fn(|_| LrSplit::default())),
            last_f: [0.0; MAX_SEGMENTS - 1],
            sc_l: Vec::new(),
            sc_r: Vec::new(),
            last_slope: [0; MAX_SEGMENTS - 1],
            last_kernel_key: [0.0; 4 * BANDS + 2],
            designed: false,
            kernels_dirty: true,
            mode: -1,
            os_factor: 0,
            lin_size: 0,
            last_ns: 0,
            lin: std::array::from_fn(|_| FftConvolver::new()),
            lin_table: std::array::from_fn(|_| Vec::new()),
            lin_dry: LongDelay::default(),
            lin_sc: LongDelay::default(),
            delay: StereoDelay::default(),
            audition_delay: StereoDelay::default(),
            audition_buffer: [[0.0; CHUNK]; 2],
            audition_valid: false,
            detector_peak: [0.0; BANDS],
            band_delay: std::array::from_fn(|_| StereoDelay::default()),
            gain_delay: std::array::from_fn(|_| MonoDelay::default()),
            gain_delay_b: std::array::from_fn(|_| MonoDelay::default()),
            link_a: [0.0; BANDS],
            link_m: [0.0; BANDS],
            link_side: [false; BANDS],
            full_link: [false; BANDS],
            band_ms: [false; BANDS],
            sc_free: [false; BANDS],
            pan_a: [0.0; BANDS],
            pan_b: [0.0; BANDS],
            sc_filter: std::array::from_fn(|_| ScFilter::default()),
            la_samples: 0,
            env: [0.0; BANDS],
            env2: [0.0; BANDS],
            extreme: [0.0; BANDS],
            held: [0.0; BANDS],
            held2: [0.0; BANDS],
            mb: [MbBand::default(); BANDS],
            mb_det: std::array::from_fn(|_| [MbDetector::default(), MbDetector::default()]),
            gains: [1.0; BANDS],
            dry: [[0.0; CHUNK]; 2],
            band: [[[0.0; CHUNK]; 2]; MAX_SEGMENTS],
            gain: [[0.0; CHUNK]; BANDS],
            gain_b: [[0.0; CHUNK]; BANDS],
            hi_dry: [[0.0; CHUNK * MAX_FACTOR]; 2],
            hi_band: [[[0.0; CHUNK * MAX_FACTOR]; 2]; MAX_SEGMENTS],
            hi_gain: [[0.0; CHUNK * MAX_FACTOR]; BANDS],
            hi_gain_b: [[0.0; CHUNK * MAX_FACTOR]; BANDS],
            up_dry: [default_os(), default_os()],
            down: [default_os(), default_os()],
            up_band: std::array::from_fn(|_| [default_os(), default_os()]),
            up_gain: std::array::from_fn(|_| default_os()),
            up_gain_b: std::array::from_fn(|_| default_os()),
            dyn_band: std::array::from_fn(|_| [Band::default(), Band::default()]),
            dyn_gain: [[0.0; 2]; BANDS],
            dyn_works: [false; BANDS],
            dyn_lo: [0.0; BANDS],
            dyn_hi: [0.0; BANDS],
            dyn_lo_s: [0.0; BANDS],
            dyn_hi_s: [0.0; BANDS],
            dyn_nb: 0,
            dyn_os: 0,
            dyn_ms: [false; BANDS],
            meters: LiveMeters::default(),
        };
        if let Some(initial) = initial {
            m.last_params = *initial;
            m.configure(initial);
        }
        m
    }

    pub fn prepare(&mut self, rate: f64) {
        self.sr = rate;
        self.la_ms = -1.0;
        self.c4e.prepare(rate);
        let size = linear_fft_size(rate);
        if size != self.lin_size {
            self.lin_size = size;
            for c in self.lin.iter_mut() {
                c.init(size);
            }
            for t in self.lin_table.iter_mut() {
                *t = vec![0.0; (size as usize) / 2 + 1];
            }
            self.lin_dry.allocate(linear_latency(rate));
            self.lin_sc.allocate(linear_latency(rate));
        }
        for row in self.mb_det.iter_mut() {
            for d in row.iter_mut() {
                d.hold.setup(((0.13 * rate).ceil() as i32) + 2);
            }
        }
        self.mode = -1;
        self.os_factor = 0;
        let lp = self.last_params;
        self.configure(&lp);
        self.designed = false;
        self.reset();
    }

    pub fn reset(&mut self) {
        for s in self.split.iter_mut() {
            s.reset();
        }
        for s in self.sc_split.iter_mut() {
            s.reset();
        }
        for row in self.comp.iter_mut() {
            for s in row.iter_mut() {
                s.reset();
            }
        }
        self.delay.reset();
        self.audition_delay.reset();
        for d in self.band_delay.iter_mut() {
            d.reset();
        }
        for d in self.gain_delay.iter_mut() {
            d.reset();
        }
        for d in self.gain_delay_b.iter_mut() {
            d.reset();
        }
        for f in self.sc_filter.iter_mut() {
            f.reset();
        }
        for c in self.lin.iter_mut() {
            if c.n > 0 {
                c.clear();
            }
        }
        self.lin_dry.reset();
        self.lin_sc.reset();
        self.reset_oversamplers();
        for row in self.dyn_band.iter_mut() {
            for fl in row.iter_mut() {
                fl.reset();
            }
        }
        self.dyn_works = [false; BANDS];
        self.env = [-120.0; BANDS];
        self.env2 = [-120.0; BANDS];
        for row in self.mb_det.iter_mut() {
            for d in row.iter_mut() {
                d.reset();
            }
        }
        self.held = [0.0; BANDS];
        self.held2 = [0.0; BANDS];
        self.gains = [1.0; BANDS];
        self.c4e.reset();
    }

    fn reset_oversamplers(&mut self) {
        for o in self.up_dry.iter_mut() {
            o.reset();
        }
        for row in self.up_band.iter_mut() {
            for o in row.iter_mut() {
                o.reset();
            }
        }
        for o in self.up_gain.iter_mut() {
            o.reset();
        }
        for o in self.up_gain_b.iter_mut() {
            o.reset();
        }
        for o in self.down.iter_mut() {
            o.reset();
        }
    }

    fn configure(&mut self, p: &EffectParams) {
        if c4_active(p) {
            self.latency = c4_lookahead(self.sr);
            return;
        }
        let m = if self.lin_size > 0 { phase_of(p[PROCESSING_MODE]) as i32 } else { Phase::Dynamic as i32 };
        let mut factor = oversampling_of(p[OVERSAMPLING]);
        while factor > 1 && self.sr * (factor as f64) > 400000.0 {
            factor /= 2;
        }
        let la = if on(p[REVISION]) {
            if on(p[LOOKAHEAD_SWITCH]) { 20.0 } else { 0.0 }
        } else {
            lookahead_ms(p[LOOKAHEAD])
        };
        if la == self.la_ms && m == self.mode && factor == self.os_factor {
            return;
        }
        if m != self.mode {
            self.mode = m;
            self.kernels_dirty = true;
            for c in self.lin.iter_mut() {
                if c.n > 0 {
                    c.clear();
                }
            }
            self.lin_dry.reset();
            self.lin_sc.reset();
        }
        if factor != self.os_factor {
            self.os_factor = factor;
            fn set(o: &mut Oversampler, factor: i32) {
                o.set_factor(factor.max(2));
                o.reset();
            }
            for o in self.up_dry.iter_mut() {
                set(o, factor);
            }
            for row in self.up_band.iter_mut() {
                for o in row.iter_mut() {
                    set(o, factor);
                }
            }
            for o in self.up_gain.iter_mut() {
                set(o, factor);
            }
            for o in self.up_gain_b.iter_mut() {
                set(o, factor);
            }
            for o in self.down.iter_mut() {
                set(o, factor);
            }
        }
        if la != self.la_ms {
            self.la_ms = la;
            let s = (la * 0.001 * self.sr).round_ties_even() as i32;
            self.la_samples = s;
            self.delay.set_length(s);
            self.audition_delay.set_length(s);
            for d in self.band_delay.iter_mut() {
                d.set_length(s);
            }
        }
        self.latency = self.la_samples
            + if self.mode == Phase::Linear as i32 { linear_latency(self.sr) } else { 0 }
            + if self.os_factor > 1 { Oversampler::latency() } else { 0 };
    }

    fn setup_revision1(&mut self, p: &EffectParams, b: usize, lead_ms: f64) {
        let at = |f: usize| p[param(b, f)];
        let rng = range_db(at(F_RANGE));
        let expand = on(at(F_MODE));
        if rng.abs() < 0.01 {
            return;
        }
        let inverted = expand != (rng > 0.0);
        let m = &mut self.mb[b];
        m.inverted = inverted;
        m.on = true;
        m.sign = if rng > 0.0 { 1.0 } else { -1.0 };
        m.slope = ratio_of(at(F_RATIO)) - 1.0;
        m.scale = rng.abs() / 36.0;
        m.thr = threshold_db(at(F_THRESHOLD));
        m.squeeze = if is_infinite_ratio(at(F_RATIO)) { 1.0 } else { 1.0 - 1.0 / ratio_of(at(F_RATIO)) };
        m.knee = knee_db(at(F_KNEE));
        m.range = rng.abs();
        m.soft = 0.6 * m.knee + 12.0;
        let a = 100.0 * (at(F_ATTACK).clamp(0.0, 1.0) as f64);
        let r = 100.0 * (at(F_RELEASE).clamp(0.0, 1.0) as f64);
        let rel = mb_release_s(at(F_RELEASE));
        let slow = 1.0 - (0.05 * a).min(1.0);
        let hold_ms = (if lead_ms > 0.0 { 1.1 * lead_ms } else { 0.11 }) + (r + 2.0) * slow;
        let lp_hz = 650.0 / (if lead_ms > 0.0 { lead_ms } else { 0.1 });
        m.fa = V2Follow::default();
        m.fa.att = slow * 0.5 + 0.12;
        m.fa.rel = (rel + 1.0) * 0.25;
        m.fb = V2Follow::default();
        m.fb.att = 6.0e-9 * a * a * a * a + 0.00025;
        m.fb.rel = rel;
        m.fb.p5 = 1.0 - 0.7 * slow;
        m.fb.p6 = 0.1 * rel;
        m.rel = rel;
        m.rel_a = if m.inverted { 0.007 } else { 0.0 };
        m.lp_order = 2;
        m.hold_n = (hold_ms * 0.001 * self.sr).round_ties_even() as i32;
        let fc = lp_hz.min(0.45 * self.sr);
        if m.lp_order == 1 {
            m.lp[0] = 1.0 - (-2.0 * PI * fc / self.sr).exp();
        } else if m.lp_order >= 2 {
            let k = (PI * fc / self.sr).tan();
            let q = 0.7071067811865476;
            let nn = 1.0 / (1.0 + k / q + k * k);
            m.lp[0] = k * k * nn;
            m.lp[1] = 2.0 * m.lp[0];
            m.lp[2] = m.lp[0];
            m.lp[3] = 2.0 * (k * k - 1.0) * nn;
            m.lp[4] = (1.0 - k / q + k * k) * nn;
        }
    }

    fn run_revision1(&mut self, b: usize, chan: usize, x: f64) -> f64 {
        let level = (-180.0f64).max(20.0 * (x + 1e-30).log10());
        let (inverted, thr, squeeze, knee, range, soft, slope, scale, sign, rel, rel_a, hold_n, lp_order, lp) = {
            let m = &self.mb[b];
            (m.inverted, m.thr, m.squeeze, m.knee, m.range, m.soft, m.slope, m.scale, m.sign, m.rel, m.rel_a, m.hold_n, m.lp_order, m.lp)
        };
        let mut g = if inverted {
            36.0 - mb_below(thr - level, slope, knee)
        } else {
            mb_reduction(level - thr, squeeze, knee, range, soft)
        };
        g = self.mb_det[b][chan].hold.push(g, hold_n);
        if lp_order == 1 {
            let d = &mut self.mb_det[b][chan];
            d.lp1 += (g - d.lp1) * lp[0];
            g = d.lp1;
        } else if lp_order >= 2 {
            let d = &mut self.mb_det[b][chan];
            let y = lp[0] * g + d.lp1;
            d.lp1 = lp[1] * g - lp[3] * y + d.lp2;
            d.lp2 = lp[2] * g - lp[4] * y;
            g = y;
        }
        let sr = self.sr;
        let (fa, mut fb) = (self.mb[b].fa, self.mb[b].fb);
        v2_step(&mut self.mb_det[b][chan].a, g, &fa, sr, &mut self.mb_det[b][chan].ka);
        if inverted {
            fb.rel = rel + rel_a * self.mb_det[b][chan].a;
            self.mb[b].fb.rel = fb.rel;
        }
        let cur_a = self.mb_det[b][chan].a;
        let tgt = cur_a.max(g);
        v2_step(&mut self.mb_det[b][chan].b, tgt, &fb, sr, &mut self.mb_det[b][chan].kb);
        let bb = self.mb_det[b][chan].b;
        if inverted { sign * scale * (36.0 - bb) } else { sign * bb }
    }

    fn follow(
        &mut self,
        b: usize,
        chan: usize,
        m: f64,
        measured_det: bool,
        fast: bool,
        curves: &[CurveParams; BANDS],
        a_a: &[f64; BANDS],
        a_r: &[f64; BANDS],
        a_r2: &[f64; BANDS],
        a_g: &[f64; BANDS],
        k_g: &[f64; BANDS],
        grows: bool,
    ) -> f64 {
        if self.mb[b].on {
            let gdb = self.run_revision1(b, chan, m);
            if gdb.abs() > self.extreme[b].abs() {
                self.extreme[b] = gdb;
            }
            return gdb;
        }
        let x = (-120.0f64).max(20.0 * (if fast { fast_math::log10(m + 1e-12) } else { (m + 1e-12).log10() }));
        let e = if chan == 1 { &mut self.env2[b] } else { &mut self.env[b] };
        *e = if x > *e { a_a[b] * *e + (1.0 - a_a[b]) * x } else { a_r[b] * *e + (1.0 - a_r[b]) * x };
        let e_val = *e;
        let mut gdb = band_curve(&curves[b], e_val, measured_det);
        if measured_det {
            let hold = if chan == 1 { &mut self.held2[b] } else { &mut self.held[b] };
            if if grows { gdb.abs() >= hold.abs() } else { gdb.abs() <= hold.abs() } {
                let a = a_g[b];
                let k = k_g[b];
                if k > 1e-6 && fast {
                    *hold = (fast_math::log(a * fast_math::exp(k * hold.abs()) + (1.0 - a) * fast_math::exp(k * gdb.abs())) / k).copysign(gdb);
                } else if k > 1e-6 {
                    *hold = ((a * (k * hold.abs()).exp() + (1.0 - a) * (k * gdb.abs()).exp()).ln() / k).copysign(gdb);
                } else {
                    *hold = a * *hold + (1.0 - a) * gdb;
                }
            } else {
                *hold = a_r2[b] * *hold + (1.0 - a_r2[b]) * gdb;
            }
            gdb = *hold;
        }
        if gdb.abs() > self.extreme[b].abs() {
            self.extreme[b] = gdb;
        }
        gdb
    }

    fn kernel_key(&self, l: &Layout, free_lin: bool, nb: i32) -> [f64; 4 * BANDS + 2] {
        let mut k = [0.0f64; 4 * BANDS + 2];
        k[0] = if free_lin { 1.0 } else { 0.0 };
        k[1] = if free_lin { nb as f64 } else { l.segments as f64 };
        if free_lin {
            for b in 0..BANDS {
                let use_ = (b as i32) < nb && l.segment_of[b] >= 0;
                k[2 + 4 * b] = if use_ { l.lo_hz[b] } else { -1.0 };
                k[3 + 4 * b] = if use_ { l.hi_hz[b] } else { -1.0 };
                k[4 + 4 * b] = if use_ { l.lo_slope[b] } else { -1.0 };
                k[5 + 4 * b] = if use_ { l.hi_slope[b] } else { -1.0 };
            }
        }
        k
    }

    fn design_kernels(&mut self, l: &Layout, _nb: i32) {
        self.kernels_dirty = false;
        if self.lin_size <= 0 {
            return;
        }
        let bins = (self.lin_size as usize) / 2 + 1;
        let ns = l.segments;
        for k in 0..(ns - 1) {
            let k = k as usize;
            let mut t = vec![0.0f32; bins];
            for i in 0..bins {
                let w = PI * (i as f64) / ((bins - 1) as f64);
                let mut mm = 1.0f64;
                for j in 0..k {
                    mm *= self.split[j].response(true, analog_bin(w, l.xover_hz[j], self.sr)).norm();
                }
                mm *= self.split[k].response(false, analog_bin(w, l.xover_hz[k], self.sr)).norm();
                t[i] = mm as f32;
            }
            self.lin_table[k] = t.clone();
            self.lin[k].set_kernel(&t);
        }
    }

    fn design_free_kernels(&mut self, l: &Layout, nb: i32) {
        self.kernels_dirty = false;
        if self.lin_size <= 0 {
            return;
        }
        let bins = (self.lin_size as usize) / 2 + 1;
        for b in 0..(nb as usize) {
            if l.segment_of[b] < 0 {
                continue;
            }
            let wl = l.lo_hz[b].max(0.0);
            let wh = l.hi_hz[b].max(0.0);
            let mut t = vec![0.0f32; bins];
            for i in 0..bins {
                let w = 0.5 * self.sr * (i as f64) / ((bins - 1) as f64);
                t[i] = linear_share(wl, wh, l.lo_slope[b] / 6.0, l.hi_slope[b] / 6.0, w) as f32;
            }
            self.lin_table[b] = t.clone();
            self.lin[b].set_kernel(&t);
        }
    }

    fn run_dyn(
        &mut self,
        len: usize,
        rate: f64,
        every: usize,
        d0: &[f32],
        d1: &[f32],
        gain_a: &[[f32; CHUNK * MAX_FACTOR]; BANDS],
        gain_b: &[[f32; CHUNK * MAX_FACTOR]; BANDS],
        o0: &mut [f32],
        o1: &mut [f32],
        nb: usize,
        works: &[bool; BANDS],
        code_l: &[i32; BANDS],
        code_h: &[i32; BANDS],
        narrow152: bool,
        band_ms: &[bool; BANDS],
        pan_a: &[f32; BANDS],
        pan_b: &[f32; BANDS],
        mx: f32,
        out_gain: f32,
        lo_hz: &[f64; BANDS],
        hi_hz: &[f64; BANDS],
    ) {
        let mut wl = [0.0f64; BANDS];
        let mut wh = [0.0f64; BANDS];
        for b in 0..nb {
            let lo = lo_hz[b];
            let hi = hi_hz[b];
            wl[b] = if lo > 0.0 { warp(lo.min(self.sr * 0.45), rate) } else { 0.0 };
            wh[b] = if hi > 0.0 { warp(hi.min(self.sr * 0.45), rate) } else { 0.0 };
        }
        for i in 0..len {
            if i % every == 0 {
                for b in 0..nb {
                    if !works[b] {
                        continue;
                    }
                    let ga = gain_a[b][i];
                    let gb = gain_b[b][i];
                    let gc = [(ga as f64) * (pan_a[b] as f64), (gb as f64) * (pan_b[b] as f64)];
                    for c in 0..2 {
                        if (gc[c] - self.dyn_gain[b][c]).abs() > 1e-7 {
                            self.dyn_gain[b][c] = gc[c];
                            self.dyn_band[b][c].design_m(wl[b], wh[b], code_l[b], code_h[b], gc[c].max(1e-6), narrow152);
                        }
                    }
                }
            }
            let xl = d0[i] as f64;
            let xr = d1[i] as f64;
            let (mut yl, mut yr) = (xl, xr);
            for b in 0..nb {
                if works[b] {
                    if band_ms[b] {
                        let a = self.dyn_band[b][0].process(0.5 * (yl + yr));
                        let c = self.dyn_band[b][1].process(0.5 * (yl - yr));
                        yl = a + c;
                        yr = a - c;
                    } else {
                        yl = self.dyn_band[b][0].process(yl);
                        yr = self.dyn_band[b][1].process(yr);
                    }
                }
            }
            o0[i] = ((xl + (yl - xl) * (mx as f64)) * (out_gain as f64)) as f32;
            o1[i] = ((xr + (yr - xr) * (mx as f64)) * (out_gain as f64)) as f32;
        }
    }

    fn process_chunk(
        &mut self,
        l: &mut [f32],
        r: &mut [f32],
        scl: Option<&[f32]>,
        scr: Option<&[f32]>,
        n: usize,
        p: &EffectParams,
    ) {
        let layout = layout_of(p);
        let ns = layout.segments;
        let mut slope = [0i32; MAX_SEGMENTS - 1];
        for k in 0..(ns - 1) {
            slope[k as usize] = iir_slope(layout.xover_slope[k as usize]);
        }
        let nb = band_count(p);
        let audition_now_raw = audition_band(p);
        let audition_now = if audition_now_raw < nb { audition_now_raw } else { -1 };
        self.audition_valid = false;
        let md = self.mode;
        let linear = md == Phase::Linear as i32;
        let minimum = md == Phase::Minimum as i32;
        let free_lin = linear && free_layout(p);
        if !self.designed
            || layout.xover_hz != self.last_f
            || slope != self.last_slope
            || ns != self.last_ns
        {
            for k in 0..(ns - 1) {
                let k = k as usize;
                self.split[k].design(self.sr, layout.xover_hz[k], slope[k]);
                self.sc_split[k].design(self.sr, layout.xover_hz[k], slope[k]);
                for j in 0..(ns - 1) {
                    let (j, k) = (j as usize, k as usize);
                    self.comp[j][k].design(self.sr, layout.xover_hz[k], slope[k]);
                }
            }
            self.last_f = layout.xover_hz;
            self.last_slope = slope;
            self.last_ns = ns;
            self.designed = true;
            self.kernels_dirty = true;
        }
        let key = self.kernel_key(&layout, free_lin, nb);
        if key != self.last_kernel_key {
            self.last_kernel_key = key;
            self.kernels_dirty = true;
            for c in self.lin.iter_mut() {
                if c.n > 0 {
                    c.clear();
                }
            }
        }
        if linear && self.kernels_dirty {
            if free_lin {
                self.design_free_kernels(&layout, nb);
            } else {
                self.design_kernels(&layout, ns);
            }
        }
        let nu = if free_lin { nb } else { ns };
        let mut unit_band = [0i32; MAX_SEGMENTS];
        for u in 0..nu {
            unit_band[u as usize] = if free_lin {
                if layout.segment_of[u as usize] >= 0 { u } else { -1 }
            } else {
                layout.band_of[u as usize]
            };
        }
        let have_sc = scl.is_some() && scr.is_some();
        let global_ext = on(p[SC_EXTERNAL]) && have_sc;
        let mut band_ext = [false; BANDS];
        let mut external = false;
        for b in 0..(nb as usize) {
            let v = p[BAND_SC_INPUT0 + b];
            band_ext[b] = if v < 0.25 { global_ext } else { v >= 0.75 && have_sc };
            external = external || band_ext[b];
        }
        let in_gain = db_to_gain(trim_db(p[INPUT])) as f32;
        let out_gain = db_to_gain(trim_db(p[OUTPUT])) as f32;
        let mx = p[MIX].clamp(0.0, 1.0);
        let ms_pan = on(p[PAN_MODE]);
        let measured_det = measured_detector(p);
        let mut curves = [CurveParams::default(); BANDS];
        for b in 0..(nb as usize) {
            curves[b] = curve_params(p, b);
        }
        let fast = self.engine_rev >= 2;
        let to_gain = |db: f64| if fast { fast_math::exp2(db * 0.16609640474436813) } else { db_to_gain(db) };
        let mut a_a = [0.0f64; BANDS];
        let mut a_r = [0.0f64; BANDS];
        let mut a_r2 = [0.0f64; BANDS];
        let mut a_g = [0.0f64; BANDS];
        let mut k_g = [0.0f64; BANDS];
        let mut level = [0.0f64; BANDS];
        let gain_attack = measured_det && on(p[REV152]);
        let rev190 = on(p[REVISION]);
        let mut enabled = [false; BANDS];
        let mut soloed = [false; BANDS];
        let mut grows = [false; BANDS];
        let mut pan_l = [0.0f32; BANDS];
        let mut pan_r = [0.0f32; BANDS];
        let mut any_solo = false;
        for b in 0..(nb as usize) {
            let pan = pan_of(p[band_pan_param(b)]) as f32;
            pan_l[b] = if pan > 0.0 { 1.0 - pan } else { 1.0 };
            pan_r[b] = if pan < 0.0 { 1.0 + pan } else { 1.0 };
            if measured_det {
                a_a[b] = coef(
                    measured_law(if gain_attack { &MEASURED_ATTACK_LEVEL } else { &MEASURED_ATTACK }, p[param(b, F_ATTACK)]),
                    self.sr,
                );
                a_g[b] = if gain_attack {
                    coef(measured_law(&MEASURED_GAIN_ATTACK, p[param(b, F_ATTACK)]), self.sr)
                } else {
                    0.0
                };
                k_g[b] = if gain_attack {
                    measured_linear(&MEASURED_GAIN_ATTACK_K, p[param(b, F_ATTACK)]) * 0.11512925464970229
                } else {
                    0.0
                };
                a_r[b] = coef(measured_law(&MEASURED_RELEASE1, p[param(b, F_RELEASE)]), self.sr);
                a_r2[b] = coef(measured_law(&MEASURED_RELEASE2, p[param(b, F_RELEASE)]), self.sr);
            } else {
                a_a[b] = coef(attack_ms(p[param(b, F_ATTACK)]), self.sr);
                a_r[b] = coef(release_ms(p[param(b, F_RELEASE)]), self.sr);
            }
            level[b] = level_db(p[param(b, F_LEVEL)]);
            grows[b] = on(p[param(b, F_MODE)]) == (range_db(p[param(b, F_RANGE)]) > 0.0);
            enabled[b] = on(p[param(b, F_ENABLED)]) && layout.segment_of[b] >= 0;
            soloed[b] = on(p[param(b, F_SOLO)]) && layout.segment_of[b] >= 0;
            any_solo = any_solo || soloed[b];
            let mut band_la = self.la_ms.min(lookahead_ms(p[band_lookahead_param(b)]));
            if rev190 && self.la_ms > 0.0 {
                band_la = mb_lead_ms(layout.lo_hz[b], layout.hi_hz[b], lookahead_ms(p[band_lookahead_param(b)]));
            }
            self.gain_delay[b].set_length((self.la_samples - (band_la * 0.001 * self.sr).round_ties_even() as i32).max(0));
            self.mb[b].on = false;
            if rev190 {
                let lead = if self.la_ms > 0.0 { band_la } else { 0.0 };
                self.setup_revision1(p, b, lead);
            }
            self.gain_delay_b[b].set_length(self.gain_delay[b].len());
            let lv = p[BAND_LINK0 + b];
            self.link_a[b] = link_amount(lv);
            self.link_m[b] = link_only(lv);
            self.link_side[b] = on(p[BAND_LINK_MODE0 + b]);
            self.full_link[b] = self.link_a[b] >= 1.0 && self.link_m[b] <= 0.0;
            self.band_ms[b] = if self.link_m[b] > 0.0 { true } else if self.link_a[b] < 1.0 { false } else { ms_pan };
            if self.band_ms[b] == ms_pan {
                self.pan_a[b] = pan_l[b];
                self.pan_b[b] = pan_r[b];
            } else {
                let m2 = 0.5 * (pan_l[b] + pan_r[b]);
                self.pan_a[b] = m2;
                self.pan_b[b] = m2;
            }
            self.sc_free[b] = on(p[BAND_SC_FREE0 + b]);
            if self.sc_free[b] {
                let (lo, hi) = (sc_filter_hz(p[BAND_SC_LOW0 + b]), sc_filter_hz(p[BAND_SC_HIGH0 + b]));
                self.sc_filter[b].design(self.sr, lo, hi, measured_det);
            }
        }

        // 1. split, detectors, gains at base rate
        for i in 0..n {
            let xl = l[i] * in_gain;
            let xr = r[i] * in_gain;
            let mut bl = [0.0f32; MAX_SEGMENTS];
            let mut br = [0.0f32; MAX_SEGMENTS];
            let mut sl0 = [0.0f32; MAX_SEGMENTS];
            let mut sr0 = [0.0f32; MAX_SEGMENTS];
            let (mut dl, mut dr) = (xl, xr);
            if free_lin {
                self.lin_dry.process(&mut dl, &mut dr);
                for b in 0..(nb as usize) {
                    if layout.segment_of[b] < 0 {
                        continue;
                    }
                    let (mut a, mut c) = (xl, xr);
                    self.lin[b].step(&mut a, &mut c);
                    bl[b] = a;
                    br[b] = c;
                }
            } else if linear {
                self.lin_dry.process(&mut dl, &mut dr);
                let (mut rest_l, mut rest_r) = (dl, dr);
                for k in 0..(ns - 1) {
                    let k = k as usize;
                    let (mut a, mut c) = (xl, xr);
                    self.lin[k].step(&mut a, &mut c);
                    bl[k] = a;
                    br[k] = c;
                    rest_l -= a;
                    rest_r -= c;
                }
                bl[(ns - 1) as usize] = rest_l;
                br[(ns - 1) as usize] = rest_r;
            } else {
                let (mut hl, mut hr) = (xl, xr);
                for k in 0..(ns - 1) {
                    let k = k as usize;
                    let (mut blo, mut bhi) = (0.0f32, 0.0f32);
                    self.split[k].run(hl, 0, &mut blo, &mut bhi);
                    bl[k] = blo;
                    hl = bhi;
                    let (mut blo2, mut bhi2) = (0.0f32, 0.0f32);
                    self.split[k].run(hr, 1, &mut blo2, &mut bhi2);
                    br[k] = blo2;
                    hr = bhi2;
                }
                bl[(ns - 1) as usize] = hl;
                br[(ns - 1) as usize] = hr;
            }
            let (src_l, src_r) = if linear { (dl, dr) } else { (xl, xr) };
            let (mut ext_l, mut ext_r) = (src_l, src_r);
            if external {
                let (mut el, mut er) = (scl.unwrap()[i] * in_gain, scr.unwrap()[i] * in_gain);
                if linear {
                    self.lin_sc.process(&mut el, &mut er);
                }
                ext_l = el;
                ext_r = er;
                for k in 0..(ns - 1) {
                    let k = k as usize;
                    let (mut lo, mut hi) = (0.0f32, 0.0f32);
                    self.sc_split[k].run(el, 0, &mut lo, &mut hi);
                    sl0[k] = lo;
                    el = hi;
                    let (mut lo2, mut hi2) = (0.0f32, 0.0f32);
                    self.sc_split[k].run(er, 1, &mut lo2, &mut hi2);
                    sr0[k] = lo2;
                    er = hi2;
                }
                sl0[(ns - 1) as usize] = el;
                sr0[(ns - 1) as usize] = er;
            }
            self.delay.process(&mut dl, &mut dr);
            self.dry[0][i] = dl;
            self.dry[1][i] = dr;
            for b in 0..(nb as usize) {
                let (mut g, mut g2) = (1.0f32, 1.0f32);
                if !enabled[b] && (b as i32) == audition_now && layout.segment_of[b] >= 0 {
                    let unit = if free_lin { b } else { (layout.segment_of[b]) as usize };
                    let seg = layout.segment_of[b] as usize;
                    let (mut cl, mut cr) = if band_ext[b] { (sl0[seg], sr0[seg]) } else { (bl[unit], br[unit]) };
                    if self.sc_free[b] {
                        if band_ext[b] {
                            cl = ext_l;
                            cr = ext_r;
                        } else {
                            cl = src_l;
                            cr = src_r;
                        }
                        self.sc_filter[b].run(&mut cl, &mut cr);
                    }
                    self.audition_delay.process(&mut cl, &mut cr);
                    self.audition_buffer[0][i] = cl;
                    self.audition_buffer[1][i] = cr;
                    self.audition_valid = true;
                }
                if enabled[b] {
                    let unit = if free_lin { b } else { (layout.segment_of[b]) as usize };
                    let seg = layout.segment_of[b] as usize;
                    let ext = band_ext[b];
                    let (mut cl, mut cr);
                    if self.sc_free[b] {
                        cl = if ext { ext_l } else { src_l };
                        cr = if ext { ext_r } else { src_r };
                        self.sc_filter[b].run(&mut cl, &mut cr);
                    } else if ext {
                        cl = sl0[seg];
                        cr = sr0[seg];
                    } else {
                        cl = bl[unit];
                        cr = br[unit];
                    }
                    if (b as i32) == audition_now {
                        let (mut al, mut ar) = (cl, cr);
                        self.audition_delay.process(&mut al, &mut ar);
                        self.audition_buffer[0][i] = al;
                        self.audition_buffer[1][i] = ar;
                        self.audition_valid = true;
                    }
                    self.detector_peak[b] = self.detector_peak[b].max((cl.abs().max(cr.abs())) as f64);
                    let peak = (cl.abs().max(cr.abs())) as f64;
                    let lev = level[b];
                    if self.full_link[b] {
                        let v = self.follow(b, 0, peak, measured_det, fast, &curves, &a_a, &a_r, &a_r2, &a_g, &k_g, grows[b]) + lev;
                        g = to_gain(v) as f32;
                        g2 = g;
                    } else if self.link_m[b] <= 0.0 {
                        let kk = self.link_a[b];
                        let m0 = (1.0 - kk) * (cl.abs() as f64) + kk * peak;
                        g = to_gain(self.follow(b, 0, m0, measured_det, fast, &curves, &a_a, &a_r, &a_r2, &a_g, &k_g, grows[b]) + lev) as f32;
                        let m1 = (1.0 - kk) * (cr.abs() as f64) + kk * peak;
                        g2 = to_gain(self.follow(b, 1, m1, measured_det, fast, &curves, &a_a, &a_r, &a_r2, &a_g, &k_g, grows[b]) + lev) as f32;
                    } else {
                        let u = self.link_m[b];
                        let one = ((0.5 * ((cl as f64) + (if self.link_side[b] { -(cr as f64) } else { cr as f64 }))).abs());
                        let g_one = to_gain(self.follow(b, 1, (1.0 - u) * peak + u * one, measured_det, fast, &curves, &a_a, &a_r, &a_r2, &a_g, &k_g, grows[b]));
                        let g_linked = to_gain(self.follow(b, 0, peak, measured_det, fast, &curves, &a_a, &a_r, &a_r2, &a_g, &k_g, grows[b]));
                        let g_other = (1.0 - u) * g_linked + u;
                        let lg = db_to_gain(lev);
                        g = ((if self.link_side[b] { g_other } else { g_one }) * lg) as f32;
                        g2 = ((if self.link_side[b] { g_one } else { g_other }) * lg) as f32;
                    }
                }
                self.gain[b][i] = self.gain_delay[b].process(g);
                self.gain_b[b][i] = self.gain_delay_b[b].process(g2);
            }
            for u in 0..(nu as usize) {
                let (mut sl, mut sr2) = (bl[u], br[u]);
                if minimum {
                    for j in (u + 1)..((ns - 1) as usize) {
                        let j = j as usize;
                        sl = self.comp[u][j].allpass(sl, 0);
                        sr2 = self.comp[u][j].allpass(sr2, 1);
                    }
                }
                self.band_delay[u].process(&mut sl, &mut sr2);
                self.band[u][0][i] = sl;
                self.band[u][1][i] = sr2;
            }
        }

        // measured Dynamic phase
        if md == Phase::Dynamic as i32 && measured_dynamic(p) && !any_solo {
            if layout.lo_hz != self.dyn_lo
                || layout.hi_hz != self.dyn_hi
                || layout.lo_slope != self.dyn_lo_s
                || layout.hi_slope != self.dyn_hi_s
                || nb != self.dyn_nb
                || self.os_factor != self.dyn_os
                || self.band_ms != self.dyn_ms
            {
                self.dyn_lo = layout.lo_hz;
                self.dyn_hi = layout.hi_hz;
                self.dyn_lo_s = layout.lo_slope;
                self.dyn_hi_s = layout.hi_slope;
                self.dyn_nb = nb;
                self.dyn_os = self.os_factor;
                self.dyn_ms = self.band_ms;
                for g2 in self.dyn_gain.iter_mut() {
                    g2.fill(-1.0);
                }
            }
            let mut works = [false; BANDS];
            for b in 0..(nb as usize) {
                let i0 = param(b, 0);
                let w = enabled[b]
                    && (range_db(p[i0 + F_RANGE]).abs() >= 0.01
                        || level[b] != 0.0
                        || pan_l[b] != 1.0
                        || pan_r[b] != 1.0);
                if w && !self.dyn_works[b] {
                    for fl in self.dyn_band[b].iter_mut() {
                        fl.reset();
                    }
                    self.dyn_gain[b].fill(-1.0);
                }
                works[b] = w;
                self.dyn_works[b] = w;
            }
            for b in (nb as usize)..BANDS {
                self.dyn_works[b] = false;
            }
            let mut code_l = [0i32; BANDS];
            let mut code_h = [0i32; BANDS];
            for b in 0..(nb as usize) {
                code_l[b] = dynamic_side_code(layout.lo_slope[b]);
                code_h[b] = dynamic_side_code(layout.hi_slope[b]);
            }
            let narrow152 = on(p[REV152]);
            if self.os_factor <= 1 {
                let d0: Vec<f32> = self.dry[0][..n].to_vec();
                let d1: Vec<f32> = self.dry[1][..n].to_vec();
                let mut ga = [[0.0f32; CHUNK * MAX_FACTOR]; BANDS];
                let mut gb = [[0.0f32; CHUNK * MAX_FACTOR]; BANDS];
                for b in 0..BANDS {
                    ga[b][..n].copy_from_slice(&self.gain[b][..n]);
                    gb[b][..n].copy_from_slice(&self.gain_b[b][..n]);
                }
                let pan_a = self.pan_a;
                let pan_b = self.pan_b;
                let band_ms = self.band_ms;
                let (lo_hz, hi_hz) = (layout.lo_hz, layout.hi_hz);
                self.run_dyn(n, self.sr, 8, &d0, &d1, &ga, &gb, l, r, nb as usize, &works, &code_l, &code_h, narrow152, &band_ms, &pan_a, &pan_b, mx, out_gain, &lo_hz, &hi_hz);
                return;
            }
            let hi = n * (self.os_factor as usize);
            for c in 0..2 {
                let src: Vec<f32> = self.dry[c][..n].to_vec();
                let dry_c = self.dry[c];
                let _ = dry_c;
                let mut dst = vec![0.0f32; hi];
                self.up_dry[c].up_only(&src, n, &mut dst);
                self.hi_dry[c][..hi].copy_from_slice(&dst);
            }
            for b in 0..(nb as usize) {
                let src: Vec<f32> = self.gain[b][..n].to_vec();
                let mut dst = vec![0.0f32; hi];
                self.up_gain[b].up_only(&src, n, &mut dst);
                self.hi_gain[b][..hi].copy_from_slice(&dst);
                let src: Vec<f32> = self.gain_b[b][..n].to_vec();
                let mut dst = vec![0.0f32; hi];
                self.up_gain_b[b].up_only(&src, n, &mut dst);
                self.hi_gain_b[b][..hi].copy_from_slice(&dst);
            }
            let d0: Vec<f32> = self.hi_dry[0][..hi].to_vec();
            let d1: Vec<f32> = self.hi_dry[1][..hi].to_vec();
            let ga = self.hi_gain;
            let gb = self.hi_gain_b;
            let pan_a = self.pan_a;
            let pan_b = self.pan_b;
            let band_ms = self.band_ms;
            let (lo_hz, hi_hz) = (layout.lo_hz, layout.hi_hz);
            let rate = self.sr * (self.os_factor as f64);
            let every = 8 * (self.os_factor as usize);
            {
                let mut o0 = vec![0.0f32; hi];
                let mut o1 = vec![0.0f32; hi];
                self.run_dyn(hi, rate, every, &d0, &d1, &ga, &gb, &mut o0, &mut o1, nb as usize, &works, &code_l, &code_h, narrow152, &band_ms, &pan_a, &pan_b, mx, out_gain, &lo_hz, &hi_hz);
                self.hi_dry[0][..hi].copy_from_slice(&o0);
                self.hi_dry[1][..hi].copy_from_slice(&o1);
            }
            for c in 0..2 {
                let src: Vec<f32> = self.hi_dry[c][..hi].to_vec();
                if c == 0 {
                    self.down[c].down_only(&mut l[..n], n, &src);
                } else {
                    self.down[c].down_only(&mut r[..n], n, &src);
                }
            }
            return;
        }

        // combine
        let combine = |dl: f32,
                       dr: f32,
                       get_unit: &dyn Fn(usize) -> (f32, f32),
                       get_gain: &dyn Fn(usize) -> (f32, f32),
                       unit_band: &[i32; MAX_SEGMENTS],
                       band_ms: &[bool; BANDS],
                       soloed: &[bool; BANDS],
                       pan_a: &[f32; BANDS],
                       pan_b: &[f32; BANDS]|
         -> (f32, f32) {
            let (mut yl, mut yr) = if any_solo || minimum { (0.0f32, 0.0f32) } else { (dl, dr) };
            for u in 0..(nu as usize) {
                let b = unit_band[u];
                let (sl, sr2) = get_unit(u);
                if b < 0 {
                    if minimum && !any_solo {
                        yl += sl;
                        yr += sr2;
                    }
                    continue;
                }
                let b = b as usize;
                let (ga, gb) = get_gain(b);
                let gl = ga * pan_a[b];
                let gr = gb * pan_b[b];
                if band_ms[b] {
                    let mid = 0.5f32 * (sl + sr2);
                    let side = 0.5f32 * (sl - sr2);
                    if any_solo && !soloed[b] {
                        continue;
                    }
                    if any_solo || minimum {
                        yl += gl * mid + gr * side;
                        yr += gl * mid - gr * side;
                    } else if gl != 1.0 || gr != 1.0 {
                        yl += (gl - 1.0) * mid + (gr - 1.0) * side;
                        yr += (gl - 1.0) * mid - (gr - 1.0) * side;
                    }
                    continue;
                }
                if any_solo {
                    if soloed[b] {
                        yl += gl * sl;
                        yr += gr * sr2;
                    }
                } else if minimum {
                    yl += gl * sl;
                    yr += gr * sr2;
                } else if gl != 1.0 || gr != 1.0 {
                    yl += (gl - 1.0) * sl;
                    yr += (gr - 1.0) * sr2;
                }
            }
            ((dl + (yl - dl) * mx) * out_gain, (dr + (yr - dr) * mx) * out_gain)
        };

        if self.os_factor <= 1 {
            for i in 0..n {
                let band = self.band;
                let gain = self.gain;
                let gain_b = self.gain_b;
                let (ol, orr) = combine(
                    self.dry[0][i],
                    self.dry[1][i],
                    &|u: usize| (band[u][0][i], band[u][1][i]),
                    &|b: usize| (gain[b][i], gain_b[b][i]),
                    &unit_band,
                    &self.band_ms,
                    &soloed,
                    &self.pan_a,
                    &self.pan_b,
                );
                l[i] = ol;
                r[i] = orr;
            }
            return;
        }
        let hi = n * (self.os_factor as usize);
        for c in 0..2 {
            let src: Vec<f32> = self.dry[c][..n].to_vec();
            let mut dst = vec![0.0f32; hi];
            self.up_dry[c].up_only(&src, n, &mut dst);
            self.hi_dry[c][..hi].copy_from_slice(&dst);
        }
        for u in 0..(nu as usize) {
            for c in 0..2 {
                let src: Vec<f32> = self.band[u][c][..n].to_vec();
                let mut dst = vec![0.0f32; hi];
                self.up_band[u][c].up_only(&src, n, &mut dst);
                self.hi_band[u][c][..hi].copy_from_slice(&dst);
            }
        }
        for b in 0..(nb as usize) {
            let src: Vec<f32> = self.gain[b][..n].to_vec();
            let mut dst = vec![0.0f32; hi];
            self.up_gain[b].up_only(&src, n, &mut dst);
            self.hi_gain[b][..hi].copy_from_slice(&dst);
            let src: Vec<f32> = self.gain_b[b][..n].to_vec();
            let mut dst = vec![0.0f32; hi];
            self.up_gain_b[b].up_only(&src, n, &mut dst);
            self.hi_gain_b[b][..hi].copy_from_slice(&dst);
        }
        for k in 0..hi {
            let hi_band = self.hi_band;
            let hi_gain = self.hi_gain;
            let hi_gain_b = self.hi_gain_b;
            let (ol, orr) = combine(
                self.hi_dry[0][k],
                self.hi_dry[1][k],
                &|u: usize| (hi_band[u][0][k], hi_band[u][1][k]),
                &|b: usize| (hi_gain[b][k], hi_gain_b[b][k]),
                &unit_band,
                &self.band_ms,
                &soloed,
                &self.pan_a,
                &self.pan_b,
            );
            self.hi_dry[0][k] = ol;
            self.hi_dry[1][k] = orr;
        }
        for c in 0..2 {
            let src: Vec<f32> = self.hi_dry[c][..hi].to_vec();
            if c == 0 {
                self.down[c].down_only(&mut l[..n], n, &src);
            } else {
                self.down[c].down_only(&mut r[..n], n, &src);
            }
        }
    }
}

impl Effect for Multiband {
    fn set_engine_rev(&mut self, rev: i32) {
        self.engine_rev = rev;
    }
    fn prepare(&mut self, sample_rate: f64) {
        Multiband::prepare(self, sample_rate);
    }
    fn reset(&mut self) {
        Multiband::reset(self);
    }
    fn latency_samples(&self) -> i32 {
        self.latency
    }
    fn control_output(&self, k: usize) -> f32 {
        self.meters.read(k)
    }
    fn set_sidechain(&mut self, left: Option<&[f32]>, right: Option<&[f32]>) {
        match (left, right) {
            (Some(l), Some(r)) => {
                self.sc_l.clear();
                self.sc_l.extend_from_slice(l);
                self.sc_r.clear();
                self.sc_r.extend_from_slice(r);
            }
            _ => {
                self.sc_l.clear();
                self.sc_r.clear();
            }
        }
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], n: usize, p: &EffectParams, _bpm: f64) {
        self.last_params = *p;
        if c4_active(p) {
            if !self.c4_on {
                self.c4e.reset();
                self.c4_on = true;
            }
            self.latency = self.c4e.latency();
            let in_pk = block_peak(l, r, n);
            let mut extreme = [0.0f64; BANDS];
            self.c4e.process(&mut l[..n], &mut r[..n], n, p, &mut extreme);
            for b in 0..BANDS {
                let v = if b < c4::BANDS_N { ((extreme[b] / 30.0).clamp(-1.0, 1.0)) as f32 } else { 0.0 };
                self.meters.set(band_meter(b), v);
                self.meters.set(band_level_meter(b), 0.0);
            }
            self.meters.set(4, in_pk);
            self.meters.set(5, block_peak(l, r, n));
            self.sc_l.clear();
            self.sc_r.clear();
            return;
        }
        if self.c4_on {
            self.c4_on = false;
            self.la_ms = -1.0;
            self.mode = -1;
        }
        self.configure(p);
        let in_peak = block_peak(l, r, n);
        self.extreme = [0.0; BANDS];
        let scl: Vec<f32> = self.sc_l.clone();
        let scr: Vec<f32> = self.sc_r.clone();
        let have_sc = !scl.is_empty() && !scr.is_empty();
        let mut i = 0usize;
        while i < n {
            let m = CHUNK.min(n - i);
            if have_sc {
                self.process_chunk(&mut l[i..i + m], &mut r[i..i + m], Some(&scl[i..]), Some(&scr[i..]), m, p);
            } else {
                self.process_chunk(&mut l[i..i + m], &mut r[i..i + m], None, None, m, p);
            }
            let ab = audition_band(p);
            let nb = band_count(p);
            if ab >= 0 && ab < nb && self.audition_valid {
                let og = db_to_gain(trim_db(p[OUTPUT])) as f32;
                for k in 0..m {
                    l[i + k] = self.audition_buffer[0][k] * og;
                    r[i + k] = self.audition_buffer[1][k] * og;
                }
            }
            i += m;
        }
        let nb = band_count(p) as usize;
        for b in 0..BANDS {
            let v = if b < nb { ((self.extreme[b] / 30.0).clamp(-1.0, 1.0)) as f32 } else { 0.0 };
            self.meters.set(band_meter(b), v);
            let lv = if b < nb {
                level_meter_value(20.0 * (self.detector_peak[b] + 1.0e-12).log10())
            } else {
                0.0
            };
            self.meters.set(band_level_meter(b), lv);
            self.detector_peak[b] = 0.0;
        }
        self.meters.set(4, in_peak);
        self.meters.set(5, block_peak(l, r, n));
        self.sc_l.clear();
        self.sc_r.clear();
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

pub fn info() -> EffectInfo {
    const NAMES: [[&str; FIELDS_PER_BAND]; BANDS] = [
        ["B1 threshold", "B1 ratio", "B1 range", "B1 expand", "B1 knee", "B1 attack", "B1 release", "B1 level", "B1 on", "B1 solo"],
        ["B2 threshold", "B2 ratio", "B2 range", "B2 expand", "B2 knee", "B2 attack", "B2 release", "B2 level", "B2 on", "B2 solo"],
        ["B3 threshold", "B3 ratio", "B3 range", "B3 expand", "B3 knee", "B3 attack", "B3 release", "B3 level", "B3 on", "B3 solo"],
        ["B4 threshold", "B4 ratio", "B4 range", "B4 expand", "B4 knee", "B4 attack", "B4 release", "B4 level", "B4 on", "B4 solo"],
        ["B5 threshold", "B5 ratio", "B5 range", "B5 expand", "B5 knee", "B5 attack", "B5 release", "B5 level", "B5 on", "B5 solo"],
        ["B6 threshold", "B6 ratio", "B6 range", "B6 expand", "B6 knee", "B6 attack", "B6 release", "B6 level", "B6 on", "B6 solo"],
    ];
    let mut params: Vec<EffectParamInfo> = Vec::new();
    let defaults: [f32; FIELDS_PER_BAND] = [threshold_value(-18.0), 0.6, 0.3, 0.0, 0.5, 0.2, 0.2, 0.5, 1.0, 0.0];
    for b in 0..LEGACY_BANDS {
        for f in 0..FIELDS_PER_BAND {
            params.push(EffectParamInfo { name: NAMES[b][f], default_value: defaults[f] });
        }
    }
    params.push(EffectParamInfo { name: "Crossover 1", default_value: crossover_value(120.0) });
    params.push(EffectParamInfo { name: "Crossover 2", default_value: crossover_value(1000.0) });
    params.push(EffectParamInfo { name: "Crossover 3", default_value: crossover_value(6000.0) });
    params.push(EffectParamInfo { name: "Slope", default_value: 0.5 });
    params.push(EffectParamInfo { name: "Lookahead", default_value: 0.0 });
    params.push(EffectParamInfo { name: "Mix", default_value: 1.0 });
    params.push(EffectParamInfo { name: "Input", default_value: 0.5 });
    params.push(EffectParamInfo { name: "Output", default_value: 0.5 });
    for n in ["B1 lookahead", "B2 lookahead", "B3 lookahead", "B4 lookahead"] {
        params.push(EffectParamInfo { name: n, default_value: 1.0 });
    }
    for b in LEGACY_BANDS..BANDS {
        for f in 0..FIELDS_PER_BAND {
            params.push(EffectParamInfo { name: NAMES[b][f], default_value: defaults[f] });
        }
    }
    params.push(EffectParamInfo { name: "Crossover 4", default_value: crossover_value(10000.0) });
    params.push(EffectParamInfo { name: "Crossover 5", default_value: crossover_value(14000.0) });
    params.push(EffectParamInfo { name: "B5 lookahead", default_value: 1.0 });
    params.push(EffectParamInfo { name: "B6 lookahead", default_value: 1.0 });
    params.push(EffectParamInfo { name: "Bands", default_value: band_count_value(4) });
    for n in ["B1 pan", "B2 pan", "B3 pan", "B4 pan", "B5 pan", "B6 pan"] {
        params.push(EffectParamInfo { name: n, default_value: 0.5 });
    }
    params.push(EffectParamInfo { name: "External SC", default_value: 0.0 });
    params.push(EffectParamInfo { name: "Processing", default_value: 0.5 });
    params.push(EffectParamInfo { name: "Oversampling", default_value: 0.0 });
    params.push(EffectParamInfo { name: "Pan mode", default_value: 0.0 });
    params.push(EffectParamInfo { name: "Dynamic engine", default_value: 1.0 });
    for n in ["B1 link", "B2 link", "B3 link", "B4 link", "B5 link", "B6 link"] {
        params.push(EffectParamInfo { name: n, default_value: 0.5 });
    }
    for n in ["B1 link mode", "B2 link mode", "B3 link mode", "B4 link mode", "B5 link mode", "B6 link mode"] {
        params.push(EffectParamInfo { name: n, default_value: 0.0 });
    }
    for n in ["B1 SC filter", "B2 SC filter", "B3 SC filter", "B4 SC filter", "B5 SC filter", "B6 SC filter"] {
        params.push(EffectParamInfo { name: n, default_value: 0.0 });
    }
    for n in ["B1 SC low", "B2 SC low", "B3 SC low", "B4 SC low", "B5 SC low", "B6 SC low"] {
        params.push(EffectParamInfo { name: n, default_value: 0.0 });
    }
    for n in ["B1 SC high", "B2 SC high", "B3 SC high", "B4 SC high", "B5 SC high", "B6 SC high"] {
        params.push(EffectParamInfo { name: n, default_value: 1.0 });
    }
    for n in ["Crossover 1 slope", "Crossover 2 slope", "Crossover 3 slope", "Crossover 4 slope", "Crossover 5 slope"] {
        params.push(EffectParamInfo { name: n, default_value: 0.0 });
    }
    params.push(EffectParamInfo { name: "Band layout", default_value: 0.0 });
    const LO: [f64; BANDS] = [30.0, 120.0, 1000.0, 6000.0, 10000.0, 14000.0];
    const HI: [f64; BANDS] = [120.0, 1000.0, 6000.0, 30000.0, 14000.0, 30000.0];
    const LON: [&str; BANDS] = ["B1 low", "B2 low", "B3 low", "B4 low", "B5 low", "B6 low"];
    const HIN: [&str; BANDS] = ["B1 high", "B2 high", "B3 high", "B4 high", "B5 high", "B6 high"];
    const LSN: [&str; BANDS] = ["B1 low slope", "B2 low slope", "B3 low slope", "B4 low slope", "B5 low slope", "B6 low slope"];
    const HSN: [&str; BANDS] = ["B1 high slope", "B2 high slope", "B3 high slope", "B4 high slope", "B5 high slope", "B6 high slope"];
    const SCN: [&str; BANDS] = ["B1 SC input", "B2 SC input", "B3 SC input", "B4 SC input", "B5 SC input", "B6 SC input"];
    for b in 0..BANDS {
        params.push(EffectParamInfo { name: LON[b], default_value: edge_value(LO[b]) });
    }
    for b in 0..BANDS {
        params.push(EffectParamInfo { name: HIN[b], default_value: edge_value(HI[b]) });
    }
    for b in 0..BANDS {
        params.push(EffectParamInfo { name: LSN[b], default_value: 0.5 });
    }
    for b in 0..BANDS {
        params.push(EffectParamInfo { name: HSN[b], default_value: 0.5 });
    }
    for b in 0..BANDS {
        params.push(EffectParamInfo { name: SCN[b], default_value: 0.0 });
    }
    params.push(EffectParamInfo { name: "Detector", default_value: 1.0 });
    params.push(EffectParamInfo { name: "Revision", default_value: 1.0 });
    params.push(EffectParamInfo { name: "Audition", default_value: 0.0 });
    EffectInfo { name: "Prism Multiband", params }
}

pub fn default_params() -> EffectParams {
    let mut p: EffectParams = [0.0; crate::effects::MAX_EFFECT_PARAMS];
    let inf = info();
    for (i, pr) in inf.params.iter().enumerate() {
        p[i] = pr.default_value;
    }
    p
}

pub fn param_text(param: i32, v: f32) -> String {
    let db = |x: f64| format!("{x:+.1} dB");
    let band_field = param < (LEGACY_BANDS * FIELDS_PER_BAND) as i32
        || (param >= BAND5 as i32 && param < (BAND5 + 2 * FIELDS_PER_BAND) as i32);
    if band_field {
        let f = ((if param < BAND5 as i32 { param } else { param - BAND5 as i32 }) as usize) % FIELDS_PER_BAND;
        return match f {
            F_THRESHOLD => format!("{:.1} dB", threshold_db(v)),
            F_RATIO => {
                if is_infinite_ratio(v) {
                    "∞ : 1".to_string()
                } else {
                    ratio_text(ratio_of(v))
                }
            }
            F_RANGE => db(range_db(v)),
            F_MODE => {
                if on(v) { "expand".to_string() } else { "compress".to_string() }
            }
            F_KNEE => format!("{:.1} dB", knee_db(v)),
            F_ATTACK | F_RELEASE => format!("{:.0}%", (v as f64) * 100.0),
            F_LEVEL => db(level_db(v)),
            _ => {
                if on(v) { "on".to_string() } else { "off".to_string() }
            }
        };
    }
    match param as usize {
        XOVER1 | XOVER2 | XOVER3 | XOVER4 | XOVER5 => hz_text(crossover_hz(v)),
        BAND_COUNT_PARAM => format!("{}", 1 + pick(v, BANDS as i32)),
        SC_EXTERNAL => {
            if on(v) { "external".to_string() } else { "internal".to_string() }
        }
        PROCESSING_MODE => ["Linear Phase", "Dynamic Phase", "Minimum Phase"][(phase_of(v) as i32) as usize].to_string(),
        OVERSAMPLING => {
            if oversampling_of(v) == 1 { "Off".to_string() } else { format!("{}x", oversampling_of(v)) }
        }
        PAN_MODE => {
            if on(v) { "mid / side".to_string() } else { "left / right".to_string() }
        }
        DYNAMIC_ENGINE => {
            if on(v) { "measured".to_string() } else { "classic".to_string() }
        }
        BAND_LAYOUT => {
            if on(v) { "free".to_string() } else { "split".to_string() }
        }
        DETECTOR_LAW => {
            if on(v) { "measured".to_string() } else { "classic".to_string() }
        }
        REV152 => {
            if on(v) { "round 152".to_string() } else { "round 150".to_string() }
        }
        AUDITION => {
            let n = ((v as f64) * (BANDS as f64)).round_ties_even() as i32;
            if n > 0 { format!("Band {:.0}", n as f64) } else { "off".to_string() }
        }
        LOOKAHEAD => {
            if v <= 0.0 { "off".to_string() } else { ms_text(lookahead_ms(v)) }
        }
        MIX => format!("{:.0}%", (v as f64) * 100.0),
        INPUT | OUTPUT => db(trim_db(v)),
        _ => {
            let prm = param as usize;
            if prm >= BAND_LINK0 && prm < BAND_LINK0 + BANDS {
                if v <= 0.5 {
                    format!("{:.0}%", 100.0 * link_amount(v))
                } else {
                    format!("100%, {:.0}% only", 100.0 * link_only(v))
                }
            } else if prm >= BAND_LINK_MODE0 && prm < BAND_LINK_MODE0 + BANDS {
                if on(v) { "side".to_string() } else { "mid".to_string() }
            } else if prm >= BAND_SC_FREE0 && prm < BAND_SC_FREE0 + BANDS {
                if on(v) { "free".to_string() } else { "band".to_string() }
            } else if (prm >= BAND_SC_LOW0 && prm < BAND_SC_LOW0 + BANDS)
                || (prm >= BAND_SC_HIGH0 && prm < BAND_SC_HIGH0 + BANDS)
            {
                hz_text(sc_filter_hz(v))
            } else if prm >= XOVER_SLOPE0 && prm < XOVER_SLOPE0 + (BANDS - 1) {
                ["global", "12 dB/oct", "24 dB/oct", "48 dB/oct"][pick(v, 4) as usize].to_string()
            } else if prm == SLOPE {
                format!("{} dB/oct", slope_db_oct(v))
            } else if prm >= BAND_LO0 && prm < BAND_LO_SLOPE0 {
                hz_text(edge_hz(v))
            } else if prm >= BAND_LO_SLOPE0 && prm < BAND_SC_INPUT0 {
                format!("{:.1} dB/oct", slope_of_value(v))
            } else if prm >= BAND_SC_INPUT0 && prm < BAND_SC_INPUT0 + BANDS {
                if v < 0.25 {
                    "global".to_string()
                } else if v < 0.75 {
                    "plug-in input".to_string()
                } else {
                    "external".to_string()
                }
            } else if prm >= BAND_PAN0 && prm < BAND_PAN0 + BANDS {
                let x = pan_of(v);
                if x.abs() < 0.005 {
                    "C".to_string()
                } else if x < 0.0 {
                    format!("{:.0}% L", x.abs() * 100.0)
                } else {
                    format!("{:.0}% R", x.abs() * 100.0)
                }
            } else if prm >= BAND_LOOKAHEAD0 && prm < BAND_LOOKAHEAD0 + LEGACY_BANDS
                || (prm >= BAND_LOOKAHEAD4 && prm < BAND_LOOKAHEAD4 + 2)
            {
                ms_text(lookahead_ms(v))
            } else {
                format!("{v:.2}")
            }
        }
    }
}

pub fn make(initial: Option<&EffectParams>) -> Box<dyn Effect> {
    Box::new(Multiband::new(initial))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dynamics_suite::crest;

    const SR: f64 = 48000.0;
    const TPI: f64 = 3.141592653589793;

    fn run(p: &EffectParams, x: &[f32]) -> (Vec<f32>, i32) {
        let mut fx = Multiband::new(Some(p));
        fx.prepare(SR);
        fx.reset();
        let mut l = x.to_vec();
        let mut r = x.to_vec();
        let mut off = 0usize;
        while off < l.len() {
            let m = 512.min(l.len() - off);
            fx.process(&mut l[off..off + m], &mut r[off..off + m], m, p, 120.0);
            off += m;
        }
        let lat = fx.latency_samples();
        let mut y = vec![0.0f32; l.len()];
        for i in 0..l.len() {
            if i + (lat as usize) < l.len() && lat >= 0 {
                y[i] = l[i + lat as usize];
            }
        }
        (y, lat)
    }

    fn stair(levels: &[f64], hold: f64, hz: f64) -> (Vec<f32>, usize) {
        let per = (hold * SR) as usize;
        let mut x = vec![0.0f32; per * levels.len()];
        for i in 0..x.len() {
            x[i] = (10.0f64.powf(levels[i / per] / 20.0) * (2.0 * TPI * hz * i as f64 / SR).sin()) as f32;
        }
        (x, per)
    }

    fn rms_db(y: &[f32], a: usize, b: usize) -> f64 {
        let mut s = 0.0;
        for i in a..b {
            s += (y[i] as f64) * (y[i] as f64);
        }
        10.0 * (2.0 * s / (b - a) as f64 + 1e-30).log10()
    }

    fn stair_gains(x: &[f32], y: &[f32], per: usize, steps: usize) -> Vec<f64> {
        let tail = (0.2 * SR) as usize;
        (0..steps)
            .map(|k| {
                let e = (k + 1) * per;
                rms_db(y, e - tail, e) - rms_db(x, e - tail, e)
            })
            .collect()
    }

    fn tone(hz: f64, dbfs: f64, seconds: f64) -> Vec<f32> {
        let n = (seconds * SR) as usize;
        (0..n).map(|i| (10.0f64.powf(dbfs / 20.0) * (2.0 * TPI * hz * i as f64 / SR).sin()) as f32).collect()
    }

    // tests/DynamicsTests108.inc dyn108_prism_transparent_at_rest_and_band_dynamics
    #[test]
    fn prism_transparent_at_rest_and_band_dynamics() {
        let mut p = default_params();
        for b in 0..BANDS {
            p[param(b, F_RANGE)] = 0.5;
        }
        let mut noise = vec![0.0f32; (SR as usize) / 2];
        let mut seed: u32 = 1;
        for v in noise.iter_mut() {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            *v = (((seed >> 8) as f64) / 16777216.0 - 0.5) as f32;
        }
        let (y, _) = run(&p, &noise);
        let err = y.iter().zip(noise.iter()).map(|(a, b)| (*a - *b).abs()).fold(0.0f32, f32::max);
        assert_eq!(err, 0.0, "transparent at rest err={err}");

        let mut p = default_params();
        for b in 0..BANDS {
            p[param(b, F_ENABLED)] = if b == 1 { 1.0 } else { 0.0 };
        }
        p[XOVER1] = crossover_value(300.0);
        p[XOVER2] = crossover_value(3000.0);
        p[XOVER3] = crossover_value(12000.0);
        p[param(1, F_THRESHOLD)] = threshold_value(-30.0);
        p[param(1, F_RATIO)] = crest::ratio_value(4.0);
        p[param(1, F_RANGE)] = 0.0;
        p[param(1, F_KNEE)] = 0.0;
        let levels = [-40.0, -28.0, -22.0, -16.0, -10.0, -4.0];
        let measured = [0.0, -1.34, -5.70, -9.98, -14.11, -18.03];
        let (x, per) = stair(&levels, 0.6, 1000.0);
        let (y, _) = run(&p, &x);
        let g = stair_gains(&x, &y, per, levels.len());
        for k in 0..levels.len() {
            assert!((g[k] - measured[k]).abs() < 2.2, "band comp {}: {} vs {}", levels[k], g[k], measured[k]);
        }
        let (x, per) = stair(&levels, 0.6, 100.0);
        let (y, _) = run(&p, &x);
        let g = stair_gains(&x, &y, per, levels.len());
        assert!(g[g.len() - 1].abs() < 0.3, "100Hz {:?}", g);

        p[param(1, F_MODE)] = 1.0;
        let low = [-20.0, -34.0, -40.0, -60.0];
        let (x, per) = stair(&low, 0.6, 1000.0);
        let (y, _) = run(&p, &x);
        let g = stair_gains(&x, &y, per, low.len());
        assert!(g[0].abs() < 0.3 && g[1] < -7.0 && g[1] > -13.5 && g[2] < -17.0 && g[3] < -17.0 && g[3] > -31.0, "expansion {g:?}");

        p[param(1, F_RANGE)] = ((12.0 + 30.0) / 60.0) as f32;
        let high = [-40.0, -22.0, -4.0];
        let (x, per) = stair(&high, 0.6, 1000.0);
        let (y, _) = run(&p, &x);
        let g = stair_gains(&x, &y, per, high.len());
        assert!(g[0].abs() < 0.3 && g[1] > 4.0 && g[1] < 7.5 && g[2] > 10.0 && g[2] < 12.5, "up expansion {g:?}");

        p[param(1, F_RANGE)] = 0.5;
        p[param(1, F_LEVEL)] = ((-12.0 + 30.0) / 60.0) as f32;
        let gains: [f64; BANDS] = [0.0, -12.0, 0.0, 0.0, 0.0, 0.0];
        let mid = response_db(&p, &gains, SR, 1000.0);
        let lo = response_db(&p, &gains, SR, 60.0);
        let hi = response_db(&p, &gains, SR, 15000.0);
        assert!(mid < -10.0 && mid > -12.5 && lo > -1.0 && hi > -1.0, "response {mid} {lo} {hi}");
        let x = tone(1000.0, -20.0, 0.5);
        let (y, _) = run(&p, &x);
        assert!(((rms_db(&y, 12000, 24000) - rms_db(&x, 12000, 24000)) - mid).abs() < 0.2);
    }

    // tests/DynamicsTests108.inc dyn108_prism_attack_release_and_lookahead
    #[test]
    fn prism_attack_release_and_lookahead() {
        let mut p = default_params();
        for b in 0..BANDS {
            p[param(b, F_ENABLED)] = if b == 1 { 1.0 } else { 0.0 };
        }
        p[XOVER1] = crossover_value(300.0);
        p[XOVER2] = crossover_value(3000.0);
        p[param(1, F_THRESHOLD)] = threshold_value(-30.0);
        p[param(1, F_RATIO)] = crest::ratio_value(4.0);
        p[param(1, F_RANGE)] = 0.0;
        p[param(1, F_KNEE)] = 0.0;
        let n = (2.0 * SR) as usize;
        let mut x = vec![0.0f32; n];
        for i in 0..n {
            let db = if i >= SR as usize { -10.0 } else { -50.0 };
            x[i] = (10.0f64.powf(db / 20.0) * (2.0 * TPI * 1000.0 * i as f64 / SR).sin()) as f32;
        }
        p[param(1, F_ATTACK)] = 0.5;
        p[param(1, F_RELEASE)] = 0.0;
        let (y, _) = run(&p, &x);
        let gain_at = |sig_y: &[f32], sig_x: &[f32], i: usize| rms_db(sig_y, i - 24, i + 24) - rms_db(sig_x, i - 24, i + 24);
        let g0 = gain_at(&y, &x, (SR as usize) - 48);
        let g1 = gain_at(&y, &x, (SR as usize) + (0.9 * SR) as usize);
        let target = g0 + 0.5 * (g1 - g0);
        let mut a = 1e9f64;
        let mut i = SR as usize;
        while i < (SR as usize) + (0.95 * SR) as usize {
            let gv = gain_at(&y, &x, i);
            if (g1 < g0 && gv <= target) || (g1 >= g0 && gv >= target) {
                a = (i - SR as usize) as f64 / SR * 1000.0;
                break;
            }
            i += 12;
        }
        for i in 0..n {
            let db = if i >= SR as usize { -28.0 } else { -10.0 };
            x[i] = (10.0f64.powf(db / 20.0) * (2.0 * TPI * 1000.0 * i as f64 / SR).sin()) as f32;
        }
        let (y, _) = run(&p, &x);
        let g0 = gain_at(&y, &x, (SR as usize) - 48);
        let g1 = gain_at(&y, &x, (1.9 * SR) as usize);
        let mut r = 0.0f64;
        let mut i = (1.9 * SR) as usize;
        while i > SR as usize {
            if gain_at(&y, &x, i) < 0.5 * (g0 + g1) {
                r = (i - SR as usize) as f64 / SR * 1000.0;
                break;
            }
            i -= 12;
        }
        assert!(a > 5.0 && a < 22.0 && r > 40.0 && r < 160.0, "attack {a} release {r}");
        let (_, lat) = run(&p, &tone(1000.0, -40.0, 0.1));
        assert_eq!(lat, 0);
        p[LOOKAHEAD] = 1.0;
        let (_, lat) = run(&p, &tone(1000.0, -40.0, 0.1));
        assert_eq!(lat, 960);
    }

    #[test]
    fn prism_laws_round_trip_and_layout() {
        assert!((crossover_hz(crossover_value(1000.0)) - 1000.0).abs() < 0.01);
        assert!((threshold_db(threshold_value(-30.0)) + 30.0).abs() < 1e-4);
        assert_eq!(slope_db_oct(0.0), 12);
        assert_eq!(slope_db_oct(1.0), 48);
        assert_eq!(iir_slope(6.0), 6);
        assert_eq!(iir_slope(24.0), 24);
        assert_eq!(linear_fft_size(48000.0), 4096);
        assert_eq!(linear_latency(48000.0), 3072);
        let p = default_params();
        let l = layout_of(&p);
        assert_eq!(l.segments, 4);
        assert!((l.xover_hz[0] - 120.0).abs() < 0.01);
        assert!((l.xover_hz[1] - 1000.0).abs() < 0.01);
        assert!((l.xover_hz[2] - 6000.0).abs() < 0.01);
        assert_eq!(info().params.len(), COUNT);
        assert_eq!(param_text(PROCESSING_MODE as i32, 0.5), "Dynamic Phase");
        assert_eq!(param_text(param(0, F_MODE) as i32, 1.0), "expand");
        assert_eq!(band_count_value(4), 0.6);
    }

    #[test]
    fn prism_linear_minimum_and_c4_run_finite() {
        let mut p = default_params();
        let x = tone(1000.0, -12.0, 0.25);
        for mode_v in [0.0f32, 0.5, 1.0] {
            p[PROCESSING_MODE] = mode_v;
            let (y, lat) = run(&p, &x);
            assert!(y.iter().all(|v| v.is_finite()), "mode {mode_v}");
            if mode_v == 0.0 {
                assert_eq!(lat, 3072);
            }
        }
        p[PROCESSING_MODE] = 0.5;
        p[C4_LAW] = c4_law_value(false);
        let (y, lat) = run(&p, &x);
        assert_eq!(lat, 64);
        assert!(y.iter().all(|v| v.is_finite()));
        assert!(y.iter().any(|v| v.abs() > 1e-4));

        // oversampling: latency +55, tone preserved
        let mut p2 = default_params();
        for b in 0..BANDS {
            p2[param(b, F_RANGE)] = 0.5;
        }
        p2[OVERSAMPLING] = 0.5;
        let (y, lat) = run(&p2, &x);
        assert_eq!(lat, 55);
        assert!(y.iter().all(|v| v.is_finite()));
        let rin = rms_db(&x, 6000, 12000);
        let rout = rms_db(&y, 6000, 12000);
        assert!((rout - rin).abs() < 0.5, "os tone {rin} -> {rout}");

        // revision 1 (round 190lg): look-ahead switch on -> 20 ms latency, band compresses
        let mut p3 = default_params();
        p3[REVISION] = 1.0;
        p3[LOOKAHEAD_SWITCH] = 1.0;
        let (y, lat) = run(&p3, &tone(1000.0, -6.0, 0.5));
        assert_eq!(lat, 960);
        assert!(y.iter().all(|v| v.is_finite()));
        let loud = tone(1000.0, -6.0, 0.5);
        let (yq, _) = run(&p3, &loud);
        assert!(rms_db(&yq, 12000, 24000) < rms_db(&loud, 12000, 24000) - 0.5);
        let (yq2, _) = run(&p3, &tone(1000.0, -40.0, 0.5));
        let quiet = tone(1000.0, -40.0, 0.5);
        assert!((rms_db(&yq2, 12000, 24000) - rms_db(&quiet, 12000, 24000)).abs() < 0.5);
    }
}

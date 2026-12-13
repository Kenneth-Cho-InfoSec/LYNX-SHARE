//! Port of `src/core/ParametricEqFl.{h,cpp}` and `src/core/ParametricEqLinear.{h,cpp}`: FL Studio's Fruity
//! Parametric EQ 2 and Fruity Parametric EQ (v1) as exact engines (docs/analise/REA_rodada50.md; clean-room
//! reconstruction, no Image-Line code or data).
//!
//! Both run as FL-law variants of the 7-band parametric EQ: PEQ2 bands are RBJ-style biquad cascades
//! (steep orders, HQ half-band oversampling, the Frequency Splitter decimator for the external-resampler
//! mode, the "alternative" magnitude-matched design), PEQ1 bands are single biquads; the linear-phase mode
//! builds a windowed zero-phase FIR from the magnitude table and runs it as a block FFT convolver with a
//! cross-faded response change. Every float/double rounding follows the C++ order of operations.
//!
//! The C++ SIMD kernels (round 190kr two-lane cascade and half-band resamplers) are reproduced with their
//! scalar reference loops; `stages_match_reference` is the C++ test hook that pinned the two together.

use crate::effects::EffectParams;

pub const LAW_PARAM: usize = 36;
pub const PROCESSING_PARAM: usize = 37;
pub const LINEAR_PARAM: usize = 38;
pub const MASK_PARAM: usize = 39;
pub const V1_FREQ_PARAM: usize = 40;
pub const V1_MAIN_PARAM: usize = 47;
pub const LINEAR_QUALITY_PARAM: usize = 40; // Parametric EQ 2 law only (shares the v1 slot)
pub const LINEAR_FADE_PARAM: usize = 41;

const TWO_PI: f64 = 6.283185307179586;
const LN2: f64 = 0.69314718055994529;
const HALF_LN2: f64 = 0.34657359027997264;
const INV_SQRT2: f64 = 0.70710678118654746;
const FREQ_STEP: f64 = 0.00015206580024203624; // log2(1000) / 65536
const DB_TO_LN: f32 = 0.115129255; // ln(10) / 20 as a float
const FLUSH_BELOW: f32 = 5.9604644775390625e-08; // 2^-24
const PI: f64 = 3.141592653589793;
const HALF_PI: f64 = 1.5707963267948966;

// FL's UI type -> internal design type
const INTERNAL_TYPE: [i32; 8] = [0, 1, 2, 4, 3, 6, 7, 8];
// per-stage tables of the "steep" orders, row = |order|
const STEEP_CUT_Q: [[f32; 4]; 4] = [
    [1.0, 1.0, 1.0, 1.0],
    [1.98340166, 0.749214649, 1.0, 1.0],
    [2.64303994, 1.08151865, 0.694244742, 1.0],
    [3.57645154, 1.14173281, 1.04471076, 0.655118585],
];
const STEEP_SHELF_S: [[f32; 4]; 4] = [
    [1.0, 1.0, 1.0, 1.0],
    [2.63044715, 0.615644455, 1.0, 1.0],
    [5.16122818, 1.10927105, 0.509867311, 1.0],
    [10.3191233, 1.51443529, 0.694032848, 0.552996695],
];
const STEEP_PEAK_OFFSET: [[f32; 4]; 4] = [
    [0.0, 0.0, 0.0, 0.0],
    [-0.25, 0.25, 0.0, 0.0],
    [-0.475, 0.0, 0.475, 0.0],
    [-0.775, -0.3, 0.3, 0.775],
];
const STEEP_PEAK_WIDTH: [[f32; 4]; 4] = [
    [1.0, 1.0, 1.0, 1.0],
    [1.0, 1.0, 1.0, 1.0],
    [1.0, 1.57079637, 1.0, 1.0],
    [1.0, 1.57079637, 1.57079637, 1.0],
];
const STEEP_PEAK_GAIN: [f32; 4] = [0.5, 0.32125, 0.2442, 0.214445];
const STEEP_PEAK_SCALE: [f32; 4] = [1.0, 0.5, 1.0 / 3.0, 0.25];
// FL UI type <-> LYNX band type (off, peak, lowShelf, highShelf, lowCut, highCut, bandPass, notch)
const LYNX_OF_FL: [i32; 8] = [0, 5, 6, 4, 7, 2, 1, 3];
const FL_OF_LYNX: [i32; 8] = [0, 6, 5, 7, 3, 1, 2, 4];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Law {
    Lynx = 0,
    Peq2 = 1,
    Peq1 = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Processing {
    Plain = 0,
    Hq = 1,
    HqExternal = 2,
    HqAlternative = 3,
}

impl Processing {
    pub fn from_int(v: i32) -> Self {
        match v {
            1 => Processing::Hq,
            2 => Processing::HqExternal,
            3 => Processing::HqAlternative,
            _ => Processing::Plain,
        }
    }
}

/// FL's controls as integers (the plugin's own saved values).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    pub law: Law,
    pub gain: [i32; 7],
    pub freq: [i32; 7],
    pub width: [i32; 7],
    pub type_: [i32; 7], // FL's UI type 0..7
    pub order: [i32; 7], // -3..3
    pub main: i32,       // PEQ2 -1800..1800; PEQ1 raw (128 = 0 dB)
    pub processing: Processing,
    pub linear_phase: bool,
    pub linear_quality: i32,
    pub linear_fade: i32,
    pub mask: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            law: Law::Peq2,
            gain: [0; 7],
            freq: [0; 7],
            width: [0; 7],
            type_: [0; 7],
            order: [0; 7],
            main: 0,
            processing: Processing::Plain,
            linear_phase: false,
            linear_quality: 2,
            linear_fade: 0,
            mask: 0x7F,
        }
    }
}

/// One biquad stage of a band: FL's internal type, coefficients (a0 = 1) and Direct-Form-I state
/// (x1 L/R, x2 L/R, y1 L/R, y2 L/R).
#[derive(Clone, Copy, Debug)]
pub struct Stage {
    pub type_: i32,
    pub b0: f64,
    pub b1: f64,
    pub b2: f64,
    pub a1: f64,
    pub a2: f64,
    pub s: [f64; 8],
}

impl Default for Stage {
    fn default() -> Self {
        Self { type_: 0, b0: 1.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0, s: [0.0; 8] }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Band {
    pub type_: i32, // FL's internal type (0 off, 1 LP, 2 BP, 3 notch, 4 HP, 6 low shelf, 7 peaking, 8 high shelf)
    pub active: i32, // 0 = not processed, -1 = always, > 0 = frames left (a peaking/shelf band at 0 dB)
    pub stages: i32,
    pub stage: [Stage; 4],
}

impl Default for Band {
    fn default() -> Self {
        Self { type_: 0, active: 0, stages: 0, stage: [Stage::default(); 4] }
    }
}

fn i32_at(d: &[u8], offset: usize) -> i32 {
    if offset + 4 <= d.len() {
        i32::from_le_bytes([d[offset], d[offset + 1], d[offset + 2], d[offset + 3]])
    } else {
        0
    }
}

fn sinh_rtl(x: f64) -> f64 {
    if x.abs() <= 1.0e-12 {
        return 0.0;
    }
    (x.exp() - (-x).exp()) / 2.0
}

/// Power(base, e) on floats for a non-integral exponent: exp(e * ln base) with the plugin's integral path.
fn power_f(base: f32, e: f32) -> f32 {
    if e == 0.0 {
        return 1.0;
    }
    if base == 0.0 {
        return if e > 0.0 { 0.0 } else { 1.0 };
    }
    if e.trunc() == e && e.abs() < 2147483647.0 {
        let mut r = 1.0f64;
        let mut b = base as f64;
        let mut k = e.abs() as i64;
        while k > 0 {
            if k & 1 != 0 {
                r *= b;
            }
            b *= b;
            k >>= 1;
        }
        return (if e < 0.0 { 1.0 / r } else { r }) as f32;
    }
    ((e as f64) * (base as f64).ln()).exp() as f32
}

/// Biquad design from (A, alpha, sin w, cos w), per internal type.
fn design_stage(st: &mut Stage, type_: i32, a: f64, alpha: f64, sn: f64, cs: f64) {
    st.type_ = type_;
    if (1..=5).contains(&type_) {
        let d = 1.0 / (alpha + 1.0);
        st.a1 = d * cs * -2.0;
        st.a2 = d * (1.0 - alpha);
        match type_ {
            1 => {
                st.b1 = d * (1.0 - cs);
                st.b0 = st.b1 * 0.5;
                st.b2 = st.b0;
            }
            2 => {
                st.b1 = 0.0;
                st.b0 = d * alpha;
                st.b2 = d * -alpha;
            }
            3 => {
                st.b1 = st.a1;
                st.b0 = d;
                st.b2 = d;
            }
            4 => {
                st.b1 = d * -(cs + 1.0);
                st.b0 = -st.b1 * 0.5;
                st.b2 = st.b0;
            }
            _ => {
                st.b1 = st.a1;
                st.b0 = st.a2;
                st.b2 = 1.0;
            }
        }
        return;
    }
    if type_ == 6 || type_ == 8 {
        let k = (a - 1.0) * cs;
        let beta = alpha * sn;
        if type_ == 6 {
            let d = 1.0 / (a + 1.0 + k + beta);
            st.a1 = d * ((a - 1.0) + (a + 1.0) * cs) * -2.0;
            st.a2 = d * ((a + 1.0 + k) - beta);
            st.b1 = d * a * 2.0 * ((a - 1.0) - (a + 1.0) * cs);
            st.b0 = d * a * (((a + 1.0) - k) + beta);
            st.b2 = d * a * (((a + 1.0) - k) - beta);
        } else {
            let d = 1.0 / (((a + 1.0) - k) + beta);
            st.a1 = d * ((a - 1.0) - (a + 1.0) * cs) * 2.0;
            st.a2 = d * (((a + 1.0) - k) - beta);
            st.b1 = d * a * -2.0 * ((a - 1.0) + (a + 1.0) * cs);
            st.b0 = d * a * (a + 1.0 + k + beta);
            st.b2 = d * a * ((a + 1.0 + k) - beta);
        }
        return;
    }
    if type_ == 7 {
        let d = 1.0 / (alpha / a + 1.0);
        st.a1 = d * cs * -2.0;
        st.a2 = d * (1.0 - alpha / a);
        st.b1 = st.a1;
        st.b0 = d * (alpha * a + 1.0);
        st.b2 = d * (1.0 - alpha * a);
        return;
    }
    st.b0 = 1.0;
    st.b1 = 0.0;
    st.b2 = 0.0;
    st.a1 = 0.0;
    st.a2 = 0.0;
}

// ------------------------------------------------------------------------------------ "alternative design"
// Magnitude-matched design: poles placed as in the analog prototype, zeros fitted so the gain at DC,
// Nyquist and the centre/corner follows the analog response; no frequency warping.

fn sqrt_pos(x: f64) -> f64 {
    if x > 0.0 { x.sqrt() } else { 0.0 }
}

fn analog_poles(f: f64, q: f64, a1: &mut f64, a2: &mut f64) {
    let decay = ((f * -HALF_PI) / q).exp();
    let d = 1.0 / ((q * 4.0) * q);
    let c = if q <= 0.5 {
        ((d - 1.0).sqrt() * PI * f).cosh()
    } else {
        ((1.0 - d).sqrt() * PI * f).cos()
    };
    *a1 = (decay * c) * -2.0;
    *a2 = decay * decay;
}

fn finish_matched(pole0: f64, pole_x: f64, zero0: f64, zero_x: f64, amp_scale: f64, st: &mut Stage) {
    let rp = sqrt_pos(pole0);
    let hp = (rp + 1.0) * 0.5;
    let norm = 1.0 / (sqrt_pos(hp * hp + pole_x) + hp);
    let rz = sqrt_pos(zero0);
    let hz = (rz + 1.0) * 0.5;
    let n0 = sqrt_pos(hz * hz + zero_x) + hz;
    let gain = norm * amp_scale;
    st.b0 = gain * n0;
    st.b1 = gain * (1.0 - rz);
    st.b2 = gain * -(zero_x / n0);
    st.a1 = norm * (1.0 - rp);
    st.a2 = norm * -(norm * pole_x);
}

fn matched_low_pass(f: f64, q: f64, st: &mut Stage) {
    let mut k = 1.0 / (q * q);
    if !(k < 1.99) && !(k >= 2.0) {
        k = 1.99;
    }
    let c0 = 0.6366197723675814 / f;
    let nyq = (c0 * c0) * (k - 2.0);
    let f2 = f * f;
    let f4 = f2 * f2;
    let fm1 = f2 - 1.0;
    let den = ((k * f) * f) + fm1 * fm1;
    let at_nyq = f4 / den;
    let at_nyq_r = at_nyq / (at_nyq - 1.0);
    let fm = f.min(0.5);
    let fmf = fm * f;
    let dm = f2 - fm * fm;
    let at_m = f4 / (((fmf * fmf) * k) + dm * dm);
    let at_m_r = at_m / (at_m - 1.0);
    let sm = (fm * HALF_PI).sin();
    let pm = sm * sm;
    let g1 = ((((at_m_r - at_nyq_r) * nyq) + (1.0 / pm)) - 1.0) / (at_nyq_r - (at_m_r * pm));
    let g2 = (g1 + nyq) * at_nyq_r;
    let mut pole0 = (nyq - g2) + g1;
    let mut pole_x = g1 * -0.25;
    let mut zero0 = -g2;
    let mut zero_x = -0.0f64;
    let h = 1.0 - (k * 0.5);
    if !(k >= 2.0) && !(((h * f) * f) >= 1.0) {
        let sr = ((sqrt_pos(h) * f) * HALF_PI).sin();
        let pr = sr * sr;
        let cr = 1.0 - pr;
        let peak = 1.0 / (k - ((k * 0.25) * k));
        let peak_m1 = peak - 1.0;
        let p0 = ((cr * peak_m1) * cr) / (((peak - at_nyq) * sr) * (pr * sr));
        let z0 = (p0 / den) * f4;
        let ipr2 = 1.0 / (pr * pr);
        let px = ((((p0 - z0) - nyq) * 0.25) / peak_m1) - (ipr2 * 0.25);
        pole0 = p0;
        pole_x = px;
        zero0 = z0;
        zero_x = ((peak_m1 * 0.25) * ipr2) + (px * peak);
    }
    finish_matched(pole0, pole_x, zero0, zero_x, 1.0, st);
}

fn matched_high_pass(f: f64, q: f64, st: &mut Stage) {
    let k = 1.0 / (q * q);
    let f2 = f * f;
    let fm1 = f2 - 1.0;
    let kf = f2 * k;
    let c5 = 0.16425571607494938 / (f2 * f2);
    let nyq = ((fm1 * fm1) + kf) * c5;
    let hk = k * 0.5;
    let h = 1.0 - hk;
    let fm = f.min(0.5);
    let fm2 = fm * fm;
    let dm = f2 - fm2;
    let sm = (fm * HALF_PI).sin();
    let pm = sm * sm;
    let gm = ((((((((kf * fm) * fm) + (dm * dm)) * (pm * c5)) / (fm2 * fm2)) - nyq) * 0.25) / (1.0 - pm)) - (0.25 / pm);
    let gn = -0.25 - (nyq * 0.25);
    let (pole0, pole_x) = if k >= 2.0 {
        (nyq, gm)
    } else if f2 >= h {
        (nyq, ((gm - gn) * (((fm1 + hk) * q).min(1.0))) + gn)
    } else {
        let sr = ((f / sqrt_pos(h)) * HALF_PI).sin();
        let pr = sr * sr;
        let peak = 1.0 / (1.0 / (k - ((k * 0.25) * k)));
        let px = (-0.25 / (pr * pr)) - ((peak * c5) * 0.25);
        (((((c5 + c5) * pr) * peak) + 1.0) - ((4.0 - (pr * 8.0)) * px), px)
    };
    let rz = sqrt_pos(c5);
    let rp = sqrt_pos(pole0);
    let hp = (rp + 1.0) * 0.5;
    let norm = 1.0 / (sqrt_pos(hp * hp + pole_x) + hp);
    let n0 = rz * 0.5;
    st.b0 = norm * n0;
    st.b1 = norm * -rz;
    st.b2 = norm * ((c5 * 0.25) / n0);
    st.a1 = norm * (1.0 - rp);
    st.a2 = norm * -(norm * pole_x);
}

fn matched_peak(f: f64, q: f64, a: f64, st: &mut Stage) {
    if (a - 1.0).abs() < 0.001 {
        st.b0 = 1.0;
        st.b1 = 0.0;
        st.b2 = 0.0;
        st.a1 = 0.0;
        st.a2 = 0.0;
        return;
    }
    let q2 = q * q;
    let bw_root = sqrt_pos((q2 + 0.5) + sqrt_pos(q2 + 0.25));
    let iq2 = 1.0 / q2;
    let f2 = f * f;
    let fm1 = f2 - 1.0;
    let fm1sq = fm1 * fm1;
    let ef = ((f2 * a) * iq2) + fm1sq;
    let fq = f2 * iq2;
    let ia = 1.0 / a;
    let (pole0, pole_x, zero0, zero_x) = if f >= 1.0 {
        let e = q / bw_root;
        let se = (e * HALF_PI).sin();
        let pe = se * se;
        let e2 = e * e;
        let ef2 = e2 * f2;
        let de = f2 - e2;
        let dsq = de * de;
        let at_e = ((((ef2 * a) * iq2) + dsq) / (((ef2 * iq2) * ia) + dsq));
        let at_n = ef / ((fq * ia) + fm1sq);
        let pole0 = ((1.0 - pe) * (at_e - 1.0)) / ((at_n - at_e) * pe);
        (pole0, 0.0, at_n * pole0, 0.0)
    } else {
        let sc = (f * HALF_PI).sin();
        let pc = sc * sc;
        let ipc = 1.0 / pc;
        let se = (((f * q) / bw_root) * HALF_PI).sin();
        let pe = se * se;
        let a2 = a * a;
        let t29 = 1.0 - a2;
        let t30 = t29 * ipc;
        let t31 = ((((ipc * pe) - 2.0) * t30) + ((1.0 - a) / pe)) / (a - a2);
        let at_n = ef / ((fq / a) + fm1sq);
        let x = (((((ipc - 2.0) * t30) + (1.0 - at_n)) / (at_n - a2)) - t31) / (1.0 - pe);
        let t34 = t31 - (x * pe);
        let t41 = (t29 / (pc * pc)) + (x * a2);
        let pole0 = (t34 + 1.0) + x;
        let zero0 = ((((((a2 - 1.0) + a2) - 1.0) * ipc) + (t34 * a2)) + 1.0) + t41;
        (pole0, x * -0.25, zero0, t41 * -0.25)
    };
    finish_matched(pole0, pole_x, zero0, zero_x, 1.0, st);
}

fn shelf_ratio(zero_base: f64, pole_base: f64, m2: f64, q2: f64, scale: f64) -> f64 {
    let dz = zero_base - m2;
    let dp = pole_base - m2;
    ((((dz * dz) * q2) + (zero_base * m2)) * scale) / (((dp * dp) * q2) + (pole_base * m2))
}

fn matched_shelf(low: bool, f: f64, q: f64, a: f64, st: &mut Stage) {
    if (a - 1.0).abs() < 0.001 {
        st.b0 = 1.0;
        st.b1 = 0.0;
        st.b2 = 0.0;
        st.a1 = 0.0;
        st.a2 = 0.0;
        return;
    }
    let q2 = q * q;
    let spread = (1.0 / a).max(a);
    let s1 = sqrt_pos(spread);
    let s2 = if spread > 0.0 { spread.sqrt().sqrt() } else { 0.0 };
    let x = if low { s2 * f } else { f / s2 };
    let base = if low { (x * x) / (s1 * s1) } else { x * x };
    let lo = base / a.min(1.0);
    let hi = a.max(1.0) * base;
    let (p, z) = if low { (lo, hi) } else { (hi, lo) }; // pole / zero corner (squared)
    let scale = if low { 1.0 / (a * a) } else { a * a };
    let ratio = |m2: f64| shelf_ratio(z, p, m2, q2, scale);

    let iq2 = 1.0 / q2;
    let wp = sqrt_pos(p) * HALF_PI;
    let decay = ((-1.0 / q) * wp).exp();
    let c4 = 4.0 - iq2;
    let osc = if q <= 0.5 {
        (wp * sqrt_pos(iq2 - 4.0)).cosh()
    } else if c4 > 0.0 {
        (wp * c4.sqrt()).cos()
    } else {
        (wp * 0.0).cos()
    };
    let pa1 = (osc * decay) * -2.0;
    let pa2 = decay * decay;
    let sum_n = (1.0 - pa1) + pa2;
    let sum_n2 = sum_n * sum_n;
    let sum_d = (pa1 + 1.0) + pa2;
    let isum_d2 = 1.0 / (sum_d * sum_d);

    let k2 = iq2 - 2.0;
    let rr = -((s1 * s1 + 1.0) / (k2 * s1));
    let r = rr - sqrt_pos((rr * rr) - 1.0);
    let v = if low { (1.0 / s1) * r } else { s1 * r };
    let y = x * sqrt_pos(v);
    let c2 = k2 * 0.4052847345693511;
    let ends = ((0.4052847345693511 / p) - (0.4052847345693511 / z)) * k2;
    let m = (if low { (1.0 / s1) * x } else { x }).min(0.5);
    let fm = ratio(m * m);
    let fm_r = fm / (fm - 1.0);
    let f1 = ratio(1.0);
    let f1_r = f1 / (f1 - 1.0);
    let sm = (m * HALF_PI).sin();
    let pm = sm * sm;
    let g1 = ((((fm_r - f1_r) * ends) + (1.0 / pm)) - 1.0) / (f1_r - (fm_r * pm));
    let g2 = -((ends + g1) * f1_r) - 1.0;
    let sy = (y * HALF_PI).sin();
    let py = sy * sy;
    let sr = (r * HALF_PI).sin();
    let ipr = 1.0 / (sr * sr);
    let wv = if low { v } else { r / s1 };
    let zv = if low { a.max(1.0) * wv } else { wv / a.min(1.0) };
    let pv = if low { wv / a.min(1.0) } else { wv * a.max(1.0) };
    let fv1 = shelf_ratio(zv, pv, 1.0, q2, scale);
    let r2 = r * r;
    let fvr = shelf_ratio(zv, pv, r2, q2, scale);
    let expo = (((r * sqrt_pos(a))
        * ((((2.0 - (ipr + ipr)) * (fv1 - 1.0)) * (fvr - 1.0)) / (fv1 - fvr)))
        / ((if low { a - 1.0 } else { 1.0 - a }) * c2))
        .ln()
        / r.ln();
    let h = y.powf(expo) * (((z - p) * c2) / (p * z));
    let fy = ratio(y * y);
    let fy_m1 = fy - 1.0;
    let u = (-2.0 / py) - (h / fy_m1);
    let yr = y / r;
    let fyr = ratio(yr * yr);
    let fyr_m1 = fyr - 1.0;
    let syr = (yr * HALF_PI).sin();
    let pyr = syr * syr;
    let dyr = fyr - fy;
    let w87 = (((py * fyr_m1) - (fy_m1 * pyr)) * -2.0) / ((py * dyr) * pyr);
    let py2 = py * py;
    let t89 = fy_m1 / py2;
    let t90 = u - h;
    let t91 = (((((f1 + t89) - 1.0) - t90) + (f1 * u)) / (fy - f1));
    let t92 = pyr * py;
    let t93 = ((py2 * fyr_m1) - ((pyr * pyr) * fy_m1)) / ((t92 * t92) * dyr);
    let above = y >= r;
    let at_nyq = y >= 1.0;
    let t94 = if above { if at_nyq { g1 } else { t91 } } else { t93 };
    let t104 = if above { if at_nyq { 0.0 } else { (fy * t91) - t89 } } else { (fy * t93) - t89 };
    let pz = f1 * sum_n2;

    let (pole0, pole_x, zero0, zero_x) = if q2 <= 0.6 {
        let mz = (if low { x / sqrt_pos(s1) } else { x * sqrt_pos(s1) }).min(0.2);
        let mz2 = mz * mz;
        let fz = ratio(mz2);
        let sz = (mz * HALF_PI).sin();
        let pz2 = sz * sz;
        (
            sum_n2 * isum_d2,
            (pa2 * -4.0) * isum_d2,
            pz * isum_d2,
            (((((((sum_n2 * fz) - pz) / (1.0 - pz2)) + ((fz - 1.0) / (isum_d2 * pz2))) * 0.25)
                + ((pa2 * -4.0) * fz))
                * isum_d2),
        )
    } else {
        (
            ((if above { if at_nyq { ends + g2 } else { u } } else { w87 }) + 1.0) + t94,
            t94 * -0.25,
            ((if above { if at_nyq { g2 } else { t90 } } else { (((fy_m1 + fy_m1) / py) + (fy * w87)) }) + 1.0) + t104,
            t104 * -0.25,
        )
    };
    finish_matched(pole0, pole_x, zero0, zero_x, if low { a } else { 1.0 }, st);
}

fn design_alternative(st: &mut Stage, type_: i32, freq_hz: f64, q: f64, gain: f64, host_rate: f64) {
    st.type_ = type_;
    let f = ((freq_hz / host_rate) * 2.0) as f32 as f64;
    let qq = q as f32 as f64;
    let a = 10.0f64.powf((gain as f32 as f64) * 0.05);
    match type_ {
        1 => matched_low_pass(f, qq, st),
        4 => matched_high_pass(f, qq, st),
        7 => matched_peak(f, qq, a, st),
        6 => matched_shelf(true, f, qq, a, st),
        8 => matched_shelf(false, f, qq, a, st),
        2 => {
            let (mut a1, mut a2) = (0.0, 0.0);
            analog_poles(f, qq, &mut a1, &mut a2);
            let s = (f * HALF_PI).sin();
            let p1 = s * s;
            let p0 = 1.0 - p1;
            let e1 = (1.0 - a1) + a2;
            let n1 = e1 * e1;
            let e0 = (a1 + 1.0) + a2;
            let n0 = e0 * e0;
            let n2 = a2 * -4.0;
            let t14 = (((p0 - p1) * 4.0) * n2) + (n1 - n0);
            let r1 = ((((p1 * n1) + (p0 * n0)) + (((p0 * 4.0) * p1) * n2)) - (t14 * p1)) / ((p1 * 4.0) * p1);
            let t16 = (((p1 - p0) * 4.0) * r1) + t14;
            st.b1 = t16.sqrt() * -0.5;
            st.b0 = ((((t16 * 0.25) + r1).sqrt()) - st.b1) * 0.5;
            st.b2 = -st.b0 - st.b1;
            st.a1 = a1;
            st.a2 = a2;
        }
        3 => {
            let (mut a1, mut a2) = (0.0, 0.0);
            analog_poles(f, qq, &mut a1, &mut a2);
            let c = (f * PI).cos() * -2.0;
            let g = ((a1 + 1.0) + a2) / ((1.0 + c) + 1.0);
            st.b0 = 1.0 * g;
            st.b1 = g * c;
            st.b2 = g * 1.0;
            st.a1 = a1;
            st.a2 = a2;
        }
        _ => {
            st.b0 = 1.0;
            st.b1 = 0.0;
            st.b2 = 0.0;
            st.a1 = 0.0;
            st.a2 = 0.0;
        }
    }
}

// Parametric EQ 2 band design
fn design_peq2(s: &Settings, b: usize, rate: f64, band: &mut Band) {
    let ui = s.type_[b];
    let t = if (0..8).contains(&ui) { INTERNAL_TYPE[ui as usize] } else { 0 };
    let freq = (((s.freq[b] as f32) as f64 * FREQ_STEP * LN2).exp() * 20.0) as f32;
    let order = s.order[b].clamp(-3, 3);
    let n = order.abs();
    let steep = order < 0;
    let inv = (1.0f32 / (n + 1) as f32);
    let kbp = ((((DB_TO_LN * 3.0) as f64).exp() as f32 as f64 / ((DB_TO_LN * 6.0) as f64).exp() as f32 as f64)
        * ((n + 1) as f64).sqrt()) as f32;
    let knotch = 1.0f32 / kbp;

    band.type_ = t;
    band.stages = 0;
    if t < 1 {
        band.active = 0;
        return;
    }
    let w = s.width[b] as f32 * 1.52587890625e-05f32;
    let mut gain = 0.0f32;
    if t < 6 {
        band.active = -1;
    } else {
        gain = s.gain[b] as f32 * 0.01;
        band.active = if gain == 0.0 { (rate as i32) / 5 } else { -1 };
    }
    let wk = (1.0 / rate) * TWO_PI;
    let alternative = s.processing == Processing::HqAlternative;
    band.stages = n + 1;
    for k in 0..=n {
        let (mut a_g, mut alpha, mut sn, mut cs) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
        let mut alt_freq = freq as f64;
        let mut alt_q = 0.0f64;
        let mut alt_gain = 0.0f64;
        if t == 2 || t == 3 {
            let om = ((freq as f64) * wk).min(3.138451099395752);
            sn = om.sin();
            cs = om.cos();
            let bw = ((w as f64) * 4.9 + 0.1) * (if t == 2 { kbp } else { knotch }) as f64;
            alpha = sn * sinh_rtl((HALF_LN2 * bw * om) / sn);
            alt_q = 1.0 / (sinh_rtl(HALF_LN2 * bw) * 2.0);
        } else if t == 1 || t == 4 {
            let om = ((freq as f64) * wk).min(3.138451099395752);
            sn = om.sin();
            cs = om.cos();
            let mut q = (1.0f32 - w) as f64;
            q = q * q * q * 9.9 + 0.1;
            if n > 0 {
                q = power_f(q as f32, inv) as f64;
            }
            if steep {
                q *= STEEP_CUT_Q[n as usize][k as usize] as f64;
            }
            alpha = (sn * INV_SQRT2) / q;
            alt_q = q * 0.5f64.sqrt();
        } else if t == 7 {
            let mut om = ((freq as f64) * wk).min(2.1991147994995117);
            let mut bw = (w as f64) * 4.9 + 0.1;
            let g = if n < 1 || !steep {
                (gain as f64) * (inv as f64) * 0.5
            } else {
                let scale = STEEP_PEAK_SCALE[n as usize] as f64;
                let shifted = (freq as f64)
                    * ((STEEP_PEAK_OFFSET[n as usize][k as usize] as f64) * bw * scale * LN2).exp();
                bw = bw * scale * (STEEP_PEAK_WIDTH[n as usize][k as usize] as f64);
                let mut gg = if n == 1 {
                    STEEP_PEAK_GAIN[1] as f64 - (bw - 1.0) * 0.01
                } else {
                    STEEP_PEAK_GAIN[n as usize] as f64
                };
                gg = (gain as f64) * gg;
                om = ((shifted as f32 as f64) * wk).min(2.5132741928100586);
                alt_freq = shifted;
                gg
            };
            sn = om.sin();
            cs = om.cos();
            a_g = ((g as f32) * DB_TO_LN) as f64;
            a_g = a_g.exp() as f32 as f64;
            alpha = sn * sinh_rtl((HALF_LN2 * bw * om) / sn);
            alt_q = 1.0 / (sinh_rtl(HALF_LN2 * bw) * 2.0);
            alt_gain = g * 2.0;
        } else {
            let om = ((freq as f64) * wk).min(3.138451099395752);
            sn = om.sin();
            cs = om.cos();
            a_g = (((gain * inv * 0.5) * DB_TO_LN) as f64).exp() as f32 as f64;
            let mut sh = ((1.0f32 - w) as f64) * 1.7192982456140353 + 0.3333333333333333;
            if steep {
                sh *= STEEP_SHELF_S[n as usize][k as usize] as f64;
            }
            alpha = a_g.sqrt() * ((a_g + 1.0 / a_g) * (1.0 / sh - 1.0) + 2.0).sqrt();
            alt_q = 1.0 / ((a_g + 1.0 / a_g) * (1.0 / sh - 1.0) + 2.0).sqrt();
            alt_gain = ((gain * inv) as f32) as f64;
        }
        if alternative {
            let idx = k as usize;
            design_alternative(&mut band.stage[idx], t, alt_freq, alt_q, alt_gain, rate);
        } else {
            let idx = k as usize;
            design_stage(&mut band.stage[idx], t, a_g, alpha, sn, cs);
        }
    }
}

// Parametric EQ (v1): one biquad per band
fn design_peq1(s: &Settings, b: usize, rate: f64, band: &mut Band) {
    let ui = s.type_[b];
    let t = if (0..8).contains(&ui) { INTERNAL_TYPE[ui as usize] } else { 0 };
    band.type_ = t;
    band.stages = 0;
    if t < 1 {
        band.active = 0;
        return;
    }
    let x = ((s.freq[b] as f64) * 1.52587890625e-05) as f32;
    let e = (((x as f64) * 101.0f64.ln()).exp() - 1.0) as f32;
    let mut freq = ((e as f64) * 159.9 + 10.0) as f32;
    let w = ((s.width[b] as f64) * 1.52587890625e-05) as f32;
    let gain = s.gain[b] as f32 * 0.01;
    band.active = if gain == 0.0 && t > 5 { (rate as i32) / 5 } else { -1 };
    let nyquist = ((rate as i32) as f64 * 0.4999) as f32;
    if freq > nyquist {
        freq = nyquist;
    }
    let om = (freq as f64) * ((1.0 / rate) * TWO_PI);
    let sn = om.sin();
    let cs = om.cos();
    let mut a_g = 0.0f64;
    let alpha = if (1..=5).contains(&t) {
        sn / (((w as f64) * 18.9 + 0.1) * 2.0)
    } else {
        let ge = (gain as f64) * 0.025;
        a_g = if ge == 0.0 { 1.0 } else { (ge * 10.0f64.ln()).exp() };
        if t == 7 {
            let q = (((w as f64) * ((1000.0f32 + 1.0) as f64).ln()).exp() - 1.0) as f32;
            sn / (((q as f64) * 0.0999 + 0.1) * 2.0)
        } else {
            ((a_g * a_g + 1.0) / ((w as f64) * 1.9 + 0.1) - (a_g - 1.0) * (a_g - 1.0)).sqrt()
        }
    };
    band.stages = 1;
    design_stage(&mut band.stage[0], t, a_g, alpha, sn, cs);
}

/// One stage over the block, the plain loop.
fn run_stage(st: &mut Stage, io: &mut [f32], n: usize) {
    let (mut x1l, mut x1r) = (st.s[0], st.s[1]);
    let (mut x2l, mut x2r) = (st.s[2], st.s[3]);
    let (mut y1l, mut y1r) = (st.s[4], st.s[5]);
    let (mut y2l, mut y2r) = (st.s[6], st.s[7]);
    let (b0, b1, b2, a1, a2) = (st.b0, st.b1, st.b2, st.a1, st.a2);
    for i in 0..n {
        let xl = io[2 * i] as f64;
        let xr = io[2 * i + 1] as f64;
        let yl = xl * b0 + (((x1l * b1 - y2l * a2) + x2l * b2) - y1l * a1);
        let yr = xr * b0 + (((x1r * b1 - y2r * a2) + x2r * b2) - y1r * a1);
        x2l = x1l;
        x2r = x1r;
        x1l = xl;
        x1r = xr;
        y2l = y1l;
        y2r = y1r;
        y1l = yl;
        y1r = yr;
        io[2 * i] = yl as f32;
        io[2 * i + 1] = yr as f32;
    }
    let out = [x1l, x1r, x2l, x2r, y1l, y1r, y2l, y2r];
    for k in 0..8 {
        st.s[k] = if out[k].abs() < FLUSH_BELOW as f64 { 0.0 } else { out[k] };
    }
}

/// A cascade of stages over the block, sample by sample (the C++ round-190kr kernel without SIMD):
/// per sample each stage's float output feeds the next; end-of-call state flush per stage.
fn run_stages(stages: &mut [&mut Stage], io: &mut [f32], n: usize) {
    // states: [x1, x2, y1, y2] per stage, lanes L/R
    let mut x1: Vec<[f64; 2]> = stages.iter().map(|s| [s.s[0], s.s[1]]).collect();
    let mut x2: Vec<[f64; 2]> = stages.iter().map(|s| [s.s[2], s.s[3]]).collect();
    let mut y1: Vec<[f64; 2]> = stages.iter().map(|s| [s.s[4], s.s[5]]).collect();
    let mut y2: Vec<[f64; 2]> = stages.iter().map(|s| [s.s[6], s.s[7]]).collect();
    for i in 0..n {
        let mut f = [io[2 * i] as f64, io[2 * i + 1] as f64];
        for (k, st) in stages.iter().enumerate() {
            let x = f;
            for c in 0..2 {
                let y = x[c] * st.b0 + (((x1[k][c] * st.b1 - y2[k][c] * st.a2) + x2[k][c] * st.b2) - y1[k][c] * st.a1);
                x2[k][c] = x1[k][c];
                x1[k][c] = x[c];
                y2[k][c] = y1[k][c];
                y1[k][c] = y;
                f[c] = y as f32 as f64;
            }
        }
        io[2 * i] = f[0] as f32;
        io[2 * i + 1] = f[1] as f32;
    }
    for (k, st) in stages.iter_mut().enumerate() {
        let out = [x1[k][0], x1[k][1], x2[k][0], x2[k][1], y1[k][0], y1[k][1], y2[k][0], y2[k][1]];
        for j in 0..8 {
            st.s[j] = if out[j].abs() < FLUSH_BELOW as f64 { 0.0 } else { out[j] };
        }
    }
}

fn clear_stages(band: &mut Band) {
    for st in &mut band.stage {
        st.s = [0.0; 8];
    }
}

// 2:1 polyphase half-band: states per channel pair: outputs A1 A2 A3 B1 B2 B3 (L,R), then input delays
const HB_A: [f64; 3] = [0.14737711360104661, 0.48246854276970014, 0.88300502576937312];
const HB_B: [f64; 3] = [0.039151597734460045, 0.30264684832849342, 0.6746159185469639];

fn flush_half_band(s: &mut [f64; 24]) {
    for v in s.iter_mut() {
        if v.abs() < FLUSH_BELOW as f64 {
            *v = 0.0;
        }
    }
}

fn upsample_reference(s: &mut [f64; 24], input: &[f32], out: &mut [f32], n: usize) {
    for i in 0..n {
        for c in 0..2 {
            let (o, d) = (c, 12 + c);
            let v = input[2 * i + c] as f64;
            let a1 = s[d] + (v - s[o]) * HB_A[0];
            s[d] = v;
            s[o] = a1;
            let b1 = s[d + 6] + (v - s[o + 6]) * HB_B[0];
            s[d + 6] = v;
            s[o + 6] = b1;
            let a2 = s[d + 2] + (a1 - s[o + 2]) * HB_A[1];
            s[d + 2] = a1;
            s[o + 2] = a2;
            let b2 = s[d + 8] + (b1 - s[o + 8]) * HB_B[1];
            s[d + 8] = b1;
            s[o + 8] = b2;
            let a3 = s[d + 4] + (a2 - s[o + 4]) * HB_A[2];
            s[o + 4] = a3;
            let b3 = s[d + 10] + (b2 - s[o + 10]) * HB_B[2];
            s[o + 10] = b3;
            s[d + 4] = a2;
            s[d + 10] = b2;
            out[4 * i + c] = b3 as f32;
            out[4 * i + 2 + c] = a3 as f32;
        }
    }
    flush_half_band(s);
}

fn downsample_reference(s: &mut [f64; 24], input: &[f32], out: &mut [f32], n: usize) {
    for i in 0..n {
        for c in 0..2 {
            let (o, d) = (c, 12 + c);
            let e = input[4 * i + c] as f64;
            let od = input[4 * i + 2 + c] as f64;
            let a1 = s[d] + (e - s[o]) * HB_A[0];
            s[d] = e;
            s[o] = a1;
            let b1 = s[d + 6] + (od - s[o + 6]) * HB_B[0];
            s[d + 6] = od;
            s[o + 6] = b1;
            let a2 = s[d + 2] + (a1 - s[o + 2]) * HB_A[1];
            s[d + 2] = a1;
            s[o + 2] = a2;
            let b2 = s[d + 8] + (b1 - s[o + 8]) * HB_B[1];
            s[d + 8] = b1;
            s[o + 8] = b2;
            let a3 = s[d + 4] + (a2 - s[o + 4]) * HB_A[2];
            s[d + 4] = a2;
            s[o + 4] = a3;
            let b3 = s[d + 10] + (b2 - s[o + 10]) * HB_B[2];
            s[d + 10] = b2;
            s[o + 10] = b3;
            out[2 * i + c] = ((b3 + a3) * 0.5) as f32;
        }
    }
    flush_half_band(s);
}

/// The two channels processed as lane pairs (the C++ two-lane kernels, scalar form): per lane the same
/// operations in the same order as the per-channel loops above.
fn upsample(s: &mut [f64; 24], input: &[f32], out: &mut [f32], n: usize) {
    upsample_reference(s, input, out, n)
}

fn downsample(s: &mut [f64; 24], input: &[f32], out: &mut [f32], n: usize) {
    downsample_reference(s, input, out, n)
}

fn decimator_kernel() -> [f32; 176] {
    let mut h = [0.0f32; 176];
    for (i, v) in h.iter_mut().enumerate() {
        let x = (i as f64 - 89.0) * HALF_PI;
        let sinc = if x != 0.0 { x.sin() / x } else { 1.0 };
        *v = (((i as f64) * 0.017849958259032916).sin() * ((sinc * 0.5) as f32 as f64)) as f32;
    }
    h
}

/// Sum over count values: four running float sums over groups of four, folded into acc, then the remainder.
fn convolve(buf: &[f32], h: &[f32], count: i32, mut acc: f32) -> f32 {
    if count < 0 {
        return acc;
    }
    let count = count as usize;
    let mut s = [0.0f32; 4];
    let groups = count >> 2;
    for g in 0..groups {
        for j in 0..4 {
            s[j] += buf[4 * g + j] * h[4 * g + j];
        }
    }
    acc = (((s[0] + acc) + s[1]) + s[2]) + s[3];
    for j in (groups * 4)..count {
        acc = buf[j] * h[j] + acc;
    }
    acc
}

fn decimate(ring: &mut [f32; 256], index: &mut i32, even: f32, odd: f32, kernel: &[f32; 176]) -> f32 {
    ring[*index as usize] = even;
    *index = (*index - 1) & 255;
    ring[*index as usize] = odd;
    let start = *index;
    let mut end = start + 176;
    let mut wrap = -1i32;
    if end >= 256 {
        wrap = end - 256;
        end = 256;
    }
    let mut acc = convolve(&ring[start as usize..], &kernel[..], end - start, 0.0);
    acc = convolve(&ring[..], &kernel[(end - start) as usize..], wrap, acc);
    *index = (*index - 1) & 255;
    acc
}

fn oversampled(s: &Settings) -> bool {
    s.law == Law::Peq2 && (s.processing == Processing::Hq || s.processing == Processing::HqExternal)
}

fn peq2_main_gain(v: i32) -> f32 {
    (((v as f32) * 0.01 * DB_TO_LN) as f64).exp() as f32
}

fn peq1_main_gain(v: i32) -> f32 {
    let x = (v as f32) * 0.0078125;
    if x == 1.0 {
        return 1.0;
    }
    ((((x * 2.39789534) as f64).exp() - 1.0) * (0.1f32 as f64)) as f32
}

fn raw01(v: i32, range: f64) -> f32 {
    (v as f64 / range) as f32
}
fn from_raw01(p: f32, range: f64) -> i32 {
    ((p as f64) * range).round() as i32
}
fn lround(x: f64) -> i32 {
    x.round() as i32
}

// ------------------------------------------------------------------------------------------------------- states

/// Parametric EQ 2's saved state (version, 36 parameters, A/B copy, UI flags; optional fields by version).
pub fn parse_peq2(d: &[u8]) -> Option<Settings> {
    if d.len() < 0x12D {
        return None;
    }
    let mut s = Settings::default();
    s.law = Law::Peq2;
    let version = i32_at(d, 0);
    let p = |i: usize| i32_at(d, 4 + 4 * i);
    for b in 0..7 {
        s.gain[b] = p(b);
        s.freq[b] = p(7 + b);
        s.width[b] = p(14 + b);
        s.type_[b] = p(21 + b);
        s.order[b] = p(28 + b);
    }
    s.main = p(35);
    let ui = i32_at(d, 0x124) as u32;
    let hq = ui & 1 != 0;
    let design = (ui >> 1) as u8;
    let mut options = 0u8;
    if version >= 4 && d.len() >= 0x142 {
        options = d[0x13D];
        s.mask = (i32_at(d, 0x13E) as u32) & 0x7F;
    }
    s.linear_phase = options & 1 != 0;
    let lin = parse_linear_options(d);
    s.linear_quality = lin.0;
    s.linear_fade = lin.1;
    if hq && design == 0 {
        s.processing = if options & 2 != 0 { Processing::HqExternal } else { Processing::Hq };
    } else if hq && design == 1 {
        s.processing = Processing::HqAlternative;
    }
    Some(s)
}

/// Parametric EQ (v1)'s saved state: 29 parameters, no version.
pub fn parse_peq1(d: &[u8]) -> Option<Settings> {
    if d.len() < 4 * 28 {
        return None;
    }
    let mut s = Settings::default();
    s.law = Law::Peq1;
    let p = |i: usize| i32_at(d, 4 * i);
    for b in 0..7 {
        s.gain[b] = p(b);
        s.freq[b] = p(7 + b);
        s.width[b] = p(14 + b);
        s.type_[b] = p(21 + b);
    }
    s.main = if d.len() >= 4 * 29 { p(28) } else { 128 };
    Some(s)
}

pub fn law_of(params: &EffectParams) -> Law {
    match lround((params[LAW_PARAM] * 2.0) as f64) {
        1 => Law::Peq2,
        2 => Law::Peq1,
        _ => Law::Lynx,
    }
}

fn lynx_hz_value(hz: f64) -> f32 {
    ((hz.max(1.0) / 20.0).ln() / 1000.0f64.ln()).clamp(0.0, 1.0) as f32
}
fn peq1_hz(raw: i32) -> f64 {
    let x = ((raw as f64) * 1.52587890625e-05) as f32;
    let e = (((x as f64) * 101.0f64.ln()).exp() - 1.0) as f32;
    (((e as f64) * 159.9 + 10.0) as f32) as f64
}
fn peq1_main_db(raw: i32) -> f64 {
    20.0 * (peq1_main_gain(raw) as f64).max(1.0e-6).log10()
}
fn gain_param(db: f64) -> f32 {
    (db / 36.0 + 0.5).clamp(0.0, 1.0) as f32
}

pub fn to_params(s: &Settings, params: &mut EffectParams) {
    for b in 0..7 {
        let ui = if (0..8).contains(&s.type_[b]) { s.type_[b] } else { 0 };
        params[4 * b] = (LYNX_OF_FL[ui as usize] as f32) / 7.0;
        params[4 * b + 2] = ((s.gain[b] as f64 / 3600.0 + 0.5) as f32).clamp(0.0, 1.0);
        params[4 * b + 3] = raw01(s.width[b], 65536.0).clamp(0.0, 1.0);
        params[29 + b] = ((s.order[b].clamp(-3, 3) + 3) as f32) / 6.0;
        if s.law == Law::Peq2 {
            params[4 * b + 1] = raw01(s.freq[b], 65536.0).clamp(0.0, 1.0);
        } else {
            params[V1_FREQ_PARAM + b] = raw01(s.freq[b], 65536.0).clamp(0.0, 1.0);
            params[4 * b + 1] = lynx_hz_value(peq1_hz(s.freq[b]));
        }
    }
    if s.law == Law::Peq2 {
        params[28] = ((s.main as f64 / 3600.0 + 0.5) as f32).clamp(0.0, 1.0);
        params[LINEAR_QUALITY_PARAM] = (s.linear_quality.clamp(0, 7) as f32) / 7.0;
        params[LINEAR_FADE_PARAM] = (s.linear_fade.clamp(0, 3) as f32) / 3.0;
    } else {
        params[V1_MAIN_PARAM] = raw01(s.main, 256.0).clamp(0.0, 1.0);
        params[28] = gain_param(peq1_main_db(s.main));
    }
    params[LAW_PARAM] = if s.law == Law::Peq1 { 1.0 } else { 0.5 };
    params[PROCESSING_PARAM] = (s.processing as i32) as f32 / 3.0;
    params[LINEAR_PARAM] = if s.linear_phase { 1.0 } else { 0.0 };
    params[MASK_PARAM] = ((s.mask & 0x7F) as f32) / 127.0;
}

/// The FL settings from a slot's parameters (law must not be Lynx).
pub fn from_params(params: &EffectParams) -> Settings {
    let mut s = Settings::default();
    s.law = if law_of(params) == Law::Peq1 { Law::Peq1 } else { Law::Peq2 };
    for b in 0..7 {
        let lt = lround((params[4 * b] * 7.0) as f64).clamp(0, 7);
        s.type_[b] = FL_OF_LYNX[lt as usize];
        s.gain[b] = lround(((params[4 * b + 2] as f64) - 0.5) * 3600.0);
        s.width[b] = from_raw01(params[4 * b + 3], 65536.0);
        s.order[b] = (lround((params[29 + b] * 6.0) as f64) - 3).clamp(-3, 3);
        let f = params[4 * b + 1];
        if s.law == Law::Peq2 {
            s.freq[b] = from_raw01(f, 65536.0);
        } else {
            let raw = from_raw01(params[V1_FREQ_PARAM + b], 65536.0);
            if lynx_hz_value(peq1_hz(raw)) == f {
                s.freq[b] = raw;
            } else {
                let hz = 20.0 * 1000.0f64.powf((f as f64).clamp(0.0, 1.0));
                let x = ((hz.clamp(10.0, 16000.0) - 10.0) / 159.9 + 1.0).ln() / 101.0f64.ln();
                s.freq[b] = lround(x * 65536.0).clamp(0, 65536);
            }
            s.order[b] = 0;
        }
    }
    if s.law == Law::Peq2 {
        s.main = lround(((params[28] as f64) - 0.5) * 3600.0);
        s.linear_quality = lround((params[LINEAR_QUALITY_PARAM] * 7.0) as f64);
        s.linear_fade = lround((params[LINEAR_FADE_PARAM] * 3.0) as f64);
    } else {
        let raw = from_raw01(params[V1_MAIN_PARAM], 256.0);
        if gain_param(peq1_main_db(raw)) == params[28] {
            s.main = raw;
        } else {
            let g = 10.0f64.powf(((params[28] as f64) - 0.5) * 36.0 / 20.0);
            s.main = lround(128.0 * (g * 10.0 + 1.0).ln() / 11.0f64.ln()).clamp(0, 256);
        }
    }
    s.processing = Processing::from_int(lround((params[PROCESSING_PARAM] * 3.0) as f64).clamp(0, 3));
    s.linear_phase = params[LINEAR_PARAM] >= 0.5;
    s.mask = lround((params[MASK_PARAM] * 127.0) as f64).clamp(0, 127) as u32;
    s
}

/// Designs band `b` (coefficients only; the stage states are left as they are) for the given processing rate.
pub fn design_band(s: &Settings, b: usize, rate: f64, band: &mut Band) {
    if s.law == Law::Peq1 {
        design_peq1(s, b, rate, band);
    } else {
        design_peq2(s, b, rate, band);
    }
}

/// Magnitude response of the whole EQ in dB at frequency hz, as the engine runs it at the host rate sr.
pub fn response_db(s: &Settings, sr: f64, hz: f64) -> f64 {
    let rate = if oversampled(s) { sr * 2.0 } else { sr };
    let w = TWO_PI * hz.clamp(1.0, sr * 0.499) / rate;
    let (z1r, z1i) = ((-w).cos(), (-w).sin());
    let (z2r, z2i) = ((-2.0 * w).cos(), (-2.0 * w).sin());
    let main = if s.law == Law::Peq1 { peq1_main_gain(s.main) } else { peq2_main_gain(s.main) };
    let mut total = 20.0 * (main as f64).max(1.0e-9).log10();
    for b in 0..7 {
        if s.law == Law::Peq2 && (s.mask & (1u32 << b)) == 0 {
            continue;
        }
        let mut band = Band::default();
        design_band(s, b, rate, &mut band);
        if band.active == 0 {
            continue;
        }
        for k in 0..(band.stages as usize) {
            let c = &band.stage[k];
            let nr = c.b0 + c.b1 * z1r + c.b2 * z2r;
            let ni = c.b1 * z1i + c.b2 * z2i;
            let dr = 1.0 + c.a1 * z1r + c.a2 * z2r;
            let di = c.a1 * z1i + c.a2 * z2i;
            let h_abs = ((nr * nr + ni * ni) / (dr * dr + di * di)).sqrt();
            total += 20.0 * h_abs.max(1.0e-9).log10();
        }
    }
    total
}

// ======================================================================================= linear-phase mode

#[derive(Clone, Copy, Debug, Default)]
struct C64 {
    re: f64,
    im: f64,
}

impl C64 {
    fn mul(self, o: C64) -> C64 {
        C64 { re: self.re * o.re - self.im * o.im, im: self.re * o.im + self.im * o.re }
    }
}

const SMOOTHING_SECONDS: [f32; 4] = [0.1, 0.25, 0.01, 0.02];

/// 2^y for |y| <= 100/6 with the plugin's cubic approximation of 2^f on [0, 1).
fn pow2_approx(y: f32) -> f32 {
    fn power(v: f32) -> f32 {
        let i = v as f64 as i32;
        let f = (v - i as f32) as f64;
        let bits = ((i + 127) as u32) << 23;
        let scale = f32::from_bits(bits) as f64;
        (scale * (f * (f * (f * 0.079064658211 + 0.224328091473) + 0.69659850257) + 0.999862219597)) as f32
    }
    if y > 0.0 {
        power(y)
    } else if (y as f64) < 0.0 {
        1.0 / power(-y)
    } else {
        1.0
    }
}

fn twiddles(n: usize, inverse: bool) -> Vec<C64> {
    let mut table = Vec::with_capacity(n.saturating_sub(1));
    let mut len = 2usize;
    while len <= n {
        let ang = (if inverse { TWO_PI } else { -TWO_PI }) / len as f64;
        for k in 0..len / 2 {
            let a = ang * k as f64;
            table.push(C64 { re: a.cos(), im: a.sin() });
        }
        len <<= 1;
    }
    table
}

fn fft(a: &mut [C64], tw: &[C64]) {
    let n = a.len();
    if n == 0 {
        return;
    }
    let (mut i, mut j) = (1usize, 0usize);
    while i < n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            a.swap(i, j);
        }
        i += 1;
    }
    let mut len = 2usize;
    while len <= n {
        let off = len / 2 - 1;
        let half = len / 2;
        let mut base = 0;
        while base < n {
            for k in 0..half {
                let u = a[base + k];
                let v = a[base + k + half].mul(tw[off + k]);
                a[base + k] = C64 { re: u.re + v.re, im: u.im + v.im };
                a[base + k + half] = C64 { re: u.re - v.re, im: u.im - v.im };
            }
            base += len;
        }
        len <<= 1;
    }
}

/// The plugin's main-level stage: a change glides linearly over the block, at most maxStep per frame.
pub fn apply_main_gain(io: &mut [f32], n: usize, target: f32, now: &mut f32, max_step: f32, snap: bool) {
    if snap {
        *now = target;
    }
    let g0 = *now;
    let mut step = target - g0;
    if step.to_bits() != 0 {
        *now = target;
        step /= n as f32;
        if step.abs() > max_step {
            step = max_step.copysign(step);
            *now = g0 + step * n as f32;
            if (*now).to_bits() & 0x7FFF_FFFF < 0x3380_0000 {
                *now = 0.0;
                step = -g0 / n as f32;
            }
        }
    } else {
        if g0 == 0.0 {
            io[..2 * n].fill(0.0);
        } else if g0 != 1.0 {
            for v in io[..2 * n].iter_mut() {
                *v *= g0;
            }
        }
        return;
    }
    let (mut even, mut odd) = (g0 + 0.0f32, g0 + step);
    let step2 = step + step;
    let mut i = 0usize;
    for _ in 0..(n >> 3) {
        for _ in 0..4 {
            io[2 * i] *= even;
            io[2 * i + 1] *= even;
            io[2 * i + 2] *= odd;
            io[2 * i + 3] *= odd;
            even += step2;
            odd += step2;
            i += 2;
        }
    }
    while i < n {
        io[2 * i] *= even;
        io[2 * i + 1] *= even;
        even += step;
        i += 1;
    }
}

/// The plugin's main-level stage, interleaved stereo in place.
pub fn main_level(io: &mut [f32], n: usize, target: f32, now: &mut f32, max_step: f32, snap: bool) {
    apply_main_gain(io, n, target, now, max_step, snap);
}

/// FFT size for the plugin's quality setting (0 = default 2) at the host rate.
pub fn linear_fft_size(quality: i32, host_rate: i32) -> i32 {
    let base = 512i32 << quality.clamp(0, 7);
    if host_rate < 44100 {
        return base / 2;
    }
    let e = ((host_rate as f64 * 2.2675736961451248e-05).ln() * 1.4426950408889634 + 0.5) as i32;
    (base << e.max(0)).min(65536)
}

/// The two option fields of a Parametric EQ 2 state: FFT quality and cross-fade time index.
pub fn parse_linear_options(d: &[u8]) -> (i32, i32) {
    let (mut quality, mut smoothing) = (2, 0);
    if i32_at(d, 0) >= 4 && d.len() >= 0x13D {
        quality = i32_at(d, 0x135).clamp(0, 7);
        smoothing = i32_at(d, 0x139).clamp(0, 3);
    }
    (quality, smoothing)
}

/// The magnitude table (N/2 + 1 amplitudes) the plugin builds from its bands.
pub fn linear_magnitudes(s: &Settings, host_rate: i32, n: i32) -> Vec<f32> {
    let twice = s.processing == Processing::Hq || s.processing == Processing::HqExternal;
    let proc_rate = if twice { 2.0 * host_rate as f64 } else { host_rate as f64 };
    let limit = ((proc_rate as i32) as f64 * 0.4999) as f32;
    let wk = (1.0 / proc_rate) * TWO_PI;

    let mut bands = [Band::default(); 7];
    let mut freq = [0.0f32; 7];
    let mut snap = [false; 7];
    let mut used = [false; 7];
    for b in 0..7 {
        design_band(s, b, proc_rate, &mut bands[b]);
        freq[b] = (((s.freq[b] as f32) as f64 * FREQ_STEP * LN2).exp() * 20.0) as f32;
        let ui = s.type_[b];
        snap[b] = s.width[b] < 0x2000 && (0..8).contains(&ui) && ((0x54 >> ui) & 1) != 0;
        used[b] = (s.mask & (1u32 << b)) != 0 && bands[b].type_ > 0;
    }

    let n = n as usize;
    let mut t = vec![0.0f32; n / 2 + 1];
    let spacing = host_rate as f32 / n as f32;
    let mut previous = 0.0f32;
    for k in 0..=n / 2 {
        let mut f = k as f32 * spacing;
        if 0.1f32 > f {
            f = 0.1;
        }
        let mut level = 0.0f32; // response in units of 18 dB
        if !(f > limit) {
            for b in 0..7 {
                if snap[b] && freq[b] > previous && f >= freq[b] {
                    f = freq[b];
                    break;
                }
            }
            previous = f;
            let w = (f as f64 * wk) as f32;
            let (s1, c1) = ((w as f64).sin(), (w as f64).cos());
            let w2 = w * 2.0;
            let (s2, c2) = ((w2 as f64).sin(), (w2 as f64).cos());
            let mut product = 1.0f32;
            for b in 0..7 {
                if !used[b] {
                    continue;
                }
                let mut g = 1.0f32;
                let band = &bands[b];
                for st in 0..(band.stages as usize) {
                    let c = &band.stage[st];
                    let nr = c.b0 * c2 + c.b1 * c1 + c.b2;
                    let ni = c.b1 * s1 + c.b0 * s2;
                    let dr = c2 + c.a1 * c1 + c.a2;
                    let di = c.a1 * s1 + s2;
                    g = (((g as f64) * (nr * nr + ni * ni)) / (dr * dr + di * di)) as f32;
                }
                product *= g;
            }
            level = ((product as f64).log10() * 0.5555555555555556) as f32;
            level = level.clamp(-1000.0, 1000.0);
        }
        let db = level * 18.0;
        let amp = if db < -100.0 {
            0.0
        } else if db > 100.0 {
            (2.0f64.powf((db * 0.166666672) as f64)) as f32
        } else {
            pow2_approx(db * 0.166666672)
        };
        t[k] = amp;
    }
    if n >= 2 {
        t[n / 2] = t[n / 2 - 1];
    }
    t
}

/// The engine's block FFT convolver: stereo, block n/2, FFT n, the kernel an n/2-tap windowed
/// zero-phase FIR from an n/2 + 1 bin magnitude table; output delayed by 3n/4.
#[derive(Clone, Debug, Default)]
pub struct FftConvolver {
    pub n: usize,
    hop: usize,
    pos: usize,
    kernel: Vec<C64>,
    input: [Vec<f32>; 2],
    output: [Vec<f32>; 2],
    work: Vec<C64>,
    work2: Vec<C64>,
    tw_fwd: Vec<C64>,
    tw_inv: Vec<C64>,
}

impl FftConvolver {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn init(&mut self, size: i32) {
        self.n = size as usize;
        self.hop = self.n / 2;
        self.pos = 0;
        self.kernel = vec![C64::default(); self.n];
        self.work = vec![C64::default(); self.n];
        self.work2 = vec![C64::default(); self.n];
        self.tw_fwd = twiddles(self.n, false);
        self.tw_inv = twiddles(self.n, true);
        for c in 0..2 {
            self.input[c] = vec![0.0; self.hop];
            self.output[c] = vec![0.0; self.n];
        }
    }

    pub fn clear(&mut self) {
        self.pos = 0;
        for c in 0..2 {
            self.input[c].fill(0.0);
            self.output[c].fill(0.0);
        }
    }

    pub fn set_kernel(&mut self, t: &[f32]) {
        let n = self.n;
        let spec = &mut self.work;
        spec.fill(C64::default());
        for k in 0..=n / 2 {
            spec[k] = C64 { re: if k & 1 != 0 { -(t[k] as f64) } else { t[k] as f64 }, im: 0.0 };
        }
        for k in 1..n / 2 {
            spec[n - k] = spec[k];
        }
        let tw_inv = self.tw_inv.clone();
        fft(spec, &tw_inv);
        let span = 1.0f32 / (self.hop - 1) as f32;
        let taps = &mut self.work2;
        taps.fill(C64::default());
        for i in 0..self.hop {
            let h = (spec[n / 4 + i].re / n as f64) as f32;
            let w = (((i as f32) * span * 3.14159274f32) as f64).sin() as f32;
            taps[i] = C64 { re: (w * h) as f64, im: 0.0 };
        }
        let tw_fwd = self.tw_fwd.clone();
        fft(taps, &tw_fwd);
        self.kernel.copy_from_slice(taps);
    }

    fn block(&mut self) {
        let n = self.n;
        let hop = self.hop;
        let scale = 1.0f32 / n as f32;
        let tw_fwd = self.tw_fwd.clone();
        let tw_inv = self.tw_inv.clone();
        for c in 0..2 {
            let x = &mut self.work;
            x.fill(C64::default());
            for i in 0..hop {
                x[i] = C64 { re: self.input[c][i] as f64, im: 0.0 };
            }
            fft(x, &tw_fwd);
            for k in 0..n {
                x[k] = x[k].mul(self.kernel[k]);
            }
            fft(x, &tw_inv);
            let o = &mut self.output[c];
            o.copy_within(hop..n, 0);
            o[hop..n].fill(0.0);
            for i in 0..n {
                o[i] = scale * (x[i].re as f32) + o[i];
            }
        }
    }

    pub fn step(&mut self, l: &mut f32, r: &mut f32) {
        self.input[0][self.pos] = *l;
        self.input[1][self.pos] = *r;
        *l = self.output[0][self.pos];
        *r = self.output[1][self.pos];
        self.pos += 1;
        if self.pos == self.hop {
            self.pos = 0;
            self.block();
        }
    }
}

/// Parametric EQ 2's linear-phase engine: response changes cross-fade in over the smoothing time.
#[derive(Clone, Debug)]
pub struct LinearPhase {
    settings: Settings,
    rate: i32,
    size: i32,
    quality: i32,
    smoothing_index: i32,
    main_gain: f32,
    gain_now: f32,
    gain_step_max: f32,
    gain_snap: bool,
    pending: bool,
    configured: bool,
    table: Vec<f32>,
    conv: [FftConvolver; 2],
    history: [Vec<f32>; 2],
    history_pos: usize,
    fade_count: i32,
    fade_length: i32,
    active: usize,
}

impl Default for LinearPhase {
    fn default() -> Self {
        Self {
            settings: Settings::default(),
            rate: 44100,
            size: 2048,
            quality: 2,
            smoothing_index: 0,
            main_gain: 1.0,
            gain_now: 1.0,
            gain_step_max: 0.001,
            gain_snap: true,
            pending: false,
            configured: false,
            table: Vec::new(),
            conv: [FftConvolver::new(), FftConvolver::new()],
            history: [Vec::new(), Vec::new()],
            history_pos: 0,
            fade_count: 0,
            fade_length: 0,
            active: 0,
        }
    }
}

impl LinearPhase {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_options(&mut self, quality: i32, smoothing: i32) {
        self.quality = quality.clamp(0, 7);
        self.smoothing_index = smoothing.clamp(0, 3);
    }

    pub fn prepare(&mut self, host_rate: i32) {
        self.rate = host_rate;
        self.size = linear_fft_size(self.quality, self.rate);
        for c in &mut self.conv {
            c.init(self.size);
        }
        for h in &mut self.history {
            *h = vec![0.0; self.size as usize];
        }
        self.reset();
    }

    pub fn reset(&mut self) {
        for c in &mut self.conv {
            c.clear();
        }
        for h in &mut self.history {
            h.fill(0.0);
        }
        self.history_pos = 0;
        self.fade_count = 0;
        self.fade_length = 0;
        self.gain_snap = true;
        self.active = 0;
        if self.configured {
            let zeros = vec![0.0f32; self.size as usize / 2 + 1];
            for c in &mut self.conv {
                c.set_kernel(&zeros);
            }
            self.pending = true;
        }
    }

    pub fn set(&mut self, s: Settings) {
        self.settings = s;
        self.main_gain = (((s.main as f32) * 0.01 * DB_TO_LN) as f64).exp() as f32;
        let twice = s.processing == Processing::Hq || s.processing == Processing::HqExternal;
        self.gain_step_max = (44100.0 / (if twice { 2 * self.rate } else { self.rate }) as f64 * 0.001) as f32;
        if self.size != linear_fft_size(self.quality, self.rate) || self.conv[0].n as i32 != self.size {
            self.prepare(self.rate);
        }
        self.table = linear_magnitudes(&self.settings, self.rate, self.size);
        self.pending = true;
        self.configured = true;
    }

    fn load(&mut self) {
        self.pending = false;
        self.fade_count = 0;
        self.fade_length = ((self.rate as f32) * SMOOTHING_SECONDS[self.smoothing_index as usize]) as i32;
        let size = self.size as usize;
        let table = self.table.clone();
        let active = self.active;
        self.conv[active].clear();
        self.conv[active].set_kernel(&table);
        let mut p = self.history_pos;
        for _ in 0..size {
            let (mut l, mut r) = (self.history[0][p], self.history[1][p]);
            self.conv[active].step(&mut l, &mut r);
            p += 1;
            if p == size {
                p = 0;
            }
        }
        self.active = 1 - active;
    }

    /// Interleaved stereo, in place (main level applied first, as in the plugin).
    pub fn process(&mut self, io: &mut [f32], n: usize) {
        if !self.configured {
            return;
        }
        apply_main_gain(io, n, self.main_gain, &mut self.gain_now, self.gain_step_max, self.gain_snap);
        self.gain_snap = false;
        let size = self.size as usize;
        for i in 0..n {
            if self.pending && self.fade_length <= self.fade_count {
                self.load();
            }
            let (mut l, mut r) = (io[2 * i], io[2 * i + 1]);
            self.history[0][self.history_pos] = l;
            self.history[1][self.history_pos] = r;
            self.history_pos += 1;
            if self.history_pos == size {
                self.history_pos = 0;
            }
            if self.fade_length <= self.fade_count {
                let other = 1 - self.active;
                self.conv[other].step(&mut l, &mut r);
                io[2 * i] = l;
                io[2 * i + 1] = r;
                continue;
            }
            let (mut al, mut ar) = (l, r);
            let (mut bl, mut br) = (l, r);
            self.conv[0].step(&mut al, &mut ar);
            self.conv[1].step(&mut bl, &mut br);
            let mut f = self.fade_count as f32 / self.fade_length as f32;
            if self.active == 0 {
                f = 1.0 - f;
            }
            let g = 1.0 - f;
            io[2 * i] = bl * g + al * f;
            io[2 * i + 1] = br * g + ar * f;
            self.fade_count += 1;
        }
    }

    pub fn latency_samples(&self) -> i32 {
        3 * self.size / 4
    }
}

// ======================================================================================= engine

fn linear_mode(s: &Settings) -> bool {
    s.law == Law::Peq2 && s.linear_phase
}

/// The FL Parametric EQ engine (both laws, every processing mode).
#[derive(Clone, Debug)]
pub struct Engine {
    settings: Settings,
    configured: bool,
    sample_rate: f64,
    silence_frames: i32,
    silence_count: i32,
    main_gain: f32,
    gain_now: f32,
    gain_snap: bool,
    linear: Option<Box<LinearPhase>>,
    bands: [Band; 7],
    up: [f64; 24],
    down: [f64; 24],
    ring: [[f32; 256]; 2],
    ring_index: [i32; 2],
    buffer: Vec<f32>,
    wide: Vec<f32>,
    kernel: [f32; 176],
}

impl Default for Engine {
    fn default() -> Self {
        Self {
            settings: Settings::default(),
            configured: false,
            sample_rate: 44100.0,
            silence_frames: 8820,
            silence_count: 0xC000_0001u32 as i32,
            main_gain: 1.0,
            gain_now: 1.0,
            gain_snap: true,
            linear: None,
            bands: [Band::default(); 7],
            up: [0.0; 24],
            down: [0.0; 24],
            ring: [[0.0; 256]; 2],
            ring_index: [0; 2],
            buffer: vec![0.0; 2 * 512],
            wide: vec![0.0; 4 * 512],
            kernel: decimator_kernel(),
        }
    }
}

impl Engine {
    pub fn new() -> Self {
        Self::default()
    }

    fn processing_rate(&self) -> f64 {
        if oversampled(&self.settings) {
            self.sample_rate * 2.0
        } else {
            self.sample_rate
        }
    }

    pub fn prepare(&mut self, sr: f64) {
        self.sample_rate = sr;
        self.silence_frames = (sr as i32) / 5;
        self.buffer = vec![0.0; 2 * 512];
        self.wide = vec![0.0; 4 * 512];
        if self.configured {
            let rate = self.processing_rate();
            let s = self.settings;
            for b in 0..7 {
                design_band(&s, b, rate, &mut self.bands[b]);
            }
        }
        if self.linear.is_some() {
            let s = self.settings;
            let lin = self.linear.as_mut().unwrap();
            lin.prepare(sr as i32);
            lin.set(s);
        }
        self.reset();
    }

    pub fn reset(&mut self) {
        for band in &mut self.bands {
            clear_stages(band);
        }
        self.up = [0.0; 24];
        self.down = [0.0; 24];
        self.ring = [[0.0; 256]; 2];
        self.ring_index = [0; 2];
        self.silence_count = 0;
        self.gain_snap = true;
        if let Some(lin) = &mut self.linear {
            lin.reset();
        }
        if self.configured {
            let rate = self.processing_rate();
            let s = self.settings;
            for b in 0..7 {
                design_band(&s, b, rate, &mut self.bands[b]);
            }
        }
    }

    /// New settings; states are kept unless a band's type or order changed (as FL does).
    pub fn set(&mut self, s: Settings) {
        let rate_change = !self.configured || oversampled(&s) != oversampled(&self.settings);
        let old = self.settings;
        self.settings = s;
        self.main_gain = if s.law == Law::Peq1 { peq1_main_gain(s.main) } else { peq2_main_gain(s.main) };
        let rate = self.processing_rate();
        for b in 0..7 {
            let same = self.configured
                && old.law == s.law
                && old.gain[b] == s.gain[b]
                && old.freq[b] == s.freq[b]
                && old.width[b] == s.width[b]
                && old.type_[b] == s.type_[b]
                && old.order[b] == s.order[b];
            if same && !rate_change {
                continue;
            }
            if !self.configured || old.type_[b] != s.type_[b] || old.order[b] != s.order[b] {
                clear_stages(&mut self.bands[b]);
            }
            design_band(&s, b, rate, &mut self.bands[b]);
        }
        if rate_change {
            self.up = [0.0; 24];
            self.down = [0.0; 24];
        }
        if linear_mode(&s) {
            let fresh = self.linear.is_none();
            if fresh {
                self.linear = Some(Box::new(LinearPhase::new()));
            }
            let lin = self.linear.as_mut().unwrap();
            lin.set_options(s.linear_quality, s.linear_fade);
            if fresh {
                lin.prepare(self.sample_rate as i32);
            }
            lin.set(s);
        } else {
            self.linear = None;
        }
        self.configured = true;
    }

    fn flush_filters(&mut self) {
        for band in &mut self.bands {
            if band.active > 0 {
                clear_stages(band);
            }
        }
        self.up = [0.0; 24];
        self.down = [0.0; 24];
        self.gain_snap = true;
    }

    fn block(&mut self, io: &mut [f32], n: usize) {
        if self.settings.law == Law::Peq2 {
            let mut silent = true;
            for i in 0..2 * n {
                if io[i].abs() > 9.99999997e-07f32 {
                    silent = false;
                    break;
                }
            }
            if !silent || self.settings.linear_phase {
                self.silence_count = self.silence_frames;
            } else {
                self.silence_count -= n as i32;
            }
            if self.silence_count <= -(n as i32) {
                if self.silence_count > -0x3FFF_FFFF {
                    self.flush_filters();
                }
                self.silence_count = 0xC000_0001u32 as i32;
                return;
            }
        }

        if self.linear.is_some() && linear_mode(&self.settings) {
            let lin = self.linear.as_mut().unwrap();
            lin.process(io, n);
            return;
        }

        if self.settings.law == Law::Peq2 {
            let max_step = (44100.0 / self.processing_rate() * 0.001) as f32;
            let (now, snap, target) = (&mut self.gain_now, self.gain_snap, self.main_gain);
            main_level(io, n, target, now, max_step, snap);
            self.gain_snap = false;
        } else if self.main_gain == 0.0 {
            io[..2 * n].fill(0.0);
        } else if self.main_gain != 1.0 {
            for v in io[..2 * n].iter_mut() {
                *v *= self.main_gain;
            }
        }

        let os = oversampled(&self.settings);
        let external = os && self.settings.processing == Processing::HqExternal;
        let mut m = n;
        if external {
            for i in 0..n {
                self.wide[4 * i] = io[2 * i] + io[2 * i];
                self.wide[4 * i + 1] = io[2 * i + 1] + io[2 * i + 1];
                self.wide[4 * i + 2] = 0.0;
                self.wide[4 * i + 3] = 0.0;
            }
            m = 2 * n;
        } else if os {
            // upsample into `wide` (clone the input block aside: io and wide are both borrowed here)
            let input: Vec<f32> = io[..2 * n].to_vec();
            let mut wide = std::mem::take(&mut self.wide);
            upsample(&mut self.up, &input, &mut wide, n);
            self.wide = wide;
            m = 2 * n;
        }

        // the bands' stages in order as one cascade, then each band's 0 dB countdown
        let on: Vec<bool> = (0..7)
            .map(|b| {
                self.bands[b].active != 0
                    && !(self.settings.law == Law::Peq2 && (self.settings.mask & (1u32 << b)) == 0)
            })
            .collect();
        if external || os {
            let mut wide = std::mem::take(&mut self.wide);
            {
                let mut stages: Vec<&mut Stage> = Vec::new();
                for (b, band) in self.bands.iter_mut().enumerate() {
                    if on[b] {
                        let cnt = band.stages as usize;
                        stages.extend(band.stage[..cnt].iter_mut());
                    }
                }
                run_stages(&mut stages, &mut wide, m);
            }
            self.wide = wide;
        } else {
            let mut stages: Vec<&mut Stage> = Vec::new();
            for (b, band) in self.bands.iter_mut().enumerate() {
                if on[b] {
                    let cnt = band.stages as usize;
                    stages.extend(band.stage[..cnt].iter_mut());
                }
            }
            run_stages(&mut stages, io, m);
        }
        for b in 0..7 {
            if on[b] && self.bands[b].active > 0 {
                self.bands[b].active -= m as i32;
                if self.bands[b].active < 1 {
                    self.bands[b].active = 0;
                    clear_stages(&mut self.bands[b]);
                }
            }
        }
        if external {
            let kernel = self.kernel;
            for i in 0..n {
                for c in 0..2 {
                    let (even, odd) = (self.wide[4 * i + c], self.wide[4 * i + 2 + c]);
                    let ring = &mut self.ring[c];
                    let idx = &mut self.ring_index[c];
                    io[2 * i + c] = decimate(ring, idx, even, odd, &kernel);
                }
            }
        } else if os {
            let mut wide = std::mem::take(&mut self.wide);
            downsample(&mut self.down, &wide, io, n);
            self.wide = wide;
        }
    }

    /// The delay the plugin reports to its host (the external resampler's FIR).
    pub fn latency_samples(&self) -> i32 {
        if !self.configured {
            return 0;
        }
        if self.linear.is_some() && linear_mode(&self.settings) {
            return self.linear.as_ref().unwrap().latency_samples();
        }
        if oversampled(&self.settings) && self.settings.processing == Processing::HqExternal {
            44
        } else {
            0
        }
    }

    /// Stereo, in place; any n (split into FL-sized blocks of 512 frames).
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        if !self.configured {
            return;
        }
        let n = left.len().min(right.len());
        let mut done = 0usize;
        while done < n {
            let len = (n - done).min(512);
            for i in 0..len {
                self.buffer[2 * i] = left[done + i];
                self.buffer[2 * i + 1] = right[done + i];
            }
            let mut buf = std::mem::take(&mut self.buffer);
            self.block(&mut buf, len);
            self.buffer = buf;
            for i in 0..len {
                left[done + i] = self.buffer[2 * i];
                right[done + i] = self.buffer[2 * i + 1];
            }
            done += len;
        }
    }
}

/// Round 190kr test hook: the sample-by-sample cascade of stages renders exactly what the plain per-stage
/// loop renders (random stages, states and blocks); true when every output and state is bit-identical.
pub fn stages_match_reference(seed_in: u32) -> bool {
    stages_match_reference_inner(seed_in)
}

fn stages_match_reference_inner(seed_in: u32) -> bool {
    let mut seed = seed_in;
    let mut rnd = move || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        ((seed >> 8) as f64) / 16777216.0
    };
    for count in 1..=9usize {
        let mut a = [Stage::default(); 9];
        let mut b = [Stage::default(); 9];
        for k in 0..count {
            let r = 0.5 + 0.49 * rnd();
            let w = 3.0 * rnd();
            a[k].a1 = -2.0 * r * w.cos();
            a[k].a2 = r * r;
            a[k].b0 = 2.0 * rnd() - 0.5;
            a[k].b1 = 2.0 * rnd() - 1.0;
            a[k].b2 = rnd() - 0.5;
            for v in a[k].s.iter_mut() {
                *v = if rnd() < 0.2 { 1.0e-9 * rnd() } else { rnd() - 0.5 };
            }
            b[k] = a[k];
        }
        for block in [1usize, 37, 128, 300] {
            let mut x = vec![0.0f32; 2 * block];
            let mut y = vec![0.0f32; 2 * block];
            for i in 0..2 * block {
                let v = if i % 97 == 0 { 0.0f32 } else { ((rnd() - 0.5) * (if i % 5 == 0 { 1.0e-7 } else { 1.0 })) as f32 };
                x[i] = v;
                y[i] = v;
            }
            for k in 0..count {
                run_stage(&mut a[k], &mut x, block);
            }
            {
                let mut stages: Vec<&mut Stage> = Vec::new();
                for s in b[..count].iter_mut() {
                    stages.push(s);
                }
                run_stages(&mut stages, &mut y, block);
            }
            if x != y {
                return false;
            }
            for k in 0..count {
                if a[k].s != b[k].s {
                    return false;
                }
            }
        }
    }
    for block in [1usize, 37, 256] {
        let mut sa = [0.0f64; 24];
        let mut sb = [0.0f64; 24];
        for k in 0..24 {
            let v = if rnd() < 0.2 { 0.0 } else { rnd() - 0.5 };
            sa[k] = v;
            sb[k] = v;
        }
        let mut input = vec![0.0f32; 2 * 256];
        let mut wa = vec![0.0f32; 4 * 256];
        let mut wb = vec![0.0f32; 4 * 256];
        let mut oa = vec![0.0f32; 2 * 256];
        let mut ob = vec![0.0f32; 2 * 256];
        for i in 0..2 * block {
            input[i] = if i % 53 == 0 { -0.0f32 } else { (rnd() - 0.5) as f32 };
        }
        upsample_reference(&mut sa, &input, &mut wa, block);
        upsample(&mut sb, &input, &mut wb, block);
        if wa[..4 * block] != wb[..4 * block] || sa != sb {
            return false;
        }
        downsample_reference(&mut sa, &wa, &mut oa, block);
        downsample(&mut sb, &wb, &mut ob, block);
        if oa[..2 * block] != ob[..2 * block] || sa != sb {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    // a Parametric EQ 2 state as FL saves it (version 8, 0x162 bytes): the preset "40Hz + 18kHz cut"'s values
    // (tests/Issues171aTests.inc)
    fn peq2_state() -> Vec<u8> {
        let mut d = vec![0u8; 0x162];
        let put = |d: &mut [u8], at: usize, v: i32| d[at..at + 4].copy_from_slice(&v.to_le_bytes());
        put(&mut d, 0, 8);
        let gain = [322, -184, 0, 0, -520, 50, -950];
        let freq = [4523, 7228, 25486, 32768, 64210, 64613, 64901];
        let width = [36068, 41796, 25412, 25412, 47712, 7456, 36068];
        let type_ = [3, 0, 0, 0, 0, 0, 1];
        let order = [-3, 0, 0, 0, 0, 0, -3];
        for b in 0..7 {
            put(&mut d, 4 + 4 * b, gain[b]);
            put(&mut d, 4 + 4 * (7 + b), freq[b]);
            put(&mut d, 4 + 4 * (14 + b), width[b]);
            put(&mut d, 4 + 4 * (21 + b), type_[b]);
            put(&mut d, 4 + 4 * (28 + b), order[b]);
        }
        d[0x13D] = 66;
        put(&mut d, 0x13E, 0x7F);
        d
    }

    fn same_settings(a: &Settings, b: &Settings) -> bool {
        a.law == b.law
            && a.gain == b.gain
            && a.freq == b.freq
            && a.width == b.width
            && a.type_ == b.type_
            && a.order == b.order
            && a.main == b.main
            && a.processing == b.processing
            && a.linear_phase == b.linear_phase
            && a.mask == b.mask
    }

    #[test]
    fn peq2_state_round_trips_through_params() {
        let state = peq2_state();
        let settings = parse_peq2(&state).expect("a PEQ2 state");
        let mut params: EffectParams = [0.0; 192];
        to_params(&settings, &mut params);
        assert!(law_of(&params) == Law::Peq2);
        assert_eq!(params[29], 0.0); // band 0 order "Steep 8" ((−3+3)/6)
        assert_eq!(params[35], 0.0); // band 6 order "Steep 8"
        let back = from_params(&params);
        assert!(same_settings(&back, &settings), "{back:?} vs {settings:?}");
        assert_eq!(back.gain[1], -184);
        assert_eq!(back.freq[0], 4523);
        assert_eq!(back.width[0], 36068);
        assert_eq!(back.order[0], -3);
        assert_eq!(back.order[6], -3);
        // the same curve before and after (issues171a)
        let mut params2: EffectParams = [0.0; 192];
        to_params(&back, &mut params2);
        for f in [20.0, 32.0, 40.0, 100.0, 1000.0, 15000.0, 18000.0, 19000.0] {
            assert_eq!(response_db(&back, 48000.0, f), response_db(&settings, 48000.0, f));
        }
        // Steep-8 low cut at ~land: 32 Hz is far below the 1000 Hz response, 18 kHz cut at the top
        assert!(
            response_db(&settings, 48000.0, 32.0) < response_db(&settings, 48000.0, 1000.0) - 2.0,
            "32 Hz {} vs 1 kHz {}",
            response_db(&settings, 48000.0, 32.0),
            response_db(&settings, 48000.0, 1000.0)
        );
    }

    #[test]
    fn cascade_matches_the_plain_loop() {
        // tests/Perf190krTests.inc: peqfl::stagesMatchReference true for 40 seeds
        let mut same = 0;
        for seed in 1..=40u32 {
            if stages_match_reference(seed.wrapping_mul(2246822519)) {
                same += 1;
            }
        }
        assert_eq!(same, 40);
    }

    fn peak_settings() -> Settings {
        let mut s = Settings::default();
        s.type_[0] = 6; // FL UI type 6 = peaking
        s.freq[0] = 37085; // ~1000 Hz on the 20 Hz..20 kHz law
        s.width[0] = 16384;
        s.gain[0] = 600; // +6 dB
        s
    }

    #[test]
    fn peaking_band_boosts_its_centre() {
        let s = peak_settings();
        let at = response_db(&s, 48000.0, 1000.0);
        let away = response_db(&s, 48000.0, 100.0);
        assert!((4.0..8.0).contains(&at), "at 1 kHz: {at}");
        assert!(away.abs() < 1.5, "at 100 Hz: {away}");
        // engine: a 1 kHz sine comes out boosted, finite
        let mut e = Engine::new();
        e.prepare(48000.0);
        e.set(s);
        let n = 4800;
        let mut l: Vec<f32> = (0..n).map(|i| 0.25 * (2.0 * PI * 1000.0 * i as f64 / 48000.0).sin() as f32).collect();
        let orig = l.clone();
        let mut r = l.clone();
        e.process(&mut l, &mut r);
        assert!(l.iter().all(|v| v.is_finite()));
        let rms = |v: &[f32]| (v.iter().map(|x| (*x as f64) * (*x as f64)).sum::<f64>() / v.len() as f64).sqrt();
        let ratio = rms(&l[n / 2..]) / rms(&orig[n / 2..]);
        assert!((1.4..2.6).contains(&ratio), "rms ratio {ratio}");
    }

    #[test]
    fn peq1_round_trip_and_parse() {
        let mut s = Settings::default();
        s.law = Law::Peq1;
        s.type_[0] = 6;
        s.freq[0] = 32768;
        s.width[0] = 20000;
        s.gain[0] = 400;
        s.main = 128;
        let mut params: EffectParams = [0.0; 192];
        to_params(&s, &mut params);
        assert_eq!(law_of(&params), Law::Peq1);
        let back = from_params(&params);
        assert_eq!(back.freq[0], 32768);
        assert_eq!(back.main, 128);
        assert_eq!(back.type_[0], 6);
        assert_eq!(back.order[0], 0);
        // parse_peq1 reads the same layout from a raw state
        let mut d = vec![0u8; 4 * 29];
        let put = |d: &mut [u8], at: usize, v: i32| d[at..at + 4].copy_from_slice(&v.to_le_bytes());
        put(&mut d, 0, 400);
        put(&mut d, 4 * 7, 32768);
        put(&mut d, 4 * 28, 128);
        let parsed = parse_peq1(&d).unwrap();
        assert_eq!(parsed.gain[0], 400);
        assert_eq!(parsed.freq[0], 32768);
        assert_eq!(parsed.main, 128);
        assert_eq!(parsed.law, Law::Peq1);
        assert!(parse_peq1(&d[..40]).is_none());
        assert!(parse_peq2(&d).is_none());
    }

    #[test]
    fn linear_fft_sizes() {
        assert_eq!(linear_fft_size(2, 44100), 2048);
        assert_eq!(linear_fft_size(0, 22050), 256);
        assert_eq!(linear_fft_size(7, 96000), 65536);
        assert_eq!(linear_fft_size(2, 48000), 2048);
    }

    #[test]
    fn linear_phase_delays_by_its_reported_latency() {
        // tests/FlpPdc182eTests.inc / Qa190rbTests.inc: flat mag table, impulse lands 3N/4 late
        let mut s = Settings::default();
        s.mask = 0; // every band off: only the FIR path is left
        s.linear_phase = true;
        let mut e = Engine::new();
        e.prepare(44100.0);
        e.set(s);
        assert_eq!(e.latency_samples(), 1536);
        let frames = 32768usize;
        let at = 64usize;
        let mut l = vec![0.0f32; frames];
        let mut r = vec![0.0f32; frames];
        l[at] = 1.0;
        r[at] = 1.0;
        e.process(&mut l, &mut r);
        assert!(l.iter().all(|v| v.is_finite()));
        let mut best = 0usize;
        for i in 1..frames {
            if l[i].abs() > l[best].abs() {
                best = i;
            }
        }
        let measured = best as i32 - at as i32;
        assert!((1536 - 8..=1536 + 8).contains(&measured), "measured delay {measured}, peak at {best}");
        // non-linear twin reports no latency (Qa190rb)
        let mut s2 = s;
        s2.linear_phase = false;
        let mut e2 = Engine::new();
        e2.prepare(44100.0);
        e2.set(s2);
        assert_eq!(e2.latency_samples(), 0);
    }

    #[test]
    fn oversampled_hq_runs_and_boosts() {
        let mut s = peak_settings();
        s.processing = Processing::Hq;
        let mut e = Engine::new();
        e.prepare(48000.0);
        e.set(s);
        let n = 9600usize;
        let mut l: Vec<f32> = (0..n).map(|i| 0.25 * (2.0 * PI * 1000.0 * i as f64 / 48000.0).sin() as f32).collect();
        let orig = l.clone();
        let mut r = l.clone();
        e.process(&mut l, &mut r);
        assert!(l.iter().all(|v| v.is_finite()));
        let rms = |v: &[f32]| (v.iter().map(|x| (*x as f64) * (*x as f64)).sum::<f64>() / v.len() as f64).sqrt();
        let ratio = rms(&l[n / 2..]) / rms(&orig[n / 2..]);
        assert!((1.3..2.8).contains(&ratio), "hq rms ratio {ratio}");
        // HQ through the external decimator: latency 44, finite output
        s.processing = Processing::HqExternal;
        let mut e2 = Engine::new();
        e2.prepare(48000.0);
        e2.set(s);
        assert_eq!(e2.latency_samples(), 44);
        let mut l2 = orig.clone();
        let mut r2 = orig.clone();
        e2.process(&mut l2, &mut r2);
        assert!(l2.iter().all(|v| v.is_finite()));
    }
}

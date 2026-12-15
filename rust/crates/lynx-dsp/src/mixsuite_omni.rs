//! Port of `src/core/OmniStrip.inc` (included by `MixSuite.cpp`): the hidden omni law of the Ridge
//! Strip, a five-module channel strip (Pre, Gate, DS2, EQ, compressor) in a stored order.

use crate::biquad::Biquad;
use crate::mixsuite::{db_to_gain, gain_to_db};
use crate::mixsuite_ridge::{
    omni_db, omni_hz, omni_index, omni_ms, omni_order_of, omni_q, omni_ratio,
};

pub const OMNI_LAW: usize = 100;
pub const OMNI_ORDER: usize = 101;
pub const OMNI_IN: usize = 102;
pub const OMNI_OUT: usize = 103;
pub const OMNI_INV_L: usize = 104;
pub const OMNI_INV_R: usize = 105;
pub const OMNI_LIM_ON: usize = 106;
pub const OMNI_LIM_THR: usize = 107;
pub const O_PRE_ON: usize = 110;
pub const O_HP_ON: usize = 111;
pub const O_HP_HZ: usize = 112;
pub const O_HP_SLOPE: usize = 113;
pub const O_HP_Q: usize = 114;
pub const O_LP_ON: usize = 115;
pub const O_LP_HZ: usize = 116;
pub const O_LP_SLOPE: usize = 117;
pub const O_LP_Q: usize = 118;
pub const O_THUMP: usize = 119;
pub const O_SAT_ON: usize = 120;
pub const O_SAT_TYPE: usize = 121;
pub const O_SAT_AMOUNT: usize = 122;
pub const O_GATE_ON: usize = 125;
pub const O_GATE_THR: usize = 126;
pub const O_GATE_FLOOR: usize = 127;
pub const O_GATE_CLOSE: usize = 128;
pub const O_GATE_ATT: usize = 129;
pub const O_GATE_REL: usize = 130;
pub const O_GATE_EXP: usize = 131;
pub const O_GATE_HP_ON: usize = 132;
pub const O_GATE_HP_HZ: usize = 133;
pub const O_GATE_LP_ON: usize = 134;
pub const O_GATE_LP_HZ: usize = 135;
pub const O_DS_ON: usize = 140;
pub const O_DS1_ON: usize = 141;
pub const O_DS1_THR: usize = 142;
pub const O_DS1_TYPE: usize = 143;
pub const O_DS1_HZ: usize = 144;
pub const O_DS1_RANGE: usize = 145;
pub const O_DS2_ON: usize = 146;
pub const O_DS2_THR: usize = 147;
pub const O_DS2_TYPE: usize = 148;
pub const O_DS2_HZ: usize = 149;
pub const O_DS2_RANGE: usize = 150;
pub const O_DS_OUT: usize = 151;
pub const O_DS_ATT: usize = 152;
pub const O_DS_REL: usize = 153;
pub const O_EQ_ON: usize = 155;
pub const O_EQ_BAND0: usize = 156;
pub const O_COMP_ON: usize = 176;
pub const O_COMP_TYPE: usize = 177;
pub const O_COMP_RATIO: usize = 178;
pub const O_COMP_ATT: usize = 179;
pub const O_COMP_REL: usize = 180;
pub const O_COMP_THR: usize = 181;
pub const O_COMP_MIX: usize = 182;
pub const O_COMP_OUT: usize = 183;
pub const O_SC_HP_ON: usize = 184;
pub const O_SC_HP_HZ: usize = 185;
pub const O_SC_BELL_ON: usize = 186;
pub const O_SC_BELL_HZ: usize = 187;
pub const O_SC_BELL_DB: usize = 188;
pub const O_SC_SHELF_ON: usize = 189;
pub const O_SC_SHELF_HZ: usize = 190;
pub const O_SC_SHELF_DB: usize = 191;

pub const OMNI_PRE: i32 = 1;
pub const OMNI_GATE: i32 = 2;
pub const OMNI_DS2: i32 = 3;
pub const OMNI_EQ: i32 = 4;
pub const OMNI_COMP: i32 = 5;

fn on(v: f32) -> bool {
    v > 0.5
}

fn flat(f: &mut Biquad) {
    f.set(1.0, 0.0, 0.0, 1.0, 0.0, 0.0);
}
fn rbj_hp2(f: &mut Biquad, sr: f64, hz: f64, q: f64) {
    let w = 2.0 * std::f64::consts::PI * hz.min(0.49 * sr) / sr;
    let c = w.cos();
    let al = w.sin() / (2.0 * q);
    f.set((1.0 + c) / 2.0, -(1.0 + c), (1.0 + c) / 2.0, 1.0 + al, -2.0 * c, 1.0 - al);
}
fn rbj_lp2(f: &mut Biquad, sr: f64, hz: f64, q: f64) {
    let w = 2.0 * std::f64::consts::PI * hz.min(0.49 * sr) / sr;
    let c = w.cos();
    let al = w.sin() / (2.0 * q);
    f.set((1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0, 1.0 + al, -2.0 * c, 1.0 - al);
}
fn hp1(f: &mut Biquad, sr: f64, hz: f64) {
    let k = (std::f64::consts::PI * hz.min(0.49 * sr) / sr).tan();
    f.set(1.0, -1.0, 0.0, 1.0 + k, k - 1.0, 0.0);
}
fn lp1(f: &mut Biquad, sr: f64, hz: f64) {
    let k = (std::f64::consts::PI * hz.min(0.49 * sr) / sr).tan();
    f.set(k, k, 0.0, 1.0 + k, k - 1.0, 0.0);
}
fn rbj_peak(f: &mut Biquad, sr: f64, hz: f64, q: f64, db: f64) {
    let a = 10.0f64.powf(db / 40.0);
    let w = 2.0 * std::f64::consts::PI * hz.min(0.49 * sr) / sr;
    let c = w.cos();
    let al = w.sin() / (2.0 * q);
    f.set(1.0 + al * a, -2.0 * c, 1.0 - al * a, 1.0 + al / a, -2.0 * c, 1.0 - al / a);
}
fn rbj_shelf(f: &mut Biquad, sr: f64, hz: f64, q: f64, db: f64, high: bool) {
    let a = 10.0f64.powf(db / 40.0);
    let w = 2.0 * std::f64::consts::PI * hz.min(0.49 * sr) / sr;
    let c = w.cos();
    let s = 2.0 * a.sqrt() * w.sin() / (2.0 * q);
    if high {
        f.set(
            a * ((a + 1.0) + (a - 1.0) * c + s),
            -2.0 * a * ((a - 1.0) + (a + 1.0) * c),
            a * ((a + 1.0) + (a - 1.0) * c - s),
            (a + 1.0) - (a - 1.0) * c + s,
            2.0 * ((a - 1.0) - (a + 1.0) * c),
            (a + 1.0) - (a - 1.0) * c - s,
        );
    } else {
        f.set(
            a * ((a + 1.0) - (a - 1.0) * c + s),
            2.0 * a * ((a - 1.0) - (a + 1.0) * c),
            a * ((a + 1.0) - (a - 1.0) * c - s),
            (a + 1.0) + (a - 1.0) * c + s,
            -2.0 * ((a - 1.0) + (a + 1.0) * c),
            (a + 1.0) + (a - 1.0) * c - s,
        );
    }
}
fn matched_bell(f: &mut Biquad, sr: f64, hz_in: f64, q: f64, db: f64) {
    let hz = hz_in.min(0.45 * sr);
    let g = 10.0f64.powf(db / 20.0);
    let a = g.sqrt();
    let qp = q * a;
    let qz = q / a;
    let w0 = 2.0 * std::f64::consts::PI * hz / sr;
    let k = (w0 / 2.0).tan();
    let d = 1.0 + k / qp + k * k;
    let a1 = 2.0 * (k * k - 1.0) / d;
    let a2 = (1.0 - k / qp + k * k) / d;
    let ana2 = |w: f64| {
        let x = w / w0;
        let re = 1.0 - x * x;
        (re * re + x * x / (qz * qz)) / (re * re + x * x / (qp * qp))
    };
    let a0 = (1.0 + a1 + a2) * (1.0 + a1 + a2);
    let a1sq = (1.0 - a1 + a2) * (1.0 - a1 + a2);
    let a2v = -4.0 * a2;
    let s2 = (w0 / 2.0).sin() * (w0 / 2.0).sin();
    let p0 = 1.0 - s2;
    let p1 = s2;
    let p2 = 4.0 * p0 * p1;
    let b0v = a0;
    let b1v = a1sq * ana2(std::f64::consts::PI);
    let b2v = (g * g * (a0 * p0 + a1sq * p1 + a2v * p2) - b0v * p0 - b1v * p1) / p2;
    let w = 0.5 * (b0v.sqrt() + b1v.max(0.0).sqrt());
    let b0 = 0.5 * (w + (w * w + b2v).max(0.0).sqrt());
    let b1 = 0.5 * (b0v.sqrt() - b1v.max(0.0).sqrt());
    let b2 = -b2v / (4.0 * b0);
    f.set(b0, b1, b2, 1.0, a1, a2);
}
fn interp(x: &[f64], y: &[f64], v: f64) -> f64 {
    if v <= x[0] {
        return y[0];
    }
    for i in 1..x.len() {
        if v <= x[i] {
            return y[i - 1] + (y[i] - y[i - 1]) * (v - x[i - 1]) / (x[i] - x[i - 1]);
        }
    }
    y[y.len() - 1]
}

const BELL_G: [f64; 5] = [1.0, 3.0, 6.0, 12.0, 18.0];
const TONE_WIDE_Q: [f64; 5] = [0.2351, 0.2556, 0.2880, 0.3676, 0.4705];
const TONE_NARROW_Q: [f64; 5] = [0.4711, 0.5110, 0.5764, 0.7330, 0.9367];
const MID_WIDE_Q: [f64; 5] = [0.0451, 0.0619, 0.0879, 0.1693, 0.3261];
const MID_NARROW_Q: [f64; 5] = [0.1879, 0.2340, 0.3222, 0.6120, 1.1675];
const SHELF_G: [f64; 4] = [3.0, 6.0, 12.0, 18.0];
const LF_RATIO_LOG: [f64; 4] = [2.75321, 2.05458, 1.30887, 0.84476];
const LF_Q_BOOST: [f64; 4] = [0.4899, 0.4835, 0.4710, 0.4578];
const LF_Q_CUT: [f64; 4] = [0.5027, 0.5100, 0.5220, 0.5349];
const HF_Q: [f64; 4] = [0.4982, 0.4927, 0.4720, 0.4397];

fn eq_band(f: &mut Biquad, sr: f64, band: i32, kind: i32, hz: f64, db: f64, q_set: f64) {
    if db.abs() < 1e-6 {
        flat(f);
        return;
    }
    let g = db.abs();
    let shelf_band = band == 0 || band == 3;
    if shelf_band && kind == 2 {
        matched_bell(f, sr, hz, q_set / 2.0f64.sqrt(), db);
        return;
    }
    if !shelf_band {
        let mut q = q_set / 2.0f64.sqrt();
        if kind == 0 {
            q = interp(&BELL_G, if band == 1 { &TONE_WIDE_Q } else { &MID_WIDE_Q }, g);
        } else if kind == 1 {
            q = interp(&BELL_G, if band == 1 { &TONE_NARROW_Q } else { &MID_NARROW_Q }, g);
        }
        matched_bell(f, sr, hz, q, db);
        return;
    }
    if band == 0 {
        let lr = if g < 3.0 { LF_RATIO_LOG[0] + (3.0 / g).ln() } else { interp(&SHELF_G, &LF_RATIO_LOG, g) };
        let mut q = interp(&SHELF_G, if db > 0.0 { &LF_Q_BOOST } else { &LF_Q_CUT }, g);
        let mut f0 = hz * lr.exp();
        if kind == 0 {
            f0 = hz * 2.2;
            q = 0.8;
        }
        rbj_shelf(f, sr, f0.min(0.45 * sr), q, db, false);
        return;
    }
    let r = 2.0f64.powf(0.04155 * (g - 12.0));
    let mut fa = hz * r;
    let mut q = interp(&SHELF_G, &HF_Q, g);
    if kind == 0 {
        fa = hz * 0.6;
        q = 0.9;
    }
    let f0 = (std::f64::consts::PI * fa / sr).atan() * sr / std::f64::consts::PI;
    rbj_shelf(f, sr, f0.min(0.45 * sr), q, db, true);
}

#[derive(Clone, Copy)]
struct CompType {
    dt: f64,
    knee: f64,
    r_scale: f64,
    a0: f64,
    a_k: f64,
    r_k: f64,
    r_exp: f64,
    slow_k: f64,
    slow_w0: f64,
    slow_w1: f64,
}

const COMP_TYPES: [CompType; 4] = [
    CompType { dt: 2.90, knee: 14.7, r_scale: 1.000, a0: 0.00022, a_k: 0.047, r_k: 0.58, r_exp: 0.40, slow_k: 3.5, slow_w0: 0.24, slow_w1: 0.51 },
    CompType { dt: 3.76, knee: 18.1, r_scale: 1.519, a0: 0.00010, a_k: 0.450, r_k: 1.10, r_exp: 1.17, slow_k: 3.0, slow_w0: 0.00, slow_w1: 0.00 },
    CompType { dt: 2.29, knee: 16.0, r_scale: 0.652, a0: 0.00000, a_k: 0.0367, r_k: 0.385, r_exp: 1.00, slow_k: 3.0, slow_w0: 0.00, slow_w1: 0.00 },
    CompType { dt: -0.54, knee: 34.1, r_scale: 0.673, a0: 0.00015, a_k: 0.042, r_k: 0.49, r_exp: 0.43, slow_k: 2.0, slow_w0: 0.32, slow_w1: 0.34 },
];

fn makeup_db(kind: i32, thr: f64, ratio: f64, att_ms: f64, rel_ms: f64) -> f64 {
    let kind = kind.clamp(0, 3) as usize;
    const TH: [f64; 7] = [-50.0, -40.0, -30.0, -20.0, -10.0, -5.0, 0.0];
    const RS: [f64; 8] = [1.6, 2.3, 3.3, 5.0, 7.5, 16.0, 50.0, 1e9];
    let r_index = |r: f64| -> f64 {
        let u = 1.0 - 1.0 / r.max(1.0);
        if u <= 1.0 - 1.0 / RS[0] {
            return u / (1.0 - 1.0 / RS[0]) - 1.0;
        }
        for i in 1..8 {
            let hi = 1.0 - 1.0 / RS[i];
            let lo = 1.0 - 1.0 / RS[i - 1];
            if u <= hi {
                return (i - 1) as f64 + (u - lo) / (hi - lo);
            }
        }
        7.0
    };
    let t_index = |t: f64| -> f64 {
        if t <= TH[0] {
            return 0.0;
        }
        for i in 1..7 {
            if t <= TH[i] {
                return (i - 1) as f64 + (t - TH[i - 1]) / (TH[i] - TH[i - 1]);
            }
        }
        6.0
    };
    let ri = r_index(ratio);
    let ti = t_index(thr);
    let at = |t: usize, r: f64| -> f64 {
        if r < 0.0 {
            return MAKEUP_THR_RATIO[kind][t][0] as f64 * (r + 1.0);
        }
        let i = (r as usize).min(6);
        let fr = r - i as f64;
        MAKEUP_THR_RATIO[kind][t][i] as f64 * (1.0 - fr) + MAKEUP_THR_RATIO[kind][t][i + 1] as f64 * fr
    };
    let t0 = (ti as usize).min(5);
    let ft = ti - t0 as f64;
    let base = at(t0, ri) * (1.0 - ft) + at(t0 + 1, ri) * ft;
    const ATK: [f64; 5] = [0.4, 1.76, 7.75, 34.09, 150.0];
    const REL: [f64; 5] = [50.0, 158.1, 500.0, 1581.1, 5000.0];
    let log_index = |x: &[f64; 5], v: f64| -> f64 {
        let v = v.clamp(x[0], x[4]);
        for i in 1..5 {
            if v <= x[i] {
                return (i - 1) as f64 + (v / x[i - 1]).ln() / (x[i] / x[i - 1]).ln();
            }
        }
        4.0
    };
    let ai = log_index(&ATK, att_ms);
    let li = log_index(&REL, rel_ms);
    let a0 = (ai as usize).min(3);
    let l0 = (li as usize).min(3);
    let fa = ai - a0 as f64;
    let fl = li - l0 as f64;
    let t = &MAKEUP_TIME[kind];
    let tf = (t[a0][l0] as f64 * (1.0 - fl) + t[a0][l0 + 1] as f64 * fl) * (1.0 - fa)
        + (t[a0 + 1][l0] as f64 * (1.0 - fl) + t[a0 + 1][l0 + 1] as f64 * fl) * fa;
    base * tf / t[0][0] as f64
}

fn sat_gain_db(kind: i32, amount: f64) -> f64 {
    let a = amount.clamp(0.0, 100.0);
    match kind {
        0 => 0.5 + 0.00201 * a.powf(1.807),
        1 => 0.5 + 0.05 * a,
        2 => 0.0153 * a.powf(1.398),
        _ => 3.2 + 0.104 * a,
    }
}
fn sat_ceiling(kind: i32, amount: f64) -> f64 {
    let a = amount.clamp(0.0, 100.0);
    match kind {
        0 => (2.5f64.ln() + a / 100.0 * (0.43f64 / 2.5).ln()).exp(),
        1 => (2.5f64.ln() + a / 100.0 * (0.55f64 / 2.5).ln()).exp(),
        2 => (1.53f64.ln() + a / 100.0 * (0.2154f64 / 1.53).ln()).exp(),
        _ => (0.6f64.ln() + a / 100.0 * (0.06f64 / 0.6).ln()).exp(),
    }
}
fn soft_clip(v: f64, c: f64, n: f64) -> f64 {
    let u = v.abs() / c;
    v / (1.0 + u.powf(n)).powf(1.0 / n)
}

pub(crate) const MAKEUP_THR_RATIO: [[[f32; 8]; 7]; 4] = [
    [ [ 6.47, 9.75, 12.03, 13.81, 14.96, 16.18, 16.39, 16.39 ],
      [ 4.85, 7.31, 9.02, 10.35, 11.21, 12.13, 12.29, 12.29 ],
      [ 3.28, 4.94, 6.09, 6.99, 7.57, 8.19, 8.30, 8.30 ],
      [ 1.79, 2.70, 3.33, 3.82, 4.14, 4.48, 4.54, 4.54 ],
      [ 0.52, 0.79, 0.97, 1.11, 1.21, 1.31, 1.32, 1.32 ],
      [ 0.10, 0.15, 0.18, 0.21, 0.22, 0.24, 0.24, 0.24 ],
      [ -0.00, -0.00, -0.00, -0.00, -0.00, -0.00, -0.00, -0.00 ] ],
    [ [ 6.43, 9.76, 12.07, 13.88, 15.05, 16.62, 16.94, 16.94 ],
      [ 4.83, 7.35, 9.09, 9.46, 11.34, 12.61, 12.88, 12.88 ],
      [ 3.27, 5.00, 6.20, 7.14, 7.75, 8.72, 8.94, 8.94 ],
      [ 1.81, 2.80, 3.48, 4.02, 4.36, 5.06, 5.23, 5.23 ],
      [ 0.54, 0.89, 1.13, 1.31, 1.43, 1.89, 2.02, 2.02 ],
      [ 0.07, 0.18, 0.26, 0.32, 0.35, 0.72, 0.84, 0.84 ],
      [ -0.14, -0.14, -0.14, -0.14, -0.14, -0.14, -0.14, -0.14 ] ],
    [ [ 6.61, 10.04, 12.41, 14.27, 15.47, 16.74, 16.97, 16.97 ],
      [ 5.02, 7.63, 9.45, 10.86, 11.78, 12.75, 12.93, 12.93 ],
      [ 3.47, 5.30, 6.57, 7.56, 8.20, 8.88, 9.01, 9.01 ],
      [ 2.01, 3.10, 3.85, 4.44, 4.82, 5.23, 5.30, 5.30 ],
      [ 0.72, 1.16, 1.46, 1.70, 1.85, 2.02, 2.05, 2.05 ],
      [ 0.22, 0.40, 0.52, 0.62, 0.68, 0.75, 0.76, 0.76 ],
      [ -0.10, -0.08, -0.07, -0.06, -0.06, -0.05, -0.05, -0.05 ] ],
    [ [ 8.95, 13.49, 16.64, 19.10, 20.69, 22.38, 22.68, 22.68 ],
      [ 7.15, 10.77, 13.28, 14.25, 16.52, 17.87, 18.10, 18.10 ],
      [ 5.23, 7.88, 9.72, 11.15, 12.08, 13.07, 13.24, 13.24 ],
      [ 3.48, 5.24, 6.46, 7.41, 8.03, 8.69, 8.80, 8.80 ],
      [ 1.91, 2.88, 3.55, 4.07, 4.41, 4.77, 4.83, 4.83 ],
      [ 1.18, 1.78, 2.19, 2.52, 2.73, 2.95, 2.99, 2.99 ],
      [ 0.56, 0.84, 1.04, 1.19, 1.29, 1.40, 1.42, 1.42 ] ],
];
pub(crate) const MAKEUP_TIME: [[[f32; 5]; 5]; 4] = [
    [ [ 6.55, 7.58, 8.60, 9.55, 10.42 ],
      [ 5.27, 6.26, 7.29, 8.31, 9.29 ],
      [ 4.10, 5.00, 5.97, 6.99, 8.02 ],
      [ 3.11, 3.87, 4.73, 5.68, 6.70 ],
      [ 2.30, 2.91, 3.64, 4.47, 5.40 ] ],
    [ [ 6.69, 7.76, 8.81, 9.81, 10.72 ],
      [ 5.35, 6.38, 7.45, 8.51, 9.53 ],
      [ 4.14, 5.07, 6.08, 7.14, 8.21 ],
      [ 3.10, 3.89, 4.79, 5.78, 6.83 ],
      [ 2.26, 2.90, 3.65, 4.52, 5.49 ] ],
    [ [ 7.08, 8.21, 9.33, 10.39, 11.34 ],
      [ 5.67, 6.76, 7.89, 9.02, 10.09 ],
      [ 4.38, 5.37, 6.44, 7.56, 8.69 ],
      [ 3.29, 4.12, 5.07, 6.12, 7.24 ],
      [ 2.40, 3.07, 3.87, 4.79, 5.81 ] ],
    [ [ 10.46, 11.58, 12.69, 13.74, 14.69 ],
      [ 8.19, 9.27, 10.40, 11.51, 12.58 ],
      [ 6.25, 7.23, 8.29, 9.41, 10.53 ],
      [ 4.70, 5.53, 6.48, 7.52, 8.62 ],
      [ 3.56, 4.23, 5.02, 5.93, 6.95 ] ],
];


#[derive(Clone, Copy, Default)]
struct DsBand {
    sc: Biquad,
    cut: Biquad,
    on: bool,
    type_: i32,
    thr: f64,
    hz: f64,
    range: f64,
    env: f64,
    gr: f64,
}

pub struct OmniEngine {
    sr: f64,
    last_key: f64,
    hp_a: Biquad, hp_b: Biquad, lp_a: Biquad, lp_b: Biquad,
    thump_a: Biquad, thump_b: Biquad, eq: [Biquad; 4],
    sc_hp: Biquad, sc_bell: Biquad, sc_shelf: Biquad, g_hp: Biquad, g_lp: Biquad,
    hp_slope: i32, lp_slope: i32, sat_type: i32, c_type: i32,
    sat_gain: f64, sat_c: f64, ap_c: f64, ap_l: f64, ap_r: f64, ap_xl: f64, ap_xr: f64,
    c_thr: f64, c_slope: f64, c_knee: f64, c_att: f64, c_rel: f64, c_rel2: f64, c_w2: f64,
    c_makeup: f64, c_mix: f64, c_out: f64, cg: f64, cg2: f64, cg_shown: f64,
    sc_filters: bool, gate_g: f64, gate_env: f64, lim_g: f64, gate_open: bool,
    ds: [DsBand; 2], ds_out: f64, ds_att: f64, ds_rel: f64,
}

impl Default for OmniEngine {
    fn default() -> Self { Self::new() }
}

impl OmniEngine {
    pub fn new() -> Self {
        Self {
            sr: 48000.0, last_key: -1.0,
            hp_a: Biquad::new(), hp_b: Biquad::new(), lp_a: Biquad::new(), lp_b: Biquad::new(),
            thump_a: Biquad::new(), thump_b: Biquad::new(), eq: [Biquad::new(); 4],
            sc_hp: Biquad::new(), sc_bell: Biquad::new(), sc_shelf: Biquad::new(),
            g_hp: Biquad::new(), g_lp: Biquad::new(),
            hp_slope: 1, lp_slope: 1, sat_type: 0, c_type: 0,
            sat_gain: 1.0, sat_c: 1.0, ap_c: 0.0, ap_l: 0.0, ap_r: 0.0, ap_xl: 0.0, ap_xr: 0.0,
            c_thr: 0.0, c_slope: 0.0, c_knee: 0.0, c_att: 0.0, c_rel: 0.0, c_rel2: 0.0, c_w2: 0.0,
            c_makeup: 1.0, c_mix: 1.0, c_out: 1.0, cg: 0.0, cg2: 0.0, cg_shown: 0.0,
            sc_filters: false, gate_g: 1.0, gate_env: 0.0, lim_g: 1.0, gate_open: false,
            ds: [DsBand { gr: -1.0, type_: 3, ..Default::default() }; 2],
            ds_out: 1.0, ds_att: 0.0, ds_rel: 0.0,
        }
    }
    pub fn prepare(&mut self, rate: f64) { self.sr = rate; self.reset(); }
    pub fn reset(&mut self) {
        self.hp_a.reset(); self.hp_b.reset(); self.lp_a.reset(); self.lp_b.reset();
        self.thump_a.reset(); self.thump_b.reset();
        for f in &mut self.eq { f.reset(); }
        self.sc_hp.reset(); self.sc_bell.reset(); self.sc_shelf.reset(); self.g_hp.reset(); self.g_lp.reset();
        self.ds[0].sc.reset(); self.ds[1].sc.reset(); self.ds[0].cut.reset(); self.ds[1].cut.reset();
        self.ap_l = 0.0; self.ap_r = 0.0; self.ap_xl = 0.0; self.ap_xr = 0.0;
        self.cg = 0.0; self.cg2 = 0.0; self.gate_g = 1.0; self.gate_open = false; self.gate_env = 0.0; self.lim_g = 1.0;
        self.ds[0].env = 0.0; self.ds[1].env = 0.0; self.ds[0].gr = -1.0; self.ds[1].gr = -1.0;
        self.last_key = -1.0;
    }
    pub fn comp_gr_db(&self) -> f32 { self.cg_shown as f32 }
    pub fn gate_gr_db(&self) -> f32 { (-20.0 * self.gate_g.max(1e-6).log10()) as f32 }

    fn setup(&mut self, p: &[f32]) {
        let mut key = 0.0;
        for i in OMNI_LAW..192 { key = key * 1.000003 + p[i] as f64 * (i + 1) as f64; }
        if key == self.last_key { return; }
        self.last_key = key;
        let hp_hz = omni_hz(p[O_HP_HZ]);
        let lp_hz = omni_hz(p[O_LP_HZ]);
        let qs = omni_q(p[O_HP_Q]);
        let ql = omni_q(p[O_LP_Q]);
        let q12 = |q: f64| if q >= 1.0 { 0.70711 * q } else { 0.70711 * q.powf(0.301) };
        self.hp_slope = omni_index(p[O_HP_SLOPE]).clamp(0, 3);
        self.lp_slope = omni_index(p[O_LP_SLOPE]).clamp(0, 3);
        flat(&mut self.hp_a); flat(&mut self.hp_b); flat(&mut self.lp_a); flat(&mut self.lp_b);
        let sr = self.sr;
        if on(p[O_HP_ON]) {
            match self.hp_slope {
                0 => hp1(&mut self.hp_a, sr, hp_hz),
                1 => rbj_hp2(&mut self.hp_a, sr, hp_hz, q12(qs)),
                2 => { rbj_hp2(&mut self.hp_a, sr, hp_hz, 1.41421 * q12(qs)); hp1(&mut self.hp_b, sr, hp_hz); }
                _ => { rbj_hp2(&mut self.hp_a, sr, hp_hz * 0.630957, 4.0163 * qs.sqrt()); rbj_hp2(&mut self.hp_b, sr, hp_hz * 1.584893, 2.2592 * qs.sqrt()); }
            }
        }
        if on(p[O_LP_ON]) {
            match self.lp_slope {
                0 => lp1(&mut self.lp_a, sr, lp_hz),
                1 => rbj_lp2(&mut self.lp_a, sr, lp_hz, q12(ql)),
                2 => { rbj_lp2(&mut self.lp_a, sr, lp_hz, 1.41421 * q12(ql)); lp1(&mut self.lp_b, sr, lp_hz); }
                _ => { rbj_lp2(&mut self.lp_a, sr, lp_hz * 1.584893, 4.0163 * ql.sqrt()); rbj_lp2(&mut self.lp_b, sr, lp_hz * 0.630957, 2.2592 * ql.sqrt()); }
            }
        }
        flat(&mut self.thump_a); flat(&mut self.thump_b);
        if p[O_THUMP] > 0.25 {
            let four = p[O_THUMP] > 0.75;
            rbj_peak(&mut self.thump_a, sr, if four { 122.0 } else { 65.0 }, if four { 0.098 } else { 0.107 }, if four { 3.99 } else { 2.0 });
            rbj_shelf(&mut self.thump_b, sr, 5800.0, 0.63, 0.27, true);
        }
        self.sat_type = omni_index(p[O_SAT_TYPE]).clamp(0, 3);
        let amount = 100.0 * (p[O_SAT_AMOUNT] as f64).clamp(0.0, 1.0);
        self.sat_gain = 10.0f64.powf(sat_gain_db(self.sat_type, amount) / 20.0);
        self.sat_c = sat_ceiling(self.sat_type, amount);
        let ap_t = (std::f64::consts::PI * 8.0 / sr).tan();
        self.ap_c = (1.0 - ap_t) / (1.0 + ap_t);
        for b in 0..4 {
            let base = O_EQ_BAND0 + 5 * b;
            if !on(p[base]) { flat(&mut self.eq[b]); continue; }
            eq_band(&mut self.eq[b], sr, b as i32, omni_index(p[base + 1]).clamp(0, 2), omni_hz(p[base + 2]), omni_db(p[base + 3]), omni_q(p[base + 4]));
        }
        self.c_type = omni_index(p[O_COMP_TYPE]).clamp(0, 3);
        let t = COMP_TYPES[self.c_type as usize];
        let ratio = omni_ratio(p[O_COMP_RATIO]);
        let att_ms = omni_ms(p[O_COMP_ATT]);
        let rel_ms = omni_ms(p[O_COMP_REL]);
        self.c_thr = omni_db(p[O_COMP_THR]) + t.dt;
        self.c_slope = 1.0 - 1.0 / (1.0 + (ratio.min(20.0) - 1.0) * t.r_scale);
        self.c_knee = t.knee;
        let mut tau_a = t.a0 + t.a_k * att_ms * 1e-3;
        if self.c_type == 2 { tau_a = t.a_k * (att_ms * 1e-3).max(0.05 * ((rel_ms / 50.0).log2() / 2.0).clamp(0.0, 1.0)); }
        self.c_att = (-1.0 / (tau_a.max(1e-5) * sr)).exp();
        let fast_rel = t.r_k * (rel_ms / 50.0).powf(t.r_exp) * 0.05;
        self.c_rel = (-1.0 / (fast_rel * sr)).exp();
        self.c_w2 = (t.slow_w0 + t.slow_w1 * (rel_ms / 200.0).log10()).clamp(0.0, 0.7);
        self.c_rel2 = (-1.0 / (t.slow_k * rel_ms * 1e-3 * sr)).exp();
        self.c_makeup = 10.0f64.powf(makeup_db(self.c_type, omni_db(p[O_COMP_THR]), ratio, att_ms, rel_ms) / 20.0);
        self.c_mix = (p[O_COMP_MIX] as f64).clamp(0.0, 1.0);
        self.c_out = 10.0f64.powf(omni_db(p[O_COMP_OUT]) / 20.0);
        flat(&mut self.sc_hp); flat(&mut self.sc_bell); flat(&mut self.sc_shelf);
        if on(p[O_SC_HP_ON]) { rbj_hp2(&mut self.sc_hp, sr, omni_hz(p[O_SC_HP_HZ]), 0.70711); }
        if on(p[O_SC_BELL_ON]) { rbj_peak(&mut self.sc_bell, sr, omni_hz(p[O_SC_BELL_HZ]), 0.709, omni_db(p[O_SC_BELL_DB])); }
        if on(p[O_SC_SHELF_ON]) { rbj_shelf(&mut self.sc_shelf, sr, omni_hz(p[O_SC_SHELF_HZ]), 0.709, omni_db(p[O_SC_SHELF_DB]), true); }
        self.sc_filters = on(p[O_SC_HP_ON]) || on(p[O_SC_BELL_ON]) || on(p[O_SC_SHELF_ON]);
        flat(&mut self.g_hp); flat(&mut self.g_lp);
        if on(p[O_GATE_HP_ON]) { rbj_hp2(&mut self.g_hp, sr, omni_hz(p[O_GATE_HP_HZ]), 0.70711); }
        if on(p[O_GATE_LP_ON]) { rbj_lp2(&mut self.g_lp, sr, omni_hz(p[O_GATE_LP_HZ]), 0.70711); }
        for b in 0..2 {
            let d = &mut self.ds[b];
            let base = if b == 0 { O_DS1_ON } else { O_DS2_ON };
            d.on = on(p[base]);
            d.thr = omni_db(p[base + 1]);
            d.type_ = omni_index(p[base + 2]).clamp(0, 3);
            d.hz = omni_hz(p[base + 3]);
            d.range = (-omni_db(p[base + 4])).max(3.0);
            match d.type_ {
                0 => rbj_lp2(&mut d.sc, sr, d.hz, 0.70711),
                1 => rbj_peak(&mut d.sc, sr, d.hz, 1.0, 12.0),
                2 => rbj_peak(&mut d.sc, sr, d.hz, 4.0, 18.0),
                _ => rbj_hp2(&mut d.sc, sr, d.hz, 0.70711),
            }
            d.gr = -1.0;
        }
        self.ds_out = 10.0f64.powf(omni_db(p[O_DS_OUT]) / 20.0);
        self.ds_att = (-1.0 / (omni_ms(p[O_DS_ATT]).max(0.1) * 1e-3 * sr)).exp();
        self.ds_rel = (-1.0 / (omni_ms(p[O_DS_REL]).max(1.0) * 1e-3 * sr)).exp();
    }

}
impl OmniEngine {
    pub fn process(&mut self, l: &mut [f32], r: &mut [f32], n: usize, p: &[f32]) {
        self.setup(p);
        let gin = 10.0f64.powf(omni_db(p[OMNI_IN]) / 20.0);
        let gout = 10.0f64.powf(omni_db(p[OMNI_OUT]) / 20.0);
        let il = if on(p[OMNI_INV_L]) { -gin } else { gin };
        let ir = if on(p[OMNI_INV_R]) { -gin } else { gin };
        for i in 0..n { l[i] = (l[i] as f64 * il) as f32; r[i] = (r[i] as f64 * ir) as f32; }
        for m in omni_order_of(p[OMNI_ORDER]) {
            match m {
                OMNI_PRE => if on(p[O_PRE_ON]) { self.process_pre(l, r, n, p); },
                OMNI_GATE => if on(p[O_GATE_ON]) { self.process_gate(l, r, n, p); },
                OMNI_DS2 => if on(p[O_DS_ON]) { self.process_ds(l, r, n); },
                OMNI_EQ => if on(p[O_EQ_ON]) { for f in &mut self.eq { f.process_block(l, r, n); } },
                OMNI_COMP => if on(p[O_COMP_ON]) { self.process_comp(l, r, n); },
                _ => {}
            }
        }
        if gout != 1.0 { for i in 0..n { l[i] = (l[i] as f64 * gout) as f32; r[i] = (r[i] as f64 * gout) as f32; } }
        if on(p[OMNI_LIM_ON]) {
            let ceil = 10.0f64.powf(omni_db(p[OMNI_LIM_THR]) / 20.0);
            let rel = (-1.0 / (0.05 * self.sr)).exp();
            for i in 0..n {
                let pk = (l[i].abs().max(r[i].abs())) as f64;
                let want = if pk * self.lim_g > ceil { ceil / pk } else { 1.0 };
                self.lim_g = if want < self.lim_g { want } else { rel * self.lim_g + (1.0 - rel) * want };
                l[i] = (l[i] as f64 * self.lim_g) as f32;
                r[i] = (r[i] as f64 * self.lim_g) as f32;
            }
        }
    }

    fn process_pre(&mut self, l: &mut [f32], r: &mut [f32], n: usize, p: &[f32]) {
        if on(p[O_SAT_ON]) {
            let knee = if self.sat_type == 2 { 5.0 } else if self.sat_type == 3 { 3.0 } else { 4.0 };
            let bias = if self.sat_type == 1 { 0.35 * self.sat_c } else { 0.0 };
            let off = if bias != 0.0 { soft_clip(bias, self.sat_c, knee) } else { 0.0 };
            let eps = 1e-4 * self.sat_c;
            let norm = if bias != 0.0 { 2.0 * eps / (soft_clip(bias + eps, self.sat_c, knee) - soft_clip(bias - eps, self.sat_c, knee)) } else { 1.0 };
            for i in 0..n {
                let mut x = [l[i] as f64 * self.sat_gain, r[i] as f64 * self.sat_gain];
                for c in 0..2 {
                    let mut y = (soft_clip(x[c] + bias, self.sat_c, knee) - off) * norm;
                    if self.sat_type <= 1 {
                        let (xs, ys) = if c == 0 { (&mut self.ap_xl, &mut self.ap_l) } else { (&mut self.ap_xr, &mut self.ap_r) };
                        let a = self.ap_c * y - *xs + self.ap_c * *ys;
                        *xs = y; *ys = a; y = a;
                    }
                    x[c] = y;
                }
                l[i] = x[0] as f32; r[i] = x[1] as f32;
            }
        }
        if p[O_THUMP] > 0.25 { self.thump_a.process_block(l, r, n); self.thump_b.process_block(l, r, n); }
        if on(p[O_HP_ON]) { self.hp_a.process_block(l, r, n); if self.hp_slope >= 2 { self.hp_b.process_block(l, r, n); } }
        if on(p[O_LP_ON]) { self.lp_a.process_block(l, r, n); if self.lp_slope >= 2 { self.lp_b.process_block(l, r, n); } }
    }

    fn process_comp(&mut self, l: &mut [f32], r: &mut [f32], n: usize) {
        let mut peak = 0.0f64;
        for i in 0..n {
            let mut s = 0.5 * (l[i] as f64 + r[i] as f64);
            if self.sc_filters {
                s = self.sc_hp.process(s as f32, 0) as f64;
                s = self.sc_bell.process(s as f32, 0) as f64;
                s = self.sc_shelf.process(s as f32, 0) as f64;
            }
            let lev = 20.0 * (s.abs() + 1e-15).log10();
            let d = lev - self.c_thr;
            let mut t = 0.0;
            if 2.0 * d.abs() <= self.c_knee { t = self.c_slope * (d + self.c_knee / 2.0) * (d + self.c_knee / 2.0) / (2.0 * self.c_knee); }
            else if d > 0.0 { t = self.c_slope * d; }
            let c = if t > self.cg { self.c_att } else { self.c_rel };
            self.cg = c * self.cg + (1.0 - c) * t;
            let c2 = if self.cg > self.cg2 { self.c_att } else { self.c_rel2 };
            self.cg2 = c2 * self.cg2 + (1.0 - c2) * self.cg;
            let gg = (1.0 - self.c_w2) * self.cg + self.c_w2 * self.cg2;
            peak = peak.max(gg);
            let wet = 10.0f64.powf(-gg / 20.0) * self.c_makeup;
            let gain = (wet * self.c_mix + (1.0 - self.c_mix)) * self.c_out;
            l[i] = (l[i] as f64 * gain) as f32; r[i] = (r[i] as f64 * gain) as f32;
        }
        self.cg_shown = peak;
    }

    fn process_gate(&mut self, l: &mut [f32], r: &mut [f32], n: usize, p: &[f32]) {
        let thr_v = p[O_GATE_THR];
        let thr = if thr_v <= 0.0 { -1e9 } else { omni_db(thr_v) };
        let close_db = omni_db(p[O_GATE_CLOSE]);
        let close = if close_db < -0.01 { thr + close_db } else { thr };
        let floor = 10.0f64.powf(omni_db(p[O_GATE_FLOOR]).min(0.0) / 20.0);
        let exp = on(p[O_GATE_EXP]);
        let sr = self.sr;
        let att = (-1.0 / (omni_ms(p[O_GATE_ATT]).max(0.05) * 1e-3 * sr)).exp();
        let rel = (-1.0 / (omni_ms(p[O_GATE_REL]).max(0.05) * 1e-3 * sr)).exp();
        let env_c = (-1.0 / (0.001 * sr)).exp();
        let hp = on(p[O_GATE_HP_ON]); let lp = on(p[O_GATE_LP_ON]);
        for i in 0..n {
            let mut s = 0.5 * (l[i] as f64 + r[i] as f64);
            if hp { s = self.g_hp.process(s as f32, 0) as f64; }
            if lp { s = self.g_lp.process(s as f32, 0) as f64; }
            self.gate_env = s.abs().max(env_c * self.gate_env);
            let lev = 20.0 * (self.gate_env + 1e-15).log10();
            if if self.gate_open { lev < close } else { lev >= thr } { self.gate_open = !self.gate_open; }
            let want = if exp { if lev >= thr { 1.0 } else { floor.max(10.0f64.powf((lev - thr) / 20.0)) } }
                       else if self.gate_open { 1.0 } else { floor };
            let c = if want > self.gate_g { att } else { rel };
            self.gate_g = c * self.gate_g + (1.0 - c) * want;
            l[i] = (l[i] as f64 * self.gate_g) as f32; r[i] = (r[i] as f64 * self.gate_g) as f32;
        }
    }

    fn process_ds(&mut self, l: &mut [f32], r: &mut [f32], n: usize) {
        const SUB: usize = 16;
        for i0 in (0..n).step_by(SUB) {
            let m = SUB.min(n - i0);
            for b in 0..2 {
                let d = &mut self.ds[b];
                if !d.on { continue; }
                let mut e = 0.0f64;
                for i in i0..i0 + m {
                    let s = d.sc.process((0.5 * (l[i] as f64 + r[i] as f64)) as f32, 0);
                    e = e.max(s.abs() as f64);
                }
                let c = if e > d.env { self.ds_att } else { self.ds_rel };
                d.env = c * d.env + (1.0 - c) * e;
                let lev = 20.0 * (d.env + 1e-15).log10();
                let want = ((lev - d.thr) * 0.75).clamp(0.0, d.range);
                if (want - d.gr).abs() > 0.05 {
                    d.gr = want;
                    match d.type_ {
                        0 => rbj_shelf(&mut d.cut, self.sr, d.hz * 1.8, 0.6, -want, false),
                        1 => rbj_peak(&mut d.cut, self.sr, d.hz, 1.0, -want),
                        2 => rbj_peak(&mut d.cut, self.sr, d.hz, 4.0, -want),
                        _ => rbj_shelf(&mut d.cut, self.sr, d.hz * 0.55, 0.6, -want, true),
                    }
                }
                d.cut.process_block(&mut l[i0..i0 + m], &mut r[i0..i0 + m], m);
            }
        }
        if self.ds_out != 1.0 {
            for i in 0..n { l[i] = (l[i] as f64 * self.ds_out) as f32; r[i] = (r[i] as f64 * self.ds_out) as f32; }
        }
    }
}

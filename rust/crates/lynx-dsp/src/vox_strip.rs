//! Port of `src/core/VoxStrip.{h,cpp}` - Ridge Strip's "Vocal strip" voicing.
//!
//! A vocal channel strip: de-esser, de-ploser, a three-band EQ and a compander in any of the
//! 24 processing orders. The structure and constants were measured black-box on a reference
//! trial; this is LYNX's own implementation.

use crate::biquad::Biquad;

const PI: f64 = 3.141592653589793;

fn log_map(v: f32, lo: f64, hi: f64) -> f64 {
    lo * (hi / lo).powf((v as f64).clamp(0.0, 1.0))
}
fn log_value(x: f64, lo: f64, hi: f64) -> f32 {
    ((x.max(1e-9) / lo).ln() / (hi / lo).ln()).clamp(0.0, 1.0) as f32
}
fn lin(v: f32, lo: f64, hi: f64) -> f64 {
    lo + (hi - lo) * (v as f64).clamp(0.0, 1.0)
}
fn lin_value(x: f64, lo: f64, hi: f64) -> f32 {
    ((x - lo) / (hi - lo)).clamp(0.0, 1.0) as f32
}
fn coef(ms: f64, sr: f64) -> f64 {
    1.0 - (-1.0 / (ms.max(1e-3) * 1e-3 * sr)).exp()
}
fn db_to_gain(db: f64) -> f64 {
    10.0f64.powf(db / 20.0)
}
fn gain_to_db(g: f64) -> f64 {
    20.0 * g.max(1e-30).log10()
}

const NOTCH_CUT_Q: [f64; 18] = [
    8.477, 8.984, 9.482, 9.968, 10.458, 10.885, 11.284, 11.605, 11.839, 11.958, 11.934, 11.721, 11.284, 10.564,
    9.482, 8.000, 6.010, 3.419,
];
const NOTCH_BOOST_Q: [f64; 6] = [16.734, 14.901, 13.295, 11.839, 10.564, 9.407];

fn de_ploser_detector(hz: f64) -> (f64, f64) {
    let x = (hz.max(1.0) / 100.0).log2();
    let (mut corner_scale, lift_db);
    if x < 0.0 {
        corner_scale = 0.84 + 0.06 * x;
        lift_db = 5.17 - 3.11 * x;
    } else {
        let t = x / 2.5f64.log2();
        corner_scale = 0.84 + 0.08 * t;
        lift_db = 5.17 - 2.89 * t;
    }
    corner_scale = corner_scale.clamp(0.6, 1.0);
    (corner_scale, lift_db)
}

pub fn ds_freq_hz(v: f32) -> f64 { log_map(v, 1000.0, 20000.0) }
pub fn dp_freq_hz(v: f32) -> f64 { log_map(v, 20.0, 250.0) }
pub fn threshold_db(v: f32) -> f64 { lin(v, -48.0, 0.0) }
pub fn hpf_hz(v: f32) -> f64 { log_map(v, 30.0, 300.0) }
pub fn notch_hz(v: f32) -> f64 { log_map(v, 200.0, 10000.0) }
pub fn notch_gain_db(v: f32) -> f64 { lin(v, -36.0, 12.0) }
pub fn high_hz(v: f32) -> f64 { log_map(v, 1000.0, 20000.0) }
pub fn high_gain_db(v: f32) -> f64 { lin(v, -12.0, 12.0) }
pub fn exp_threshold_db(v: f32) -> f64 { lin(v, -96.0, 0.0) }
pub fn attack_ms(v: f32) -> f64 { lin(v, 0.1, 100.0) }
pub fn release_ms(v: f32) -> f64 { lin(v, 0.5, 2000.0) }
pub fn ratio(v: f32) -> f64 { 1.0 + 49.0 * (250.0f64.powf((v as f64).clamp(0.0, 1.0)) - 1.0) / 249.0 }
pub fn makeup_db(v: f32) -> f64 { lin(v, 0.0, 48.0) }
pub fn gain_db(v: f32) -> f64 { lin(v, -36.0, 12.0) }
pub fn order_of(v: f32) -> i32 { ((v.clamp(0.0, 1.0) as f64 * 23.0).round() as i32).clamp(0, 23) }

pub fn ds_freq_value(hz: f64) -> f32 { log_value(hz, 1000.0, 20000.0) }
pub fn dp_freq_value(hz: f64) -> f32 { log_value(hz, 20.0, 250.0) }
pub fn threshold_value(db: f64) -> f32 { lin_value(db, -48.0, 0.0) }
pub fn hpf_value(hz: f64) -> f32 { log_value(hz, 30.0, 300.0) }
pub fn notch_value(hz: f64) -> f32 { log_value(hz, 200.0, 10000.0) }
pub fn notch_gain_value(db: f64) -> f32 { lin_value(db, -36.0, 12.0) }
pub fn high_value(hz: f64) -> f32 { log_value(hz, 1000.0, 20000.0) }
pub fn high_gain_value(db: f64) -> f32 { lin_value(db, -12.0, 12.0) }
pub fn exp_threshold_value(db: f64) -> f32 { lin_value(db, -96.0, 0.0) }
pub fn attack_value(ms: f64) -> f32 { lin_value(ms, 0.1, 100.0) }
pub fn release_value(ms: f64) -> f32 { lin_value(ms, 0.5, 2000.0) }
pub fn ratio_value(r: f64) -> f32 {
    ((1.0 + (r.max(1.0) - 1.0) * 249.0 / 49.0).ln() / 250.0f64.ln()).clamp(0.0, 1.0) as f32
}
pub fn makeup_value(db: f64) -> f32 { lin_value(db, 0.0, 48.0) }
pub fn gain_value(db: f64) -> f32 { lin_value(db, -36.0, 12.0) }

fn next_permutation(m: &mut [i32]) -> bool {
    if m.len() < 2 {
        return false;
    }
    let mut i = m.len() - 1;
    while i > 0 && m[i - 1] >= m[i] {
        i -= 1;
    }
    if i == 0 {
        m.reverse();
        return false;
    }
    let mut j = m.len() - 1;
    while m[j] <= m[i - 1] {
        j -= 1;
    }
    m.swap(i - 1, j);
    m[i..].reverse();
    true
}

pub fn order(index: i32) -> [i32; 4] {
    let mut m = [0, 1, 2, 3];
    let index = index.clamp(0, 23);
    for _ in 0..index {
        next_permutation(&mut m);
    }
    m
}

pub fn order_name(index: i32) -> &'static str {
    const NAMES: [&str; 24] = [
        "DsDpEqCo", "DsDpCoEq", "DsEqDpCo", "DsEqCoDp", "DsCoDpEq", "DsCoEqDp",
        "DpDsEqCo", "DpDsCoEq", "DpEqDsCo", "DpEqCoDs", "DpCoDsEq", "DpCoEqDs",
        "EqDsDpCo", "EqDsCoDp", "EqDpDsCo", "EqDpCoDs", "EqCoDsDp", "EqCoDpDs",
        "CoDsDpEq", "CoDsEqDp", "CoDpDsEq", "CoDpEqDs", "CoEqDsDp", "CoEqDpDs",
    ];
    NAMES[index.clamp(0, 23) as usize]
}

pub fn notch_q(g: f64) -> f64 {
    if g >= 0.0 {
        let x = (g / 2.0 - 1.0).clamp(0.0, 5.0);
        let i = (x as usize).min(4);
        NOTCH_BOOST_Q[i] + (NOTCH_BOOST_Q[i + 1] - NOTCH_BOOST_Q[i]) * (x - i as f64)
    } else {
        let x = ((g + 36.0) / 2.0).clamp(0.0, 17.0);
        let i = (x as usize).min(16);
        NOTCH_CUT_Q[i] + (NOTCH_CUT_Q[i + 1] - NOTCH_CUT_Q[i]) * (x - i as f64)
    }
}

pub fn high_q(g: f64) -> f64 {
    0.852 * (-0.0561 * g.abs()).exp()
}

/// Magnitude-matched second-order peaking filter (M. Vicanek, "Matched Second Order Digital
/// Filters", 2016).
pub fn matched_peak(b: &mut Biquad, sample_rate: f64, hz: f64, q: f64, db: f64) {
    let a = 10.0f64.powf(db / 40.0);
    let g = a * a;
    let w0 = 2.0 * PI * hz.min(sample_rate * 0.499) / sample_rate;
    let zeta = 1.0 / (2.0 * a * q);
    let a1 = if zeta <= 1.0 {
        -2.0 * (-zeta * w0).exp() * ((1.0 - zeta * zeta).sqrt() * w0).cos()
    } else {
        -2.0 * (-zeta * w0).exp() * ((zeta * zeta - 1.0).sqrt() * w0).cosh()
    };
    let a2 = (-2.0 * zeta * w0).exp();
    let a0 = (1.0 + a1 + a2) * (1.0 + a1 + a2);
    let a1sq = (1.0 - a1 + a2) * (1.0 - a1 + a2);
    let a2sq = -4.0 * a2;
    let p1 = (w0 / 2.0).sin() * (w0 / 2.0).sin();
    let p0 = 1.0 - p1;
    let p2 = 4.0 * p0 * p1;
    let r1 = (a0 * p0 + a1sq * p1 + a2sq * p2) * g * g;
    let r2 = (-a0 + a1sq + 4.0 * (p0 - p1) * a2sq) * g * g;
    let b0 = a0;
    let b2 = (r1 - r2 * p1 - b0) / (4.0 * p1 * p1);
    let b1 = r2 + b0 + 4.0 * (p1 - p0) * b2;
    let sb0 = b0.sqrt();
    let sb1 = b1.max(0.0).sqrt();
    let w = 0.5 * (sb0 + sb1);
    let out_b0 = 0.5 * (w + (w * w + b2).max(0.0).sqrt());
    let out_b1 = 0.5 * (sb0 - sb1);
    let out_b2 = -b2 / (4.0 * out_b0);
    b.set(out_b0, out_b1, out_b2, 1.0, a1, a2);
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub input_db: f64,
    pub output_db: f64,
    pub order: i32,
    pub ds_on: bool,
    pub ds_split: bool,
    pub ds_lookahead: bool,
    pub ds_listen: bool,
    pub ds_hz: f64,
    pub ds_threshold_db: f64,
    pub dp_on: bool,
    pub dp_split: bool,
    pub dp_lookahead: bool,
    pub dp_listen: bool,
    pub dp_hz: f64,
    pub dp_threshold_db: f64,
    pub eq_on: bool,
    pub hpf_on: bool,
    pub notch_on: bool,
    pub high_on: bool,
    pub hpf_hz: f64,
    pub notch_hz: f64,
    pub notch_db: f64,
    pub high_hz: f64,
    pub high_db: f64,
    pub comp_on: bool,
    pub soft_knee: bool,
    pub drive: bool,
    pub exp_threshold_db: f64,
    pub comp_threshold_db: f64,
    pub ratio: f64,
    pub attack_ms: f64,
    pub release_ms: f64,
    pub makeup_db: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            input_db: 0.0, output_db: 0.0, order: 0,
            ds_on: false, ds_split: true, ds_lookahead: false, ds_listen: false, ds_hz: 7500.0, ds_threshold_db: -24.0,
            dp_on: false, dp_split: true, dp_lookahead: false, dp_listen: false, dp_hz: 120.0, dp_threshold_db: -24.0,
            eq_on: false, hpf_on: true, notch_on: true, high_on: true,
            hpf_hz: 30.0, notch_hz: 200.0, notch_db: 0.0, high_hz: 1000.0, high_db: 0.0,
            comp_on: false, soft_knee: false, drive: false,
            exp_threshold_db: -96.0, comp_threshold_db: 0.0, ratio: 4.0, attack_ms: 0.1, release_ms: 100.0, makeup_db: 0.0,
        }
    }
}

pub const DE_ESSER: usize = 0;
pub const DE_PLOSER: usize = 1;
pub const EQ: usize = 2;
pub const COMPANDER: usize = 3;

/// 3rd-order Butterworth (first-order + Q 1 biquad), stereo
#[derive(Clone, Debug, Default)]
struct ThirdOrder {
    b0: f64,
    b1: f64,
    a1: f64,
    x1: [f64; 2],
    y1: [f64; 2],
    bq: Biquad,
}

impl ThirdOrder {
    fn design(&mut self, sr: f64, hz: f64, high: bool) {
        let w = (PI * hz.min(sr * 0.45) / sr).tan();
        self.a1 = (w - 1.0) / (w + 1.0);
        if high {
            self.b0 = 1.0 / (1.0 + w);
            self.b1 = -self.b0;
        } else {
            self.b0 = w / (1.0 + w);
            self.b1 = self.b0;
        }
        self.bq.filter(sr, if high { 1 } else { 0 }, hz, 1.0);
    }
    fn process(&mut self, x: f32, c: usize) -> f32 {
        let y = self.b0 * x as f64 + self.b1 * self.x1[c] - self.a1 * self.y1[c];
        self.x1[c] = x as f64;
        self.y1[c] = y;
        self.bq.process(y as f32, c)
    }
    fn reset(&mut self) {
        self.x1 = [0.0; 2];
        self.y1 = [0.0; 2];
        self.bq.reset();
    }
}

#[derive(Clone, Debug)]
struct Delay {
    l: [f32; 2048],
    r: [f32; 2048],
    len: usize,
    pos: usize,
}

impl Default for Delay {
    fn default() -> Self {
        Self { l: [0.0; 2048], r: [0.0; 2048], len: 0, pos: 0 }
    }
}

impl Delay {
    fn process(&mut self, a: &mut f32, b: &mut f32) {
        if self.len == 0 {
            return;
        }
        let (oa, ob) = (self.l[self.pos], self.r[self.pos]);
        self.l[self.pos] = *a;
        self.r[self.pos] = *b;
        self.pos = (self.pos + 1) % self.len;
        *a = oa;
        *b = ob;
    }
    fn reset(&mut self) {
        self.l.fill(0.0);
        self.r.fill(0.0);
        self.pos = 0;
    }
}

pub struct Engine {
    sr: f64,
    s: Settings,
    mods: [i32; 4],
    // de-esser
    ds_band: ThirdOrder,
    ds_out: ThirdOrder,
    ds_out_high: ThirdOrder,
    ds_delay: Delay,
    ds_att: f64,
    ds_rel: f64,
    ds_eb: f64,
    ds_ef: f64,
    ds_gr_db: f64,
    // de-ploser
    dp_band: ThirdOrder,
    dp_detect: ThirdOrder,
    dp_out_low: ThirdOrder,
    dp_delay: Delay,
    dp_att: f64,
    dp_rel: f64,
    dp_eb: f64,
    dp_ef: f64,
    dp_gr_db: f64,
    dp_lift: f64,
    // EQ
    hpf: Biquad,
    notch: Biquad,
    high: Biquad,
    // compander
    c_att: f64,
    c_rel: f64,
    c_env: f64,
    x_att: f64,
    x_rel: f64,
    x_env: f64,
    comp_gr_db: f64,
    makeup: f64,
    in_gain: f64,
    out_gain: f64,
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

impl Engine {
    pub fn new() -> Self {
        Self {
            sr: 48000.0,
            s: Settings::default(),
            mods: [0, 1, 2, 3],
            ds_band: ThirdOrder::default(),
            ds_out: ThirdOrder::default(),
            ds_out_high: ThirdOrder::default(),
            ds_delay: Delay::default(),
            ds_att: 0.0, ds_rel: 0.0, ds_eb: 0.0, ds_ef: 0.0, ds_gr_db: 0.0,
            dp_band: ThirdOrder::default(),
            dp_detect: ThirdOrder::default(),
            dp_out_low: ThirdOrder::default(),
            dp_delay: Delay::default(),
            dp_att: 0.0, dp_rel: 0.0, dp_eb: 0.0, dp_ef: 0.0, dp_gr_db: 0.0, dp_lift: 1.0,
            hpf: Biquad::new(), notch: Biquad::new(), high: Biquad::new(),
            c_att: 0.0, c_rel: 0.0, c_env: 0.0, x_att: 0.0, x_rel: 0.0, x_env: 0.0, comp_gr_db: 0.0, makeup: 1.0,
            in_gain: 1.0, out_gain: 1.0,
        }
    }

    pub fn prepare(&mut self, sample_rate: f64) {
        self.sr = sample_rate;
        let keep = self.s;
        self.s = Settings::default();
        self.s.ds_hz = -1.0; // force a full design
        self.set(&keep);
        self.reset();
    }

    pub fn reset(&mut self) {
        self.ds_band.reset();
        self.ds_out.reset();
        self.ds_out_high.reset();
        self.dp_out_low.reset();
        self.dp_band.reset();
        self.dp_detect.reset();
        self.ds_delay.reset();
        self.dp_delay.reset();
        self.hpf.reset();
        self.notch.reset();
        self.high.reset();
        self.ds_eb = 0.0;
        self.ds_ef = 0.0;
        self.dp_eb = 0.0;
        self.dp_ef = 0.0;
        self.c_env = 0.0;
        self.x_env = 0.0;
        self.ds_gr_db = 0.0;
        self.dp_gr_db = 0.0;
        self.comp_gr_db = 0.0;
    }

    pub fn set(&mut self, n: &Settings) {
        if *n == self.s {
            return;
        }
        let design = n.ds_hz != self.s.ds_hz || n.dp_hz != self.s.dp_hz || n.hpf_hz != self.s.hpf_hz
            || n.notch_hz != self.s.notch_hz || n.notch_db != self.s.notch_db || n.high_hz != self.s.high_hz
            || n.high_db != self.s.high_db;
        let delays = n.ds_lookahead != self.s.ds_lookahead || n.dp_lookahead != self.s.dp_lookahead;
        self.s = *n;
        self.mods = order(self.s.order);
        if design {
            self.ds_band.design(self.sr, self.s.ds_hz, true);
            self.ds_out.design(self.sr, self.s.ds_hz, false);
            self.ds_out_high.design(self.sr, self.s.ds_hz, true);
            let (k, lift_db) = de_ploser_detector(self.s.dp_hz);
            self.dp_detect.design(self.sr, self.s.dp_hz * k, false);
            self.dp_lift = db_to_gain(lift_db);
            self.dp_band.design(self.sr, self.s.dp_hz, true);
            self.dp_out_low.design(self.sr, self.s.dp_hz, false);
            self.hpf.filter(self.sr, 1, self.s.hpf_hz, 1.0);
            matched_peak(&mut self.notch, self.sr, self.s.notch_hz, notch_q(self.s.notch_db), self.s.notch_db);
            matched_peak(&mut self.high, self.sr, self.s.high_hz, high_q(self.s.high_db), self.s.high_db);
        }
        if delays || self.ds_delay.len == 0 {
            self.ds_delay.len = if self.s.ds_lookahead { ((self.sr * 0.001).round() as usize).min(2047) } else { 0 };
            self.dp_delay.len = if self.s.dp_lookahead { ((self.sr * 0.010).round() as usize).min(2047) } else { 0 };
            self.ds_delay.reset();
            self.dp_delay.reset();
        }
        self.ds_att = coef(1.5, self.sr);
        self.ds_rel = coef(40.0, self.sr);
        self.dp_att = coef(3.0, self.sr);
        self.dp_rel = coef(40.0, self.sr);
        self.c_att = coef(self.s.attack_ms, self.sr);
        self.c_rel = coef(self.s.release_ms, self.sr);
        self.x_att = coef(0.1, self.sr);
        self.x_rel = coef(25.0, self.sr);
        self.makeup = db_to_gain(self.s.makeup_db);
        self.in_gain = db_to_gain(self.s.input_db);
        self.out_gain = db_to_gain(self.s.output_db);
    }

    pub fn latency_samples(&self) -> i32 {
        (self.ds_delay.len + self.dp_delay.len) as i32
    }

    pub fn comp_reduction_db(&self) -> f32 { self.comp_gr_db as f32 }
    pub fn de_ess_reduction_db(&self) -> f32 { self.ds_gr_db as f32 }
    pub fn de_plos_reduction_db(&self) -> f32 { self.dp_gr_db as f32 }

    fn de_ess(&mut self, a: &mut f32, b: &mut f32) {
        let ba = self.ds_band.process(*a, 0);
        let bb = self.ds_band.process(*b, 1);
        let vb = (ba.abs().max(bb.abs())) as f64;
        let vf = (*a).abs().max((*b).abs()) as f64;
        self.ds_eb += (if vb > self.ds_eb { self.ds_att } else { self.ds_rel }) * (vb - self.ds_eb);
        self.ds_ef += (if vf > self.ds_ef { self.ds_att } else { self.ds_rel }) * (vf - self.ds_ef);
        let rel = gain_to_db((self.ds_eb + 1e-20) / (self.ds_ef + 1e-20));
        self.ds_gr_db = (2.0 / 3.0) * (rel - self.s.ds_threshold_db).max(0.0);
        self.ds_delay.process(a, b);
        let la = self.ds_out.process(*a, 0);
        let lb = self.ds_out.process(*b, 1);
        let ha = self.ds_out_high.process(*a, 0);
        let hb = self.ds_out_high.process(*b, 1);
        if self.s.ds_listen {
            *a = ha;
            *b = hb;
            return;
        }
        let g = db_to_gain(-self.ds_gr_db) as f32;
        if self.s.ds_split {
            *a = la + g * ha;
            *b = lb + g * hb;
        } else {
            *a *= g;
            *b *= g;
        }
    }

    fn de_plos(&mut self, a: &mut f32, b: &mut f32) {
        let qa = self.dp_detect.process(*a, 0);
        let qb = self.dp_detect.process(*b, 1);
        let vb = (qa.abs().max(qb.abs()) as f64) * self.dp_lift;
        let vf = (*a).abs().max((*b).abs()) as f64;
        self.dp_eb += (if vb > self.dp_eb { self.dp_att } else { self.dp_rel }) * (vb - self.dp_eb);
        self.dp_ef += (if vf > self.dp_ef { self.dp_att } else { self.dp_rel }) * (vf - self.dp_ef);
        let rel = gain_to_db((self.dp_eb + 1e-20) / (self.dp_ef + 1e-20));
        self.dp_gr_db = 0.75 * (rel - self.s.dp_threshold_db).max(0.0);
        self.dp_delay.process(a, b);
        let ha = self.dp_band.process(*a, 0);
        let hb = self.dp_band.process(*b, 1);
        let la = self.dp_out_low.process(*a, 0);
        let lb = self.dp_out_low.process(*b, 1);
        if self.s.dp_listen {
            *a = la;
            *b = lb;
            return;
        }
        let g = db_to_gain(-self.dp_gr_db) as f32;
        if self.s.dp_split {
            *a = ha + g * la;
            *b = hb + g * lb;
        } else {
            *a *= g;
            *b *= g;
        }
    }

    fn equalise(&mut self, a: &mut f32, b: &mut f32) {
        if self.s.hpf_on {
            *a = self.hpf.process(*a, 0);
            *b = self.hpf.process(*b, 1);
        }
        if self.s.notch_on && self.s.notch_db != 0.0 {
            *a = self.notch.process(*a, 0);
            *b = self.notch.process(*b, 1);
        }
        if self.s.high_on && self.s.high_db != 0.0 {
            *a = self.high.process(*a, 0);
            *b = self.high.process(*b, 1);
        }
    }

    fn compand(&mut self, a: &mut f32, b: &mut f32) {
        // expander (fixed 1:6 below its threshold + 1.16 dB; its own fast detector)
        let vx = (*a).abs().max((*b).abs()) as f64;
        self.x_env += (if vx > self.x_env { self.x_att } else { self.x_rel }) * (vx - self.x_env);
        let mut g_db = 0.0;
        if self.s.exp_threshold_db > -95.99 {
            let o = gain_to_db(self.x_env + 1e-20) - (self.s.exp_threshold_db + 1.16);
            if o < 0.0 {
                g_db = (5.0 * o).max(-200.0);
            }
        }
        let ge = db_to_gain(g_db) as f32;
        *a *= ge;
        *b *= ge;
        // compressor
        let v = (*a).abs().max((*b).abs()) as f64;
        self.c_env += (if v > self.c_env { self.c_att } else { self.c_rel }) * (v - self.c_env);
        let o = gain_to_db(self.c_env + 1e-20) - self.s.comp_threshold_db;
        let k = 1.0 / self.s.ratio.max(1.0) - 1.0;
        let mut gr = 0.0;
        if self.s.soft_knee {
            const W: f64 = 11.75;
            if 2.0 * o > W {
                gr = o * k;
            } else if 2.0 * o >= -W {
                gr = k * (o + W / 2.0) * (o + W / 2.0) / (2.0 * W);
            }
        } else if o > 0.0 {
            gr = o * k;
        }
        self.comp_gr_db = -gr;
        let g = (db_to_gain(gr) * self.makeup) as f32;
        *a *= g;
        *b *= g;
        if self.s.drive {
            let clip = |u: f32| {
                if u >= 2.0 { 2.0 } else if u <= -2.0 { -2.0 } else { 1.5 * u - u * u * u * 0.125 }
            };
            *a = clip(*a);
            *b = clip(*b);
        }
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize) {
        for i in 0..n {
            let mut a = left[i] * self.in_gain as f32;
            let mut b = right[i] * self.in_gain as f32;
            for m in self.mods {
                match m as usize {
                    DE_ESSER => {
                        if self.s.ds_on {
                            self.de_ess(&mut a, &mut b);
                        } else {
                            self.ds_gr_db = 0.0;
                            self.ds_delay.process(&mut a, &mut b);
                        }
                    }
                    DE_PLOSER => {
                        if self.s.dp_on {
                            self.de_plos(&mut a, &mut b);
                        } else {
                            self.dp_gr_db = 0.0;
                            self.dp_delay.process(&mut a, &mut b);
                        }
                    }
                    EQ => {
                        if self.s.eq_on {
                            self.equalise(&mut a, &mut b);
                        }
                    }
                    _ => {
                        if self.s.comp_on {
                            self.compand(&mut a, &mut b);
                        } else {
                            self.comp_gr_db = 0.0;
                        }
                    }
                }
            }
            left[i] = a * self.out_gain as f32;
            right[i] = b * self.out_gain as f32;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f64, b: f64, e: f64) -> bool {
        (a - b).abs() <= e
    }

    #[test]
    fn laws_and_inverses_round_trip() {
        for v in [0.0f32, 0.25, 0.5, 0.75, 1.0] {
            assert!(approx(ds_freq_value(ds_freq_hz(v)) as f64, v as f64, 1e-5));
            assert!(approx(dp_freq_value(dp_freq_hz(v)) as f64, v as f64, 1e-5));
            assert!(approx(threshold_value(threshold_db(v)) as f64, v as f64, 1e-5));
            assert!(approx(hpf_value(hpf_hz(v)) as f64, v as f64, 1e-5));
            assert!(approx(notch_value(notch_hz(v)) as f64, v as f64, 1e-5));
            assert!(approx(notch_gain_value(notch_gain_db(v)) as f64, v as f64, 1e-5));
            assert!(approx(high_value(high_hz(v)) as f64, v as f64, 1e-5));
            assert!(approx(high_gain_value(high_gain_db(v)) as f64, v as f64, 1e-5));
            assert!(approx(exp_threshold_value(exp_threshold_db(v)) as f64, v as f64, 1e-5));
            assert!(approx(attack_value(attack_ms(v)) as f64, v as f64, 1e-5));
            assert!(approx(release_value(release_ms(v)) as f64, v as f64, 1e-5));
            assert!(approx(ratio_value(ratio(v)) as f64, v as f64, 1e-5));
            assert!(approx(makeup_value(makeup_db(v)) as f64, v as f64, 1e-5));
            assert!(approx(gain_value(gain_db(v)) as f64, v as f64, 1e-5));
        }
        assert_eq!(order_of(0.0), 0);
        assert_eq!(order_of(1.0), 23);
    }

    #[test]
    fn order_permutations_are_lexicographic() {
        assert_eq!(order(0), [0, 1, 2, 3]);
        assert_eq!(order(1), [0, 1, 3, 2]);
        assert_eq!(order(23), [3, 2, 1, 0]);
        assert_eq!(order_name(0), "DsDpEqCo");
        assert_eq!(order_name(23), "CoEqDpDs");
    }

    #[test]
    fn matched_peak_hits_its_gain_at_the_centre() {
        let mut b = Biquad::new();
        matched_peak(&mut b, 48000.0, 1000.0, 1.0, 6.0);
        let w = 2.0 * PI * 1000.0 / 48000.0;
        let (cw, sw) = (w.cos(), w.sin());
        let (zr, zi) = ((2.0 * w).cos(), -(2.0 * w).sin());
        let nr = b.b0 + b.b1 * cw + b.b2 * zr;
        let ni = -b.b1 * sw + b.b2 * zi;
        let dr = 1.0 + b.a1 * cw + b.a2 * zr;
        let di = -b.a1 * sw + b.a2 * zi;
        let mag = ((nr * nr + ni * ni) / (dr * dr + di * di)).sqrt();
        assert!(approx(20.0 * mag.log10(), 6.0, 0.1), "mag = {mag}");
    }

    #[test]
    fn notch_q_table_matches_its_knots() {
        assert!(approx(notch_q(12.0), 9.407, 1e-9));
        assert!(approx(notch_q(-36.0), 8.477, 1e-9));
        assert!(approx(notch_q(0.0), 16.734, 1e-9));
        assert!(approx(high_q(0.0), 0.852, 1e-12));
    }

    #[test]
    fn engine_runs_every_order_and_setting_without_blowing_up() {
        for index in 0..24 {
            let mut e = Engine::new();
            e.prepare(48000.0);
            let s = Settings {
                order: index,
                ds_on: true,
                dp_on: true,
                eq_on: true,
                comp_on: true,
                ds_lookahead: true,
                dp_lookahead: true,
                notch_db: -12.0,
                high_db: 6.0,
                ..Settings::default()
            };
            e.set(&s);
            let n = 512;
            let mut l: Vec<f32> = (0..n).map(|i| (i as f32 * 0.07).sin() * 0.4).collect();
            let mut r: Vec<f32> = (0..n).map(|i| (i as f32 * 0.05).cos() * 0.4).collect();
            e.process(&mut l, &mut r, n);
            assert!(l.iter().chain(r.iter()).all(|v| v.is_finite()), "order {index}");
        }
    }

    #[test]
    fn lookahead_delays_the_audio() {
        let mut e = Engine::new();
        e.prepare(48000.0);
        let s = Settings { ds_lookahead: true, dp_lookahead: true, ..Settings::default() };
        e.set(&s);
        assert_eq!(e.latency_samples(), 48 + 480);
    }
}

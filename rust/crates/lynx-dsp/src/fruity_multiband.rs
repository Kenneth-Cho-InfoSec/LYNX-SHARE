//! Port of `src/core/FruityMultiband.{h,cpp}`: FL Studio's Fruity Multiband Compressor as a
//! LYNX mixer effect, an exact engine rebuilt from the plugin's behaviour
//! (docs/analise/REA_rodada56.md; clean-room, no Image-Line code).
//!
//! Three bands, each split from the input on its own (high: high-pass; mid: low-pass +
//! high-pass; low: low-pass), by 4th-order IIR filters or, in linear-phase mode, 105-tap
//! Kaiser-windowed FIR filters (52 frames of latency); each band has a peak compressor and a
//! make-up gain; the sum goes through an output gain and an optional soft limiter.
//!
//! The engine works in single precision throughout, one operation at a time; FL's float sine /
//! cosine (its runtime library's FMA path) and float power function are reproduced below.

use crate::effects::{Effect, EffectInfo, EffectParamInfo, EffectParams};
use std::any::Any;
use std::sync::OnceLock;

pub const CONTROLS: usize = 28;
pub const PARAMS: usize = CONTROLS;
pub const LINEAR_PHASE_LATENCY: i32 = 52;

//                                               0      1  2  3   4      5      6      7      8   9      10     11 12     13
pub const CONTROL_MIN: [i32; CONTROLS] = [
    0, 0, 0, 0, 20, 0, 0, 0, 1, 100, 0, 0, 20, 20, 0, 0, 0, 1, 100, 0, 0, 20, 0, 0, 0, 1, 100, 0,
];
pub const CONTROL_MAX: [i32; CONTROLS] = [
    65536, 1, 1, 2, 20000, 65536, 65536, 65536, 1000, 10000, 65536, 2, 20000, 20000, 65536, 65536, 65536, 1000, 10000, 65536, 2, 20000,
    65536, 65536, 65536, 1000, 10000, 65536,
];
// a new FL instance
pub const CONTROL_DEFAULT: [i32; CONTROLS] = [
    32768, 0, 0, 0, 17000, 21845, 45875, 32768, 100, 1000, 52429, 0, 17000, 6500, 21845, 48875, 32768, 100, 1000, 52429, 0, 6500, 21845,
    45875, 32768, 100, 1000, 52429,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct State {
    pub version: i32,
    pub c: [i32; CONTROLS],
}

impl Default for State {
    fn default() -> Self {
        Self { version: 0, c: CONTROL_DEFAULT }
    }
}

const TWO_PI: f32 = 6.2831854820251465;
const PI_F: f32 = 3.1415927410125732;
const E_F: f32 = 2.7182817459106445;
const SILENCE: f32 = 1.0000000116860974e-07;
const TAPS: usize = 105;
const CENTRE: usize = 52;

fn zero_exponent(x: f32) -> bool {
    (x.to_bits() & 0x7f800000) == 0
}
fn flushed(x: f32) -> f32 {
    if zero_exponent(x) { 0.0 } else { x }
}

// The runtime library's float sine and cosine on a CPU with FMA.
fn sin_poly(r: f64) -> f64 {
    let r2 = r * r;
    let mut p = r2.mul_add(2.7557319223985893e-06, -0.0001984126984126984);
    p = p.mul_add(r2, 0.008333333333333333);
    p = p.mul_add(r2, -0.16666666666666666);
    p.mul_add(r * r2, r)
}

fn cos_poly_tail(r2: f64) -> f64 {
    let mut b = r2.mul_add(-2.755731922398589e-07, 2.4801587301587298e-05);
    b = b.mul_add(r2, -0.0013888888888888887);
    b.mul_add(r2, 0.041666666666666664)
}

fn sine_f(x: f32) -> f32 {
    let xd = x as f64;
    let ax = xd.abs();
    if ax <= 0.78539816339744828 {
        if ax >= 0.0078125 {
            return sin_poly(xd) as f32;
        }
        if ax >= 0.0001220703125 {
            return (-(xd * xd * xd)).mul_add(0.16666666666666666, xd) as f32;
        }
        return x;
    }
    let n = ax.mul_add(0.6366197723675814, 0.5) as i32;
    let fnn = n as f64;
    let r = (-fnn).mul_add(1.5707963267341256, ax) - fnn * 6.077100506506192e-11;
    let mut y;
    if (n & 1) != 0 {
        let r2 = r * r;
        y = cos_poly_tail(r2).mul_add(r2 * r2, r2.mul_add(-0.5, 1.0));
    } else {
        y = sin_poly(r);
    }
    if (n & 3) >= 2 {
        y = -y;
    }
    if xd.is_sign_negative() {
        y = -y;
    }
    y as f32
}

fn cosine_f(x: f32) -> f32 {
    let xd = x as f64;
    let ax = xd.abs();
    if ax <= 0.78539816339744828 {
        if ax < 0.0078125 {
            return if ax < 0.0001220703125 { 1.0 } else { (-(xd * 0.5)).mul_add(xd, 1.0) as f32 };
        }
        let r2 = xd * xd;
        return cos_poly_tail(r2).mul_add(r2 * r2, 1.0 - r2 * 0.5) as f32;
    }
    let n = ax.mul_add(0.6366197723675814, 0.5) as i32;
    let fnn = n as f64;
    let r = (-fnn).mul_add(1.5707963267341256, ax) - fnn * 6.077100506506192e-11;
    let mut y;
    if (n & 1) != 0 {
        y = sin_poly(r);
    } else {
        let r2 = r * r;
        y = cos_poly_tail(r2).mul_add(r2 * r2, 1.0 - r2 * 0.5);
    }
    if (((n & 3) + 1) & 2) != 0 {
        y = -y;
    }
    y as f32
}

struct PowTables {
    ln: [f64; 257],
    inv: [f64; 257],
    exp2: [f64; 64],
}

fn pow_tables() -> &'static PowTables {
    static T: OnceLock<PowTables> = OnceLock::new();
    T.get_or_init(|| {
        let mut t = PowTables { ln: [0.0; 257], inv: [0.0; 257], exp2: [0.0; 64] };
        for j in 0..257 {
            let f = 1.0 + j as f64 / 256.0;
            t.inv[j] = 2.0 / f;
            t.ln[j] = f.ln();
        }
        for i in 0..64 {
            t.exp2[i] = (i as f64 / 64.0).exp2();
        }
        t
    })
}

// The engine's float power, as its runtime library computes it on a CPU with FMA.
fn pow_f(b: f32, e: f32) -> f32 {
    let t = pow_tables();
    if e == 0.0 {
        return 1.0;
    }
    if e == 1.0 {
        return b;
    }
    let x = b as f64;
    let y = e as f64;
    if !(b > 0.0) || b.is_infinite() || (x - 1.0).abs() < 0.0625 {
        let r = x.powf(y) as f32;
        return if r.abs() < 1.17549435e-38 { 0.0 } else { r };
    }
    let bits = x.to_bits();
    let mant = bits & 0xfffffffffffff;
    let exponent = (bits >> 52) as i32;
    let j = ((mant >> 44) + ((mant >> 43) & 1)) as usize; // nearest 1/256
    let f = f64::from_bits((0x3fe00u64 | j as u64) << 44);
    let m = f64::from_bits(mant | 0x3fe0000000000000);
    let r = (f - m) * t.inv[j];
    let rq = r * (0.3333333333333333f64.mul_add(r, 0.5).mul_add(r, 1.0));
    let lnx = ((exponent - 1023) as f64 * 0.6931471805599453 + t.ln[j]) - rq;
    let tt = y * lnx;
    if tt > 88.72283935546875 {
        return f32::INFINITY;
    }
    if tt <= -103.2789306640625 {
        return 0.0;
    }
    let nn = (tt * 92.33248261689366).round_ties_even();
    let rr = (-nn).mul_add(0.010830424696249145, tt);
    let p = rr * (0.16666666666666666f64.mul_add(rr, 0.5).mul_add(rr, 1.0));
    let n = nn as i32;
    let tab = t.exp2[(n & 63) as usize];
    let mut res = p.mul_add(tab, tab);
    let rb = res.to_bits().wrapping_add(((n >> 6) as i64 as u64) << 52);
    res = f64::from_bits(rb);
    let out = res as f32;
    if out.abs() < 1.17549435e-38 { 0.0 } else { out }
}

/// 19 981^√u + 19 Hz: every crossover control
fn crossover(u: f32) -> f32 {
    pow_f(19981.0, u.sqrt()) + 19.0
}

// --- 105-tap Kaiser window (β ≈ 5.1023), shared by every FIR ---

fn bessel_i0(x: f32) -> f32 {
    let half = x * 0.5;
    let mut sum = 0.0f32;
    for k in 1..16 {
        let mut fact = 1.0f32;
        for j in (1..=k).rev() {
            fact *= j as f32;
        }
        sum = sum + pow_f(pow_f(half, k as f32) / fact, 2.0);
    }
    sum + 1.0
}

fn kaiser() -> &'static [f32; TAPS] {
    static W: OnceLock<[f32; TAPS]> = OnceLock::new();
    W.get_or_init(|| {
        const BETA: f32 = 5.102260112762451;
        let mut t = [0.0f32; TAPS];
        for j in 0..=CENTRE {
            let n = CENTRE - j;
            let q = pow_f(n as f32 * 2.0 / 104.0, 2.0);
            let s = (1.0 - q).max(0.0).sqrt();
            t[j] = bessel_i0(s * BETA) / bessel_i0(BETA);
            t[TAPS - 1 - j] = t[j];
        }
        t
    })
}

// --- FIR design: ideal pieces of the magnitude response summed tap by tap ---

#[derive(Clone, Copy)]
struct Point {
    x: f32,
    y: f32,
}

type Taps = [f32; TAPS];

// adds an ideal low-pass of gain p.y up to p.x
fn add_low_pass(h: &mut Taps, p: Point, rate: f32) {
    let inv = 1.0 / rate;
    let w = p.x * TWO_PI * inv;
    for k in 0..TAPS {
        let mut v = (p.y + p.y) * p.x * inv;
        if k != CENTRE {
            let a = (k as i32 - CENTRE as i32) as f32 * w;
            v = sine_f(a) / a * v;
        }
        h[k] = v + h[k];
    }
}

// adds an ideal high-pass of gain p.y from p.x
fn add_high_pass(h: &mut Taps, p: Point, rate: f32) {
    let inv = 1.0 / rate;
    let w = p.x * TWO_PI;
    for k in 0..TAPS {
        let c = (p.x + p.x) * inv;
        let v;
        if k == CENTRE {
            v = 1.0 - c;
        } else {
            let n = (k as i32 - CENTRE as i32) as f32;
            let a = w * inv * n;
            let b = n * PI_F;
            v = sine_f(b) / b - sine_f(a) / a * c;
        }
        h[k] = p.y * v + h[k];
    }
}

// impulse response of a gain a + b·ω over 0…x (ω in rad/s)
fn ramp(out: &mut Taps, a: f32, b: f32, x: f32, rate: f32) {
    let w = x * TWO_PI;
    let rt = rate * TWO_PI;
    let inv = 1.0 / rate;
    let a2 = (a + a) * w / rt;
    let wn = w * inv;
    for k in 0..TAPS {
        let v;
        if k == CENTRE {
            v = w * b * w / rt + a2;
        } else {
            let n = (k as i32 - CENTRE as i32) as f32;
            let b2 = b + b;
            let arg = n * wn;
            let mut vv = sine_f(arg) / arg * (b2 * w * w / rt + a2);
            let den = rt * inv * inv * n * n;
            vv = vv - (1.0 - cosine_f(arg)) * (b2 / den);
            out[k] = vv;
            continue;
        }
        out[k] = v;
    }
}

// adds a linear transition between two points of the response
fn add_segment(h: &mut Taps, pa: Point, pb: Point, rate: f32) {
    let (lo, hi) = if pb.x > pa.x { (pa, pb) } else { (pb, pa) };
    let l2 = lo.x * TWO_PI;
    let h2 = hi.x * TWO_PI;
    let dy = lo.y - hi.y;
    let d = l2 - h2;
    let slope = dy / d;
    let intercept = lo.y - dy * l2 / d;
    let mut r1 = [0.0f32; TAPS];
    let mut r2 = [0.0f32; TAPS];
    ramp(&mut r1, intercept, slope, lo.x, rate);
    ramp(&mut r2, intercept, slope, hi.x, rate);
    for k in 0..TAPS {
        h[k] = (r2[k] - r1[k]) + h[k];
    }
}

fn apply_window(h: &mut Taps) {
    let w = kaiser();
    for k in 0..TAPS {
        h[k] = flushed(w[k] * h[k]);
    }
}

// transition band ±17 % around the crossover, the upper edge kept below Nyquist
fn upper_edge(f: f32, rate: f32) -> f32 {
    let half = rate * 0.5;
    let e = f * 1.17;
    if e > half { half - 1.0 } else { e }
}

fn design_low_pass(h: &mut Taps, f: f32, rate: f32) {
    h.fill(0.0);
    let a = Point { x: f * 0.83, y: 1.0 };
    let b = Point { x: upper_edge(f, rate), y: 0.0 };
    add_low_pass(h, a, rate);
    add_segment(h, a, b, rate);
    apply_window(h);
}

fn design_high_pass(h: &mut Taps, f: f32, rate: f32) {
    h.fill(0.0);
    let a = Point { x: f * 0.83, y: 0.0 };
    let b = Point { x: upper_edge(f, rate), y: 1.0 };
    add_segment(h, a, b, rate);
    add_high_pass(h, b, rate);
    apply_window(h);
}

// band-pass between `lower` and `upper`; overlapping transitions meet at their crossing point,
// and a lower edge entirely above the upper one leaves the filter silent
fn design_band_pass(h: &mut Taps, upper: f32, lower: f32, rate: f32) {
    h.fill(0.0);
    let b17 = upper_edge(lower, rate);
    let b83 = lower * 0.83;
    let a83 = upper * 0.83;
    let a17 = upper_edge(upper, rate);
    if b83 > a17 {
        return;
    }
    let low_start = Point { x: b83, y: 0.0 };
    let low_end = Point { x: b17, y: 1.0 };
    let high_start = Point { x: a83, y: 1.0 };
    let high_end = Point { x: a17, y: 0.0 };
    if a83 > b17 {
        add_segment(h, low_start, low_end, rate);
        add_segment(h, low_end, high_start, rate);
        add_segment(h, high_start, high_end, rate);
    } else {
        let d1 = b17 - b83;
        let d2 = a83 - a17;
        let x = (b83 / d1 - a17 / d2) / (1.0 / d1 - 1.0 / d2);
        let cross = Point { x, y: (x - b83) * (1.0 / d1) };
        add_segment(h, low_start, cross, rate);
        add_segment(h, cross, high_end, rate);
    }
    apply_window(h);
}

#[derive(Clone, Copy)]
struct Fir {
    h: Taps,
    s: [[f32; TAPS]; 2],
}

impl Default for Fir {
    fn default() -> Self {
        Self { h: [0.0; TAPS], s: [[0.0; TAPS]; 2] }
    }
}

impl Fir {
    fn reset(&mut self) {
        for c in &mut self.s {
            c.fill(0.0);
        }
    }
    fn active(&self) -> bool {
        for c in &self.s {
            for v in c {
                if *v > SILENCE || *v < -SILENCE {
                    return true;
                }
            }
        }
        false
    }
    // transposed direct form, one channel
    fn run(&mut self, input: &[f32], out: &mut [f32], n: usize, ch: usize) {
        let st = &mut self.s[ch];
        for i in 0..n {
            let x = input[i];
            out[i] = x * self.h[0] + st[0];
            for k in 1..TAPS {
                st[k - 1] = x * self.h[k] + st[k];
            }
        }
    }
}

// --- 4th-order Butterworth low/high-pass: two biquads (Q 0.541, 1.307) ---

#[derive(Clone, Copy, Default)]
struct IirCh {
    x1: f32,
    x2: f32,
    y1: f32,
    y2: f32,
    u1: f32,
    u2: f32,
    v1: f32,
    v2: f32,
}

#[derive(Clone, Copy)]
struct Iir {
    high_pass: bool,
    rate: f32,
    freq: f32,
    c1: [f32; 5],
    c2: [f32; 5],
    ch: [IirCh; 2],
}

impl Default for Iir {
    fn default() -> Self {
        Self { high_pass: false, rate: 44100.0, freq: 200.0, c1: [0.0; 5], c2: [0.0; 5], ch: [IirCh::default(); 2] }
    }
}

impl Iir {
    fn design(&mut self) {
        let w = self.freq * TWO_PI / self.rate;
        let c = cosine_f(w);
        let s = sine_f(w);
        let alpha1 = s / 1.0820000171661377;
        let alpha2 = s / 2.614000082015991;
        let a01 = alpha1 + 1.0;
        let a02 = alpha2 + 1.0;
        let m2c = c * -2.0;
        if self.high_pass {
            let k = c + 1.0;
            let half = k * 0.5;
            let neg = -k;
            self.c1 = [half / a01, neg / a01, half / a01, m2c / a01, (1.0 - alpha1) / a01];
            self.c2 = [half / a02, neg / a02, half / a02, m2c / a02, (1.0 - alpha2) / a02];
        } else {
            let k = 1.0 - c;
            let half = k * 0.5;
            self.c1 = [half / a01, k / a01, half / a01, m2c / a01, (1.0 - alpha1) / a01];
            self.c2 = [half / a02, k / a02, half / a02, m2c / a02, (1.0 - alpha2) / a02];
        }
    }

    fn reset(&mut self) {
        self.ch = [IirCh::default(); 2];
    }

    fn active(&self) -> bool {
        for c in &self.ch {
            for v in [c.x1, c.x2, c.u1, c.u2, c.y1, c.y2, c.v1, c.v2] {
                if v > SILENCE || v < -SILENCE {
                    return true;
                }
            }
        }
        false
    }

    // both sections sample by sample, on local copies of the states and coefficients
    fn run(&mut self, input: &[f32], out: &mut [f32], n: usize, chan: usize) {
        let mut s = self.ch[chan];
        let k = self.c1;
        let q = self.c2;
        for i in 0..n {
            let x = flushed(input[i]);
            let mut y = s.x1 * k[1] + x * k[0];
            y = y + s.x2 * k[2];
            y = y - s.y1 * k[3];
            y = flushed(y - s.y2 * k[4]);
            s.x2 = s.x1;
            s.y2 = s.y1;
            s.x1 = x;
            s.y1 = y;
            let u = flushed(y);
            let mut v = s.u1 * q[1] + u * q[0];
            v = v + s.u2 * q[2];
            v = v - q[3] * s.v1;
            v = flushed(v - s.v2 * q[4]);
            s.u2 = s.u1;
            s.v2 = s.v1;
            s.u1 = u;
            s.v1 = v;
            out[i] = v;
        }
        self.ch[chan] = s;
    }

    // in place (the C++ runs the second section on its own output)
    fn run_io(&mut self, io: &mut [f32], n: usize, chan: usize) {
        let mut s = self.ch[chan];
        let k = self.c1;
        let q = self.c2;
        for i in 0..n {
            let x = flushed(io[i]);
            let mut y = s.x1 * k[1] + x * k[0];
            y = y + s.x2 * k[2];
            y = y - s.y1 * k[3];
            y = flushed(y - s.y2 * k[4]);
            s.x2 = s.x1;
            s.y2 = s.y1;
            s.x1 = x;
            s.y1 = y;
            let u = flushed(y);
            let mut v = s.u1 * q[1] + u * q[0];
            v = v + s.u2 * q[2];
            v = v - q[3] * s.v1;
            v = flushed(v - s.v2 * q[4]);
            s.u2 = s.u1;
            s.v2 = s.v1;
            s.u1 = u;
            s.v1 = v;
            io[i] = v;
        }
        self.ch[chan] = s;
    }
}

// --- detector: peak hold with exponential release, one-pole smoothing, knee curve ---

#[derive(Clone, Copy)]
struct Detector {
    rate: f32,
    threshold: f32,
    ratio: f32,
    release: f32,
    knee: f32,
    smoothing: f32,
    lo: f32,
    hi: f32,
    qa: f32,
    qb: f32,
    qc: f32,
    b: f32,
    a: f32,
    hold: f32,
    env: f32,
    lp_in: f32,
    lp_out: f32,
    count: u32,
}

impl Default for Detector {
    fn default() -> Self {
        Self {
            rate: 44100.0,
            threshold: 0.0,
            ratio: 0.0,
            release: 0.01,
            knee: 0.005,
            smoothing: 0.0,
            lo: 0.0,
            hi: 0.0,
            qa: 0.0,
            qb: 0.0,
            qc: 0.0,
            b: 0.0,
            a: 0.0,
            hold: 0.0,
            env: 0.0,
            lp_in: 0.0,
            lp_out: 0.0,
            count: 0,
        }
    }
}

impl Detector {
    fn set_knee_curve(&mut self) {
        self.lo = self.threshold * self.knee - 0.004999999888241291;
        self.hi = (self.threshold + self.threshold) - self.lo;
        self.qa = 1.0 / ((self.lo - self.threshold) * 4.0);
        self.qb = self.hi * -2.0 * self.qa;
        self.qc = self.qa * self.hi * self.hi + self.threshold;
    }

    fn set_smoothing(&mut self, u: f32) {
        let uf = u * 0.1;
        self.smoothing = (1.0 / (uf as f64 + 5.882352941176471e-05)) as f32;
        let inv = 1.0 / self.rate;
        let t = (self.smoothing * TWO_PI * inv * 0.5) as f64;
        let t = t.tan();
        let k = (t * (2.0 / inv) as f64) as f32 * PI_F;
        let w = self.rate * TWO_PI;
        self.b = k / (k + w);
        self.a = (w - k) / (k + w);
    }

    fn set_threshold(&mut self, u: f32) {
        self.threshold = pow_f(1000.0, u) * 0.0010000000474974513;
        self.set_knee_curve();
    }
    fn set_ratio(&mut self, u: f32) {
        self.ratio = u;
        self.set_knee_curve();
    }
    fn set_release(&mut self, u: f32) {
        self.release = u * 0.9900000095367432 + 0.009999999776482582;
        self.set_knee_curve();
    }
    fn set_knee(&mut self, u: f32) {
        self.knee = u * u * 0.9950000047683716 + 0.004999999888241291;
        self.set_knee_curve();
    }

    fn reset(&mut self) {
        self.lp_in = 0.0;
        self.lp_out = 0.0;
        self.count = 0;
        self.env = 0.0;
        self.hold = 0.0;
    }

    fn smooth(&mut self, x: f32) -> f32 {
        let x = flushed(x);
        let y = flushed((x + self.lp_in) * self.b + self.a * self.lp_out);
        self.lp_in = x;
        self.lp_out = y;
        y
    }

    fn curve(&self, x: f32) -> f32 {
        if self.lo > x {
            return 0.0;
        }
        if self.hi >= x {
            return x - ((x * self.qa * x + x * self.qb) + self.qc);
        }
        x - self.threshold
    }

    fn gain_for(&self, level: f32) -> f32 {
        let over = self.curve(level);
        self.threshold / (over * self.ratio + self.threshold)
    }

    // band compressors: release from the held peak
    fn peak(&mut self, x: f32) -> f32 {
        if x > self.env {
            self.env = x;
            self.hold = x;
            self.count = 0;
            return x;
        }
        let t = self.count as f32;
        if self.rate * 10.0 >= t {
            self.env = pow_f(E_F, -(t / self.rate) / self.release) * self.hold;
            self.count += 1;
        }
        self.env
    }

    // the output limiter: release time scaled by a factor that shrinks after loud attacks
    fn limiter_peak(&mut self, x: f32, factor: &mut f32) -> f32 {
        if x > self.env {
            self.count = 0;
            self.env = x;
            self.hold = x;
            if 1.0 > *factor {
                *factor = 1.0;
            } else {
                *factor = 1.0 - (x - 1.0) * 0.4000000059604645;
                if 0.009999999776482582 > *factor {
                    *factor = 0.009999999776482582;
                }
            }
            return x;
        }
        let t = self.count as f32;
        if self.rate * 10.0 >= t {
            self.env = pow_f(E_F, -(t / self.rate) / (*factor * self.release)) * self.hold;
            self.count += 1;
        }
        self.env
    }
}

// --- a band: crossover filter(s), compressor, gain ---

#[derive(Clone, Copy, PartialEq, Eq)]
enum BandKind {
    High,
    Mid,
    Low,
}

struct Band {
    kind: BandKind,
    iir_mode: bool,
    compress: bool,
    gain: f32,
    low_pass: Iir,
    high_pass: Iir,
    fir: Fir,
    upper: f32,
    lower: f32,
    det: Detector,
    l: Vec<f32>,
    r: Vec<f32>,
    metering: bool,
    peak_l: f32,
    peak_r: f32,
    min_gain: f32,
}

impl Band {
    fn new(kind: BandKind, max_block: usize) -> Self {
        Self {
            kind,
            iir_mode: true,
            compress: true,
            gain: 1.0,
            low_pass: Iir::default(),
            high_pass: Iir::default(),
            fir: Fir::default(),
            upper: 0.0,
            lower: 0.0,
            det: Detector::default(),
            l: vec![0.0; max_block],
            r: vec![0.0; max_block],
            metering: false,
            peak_l: 0.0,
            peak_r: 0.0,
            min_gain: 1.0,
        }
    }

    fn redesign_fir(&mut self, rate: f32) {
        match self.kind {
            BandKind::Low => design_low_pass(&mut self.fir.h, self.low_pass.freq, rate),
            BandKind::High => design_high_pass(&mut self.fir.h, self.high_pass.freq, rate),
            BandKind::Mid => design_band_pass(&mut self.fir.h, self.upper, self.lower, rate),
        }
    }

    fn reset(&mut self) {
        self.low_pass.reset();
        self.high_pass.reset();
        self.fir.reset();
        self.det.reset();
    }

    fn active(&self) -> bool {
        match self.kind {
            BandKind::Low => self.low_pass.active() || self.fir.active(),
            BandKind::High => self.high_pass.active() || self.fir.active(),
            BandKind::Mid => self.low_pass.active() || self.high_pass.active() || self.fir.active(),
        }
    }

    fn run(&mut self, in_l: &[f32], in_r: &[f32], n: usize) {
        for c in 0..2 {
            let input = if c == 0 { in_l } else { in_r };
            let out = if c == 0 { &mut self.l } else { &mut self.r };
            if !self.iir_mode {
                self.fir.run(input, out, n, c);
            } else {
                match self.kind {
                    BandKind::Low => self.low_pass.run(input, out, n, c),
                    BandKind::High => self.high_pass.run(input, out, n, c),
                    BandKind::Mid => {
                        self.low_pass.run(input, out, n, c);
                        self.high_pass.run_io(out, n, c);
                    }
                }
            }
        }
        if self.metering {
            self.peak_l = 0.0;
            self.peak_r = 0.0;
            self.min_gain = 1.0;
            for i in 0..n {
                self.peak_l = self.peak_l.max(self.l[i].abs());
                self.peak_r = self.peak_r.max(self.r[i].abs());
            }
        }
        if self.compress {
            let mut d = self.det;
            let mut mg = self.min_gain;
            for i in 0..n {
                let al = self.l[i].abs();
                let ar = self.r[i].abs();
                let peak = d.peak(if al > ar { al } else { ar });
                let smoothed = d.smooth(peak);
                let g = d.gain_for(smoothed);
                self.l[i] = g * self.l[i];
                self.r[i] = g * self.r[i];
                if self.metering && g < mg {
                    mg = g;
                }
            }
            self.det = d;
            self.min_gain = mg;
        } else {
            self.det.reset();
        }
        for i in 0..n {
            self.l[i] = self.l[i] * self.gain;
            self.r[i] = self.r[i] * self.gain;
        }
    }
}

// --- the whole engine ---

pub const MAX_BLOCK: usize = 512;

struct Engine {
    bands: [Band; 3], // high, mid, low
    limiter: [Detector; 2],
    limiter_factor: f32,
    enable: [f32; 3],
    master: f32,
    rate: f32,
    limiter_on: bool,
    configured: bool,
    raw: [i32; CONTROLS],
}

impl Engine {
    fn new() -> Self {
        let mut e = Self {
            bands: [Band::new(BandKind::High, MAX_BLOCK), Band::new(BandKind::Mid, MAX_BLOCK), Band::new(BandKind::Low, MAX_BLOCK)],
            limiter: [Detector::default(); 2],
            limiter_factor: 1.0,
            enable: [1.0; 3],
            master: 1.0,
            rate: 44100.0,
            limiter_on: false,
            configured: false,
            raw: CONTROL_DEFAULT,
        };
        e.bands[0].kind = BandKind::High;
        e.bands[0].high_pass.high_pass = true;
        e.bands[1].kind = BandKind::Mid;
        e.bands[1].high_pass.high_pass = true;
        e.bands[2].kind = BandKind::Low;
        // the output limiter's fixed detector settings
        for d in &mut e.limiter {
            d.set_threshold(0.9800000190734863);
            d.set_ratio(0.75);
            d.set_release(0.004999999888241291);
            d.set_knee(0.8999999761581421);
        }
        e
    }

    // FL's set-up: the controls, then the sample rate (which re-applies every parameter and clears every state)
    fn setup(&mut self, c: &[i32; CONTROLS], sample_rate: i32) {
        self.rate = sample_rate as f32;
        for b in &mut self.bands {
            b.low_pass.rate = self.rate;
            b.high_pass.rate = self.rate;
            b.det.rate = self.rate;
        }
        for d in &mut self.limiter {
            d.rate = self.rate;
            d.set_smoothing(2.9999999242136255e-05);
        }
        self.raw = *c;
        for i in 0..CONTROLS {
            self.apply(i, false);
        }
        for b in &mut self.bands {
            b.redesign_fir(self.rate);
        }
        self.reset();
        self.configured = true;
    }

    fn set_controls(&mut self, c: &[i32; CONTROLS]) {
        for i in 0..CONTROLS {
            if c[i] != self.raw[i] {
                self.raw[i] = c[i];
                self.apply(i, true);
            }
        }
    }

    fn reset(&mut self) {
        for b in &mut self.bands {
            b.reset();
        }
        for d in &mut self.limiter {
            d.reset();
        }
    }

    fn is_configured(&self) -> bool {
        self.configured
    }
    fn linear_phase(&self) -> bool {
        !self.bands[0].iir_mode
    }

    fn set_metering(&mut self, on: bool) {
        for b in &mut self.bands {
            b.metering = on;
            b.peak_l = 0.0;
            b.peak_r = 0.0;
            b.min_gain = 1.0;
        }
    }

    fn band_meter(&self, band: i32, what: i32) -> f32 {
        let b = &self.bands[(2 - band.clamp(0, 2)) as usize];
        match what {
            0 => b.peak_l,
            1 => b.peak_r,
            _ => b.min_gain,
        }
    }

    // one FL block (≤ MAX_BLOCK), separate channels, in place
    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize) {
        let mut signal = false;
        for i in 0..n {
            if left[i] > SILENCE || left[i] < -SILENCE || right[i] > SILENCE || right[i] < -SILENCE {
                signal = true;
                break;
            }
        }
        if !signal {
            for b in &self.bands {
                signal = signal || b.active();
            }
        }
        if !signal {
            // the plugin clears its states and passes the block through untouched
            self.reset();
            for b in &mut self.bands {
                b.peak_l = 0.0;
                b.peak_r = 0.0;
                b.min_gain = 1.0;
            }
            return;
        }
        for b in &mut self.bands {
            b.run(left, right, n);
        }
        {
            let hb = &self.bands[0];
            let mb = &self.bands[1];
            let lb = &self.bands[2];
            for i in 0..n {
                left[i] = (mb.l[i] * self.enable[1] + lb.l[i] * self.enable[2] + hb.l[i] * self.enable[0]) * self.master;
                right[i] = (lb.r[i] * self.enable[2] + mb.r[i] * self.enable[1] + hb.r[i] * self.enable[0]) * self.master;
            }
        }
        if self.limiter_on {
            let mut dl = self.limiter[0];
            let mut dr = self.limiter[1];
            let mut factor = self.limiter_factor;
            for i in 0..n {
                let gl = gain_of(&mut dl, left[i], &mut factor);
                let yl = gl * left[i];
                let gr = gain_of(&mut dr, right[i], &mut factor);
                let yr = gr * right[i];
                left[i] = Self::soft_clip(yl) * 0.9999899864196777;
                right[i] = Self::soft_clip(yr) * 0.9999899864196777;
            }
            self.limiter[0] = dl;
            self.limiter[1] = dr;
            self.limiter_factor = factor;
        }
    }

    fn u(&self, i: usize) -> f32 {
        let mn = CONTROL_MIN[i];
        let mx = CONTROL_MAX[i];
        ((self.raw[i] - mn) as f64 / (mx - mn) as f64) as f32
    }

    fn soft_clip(y: f32) -> f32 {
        let knee = 0.9980000257492065f32;
        let width = 0.0029999613761901855f32;
        let top = 0.001999974250793457f32;
        if knee > y.abs() {
            return y;
        }
        let t = ((if y > 0.0 { y } else { -y }) - knee) / width;
        let s;
        if 1.0 > t.abs() {
            s = (1.5 - t * 0.5 * t) * t;
        } else {
            s = if t > 0.0 { 1.0 } else { -1.0 };
        }
        let v = s * top + knee;
        if y > 0.0 { v } else { -v }
    }

    fn mode(b: &mut Band, enable: &mut [f32; 3], e: usize, v: f32) {
        b.compress = !(v as f64 >= 0.33);
        enable[e] = if v >= 0.33000001311302185 && v <= 0.6600000262260437 { 0.0 } else { 1.0 };
    }

    // one control as the plugin forwards it (u = raw over the control's range); `live` = a change while running
    fn apply(&mut self, i: usize, live: bool) {
        let v = self.u(i);
        match i {
            0 => self.master = pow_f(4.0, v) - 1.0,
            1 => self.limiter_on = v >= 0.5,
            2 => {
                let iir = 1.0 - v >= 0.5;
                self.reset(); // the plugin clears every state when the mode is set
                for b in &mut self.bands {
                    b.iir_mode = iir;
                }
            }
            3 => Self::mode(&mut self.bands[0], &mut self.enable, 0, v),
            4 => {
                self.bands[0].high_pass.freq = crossover(v);
                self.bands[0].high_pass.design();
                if live {
                    self.bands[0].redesign_fir(self.rate);
                }
            }
            5 => self.bands[0].gain = pow_f(8.0, v) - 1.0,
            6 => self.bands[0].det.set_threshold(v),
            7 => self.bands[0].det.set_ratio(v),
            8 => self.bands[0].det.set_smoothing(v),
            9 => self.bands[0].det.set_release(v),
            10 => self.bands[0].det.set_knee(v),
            11 => Self::mode(&mut self.bands[1], &mut self.enable, 1, v),
            12 => {
                self.bands[1].low_pass.freq = crossover(v);
                self.bands[1].upper = self.bands[1].low_pass.freq;
                self.bands[1].low_pass.design();
                if live {
                    self.bands[1].redesign_fir(self.rate);
                }
            }
            13 => {
                self.bands[1].high_pass.freq = crossover(v);
                self.bands[1].lower = self.bands[1].high_pass.freq;
                self.bands[1].high_pass.design();
                if live {
                    self.bands[1].redesign_fir(self.rate);
                }
            }
            14 => self.bands[1].gain = pow_f(8.0, v) - 1.0,
            15 => self.bands[1].det.set_threshold(v),
            16 => self.bands[1].det.set_ratio(v),
            17 => self.bands[1].det.set_smoothing(v),
            18 => self.bands[1].det.set_release(v),
            19 => self.bands[1].det.set_knee(v),
            20 => Self::mode(&mut self.bands[2], &mut self.enable, 2, v),
            21 => {
                self.bands[2].low_pass.freq = crossover(v);
                self.bands[2].low_pass.design();
                if live {
                    self.bands[2].redesign_fir(self.rate);
                }
            }
            22 => self.bands[2].gain = pow_f(8.0, v) - 1.0,
            23 => self.bands[2].det.set_threshold(v),
            24 => self.bands[2].det.set_ratio(v),
            25 => self.bands[2].det.set_smoothing(v),
            26 => self.bands[2].det.set_release(v),
            27 => self.bands[2].det.set_knee(v),
            _ => {}
        }
    }
}

fn gain_of(d: &mut Detector, x: f32, factor: &mut f32) -> f32 {
    let peak = d.limiter_peak(x.abs(), factor);
    let smoothed = d.smooth(peak);
    d.gain_for(smoothed)
}

// --- the LYNX effect wrapper ---

pub struct MultibandEffect {
    engine: Engine,
    imported: Option<State>,
    params0: EffectParams,
    sample_rate: i32,
    has_params0: bool,
    prepared: bool,
    configured: bool,
    meters_shown: bool,
}

impl MultibandEffect {
    fn new(imported: Option<State>, initial: Option<&EffectParams>) -> Self {
        let mut e = Self {
            engine: Engine::new(),
            imported,
            params0: [0.0; crate::effects::MAX_EFFECT_PARAMS],
            sample_rate: 44100,
            has_params0: false,
            prepared: false,
            configured: false,
            meters_shown: false,
        };
        if let Some(p) = initial {
            e.params0 = *p;
            e.has_params0 = true;
        }
        e
    }

    // a parameter still at its imported value (within the project file's 4-decimal rounding) keeps FL's exact control
    fn control(&self, i: usize, v: f32) -> i32 {
        let mn = CONTROL_MIN[i];
        let mx = CONTROL_MAX[i];
        if let Some(imported) = &self.imported {
            let fl = imported.c[i];
            if (normalised(fl, mn, mx) - v).abs() <= 0.00006 {
                return fl;
            }
        }
        raw(v, mn, mx)
    }
}

impl Effect for MultibandEffect {
    fn prepare(&mut self, r: f64) {
        self.sample_rate = (r.round() as i32).max(1);
        self.prepared = true;
        self.configured = false;
        if self.has_params0 {
            let mut c = [0i32; CONTROLS];
            for i in 0..CONTROLS {
                c[i] = self.control(i, self.params0[i]);
            }
            self.engine.setup(&c, self.sample_rate);
            self.configured = true;
        }
    }

    fn reset(&mut self) {
        self.engine.reset();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, p: &EffectParams, _bpm: f64) {
        if !self.prepared {
            return;
        }
        let mut c = [0i32; CONTROLS];
        for i in 0..CONTROLS {
            c[i] = self.control(i, p[i]);
        }
        if !self.configured {
            self.engine.setup(&c, self.sample_rate);
            self.configured = true;
        } else {
            self.engine.set_controls(&c);
        }
        let mut off = 0;
        while off < n {
            let m = MAX_BLOCK.min(n - off);
            self.engine.process(&mut left[off..off + m], &mut right[off..off + m], m);
            off += MAX_BLOCK;
        }
    }

    fn latency_samples(&self) -> i32 {
        if self.configured && self.engine.linear_phase() { LINEAR_PHASE_LATENCY } else { 0 }
    }

    fn set_meters_shown(&mut self, shown: bool) {
        self.engine.set_metering(shown); // (every block: a setup in between makes the bands again)
        self.meters_shown = shown;
    }

    fn control_output(&self, output: usize) -> f32 {
        if !self.meters_shown || output >= 9 {
            return if output < 9 && output % 3 == 2 { 1.0 } else { 0.0 };
        }
        self.engine.band_meter((output / 3) as i32, (output % 3) as i32)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

// --- state and parameter helpers ---

fn i32_at(d: &[u8], at: usize) -> i32 {
    i32::from_le_bytes([d[at], d[at + 1], d[at + 2], d[at + 3]])
}

pub fn parse(d: &[u8]) -> Option<State> {
    // the loader reads the 30 words only when the version is ≤ 0 (the only version FL writes)
    if d.len() < 4 + CONTROLS * 4 {
        return None;
    }
    let version = i32_at(d, 0);
    if version > 0 {
        return None;
    }
    let mut s = State { version, c: CONTROL_DEFAULT };
    for i in 0..CONTROLS {
        s.c[i] = i32_at(d, 4 + 4 * i).clamp(CONTROL_MIN[i], CONTROL_MAX[i]);
    }
    Some(s)
}

pub fn normalised(r: i32, min: i32, max: i32) -> f32 {
    if max > min { (r.clamp(min, max) - min) as f32 / (max - min) as f32 } else { 0.0 }
}

pub fn raw(v: f32, min: i32, max: i32) -> i32 {
    min + (v.clamp(0.0, 1.0) as f64 * (max - min) as f64).round() as i32
}

pub fn to_params(s: &State, p: &mut EffectParams) {
    for i in 0..CONTROLS {
        p[i] = normalised(s.c[i], CONTROL_MIN[i], CONTROL_MAX[i]);
    }
}

pub fn param_name(i: i32) -> &'static str {
    const NAMES: [&str; PARAMS] = [
        "Output gain", "Limiter", "Linear phase", "High mode", "High crossover", "High gain", "High threshold", "High ratio", "High attack",
        "High release", "High knee", "Mid mode", "Mid upper crossover", "Mid lower crossover", "Mid gain", "Mid threshold", "Mid ratio",
        "Mid attack", "Mid release", "Mid knee", "Low mode", "Low crossover", "Low gain", "Low threshold", "Low ratio", "Low attack",
        "Low release", "Low knee",
    ];
    if i >= 0 && (i as usize) < PARAMS { NAMES[i as usize] } else { "" }
}

pub fn param_text(i: i32, value: f32) -> String {
    if i < 0 || i as usize >= PARAMS {
        return String::new();
    }
    let k = i as usize;
    let r = raw(value, CONTROL_MIN[k], CONTROL_MAX[k]);
    let v = (r - CONTROL_MIN[k]) as f64 / (CONTROL_MAX[k] - CONTROL_MIN[k]) as f64;
    let db = |g: f64| {
        if g <= 0.0 { "-inf dB".to_string() } else { format!("{:+.1} dB", 20.0 * g.log10()) }
    };
    match i {
        0 => db(4.0f64.powf(v) - 1.0),
        1 | 2 => if r != 0 { "on" } else { "off" }.to_string(),
        3 | 11 | 20 => if r == 0 { "compress" } else if r == 1 { "off" } else { "bypass" }.to_string(),
        4 | 12 | 13 | 21 => format!("{:.0} Hz", 19981.0f64.powf(v.sqrt()) + 19.0),
        5 | 14 | 22 => db(8.0f64.powf(v) - 1.0),
        6 | 15 | 23 => format!("{:.1} dB", 60.0 * v - 60.0),
        7 | 16 | 24 => format!("{:.0}%", 100.0 * v),
        8 | 17 | 25 => format!("{:.1} ms", 1000.0 * (v * 0.1 + 5.882352941176471e-05)),
        9 | 18 | 26 => format!("{:.0} ms", 1000.0 * (v * 0.99 + 0.01)),
        10 | 19 | 27 => format!("{:.0}%", 100.0 * v),
        _ => String::new(),
    }
}

pub fn make(params: Option<&EffectParams>) -> Box<dyn Effect> {
    Box::new(MultibandEffect::new(None, params))
}

pub fn make_with_state(fl_state: &[u8], params: Option<&EffectParams>) -> Box<dyn Effect> {
    Box::new(MultibandEffect::new(parse(fl_state), params))
}

pub fn info() -> EffectInfo {
    let mut params = Vec::with_capacity(PARAMS);
    for k in 0..PARAMS {
        params.push(EffectParamInfo { name: param_name(k as i32), default_value: normalised(CONTROL_DEFAULT[k], CONTROL_MIN[k], CONTROL_MAX[k]) });
    }
    EffectInfo { name: "Fruity Multiband Compressor", params }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn multiband(c: [i32; CONTROLS]) -> Vec<u8> {
        let mut b = Vec::new();
        let mut put = |v: i32| b.extend_from_slice(&v.to_le_bytes());
        put(0);
        for v in c {
            put(v);
        }
        put(0); // UI words of the state (not used by the engine)
        put(50);
        b
    }

    struct Out {
        l: Vec<f32>,
        r: Vec<f32>,
        latency: i32,
    }

    fn input() -> (Vec<f32>, Vec<f32>) {
        let mut in_l = vec![0.0f32; 4096];
        let mut in_r = vec![0.0f32; 4096];
        for i in 0..4096 {
            let t = i as f64;
            in_l[i] = (1.5 * (2.0 * std::f64::consts::PI * 440.0 * t / 44100.0).sin() * (1.0f64).min(i as f64 / 400.0)
                + 0.5 * (2.0 * std::f64::consts::PI * 90.0 * t / 44100.0).sin()) as f32;
            in_r[i] = (1.2 * (2.0 * std::f64::consts::PI * 660.0 * t / 44100.0).sin()
                + 0.4 * (2.0 * std::f64::consts::PI * 7000.0 * t / 44100.0).sin()) as f32;
        }
        (in_l, in_r)
    }

    fn run(st: &[u8], in_l: &[f32], in_r: &[f32]) -> Out {
        let s = parse(st).expect("state");
        let mut p: EffectParams = [0.0; crate::effects::MAX_EFFECT_PARAMS];
        to_params(&s, &mut p);
        let mut fx = make(None);
        fx.prepare(44100.0);
        let mut o = Out { l: in_l.to_vec(), r: in_r.to_vec(), latency: 0 };
        for s0 in (0..4096).step_by(512) {
            fx.process(&mut o.l[s0..s0 + 512], &mut o.r[s0..s0 + 512], 512, &p, 120.0);
        }
        o.latency = fx.latency_samples();
        o
    }

    fn check(out: &Out, golden: &[(usize, f32, f32)]) {
        for &(i, gl, gr) in golden {
            assert!((out.l[i] - gl).abs() < 2e-6, "L[{i}] {} vs {gl}", out.l[i]);
            assert!((out.r[i] - gr).abs() < 2e-6, "R[{i}] {} vs {gr}", out.r[i]);
        }
    }

    #[test]
    fn engine_matches_the_fl_goldens() {
        let (in_l, in_r) = input();
        // IIR crossovers, limiter on, high band compressing, mid bypassed, low compressing, +2 dB output
        let oa = run(&multiband([
            42598, 1, 0, 0, 15604, 25782, 53524, 32768, 11, 298, 51118, 2, 14994, 5037, 24736, 55755, 26870, 221, 1090, 49807, 0, 5037, 21845, 47074,
            32768, 550, 1090, 40632,
        ]), &in_l, &in_r);
        assert_eq!(oa.latency, 0);
        check(&oa, &[
            (100, 0.3061366081237793, 0.14554384350776672),
            (1000, 0.4117552638053894, 0.3191826045513153),
            (2047, -0.46868836879730225, -0.5676097869873047),
            (3000, 0.24988797307014465, -0.42287692427635193),
            (4095, -0.022194014862179756, 0.8433372378349304),
        ]);
        // linear phase (FIR, 52 frames of latency), overlapping mid transitions, low band off, limiter off
        let ob = run(&multiband([
            32768, 0, 1, 0, 12000, 21845, 40000, 50000, 300, 5000, 30000, 0, 4000, 3600, 30000, 45875, 60000, 50, 500, 52429, 1, 6500, 21845, 45875,
            32768, 100, 1000, 52429,
        ]), &in_l, &in_r);
        assert_eq!(ob.latency, 52);
        check(&ob, &[
            (100, 0.0176423080265522, -0.22197140753269196),
            (1000, -0.002046747598797083, 0.021436547860503197),
            (2047, -0.010928931646049023, -0.08079832047224045),
            (3000, 0.027733327820897102, -0.026119394227862358),
            (4095, 0.07469408959150314, -0.08492052555084229),
        ]);
        // linear phase, hard compression everywhere, limiter on, mid crossovers crossed (the FIR mid band is silent)
        let oc = run(&multiband([
            50000, 1, 1, 0, 17000, 30000, 30000, 65536, 1, 100, 0, 0, 3000, 9000, 30000, 20000, 65536, 1, 100, 65536, 0, 6500, 30000, 25000, 65536, 1,
            100, 10000,
        ]), &in_l, &in_r);
        assert_eq!(oc.latency, 52);
        check(&oc, &[
            (100, 0.028349297121167183, -0.02347063086926937),
            (1000, -0.00018560001626610756, 0.0079029630869627),
            (2047, -0.00953709613531828, -0.00774149876087904),
            (3000, 0.019576910883188248, 0.006520440336316824),
            (4095, 0.03874344751238823, -0.000356332486262545),
        ]);
    }

    #[test]
    fn params_round_trip_and_the_state_keeps_fl_exact_controls() {
        let st = multiband([
            42598, 1, 1, 0, 15604, 25782, 53524, 32768, 11, 298, 51118, 0, 14994, 5037, 24736, 55755, 26870, 221, 1090, 49807, 0, 5037, 21845, 47074,
            32768, 550, 1090, 40632,
        ]);
        let parsed = parse(&st).expect("parsed");
        assert_eq!(parsed.c[4], 15604);
        let mut p: EffectParams = [0.0; crate::effects::MAX_EFFECT_PARAMS];
        to_params(&parsed, &mut p);
        for i in 0..CONTROLS {
            assert_eq!(raw(p[i], CONTROL_MIN[i], CONTROL_MAX[i]), parsed.c[i]);
        }
        let mut rounded = p;
        for v in &mut rounded {
            *v = (*v * 10000.0).round() / 10000.0;
        }
        let (in_l, in_r) = input();
        let mut l1 = in_l.clone();
        let mut r1 = in_r.clone();
        let mut l2 = in_l;
        let mut r2 = in_r;
        let mut exact = make(None);
        let mut from_state = make_with_state(&st, None);
        exact.prepare(44100.0);
        from_state.prepare(44100.0);
        for s0 in (0..4096).step_by(512) {
            exact.process(&mut l1[s0..s0 + 512], &mut r1[s0..s0 + 512], 512, &p, 120.0);
            from_state.process(&mut l2[s0..s0 + 512], &mut r2[s0..s0 + 512], 512, &rounded, 120.0);
        }
        assert_eq!(l1, l2);
        assert_eq!(r1, r2);
        assert_eq!(param_text(4, p[4]), "6302 Hz");
        assert_eq!(param_text(3, 0.5), "off");
        // unknown versions are rejected
        assert!(parse(&[1, 0, 0, 0]).is_none());
    }
}

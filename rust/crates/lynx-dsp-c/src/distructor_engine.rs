//! Port of `src/core/DistructorFx.cpp`'s self-contained engine building blocks: the block-rate
//! `Glide` smoother, the x2 half-band oversampler stage, the Harmor-shape `Biquad`, the control
//! law `gainLaw`, Delphi's `Int` / `Tanh` / `Power`, and the half-sine shaper table.
//!
//! The distortion / filter / chorus / cabinet processors that use them are the remaining
//! boundary. Nothing here is a stub.

use std::sync::OnceLock;

/// A block-rate one-pole glide of up to four values (L, R used).
#[derive(Clone, Debug, Default)]
pub struct Glide {
    pub target: [f32; 4],
    pub cur: [f32; 4],
    pub k: f32,
}

impl Glide {
    pub fn at_rest(&self) -> bool {
        self.target[0] == 0.0 && self.target[1] == 0.0 && self.cur[0] == 0.0 && self.cur[1] == 0.0
    }

    /// Snaps when every `|cur − target| < 2^-24`; true when still moving.
    pub fn moving(&mut self) -> bool {
        const EPS: f32 = 5.96046448e-08;
        let mut mv = false;
        for c in 0..4 {
            if !((self.cur[c] - self.target[c]).abs() < EPS) {
                mv = true;
            }
        }
        if !mv {
            for c in 0..4 {
                self.cur[c] = self.target[c];
            }
        }
        mv
    }

    /// `mulGlide`: `dst = src·glide` (zero when the glide rests at 0).
    pub fn mul_glide(&mut self, src: &[f32], dst: &mut [f32], n: usize) {
        if self.moving() {
            let mut dl = self.cur[0] - self.target[0];
            let mut dr = self.cur[1] - self.target[1];
            for i in 0..n {
                dl *= self.k;
                dr *= self.k;
                dst[2 * i] = src[2 * i] * (dl + self.target[0]);
                dst[2 * i + 1] = src[2 * i + 1] * (dr + self.target[1]);
            }
            if n > 0 {
                self.cur[0] = dl + self.target[0];
                self.cur[1] = dr + self.target[1];
            }
        } else if self.target[0] == 0.0 && self.target[1] == 0.0 {
            for d in &mut dst[..2 * n] {
                *d = 0.0;
            }
        } else {
            for i in 0..n {
                dst[2 * i] = src[2 * i] * self.target[0];
                dst[2 * i + 1] = src[2 * i + 1] * self.target[1];
            }
        }
    }

    /// `addMulGlide`: `dst += src·glide`.
    pub fn add_mul_glide(&mut self, src: &[f32], dst: &mut [f32], n: usize) {
        if self.moving() {
            let mut dl = self.cur[0] - self.target[0];
            let mut dr = self.cur[1] - self.target[1];
            for i in 0..n {
                dl *= self.k;
                dr *= self.k;
                dst[2 * i] = src[2 * i] * (dl + self.target[0]) + dst[2 * i];
                dst[2 * i + 1] = src[2 * i + 1] * (dr + self.target[1]) + dst[2 * i + 1];
            }
            if n > 0 {
                self.cur[0] = dl + self.target[0];
                self.cur[1] = dr + self.target[1];
            }
        } else if self.target[0] != 0.0 || self.target[1] != 0.0 {
            for i in 0..n {
                dst[2 * i] = src[2 * i] * self.target[0] + dst[2 * i];
                dst[2 * i + 1] = src[2 * i + 1] * self.target[1] + dst[2 * i + 1];
            }
        }
    }

    /// The glide's values for `n` frames (interleaved L/R).
    pub fn ramp(&mut self, out: &mut [f32], n: usize) {
        let mut dl = self.cur[0] - self.target[0];
        let mut dr = self.cur[1] - self.target[1];
        for i in 0..n {
            dl *= self.k;
            dr *= self.k;
            out[2 * i] = dl + self.target[0];
            out[2 * i + 1] = dr + self.target[1];
        }
        if n > 0 {
            self.cur[0] = dl + self.target[0];
            self.cur[1] = dr + self.target[1];
        }
    }
}

const AP_COEF: [f64; 6] = [
    0.14737711360104661,
    0.039151597734460045,
    0.48246854276970014,
    0.30264684832849342,
    0.88300502576937312,
    0.6746159185469639,
];

/// One x2 half-band stage: two branches of three first-order all-pass sections.
#[derive(Clone, Debug, Default)]
pub struct HalfbandStage {
    o: [[f64; 2]; 6],
    s: [[f64; 2]; 6],
}

impl HalfbandStage {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn clear(&mut self) {
        self.o = [[0.0; 2]; 6];
        self.s = [[0.0; 2]; 6];
    }

    /// Tiny section outputs (|v| < 2^-24) become 0.
    pub fn flush(&mut self) {
        for p in &mut self.o {
            for v in p {
                if v.abs() < 5.96046448e-08 {
                    *v = 0.0;
                }
            }
        }
    }

    fn sec(o: &mut f64, s: &mut f64, x: f64, c: f64) -> f64 {
        let old = *s;
        *s = x;
        *o = old + (x - *o) * c;
        *o
    }

    /// `n` input frames → `2n` output frames.
    pub fn up(&mut self, input: &[f32], output: &mut [f32], n: usize) {
        for i in 0..n {
            for c in 0..2 {
                let x = input[2 * i + c] as f64;
                let a1 = Self::sec(&mut self.o[0][c], &mut self.s[0][c], x, AP_COEF[0]);
                let b1 = Self::sec(&mut self.o[3][c], &mut self.s[3][c], x, AP_COEF[1]);
                let a2 = Self::sec(&mut self.o[1][c], &mut self.s[1][c], a1, AP_COEF[2]);
                let b2 = Self::sec(&mut self.o[4][c], &mut self.s[4][c], b1, AP_COEF[3]);
                let a3 = Self::sec(&mut self.o[2][c], &mut self.s[2][c], a2, AP_COEF[4]);
                let b3 = Self::sec(&mut self.o[5][c], &mut self.s[5][c], b2, AP_COEF[5]);
                output[4 * i + c] = b3 as f32;
                output[4 * i + 2 + c] = a3 as f32;
            }
        }
        self.flush();
    }

    /// `2n` input frames → `n` output frames.
    pub fn down(&mut self, input: &[f32], output: &mut [f32], n: usize) {
        for i in 0..n {
            for c in 0..2 {
                let x0 = input[4 * i + c] as f64;
                let x1 = input[4 * i + 2 + c] as f64;
                let a1 = Self::sec(&mut self.o[0][c], &mut self.s[0][c], x0, AP_COEF[0]);
                let b1 = Self::sec(&mut self.o[3][c], &mut self.s[3][c], x1, AP_COEF[1]);
                let a2 = Self::sec(&mut self.o[1][c], &mut self.s[1][c], a1, AP_COEF[2]);
                let b2 = Self::sec(&mut self.o[4][c], &mut self.s[4][c], b1, AP_COEF[3]);
                let a3 = Self::sec(&mut self.o[2][c], &mut self.s[2][c], a2, AP_COEF[4]);
                let b3 = Self::sec(&mut self.o[5][c], &mut self.s[5][c], b2, AP_COEF[5]);
                output[2 * i + c] = ((b3 + a3) * 0.5) as f32;
            }
        }
        self.flush();
    }
}

/// The 2nd-order low pass of the Harmor shapes (double precision).
#[derive(Clone, Debug, Default)]
pub struct Biquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    st: [f64; 8], // x1 L/R, x2 L/R, y1 L/R, y2 L/R
}

impl Biquad {
    pub fn reset(&mut self) {
        self.st = [0.0; 8];
    }

    pub fn low_pass(&mut self, shape: f64, coef: f64) {
        let alpha = shape * 0.70710678118654746;
        let d = 1.0 / (alpha + 1.0);
        self.a1 = d * coef * -2.0;
        self.a2 = d * (1.0 - alpha);
        self.b1 = d * (1.0 - coef);
        self.b0 = self.b1 * 0.5;
        self.b2 = self.b0;
    }

    /// Interleaved stereo, `n` frames.
    pub fn process(&mut self, x: &mut [f32], n: usize) {
        for i in 0..n {
            for c in 0..2 {
                let input = x[2 * i + c] as f64;
                let y = input * self.b0
                    + (((self.st[c] * self.b1 - self.st[6 + c] * self.a2) + self.st[2 + c] * self.b2)
                        - self.st[4 + c] * self.a1);
                self.st[2 + c] = self.st[c];
                self.st[c] = input;
                self.st[6 + c] = self.st[4 + c];
                self.st[4 + c] = y;
                x[2 * i + c] = y as f32;
            }
        }
        for v in &mut self.st {
            if v.abs() < 5.96046448e-08 {
                *v = 0.0;
            }
        }
    }
}

/// The control law of Fast dist / soft clipper gains: `v = raw/128; (11^v − 1)/10`.
pub fn gain_law(raw: i32) -> f32 {
    let v = raw as f32 * 0.0078125;
    if v == 1.0 {
        return 1.0;
    }
    let e = ((v * 2.39789534f32) as f64).exp();
    ((e - 1.0) * (0.1f32 as f64)) as f32
}

/// Delphi's `Int`: toward zero (and +0 for `|x| < 1`).
pub fn d_int(x: f64) -> f64 {
    let ax = x.abs();
    if ax >= 4503599627370496.0 {
        return x;
    }
    if ax < 1.0 {
        return 0.0;
    }
    x as i64 as f64
}

/// Delphi's `Tanh`.
pub fn d_tanh(x: f64) -> f64 {
    let neg = x < 0.0;
    let a = x.abs();
    let r = if a > 23.0 {
        1.0
    } else if a < 1.81458605194507e-05 {
        a - a * a * a * 0.3333333333333333
    } else if a < 0.34657359027997264 {
        let e = (a * 2.0).exp_m1();
        e / (e + 2.0)
    } else {
        1.0 - 2.0 / ((a * 2.0).exp() + 1.0)
    };
    if neg {
        -r
    } else {
        r
    }
}

/// Delphi's `Power` for a positive base.
pub fn d_power(base: f64, e: f64) -> f64 {
    if e == 0.0 {
        return 1.0;
    }
    if e == e.trunc() && e.abs() < 2147483647.0 {
        let mut n = e.abs() as i64;
        let mut r = 1.0;
        let mut b = base;
        while n != 0 {
            if n & 1 != 0 {
                r *= b;
            }
            b *= b;
            n >>= 1;
        }
        return if e < 0.0 { 1.0 / r } else { r };
    }
    (e * base.ln()).exp()
}

fn half_sine_table() -> &'static [f32; 65536] {    static TABLE: OnceLock<[f32; 65536]> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut t = [0.0f32; 65536];
        for k in 0..0x8000usize {
            let s = (k as f64 * std::f64::consts::PI / 65536.0).sin() as f32;
            t[0x8000 + k] = s;
            t[0x7fff - k] = -s;
        }
        t
    })
}

/// Blood overdrive's shaper: a half sine from −1 to 1 (`index 0x8000 + k = sin(kπ/65536)`).
pub fn half_sine(x: f32) -> f32 {
    let v = (x as f64) * 32767.0;
    let q = if v.abs() < 9.2233720368547758e18 { v as i64 } else { i64::MIN };
    let i = (q as u32).wrapping_add(0x8000) as i32;
    half_sine_table()[i.clamp(0, 0xffff) as usize]
}

fn sgn(x: f64) -> f64 {
    if x == 0.0 {
        0.0
    } else if x.is_sign_negative() {
        -1.0
    } else {
        1.0
    }
}

/// Wave folder (algorithm 14): `X` scales the input, `Y` is the fold threshold.
pub fn wave_folder(x: &[f32], y: &mut [f32], n: usize, p6: i32, p9: i32) {
    let pre_a = p6 as f64 / 500.0 + 1.0;
    let thr = ((p9 as f64) * 0.9 / 10000.0 + 0.1).abs();
    if thr <= 0.0 || thr > 1.0 || pre_a == 0.0 {
        for v in &mut y[..2 * n] {
            *v = 0.0;
        }
        return;
    }
    for i in 0..2 * n {
        let d = x[i] as f64 * pre_a;
        let mut t = (d.abs() * 0.25) / thr;
        t -= d_int(t);
        t = if t >= 0.25 {
            if t >= 0.75 {
                (t - 0.75) * 4.0 + -1.0
            } else {
                1.0 - (t - 0.25) * 4.0
            }
        } else {
            t * 4.0
        };
        if d < 0.0 {
            t = -t;
        }
        y[i] = (t * thr) as f32;
    }
}

/// Aperture (algorithm 15): `X` scales, `Y` is the threshold, `P14` warps it; `P15 == 0` folds,
/// else clips by repeated subtraction.
pub fn aperture(x: &[f32], y: &mut [f32], n: usize, p10: i32, p13: i32, p14: i32, p15: i32) {
    let pre_a = p10 as f64 / 500.0 + 1.0;
    let thr = ((p13 as f64) * 0.5 / 10000.0 + 0.5).abs();
    let warp = (p14 as f64 * 2.0) / 10000.0 - 1.0;
    let fold_mode = p15 == 0;
    if thr <= 0.0 || thr > 1.0 || pre_a == 0.0 {
        for v in &mut y[..2 * n] {
            *v = 0.0;
        }
        return;
    }
    for i in 0..2 * n {
        let mut d = x[i] as f64 * pre_a;
        if fold_mode {
            if d.abs() > thr {
                let q = d / thr;
                d -= (q as i64) as f64 * thr;
                d -= thr + warp;
            }
        } else {
            let s = thr + warp;
            let mut it = 0;
            while it < 8 {
                if !(d.abs() > thr) {
                    break;
                }
                d = sgn(d) * (d.abs() - s);
                it += 1;
            }
            if it == 8 && d.abs() > thr {
                d = sgn(d) * thr;
            }
        }
        y[i] = d as f32;
    }
}

/// The sample-and-hold of the crusher.
#[derive(Clone, Debug)]
pub struct SampleHold {
    pub rate_scale: f32,
    count: [f32; 2],
    held: [f32; 2],
}

impl Default for SampleHold {
    fn default() -> Self {
        Self { rate_scale: 1.0, count: [0.0; 2], held: [0.0; 2] }
    }
}

impl SampleHold {
    pub fn period(&self, rate: f32) -> f32 {
        let f = (rate as f64 * 127.0) as f32;
        let fd = f as f64;
        let mut r = (((fd * 0.0002 * fd * fd) - fd * 0.0171 * fd) + fd * 0.7435 + 1.0) * self.rate_scale as f64;
        if r < 1.0 {
            r = 1.0;
        }
        r as f32
    }

    pub fn tick(&mut self, x: f32, rate: f32, ch: usize) -> f32 {
        let p = self.period(rate);
        self.count[ch] = (self.count[ch] as f64 + 1.0) as f32;
        if p <= self.count[ch] {
            let q = (self.count[ch] / p) as f64;
            self.count[ch] -= (q as i64) as f32 * p;
            self.held[ch] = x;
        }
        self.held[ch]
    }
}

/// Crusher (algorithm 17): sample-and-hold at `crush_rate`, then bit reduction to `crush_levels`.
pub fn crusher(x: &[f32], y: &mut [f32], n: usize, crush_rate: f32, crush_bits: f32, crush_levels: f32, hold: &mut SampleHold) {
    for i in 0..n {
        for c in 0..2 {
            let mut v = x[2 * i + c];
            if 0.0 < crush_rate {
                v = hold.tick(v, crush_rate, c);
            }
            if 0.0 < crush_bits {
                v = d_int((v * crush_levels) as f64) as f32 / crush_levels;
            }
            y[2 * i + c] = v;
        }
    }
}

/// FL's host waveshaper curves (set 0/1, curve 1…10, entries 0…8192; entry 8192 repeats 8191),
/// rebuilt from the formula of `core/FlangusFastDist.cpp`'s table builder.
fn fast_dist_curves() -> &'static [i16] {
    static T: OnceLock<Box<[i16]>> = OnceLock::new();
    T.get_or_init(|| {
        const ENTRIES: usize = 8193;
        let mut t = vec![0i16; 2 * 10 * ENTRIES];
        let x10 = 10.0f64.ln() * 0.05;
        let c20 = 20.0 / 10.0f64.ln();
        for c in 1..=10i32 {
            let x8 = (11 - c) as f64 * 0.1;
            let x9 = (c - 1) as f64 * 1.6;
            let pw = (10 - c) as f64 * 0.02 + 0.8;
            for k in 0..8192usize {
                let x = k as f64 / 8191.0;
                let mut d = if x != 0.0 { x.ln() * c20 } else { -10000.0 };
                if d >= -25.0 {
                    d = (d + 25.0) * x8 - 25.0;
                }
                if !(-x9 < d) {
                    d += x9;
                }
                t[((c - 1) as usize) * ENTRIES + k] = ((d * x10).exp() * 32767.0).round_ties_even() as i16;
                let e = if x != 0.0 { x.ln() * c20 } else { -1000.0 };
                let p = if -e > 0.0 { (pw * (-e).ln()).exp() } else { 0.0 };
                t[(10 + (c - 1) as usize) * ENTRIES + k] = ((-p * x10).exp() * 32767.0).round_ties_even() as i16;
            }
            for set in 0..2 {
                let base = (set * 10 + (c - 1) as usize) * ENTRIES;
                t[base + 8192] = t[base + 8191];
            }
        }
        t.into_boxed_slice()
    })
}

/// FL's host curve: set 0 (type A) / 1 (type B), curve 1…10; clamped as in `fastdistfx::curve`.
pub fn fast_dist_curve(set: i32, curve_index: i32) -> &'static [i16] {
    const ENTRIES: usize = 8193;
    let set = set.clamp(0, 1) as usize;
    let c = (curve_index.clamp(1, 10) - 1) as usize;
    let base = (set * 10 + c) * ENTRIES;
    &fast_dist_curves()[base..base + ENTRIES]
}

/// `fastDistUpdate`: the gains of Fast dist (algorithm 1) — `(fdPre, fdWet, fdDry)` from
/// parameters 16 (pre), 18 (post) and 19 (mix), each through [`gain_law`].
pub fn fast_dist_update(p: &[i32; 36]) -> (f32, f32, f32) {
    let pre = gain_law(p[16]);
    let post = gain_law(p[18]);
    let mix = gain_law(p[19]);
    let wet = mix * post;
    let dry = (post - wet) * pre * post;
    (pre, wet, dry)
}

/// Fast dist (algorithm 1) with its gain state: `fastDist` (FUN_0071f590), the live host kernel
/// in place. The C++ runs it in 80-bit `long double`; `f64` intermediates are used here.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FastDist {
    pub pre: f32,
    pub wet: f32,
    pub dry: f32,
}

impl Default for FastDist {
    fn default() -> Self {
        Self { pre: 0.0, wet: 0.0, dry: 0.0 }
    }
}

impl FastDist {
    pub fn new() -> Self {
        Self::default()
    }

    /// `fastDistUpdate` (parameters 16, 18, 19).
    pub fn update(&mut self, p: &[i32; 36]) {
        (self.pre, self.wet, self.dry) = fast_dist_update(p);
    }

    /// In place on `2n` interleaved samples. `set_raw` is parameter 20 (0/1) and
    /// `curve_raw` parameter 17 (1…10), each clamped as in the C++.
    pub fn process(&self, y: &mut [f32], n: usize, set_raw: i32, curve_raw: i32) {
        let t = fast_dist_curve(set_raw.clamp(0, 1), curve_raw.clamp(1, 10));
        let a = self.pre as f64 * 8191.0;
        let w = self.wet as f64 * 3.0517578125e-05;
        let d = self.dry as f64;
        for i in 0..2 * n {
            let x = y[i] as f64;
            let j = (x * a).round_ties_even() as i64;
            let aj = j.unsigned_abs().min(8191) as usize;
            let v = if j < 0 { -(t[aj] as f64) } else { t[aj] as f64 };
            y[i] = (x * d + v * w) as f32;
        }
    }
}

/// `addCross` (FUN_0071e430): `x += sign(x)·crossover glide` (always ramps, as in the C++).
pub fn add_cross(x: &mut [f32], n: usize, cross: &mut Glide) {
    let mut scratch = vec![0.0f32; 2 * n];
    cross.ramp(&mut scratch, n);
    for i in 0..2 * n {
        x[i] = (x[i] as f64 + sgn(x[i] as f64) * scratch[i] as f64) as f32;
    }
}

/// Blood overdrive (algorithm 0) with its coefficient update.
#[derive(Clone, Debug)]
pub struct Blood {
    bo_l: [f32; 6],
    bo_r: [f32; 6],
    lp: [f32; 4],
    g294: f32,
    g298: f32,
    g29c: f32,
    g2b4: f32,
    c284: f32,
    c288: f32,
    c28c: f32,
    c290: f32,
    c2a0: f32,
    c2a4: f32,
    c2b8: f32,
}

impl Default for Blood {
    fn default() -> Self {
        Self::new()
    }
}

impl Blood {
    pub fn new() -> Self {
        Self {
            bo_l: [0.0; 6],
            bo_r: [0.0; 6],
            lp: [0.0; 4],
            g294: 1.0,
            g298: 1.0,
            g29c: 1.0,
            g2b4: 0.0,
            c284: 0.0,
            c288: 0.0,
            c28c: 0.0,
            c290: 0.0,
            c2a0: 0.0,
            c2a4: 0.0,
            c2b8: 0.0,
        }
    }

    /// `bloodUpdate` (FUN_007203a0): parameters 0…5.
    pub fn update(&mut self, p: &[i32; 36]) {
        let pb = p[0] as f64 / 10000.0;
        let col = p[1] as f64 / 10000.0;
        let pre_a = p[2] as f64 / 10000.0;
        let post = p[3] as f64 / 10000.0;
        let filt = p[4] as f64 / 10000.0;
        let x100 = p[5] as f64;
        self.c284 = ((pre_a * pre_a) * pre_a) as f32;
        self.c2b8 = (((col * col) * col) * 0.000250000012) as f32;
        let sw = if x100 <= 0.5 { 25.0f32 } else { 2500.0f32 };
        self.c288 = (sw * self.c284 + 1.0) * 0.000250000012;
        self.c28c = (1.0 - pb as f32) * 0.000250000012;
        self.c290 = (post * post) as f32 * 0.000250000012;
        self.c2a0 = filt as f32 * 0.699999988 + 0.200000003;
        self.c2a4 = 1.0 - self.c2a0;
    }

    fn chan(st: &mut [f32; 6], input: f32, g294: f32, g298: f32, g29c: f32, g2b4: f32) -> f32 {
        const CLIP: f32 = 0.999949992;
        st[0] += g2b4 * st[1];
        st[2] = (input - st[0]) - st[1];
        st[1] += g2b4 * st[2];
        st[3] += st[4] * 0.25;
        st[5] = ((((st[2] + st[0]) * g298 + st[1]) * g294) - st[3]) - st[4];
        st[4] += st[5] * 0.25;
        let mut v = ((half_sine(st[3]) + half_sine(st[4])) + half_sine(st[5])) * g29c;
        if v > CLIP {
            v = CLIP;
        }
        if v < -CLIP {
            v = -CLIP;
        }
        v
    }

    pub fn process(&mut self, x: &[f32], y: &mut [f32], n: usize) {
        const K: f32 = 0.999750018;
        for i in 0..n {
            self.g294 = self.g294 * K + self.c288;
            self.g298 = self.g298 * K + self.c28c;
            self.g29c = self.g29c * K + self.c290;
            self.g2b4 = self.g2b4 * K + self.c2b8;
            let yl = Self::chan(&mut self.bo_l, x[2 * i], self.g294, self.g298, self.g29c, self.g2b4);
            self.lp[0] = yl * self.c2a4 + self.lp[0] * self.c2a0;
            self.lp[1] = self.lp[0] * self.c2a4 + self.lp[1] * self.c2a0;
            y[2 * i] = self.lp[1];
            let yr = Self::chan(&mut self.bo_r, x[2 * i + 1], self.g294, self.g298, self.g29c, self.g2b4);
            self.lp[2] = yr * self.c2a4 + self.lp[2] * self.c2a0;
            self.lp[3] = self.lp[2] * self.c2a4 + self.lp[3] * self.c2a0;
            y[2 * i + 1] = self.lp[3];
        }
    }
}

/// Soft clipper (algorithm 2) with its post gain.
#[derive(Clone, Debug)]
#[allow(dead_code)] // w / c are kept as the C++ sets them; soft_clip_block derives them from thr
pub struct SoftClip {
    thr: f32,
    w: f32,
    c: f32,
    post: f32,
}

impl Default for SoftClip {
    fn default() -> Self {
        Self::new()
    }
}

impl SoftClip {
    pub fn new() -> Self {
        Self { thr: 0.0, w: 0.0, c: 0.0, post: 1.0 }
    }

    /// Parameter 21 (threshold raw): `setParam(21)` in the C++ (post untouched).
    pub fn update_threshold(&mut self, p: &[i32; 36]) {
        self.thr = p[21] as f32 * 0.0078125;
        self.w = 1.0 - self.thr;
        if self.w <= 0.0 {
            self.w = 1.5258789e-05;
        }
        self.c = 1.0 / self.w;
    }

    /// Parameter 22 (post gain): `setParam(22)` in the C++.
    pub fn update_post(&mut self, p: &[i32; 36]) {
        self.post = gain_law(p[22]);
    }

    /// Parameters 21 (threshold raw) and 22 (post gain).
    pub fn update(&mut self, p: &[i32; 36]) {
        self.update_threshold(p);
        self.update_post(p);
    }

    pub fn process(&mut self, y: &mut [f32], n: usize) {
        crate::distructor_fx::soft_clip_block(&mut y[..2 * n], self.thr);
        if self.post != 1.0 {
            for v in &mut y[..2 * n] {
                *v *= self.post;
            }
        }
    }
}

/// The plugin's MT19937 (seeded 19650218), including its refill quirk.
#[derive(Clone, Debug)]
pub struct Mt19937 {
    mt: [u32; 624],
    idx: i32,
}

impl Default for Mt19937 {
    fn default() -> Self {
        Self::new()
    }
}

impl Mt19937 {
    pub fn new() -> Self {
        Self::with_seed(19650218)
    }

    pub fn with_seed(seed: u32) -> Self {
        let mut mt = [0u32; 624];
        mt[0] = seed;
        for i in 1..624 {
            mt[i] = (mt[i - 1] ^ (mt[i - 1] >> 30)).wrapping_mul(0x6c078965).wrapping_add(i as u32);
        }
        Self { mt, idx: 624 }
    }

    pub fn next(&mut self) -> u32 {
        if self.idx >= 624 {
            for i in 0..227 {
                let far = self.mt[i + 397];
                let y = (self.mt[i] & 0x8000_0000) | (self.mt[i + 1] & 0x7fff_ffff);
                self.mt[i] = far ^ (y >> 1) ^ if y & 1 != 0 { 0x9908_b0df } else { 0 };
            }
            // the plugin's second pass starts one element early, reading its own position counter
            let far = self.idx as u32;
            let y = (self.mt[226] & 0x8000_0000) | (self.mt[227] & 0x7fff_ffff);
            self.mt[226] = far ^ (y >> 1) ^ if y & 1 != 0 { 0x9908_b0df } else { 0 };
            for i in 227..623 {
                let far = self.mt[i - 227];
                let y = (self.mt[i] & 0x8000_0000) | (self.mt[i + 1] & 0x7fff_ffff);
                self.mt[i] = far ^ (y >> 1) ^ if y & 1 != 0 { 0x9908_b0df } else { 0 };
            }
            let y = (self.mt[623] & 0x8000_0000) | (self.mt[0] & 0x7fff_ffff);
            self.mt[623] = self.mt[396] ^ (y >> 1) ^ if y & 1 != 0 { 0x9908_b0df } else { 0 };
            self.idx = 0;
        }
        let mut y = self.mt[self.idx as usize];
        self.idx += 1;
        y ^= y >> 11;
        y ^= (y << 7) & 0x9d2c5680;
        y ^= (y << 15) & 0xefc60000;
        y ^= y >> 18;
        y
    }
}

/// The noise band pass of Abrasive (a trapezoidal state-variable filter).
#[derive(Clone, Debug)]
pub struct NoiseSvf {
    pub fs: f32,
    pi_over_fs: f32,
    ic1: f32,
    ic2: f32,
    a1: f32,
    a2: f32,
    a3: f32,
    m0: f32,
    m1: f32,
    m2: f32,
}

impl Default for NoiseSvf {
    fn default() -> Self {
        Self::new()
    }
}

impl NoiseSvf {
    pub fn new() -> Self {
        Self {
            fs: 44100.0,
            pi_over_fs: (std::f64::consts::PI / 44100.0) as f32,
            ic1: 0.0,
            ic2: 0.0,
            a1: 0.0,
            a2: 0.0,
            a3: 0.0,
            m0: 0.0,
            m1: 0.0,
            m2: 0.0,
        }
    }

    pub fn set_rate(&mut self, rate: f64) {
        self.fs = rate as f32;
        self.pi_over_fs = (std::f64::consts::PI / rate) as f32;
    }

    pub fn band_pass(&mut self, f: f32, k: f32, gain: f32) {
        let g = ((f * self.pi_over_fs) as f64).tan() as f32;
        self.a1 = 1.0 / (g * (g + k) + 1.0);
        self.a2 = g * self.a1;
        self.a3 = g * self.a2;
        self.m0 = 0.0;
        self.m1 = gain;
        self.m2 = 0.0;
    }

    pub fn tick(&mut self, x: f32) -> f32 {
        let v3 = x - self.ic2;
        let v1 = self.a1 * self.ic1 + self.a2 * v3;
        let v2 = self.ic2 + self.a2 * self.ic1 + self.a3 * v3;
        self.ic1 = v1 * 2.0 - self.ic1;
        self.ic2 = v2 * 2.0 - self.ic2;
        self.m0 * x + self.m1 * v1 + self.m2 * v2
    }
}

/// Abrasive (algorithm 16): noise-driven gate and saturator.
#[derive(Clone, Debug)]
pub struct Abrasive {
    mt: Mt19937,
    nsvf: NoiseSvf,
    noise: Vec<f32>,
}

impl Default for Abrasive {
    fn default() -> Self {
        Self::new()
    }
}

impl Abrasive {
    pub fn new() -> Self {
        Self { mt: Mt19937::new(), nsvf: NoiseSvf::new(), noise: Vec::new() }
    }

    pub fn process(&mut self, x: &[f32], y: &mut [f32], n: usize, p: &[i32; 36], fs: f64) {
        let wet_on = p[30] != 0;
        let pre_a = p[28] as f64 / 5000.0 + 1.0;
        let wet_g = p[30] as f64 / 10000.0;
        let gate = p[29] as f64 / 10000.0;
        let post = p[31] as f64 / 5000.0 + 1.0;
        self.nsvf.set_rate(fs);
        if wet_on {
            self.noise.resize(n, 0.0);
            for v in &mut self.noise {
                *v = (self.mt.next() as f64 * 4.656612874161595e-10 - 1.0) as f32;
            }
            if p[33] == 1 {
                let f = (d_power(2.0, p[32] as f64 / 1000.0) * 20.0) as f32;
                self.nsvf.band_pass(f, (1.0 - 0.5 * 0.99) as f32, 1.0);
                for v in &mut self.noise {
                    *v = self.nsvf.tick(*v);
                }
            }
        }
        for i in 0..n {
            let nz = if wet_on { self.noise[i] as f64 } else { 0.0 };
            for c in 0..2 {
                let xv = x[2 * i + c] as f64;
                let mut d = xv * pre_a;
                if wet_on {
                    let g = sgn(xv) * if gate < xv.abs() { 1.0 } else { 0.0 };
                    d = d * (1.0 - wet_g) + d * wet_g * g * nz;
                }
                d = post * d;
                let a = if d.abs() < 1.0 { d.abs() } else { 1.0 };
                y[2 * i + c] = (sgn(d) * a) as f32;
            }
        }
    }
}

/// The targets `harmorUpdate` writes (dry / pre / wet / bias glides and the bit-jam law).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HarmorTargets {
    pub dry: f32,
    pub pre: f32,
    pub wet: f32,
    /// Bias glide targets (left, right): the C++ sets `(f3, f3)` or `(f3, −f3)` by the sign bits of `f2`.
    pub bias: f32,
    pub bias_r: f32,
    /// Whether the bias targets were written (sub 9's switch case, or the shared tail —
    /// the tail writes them even for sub 8, whose `harmor_scale` then reads false).
    pub bias_written: bool,
    pub harmor_scale: bool,
    pub bitjam_levels: f32,
    pub bitjam_k: f32,
    pub bitjam_inv_k: f32,
}

/// `harmorUpdate` (FUN_00720860): the parameter state of the Harmor shapes (algorithms 3…13).
pub fn harmor_update(p: &[i32; 36], algo: i32, out: &mut HarmorTargets) -> bool {
    if !(3..=13).contains(&algo) {
        return false;
    }
    let sub = algo - 2;
    let ln3 = 1.09861231f32;
    let mut fw = p[25] as f32 * 0.00100000005;
    if fw != 1.0 {
        fw = (((fw * ln3) as f64).exp() - 1.0) as f32 * 0.5;
    }
    let fd = p[26] as f32 * 0.00100000005;
    out.dry = fd;
    let w = fw as f64 * (1.0 - fd.abs() as f64);
    out.harmor_scale = true;
    let ln2 = 0.69314718055994529f64;
    let pi = std::f64::consts::PI;
    let p23 = p[23] as f64;
    let mut d6;
    let mut pre_v;
    let mut wet_v;
    match sub {
        7 => {
            d6 = ((p23 * 0.002 - 1.0) * ln2).exp() * pi;
            pre_v = (d6 * d6) as f32;
            wet_v = (w / d6.sqrt()) as f32;
        }
        1 | 2 | 3 | 8 => {
            d6 = (((p[23] as f32) * 0.00999999978 - 4.0) as f64 * ln2).exp();
            pre_v = (d6 * pi) as f32;
            wet_v = (w / (d_tanh(d6) * pi)) as f32;
        }
        4 => {
            d6 = (((p[23] as f32) * 0.00999999978 - 2.0) as f64 * ln2).exp();
            let a = d_tanh(d6 * 4.0);
            pre_v = (d6 * pi) as f32;
            wet_v = (w / (a * a * a * pi)) as f32;
        }
        5 => {
            d6 = ((p23 * 0.025 - 5.0) * ln2).exp();
            pre_v = d6 as f32;
            wet_v = (w / ((d6 + 1.0).ln() * (p[23] as f32 * 0.00100000005 + 1.0) as f64)) as f32;
        }
        6 => {
            d6 = ((p23 * 0.005 - 3.0) * ln2).exp();
            pre_v = (d6 * pi) as f32;
            wet_v = (w / (d_tanh(d6) * pi)) as f32;
        }
        9 => {
            let b = ((p[24] as f64 * 0.004) * ln2).exp() as f32;
            out.bias = b;
            out.bias_r = b;
            out.bias_written = true;
            d6 = ((7.0 - p23 * 0.007) * ln2).exp() * pi;
            pre_v = d6 as f32;
            wet_v = (w / (pre_v as f64 * b as f64)) as f32;
            out.harmor_scale = false;
        }
        10 => {
            d6 = ((9.0 - p23 * 0.007) * ln2).exp();
            pre_v = d6 as f32;
            wet_v = (w / d6) as f32;
        }
        _ => {
            out.bitjam_levels = ((p[24] as f64 * 0.02 * ln2).exp() * 1024.0) as f32;
            pre_v = out.bitjam_levels;
            d6 = ((10.0 - p23 * 0.007) * ln2).exp();
            out.bitjam_k = (d6 / ((out.bitjam_levels + 1.0) as f64).ln()) as f32;
            out.bitjam_inv_k = 1.0 / out.bitjam_k;
            wet_v = (w / out.bitjam_levels as f64) as f32;
            out.harmor_scale = false;
        }
    }
    out.pre = pre_v;
    out.wet = wet_v;
    if !out.harmor_scale {
        return true;
    }
    let f2 = p[24] as f32 * 0.002;
    let f3 = if sub < 10 {
        if sub == 8 {
            (f2 * f2) * pre_v
        } else {
            (((f2 * f2) as f64) * 0.75) as f32
        }
    } else {
        f2 / pre_v
    };
    out.bias = f3;
    out.bias_r = if (f2.to_bits() as i32) > 0 { f3 } else { -f3 };
    out.bias_written = true;
    out.harmor_scale = sub != 8;
    true
}

/// `addBias` (FUN_0071e3a0): adds the bias glide to the input when it is on (and, for the
/// Harmor shapes, when `harmorScale` is set).
pub fn add_bias(x: &mut [f32], n: usize, bias: &mut Glide, harmor_scale: bool, algo: i32) {
    let mut on = !bias.at_rest();
    if algo > 2 && algo < 14 {
        on = on && harmor_scale;
    }
    if !on {
        return;
    }
    let mut scratch = vec![0.0f32; n * 2];
    bias.ramp(&mut scratch, n);
    for i in 0..2 * n {
        x[i] += scratch[i];
    }
}

/// One sub-algorithm of the Harmor shapes (the per-sample switch of `harmor`, sub = algo − 2).
pub fn harmor_shape(sub: i32, v: f32, bitjam_k: f32, bitjam_inv_k: f32) -> f32 {
    let ftanh = |x: f32| (x as f64).tanh() as f32;
    let fexp = |x: f32| (x as f64).exp() as f32;
    let sign_one = |x: f32| if x.is_sign_negative() { -1.0 } else { 1.0 };
    match sub {
        1 => ftanh(v),
        2 => fexp(ftanh(v)) + -1.0,
        3 => ftanh(fexp(v) + -1.0),
        4 => {
            let t = ftanh(v);
            (t * t) * t
        }
        5 => sign_one(v) * ((v.abs() + 1.0) as f64).ln() as f32,
        6 => {
            let c = (v * v) * v;
            (ftanh(c) as f64).cbrt() as f32
        }
        7 => sign_one(v) * (((v.abs() as f64).sqrt() as f32) as f64).sin() as f32,
        8 => ftanh(v),
        9 => (v as f64).sin() as f32,
        10 => v.round_ties_even(),
        _ => {
            let mut l = ((v.abs() + 1.0) as f64).ln() as f32;
            l = (l * bitjam_k).round_ties_even();
            l *= bitjam_inv_k;
            sign_one(v) * (l as f64).exp_m1() as f32
        }
    }
}

/// The Harmor shaping pipeline: `mulGlide(dry) → addBias → mulGlide(pre) → shape → addMulGlide(wet)`.
#[derive(Clone, Debug)]
pub struct Harmor {
    pub dry: Glide,
    pub pre: Glide,
    pub wet: Glide,
    pub bias: Glide,
    pub harmor_scale: bool,
    pub bitjam_levels: f32,
    pub bitjam_k: f32,
    pub bitjam_inv_k: f32,
    /// The Harmor low-pass stage (the filter slice); off by default.
    pub low_pass_on: bool,
    pub lpf: [Biquad; 2],
    sr_half: f32,
    factor: i32,
    lp_freq: f32,
}

impl Default for Harmor {
    fn default() -> Self {
        Self::new(0.0)
    }
}

impl Harmor {
    pub fn new(glide_k: f32) -> Self {
        let g = || Glide { target: [0.0; 4], cur: [0.0; 4], k: glide_k };
        Self {
            dry: g(),
            pre: g(),
            wet: g(),
            bias: g(),
            harmor_scale: false,
            bitjam_levels: 0.0,
            bitjam_k: 0.0,
            bitjam_inv_k: 0.0,
            low_pass_on: false,
            lpf: [Biquad::default(), Biquad::default()],
            sr_half: 0.0,
            factor: 1,
            lp_freq: 0.0,
        }
    }

    fn set_target(g: &mut Glide, v: f32) {
        g.target[0] = v;
        g.target[1] = v;
    }

    /// `harmorUpdate`'s glide targets (parameters 23…26).
    pub fn update(&mut self, p: &[i32; 36], algo: i32) {
        let mut t = HarmorTargets::default();
        if !harmor_update(p, algo, &mut t) {
            return;
        }
        Self::set_target(&mut self.dry, t.dry);
        Self::set_target(&mut self.pre, t.pre);
        Self::set_target(&mut self.wet, t.wet);
        if t.bias_written {
            self.bias.target[0] = t.bias;
            self.bias.target[1] = t.bias_r;
        }
        self.harmor_scale = t.harmor_scale;
        self.bitjam_levels = t.bitjam_levels;
        self.bitjam_k = t.bitjam_k;
        self.bitjam_inv_k = t.bitjam_inv_k;
    }

    /// `setParam(27)` + `designLowPass`: the Harmor low-pass stage.
    pub fn set_low_pass(&mut self, p27: i32, fs: f64, factor: i32) {
        self.factor = factor;
        self.sr_half = (fs * 0.4999) as f32;
        if p27 == 1100 {
            self.low_pass_on = false;
            return;
        }
        if !self.low_pass_on {
            self.low_pass_on = true;
            for b in &mut self.lpf {
                b.reset();
            }
        }
        let a = ((p27 as f32 * 0.00999999978) as f64 * 0.69314718055994529).exp();
        let b = (0.057762265046662105 * -57.0f64).exp();
        self.lp_freq = (a * b * 440.0) as f32;
        let mut top = self.sr_half as f64 * factor as f64;
        if factor == 1 {
            top -= 45.0;
        }
        if top < self.lp_freq as f64 {
            self.lp_freq = top as f32;
        }
        let w = self.lp_freq as f64 * ((2.0 * std::f64::consts::PI / fs) / factor as f64);
        let s = w.sin();
        let c = w.cos();
        for b in &mut self.lpf {
            b.low_pass(s, c);
        }
    }

    /// `harmor` (FUN_0071f650): `x` may be modified, `y` receives the shaped block.
    pub fn process(&mut self, x: &mut [f32], y: &mut [f32], n: usize, algo: i32) {
        let m = 2 * n;
        let mut b34 = vec![0.0f32; m];
        let mut b1c = vec![0.0f32; m];
        self.dry.mul_glide(x, &mut b34, n);
        add_bias(x, n, &mut self.bias, self.harmor_scale, algo);
        let src = x.to_vec();
        self.pre.mul_glide(&src, x, n);
        let sub = algo - 2;
        for i in 0..m {
            b1c[i] = harmor_shape(sub, x[i], self.bitjam_k, self.bitjam_inv_k);
        }
        if sub == 8 {
            let mut scratch = vec![0.0f32; m];
            self.bias.ramp(&mut scratch, n);
            for i in 0..m {
                let mut s = x[i] + scratch[i];
                b1c[i] = (s as f64).tanh() as f32 * b1c[i];
                s = scratch[i] + s;
                b1c[i] = (s as f64).tanh() as f32 * b1c[i];
            }
        }
        if sub == 9 {
            self.bias.add_mul_glide(x, &mut b1c, n);
        }
        self.wet.add_mul_glide(&b1c, &mut b34, n);
        y[..m].copy_from_slice(&b34);
        if self.low_pass_on {
            for b in &mut self.lpf {
                b.process(y, n);
            }
        }
    }
}

/// The module filter's trapezoidal state-variable filter (FUN_00716690 design, FUN_00716500 tick).
#[derive(Clone, Debug)]
pub struct Svf {
    pub pi_over_fs: f32,
    pub a1: f32,
    pub a2: f32,
    pub a3: f32,
    pub m0: f32,
    pub m1: f32,
    pub m2: f32,
    pub ic1: [f32; 2],
    pub ic2: [f32; 2],
}

impl Default for Svf {
    fn default() -> Self {
        Self {
            pi_over_fs: (std::f64::consts::PI / 44100.0) as f32,
            a1: 0.0,
            a2: 0.0,
            a3: 0.0,
            m0: 0.0,
            m1: 0.0,
            m2: 0.0,
            ic1: [0.0; 2],
            ic2: [0.0; 2],
        }
    }
}

impl Svf {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_rate(&mut self, rate: f64) {
        self.pi_over_fs = (std::f64::consts::PI / rate) as f32;
    }

    fn coef(&mut self, g: f32, k: f32) {
        self.a1 = 1.0 / (g * (g + k) + 1.0);
        self.a2 = g * self.a1;
        self.a3 = g * self.a2;
    }

    /// Mode: 0 low pass, 1 high pass, 2 band pass, 3 notch, 4 peak, 6 low shelf, 7 high shelf, 8 all pass.
    pub fn design(&mut self, mode: i32, f: f32, k: f32, gain: f32) {
        let w = f * self.pi_over_fs;
        match mode {
            0 => {
                self.coef((w as f64).tan() as f32, k);
                self.m0 = 0.0;
                self.m1 = 0.0;
                self.m2 = gain;
            }
            1 => {
                self.coef((w as f64).tan() as f32, k);
                self.m0 = gain;
                self.m1 = -k * gain;
                self.m2 = -gain;
            }
            2 => {
                self.coef((w as f64).tan() as f32, k);
                self.m0 = 0.0;
                self.m1 = gain;
                self.m2 = 0.0;
            }
            3 => {
                self.coef((w as f64).tan() as f32, k);
                self.m0 = gain;
                self.m1 = -k * gain;
                self.m2 = 0.0;
            }
            4 => {
                self.coef((w as f64).tan() as f32, k);
                self.m0 = gain;
                self.m1 = -k * gain;
                self.m2 = gain * -2.0;
            }
            6 => {
                let a = d_power(10.0, (gain / 40.0) as f64) as f32;
                let t = (w as f64).tan() as f32;
                let g = (t as f64 / (a as f64).sqrt()) as f32;
                self.coef(g, k);
                self.m0 = 1.0;
                self.m1 = k * (a - 1.0);
                self.m2 = a * a - 1.0;
            }
            7 => {
                let a = d_power(10.0, (gain / 40.0) as f64) as f32;
                let t = (w as f64).tan() as f32;
                let g = (t as f64 * (a as f64).sqrt()) as f32;
                self.coef(g, k);
                self.m0 = a * a;
                self.m1 = k * (1.0 - a) * a;
                self.m2 = 1.0 - a * a;
            }
            8 => {
                self.coef((w as f64).tan() as f32, k);
                self.m0 = 1.0;
                self.m1 = (k as f64 * -2.0) as f32;
                self.m2 = 0.0;
            }
            _ => {}
        }
    }

    pub fn tick(&mut self, c: usize, x: f32) -> f32 {
        let v3 = x - self.ic2[c];
        let v1 = self.a1 * self.ic1[c] + self.a2 * v3;
        let v2 = (self.ic2[c] + self.a2 * self.ic1[c]) + self.a3 * v3;
        self.ic1[c] = v1 * 2.0 - self.ic1[c];
        self.ic2[c] = v2 * 2.0 - self.ic2[c];
        (self.m0 * x + self.m1 * v1) + self.m2 * v2
    }
}

/// The one-pole low/high pass (FUN_007183c0 / FUN_00718300 design, FUN_007184d0 tick).
#[derive(Clone, Debug, Default)]
pub struct OnePole {
    pub pi_over_fs: f32,
    pub b0: f32,
    pub b1: f32,
    pub a: f32,
    pub y: [f32; 2],
    pub x1: [f32; 2],
}

impl OnePole {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_rate(&mut self, rate: f64) {
        self.pi_over_fs = ((1.0 / rate) * std::f64::consts::PI) as f32;
    }

    pub fn design(&mut self, high: bool, f: f32) {
        let g = ((f * self.pi_over_fs) as f64).tan() as f32;
        let d = g + 1.0;
        if high {
            self.b0 = (1.0 / d as f64) as f32;
            self.b1 = -self.b0;
        } else {
            self.b0 = g / d;
            self.b1 = self.b0;
        }
        self.a = (-((g as f64 - 1.0) / d as f64)) as f32;
    }

    pub fn tick(&mut self, c: usize, x: f32) -> f32 {
        let v = (x * self.b0 + self.x1[c] * self.b1) + self.y[c] * self.a;
        self.y[c] = v;
        self.x1[c] = x;
        v
    }
}

/// The comb filters' delay lines (FUN_007185e0: 16384 floats, linear interpolation).
#[derive(Clone, Debug)]
pub struct CombLine {
    pub buf: Vec<f32>,
    pub w: i32,
}

impl Default for CombLine {
    fn default() -> Self {
        Self { buf: vec![0.0; 16384], w: 0 }
    }
}

impl CombLine {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn read(&self, d: f32) -> f32 {
        let i = d as f64 as i32;
        let fr = d - i as f32;
        let a = self.buf[((self.w - i) & 16383) as usize];
        let b = self.buf[((self.w - i - 1) & 16383) as usize];
        let t = (b * fr) as f64;
        (a as f64 * (1.0 - fr as f64) + t) as f32
    }

    pub fn write(&mut self, v: f32) {
        self.buf[self.w as usize] = v;
        self.w = (self.w + 1) & 16383;
    }
}

/// The "Alt" filters (FUN_00716ec0 class): a ×4 oversampled state-variable loop with a soft clipper in its feedback.
#[derive(Clone, Debug)]
pub struct AltSvf {
    pub inv_fs: f32,
    pub step: f32,
    pub res: f32,
    pub f: f32,
    pub f_cur: f32,
    pub f_step: f32,
    pub drive: f32,
    pub clip_amt: f32,
    pub w_lp: f32,
    pub w_bp: f32,
    pub w_hp: f32,
    pub x1: [f32; 2],
    pub hp: [f32; 2],
    pub bp: [f32; 2],
    pub lp: [f32; 2],
}

impl Default for AltSvf {
    fn default() -> Self {
        Self {
            inv_fs: 0.0,
            step: 0.03125,
            res: 0.0,
            f: 0.0,
            f_cur: 0.0,
            f_step: 0.0,
            drive: 4.0,
            clip_amt: 0.0,
            w_lp: 1.0,
            w_bp: 1.0,
            w_hp: 1.0,
            x1: [0.0; 2],
            hp: [0.0; 2],
            bp: [0.0; 2],
            lp: [0.0; 2],
        }
    }
}

impl AltSvf {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_rate(&mut self, rate: f64) {
        self.inv_fs = (1.0 / (rate as f32) as f64) as f32;
        self.step = 0.03125;
    }

    /// FUN_007176b0.
    pub fn design(&mut self, freq: f32, r: f32, jump: bool) {
        self.res = (r as f64 * 0.5) as f32;
        self.f = (freq as f64 * 6.283 * self.inv_fs as f64 * 0.25) as f32;
        self.drive = (self.clip_amt as f64 * 4.0 + 4.0) as f32;
        if jump {
            self.f_cur = self.f;
        }
        self.f_step = (self.f - self.f_cur) * self.step;
    }

    /// FUN_00717570.
    pub fn clip(x: f32) -> f32 {
        if x as f64 > 2.0 {
            return 1.0;
        }
        if (x as f64) < -2.0 {
            return -1.0;
        }
        let y = (x as f64 * 0.5) as f32;
        (y as f64 * (2.0 - (y as f64).abs())) as f32
    }

    /// FUN_00717090.
    pub fn tick(&mut self, c: usize, x: f32) -> f32 {
        let g = self.f_cur;
        let xp = self.x1[c];
        let d4 = xp as f64 * 0.75;
        let d7 = x as f64 * 0.25;
        let d5 = xp as f64 * 0.5;
        let d8 = x as f64 * 0.5;
        let d6 = xp as f64 * 0.25;
        let d9 = x as f64 * 0.75;
        self.x1[c] = x;
        for input in [xp, (d4 + d7) as f32, (d5 + d8) as f32, (d6 + d9) as f32] {
            self.hp[c] = (input - self.lp[c]) - self.bp[c];
            let s = Self::clip(self.bp[c] * self.drive);
            self.hp[c] += self.res * s;
            self.bp[c] += g * self.hp[c];
            self.lp[c] += g * self.bp[c];
        }
        (self.lp[c] * self.w_lp + self.hp[c] * self.w_hp) + self.bp[c] * self.w_bp
    }
}

/// "Low pass 24 Alt" (FUN_00717790 class): a four-pole state-space low pass in double.
#[derive(Clone, Debug)]
pub struct Ladder4 {
    pub fs: f64,
    pub m: [[f64; 4]; 5],
    pub s: [[f64; 4]; 2],
    pub dc: [f64; 2],
}

impl Default for Ladder4 {
    fn default() -> Self {
        Self { fs: 44100.0, m: [[0.0; 4]; 5], s: [[0.0; 4]; 2], dc: [0.0; 2] }
    }
}

impl Ladder4 {
    pub fn new() -> Self {
        Self::default()
    }

    /// FUN_00717d30.
    pub fn design(&mut self, f_in: f32, r: f32) {
        let mut f = f_in;
        if f as f64 > 20000.0 {
            f = 20000.0;
        }
        let mut a = (f as f64 * 6.25) / (self.fs * 4096.0);
        a = a.clamp(0.0, 1.0);
        let b = 1.0 - a;
        let q = -((r as f64 * 4.05) as f32) as f64;
        self.m = [[0.0; 4]; 5];
        self.m[0][0] = b;
        self.m[3][0] = q * a;
        self.m[4][0] = a;
        self.m[0][1] = b * a;
        self.m[1][1] = b;
        self.m[3][1] = q * a * a;
        self.m[4][1] = a * a;
        self.m[0][2] = b * a * a;
        self.m[1][2] = b * a;
        self.m[2][2] = b;
        self.m[3][2] = q * a * a * a;
        self.m[4][2] = a * a * a;
        self.m[0][3] = b * a * a * a;
        self.m[1][3] = b * a * a;
        self.m[2][3] = b * a;
        self.m[3][3] = b + q * a * a * a * a;
        self.m[4][3] = a * a * a * a;
        for _ in 0..12 {
            let old = self.m;
            let mut nn = [[0.0f64; 4]; 5];
            for j in 0..4 {
                for r2 in 0..4 {
                    nn[r2][j] = ((old[r2][0] * old[0][j] + old[r2][1] * old[1][j]) + old[r2][2] * old[2][j]) + old[r2][3] * old[3][j];
                }
                nn[4][j] = (((old[4][0] * old[0][j] + old[4][1] * old[1][j]) + old[4][2] * old[2][j]) + old[4][3] * old[3][j]) + old[4][j];
            }
            self.m = nn;
        }
    }

    /// FUN_00717920.
    pub fn tick(&mut self, c: usize, x: f32) -> f32 {
        let u = ((x + 0.349999994f32) * 0.200000003f32) as f64;
        let o = self.s[c];
        let (m, t) = (&self.m, &mut self.s[c]);
        t[0] = (((o[0] * m[0][0] + o[1] * m[1][0]) + o[2] * m[2][0]) + o[3] * m[3][0]) + u * m[4][0];
        t[1] = (((o[0] * m[0][1] + o[1] * m[1][1]) + o[2] * m[2][1]) + o[3] * m[3][1]) + u * m[4][1];
        t[2] = (((o[0] * m[0][2] + o[1] * m[1][2]) + o[2] * m[2][2]) + o[3] * m[3][2]) + u * m[4][2];
        t[3] = (((o[0] * m[0][3] + o[1] * m[1][3]) + o[2] * m[2][3]) + o[3] * m[3][3]) + u * m[4][3];
        let y = t[3] / 0.200000003f32 as f64;
        t[0] = t[0] / (t[0] * t[0] + 1.0);
        self.dc[c] += (y - self.dc[c]) * 0.005;
        (y - self.dc[c]) as f32
    }
}

/// One two-pole formant resonator of the Vowel filter (FUN_00718d30 / FUN_00718cc0).
#[derive(Clone, Copy, Debug)]
pub struct VowelRes {
    pub f: f32,
    pub q: f32,
    pub sr: f32,
    pub b0: f32,
    pub a1: f32,
    pub a2: f32,
    pub x1: f32,
    pub x2: f32,
    pub y1: f32,
    pub y2: f32,
}

impl Default for VowelRes {
    fn default() -> Self {
        Self { f: -1.0, q: -1.0, sr: -1.0, b0: 0.0, a1: 0.0, a2: 0.0, x1: 0.0, x2: 0.0, y1: 0.0, y2: 0.0 }
    }
}

impl VowelRes {
    pub fn design(&mut self, nf: f32, nq: f32, nsr: f32) {
        if nf == self.f && nq == self.q && nsr == self.sr {
            return;
        }
        self.f = nf;
        self.q = nq;
        self.sr = nsr;
        let w = (self.f as f64 * 6.28318530717959) / self.sr as f64;
        let sn = w.sin();
        let cs = w.cos();
        self.b0 = (sn / 2.0) as f32;
        self.a1 = (cs * 2.0) as f32;
        self.a2 = (1.0 - sn / (self.q as f64 * 2.0)) as f32;
        let d = sn / (self.q as f64 * 2.0) + 1.0;
        self.b0 = (self.b0 as f64 / d) as f32;
        self.a1 = (self.a1 as f64 / d) as f32;
        self.a2 = (self.a2 as f64 / d) as f32;
    }

    pub fn tick(&mut self, x: f32) -> f32 {
        let xo = self.x2;
        let yo = self.y2;
        self.x2 = self.x1;
        self.x1 = x;
        self.y2 = self.y1;
        self.y1 = (self.b0 * (x - xo) + self.a1 * self.y1) - self.a2 * yo;
        self.y1
    }
}

/// "Vowel" (FUN_00718ea0 class): eight two-pole formant resonators per channel.
#[derive(Clone, Debug)]
pub struct Vowel {
    pub sr: f32,
    pub pos: f32,
    pub res: f32,
    pub l: [VowelRes; 8],
    pub r: [VowelRes; 8],
}

impl Default for Vowel {
    fn default() -> Self {
        Self { sr: 44100.0, pos: 0.0, res: 0.0, l: [VowelRes::default(); 8], r: [VowelRes::default(); 8] }
    }
}

const VOWEL_TABLES: [[f32; 8]; 3] = [
    [250.0, 700.0, 2500.0, 3500.0, 4200.0, 8500.0, 10000.0, 12000.0],
    [700.0, 1250.0, 2500.0, 3500.0, 4200.0, 8500.0, 10000.0, 12000.0],
    [250.0, 2500.0, 2700.0, 3500.0, 4200.0, 8500.0, 10000.0, 12000.0],
];

impl Vowel {
    pub fn new() -> Self {
        Self::default()
    }

    /// FUN_00719100.
    pub fn tick(&mut self, out_l: &mut f32, out_r: &mut f32) {
        let scale = d_power(2.0, (self.res as f64 - 0.5) * 1.7) as f32;
        let q3 = self.pos as f64 * 3.0;
        let mut idx = q3 as i32;
        let fr = (q3 - idx as f64) as f32;
        if idx > 2 {
            idx = 0;
        }
        let (mut wa, mut wb, mut wc) = (0.0f32, 0.0f32, 0.0f32);
        if (0..1).contains(&idx) {
            wa = (1.0 - fr as f64) as f32;
            wb = fr;
        }
        if (1..2).contains(&idx) {
            wb = (1.0 - fr as f64) as f32;
            wc = fr;
        }
        if (2..3).contains(&idx) {
            wc = (1.0 - fr as f64) as f32;
            wa = fr;
        }
        let (inp_l, inp_r) = (*out_l, *out_r);
        let (mut al, mut ar) = (0.0f32, 0.0f32);
        for i in 0..8 {
            let f = ((wa * VOWEL_TABLES[0][i] + wb * VOWEL_TABLES[1][i]) + wc * VOWEL_TABLES[2][i]) * scale;
            self.l[i].design(f, 12.0, self.sr);
            self.r[i].design(f, 12.0, self.sr);
            let g = (1.0 - (idx as f64 / 8.0) as f32 as f64) as f32;
            al += self.l[i].tick(inp_l) * g;
            ar += self.r[i].tick(inp_r) * g;
        }
        *out_l = ((inp_l as f64 * (1.0 - 1.0f32 as f64)) + (1.0f32 as f64 * al as f64)) as f32;
        *out_r = ((inp_r as f64 * (1.0 - 1.0f32 as f64)) + (1.0f32 as f64 * ar as f64)) as f32;
        *out_l *= 0.5;
        *out_r *= 0.5;
    }
}

/// "Phaser 1/2/3" (FUN_007195b0 class): all-pass SVF stages swept by a triangle LFO.
#[derive(Clone, Debug)]
pub struct Phaser {
    pub sr: f32,
    pub mix: f32,
    pub rate_v: f32,
    pub cut: f32,
    pub fb: f32,
    pub res: f32,
    pub depth: f32,
    pub offset: f32,
    pub hp_v: f32,
    pub out_stage: i32,
    pub fb_stage: i32,
    pub min_stages: i32,
    pub sync: bool,
    pub inc: f32,
    pub phase: f32,
    pub q: f32,
    pub fb_l: f32,
    pub fb_r: f32,
    pub st_l: [Svf; 6],
    pub st_r: [Svf; 6],
    pub hp_l: OnePole,
    pub hp_r: OnePole,
}

impl Default for Phaser {
    fn default() -> Self {
        Self::new()
    }
}

impl Phaser {
    pub fn new() -> Self {
        let mut p = Self {
            sr: 44100.0,
            mix: 0.5,
            rate_v: 0.0,
            cut: 0.0,
            fb: 0.0,
            res: 0.0,
            depth: 0.0,
            offset: 0.0,
            hp_v: 0.0,
            out_stage: 0,
            fb_stage: 4,
            min_stages: 4,
            sync: false,
            inc: 0.0,
            phase: 0.0,
            q: 0.0,
            fb_l: 0.0,
            fb_r: 0.0,
            st_l: [Svf::default(), Svf::default(), Svf::default(), Svf::default(), Svf::default(), Svf::default()],
            st_r: [Svf::default(), Svf::default(), Svf::default(), Svf::default(), Svf::default(), Svf::default()],
            hp_l: OnePole::default(),
            hp_r: OnePole::default(),
        };
        for (i, v) in [0.5f32, 0.5, 0.75, 0.5, 0.0].iter().enumerate() {
            p.set(i as i32, *v);
        }
        p.set_hp(300.0);
        p
    }

    /// FUN_00719b80.
    fn interp(t: &[f32], x: f32) -> f32 {
        let i = x as f64 as i32;
        let fr = x - i as f32;
        (t[i as usize] as f64 * (1.0 - fr as f64) + (t[i as usize + 1] * fr) as f64) as f32
    }

    /// FUN_0071a890.
    pub fn set_rate(&mut self, rate: f64) {
        self.sr = rate as f32;
        self.set_rate_ctl(self.rate_v);
        for k in 0..6 {
            self.st_l[k].set_rate(self.sr as f64);
            self.st_r[k].set_rate(self.sr as f64);
        }
        self.hp_l.set_rate(self.sr as f64);
        self.hp_r.set_rate(self.sr as f64);
        self.set_hp(self.hp_v);
    }

    /// FUN_0071a840.
    pub fn set_rate_ctl(&mut self, v: f32) {
        const RATES: [f32; 10] = [576.289978, 26.9599991, 8.88000011, 4.0, 1.84000003, 0.879999995, 0.400000006, 0.147, 0.0199999996, 1.0];
        self.rate_v = v;
        let per = Self::interp(&RATES, (v as f64 * 7.99999) as f32);
        self.inc = (1.0 / (per as f64 * self.sr as f64)) as f32;
    }

    /// FUN_0071a500.
    pub fn set_hp(&mut self, v: f32) {
        self.hp_v = v;
        let f = ((v * v * v * 990.0f32) as f64 + 10.0) as f32;
        self.hp_l.design(true, f);
        self.hp_r.design(true, f);
    }

    fn stages6(v: f32) -> i32 {
        (v.clamp(0.0, 1.0) as f64 * 6.0).round_ties_even() as i32
    }

    /// FUN_0071a650.
    pub fn set(&mut self, i: i32, v: f32) {
        match i {
            0 => self.mix = v,
            1 => self.set_rate_ctl(v),
            2 => self.cut = v,
            3 => self.out_stage = (Self::stages6(v) + 1).clamp(1, 6) - 1,
            4 => self.fb = (-0.727999985f32 as f64 + 0.727999985f32 as f64 * 2.0 * v as f64) as f32,
            5 => self.res = v,
            6 => self.depth = v * 0.85,
            9 => self.offset = v,
            11 => self.set_hp(v),
            12 => self.sync = v as f64 >= 0.5,
            13 => self.fb_stage = Self::stages6(v).clamp(0, 5),
            _ => {}
        }
    }

    /// FUN_0071ab70.
    pub fn preset(&mut self, which: i32) {
        const P: [[f32; 14]; 3] = [
            [1.0, 0.0, 0.462, 0.436, 0.0, 0.5, 0.0, 0.0, 1.0, 0.0, 0.839, 0.19, 0.0, 0.63],
            [1.0, 0.0, 0.5065, 0.4166, 1.0, 0.5, 0.25, 0.0, 1.0, 0.0, 0.5, 0.19, 0.0, 0.459],
            [1.0, 0.0, 0.5, 1.0, 0.0, 0.5, 0.0, 0.0, 1.0, 0.0, 0.37, 0.0, 1.0, 1.0],
        ];
        for (i, v) in P[which as usize].iter().enumerate() {
            self.set(i as i32, *v);
        }
    }

    fn stage(&mut self, right: bool, x_in: f32, n: i32) -> f32 {
        let (st, fb_state) = if right { (&mut self.st_r, &mut self.fb_r) } else { (&mut self.st_l, &mut self.fb_l) };
        let mut tap = 0.0f32;
        let mut x = x_in + *fb_state * self.fb;
        for k in 0..n {
            x = st[k as usize].tick(0, x);
            if k == self.out_stage {
                tap = x;
            }
            if k == self.fb_stage {
                *fb_state = x;
            }
        }
        tap
    }

    fn sweep_freq(&self, tri: f32) -> f32 {
        let c = (self.cut as f64 + (1.0 - self.cut as f64) * tri as f64 * self.depth as f64) as f32;
        let mut f = d_power(2.0, ((c as f64 * 0.925) as f32 * 10.0208330f32) as f64) * 28.5;
        if f > 22000.0 {
            f = 22000.0;
        }
        f as f32
    }

    /// FUN_00719c70.
    pub fn tick(&mut self, out_l: &mut f32, out_r: &mut f32, bpm: f64) {
        const QS: [f32; 5] = [3.0, 1.60000002, 0.832000017, 0.5, 0.349999994];
        self.q = Self::interp(&QS, (self.res as f64 * 3.9999) as f32);
        if self.sync {
            let len: i32 = 1;
            self.phase = (self.phase as f64
                + 1.0 / ((1.0 / (bpm / 60.0)) * ((len as f32) as f64 / 192.0) * self.sr as f64)) as f32;
        } else {
            self.phase += self.inc;
        }
        self.phase -= (self.phase as f64 as i64) as f32;
        let mut t = self.phase + self.offset;
        t -= (t as f64 as i64) as f32;
        let tri = if (t as f64) < 0.5 { (t as f64 * 2.0) as f32 } else { (2.0 - t as f64 * 2.0) as f32 };
        let n = self.min_stages.max(self.fb_stage + 1);
        let k = (1.0 / self.q as f64) as f32;
        let fl = self.sweep_freq(tri);
        self.st_l[0].design(8, fl, k, 1.0);
        for s2 in 1..n as usize {
            let (a1, a2, a3, m0, m1, m2) = (self.st_l[0].a1, self.st_l[0].a2, self.st_l[0].a3, self.st_l[0].m0, self.st_l[0].m1, self.st_l[0].m2);
            self.st_l[s2].a1 = a1;
            self.st_l[s2].a2 = a2;
            self.st_l[s2].a3 = a3;
            self.st_l[s2].m0 = m0;
            self.st_l[s2].m1 = m1;
            self.st_l[s2].m2 = m2;
        }
        let inp_l = *out_l;
        let tap = self.stage(false, inp_l, n);
        let w = (inp_l as f64 * (1.0 - self.mix as f64) + tap as f64 * self.mix as f64) as f32;
        *out_l = self.hp_l.tick(0, w);
        let fr = self.sweep_freq(tri);
        self.st_r[0].design(8, fr, k, 1.0);
        for s2 in 1..n as usize {
            let (a1, a2, a3, m0, m1, m2) = (self.st_r[0].a1, self.st_r[0].a2, self.st_r[0].a3, self.st_r[0].m0, self.st_r[0].m1, self.st_r[0].m2);
            self.st_r[s2].a1 = a1;
            self.st_r[s2].a2 = a2;
            self.st_r[s2].a3 = a3;
            self.st_r[s2].m0 = m0;
            self.st_r[s2].m1 = m1;
            self.st_r[s2].m2 = m2;
        }
        let inp_r = *out_r;
        let tap = self.stage(true, inp_r, n);
        let w = (inp_r as f64 * (1.0 - self.mix as f64) + tap as f64 * self.mix as f64) as f32;
        *out_r = self.hp_r.tick(0, w);
    }
}

/// One smoothed control of the module filter (cutoff / resonance).
#[derive(Clone, Copy, Debug, Default)]
pub struct FilterEnt {
    pub on: bool,
    pub target: f32,
    pub cur: f32,
}

/// The Distructor module filter (FUN_0071cf80): types 0…21, the rest passes through and returns false.
#[derive(Clone, Debug)]
pub struct DistructorFilter {
    pub type_: i32,
    pub smooth: bool,
    pub fs: f64,
    pub par: [f32; 5],
    pub ent: [FilterEnt; 3],
    pub smooth_k: f64,
    pub svf: Svf,
    pub svf_a: Svf,
    pub svf_b: Svf,
    pub one: OnePole,
    pub comb_l: CombLine,
    pub comb_r: CombLine,
    pub comb_cut: f32,
    pub comb_gain: f32,
    pub alt: AltSvf,
    pub ladder: Ladder4,
    pub vowel: Vowel,
    pub phasers: [Phaser; 3],
}

impl Default for DistructorFilter {
    fn default() -> Self {
        Self {
            type_: 0,
            smooth: true,
            fs: 44100.0,
            par: [0.0, 0.5, 0.5, 0.0, 0.0],
            ent: [FilterEnt::default(); 3],
            smooth_k: 0.0,
            svf: Svf::default(),
            svf_a: Svf::default(),
            svf_b: Svf::default(),
            one: OnePole::default(),
            comb_l: CombLine::default(),
            comb_r: CombLine::default(),
            comb_cut: 0.5,
            comb_gain: 0.0,
            alt: AltSvf::default(),
            ladder: Ladder4::default(),
            vowel: Vowel::default(),
            phasers: [Phaser::new(), Phaser::new(), Phaser::new()],
        }
    }
}

impl DistructorFilter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_rate(&mut self, rate: f64) {
        self.fs = rate;
        self.smooth_k = 1.0 - d_power(1.0 - 0.9, 1.0 / (0.01 * (rate / 1.0)));
        self.svf.set_rate(rate);
        self.svf_a.set_rate(rate);
        self.svf_b.set_rate(rate);
        self.one.set_rate(rate);
        self.alt.set_rate(rate);
        self.ladder.fs = rate;
        self.vowel.sr = rate as f32;
        for (k, ph) in self.phasers.iter_mut().enumerate() {
            *ph = Phaser::new();
            ph.set_rate(44100.0);
            ph.preset(0);
            ph.set(6, 44100.0);
            ph.preset(k as i32);
            ph.set_rate(rate);
        }
    }

    /// FUN_0071d940.
    pub fn set_param(&mut self, i: usize, v: f32) {
        self.par[i] = v;
        if i == 1 || i == 2 {
            let e = &mut self.ent[i];
            if e.on {
                e.target = v;
            } else {
                e.on = true;
                e.target = v;
                e.cur = v;
            }
        }
    }

    /// FUN_00715400.
    pub fn step_smoothers(&mut self) {
        for e in &mut self.ent {
            if e.on && e.cur != e.target {
                e.cur = (e.cur as f64 + (e.target as f64 - e.cur as f64) * self.smooth_k) as f32;
                if (e.cur as f64 - e.target as f64).abs() < 0.0001 {
                    e.cur = e.target;
                }
            }
        }
    }

    pub fn cut_value(&self) -> f32 {
        if self.smooth { self.ent[1].cur } else { self.par[1] }
    }

    /// FUN_0071b740.
    pub fn freq(&self) -> f32 {
        (d_power(2.0, (self.cut_value() * 10.0f32) as f64) * 20.0) as f32
    }

    /// FUN_0071b6e0.
    pub fn damp_law(r: f32) -> f32 {
        (1.0 - r as f64 * 0.99) as f32
    }

    /// FUN_0071b710.
    pub fn notch_law(r: f32) -> f32 {
        (1.0 - r as f64 * 0.792) as f32
    }

    /// FUN_0071b6b0.
    pub fn gain_law(r: f32) -> f32 {
        (r as f64 * 40.0 + -20.0) as f32
    }

    fn design_svf(&mut self, mode: i32, law: fn(f32) -> f32, shelf: bool) {
        let v = law(self.par[2]);
        if shelf {
            self.svf.design(mode, self.freq(), 1.0, v);
        } else {
            self.svf.design(mode, self.freq(), v, 1.0);
        }
    }

    /// FUN_0071b910.
    pub fn run_svf(&mut self, mode: i32, law: fn(f32) -> f32, shelf: bool, x: &[f32], y: &mut [f32], n: usize) {
        if !self.smooth {
            self.design_svf(mode, law, shelf);
        }
        for i in 0..n {
            if self.smooth {
                self.step_smoothers();
                self.design_svf(mode, law, shelf);
            }
            y[2 * i] = self.svf.tick(0, x[2 * i]);
            y[2 * i + 1] = self.svf.tick(1, x[2 * i + 1]);
        }
    }

    /// FUN_0071bcb0.
    pub fn run_one_pole(&mut self, low: bool, x: &[f32], y: &mut [f32], n: usize) {
        if !self.smooth {
            let f = self.freq();
            self.one.design(!low, f);
        }
        for i in 0..n {
            if self.smooth {
                self.step_smoothers();
                let f = self.freq();
                self.one.design(!low, f);
            }
            y[2 * i] = self.one.tick(0, x[2 * i]);
            y[2 * i + 1] = self.one.tick(1, x[2 * i + 1]);
        }
    }

    fn design_four_pole(&mut self, mode: i32, r: f32) {
        let mut q = (1.0 / Self::damp_law(r) as f64) as f32;
        q = (q as f64).sqrt() as f32;
        let k = (1.0 / q as f64) as f32;
        let f = self.freq();
        self.svf_a.design(mode, f, (k as f64 * 2.0) as f32, 1.0);
        self.svf_b.design(mode, f, (k as f64 * 2.0) as f32, 1.0);
    }

    /// FUN_0071be70.
    pub fn run_four_pole(&mut self, mode: i32, x: &[f32], y: &mut [f32], n: usize) {
        if !self.smooth {
            let r = self.par[2];
            self.design_four_pole(mode, r);
        }
        for i in 0..n {
            if self.smooth {
                self.step_smoothers();
                let r = self.ent[2].cur;
                self.design_four_pole(mode, r);
            }
            let l = self.svf_a.tick(0, x[2 * i]);
            let r = self.svf_a.tick(1, x[2 * i + 1]);
            y[2 * i] = self.svf_b.tick(0, l);
            y[2 * i + 1] = self.svf_b.tick(1, r);
        }
    }

    /// FUN_0071c6e0.
    pub fn run_alt(&mut self, wl: f32, wb: f32, wh: f32, x: &[f32], y: &mut [f32], n: usize) {
        self.alt.w_lp = wl;
        self.alt.w_bp = wb;
        self.alt.w_hp = wh;
        if !self.smooth {
            let (f, r) = (self.freq(), self.par[2]);
            self.alt.design(f, r * 1.0, true);
        }
        for i in 0..n {
            if self.smooth {
                self.step_smoothers();
                let (f, r) = (self.freq(), self.ent[2].cur);
                self.alt.design(f, r * 1.0, true);
            }
            y[2 * i] = self.alt.tick(0, x[2 * i]);
            y[2 * i + 1] = self.alt.tick(1, x[2 * i + 1]);
        }
    }

    /// FUN_0071cd00.
    pub fn run_comb(&mut self, feed_forward: bool, x: &[f32], y: &mut [f32], n: usize) {
        if !self.smooth {
            self.comb_cut = self.par[1];
            self.comb_gain = (self.par[2] as f64 * 0.95) as f32;
        }
        for i in 0..n {
            if self.smooth {
                self.step_smoothers();
                self.comb_cut = self.ent[1].cur;
                self.comb_gain = (self.ent[2].cur as f64 * 0.95) as f32;
            }
            let d = (self.comb_cut as f64 * self.fs * 0.05f32 as f64 + 1.0) as f32;
            let (mut l, mut r) = (x[2 * i], x[2 * i + 1]);
            if !feed_forward {
                l += self.comb_l.read(d) * self.comb_gain;
                r += self.comb_r.read(d) * self.comb_gain;
                self.comb_l.write(l);
                self.comb_r.write(r);
            } else {
                self.comb_l.write(l);
                self.comb_r.write(r);
                l += self.comb_l.read(d) * self.comb_gain;
                r += self.comb_r.read(d) * self.comb_gain;
            }
            y[2 * i] = l;
            y[2 * i + 1] = r;
        }
    }

    /// FUN_0071be70's ladder sibling (runLadder).
    pub fn run_ladder(&mut self, x: &[f32], y: &mut [f32], n: usize) {
        if !self.smooth {
            let (f, r) = (self.freq(), self.par[2]);
            self.ladder.design(f, r * 1.0);
        }
        for i in 0..n {
            if self.smooth {
                self.step_smoothers();
                let (f, r) = (self.freq(), self.ent[2].cur);
                self.ladder.design(f, r * 1.0);
            }
            y[2 * i] = self.ladder.tick(0, x[2 * i]);
            y[2 * i + 1] = self.ladder.tick(1, x[2 * i + 1]);
        }
    }

    /// runVowel.
    pub fn run_vowel(&mut self, x: &[f32], y: &mut [f32], n: usize) {
        if !self.smooth {
            self.vowel.pos = self.par[1];
            self.vowel.res = self.par[2];
        }
        for i in 0..n {
            if self.smooth {
                self.step_smoothers();
                self.vowel.pos = self.ent[1].cur;
                self.vowel.res = self.ent[2].cur;
            }
            let (mut l, mut r) = (x[2 * i], x[2 * i + 1]);
            self.vowel.tick(&mut l, &mut r);
            y[2 * i] = l;
            y[2 * i + 1] = r;
        }
    }

    /// FUN_0071b800.
    pub fn run_phaser(&mut self, k: usize, x: &[f32], y: &mut [f32], n: usize) {
        if !self.smooth {
            let (a, b) = (self.par[1], self.par[2]);
            self.phasers[k].set(2, a);
            self.phasers[k].set(5, b);
        }
        for i in 0..n {
            if self.smooth {
                self.step_smoothers();
                let (a, b) = (self.ent[1].cur, self.ent[2].cur);
                self.phasers[k].set(2, a);
                self.phasers[k].set(5, b);
            }
            let (mut l, mut r) = (x[2 * i], x[2 * i + 1]);
            self.phasers[k].tick(&mut l, &mut r, 60.0);
            y[2 * i] = l;
            y[2 * i + 1] = r;
        }
    }

    /// FUN_0071cf80; false for the types LYNX does not run (the signal passes unchanged).
    pub fn process(&mut self, x: &[f32], y: &mut [f32], n: usize) -> bool {
        y[..2 * n].copy_from_slice(&x[..2 * n]);
        match self.type_ {
            0 => self.run_one_pole(true, x, y, n),
            1 => self.run_one_pole(false, x, y, n),
            2 => self.run_svf(0, Self::damp_law, false, x, y, n),
            3 => self.run_svf(1, Self::damp_law, false, x, y, n),
            4 => self.run_svf(2, Self::damp_law, false, x, y, n),
            5 => self.run_four_pole(0, x, y, n),
            6 => self.run_four_pole(1, x, y, n),
            7 => self.run_svf(3, Self::notch_law, false, x, y, n),
            8 => self.run_alt(1.0, 0.0, 0.0, x, y, n),
            9 => self.run_alt(0.0, 1.0, 0.0, x, y, n),
            10 => self.run_alt(0.0, 0.0, 1.0, x, y, n),
            11 => self.run_ladder(x, y, n),
            12 => self.run_svf(4, Self::damp_law, false, x, y, n),
            13 => self.run_comb(true, x, y, n),
            14 => self.run_comb(false, x, y, n),
            15 => self.run_vowel(x, y, n),
            16 => self.run_phaser(0, x, y, n),
            17 => self.run_phaser(1, x, y, n),
            18 => self.run_phaser(2, x, y, n),
            19 => self.run_svf(6, Self::gain_law, true, x, y, n),
            20 => self.run_svf(7, Self::gain_law, true, x, y, n),
            21 => self.run_svf(8, Self::damp_law, false, x, y, n),
            _ => return false,
        }
        true
    }
}

/// A double-precision complex number (the C++ `std::complex<double>` of the FFT).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cd {
    pub re: f64,
    pub im: f64,
}

impl Cd {
    fn new(re: f64, im: f64) -> Self {
        Self { re, im }
    }
    fn conj(self) -> Self {
        Self { re: self.re, im: -self.im }
    }
    fn add(self, o: Cd) -> Cd {
        Cd::new(self.re + o.re, self.im + o.im)
    }
    fn sub(self, o: Cd) -> Cd {
        Cd::new(self.re - o.re, self.im - o.im)
    }
    fn mul(self, o: Cd) -> Cd {
        Cd::new(self.re * o.re - self.im * o.im, self.re * o.im + self.im * o.re)
    }
}

/// The radix-2 FFT of the cabinet convolver (`Fft`); the inverse is unscaled.
pub struct CabFft {
    n: usize,
    tw: Vec<Cd>,
    rev: Vec<usize>,
}

impl CabFft {
    pub fn new(size: usize) -> Self {
        const PI: f64 = 3.14159265358979323846;
        let n = size;
        let mut tw = vec![Cd::default(); n / 2];
        for k in 0..n / 2 {
            let a = -2.0 * PI * k as f64 / n as f64;
            tw[k] = Cd::new(a.cos(), a.sin());
        }
        let mut bits = 0;
        while (1usize << bits) < n {
            bits += 1;
        }
        let mut rev = vec![0usize; n];
        for i in 0..n {
            let mut r = 0usize;
            for b in 0..bits {
                r |= ((i >> b) & 1) << (bits - 1 - b);
            }
            rev[i] = r;
        }
        Self { n, tw, rev }
    }

    pub fn size(&self) -> usize {
        self.n
    }

    pub fn run(&self, a: &mut [Cd], inverse: bool) {
        let n = self.n;
        for i in 0..n {
            if i < self.rev[i] {
                a.swap(i, self.rev[i]);
            }
        }
        let mut len = 2usize;
        while len <= n {
            let half = len / 2;
            let step = n / len;
            let mut i = 0;
            while i < n {
                for j in 0..half {
                    let mut w = self.tw[j * step];
                    if inverse {
                        w = w.conj();
                    }
                    let u = a[i + j];
                    let v = a[i + j + half].mul(w);
                    a[i + j] = u.add(v);
                    a[i + j + half] = u.sub(v);
                }
                i += len;
            }
            len <<= 1;
        }
    }
}

/// One partitioned level of the cabinet convolver.
pub struct CabLevel {
    pub n: i32,
    pub j0: i32,
    pub parts: i32,
    pub ages: i32,
    pub newest: i32,
    pub fft: CabFft,
    pub hl: Vec<(f32, f32)>,
    pub hr: Vec<(f32, f32)>,
    pub xl: Vec<(f32, f32)>,
    pub xr: Vec<(f32, f32)>,
    pub work: Vec<Cd>,
    pub acc_l: Vec<Cd>,
    pub acc_r: Vec<Cd>,
    pub out: Vec<f32>,
}

/// Spectra of the two real signals packed in `z = a + ib` (bins 0…size/2 of a `size` transform),
/// stored as `complex<float>` pairs as in the C++.
fn cab_split(z: &[Cd], size: usize, a: &mut [(f32, f32)], b: &mut [(f32, f32)]) {
    for k in 0..=size / 2 {
        let zk = z[k];
        let zc = z[(size - k) % size].conj();
        let x = zk.add(zc).mul(Cd::new(0.5, 0.0));
        let y = zk.sub(zc).mul(Cd::new(0.0, -0.5));
        a[k] = (x.re as f32, x.im as f32);
        b[k] = (y.re as f32, y.im as f32);
    }
}

fn cab_step(lv: &mut CabLevel, hist_l: &[f32], hist_r: &[f32], ring: usize, t: i64) {
    let n = lv.n as usize;
    let bins = n + 1;
    let mask = ring as i64 - 1;
    for i in 0..2 * n {
        let q = ((t - 2 * n as i64 + i as i64) & mask) as usize;
        lv.work[i] = Cd::new(hist_l[q] as f64, hist_r[q] as f64);
    }
    lv.fft.run(&mut lv.work, false);
    lv.newest = (lv.newest + lv.ages - 1) % lv.ages;
    let newest = lv.newest as usize;
    let work = lv.work.clone();
    cab_split(&work, 2 * n, &mut lv.xl[newest * bins..], &mut lv.xr[newest * bins..]);
    for v in &mut lv.acc_l {
        *v = Cd::default();
    }
    for v in &mut lv.acc_r {
        *v = Cd::default();
    }
    for p in 0..lv.parts as usize {
        let age = (lv.j0 - 1) as usize + p;
        let slot = (lv.newest as usize + age) % lv.ages as usize;
        for k in 0..bins {
            let xl = lv.xl[slot * bins + k];
            let hl = lv.hl[p * bins + k];
            let xr = lv.xr[slot * bins + k];
            let hr = lv.hr[p * bins + k];
            lv.acc_l[k] = lv.acc_l[k].add(Cd::new(xl.0 as f64, xl.1 as f64).mul(Cd::new(hl.0 as f64, hl.1 as f64)));
            lv.acc_r[k] = lv.acc_r[k].add(Cd::new(xr.0 as f64, xr.1 as f64).mul(Cd::new(hr.0 as f64, hr.1 as f64)));
        }
    }
    for k in 0..=n {
        lv.work[k] = lv.acc_l[k].add(Cd::new(0.0, 1.0).mul(lv.acc_r[k]));
    }
    for k in n + 1..2 * n {
        lv.work[k] = lv.acc_l[2 * n - k].conj().add(Cd::new(0.0, 1.0).mul(lv.acc_r[2 * n - k].conj()));
    }
    lv.fft.run(&mut lv.work, true);
    let inv = 1.0 / (2 * n) as f64;
    for i in 0..n {
        lv.out[i] = (lv.work[n + i].re * inv) as f32;
        lv.out[n + i] = (lv.work[n + i].im * inv) as f32;
    }
}

/// Zero-latency stereo convolution: a direct 128-tap head, then uniformly partitioned
/// overlap-save levels whose partitions never start before their own size.
pub struct CabConvolver {
    pub head_l: Vec<f32>,
    pub head_r: Vec<f32>,
    pub hist_l: Vec<f32>,
    pub hist_r: Vec<f32>,
    pub levels: Vec<CabLevel>,
    pub ring: usize,
    pub t: i64,
}

impl Default for CabConvolver {
    fn default() -> Self {
        Self { head_l: Vec::new(), head_r: Vec::new(), hist_l: Vec::new(), hist_r: Vec::new(), levels: Vec::new(), ring: 256, t: 0 }
    }
}

impl CabConvolver {
    pub fn new() -> Self {
        Self::default()
    }

    pub const HEAD: usize = 128;

    pub fn set_kernel(&mut self, kl: &[f32], kr: &[f32]) {
        let len = kl.len().max(kr.len());
        self.head_l = vec![0.0; Self::HEAD];
        self.head_r = vec![0.0; Self::HEAD];
        for i in 0..len.min(Self::HEAD) {
            self.head_l[i] = if i < kl.len() { kl[i] } else { 0.0 };
            self.head_r[i] = if i < kr.len() { kr[i] } else { 0.0 };
        }
        self.levels.clear();
        const SIZES: [usize; 4] = [128, 1024, 8192, 16384];
        const STARTS: [usize; 4] = [128, 1024, 8192, 65536];
        const ENDS: [usize; 4] = [1024, 8192, 65536, 1 << 30];
        for k in 0..4 {
            if STARTS[k] >= len {
                break;
            }
            let rec_n = SIZES[k] as i32;
            let j0 = (STARTS[k] / SIZES[k]) as i32;
            let stop = len.min(ENDS[k]);
            let parts = ((stop - STARTS[k] + SIZES[k] - 1) / SIZES[k]) as i32;
            let fft = CabFft::new(2 * SIZES[k]);
            let bins = SIZES[k] + 1;
            let mut hl = vec![(0.0f32, 0.0f32); parts as usize * bins];
            let mut hr = vec![(0.0f32, 0.0f32); parts as usize * bins];
            let mut z = vec![Cd::default(); 2 * SIZES[k]];
            for p in 0..parts as usize {
                z.fill(Cd::default());
                for i in 0..SIZES[k] {
                    let t = STARTS[k] + p * SIZES[k] + i;
                    if t < len {
                        z[i] = Cd::new(if t < kl.len() { kl[t] as f64 } else { 0.0 }, if t < kr.len() { kr[t] as f64 } else { 0.0 });
                    }
                }
                fft.run(&mut z, false);
                cab_split(&z, 2 * SIZES[k], &mut hl[p * bins..], &mut hr[p * bins..]);
            }
            let ages = j0 + parts - 1;
            self.levels.push(CabLevel {
                n: rec_n,
                j0,
                parts,
                ages,
                newest: 0,
                fft,
                hl,
                hr,
                xl: vec![(0.0f32, 0.0f32); ages as usize * bins],
                xr: vec![(0.0f32, 0.0f32); ages as usize * bins],
                work: vec![Cd::default(); 2 * SIZES[k]],
                acc_l: vec![Cd::default(); bins],
                acc_r: vec![Cd::default(); bins],
                out: vec![0.0f32; 2 * SIZES[k]],
            });
        }
        let mut max_n = 128usize;
        for lv in &self.levels {
            max_n = max_n.max(lv.n as usize);
        }
        self.ring = crate::distructor_fx::pow2_at_least(2 * max_n + Self::HEAD) as usize;
        self.hist_l = vec![0.0; self.ring];
        self.hist_r = vec![0.0; self.ring];
        self.clear();
    }

    pub fn clear(&mut self) {
        self.hist_l.fill(0.0);
        self.hist_r.fill(0.0);
        for lv in &mut self.levels {
            lv.xl.fill((0.0, 0.0));
            lv.xr.fill((0.0, 0.0));
            lv.out.fill(0.0);
            lv.newest = 0;
        }
        self.t = 0;
    }

    /// In place, planar.
    pub fn process(&mut self, l: &mut [f32], r: &mut [f32], n: usize) {
        let mask = self.ring as i64 - 1;
        for s in 0..n {
            if (self.t & 127) == 0 {
                let due: Vec<usize> = self.levels.iter().enumerate().filter(|(_, lv)| self.t % lv.n as i64 == 0).map(|(i, _)| i).collect();
                for i in due {
                    let (hist_l, hist_r, ring, t) = (&self.hist_l, &self.hist_r, self.ring, self.t);
                    cab_step(&mut self.levels[i], hist_l, hist_r, ring, t);
                }
            }
            let w = (self.t & mask) as usize;
            self.hist_l[w] = l[s];
            self.hist_r[w] = r[s];
            let (mut yl, mut yr) = (0.0f64, 0.0f64);
            for k in 0..Self::HEAD {
                let q = ((w as i64 - k as i64) & mask) as usize;
                yl += self.head_l[k] as f64 * self.hist_l[q] as f64;
                yr += self.head_r[k] as f64 * self.hist_r[q] as f64;
            }
            for lv in &self.levels {
                let o = (self.t % lv.n as i64) as usize;
                yl += lv.out[o] as f64;
                yr += lv.out[lv.n as usize + o] as f64;
            }
            l[s] = yl as f32;
            r[s] = yr as f32;
            self.t += 1;
        }
    }
}

/// The amp/cabinet module (FUN_00734260): input separation matrix → stereo convolution →
/// output matrix (gain = 44100/rate) → the impulse's level.
pub struct Cab {
    pub ir_l: Vec<f32>,
    pub ir_r: Vec<f32>,
    pub level: f32,
    pub fs: f64,
    pub run_fs: f64,
    pub conv: CabConvolver,
    pub ready: bool,
    pub m_in: [f32; 4],
    pub m_out: [f32; 4],
    pub m_in_now: [f32; 4],
    pub m_out_now: [f32; 4],
    pub len: i32,
    pub count: i32,
    pub dry_now: f32,
    pub buf: Vec<f32>,
    pub pl: Vec<f32>,
    pub pr: Vec<f32>,
}

impl Default for Cab {
    fn default() -> Self {
        Self {
            ir_l: Vec::new(),
            ir_r: Vec::new(),
            level: 0.1,
            fs: 44100.0,
            run_fs: 44100.0,
            conv: CabConvolver::default(),
            ready: false,
            m_in: [0.0; 4],
            m_out: [0.0; 4],
            m_in_now: [0.0; 4],
            m_out_now: [0.0; 4],
            len: 0,
            count: 0,
            dry_now: 0.0,
            buf: Vec::new(),
            pl: Vec::new(),
            pr: Vec::new(),
        }
    }
}

impl Cab {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_rate(&mut self, state_rate: f64, rate: f64) {
        self.fs = state_rate;
        self.run_fs = rate;
    }

    pub fn set_impulse(&mut self, l: &[f32], r: &[f32], lvl: f32) {
        self.ir_l = l.to_vec();
        self.ir_r = if r.is_empty() { l.to_vec() } else { r.to_vec() };
        self.level = if lvl > 0.0 { lvl } else { 0.1 };
        self.len = self.ir_l.len().max(self.ir_r.len()) as i32;
        self.count = self.len;
        let (il, ir) = (self.ir_l.clone(), self.ir_r.clone());
        self.conv.set_kernel(&il, &ir);
        self.ready = self.len > 0;
    }

    /// FUN_00734680.
    pub fn set_separation(&mut self, which: i32, raw: i32) {
        let sep = raw as f32 * 0.00100000005f32;
        if which == 0 {
            self.m_in = crate::distructor_fx::gain_matrix(1.0, sep);
        } else {
            self.m_out = crate::distructor_fx::gain_matrix((44100.0 / self.fs) as f32, sep);
        }
    }

    pub fn process(&mut self, x: &[f32], y: &mut [f32], n: usize) {
        if !self.ready {
            y[..2 * n].copy_from_slice(&x[..2 * n]);
            return;
        }
        let mut silent = true;
        for v in &x[..2 * n] {
            if v.abs() > 9.99999997e-07f32 {
                silent = false;
                break;
            }
        }
        if !silent {
            self.count = self.len;
        } else {
            self.count -= n as i32;
        }
        if !(-(n as i32) < self.count) {
            self.count = 0;
            y[..2 * n].copy_from_slice(&x[..2 * n]);
            self.m_in_now = self.m_in;
            self.m_out_now = self.m_out;
            return;
        }
        let max_step = ((44100.0 / self.run_fs) * 0.001) as f32;
        self.buf.resize(2 * n, 0.0);
        let mut rp = [crate::distructor_fx::Ramp::default(); 4];
        let mut st = [0.0f32; 4];
        for k in 0..4 {
            rp[k] = crate::distructor_fx::ramp(&mut self.m_in_now[k], self.m_in[k], n as i32, max_step);
            st[k] = rp[k].start;
        }
        crate::distructor_fx::apply_matrix(x, &mut self.buf, n, st, &rp, false);
        self.pl.resize(n, 0.0);
        self.pr.resize(n, 0.0);
        for i in 0..n {
            self.pl[i] = self.buf[2 * i];
            self.pr[i] = self.buf[2 * i + 1];
        }
        let (mut pl, mut pr) = (std::mem::take(&mut self.pl), std::mem::take(&mut self.pr));
        self.conv.process(&mut pl, &mut pr, n);
        self.pl = pl;
        self.pr = pr;
        for i in 0..n {
            self.buf[2 * i] = self.pl[i];
            self.buf[2 * i + 1] = self.pr[i];
        }
        y[..2 * n].fill(0.0);
        for k in 0..4 {
            rp[k] = crate::distructor_fx::ramp(&mut self.m_out_now[k], self.m_out[k], n as i32, max_step);
            st[k] = rp[k].start;
        }
        crate::distructor_fx::apply_matrix(&self.buf, y, n, st, &rp, true);
        for v in &mut y[..2 * n] {
            *v *= self.level;
        }
    }
}

/// The DC blocker (FUN_005fbdf0); the C++ runs it in 80-bit intermediates, `f64` here.
pub struct DcBlocker {
    pub a: f32,
    pub b: f32,
    pub s: [f64; 2],
    pub v: [f64; 2],
}

impl Default for DcBlocker {
    fn default() -> Self {
        Self { a: 0.0, b: 0.96, s: [0.0; 2], v: [0.0; 2] }
    }
}

impl DcBlocker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_rate(&mut self, fs: f64) {
        self.a = ((44100.0 / fs) * 2.2834999999999997e-05) as f32;
    }

    pub fn process(&mut self, y: &mut [f32], n: usize) {
        let (mut sl, mut sr, mut vl, mut vr) = (self.s[0], self.s[1], self.v[0], self.v[1]);
        let (a, b) = (self.a as f64, self.b as f64);
        for i in 0..n {
            let x = y[2 * i] as f64;
            vl += (x - sl) * a;
            sl += vl;
            vl *= b;
            y[2 * i] = (x - sl) as f32;
            let x = y[2 * i + 1] as f64;
            vr += (x - sr) * a;
            sr += vr;
            vr *= b;
            y[2 * i + 1] = (x - sr) as f32;
        }
        let tiny = |z: f64| if z.abs() <= 5.96046448e-08f32 as f64 { 0.0 } else { z };
        self.s = [tiny(sl), tiny(sr)];
        self.v = [tiny(vl), tiny(vr)];
    }
}

/// The distortion processor (FUN_00720300 setAlgorithm, FUN_00720860 setParam, `process`):
/// algorithms 0…17 dispatching to the standalone engines above. In the C++ the Harmor shapes
/// share this struct's glides; here they live in [`Harmor`] (its bias glide included), while
/// `bias`/`cross` below serve the wave folder / aperture (algorithms 14/15).
#[derive(Clone, Debug)]
pub struct Distortion {
    pub algo: i32,
    pub factor: i32,
    pub fs: f64,
    pub p: [i32; 36],
    pub bias: Glide,
    pub cross: Glide,
    pub blood: Blood,
    pub fast_dist: FastDist,
    pub soft_clip: SoftClip,
    pub harmor: Harmor,
    pub abrasive: Abrasive,
    pub crush_rate: f32,
    pub crush_bits: f32,
    pub crush_levels: f32,
    pub hold: SampleHold,
    pub sr_half: f32,
}

impl Default for Distortion {
    fn default() -> Self {
        Self {
            algo: 0,
            factor: 1,
            fs: 44100.0,
            p: [0; 36],
            bias: Glide::default(),
            cross: Glide::default(),
            blood: Blood::new(),
            fast_dist: FastDist::default(),
            soft_clip: SoftClip::new(),
            harmor: Harmor::new(0.0),
            abrasive: Abrasive::new(),
            crush_rate: 0.0,
            crush_bits: 0.0,
            crush_levels: 1.0,
            hold: SampleHold::default(),
            sr_half: 22045.5898,
        }
    }
}

impl Distortion {
    pub fn new() -> Self {
        Self::default()
    }

    /// `setRate` (also the Harmor low-pass design at the new rate).
    pub fn set_rate(&mut self, rate: f64, factor: i32) {
        self.fs = rate;
        self.factor = factor;
        let k = (-4.605170185988091f64 / ((factor * 15) as f64 * 0.001 * rate)).exp() as f32;
        self.bias.k = k;
        self.cross.k = k;
        for g in [&mut self.harmor.dry, &mut self.harmor.pre, &mut self.harmor.wet, &mut self.harmor.bias] {
            g.k = k;
        }
        self.sr_half = (rate * 0.4999) as f32;
        self.hold.rate_scale = (((rate * factor as f64) as i64) as f64 / 44100.0) as f32;
        if self.harmor.low_pass_on {
            let p27 = self.p[27];
            self.harmor.set_low_pass(p27, rate, factor);
        }
    }

    fn set_target(g: &mut Glide, v: f32) {
        g.target[0] = v;
        g.target[1] = v;
    }

    /// `setParam` (FUN_00720860).
    pub fn set_param(&mut self, idx: i32, raw: i32) {
        if !(0..36).contains(&idx) {
            return;
        }
        self.p[idx as usize] = raw;
        let v5000 = |r: i32| (r as f64 / 5000.0 - 1.0) as f32;
        match idx {
            0..=5 => self.blood.update(&self.p),
            7 => {
                if self.algo == 14 {
                    let v = v5000(self.p[7]);
                    Self::set_target(&mut self.cross, v);
                }
            }
            8 => {
                if self.algo == 14 {
                    let v = v5000(self.p[8]);
                    Self::set_target(&mut self.bias, v);
                }
            }
            11 => {
                if self.algo == 15 {
                    let v = v5000(self.p[11]);
                    Self::set_target(&mut self.cross, v);
                }
            }
            12 => {
                if self.algo == 15 {
                    let v = v5000(self.p[12]);
                    Self::set_target(&mut self.bias, v);
                }
            }
            16 | 18 | 19 => self.fast_dist.update(&self.p),
            21 => self.soft_clip.update_threshold(&self.p),
            22 => self.soft_clip.update_post(&self.p),
            23..=26 => self.harmor.update(&self.p, self.algo),
            27 => {
                let p27 = self.p[27];
                self.harmor.set_low_pass(p27, self.fs, self.factor);
            }
            34 => {
                let r = (self.p[34] as f64 / 10000.0) as f32;
                self.crush_rate = (r * r) * r;
            }
            35 => {
                let b = (self.p[35] as f64 / 10000.0) as f32;
                self.crush_bits = b * b;
                self.crush_levels = d_power(2.0, (1.0 - (self.crush_bits as f64).sqrt().sqrt()) * 14.0 + 2.0) as f32;
            }
            _ => {}
        }
    }

    /// `setAlgorithm` (FUN_00720300): every parameter re-applied.
    pub fn set_algorithm(&mut self, a: i32) {
        if self.algo == 11 {
            self.bias.cur[0] = 0.0;
            self.bias.cur[1] = 0.0;
            self.harmor.bias.cur[0] = 0.0;
            self.harmor.bias.cur[1] = 0.0;
        }
        self.algo = a.clamp(0, 17);
        for i in 0..36 {
            self.set_param(i as i32, self.p[i]);
        }
    }

    /// `process`: `x` may be modified (bias/cross are added in place, as in the C++).
    pub fn process(&mut self, x: &mut [f32], y: &mut [f32], n: usize) {
        y[..2 * n].copy_from_slice(&x[..2 * n]);
        match self.algo {
            0 => self.blood.process(x, y, n),
            1 => {
                let (set, curve) = (self.p[20], self.p[17]);
                self.fast_dist.process(y, n, set, curve);
            }
            2 => self.soft_clip.process(y, n),
            14 => {
                let harmor_scale = self.harmor.harmor_scale;
                add_bias(x, n, &mut self.bias, harmor_scale, self.algo);
                add_cross(x, n, &mut self.cross);
                let (p6, p9) = (self.p[6], self.p[9]);
                wave_folder(x, y, n, p6, p9);
            }
            15 => {
                let harmor_scale = self.harmor.harmor_scale;
                add_bias(x, n, &mut self.bias, harmor_scale, self.algo);
                add_cross(x, n, &mut self.cross);
                let (p10, p13, p14, p15) = (self.p[10], self.p[13], self.p[14], self.p[15]);
                aperture(x, y, n, p10, p13, p14, p15);
            }
            16 => {
                let (p, fs) = (self.p, self.fs);
                self.abrasive.process(x, y, n, &p, fs);
            }
            17 => {
                let (rate, bits, levels) = (self.crush_rate, self.crush_bits, self.crush_levels);
                crusher(x, y, n, rate, bits, levels, &mut self.hold);
            }
            _ => {
                let algo = self.algo;
                self.harmor.process(x, y, n, algo);
            }
        }
    }
}

/// One Distructor module (`Module::Impl`): owns the processor for its type, the oversampler
/// half-band chains, the post DC blocker, and the in/mix/out gains in its state.
///
/// Boundaries (documented, not stubs): the chorus module (type 2) drives FL's Fruity Delay 3
/// engine in the C++, which is not part of this crate's dependencies, so a type-2 module's wet
/// path passes the (oversampled) input through, exactly as the C++ does with a null chorus.
/// The cabinet module decodes a `.wv` impulse carried in the state (`impulse_file`, via
/// `lynx-codecs`' WavPack decoder). Reading the impulse from the installation folder and the
/// native impulse table remain host boundaries; [`DistructorModule::set_cab_impulse`] takes
/// already-decoded channels for those, and until an impulse is set the cabinet passes its input
/// through, as the C++ does with no impulse.
pub struct DistructorModule {
    pub st: crate::distructor_fx::ModuleState,
    pub fs: f64,
    pub state_rate: f64,
    pub dist: Distortion,
    pub filt: DistructorFilter,
    pub cab: Cab,
    pub dc: DcBlocker,
    pub up_st: Vec<HalfbandStage>,
    pub down_st: Vec<HalfbandStage>,
}

impl Default for DistructorModule {
    fn default() -> Self {
        Self {
            st: crate::distructor_fx::ModuleState::default(),
            fs: 44100.0,
            state_rate: 0.0,
            dist: Distortion::new(),
            filt: DistructorFilter::new(),
            cab: Cab::new(),
            dc: DcBlocker::new(),
            up_st: Vec::new(),
            down_st: Vec::new(),
        }
    }
}

impl DistructorModule {
    pub fn new() -> Self {
        Self::default()
    }

    fn load_rate(&self) -> f64 {
        if self.state_rate > 0.0 { self.state_rate } else { self.fs }
    }

    fn factor(&self) -> i32 {
        1 << self.st.oversample.clamp(0, 30)
    }

    fn overs(&self) -> bool {
        self.st.oversample > 0 && (self.st.module_type == 0 || self.st.module_type == 1)
    }

    fn configure(&mut self) {
        let stages = self.st.oversample.max(0) as usize;
        self.up_st = vec![HalfbandStage::default(); stages];
        self.down_st = vec![HalfbandStage::default(); stages];
        self.dc.set_rate(self.fs);
        self.dist = Distortion::new();
        self.dist.set_rate(self.load_rate(), self.factor());
        self.dist.p.copy_from_slice(&self.st.p[..36]);
        self.dist.set_algorithm(self.st.algorithm);
        self.filt = DistructorFilter::new();
        self.filt.set_rate(self.load_rate() * self.factor() as f64);
        self.filt.set_param(1, 0.5);
        self.filt.set_param(2, 0.5); // the processor's own initial controls
        self.filt.type_ = self.st.filter_type;
        self.filt.smooth = self.st.smooth_filter;
        self.filt.set_param(1, (self.st.p[39] as f64 / 10000.0) as f32);
        self.filt.set_param(2, (self.st.p[40] as f64 / 10000.0) as f32);
        self.cab = Cab::new();
        if self.st.module_type == 3 {
            self.setup_cab();
        }
    }

    fn setup_cab(&mut self) {
        self.cab.set_rate(self.load_rate(), self.fs);
        let info = crate::distructor_fx::IMPULSE_TABLE[self.st.impulse.clamp(0, 58) as usize];
        if !self.st.impulse_file.is_empty() {
            if let Some(a) = lynx_codecs::wavpack::decode_wavpack(&self.st.impulse_file) {
                if !a.channels.is_empty() {
                    let l = &a.channels[0];
                    let r = if a.channels.len() > 1 { &a.channels[1] } else { l };
                    self.cab.set_impulse(l, r, info.level);
                }
            }
        }
        // With no file bytes the C++ reads the installation impulse folder, then falls back to
        // the native impulse table: both are host boundaries (see `set_cab_impulse`).
        let (p41, p42) = (self.st.p[41], self.st.p[42]);
        self.cab.set_separation(0, p41);
        self.cab.set_separation(1, p42);
    }

    /// Give the cabinet module decoded impulse channels (for the installation-folder and
    /// native-table impulses the C++ loads in `setupCab`; call after `set`/`prepare`).
    pub fn set_cab_impulse(&mut self, l: &[f32], r: &[f32], lvl: f32) {
        self.cab.set_impulse(l, r, lvl);
    }

    /// `Module::prepare` (the block-size argument is unused by the C++).
    pub fn prepare(&mut self, sample_rate: f64, state_rate: f64) {
        self.fs = sample_rate;
        self.state_rate = state_rate;
        self.configure();
    }

    /// `Module::set`.
    pub fn set(&mut self, st: crate::distructor_fx::ModuleState) {
        self.st = st;
        self.configure();
    }

    /// `Module::state`.
    pub fn state(&self) -> &crate::distructor_fx::ModuleState {
        &self.st
    }

    /// `Module::setGains`: the gain state only; `process` reads it fresh every block.
    pub fn set_gains(&mut self, input: i32, mix: i32, out: i32) {
        self.st.p[36] = input;
        self.st.p[37] = mix;
        self.st.p[38] = out;
    }

    /// `Module::Impl::process` on interleaved stereo.
    pub fn process_interleaved(&mut self, x: &mut [f32], n: usize) {
        if self.st.bypass || n == 0 {
            return;
        }
        let gin = (self.st.p[36] as f64 / 5000.0) as f32;
        let mix = self.st.p[37] as f64 / 10000.0;
        let gout = (self.st.p[38] as f64 / 5000.0) as f32;
        let ovs = self.overs();
        // `w` in the C++: the oversampled buffer, or the input itself. Buffer identity does not
        // affect the values (the half-band stages carry the state), so owned ping-pong buffers do.
        let mut wv: Vec<f32>;
        let mut m = n;
        if ovs {
            m = n * self.factor().max(1) as usize;
            let mut src: Vec<f32> = x[..2 * n].to_vec();
            let mut cur = n;
            for k in 0..self.up_st.len() {
                let mut dst = vec![0.0f32; 4 * cur];
                self.up_st[k].up(&src, &mut dst, cur);
                src = dst;
                cur *= 2;
            }
            wv = src;
        } else {
            wv = x[..2 * n].to_vec();
        }
        let mut s1: Vec<f32> = wv[..2 * m].iter().map(|v| v * gin).collect();
        let s2 = s1.clone();
        match self.st.module_type {
            0 => self.dist.process(&mut s1, &mut wv, m),
            1 => {
                self.filt.process(&s1, &mut wv, m);
            }
            // Chorus boundary (see the struct docs): a null chorus leaves `w` untouched.
            2 => {}
            3 => self.cab.process(&s1, &mut wv, m),
            _ => {}
        }
        let dry_g = (1.0 - mix) as f32;
        let wet_g = mix as f32;
        for i in 0..2 * m {
            let mut v = 0.0f32 + s2[i] * dry_g;
            v = wv[i] * wet_g + v;
            wv[i] = v * gout;
        }
        if ovs {
            let mut src = wv;
            let mut cur = m;
            for k in 0..self.down_st.len() {
                cur /= 2;
                let mut dst = vec![0.0f32; 2 * cur];
                self.down_st[k].down(&src, &mut dst, cur);
                src = dst;
            }
            x[..2 * n].copy_from_slice(&src[..2 * n]);
        } else {
            x[..2 * n].copy_from_slice(&wv[..2 * n]);
        }
        if self.st.module_type == 0 && self.st.remove_dc {
            self.dc.process(x, n);
        }
    }

    /// `Module::process` on planar channels.
    pub fn process(&mut self, l: &mut [f32], r: &mut [f32], n: usize) {
        let mut lr = vec![0.0f32; 2 * n];
        for i in 0..n {
            lr[2 * i] = l[i];
            lr[2 * i + 1] = r[i];
        }
        self.process_interleaved(&mut lr, n);
        for i in 0..n {
            l[i] = lr[2 * i];
            r[i] = lr[2 * i + 1];
        }
    }
}

/// The plugin engine (`Engine`): the modules in their stored order, then the optional final
/// soft clipper above 0.78125.
#[derive(Default)]
pub struct DistructorEngine {
    pub st: crate::distructor_fx::State,
    fs: f64,
    state_rate: f64,
    max_block: usize,
    mods: Vec<DistructorModule>,
    lr: Vec<f32>,
}

impl DistructorEngine {
    pub fn new() -> Self {
        Self { fs: 44100.0, max_block: 512, ..Self::default() }
    }

    /// `Engine::prepare`.
    pub fn prepare(&mut self, sample_rate: f64, max_block: usize, state_rate: f64) {
        self.fs = sample_rate;
        self.max_block = max_block;
        self.state_rate = state_rate;
        for m in &mut self.mods {
            m.prepare(sample_rate, state_rate);
        }
    }

    /// `Engine::set`: rebuilds the module chain from the state's modules, in stored order.
    pub fn set(&mut self, st: crate::distructor_fx::State) {
        self.st = st;
        self.mods.clear();
        let modules = self.st.modules.clone();
        for ms in modules {
            let mut m = DistructorModule::new();
            m.prepare(self.fs, self.state_rate);
            m.set(ms);
            self.mods.push(m);
        }
    }

    /// `Engine::reset`.
    pub fn reset(&mut self) {
        let st = self.st.clone();
        self.set(st);
    }

    /// `Engine::setControls`: normalized 0..1 controls → the modules' raw gain state.
    pub fn set_controls(&mut self, p: &[f32]) {
        let raw = |v: f32| ((v as f64).clamp(0.0, 1.0) * 10000.0).round() as i32;
        for (m, module) in self.mods.iter_mut().take(crate::distructor_fx::MAX_MODULES).enumerate() {
            module.set_gains(raw(p[3 * m]), raw(p[3 * m + 1]), raw(p[3 * m + 2]));
        }
        self.st.clip = p[12] >= 0.5;
    }

    /// The module chain, in stored order.
    pub fn modules(&self) -> &[DistructorModule] {
        &self.mods
    }

    pub fn module_mut(&mut self, i: usize) -> Option<&mut DistructorModule> {
        self.mods.get_mut(i)
    }

    /// `Engine::process`.
    pub fn process(&mut self, l: &mut [f32], r: &mut [f32], n: usize) {
        if n == 0 {
            return;
        }
        let mut lr = std::mem::take(&mut self.lr);
        if lr.len() < 2 * n {
            lr.resize(2 * n, 0.0);
        }
        for i in 0..n {
            lr[2 * i] = l[i];
            lr[2 * i + 1] = r[i];
        }
        for m in &mut self.mods {
            m.process_interleaved(&mut lr[..2 * n], n);
        }
        if self.st.clip {
            crate::distructor_fx::soft_clip_block(&mut lr[..2 * n], 0.78125);
        }
        for i in 0..n {
            l[i] = lr[2 * i];
            r[i] = lr[2 * i + 1];
        }
        self.lr = lr;
    }
}

/// The `Effect` wrapper (`DistructorEffect`): a slot blob in, the engine behind the `Effect`
/// interface. An unparseable blob leaves the signal unchanged, as in the C++.
pub struct DistructorEffect {
    state: crate::distructor_fx::State,
    valid: bool,
    have_params: bool,
    rate: f64,
    last: [f32; crate::distructor_fx::EFFECT_PARAMS],
    engine: DistructorEngine,
}

impl DistructorEffect {
    /// `DistructorEffect(blob)`.
    pub fn new(blob: &[u8]) -> Self {
        let mut state = crate::distructor_fx::State::default();
        let mut valid = false;
        if let Some(s) = crate::distructor_fx::parse_blob(blob) {
            state = s;
            valid = true;
        }
        Self {
            state,
            valid,
            have_params: false,
            rate: 44100.0,
            last: [0.0; crate::distructor_fx::EFFECT_PARAMS],
            engine: DistructorEngine::new(),
        }
    }

    /// Whether the blob parsed as a Distructor state.
    pub fn is_valid(&self) -> bool {
        self.valid
    }
}

impl lynx_dsp::effects::Effect for DistructorEffect {
    fn prepare(&mut self, sample_rate: f64) {
        self.rate = sample_rate;
        if self.valid {
            self.engine.prepare(sample_rate, 512, 0.0);
            let state = self.state.clone();
            self.engine.set(state);
            self.have_params = false;
        }
    }

    fn reset(&mut self) {
        if self.valid {
            self.engine.reset();
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, p: &lynx_dsp::effects::EffectParams, _bpm: f64) {
        if !self.valid {
            return; // not a Distructor state: the signal passes unchanged
        }
        let head = &p[..crate::distructor_fx::EFFECT_PARAMS];
        if !self.have_params || head != self.last {
            self.last.copy_from_slice(head);
            self.have_params = true;
            self.engine.set_controls(head);
        }
        let mut i = 0;
        while i < n {
            let k = 512.min(n - i);
            self.engine.process(&mut left[i..i + k], &mut right[i..i + k], k);
            i += k;
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

/// `make` (DistructorFx.cpp): the slot effect for a blob.
pub fn make_distructor_effect(blob: &[u8]) -> Box<dyn lynx_dsp::effects::Effect> {
    Box::new(DistructorEffect::new(blob))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hash(values: &[f32]) -> u64 {
        let mut h: u64 = 0xcbf29ce484222325;
        for v in values {
            h = (h ^ v.to_bits() as u64).wrapping_mul(0x100000001b3);
        }
        h
    }

    #[test]
    fn glide_matches_cpp() {
        let mut g = Glide { target: [1.0, -1.0, 0.5, -0.5], cur: [0.2, -0.2, 0.1, -0.1], k: 0.9 };
        let mut out = [0.0f32; 10];
        g.ramp(&mut out, 5);
        let want = [
            0.280000031f32, -0.280000031, 0.352000058, -0.352000058, 0.416800082, -0.416800082, 0.475120068,
            -0.475120068, 0.527608037, -0.527608037,
        ];
        assert_eq!(out, want);
        assert_eq!(g.cur[0], 0.527608037);
        assert_eq!(g.cur[1], -0.527608037);
        assert!(g.moving());
        assert!(!g.at_rest());
    }

    #[test]
    fn halfband_matches_cpp() {
        let input: Vec<f32> = (0..16).map(|i| (((i as f64) * 0.3).sin() * 0.4) as f32).collect();
        let mut st = HalfbandStage::new();
        let mut up = [0.0f32; 32];
        st.up(&input, &mut up, 8);
        assert_eq!(hash(&up), 0x0968ce9edbaefc8b);
        let mut down = [0.0f32; 16];
        st.down(&up, &mut down, 8);
        assert_eq!(hash(&down), 0x941f093412a7ba35);
        st.clear();
        assert_eq!(st.o, [[0.0; 2]; 6]);
    }

    #[test]
    fn biquad_matches_cpp() {
        let mut b = Biquad::default();
        b.low_pass(0.5, 0.3);
        let mut x: Vec<f32> = (0..16).map(|i| (((i as f64) * 0.2).cos() * 0.6) as f32).collect();
        b.process(&mut x, 8);
        assert_eq!(hash(&x), 0x16b6b9f03b951b7f);
    }

    #[test]
    fn delphi_math_matches_cpp() {
        assert_eq!(gain_law(0), 0.0);
        assert_eq!(gain_law(64), 0.23166249692440033);
        assert_eq!(gain_law(128), 1.0);
        for (v, want) in [(0.5, 0.0), (-0.5, 0.0), (1.5, 1.0), (-1.5, -1.0), (3.7, 3.0), (-3.7, -3.0)] {
            assert_eq!(d_int(v), want);
        }
        for (v, want) in [
            (1e-6, 9.9999999999966665e-07),
            (0.1, 0.099667994624955833),
            (0.3, 0.29131261245159085),
            (1.0, 0.76159415595576485),
            (10.0, 0.99999999587769273),
        ] {
            assert_eq!(d_tanh(v), want, "{v}");
            assert_eq!(d_tanh(-v), -want, "{v}");
        }
        assert_eq!(d_power(2.0, 10.0), 1024.0);
        assert_eq!(d_power(2.0, -3.0), 0.125);
        assert_eq!(d_power(1.5, 0.5), 1.2247448713915889);
    }

    #[test]
    fn half_sine_matches_cpp() {
        for (v, want) in [
            (-1.0, -1.0),
            (-0.5, -0.707038999),
            (0.0, 0.0),
            (0.25, 0.38263914),
            (0.5, 0.707072914),
            (1.0, 1.0),
        ] {
            assert_eq!(half_sine(v), want, "{v}");
        }
    }

    #[test]
    fn glide_matrix_helpers_match_cpp_semantics() {
        let src = [0.5f32, -0.5, 1.0, -1.0];
        // at rest with a non-zero target: a plain multiply
        let mut g = Glide { target: [0.5, 2.0, 0.0, 0.0], cur: [0.5, 2.0, 0.0, 0.0], k: 0.9 };
        let mut dst = [9.0f32; 4];
        g.mul_glide(&src, &mut dst, 2);
        assert_eq!(dst, [0.25, -1.0, 0.5, -2.0]);
        // at rest at zero: zero-fill
        let mut g = Glide::default();
        let mut dst = [9.0f32; 4];
        g.mul_glide(&src, &mut dst, 2);
        assert_eq!(dst, [0.0; 4]);
        // add-multiply at rest
        let mut g = Glide { target: [0.5, 2.0, 0.0, 0.0], cur: [0.5, 2.0, 0.0, 0.0], k: 0.9 };
        let mut dst = [1.0f32; 4];
        g.add_mul_glide(&src, &mut dst, 2);
        assert_eq!(dst, [1.25, 0.0, 1.5, -1.0]);
        // a resting zero add leaves the destination
        let mut g = Glide::default();
        let mut dst = [1.0f32; 4];
        g.add_mul_glide(&src, &mut dst, 2);
        assert_eq!(dst, [1.0; 4]);
        // moving: the first frame uses cur·k
        let mut g = Glide { target: [1.0, 1.0, 0.0, 0.0], cur: [0.0, 0.0, 0.0, 0.0], k: 0.5 };
        let mut dst = [0.0f32; 4];
        g.mul_glide(&src, &mut dst, 2);
        assert_eq!(dst, [0.25, -0.25, 0.75, -0.75]);
        assert_eq!(g.cur[0], 0.75);
    }

    #[test]
    fn harmor_low_pass_matches_cpp() {
        let mut hm = Harmor::new(0.9);
        hm.set_low_pass(1100, 48000.0, 1);
        assert!(!hm.low_pass_on);
        hm.set_low_pass(950, 48000.0, 1);
        assert!(hm.low_pass_on);
        let mut x: Vec<f32> = (0..32).map(|i| (((i as f64) * 0.21).sin() * 0.7) as f32).collect();
        for b in &mut hm.lpf {
            b.process(&mut x, 16);
        }
        assert_eq!(hash(&x), 0xc093841f98c9934c);
    }

    #[test]
    fn harmor_pipeline_matches_cpp() {
        let mut p = [0i32; 36];
        p[23] = 5000;
        p[24] = 6000;
        p[25] = 4000;
        p[26] = 3000;
        let n = 64;
        let mut x: Vec<f32> = (0..2 * n).map(|i| (((i as f64) * 0.19).sin() * 0.8) as f32).collect();
        let mut y = vec![0.0f32; 2 * n];
        let mut hm = Harmor::new(0.9);
        hm.update(&p, 4);
        hm.process(&mut x, &mut y, n, 4);
        assert_eq!(hash(&y), 0x3d3cf941602a1a53);
        assert_eq!(y[0], -4.3755703);
        assert_eq!(y[100], -43.1947021);
    }

    #[test]
    fn harmor_shape_matches_cpp() {
        // C++ values at v = 1 (v = 1.5 for sub 10 / 11), bitjam k = 2, inv k = 0.5
        let want = [
            (1, 0.761594176f32),
            (2, 1.14168763),
            (3, 0.937655807),
            (4, 0.441744179),
            (5, 0.693147182),
            (6, 0.913218141),
            (7, 0.841470957),
            (8, 0.761594176),
            (9, 0.841470957),
            (10, 2.0),
            (11, 1.71828187),
        ];
        for (sub, w) in want {
            let v = if sub >= 10 { 1.5 } else { 1.0 };
            assert_eq!(harmor_shape(sub, v, 2.0, 0.5), w, "sub {sub}");
        }
    }

    #[test]
    fn add_bias_gates_like_cpp() {
        let x0 = [0.0f32, 0.1, -0.2, 0.3];
        // on for the Harmor shapes when harmorScale is set
        let mut g = Glide { target: [0.5, -0.5, 0.0, 0.0], cur: [0.5, -0.5, 0.0, 0.0], k: 0.9 };
        let mut x = x0;
        add_bias(&mut x, 2, &mut g, true, 5);
        assert_eq!(x, [0.5, -0.4, 0.3, -0.19999999]);
        // Harmor shape with harmorScale off: nothing
        let mut g = Glide { target: [0.5, -0.5, 0.0, 0.0], cur: [0.5, -0.5, 0.0, 0.0], k: 0.9 };
        let mut x = x0;
        add_bias(&mut x, 2, &mut g, false, 5);
        assert_eq!(x, x0);
        // outside the Harmor range, harmorScale does not matter
        let mut g = Glide { target: [0.5, -0.5, 0.0, 0.0], cur: [0.5, -0.5, 0.0, 0.0], k: 0.9 };
        let mut x = x0;
        add_bias(&mut x, 2, &mut g, false, 2);
        assert_eq!(x, [0.5, -0.4, 0.3, -0.19999999]);
    }

    #[test]
    fn harmor_update_matches_cpp() {
        let mut p = [0i32; 36];
        p[23] = 5000;
        p[24] = 6000;
        p[25] = 4000;
        p[26] = 3000;
        let close = |a: f32, b: f32| assert!((a - b).abs() <= 1e-6 * b.abs().max(1.0), "{a} vs {b}");
        for (algo, pre, wet, bias, hs) in [
            (3, 2.21069936e14, -25.4647961, 108.0, true),
            (4, 2.21069936e14, -25.4647961, 108.0, true),
            (5, 2.21069936e14, -25.4647961, 108.0, true),
            (6, 8.84279744e14, -25.4647961, 108.0, true),
            (7, 1.329228e36, -0.16029948, 108.0, true),
            (8, 13176795.0, -25.4647961, 108.0, true),
        ] {
            let mut t = HarmorTargets::default();
            assert!(harmor_update(&p, algo, &mut t));
            assert_eq!(t.dry, 3.00000024, "algo {algo}");
            close(t.pre, pre);
            close(t.wet, wet);
            close(t.bias, bias);
            assert_eq!(t.harmor_scale, hs, "algo {algo}");
        }
        let mut t = HarmorTargets::default();
        assert!(!harmor_update(&p, 2, &mut t));
        assert!(!harmor_update(&p, 14, &mut t));
    }

    #[test]
    fn blood_soft_clip_abrasive_match_cpp() {
        let x: Vec<f32> = (0..256).map(|i| (((i as f64) * 0.13).sin() * 0.8) as f32).collect();
        let mut y = vec![0.0f32; 256];
        let mut p = [0i32; 36];

        p[0] = 6000;
        p[1] = 7000;
        p[2] = 4000;
        p[3] = 8000;
        p[4] = 3000;
        p[5] = 1;
        let mut blood = Blood::new();
        blood.update(&p);
        blood.process(&x, &mut y, 128);
        assert_eq!(hash(&y), 0xb5a945e38bdd83b8);

        p = [0i32; 36];
        p[21] = 6000;
        p[22] = 7000;
        let mut sc = SoftClip::new();
        sc.update(&p);
        y.copy_from_slice(&x);
        sc.process(&mut y, 128);
        assert_eq!(hash(&y), 0xc72b915f1eabb725);

        p = [0i32; 36];
        p[28] = 5000;
        p[29] = 3000;
        p[30] = 8000;
        p[31] = 4000;
        p[32] = 5000;
        p[33] = 1;
        let mut ab = Abrasive::new();
        ab.process(&x, &mut y, 128, &p, 48000.0);
        assert_eq!(hash(&y), 0x3bdfb9afdc548e1d);
    }

    #[test]
    fn wave_folder_aperture_crusher_match_cpp() {
        let x: Vec<f32> = (0..128).map(|i| (((i as f64) * 0.17).sin() * 0.9) as f32).collect();
        let mut y = [0.0f32; 128];
        wave_folder(&x, &mut y, 64, 3000, 4000);
        assert_eq!(hash(&y), 0x2fd005ad408fccd5);
        aperture(&x, &mut y, 64, 2000, 6000, 7000, 0);
        assert_eq!(hash(&y), 0x817129b6c33491ae);
        aperture(&x, &mut y, 64, 2000, 6000, 7000, 1);
        assert_eq!(hash(&y), 0xe0d88a020053b7e0);

        let mut hold = SampleHold::default();
        hold.rate_scale = (48000.0f64 / 44100.0) as f32;
        let b = 6000.0f32 / 10000.0;
        let bits = b * b;
        let levels = d_power(2.0, (1.0 - (bits as f64).sqrt().sqrt()) * 14.0 + 2.0) as f32;
        assert_eq!(levels, 35.645462);
        let crush_rate = 0.125f32; // (5000/10000)³
        crusher(&x, &mut y, 64, crush_rate, bits, levels, &mut hold);
        assert_eq!(hash(&y), 0x9c363fcdbd8ca38d);
    }

    #[test]
    fn fast_dist_matches_cpp() {
        // curve pins from the C++ table builder (FlangusFastDist.cpp)
        assert_eq!(fast_dist_curve(0, 1)[0], 0);
        assert_eq!(fast_dist_curve(0, 1)[1], 4);
        assert_eq!(fast_dist_curve(1, 1)[8191], 32767);
        assert_eq!(fast_dist_curve(1, 10)[100], 3912);
        assert_eq!(fast_dist_curve(0, 10)[8191], 12895);
        assert_eq!(fast_dist_curve(0, 10)[8192], 12895);
        assert_eq!(fast_dist_curve(9, 99)[100], fast_dist_curve(1, 10)[100]);
        // the DistructorTests.inc "fastdist" case's controls (16,17,18,19,20)
        let mut p = [0i32; 36];
        p[16] = 150;
        p[17] = 6;
        p[18] = 100;
        p[19] = 90;
        p[20] = 1;
        let (pre, wet, dry) = fast_dist_update(&p);
        assert_eq!(pre, 1.56104755);
        assert_eq!(wet, 0.242331982);
        assert_eq!(dry, 0.265511066);
        let n = 128;
        let mut y: Vec<f32> = (0..2 * n).map(|i| (((i as f64) * 0.13).sin() * 0.8) as f32).collect();
        let mut fd = FastDist::default();
        fd.update(&p);
        fd.process(&mut y, n, p[20], p[17]);
        assert_eq!(hash(&y), 0x96a9b35f6ab96b57);
        assert_eq!(y[100], 0.232680693);
        assert_eq!(y[255], 0.45190838);
        // second configuration: set A, curve 10, pre/post unity, mix raw 64
        let mut p2 = [0i32; 36];
        p2[16] = 128;
        p2[17] = 10;
        p2[18] = 128;
        p2[19] = 64;
        p2[20] = 0;
        let mut y2: Vec<f32> = (0..2 * n).map(|i| (((i as f64) * 0.07).sin() * 0.5) as f32).collect();
        fd.update(&p2);
        fd.process(&mut y2, n, p2[20], p2[17]);
        assert_eq!(hash(&y2), 0x85440e49c4c06458);
        assert_eq!(y2[100], 0.333957762);
        // silence stays silent; an empty block is a no-op
        let mut z = [0.0f32; 4];
        fd.process(&mut z, 2, 0, 10);
        assert_eq!(z, [0.0; 4]);
    }

    #[test]
    fn module_filter_matches_cpp() {
        // hashes of the C++ Filter (DistructorFx.cpp) on sin(i·0.13)·0.8, 128 frames,
        // cutoff 0.6 / resonance 0.7 at 44100 Hz (see DistructorTests.inc filter cases)
        let x: Vec<f32> = (0..256).map(|i| (((i as f64) * 0.13).sin() * 0.8) as f32).collect();
        let run = |type_: i32, smooth: bool, moved: bool| -> (u64, bool) {
            let mut f = DistructorFilter::new();
            f.set_rate(44100.0);
            f.type_ = type_;
            f.smooth = smooth;
            f.set_param(1, 0.6);
            f.set_param(2, 0.7);
            if moved {
                f.set_param(1, 0.9);
                f.set_param(2, 0.2);
            }
            let mut y = x.clone();
            let ok = f.process(&x, &mut y, 128);
            (hash(&y), ok)
        };
        for (type_, want) in [
            (0, 0x4b70867ef087ce04u64),
            (1, 0xeca0fff1f044681f),
            (2, 0xa264fd771fd85f05),
            (3, 0x37d690c5462d9d04),
            (4, 0x1aadd63889ad0bdf),
            (5, 0x7420675ccd9a8184),
            (6, 0xedcbbfb42d4c5d0d),
            (7, 0x364bdf2cc84d4e49),
            (8, 0x57b79dca718acb29),
            (9, 0xf4e76ac379d97412),
            (10, 0xc603fa7cdc52209a),
            (11, 0x9da36ee46645477d),
            (12, 0x83a2c47d2b30df80),
            (13, 0xba2d50a548d8aff3),
            (14, 0xba2d50a548d8aff3),
            (15, 0x45d8e6dd749231f3),
            (16, 0x03393d5f76720e13),
            (17, 0xf3f11203e3e20003),
            (18, 0xfef58cc79345dfe4),
            (19, 0x19f50115dc896e04),
            (20, 0x1bc5dbfcb5311b16),
            (21, 0xfc511ae0f873c6db),
        ] {
            assert_eq!(run(type_, true, false), (want, true), "smooth type {type_}");
            assert_eq!(run(type_, false, false), (want, true), "type {type_}");
        }
        // unknown types pass through unchanged and report false
        assert_eq!(run(-1, true, false), (0xba2d50a548d8aff3, false));
        assert_eq!(run(22, true, false), (0xba2d50a548d8aff3, false));
        // smoothed targets moving over the block
        for (type_, want) in [(0, 0x8010608de0cfa13cu64), (2, 0x156e5731501afb85), (11, 0x06c47aabb55691b2), (15, 0xa54397f5ff11c4e5), (17, 0x7409e7cee953a15d)] {
            assert_eq!(run(type_, true, true), (want, true), "moved type {type_}");
        }
        // the control laws and the smoother end state (C++ values)
        assert_eq!(DistructorFilter::damp_law(0.7), 0.307000011);
        assert_eq!(DistructorFilter::notch_law(0.7), 0.445600003);
        assert_eq!(DistructorFilter::gain_law(0.7), 7.99999952);
        let mut f = DistructorFilter::new();
        f.set_rate(44100.0);
        assert_eq!(f.freq(), 20.0);
        f.set_param(1, 0.6);
        f.set_param(2, 0.7);
        f.set_param(1, 0.9);
        f.set_param(2, 0.2);
        let mut y = x.clone();
        f.type_ = 0;
        f.process(&x, &mut y, 128);
        assert_eq!(f.ent[1].cur, 0.746229947);
        assert_eq!(f.ent[2].cur, 0.456283599);
    }

    #[test]
    fn cab_and_dc_blocker_match_cpp() {
        // DC blocker at 44100 Hz on sin(i·0.13)·0.8 + 0.3
        let mut dc = DcBlocker::new();
        dc.set_rate(44100.0);
        let mut y: Vec<f32> = (0..256).map(|i| (((i as f64) * 0.13).sin() * 0.8 + 0.3) as f32).collect();
        dc.process(&mut y, 128);
        assert_eq!(hash(&y), 0xf7a4af38f95fcf97);
        assert_eq!(y[100], 0.629705131);
        assert!((dc.s[0] - 0.0188840189).abs() < 1e-9, "s0 = {}", dc.s[0]);
        // direct convolver with a 2000-tap kernel (head + two partitioned levels)
        let kl: Vec<f32> = (0..2000).map(|i| (((i as f64) * 0.11).sin() * ((-(i as f64) / 300.0).exp())) as f32).collect();
        let kr: Vec<f32> = (0..2000).map(|i| (((i as f64) * 0.07).cos() * ((-(i as f64) / 500.0).exp())) as f32).collect();
        let mut conv = CabConvolver::new();
        conv.set_kernel(&kl, &kr);
        let mut l: Vec<f32> = (0..300).map(|i| (((i as f64) * 0.13).sin()) as f32).collect();
        let mut r: Vec<f32> = (0..300).map(|i| (((i as f64) * 0.09).cos() * 0.5) as f32).collect();
        conv.process(&mut l, &mut r, 300);
        assert_eq!(hash(&l), 0x36eb10cc77558af9);
        assert_eq!(hash(&r), 0x927531be9ddeae82);
        assert_eq!(l[100], -31.9024487);
        // the Cab module end to end, then its silent tail
        let mut cab = Cab::new();
        cab.set_rate(44100.0, 44100.0);
        let il: Vec<f32> = (0..300).map(|i| (((i as f64) * 0.11).sin() * ((-(i as f64) / 300.0).exp())) as f32).collect();
        let ir: Vec<f32> = (0..300).map(|i| (((i as f64) * 0.07).cos() * ((-(i as f64) / 500.0).exp())) as f32).collect();
        cab.set_impulse(&il, &ir, 0.5);
        cab.set_separation(0, -2000);
        cab.set_separation(1, 3000);
        let mut x = vec![0.0f32; 512];
        for i in 0..256 {
            // the oracle harness casts to f32 before the gain multiply (float arithmetic)
            x[2 * i] = (((i as f64) * 0.13).sin() as f32) * 0.8f32;
            x[2 * i + 1] = (((i as f64) * 0.09).cos() as f32) * 0.4f32;
        }
        let mut out = vec![0.0f32; 512];
        for (b, want) in [0x369b462e2e5052b5u64, 0x167e8038db9d06b9, 0xf759ca5c06f4cbfb, 0x90d25466abc51f41].iter().enumerate() {
            cab.process(&x, &mut out, 128);
            assert_eq!(hash(&out), *want, "cab block {b}");
            assert_eq!(cab.count, 300);
        }
        let zx = vec![0.0f32; 256];
        for (b, (want, count)) in [(0x462bfd70ced27067u64, 172), (0xa858f07706012867, 44), (0x5fffa5797ff2dfef, -84), (0x7da144b97d054b25, 0), (0x7da144b97d054b25, 0)].iter().enumerate() {
            cab.process(&zx, &mut out, 128);
            assert_eq!(hash(&out), *want, "cab silent {b}");
            assert_eq!(cab.count, *count, "cab silent {b}");
        }
        // no impulse: the signal passes through
        let mut bare = Cab::new();
        let mut o2 = vec![0.0f32; 4];
        bare.process(&[1.0, -1.0, 0.5, -0.5], &mut o2, 2);
        assert_eq!(o2, [1.0, -1.0, 0.5, -0.5]);
    }

    #[test]
    fn distortion_dispatch_matches_cpp() {
        // hashes of the C++ Distortion (DistructorFx.cpp) on sin(i·0.13)·0.8, 128 frames at 44100 Hz,
        // factor 1: setRate, setAlgorithm, the parameters, setAlgorithm again (re-apply), process.
        let run = |algo: i32, params: &[(usize, i32)]| -> (u64, f32) {
            let mut d = Distortion::new();
            d.set_rate(44100.0, 1);
            d.set_algorithm(algo);
            for &(i, v) in params {
                d.set_param(i as i32, v);
            }
            d.set_algorithm(algo);
            let mut x: Vec<f32> = (0..256).map(|i| (((i as f64) * 0.13).sin() * 0.8) as f32).collect();
            let mut y = vec![0.0f32; 256];
            d.process(&mut x, &mut y, 128);
            (hash(&y), y[100])
        };
        for (name, algo, params, want, y100) in [
            ("blood", 0, &[(0, 3000), (1, 7000), (2, 6000), (3, 5000), (4, 4000), (5, 1)][..], 0x326b9a056e455ca1u64, 0.375541896f32),
            ("fastdist", 1, &[(16, 150), (17, 6), (18, 100), (19, 90), (20, 1)][..], 0x96a9b35f6ab96b57, 0.232680693),
            ("softclip", 2, &[(21, 60), (22, 140)][..], 0x4bb748d6460e3dd7, 0.429337919),
            ("harmor4", 4, &[(23, 5000), (24, 6000), (25, 4000), (26, 3000)][..], 0x4f00c04a6657551a, -2.29430807e-05),
            ("harmor10sub8", 10, &[(23, 5000), (24, 6000), (25, 4000), (26, 3000)][..], 0x16754a5c5acf1066, -1.62660922e-06),
            ("harmor3neg", 3, &[(23, 5000), (24, -6000), (25, 4000), (26, 3000)][..], 0x74ac13eefa72427a, -1.33097719e-05),
            ("harmor11sub9", 11, &[(23, 5000), (24, 6000), (25, 4000), (26, 3000)][..], 0xe49010dc1a434c97, 1.83967487e-07),
            ("wavefolder", 14, &[(6, 4000), (7, 6000), (8, 3000), (9, 5000)][..], 0x98ca62a193e3918d, 0.287256956),
            ("aperture", 15, &[(10, 3000), (11, 4000), (12, 6000), (13, 3000), (14, 7000), (15, 1)][..], 0xddb6b23d9a92ffc3, 0.252935618),
            ("abrasive", 16, &[(28, 3000), (29, 1000), (30, 7000), (31, 4000), (32, 6000), (33, 1)][..], 0xabf6b42e8c0a725e, 0.408693433),
            ("crusher", 17, &[(34, 4000), (35, 6000)][..], 0x8e66eddcea29d63d, -0.0561081246),
        ] {
            let (h, v) = run(algo, params);
            assert_eq!(h, want, "{name}");
            assert_eq!(v, y100, "{name} y100");
        }
        // harmorUpdate's bias targets with a negative resonance-style parameter (sign-bit rule)
        let mut p = [0i32; 36];
        p[23] = 5000;
        p[24] = -6000;
        p[25] = 4000;
        p[26] = 3000;
        let mut t = HarmorTargets::default();
        assert!(harmor_update(&p, 3, &mut t));
        assert_eq!(t.bias, 108.00002);
        assert_eq!(t.bias_r, -108.00002);
        assert!(t.bias_written);
    }

    #[test]
    fn add_cross_matches_cpp_semantics() {
        // at rest: the ramp is the constant target; x += sign(x)·target per channel
        let mut g = Glide { target: [0.25, -0.5, 0.0, 0.0], cur: [0.25, -0.5, 0.0, 0.0], k: 0.9 };
        let mut x = [0.5f32, -0.5, 0.0, -2.0];
        add_cross(&mut x, 2, &mut g);
        assert_eq!(x, [0.75, 0.0, 0.0, -1.5]);
    }

    #[test]
    fn engine_matches_tests_inc() {
        // The goldens of tests/DistructorTests.inc (chorus excluded: Fruity Delay 3 boundary;
        // cabinet-installation excluded: impulse decode boundary). Input: LCG 12345 through
        // (i % 8192)/8192 · 0.6, blocks of 512 at 44100 Hz, clip off. The C++ compares
        // |ss − want| < tol·max(1, ss) and samples within tol + 1e-9.
        use crate::distructor_fx::{default_module, ModuleType, State};
        const N: usize = 6000;
        let (mut in_l, mut in_r) = (vec![0.0f32; N], vec![0.0f32; N]);
        let mut s: u32 = 12345;
        for i in 0..N {
            let env = (i % 8192) as f64 / 8192.0;
            for c in 0..2 {
                s = s.wrapping_mul(1664525).wrapping_add(1013904223);
                let v = ((s as i32 as f64) * 4.656612873077393e-10 * 0.6 * env) as f32;
                if c == 0 { in_l[i] = v } else { in_r[i] = v }
            }
        }
        // (name, type, algo, oversample, remove_dc, filter_type, smooth, params, ss, y100L, y2500R, y5999L, tol)
        type Case = (&'static str, i32, i32, i32, bool, i32, bool, &'static [(usize, i32)], f64, f64, f64, f64, f64);
        let cases: &[Case] = &[
            ("blood", 0, 0, 0, true, 0, true, &[(0, 3000), (1, 7000), (2, 6000), (3, 5000), (4, 4000), (5, 1)], 2001.1990785276823, 0.0278644934, -0.601555288, 0.168672472, 1e-8),
            ("fastdist", 0, 1, 1, true, 0, true, &[(16, 150), (17, 6), (18, 100), (19, 90), (20, 1)], 143.82232147647986, 0.00746897794, -0.0530273616, 0.117043905, 1e-8),
            ("softclip", 0, 2, 0, false, 0, true, &[(21, 60), (22, 140), (36, 9000)], 1312.7187293429124, 0.00815192796, -0.242243469, 0.569292426, 1e-8),
            ("wavefolder", 0, 14, 0, true, 0, true, &[(6, 4000), (7, 6000), (8, 3000), (9, 5000)], 1236.1941906718992, -0.49445802, 0.268441975, -0.121243574, 1e-8),
            ("aperture", 0, 15, 0, false, 0, true, &[(10, 3000), (11, 4000), (12, 6000), (13, 3000), (14, 7000), (15, 1)], 1090.3262624138356, 0.0248198062, 0.312451929, -0.366700262, 1e-8),
            ("abrasive", 0, 16, 0, true, 0, true, &[(28, 3000), (29, 1000), (30, 7000), (31, 4000), (32, 6000), (33, 1)], 239.01098844425007, 0.00306873373, -0.061636474, -0.081221506, 1e-8),
            ("crusher", 0, 17, 2, false, 0, true, &[(34, 4000), (35, 6000)], 215.42537704839316, 0.0, -0.0133385342, 0.0485080183, 1e-8),
            ("lp6smooth", 1, 0, 0, true, 0, true, &[(39, 3000), (40, 5000)], 3.1195923783758652, 5.37097258e-05, 0.00172995729, -0.0229271241, 1e-8),
            ("peak", 1, 0, 0, true, 12, false, &[(39, 5500), (40, 8000)], 592.80632262414531, 0.00598734571, 0.0257016197, -0.0100544095, 1e-8),
            ("lp24alt", 1, 0, 0, true, 11, true, &[(39, 6000), (40, 7000)], 9.1666408914450805, 0.0779398531, -0.0234151389, 0.0129876016, 1e-8),
            ("vowel", 1, 0, 0, true, 15, false, &[(39, 4000), (40, 6000)], 1284.2456911154554, -0.00385778164, 0.211883456, 1.1561923, 1e-8),
            ("phaser2", 1, 0, 0, true, 17, true, &[(39, 5000), (40, 3000)], 532.58466069000406, 0.00691025518, 0.0993106291, -0.175770327, 1e-8),
            ("combminus", 1, 0, 0, true, 14, false, &[(39, 3000), (40, 8000)], 327.17195266393452, 0.00354568847, -0.145344049, 0.0769093186, 1e-8),
            ("flathat", 0, 5, 0, true, 0, true, &[(23, 400), (24, 100), (25, 900), (26, -300), (27, 900)], 13.957440036846645, 0.00286740158, -0.028486846, 0.0676169544, 1e-6),
        ];
        for &(name, ty, algo, os, dc, ftype, smooth, set, ss_want, y100, y2500, y5999, tol) in cases {
            let mut m = default_module(ModuleType::from_i32(ty));
            m.algorithm = algo;
            m.oversample = os;
            m.remove_dc = dc;
            m.filter_type = ftype;
            m.smooth_filter = smooth;
            for &(k, v) in set {
                m.p[k] = v;
            }
            let mut st = State::default();
            st.modules.push(m);
            st.clip = false;
            let mut e = DistructorEngine::new();
            e.prepare(44100.0, 512, 0.0);
            e.set(st);
            let (mut l, mut r) = (in_l.clone(), in_r.clone());
            let mut i = 0;
            while i < N {
                let k = 512.min(N - i);
                e.process(&mut l[i..i + k], &mut r[i..i + k], k);
                i += k;
            }
            let ss: f64 = (0..N).map(|j| l[j] as f64 * l[j] as f64 + r[j] as f64 * r[j] as f64).sum();
            assert!((ss - ss_want).abs() < tol * ss.max(1.0), "{name} ss {ss} want {ss_want}");
            assert!((l[100] as f64 - y100).abs() < tol + 1e-9, "{name} y100 {} want {y100}", l[100]);
            assert!((r[2500] as f64 - y2500).abs() < tol + 1e-9, "{name} y2500 {} want {y2500}", r[2500]);
            assert!((l[5999] as f64 - y5999).abs() < tol + 1e-9, "{name} y5999 {} want {y5999}", l[5999]);
        }
    }

    #[test]
    fn effect_wrapper_matches_engine() {
        use crate::distructor_fx::{default_module, pack_blob, serialize, to_params, ModuleType, State, EFFECT_PARAMS};
        use lynx_dsp::effects::{EffectParams, MAX_EFFECT_PARAMS};
        use std::collections::BTreeMap;
        // the blood case of tests/DistructorTests.inc, through the blob + Effect wrapper
        let mut m = default_module(ModuleType::Distortion);
        for (k, v) in [(0, 3000), (1, 7000), (2, 6000), (3, 5000), (4, 4000), (5, 1)] {
            m.p[k] = v;
        }
        let mut st = State::default();
        st.modules.push(m);
        st.clip = false;
        let blob = pack_blob(&serialize(&st), &BTreeMap::new());
        let mut fx = make_distructor_effect(&blob);
        assert!(fx.as_any().downcast_ref::<DistructorEffect>().map(|e| e.is_valid()).unwrap_or(false));
        fx.prepare(44100.0);
        let mut p: EffectParams = [0.0; MAX_EFFECT_PARAMS];
        let mut head = [0.0f32; EFFECT_PARAMS];
        to_params(&st, &mut head);
        p[..EFFECT_PARAMS].copy_from_slice(&head);
        const N: usize = 6000;
        let (mut l, mut r) = (vec![0.0f32; N], vec![0.0f32; N]);
        let mut s: u32 = 12345;
        for i in 0..N {
            let env = (i % 8192) as f64 / 8192.0;
            for c in 0..2 {
                s = s.wrapping_mul(1664525).wrapping_add(1013904223);
                let v = ((s as i32 as f64) * 4.656612873077393e-10 * 0.6 * env) as f32;
                if c == 0 { l[i] = v } else { r[i] = v }
            }
        }
        let mut i = 0;
        while i < N {
            let k = 512.min(N - i);
            fx.process(&mut l[i..i + k], &mut r[i..i + k], k, &p, 120.0);
            i += k;
        }
        let ss: f64 = (0..N).map(|j| l[j] as f64 * l[j] as f64 + r[j] as f64 * r[j] as f64).sum();
        assert!((ss - 2001.1990785276823).abs() < 1e-8 * ss.max(1.0), "ss {ss}");
        assert!((l[100] as f64 - 0.0278644934).abs() < 1.1e-8, "y100 {}", l[100]);
        assert!((r[2500] as f64 + 0.601555288).abs() < 1.1e-8, "y2500 {}", r[2500]);
        assert!((l[5999] as f64 - 0.168672472).abs() < 1.1e-8, "y5999 {}", l[5999]);
        // an unparseable blob: valid=false and the signal passes unchanged
        let mut passthrough = make_distructor_effect(b"not a distructor blob");
        assert!(!passthrough.as_any().downcast_ref::<DistructorEffect>().map(|e| e.is_valid()).unwrap_or(true));
        passthrough.prepare(44100.0);
        let (mut l2, mut r2) = ([0.25f32, -0.5], [0.125f32, 0.75]);
        passthrough.process(&mut l2, &mut r2, 2, &p, 120.0);
        assert_eq!((l2, r2), ([0.25, -0.5], [0.125, 0.75]));
    }

    #[test]
    fn cab_impulse_file_decodes() {
        use crate::distructor_fx::{default_module, ModuleType};
        // undecodable bytes: no impulse, the cabinet passes the (wet) input through
        let mut m = default_module(ModuleType::AmpCab);
        m.impulse_file = b"not a wvpk file at all".to_vec();
        let mut module = DistructorModule::new();
        module.prepare(44100.0, 0.0);
        module.set(m);
        assert!(!module.cab.ready);
        let mut x = [0.25f32, -0.5, 0.125, 0.75];
        let want = x;
        module.process_interleaved(&mut x, 2);
        assert_eq!(x, want);
        // a real .wv from the lynx-codecs fixtures, when present in the tree: the impulse is
        // decoded and installed at the table level for the module's impulse index
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../lynx-codecs/tests/fixtures/stereo16.wv");
        if let Ok(bytes) = std::fs::read(&fixture) {
            let decoded = lynx_codecs::wavpack::decode_wavpack(&bytes).expect("fixture decodes");
            let mut m = default_module(ModuleType::AmpCab);
            m.impulse_file = bytes;
            let impulse = m.impulse;
            let mut module = DistructorModule::new();
            module.prepare(44100.0, 0.0);
            module.set(m);
            assert!(module.cab.ready);
            assert_eq!(module.cab.len as usize, decoded.channels[0].len().max(decoded.channels[1].len()));
            assert_eq!(module.cab.level, crate::distructor_fx::IMPULSE_TABLE[impulse.clamp(0, 58) as usize].level);
        }
    }
}

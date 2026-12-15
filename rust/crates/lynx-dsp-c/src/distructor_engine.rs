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

    /// Parameters 21 (threshold raw) and 22 (post gain).
    pub fn update(&mut self, p: &[i32; 36]) {
        self.thr = p[21] as f32 * 0.0078125;
        self.w = 1.0 - self.thr;
        if self.w <= 0.0 {
            self.w = 1.5258789e-05;
        }
        self.c = 1.0 / self.w;
        self.post = gain_law(p[22]);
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
    pub bias: f32,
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
    out.bias = if (f2.to_bits() as i32) > 0 { f3 } else { -f3 };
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
        if t.harmor_scale || algo - 2 == 9 {
            Self::set_target(&mut self.bias, t.bias);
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
}

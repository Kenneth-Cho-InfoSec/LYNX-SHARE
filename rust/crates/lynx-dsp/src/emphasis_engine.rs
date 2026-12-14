//! Port of `src/core/EmphasisEngine.{h,cpp}`: the look-ahead limiter of FL Studio's shared DSP
//! library (class "Limiter"), the engine under the Emphasis plug-in. Output is meant to be
//! bit-identical to the library for the same parameter calls, block sizes and input, so every
//! expression keeps the library's operation order (no fused multiply-add) and the `ildsp` float
//! routines of `ildsp_math` are used where the C++ uses them. Hex-float constants of the C++ are
//! written as their exact decimal values.
//!
//! The loudness / RMS meters are not reproduced (they never touch the audio), as in the C++.

use crate::denormals::ScopedFlushDenormals;
use crate::ildsp_math::{exp_d, expf, fmaxf, logf, powf};

const TINY: f32 = 1.1899999918796311e-07; // 0x1.ff19e2p-24
const M2PI: f64 = -6.283185307179586; // -2*pi
const TWO_PI: f64 = 6.283185307179586;
const K_LP20: f64 = -125.66370614359172; // -2*pi*20
const K_ES50: f64 = -125.6637042710566; // -2*pi/0.05 as the library rounds it
const K_5HZ: f64 = -31.41592653589793; // -2*pi*5
const K_LEVEL: f64 = -0.7853981633974483; // -2*pi*0.125
const K_SPLIT: f64 = -2010.6192982974676; // -2*pi*320
const K_METER: f64 = -20.94395052458925; // -2*pi*3.333
const K_FADE: f64 = -628.3185307179587; // -2*pi*100
const K_8MS: f64 = -785.3981260930391; // -2*pi/0.008
const K_1000: f64 = -6283.185307179586; // -2*pi*1000
const K_ES8: f64 = 20.88512243870902; // 8-stage smoother time scale

const ORDER_SCALE: [f32; 4] = [1.0, 0.4142135679721832, 0.25992104411125183, 0.18920712172985077];
const MS_TIME: [f32; 10] = [
    0.03200000151991844,
    0.01600000075995922,
    0.00800000037997961,
    0.004000000189989805,
    0.0020000000949949026,
    0.0010000000474974513,
    0.0005000000237487257,
    0.0002500000118743628,
    0.0001250000059371814,
    0.0,
];
const ATTACK_MUL: [f32; 10] = [
    3.0,
    2.0,
    1.5,
    1.25,
    1.125,
    1.0625,
    1.03125,
    1.0156199932098389,
    1.0078099966049194,
    1.003909945487976,
];
const K_LN10: f32 = 2.3025851249694824;
const K_NINTH: f32 = -0.1111111119389534;
const K_KNEE: f32 = 0.417032390832901;

const HB_A12: [f32; 6] = [
    0.01677466742694378,
    0.13902148604393005,
    0.3325011134147644,
    0.537661075592041,
    0.7214183807373047,
    0.8821858167648315,
];
const HB_B12: [f32; 6] = [
    0.06501319259405136,
    0.2309412956237793,
    0.43649423122406006,
    0.6329609751701355,
    0.8037808537483215,
    0.9599687457084656,
];
const HB_A6: [f32; 3] = [0.060297392308712006, 0.41259071230888367, 0.7727156281471252];
const HB_B6: [f32; 3] = [0.215971440076828, 0.6043586134910583, 0.9238861203193665];
const HB_A4: [f32; 2] = [0.079866424202919, 0.5453536510467529];
const HB_B4: [f32; 2] = [0.28382933139801025, 0.8344119191169739];

#[inline]
fn max0(x: f32) -> f32 {
    if x <= 0.0 { 0.0 } else { x }
}

/// cvttss2si (64-bit): truncation, i64::MIN for NaN and out of range.
#[inline]
fn cvtt64(x: f32) -> i64 {
    if !(x >= -9223372036854775808.0f32 && x < 9223372036854775808.0f32) {
        return i64::MIN;
    }
    x as i64
}

#[inline]
fn f2u64(x: f32) -> u64 {
    let mut x = x;
    let mut add: u64 = 0;
    if 9223372036854775808.0f32 <= x {
        x -= 9223372036854775808.0f32;
        if x < 9223372036854775808.0f32 {
            add = 0x8000000000000000;
        }
    }
    (cvtt64(x) as u64).wrapping_add(add)
}

#[inline]
fn u64f(u: u64) -> f32 {
    u as f32
}

/// floor through a 32-bit truncation, like the library.
#[inline]
fn floor_trick(x: f32) -> f32 {
    let i: i32 = if x >= -2147483648.0f32 && x < 2147483648.0f32 { x as i32 } else { i32::MIN };
    if i != i32::MIN && (i as f32) != x {
        return (i - if x.is_sign_negative() { 1 } else { 0 }) as f32;
    }
    if i == i32::MIN { x } else { i as f32 }
}

/// (float)(int32)u for the u32 bit patterns the oversampling shift produces.
#[inline]
fn i32u_f(u: u32) -> f32 {
    if (u as i32) < 0 {
        ((u as i32 as i64) as u64) as f32
    } else {
        (u as i32) as f32
    }
}

// --- sin to double precision, correctly rounded in practice (double-double), for the FIR design ---
#[derive(Clone, Copy)]
struct Dd {
    hi: f64,
    lo: f64,
}

fn quick_two_sum(a: f64, b: f64) -> Dd {
    let s = a + b;
    Dd { hi: s, lo: b - (s - a) }
}
fn two_sum(a: f64, b: f64) -> Dd {
    let s = a + b;
    let bb = s - a;
    Dd { hi: s, lo: (a - (s - bb)) + (b - bb) }
}
fn two_prod(a: f64, b: f64) -> Dd {
    let p = a * b;
    Dd { hi: p, lo: a.mul_add(b, -p) }
}
fn dd_add(a: Dd, b: Dd) -> Dd {
    let mut s = two_sum(a.hi, b.hi);
    let t = two_sum(a.lo, b.lo);
    s.lo += t.hi;
    s = quick_two_sum(s.hi, s.lo);
    s.lo += t.lo;
    quick_two_sum(s.hi, s.lo)
}
fn dd_mul(a: Dd, b: Dd) -> Dd {
    let mut p = two_prod(a.hi, b.hi);
    p.lo += a.hi * b.lo + a.lo * b.hi;
    quick_two_sum(p.hi, p.lo)
}
fn dd_div(a: Dd, b: f64) -> Dd {
    let q = a.hi / b;
    let p = two_prod(q, b);
    let r = (((a.hi - p.hi) - p.lo) + a.lo) / b;
    quick_two_sum(q, r)
}

fn sin_accurate(a: f64) -> f64 {
    if a == 0.0 || !a.is_finite() {
        return a.sin();
    }
    let (p1, p2, p3) = (3.141592653589793116 / 2.0, 1.224646799147353207e-16 / 2.0, -2.994769809718339666e-33 / 2.0);
    let k = (a * (2.0 / 3.141592653589793116)).round_ties_even();
    let mut r = Dd { hi: a, lo: 0.0 };
    let t1 = two_prod(k, p1);
    let t2 = two_prod(k, p2);
    r = dd_add(r, Dd { hi: -t1.hi, lo: -t1.lo });
    r = dd_add(r, Dd { hi: -t2.hi, lo: -t2.lo });
    r = dd_add(r, Dd { hi: -(k * p3), lo: 0.0 });
    let r2 = dd_mul(r, r);
    let q = (((k as i64) % 4) + 4) % 4;
    let (mut sum, mut term) = if q == 0 || q == 2 {
        (r, r)
    } else {
        (Dd { hi: 1.0, lo: 0.0 }, Dd { hi: 1.0, lo: 0.0 })
    };
    let mut n = if q == 0 || q == 2 { 1.0 } else { 0.0 };
    for _ in 0..30 {
        term = dd_mul(term, r2);
        term = dd_div(term, -(n + 1.0) * (n + 2.0));
        n += 2.0;
        sum = dd_add(sum, term);
        if term.hi.abs() < 1e-40 * sum.hi.abs() {
            break;
        }
    }
    if q >= 2 { -sum.hi } else { sum.hi }
}

pub mod detail {
    use super::*;

    /// Common smoother interface of `Es1` / `Es8` for `GrStatic`.
    pub trait Smoother {
        fn set_rate(&mut self, r: f32);
        fn refresh_coefs(&mut self);
        fn set_times(&mut self, att: f32, rel: f32);
        fn process(&mut self, buf: &mut [f32]);
    }

    #[derive(Clone, Copy, Debug)]
    pub struct Lp1 {
        pub sr: f32,
        pub isr: f32,
        pub c: f32,
        pub s: f32,
        pub cut: f32,
    }
    impl Default for Lp1 {
        fn default() -> Self {
            Self { sr: 0.0, isr: 0.0, c: 0.0, s: 0.0, cut: 20.0 }
        }
    }
    impl Lp1 {
        pub fn set_rate(&mut self, r: f32) {
            self.sr = r;
            self.isr = 1.0 / r;
            self.c = exp_d((self.isr as f64) * K_LP20) as f32;
        }
        pub fn prepare(&mut self, r: f32) {
            self.set_rate(r);
            self.c = exp_d(((self.cut as f64) * M2PI) * (self.isr as f64)) as f32;
        }
        pub fn set_coef(&mut self, hz: f32, k: f64) {
            self.cut = hz;
            self.c = exp_d((self.isr as f64) * k) as f32;
        }
        pub fn process(&mut self, buf: &mut [f32]) {
            let mut y = self.s;
            let c = self.c;
            for v in buf.iter_mut() {
                let x = *v;
                y = (y - x) * c + x;
                *v = y;
            }
            self.s = y;
        }
    }

    #[derive(Clone, Copy, Debug)]
    pub struct Hp1 {
        pub sr: f32,
        pub isr: f32,
        pub c: f32,
        pub s: f32,
        pub cut: f32,
    }
    impl Default for Hp1 {
        fn default() -> Self {
            Self { sr: 0.0, isr: 0.0, c: 0.0, s: 0.0, cut: 20.0 }
        }
    }
    impl Hp1 {
        pub fn set_rate(&mut self, r: f32) {
            self.sr = r;
            self.isr = 1.0 / r;
            self.c = exp_d((self.isr as f64) * K_LP20) as f32;
        }
        pub fn prepare(&mut self, r: f32) {
            self.set_rate(r);
            self.c = exp_d(((self.cut as f64) * M2PI) * (self.isr as f64)) as f32;
        }
        pub fn process(&mut self, buf: &mut [f32]) {
            let mut y = self.s;
            let c = self.c;
            let n = buf.len();
            let n4 = n & !3;
            for i in 0..n {
                let x = buf[i];
                if i < n4 && (i & 3) != 3 {
                    y = (y - x) * c + x;
                    buf[i] = x - y;
                } else {
                    let t = (y - x) * c;
                    y = x + t;
                    buf[i] = -t;
                }
            }
            self.s = y;
        }
    }

    #[derive(Clone, Copy, Debug)]
    pub struct Es1 {
        pub sr: f32,
        pub isr: f32,
        pub c40: f32,
        pub c44: f32,
        pub s: f32,
        pub att: f32,
        pub rel: f32,
    }
    impl Default for Es1 {
        fn default() -> Self {
            Self { sr: 0.0, isr: 0.0, c40: 0.0, c44: 0.0, s: 0.0, att: 0.0, rel: 0.0 }
        }
    }
    impl Smoother for Es1 {
        fn set_rate(&mut self, r: f32) {
            self.sr = r;
            self.isr = 1.0 / r;
            let d = (self.isr as f64) * M2PI;
            self.c44 = exp_d(d / (self.att as f64)) as f32;
            self.c40 = exp_d(d / (self.rel as f64)) as f32;
        }
        fn refresh_coefs(&mut self) {
            let d = (self.isr as f64) * M2PI;
            self.c44 = exp_d(d / (self.att as f64)) as f32;
            self.c40 = exp_d(d / (self.rel as f64)) as f32;
        }
        fn set_times(&mut self, att: f32, rel: f32) {
            self.att = att;
            self.rel = rel;
        }
        fn process(&mut self, buf: &mut [f32]) {
            let mut y = self.s;
            let (ca, cr) = (self.c44, self.c40);
            for v in buf.iter_mut() {
                let x = *v;
                y = (y - x) * (if y < x { ca } else { cr }) + x;
                *v = y;
            }
            self.s = y;
        }
    }

    #[derive(Clone, Copy, Debug)]
    pub struct EsN {
        pub sr: f32,
        pub isr: f32,
        pub c40: f32,
        pub c44: f32,
        pub st: [f32; 8],
        pub order: u64,
        pub factor: f32,
        pub k: f32,
        pub att: f32,
        pub rel: f32,
    }
    impl Default for EsN {
        fn default() -> Self {
            Self { sr: 0.0, isr: 0.0, c40: 0.0, c44: 0.0, st: [0.0; 8], order: 1, factor: 0.0, k: 0.0, att: 0.0, rel: 0.0 }
        }
    }
    impl EsN {
        pub fn set_rate(&mut self, r: f32) {
            self.sr = r;
            self.isr = 1.0 / r;
            self.factor = (((self.isr as f64) * TWO_PI) * (self.k as f64)) as f32;
            self.c44 = expf(-(self.factor / self.att));
            self.c40 = expf(-(self.factor / self.rel));
        }
        pub fn set_order(&mut self, n: u64) {
            self.order = n;
            self.k = 1.0 / (powf(2.0f32, 1.0f32 / (n as f32)) - 1.0f32).sqrt();
            self.factor = (((self.isr as f64) * TWO_PI) * (self.k as f64)) as f32;
            self.c44 = expf(-(self.factor / self.att));
            self.c40 = expf(-(self.factor / self.rel));
        }
        pub fn prepare(&mut self, r: f32) {
            self.set_rate(r);
            self.set_order(1);
            self.c44 = expf(-(self.factor / self.att));
            self.c40 = expf(-(self.factor / self.rel));
        }
    }

    #[derive(Clone, Copy, Debug)]
    pub struct Es8 {
        pub sr: f32,
        pub isr: f32,
        pub c40: f32,
        pub c44: f32,
        pub st: [f32; 8],
        pub factor: f32,
        pub att: f32,
        pub rel: f32,
    }
    impl Default for Es8 {
        fn default() -> Self {
            Self { sr: 0.0, isr: 0.0, c40: 0.0, c44: 0.0, st: [0.0; 8], factor: 0.0, att: 0.0, rel: 0.0 }
        }
    }
    impl Smoother for Es8 {
        fn set_rate(&mut self, r: f32) {
            self.sr = r;
            self.isr = 1.0 / r;
            self.factor = ((self.isr as f64) * K_ES8) as f32;
            self.c44 = expf(-(self.factor / self.att));
            self.c40 = expf(-(self.factor / self.rel));
        }
        fn refresh_coefs(&mut self) {
            self.c44 = expf(-(self.factor / self.att));
            self.c40 = expf(-(self.factor / self.rel));
        }
        fn set_times(&mut self, att: f32, rel: f32) {
            self.att = att;
            self.rel = rel;
        }
        fn process(&mut self, buf: &mut [f32]) {
            let mut s = self.st;
            let (ca, cr) = (self.c44, self.c40);
            for v in buf.iter_mut() {
                let mut x = *v;
                for st in s.iter_mut() {
                    x = (*st - x) * (if *st < x { ca } else { cr }) + x;
                    *st = x;
                }
                *v = x;
            }
            self.st = s;
        }
    }

    #[derive(Clone, Copy, Debug)]
    pub struct Ph1 {
        pub sr: f32,
        pub len: f32,
        pub v: f32,
        pub hold: f32,
        pub cnt: u64,
    }
    impl Default for Ph1 {
        fn default() -> Self {
            Self { sr: 0.0, len: 0.0, v: 0.0, hold: 0.0, cnt: 0 }
        }
    }
    impl Ph1 {
        pub fn set_rate(&mut self, r: f32) {
            self.sr = r;
            self.hold = max0(self.hold);
            self.len = self.hold * r;
        }
    }

    #[derive(Clone, Copy, Debug)]
    pub struct Ph8 {
        pub sr: f32,
        pub len: f32,
        pub hold: f32,
        pub cnt: [u64; 8],
        pub v: [f32; 8],
    }
    impl Default for Ph8 {
        fn default() -> Self {
            Self { sr: 0.0, len: 0.0, hold: 0.0, cnt: [0; 8], v: [0.0; 8] }
        }
    }
    impl Ph8 {
        pub fn set_rate(&mut self, r: f32) {
            self.sr = r;
            self.hold = max0(self.hold);
            self.len = (self.hold * 0.125) * r;
        }
        pub fn process(&mut self, buf: &mut [f32]) {
            let mut vv = self.v;
            let mut cc: [i64; 8] = std::array::from_fn(|j| self.cnt[j] as i64);
            let l = self.len;
            for slot in buf.iter_mut() {
                let mut x = *slot;
                for j in 0..8 {
                    if vv[j] <= x || l <= (cc[j] as f32) {
                        cc[j] = 0;
                    } else {
                        cc[j] += 1;
                        x = vv[j];
                    }
                    vv[j] = x;
                }
                *slot = x;
            }
            self.v = vv;
            self.cnt = std::array::from_fn(|j| cc[j] as u64);
        }
        pub fn reset(&mut self) {
            self.cnt = [0; 8];
            self.v = [0.0; 8];
        }
    }

    /// Peak hold -> max 1 -> smoother -> min (1/x, 1), plus a block activity measure.
    pub struct GrStatic<S> {
        pub sr: f32,
        pub act: Ph1,
        pub ph: Ph8,
        pub es: S,
        pub att: f32,
        pub hold: f32,
        pub rel: f32,
        pub last: f32,
        pub activity: f32,
    }
    impl<S: Smoother> Default for GrStatic<S>
    where
        S: Default,
    {
        fn default() -> Self {
            Self { sr: 0.0, act: Ph1::default(), ph: Ph8::default(), es: S::default(), att: 0.0, hold: 0.0, rel: 0.0, last: 0.0, activity: 0.0 }
        }
    }
    impl<S: Smoother> GrStatic<S> {
        pub fn set_rate(&mut self, r: f32) {
            self.sr = r;
            self.es.set_rate(r);
            self.ph.set_rate(r);
            let h = max0(self.hold);
            self.es.set_times(self.att, self.rel);
            self.es.refresh_coefs();
            self.ph.hold = h;
            self.ph.len = (h * 0.125) * self.ph.sr;
            self.act.set_rate(r);
            self.act.len = self.act.sr * 0.02500000037252903;
            self.act.hold = 0.02500000037252903;
        }
        pub fn process(&mut self, buf: &mut [f32]) {
            let n = buf.len();
            let mut count = 0.0f32;
            let mut v = self.act.v;
            let mut cnt = self.act.cnt;
            for &x in buf.iter() {
                if v <= x || self.act.len <= u64f(cnt) {
                    cnt = 0;
                    v = x;
                } else {
                    cnt += 1;
                }
                count = (if 1.001867413520813f32 <= v { 1.0 } else { 0.0 }) + count;
            }
            self.act.v = v;
            self.act.cnt = cnt;
            self.activity = count / (n as f32);
            self.ph.process(buf);
            let n4 = n & !3;
            for i in 0..n {
                buf[i] = if i < n4 {
                    if buf[i] > 1.0 { buf[i] } else { 1.0 }
                } else if buf[i] <= 1.0 {
                    1.0
                } else {
                    buf[i]
                };
            }
            self.es.process(buf);
            for v in buf.iter_mut() {
                let g = 1.0 / *v;
                *v = if 1.0 <= g { 1.0 } else { g };
            }
            self.last = buf[n - 1];
        }
    }

    #[derive(Clone, Copy, Debug)]
    pub struct GrAdaptive {
        pub sr: f32,
        pub isr: f32,
        pub ph: Ph8,
        pub es: EsN,
        pub es1: Es1,
        pub lp: Lp1,
        pub g: f32,
        pub a: f32,
        pub b: f32,
        pub rel1: f32,
        pub rel2: f32,
        pub thr: f32,
        pub scale: f32,
        pub mult: f32,
        pub flag: bool,
        pub att: f32,
        pub hold: f32,
        pub w: f32,
    }
    impl Default for GrAdaptive {
        fn default() -> Self {
            Self {
                sr: 0.0,
                isr: 0.0,
                ph: Ph8::default(),
                es: EsN::default(),
                es1: Es1::default(),
                lp: Lp1::default(),
                g: 0.0,
                a: 0.0,
                b: 0.0,
                rel1: 0.15,
                rel2: 0.6,
                thr: 0.0,
                scale: 1.0,
                mult: 10.0,
                flag: true,
                att: 10.05,
                hold: 0.05,
                w: 1.0,
            }
        }
    }
    impl GrAdaptive {
        pub fn set_rate(&mut self, r: f32) {
            self.sr = r;
            self.isr = 1.0 / r;
            self.ph.set_rate(r);
            self.es.set_rate(r);
            self.es1.set_rate(r);
            self.lp.set_rate(r);
            self.es.att = self.att;
            self.es.c44 = expf(-(self.es.factor / self.att));
            self.es1.att = self.att;
            self.es1.c44 = exp_d(((self.es1.isr as f64) * M2PI) / (self.att as f64)) as f32;
            self.lp.cut = 20.0;
            let h = max0(self.hold);
            self.rel1 = self.w * 0.15000000596046448;
            self.ph.hold = h;
            self.ph.len = (h * 0.125) * self.ph.sr;
            self.rel2 = (self.rel1 * 4.0) * self.w;
            self.lp.c = exp_d((self.lp.isr as f64) * K_LP20) as f32;
        }
        pub fn prepare(&mut self, r: f32) {
            self.set_rate(r);
            self.es.set_order(1);
            self.set_rate(r);
        }
        pub fn process(&mut self, buf: &mut [f32]) {
            self.ph.process(buf);
            const DB: f32 = 8.68588924407959; // 20 / ln 10
            if self.es.order == 1 {
                let (mut gg, mut ga, mut gb) = (self.g, self.a, self.b);
                for slot in buf.iter_mut() {
                    let a_prev = ga;
                    let mut rt: f32 = 0.004999999888241291;
                    if !self.flag {
                        let g1 = if gg <= TINY { TINY } else { gg };
                        let e = self.scale * *slot;
                        let mut s = (self.lp.s - e) * self.lp.c + e;
                        self.lp.s = s;
                        if s <= TINY {
                            s = TINY;
                        }
                        let mut q = s / g1;
                        if q <= TINY {
                            q = TINY;
                        }
                        let l1 = logf(q) * DB;
                        let lim = 6.0f32 - self.thr;
                        let l2 = logf(g1) * DB;
                        let k2 = self.thr * -0.33000001311302185;
                        let mut factor = 1.0f32;
                        if l2 < k2 || l1 < self.thr * -0.5 {
                            factor = (l2 - k2).abs().sqrt() * self.mult + 1.0;
                        }
                        let fast = lim < l1 && gb < a_prev;
                        rt = (if fast { self.rel1 } else { self.rel2 }) * factor;
                    }
                    let mut x = *slot;
                    if x <= 1.0 {
                        x = 1.0;
                    }
                    *slot = x;
                    self.es1.rel = rt;
                    self.es1.c40 = exp_d(((self.es1.isr as f64) * M2PI) / (rt as f64)) as f32;
                    let mut s1 = (self.es1.s - x) * (if self.es1.s < x { self.es1.c44 } else { self.es1.c40 }) + x;
                    self.es1.s = s1;
                    if s1 <= TINY {
                        s1 = TINY;
                    }
                    let mut gain = 1.0 / s1;
                    if 1.0 <= gain {
                        gain = 1.0;
                    }
                    *slot = gain;
                    gg = gain;
                    ga = gain;
                    gb = a_prev;
                }
                self.g = gg;
                self.a = ga;
                self.b = gb;
                return;
            }
            let (mut gg, mut ga, mut gb) = (self.g, self.a, self.b);
            let ord = (self.es.order.min(8)) as usize;
            for slot in buf.iter_mut() {
                let a_prev = ga;
                let mut rt: f32 = 0.004999999888241291;
                if !self.flag {
                    let e = self.scale * *slot;
                    self.lp.s = (self.lp.s - e) * self.lp.c + e;
                    let num = fmaxf(TINY, self.lp.s);
                    let den = fmaxf(TINY, gg);
                    let mut q = num / den;
                    if q <= TINY {
                        q = TINY;
                    }
                    let l1 = logf(q) * DB;
                    let g1 = if gg <= TINY { TINY } else { gg };
                    let lim = 6.0f32 - self.thr;
                    let l2 = logf(g1) * DB;
                    let k2 = self.thr * -0.33000001311302185;
                    let mut factor = 1.0f32;
                    if l2 < k2 || l1 < self.thr * -0.5 {
                        factor = (l2 - k2).abs().sqrt() * self.mult + 1.0;
                    }
                    let fast = lim < l1 && gb < a_prev;
                    rt = (if fast { self.rel1 } else { self.rel2 }) * factor;
                }
                let mut x = *slot;
                if x <= 1.0 {
                    x = 1.0;
                }
                *slot = x;
                self.es.rel = rt;
                self.es.c40 = expf(-(self.es.factor / rt));
                for j in 0..ord {
                    x = (self.es.st[j] - x) * (if self.es.st[j] < x { self.es.c44 } else { self.es.c40 }) + x;
                    self.es.st[j] = x;
                }
                let mut last = self.es.st[ord - 1];
                if last <= TINY {
                    last = TINY;
                }
                let mut gain = 1.0 / last;
                if 1.0 <= gain {
                    gain = 1.0;
                }
                let mut s0 = self.es.st[0];
                if s0 <= TINY {
                    s0 = TINY;
                }
                *slot = gain;
                ga = 1.0 / s0;
                if 1.0 <= ga {
                    ga = 1.0;
                }
                gb = a_prev;
                gg = gain;
            }
            self.g = gg;
            self.a = ga;
            self.b = gb;
        }
    }

    pub const RING_SIZE: usize = 0x40000;

    #[derive(Clone, Debug)]
    pub struct DelayInt {
        pub sr: f32,
        pub isr: f32,
        pub t: f32,
        pub d: u64,
        pub w: u64,
        pub buf: Vec<f32>,
    }
    impl Default for DelayInt {
        fn default() -> Self {
            Self { sr: 0.0, isr: 0.0, t: 0.0, d: 0, w: 0, buf: Vec::new() }
        }
    }
    impl DelayInt {
        pub fn set_rate(&mut self, r: f32) {
            self.sr = r;
            self.isr = 1.0 / r;
            self.d = f2u64(max0(r * self.t));
        }
        pub fn step(&mut self, x: f32) -> f32 {
            let di = self.d as u32;
            let mut wi = self.w as u32;
            self.buf[wi as usize] = x;
            let out = self.buf[(wi.wrapping_sub(di) as usize) & (RING_SIZE - 1)];
            wi = (wi + 1) & ((RING_SIZE - 1) as u32);
            self.w = wi as u64;
            out
        }
        pub fn process(&mut self, buf: &mut [f32]) {
            for v in buf.iter_mut() {
                *v = self.step(*v);
            }
        }
        pub fn process_from(&mut self, inp: &[f32], out: &mut [f32]) {
            for (o, &x) in out.iter_mut().zip(inp.iter()) {
                *o = self.step(x);
            }
        }
        pub fn reset(&mut self) {
            self.buf.iter_mut().for_each(|v| *v = 0.0);
            self.w = 0;
        }
    }

    #[derive(Clone, Debug)]
    pub struct DelayLerp {
        pub sr: f32,
        pub isr: f32,
        pub t: f32,
        pub target: f32,
        pub cur: f32,
        pub c: f32,
        pub w: u64,
        pub buf: Vec<f32>,
    }
    impl Default for DelayLerp {
        fn default() -> Self {
            Self { sr: 0.0, isr: 0.0, t: 0.0, target: 0.0, cur: 0.0, c: 0.0, w: 0, buf: Vec::new() }
        }
    }
    impl DelayLerp {
        pub fn set_rate(&mut self, r: f32) {
            self.sr = r;
            self.isr = 1.0 / r;
            self.c = exp_d((self.isr as f64) * K_5HZ) as f32;
            self.target = u64f(f2u64(max0(r * self.t)));
        }
        pub fn step(&mut self, x: f32) -> f32 {
            let tgt = self.target;
            let near = tgt * 0.0010000000474974513;
            let rounded = tgt.round();
            let mut y = self.cur;
            let mut wi = self.w as u32;
            self.buf[wi as usize] = x;
            y = (y - tgt) * self.c + tgt;
            let d = if (y - tgt).abs() < near { rounded } else { y };
            let di = f2u64(d);
            let r = (wi.wrapping_sub(di as u32) as usize) & (RING_SIZE - 1);
            let x0 = self.buf[r];
            let out = (self.buf[(r + 1) & (RING_SIZE - 1)] - x0) * (d - u64f(di)) + x0;
            wi = (wi + 1) & ((RING_SIZE - 1) as u32);
            self.cur = y;
            self.w = wi as u64;
            out
        }
        pub fn process(&mut self, buf: &mut [f32]) {
            for v in buf.iter_mut() {
                *v = self.step(*v);
            }
        }
        pub fn reset(&mut self) {
            self.buf.iter_mut().for_each(|v| *v = 0.0);
            self.w = 0;
        }
    }

    #[derive(Clone, Copy, Debug)]
    pub struct HbSection {
        pub c: f32,
        pub x1: f32,
        pub x2: f32,
        pub y1: f32,
        pub y2: f32,
    }
    impl Default for HbSection {
        fn default() -> Self {
            Self { c: 0.0, x1: 0.0, x2: 0.0, y1: 0.0, y2: 0.0 }
        }
    }

    #[derive(Clone, Copy, Debug)]
    pub struct Halfband {
        pub a: [HbSection; 6],
        pub b: [HbSection; 6],
        pub na: i32,
        pub nb: i32,
        pub prev: f32,
    }
    impl Default for Halfband {
        fn default() -> Self {
            Self { a: [HbSection::default(); 6], b: [HbSection::default(); 6], na: 0, nb: 0, prev: 0.0 }
        }
    }
    impl Halfband {
        pub fn init(&mut self, coefs: i32) {
            let (ca, cb): (&[f32], &[f32]) = if coefs == 12 {
                (&HB_A12, &HB_B12)
            } else if coefs == 6 {
                (&HB_A6, &HB_B6)
            } else {
                (&HB_A4, &HB_B4)
            };
            self.na = coefs / 2;
            self.nb = coefs / 2;
            for k in 0..(self.na as usize) {
                self.a[k] = HbSection { c: ca[k], x1: 0.0, x2: 0.0, y1: 0.0, y2: 0.0 };
                self.b[k] = HbSection { c: cb[k], x1: 0.0, x2: 0.0, y1: 0.0, y2: 0.0 };
            }
            self.prev = 0.0;
        }
        pub fn reset(&mut self) {
            for s in self.a.iter_mut().chain(self.b.iter_mut()) {
                s.x1 = 0.0;
                s.x2 = 0.0;
                s.y1 = 0.0;
                s.y2 = 0.0;
            }
        }
        /// One sample through both all-pass chains (state stays in the sections).
        pub fn run(&mut self, x: f32) -> f32 {
            let mut v = x;
            for k in 0..(self.na as usize) {
                let s = &mut self.a[k];
                let old = s.x1;
                s.x1 = v;
                v = (v - s.y2) * s.c + s.x2;
                s.x2 = old;
                s.y2 = s.y1;
                s.y1 = v;
            }
            let o = (v + self.prev) * 0.5;
            let mut v = x;
            for k in 0..(self.nb as usize) {
                let s = &mut self.b[k];
                let old = s.x1;
                s.x1 = v;
                v = (v - s.y2) * s.c + s.x2;
                s.x2 = old;
                s.y2 = s.y1;
                s.y1 = v;
            }
            self.prev = v;
            o
        }
    }

    #[derive(Clone, Copy, Debug)]
    pub struct Oversampler {
        pub hb: [Halfband; 10],
    }
    impl Default for Oversampler {
        fn default() -> Self {
            Self { hb: [Halfband::default(); 10] }
        }
    }
    fn hb_base(os: i32) -> usize {
        if os == 2 { 0 } else if os == 4 { 1 } else if os == 8 { 3 } else { 6 }
    }
    fn hb_stages(os: i32) -> i32 {
        if os == 2 { 1 } else if os == 4 { 2 } else if os == 8 { 3 } else { 4 }
    }
    impl Oversampler {
        pub fn init(&mut self) {
            const KINDS: [i32; 10] = [12, 12, 6, 12, 6, 4, 12, 6, 4, 4];
            for k in 0..10 {
                self.hb[k].init(KINDS[k]);
            }
        }
        pub fn reset(&mut self) {
            for h in self.hb.iter_mut() {
                h.reset();
            }
        }
        /// One channel up: input scaled into scratch/out, stage-major like the C++.
        pub fn up1(&mut self, inp: &[f32], out: &mut [f32], scratch: &mut [f32], n: usize, os: i32) {
            let base = hb_base(os);
            let stages = hb_stages(os);
            let first_in_scratch = (stages - 1) % 2 == 0;
            // stage s writes to out when (stages-1-s) is even
            let (mut src, mut dst): (&mut [f32], &mut [f32]) = if first_in_scratch {
                (scratch, out)
            } else {
                (out, scratch)
            };
            for i in 0..n {
                src[i] = if os == 2 { inp[i] + inp[i] } else { inp[i] * (os as f32) };
            }
            let mut len = n;
            for s in 0..stages {
                let hi = base + (s as usize);
                let hb = &mut self.hb[hi];
                for i in 0..len {
                    let x = src[i];
                    dst[2 * i] = hb.run(x);
                    dst[2 * i + 1] = hb.run(0.0);
                }
                std::mem::swap(&mut src, &mut dst);
                len *= 2;
            }
        }
        /// One channel down in place (buf holds os*n samples; destroyed) into out.
        pub fn down1(&mut self, buf: &mut [f32], out: &mut [f32], n: usize, os: i32) {
            let base = hb_base(os);
            let stages = hb_stages(os);
            let mut len = n * (os as usize);
            for s in (0..stages).rev() {
                let hb = &mut self.hb[base + (s as usize)];
                if s == 0 {
                    for i in 0..(len / 2) {
                        let a = buf[2 * i];
                        let b = buf[2 * i + 1];
                        let v = hb.run(a);
                        hb.run(b);
                        out[i] = v;
                    }
                } else {
                    // in place: write index < read index
                    for i in 0..(len / 2) {
                        let a = buf[2 * i];
                        let b = buf[2 * i + 1];
                        let v = hb.run(a);
                        hb.run(b);
                        buf[i] = v;
                    }
                }
                len /= 2;
            }
            let _ = buf;
        }
    }

    pub struct TruePeak {
        pub coef: [f32; 385],
        pub acc: [f32; 392],
        pub pos: i32,
    }
    impl Default for TruePeak {
        fn default() -> Self {
            Self { coef: [0.0; 385], acc: [0.0; 392], pos: 0 }
        }
    }
    impl TruePeak {
        pub const FACTOR: usize = 4;
        pub const TAPS: usize = 96 * 4 + 1;
        pub const BUF_LEN: usize = 98 * 4;
        pub fn init(&mut self) {
            const PI: f64 = 3.141592653589793;
            let inv = 1.0 / (Self::FACTOR as f64);
            for j in 0..Self::TAPS {
                let x = ((inv * (j as f64) - 48.0) as f32) as f64;
                let mut s = 1.0;
                if 1.0e-6 <= x.abs() {
                    let xp = x * PI;
                    s = sin_accurate(xp) / xp;
                }
                let win = sin_accurate(((j as f64) / ((Self::TAPS - 1) as f64)) * PI);
                self.coef[j] = (win * s) as f32;
            }
            self.acc = [0.0; Self::BUF_LEN];
            self.pos = 0;
        }
        pub fn process(&mut self, inp: &[f32], out: &mut [f32], scratch: &mut [f32], n: usize) {
            for i in 0..n {
                let x = inp[i];
                let pos = self.pos as usize;
                if Self::BUF_LEN <= Self::TAPS + pos {
                    let m = Self::BUF_LEN - pos;
                    for k in 0..m {
                        self.acc[pos + k] = self.coef[k] * x + self.acc[pos + k];
                    }
                    let rest = Self::TAPS + pos - Self::BUF_LEN;
                    for k in 0..rest {
                        self.acc[k] = self.coef[m + k] * x + self.acc[k];
                    }
                } else {
                    for k in 0..Self::TAPS {
                        self.acc[pos + k] = self.coef[k] * x + self.acc[pos + k];
                    }
                }
                let mut z = pos + Self::TAPS;
                if z >= Self::BUF_LEN {
                    z -= Self::BUF_LEN;
                }
                for _ in 0..Self::FACTOR {
                    self.acc[z] = 0.0;
                    z = if z + 1 < Self::BUF_LEN { z + 1 } else { 0 };
                }
                let old = pos;
                let mut np = pos + Self::FACTOR;
                if np >= Self::BUF_LEN {
                    np -= Self::BUF_LEN;
                }
                self.pos = np as i32;
                scratch[i * Self::FACTOR..i * Self::FACTOR + Self::FACTOR].copy_from_slice(&self.acc[old..old + Self::FACTOR]);
            }
            for i in 0..n {
                let q = &scratch[i * Self::FACTOR..i * Self::FACTOR + Self::FACTOR];
                let (a0, a1, a2, a3) = (q[0].abs(), q[1].abs(), q[2].abs(), q[3].abs());
                let m1 = if a3 <= a2 { a2 } else { a3 };
                let m2 = if a1 <= a0 { a0 } else { a1 };
                out[i] = if m1 <= m2 { m2 } else { m1 };
            }
        }
    }
}

use detail::*;

/// The shared library's limiter engine (see the module docs for the parameter indices).
pub struct Engine {
    sr: f32,
    isr: f32,
    max_block: usize,
    prepared: bool,
    p: [f32; 28],
    p_os: f32,
    p_mode_low: f32,
    p_gin: f32,
    p_gin_inv: f32,
    p_out: f32,
    p19: f32,
    p20: f32,
    p_att: f32,
    p22: f32,
    knee_t: f32,
    knee_r: f32,
    a_delta: f32,
    a_tp: f32,
    a_ms: f32,
    a_os: f32,
    a_hard: f32,
    a_os_f: f32,
    a_la: f32,
    a_instant: f32,
    enable: bool,
    muted: bool,
    pending: bool,
    fade_count: u64,
    grar: [GrAdaptive; 2],
    gr_os: [GrStatic<Es8>; 2],
    gr_tp: [GrStatic<Es8>; 2],
    gr_ms: [GrStatic<Es1>; 2],
    look: [DelayLerp; 2],
    look_os: [DelayLerp; 2],
    ms_delay: [DelayInt; 2],
    tp_delay: [DelayInt; 2],
    dry: [DelayInt; 2],
    lvl_in: [Lp1; 2],
    lvl_out: [Lp1; 2],
    e_lo: [Lp1; 2],
    e_hi: [Lp1; 2],
    split: [Lp1; 2],
    fade: [Lp1; 2],
    meter: [Lp1; 2],
    dc: [Hp1; 2],
    lp_bypass: Lp1,
    lp_gain: Lp1,
    lp_out: Lp1,
    lp_att: Lp1,
    es_bal: Es1,
    up_main: [Oversampler; 2],
    down_main: [Oversampler; 2],
    up_dry: [Oversampler; 2],
    down_dry: [Oversampler; 2],
    tp: [TruePeak; 2],
    xin: [Vec<f32>; 2],
    b8: [Vec<f32>; 2],
    b10: [Vec<f32>; 2],
    b12: [Vec<f32>; 2],
    b14: [Vec<f32>; 2],
    b16: [Vec<f32>; 2],
    b18: [Vec<f32>; 2],
    b22: [Vec<f32>; 2],
    b24: [Vec<f32>; 2],
    b26: [Vec<f32>; 2],
    b20: Vec<f32>,
    b21: Vec<f32>,
    tp_scratch: Vec<f32>,
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

impl Engine {
    pub fn new() -> Self {
        let mut e = Engine {
            sr: 44100.0,
            isr: 1.0 / 44100.0,
            max_block: 0,
            prepared: false,
            p: [
                0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 2.0, 7.0, 0.0, 4.0, 1.0, 1.0, 1.0,
                0.99966854, 0.0, 1.0, 10.05, 0.0, 1.0, 1.0, 0.0, 1.0, 1.0,
            ],
            p_os: 4.0,
            p_mode_low: 1.0,
            p_gin: 1.0,
            p_gin_inv: 1.0,
            p_out: 0.99966854,
            p19: 0.0,
            p20: 1.0,
            p_att: 10.05,
            p22: 0.0,
            knee_t: 1.0,
            knee_r: 1.0,
            a_delta: 0.0,
            a_tp: 0.0,
            a_ms: 0.0,
            a_os: 2.0,
            a_hard: 7.0,
            a_os_f: 4.0,
            a_la: 0.0,
            a_instant: 1.0,
            enable: true,
            muted: true,
            pending: false,
            fade_count: 0,
            grar: [GrAdaptive::default(), GrAdaptive::default()],
            gr_os: [GrStatic::default(), GrStatic::default()],
            gr_tp: [GrStatic::default(), GrStatic::default()],
            gr_ms: [GrStatic::default(), GrStatic::default()],
            look: [DelayLerp::default(), DelayLerp::default()],
            look_os: [DelayLerp::default(), DelayLerp::default()],
            ms_delay: [DelayInt::default(), DelayInt::default()],
            tp_delay: [DelayInt::default(), DelayInt::default()],
            dry: [DelayInt::default(), DelayInt::default()],
            lvl_in: [Lp1::default(), Lp1::default()],
            lvl_out: [Lp1::default(), Lp1::default()],
            e_lo: [Lp1::default(), Lp1::default()],
            e_hi: [Lp1::default(), Lp1::default()],
            split: [Lp1::default(), Lp1::default()],
            fade: [Lp1::default(), Lp1::default()],
            meter: [Lp1::default(), Lp1::default()],
            dc: [Hp1::default(), Hp1::default()],
            lp_bypass: Lp1::default(),
            lp_gain: Lp1::default(),
            lp_out: Lp1::default(),
            lp_att: Lp1::default(),
            es_bal: Es1::default(),
            up_main: [Oversampler::default(), Oversampler::default()],
            down_main: [Oversampler::default(), Oversampler::default()],
            up_dry: [Oversampler::default(), Oversampler::default()],
            down_dry: [Oversampler::default(), Oversampler::default()],
            tp: [TruePeak::default(), TruePeak::default()],
            xin: [Vec::new(), Vec::new()],
            b8: [Vec::new(), Vec::new()],
            b10: [Vec::new(), Vec::new()],
            b12: [Vec::new(), Vec::new()],
            b14: [Vec::new(), Vec::new()],
            b16: [Vec::new(), Vec::new()],
            b18: [Vec::new(), Vec::new()],
            b22: [Vec::new(), Vec::new()],
            b24: [Vec::new(), Vec::new()],
            b26: [Vec::new(), Vec::new()],
            b20: Vec::new(),
            b21: Vec::new(),
            tp_scratch: Vec::new(),
        };
        e.p[18] = 0.999668538570404;
        for ch in 0..2 {
            e.up_main[ch].init();
            e.down_main[ch].init();
            e.up_dry[ch].init();
            e.down_dry[ch].init();
            e.tp[ch].init();
            e.grar[ch].es.att = e.grar[ch].att;
        }
        e
    }

    pub fn prepare(&mut self, sample_rate: f32, max_block_size: i32) {
        let _ftz = ScopedFlushDenormals::new();
        self.max_block = (max_block_size.max(1)) as usize;
        let n = self.max_block;
        for ch in 0..2 {
            self.xin[ch].assign(n, 0.0);
            self.b8[ch].assign(n, 0.0);
            self.b14[ch].assign(n, 0.0);
            self.b16[ch].assign(n, 0.0);
            self.b18[ch].assign(n, 0.0);
            self.b22[ch].assign(n, 0.0);
            self.b24[ch].assign(n, 0.0);
            self.b26[ch].assign(n, 0.0);
            self.b10[ch].assign(16 * n, 0.0);
            self.b12[ch].assign(16 * n, 0.0);
            if self.look[ch].buf.len() != RING_SIZE {
                self.look[ch].buf.assign(RING_SIZE, 0.0);
            }
            if self.look_os[ch].buf.len() != RING_SIZE {
                self.look_os[ch].buf.assign(RING_SIZE, 0.0);
            }
            if self.ms_delay[ch].buf.len() != RING_SIZE {
                self.ms_delay[ch].buf.assign(RING_SIZE, 0.0);
            }
            if self.tp_delay[ch].buf.len() != RING_SIZE {
                self.tp_delay[ch].buf.assign(RING_SIZE, 0.0);
            }
            if self.dry[ch].buf.len() != RING_SIZE {
                self.dry[ch].buf.assign(RING_SIZE, 0.0);
            }
        }
        self.b20.assign(n, 0.0);
        self.b21.assign(n, 0.0);
        self.tp_scratch.assign(n * TruePeak::FACTOR, 0.0);

        self.sr = sample_rate;
        self.isr = 1.0 / sample_rate;
        let os_n = (f2u64(self.a_os_f)).max(1);
        let os_rate = (os_n as f32) * sample_rate;
        for ch in 0..2 {
            self.grar[ch].prepare(sample_rate);
            self.gr_os[ch].set_rate(os_rate);
            self.gr_ms[ch].set_rate(sample_rate);
            self.gr_tp[ch].set_rate(sample_rate);
            self.look[ch].set_rate(sample_rate);
            self.look_os[ch].set_rate(os_rate);
            self.ms_delay[ch].set_rate(sample_rate);
            self.tp_delay[ch].set_rate(sample_rate);
            self.dry[ch].set_rate(sample_rate);
            self.lvl_in[ch].prepare(sample_rate);
            self.lvl_out[ch].prepare(sample_rate);
            self.e_lo[ch].prepare(sample_rate);
            self.e_hi[ch].prepare(sample_rate);
            self.split[ch].prepare(sample_rate);
            self.fade[ch].prepare(sample_rate);
            self.meter[ch].prepare(sample_rate);
            self.dc[ch].prepare(sample_rate);
        }
        self.lp_bypass.prepare(sample_rate);
        self.lp_gain.prepare(sample_rate);
        self.lp_out.prepare(sample_rate);
        self.lp_att.prepare(sample_rate);
        self.es_bal.set_rate(sample_rate);
        self.defaults();
        self.prepared = true;
        self.resend_all();
    }

    fn defaults(&mut self) {
        for ch in 0..2 {
            {
                let gr = &mut self.grar[ch];
                gr.hold = 0.05000000074505806;
                gr.ph.hold = 0.05000000074505806;
                gr.ph.len = gr.ph.sr * 0.0062500000931322575;
                let la = (self.sr * 0.05000000074505806).round();
                self.look[ch].target = la;
                self.look[ch].t = la * self.look[ch].isr;
            }
            {
                let g1 = &mut self.gr_ms[ch];
                g1.att = 0.00800000037997961;
                g1.es.set_times(g1.att, g1.es.rel);
                let c8 = exp_d((g1.es.isr as f64) * K_8MS) as f32;
                g1.es.c44 = c8;
                g1.hold = 0.00800000037997961;
                g1.ph.hold = 0.00800000037997961;
                g1.ph.len = g1.ph.sr * 0.0010000000474974513;
                g1.rel = 0.00800000037997961;
                g1.es.rel = 0.00800000037997961;
                g1.es.c40 = c8;
                self.ms_delay[ch].t = 0.00800000037997961;
                self.ms_delay[ch].d = f2u64(max0(self.ms_delay[ch].sr * 0.00800000037997961));
            }
            {
                let g4 = &mut self.gr_tp[ch];
                g4.att = 0.004000000189989805;
                g4.es.set_times(g4.att, g4.es.rel);
                let c4 = expf(g4.es.factor * -249.99998474121094);
                g4.es.c44 = c4;
                g4.hold = 0.004000000189989805;
                g4.ph.hold = 0.004000000189989805;
                g4.ph.len = g4.ph.sr * 0.0005000000237487257;
                g4.rel = 0.004000000189989805;
                g4.es.rel = 0.004000000189989805;
                g4.es.c40 = c4;
                self.tp_delay[ch].t = 0.004000000189989805;
                self.tp_delay[ch].d = f2u64(max0(self.tp_delay[ch].sr * 0.004000000189989805));
            }
            self.lvl_in[ch].set_coef(0.125, K_LEVEL);
            self.lvl_out[ch].set_coef(0.125, K_LEVEL);
            self.e_lo[ch].set_coef(5.0, K_5HZ);
            self.e_hi[ch].set_coef(5.0, K_5HZ);
            self.split[ch].set_coef(320.0, K_SPLIT);
            self.meter[ch].set_coef(3.3333333, K_METER);
            self.fade[ch].set_coef(100.0, K_FADE);
            self.dc[ch].cut = 5.0;
            self.dc[ch].c = exp_d((self.dc[ch].isr as f64) * K_5HZ) as f32;
        }
        self.lp_att.set_coef(1000.0, K_1000);
        self.es_bal.att = 0.05000000074505806;
        self.es_bal.c44 = exp_d((self.es_bal.isr as f64) * K_ES50) as f32;
        self.es_bal.rel = 0.05000000074505806;
        self.es_bal.c40 = self.es_bal.c44;
    }

    fn resend_all(&mut self) {
        for k in 0..=12 {
            self.set(k, self.p[k as usize]);
        }
        self.set(25, self.p[25]);
        self.set(27, self.p[27]);
        self.set(26, self.p[26]);
    }

    fn defer(&mut self) {
        self.pending = true;
        self.enable = false;
    }

    fn latency_raw(&self) -> u64 {
        let mut lat: u64 = 0;
        if self.a_la == 0.0 || self.a_instant == 1.0 {
            lat = f2u64(self.look[0].target);
        }
        let os = (f2u64(self.a_os_f)).max(1);
        lat += f2u64(self.look_os[0].target) / os;
        if self.a_ms == 1.0 {
            lat += self.ms_delay[0].d;
        }
        self.tp_delay[0].d + lat
    }

    pub fn latency(&self) -> i32 {
        self.latency_raw() as i32
    }

    fn update_latency(&mut self, en: bool) {
        let lat = self.latency_raw();
        for ch in 0..2 {
            self.dry[ch].d = lat;
            self.dry[ch].t = u64f(lat) * self.dry[ch].isr;
        }
        if en {
            self.enable = true;
        }
    }

    pub fn set_param(&mut self, k: i32, v: f32) {
        let _ftz = ScopedFlushDenormals::new();
        self.set(k, v);
    }

    pub fn get_param(&self, k: i32) -> f32 {
        if (0..28).contains(&k) { self.p[k as usize] } else { 0.0 }
    }

    fn set(&mut self, k: i32, v: f32) {
        match k {
            0 => {
                self.p[0] = v;
            }
            1 => {
                self.p[1] = v.round();
                if !self.muted {
                    self.defer();
                    return;
                }
                self.a_delta = self.p[1];
                let pv = self.p[9];
                self.set(9, pv);
                self.enable = true;
            }
            2 => {
                self.p[2] = v.round();
                let ord = f2u64(self.p[2]) + 1;
                for gr in self.grar.iter_mut() {
                    gr.es.set_order(ord);
                    let s0 = gr.es.st[0];
                    for j in 1..8 {
                        gr.es.st[j] = s0;
                    }
                }
                let p8 = self.p[8];
                self.set(8, p8);
                let p26 = self.p[26];
                self.set(26, p26);
            }
            3 => {
                self.p[3] = v;
                if !self.muted {
                    self.defer();
                    return;
                }
                self.a_tp = v;
                self.update_latency(true);
            }
            4 => {
                self.p[4] = v;
                if !self.muted {
                    self.defer();
                    return;
                }
                self.a_ms = v;
                for ch in 0..2 {
                    if v <= 0.5 {
                        let g1 = &mut self.gr_ms[ch];
                        g1.att = 0.00800000037997961;
                        g1.es.set_times(g1.att, g1.es.rel);
                        let c8 = exp_d((g1.es.isr as f64) * K_8MS) as f32;
                        g1.es.c44 = c8;
                        g1.hold = 0.00800000037997961;
                        g1.ph.hold = 0.00800000037997961;
                        g1.ph.len = g1.ph.sr * 0.0010000000474974513;
                        g1.rel = 0.00800000037997961;
                        g1.es.rel = 0.00800000037997961;
                        g1.es.c40 = c8;
                        self.ms_delay[ch].t = 0.00800000037997961;
                        self.ms_delay[ch].d = f2u64(max0(self.ms_delay[ch].sr * 0.00800000037997961));
                    } else {
                        let idx = (f2u64(self.p[12])).clamp(2, 9) as usize;
                        let tm = MS_TIME[idx];
                        let g1 = &mut self.gr_ms[ch];
                        g1.att = tm;
                        g1.es.set_times(tm, g1.es.rel);
                        let c = exp_d((g1.es.isr as f64) * (M2PI / (tm as f64))) as f32;
                        g1.es.c44 = c;
                        let h = max0(tm);
                        g1.hold = tm;
                        g1.ph.hold = h;
                        g1.ph.len = (h * 0.125) * g1.ph.sr;
                        g1.rel = tm;
                        g1.es.rel = tm;
                        g1.es.c40 = c;
                        self.ms_delay[ch].t = tm;
                        self.ms_delay[ch].d = f2u64(max0(tm * self.ms_delay[ch].sr));
                    }
                }
                self.update_latency(true);
            }
            5 => {
                self.p[5] = v.round();
                self.p_mode_low = if self.p[5] > 1.0 { 0.0 } else { 1.0 };
                let p8 = self.p[8];
                self.set(8, p8);
                let p6 = self.p[6];
                self.set(6, p6);
            }
            6 => {
                self.p[6] = v;
                self.p_gin = expf(v * 0.115129254758358);
                self.p_gin_inv = 1.0 / self.p_gin;
                let sc = expf(v * -0.115129254758358);
                for gr in self.grar.iter_mut() {
                    gr.thr = v;
                    gr.scale = sc;
                }
                let p9 = self.p[9];
                self.set(9, p9);
            }
            7 => {
                self.p[7] = v;
            }
            8 => {
                self.p[8] = v;
                let mode = self.p[5];
                if mode == 0.0 {
                    self.set(22, 0.0);
                    self.set(20, 1.0);
                    self.set(19, 1.0);
                } else if mode == 2.0 {
                    self.set(22, 0.0);
                    let pv = self.p[8];
                    self.set(20, pv);
                    let pv = self.p[8];
                    self.set(19, pv);
                } else if mode == 1.0 {
                    self.set(22, v);
                    self.set(20, 0.0);
                    self.set(19, 1.0);
                } else {
                    self.set(22, v);
                    self.set(20, 0.0);
                    let pv = self.p[8];
                    self.set(19, pv);
                }
            }
            9 => {
                let plain = self.p[1] <= 0.5;
                self.p[9] = v;
                if plain {
                    let x = expf(v * 0.115129254758358);
                    self.p_out = if x < 0.999668538570404 { x } else { 0.999668538570404 };
                } else {
                    self.p_out = if self.p[10] < 0.5 { self.p_gin_inv } else { 1.0 };
                }
            }
            10 => {
                self.p[10] = v.round();
                let p9 = self.p[9];
                self.set(9, p9);
            }
            11 => {
                self.p[11] = v.round();
                if !self.muted {
                    self.defer();
                    return;
                }
                self.a_os = self.p[11];
                let mut f = self.p[11];
                if 9223372036854775808.0f32 <= f {
                    f -= 9223372036854775808.0f32;
                }
                let u: u32 = 1u32 << ((cvtt64(f) as u32) & 31);
                f = i32u_f(u);
                self.p_os = f;
                self.a_os_f = f;
                let mut rate = f * self.sr;
                if rate <= 44100.0 {
                    rate = 44100.0;
                }
                for ch in 0..2 {
                    self.gr_os[ch].set_rate(rate);
                    self.look_os[ch].set_rate(rate);
                }
                self.update_latency(true);
            }
            12 => {
                self.p[12] = v.round();
                self.a_hard = self.p[12];
                let pw = powf(2.0f32, -v);
                let t_tot = pw * 0.03200000151991844;
                let tm = if t_tot < 0.00800000037997961 { t_tot } else { 0.00800000037997961 };
                let f1 = floor_trick(self.sr * t_tot);
                let f2 = floor_trick(self.sr * 0.05000000074505806);
                let mut vi = v;
                if 9223372036854775808.0f32 <= vi {
                    vi -= 9223372036854775808.0f32;
                }
                let idx = (cvtt64(vi)).clamp(0, 9) as usize;
                let t_la = f2 - f1;
                let t_os = f1 * self.a_os_f;
                let tm0 = max0(tm);
                let tt0 = max0(t_tot);
                let hm = tm0 * 0.125;
                let ht = tt0 * 0.125;
                let att = ATTACK_MUL[idx] * t_tot;
                let inv_tm = 1.0 / (tm as f64);
                let n_a = -1.0 / att;
                for ch in 0..2 {
                    self.look[ch].target = t_la;
                    self.look[ch].t = t_la * self.look[ch].isr;
                    {
                        let g8 = &mut self.gr_os[ch];
                        g8.att = att;
                        g8.es.set_times(att, g8.es.rel);
                        g8.es.c44 = expf(n_a * g8.es.factor);
                        g8.hold = t_tot;
                        g8.ph.hold = tt0;
                        g8.ph.len = ht * g8.ph.sr;
                        g8.rel = t_tot;
                        g8.es.rel = t_tot;
                        g8.es.c40 = expf((-1.0 / t_tot) * g8.es.factor);
                    }
                    self.look_os[ch].target = t_os;
                    self.look_os[ch].t = t_os * self.look_os[ch].isr;
                    let g1 = &mut self.gr_ms[ch];
                    g1.att = tm;
                    g1.es.set_times(tm, g1.es.rel);
                    let c = exp_d(((g1.es.isr as f64) * inv_tm) * M2PI) as f32;
                    g1.es.c44 = c;
                    g1.hold = tm;
                    g1.ph.hold = tm0;
                    g1.ph.len = hm * g1.ph.sr;
                    g1.rel = tm;
                    g1.es.rel = tm;
                    g1.es.c40 = c;
                    self.ms_delay[ch].t = tm;
                    self.ms_delay[ch].d = f2u64(max0(tm * self.ms_delay[ch].sr));
                }
                self.update_latency(false);
            }
            13 => {
                self.p[13] = if v > 0.5 { 1.0 } else { 0.0 };
            }
            19 => {
                let mut x = 1.0f32 - v;
                if self.p[5] != 0.0 && self.p[5] != 1.0 {
                    x = x * x;
                }
                self.p19 = x * 0.5;
                let w = x * x * 2.5 + 1.0;
                let r1 = w * 0.15000000596046448;
                let r2 = (r1 * 4.0) * w;
                for gr in self.grar.iter_mut() {
                    gr.w = w;
                    gr.rel1 = r1;
                    gr.rel2 = r2;
                }
            }
            20 => {
                self.p20 = v;
                let e = expf((v * 0.800000011920929 + 0.20000000298023224) * K_LN10);
                let idx = (f2u64(self.p[2])).min(3) as usize;
                let a = ((1.0 - e) * K_NINTH) * (ORDER_SCALE[idx] * 10.0) + 0.05000000074505806;
                self.p_att = a;
                let na = -1.0 / a;
                for gr in self.grar.iter_mut() {
                    gr.att = a;
                    gr.es.att = a;
                    gr.es.c44 = expf(na * gr.es.factor);
                    gr.es1.att = gr.att;
                    gr.es1.c44 = exp_d((gr.es1.isr as f64) * (M2PI / (gr.att as f64))) as f32;
                }
            }
            22 => {
                self.p22 = v;
                let r = 1.0 - logf(v * 10.0 + 1.0) * K_KNEE;
                self.knee_r = r;
                self.knee_t = (self.p_gin - 1.0) * r + 1.0;
            }
            25 => {
                self.p[25] = v;
                if !self.muted {
                    self.defer();
                    return;
                }
                self.a_la = v;
                self.update_latency(true);
            }
            26 => {
                let b = if v > 0.5 { 1.0 } else { 0.0 };
                self.p[26] = b;
                if !self.muted {
                    self.defer();
                    return;
                }
                self.a_instant = b;
                let m = 10.0 / (self.p[2] + 1.0);
                for gr in self.grar.iter_mut() {
                    gr.mult = m;
                }
                let p8 = self.p[8];
                self.set(8, p8);
                for gr in self.grar.iter_mut() {
                    gr.flag = self.a_instant != 0.0;
                }
                self.update_latency(true);
            }
            27 => {
                self.p[27] = if v > 0.5 { 1.0 } else { 0.0 };
            }
            _ => {}
        }
    }

    pub fn reset(&mut self) {
        for ch in 0..2 {
            self.look[ch].reset();
            self.look_os[ch].reset();
            self.ms_delay[ch].reset();
            self.tp_delay[ch].reset();
            self.dry[ch].reset();
            self.up_main[ch].reset();
            self.down_main[ch].reset();
            self.up_dry[ch].reset();
            self.down_dry[ch].reset();
        }
    }

    pub fn latency_for(sample_rate: f32, ep: &[f32; 28]) -> i32 {
        let instant = if ep[26] > 0.5 { 1.0 } else { 0.0 };
        let mut f = ep[11].round();
        if 9223372036854775808.0f32 <= f {
            f -= 9223372036854775808.0f32;
        }
        let u: u32 = 1u32 << ((cvtt64(f) as u32) & 31);
        let os_f = i32u_f(u);
        let t_tot = powf(2.0f32, -ep[12]) * 0.03200000151991844;
        let tm = if t_tot < 0.00800000037997961 { t_tot } else { 0.00800000037997961 };
        let f1 = floor_trick(sample_rate * t_tot);
        let f2 = floor_trick(sample_rate * 0.05000000074505806);
        let mut lat: u64 = 0;
        if ep[25] == 0.0 || instant == 1.0 {
            lat = f2u64(f2 - f1);
        }
        lat += f2u64(f1 * os_f) / (f2u64(os_f)).max(1);
        if ep[4] == 1.0 {
            lat += f2u64(max0(tm * sample_rate));
        }
        lat += f2u64(max0(sample_rate * 0.004000000189989805));
        lat as i32
    }

    pub fn process(&mut self, in_l: &[f32], in_r: &[f32], out_l: &mut [f32], out_r: &mut [f32], n: usize) {
        if n == 0 {
            return;
        }
        if !self.prepared {
            out_l[..n].fill(0.0);
            out_r[..n].fill(0.0);
            return;
        }
        let _ftz = ScopedFlushDenormals::new();
        let mut done = 0;
        while done < n {
            let m = self.max_block.min(n - done);
            self.process_block(&in_l[done..], &in_r[done..], &mut out_l[done..], &mut out_r[done..], m);
            done += m;
        }
    }

    fn process_block(&mut self, in_l: &[f32], in_r: &[f32], out_l: &mut [f32], out_r: &mut [f32], n: usize) {
        self.xin[0][..n].copy_from_slice(&in_l[..n]);
        self.xin[1][..n].copy_from_slice(&in_r[..n]);
        let out: [&mut [f32]; 2] = [out_l, out_r];

        if self.p[27] != 0.0 {
            for ch in 0..2 {
                // dc operates on xin[ch] in place
                let mut tmp = std::mem::take(&mut self.xin[ch]);
                self.dc[ch].process(&mut tmp[..n]);
                self.xin[ch] = tmp;
            }
        }

        if self.p_mode_low > 0.5 {
            let mut bal = 0.0f32;
            let mut att = 0.0f32;
            let mut m = 0.0f32;
            let k = if self.p[5] == 0.0 { 10.0 } else { 40.0 };
            let floor_v = if self.a_instant != 0.0 { 0.05000000074505806 } else { 0.5 };
            let busy = 0.8999999761581421 < self.gr_os[1].activity && 0.8999999761581421 < self.gr_os[0].activity;
            for i in 0..n {
                let x0 = self.xin[0][i];
                let x1 = self.xin[1][i];
                let lo0 = (self.split[0].s - x0) * self.split[0].c + x0;
                self.split[0].s = lo0;
                let lo1 = (self.split[1].s - x1) * self.split[1].c + x1;
                self.split[1].s = lo1;
                let mut h0 = x0 - lo0;
                h0 = h0 * h0;
                let mut h1 = x1 - lo1;
                h1 = h1 * h1;
                let el0 = (self.e_lo[0].s - lo0 * lo0) * self.e_lo[0].c + lo0 * lo0;
                self.e_lo[0].s = el0;
                let el1 = (self.e_lo[1].s - lo1 * lo1) * self.e_lo[1].c + lo1 * lo1;
                self.e_lo[1].s = el1;
                let eh0 = (self.e_hi[0].s - h0) * self.e_hi[0].c + h0;
                self.e_hi[0].s = eh0;
                let mut d0 = eh0.sqrt();
                d0 = if TINY < d0 { d0 } else { TINY };
                let eh1 = (self.e_hi[1].s - h1) * self.e_hi[1].c + h1;
                self.e_hi[1].s = eh1;
                let r0 = (1.0 / d0) * el0.sqrt();
                let mut d1 = eh1.sqrt();
                d1 = if TINY < d1 { d1 } else { TINY };
                let r1 = (1.0 / d1) * el1.sqrt();
                let a0 = k * (1.0 - tanh_p(r0, r0 * r0));
                let a1 = k * (1.0 - tanh_p(r1, r1 * r1));
                let t0 = tanh_p(a0, a0 * a0);
                let t1 = tanh_p(a1, a1 * a1);
                m = if t1 < t0 { t1 } else { t0 };
                let mut cand = m.sqrt() * self.p_att;
                cand = if floor_v < cand { cand } else { floor_v };
                let sel = if busy { cand } else { self.p_att };
                att = (self.lp_att.s - sel) * self.lp_att.c + sel;
                self.lp_att.s = att;
                let cand2 = if 9.999999974752427e-07 < m { m } else { 9.999999974752427e-07 };
                let sel2 = if busy { cand2 } else { 1.0 };
                let y = (self.es_bal.s - sel2) * (if self.es_bal.s < sel2 { self.es_bal.c44 } else { self.es_bal.c40 }) + sel2;
                self.es_bal.s = y;
                bal = if y > 0.0 { y } else { 0.0 };
            }
            let _ = bal;
            if self.p[5] == 0.0 {
                let na = -1.0 / att;
                for gr in self.grar.iter_mut() {
                    gr.att = att;
                    gr.es.att = att;
                    gr.es.c44 = expf(na * gr.es.factor);
                    gr.es1.att = gr.att;
                    gr.es1.c44 = exp_d(((M2PI) / (gr.att as f64)) * (gr.es1.isr as f64)) as f32;
                }
                let mut g = (24.0f32 - self.p[6]) * 0.0416666679084301;
                if g >= 1.0 {
                    g = 1.0;
                }
                let v = (m.sqrt() * g).sqrt();
                self.set(22, v);
            } else {
                let v = bal.sqrt().sqrt();
                self.set(22, v);
            }
        }

        let os_n = (f2u64(self.a_os_f)).max(1);
        let os = (os_n.min(16)) as i32;
        for ch in 0..2 {
            let dry = &mut self.dry[ch];
            let inp = &self.xin[ch][..n];
            // process_from needs disjoint borrows: step inline here via index loop on owned fields
            for i in 0..n {
                let y = dry.step(inp[i]);
                self.b14[ch][i] = y;
            }
        }
        if os > 1 && self.p[1] > 0.0 {
            // upDry: b14 -> b12 (scratch b10), downDry: b12 -> b14 in place
            for ch in 0..2 {
                let inp: Vec<f32> = self.b14[ch][..n].to_vec();
                let mut u = std::mem::take(&mut self.b12[ch]);
                let mut sc = std::mem::take(&mut self.b10[ch]);
                self.up_dry[ch].up1(&inp, &mut u, &mut sc, n, os);
                self.b12[ch] = u;
                self.b10[ch] = sc;
                let mut buf = std::mem::take(&mut self.b12[ch]);
                let mut dst = std::mem::take(&mut self.b14[ch]);
                self.down_dry[ch].down1(&mut buf, &mut dst, n, os);
                self.b12[ch] = buf;
                self.b14[ch] = dst;
            }
        }
        for ch in 0..2 {
            let x: Vec<f32> = self.xin[ch][..n].to_vec();
            self.b16[ch][..n].copy_from_slice(&x);
        }

        let ms = self.a_ms > 0.5;
        if !ms {
            for v in self.b20[..n].iter_mut() {
                *v = self.p_gin;
            }
            self.lp_gain.process(&mut self.b20[..n]);
            for ch in 0..2 {
                for i in 0..n {
                    let g = self.b20[i];
                    out[ch][i] = g * self.xin[ch][i];
                }
            }
        } else {
            for i in 0..n {
                self.b8[0][i] = self.xin[0][i] + self.xin[1][i];
                self.b8[1][i] = self.xin[0][i] - self.xin[1][i];
            }
            for v in self.b20[..n].iter_mut() {
                *v = self.p_gin * 0.5;
            }
            self.lp_gain.process(&mut self.b20[..n]);
            for ch in 0..2 {
                for i in 0..n {
                    let g = self.b20[i];
                    out[ch][i] = g * self.b8[ch][i];
                }
            }
        }

        for i in 0..n {
            self.b8[0][i] = out[0][i].abs();
            self.b8[1][i] = out[1][i].abs();
        }
        let link = self.p[7];
        for i in 0..n {
            let a = self.b8[0][i];
            let b = self.b8[1][i];
            let mx = if a < b { b } else { a };
            self.b8[0][i] = (mx - a) * link + a;
            self.b8[1][i] = (mx - b) * link + b;
        }
        for ch in 0..2 {
            for i in 0..n {
                let d = self.b8[ch][i];
                self.b8[ch][i] = if self.knee_t < d { (d - self.knee_t) * self.knee_r + self.knee_t } else { d };
            }
        }

        for ch in 0..2 {
            self.grar[ch].process(&mut self.b8[ch][..n]);
            self.b22[ch][..n].copy_from_slice(&self.b8[ch][..n]);
            self.b26[ch][..n].copy_from_slice(&self.b8[ch][..n]);
            if self.a_la == 0.0 || self.a_instant != 0.0 {
                self.look[ch].process(&mut out[ch][..n]);
            }
            for i in 0..n {
                let d = self.b8[ch][i];
                out[ch][i] = d * out[ch][i];
            }
            if os < 2 {
                for i in 0..n {
                    self.b8[ch][i] = out[ch][i].abs();
                }
                self.gr_os[ch].process(&mut self.b8[ch][..n]);
                self.b24[ch][..n].copy_from_slice(&self.b8[ch][..n]);
                for i in 0..n {
                    self.b26[ch][i] = self.b22[ch][i] * self.b24[ch][i];
                }
                self.look_os[ch].process(&mut out[ch][..n]);
                for i in 0..n {
                    let d = self.b8[ch][i];
                    out[ch][i] = d * out[ch][i];
                }
            }
        }
        if os >= 2 {
            let nu = n * (os as usize);
            for ch in 0..2 {
                let inp: Vec<f32> = out[ch][..n].to_vec();
                let mut u = std::mem::take(&mut self.b12[ch]);
                let mut gu = std::mem::take(&mut self.b10[ch]);
                self.up_main[ch].up1(&inp, &mut u, &mut gu, n, os);
                // gu currently holds scratch from last stage (or its input buffer holds up result in u)
                for i in 0..nu {
                    gu[i] = u[i].abs();
                }
                self.gr_os[ch].process(&mut gu[..nu]);
                for i in 0..n {
                    let qbase = i * (os as usize);
                    let mut mn = 1.0f32;
                    if os == 2 {
                        for j in 0..2 {
                            let v = gu[qbase + j];
                            mn = if mn <= v { mn } else { v };
                        }
                    } else {
                        let mut j = 0;
                        while j < (os as usize) {
                            let q = &gu[qbase + j..];
                            mn = if mn <= q[0] { mn } else { q[0] };
                            mn = if q[1] <= mn { q[1] } else { mn };
                            mn = if q[2] <= mn { q[2] } else { mn };
                            mn = if q[3] <= mn { q[3] } else { mn };
                            j += 4;
                        }
                    }
                    self.b24[ch][i] = mn;
                    self.b26[ch][i] = self.b22[ch][i] * mn;
                }
                self.look_os[ch].process(&mut u[..nu]);
                for i in 0..nu {
                    let g = gu[i];
                    u[i] = g * u[i];
                }
                self.down_main[ch].down1(&mut u, &mut out[ch][..n], n, os);
                self.b12[ch] = u;
                self.b10[ch] = gu;
            }
        }

        if self.a_ms > 0.5 {
            for i in 0..n {
                let mid = out[0][i];
                let side = out[1][i];
                out[0][i] = mid + side;
                out[1][i] = mid - side;
            }
        }

        for ch in 0..2 {
            if self.a_ms == 1.0 {
                for i in 0..n {
                    self.b8[ch][i] = out[ch][i].abs();
                }
                self.gr_ms[ch].process(&mut self.b8[ch][..n]);
                for i in 0..n {
                    self.b26[ch][i] = self.b8[ch][i] * self.b26[ch][i];
                }
                self.ms_delay[ch].process(&mut out[ch][..n]);
                for i in 0..n {
                    let d = self.b8[ch][i];
                    out[ch][i] = d * out[ch][i];
                }
            }
            if TINY <= (self.a_tp - 1.0).abs() {
                for i in 0..n {
                    self.b8[ch][i] = out[ch][i].abs();
                }
            } else {
                let inp: Vec<f32> = out[ch][..n].to_vec();
                let mut dbuf = std::mem::take(&mut self.b8[ch]);
                let mut scr = std::mem::take(&mut self.tp_scratch);
                self.tp[ch].process(&inp, &mut dbuf[..n], &mut scr, n);
                self.b8[ch] = dbuf;
                self.tp_scratch = scr;
            }
            self.gr_tp[ch].process(&mut self.b8[ch][..n]);
            for i in 0..n {
                self.b26[ch][i] = self.b8[ch][i] * self.b26[ch][i];
            }
            self.tp_delay[ch].process(&mut out[ch][..n]);
            for i in 0..n {
                let d = self.b8[ch][i];
                out[ch][i] = d * out[ch][i];
            }
        }

        for v in self.b21[..n].iter_mut() {
            *v = self.p_out;
        }
        self.lp_out.process(&mut self.b21[..n]);
        for ch in 0..2 {
            for i in 0..n {
                let g = self.b21[i];
                out[ch][i] = g * out[ch][i];
            }
        }

        let bypass = self.p[0] > 0.5;
        if self.p[10] > 0.5 {
            for ch in 0..2 {
                for i in 0..n {
                    let pi = self.b16[ch][i];
                    self.b16[ch][i] = pi * pi;
                    let po = out[ch][i];
                    self.b18[ch][i] = po * po;
                }
                self.lvl_in[ch].process(&mut self.b16[ch][..n]);
                self.lvl_out[ch].process(&mut self.b18[ch][..n]);
                for i in 0..n {
                    self.b16[ch][i] = self.b16[ch][i].sqrt();
                    self.b18[ch][i] = self.b18[ch][i].sqrt();
                }
                for i in 0..n {
                    let mut r = self.b16[ch][i] / self.b18[ch][i];
                    r = if r < 2.0 { r } else { 2.0 };
                    out[ch][i] = r * out[ch][i];
                }
            }
        }

        if (self.a_delta - 1.0).abs() < TINY {
            for ch in 0..2 {
                for i in 0..n {
                    out[ch][i] = self.b14[ch][i] - out[ch][i];
                }
            }
        }

        let byp = if bypass { 1.0 } else { 0.0 };
        let start_after = self.sr * 0.10000000149011612;
        for i in 0..n {
            let f = (self.lp_bypass.s - byp) * self.lp_bypass.c + byp;
            self.lp_bypass.s = f;
            out[0][i] = (self.b14[0][i] - out[0][i]) * f + out[0][i];
            out[1][i] = (self.b14[1][i] - out[1][i]) * f + out[1][i];
            if !bypass {
                self.fade_count = (if self.enable { 1 } else { 0 }) * (self.fade_count + 1);
                let step = if start_after <= u64f(self.fade_count) { 1.0 } else { 0.0 };
                let f1 = (self.fade[0].s - step) * self.fade[0].c + step;
                self.fade[0].s = f1;
                let f2 = (self.fade[1].s - f1) * self.fade[1].c + f1;
                self.fade[1].s = f2;
                out[0][i] = f2 * out[0][i];
                out[1][i] = f2 * out[1][i];
            }
        }
        self.muted = self.fade[1].s < TINY;
        if self.pending && self.muted {
            self.reset();
            self.resend_all();
            self.pending = false;
        }
    }
}

/// The analysis' tanh, a [7/6] Padé form with x² precomputed.
#[inline]
fn tanh_p(x: f32, x2: f32) -> f32 {
    ((((x2 + 378.0) * x2 + 17325.0) * x2 + 135135.0) * x) / (((x2 * 28.0 + 3150.0) * x2 + 62370.0) * x2 + 135135.0)
}

trait VecAssign {
    fn assign(&mut self, n: usize, v: f32);
}
impl VecAssign for Vec<f32> {
    fn assign(&mut self, n: usize, v: f32) {
        self.clear();
        self.resize(n, v);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unprepared_engine_outputs_silence() {
        let mut e = Engine::new();
        let inp = [0.5f32; 4];
        let mut l = [9.0f32; 4];
        let mut r = [9.0f32; 4];
        e.process(&inp, &inp, &mut l, &mut r, 4);
        assert_eq!(l, [0.0; 4]);
        assert_eq!(r, [0.0; 4]);
        assert_eq!(e.get_param(99), 0.0);
    }

    #[test]
    fn latency_for_default_preset_at_44100_is_2381() {
        // engine values of the Emphasis Default preset (tests/Emphasis167fTests.inc): 4x, hardness 7
        let mut ep = [0.0f32; 28];
        ep[11] = 2.0; // 2^2 = 4x
        ep[12] = 7.0;
        ep[25] = 0.0;
        ep[26] = 1.0;
        ep[27] = 1.0;
        assert_eq!(Engine::latency_for(44100.0, &ep), 2381);
    }

    #[test]
    fn prepared_engine_limits_and_is_deterministic() {
        let run = || {
            let mut e = Engine::new();
            e.prepare(48000.0, 512);
            e.set_param(9, -0.2);
            let n = 1024;
            let mut l: Vec<f32> = (0..n).map(|i| 3.0 * (i as f32 * 0.01).sin()).collect();
            let mut r = l.clone();
            let inp_l = l.clone();
            let inp_r = r.clone();
            e.process(&inp_l, &inp_r, &mut l, &mut r, n);
            (l, r, e.latency())
        };
        let (l1, r1, lat1) = run();
        let (l2, r2, lat2) = run();
        assert_eq!(lat1, lat2);
        assert_eq!(l1, l2);
        assert_eq!(r1, r2);
        assert!(l1.iter().chain(r1.iter()).all(|v| v.is_finite()));
        assert!(lat1 > 0);
    }
}

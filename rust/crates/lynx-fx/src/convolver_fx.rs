//! Port of `src/core/ConvolverFx.{h,cpp}`: Fruity Convolver.
//!
//! FL state reader, impulse-response decoding (RIFF/WAVE by hand, WavPack via
//! `lynx-codecs`), kernel building (normalisation, flat volume envelope, self-convolution
//! blend, sinc resampling for speed, flat or shaped EQ curve, silence trimming and
//! predelay), the zero-latency partitioned-convolution engine with FL's per-block gain
//! ramps, the LXCV slot blob, the EQ-curve editor helpers and parameter texts.
//! The `EffectSlot` construction in `convolverFromFl` becomes [`from_fl_blob`], which
//! returns the packed blob plus parameters (the slot type lives with the song model).
//! Arithmetic follows the C++ operation by operation in f32/f64.

use std::any::Any;
use std::sync::OnceLock;

use lynx_dsp::complex::C32;
use lynx_dsp::effects::{Effect, EffectParams};

pub const PARAM_COUNT: usize = 4;
pub const RANGES: [(i32, i32); PARAM_COUNT] = [(0, 1000), (0, 1000), (-1000, 1000), (-1000, 1000)];

const SILENCE: f32 = 5.96046448e-08;
const QUIET_INPUT: f32 = 1.00000001e-06;
const LN2: f64 = 0.69314718055994529;
const PI: f64 = 3.14159265358979323846;

fn round_even(x: f64) -> i32 {
    x.round_ties_even() as i32
}
fn i32_at(d: &[u8], o: usize) -> i32 {
    i32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]])
}
fn u32_at(d: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]])
}
fn f64_at(d: &[u8], o: usize) -> f64 {
    f64::from_le_bytes(d[o..o + 8].try_into().unwrap())
}
fn f32_at(d: &[u8], o: usize) -> f32 {
    f32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]])
}

// complex<double> as a pair; `mul` is the C++ hot-loop formula.
#[derive(Clone, Copy, Debug, Default)]
struct Cd {
    re: f64,
    im: f64,
}
impl Cd {
    fn new(re: f64, im: f64) -> Self {
        Self { re, im }
    }
    fn conj(self) -> Self {
        Self::new(self.re, -self.im)
    }
}
impl std::ops::Add for Cd {
    type Output = Cd;
    fn add(self, o: Cd) -> Cd {
        Cd::new(self.re + o.re, self.im + o.im)
    }
}
impl std::ops::Sub for Cd {
    type Output = Cd;
    fn sub(self, o: Cd) -> Cd {
        Cd::new(self.re - o.re, self.im - o.im)
    }
}
impl std::ops::Mul for Cd {
    type Output = Cd;
    fn mul(self, o: Cd) -> Cd {
        mul(self, o)
    }
}
impl std::ops::AddAssign for Cd {
    fn add_assign(&mut self, o: Cd) {
        *self = *self + o;
    }
}
fn mul(z: Cd, w: Cd) -> Cd {
    Cd::new(z.re * w.re - z.im * w.im, z.re * w.im + z.im * w.re)
}
fn cmul_f64(z: Cd, s: f64) -> Cd {
    Cd::new(z.re * s, z.im * s)
}

// ---------------------------------------------------------------------------------------------- radix-2 FFT
#[derive(Clone)]
struct Fft {
    n: i32,
    tw: Vec<Cd>,
    rev: Vec<i32>,
}

impl Fft {
    fn new(size: i32) -> Self {
        let mut tw = vec![Cd::default(); (size / 2).max(0) as usize];
        for k in 0..size / 2 {
            let a = -2.0 * PI * k as f64 / size as f64;
            tw[k as usize] = Cd::new(a.cos(), a.sin());
        }
        let mut bits = 0;
        while (1 << bits) < size {
            bits += 1;
        }
        let mut rev = vec![0i32; size.max(0) as usize];
        for i in 1..size {
            rev[i as usize] = (rev[(i >> 1) as usize] >> 1) | ((i & 1) << (bits - 1));
        }
        Self { n: size, tw, rev }
    }
    fn run(&self, a: &mut [Cd], inverse: bool) {
        self.bit_reverse(a);
        let mut len = 2;
        while len <= self.n {
            self.pass(a, len, inverse);
            len <<= 1;
        }
    }
    fn passes(&self) -> i32 {
        let mut p = 0;
        let mut len = 2;
        while len <= self.n {
            p += 1;
            len <<= 1;
        }
        p
    }
    fn bit_reverse(&self, a: &mut [Cd]) {
        for i in 0..self.n {
            let r = self.rev[i as usize];
            if i < r {
                a.swap(i as usize, r as usize);
            }
        }
    }
    fn pass(&self, a: &mut [Cd], len: i32, inverse: bool) {
        let half = len / 2;
        let step = self.n / len;
        let mut i = 0;
        while i < self.n {
            for j in 0..half {
                let mut w = self.tw[(j * step) as usize];
                if inverse {
                    w = w.conj();
                }
                let u = a[(i + j) as usize];
                let v = mul(a[(i + j + half) as usize], w);
                a[(i + j) as usize] = u + v;
                a[(i + j + half) as usize] = u - v;
            }
            i += len;
        }
    }
}

fn pow2_at_least(v: usize) -> i32 {
    let mut p = 1usize;
    while p < v {
        p <<= 1;
    }
    p as i32
}

// ------------------------------------------------------------------------------------- kernel preparation
fn normalise_gain(l: &[f32], r: &[f32], rate: f64) -> f32 {
    let win = round_even(300.0 * rate * 0.001);
    if win <= 0 || l.is_empty() {
        return 0.0;
    }
    let mut c = vec![0.0f64; l.len() + 1];
    for i in 0..l.len() {
        c[i + 1] = c[i] + l[i] as f64 * l[i] as f64 + r[i] as f64 * r[i] as f64;
    }
    let mut best = 0.0f64;
    for j in 0..l.len() {
        let lo = if j + 1 >= win as usize { j + 1 - win as usize } else { 0 };
        best = best.max(c[j + 1] - c[lo]);
    }
    let pk = (best / (win as f64 * 2.0)).sqrt() as f32;
    if !(pk > 0.0) {
        return 0.0;
    }
    (0.05 / pk as f64) as f32
}

fn scale(x: &mut [f32], g: f32) {
    for v in x.iter_mut() {
        *v = *v * g;
    }
}

fn self_convolve(l: &mut [f32], r: &mut [f32], k: f32) {
    let n = l.len();
    if n == 0 {
        return;
    }
    let (mut el, mut er) = (0.0f64, 0.0f64);
    for i in 0..n {
        el += l[i] as f64 * l[i] as f64;
        er += r[i] as f64 * r[i] as f64;
    }
    let e = el.max(er);
    let g: f32 = if e == 0.0 { 1.0 } else { (1.0f64.sqrt() / e.sqrt()) as f32 };
    let b = k * 0.5;
    let a = 1.0f32 - k * 0.5;
    let bb = b * g;
    let size = pow2_at_least(2 * n);
    let fft = Fft::new(size);
    let mut z = vec![Cd::default(); size as usize];
    for i in 0..n {
        z[i] = Cd::new(l[i] as f64, r[i] as f64);
    }
    fft.run(&mut z, false);
    let mut y = vec![Cd::default(); size as usize];
    for k2 in 0..size {
        let zk = z[k2 as usize];
        let zc = z[((size - k2) % size) as usize].conj();
        let xl = cmul_f64(zk + zc, 0.5);
        let xr = mul(zk - zc, Cd::new(0.0, -0.5));
        y[k2 as usize] = xl * xl + Cd::new(0.0, 1.0) * (xr * xr);
    }
    fft.run(&mut y, true);
    let inv = 1.0 / size as f64;
    for i in 0..n {
        l[i] = l[i] * a + (y[i].re * inv) as f32 * bb;
        r[i] = r[i] * a + (y[i].im * inv) as f32 * bb;
    }
}

fn resample(l: &mut Vec<f32>, r: &mut Vec<f32>, ratio: f64) {
    const N: i64 = 256;
    let n = l.len() as i64;
    if n == 0 {
        return;
    }
    let speed = 1.0 / ratio;
    let nout = (n as f64 * ratio).round_ties_even() as i64;
    let w = if speed <= 1.0 { PI } else { PI / speed };
    let nout_u = nout.max(0) as usize;
    let mut pos = vec![0.0f64; nout_u];
    {
        let mut p = 0.0f64;
        let mut j = 0i64;
        while j < nout {
            let cnt = (nout - j).min(1024);
            let rp = p.round_ties_even() as i64;
            if rp < N - 1 + 3 || (n - N - 3) as f64 <= p + speed * cnt as f64 {
                for k in 0..cnt {
                    pos[(j + k) as usize] = p;
                    p += speed;
                }
            } else {
                for k in 0..cnt {
                    pos[(j + k) as usize] = p + k as f64 * speed;
                }
                p += speed * cnt as f64;
            }
            j += cnt;
        }
    }
    let (cw, sw) = (w.cos(), w.sin());
    let (cn, sn) = ((PI / N as f64).cos(), (PI / N as f64).sin());
    let mut ol = vec![0.0f32; nout_u];
    let mut orr = vec![0.0f32; nout_u];
    for j in 0..nout {
        let p = pos[j as usize];
        let i = p.floor() as i64;
        let f = p - i as f64 + 1e-25;
        let d0 = f + (N - 1) as f64;
        let mut s1 = (w * d0).sin();
        let mut c1 = (w * d0).cos();
        let mut s2 = (PI * d0 / N as f64).sin();
        let mut c2 = (PI * d0 / N as f64).cos();
        let (mut acc_l, mut acc_r) = (0.0f64, 0.0f64);
        for m in -N + 1..=N {
            let idx = i + m;
            let q = if idx < 0 {
                0
            } else if idx < n {
                idx
            } else {
                n - 1
            } as usize;
            let d = f - m as f64;
            let (sv, cv) = if d.abs() < 0.5 {
                ((w * d).sin(), (PI * d / N as f64).cos())
            } else {
                (s1, c2)
            };
            let h = sv / (PI * d) * (0.36 + cv + 0.64 * cv * cv) * 0.5;
            acc_l += h * l[q] as f64;
            acc_r += h * r[q] as f64;
            let ns1 = s1 * cw - c1 * sw;
            let nc1 = c1 * cw + s1 * sw;
            let ns2 = s2 * cn - c2 * sn;
            let nc2 = c2 * cn + s2 * sn;
            s1 = ns1;
            c1 = nc1;
            s2 = ns2;
            c2 = nc2;
        }
        ol[j as usize] = acc_l as f32;
        orr[j as usize] = acc_r as f32;
    }
    *l = ol;
    *r = orr;
}

fn flat(e: &[EnvPoint], level: &mut f64) -> bool {
    if e.is_empty() {
        *level = 0.5;
        return true;
    }
    *level = e[0].y;
    e.iter().all(|p| p.y == *level)
}

// ------------------------------------------------------------------------------------------------ EQ curve
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EnvPoint {
    pub dt: f64,
    pub y: f64,
    pub tension: f32,
    pub mode: u8,
}

#[derive(Clone, Copy, Default)]
struct EqP {
    dt: f64,
    y: f64,
    t: f32,
    mode: u8,
    sign: i32,
    k: f32,
    ilk: f32,
    l: f32,
    p4: f32,
    p5: f32,
    p6: f32,
}

struct EqCurve {
    pts: Vec<EqP>,
    idx: i32,
    phase: f64,
    rate: f64,
    start: f64,
    delta: f64,
    out: f64,
}

fn phase_wrap(x: f64) -> bool {
    ((x.to_bits() >> 32) as u32) > 0x3fef_ffff
}
fn below_half(x: f64) -> bool {
    ((x.to_bits() >> 32) as u32) < 0x3fe0_0000
}
fn rnd(x: f64) -> i64 {
    x.round_ties_even() as i64
}

impl EqCurve {
    fn new(src: &[EnvPoint]) -> Self {
        let mut c = Self {
            pts: src.iter().map(|s| EqP { dt: s.dt, y: s.y, t: s.tension, mode: s.mode, ..Default::default() }).collect(),
            idx: 0,
            phase: 0.0,
            rate: 0.0,
            start: 0.0,
            delta: 0.0,
            out: 0.0,
        };
        c.normalise();
        c.prepare();
        c.begin();
        c
    }

    fn sign_byte(p: &EnvPoint, first: bool) -> u8 {
        if first {
            return 0;
        }
        if p.tension == 0.0 {
            return u8::from(p.mode < 16 && ((0x1b83u32 >> p.mode) & 1) != 0).saturating_mul(2);
        }
        if p.tension > 0.0 { 1 } else { 0xff }
    }

    fn eval(&mut self, adv: f64) -> f64 {
        let n = self.pts.len() as i32;
        if !(self.idx >= 0 && self.idx <= n - 1) {
            return self.out;
        }
        self.phase += adv * self.rate;
        while phase_wrap(self.phase) {
            let prev = self.idx;
            self.phase = if self.rate == 0.0 { adv } else { (self.phase - 1.0) / self.rate };
            self.start = self.pts[self.idx as usize].y;
            if self.idx < n - 1 {
                self.idx += 1;
            }
            self.delta = self.pts[self.idx as usize].y - self.start;
            if prev == self.idx {
                self.phase = 0.0;
                self.rate = 0.0;
            } else {
                let dt = self.pts[self.idx as usize].dt;
                if dt <= 0.0 {
                    self.rate = 1.0;
                    self.phase += 1.0;
                } else {
                    self.rate = 1.0 / dt;
                    self.phase *= self.rate;
                }
            }
        }
        self.out = self.start + self.shape(self.idx, self.phase) * self.delta;
        self.out
    }

    fn normalise(&mut self) {
        if self.pts.is_empty() {
            self.pts.push(EqP { dt: 0.0, y: 0.5, ..Default::default() });
            self.pts.push(EqP { dt: 1.0, y: 0.5, ..Default::default() });
            return;
        }
        if self.pts[0].dt > 0.0 {
            let y = self.pts[0].y;
            self.pts.insert(0, EqP { dt: 0.0, y, ..Default::default() });
        }
        let total: f64 = self.pts.iter().map(|p| p.dt.max(0.0)).sum();
        if total > 0.0 {
            let f = 1.0 / total;
            if f != 1.0 {
                for p in self.pts.iter_mut() {
                    p.dt *= f;
                }
            }
        } else {
            let y = self.pts.last().unwrap().y;
            self.pts.push(EqP { dt: 1.0, y, ..Default::default() });
        }
    }

    fn step_count(p: &EqP) -> i32 {
        if p.mode > 7 || ((0x78u32 >> p.mode) & 1) == 0 {
            return -1;
        }
        let a = (1.0f64 - (p.t as f64).abs() * 0.6) as f32 as f64;
        let mut n = rnd(((a * 1000001.0f64.ln()).exp() - 1.0) as f32 as f64 * 0.001) as i32;
        if p.mode == 3 && p.t >= 0.0 {
            n += 1;
        }
        n
    }

    fn prepare_smooth(&mut self, i: usize) {
        const EPS: f64 = 5.960464477539063e-08;
        let n = self.pts.len() as i32;
        let h = if self.pts[i].dt > EPS { self.pts[i].dt } else { EPS };
        let y1 = self.pts[i].y;
        let j = i as i32 - 1;
        let y0 = if j >= 0 { self.pts[j as usize].y } else { y1 };
        let mut rp = 1.0f64;
        let mut ypp = y0;
        if j >= 0 && self.pts[j as usize].mode == 10 {
            rp = self.pts[j as usize].dt / h;
            if i >= 2 {
                ypp = self.pts[i - 2].y;
            }
        }
        let mut rn = 1.0f64;
        let mut yn = y1;
        if (i as i32) + 1 < n && self.pts[i + 1].mode == 10 {
            rn = self.pts[i + 1].dt / h;
            yn = self.pts[i + 1].y;
        }
        let d = y1 - y0;
        if d.abs() < EPS {
            self.pts[i].sign = 2;
            return;
        }
        let a = (ypp - y0) / d;
        let b = (yn - y0) / d;
        let rp = if rp > EPS { rp } else { EPS };
        let rn = if rn > EPS { rn } else { EPS };
        let sr = (b - 1.0) / rn;
        let sl = -a / rp;
        let (p4, p5);
        if !(sr as f32 > 0.0) {
            p4 = 0.0;
        } else {
            let w1 = rn as f32 * 2.0 + 1.0;
            let w2 = rn as f32 + 2.0;
            p4 = (sr as f32 * (w1 + w2)) / (w1 * sr as f32 + w2);
        }
        if !(sl as f32 > 0.0) {
            p5 = 0.0;
        } else {
            let w1 = 2.0 + rp as f32;
            let w2 = 1.0 + rp as f32 * 2.0;
            p5 = (sl as f32 * (w1 + w2)) / (w1 + w2 * sl as f32);
        }
        self.pts[i].p4 = p4;
        self.pts[i].p5 = p5;
        self.pts[i].p6 = (1.0 - (self.pts[i].t as f64).abs()) as f32;
    }

    fn prepare(&mut self) {
        let n = self.pts.len() as i32;
        for i in 0..n {
            let iu = i as usize;
            if self.pts[iu].dt <= 0.0 {
                self.pts[iu].dt = 0.0;
            }
            if i == 0 {
                continue;
            }
            let t = self.pts[iu].t;
            self.pts[iu].sign = if t == 0.0 { 0 } else if t.is_sign_negative() { -1 } else { 1 };
            let cnt = Self::step_count(&self.pts[iu]);
            let m = self.pts[iu].mode;
            match m {
                6 => {
                    self.pts[iu].p4 = (cnt as f64 + 0.5) as f32;
                    self.pts[iu].p5 = 6.2831855;
                    if cnt == 0 && self.pts[iu].sign > 0 {
                        self.pts[iu].sign = 2;
                    }
                }
                0 | 1 => {
                    let e1 = ((t as f64).abs() * 1000001.0f64.ln()).exp() as f32 - 1.0;
                    self.pts[iu].k = e1 * if t > 0.0 { 1.0 } else if t < 0.0 { -1.0 } else { 0.0 };
                    if self.pts[iu].k != 0.0 {
                        self.pts[iu].ilk = (1.0 / (self.pts[iu].k as f64).abs()) as f32;
                        self.pts[iu].l = ((self.pts[iu].k as f64).abs() + 1.0).ln() as f32;
                    }
                }
                3 => {
                    let sg = if t < 0.0 { -1 } else { 1 };
                    self.pts[iu].p6 = sg as f32 * 0.5;
                    self.pts[iu].p4 = (cnt + 1) as f32;
                    self.pts[iu].p5 = 1.0 / (self.pts[iu].p4 - sg as f32);
                }
                4 => {
                    self.pts[iu].p4 = (cnt + 1) as f32;
                    self.pts[iu].p5 = 1.0 / self.pts[iu].p4;
                }
                5 => {
                    let sg = if t < 0.0 { -1 } else { 1 };
                    self.pts[iu].p6 = sg as f32 * 0.5;
                    self.pts[iu].p4 = ((cnt + 1) * 2) as f32;
                    self.pts[iu].p5 = 6.2831855;
                }
                7 | 8 => self.pts[iu].p4 = t,
                9 => self.pts[iu].p4 = t.abs(),
                10 => self.prepare_smooth(iu),
                11 | 12 => {
                    let mut dd = (t as f64).abs() * 0.9;
                    if dd <= 1.52587890625e-05 {
                        dd = 1.52587890625e-05;
                    }
                    let uu = 1.0 - dd;
                    self.pts[iu].p4 = (1.0 - uu * uu * uu) as f32;
                    self.pts[iu].p5 = (1.0 - self.pts[iu].p4) / self.pts[iu].p4;
                    self.pts[iu].p6 = self.pts[iu].p5;
                    if self.pts[iu].sign > 0 {
                        self.pts[iu].p5 = -self.pts[iu].p5;
                        self.pts[iu].p6 = self.pts[iu].p5 - 1.0;
                    }
                    if m == 12 {
                        self.pts[iu].p5 = (self.pts[iu].p5 as f64 * 0.5) as f32;
                        self.pts[iu].p6 = (self.pts[iu].p6 as f64 * 0.5) as f32;
                    }
                }
                _ => {}
            }
            if m < 16 && ((0x1b83u32 >> m) & 1) != 0 && t == 0.0 {
                self.pts[iu].sign = 2;
            }
        }
    }

    fn begin(&mut self) {
        self.idx = 0;
        if self.pts[0].dt == 0.0 {
            self.rate = 1.0;
            self.phase = 1.0;
        } else {
            self.rate = 1.0 / self.pts[0].dt;
            self.phase = 0.0;
        }
        self.start = self.pts[0].y;
        self.out = self.pts[0].y;
        self.delta = 0.0;
    }

    fn curve_k(p: &EqP, x: f64) -> f64 {
        if p.k == 0.0 {
            return x;
        }
        if p.k > 0.0 {
            1.0 - (((1.0 - x) * p.l as f64).exp() - 1.0) * p.ilk as f64
        } else {
            ((x * p.l as f64).exp() - 1.0) * p.ilk as f64
        }
    }

    fn shape(&self, i: i32, ph: f64) -> f64 {
        let p = &self.pts[i as usize];
        if p.sign == 2 {
            return ph;
        }
        let (p4, p5, p6) = (p.p4 as f64, p.p5 as f64, p.p6 as f64);
        match p.mode {
            0 => Self::curve_k(p, ph),
            1 => {
                if below_half(ph) {
                    Self::curve_k(p, ph * 2.0) * 0.5
                } else {
                    1.0 - Self::curve_k(p, (1.0 - ph) * 2.0) * 0.5
                }
            }
            3 => rnd(ph * p4 - p6) as f64 * p5,
            4 => {
                let v = ph * p4 - 0.5;
                let i2 = rnd(v - 0.5) as i32;
                let mut dd = (v - i2 as f64) * 2.0 - 1.0;
                if p.sign < 0 {
                    let z = 1.0 - dd.abs();
                    dd = (1.0 - z * z * z) * if dd.is_sign_negative() { -1.0 } else { 1.0 };
                } else {
                    dd = dd * dd * dd;
                }
                (i2 as f64 + dd * 0.5 + 1.0) * p5
            }
            5 => (rnd(ph * p4 - p6) & 1) as f64,
            6 => {
                if p.sign < 0 {
                    (((ph * p4 + 0.75) * p5).sin() + 1.0) * 0.5
                } else {
                    let v = ph * p4 - 0.5;
                    let i2 = rnd(v - 0.5) as i32;
                    ((v - i2 as f64) * 2.0 - 1.0).abs()
                }
            }
            7 => {
                let dd = if p.sign > 0 { 1.0 - ph } else { ph };
                let d3 = dd * dd * dd;
                ph - (d3 * d3 - dd) * p4
            }
            8 => {
                if below_half(ph) {
                    let x = ph * 2.0;
                    let dd = if p.sign > 0 { 1.0 - x } else { x };
                    let d3 = dd * dd * dd;
                    (x - (d3 * d3 - dd) * p4) * 0.5
                } else {
                    let x = (1.0 - ph) * 2.0;
                    let dd = if p.sign > 0 { 1.0 - x } else { x };
                    let d3 = dd * dd * dd;
                    1.0 - (x - (d3 * d3 - dd) * p4) * 0.5
                }
            }
            9 => {
                let hp = 1.5707963705062866f64;
                let dd = if p.sign > 0 { (ph * hp).sin() } else { 1.0 - (ph * hp).cos() };
                ph - (ph - dd) * p4
            }
            10 => {
                let x2 = ph * ph;
                let x1 = ph - 1.0;
                ph + ((((x2 * 3.0 - x2 * 2.0 * ph) + x2 * x1 * p4) + ph * x1 * x1 * p5) - ph) * p6
            }
            11 => {
                if p.sign < 1 {
                    p5 / (1.0 - p4 * ph) - p6
                } else {
                    p5 / (1.0 - p4 * (1.0 - ph)) - p6
                }
            }
            12 => {
                if below_half(ph) {
                    if p.sign < 1 {
                        p5 / (1.0 - p4 * ph * 2.0) - p6
                    } else {
                        p5 / (1.0 - p4 * (1.0 - ph * 2.0)) - p6
                    }
                } else {
                    let x = (1.0 - ph) * 2.0;
                    if p.sign < 1 {
                        (1.0 - p5 / (1.0 - p4 * x)) + p6
                    } else {
                        (1.0 - p5 / (1.0 - p4 * (1.0 - x))) + p6
                    }
                }
            }
            _ => 0.0,
        }
    }
}

struct FreqAxis {
    fmin: f64,
    fmax: f64,
    p1: f64,
    p4: f64,
    p5: f64,
    p6: f64,
    p7: f64,
}
impl FreqAxis {
    fn new() -> Self {
        let fmin = (0.057762265046662105f64 * -21.0).exp() * 440.0;
        let fmax = 22050.0;
        let c = fmax / fmin;
        let p1 = 2.0f64.ln() / (fmax * 2.0 / fmin).ln();
        let p3 = (c + 1.0).ln();
        Self {
            fmin,
            fmax,
            p1,
            p4: 1.0 / p3,
            p5: 1.0 / (1.0 - p1) * p3,
            p6: c / (fmax - fmin),
            p7: 1.0 / c,
        }
    }
    fn to_x(&self, hz: f64) -> f64 {
        if self.fmin <= hz {
            self.p1 + ((hz - self.fmin) * self.p6 + 1.0).ln() * self.p4 * (1.0 - self.p1)
        } else {
            hz * self.p1 / self.fmin
        }
    }
    fn to_hz(&self, x: f64) -> f64 {
        if self.p1 <= x {
            (((x - self.p1) * self.p5).exp() - 1.0) * (self.fmax - self.fmin) * self.p7 + self.fmin
        } else {
            x * self.fmin / self.p1
        }
    }
}
fn freq_axis() -> &'static FreqAxis {
    static AX: OnceLock<FreqAxis> = OnceLock::new();
    AX.get_or_init(FreqAxis::new)
}

fn level_gain(v: f64) -> f32 {
    let x = (v * 2.0) as f32;
    if x == 1.0 {
        return 1.0;
    }
    ((((x * 1.09861231f32) as f64).exp() - 1.0) * 0.5) as f32
}

fn centred_fir(mag: &[f32]) -> Vec<f32> {
    let m = mag.len() as i32 - 1;
    let n = 2 * m;
    let mut z = vec![Cd::default(); n.max(0) as usize];
    for k in 0..=m {
        z[k as usize] = Cd::new(mag[k as usize] as f64, 0.0);
    }
    for k in 1..m {
        z[(n - k) as usize] = z[k as usize];
    }
    Fft::new(n).run(&mut z, true);
    let mut h = vec![0.0f32; n.max(0) as usize];
    let step = 2.0 * PI / (n as f64 + 1.0);
    for j in 0..n {
        let w = (0.5 - (step * (j as f64 + 1.0)).cos() * 0.5) as f32;
        h[j as usize] = (z[((j + m) % n) as usize].re / n as f64 * w as f64) as f32;
    }
    h
}

fn centred_convolve(h: &[f32], a: &[f32], b: Option<&[f32]>, from: usize, count: usize, out_a: &mut [f32], mut out_b: Option<&mut [f32]>) {
    let k = h.len();
    let m = k / 2;
    let n = a.len();
    let size = pow2_at_least(n + k - 1);
    let fft = Fft::new(size);
    let mut z = vec![Cd::default(); size as usize];
    let mut hz = vec![Cd::default(); size as usize];
    for i in 0..n {
        z[i] = Cd::new(a[i] as f64, b.map_or(0.0, |bb| bb[i] as f64));
    }
    for i in 0..k {
        hz[i] = Cd::new(h[i] as f64, 0.0);
    }
    fft.run(&mut z, false);
    fft.run(&mut hz, false);
    for kk in 0..size as usize {
        z[kk] = mul(z[kk], hz[kk]);
    }
    fft.run(&mut z, true);
    let inv = 1.0 / size as f64;
    for t in 0..count {
        let v = z[from + t + m];
        out_a[t] = (v.re * inv) as f32;
        if let Some(ob) = out_b.as_deref_mut() {
            ob[t] = (v.im * inv) as f32;
        }
    }
}

fn smoothing_fir() -> &'static [f32] {
    static H: OnceLock<Vec<f32>> = OnceLock::new();
    H.get_or_init(|| {
        const N: i32 = 65537;
        let slope = (1.0 / (N as f64 * 0.0078125 * 0.25)) as f32;
        let mut g = vec![0.0f32; N as usize];
        for k in 0..N {
            let r = k as f32 * slope;
            g[k as usize] = (((r * r) * -0.5f32) as f64).exp() as f32;
        }
        centred_fir(&g)
    })
}

fn smooth_response(g: &[f32]) -> Vec<f32> {
    let h = smoothing_fir();
    let l_len = g.len() as i64;
    let k_len = h.len() as i64;
    let s = k_len / 2;
    let mut sum = vec![0.0f64; k_len as usize + 1];
    for m in 0..k_len {
        sum[(m + 1) as usize] = sum[m as usize] + h[m as usize] as f64;
    }
    let range = |lo0: i64, hi0: i64| -> f64 {
        let lo = lo0.max(0);
        let hi = hi0.min(k_len - 1);
        if hi < lo { 0.0 } else { sum[(hi + 1) as usize] - sum[lo as usize] }
    };
    let mut mid = vec![0.0f32; l_len.max(0) as usize];
    centred_convolve(h, g, None, 0, l_len as usize, &mut mid, None);
    let mut out = vec![0.0f32; l_len.max(0) as usize];
    let (first, last) = (g[0] as f64, g[g.len() - 1] as f64);
    for t in 0..l_len {
        let ends = first * range(t + s + 1, l_len + t + s) + last * range(t + s - 2 * l_len + 1, t + s - l_len);
        out[t as usize] = (mid[t as usize] as f64 + ends) as f32;
    }
    out
}

fn apply_eq_curve(l: &mut [f32], r: &mut [f32], curve: &[EnvPoint], rate: f64, speed: f32, amount: f32) {
    let n = l.len();
    if n == 0 {
        return;
    }
    let mut bits = 1i32;
    let want = (rate * 2.0).round_ties_even() as i64;
    while bits < 62 && (1i64 << bits) < want {
        bits += 1;
    }
    bits = bits.clamp(4, 20);
    let m = 1i32 << bits;
    let ax = freq_axis();
    let q = rate / (m as f64 * ax.fmax * speed as f64 * 2.0);
    let mut c = EqCurve::new(curve);
    let mut g = vec![0.0f32; m as usize + 1];
    let mut prev = 0.0f64;
    for k in 0..=m {
        let x = (k as f64 * q) as f32;
        let pos = ax.to_x(x as f64 * ax.fmax) as f32 as f64;
        g[k as usize] = level_gain(c.eval(pos - prev));
        prev = pos;
    }
    let h = centred_fir(&smooth_response(&g));
    let mut fl = vec![0.0f32; n];
    let mut fr = vec![0.0f32; n];
    centred_convolve(&h, l, Some(r), 0, n, &mut fl, Some(&mut fr));
    let dry = 1.0f32 - amount;
    for i in 0..n {
        l[i] = fl[i] * amount + l[i] * dry;
        r[i] = fr[i] * amount + r[i] * dry;
    }
}

// ------------------------------------------------------------------------------------ partitioned convolution
struct Level {
    n: i32,
    j0: i32,
    parts: i32,
    ages: i32,
    newest: i32,
    fft: Fft,
    hl: Vec<C32>,
    hr: Vec<C32>,
    xl: Vec<C32>,
    xr: Vec<C32>,
    work: Vec<Cd>,
    acc_l: Vec<Cd>,
    acc_r: Vec<Cd>,
    out: Vec<f32>,
    next: Vec<f32>,
    spread: bool,
    units: i32,
    done: i32,
}

struct Convolver {
    head_l: Vec<f32>,
    head_r: Vec<f32>,
    hist_l: Vec<f32>,
    hist_r: Vec<f32>,
    levels: Vec<Level>,
    ring: i32,
    t: i64,
}
impl Default for Convolver {
    fn default() -> Self {
        Self { head_l: vec![], head_r: vec![], hist_l: vec![], hist_r: vec![], levels: vec![], ring: 256, t: 0 }
    }
}
const HEAD: i32 = 128;

fn split(z: &[Cd], size: i32, a: &mut [C32], b: &mut [C32]) {
    for k in 0..=size / 2 {
        let zk = z[k as usize];
        let zc = z[((size - k) % size) as usize].conj();
        let x = cmul_f64(zk + zc, 0.5);
        let y = mul(zk - zc, Cd::new(0.0, -0.5));
        a[k as usize] = C32::new(x.re as f32, x.im as f32);
        b[k as usize] = C32::new(y.re as f32, y.im as f32);
    }
}

impl Convolver {
    fn set_kernel(&mut self, kl: &[f32], kr: &[f32]) {
        let len = kl.len().max(kr.len());
        self.head_l.assign_vec_zero(HEAD as usize);
        self.head_r.assign_vec_zero(HEAD as usize);
        for i in 0..(len.min(HEAD as usize)) {
            self.head_l[i] = if i < kl.len() { kl[i] } else { 0.0 };
            self.head_r[i] = if i < kr.len() { kr[i] } else { 0.0 };
        }
        self.levels.clear();
        const SIZES: [i32; 4] = [128, 1024, 8192, 16384];
        const STARTS: [i32; 4] = [128, 2048, 16384, 65536];
        const ENDS: [i64; 4] = [2048, 16384, 65536, 1 << 30];
        for k in 0..4 {
            if STARTS[k] as usize >= len {
                break;
            }
            let n = SIZES[k];
            let j0 = STARTS[k] / n;
            let stop = (len as i64).min(ENDS[k]) as usize;
            let parts = ((stop - STARTS[k] as usize + n as usize - 1) / n as usize) as i32;
            let fft = Fft::new(2 * n);
            let bins = (n + 1) as usize;
            let mut hl = vec![C32::default(); parts as usize * bins];
            let mut hr = vec![C32::default(); parts as usize * bins];
            let mut z = vec![Cd::default(); (2 * n) as usize];
            for p in 0..parts {
                z.fill(Cd::default());
                for i in 0..n {
                    let t = STARTS[k] as usize + (p * n + i) as usize;
                    if t < len {
                        z[i as usize] = Cd::new(
                            if t < kl.len() { kl[t] } else { 0.0 } as f64,
                            if t < kr.len() { kr[t] } else { 0.0 } as f64,
                        );
                    }
                }
                fft.run(&mut z, false);
                split(&z, 2 * n, &mut hl[p as usize * bins..], &mut hr[p as usize * bins..]);
            }
            let ages = j0 + parts - 1;
            let units = 1 + 1 + fft.passes() + parts + 1 + 1 + fft.passes() + 1;
            self.levels.push(Level {
                n,
                j0,
                parts,
                ages,
                newest: 0,
                fft,
                hl,
                hr,
                xl: vec![C32::default(); ages as usize * bins],
                xr: vec![C32::default(); ages as usize * bins],
                work: vec![Cd::default(); (2 * n) as usize],
                acc_l: vec![Cd::default(); bins],
                acc_r: vec![Cd::default(); bins],
                out: vec![0.0; (2 * n) as usize],
                next: vec![0.0; (2 * n) as usize],
                spread: j0 >= 2,
                units,
                done: units,
            });
        }
        let mut max_n = 128;
        for lv in &self.levels {
            max_n = max_n.max(lv.n);
        }
        self.ring = pow2_at_least((2 * max_n + HEAD) as usize);
        self.hist_l = vec![0.0; self.ring as usize];
        self.hist_r = vec![0.0; self.ring as usize];
        self.clear();
    }

    fn clear(&mut self) {
        self.hist_l.fill(0.0);
        self.hist_r.fill(0.0);
        for lv in &mut self.levels {
            lv.xl.fill(C32::default());
            lv.xr.fill(C32::default());
            lv.out.fill(0.0);
            lv.next.fill(0.0);
            lv.newest = 0;
            lv.done = lv.units;
        }
        self.t = 0;
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], n: i32) {
        let mask = self.ring as i64 - 1;
        for s in 0..n {
            let su = s as usize;
            if (self.t & 127) == 0 {
                for li in 0..self.levels.len() {
                    let (lv_n, spread, units) = (self.levels[li].n, self.levels[li].spread, self.levels[li].units);
                    let phase = (self.t % lv_n as i64) as i32;
                    if !spread {
                        if phase == 0 {
                            self.step_level(li);
                        }
                        continue;
                    }
                    if phase == 0 {
                        let u = self.levels[li].units;
                        self.advance(li, u);
                        { let lv = &mut self.levels[li]; let tmp = std::mem::take(&mut lv.out); lv.out = std::mem::replace(&mut lv.next, tmp); }
                        self.start_job(li);
                    }
                    let target = (((units as i64) * (phase as i64 + 128) + lv_n as i64 - 1) / lv_n as i64) as i32;
                    self.advance(li, target);
                }
            }
            let w = ((self.t & mask) as usize) as i32;
            self.hist_l[w as usize] = l[su];
            self.hist_r[w as usize] = r[su];
            let (mut yl, mut yr) = (0.0f64, 0.0f64);
            for k in 0..HEAD {
                let q = (((w - k) as i64) & mask) as usize;
                yl += self.head_l[k as usize] as f64 * self.hist_l[q] as f64;
                yr += self.head_r[k as usize] as f64 * self.hist_r[q] as f64;
            }
            for lv in &self.levels {
                let o = (self.t % lv.n as i64) as usize;
                yl += lv.out[o] as f64;
                yr += lv.out[lv.n as usize + o] as f64;
            }
            l[su] = yl as f32;
            r[su] = yr as f32;
            self.t += 1;
        }
    }

    fn start_job(&mut self, li: usize) {
        let (n, ages) = (self.levels[li].n, self.levels[li].ages);
        let mask = self.ring as i64 - 1;
        let t = self.t;
        for i in 0..2 * n {
            let q = (((t - 2 * n as i64 + i as i64) & mask) as usize) as usize;
            let v = Cd::new(self.hist_l[q] as f64, self.hist_r[q] as f64);
            self.levels[li].work[i as usize] = v;
        }
        let lv = &mut self.levels[li];
        lv.newest = (lv.newest + ages - 1) % ages;
        lv.done = 0;
    }

    fn advance(&mut self, li: usize, target0: i32) {
        let (n, bins, parts, units) = {
            let lv = &self.levels[li];
            (lv.n, (lv.n + 1) as usize, lv.parts, lv.units)
        };
        let passes = self.levels[li].fft.passes();
        let target = target0.min(units);
        while self.levels[li].done < target {
            let mut u = self.levels[li].done;
            self.levels[li].done += 1;
            if u == 0 {
                let fft = self.levels[li].fft.clone();
                fft.bit_reverse(&mut self.levels[li].work);
                continue;
            }
            u -= 1;
            if u < passes {
                let fft = self.levels[li].fft.clone();
                fft.pass(&mut self.levels[li].work, 2 << u, false);
                continue;
            }
            u -= passes;
            if u == 0 {
                let (newest, size) = (self.levels[li].newest, 2 * n);
                let work = self.levels[li].work.clone();
                let mut xl = std::mem::take(&mut self.levels[li].xl);
                let mut xr = std::mem::take(&mut self.levels[li].xr);
                split(&work, size, &mut xl[newest as usize * bins..], &mut xr[newest as usize * bins..]);
                self.levels[li].xl = xl;
                self.levels[li].xr = xr;
                self.levels[li].acc_l.fill(Cd::default());
                self.levels[li].acc_r.fill(Cd::default());
                continue;
            }
            u -= 1;
            if u < parts {
                let p = u;
                let newest = self.levels[li].newest;
                let j0 = self.levels[li].j0;
                let ages = self.levels[li].ages;
                let slot = ((newest + j0 - 2 + p) % ages) as usize * bins;
                for k in 0..bins {
                    let xl = self.levels[li].xl[slot + k];
                    let hl = self.levels[li].hl[p as usize * bins + k];
                    let xr = self.levels[li].xr[slot + k];
                    let hr = self.levels[li].hr[p as usize * bins + k];
                    self.levels[li].acc_l[k] += mul(Cd::new(xl.re as f64, xl.im as f64), Cd::new(hl.re as f64, hl.im as f64));
                    self.levels[li].acc_r[k] += mul(Cd::new(xr.re as f64, xr.im as f64), Cd::new(hr.re as f64, hr.im as f64));
                }
                continue;
            }
            u -= parts;
            if u == 0 {
                for k in 0..=n as usize {
                    let (al, ar) = (self.levels[li].acc_l[k], self.levels[li].acc_r[k]);
                    self.levels[li].work[k] = al + Cd::new(0.0, 1.0) * ar;
                }
                for k in (n as usize + 1)..(2 * n) as usize {
                    let src = (2 * n) as usize - k;
                    let (al, ar) = (self.levels[li].acc_l[src], self.levels[li].acc_r[src]);
                    self.levels[li].work[k] = al.conj() + Cd::new(0.0, 1.0) * ar.conj();
                }
                continue;
            }
            u -= 1;
            if u == 0 {
                let fft = self.levels[li].fft.clone();
                fft.bit_reverse(&mut self.levels[li].work);
                continue;
            }
            u -= 1;
            if u < passes {
                let fft = self.levels[li].fft.clone();
                fft.pass(&mut self.levels[li].work, 2 << u, true);
                continue;
            }
            let inv = 1.0 / (2 * n) as f64;
            for i in 0..n as usize {
                let v = self.levels[li].work[n as usize + i];
                self.levels[li].next[i] = (v.re * inv) as f32;
                self.levels[li].next[n as usize + i] = (v.im * inv) as f32;
            }
        }
    }

    fn step_level(&mut self, li: usize) {
        let (n, bins, j0, ages, parts) = {
            let lv = &self.levels[li];
            (lv.n, (lv.n + 1) as usize, lv.j0, lv.ages, lv.parts)
        };
        let mask = self.ring as i64 - 1;
        let t = self.t;
        for i in 0..2 * n {
            let q = (((t - 2 * n as i64 + i as i64) & mask) as usize) as usize;
            let v = Cd::new(self.hist_l[q] as f64, self.hist_r[q] as f64);
            self.levels[li].work[i as usize] = v;
        }
        {
            let fft = self.levels[li].fft.clone();
            fft.run(&mut self.levels[li].work, false);
        }
        self.levels[li].newest = (self.levels[li].newest + ages - 1) % ages;
        {
            let newest = self.levels[li].newest;
            let work = self.levels[li].work.clone();
            let mut xl = std::mem::take(&mut self.levels[li].xl);
            let mut xr = std::mem::take(&mut self.levels[li].xr);
            split(&work, 2 * n, &mut xl[newest as usize * bins..], &mut xr[newest as usize * bins..]);
            self.levels[li].xl = xl;
            self.levels[li].xr = xr;
        }
        self.levels[li].acc_l.fill(Cd::default());
        self.levels[li].acc_r.fill(Cd::default());
        let newest = self.levels[li].newest;
        for p in 0..parts {
            let age = j0 - 1 + p;
            let slot = ((newest + age) % ages) as usize * bins;
            for k in 0..bins {
                let xl = self.levels[li].xl[slot + k];
                let hl = self.levels[li].hl[p as usize * bins + k];
                let xr = self.levels[li].xr[slot + k];
                let hr = self.levels[li].hr[p as usize * bins + k];
                self.levels[li].acc_l[k] += mul(Cd::new(xl.re as f64, xl.im as f64), Cd::new(hl.re as f64, hl.im as f64));
                self.levels[li].acc_r[k] += mul(Cd::new(xr.re as f64, xr.im as f64), Cd::new(hr.re as f64, hr.im as f64));
            }
        }
        for k in 0..=n as usize {
            let (al, ar) = (self.levels[li].acc_l[k], self.levels[li].acc_r[k]);
            self.levels[li].work[k] = al + Cd::new(0.0, 1.0) * ar;
        }
        for k in (n as usize + 1)..(2 * n) as usize {
            let src = (2 * n) as usize - k;
            let (al, ar) = (self.levels[li].acc_l[src], self.levels[li].acc_r[src]);
            self.levels[li].work[k] = al.conj() + Cd::new(0.0, 1.0) * ar.conj();
        }
        {
            let fft = self.levels[li].fft.clone();
            fft.run(&mut self.levels[li].work, true);
        }
        let inv = 1.0 / (2 * n) as f64;
        for i in 0..n as usize {
            let v = self.levels[li].work[n as usize + i];
            self.levels[li].out[i] = (v.re * inv) as f32;
            self.levels[li].out[n as usize + i] = (v.im * inv) as f32;
        }
    }
}

trait AssignVecZero {
    fn assign_vec_zero(&mut self, n: usize);
}
impl AssignVecZero for Vec<f32> {
    fn assign_vec_zero(&mut self, n: usize) {
        self.clear();
        self.resize(n, 0.0);
    }
}

// ------------------------------------------------------------------------------------ gains and ramps
pub fn dry_gain(v: i32) -> f32 {
    let x = v as f32 * 0.001;
    if x == 1.0 {
        return 1.0;
    }
    ((((x * 2.39789534f32) as f64).exp() - 1.0) * 0.1) as f32
}
pub fn wet_gain(v: i32) -> f32 {
    let x = v as f32 * 0.001;
    let e = ((x as f64 * 1001.0f64.ln()).exp() - 1.0) as f32;
    (e as f64 * 0.001) as f32
}

fn gain_matrix(gain: f32, sep: f32) -> [f32; 4] {
    if sep == 0.0 {
        return [gain, gain, 0.0, 0.0];
    }
    if gain == 0.0 {
        return [0.0; 4];
    }
    let a = 0.7853981633974483f64;
    let g = (gain * 1.41421354f32) as f64;
    let mut m = [0.0f32; 4];
    m[0] = (a.cos() * g) as f32;
    m[1] = (a.sin() * g) as f32;
    let mut k = sep;
    if sep > 0.0 {
        k = ((sep as f64 * 5.0f64.ln()).exp() - 1.0) as f32 * 0.25;
    }
    let fa = (0.0f32 + k).min(1.0);
    let fb = (0.0f32 + k).min(1.0);
    m[2] = m[0] * fa * 0.5;
    m[0] = m[0] * (1.0 - fa * 0.5);
    m[3] = m[1] * fb * 0.5;
    m[1] = m[1] * (1.0 - fb * 0.5);
    m
}

#[derive(Clone, Copy, Default)]
struct Ramp {
    start: f32,
    inc: f32,
}
fn make_ramp(current: &mut f32, target: f32, n: i32) -> Ramp {
    const MAX_STEP: f32 = 0.001;
    let mut r = Ramp { start: *current, inc: target - *current };
    if r.inc != 0.0 {
        *current = target;
        r.inc /= n as f32;
        if r.inc.abs() > MAX_STEP {
            r.inc = MAX_STEP.copysign(r.inc);
            *current = r.start + r.inc * n as f32;
        }
    }
    r
}

fn apply_matrix(src: &[f32], dst: &mut [f32], n: i32, m0: [f32; 4], rp: &[Ramp; 4], add: bool) {
    let ramping = rp.iter().any(|r| r.inc != 0.0);
    let mut m = m0;
    let nu = n as usize;
    if !ramping {
        if m[2] == 0.0 && m[3] == 0.0 {
            if m[0] == 0.0 && m[1] == 0.0 {
                if !add {
                    dst[..2 * nu].fill(0.0);
                }
                return;
            }
            for i in 0..nu {
                let (a, b) = (src[2 * i], src[2 * i + 1]);
                if add {
                    dst[2 * i] += a * m[0];
                    dst[2 * i + 1] += b * m[1];
                } else {
                    dst[2 * i] = a * m[0];
                    dst[2 * i + 1] = b * m[1];
                }
            }
            return;
        }
        for i in 0..nu {
            let (a, b) = (src[2 * i], src[2 * i + 1]);
            let (vl, vr) = (a * m[0] + b * m[2], b * m[1] + a * m[3]);
            if add {
                dst[2 * i] += vl;
                dst[2 * i + 1] += vr;
            } else {
                dst[2 * i] = vl;
                dst[2 * i + 1] = vr;
            }
        }
        return;
    }
    let mut i = 0usize;
    while i + 1 < nu {
        let mut m1 = [0.0f32; 4];
        for k in 0..4 {
            m1[k] = m[k] + rp[k].inc;
        }
        let (a, b) = (src[2 * i], src[2 * i + 1]);
        let (vl, vr) = (a * m[0] + b * m[2], b * m[1] + a * m[3]);
        if add {
            dst[2 * i] += vl;
            dst[2 * i + 1] += vr;
        } else {
            dst[2 * i] = vl;
            dst[2 * i + 1] = vr;
        }
        let (a, b) = (src[2 * i + 2], src[2 * i + 3]);
        let (vl, vr) = (a * m1[0] + b * m1[2], b * m1[1] + a * m1[3]);
        if add {
            dst[2 * i + 2] += vl;
            dst[2 * i + 3] += vr;
        } else {
            dst[2 * i + 2] = vl;
            dst[2 * i + 3] = vr;
        }
        for k in 0..4 {
            m[k] = m1[k] + rp[k].inc;
        }
        i += 2;
    }
    if i < nu {
        let (a, b) = (src[2 * i], src[2 * i + 1]);
        let (vl, vr) = (a * m[0] + b * m[2], b * m[1] + a * m[3]);
        if add {
            dst[2 * i] += vl;
            dst[2 * i + 1] += vr;
        } else {
            dst[2 * i] = vl;
            dst[2 * i + 1] = vr;
        }
    }
}

// ------------------------------------------------------------------------------------------------ state
#[derive(Clone, Debug, PartialEq)]
pub struct State {
    pub version: i32,
    pub params: [i32; 4],
    pub from_file: bool,
    pub path: String,
    pub wav: Vec<u8>,
    pub envelopes: [Vec<EnvPoint>; 5],
    pub flags: [u8; 4],
    pub option: i32,
    pub knobs: [i32; 5],
    pub flags_at: usize,
    pub knobs_at: usize,
    pub eq_at: usize,
    pub eq_end: usize,
    pub knob_count: i32,
}
impl Default for State {
    fn default() -> Self {
        Self {
            version: 15,
            params: [1000, 1000, 0, 0],
            from_file: false,
            path: String::new(),
            wav: vec![],
            envelopes: Default::default(),
            flags: [0; 4],
            option: 0,
            knobs: [0, 0, 0, 0, 1000],
            flags_at: 0,
            knobs_at: 0,
            eq_at: 0,
            eq_end: 0,
            knob_count: 0,
        }
    }
}

pub fn parse_state(d: &[u8]) -> Option<State> {
    if d.len() < 4 + 16 + 2 {
        return None;
    }
    let raw = u32_at(d, 0);
    if (raw as i32) >= 0xf0004 || (raw as i32) <= 9 {
        return None;
    }
    let mut s = State::default();
    s.version = if raw > 0xffff { (raw >> 16) as i32 } else { raw as i32 };
    let mut o = 4usize;
    for k in 0..4 {
        s.params[k] = i32_at(d, o + 4 * k);
    }
    o += 16;
    s.from_file = d[o] != 0;
    o += 1;
    let mut len = d[o] as usize;
    o += 1;
    if len == 0xff {
        if d.len() < o + 4 {
            return None;
        }
        len = u32_at(d, o) as usize;
        o += 4;
    }
    if d.len() < o + len {
        return None;
    }
    s.path = String::from_utf8_lossy(&d[o..o + len]).into_owned();
    o += len;
    if !s.from_file {
        if d.len() < o + 4 {
            return None;
        }
        let size = i32_at(d, o);
        o += 4;
        if size > 0 {
            if d.len() < o + size as usize {
                return None;
            }
            s.wav = d[o..o + size as usize].to_vec();
            o += size as usize;
        }
    }
    o += 0x24;
    for e in 0..5 {
        if e == 4 {
            s.eq_at = o;
        }
        if d.len() < o + 12 {
            return None;
        }
        let n = i32_at(d, o + 8);
        o += 12;
        if n < 0 || n > 100000 || d.len() < o + 24 * n as usize + 20 {
            return None;
        }
        for _ in 0..n {
            s.envelopes[e].push(EnvPoint {
                dt: f64_at(d, o),
                y: f64_at(d, o + 8),
                tension: f32_at(d, o + 16),
                mode: d[o + 20],
            });
            o += 24;
        }
        o += 20;
    }
    s.eq_end = o;
    if d.len() < o + 4 {
        return None;
    }
    s.flags_at = o;
    s.flags.copy_from_slice(&d[o..o + 4]);
    o += 4;
    if s.version > 14 {
        if d.len() < o + 4 {
            return None;
        }
        s.option = i32_at(d, o);
        o += 4;
    }
    let nk = if s.version >= 11 { 5 } else { 4 };
    if d.len() < o + 4 * nk as usize {
        return None;
    }
    s.knobs_at = o;
    s.knob_count = nk;
    for k in 0..nk as usize {
        s.knobs[k] = i32_at(d, o + 4 * k);
    }
    if nk == 4 {
        s.knobs[4] = 1000;
    }
    Some(s)
}

#[derive(Clone, Debug, Default)]
pub struct Audio {
    pub l: Vec<f32>,
    pub r: Vec<f32>,
    pub rate: f64,
}

pub fn decode_audio(b: &[u8]) -> Option<Audio> {
    if b.len() >= 12 && &b[0..4] == b"RIFF" && &b[8..12] == b"WAVE" {
        let mut o = 12usize;
        let (mut tag, mut channels, mut bits) = (0i32, 0i32, 0i32);
        let mut rate = 0.0f64;
        let mut data: Option<&[u8]> = None;
        while o + 8 <= b.len() {
            let n = u32_at(b, o + 4) as usize;
            let id = &b[o..o + 4];
            if id == b"fmt " && o + 8 + 16 <= b.len() {
                tag = (b[o + 8] as i32 | ((b[o + 9] as i32) << 8));
                channels = (b[o + 10] as i32 | ((b[o + 11] as i32) << 8));
                rate = u32_at(b, o + 12) as f64;
                bits = (b[o + 22] as i32 | ((b[o + 23] as i32) << 8));
                if tag == 0xfffe && n >= 40 && o + 8 + 26 <= b.len() {
                    tag = (b[o + 8 + 24] as i32 | ((b[o + 8 + 25] as i32) << 8));
                }
            } else if id == b"data" {
                let start = o + 8;
                data = Some(&b[start..(start + n.min(b.len().saturating_sub(start)))]);
            }
            o += 8 + n + (n & 1);
        }
        let data = data?;
        if channels <= 0 || rate <= 0.0 || bits <= 0 {
            return None;
        }
        let bytes = bits / 8;
        if bytes <= 0 || !((tag == 1 && bytes <= 4) || (tag == 3 && (bytes == 4 || bytes == 8))) {
            return None;
        }
        let frames = data.len() / (bytes as usize * channels as usize);
        let mut a = Audio { l: vec![0.0; frames], r: vec![0.0; frames], rate };
        let sample = |p: &[u8]| -> f32 {
            if tag == 3 {
                if bytes == 4 {
                    f32::from_le_bytes(p[..4].try_into().unwrap())
                } else {
                    f64::from_le_bytes(p[..8].try_into().unwrap()) as f32
                }
            } else {
                match bytes {
                    1 => (p[0] as i32 - 128) as f32 * (1.0 / 128.0),
                    2 => i16::from_le_bytes([p[0], p[1]]) as f32 * (1.0 / 32768.0),
                    3 => {
                        let mut v = p[0] as i32 | (p[1] as i32) << 8 | (p[2] as i32) << 16;
                        if v & 0x800000 != 0 {
                            v -= 0x1000000;
                        }
                        v as f32 * (1.0 / 8388608.0)
                    }
                    _ => (i32::from_le_bytes(p[..4].try_into().unwrap()) as f64 * (1.0 / 2147483648.0)) as f32,
                }
            }
        };
        let stride = bytes as usize * channels as usize;
        for i in 0..frames {
            let p = &data[i * stride..i * stride + stride.min(data.len() - i * stride)];
            a.l[i] = sample(p);
            a.r[i] = if channels > 1 { sample(&p[bytes as usize..]) } else { a.l[i] };
        }
        return Some(a);
    }
    if !b.is_empty() {
        if let Some(w) = lynx_codecs::wavpack::decode_wavpack(b) {
            if !w.channels.is_empty() {
                let l = w.channels[0].clone();
                let r = if w.channels.len() > 1 { w.channels[1].clone() } else { l.clone() };
                return Some(Audio { l, r, rate: w.sample_rate });
            }
        }
    }
    None
}

pub fn kernel_supported(s: &State) -> bool {
    let mut lev = 0.5;
    if !flat(&s.envelopes[0], &mut lev) || lev != 0.5 || !flat(&s.envelopes[2], &mut lev) || lev != 0.5 || !flat(&s.envelopes[3], &mut lev) {
        return false;
    }
    flat(&s.envelopes[1], &mut lev)
}

#[derive(Clone, Debug, Default)]
pub struct Kernel {
    pub l: Vec<f32>,
    pub r: Vec<f32>,
    pub tail: i32,
}

pub fn build_kernel(s: &State, ir: &Audio, fs: i32) -> Option<Kernel> {
    if !kernel_supported(s) || ir.rate <= 0.0 {
        return None;
    }
    let mut volume = 0.5;
    let mut eq = 0.5;
    flat(&s.envelopes[1], &mut volume);
    let eq_flat = flat(&s.envelopes[4], &mut eq);
    let mut l = ir.l.clone();
    let mut r = ir.r.clone();
    r.resize(l.len(), 0.0);
    if s.flags[3] != 0 {
        let g = normalise_gain(&l, &r, ir.rate);
        if g > 0.0 {
            scale(&mut l, g);
            scale(&mut r, g);
        }
    }
    if volume != 0.5 {
        let g = volume as f32 * 2.0;
        scale(&mut l, g);
        scale(&mut r, g);
    }
    let blend = s.knobs[2] as f32 * 0.001;
    if blend != 0.0 {
        self_convolve(&mut l, &mut r, blend);
    }
    let speed = ((s.knobs[3] as f32 * 0.001) as f64 * LN2).exp() as f32;
    let target = fs as f32 as f64 * speed as f64;
    if target != ir.rate && !l.is_empty() {
        resample(&mut l, &mut r, target / ir.rate);
    }
    if eq_flat {
        let g = level_gain(eq);
        if g as f64 != 1.0 {
            scale(&mut l, g);
            scale(&mut r, g);
        }
    } else {
        let amount = s.knobs[4] as f32 * 0.001;
        if amount > 0.0 {
            apply_eq_curve(&mut l, &mut r, &s.envelopes[4], fs as f32 as f64 * speed as f64, speed, amount);
        }
    }
    let mut n = l.len() as i64;
    {
        let mut i = n;
        while i > 0 && l[(i - 1) as usize].abs() < SILENCE && r[(i - 1) as usize].abs() < SILENCE {
            i -= 1;
        }
        n = i;
        l.resize(n as usize, 0.0);
        r.resize(n as usize, 0.0);
    }
    let px = s.knobs[1] as f32 * 0.001;
    let pv = ((px as f64 * 7.0f64.ln()).exp() - 1.0) as f32;
    let pre = round_even(pv as f64 * 83.333333333333329 * 0.001 * fs as f64);
    let mut lead = 0i64;
    while lead < n && l[lead as usize].abs() < SILENCE && r[lead as usize].abs() < SILENCE {
        lead += 1;
    }
    let mut rest = pre as i64 + lead;
    let mut big = 0i64;
    if rest >= 512 {
        big = 512;
        while big * 2 <= rest {
            big *= 2;
        }
        rest -= big;
    }
    let cut = lead - rest;
    let mut zeros = big;
    let mut from = 0usize;
    if cut > 0 {
        from = cut as usize;
    } else if cut < 0 {
        zeros += -cut + 1;
    }
    let mut kl = vec![0.0f32; zeros.max(0) as usize];
    let mut kr = vec![0.0f32; zeros.max(0) as usize];
    let fl = from.min(l.len());
    let fr = from.min(r.len());
    kl.extend_from_slice(&l[fl..]);
    kr.extend_from_slice(&r[fr..]);
    if kl.is_empty() {
        kl = vec![0.0];
        kr = vec![0.0];
    }
    Some(Kernel { l: kl, r: kr, tail: pre + n as i32 })
}

// ------------------------------------------------------------------------------------------------ engine
pub struct Engine {
    conv: Convolver,
    has_kernel: bool,
    tail: i32,
    quiet_left: i32,
    rate_factor: f64,
    dry: f32,
    dry_now: f32,
    m_in: [f32; 4],
    m_in_now: [f32; 4],
    m_wet: [f32; 4],
    m_wet_now: [f32; 4],
    buf: Vec<f32>,
    pl: Vec<f32>,
    pr: Vec<f32>,
}
const MAX_BLOCK: usize = 16384;

impl Default for Engine {
    fn default() -> Self {
        Self {
            conv: Convolver::default(),
            has_kernel: false,
            tail: 0,
            quiet_left: 0,
            rate_factor: 1.0,
            dry: 1.0,
            dry_now: 1.0,
            m_in: [1.0, 1.0, 0.0, 0.0],
            m_in_now: [1.0, 1.0, 0.0, 0.0],
            m_wet: [1.0, 1.0, 0.0, 0.0],
            m_wet_now: [1.0, 1.0, 0.0, 0.0],
            buf: vec![0.0; 2 * MAX_BLOCK],
            pl: vec![0.0; MAX_BLOCK],
            pr: vec![0.0; MAX_BLOCK],
        }
    }
}

impl Engine {
    pub fn new() -> Self {
        Self::default()
    }
    fn snap(&mut self) {
        self.dry_now = self.dry;
        self.m_in_now = self.m_in;
        self.m_wet_now = self.m_wet;
    }
    pub fn set_rate(&mut self, fs: i32) {
        self.rate_factor = 44100.0 / if fs > 0 { fs } else { 44100 } as f64;
    }
    pub fn set_kernel(&mut self, k: &Kernel) {
        self.conv.set_kernel(&k.l, &k.r);
        self.tail = k.tail;
        self.has_kernel = true;
        self.quiet_left = 0;
    }
    pub fn set_params(&mut self, raw: &[i32; 4]) {
        self.dry = dry_gain(raw[0]);
        self.m_in = gain_matrix(1.0, raw[2] as f32 * 0.001);
        self.m_wet = gain_matrix((wet_gain(raw[1]) as f64 * self.rate_factor) as f32, raw[3] as f32 * 0.001);
    }
    pub fn reset(&mut self, fresh: bool) {
        self.conv.clear();
        self.quiet_left = 0;
        self.snap();
        if fresh {
            self.dry_now = 0.0;
            self.m_in_now = [0.0; 4];
            self.m_wet_now = [0.0; 4];
        }
    }

    fn render(&mut self, src: &[f32], out: &mut [f32], n: i32) {
        let nu = n as usize;
        let mut quiet = true;
        for i in 0..2 * nu {
            if src[i].abs() > QUIET_INPUT {
                quiet = false;
                break;
            }
        }
        self.quiet_left = if quiet { self.quiet_left - n } else { self.tail };
        if !(-n < self.quiet_left) || !self.has_kernel {
            self.quiet_left = if self.has_kernel { 0 } else { self.quiet_left };
            out[..2 * nu].copy_from_slice(&src[..2 * nu]);
            self.snap();
            return;
        }
        {
            let mut rp = [Ramp::default(); 4];
            let mut st = [0.0f32; 4];
            for k in 0..4 {
                rp[k] = make_ramp(&mut self.m_in_now[k], self.m_in[k], n);
                st[k] = rp[k].start;
            }
            // src and buf disjoint in the caller (separate buffers)
            let src_c: Vec<f32> = src[..2 * nu].to_vec();
            apply_matrix(&src_c, &mut self.buf, n, st, &rp, false);
        }
        for i in 0..nu {
            self.pl[i] = self.buf[2 * i];
            self.pr[i] = self.buf[2 * i + 1];
        }
        self.conv.process(&mut self.pl, &mut self.pr, n);
        for i in 0..nu {
            self.buf[2 * i] = self.pl[i];
            self.buf[2 * i + 1] = self.pr[i];
        }
        if quiet {
            out[..2 * nu].copy_from_slice(&src[..2 * nu]);
            self.dry_now = self.dry;
        } else {
            let dr = make_ramp(&mut self.dry_now, self.dry, n);
            if dr.inc == 0.0 {
                if dr.start == 0.0 {
                    out[..2 * nu].fill(0.0);
                } else if dr.start == 1.0 {
                    out[..2 * nu].copy_from_slice(&src[..2 * nu]);
                } else {
                    for i in 0..2 * nu {
                        out[i] = src[i] * dr.start;
                    }
                }
            } else {
                let mut even = dr.start + 0.0f32;
                let mut odd = dr.start + dr.inc;
                let inc2 = dr.inc + dr.inc;
                let mut i = 0i32;
                while i + 8 <= n {
                    for j in (0..8).step_by(2) {
                        let idx = (i + j) as usize;
                        out[2 * idx] = src[2 * idx] * even;
                        out[2 * idx + 1] = src[2 * idx + 1] * even;
                        out[2 * (idx + 1)] = src[2 * (idx + 1)] * odd;
                        out[2 * (idx + 1) + 1] = src[2 * (idx + 1) + 1] * odd;
                        even += inc2;
                        odd += inc2;
                    }
                    i += 8;
                }
                while i < n {
                    let iu = i as usize;
                    out[2 * iu] = src[2 * iu] * even;
                    out[2 * iu + 1] = src[2 * iu + 1] * even;
                    even += dr.inc;
                    i += 1;
                }
            }
        }
        let mut rp = [Ramp::default(); 4];
        let mut st = [0.0f32; 4];
        for k in 0..4 {
            rp[k] = make_ramp(&mut self.m_wet_now[k], self.m_wet[k], n);
            st[k] = rp[k].start;
        }
        let buf_c: Vec<f32> = self.buf.clone();
        apply_matrix(&buf_c, out, n, st, &rp, true);
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let n = left.len().min(right.len());
        let mut done = 0usize;
        while done < n {
            let len = MAX_BLOCK.min(n - done);
            let mut inp = vec![0.0f32; 2 * len];
            for i in 0..len {
                inp[2 * i] = left[done + i];
                inp[2 * i + 1] = right[done + i];
            }
            let mut outp = vec![0.0f32; 2 * len];
            self.render(&inp, &mut outp, len as i32);
            for i in 0..len {
                left[done + i] = outp[2 * i];
                right[done + i] = outp[2 * i + 1];
            }
            done += len;
        }
    }
}

// ------------------------------------------------------------------------------------------------ blob / params
pub fn pack_blob(fl_state: &[u8], ir_file: &[u8]) -> Vec<u8> {
    let mut b = vec![b'L', b'X', b'C', b'V', 1, 0, 0, 0];
    b.extend_from_slice(&(fl_state.len() as u32).to_le_bytes());
    b.extend_from_slice(fl_state);
    b.extend_from_slice(&(ir_file.len() as u32).to_le_bytes());
    b.extend_from_slice(ir_file);
    b
}
pub fn unpack_blob(b: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
    if b.len() < 16 || &b[0..4] != b"LXCV" || u32_at(b, 4) != 1 {
        return None;
    }
    let n1 = u32_at(b, 8) as usize;
    if b.len() < 12 + n1 + 4 {
        return None;
    }
    let n2 = u32_at(b, 12 + n1) as usize;
    if b.len() < 16 + n1 + n2 {
        return None;
    }
    Some((b[12..12 + n1].to_vec(), b[16 + n1..16 + n1 + n2].to_vec()))
}

pub fn read_eq_curve(blob: &[u8]) -> Option<Vec<EnvPoint>> {
    let (fl, _file) = unpack_blob(blob)?;
    let s = parse_state(&fl)?;
    Some(s.envelopes[4].clone())
}

pub fn write_eq_curve(blob: &mut Vec<u8>, points: &[EnvPoint]) -> bool {
    if points.is_empty() {
        return false;
    }
    let Some((fl, file)) = unpack_blob(blob) else { return false };
    let Some(s) = parse_state(&fl) else { return false };
    if s.eq_at == 0 || s.eq_end < s.eq_at + 12 + 20 {
        return false;
    }
    let mut m: Vec<u8> = fl[s.eq_at..s.eq_at + 8].to_vec();
    m.extend_from_slice(&(points.len() as i32).to_le_bytes());
    for (i, p) in points.iter().enumerate() {
        m.extend_from_slice(&p.dt.to_le_bytes());
        m.extend_from_slice(&p.y.to_le_bytes());
        m.extend_from_slice(&p.tension.to_le_bytes());
        m.extend_from_slice(&[p.mode, 0, 0, EqCurve::sign_byte(p, i == 0)]);
    }
    m.extend_from_slice(&fl[s.eq_end - 20..s.eq_end]);
    let mut out: Vec<u8> = fl[..s.eq_at].to_vec();
    out.extend_from_slice(&m);
    out.extend_from_slice(&fl[s.eq_end..]);
    *blob = pack_blob(&out, &file);
    true
}

pub fn eq_curve_levels(points: &[EnvPoint], count: i32) -> Vec<f32> {
    if count <= 0 {
        return vec![];
    }
    let mut c = EqCurve::new(points);
    let mut out = vec![0.0f32; count as usize];
    let mut prev = 0.0f64;
    for i in 0..count {
        let x = if count > 1 { i as f64 / (count - 1) as f64 } else { 0.0 };
        out[i as usize] = c.eval(x - prev) as f32;
        prev = x;
    }
    out
}

pub fn eq_frequency_to_x(hz: f64) -> f64 {
    freq_axis().to_x(hz)
}
pub fn eq_x_to_frequency(x: f64) -> f64 {
    freq_axis().to_hz(x)
}
pub fn eq_level_gain(level: f64) -> f32 {
    level_gain(level)
}

pub fn to_params(raw: &[i32; 4], params: &mut EffectParams) {
    for k in 0..PARAM_COUNT {
        let (lo, hi) = RANGES[k];
        params[k] = (raw[k].clamp(lo, hi) - lo) as f32 / (hi - lo) as f32;
    }
}
pub fn from_params(params: &EffectParams) -> [i32; 4] {
    let mut raw = [0i32; 4];
    for k in 0..PARAM_COUNT {
        let (lo, hi) = RANGES[k];
        let v = params[k].clamp(0.0, 1.0);
        raw[k] = lo + (v as f64 * (hi - lo) as f64).round() as i32;
    }
    raw
}

fn db_text(g: f32) -> String {
    if g <= 0.0 {
        return "-INFdB".into();
    }
    format!("{:.1}dB", 20.0 * (g as f64).log10())
}

pub fn param_text(param: i32, value01: f32) -> String {
    let mut p = [0.0f32; MAX_PARAMS];
    let idx = param.clamp(0, PARAM_COUNT as i32 - 1) as usize;
    p[idx] = value01;
    let raw = from_params(&p);
    match param {
        0 => {
            if dry_gain(raw[0]) == 1.0 {
                "0.0dB".into()
            } else {
                db_text(dry_gain(raw[0]))
            }
        }
        1 => db_text(wet_gain(raw[1])),
        2 | 3 => {
            let v = raw[param as usize];
            if v == 0 {
                "Original".into()
            } else {
                format!("{}% {}", (((v as f64).abs()) / 10.0).round() as i64, if v > 0 { "merged" } else { "separated" })
            }
        }
        _ => String::new(),
    }
}
const MAX_PARAMS: usize = 192;

// ------------------------------------------------------------------------------------------------ the effect
pub struct ConvolverEffect {
    state: State,
    ir: Audio,
    engine: Engine,
    valid: bool,
    ready: bool,
    rate: i32,
    last_raw: [i32; 4],
}

impl ConvolverEffect {
    pub fn new() -> Self {
        Self::from_blob(&[])
    }
    pub fn from_blob(blob: &[u8]) -> Self {
        let mut e = Self {
            state: State::default(),
            ir: Audio::default(),
            engine: Engine::new(),
            valid: false,
            ready: false,
            rate: 0,
            last_raw: [-99999, 0, 0, 0],
        };
        if let Some((fl, file)) = unpack_blob(blob) {
            if let Some(s) = parse_state(&fl) {
                if let Some(a) = decode_audio(if s.from_file { &file } else { &s.wav }) {
                    e.ir = a;
                    e.valid = true;
                }
                e.state = s;
            }
        }
        e
    }
}
impl Default for ConvolverEffect {
    fn default() -> Self {
        Self::new()
    }
}

impl Effect for ConvolverEffect {
    fn prepare(&mut self, sample_rate: f64) {
        let fs = sample_rate.round() as i32;
        if self.valid && fs != self.rate {
            self.rate = fs;
            self.engine.set_rate(fs);
            match build_kernel(&self.state, &self.ir, fs) {
                Some(k) => {
                    self.engine.set_kernel(&k);
                    self.ready = true;
                }
                None => self.ready = false,
            }
        }
        self.last_raw = [-99999, 0, 0, 0];
        self.engine.reset(false);
    }
    fn reset(&mut self) {
        self.engine.reset(false);
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32], _n: usize, params: &EffectParams, _bpm: f64) {
        if !self.ready {
            return;
        }
        let raw = from_params(params);
        if raw != self.last_raw {
            let first = self.last_raw[0] == -99999;
            self.engine.set_params(&raw);
            if first {
                self.engine.reset(false);
            }
            self.last_raw = raw;
        }
        self.engine.process(left, right);
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

pub fn make() -> Box<dyn Effect> {
    Box::new(ConvolverEffect::new())
}
pub fn make_with_blob(blob: &[u8]) -> Box<dyn Effect> {
    Box::new(ConvolverEffect::from_blob(blob))
}

/// Pure half of `convolverFromFl`: validates audio, returns (params, blob).
pub fn from_fl_blob<F: Fn(&str) -> Vec<u8>>(fl_state: &[u8], read: Option<&F>) -> Option<(EffectParams, Vec<u8>)> {
    let s = parse_state(fl_state)?;
    let mut file: Vec<u8> = vec![];
    if s.from_file {
        let fac = "%FLStudioFactoryData%\\";
        let dat = "%FLStudioData%\\";
        let rel: String = if let Some(rest) = s.path.strip_prefix(fac) {
            rest.to_string()
        } else if let Some(rest) = s.path.strip_prefix(dat) {
            format!("Data\\{rest}")
        } else {
            String::new()
        };
        let read = read?;
        if rel.is_empty() || rel.contains('%') {
            return None;
        }
        file = read(&rel);
        if file.is_empty() {
            return None;
        }
    }
    let audio = decode_audio(if s.from_file { &file } else { &s.wav })?;
    if audio.rate <= 0.0 || !kernel_supported(&s) {
        return None;
    }
    let mut params = [0.0f32; MAX_PARAMS];
    to_params(&s.params, &mut params);
    Some((params, pack_blob(fl_state, &file)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bits(v: &[f32]) -> Vec<u32> {
        v.iter().map(|x| x.to_bits()).collect()
    }

    fn minimal_state_blob() -> Vec<u8> {
        // version 15, params default, embedded WAV (16-bit mono impulse), empty envelopes, flags normalise
        let mut wav = Vec::new();
        let samples = [16384i16, 8192, -8192, 4096, 0, 0];
        let data_len = (samples.len() * 2) as u32;
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + data_len).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&44100u32.to_le_bytes());
        wav.extend_from_slice(&88200u32.to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_len.to_le_bytes());
        for s in samples {
            wav.extend_from_slice(&s.to_le_bytes());
        }
        let mut d = Vec::new();
        d.extend_from_slice(&15i32.to_le_bytes());
        for p in [1000i32, 1000, 0, 0] {
            d.extend_from_slice(&p.to_le_bytes());
        }
        d.push(0); // fromFile
        d.push(0); // path len
        d.extend_from_slice(&(wav.len() as i32).to_le_bytes());
        d.extend_from_slice(&wav);
        d.extend(std::iter::repeat(0u8).take(0x24));
        for _ in 0..5 {
            d.extend_from_slice(&0i32.to_le_bytes());
            d.extend_from_slice(&0i32.to_le_bytes());
            d.extend_from_slice(&0i32.to_le_bytes());
            d.extend(std::iter::repeat(0u8).take(20));
        }
        d.extend_from_slice(&[0, 0, 0, 1]); // flags, normalise on
        d.extend_from_slice(&0i32.to_le_bytes()); // option (v>14)
        for kn in [0i32, 0, 0, 0, 1000] {
            d.extend_from_slice(&kn.to_le_bytes());
        }
        d
    }

    #[test]
    fn state_parse_and_kernel() {
        let d = minimal_state_blob();
        let s = parse_state(&d).expect("state");
        assert_eq!(s.version, 15);
        assert_eq!(s.params, [1000, 1000, 0, 0]);
        assert_eq!(s.knobs, [0, 0, 0, 0, 1000]);
        assert!(s.wav.starts_with(b"RIFF"));
        assert!(kernel_supported(&s));
        let a = decode_audio(&s.wav).expect("wav");
        assert_eq!(a.rate, 44100.0);
        assert_eq!(a.l.len(), 6);
        assert_eq!(a.l[0].to_bits(), 0x3f000000); // 16384/32768 = 0.5
        let k = build_kernel(&s, &a, 44100).expect("kernel");
        assert!(!k.l.is_empty());
        assert!(k.tail >= 4);
    }

    #[test]
    fn gains_texts_and_params() {
        assert_eq!(dry_gain(1000).to_bits(), 1.0f32.to_bits());
        assert_eq!(dry_gain(0).to_bits(), 0);
        assert_eq!(wet_gain(0).to_bits(), 0);
        assert_eq!(param_text(0, 1.0), "0.0dB");
        assert_eq!(param_text(2, 0.5), "Original");
        assert_eq!(param_text(2, 1.0), "100% merged");
        assert_eq!(param_text(3, 0.0), "100% separated");
        let mut p = [0.0f32; MAX_PARAMS];
        to_params(&[1000, 500, -1000, 1000], &mut p);
        assert_eq!(from_params(&p), [1000, 500, -1000, 1000]);
        let g = gain_matrix(1.0, 0.0);
        assert_eq!(g, [1.0, 1.0, 0.0, 0.0]);
    }

    #[test]
    fn engine_identity_kernel() {
        // Direct delta kernel through the head: dry 0, wet 1 -> wet = input (via head[0]=1)
        let mut e = Engine::new();
        e.set_rate(44100);
        e.set_kernel(&Kernel { l: vec![1.0], r: vec![1.0], tail: 1 });
        e.set_params(&[0, 1000, 0, 0]);
        e.reset(false);
        let mut l: Vec<f32> = (0..512).map(|i| ((i % 7) as f32 - 3.0) / 4.0).collect();
        let mut r: Vec<f32> = (0..512).map(|i| ((i % 5) as f32 - 2.0) / 3.0).collect();
        let (il, ir) = (l.clone(), r.clone());
        e.process(&mut l, &mut r);
        assert_eq!(bits(&l), bits(&il));
        assert_eq!(bits(&r), bits(&ir));
    }

    #[test]
    fn engine_partitioned_matches_direct() {
        // Kernel longer than the direct head exercises the 128 partition.
        let mut kl = vec![0.0f32; 300];
        kl[0] = 0.25;
        kl[129] = 0.5;
        kl[299] = -0.125;
        let mut kr = kl.clone();
        kr[129] = -0.5;
        let mut e = Engine::new();
        e.set_rate(44100);
        e.set_kernel(&Kernel { l: kl.clone(), r: kr.clone(), tail: 300 });
        e.set_params(&[0, 1000, 0, 0]);
        e.reset(false);
        let n = 512;
        let mut l: Vec<f32> = (0..n).map(|i| (((i * 11) % 13) as f32 - 6.0) / 8.0).collect();
        let mut r: Vec<f32> = (0..n).map(|i| (((i * 7) % 9) as f32 - 4.0) / 6.0).collect();
        let (il0, ir0) = (l.clone(), r.clone());
        let wet = wet_gain(1000);
        e.process(&mut l, &mut r);
        // direct convolution (wet gain applied by matrix)
        for i in 0..n {
            let (mut el, mut er) = (0.0f64, 0.0f64);
            for (idx, (h, hh)) in kl.iter().zip(kr.iter()).enumerate() {
                if i >= idx {
                    el += *h as f64 * il0[i - idx] as f64;
                    er += *hh as f64 * ir0[i - idx] as f64;
                }
            }
            let (gl, gr) = ((el as f32) * wet, (er as f32) * wet);
            // partitioned FFT path: allow last-bit differences from the direct sum
            assert!((l[i] - gl).abs() <= 1e-5 + gl.abs() * 1e-5, "L[{i}] {} vs {gl}", l[i]);
            assert!((r[i] - gr).abs() <= 1e-5 + gr.abs() * 1e-5, "R[{i}] {} vs {gr}", r[i]);
        }
    }

    #[test]
    fn eq_curve_and_blob() {
        let pts = vec![
            EnvPoint { dt: 0.0, y: 0.5, tension: 0.0, mode: 0 },
            EnvPoint { dt: 1.0, y: 0.75, tension: 0.0, mode: 0 },
        ];
        let lv = eq_curve_levels(&pts, 5);
        assert!((lv[0] - 0.5).abs() < 1e-12);
        assert!((lv[4] - 0.75).abs() < 1e-9);
        assert_eq!(eq_level_gain(0.5).to_bits(), 1.0f32.to_bits());
        let d = minimal_state_blob();
        let blob = pack_blob(&d, &[]);
        let (fl, _) = unpack_blob(&blob).unwrap();
        assert_eq!(fl, d);
        let mut b2 = blob.clone();
        assert!(write_eq_curve(&mut b2, &pts));
        let back = read_eq_curve(&b2).unwrap();
        assert_eq!(back.len(), 2);
        assert_eq!(back[1].y, 0.75);
        assert!((eq_x_to_frequency(eq_frequency_to_x(1000.0)) - 1000.0).abs() < 1e-6);
    }

    #[test]
    fn wavpack_and_wav_decode() {
        // 24-bit PCM roundtrip through decode_audio
        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&36u32.to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&48000u32.to_le_bytes());
        wav.extend_from_slice(&(48000u32 * 6).to_le_bytes());
        wav.extend_from_slice(&6u16.to_le_bytes());
        wav.extend_from_slice(&24u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&12u32.to_le_bytes());
        // frame: L=8388607 (max), R=-8388608 (min) as 24-bit LE
        wav.extend_from_slice(&[0xff, 0xff, 0x7f, 0x00, 0x00, 0x80]);
        wav.extend_from_slice(&[0x00, 0x00, 0x40, 0x00, 0x00, 0x00]);
        let a = decode_audio(&wav).expect("24bit");
        assert_eq!(a.rate, 48000.0);
        assert!(a.l[0] > 0.999 && a.l[0] < 1.0);
        assert_eq!(a.r[0].to_bits(), (-1.0f32).to_bits());
        assert!(decode_audio(b"not audio").is_none());
    }
}

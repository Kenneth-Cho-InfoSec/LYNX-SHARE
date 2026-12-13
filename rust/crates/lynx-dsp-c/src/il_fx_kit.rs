//! Port of `src/core/IlFxKit.h`: the building blocks shared by the plug-ins of one third-party DSP
//! code base (Toxic Biohazard's effects rack, Hardcore).
//!
//! Float re-creations of their statically linked MSVC CRT math (SSE2 paths, not correctly
//! rounded), the cookbook biquads with a design cache, and the "tape" delay line. Every
//! expression keeps the C++ types and operation order (no FMA contraction).

use std::sync::OnceLock;

pub const TINY9: f32 = 1e-9;

pub fn tiny0(v: f32) -> f32 {
    if v < TINY9 && v > -TINY9 {
        0.0
    } else {
        v
    }
}

/// cvttss2si / cvttsd2si: truncation toward zero; out of range or NaN → INT_MIN
pub fn i32_(x: f64) -> i32 {
    if !(x == x) || x >= 2147483648.0 || x < -2147483648.0 {
        i32::MIN
    } else {
        x as i32
    }
}

/// C round(): half away from zero
pub fn cround(x: f64) -> f64 {
    if x >= 0.0 {
        (x + 0.5).floor()
    } else {
        -((-x + 0.5).floor())
    }
}

pub fn bits_of_f64(d: f64) -> u64 {
    d.to_bits()
}

pub fn from_bits(b: u64) -> f64 {
    f64::from_bits(b)
}

pub fn bits_of_f32(f: f32) -> u32 {
    f.to_bits()
}

// ------------------------------------------------------------------------------------ CRT float math

struct CrtTables {
    inv_c: [f64; 257],
    ln_c: [f64; 257],
    exp2: [f64; 64],
}

fn crt() -> &'static CrtTables {
    static TABLES: OnceLock<CrtTables> = OnceLock::new();
    TABLES.get_or_init(|| {
        let mut t = CrtTables { inv_c: [0.0; 257], ln_c: [0.0; 257], exp2: [0.0; 64] };
        for j in 0..257 {
            t.inv_c[j] = 1.0 / (0.5 + j as f64 / 512.0);
            t.ln_c[j] = (1.0 + j as f64 / 256.0).ln();
        }
        for i in 0..64 {
            t.exp2[i] = (i as f64 / 64.0).exp2();
        }
        t
    })
}

/// exp(t) of the powf / expf tails: table 2^(k/64), degree-3 polynomial, scaling by 2^(k>>6)
fn crt_exp_tail(t: f64) -> f64 {
    let k = (t * 92.33248261689366).round_ties_even() as i64;
    let r = t - k as f64 * 0.010830424696249145;
    let q = (r * r) * (0.16666666666666666 * r + 0.5) + r;
    let e = crt().exp2[(k & 63) as usize];
    ldexp(q * e + e, ((k - (k & 63)) / 64) as i32)
}

/// `std::ldexp` without the libm call: exact scaling by a power of two
fn ldexp(x: f64, e: i32) -> f64 {
    x * 2f64.powi(e)
}

pub fn powf_crt(x: f32, y: f32) -> f32 {
    let ay = y.to_bits() & 0x7fff_ffff;
    let ax = x.to_bits() & 0x7fff_ffff;
    let sx = x.to_bits();
    if ay == 0 {
        return 1.0;
    }
    if y == 1.0 {
        return x;
    }
    if ay >= 0x7f80_0000 || ax >= 0x7f80_0000 || sx >= 0x8000_0000 || ax == 0 {
        return ((x as f64).powf(y as f64)) as f32; // special values: never reached by the rack
    }
    let xd = x as f64;
    let yd = y as f64;
    let lg;
    if sx < 0x3f88_0000 && (xd - 1.0).abs() < 0.0625 {
        let u = xd - 1.0;
        let s = u / (u + 2.0);
        let v = s + s;
        let su = s * u;
        let v2 = v * v;
        let a = v2 * 0.012500000003771751 + 0.08333333333333179;
        let b = v2 * 0.0004348877777076146 + 0.0022321399879194482;
        let v3 = v * v2;
        let v7 = (v2 * v2) * v3;
        lg = u + ((v3 * a + v7 * b) - su);
    } else {
        let bx = xd.to_bits();
        let m = bx & 0xffff_ffff_ffff_f;
        let j = (m >> 44) + ((m >> 43) & 1);
        let e = ((bx >> 52) & 0x7ff) as i32 - 0x3ff;
        let f = from_bits(m | 0x3fe0_0000_0000_0000);
        let c = from_bits((j | 0x3fe00) << 44);
        let r = (c - f) * crt().inv_c[j as usize];
        let p = (r * r) * (0.3333333333333333 * r + 0.5) + r;
        lg = (e as f64 * 0.6931471805599453 + crt().ln_c[j as usize]) - p;
    }
    let t = yd * lg;
    if t > 88.72283935546875 {
        return f32::INFINITY;
    }
    if !(t > -103.2789306640625) {
        return 0.0; // underflow path (not decoded in detail)
    }
    crt_exp_tail(t) as f32
}

pub fn expf_crt(x: f32) -> f32 {
    let xd = x as f64;
    let t = xd * 92.33248261689366;
    if !xd.is_finite() || t >= 8192.0 || t < -9600.0 {
        return xd.exp() as f32; // overflow / underflow handlers: not emulated
    }
    let k = t.round_ties_even() as i64;
    let r = xd - k as f64 * 0.010830424696249145;
    let q = (r * r) * (r * 0.16666666666666666 + 0.5) + r;
    let e = crt().exp2[(k & 63) as usize];
    ((q * e + e) * ldexp(1.0, ((k - (k & 63)) / 64) as i32)) as f32
}

fn sin_poly(r: f64) -> f64 {
    let x2 = r * r;
    let x4 = x2 * x2;
    let p = (2.7557319223985893e-06 * x2 + -0.0001984126984126984) * x4 + (0.008333333333333333 * x2 + -0.16666666666666666);
    r + p * (r * x2)
}

fn cos_poly(r: f64) -> f64 {
    let x2 = r * r;
    let x4 = x2 * x2;
    let p = ((-2.755731922398589e-07 * x2 + 2.4801587301587298e-05) * x4 + (-0.0013888888888888887 * x2 + 0.041666666666666664)) * x4;
    (-0.5 * x2 + 1.0) + p
}

/// |x| → quadrant n, reduced r and the exponent of the first r (Cody-Waite in up to two steps)
fn reduce_quadrant(ax: f64) -> (i32, f64, i32) {
    let n = (ax * 0.6366197723675814 + 0.5) as i32;
    let nd = n as f64;
    let mut head = ax - nd * 1.5707963267341256;
    let mut r = head - nd * 6.077100506506192e-11;
    let ex = (ax.to_bits() >> 52) as i32;
    let er = ((r.to_bits() << 1) >> 53) as i32;
    if ex - er > 15 {
        let t = head;
        let p2 = nd * 6.077100506303966e-11;
        head -= p2;
        let tail = nd * 2.0222662487959506e-21 - ((t - head) - p2);
        r = head - tail;
    }
    (n, r, er)
}

pub fn sinf_crt(x: f32) -> f32 {
    let xd = x as f64;
    let ax = xd.abs();
    if !xd.is_finite() || ax >= 16000000.0 {
        return xd.sin() as f32; // large-argument path: not emulated
    }
    if ax <= 0.7853981633974483 {
        if ax < 0.0078125 {
            if ax < 0.0001220703125 {
                return x;
            }
            return (xd - ((xd * xd) * xd) * 0.16666666666666666) as f32;
        }
        return sin_poly(xd) as f32;
    }
    let neg = if xd < 0.0 { 1 } else { 0 };
    let (n, r, er) = reduce_quadrant(ax);
    let mut v;
    if er >= 0x3f2 {
        v = if (n & 1) != 0 { cos_poly(r) } else { sin_poly(r) };
    } else if er > 0x3de {
        v = if (n & 1) != 0 { 1.0 - (r * r) * 0.5 } else { r - (0.16666666666666666 * r) * (r * r) };
    } else {
        v = if (n & 1) != 0 { 1.0 } else { r };
    }
    let h = (n >> 1) & 1;
    if (((h & neg) | ((h ^ 1) & (neg ^ 1))) & 1) == 0 {
        v = 0.0 - v;
    }
    v as f32
}

pub fn cosf_crt(x: f32) -> f32 {
    let xd = x as f64;
    let ax = xd.abs();
    if !xd.is_finite() || ax >= 500000.0 {
        return xd.cos() as f32; // large-argument path: not emulated
    }
    if ax <= 0.7853981633974483 {
        return cos_poly(xd) as f32;
    }
    let (n, r, er) = reduce_quadrant(ax);
    let mut v;
    if er >= 0x3f2 {
        v = if (n & 1) != 0 { sin_poly(r) } else { cos_poly(r) };
    } else if er > 0x3de {
        v = if (n & 1) != 0 { r - (0.16666666666666666 * r) * (r * r) } else { 1.0 - (r * r) * 0.5 };
    } else {
        v = if (n & 1) != 0 { r } else { 1.0 };
    }
    if ((n + 1) & 2) != 0 {
        v = 0.0 - v;
    }
    v as f32
}

pub fn tanf_crt(x: f32) -> f32 {
    let xd = x as f64;
    let ax = xd.abs();
    if !xd.is_finite() || ax > 0.7853981633974483 {
        return xd.tan() as f32; // reduction path: not emulated
    }
    if ax < 7.450580596923828e-09 {
        return x;
    }
    if ax < 0.0001220703125 {
        return (((xd * xd) * xd) * 0.3333333333333333 + xd) as f32;
    }
    let x2 = xd * xd;
    let num = -0.017203248047148168 * x2 + 0.3852960712639954;
    let den = (0.01844239256901656 * x2 + -0.5139650547885454) * x2 + 1.1558882143468838;
    (xd + (x2 * xd) * (num / den)) as f32
}

/// float sine of the DLL's packed kernel (SSE path)
pub fn sin_k(x: f32) -> f32 {
    let a = x.abs();
    let t = a * 0.31830987334251404 + 12582912.0;
    let n = t - 12582912.0;
    let odd = (t.to_bits() & 1) != 0;
    let mut r = a - 3.140625 * n;
    r -= 0.0009675025939941406 * n;
    r -= 1.5099067240953445e-07 * n;
    r -= 5.126688136514179e-12 * n;
    let r2 = r * r;
    if odd {
        r = -r;
    }
    let mut p = 2.605780537123792e-06 * r2 + -0.00019809602235909551;
    p = p * r2 + 0.008333062753081322;
    p = p * r2 + -0.16666659712791443;
    let y = r + (r2 * p) * r;
    if x < 0.0 {
        -y
    } else {
        y
    }
}

pub fn sin_cos_k(w: f32) -> (f32, f32) {
    let a = w.abs();
    if a < 0.0001220703125 {
        return (w, 1.0 - (a * a) * 0.5);
    }
    (sin_k(w), sin_k(a + 1.5707963705062866))
}

/// The CRT float routines a structure uses (the plain SSE2 re-creations here).
pub trait Crt {
    fn powf(x: f32, y: f32) -> f32;
    fn sinf(x: f32) -> f32;
    fn cosf(x: f32) -> f32;
    fn sincosf(x: f32) -> (f32, f32);
    fn expf(x: f32) -> f32;
    fn tanf(x: f32) -> f32;
}

pub struct PlainCrt;

impl Crt for PlainCrt {
    fn powf(x: f32, y: f32) -> f32 {
        powf_crt(x, y)
    }
    fn sinf(x: f32) -> f32 {
        sinf_crt(x)
    }
    fn cosf(x: f32) -> f32 {
        cosf_crt(x)
    }
    fn sincosf(x: f32) -> (f32, f32) {
        sin_cos_k(x)
    }
    fn expf(x: f32) -> f32 {
        expf_crt(x)
    }
    fn tanf(x: f32) -> f32 {
        tanf_crt(x)
    }
}

// ---------------------------------------------------------------------------------------------- tape line

/// CTapeDelay: samples stored with a position stamp in [0, 1) in two halves ("worms"); the read
/// head interpolates the previous cycle; a triangle-shaped LFO bends the speed.
#[derive(Default)]
pub struct Worm {
    pub v: Vec<f32>,
    pub t: Vec<f64>,
    pub count: i32,
    pub ridx: i32,
}

#[derive(Default)]
pub struct Tape {
    n: i32,
    pub worms: [Worm; 2],
    w: usize,
    r: usize,
    phase0: f64,
    minrate: f64,
    rate_t: f64,
    rate_s: f64,
    inc: f64,
    pos: f64,
    lph: f64,
    gain_t: f32,
    gain_s: f32,
    fb: f32,
    depth: f32,
}

impl Tape {
    pub fn new() -> Self {
        Self {
            n: 4,
            worms: Default::default(),
            w: 0,
            r: 1,
            phase0: 0.0,
            minrate: 0.25,
            rate_t: 0.0,
            rate_s: 0.0,
            inc: 0.0,
            pos: 0.0,
            lph: 0.0,
            gain_t: 1.0,
            gain_s: 0.0,
            fb: 0.0,
            depth: 0.0,
        }
    }

    pub fn reserve(&mut self, max_size: i32) {
        for wm in &mut self.worms {
            wm.v = vec![0.0; max_size as usize + 0x100];
            wm.t = vec![0.0; max_size as usize + 0x100];
        }
    }

    /// the constructor defaults, on reserved storage
    pub fn init(&mut self, size: i32, ph0: f64) {
        self.n = size.max(4);
        if self.n + 0x100 > self.worms[0].v.len() as i32 {
            self.n = self.worms[0].v.len() as i32 - 0x100; // never with storage reserved for this rate
        }
        self.w = 0;
        self.r = 1;
        self.phase0 = ph0;
        self.minrate = 1.0 / self.n as f64;
        self.set_time(0.5);
        self.gain_t = 1.0;
        self.fb = 0.0;
        self.inc = 0.0;
        self.depth = 0.0;
        self.reset();
    }

    pub fn set_time(&mut self, mut d: f64) {
        if d >= 0.99 {
            d = 0.99;
        }
        if d <= 0.0 {
            d = 0.0;
        }
        let mut m = 1.0 / self.n as f64;
        m += m;
        self.rate_t = 1.0 / ((d * (1.0 - m) + m) * self.n as f64);
    }

    pub fn set_gain(&mut self, g: f64) {
        self.gain_t = g as f32;
    }

    pub fn set_fb(&mut self, g: f64) {
        self.fb = g as f32;
    }

    pub fn set_inc(&mut self, mut rr: f64, fs: f64) {
        if rr <= 0.0 {
            rr = 0.0;
        }
        self.inc = rr / fs;
    }

    pub fn set_depth(&mut self, mut x: f64) {
        if x >= 1.0 {
            x = 1.0;
        }
        if x <= 0.0 {
            x = 0.0;
        }
        self.depth = x as f32;
    }

    pub fn reset(&mut self) {
        self.pos = self.phase0;
        self.rate_s = self.rate_t;
        self.gain_s = 0.0;
        self.lph = 0.0;
        for wm in &mut self.worms {
            let n = self.n as usize + 0x100;
            wm.v[..n].fill(0.0);
            wm.t[..n].fill(0.0);
            wm.count = 0;
            wm.ridx = 0;
        }
    }

    pub fn tick(&mut self, mut x: f32) -> f32 {
        if x < TINY9 && x > -TINY9 {
            x = 0.0;
        }
        let ph = self.lph;
        let tr = if ph >= 0.5 { 1.0 - (((ph - 0.5) + ph) - 0.5) } else { ph + ph };
        let nph = ph + self.inc;
        self.lph = nph;
        let mut m = ((3.0 - (tr + tr)) * tr) * (self.depth as f64 * tr) + 1.0;
        if !(m > 1.0) {
            m = 1.0;
        }
        if nph >= 1.0 {
            self.lph = nph - i32_(nph) as f64;
        }
        let r = self.r;
        let mut out = 0.0f32;
        if self.worms[r].count != 0 {
            loop {
                let i = self.worms[r].ridx;
                if i >= self.worms[r].count + 1 {
                    break;
                }
                let ti = self.worms[r].t[(10 + i) as usize];
                if self.pos > ti {
                    self.worms[r].ridx = i + 1;
                    continue;
                }
                let t0 = self.worms[r].t[(9 + i) as usize] as f32;
                let t1 = ti as f32;
                let mut fr = 0.0;
                if t0 < t1 {
                    fr = (self.pos - t0 as f64) / (t1 - t0) as f64;
                }
                let v0 = self.worms[r].v[(9 + i) as usize];
                out = tiny0(((self.worms[r].v[(10 + i) as usize] - v0) as f64 * fr + v0 as f64) as f32);
                break;
            }
        }
        let mut rt = m * self.rate_s;
        if !(rt < 0.2) {
            rt = 0.2;
        }
        let wv = out * self.fb + x;
        let ret = out * self.gain_s;
        if !(rt > self.minrate) {
            rt = self.minrate;
        }
        self.pos = rt + self.pos;
        if self.pos >= 1.0 {
            let (r, w) = (self.r, self.w);
            let c = self.worms[r].count as usize;
            for k in [7usize, 8, 9] {
                let v = self.worms[r].v[k + c];
                let t = self.worms[r].t[k + c] - 1.0;
                self.worms[w].v[k] = v;
                self.worms[w].t[k] = t;
            }
            let wc = self.worms[w].count as usize;
            self.worms[w].v[10 + wc] = wv;
            self.worms[w].t[10 + wc] = self.pos;
            self.worms[w].ridx = 0;
            std::mem::swap(&mut self.w, &mut self.r);
            self.pos -= 1.0;
            self.worms[self.w].count = 0;
        }
        let w = self.w;
        let wc = self.worms[w].count as usize;
        if 10 + wc < self.worms[w].v.len() {
            self.worms[w].v[10 + wc] = wv;
            self.worms[w].t[10 + wc] = self.pos;
            self.worms[w].count += 1;
        }
        self.gain_s = tiny0(((self.gain_t - self.gain_s) as f64 * 0.01 + self.gain_s as f64) as f32);
        self.rate_s = (self.rate_t - self.rate_s) * 0.005 + self.rate_s;
        ret
    }
}

// -------------------------------------------------------------------------------------------------- EQ band

/// cookbook design with a dirty flag; band 0 low shelf, 1–6 peaking, 7 high shelf
pub struct EqBandT<C: Crt> {
    pub fs: f32,
    pub gain: f32,
    pub freq: f32,
    pub bw: f32,
    pub dirty: bool,
    pub type_: i32,
    pub c: [f32; 5],
    pub x1: f32,
    pub x2: f32,
    pub y1: f32,
    pub y2: f32,
    _crt: std::marker::PhantomData<C>,
}

impl<C: Crt> EqBandT<C> {
    pub fn new() -> Self {
        Self {
            fs: 44100.0,
            gain: 0.0,
            freq: 1000.0,
            bw: 1.0,
            dirty: true,
            type_: 1,
            c: [0.0; 5],
            x1: 0.0,
            x2: 0.0,
            y1: 0.0,
            y2: 0.0,
            _crt: std::marker::PhantomData,
        }
    }

    pub fn init(&mut self, f: f32, t: i32) {
        self.freq = f;
        self.type_ = t;
        self.fs = 44100.0;
        self.gain = 0.0;
        self.bw = 1.0;
        self.dirty = true;
        self.design(44100.0);
        self.clear();
    }

    pub fn clear(&mut self) {
        self.x1 = 0.0;
        self.x2 = 0.0;
        self.y1 = 0.0;
        self.y2 = 0.0;
    }

    pub fn set_gain(&mut self, gn: f32) {
        if gn != self.gain {
            self.dirty = true;
        }
        self.gain = gn;
    }

    pub fn set_freq(&mut self, f: f32) {
        if f != self.freq {
            self.dirty = true;
        }
        self.freq = f;
    }

    pub fn set_bandwidth(&mut self, b: f32) {
        if b != self.bw {
            self.dirty = true;
        }
        self.bw = b;
    }

    pub fn design(&mut self, nfs: f32) {
        if nfs != self.fs {
            self.dirty = true;
        }
        self.fs = nfs;
        if !self.dirty {
            return;
        }
        self.dirty = false;
        let a = C::powf(10.0, self.gain * 0.05000000074505806);
        let num = self.freq as f64 * 6.2831849999999996;
        let mut w = if self.fs as f64 != 0.0 { (num / self.fs as f64) as f32 } else { f32::INFINITY };
        if w >= 3.0 {
            w = 3.0;
        }
        if w <= 0.0 {
            w = 0.0;
        }
        let sn = C::sinf(w);
        let sh = (self.bw as f64 * 0.34657359999999998 * w as f64 / sn as f64).sinh();
        let al2 = (sh + sh) as f32;
        let beta = a.sqrt() * al2;
        let alpha = (sn * al2) * 0.5;
        let one = 1.0f32;
        let (b0, b1, b2, a0, a1, a2);
        if self.type_ == 0 {
            let cs = C::cosf(w);
            let k = sn * beta;
            let am1 = a - one;
            let ap1 = a + one;
            let t = am1 * cs;
            let u = ap1 - t;
            let v = t + ap1;
            let c2 = ap1 * cs;
            a0 = k + v;
            b2 = (u - k) * a;
            b0 = (u + k) * a;
            a1 = am1 * -2.0 - (c2 + c2);
            b1 = (a + a) * (am1 - c2);
            a2 = v - k;
        } else if self.type_ == 2 {
            let cs = C::cosf(w);
            let k = sn * beta;
            let am1 = a - one;
            let ap1 = a + one;
            let t = am1 * cs;
            let c2 = ap1 * cs;
            let p = t + ap1;
            let q = ap1 - t;
            a0 = q + k;
            b0 = (k + p) * a;
            let d = am1 - c2;
            b2 = (p - k) * a;
            a1 = d + d;
            b1 = ((c2 + am1) * a) * -2.0;
            a2 = q - k;
        } else {
            let aa = alpha * a;
            let ad = alpha / a;
            b0 = aa + one;
            a0 = ad + one;
            let cc = C::cosf(w) * -2.0;
            a1 = cc;
            b1 = cc;
            a2 = one - ad;
            b2 = one - aa;
        }
        let inv = one / a0;
        self.c[0] = tiny0(inv * b0);
        self.c[1] = tiny0(inv * b1);
        self.c[2] = tiny0(inv * b2);
        self.c[3] = tiny0(inv * a1);
        self.c[4] = tiny0(inv * a2);
    }

    pub fn tick(&mut self, x: f32) -> f32 {
        let x = tiny0(x);
        let mut y = (((self.x1 * self.c[1] + x * self.c[0]) + self.c[2] * self.x2) - self.y1 * self.c[3]) - self.c[4] * self.y2;
        y = tiny0(y);
        self.x2 = self.x1;
        self.y2 = self.y1;
        self.x1 = x;
        self.y1 = y;
        y
    }
}

impl<C: Crt> Default for EqBandT<C> {
    fn default() -> Self {
        Self::new()
    }
}

// ---------------------------------------------------------------------------------------------- low-pass biquad

/// the lo-fi effect's low-pass biquad (design skipped when unchanged)
pub struct LpBiquadT<C: Crt> {
    pub f: f32,
    pub q: f32,
    pub fs: f32,
    pub a: f32,
    pub b1: f32,
    pub b2: f32,
    pub x2: f32,
    pub x1: f32,
    pub y2: f32,
    pub y1: f32,
    _crt: std::marker::PhantomData<C>,
}

impl<C: Crt> LpBiquadT<C> {
    pub fn new() -> Self {
        let mut s = Self {
            f: 0.0,
            q: 0.0,
            fs: 0.0,
            a: 0.0,
            b1: 0.0,
            b2: 0.0,
            x2: 0.0,
            x1: 0.0,
            y2: 0.0,
            y1: 0.0,
            _crt: std::marker::PhantomData,
        };
        s.design(100.0, 1.0, 44100.0);
        s.clear();
        s
    }

    pub fn clear(&mut self) {
        self.x2 = 0.0;
        self.x1 = 0.0;
        self.y2 = 0.0;
        self.y1 = 0.0;
    }

    pub fn design(&mut self, nf: f32, nq: f32, nfs: f32) {
        if nf == self.f && nq == self.q && nfs == self.fs {
            return;
        }
        self.f = nf;
        self.q = nq;
        self.fs = nfs;
        let w = (self.f as f64 * 6.2831853071795862 / self.fs as f64) as f32;
        let (s, c) = C::sincosf(w);
        let inv = 1.0 / (s + self.q);
        let den = s / self.q + 2.0;
        let na = (1.0 - c) / den;
        let nb1 = (c * inv) * (self.q * -2.0);
        let nb2 = (self.q - s) * inv;
        self.a = tiny0(na);
        self.b1 = tiny0(nb1);
        self.b2 = tiny0(nb2);
    }

    pub fn tick(&mut self, x: f32) -> f32 {
        let x = tiny0(x);
        let mut y = ((((self.x1 + self.x1) + x) + self.x2) * self.a - self.y1 * self.b1) - self.b2 * self.y2;
        y = tiny0(y);
        self.x2 = self.x1;
        self.y2 = self.y1;
        self.x1 = x;
        self.y1 = y;
        y
    }
}

impl<C: Crt> Default for LpBiquadT<C> {
    fn default() -> Self {
        Self::new()
    }
}

// ---------------------------------------------------------------------------------------------------- reverb

/// the plate of GMS's reverb slot with its early-reflection tap active, processing in place
pub struct ReverbT<C: Crt> {
    pub all_taps: bool,
    er_tap_l: [i32; 8],
    er_tap_r: [i32; 8],
    er_tap_gain_l: [f32; 8],
    er_tap_gain_r: [f32; 8],
    fs: f32,
    pi: [i32; 18],
    buf: [Vec<f32>; 12],
    pre: Vec<f32>,
    er: Vec<f32>,
    len: [i32; 12],
    pos: [i32; 12],
    prepos: i32,
    prelen: i32,
    lastsize: i32,
    er_size: i32,
    er_pos: i32,
    er_tl: i32,
    er_tr: i32,
    taps: [i32; 14],
    dirty: bool,
    lp: f32,
    hpx: f32,
    hpy: f32,
    dl0: f32,
    dl1: f32,
    dr0: f32,
    dr1: f32,
    tl: f32,
    tr: f32,
    lev: f32,
    gin: f32,
    hpk: f32,
    lpk: f32,
    ap1: f32,
    ap2: f32,
    tap1: f32,
    tap2: f32,
    decay: f32,
    shelf: f32,
    shk: f32,
    damp: f32,
    dry: f32,
    er_lev: f32,
    tank: f32,
    er_gl: f32,
    er_gr: f32,
    _crt: std::marker::PhantomData<C>,
}

impl<C: Crt> ReverbT<C> {
    const QA: [[f64; 2]; 18] = [
        [421.0, -360.5],
        [2981.0, 19.5],
        [216.0, 5.5],
        [250.0, 0.5],
        [99.0, 1.5],
        [100.0, 0.5],
        [28.0, 2.5],
        [1975.0, 25.5],
        [199.0, 1.5],
        [216.0, 5.5],
        [421.0, -360.5],
        [421.0, -360.5],
        [421.0, -360.5],
        [200.0, 0.5],
        [1.0, 0.5],
        [1.0, 0.5],
        [1.0, 0.5],
        [1.0, 0.5],
    ];
    const LINES: [i32; 12] = [142, 107, 379, 277, 672, 4453, 1800, 3720, 908, 4217, 2656, 3163];
    const TAPS0: [i32; 14] = [266, 2974, 1913, 2496, 1690, 187, 1566, 353, 3627, 1728, 3173, 1811, 335, 621];
    const ER_TAP_L: i32 = 1102;
    const ER_TAP_R: i32 = 837;
    const ER_TAB_L: [i32; 8] = [1102, 2904, 3784, 4873, 5878, 7470, 9062, 9263];
    const ER_TAB_R: [i32; 8] = [837, 1423, 2865, 3938, 5278, 5978, 7532, 9263];
    const TINY: f32 = 1e-30;

    pub fn new() -> Self {
        Self {
            all_taps: false,
            er_tap_l: [0; 8],
            er_tap_r: [0; 8],
            er_tap_gain_l: [0.0; 8],
            er_tap_gain_r: [0.0; 8],
            fs: 44100.0,
            pi: [0; 18],
            buf: Default::default(),
            pre: Vec::new(),
            er: Vec::new(),
            len: [0; 12],
            pos: [0; 12],
            prepos: 0,
            prelen: 1,
            lastsize: 0,
            er_size: 2,
            er_pos: 0,
            er_tl: 0,
            er_tr: 0,
            taps: [0; 14],
            dirty: true,
            lp: 0.0,
            hpx: 0.0,
            hpy: 0.0,
            dl0: 0.0,
            dl1: 0.0,
            dr0: 0.0,
            dr1: 0.0,
            tl: 0.0,
            tr: 0.0,
            lev: -1000.0,
            gin: 0.0,
            hpk: 0.0,
            lpk: 1.0,
            ap1: 0.0,
            ap2: 0.0,
            tap1: 0.0,
            tap2: 0.0,
            decay: 0.0,
            shelf: 0.0,
            shk: 0.0,
            damp: 1.0,
            dry: 0.0,
            er_lev: 0.0,
            tank: 0.0,
            er_gl: 0.0,
            er_gr: 0.0,
            _crt: std::marker::PhantomData,
        }
    }

    fn floor_i(x: f32) -> i32 {
        let mut i = x as i32;
        if i as f64 != x as f64 && x < 0.0 {
            i -= 1;
        }
        i
    }

    fn cdiv(a: i64, b: i64) -> i32 {
        (a / b) as i32
    }

    fn db(i: i32) -> f32 {
        if i <= -361 {
            return 0.0;
        }
        C::powf(10.0, i as f32 * 0.004999999888241291)
    }

    pub fn construct(&mut self) {
        const PRESET: [f32; 18] = [
            0.8574821949005127,
            0.018785642459988594,
            0.16203702986240387,
            0.0,
            0.49494948983192444,
            1.0,
            0.2857142984867096,
            0.2405063360929489,
            0.07035175710916519,
            0.16203702986240387,
            0.8574821949005127,
            0.7743467688560486,
            0.5724465847015381,
            0.5,
            0.0,
            0.0,
            0.0,
            0.0,
        ];
        self.lastsize = 0;
        self.set_rate(44100.0);
        for i in 0..18 {
            self.setp(i, PRESET[i]);
        }
        self.reset();
    }

    pub fn set_rate(&mut self, rate: f32) {
        self.fs = rate;
        let fsi = self.fs as i32;
        for k in 0..12 {
            let n = Self::cdiv(fsi as i64 * Self::LINES[k] as i64, 20000);
            let size = n.max(1) as usize;
            self.buf[k] = vec![Self::TINY; size];
            self.len[k] = n.max(1);
            self.pos[k] = 0;
        }
        self.prelen = Self::cdiv(fsi as i64 * 250, 1000);
        self.pre = vec![Self::TINY; self.prelen.max(1) as usize];
        self.prelen = self.prelen.max(1);
        self.prepos = 0;
        let mut u = (fsi as f64 * 0.31632653061224492) as u32;
        let mut bits_n = 0;
        while u != 0 {
            bits_n += 1;
            u >>= 1;
        }
        self.er_size = 1 << (bits_n + 1);
        self.er = vec![Self::TINY; self.er_size as usize];
        self.er_pos = 0;
        for t in 0..14 {
            self.taps[t] = Self::cdiv(fsi as i64 * Self::TAPS0[t] as i64, 20000);
        }
    }

    pub fn setp(&mut self, i: usize, v: f32) {
        let b = Self::QA[i][1] as f32;
        let x = if b >= 0.0 { v * Self::QA[i][0] as f32 + b } else { v * Self::QA[i][0] as f32 - (-b) };
        self.pi[i] = Self::floor_i(x);
        self.dirty = true;
    }

    pub fn reset(&mut self) {
        for b in &mut self.buf {
            b.fill(Self::TINY);
        }
        self.pre.fill(Self::TINY);
        self.er.fill(Self::TINY);
        self.lp = 0.0;
        self.hpx = 0.0;
        self.hpy = 0.0;
        self.dl0 = 0.0;
        self.dl1 = 0.0;
        self.dr0 = 0.0;
        self.dr1 = 0.0;
        self.tl = 0.0;
        self.tr = 0.0;
        self.lev = -1000.0;
    }

    fn one_pole(&self, p: i32) -> f32 {
        if (p as f32) < 221.0 {
            let c = C::cosf((p as f32 * 628.3185424804688) / self.fs);
            let t = 2.0 - c;
            let s = ((t * t) - 1.0).sqrt();
            return 1.0 - (t - s);
        }
        1.0
    }

    fn recalc(&mut self) {
        let fsi = self.fs as i32;
        let p = self.pi;
        let one = 1.0f32;
        self.gin = if p[14] == 0 { Self::db(p[0]) } else { 0.0 };
        if p[1] as f32 > 19.0 {
            let x = (self.fs * 0.5).min(p[1] as f32) * 3.1415927410125732 / self.fs;
            let e = C::tanf(x);
            self.hpk = (e - one) / (e + one);
        } else {
            self.hpk = 0.0;
        }
        self.lpk = self.one_pole(p[2]);
        self.prelen = Self::cdiv(fsi as i64 * p[3] as i64, 1000).max(1);
        self.prelen = self.prelen.min(self.pre.len() as i32);
        self.prepos %= self.prelen;
        let base = Self::cdiv((p[4] + 15) as i64 * fsi as i64, 115);
        for k in 0..12 {
            self.len[k] = Self::cdiv(base as i64 * Self::LINES[k] as i64, 20000).max(1);
            self.len[k] = self.len[k].min(self.buf[k].len() as i32);
            self.pos[k] %= self.len[k];
        }
        for t in 0..14 {
            self.taps[t] = Self::cdiv(base as i64 * Self::TAPS0[t] as i64, 20000);
        }
        let sc = Self::cdiv((p[4] + 3) as i64 * fsi as i64, 103) as f32;
        self.er_tl = ((Self::ER_TAP_L as f32 * 3.4013603e-05) * sc) as i32;
        self.er_tr = ((Self::ER_TAP_R as f32 * 3.4013603e-05) * sc) as i32;
        let m = if self.er_tl < self.er_tr { self.er_tl as f32 } else { self.er_tr as f32 };
        self.er_gl = (m * 0.5) / self.er_tl as f32;
        if self.all_taps {
            for k in 0..8 {
                self.er_tap_l[k] = ((Self::ER_TAB_L[k] as f32 * 3.4013603e-05) * sc) as i32;
                self.er_tap_r[k] = ((Self::ER_TAB_R[k] as f32 * 3.4013603e-05) * sc) as i32;
                self.er_tap_gain_l[k] = (m * 0.5) / self.er_tap_l[k] as f32;
                self.er_tap_gain_r[k] = (m * 0.36000001430511475) / self.er_tap_r[k] as f32;
            }
        }
        self.er_gr = (m * 0.36000001430511475) / self.er_tr as f32;
        if p[4] != self.lastsize {
            self.lastsize = p[4];
            for k in 0..12 {
                let l = self.len[k] as usize;
                self.buf[k][..l].fill(0.0);
            }
            self.er.fill(0.0);
        }
        let diff = p[5] as f32 * 0.01;
        let inv = one / self.fs;
        if diff != 0.0 {
            self.ap1 = C::expf(((self.len[0] + self.len[1]) as f32 * (-49.34111022949219 / diff)) * inv);
            self.ap2 = C::expf(((-31.398887634277344 / diff) * (self.len[2] + self.len[3]) as f32) * inv);
            let mut x = (((self.len[4] + self.len[8]) as f32 * -3.4538776874542236) / self.fs) * (2.857142925262451 / diff);
            self.tap1 = C::expf(x);
            x = ((-3.4538776874542236 / self.fs) * (self.len[6] + self.len[10]) as f32) * (1.9607843160629272 / diff);
            self.tap2 = C::expf(x);
        } else {
            self.ap1 = 0.0;
            self.ap2 = 0.0;
            self.tap1 = 0.0;
            self.tap2 = 0.0;
        }
        let tsum = ((self.len[9] + self.len[7] + self.len[5] + self.len[11]) as f32 / self.fs) * -6.907755374908447;
        let t60 = p[8] as f32 * 0.10000000149011612;
        self.decay = C::powf(C::expf(tsum / t60), 0.25);
        let mut rr = C::powf(C::expf((10.0 / (p[6] as f32 * t60)) * tsum), 0.25);
        rr /= self.decay;
        self.shelf = (rr - one) * 0.5;
        let rm = rr.min(one);
        let e = C::tanf((p[7] as f32 * 3.1415927410125732) / self.fs);
        self.shk = (e - rm) / (rm + e);
        self.damp = self.one_pole(p[9]);
        self.dry = if p[15] == 0 { Self::db(p[10]) } else { 0.0 };
        self.er_lev = if p[16] == 0 { Self::db(p[11]) * 0.5 } else { 0.0 };
        self.tank = if p[17] == 0 { Self::db(p[12]) * 0.30000001192092896 } else { 0.0 };
        self.dirty = false;
    }

    fn ap(&mut self, k: usize, x: f32, c1: f32, c2: f32) -> f32 {
        let i = self.pos[k];
        let t = self.buf[k][i as usize] - (c1 * x);
        self.buf[k][i as usize] = (c2 * t) + x;
        self.pos[k] = if i > 0 { i - 1 } else { self.len[k] - 1 };
        t
    }

    fn wrap(i: i32, n: i32) -> i32 {
        if i >= n {
            i - n
        } else {
            i
        }
    }

    pub fn process(&mut self, out_l: &mut [f32], out_r: &mut [f32], n: usize) {
        if self.dirty {
            self.recalc();
        }
        let d = self.decay;
        let one = 1.0f32;
        let half = 0.5f32;
        let dd = one - d;
        let g41 = (dd * 0.6000000238418579) + d;
        let g42 = (dd * 0.25) + d;
        let g43 = (dd * 0.699999988079071) + d;
        let g56 = (dd * 0.20000000298023224) + d;
        let g44 = (dd * half) + d;
        let width = self.pi[13] as f32 * 0.009999999776482582;
        let erm = self.er_size - 1;
        for s in 0..n {
            let xl = self.gin * out_l[s];
            let xr = self.gin * out_r[s];
            let m = ((xr + xl) * half) + Self::TINY;
            let mut l = ((m - self.lp) * self.lpk) + self.lp;
            self.lp = l;
            let h = ((l - self.hpx) * self.hpk) + self.hpy;
            self.hpy = l;
            self.hpx = h;
            if self.hpk != 0.0 {
                l = ((l - h) * half) + Self::TINY;
            }
            let mut erl = 0.0f32;
            let mut err = 0.0f32;
            if self.er_lev != 0.0 {
                if self.all_taps {
                    let e = |r: &Self, tap: i32| r.er[((tap + r.er_pos) & erm) as usize];
                    erl = e(self, self.er_tap_l[0]) * self.er_tap_gain_l[0];
                    erl += e(self, self.er_tap_l[1]) * self.er_tap_gain_l[1];
                    erl -= e(self, self.er_tap_l[2]) * self.er_tap_gain_l[2];
                    erl += e(self, self.er_tap_l[3]) * self.er_tap_gain_l[3];
                    erl += e(self, self.er_tap_l[4]) * self.er_tap_gain_l[4];
                    erl += e(self, self.er_tap_l[5]) * self.er_tap_gain_l[5];
                    erl += e(self, self.er_tap_l[6]) * self.er_tap_gain_l[6];
                    err = e(self, self.er_tap_r[0]) * self.er_tap_gain_r[0] - e(self, self.er_tap_r[1]) * self.er_tap_gain_r[1];
                    err += e(self, self.er_tap_r[2]) * self.er_tap_gain_r[2];
                    err += e(self, self.er_tap_r[3]) * self.er_tap_gain_r[3];
                    err -= e(self, self.er_tap_r[4]) * self.er_tap_gain_r[4];
                    err += e(self, self.er_tap_r[5]) * self.er_tap_gain_r[5];
                    err += e(self, self.er_tap_r[6]) * self.er_tap_gain_r[6];
                    err -= e(self, self.er_tap_r[7]) * self.er_tap_gain_r[7];
                } else {
                    erl = self.er[((self.er_tl + self.er_pos) & erm) as usize] * self.er_gl;
                    err = self.er[((self.er_tr + self.er_pos) & erm) as usize] * self.er_gr;
                }
            }
            let mut t = self.ap(0, l, self.ap1, self.ap1);
            let mut u = self.ap(1, t, self.ap2, self.ap1);
            self.er[self.er_pos as usize] = t;
            self.er_pos = if self.er_pos > 0 { self.er_pos - 1 } else { erm };
            t = self.ap(2, u, self.ap1, self.ap1);
            u = self.ap(3, t, self.ap2, self.ap1);
            let pv = self.pre[self.prepos as usize];
            self.pre[self.prepos as usize] = u;
            self.prepos = if self.prepos > 0 { self.prepos - 1 } else { self.prelen - 1 };
            let tin = pv + 9.99999968e-21;
            let mut v = self.buf[11][self.pos[11] as usize] * d;
            let mut s2 = ((v - self.dl1) * self.shk) + self.dl0;
            self.dl0 = v;
            self.dl1 = s2;
            let mut w = (((((s2 + v) * self.shelf) + v) + tin) - self.tl) * self.damp;
            w += self.tl;
            self.tl = w;
            u = self.ap(4, w, self.tap1, self.tap1);
            let mut i = self.pos[5];
            let mut o = self.buf[5][i as usize];
            self.buf[5][i as usize] = u;
            self.pos[5] = if i > 0 { i - 1 } else { self.len[5] - 1 };
            o *= d;
            u = self.ap(6, o, self.tap2, self.tap2);
            i = self.pos[7];
            self.buf[7][i as usize] = u;
            i = if i > 0 { i - 1 } else { self.len[7] - 1 };
            self.pos[7] = i;
            v = self.buf[7][i as usize] * d;
            s2 = ((v - self.dr1) * self.shk) + self.dr0;
            self.dr0 = v;
            self.dr1 = s2;
            w = (((((s2 + v) * self.shelf) + v) + tin) - self.tr) * self.damp;
            w += self.tr;
            self.tr = w;
            u = self.ap(8, w, self.tap1, self.tap1);
            i = self.pos[9];
            o = self.buf[9][i as usize];
            self.buf[9][i as usize] = u;
            self.pos[9] = if i > 0 { i - 1 } else { self.len[9] - 1 };
            o *= d;
            u = self.ap(10, o, self.tap2, self.tap2);
            i = self.pos[11];
            self.buf[11][i as usize] = u;
            self.pos[11] = if i > 0 { i - 1 } else { self.len[11] - 1 };
            let at = |r: &Self, line: usize, tap: i32| r.buf[line][Self::wrap(tap + r.pos[line], r.len[line]) as usize];
            let fa = at(self, 9, self.taps[0]);
            let fb = at(self, 9, self.taps[1]);
            let fc = at(self, 10, self.taps[2]);
            let fd = at(self, 11, self.taps[3]);
            let fe = at(self, 5, self.taps[4]);
            let ff = at(self, 6, self.taps[5]);
            let fg = at(self, 7, self.taps[6]);
            let f7 = at(self, 5, self.taps[8]);
            let f8 = at(self, 5, self.taps[7]);
            let f9 = at(self, 6, self.taps[9]);
            let f10 = at(self, 7, self.taps[10]);
            let f11 = at(self, 9, self.taps[11]);
            let f12 = at(self, 10, self.taps[12]);
            let f13 = at(self, 11, self.taps[13]);
            let mut tl = (((fa - (g42 * fb)) - (g43 * fc)) - (g56 * fd)) + (g41 * fe);
            tl = (tl + ff) + (g44 * fg);
            let mut tr = ((((g42 * f7) + f8) - (g43 * f9)) - (g56 * f10)) - (g41 * f11);
            tr = (tr + f12) + (g44 * f13);
            if self.lev < -99.0 {
                self.lev = self.tank;
            }
            self.lev = ((self.tank - self.lev) * 0.0010000000474974513) + self.lev;
            let a = (self.lev * tl) + (self.er_lev * erl);
            let b = (self.lev * tr) + (self.er_lev * err);
            let sm = b + a;
            let df = (a - b) * width;
            out_l[s] = (xl * self.dry) + (df + sm);
            out_r[s] = (xr * self.dry) + (sm - df);
        }
    }
}

impl<C: Crt> Default for ReverbT<C> {
    fn default() -> Self {
        Self::new()
    }
}

pub type LpBiquad = LpBiquadT<PlainCrt>;
pub type Reverb = ReverbT<PlainCrt>;
pub type EqBand = EqBandT<PlainCrt>;

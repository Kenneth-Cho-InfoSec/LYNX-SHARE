//! Port of the pure-logic part of `src/core/SytrusEngine.cpp` (Sytrus): the
//! articulator curve evaluator (`Curve`: build / prepare weights / level /
//! curve shapes / map lookup / default test), the LFO oscillator (`LfoWave`:
//! tension, skew, pulse width, unipolar), the operator-shape parameters
//! (`ShapeParams` / `base_shape`, `TensionCurve`) and the filter units'
//! parameter conversion (`FiltDef::build`, `Coefs`, `biquad_coefs`,
//! `filter_coefs` for the 13 filter types).
//!
//! Also ported: the patch assembly (`Patch` / `parse_patch`: the prepared
//! articulators, the filter waveshaper tables, and the operator wavetables
//! with their band-limited spectra, built only for operators that can sound
//! or are plucked).
//!
//! Not ported: the engine render (voices, post chain). The state reader is
//! `sytrus.rs`.
//! See `PORTING.md`.

use crate::sytrus::{g_curve, EnvRaw, StateRaw, UnitRaw};

/// Round to float32 (the DLL's `F(x)` marks): returns the float32 value as
/// an f64.
fn f(x: f64) -> f64 {
    (x as f32) as f64
}

/// Round half to even (cvtsd2si under the default MXCSR mode).
fn rne(x: f64) -> f64 {
    if !(x.abs() < 2251799813685248.0) {
        return x;
    }
    let fl = x.floor();
    if (x - x.trunc()).abs() == 0.5 {
        if (fl as i64) % 2 == 0 {
            fl
        } else {
            fl + 1.0
        }
    } else {
        x.round()
    }
}

fn rnd(x: f64) -> i64 {
    rne(x) as i64
}

const PI: f64 = std::f64::consts::PI;

/// ln(1000001)
fn k_ln_1000001() -> f64 {
    1000001.0f64.ln()
}

// ---------------------------------------------------------------------------------------------------------------
// articulator curves (§4.4, §4.6)

/// One prepared point of a curve (C++ `CPt`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CurvePt {
    pub dt: f64,
    pub y: f64,
    pub t: f64,
    pub mode: i32,
    pub arp: i32,
    pub sign: i32,
    pub k: f64,
    pub ilk: f64,
    pub l: f64,
    pub p4: f64,
    pub p5: f64,
    pub p6: f64,
    pub w: f64,
}

/// A point-curve prepared once per patch (C++ `Curve`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Curve {
    pub flags: i32,
    pub on: bool,
    pub decay: i32,
    pub loop_: i32,
    pub sus: i32,
    pub endpt: i32,
    pub offset: f64,
    pub clamp: bool,
    pub zeroloop: bool,
    pub pts: Vec<CurvePt>,
}

impl Curve {
    /// Reads a stored point curve (C++ `build`).
    pub fn build(&mut self, e: &EnvRaw, off: f64, clamp_on: bool) {
        self.flags = e.flags;
        self.on = e.on != 0;
        self.decay = e.decay;
        self.loop_ = e.loop_;
        self.sus = e.sus;
        self.offset = off;
        self.clamp = clamp_on;
        self.pts.clear();
        for p in &e.pts {
            let c = CurvePt {
                dt: f(p.dt.max(0.0)),
                y: f(p.y),
                t: f(p.t as f64),
                mode: p.fl[0] as i32,
                arp: p.fl[1] as i32,
                ..CurvePt::default()
            };
            self.pts.push(c);
        }
        self.prepare();
    }

    /// Point count of a wave segment (C++ `count`).
    pub fn count(&self, p: &CurvePt) -> i32 {
        let a = f(1.0 - p.t.abs() * 0.6);
        let mut n = rnd(f(((a * k_ln_1000001()).exp()) - 1.0) * 0.001);
        if p.mode == 3 && p.t >= 0.0 {
            n += 1;
        }
        n as i32
    }

    fn prepare(&mut self) {
        let n = self.pts.len() as i32;
        self.endpt = self.sus;
        if self.endpt < 0 && self.loop_ >= 0 {
            self.endpt = n - 1;
        }
        let d = self.decay.max(0);
        let s = if self.sus >= 0 { self.sus } else { n - 1 };
        let l = if self.loop_ >= 0 { self.loop_ } else { s };
        let mut a_sum = 0.0;
        let mut m_sum = 0.0;
        let mut r_sum = 0.0;
        for i in 0..n as usize {
            let dt = self.pts[i].dt;
            if i as i32 <= d {
                a_sum += dt;
            } else if i as i32 <= l {
                m_sum += dt;
            }
            if i as i32 > s {
                r_sum += dt;
            }
        }
        for i in 0..n as usize {
            let t = self.pts[i].t;
            let mode = self.pts[i].mode;
            self.pts[i].sign = if t == 0.0 { 0 } else if t > 0.0 { 1 } else { -1 };
            if i > 0 && (mode == 0 || mode == 1) {
                let e1: f32 = f(((f(t.abs())) * k_ln_1000001()).exp() - 1.0) as f32;
                let sg: f32 = if t > 0.0 { 1.0 } else if t < 0.0 { -1.0 } else { 0.0 };
                self.pts[i].k = (e1 * sg) as f64;
                if self.pts[i].k != 0.0 {
                    let k = self.pts[i].k;
                    self.pts[i].ilk = f(1.0 / k.abs());
                    self.pts[i].l = f((k.abs() + 1.0).ln());
                }
            } else if i > 0 && (3..=6).contains(&mode) {
                let p = self.pts[i];
                let cnt = self.count(&p) as f64;
                let sg: i32 = if t < 0.0 { -1 } else { 1 };
                if mode == 3 {
                    self.pts[i].p6 = f(sg as f64 * 0.5);
                    self.pts[i].p4 = cnt + 1.0;
                    let p4 = self.pts[i].p4;
                    self.pts[i].p5 = f(1.0 / (p4 - sg as f64));
                } else if mode == 4 {
                    self.pts[i].p4 = cnt + 1.0;
                    let p4 = self.pts[i].p4;
                    self.pts[i].p5 = f(1.0 / p4);
                } else if mode == 5 {
                    self.pts[i].p6 = f(sg as f64 * 0.5);
                    self.pts[i].p4 = (cnt + 1.0) * 2.0;
                    self.pts[i].p5 = f(2.0 * PI);
                } else {
                    self.pts[i].p4 = f(cnt + 0.5);
                    self.pts[i].p5 = f(2.0 * PI);
                    if cnt == 0.0 && self.pts[i].sign > 0 {
                        self.pts[i].sign = 2;
                    }
                }
            } else if i > 0 && (mode == 7 || mode == 8) {
                self.pts[i].p4 = t;
            } else if i > 0 && mode == 9 {
                self.pts[i].p4 = t.abs();
            }
            if i > 0
                && [0, 1, 7, 10, 11, 12, 14].contains(&mode)
                && t == 0.0
            {
                self.pts[i].sign = 2;
            }
        }
        // modulation weights
        let mut r = a_sum;
        for i in 0..n as usize {
            let dt = self.pts[i].dt;
            let mut w = 0.0;
            let mut rn;
            if i as i32 > d {
                w = 1.0;
                if i as i32 > s {
                    rn = r - dt;
                    w = if self.flags & 0x80 == 0 { rn / r_sum.max(1.52587890625e-05) } else { 1.0 };
                } else {
                    if i as i32 <= l {
                        w = (r + dt) / m_sum.max(1.52587890625e-05);
                    }
                    rn = r + dt;
                    if i as i32 == s {
                        rn = r_sum;
                    }
                }
            } else if i as i32 == d {
                rn = 0.0;
            } else {
                rn = r - dt;
                w = rn / a_sum.max(1.52587890625e-05);
            }
            self.pts[i].w = f(w);
            r = rn;
        }
        self.zeroloop = false;
        if self.endpt >= 0 && self.loop_ >= 0 {
            self.zeroloop = (self.cum(self.endpt) - self.cum(self.loop_)) <= 0.0;
        }
    }

    /// Total time up to point `i` (C++ `cum`).
    pub fn cum(&self, i: i32) -> f64 {
        let mut s = 0.0;
        let mut k = 0;
        while k <= i && k < self.pts.len() as i32 {
            s += self.pts[k as usize].dt;
            k += 1;
        }
        s
    }

    /// Level of point `i` with a modulation amount (C++ `level`).
    pub fn level(&self, i: i32, modulation: f64, clamp_on: bool) -> f64 {
        if i < 0 || i >= self.pts.len() as i32 {
            return 0.0;
        }
        let p = &self.pts[i as usize];
        let mut v = p.y;
        if modulation != 0.0 {
            v += ((p.w as f32) * (modulation as f32)) as f64;
            if clamp_on {
                v = v.clamp(0.0, 1.0);
            }
        }
        v - self.offset
    }

    /// `level` with the curve's own clamp flag.
    pub fn level_clamped(&self, i: i32, modulation: f64) -> f64 {
        self.level(i, modulation, self.clamp)
    }

    /// The tension curve of one point (C++ `curveK`).
    pub fn curve_k(p: &CurvePt, x: f64) -> f64 {
        if p.k == 0.0 {
            return x;
        }
        if p.k > 0.0 {
            return 1.0 - (((1.0 - x) * p.l).exp() - 1.0) * p.ilk;
        }
        ((x * p.l).exp() - 1.0) * p.ilk
    }

    /// Fraction (0…1) of the segment ending at point `i` at phase `ph`.
    pub fn shape(&self, i: i32, ph: f64) -> f64 {
        let p = &self.pts[i as usize];
        let m = p.mode;
        if m == 2 {
            return 0.0;
        }
        if m == 0 {
            return Curve::curve_k(p, ph);
        }
        if m == 1 {
            if ph < 0.5 {
                return Curve::curve_k(p, ph * 2.0) * 0.5;
            }
            return 1.0 - Curve::curve_k(p, (1.0 - ph) * 2.0) * 0.5;
        }
        if p.sign == 2 {
            return ph;
        }
        if m == 3 {
            return rnd(ph * p.p4 - p.p6) as f64 * p.p5;
        }
        if m == 4 {
            let x = ph * p.p4 - 0.5;
            let i2 = rnd(x - 0.5) as f64;
            let mut y = (x - i2) * 2.0 - 1.0;
            if p.sign < 0 {
                let z = 1.0 - y.abs();
                y = (1.0 - z * z * z) * if y < 0.0 { -1.0 } else { 1.0 };
            } else {
                y = y * y * y;
            }
            return (i2 + y * 0.5 + 1.0) * p.p5;
        }
        if m == 5 {
            return (rnd(ph * p.p4 - p.p6) & 1) as f64;
        }
        if m == 6 {
            if p.sign < 0 {
                return (((ph * p.p4 + 0.75) * p.p5).sin() + 1.0) * 0.5;
            }
            let x = ph * p.p4 - 0.5;
            let i2 = rnd(x - 0.5) as f64;
            return ((x - i2) * 2.0 - 1.0).abs();
        }
        if m == 7 {
            let d = if p.sign > 0 { 1.0 - ph } else { ph };
            let d3 = d * d * d;
            return ph - (d3 * d3 - d) * p.p4;
        }
        if m == 8 {
            if ph < 0.5 {
                let x = ph * 2.0;
                let d = if p.sign > 0 { 1.0 - x } else { x };
                let d3 = d * d * d;
                return (x - (d3 * d3 - d) * p.p4) * 0.5;
            }
            let x = (1.0 - ph) * 2.0;
            let d = if p.sign > 0 { 1.0 - x } else { x };
            let d3 = d * d * d;
            return 1.0 - (x - (d3 * d3 - d) * p.p4) * 0.5;
        }
        if m == 9 {
            let hp = f(PI / 2.0);
            let d = if p.sign > 0 { (ph * hp).sin() } else { 1.0 - (ph * hp).cos() };
            return ph - (ph - d) * p.p4;
        }
        ph // modes 10…12 not modelled (absent from the demo data, §4.4)
    }

    /// Level of a map at position `x` (C++ `mapValue`).
    pub fn map_value(&self, x: f64) -> f64 {
        if self.pts.is_empty() {
            return 0.0 - self.offset;
        }
        let mut t0 = 0.0;
        for i in 1..self.pts.len() as i32 {
            let dt = self.pts[i as usize].dt;
            if x < t0 + dt && dt > 0.0 {
                let ph = (x - t0) / dt;
                let a = f(self.level(i - 1, 0.0, self.clamp)) as f32;
                let b = (self.level(i, 0.0, self.clamp) - a as f64) as f32;
                return (a + (self.shape(i, ph) as f32) * b) as f64;
            }
            t0 += dt;
        }
        f(self.level(self.pts.len() as i32 - 1, 0.0, self.clamp))
    }

    /// True for a flat curve at the default level (C++ `isDefault`).
    pub fn is_default(&self) -> bool {
        if self.pts.is_empty() {
            return false;
        }
        for p in &self.pts {
            if p.y != self.pts[0].y {
                return false;
            }
        }
        self.pts[0].y == if self.offset == 0.5 { 0.5 } else { 1.0 }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// LFO oscillator (§4.5)

/// The LFO wave of one articulator (C++ `LfoWave`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LfoWave {
    pub k: f64,
    pub ik: f64,
    pub l: f64,
    pub uni: bool,
    pub p5: u32,
    pub p6: u32,
    pub p7: u32,
    pub s0: f64,
    pub s1: f64,
    pub start_phase: u32,
}

impl LfoWave {
    /// Builds the wave from the state's tension, skew and pulse width.
    pub fn build(&mut self, tension: i32, skew: i32, pw: i32, unipolar: bool) {
        let a = (21.0f64.powf(tension.abs() as f64 / 128.0) - 1.0) * 0.05;
        let kk = f((f(a) * 9.999999843067494e17f64.ln()).exp() - 1.0) * if tension > 0 { 1.0 } else if tension < 0 { -1.0 } else { 0.0 };
        self.k = f(kk);
        if self.k != 0.0 {
            self.ik = f(1.0 / self.k.abs());
            self.l = f((self.k.abs() + 1.0).ln());
        }
        let sk = f(skew as f64 / 256.0);
        let pwf = f(pw as f64 / 128.0);
        self.uni = unipolar;
        if 0.0078125 >= pwf {
            self.p7 = 0xffff_ffff;
        } else {
            let x = ((1.0f32 - pwf as f32) * 4294967296.0f32) - 1.0f32;
            self.p7 = rnd(x as f64) as u32;
        }
        let mut d = (((1.0f32 - pwf as f32) / 2.0f32) as f64 - sk * (1.0 - pwf.abs())) * 4294967296.0;
        let hi = self.p7.wrapping_sub(1) as f64;
        if d > hi {
            d = hi;
        } else if d < 1.0 {
            d = 1.0;
        }
        self.p5 = rnd(d) as u32;
        if pwf < 0.0078125 {
            self.p6 = rnd(d + f(pwf * 4294967296.0)) as u32;
            if self.p6 == 0 {
                self.p6 = 1;
            }
        } else {
            self.p6 = self.p5;
        }
        self.s0 = f(2.0 / self.p6 as f64);
        self.s1 = f(2.0 / self.p7.wrapping_sub(self.p5) as f64);
        self.start_phase = self.p5.wrapping_add(self.p7.wrapping_sub(self.p5) / 2).wrapping_add(1);
    }

    /// Tension curve of the wave (C++ `curveK`).
    pub fn curve_k(&self, x: f64) -> f64 {
        if self.k == 0.0 {
            return x;
        }
        if self.k > 0.0 {
            return 1.0 - (((1.0 - x) * self.l).exp() - 1.0) * self.ik;
        }
        ((x * self.l).exp() - 1.0) * self.ik
    }

    /// Wave value at phase `u` (32-bit phase).
    pub fn value(&self, u: u32) -> f64 {
        let v;
        if u > self.p7 {
            return 1.0;
        }
        if u < self.p6 {
            v = (1.0f32 - (u as f64 * self.s0) as f32) as f64;
        } else if u < self.p5 {
            return -1.0;
        } else {
            v = (((u - self.p5) as f64 * self.s1) as f32 - 1.0f32) as f64;
        }
        if !self.uni {
            let r = self.curve_k(v.abs());
            return f(r).copysign(v);
        }
        let x = f((v + 1.0) * 0.5);
        f(self.curve_k(x) * 2.0 - 1.0)
    }
}

// ---------------------------------------------------------------------------------------------------------------
// operator shape (§2.3)

/// The operator's shape control split into its four parameters (C++ `ShapeParams`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShapeParams {
    pub m: f64,
    pub a0: f64,
    pub t: f64,
    pub p: f64,
}

impl Default for ShapeParams {
    fn default() -> Self {
        Self { m: 0.0, a0: 0.0, t: 0.0, p: 0.0 }
    }
}

/// Splits the shape int (C++ `shapeParams`).
pub fn shape_params(s: i32) -> ShapeParams {
    let x = s as f64 / 128.0;
    let mut r = ShapeParams { m: x, a0: 1.0, t: 0.0, p: 0.0 };
    if x > 1.0 {
        r.m = 1.0;
        if x <= 2.0 {
            r.a0 = 2.0 - x;
        } else {
            r.a0 = 0.0;
            if x <= 3.0 {
                r.t = x - 2.0;
            } else {
                r.t = 1.0;
                r.p = x - 3.0;
            }
        }
    }
    r
}

/// One period of the base waveform (C++ `baseShape`).
pub fn base_shape(phi: f64, s: &ShapeParams) -> f64 {
    if s.p > 0.0 {
        return if 1.0 - 0.75 * s.p <= phi { -1.0 } else { 1.0 };
    }
    let sn = if s.m < 1.0 { (PI * phi).sin() } else { 0.0 };
    if s.m <= 0.0 {
        return sn;
    }
    let mut u = phi + s.a0 / 2.0;
    if u > 2.0 {
        u -= 2.0;
    }
    let mut wf = if s.a0 < 2.0 { 1.0 - (u - s.a0) * (2.0 / (2.0 - s.a0)) } else { 0.0 };
    if s.t != 0.0 {
        wf = (if u >= 1.0 { -s.t } else { s.t }) + wf * (1.0 - s.t);
    }
    let wr = if s.a0 > 0.0 { (u / s.a0) * 2.0 - 1.0 } else { 0.0 };
    let w = if u >= s.a0 { wf } else { wr };
    sn * (1.0 - s.m) + w * s.m
}

/// Exponential tension warp (C++ `TensionCurve`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TensionCurve {
    pub k: f64,
    pub kk: f64,
    pub l: f64,
}

impl TensionCurve {
    pub fn new(k: f64) -> Self {
        Self { k, kk: k.abs(), l: (k.abs() + 1.0).ln() }
    }

    pub fn at(&self, u: f64) -> f64 {
        if self.k == 0.0 {
            return u;
        }
        if self.k > 0.0 {
            return 1.0 - (((1.0 - u) * self.l).exp() - 1.0) / self.kk;
        }
        ((u * self.l).exp() - 1.0) / self.kk
    }
}

// ---------------------------------------------------------------------------------------------------------------
// filter units 6…8 (§5)

/// One filter unit's parameters, derived from its state block (C++ `FiltDef`).
#[derive(Debug, Clone, PartialEq)]
pub struct FiltDef {
    pub type_: i32,
    pub mode: i32,
    pub n: i32,
    pub nph: i32,
    pub hq: bool,
    pub flat: bool,
    pub os2: bool,
    pub alt: bool,
    pub k184: f64,
    pub qexp: f64,
    pub fmode: f64,
    pub g_l: f64,
    pub g_b: f64,
    pub g_h: f64,
    pub p: [i32; 10],
    pub tab: Vec<f64>,
}

impl Default for FiltDef {
    fn default() -> Self {
        Self {
            type_: 3,
            mode: 0,
            n: -1,
            nph: 0,
            hq: false,
            flat: false,
            os2: false,
            alt: false,
            k184: 1.0,
            qexp: 1.0,
            fmode: 0.0,
            g_l: 0.0,
            g_b: 0.0,
            g_h: 0.0,
            p: [0; 10],
            tab: Vec::new(),
        }
    }
}

/// FL's gain curve (C++ `FiltDef::g11`).
pub fn g11(x: f64) -> f64 {
    if x == 1.0 {
        1.0
    } else {
        (11.0f64.powf(x) - 1.0) / 10.0
    }
}

impl FiltDef {
    /// Reads the unit's parameters at sample rate `fs` (C++ `build`).
    pub fn build(u: &UnitRaw, fs: f64) -> Self {
        let mut d = FiltDef::default();
        d.p = u.p;
        d.hq = !u.f.is_empty() && u.f[0] != 0;
        d.flat = u.f.len() > 1 && u.f[1] != 0;
        d.type_ = 3;
        if u.f.len() >= 0x30 {
            d.type_ = i32::from_le_bytes(u.f[0x2c..0x30].try_into().unwrap());
        }
        let ratio = 44100.0 / fs;
        d.mode = d.p[0].clamp(0, 5);
        d.n = d.mode - 1;
        d.os2 = (d.hq && fs <= 0x2b10f as f64) || (d.type_ == 11 && fs <= 0x15887 as f64);
        d.k184 = f(ratio * if d.os2 { 0.5 } else { 1.0 });
        let mut fm = f(d.mode as f64);
        d.alt = false;
        if !(0..=12).contains(&d.type_) {
            d.n = -1;
        }
        if d.type_ == 12 {
            d.nph = d.mode + if d.flat { 5 } else { 0 };
        } else {
            if d.n > 2 {
                d.alt = true;
                d.n -= 2;
            }
            d.qexp = if d.n >= 0 {
                f(if d.type_ == 11 { 1.0 / ((d.n as f64 / 4.0) + 1.0) } else { 1.0 / (d.n as f64 + 1.0) })
            } else {
                1.0
            };
            if d.type_ == 5 && fm != 0.0 {
                fm = f(1.0 / fm);
            }
        }
        d.fmode = f(fm * 0.34657359027997264);
        d.g_l = f(g11(f(d.p[4] as f64 * 0.0078125)));
        d.g_b = f(g11(f(d.p[5] as f64 * 0.0078125)));
        d.g_h = f(g11(f(d.p[6] as f64 * 0.0078125)));
        d.tab.clear();
        if d.type_ == 0 {
            let r = ratio / if d.os2 { 2.0 } else { 1.0 };
            for i in 0..4096 {
                let x = f(1.0f64.min(f((i as f64 * (1.0 / 2048.0) + 0.01) * 0.5)));
                let v = 2.0 * (f(x.asin()) * r).sin();
                if v >= 1.175 {
                    d.tab.push(1.175);
                    break;
                }
                d.tab.push(f(v));
            }
        }
        d
    }

    /// The exponent used when the unit is stacked (C++ `altExp`).
    pub fn alt_exp(&self) -> f64 {
        if self.n == 1 { 0.5 } else { 0.75 }
    }
}

/// One filter unit's computed coefficients (C++ `Coefs`).
#[derive(Debug, Clone, PartialEq)]
pub struct Coefs {
    pub f: [f64; 3],
    pub q0: f64,
    pub lime: [[f64; 2]; 3],
    pub biq: [[f64; 5]; 3],
    pub mango: [[f64; 4]; 3],
    pub ph_a: f64,
    pub ph_dep: f64,
}

impl Default for Coefs {
    fn default() -> Self {
        Self {
            f: [0.0; 3],
            q0: 1.0,
            lime: [[0.0; 2]; 3],
            biq: [[0.0; 5]; 3],
            mango: [[0.0; 4]; 3],
            ph_a: 0.0,
            ph_dep: 0.0,
        }
    }
}

/// One biquad's coefficients from a biquad code (C++ `biquadCoefs`).
pub fn biquad_coefs(code: i32, a: f64, alpha: f64, s: f64, c: f64, o: &mut [f64; 5]) {
    let _ = s;
    if (1..=5).contains(&code) {
        let k = 1.0 / (alpha + 1.0);
        let a1 = k * c * -2.0;
        let a2 = k * (1.0 - alpha);
        let (b0, b1, b2);
        if code == 1 {
            let b1v = k * (1.0 - c);
            b1 = b1v;
            b0 = b1v * 0.5;
            b2 = b0;
        } else if code == 2 {
            b0 = k * alpha;
            b1 = 0.0;
            b2 = -k * alpha;
        } else if code == 3 {
            b0 = k;
            b1 = a1;
            b2 = k;
        } else if code == 4 {
            let b1v = -k * (c + 1.0);
            b1 = b1v;
            b0 = -b1v * 0.5;
            b2 = b0;
        } else {
            b0 = a2;
            b1 = a1;
            b2 = 1.0;
        }
        o[0] = b0;
        o[1] = b1;
        o[2] = b2;
        o[3] = a1;
        o[4] = a2;
        return;
    }
    if code == 6 {
        let d2 = (a - 1.0) * c;
        let p3 = alpha * s;
        let k = 1.0 / (a + 1.0 + d2 + p3);
        o[3] = k * ((a - 1.0) + (a + 1.0) * c) * -2.0;
        o[4] = k * ((a + 1.0 + d2) - p3);
        o[1] = k * a * 2.0 * ((a - 1.0) - (a + 1.0) * c);
        o[0] = k * a * (((a + 1.0) - d2) + p3);
        o[2] = k * a * (((a + 1.0) - d2) - p3);
        return;
    }
    if code == 7 {
        let k = 1.0 / (alpha / a + 1.0);
        let a1 = k * c * -2.0;
        let a2 = k * (1.0 - alpha / a);
        o[0] = k * (alpha * a + 1.0);
        o[1] = a1;
        o[2] = k * (1.0 - alpha * a);
        o[3] = a1;
        o[4] = a2;
        return;
    }
    let d2 = (a - 1.0) * c;
    let p3 = alpha * s;
    let k = 1.0 / (((a + 1.0) - d2) + p3);
    o[3] = k * ((a - 1.0) - (a + 1.0) * c) * 2.0;
    o[4] = k * (((a + 1.0) - d2) - p3);
    o[1] = k * a * -2.0 * ((a - 1.0) + (a + 1.0) * c);
    o[0] = k * a * (a + 1.0 + d2 + p3);
    o[2] = k * a * ((a + 1.0 + d2) - p3);
}

/// Coefficient laws per filter type (C++ `filterCoefs`, FUN_0086ebe0).
/// `c` = cutoff 0…1, `r` = resonance 0…1, `gain_l` = gain.
pub fn filter_coefs(def: &FiltDef, c: f64, r: f64, gain_l: f64) -> Coefs {
    let mut co = Coefs::default();
    let t = def.type_;
    let n = def.n;
    let mut r = r;
    if (1..=10).contains(&t) && def.flat {
        r = r * (c + 1.0) * 0.5;
    }
    if t == 0 {
        let mut d = if c > 0.0 { f(26.0f64.powf(c) - 1.0) * 0.03959999978542328 } else { 0.0 };
        let mut q = if r <= 0.0 { 1.0 } else if r >= 1.0 { 0.2 } else { 1.0 - r * 0.800000011920929 };
        if def.flat {
            q = q * q;
        }
        let mut i = n;
        while i >= 0 {
            let mut idx = rnd(d * 2048.0);
            idx = idx.min(def.tab.len() as i64 - 1);
            co.f[i as usize] = def.tab[idx.max(0) as usize];
            if def.alt {
                d = d.powf(def.alt_exp());
            }
            i -= 1;
        }
        co.q0 = f(q);
        return co;
    }
    if t == 1 || t == 2 {
        let mut d = 0.0;
        if c > 0.0 {
            d = (f(76.0f64.powf(c) - 1.0) * 0.01324).min(1.6);
        }
        let mut q = 1.0;
        if r > 0.0 {
            q = if r >= 1.0 { 50.0 } else { f(1001.0f64.powf(f(r)) - 1.0) * 0.049 + 1.0 };
        }
        if n > 0 {
            q = q.powf(def.qexp);
        }
        let sc = def.k184 * 1.5707963267948966;
        let mut i = n;
        while i >= 0 {
            let w = (d + 0.007) * sc;
            let cw = w.min(1.2566370614359172).cos();
            let a = f(2.0 - cw * 2.0);
            let tt = cw - 1.0;
            let mut b = f((-tt * tt * tt).sqrt() * 1.41421354 / (q * tt) + 1.0);
            if b < 0.1 {
                b = f(0.1);
            }
            co.lime[i as usize][0] = a;
            co.lime[i as usize][1] = b;
            if def.alt {
                d = d.powf(def.alt_exp());
            }
            i -= 1;
        }
        return co;
    }
    if (3..=10).contains(&t) {
        let mut d = 0.0;
        let off;
        if t == 3 {
            d = if c > 0.0 { f(1501.0f64.powf(c) - 1.0) * 0.0006646666442975402 } else { 0.0 };
            off = 0.003;
        } else {
            let lim = if t == 6 { 0.6001 } else { 1.0001 };
            if c > 0.0 {
                d = (f(1501.0f64.powf(c) - 1.0) * 0.00039993334212340415).min(lim);
            }
            off = 0.0001;
        }
        let mut a = 0.0;
        let mut qq = 0.0;
        let mut q = 0.0;
        let mut s_a = 0.0;
        let mut kk = 0.0;
        let mut bw = 0.0;
        if t == 3 || t == 6 || t == 7 {
            q = 0.1;
            if r > 0.0 {
                q = if r >= 1.0 { 50.0 } else { f(2001.0f64.powf(f(r)) - 1.0) * 0.024950001388788223 + 0.1 };
            }
            if n > 0 {
                q = q.powf(def.qexp);
            }
            qq = 0.5 / q;
        } else if t == 4 || t == 5 {
            q = 0.01;
            if r > 0.0 {
                q = if r >= 1.0 { 12.0 } else { f(101.0f64.powf(f(r)) - 1.0) * 0.11989999562501907 + 0.01 };
            }
        } else if t == 8 || t == 10 {
            let rr = 1.0 - r;
            let mut s = 0.1;
            if rr > 0.0 {
                s = if rr >= 1.0 { 1.0 } else { f(3.0f64.powf(f(rr)) - 1.0) * 0.44999998807907104 + 0.1 };
            }
            a = gain_l;
            if n > 0 {
                a = a.powf(def.qexp);
            }
            s_a = a.sqrt();
            kk = ((a + 1.0 / a) * (1.0 / s - 1.0) + 2.0).sqrt();
        } else {
            let rr = 1.0 - r;
            bw = 0.1;
            if rr > 0.0 {
                bw = if rr >= 1.0 { 100.0 } else { f(2001.0f64.powf(f(rr)) - 1.0) * 0.049949999898672104 + 0.1 };
            }
            a = gain_l;
            if n > 0 {
                a = a.powf(def.qexp);
            }
        }
        const BIQ: [i32; 11] = [0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8];
        let sc = def.k184 * 6.283185307179586;
        let mut i = n;
        while i >= 0 {
            let mut w = (d + off) * sc;
            w = w.clamp(0.0, 2.849517146113191);
            let s = w.sin();
            let cw = w.cos();
            let code = BIQ[t as usize];
            let mut bq = [0.0; 5];
            if t == 3 || t == 6 || t == 7 {
                biquad_coefs(code, 0.0, s * qq, s, cw, &mut bq);
            } else if t == 4 || t == 5 {
                biquad_coefs(code, 0.0, s * ((q * def.fmode * w) / s).sinh(), s, cw, &mut bq);
            } else if t == 8 || t == 10 {
                biquad_coefs(code, a, s_a * kk, s, cw, &mut bq);
            } else {
                biquad_coefs(code, a, s / (bw * 2.0), s, cw, &mut bq);
            }
            co.biq[i as usize] = bq;
            if def.alt {
                d = d.powf(def.alt_exp());
            }
            i -= 1;
        }
        return co;
    }
    if t == 11 {
        let mut d = 0.0;
        if c > 0.0 {
            d = (f(201.0f64.powf(c) - 1.0) * 0.014949999749660492).min(3.0);
        }
        let g = gain_l;
        let drv = f(251.0f64.powf(g) - 1.0) * 0.12;
        let inv = if drv >= 0.001 { 1.0 / drv } else { 0.0 };
        let mut res = 0.0;
        if r > 0.0 {
            res = f(drv).min(1.0) * 0.6 + 1.9;
            if r < 1.0 {
                res = r * res;
            }
        }
        if n > 0 {
            res = (res + 1.0).powf(def.qexp) - 1.0;
        }
        let sc = def.k184 * 0.5;
        let mut i = n;
        while i >= 0 {
            let w = ((d + 0.01) * sc).min(0.65);
            let w2 = w * w;
            let mut coef = 1.0 - (-PI * (((w * 1.873 * w2 + w2 * 0.4955) - w * 0.649) + 0.9988) * w).exp();
            let mut fb = f(-res * (w2 * -3.9364 + w * 1.8409 + 0.9968));
            let (k4, k58);
            if drv >= 0.001 {
                k58 = drv * 2.0;
                coef *= inv;
                let k4t = f((inv * 4.0).tanh());
                if def.flat {
                    fb = f(fb * k4t);
                }
                k4 = f((1.0 / k4t) * 0.5 * (1.0 - fb));
            } else {
                k4 = f((1.0 - fb) * 0.5);
                k58 = 0.0;
            }
            co.mango[i as usize] = [coef, fb, k4, k58];
            if def.alt {
                d = d.powf(def.alt_exp());
            }
            i -= 1;
        }
        return co;
    }
    // 12 Cherry phaser
    let mut d = 0.0;
    if c > 0.0 {
        d = f(151.0f64.powf(c) - 1.0) * 0.006666000001132488;
    }
    let mut dep = 0.0;
    if r > 0.0 {
        dep = if r >= 1.0 { 0.9 } else { f((f(r * 10.0) + 1.0).ln() / 11.0f64.ln()) * 0.9 };
    }
    let w = ((d + 0.0001) * def.k184).min(1.0);
    let mut a = f((1.0 - w) / (w + 1.0));
    if a.abs() < 5.960464477539063e-08 {
        a = 0.0;
    }
    co.ph_a = a;
    co.ph_dep = f(dep);
    co
}

// ---------------------------------------------------------------------------------------------------------------
// the patch's articulator defaults (§4.2)

/// One articulator's derived data (the pure fields of C++ `ArtDef`).
#[derive(Debug, Clone, PartialEq)]
pub struct ArtDef {
    pub unit: i32,
    pub index: i32,
    pub mode: i32,
    pub clamp_on: bool,
    pub base: f64,
    pub file_env_depth: f64,
    pub env: Curve,
    pub lfo_curve: Curve,
    pub maps: [Curve; 6],
    pub map_default: [bool; 6],
    pub wave: LfoWave,
    pub knobs: [i32; 4],
    pub env_flags: i32,
    pub lfo_flags: i32,
    pub lfo_speed: i32,
    pub lfo_start: u32,
    pub lfo_on: bool,
}

impl Default for ArtDef {
    fn default() -> Self {
        Self {
            unit: 0,
            index: 0,
            mode: 0,
            clamp_on: true,
            base: 0.0,
            file_env_depth: 0.0,
            env: Curve::default(),
            lfo_curve: Curve::default(),
            maps: std::array::from_fn(|_| Curve::default()),
            map_default: [false; 6],
            wave: LfoWave::default(),
            knobs: [0; 4],
            env_flags: 0,
            lfo_flags: 0,
            lfo_speed: 0,
            lfo_start: 0,
            lfo_on: false,
        }
    }
}

/// Arts per unit kind and their base indices (C++ `kArts` / `kArtBase`).
pub const K_ART_BASE: [usize; 10] = [0, 6, 12, 18, 24, 30, 36, 44, 52, 60];

/// Builds every articulator and lists the active ones (C++ `buildArts`).
/// Returns (arts indexed by `K_ART_BASE[unit] + index`, active arts).
pub fn build_arts(s: &StateRaw) -> (Vec<ArtDef>, Vec<usize>) {
    let karts = crate::sytrus::K_ARTS;
    let mut arts: Vec<ArtDef> = (0..crate::sytrus::NUM_ARTS).map(|_| ArtDef::default()).collect();
    let mut active = Vec::new();
    for u in 0..10 {
        for k in 0..karts[u] {
            let a = &s.units[u].art[k];
            let d = &mut arts[K_ART_BASE[u] + k];
            d.unit = u as i32;
            d.index = k as i32;
            let add = k == 0 || k == 3 || ((6..=8).contains(&u) && (k == 2 || k == 3)) || (u < 6 && k == 4);
            d.mode = if add { 1 } else { 0 };
            let off = if add { 0.5 } else { 0.0 };
            d.clamp_on = !(u < 6 && k == 3);
            d.base = f32::from_le_bytes(a.fl.to_le_bytes()) as f64;
            d.file_env_depth = a.envdepth as f64;
            d.env.build(&a.env, off, d.clamp_on);
            d.lfo_curve.build(&a.lfo, 0.5, true);
            d.lfo_curve.clamp = d.clamp_on;
            for m in 0..6 {
                d.maps[m].build(&a.maps[m], off, true);
                d.map_default[m] = d.maps[m].is_default();
            }
            d.wave.build(a.lfo_p[1], a.lfo_p[2], a.lfo_p[3], a.lfo.flags & 4 != 0);
            d.knobs = a.knobs;
            d.env_flags = a.env.flags;
            d.lfo_flags = a.lfo.flags;
            d.lfo_speed = a.lfo_p[0];
            d.lfo_start = d.wave.start_phase.wrapping_add(a.lfo5 as u32);
            d.lfo_on = a.lfo.on != 0 && !a.lfo.pts.is_empty();
            if d.env.pts.is_empty() {
                d.env.on = false;
            }
            if d.env.on || d.lfo_on || !d.map_default[2] || !d.map_default[3] {
                active.push(K_ART_BASE[u] + k);
            }
        }
    }
    (arts, active)
}


// ---------------------------------------------------------------------------------------------------------------
// FFT (radix 2, double) and the operator wavetable (§2.3)

/// A double complex number (C++ `std::complex<double>`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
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
        Cd::new(self.re * o.re - self.im * o.im, self.re * o.im + self.im * o.re)
    }
}

/// In-place radix-2 FFT (C++ `fft`): the same bit reversal and twiddle order.
fn fft(a: &mut [Cd], inverse: bool) {
    let n = a.len();
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            a.swap(i, j);
        }
    }
    let dir = if inverse { 1.0 } else { -1.0 };
    let w: Vec<Cd> = (0..n / 2)
        .map(|k| {
            let ang = 2.0 * PI * k as f64 / n as f64 * dir;
            Cd::new(ang.cos(), ang.sin())
        })
        .collect();
    let mut len = 2;
    while len <= n {
        let step = n / len;
        let mut i = 0;
        while i < n {
            for k in 0..len / 2 {
                let u = a[i + k];
                let v = a[i + k + len / 2] * w[k * step];
                a[i + k] = u + v;
                a[i + k + len / 2] = u - v;
            }
            i += len;
        }
        len <<= 1;
    }
}

/// Real forward FFT (C++ `rfft`): n/2 + 1 bins.
pub fn rfft(x: &[f64]) -> Vec<Cd> {
    let n = x.len();
    let mut a: Vec<Cd> = x.iter().map(|&v| Cd::new(v, 0.0)).collect();
    fft(&mut a, false);
    a.truncate(n / 2 + 1);
    a
}

/// Inverse real FFT with numpy's conventions (C++ `irfft`).
fn irfft(x: &[Cd], n: usize) -> Vec<f64> {
    let mut a = vec![Cd::default(); n];
    a[0] = Cd::new(x[0].re, 0.0);
    for k in 1..n / 2 {
        a[k] = x[k];
        a[n - k] = x[k].conj();
    }
    a[n / 2] = Cd::new(x[n / 2].re, 0.0);
    fft(&mut a, true);
    a.iter().map(|v| v.re / n as f64).collect()
}

/// Operator wavetable: 16 384 points + guard (C++ `opWave`).
pub fn op_wave(u: &UnitRaw, gibbs: bool) -> Vec<f32> {
    const KN: usize = 16384;
    const TINY: f32 = 5.960464477539063e-08; // 2^-24
    let mut amps = [0f32; 256];
    let mut phs = [0f32; 256];
    for k in 0..256 {
        if 0xc + 4 * k + 4 <= u.op.len() {
            amps[k] = f32::from_le_bytes(u.op[0xc + 4 * k..0xc + 4 * k + 4].try_into().unwrap());
        }
        if 0x40c + 4 * k + 4 <= u.op.len() {
            phs[k] = f32::from_le_bytes(u.op[0x40c + 4 * k..0x40c + 4 * k + 4].try_into().unwrap());
        }
    }
    let s = crate::sytrus::op_int(u, 0x80c);
    let t = crate::sytrus::op_int(u, 0x810);
    let sk = crate::sytrus::op_int(u, 0x814);
    let sine = crate::sytrus::op_int(u, 0x818);
    let pre = crate::sytrus::op_int(u, 0x81c);
    let at = |i: usize| u.op.get(i).copied().unwrap_or(0);
    let half = at(0x820) != 0;
    let even = at(0x821) != 0;
    let absol = at(0x822) != 0;
    let sp = shape_params(s);
    let mut out = vec![0f32; KN];
    let sk_on = sk > 0;
    let skew = TensionCurve::new(if sk_on {
        (1e9f64.ln() * ((sk as f64 / 128.0 * 21f64.ln()).exp() - 1.0) * 0.05).exp() - 1.0
    } else {
        0.0
    });
    for k in 0..256 {
        let a = amps[k];
        if a == 0.0 {
            continue;
        }
        let mut step = 2.0 * (k + 1) as f64 / KN as f64;
        let mut per = 2.0;
        if half {
            step /= 2.0;
            per = 1.0;
        }
        let mut wrap = per;
        if even {
            wrap = per * 2.0;
            step *= 2.0;
        }
        let mut ph = (phs[k] * 2.0f32) as f64;
        let af = f(a as f64);
        for i in 0..KN {
            while ph > wrap {
                ph -= wrap;
            }
            let mut q = ph;
            if sk_on {
                let c = skew.at((q - 1.0).abs());
                q = if q <= 1.0 { 1.0 - c } else { 1.0 + c };
            }
            let mut v = if ph <= per { base_shape(q, &sp) } else { 0.0 };
            if sine > 0 {
                v = (v * sine as f64 * 0.03681553890925539).sin();
            }
            out[i] = f(out[i] as f64 + v * af) as f32;
            ph += step;
        }
    }
    let mut pk = 0f32;
    for v in &out {
        pk = pk.max(v.abs());
    }
    let mut o = vec![0f64; KN];
    if pk > TINY {
        let inv = f(1.0f32 as f64 / pk as f64);
        for i in 0..KN {
            o[i] = (out[i] as f64 * inv) as f32 as f64;
        }
    } else {
        for i in 0..KN {
            o[i] = out[i] as f64;
        }
    }
    if t != 0 {
        let aa = ((t.abs() as f64 / 128.0 * 21f64.ln()).exp() - 1.0) * 0.05;
        let tension = TensionCurve::new(((aa * 9.999999843067494e17f64.ln()).exp() - 1.0).copysign(t as f64));
        for v in &mut o {
            *v = tension.at(v.abs()).copysign(*v);
        }
    }
    if absol {
        for v in &mut o {
            *v = v.abs();
        }
    }
    let m = rnd((((0.35 * pre as f64 / 128.0 + 0.65) * 1e10f64.ln()).exp() - 1.0) * 1.6384e-6) as i32;
    if m <= (KN / 2) as i32 {
        let mut x = rfft(&o);
        let start = m.max(0) as usize;
        for item in x.iter_mut().skip(start) {
            *item = Cd::default();
        }
        if gibbs && m > 1 {
            let l = (m - 1) as f64;
            for j in 1..m as usize {
                let xx = j as f64 * PI / l;
                x[j] = x[j] * Cd::new(xx.sin() / xx, 0.0);
            }
        }
        o = irfft(&x, KN);
    }
    let mut table = vec![0f32; KN + 1];
    for i in 0..KN {
        let mut v = f(o[i]);
        if v.abs() < TINY as f64 {
            v = 0.0;
        }
        table[i] = v as f32;
    }
    table[KN] = table[0];
    table
}

/// The built patch (C++ `Patch`): the parsed state, the operator wavetables
/// and band-limited spectra, the prepared articulators, the filter
/// waveshaper tables and the Gibbs flag.
#[derive(Debug, Clone, PartialEq)]
pub struct Patch {
    pub state: StateRaw,
    /// full 16 384 + 1 tables (empty: operator never sounds)
    pub wave: [Vec<f32>; 6],
    /// rfft of the table (band-limited operators)
    pub spectrum: [Vec<Cd>; 6],
    pub arts: Vec<ArtDef>,
    /// filter waveshaper tables (int16 values as doubles)
    pub shaper: [Vec<f64>; 3],
    pub shaper_n: [i32; 3],
    pub ws_on: [bool; 3],
    pub ws_uni: [bool; 3],
    /// articulators evaluated per tick: envelope or LFO on, or a Mod X/Y map in use
    pub active_arts: Vec<usize>,
    pub gibbs: bool,
}

/// Filter waveshaper table (§5.5 step 4), rasterised with the map evaluator
/// (C++ `buildShaper`).
fn build_shaper(p: &mut Patch, k: usize) {
    let u = &p.state.units[6 + k];
    let on = if u.f.len() >= 0x2c {
        i32::from_le_bytes([u.f[0x28], u.f[0x29], u.f[0x2a], u.f[0x2b]])
    } else {
        0
    };
    p.ws_on[k] = on != 0;
    p.ws_uni[k] = u.fbits > 0;
    if !p.ws_on[k] {
        return;
    }
    let uni = p.ws_uni[k];
    let mut c = Curve::default();
    c.build(&u.shape, if uni { 0.5 } else { 0.0 }, true);
    let n = (if uni { 2 } else { 1 }) * 0x4000 - 1;
    let sc = (if uni { 2 } else { 1 }) * 0x8000 - 1;
    let dx = f(1.0 / n as f64);
    let mut t = vec![0.0f64; (n + 2) as usize];
    for (i, slot) in t.iter_mut().enumerate().take(n as usize + 1) {
        let v = c.map_value(i as f64 * dx);
        let prod = (f(v) as f32 * f(sc as f64) as f32) as f64;
        *slot = rnd(prod).clamp(-32768, 32767) as f64;
    }
    t[(n + 1) as usize] = t[n as usize];
    p.shaper[k] = t;
    p.shaper_n[k] = n;
}

/// Parse a Sytrus state into the engine patch (C++ `parsePatch`): the
/// wavetable of an operator is built only when it can sound (output, FX,
/// filter input, FM/RM destination) or is plucked; a band-limited
/// (pre-filtered, non-plucked) operator also gets its spectrum.
pub fn parse_patch(state: &[u8]) -> Option<Patch> {
    let s = crate::sytrus::parse_state(state)?;
    let mut p = Patch {
        gibbs: s.b4f6 != 0,
        state: s,
        wave: std::array::from_fn(|_| Vec::new()),
        spectrum: std::array::from_fn(|_| Vec::new()),
        arts: Vec::new(),
        shaper: std::array::from_fn(|_| Vec::new()),
        shaper_n: [0; 3],
        ws_on: [false; 3],
        ws_uni: [false; 3],
        active_arts: Vec::new(),
    };
    let (arts, active) = build_arts(&p.state);
    p.arts = arts;
    p.active_arts = active;
    for k in 0..3 {
        build_shaper(&mut p, k);
    }
    for u in 0..6 {
        let s = &p.state;
        let mut used = s.cell(0, u as i32, 8) != 0 || s.cell(0, u as i32, 7) != 0;
        for i in 0..6 {
            used = used || s.cell(0, i, u as i32) != 0 || s.cell(1, i, u as i32) != 0;
        }
        for f in 6..9 {
            used = used || s.cell(0, f, u as i32) != 0;
        }
        let opb = |off: usize| p.state.units[u].op.get(off).copied().unwrap_or(0);
        if !used && opb(0x826) == 0 {
            continue; // (plucked operators are built at every note-on, sounding or not)
        }
        p.wave[u] = op_wave(&p.state.units[u], p.gibbs);
        if opb(0x827) != 0 && opb(0x826) == 0 {
            let x: Vec<f64> = p.wave[u][..16384].iter().map(|&v| v as f64).collect();
            p.spectrum[u] = rfft(&x);
        }
    }
    Some(p)
}

// ---------------------------------------------------------------------------------------------------------------
// post-voice chain units (§7): the pure module laws, no voice

/// float32 flush of a state value (C++ `flush32`).
fn flush32(v: f64) -> f64 {
    let v = v as f32 as f64;
    if v.abs() < 5.960464477539063e-08 { 0.0 } else { v }
}

/// 2:1 polyphase IIR half-band decimator (C++ `Decim2`, FUN_00841cd0).
#[derive(Debug, Clone, Default)]
pub struct Decim2 {
    ya: [[f64; 3]; 2],
    yb: [[f64; 3]; 2],
    xa: [[f64; 3]; 2],
    xb: [[f64; 3]; 2],
}

impl Decim2 {
    const A: [f64; 3] = [0.1473771136010466, 0.48246854276970014, 0.8830050257693731];
    const B: [f64; 3] = [0.039151597734460045, 0.3026468483284934, 0.6746159185469639];

    /// 2n samples per channel in, n out (in place allowed).
    pub fn process(&mut self, l: &mut [f64], r: &mut [f64], n2: usize) {
        self.process_ch(0, l, n2);
        self.process_ch(1, r, n2);
    }

    fn process_ch(&mut self, c: usize, x: &mut [f64], n2: usize) {
        let n = n2 / 2;
        let all_zero = self.ya[c].iter().chain(self.yb[c].iter()).chain(self.xa[c].iter()).chain(self.xb[c].iter()).all(|&v| v == 0.0);
        if all_zero && x[..n2].iter().all(|&v| v == 0.0) {
            for v in x[..n].iter_mut() {
                *v = 0.0;
            }
            return;
        }
        let (mut y_a, mut y_b) = (self.ya[c], self.yb[c]);
        let (mut x_a, mut x_b) = (self.xa[c], self.xb[c]);
        let (mut a0, mut a1, mut a2) = (y_a[0], y_a[1], y_a[2]);
        let (mut b0, mut b1, mut b2) = (y_b[0], y_b[1], y_b[2]);
        let (mut xa0, mut xa1, mut xa2) = (x_a[0], x_a[1], x_a[2]);
        let (mut xb0, mut xb1, mut xb2) = (x_b[0], x_b[1], x_b[2]);
        for i in 0..n {
            let mut a = x[2 * i] as f32 as f64;
            let mut b = x[2 * i + 1] as f32 as f64;
            let mut na = xa0 + (a - a0) * Self::A[0];
            xa0 = a;
            a0 = na;
            a = na;
            let mut nb = xb0 + (b - b0) * Self::B[0];
            xb0 = b;
            b0 = nb;
            b = nb;
            na = xa1 + (a - a1) * Self::A[1];
            xa1 = a;
            a1 = na;
            a = na;
            nb = xb1 + (b - b1) * Self::B[1];
            xb1 = b;
            b1 = nb;
            b = nb;
            na = xa2 + (a - a2) * Self::A[2];
            xa2 = a;
            a2 = na;
            a = na;
            nb = xb2 + (b - b2) * Self::B[2];
            xb2 = b;
            b2 = nb;
            b = nb;
            x[i] = ((b + a) * 0.5) as f32 as f64;
        }
        self.ya[c] = [flush32(a0), flush32(a1), flush32(a2)];
        self.yb[c] = [flush32(b0), flush32(b1), flush32(b2)];
        self.xa[c] = [xa0, xa1, xa2];
        self.xb[c] = [xb0, xb1, xb2];
    }
}

/// Block-linear parameter ramp with a slope limit (C++ `Ramp`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Ramp {
    pub cur: f64,
    pub maxslope: f64,
}

impl Ramp {
    /// Returns the block's start and slope; sample i uses start + slope·i.
    pub fn block(&mut self, target: f64, n: i32, start: &mut f64, slope: &mut f64) {
        *start = self.cur;
        *slope = (target - *start) / n as f64;
        if *slope != 0.0 {
            if slope.abs() > self.maxslope {
                *slope = self.maxslope.copysign(*slope);
            }
            self.cur = *start + *slope * n as f64;
            if *slope != 0.0 && (target - *start).abs() / n as f64 <= self.maxslope {
                self.cur = target;
            }
        }
    }
}

/// FL's level curve (C++ `gcurve`).
fn gcurve(x: f64) -> f64 {
    if x == 1.0 { 1.0 } else { (11.0f64.powf(x) - 1.0) / 10.0 }
}

/// One delay unit's stored parameters (C++ `DelayRec`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct DelayRec {
    pub fb: i32,
    pub time: i32,
    pub off: i32,
    pub vol: i32,
    pub mode: i32,
    pub tempo: i32,
    pub serial: i32,
    pub on: i32,
}

/// A delay unit of the post chain (C++ `Delay`, §7.4): its derived lengths and
/// gains, the ring and the feedback ramp.
#[derive(Debug, Clone, PartialEq)]
pub struct Delay {
    pub mode: i32,
    pub d: i32,
    pub o_l: i32,
    pub o_r: i32,
    pub size: i32,
    pub rpos: i32,
    /// consecutive zero ring reads (≥ size: the ring is empty)
    pub zero_run: i64,
    pub fb: f64,
    pub gain: f64,
    pub to_fx: bool,
    pub bl: Vec<f64>,
    pub br: Vec<f64>,
    pub ramp: Ramp,
}

impl Default for Delay {
    fn default() -> Self {
        Self {
            mode: 0,
            d: 1,
            o_l: 0,
            o_r: 0,
            size: 1,
            rpos: 0,
            zero_run: 1 << 30,
            fb: 0.0,
            gain: 0.0,
            to_fx: false,
            bl: Vec::new(),
            br: Vec::new(),
            ramp: Ramp::default(),
        }
    }
}

impl Delay {
    /// Derives the unit from its record (C++ `Delay::build`).
    pub fn build(&mut self, rec: &DelayRec, fxrate: f64, block: i32, bpm: f64, start_on_target: bool) {
        self.mode = rec.mode;
        let d = if rec.tempo != 0 {
            rnd(rec.time as f64 * fxrate * 0.3125 / bpm)
        } else {
            rnd(rec.time as f64 * fxrate / 384.0)
        };
        self.d = d.max(1) as i32;
        let a = (1001.0f64.powf(rec.off.abs() as f64 / 512.0) - 1.0) * 50.0;
        let o = rnd(a * fxrate / 100000.0) as i32;
        self.o_l = if rec.off < 0 { o } else { 0 };
        self.o_r = if rec.off > 0 { o } else { 0 };
        self.fb = rec.fb as f64 / 128.0;
        let v = rec.vol as f64 / 128.0;
        self.gain = if v != 0.0 { gcurve(v.abs()).copysign(v) } else { 0.0 };
        self.size = block + o + self.d;
        self.bl = vec![0.0; self.size as usize];
        self.br = vec![0.0; self.size as usize];
        self.rpos = 0;
        self.ramp.cur = if start_on_target { self.fb } else { 0.5 };
        self.ramp.maxslope = 0.001 * 44100.0 / fxrate;
    }

    /// Adds n input samples to the ring at the delay distance.
    pub fn write(&mut self, xl: &[f64], xr: &[f64], n: usize) {
        let w = (self.rpos + self.d) % self.size;
        for i in 0..n {
            if xl[i] != 0.0 || xr[i] != 0.0 {
                self.zero_run = 0;
            }
            let at = ((w + self.o_l + i as i32).rem_euclid(self.size)) as usize;
            self.bl[at] += xl[i];
            let at = ((w + self.o_r + i as i32).rem_euclid(self.size)) as usize;
            self.br[at] += xr[i];
        }
    }

    /// Reads n samples, feeds back and adds the output × gain to (ol, orr).
    pub fn process(&mut self, n: usize, ol: &mut [f64], orr: &mut [f64]) {
        let mut s0 = 0.0;
        let mut slope = 0.0;
        self.ramp.block(self.fb, n as i32, &mut s0, &mut slope);
        if self.zero_run >= self.size as i64 {
            self.rpos = (self.rpos + n as i32) % self.size;
            return;
        }
        let mut r = self.rpos;
        for i in 0..n {
            let f = s0 + slope * i as f64;
            let a = self.bl[r as usize];
            let b = self.br[r as usize];
            self.zero_run = if a == 0.0 && b == 0.0 { self.zero_run + 1 } else { 0 };
            self.bl[r as usize] = 0.0;
            self.br[r as usize] = 0.0;
            let w = (r + self.d) % self.size;
            let (yl, yr, fl, fr) = if self.mode == 0 {
                (a, b, a, b)
            } else if self.mode == 1 {
                (b, a, a, b)
            } else {
                (b, a, b, a)
            };
            self.bl[w as usize] += fl * f;
            self.br[w as usize] += fr * f;
            ol[i] += yl * self.gain;
            orr[i] += yr * self.gain;
            r = (r + 1) % self.size;
        }
        self.rpos = r;
    }
}

/// The filter units' per-sample state (C++ `FiltState`).
#[derive(Debug, Clone, PartialEq)]
pub struct FiltState {
    pub svf: [[f32; 2]; 3],
    pub st: [[f64; 4]; 3],
    pub mg: [[f32; 5]; 3],
    pub ph: [f32; 32],
    pub phfb: f32,
    pub prev_set: bool,
    pub prev: [f64; 8],
    pub gprev_set: bool,
    pub gprev: [f32; 3],
    pub coefs_set: bool,
    pub last_c: f64,
    pub last_r: f64,
    pub last_gain: f64,
    pub coefs: Coefs,
}

impl Default for FiltState {
    fn default() -> Self {
        Self {
            svf: [[0.0; 2]; 3],
            st: [[0.0; 4]; 3],
            mg: [[0.0; 5]; 3],
            ph: [0.0; 32],
            phfb: 0.0,
            prev_set: false,
            prev: [0.0; 8],
            gprev_set: false,
            gprev: [0.0; 3],
            coefs_set: false,
            last_c: 0.0,
            last_r: 0.0,
            last_gain: 0.0,
            coefs: Coefs::default(),
        }
    }
}

impl FiltState {
    pub fn reset(&mut self) {
        *self = FiltState::default();
    }
}

/// Four-lane gain ramp (C++ `laneRamp`).
pub fn lane_ramp(start: f32, inc: f32, n: usize, g: &mut [f32]) {
    let f4 = f(inc as f64 * 4.0) as f32;
    let mut lanes = [start, start + f(0.25 * f4 as f64) as f32, start + f(0.5 * f4 as f64) as f32, start + f(0.75 * f4 as f64) as f32];
    let full = (n >> 4) << 4;
    let mut j = 0;
    while j < full {
        for c in 0..4 {
            g[j + c] = lanes[c];
            lanes[c] += f4;
        }
        j += 4;
    }
    let mut v = lanes[0];
    for item in g.iter_mut().take(n).skip(full) {
        *item = v;
        v += inc;
    }
}

/// Start value, per-sample increment, new "previous" value (C++ `rampOut`,
/// FUN_0062bb20).
pub fn ramp_out(prev: f32, target: f32, n: usize, maxstep: f32) -> (f32, f32, f32) {
    const TINY: f32 = 5.960464477539063e-08;
    let start = prev;
    let mut inc = target - prev;
    let mut newprev = prev;
    if inc != 0.0 {
        newprev = target;
        inc /= n as f32;
        if inc.abs() > maxstep {
            inc = maxstep.copysign(inc);
            newprev = prev + inc * n as f32;
            if newprev.abs() < TINY {
                newprev = 0.0;
                inc = (-prev) / n as f32;
            }
        }
    }
    (start, inc, newprev)
}

#[allow(clippy::too_many_arguments)]
fn svf_stages(d: &FiltDef, s: &mut FiltState, c: &Coefs, y: &mut [f32], nn: usize, gl: f32, gb: f32, gh: f32, ga: Option<&[&[f32]; 3]>, stages: usize, ramped: bool) {
    let mut ff = [0f32; 3];
    let mut q = [0f32; 3];
    let mut lo = [0f32; 3];
    let mut bd = [0f32; 3];
    let q0 = c.q0 as f32;
    for i in 0..stages {
        ff[i] = c.f[i] as f32;
        let mut qq = if i == 0 { q0 } else { 1.0 };
        if d.flat {
            qq = if i == 0 { (qq * d.k184 as f32) / ff[i] } else { d.k184 as f32 / ff[i] };
        }
        q[i] = qq;
        lo[i] = s.svf[i][0];
        bd[i] = s.svf[i][1];
    }
    for k in 0..nn {
        let mut v = y[k];
        for i in 0..stages {
            lo[i] = bd[i] * ff[i] + lo[i];
            let hi = v - (bd[i] * q[i] + lo[i]);
            bd[i] = hi * ff[i] + bd[i];
            v = if !ramped {
                (lo[i] * gl + bd[i] * gb) + hi * gh
            } else {
                let ga = ga.unwrap();
                (lo[i] * ga[0][k] + bd[i] * ga[1][k]) + hi * ga[2][k]
            };
        }
        y[k] = v;
    }
    for i in 0..stages {
        s.svf[i][0] = lo[i];
        s.svf[i][1] = bd[i];
    }
}

/// One stage set over `y[0..nn)` in place: the state-variable, biquad, Mango
/// and Cherry kernels (C++ `filterRun`, FUN_00626230).
#[allow(clippy::too_many_arguments)]
pub fn filter_run(d: &FiltDef, s: &mut FiltState, c: &Coefs, y: &mut [f32], nn: usize, gl: f32, gb: f32, gh: f32, ga: Option<&[&[f32]; 3]>) {
    let t = d.type_;
    let n = d.n;
    if t == 0 && (0..=2).contains(&n) {
        let stages = n as usize + 1;
        svf_stages(d, s, c, y, nn, gl, gb, gh, ga, stages, ga.is_some());
        return;
    }
    if t == 0 {
        let q0 = c.q0 as f32;
        let mut i = 0;
        while i <= n {
            let ff = c.f[i as usize] as f32;
            let mut q = if i == 0 { q0 } else { 1.0 };
            if d.flat {
                q = if i == 0 { (q * d.k184 as f32) / ff } else { d.k184 as f32 / ff };
            }
            let mut lo = s.svf[i as usize][0];
            let mut bd = s.svf[i as usize][1];
            for k in 0..nn {
                lo = bd * ff + lo;
                let hi = y[k] - (bd * q + lo);
                bd = hi * ff + bd;
                y[k] = match ga {
                    None => (lo * gl + bd * gb) + hi * gh,
                    Some(g) => (lo * g[0][k] + bd * g[1][k]) + hi * g[2][k],
                };
            }
            s.svf[i as usize][0] = lo;
            s.svf[i as usize][1] = bd;
            i += 1;
        }
        return;
    }
    if (3..=10).contains(&t) {
        let mut i = 0;
        while i <= n {
            let (b0, b1, b2, a1, a2) = (c.biq[i as usize][0], c.biq[i as usize][1], c.biq[i as usize][2], c.biq[i as usize][3], c.biq[i as usize][4]);
            let mut x1 = s.st[i as usize][0];
            let mut x2 = s.st[i as usize][1];
            let mut y1 = s.st[i as usize][2];
            let mut y2 = s.st[i as usize][3];
            for k in 0..nn {
                let xv = y[k] as f64;
                let yv = xv * b0 + (((x1 * b1 - y2 * a2) + x2 * b2) - y1 * a1);
                y[k] = yv as f32;
                x2 = x1;
                x1 = xv;
                y2 = y1;
                y1 = yv;
            }
            s.st[i as usize] = [x1, x2, y1, y2];
            i += 1;
        }
        return;
    }
    if t == 11 {
        let mut i = 0;
        while i <= n {
            let g = c.mango[i as usize][0] as f32;
            let fb = c.mango[i as usize][1] as f32;
            let k4 = c.mango[i as usize][2] as f32;
            let k58 = c.mango[i as usize][3];
            let mut s0 = s.mg[i as usize][0];
            let mut s2 = s.mg[i as usize][1];
            let mut s4 = s.mg[i as usize][2];
            let mut s6 = s.mg[i as usize][3];
            let mut s8 = s.mg[i as usize][4];
            if k58 == 0.0 {
                for k in 0..nn {
                    s0 = ((y[k] + s8 * fb) - s0) * g + s0;
                    s2 = (s0 - s2) * g + s2;
                    s4 = (s2 - s4) * g + s4;
                    let o6 = s6;
                    s6 = (s4 - s6) * g + s6;
                    s8 = s6 + o6;
                    y[k] = k4 * s8;
                }
            } else {
                let dr = k58 as f32;
                let sat = |v: f32| {
                    let a = v.abs();
                    let m = (3.0 + a) * a + 6.0;
                    (v * m) / (m * a + 12.0)
                };
                for k in 0..nn {
                    let u = (y[k] + s8 * fb) * dr;
                    s0 = (sat(u) - sat(s0 * dr)) * g + s0;
                    s2 = (sat(s0 * dr) - sat(s2 * dr)) * g + s2;
                    s4 = (sat(s2 * dr) - sat(s4 * dr)) * g + s4;
                    let o6 = s6;
                    s6 = (sat(s4 * dr) - sat(o6 * dr)) * g + o6;
                    s8 = s6 + o6;
                    y[k] = k4 * s8;
                }
            }
            s.mg[i as usize] = [s0, s2, s4, s6, s8];
            i += 1;
        }
        return;
    }
    if t == 12 {
        let a = c.ph_a as f32;
        let dep = c.ph_dep as f32;
        let np = (2 * d.nph).min(32);
        let mut fbs = s.phfb;
        for k in 0..nn {
            let mut v = fbs * dep + y[k];
            for j in 0..np as usize {
                let w = v * -a + s.ph[j];
                s.ph[j] = w * a + v;
                v = w;
            }
            y[k] = v;
            fbs = v;
        }
        s.phfb = fbs;
    }
}

/// Scratch buffers for one filter call (C++ `FiltScratch`), 2× oversampled.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FiltScratch {
    pub xs: Vec<f32>,
    pub y: Vec<f32>,
    pub ga: [Vec<f32>; 3],
}

impl FiltScratch {
    pub fn resize(&mut self, n: usize) {
        self.xs = vec![0.0; n];
        self.y = vec![0.0; n];
        for g in &mut self.ga {
            *g = vec![0.0; n];
        }
    }
}

fn finish_filter(os2: bool, m: usize, y: &[f32], out: &mut [f32]) {
    if os2 {
        for k in 0..m {
            out[k] = (y[2 * k] + y[2 * k + 1]) * 0.5;
        }
    } else {
        out[..m].copy_from_slice(&y[..m]);
    }
}

fn plain_gains(d: &FiltDef) -> (f32, f32, f32) {
    let mut gl = d.g_l as f32;
    let mut gb = d.g_b as f32;
    let mut gh = d.g_h as f32;
    if d.type_ == 0 && d.n > 0 {
        let pw = |v: f32| if v <= 0.0 { 0.0 } else { f((v as f64).powf(d.qexp)) as f32 };
        gl = pw(gl);
        gb = pw(gb);
        gh = pw(gh);
    }
    (gl, gb, gh)
}

/// One sub-block of a filter unit (C++ `filterSeg`, `SytFilterBlocks._seg`):
/// x[0..m) → out[0..m), with the cutoff / resonance / gain offsets and the
/// three articulator gains of the block.
#[allow(clippy::too_many_arguments)]
pub fn filter_seg(
    d: &FiltDef,
    s: &mut FiltState,
    w: &mut FiltScratch,
    x: &[f32],
    m: usize,
    cut: f64,
    res: f64,
    ga: &[f64; 3],
    maxstep: f32,
    out: &mut [f32],
) {
    if d.n < 0 {
        out[..m].copy_from_slice(&x[..m]);
        return;
    }
    let c = f(f(d.p[2] as f64 * 0.00390625) + cut);
    let r = f(f(d.p[3] as f64 * 0.00390625) + res);
    let mut gain_a = 0.0;
    if (8..=10).contains(&d.type_) {
        let x1 = f(d.p[4] as f64 * ga[0]);
        let x2 = f(x1 * 0.015625);
        let x3 = f(8.0f64.powf(x2));
        gain_a = f((x3 - 1.0) * 0.125 + 0.125);
    } else if d.type_ == 11 {
        gain_a = f(d.p[4] as f64 * 0.0078125 * ga[0]);
    }
    if !s.coefs_set || c != s.last_c || r != s.last_r || gain_a != s.last_gain {
        s.coefs = Coefs::default();
        s.coefs = filter_coefs(d, c, r, gain_a);
        s.coefs_set = true;
        s.last_c = c;
        s.last_r = r;
        s.last_gain = gain_a;
    }
    let cc = s.coefs.clone();
    let os = if d.os2 { 2 } else { 1 };
    let nn = m * os;

    let FiltScratch { y, ga: ga_bufs, .. } = w;
    for k in 0..m {
        for j in 0..os {
            y[k * os + j] = x[k];
        }
    }
    if d.type_ > 2 {
        let (gl, gb, gh) = plain_gains(d);
        filter_run(d, s, &cc, &mut y[..nn], nn, gl, gb, gh, None);
        finish_filter(d.os2, m, y, out);
        return;
    }

    let mut use_ga = false;
    if d.type_ == 0 {
        // Low/Band/High = unit gain × articulators 4/5/6 (pow 1/(n+1)), ramped over the sub-block (§5.8)
        let mut gt = [0f32; 3];
        let g0s = [d.g_l, d.g_b, d.g_h];
        for j in 0..3 {
            let mut v = (g0s[j] as f32) * (f(ga[j]) as f32);
            if d.n > 0 {
                v = if v <= 0.0 { 0.0 } else { f((v as f64).powf(d.qexp)) as f32 };
            }
            gt[j] = v;
        }
        if !s.gprev_set {
            s.gprev_set = true;
            s.gprev = gt;
        }
        let mut anyramp = false;
        for j in 0..3 {
            let cur = s.gprev[j];
            let mut ss = gt[j] - cur;
            let mut newp = cur;
            if ss != 0.0 {
                newp = gt[j];
                ss /= nn as f32;
                if (ss as f64).abs() > maxstep as f64 {
                    ss = maxstep.copysign(ss);
                    newp = cur + ss * nn as f32;
                    if (newp as f64).abs() < 5.960464477539063e-08 {
                        newp = 0.0;
                        ss = (-cur) / nn as f32;
                    }
                }
            }
            s.gprev[j] = newp;
            if ss != 0.0 {
                anyramp = true;
            }
            if j == 0 {
                lane_ramp(cur, ss, nn, &mut ga_bufs[j][..nn]);
            } else {
                let mut vv = cur;
                for q in ga_bufs[j][..nn].iter_mut() {
                    *q = vv;
                    vv += ss;
                }
            }
        }
        use_ga = anyramp || gt[0] != d.g_l as f32 || gt[1] != d.g_b as f32 || gt[2] != d.g_h as f32;
    }

    let mut tgt = [0f64; 8];
    let mut nt = 0;
    if d.type_ == 0 {
        for i in 0..=d.n {
            tgt[nt] = cc.f[i as usize];
            nt += 1;
        }
        tgt[nt] = cc.q0;
        nt += 1;
    } else {
        for i in 0..=d.n {
            tgt[nt] = cc.lime[i as usize][0];
            nt += 1;
            tgt[nt] = cc.lime[i as usize][1];
            nt += 1;
        }
    }
    if !s.prev_set {
        s.prev_set = true;
        s.prev[..nt].copy_from_slice(&tgt[..nt]);
    }
    let mut start = [0f64; 8];
    let mut steps = [0f64; 8];
    let mut all_zero = true;
    for k in 0..nt {
        let cur = s.prev[k];
        start[k] = cur;
        let mut ss = f(tgt[k]) - cur;
        if ss != 0.0 {
            s.prev[k] = tgt[k];
            ss = f(ss / nn as f64);
            if ss.abs() > maxstep as f64 {
                ss = (maxstep as f64).copysign(ss);
                s.prev[k] = f(cur + ss * nn as f64);
            }
        }
        steps[k] = ss;
        if ss != 0.0 {
            all_zero = false;
        }
    }

    let mut ga_refs: [&[f32]; 3] = [&[], &[], &[]];
    if use_ga {
        for j in 0..3 {
            ga_refs[j] = &ga_bufs[j][..nn];
        }
    }

    if d.type_ == 0 && all_zero {
        let (gl, gb, gh) = plain_gains(d);
        let ga_opt = if use_ga { Some(&ga_refs) } else { None };
        filter_run(d, s, &cc, &mut y[..nn], nn, gl, gb, gh, ga_opt);
        finish_filter(d.os2, m, y, out);
        return;
    }
    // ramped kernels (FUN_006262d0, Lime LP/HP)
    if d.type_ == 0 {
        let (gl, gb, gh) = plain_gains(d);
        for i in 0..=d.n {
            let mut ff = start[i as usize] as f32;
            let df = steps[i as usize] as f32;
            let mut q = if i == 0 { start[nt - 1] as f32 } else { 1.0 };
            let dq = if i == 0 { steps[nt - 1] as f32 } else { 0.0 };
            let mut lo = s.svf[i as usize][0];
            let mut bd = s.svf[i as usize][1];
            for k in 0..nn {
                lo = bd * ff + lo;
                let hi = y[k] - (bd * q + lo);
                bd = hi * ff + bd;
                y[k] = if !use_ga {
                    (lo * gl + bd * gb) + hi * gh
                } else {
                    (lo * ga_refs[0][k] + bd * ga_refs[1][k]) + hi * ga_refs[2][k]
                };
                q += dq;
                ff += df;
            }
            s.svf[i as usize][0] = lo;
            s.svf[i as usize][1] = bd;
        }
    } else {
        let lp = d.type_ == 1;
        for i in 0..=d.n {
            let mut a = start[2 * i as usize];
            let mut b = start[2 * i as usize + 1];
            let da = f(steps[2 * i as usize]);
            let db = f(steps[2 * i as usize + 1]);
            let mut yy = s.st[i as usize][0];
            let mut v = s.st[i as usize][1];
            for k in 0..nn {
                let xv = y[k] as f64;
                v += (xv - yy) * a;
                yy += v;
                v *= b;
                y[k] = if lp { yy as f32 } else { (xv - yy) as f32 };
                a += da;
                b += db;
            }
            s.st[i as usize][0] = yy;
            s.st[i as usize][1] = v;
        }
    }
    finish_filter(d.os2, m, y, out);
}

/// One chorus tap (C++ `Chorus::Tap`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ChorusTap {
    pub ch: i32,
    pub gl: f32,
    pub gr: f32,
    pub phase: u32,
    pub inc: u32,
    pub p3: f32,
    pub p8: f32,
    pub p9: f32,
    pub p10: f32,
}

/// The effects unit / chorus (C++ `Chorus`, §7.3).
#[derive(Debug, Clone, PartialEq)]
pub struct Chorus {
    pub taps: Vec<ChorusTap>,
    pub maxdelay: i32,
    pub hl: Vec<f64>,
    pub hr: Vec<f64>,
    pub mask: i32,
    pub wpos: i32,
    /// consecutive zero input samples
    pub zero_run: i64,
}

impl Default for Chorus {
    fn default() -> Self {
        Self {
            taps: Vec::new(),
            maxdelay: 8,
            hl: Vec::new(),
            hr: Vec::new(),
            mask: 0,
            wpos: 0,
            zero_run: 1 << 30,
        }
    }
}

impl Chorus {
    const TABLE: [f64; 20] = [
        0.967, 1.039, 1.021, 0.1013, 0.977, 1.033, 0.997, 0.971, 1.061, 0.947, 1.031, 0.1009, 1.063, 0.953, 0.991, 1.049, 0.983, 1.051, 1.019, 1.069,
    ];

    /// Builds the taps and the ring from the unit's knob values (C++ `build`).
    pub fn build(&mut self, p: &[i32], fxrate: f64, max_block: i32) {
        let n = p[0].max(1);
        let depth = f(p[1] as f64 * 0.0009765625) as f32;
        let speed = f(p[2] as f64 * 0.0009765625) as f32;
        let dly = f(p[3] as f64 / 128.0) as f32;
        let spread = f(p[4] as f64 / 128.0) as f32;
        let cross = f(p[5] as f64 / 128.0) as f32;
        let vol = f(p[6] as f64 / 128.0) as f32;
        let a = f((11.0f64.powf(depth as f64) - 1.0) * (1092.5 / 10.0));
        let b = 2147483648.0
            / (f(101.0f64.powf(f(1.0f32 as f64 - speed as f64) as f64) - 1.0) * 75000.0 + 50000.0)
            * 500.0;
        let cc = f((11.0f64.powf(dly as f64) - 1.0) * (4410.0 / 10.0));
        let s = f(f(1001.0f64.powf(spread as f64) - 1.0) / 1000.0f32 as f64);
        let mix = |x: f64, y: f64| x * s + y * (1.0 - s);
        let fsr = f(44100.0 / fxrate);
        self.taps.clear();
        let mut sumabs = 0f32;
        let mut mx = 0f32;
        for i in 0..2 * n {
            let mut t = ChorusTap::default();
            let ff;
            let mut ph;
            if i < n {
                ff = i as f32;
                t.ch = 0;
                ph = 0u32;
            } else {
                ff = (2 * n - 1 - i) as f32;
                t.ch = 1;
                ph = 0x80000000u32;
            }
            let w = 1.0f32 - ff / n as f32;
            let r = f(Self::TABLE[i as usize % 20]) as f32;
            let dv = f(mix((r * r) as f64, 1.0)) as f32;
            let mut gl = 1.0f32;
            let mut gr = cross * w;
            if t.ch != 0 {
                std::mem::swap(&mut gl, &mut gr);
            }
            sumabs = f(sumabs as f64 + gl.abs() as f64 + gr.abs() as f64) as f32;
            let mut p0 = a as f32 * w + 10.0f32;
            let d11 = mix(b * dv as f64 / p0 as f64, b / (a as f32 + 10.0f32) as f64);
            let mut p3 = f(mix(((cc as f32 * w) * dv) as f64, cc as f64)) as f32;
            let inner = (((w * s as f32) * 2147483648.0f32) as f64) as f32 / 256.0f32;
            ph = ph.wrapping_add(((rnd(inner as f64) as u64) << 8) as u32);
            t.inc = rnd(d11 * fsr) as u32;
            p0 /= fsr as f32;
            let mut t3 = p3 / fsr as f32;
            if !(t3 > 8.0f32) {
                t3 = 8.0f32;
            }
            p3 = p0 + t3;
            if p3 + p0 > mx {
                mx = p3 + p0;
            }
            let q = ((p0 * 4.0f32) as f64).sqrt();
            t.gl = gl;
            t.gr = gr;
            t.phase = ph;
            t.p3 = p3;
            t.p8 = f(q / 2147483648.0) as f32;
            t.p9 = f(q) as f32;
            t.p10 = f(q / 2.0) as f32;
            self.taps.push(t);
        }
        let q = f(1001.0f64.powf((1.0f32 - 1.0f32 / sumabs) as f64) - 1.0) as f32;
        let norm = (1.0f32 - q / 1000.0f32) * vol;
        for t in &mut self.taps {
            t.gl *= norm;
            t.gr *= norm;
        }
        self.maxdelay = rnd(mx as f64) as i32 + 8;
        let mut size = 1i32;
        while size < self.maxdelay + 8 + max_block {
            size <<= 1;
        }
        self.hl = vec![0.0; size as usize];
        self.hr = vec![0.0; size as usize];
        self.mask = size - 1;
        self.wpos = 0;
    }

    /// Adds the chorus output to (yl, yr) for an FX bus block (C++ `process`).
    pub fn process(&mut self, xl: &[f64], xr: &[f64], n: usize, yl: &mut [f64], yr: &mut [f64]) {
        for i in 0..n {
            let at = ((self.wpos + i as i32) & self.mask) as usize;
            self.hl[at] = xl[i];
            self.hr[at] = xr[i];
            self.zero_run = if xl[i] == 0.0 && xr[i] == 0.0 { self.zero_run + 1 } else { 0 };
        }
        if self.zero_run >= n as i64 + self.maxdelay as i64 + 2 {
            self.advance(n);
            self.wpos = (self.wpos + n as i32) & self.mask;
            return;
        }
        for ti in 0..self.taps.len() {
            let t = self.taps[ti];
            let mut ph = t.phase;
            let h: &[f64] = if t.ch != 0 { &self.hr } else { &self.hl };
            for i in 0..n {
                let sp = ph as i32;
                let prod = sp as f32 * t.p8;
                let mut v = f((prod as f64).abs() - t.p10 as f64);
                v = f(v * (t.p9 as f64 - v.abs()) + t.p3 as f64);
                ph = ph.wrapping_add(t.inc);
                let k = v as i32;
                let a = h[((self.wpos + i as i32 - k) & self.mask) as usize];
                let b = h[((self.wpos + i as i32 - k - 1) & self.mask) as usize];
                let smp = f(a) + (v - k as f32 as f64) * f(b - a);
                yl[i] += smp * t.gl as f64;
                yr[i] += smp * t.gr as f64;
            }
            self.taps[ti].phase = ph;
        }
        self.wpos = (self.wpos + n as i32) & self.mask;
    }

    /// Moves every tap's LFO by n samples (C++ `advance`).
    pub fn advance(&mut self, n: usize) {
        for t in &mut self.taps {
            t.phase = t.phase.wrapping_add((t.inc as u64 * n as u64) as u32);
        }
    }
}

/// One 3-band EQ band (C++ `EQBand`, §7.6): a biquad with an activity countdown.
#[derive(Debug, Clone, PartialEq)]
pub struct EqBand {
    pub c: [f64; 5],
    pub st: [f64; 8],
    pub active: i64,
}

impl Default for EqBand {
    fn default() -> Self {
        Self { c: [0.0; 5], st: [0.0; 8], active: -1 }
    }
}

impl EqBand {
    /// b = level, frequency, width, type (C++ `build`).
    pub fn build(&mut self, b: &[i32; 4], fxrate: f64) {
        let level = b[0];
        let freq = b[1];
        let width = b[2];
        let typ = b[3];
        let kind = typ + 6;
        let gain_db = f(f(level as f32 as f64) * f(0.01)) as f32 as f64;
        let fr = f(freq as f64 * 1.52587890625e-05);
        let mut hz = f(f(101.0f64.powf(fr) - 1.0) * 159.9 + 10.0);
        let w = f(width as f64 * 1.52587890625e-05);
        let nyq = f(fxrate * 0.4999);
        if hz > nyq {
            hz = nyq;
        }
        let om = hz * (6.283185307179586 / fxrate);
        let sn = om.sin();
        let cs = om.cos();
        let a = 10.0f64.powf(f(gain_db) * 0.025);
        let (b0, b1, b2, a1, a2);
        if kind == 7 {
            let q = f(1001.0f64.powf(w) - 1.0);
            let al = sn / ((q * 0.0999 + 0.1) * 2.0);
            let dd = 1.0 / (al / a + 1.0);
            a1 = dd * cs * -2.0;
            a2 = dd * (1.0 - al / a);
            b1 = a1;
            b0 = dd * (al * a + 1.0);
            b2 = dd * (1.0 - al * a);
        } else {
            let beta = ((a * a + 1.0) / (w * 1.9 + 0.1) - (a - 1.0) * (a - 1.0)).sqrt() * sn;
            let t = (a - 1.0) * cs;
            if kind == 6 {
                let dd = 1.0 / (a + 1.0 + t + beta);
                a1 = dd * ((a - 1.0) + (a + 1.0) * cs) * -2.0;
                a2 = dd * ((a + 1.0 + t) - beta);
                b1 = dd * a * 2.0 * ((a - 1.0) - (a + 1.0) * cs);
                b0 = dd * a * ((a + 1.0 - t) + beta);
                b2 = dd * a * ((a + 1.0 - t) - beta);
            } else {
                let dd = 1.0 / ((a + 1.0 - t) + beta);
                a1 = dd * ((a - 1.0) - (a + 1.0) * cs) * 2.0;
                a2 = dd * ((a + 1.0 - t) - beta);
                b1 = dd * a * -2.0 * ((a - 1.0) + (a + 1.0) * cs);
                b0 = dd * a * (a + 1.0 + t + beta);
                b2 = dd * a * ((a + 1.0 + t) - beta);
            }
        }
        self.c = [b0, b1, b2, a1, a2];
        self.active = if level != 0 { -1 } else { (fxrate as i64) / 5 };
        self.st = [0.0; 8];
    }

    pub fn process(&mut self, l: &mut [f64], r: &mut [f64], n: usize) {
        if self.active == 0 {
            return;
        }
        let [b0, b1, b2, a1, a2] = self.c;
        for k in 0..2 {
            let mut x1 = self.st[k];
            let mut x2 = self.st[2 + k];
            let mut y1 = self.st[4 + k];
            let mut y2 = self.st[6 + k];
            let x = if k == 0 { &mut *l } else { &mut *r };
            for i in 0..n {
                let xi = x[i] as f32 as f64;
                let yi = xi * b0 + ((x1 * b1 - y2 * a2) + x2 * b2) - y1 * a1;
                x[i] = yi as f32 as f64;
                x2 = x1;
                x1 = xi;
                y2 = y1;
                y1 = yi;
            }
            self.st[k] = x1;
            self.st[2 + k] = x2;
            self.st[4 + k] = y1;
            self.st[6 + k] = y2;
        }
        for v in &mut self.st {
            *v = flush32(*v);
        }
        if self.active > 0 {
            self.active -= n as i64;
            if self.active < 1 {
                self.active = 0;
                self.st = [0.0; 8];
            }
        }
    }
}

/// The shared plate reverb (C++ `Reverb`, §7.5).
#[derive(Debug, Clone, PartialEq)]
pub struct Reverb {
    pub wet: f64,
    pub c_lc: f64,
    pub c_hc: f64,
    pub c_damp: f64,
    pub c_in: f64,
    pub c_ap1: f64,
    pub c_ap2: f64,
    pub g: f64,
    pub c48: f64,
    pub c44: f64,
    pub l: [i32; 12],
    pub tl: [i32; 7],
    pub tr: [i32; 7],
    pub buf: [Vec<f64>; 12],
    pub pos: [i32; 12],
    pub pre: Vec<f64>,
    pub pp: i32,
    pub s10: f64,
    pub s14: f64,
    pub s18: f64,
    pub s3c: f64,
    pub s40: f64,
    pub s4c: f64,
    pub s50: f64,
    pub s54: f64,
    pub s58: f64,
    pub quiet_in: i64,
    pub last_peak: f64,
    pub bypassed: bool,
    pub rate: i32,
}

impl Default for Reverb {
    fn default() -> Self {
        Self {
            wet: 0.0,
            c_lc: 0.0,
            c_hc: 1.0,
            c_damp: 1.0,
            c_in: 0.0,
            c_ap1: 0.0,
            c_ap2: 0.0,
            g: 0.0,
            c48: 0.0,
            c44: 0.0,
            l: [0; 12],
            tl: [0; 7],
            tr: [0; 7],
            buf: std::array::from_fn(|_| Vec::new()),
            pos: [0; 12],
            pre: Vec::new(),
            pp: 0,
            s10: 0.0,
            s14: 0.0,
            s18: 0.0,
            s3c: 0.0,
            s40: 0.0,
            s4c: 0.0,
            s50: 0.0,
            s54: 0.0,
            s58: 0.0,
            quiet_in: 0,
            last_peak: 0.0,
            bypassed: false,
            rate: 44100,
        }
    }
}

impl Reverb {
    const LINES: [i64; 12] = [142, 107, 379, 277, 672, 4453, 1800, 3720, 908, 4217, 2656, 3163];
    const TAPS_L: [i64; 7] = [266, 2974, 1913, 2496, 1690, 187, 1566];
    const TAPS_R: [i64; 7] = [353, 3627, 1728, 3173, 1811, 335, 621];
    const COLOUR: [f64; 5] = [0.2, 0.6, 1.0, 1.5, 3.0];

    fn muldiv(a: i64, b: i64, c: i64) -> i64 {
        let q = a * b;
        if q >= 0 { q / c } else { -((-q) / c) }
    }

    /// Builds from the reverb block r (9 ints), the tempo flag, rate and bpm.
    pub fn build(&mut self, r: &[i32; 9], tempo: i32, fxrate: f64, bpm: f64) {
        let lc_i = r[0];
        let hc_i = r[1];
        let pre_i = r[2];
        let room = r[3];
        let dif = r[4];
        let dec = r[5];
        let damp_i = r[6];
        let col = r[7];
        let wet_i = r[8];
        let rate = fxrate as i64;
        self.rate = rate as i32;
        self.quiet_in = 0;
        self.last_peak = 0.0;
        self.bypassed = false;
        let lc = if lc_i == 19 { 0.0 } else { lc_i as f64 };
        let hc = if hc_i == 221 { 0.0 } else { hc_i as f64 };
        let damp = if damp_i == 221 { 0.0 } else { damp_i as f64 };
        let pre_s = if tempo != 0 { rnd(pre_i as f64 * rate as f64 * 0.3125 / bpm) } else { rnd(pre_i as f64 * rate as f64 / 384.0) };
        let decay = f(dec as f64 * rate as f64 / 10.0);
        self.wet = f(wet_i as f64 * 0.00390625);
        let f17 = f(1.0 / rate as f64);
        let half = f(rate as f64 * 0.5);
        if lc == 0.0 {
            self.c_lc = 0.0;
        } else {
            let t = f((lc.min(half) * PI * f17).tan());
            self.c_lc = f((t - 1.0) / (t + 1.0));
        }
        let lp = |v: f64| {
            if v == 0.0 {
                return 1.0;
            }
            let x = f(2.0 - (v.min(half) * 628.3185307179587 * f17).cos());
            f(1.0 - (x - (x * x - 1.0).sqrt()))
        };
        self.c_hc = lp(hc);
        self.c_damp = lp(damp);
        let sc = Reverb::muldiv(rate, (room + 15) as i64, 115);
        for i in 0..12 {
            self.l[i] = 1i64.max(Reverb::muldiv(Self::LINES[i], sc, 20000)) as i32;
        }
        for i in 0..7 {
            self.tl[i] = Reverb::muldiv(Self::TAPS_L[i], sc, 20000) as i32;
            self.tr[i] = Reverb::muldiv(Self::TAPS_R[i], sc, 20000) as i32;
        }
        let dv = f(dif as f64 * 0.01);
        let f13 = f(f17 * 0.5);
        if dv == 0.0 {
            self.c_in = 0.0;
            self.c_ap1 = 0.0;
            self.c_ap2 = 0.0;
        } else {
            let e = |a: i64, b: i64, k: f64| f((0.001f64.ln() * f((a + b) as f64 * f13) / (dv * k)).exp());
            self.c_in = e(self.l[0] as i64, self.l[1] as i64, 0.07);
            self.c_ap1 = e(self.l[4] as i64, self.l[8] as i64, 0.35);
            self.c_ap2 = e(self.l[6] as i64, self.l[10] as i64, 0.51);
        }
        let ssum = (self.l[5] + self.l[7] + self.l[9] + self.l[11]) as f64;
        let ln001 = 0.001f64.ln();
        self.g = f((ln001 * ssum / decay).exp().powf(0.25));
        let fc = if (0..=4).contains(&col) { Self::COLOUR[col as usize] } else { 1.0 };
        let mut r2 = f((ln001 * ssum / f(decay * fc)).exp().powf(0.25) / self.g);
        self.c48 = f((r2 - 1.0) * 0.5);
        if r2 > 1.0 {
            r2 = 1.0;
        }
        let t = f((500.0 * PI * f17).tan());
        self.c44 = f((t - r2) / (t + r2));
        for i in 0..12 {
            self.buf[i] = vec![0.0; self.l[i] as usize];
            self.pos[i] = 0;
        }
        self.pre = vec![0.0; 1i64.max(pre_s) as usize];
        self.pp = 0;
        self.s10 = 0.0;
        self.s14 = 0.0;
        self.s18 = 0.0;
        self.s3c = 0.0;
        self.s40 = 0.0;
        self.s4c = 0.0;
        self.s50 = 0.0;
        self.s54 = 0.0;
        self.s58 = 0.0;
    }

    pub fn clear(&mut self) {
        for b in &mut self.buf {
            b.fill(0.0);
        }
        self.pre.fill(0.0);
        self.s10 = 0.0;
        self.s14 = 0.0;
        self.s18 = 0.0;
        self.s3c = 0.0;
        self.s40 = 0.0;
        self.s4c = 0.0;
        self.s50 = 0.0;
        self.s54 = 0.0;
        self.s58 = 0.0;
    }

    fn ap(&mut self, i: usize, v: f64, c: f64) -> f64 {
        let p = self.pos[i] as usize;
        let w = self.buf[i][p] - c * v;
        self.buf[i][p] = c * w + v;
        self.pos[i] = if p > 0 { p as i32 - 1 } else { self.l[i] - 1 };
        w
    }

    fn dl(&mut self, i: usize, v: f64) -> f64 {
        let p = self.pos[i] as usize;
        let r = self.buf[i][p];
        self.buf[i][p] = v;
        self.pos[i] = if p > 0 { p as i32 - 1 } else { self.l[i] - 1 };
        r
    }

    fn tap(&self, i: usize, off: i32) -> f64 {
        let k = off + self.pos[i];
        self.buf[i][if k >= self.l[i] { k - self.l[i] } else { k } as usize]
    }

    /// x: mono input; adds wet·output to (ol, or) (C++ `process`).
    pub fn process(&mut self, xl: &[f64], xr: &[f64], n: usize, ol: &mut [f64], orr: &mut [f64]) {
        let in_zero = (0..n).all(|s| xl[s] + xr[s] == 0.0);
        self.quiet_in = if in_zero { self.quiet_in + n as i64 } else { 0 };
        if !in_zero {
            self.bypassed = false;
        } else if !self.bypassed && self.quiet_in > 2 * self.rate as i64 && self.last_peak < 1e-9 {
            self.bypassed = true;
            self.clear();
        }
        if self.bypassed {
            return;
        }
        let (g, c_hc, c_lc, c_in, c_ap1, c_ap2, c44, c48, c_damp, wet) =
            (self.g, self.c_hc, self.c_lc, self.c_in, self.c_ap1, self.c_ap2, self.c44, self.c48, self.c_damp, self.wet);
        let mut peak = 0.0f64;
        let t1 = 1.0 - g;
        let w74 = t1 * 0.6 + g;
        let w6c = t1 * 0.25 + g;
        let w78 = t1 * 0.7 + g;
        let w68 = t1 * 0.2 + g;
        let w70 = t1 * 0.5 + g;
        let plen = self.pre.len() as i32;
        for s in 0..n {
            let x = xl[s] + xr[s];
            let mut a = ((x + 1e-30) - self.s10) * c_hc + self.s10;
            self.s10 = a;
            let h = (a - self.s14) * c_lc + self.s18;
            self.s18 = a;
            self.s14 = h;
            if c_lc != 0.0 {
                a = (a - h) * 0.5 + 1e-30;
            }
            for i in 0..4 {
                a = self.ap(i, a, c_in);
            }
            let z = self.pre[self.pp as usize];
            self.pre[self.pp as usize] = a;
            self.pp = if self.pp > 0 { self.pp - 1 } else { plen - 1 };
            // half 1
            let mut u = self.buf[11][self.pos[11] as usize] * g;
            let mut ff = (u - self.s50) * c44 + self.s4c;
            self.s4c = u;
            self.s50 = ff;
            let mut v = (((ff + u) * c48 + u + z) - self.s3c) * c_damp + self.s3c;
            self.s3c = v;
            let mut w = self.ap(4, v, c_ap1);
            let mut rr = self.dl(5, w) * g;
            let mut w2 = self.ap(6, rr, c_ap2);
            {
                let p = self.pos[7] as usize;
                self.buf[7][p] = w2;
                self.pos[7] = if p > 0 { p as i32 - 1 } else { self.l[7] - 1 };
            }
            // half 2
            u = self.buf[7][self.pos[7] as usize] * g;
            ff = (u - self.s58) * c44 + self.s54;
            self.s54 = u;
            self.s58 = ff;
            v = (((ff + u) * c48 + u + z) - self.s40) * c_damp + self.s40;
            self.s40 = v;
            w = self.ap(8, v, c_ap1);
            rr = self.dl(9, w) * g;
            w2 = self.ap(10, rr, c_ap2);
            {
                let p = self.pos[11] as usize;
                self.buf[11][p] = w2;
                self.pos[11] = if p > 0 { p as i32 - 1 } else { self.l[11] - 1 };
            }
            let out_l = (((self.tap(9, self.tl[0]) - w6c * self.tap(9, self.tl[1])) - w78 * self.tap(10, self.tl[2]))
                - w68 * self.tap(11, self.tl[3]))
                + w74 * self.tap(5, self.tl[4])
                + self.tap(6, self.tl[5])
                + w70 * self.tap(7, self.tl[6]);
            let out_r = ((((w6c * self.tap(5, self.tr[1]) + self.tap(5, self.tr[0])) - w78 * self.tap(6, self.tr[2]))
                - w68 * self.tap(7, self.tr[3]))
                - w74 * self.tap(9, self.tr[4]))
                + self.tap(10, self.tr[5])
                + w70 * self.tap(11, self.tr[6]);
            ol[s] += out_l * wet;
            orr[s] += out_r * wet;
            peak = peak.max((out_l * wet).abs() + (out_r * wet).abs());
        }
        self.last_peak = peak;
    }
}

/// The output DC blocker (C++ `DCBlock`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DcBlock {
    pub a: f64,
    pub b: f64,
    pub st: [f64; 4],
}

impl DcBlock {
    pub fn build(&mut self, fs: f64) {
        self.a = f(1.0070234999999998 / fs);
        self.b = f(0.96);
        self.st = [0.0; 4];
    }

    pub fn process(&mut self, l: &mut [f64], r: &mut [f64], n: usize) {
        for c in 0..2 {
            let mut s = self.st[2 * c];
            let mut v = self.st[2 * c + 1];
            let x = if c == 0 { &mut *l } else { &mut *r };
            for i in 0..n {
                let xi = x[i] as f32 as f64;
                v += (xi - s) * self.a;
                s += v;
                v *= self.b;
                x[i] = (xi - s) as f32 as f64;
            }
            self.st[2 * c] = s;
            self.st[2 * c + 1] = v;
        }
    }
}

/// A running point curve (C++ `EnvSt`): the stage machine that walks a
/// `Curve`'s points with its knobs.
#[derive(Debug, Clone, PartialEq)]
pub struct EnvSt {
    pub c: Curve,
    pub ttime: f64,
    pub knobs: [f64; 4],
    pub out: f64,
    pub stage: i32,
    pub idx: i32,
    pub sub: i32,
    pub phase: f64,
    pub rate: f64,
    pub start: f64,
    pub delta: f64,
    pub mod_: f64,
    pub susmod: f64,
    pub hold: bool,
}

impl Default for EnvSt {
    fn default() -> Self {
        Self {
            c: Curve::default(),
            ttime: 0.0,
            knobs: [1.0, 1.0, 0.0, 1.0],
            out: 0.0,
            stage: 9,
            idx: 0,
            sub: 9,
            phase: 0.0,
            rate: 0.0,
            start: 0.0,
            delta: 0.0,
            mod_: 0.0,
            susmod: 0.0,
            hold: false,
        }
    }
}

impl EnvSt {
    pub fn setup(&mut self, curve: &Curve, tt: f64, k0: f64, k1: f64, k2: f64, k3: f64) {
        self.c = curve.clone();
        self.ttime = tt;
        self.knobs = [f(k0), f(k1), f(k2), f(k3)];
        self.out = 0.0;
        self.stage = 9;
        self.idx = 0;
        self.sub = 9;
        self.phase = 0.0;
        self.rate = 0.0;
        self.start = 0.0;
        self.delta = 0.0;
        self.mod_ = 0.0;
        self.susmod = 0.0;
        self.hold = false;
    }

    pub fn init(&mut self) {
        if !self.c.on || self.c.pts.is_empty() {
            self.stage = 9;
            self.sub = 9;
            self.start = 0.0;
            self.delta = 0.0;
            self.out = 0.0;
            return;
        }
        self.idx = 0;
        self.mod_ = 0.0;
        self.stage = if self.c.decay < 0 { 3 } else { 1 };
        if self.c.pts[0].dt == 0.0 {
            self.rate = 1.0;
            self.phase = 1.0;
        } else {
            self.rate = self.ttime / self.c.pts[0].dt;
            self.phase = 0.0;
        }
        self.sub = self.stage;
        self.start = f(self.c.level(0, self.mod_, self.c.clamp));
        self.delta = 0.0;
        self.out = self.start;
        self.hold = self.c.zeroloop;
    }

    pub fn apply_knobs(&mut self) {
        self.susmod = if self.c.sus < 0 { 0.0 } else { self.knobs[2] };
        self.hold = self.hold || self.knobs[1] <= 0.0;
        if self.stage >= 2 {
            self.mod_ = self.susmod;
        }
        if self.c.on && !self.c.pts.is_empty() {
            self.out = f(self.c.level(0, self.mod_, self.c.clamp));
        }
    }

    pub fn process(&mut self, adv: f64) {
        let n = self.c.pts.len() as i32;
        if !(self.idx >= 0 && self.idx <= n - 1) {
            return;
        }
        self.phase += adv * self.rate;
        let mut guard = 0;
        while self.phase >= 1.0 && {
            guard += 1;
            guard < 100000
        } {
            if self.rate == 0.0 {
                self.phase = adv;
            } else {
                self.phase = (self.phase - 1.0) / self.rate;
            }
            self.start = f(self.c.level(self.idx, self.mod_, self.c.clamp));
            let mut stop = false;
            if self.idx < self.c.endpt || self.c.endpt < 0 || self.stage > 5 {
                if self.c.decay >= 0 && self.idx >= self.c.decay && self.sub < 3 {
                    self.stage = self.stage.max(3);
                    self.sub = 3;
                    self.mod_ = self.susmod;
                }
                if self.idx < n - 1 {
                    self.idx += 1;
                } else {
                    self.stage = 9;
                    stop = true;
                }
            } else if self.c.loop_ < 0 {
                stop = true;
            } else {
                self.sub = 4;
                self.idx = self.c.loop_ + 1;
                stop = self.hold;
            }
            self.delta = f(self.c.level(self.idx, self.mod_, self.c.clamp) - self.start);
            if !stop {
                let ki = (if self.stage > 2 { 1 } else { 0 }) + (if self.stage >= 6 && self.c.sus >= 0 { 2 } else { 0 });
                let dur = (if self.idx >= 0 && self.idx < n { f(self.c.pts[self.idx as usize].dt) } else { 0.0 }) * self.knobs[ki as usize];
                if dur <= 0.0 {
                    self.rate = 1.0;
                    self.phase += 1.0;
                } else {
                    self.rate = self.ttime / dur;
                    self.phase *= self.rate;
                }
            } else {
                self.phase = 0.0;
                self.rate = 0.0;
            }
        }
        if self.delta == 0.0 {
            self.out = self.start;
        } else {
            let fr = if self.idx >= 0 && self.idx < n { f(self.c.shape(self.idx, self.phase)) } else { 0.0 };
            self.out = f(f(self.start) + fr * f(self.delta));
        }
    }

    pub fn release(&mut self) {
        if self.stage >= 6 {
            return;
        }
        if self.c.sus >= 0 {
            self.idx = self.c.sus;
            let lv = self.c.level(self.idx, self.mod_, false);
            self.mod_ = f(self.mod_ + (self.out - lv));
            self.phase = 1.0;
            self.sub = 6;
        }
        self.stage = 6;
        if self.rate == 0.0 {
            self.phase = 1.0;
        }
    }
}

/// A running LFO (C++ `LfoSt`): an `EnvSt` driving a phase through `LfoWave`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LfoSt {
    pub env: EnvSt,
    pub wave: LfoWave,
    pub phase: u32,
    pub inc: i64,
    pub out: f64,
    pub on: bool,
}

impl LfoSt {
    pub fn process(&mut self, adv: f64) {
        let mut adv2 = adv;
        if self.env.idx == 0 && self.env.stage < 9 && self.env.phase < 1.0 {
            let x = if self.env.rate != 0.0 { adv + (self.env.phase - 1.0) / self.env.rate } else { adv };
            adv2 = if x > 0.0 { x } else { 0.0 };
        }
        self.env.process(adv);
        if self.env.idx != 0 || self.env.stage > 8 || self.env.phase >= 1.0 {
            self.phase = self.phase.wrapping_add(rnd(adv2 * self.inc as f64) as u32);
            self.out = f(self.env.out) * f(self.wave.value(self.phase));
        }
    }
}

/// One articulator's running state (C++ `ArtSt`): base + maps, then the
/// envelope and LFO combined by the articulator's mode.
#[derive(Debug, Clone, PartialEq)]
pub struct ArtSt {
    pub mode: i32,
    pub base: f64,
    pub envdepth: f64,
    pub lfodepth: f64,
    pub env: EnvSt,
    pub lfo: LfoSt,
    pub stat: f64,
    pub tabs: [f64; 2],
    pub ntabs: i32,
    pub out: f64,
    pub first: bool,
    pub rel_mult: f64,
}

impl Default for ArtSt {
    fn default() -> Self {
        Self {
            mode: 0,
            base: 0.0,
            envdepth: 0.0,
            lfodepth: 0.0,
            env: EnvSt::default(),
            lfo: LfoSt::default(),
            stat: 0.0,
            tabs: [0.0; 2],
            ntabs: 0,
            out: 0.0,
            first: true,
            rel_mult: 1.0,
        }
    }
}

impl ArtSt {
    pub fn combine(&self, a: f64, b: f64) -> f64 {
        if self.mode == 0 {
            (f(a) as f32 * f(b) as f32) as f64
        } else {
            (f(a) as f32 + f(b) as f32) as f64
        }
    }

    pub fn active(&self) -> bool {
        self.env.c.on || self.lfo.on || self.ntabs > 0
    }

    pub fn finished(&self) -> bool {
        self.env.stage.min(self.lfo.env.stage) >= 9
    }

    pub fn tick(&mut self) {
        let adv = if self.first { 0.0 } else { 1.0 };
        self.first = false;
        let mut o = self.stat;
        for i in 0..self.ntabs as usize {
            o = self.combine(o, self.tabs[i]);
        }
        if self.env.c.on {
            self.env.process(adv);
            o = if self.mode == 1 {
                (f(o) as f32 + f(self.env.out) as f32 * f(self.envdepth) as f32) as f64
            } else {
                (f(o) as f32 * f(self.env.out) as f32 * f(self.envdepth) as f32) as f64
            };
        }
        if self.lfo.on {
            self.lfo.process(adv);
            o = if self.mode == 1 {
                (f(o) as f32 + f(self.lfo.out) as f32 * f(self.lfodepth) as f32) as f64
            } else {
                (f(o) as f32 * (f(self.lfo.out) as f32 * f(self.lfodepth) as f32 * 2.0f32 + 1.0f32)) as f64
            };
        }
        self.out = o;
    }

    pub fn release(&mut self) {
        let rm = f(self.rel_mult) as f32;
        self.env.knobs[3] = (f(self.env.knobs[3]) as f32 * rm) as f64;
        self.lfo.env.knobs[3] = (f(self.lfo.env.knobs[3]) as f32 * rm) as f64;
        self.env.release();
        self.lfo.env.release();
    }
}

/// One unison lane's parameters (C++ `Uni`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Uni {
    pub pan: f32,
    pub vol: f32,
    pub det: f32,
    pub phase: f32,
    pub envvar: f32,
    pub x: f64,
    pub sub: bool,
}

impl Default for Uni {
    fn default() -> Self {
        Self { pan: 0.5, vol: 1.0, det: 1.0, phase: 0.0, envvar: 1.0f32 / 128.0, x: 0.5, sub: false }
    }
}

/// Unison detune factors per type (`kUniDet`).
pub const K_UNI_DET: [[f64; 9]; 4] = [
    [0.877, 1.069, 0.929, 1.181, 1.031, 1.129, 0.887, 1.117, 0.977],
    [0.877, 1.069, 0.929, 1.181, 1.031, 1.129, 0.887, 1.117, 0.977],
    [1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0],
    [0.890472, 1.076426, 0.911577, 1.102536, 1.034126, 1.166861, 0.853971, 1.206273, 1.0],
];

/// Unison envelope-variation factors (`kUniEnv`).
pub const K_UNI_ENV: [f64; 9] = [0.9877, 1.0069, 0.9929, 1.0181, 1.0031, 1.0129, 0.9887, 1.0117, 0.9977];

const LN2_1200: f64 = std::f64::consts::LN_2 / 1200.0;

/// Per-voice unison parameters in creation order (C++ `unisonParams`,
/// TriggerVoice §6.3): the order is clamped to 1…9, the sub layer doubles it.
pub fn unison_params(s: &StateRaw) -> Vec<Uni> {
    let n = s.mget(173).clamp(1, 9);
    let pan = s.mget(174);
    let volk = s.mget(175) as f32 * f(1.0 / 128.0) as f32;
    let pit = s.mget(176);
    let sub = s.mget(177);
    let phk = s.mget(178) as f32 * f(1.0 / 128.0) as f32;
    let ev = s.mget(179);
    let alt = s.b4f7at(8);
    let px = (pit as f32 * f(1.0 / 256.0) as f32) as f64;
    let dd = if alt == 0 {
        f((px * 11.0f64.ln()).exp() - 1.0) * 5.0 * LN2_1200
    } else {
        f((px * 41.0f64.ln()).exp() - 1.0) * 1.875 * LN2_1200
    };
    let d = f(dd);
    let mut w = f(1.0 / n as f64);
    if n > 1 {
        w = f(1.0 - f(((1.0 - w) * 3.0f64.ln()).exp() - 1.0) * f(0.5));
    }
    let mut ws = [w as f32, 0.0f32];
    let mut nw: i32 = 1;
    if sub != 0 {
        let sk = sub as f32 * f(1.0 / 128.0) as f32;
        ws[0] = (w * (1.0 - sk as f64)) as f32;
        ws[1] = (w * sk as f64) as f32;
        nw = 2;
    }
    let mut res = Vec::new();
    for pas in 0..nw {
        for e in 0..n {
            let wv = ws[pas as usize];
            let mut u = Uni::default();
            if n == 1 {
                u.pan = 0.5;
                u.vol = wv;
                u.det = 1.0;
                u.phase = 0.0;
                u.x = 0.5;
                u.envvar = f(1.0 / 128.0) as f32;
            } else {
                u.phase = (e as f32 / n as f32) * phk;
                let b3 = e as f32 / (n - 1) as f32;
                u.x = b3 as f64;
                let x = b3 * 2.0f32 - 1.0f32;
                let u50 = x * f(1.0 / 256.0) as f32;
                u.pan = f((u50 * pan as f32) as f64 + 0.5) as f32;
                let ax = x.abs();
                let u58 = if alt != 0 && n == 2 { wv } else { (wv * 2.0f32) * (1.0f32 - ax) };
                u.vol = wv * volk + u58 * (1.0f32 - volk);
                let mut sx = ax;
                if e & 1 != 0 {
                    sx = -sx;
                }
                if alt != 0 && (n & 1) != 0 && n < 2 * e {
                    sx = -sx;
                }
                let row = K_UNI_DET[if (0..4).contains(&alt) { alt as usize } else { 0 }];
                let x4c = sx * f(row[((e + pas) % 9) as usize]) as f32;
                u.det = f(((x4c as f64) * d).exp()) as f32;
                if alt == 3 {
                    let p2 = (phk * phk) as f64;
                    let mut dv = p2 * p2;
                    dv = dv * (u.det * 100000.0f32) as f64 * dv;
                    if pas > 0 {
                        dv *= 0.5;
                    }
                    u.phase = if dv.abs() < 4503599627370496.0 { f(dv - dv.trunc()) as f32 } else { 0.0 };
                }
                let inner = ((ax as f64) - 0.5) * ev as f64 * f(K_UNI_ENV[((e + pas) % 9) as usize]) * f(1.0 / 128.0) + 1.0;
                u.envvar = f(inner * f(1.0 / 128.0)) as f32;
            }
            if pas > 0 {
                u.det *= 0.5;
                u.sub = true;
            }
            res.push(u);
        }
    }
    res
}

/// One operator's per-voice render state (C++ `OpV`): the fields the block
/// reader uses plus the matrix, pluck and modulation state of the struct.
#[derive(Debug, Clone, PartialEq)]
pub struct OpV {
    pub active: bool,
    pub persample: bool,
    pub noise_on: bool,
    pub pluck: bool,
    pub bandlimit: bool,
    pub dc: bool,
    pub global_phase: bool,
    pub out_gain: f32,
    pub fx_gain: f32,
    pub pan_cell: f32,
    pub vol: f32,
    pub prange: f32,
    pub n10c: f32,
    pub n110: f32,
    pub n108: f32,
    pub k8d8: f64,
    pub k8d0: f32,
    pub startph: f32,
    pub nfm: i32,
    pub fm_t: [i32; 6],
    pub fm_amt: [f32; 6],
    pub nrm: i32,
    pub rm_t: [i32; 6],
    pub rm_a: [f32; 6],
    pub rm_b: [f32; 6],
    pub art: [f32; 6],
    pub mod_: f32,
    pub rmacc: f32,
    pub fmacc: f32,
    pub ptf: f32,
    pub ph_art: f32,
    pub fm_inc: f32,
    pub cur_vol: f32,
    pub vol_inc: f32,
    pub mod_inc: f32,
    pub freq: f32,
    pub fr: f32,
    pub inc: f32,
    pub phi: f64,
    pub table: Vec<f32>,
    pub n: i32,
    pub cache_slot: i32,
    pub attached: bool,
    pub dcs: f64,
    pub dcv: f64,
    pub dck1: f64,
    pub dck2: f64,
    pub dkn: i32,
    pub dkc: f32,
    pub dki: f32,
    pub dky: f32,
    pub l: f32,
    pub r: f32,
    pub pl: f32,
    pub pr: f32,
    pub fl: f32,
    pub fr_out: f32,
    pub pfl: f32,
    pub pfr: f32,
    pub ang_o: f64,
    pub cos_o: f64,
    pub sin_o: f64,
    pub ang_f: f64,
    pub cos_f: f64,
    pub sin_f: f64,
    pub ptf_art: f32,
    pub damp: f32,
    pub noise_amt: i32,
    pub pbuf: Vec<f32>,
    pub plen: i32,
    pub pptr: i32,
    pub pa: f32,
    pub pb: f32,
    pub pb_cache: f32,
    pub p12c: f32,
    pub p148: f32,
    pub p16c: f32,
    pub p168: f32,
    pub pb_cache_set: bool,
    pub p15c: i64,
    pub p164: i64,
    pub p160: u32,
    pub p154: u32,
}

impl Default for OpV {
    fn default() -> Self {
        Self {
            active: false,
            persample: false,
            noise_on: false,
            pluck: false,
            bandlimit: false,
            dc: false,
            global_phase: false,
            out_gain: 0.0,
            fx_gain: 0.0,
            pan_cell: 0.0,
            vol: 0.0,
            prange: 0.0,
            n10c: 0.0,
            n110: 0.0,
            n108: 0.0,
            k8d8: 0.0,
            k8d0: 0.0,
            startph: 0.0,
            nfm: 0,
            fm_t: [0; 6],
            fm_amt: [0.0; 6],
            nrm: 0,
            rm_t: [0; 6],
            rm_a: [0.0; 6],
            rm_b: [0.0; 6],
            art: [0.0; 6],
            mod_: 0.0,
            rmacc: 0.0,
            fmacc: 0.0,
            ptf: 1.0,
            ph_art: 0.0,
            fm_inc: 0.0,
            cur_vol: 0.0,
            vol_inc: 0.0,
            mod_inc: 0.0,
            freq: 0.0,
            fr: 0.0,
            inc: 0.0,
            phi: 0.0,
            table: Vec::new(),
            n: 0,
            cache_slot: -1,
            attached: false,
            dcs: 0.0,
            dcv: 0.0,
            dck1: 0.0,
            dck2: 0.0,
            dkn: -1,
            dkc: 0.0,
            dki: 0.0,
            dky: 0.0,
            l: 0.0,
            r: 0.0,
            pl: 0.0,
            pr: 0.0,
            fl: 0.0,
            fr_out: 0.0,
            pfl: 0.0,
            pfr: 0.0,
            ang_o: -9.0,
            cos_o: 0.0,
            sin_o: 0.0,
            ang_f: -9.0,
            cos_f: 0.0,
            sin_f: 0.0,
            ptf_art: 0.0,
            damp: 0.0,
            noise_amt: 0,
            pbuf: Vec::new(),
            plen: 0,
            pptr: 0,
            pa: 0.0,
            pb: 0.0,
            pb_cache: 0.0,
            p12c: 0.0,
            p148: 0.0,
            p16c: 0.0,
            p168: 0.0,
            pb_cache_set: false,
            p15c: 0,
            p164: 1,
            p160: 0,
            p154: 0,
        }
    }
}

/// Four-lane block reader of an operator (C++ `Engine::Impl::blockOp`,
/// FUN_00870760 + FUN_00860f10): lane c starts at φ + c/4·4·inc and adds
/// 4·inc per group of four samples (float); the index is the truncation, the
/// fraction x − trunc(x); then the volume ramp (incremented before use).
pub fn block_op(o: &mut OpV, buf: &mut [f32], gains: &mut [f32], m: usize) {
    if o.cur_vol == 0.0 && o.vol_inc == 0.0 {
        buf[..m].fill(0.0);
        o.phi = m as f64 * o.inc as f64 + o.phi;
        return;
    }
    let fv = o.inc * 4.0;
    let ph0 = o.phi as f32;
    let mut lanes = [ph0, ph0 + 0.25f32 * fv, ph0 + 0.5f32 * fv, ph0 + 0.75f32 * fv];
    let mut vol = o.cur_vol;
    if o.vol_inc == 0.0 {
        gains[..m].fill(vol);
    } else {
        for k in 0..m {
            vol += o.vol_inc;
            gains[k] = vol;
        }
    }
    let mask = o.n - 1;
    let t = &o.table;
    let mut j = 0;
    while j < m {
        for c in 0..4 {
            let x = lanes[c];
            let ii = x as i32; // truncation (x positive and < 2^31)
            let fr = x - ii as f32;
            let idx = ii & mask;
            let t0 = t[idx as usize];
            let t1 = t[idx as usize + 1];
            let y = t0 + (t1 - t0) * fr;
            if j + c < m {
                buf[j + c] = y * gains[j + c];
            }
            lanes[c] += fv;
        }
        j += 4;
    }
    o.cur_vol = vol;
    o.phi = m as f64 * o.inc as f64 + o.phi;
}

/// The plucked-string sample of one operator (C++ `Engine::Impl::pluckSampleD`).
pub fn pluck_sample_d(o: &mut OpV) -> f64 {
    let mut st0 = o.p168 as f64;
    let s = o.p154 as u64 + o.p160 as u64;
    let carry = (s >> 32) as i64;
    o.p154 = s as u32;
    let cnt = o.p164 + o.p15c + carry;
    if cnt != 0 {
        let a = o.pa as f64;
        let b = o.pb as f64;
        for _ in 0..cnt {
            o.p16c = st0 as f32;
            let val = o.pbuf[o.pptr as usize] as f64;
            let y = val * a + o.p148 as f64 * b;
            o.pbuf[o.pptr as usize] = y as f32;
            o.p148 = y as f32;
            o.pptr += 1;
            if o.pptr >= o.plen {
                o.pptr = 0;
            }
            st0 = val;
        }
        o.p168 = st0 as f32;
        o.p164 = 0;
    }
    o.p16c as f64 + (st0 - o.p16c as f64) * (o.p154 as f64 * 2.3283064365386963e-10)
}

/// One sample of every per-sample operator, in `ps` order (C++ `perSample`
/// for one voice): table lookup with the FM input, noise, ring modulation,
/// modulation growth, volume ramp and the FM matrix accumulation.
pub fn per_sample(ops: &mut [OpV; 6], ps: &[usize], m: usize, out: &mut [Vec<f32>; 6], lcg: &mut u32) {
    let mut phi = [0f64; 6];
    let mut inc = [0f64; 6];
    let mut fmacc = [0f32; 6];
    let mut rmacc = [0f32; 6];
    let mut modv = [0f32; 6];
    let mut cur = [0f32; 6];
    for u in 0..6 {
        phi[u] = ops[u].phi;
        inc[u] = ops[u].inc as f64;
        fmacc[u] = ops[u].fmacc;
        rmacc[u] = ops[u].rmacc;
        modv[u] = ops[u].mod_;
        cur[u] = ops[u].cur_vol;
    }
    let mut lcgv = *lcg;
    for k in 0..m {
        for &u in ps {
            let w;
            if ops[u].pluck {
                w = pluck_sample_d(&mut ops[u]);
            } else {
                let fmod = fmacc[u] as f64 * modv[u] as f64;
                let ph = phi[u];
                phi[u] = inc[u] + ph;
                let x = ph + fmod;
                fmacc[u] = 0.0;
                let fl = rne(x - 0.5);
                let mask = (ops[u].n - 1) as i64;
                let i = ((fl as i64) & mask) as usize;
                let t0 = ops[u].table[i] as f64;
                w = t0 + (ops[u].table[i + 1] as f64 - t0) * (x - fl);
            }
            let mut w = w;
            if ops[u].noise_on {
                lcgv = lcgv.wrapping_mul(0x8088405).wrapping_add(1);
                w = w * ops[u].n10c as f64 + ((lcgv as f64) * (ops[u].n108 as f64) - ops[u].n110 as f64);
            }
            let prev = rmacc[u] as f64;
            let md = modv[u];
            rmacc[u] = md;
            modv[u] = f(md as f64 + ops[u].mod_inc as f64) as f32;
            w = ((1.0 + prev) - md as f64) * w;
            for r in 0..ops[u].nrm as usize {
                let t = ops[u].rm_t[r] as usize;
                let ra = ops[u].rm_a[r] as f64;
                let rb = ops[u].rm_b[r] as f64;
                rmacc[t] = f((ra * w + rb) * (rmacc[t] as f64)) as f32;
            }
            let vv = cur[u] as f64 + ops[u].vol_inc as f64;
            w *= vv;
            cur[u] = vv as f32;
            out[u][k] = w as f32;
            for fi in 0..ops[u].nfm as usize {
                let t = ops[u].fm_t[fi] as usize;
                fmacc[t] = f(ops[u].fm_amt[fi] as f64 * w + fmacc[t] as f64) as f32;
            }
        }
    }
    for u in 0..6 {
        ops[u].phi = phi[u];
        ops[u].fmacc = fmacc[u];
        ops[u].rmacc = rmacc[u];
        ops[u].mod_ = modv[u];
        ops[u].cur_vol = cur[u];
    }
    *lcg = lcgv;
}

/// One filter unit's per-voice render state (C++ `FiltV`).
#[derive(Debug, Clone, PartialEq)]
pub struct FiltV {
    pub active: bool,
    pub nin: i32,
    pub in_src: [i32; 7],
    pub in_g: [f32; 7],
    pub out_gain: f32,
    pub fx_gain: f32,
    pub pan_cell: f32,
    pub l: f32,
    pub r: f32,
    pub pl: f32,
    pub pr: f32,
    pub fl: f32,
    pub fr: f32,
    pub pfl: f32,
    pub pfr: f32,
    pub ang_o: f64,
    pub cos_o: f64,
    pub sin_o: f64,
    pub ang_f: f64,
    pub cos_f: f64,
    pub sin_f: f64,
    pub vprev: f32,
    pub ws_prev: f32,
    pub ws_prev_set: bool,
    pub st: FiltState,
}

impl Default for FiltV {
    fn default() -> Self {
        Self {
            active: false,
            nin: 0,
            in_src: [0; 7],
            in_g: [0.0; 7],
            out_gain: 0.0,
            fx_gain: 0.0,
            pan_cell: 0.0,
            l: 0.0,
            r: 0.0,
            pl: 0.0,
            pr: 0.0,
            fl: 0.0,
            fr: 0.0,
            pfl: 0.0,
            pfr: 0.0,
            ang_o: -9.0,
            cos_o: 0.0,
            sin_o: 0.0,
            ang_f: -9.0,
            cos_f: 0.0,
            sin_f: 0.0,
            vprev: 0.0,
            ws_prev: 0.0,
            ws_prev_set: false,
            st: FiltState::default(),
        }
    }
}

/// An articulator's output by unit and index (C++ `Voice::out`).
pub fn voice_out(arts: &[ArtSt], u: usize, k: usize) -> f32 {
    arts[K_ART_BASE[u] + k].out as f32
}

/// True when the articulator is running (C++ `Voice::artActive`).
pub fn voice_art_active(arts: &[ArtSt], u: usize, k: usize) -> bool {
    arts[K_ART_BASE[u] + k].active()
}

/// Gains ramped over the sub-block (C++ `Voice::mix`, FUN_0062bb20, §6.1) and
/// added to the bus. `pan_max` / `uvol` are the voice's.
#[allow(clippy::too_many_arguments)]
pub fn mix(
    pan_max: f32,
    uvol: f32,
    buf: &[f32],
    out_l: &mut [f32],
    out_r: &mut [f32],
    m: usize,
    p_l: &mut f32,
    l: f32,
    p_r: &mut f32,
    r: f32,
) {
    let mx = pan_max * uvol;
    let (gl, inc_l, nl) = ramp_out(*p_l, l, m, mx);
    let (gr, inc_r, nr) = ramp_out(*p_r, r, m, mx);
    *p_l = nl;
    *p_r = nr;
    if inc_l == 0.0 && inc_r == 0.0 {
        if gl != 0.0 || gr != 0.0 {
            for k in 0..m {
                out_l[k] += buf[k] * gl;
                out_r[k] += buf[k] * gr;
            }
        }
        return;
    }
    let mut gl = gl;
    let mut gr = gr;
    for k in 0..m {
        out_l[k] = buf[k] * gl + out_l[k];
        out_r[k] = buf[k] * gr + out_r[k];
        gr += inc_r;
        gl += inc_l;
    }
}

/// The voice's state after a render block (C++ `Voice::endCheck`): a voice in
/// its release states ends (10) when nothing is still sounding.
pub fn end_check(state: i32, ops: &[OpV], filts: &[FiltV]) -> i32 {
    if state < 9 {
        return state;
    }
    let mut silent = true;
    for o in ops {
        if o.active && ((o.out_gain != 0.0 && (o.pl != 0.0 || o.pr != 0.0)) || (o.fx_gain != 0.0 && (o.pfl != 0.0 || o.pfr != 0.0))) {
            silent = false;
        }
    }
    for flt in filts {
        if flt.active && ((flt.out_gain != 0.0 && (flt.pl != 0.0 || flt.pr != 0.0)) || (flt.fx_gain != 0.0 && (flt.pfl != 0.0 || flt.pfr != 0.0))) {
            silent = false;
        }
    }
    if silent { 10 } else { state }
}

/// The filter waveshaper kernels (C++ `waveshape`, FUN_0062af60/…b1b0):
/// nearest point when live, linear between table points when interpolating
/// (render mode or state byte P+0x5F18), bipolar or unipolar.
#[allow(clippy::too_many_arguments)]
pub fn waveshape(x: &[f32], m: usize, tab: &[f64], n: i32, uni: bool, pre: f32, interp: bool, sh: &mut [f32]) {
    let top = n as usize + 1;
    if uni {
        let a = f(pre as f64 * n as f64 * 0.5) as f32;
        let b = f(n as f64 * 0.5) as f32;
        for k in 0..m {
            let v = x[k] * a + b;
            if !interp {
                let idx = rne(v as f64).clamp(0.0, n as f64) as usize;
                sh[k] = f(tab[idx] * 3.0517578125e-05) as f32;
                continue;
            }
            let ff = (v as f64).clamp(0.0, n as f64);
            let i = ff as usize;
            let fr = ff - i as f64;
            sh[k] = f((tab[i] + (tab[(i + 1).min(top)] - tab[i]) * fr) * 3.0517578125e-05) as f32;
        }
        return;
    }
    let pn = n as f32;
    for k in 0..m {
        let ff = x[k] * pre * pn;
        let mut v;
        if interp {
            let af = (ff as f64).abs().min(n as f64);
            let i = af as usize;
            let fr = af - i as f64;
            v = tab[i] + (tab[(i + 1).min(top)] - tab[i]) * fr;
            if ff < 0.0 {
                v = -v;
            }
        } else {
            let r = rne(ff as f64);
            let a = r.abs().min(n as f64) as usize;
            v = if r >= 0.0 { tab[a] } else { -tab[a] };
        }
        sh[k] = f(v * 3.0517578125e-05) as f32;
    }
}

/// Sums the filter's input sources into x (C++ `filtersSub`): the first source
/// sets, the rest add, each scaled by its gain.
pub fn sum_filter_inputs(x: &mut [f32], srcs: &[&[f32]], gains: &[f32], m: usize) {
    for (i, src) in srcs.iter().enumerate() {
        let g = gains[i];
        if i == 0 {
            for s in 0..m {
                x[s] = src[s] * g;
            }
        } else {
            for s in 0..m {
                x[s] += src[s] * g;
            }
        }
    }
}

/// Applies the filter volume articulator's ramp to x (C++ `filtersSub`): a flat
/// scale, or the lane ramp written into `gains`.
pub fn apply_filter_volume(x: &mut [f32], m: usize, start: f32, inc: f32, gains: &mut [f32]) {
    if inc == 0.0 {
        if start != 1.0 {
            for v in x.iter_mut().take(m) {
                *v *= start;
            }
        }
    } else {
        lane_ramp(start, inc, m, gains);
        for s in 0..m {
            x[s] *= gains[s];
        }
    }
}

/// The voice's sub-block scheduling loop (C++ `Voice::renderVoice`): a tick
/// boundary, then the sub-block up to the next tick.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct VoiceScheduler {
    pub tcnt: i32,
    pub tick: i32,
    pub grid_tcnt: i32,
    pub pos: usize,
}

impl VoiceScheduler {
    /// The next sub-block: (tick now, first tick, length). The caller ticks the
    /// voice and its slaves when `tick now`, renders `length` samples at `pos`,
    /// then calls `advance`.
    pub fn next(&mut self, n: usize) -> Option<(bool, bool, usize)> {
        if self.pos >= n {
            return None;
        }
        let mut need = false;
        let mut first = false;
        if self.tcnt <= 0 {
            need = true;
            first = self.tcnt < 0;
            self.tcnt = self.tick;
            if first && self.grid_tcnt > 0 {
                self.tcnt = self.grid_tcnt;
            }
        }
        let m = (self.tcnt as usize).min(n - self.pos);
        Some((need, first, m))
    }

    pub fn advance(&mut self, m: usize) {
        self.pos += m;
        self.tcnt -= m as i32;
    }
}

/// Adds a unison slave's operator outputs into the accumulator (C++ `renderSub`):
/// summed when the slave is a later one (`slot6`), replaced otherwise.
pub fn accumulate_unison(acc: &mut [Vec<f32>; 6], src: &[Vec<f32>; 6], active: &[bool; 6], slot6: bool, w34: f32, m: usize) {
    for u in 0..6 {
        if !active[u] {
            continue;
        }
        let (a, b) = (&mut acc[u], &src[u]);
        if slot6 {
            for k in 0..m {
                a[k] += b[k] * w34;
            }
        } else {
            for k in 0..m {
                a[k] = b[k] * w34;
            }
        }
    }
}

/// Merges the accumulator into the master's operator outputs (C++ `renderSub`).
pub fn merge_unison_master(acc: &[Vec<f32>; 6], out: &mut [Vec<f32>; 6], active: &[bool; 6], w34: f32, m: usize) {
    for u in 0..6 {
        if !active[u] {
            continue;
        }
        let (a, b) = (&acc[u], &mut out[u]);
        for k in 0..m {
            b[k] = a[k] + b[k] * w34;
        }
    }
}

/// The voice fields the pan / gain laws read (C++ `Voice` subset).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct VoiceGainView {
    pub fpan: f32,
    pub upan: f32,
    pub fvol: f32,
    pub master: f32,
    pub uvol: f32,
    pub state: i32,
    pub ramp_max: f32,
    pub fxpan: f32,
    /// the FX articulator's values 0 and 1 (`v.out (9, 0/1)`)
    pub a90: f32,
    pub a91: f32,
}

impl VoiceGainView {
    pub fn new() -> Self {
        Self { upan: 0.5, fvol: 1.0, master: 1.0, uvol: 1.0, ..Self::default() }
    }
}

/// The pan / gain fields shared by an operator voice and a filter voice.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PanState {
    pub pan_cell: f32,
    pub out_gain: f32,
    pub fx_gain: f32,
    pub l: f32,
    pub r: f32,
    pub pl: f32,
    pub pr: f32,
    pub fl: f32,
    pub fr: f32,
    pub pfl: f32,
    pub pfr: f32,
    pub ang_o: f64,
    pub cos_o: f64,
    pub sin_o: f64,
    pub ang_f: f64,
    pub cos_f: f64,
    pub sin_f: f64,
}

impl Default for PanState {
    fn default() -> Self {
        Self {
            pan_cell: 0.0,
            out_gain: 0.0,
            fx_gain: 0.0,
            l: 0.0,
            r: 0.0,
            pl: 0.0,
            pr: 0.0,
            fl: 0.0,
            fr: 0.0,
            pfl: 0.0,
            pfr: 0.0,
            ang_o: -9.0,
            cos_o: 0.0,
            sin_o: 0.0,
            ang_f: -9.0,
            cos_f: 0.0,
            sin_f: 0.0,
        }
    }
}

/// A unit the pan law writes (`OpV` or `FiltV`).
pub trait PanUnit {
    fn pan_state(&self) -> PanState;
    fn set_pan_state(&mut self, s: PanState);
}

impl PanUnit for OpV {
    fn pan_state(&self) -> PanState {
        PanState {
            pan_cell: self.pan_cell,
            out_gain: self.out_gain,
            fx_gain: self.fx_gain,
            l: self.l,
            r: self.r,
            pl: self.pl,
            pr: self.pr,
            fl: self.fl,
            fr: self.fr_out,
            pfl: self.pfl,
            pfr: self.pfr,
            ang_o: self.ang_o,
            cos_o: self.cos_o,
            sin_o: self.sin_o,
            ang_f: self.ang_f,
            cos_f: self.cos_f,
            sin_f: self.sin_f,
        }
    }

    fn set_pan_state(&mut self, s: PanState) {
        self.pan_cell = s.pan_cell;
        self.out_gain = s.out_gain;
        self.fx_gain = s.fx_gain;
        self.l = s.l;
        self.r = s.r;
        self.pl = s.pl;
        self.pr = s.pr;
        self.fl = s.fl;
        self.fr_out = s.fr;
        self.pfl = s.pfl;
        self.pfr = s.pfr;
        self.ang_o = s.ang_o;
        self.cos_o = s.cos_o;
        self.sin_o = s.sin_o;
        self.ang_f = s.ang_f;
        self.cos_f = s.cos_f;
        self.sin_f = s.sin_f;
    }
}

impl PanUnit for FiltV {
    fn pan_state(&self) -> PanState {
        PanState {
            pan_cell: self.pan_cell,
            out_gain: self.out_gain,
            fx_gain: self.fx_gain,
            l: self.l,
            r: self.r,
            pl: self.pl,
            pr: self.pr,
            fl: self.fl,
            fr: self.fr,
            pfl: self.pfl,
            pfr: self.pfr,
            ang_o: self.ang_o,
            cos_o: self.cos_o,
            sin_o: self.sin_o,
            ang_f: self.ang_f,
            cos_f: self.cos_f,
            sin_f: self.sin_f,
        }
    }

    fn set_pan_state(&mut self, s: PanState) {
        self.pan_cell = s.pan_cell;
        self.out_gain = s.out_gain;
        self.fx_gain = s.fx_gain;
        self.l = s.l;
        self.r = s.r;
        self.pl = s.pl;
        self.pr = s.pr;
        self.fl = s.fl;
        self.fr = s.fr;
        self.pfl = s.pfl;
        self.pfr = s.pfr;
        self.ang_o = s.ang_o;
        self.cos_o = s.cos_o;
        self.sin_o = s.sin_o;
        self.ang_f = s.ang_f;
        self.cos_f = s.cos_f;
        self.sin_f = s.sin_f;
    }
}

/// Per-tick parameter increment with the voice's slope limit (C++ `rampInc`).
pub fn ramp_inc(target: f32, current: f32, n: i32, ramp_max: f32) -> f32 {
    let mut d = target - current;
    if d == 0.0 {
        return 0.0;
    }
    d /= n as f32;
    if d.abs() > ramp_max {
        d = ramp_max.copysign(d);
    }
    d
}

/// Pan and output gains of one unit for the tick (C++ `panGains`): the pan
/// position, the cached cos/sin, the L/R gains (zero in the release states)
/// and the FX-send gains through the FX articulator.
pub fn pan_gains(v: &VoiceGainView, o: &mut impl PanUnit, artpan: f32, first: bool) {
    let mut s = o.pan_state();
    let mut p = ((v.fpan * 0.5 + v.upan) + s.pan_cell) + artpan;
    let pp = ((p * 2.0 - 1.0) as f64).clamp(-1.0, 1.0);
    let gain = ((v.fvol * v.master) * v.uvol) * s.out_gain;
    let ang = (1.0 + pp) * 0.7853981633974483;
    if ang != s.ang_o {
        s.ang_o = ang;
        s.cos_o = ang.cos();
        s.sin_o = ang.sin();
    }
    if v.state < 9 {
        s.l = f(s.cos_o * gain as f64) as f32;
        s.r = f(s.sin_o * gain as f64) as f32;
    } else {
        s.l = 0.0;
        s.r = 0.0;
    }
    if first {
        s.pl = s.l;
        s.pr = s.r;
    }
    if s.fx_gain == 0.0 {
        o.set_pan_state(s);
        return;
    }
    p = ((((v.fpan * 0.5 + v.upan) + s.pan_cell) + v.fxpan) + artpan) + v.a90;
    let fp = ((p * 2.0 - 1.0) as f64).clamp(-1.0, 1.0);
    let fg = (((v.fvol * v.master) * v.uvol) * s.fx_gain) * v.a91;
    let fa = (1.0 + fp) * 0.7853981633974483;
    if fa != s.ang_f {
        s.ang_f = fa;
        s.cos_f = fa.cos();
        s.sin_f = fa.sin();
    }
    if v.state < 9 {
        s.fl = f(s.cos_f * fg as f64) as f32;
        s.fr = f(s.sin_f * fg as f64) as f32;
    } else {
        s.fl = 0.0;
        s.fr = 0.0;
    }
    if first {
        s.pfl = s.fl;
        s.pfr = s.fr;
    }
    o.set_pan_state(s);
}

/// Plucked-string coefficients of one operator (C++ `pluckCoef`): damping
/// split, the loop filter and the 32-bit delay increment.
pub fn pluck_coef(o: &mut OpV) {
    let a = o.damp * 0.99f32 + 0.01f32;
    let b = 1.0f32 - a;
    o.pa = a;
    o.pb = b;
    if !o.pb_cache_set || b != o.pb_cache {
        o.pb_cache_set = true;
        o.pb_cache = b;
        let w = 1.0 / o.plen as f64;
        let sn = w.sin();
        let cs = w.cos();
        o.p12c = f(o.plen as f64 * ((b as f64 * sn) / (1.0 - b as f64 * cs) + 1.0)) as f32;
    }
    let fr = (o.fr as f64).max(0.0);
    let d = rnd(f(o.p12c as f64 * f(fr)) * 4294967296.0);
    o.p15c = d >> 32;
    o.p160 = (d & 0xffffffff) as u32;
}

/// One articulator tick and the derived operator / filter gains (C++ `tickVoice`):
/// runs the active articulators, moves the release state, then updates each
/// active unit's articulation block, modulation / FM / volume increments, pitch
/// factor and pan gains. Returns the new voice state.
pub fn tick_gains(
    state: &mut i32,
    first: bool,
    tick: i32,
    active_arts: &[usize],
    arts: &mut [ArtSt],
    ops: &mut [OpV; 6],
    filts: &mut [FiltV; 3],
    gain: &VoiceGainView,
) {
    for &i in active_arts {
        arts[i].tick();
    }
    if *state > 4 {
        let mut ms = 9;
        for &i in active_arts {
            if !arts[i].finished() {
                ms = 5;
                break;
            }
        }
        *state = 9.min(ms);
    }
    let mut gv = *gain;
    gv.state = *state;
    for k in 0..3 {
        if filts[k].active {
            let artpan = arts[K_ART_BASE[6 + k]].out as f32;
            pan_gains(&gv, &mut filts[k], artpan, first);
        }
    }
    for u in 0..6 {
        if !ops[u].active {
            if u == 0 {
                ops[0].ptf = f(((arts[K_ART_BASE[0] + 3].out as f32 * ops[0].prange) as f64).exp()) as f32;
            }
            continue;
        }
        let mut a = [0f32; 6];
        for k in 0..6 {
            a[k] = arts[K_ART_BASE[u] + k].out as f32;
        }
        ops[u].art = a;
        let tgt = f((a[2] as f64).clamp(0.0, 1.0)) as f32;
        ops[u].mod_inc = ramp_inc(tgt, ops[u].mod_, tick, gv.ramp_max);
        if a[3] != ops[u].ptf_art {
            ops[u].ptf = f(((a[3] * ops[u].prange) as f64).exp()) as f32;
            ops[u].ptf_art = a[3];
        }
        ops[u].fm_inc = (a[4] - ops[u].ph_art) / tick as f32;
        ops[u].ph_art = a[4];
        if ops[u].pluck && arts[K_ART_BASE[u] + 5].active() {
            ops[u].damp = f((a[5] as f64).clamp(0.0, 1.0)) as f32;
            pluck_coef(&mut ops[u]);
        }
        let mut vt = a[1] * ops[u].vol;
        if (vt as f64).abs() < 5.960464477539063e-08 {
            vt = 0.0;
        }
        if (ops[u].cur_vol as f64).abs() < 5.960464477539063e-08 {
            ops[u].cur_vol = 0.0;
        }
        ops[u].vol_inc = ramp_inc(vt, ops[u].cur_vol, tick, gv.ramp_max);
        pan_gains(&gv, &mut ops[u], a[0], first);
    }
}

/// One pooled voice slot's allocation state (C++ `Voice` fields used by the pool).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct VoiceSlot {
    pub used: bool,
    pub group: i64,
    pub age: i64,
    pub state: i32,
    pub key: i32,
}

/// The voice pool and its allocation decisions (C++ `Engine::Impl`: `pool`,
/// `act`, `freeVoice`, `countFree`, `stealOldest`, the polyphony group choice).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct VoicePool {
    pub pool: Vec<VoiceSlot>,
}

impl VoicePool {
    /// The first unused slot (`freeVoice`).
    pub fn free_voice(&self) -> Option<usize> {
        self.pool.iter().position(|v| !v.used)
    }

    /// Frees one slot (`freeVoiceObj` without its slave chain).
    pub fn free_voice_obj(&mut self, i: usize) {
        self.pool[i].used = false;
        self.pool[i].state = 0;
    }

    /// Unused slots (`countFree`).
    pub fn count_free(&self) -> usize {
        self.pool.iter().filter(|v| !v.used).count()
    }

    /// Hard-frees the oldest group (`stealOldest`): the smallest group in
    /// `act` is freed and removed. False when `act` is empty.
    pub fn steal_oldest(&mut self, act: &mut Vec<usize>) -> bool {
        let mut g: i64 = -1;
        for &v in act.iter() {
            let vg = self.pool[v].group;
            if g < 0 || vg < g {
                g = vg;
            }
        }
        if g < 0 {
            return false;
        }
        let mut i = 0;
        while i < act.len() {
            if self.pool[act[i]].group == g {
                let v = act[i];
                self.free_voice_obj(v);
                act.remove(i);
            } else {
                i += 1;
            }
        }
        true
    }

    /// The group the polyphony limit kills when a note starts (`noteOn`'s
    /// block): the oldest group, by the largest age of its unfinished voices.
    pub fn oldest_limit_group(&self, act: &[usize], max_poly: i32) -> Option<i64> {
        let mut groups = [0i64; 64];
        let mut ages = [0i64; 64];
        let mut ng = 0;
        for &vi in act {
            let v = &self.pool[vi];
            if v.state >= 9 {
                continue;
            }
            let mut seen = false;
            for i in 0..ng {
                if groups[i] == v.group {
                    seen = true;
                    ages[i] = ages[i].max(v.age);
                }
            }
            if !seen && ng < 64 {
                groups[ng] = v.group;
                ages[ng] = v.age;
                ng += 1;
            }
        }
        if ng >= max_poly as usize && ng > 0 {
            let mut pick = 0;
            for i in 1..ng {
                if ages[i] > ages[pick] {
                    pick = i;
                }
            }
            return Some(groups[pick]);
        }
        None
    }

    /// Ages every voice of `act` by one note, capped (`noteOn`).
    pub fn tick_ages(&mut self, act: &[usize]) {
        for &vi in act {
            let v = &mut self.pool[vi];
            if v.age < 0x4FFFFFFF {
                v.age += 1;
            }
        }
    }
}

/// FL velocity → Init.Vol = (11^(1.28·vel) − 1)/10, vel 0…1 (`noteOn`).
pub fn init_vol(velocity: f64) -> f32 {
    ((11.0f64.powf(1.28 * velocity.clamp(0.0, 1.0)) - 1.0) / 10.0) as f32
}

/// A note event's fields the routing reads (C++ `NoteParams`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NoteEvent {
    pub key: f32,
    pub cents: f32,
    pub velocity: f32,
    pub release_velocity: f32,
    pub pan: f32,
    pub colour: i32,
    pub id: i64,
    pub fcut: f64,
    pub fres: f64,
}

impl Default for NoteEvent {
    fn default() -> Self {
        Self { key: 60.0, cents: 0.0, velocity: 0.78125, release_velocity: 1.0, pan: 0.0, colour: 0, id: 0, fcut: 0.0, fres: 0.0 }
    }
}

/// What a note's start derives from the state and the last pitch (C++
/// `noteOn`'s routing).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NoteRouting {
    pub grouped: bool,
    pub cur_pitch: f32,
    pub porta: bool,
    pub porta_key: bool,
    pub porta_d: f32,
}

/// Rounds half away from zero (C++ `std::lround`).
pub fn lround(x: f32) -> i32 {
    if x >= 0.0 { (x + 0.5).floor() as i32 } else { (x - 0.5).ceil() as i32 }
}

/// Routes a note: OSC grouping, pitch, portamento (`noteOn`).
pub fn route_note(s: &StateRaw, note: &NoteEvent, has_last_pitch: bool, last_pitch: f32, mval2: f32) -> NoteRouting {
    let grouped = s.b4f4 != 0 && (s.mget(173) >= 2 || s.mget(177) > 0);
    let cur_pitch = f(100.0 * note.key as f64 + note.cents as f64 - 6000.0) as f32 + f(mval2 as f64 * 100.0) as f32;
    let pflag = s.b4f7at(1);
    let porta = has_last_pitch && ((pflag != 0) != (note.colour == 14));
    NoteRouting { grouped, cur_pitch, porta, porta_key: porta && s.b4f7at(3) != 0, porta_d: if porta { last_pitch - cur_pitch } else { 0.0 } }
}

/// The voices a note start kills in MONO KEY mode (`noteOn`): the same key's
/// voices that are not finishing, when the state's byte at main int 197's top
/// byte is set.
pub fn mono_key_kills(pool: &VoicePool, act: &[usize], key: f32, mono: bool) -> Vec<usize> {
    if !mono {
        return Vec::new();
    }
    let k = lround(key);
    act.iter().copied().filter(|&v| pool.pool[v].key == k && pool.pool[v].state < 9).collect()
}

/// One unison lane's grouping result (`noteOn`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct UnisonLane {
    /// the operator-sum weight
    pub w34: f32,
    /// the lane's own pan (forced to the centre when grouped)
    pub pan: f32,
    /// the lane's own volume after grouping
    pub uvol: f32,
    pub is_slave: bool,
    /// slaves after the first use the summed accumulation
    pub slot6: bool,
    /// pushed on the active list
    pub pushed: bool,
}

/// The unison lanes of a started note (`noteOn`): grouped puts lane 0 as the
/// master (its volume moved to `w34`) and the rest as its slaves; otherwise
/// every lane is independent.
pub fn unison_layout(ups: &[Uni], grouped: bool) -> Vec<UnisonLane> {
    let mut lanes: Vec<UnisonLane> = ups
        .iter()
        .map(|u| UnisonLane { w34: if grouped { u.vol } else { 1.0 }, pan: if grouped { 0.5 } else { u.pan }, uvol: u.vol, is_slave: false, slot6: false, pushed: true })
        .collect();
    if grouped {
        for (j, lane) in lanes.iter_mut().enumerate() {
            if j == 0 {
                lane.w34 = lane.uvol;
                lane.uvol = 1.0;
                lane.pushed = true;
            } else {
                lane.w34 = lane.uvol;
                lane.slot6 = j > 1;
                lane.is_slave = true;
                lane.pushed = false;
            }
        }
    }
    lanes
}

/// An automated main-page value: the override when set, else the state's int
/// (C++ `Engine::Impl::mval`).
pub fn mval(s: &StateRaw, ov: &[i32; 5], i: i32) -> i32 {
    let k = if (0..=2).contains(&i) {
        i as usize
    } else if i == 190 {
        3
    } else if i == 191 {
        4
    } else {
        return s.mget(i);
    };
    if ov[k] != i32::MIN { ov[k] } else { s.mget(i) }
}

/// The voice scalars derived at note start (C++ `setupVoice`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VoiceScalars {
    pub pitch: f32,
    pub note_final: f64,
    pub master: f32,
    pub base: f32,
    pub ramp_max: f32,
    pub pan_max: f32,
    pub fxpan: f32,
    pub gpitch: bool,
}

/// Pitch, master gain and the rate-dependent ramps of a new voice.
pub fn voice_scalars(s: &StateRaw, ov: &[i32; 5], note: &NoteEvent, fsv: f64) -> VoiceScalars {
    let note_final = 100.0 * note.key as f64 + note.cents as f64 - 6000.0;
    VoiceScalars {
        pitch: (f(note_final) as f32 + f(mval(s, ov, 2) as f64 * 100.0) as f32),
        note_final,
        master: g_curve(mval(s, ov, 0), 128),
        base: f(523.251130601197 / fsv) as f32,
        ramp_max: f(0.01 * 44100.0 / fsv) as f32,
        pan_max: f(0.001 * 44100.0 / fsv) as f32,
        fxpan: f(s.mget(180) as f64 / 256.0) as f32,
        gpitch: ((s.mget(197) >> 16) & 0xff) != 0,
    }
}

/// The operator's declick (DC-guard) parameters at note start (C++ `setupVoice`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Declick {
    pub dkn: i32,
    pub dkc: f32,
    pub dki: f32,
    pub dky: f32,
}

/// `dkN` / `dkC` / `dkI` / `dkY` from the patch's DC byte, rate, velocity and
/// the operator's flag byte 0x825.
pub fn declick_params(p4f0: i32, fsv: f64, vel: f32, op825: bool) -> Declick {
    let x = p4f0 as f32 * f(1.0 / 128.0) as f32;
    let p6330 = rnd(f(((x as f64) * 101.0f64.ln()).exp() - 1.0) * 10.0);
    let p62d8 = f(96.0 / ((44100.0 / fsv) * (44100.0 / fsv))) as f32;
    let mut b0 = 0.0f32;
    if p6330 >= 1 {
        b0 = f((0.775 - vel as f64) * p6330 as f64) as f32;
        b0 *= p62d8;
        if b0 <= 0.0 {
            b0 = 0.0;
        }
    }
    if op825 {
        b0 += p62d8;
    }
    let dkn = rnd(b0 as f64) as i32;
    if dkn < 1 {
        Declick { dkn: -1, ..Declick::default() }
    } else {
        Declick { dkn, dkc: 0.0, dki: f(1.0 / dkn as f64) as f32, dky: 0.0 }
    }
}

/// The operators' output / FX gains, pan cells and activity, then the FM and
/// ring matrix (C++ `setupVoice`, operator loops).
pub fn setup_op_matrix(s: &StateRaw) -> [OpV; 6] {
    let mut ops: [OpV; 6] = std::array::from_fn(|_| OpV::default());
    for k in 0..6 {
        let pb = std::mem::take(&mut ops[k].pbuf);
        ops[k] = OpV::default();
        ops[k].pbuf = pb;
        ops[k].out_gain = g_curve(s.cell(0, k as i32, 8), 256);
        ops[k].fx_gain = g_curve(s.cell(0, k as i32, 7), 256);
        ops[k].pan_cell = f(s.cell(0, k as i32, 6) as f64 / 512.0) as f32;
        ops[k].active = ops[k].out_gain != 0.0 || ops[k].fx_gain != 0.0;
    }
    for j in 0..6usize {
        for i in 0..6usize {
            let c = s.cell(0, i as i32, j as i32);
            if c != 0 {
                let g = g_curve(c, 256);
                let amt = if i == j { (g * 35.0) / 128.0 } else { g * 4.0 };
                let at = ops[j].nfm as usize;
                ops[j].fm_t[at] = i as i32;
                ops[j].fm_amt[at] = amt;
                ops[j].nfm += 1;
                ops[j].active = true;
                ops[j].persample = true;
                ops[i].persample = true;
            }
            let c = s.cell(1, i as i32, j as i32);
            if c != 0 {
                let a = g_curve(c, 256);
                let at = ops[j].nrm as usize;
                ops[j].rm_t[at] = i as i32;
                ops[j].rm_a[at] = a;
                ops[j].rm_b[at] = f(1.0 - (a as f64).abs()) as f32;
                ops[j].nrm += 1;
                ops[j].active = true;
                ops[j].persample = true;
                ops[i].persample = true;
            }
        }
    }
    ops
}

/// The operators' knobs and flag-byte state (C++ `setupVoice`): volume, pitch
/// range, noise, frequency ratio / offset, start phase, band limit, pluck, DC
/// blocker, GLOBAL phase.
pub fn setup_op_flags(s: &StateRaw, fsv: f64, base: f32, ops: &mut [OpV; 6]) {
    for k in 0..6 {
        let u = &s.units[k];
        ops[k].vol = u.p[1] as f32 * f(1.0 / 256.0) as f32;
        ops[k].prange = f((u.p[2] * 2) as f64 * LN2_1200) as f32;
        let noise_v = crate::sytrus::op_int(u, 8);
        let at = |i: usize| u.op.get(0x820 + i).copied().unwrap_or(0);
        let fl6 = at(6) != 0;
        if noise_v != 0 && !fl6 {
            let x = noise_v as f32 * f(1.0 / 128.0) as f32;
            let ln11 = 11.0f64.ln() as f32;
            let mut nz = if x == 1.0 {
                1.0
            } else {
                f((((x * ln11) as f64).exp() - 1.0) * f(0.1)) as f32
            };
            ops[k].n10c = 1.0 - nz;
            nz = f(nz as f64 * (fsv / 44100.0).sqrt()) as f32;
            ops[k].n110 = nz;
            ops[k].n108 = f(nz as f64 * 4.656612873077393e-10) as f32;
            ops[k].noise_on = true;
            ops[k].persample = true;
        }
        let ratio = crate::sytrus::op_int(u, 0);
        let off = crate::sytrus::op_int(u, 4);
        ops[k].k8d8 = ((ratio as f32 * base) / 20000.0f32) as f64;
        ops[k].k8d0 = if off != 0 { off as f32 / f(fsv * 100.0) as f32 } else { 0.0 };
        ops[k].startph = u.p[0] as f32 * f(1.0 / 256.0) as f32;
        ops[k].bandlimit = !fl6 && at(7) != 0;
        ops[k].pluck = fl6;
        ops[k].noise_amt = noise_v;
        ops[k].dc = at(4) != 0;
        ops[k].global_phase = at(3) != 0;
        ops[k].dck1 = f((44100.0 / fsv) * 2.2835e-05);
        ops[k].dck2 = f(0.96);
        if ops[k].pluck {
            ops[k].persample = true;
        }
    }
}

/// The filter units' inputs, chained inputs, gains and pan cells (C++
/// `setupFilters`); `art_out(u, k)` is the articulator's note-on output.
pub fn setup_filters(s: &StateRaw, ops: &mut [OpV; 6], filts: &mut [FiltV; 3], art_out: &dyn Fn(usize, usize) -> f32) {
    for k in 0..3usize {
        let u = 6 + k;
        let prev_active = k > 0 && filts[k - 1].active;
        let prev_send = if k > 0 { s.units[u - 1].p[9] } else { 0 };
        let flt = &mut filts[k];
        *flt = FiltV::default();
        for j in 0..6 {
            let c = s.cell(0, u as i32, j);
            if c != 0 {
                let n = flt.nin as usize;
                flt.in_src[n] = j;
                flt.in_g[n] = g_curve(c, 256);
                flt.nin += 1;
            }
        }
        if k > 0 && prev_send != 0 && prev_active {
            let n = flt.nin as usize;
            flt.in_src[n] = (u - 1) as i32;
            flt.in_g[n] = g_curve(prev_send, 256);
            flt.nin += 1;
        }
        flt.active = flt.nin > 0;
        for i in 0..flt.nin as usize {
            if flt.in_src[i] < 6 {
                ops[flt.in_src[i] as usize].active = true;
            }
        }
        flt.out_gain = g_curve(s.cell(0, u as i32, 8), 256);
        flt.fx_gain = g_curve(s.cell(0, u as i32, 7), 256);
        flt.pan_cell = f(s.cell(0, u as i32, 6) as f64 / 512.0) as f32;
        flt.vprev = art_out(u, 1);
        flt.ws_prev_set = false;
        flt.st.reset();
    }
}

/// The noise LCG `s ← s·0x08088405 + 1` advanced n steps at once (affine map
/// squared; C++ `lcgJump`).
pub fn lcg_jump(s: u32, mut n: u64) -> u32 {
    let mut a: u32 = 0x08088405;
    let mut c: u32 = 1;
    let mut aa: u32 = 1;
    let mut cc: u32 = 0;
    while n > 0 {
        if n & 1 != 0 {
            aa = aa.wrapping_mul(a);
            cc = cc.wrapping_mul(a).wrapping_add(c);
        }
        c = c.wrapping_mul(a).wrapping_add(c);
        a = a.wrapping_mul(a);
        n >>= 1;
    }
    aa.wrapping_mul(s).wrapping_add(cc)
}

/// One active voice's noise draw count (`noiseOps` plus its slaves').
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct VoiceNoise {
    pub state: i32,
    pub noise_ops: u32,
    pub slave_noise: u32,
}

/// The block's noise sequence positions (C++ `renderBlock`): voices in reverse
/// active order get consecutive starts; a finished voice (state ≥ 10) gets
/// none and advances nothing. Returns each voice's start and the next sequence.
pub fn assign_noise_sequences(act: &[VoiceNoise], nv: u64, noise: u32) -> (Vec<u32>, u32) {
    let mut seq = noise;
    let mut got = vec![0u32; act.len()];
    for i in (0..act.len()).rev() {
        let v = &act[i];
        if v.state >= 10 {
            continue;
        }
        got[i] = seq;
        let draws = v.noise_ops + v.slave_noise;
        seq = lcg_jump(seq, nv * draws as u64);
    }
    (got, seq)
}

/// True when nothing sounds and the output was silent for over 2 s: the block
/// only advances the running time (C++ `renderBlock`).
pub fn idle_fast_path(active_empty: bool, silent_out: i64, fs: f64) -> bool {
    active_empty && silent_out > (2.0 * fs) as i64
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sytrus::{ArtRaw, EnvRaw, Pt, StateRaw, UnitRaw, K_ARTS};

    /// Values from the C++ engine: transcendental results may differ by an
    /// ulp between libm builds, the structure must agree.
    fn near(got: f64, want: f64) {
        assert!((got - want).abs() <= 1e-6 * want.abs().max(1.0), "{got} != {want}");
    }

    fn pt(dt: f64, y: f64, t: f32, mode: u8, arp: u8) -> Pt {
        let mut fl = [0u8; 4];
        fl[0] = mode;
        fl[1] = arp;
        Pt { dt, y, t, fl }
    }

    fn test_env() -> EnvRaw {
        EnvRaw {
            pts: vec![
                pt(0.05, 0.0, 0.0, 0, 0),
                pt(0.1, 0.5, 0.2, 0, 0),
                pt(0.2, 1.0, -0.3, 1, 0),
                pt(0.05, 0.7, 0.0, 3, 0),
                pt(0.15, 0.2, 0.5, 4, 0),
                pt(0.1, 0.9, -0.25, 5, 0),
                pt(0.2, 0.4, 0.1, 6, 0),
                pt(0.1, 0.1, 0.3, 7, 0),
                pt(0.05, 0.6, -0.2, 8, 0),
                pt(0.1, 0.3, 0.4, 9, 0),
            ],
            flags: 0x80,
            on: 1,
            decay: 2,
            loop_: 5,
            sus: 7,
            ..EnvRaw::default()
        }
    }

    #[test]
    fn curve_prepare_matches_the_cpp() {
        // C++ Curve::build/prepare on the test envelope (flags 0x80: release weight 1)
        let mut c = Curve::default();
        c.build(&test_env(), 0.5, true);
        assert_eq!((c.endpt, c.zeroloop, c.flags, c.on, c.decay, c.loop_, c.sus, c.clamp), (7, false, 0x80, true, 2, 5, 7, true));
        near(c.offset, 0.5);
        let want = [
            (0.05, 0.0, 0.0, 0, 0, 0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.857142866),
            (0.1, 0.5, 0.2, 0, 0, 1, 14.8489361, 0.067344889, 2.76310229, 0.0, 0.0, 0.0, 0.571428597),
            (0.2, 1.0, -0.3, 1, 0, -1, -62.0957642, 0.016104158, 4.1446538, 0.0, 0.0, 0.0, 0.0),
            (0.05, 0.7, 0.0, 3, 0, 0, 0.0, 0.0, 0.0, 1002.0, 0.000999000971, 0.5, 0.166666672),
            (0.15, 0.2, 0.5, 4, 0, 1, 0.0, 0.0, 0.0, 17.0, 0.0588235296, 0.0, 0.666666687),
            (0.1, 0.9, -0.25, 5, 0, -1, 0.0, 0.0, 0.0, 254.0, 6.28318548, -0.5, 1.0),
            (0.2, 0.4, 0.1, 6, 0, 1, 0.0, 0.0, 0.0, 437.5, 6.28318548, 0.0, 1.0),
            (0.1, 0.1, 0.3, 7, 0, 1, 0.0, 0.0, 0.0, 0.300000012, 0.0, 0.0, 1.0),
            (0.05, 0.6, -0.2, 8, 0, -1, 0.0, 0.0, 0.0, -0.200000003, 0.0, 0.0, 1.0),
            (0.1, 0.3, 0.4, 9, 0, 1, 0.0, 0.0, 0.0, 0.400000006, 0.0, 0.0, 1.0),
        ];
        assert_eq!(c.pts.len(), want.len());
        for (i, (dt, y, t, mode, arp, sign, k, ilk, l, p4, p5, p6, w)) in want.iter().enumerate() {
            let p = &c.pts[i];
            for (got, want) in [(p.dt, *dt), (p.y, *y), (p.t, *t), (p.k, *k), (p.ilk, *ilk), (p.l, *l), (p.p4, *p4), (p.p5, *p5), (p.p6, *p6), (p.w, *w)] {
                near(got, want);
            }
            assert_eq!((p.mode, p.arp, p.sign), (*mode, *arp, *sign), "point {i}");
        }
        // the release weights of a state whose flag byte is clear
        let mut e2 = test_env();
        e2.flags = 0;
        let mut c2 = Curve::default();
        c2.build(&e2, 0.0, false);
        let w2 = [0.857142866, 0.571428597, 0.0, 0.166666672, 0.666666687, 1.0, 1.0, 1.0, 0.666666687, 0.0];
        for (p, w) in c2.pts.iter().zip(w2) {
            near(p.w, w);
        }
        // count() of each point's wave
        let counts = [1000, 191, 83, 1001, 16, 126, 437, 83, 191, 36];
        for (i, n) in counts.iter().enumerate() {
            assert_eq!(c.count(&c.pts[i]), *n, "count {i}");
        }
    }

    #[test]
    fn curve_shape_map_and_level_match_the_cpp() {
        let mut c = Curve::default();
        c.build(&test_env(), 0.5, true);
        let shapes: &[(i32, f64, f64)] = &[
            (1, 0.0, 1.33464392e-07), (1, 0.25, 0.532405348), (1, 0.5, 0.799240032), (1, 1.0, 1.0),
            (2, 0.5, 0.49999992), (2, 0.75, 0.944092122),
            (3, 0.25, 0.249750243), (3, 1.0, 1.00099897),
            (4, 0.25, 0.238970589), (4, 0.5, 0.500000002), (4, 0.75, 0.761029415),
            (5, 0.25, 0.0), (5, 0.75, 1.0), (5, 1.0, 0.0),
            (6, 0.25, 0.75), (6, 0.5, 0.5), (6, 0.75, 0.25),
            (7, 0.25, 0.421606452), (7, 0.5, 0.645312506),
            (8, 0.25, 0.201562499), (8, 0.5, 0.5),
            (9, 0.25, 0.303073378), (9, 0.5, 0.58284272),
        ];
        for &(i, ph, want) in shapes {
            near(c.shape(i, ph), want);
        }
        for &(x, want) in &[(0.0, -0.49999994), (0.03, -0.199283987), (0.2, 0.25), (0.5, -0.300000012), (1.0, -0.0748527348), (1.5, -0.199999988)] {
            near(c.map_value(x), want);
        }
        for (i, want) in [(-0.242857128, -0.242857128), (0.171428591, 0.171428591), (0.5, 0.5), (0.249999993, 0.249999993),
                          (-0.0999999791, -0.0999999791), (0.5, 0.699999988), (0.200000018, 0.200000018), (-0.0999999866, -0.0999999866),
                          (0.400000036, 0.400000036), (0.100000024, 0.100000024), (0.0, 0.0)]
            .iter()
            .enumerate()
        {
            near(c.level(i as i32, 0.3, true), want.0);
            near(c.level(i as i32, 0.3, false), want.1);
        }
        near(c.level(2, 0.0, true), 0.5);
        assert!(!c.is_default());
        let mut flat = EnvRaw::default();
        flat.pts = vec![pt(0.0, 0.5, 0.0, 0, 0), pt(0.1, 0.5, 0.0, 0, 0)];
        let mut f0 = Curve::default();
        f0.build(&flat, 0.5, true);
        assert!(f0.is_default());
        let mut f1 = Curve::default();
        f1.build(&flat, 0.0, true);
        assert!(!f1.is_default());
        assert!(!Curve::default().is_default());
    }

    #[test]
    fn lfo_wave_matches_the_cpp() {
        // tension 64, skew 32, pw 100 (bipolar)
        let mut w = LfoWave::default();
        w.build(64, 32, 100, false);
        near(w.k, 1675.16992);
        near(w.ik, 0.000596954371);
        near(w.l, 7.42426682);
        assert!(!w.uni);
        assert_eq!((w.p5, w.p6, w.p7, w.start_phase), (352321536, 352321536, 939524096, 645922817));
        near(w.s0, 5.67663294e-09);
        near(w.s1, 3.40597972e-09);
        near(w.value(176160768), 1.60785405e-07);
        near(w.value(352321536), -1.0);
        near(w.value(939524095), 1.0);
        near(w.value(939524096), 1.0);
        near(w.value(0x40000000), 1.0);
        // skew 256, pw 128, unipolar
        let mut w = LfoWave::default();
        w.build(0, 256, 128, true);
        assert_eq!((w.k, w.uni, w.p5, w.p6, w.p7, w.start_phase), (0.0, true, 1, 1, 0xffff_ffff, 2147483649));
        near(w.s0, 2.0);
        near(w.s1, 4.65661287e-10);
        near(w.value(0), 1.0);
        near(w.value(1), -1.0);
        near(w.value(0x40000000), -0.5);
        near(w.value(0xffff_ffff), 1.0);
        // full tension: the wave's own curve
        let mut w = LfoWave::default();
        w.build(128, 0, 0, false);
        near(w.k, 9.99999984e+17);
        assert_eq!((w.p5, w.p6, w.p7, w.start_phase), (2147483648, 2147483648, 0xffff_ffff, 3221225472));
        near(w.value(0x40000000), 1.57504712e-06);
    }

    #[test]
    fn shape_params_and_tension_match_the_cpp() {
        for (s, want) in [
            (-128, ShapeParams { m: -1.0, a0: 1.0, t: 0.0, p: 0.0 }),
            (128, ShapeParams { m: 1.0, a0: 1.0, t: 0.0, p: 0.0 }),
            (192, ShapeParams { m: 1.0, a0: 0.5, t: 0.0, p: 0.0 }),
            (256, ShapeParams { m: 1.0, a0: 0.0, t: 0.0, p: 0.0 }),
            (300, ShapeParams { m: 1.0, a0: 0.0, t: 0.34375, p: 0.0 }),
            (384, ShapeParams { m: 1.0, a0: 0.0, t: 1.0, p: 0.0 }),
            (448, ShapeParams { m: 1.0, a0: 0.0, t: 1.0, p: 0.5 }),
            (512, ShapeParams { m: 1.0, a0: 0.0, t: 1.0, p: 1.0 }),
        ] {
            assert_eq!(shape_params(s), want, "S {s}");
        }
        let bs = |s: i32, phi: f64| base_shape(phi, &shape_params(s));
        for (s, phi, want) in [
            (128, 0.1, 0.2), (128, 0.25, 0.5), (128, 0.5, 1.0), (128, 0.9, 0.2), (128, 1.0, 0.0),
            (192, 0.1, 0.4), (192, 0.25, 1.0), (192, 0.5, 0.666666667), (192, 0.9, 0.133333333),
            (256, 0.0, 1.0), (256, 0.25, 0.75), (256, 0.5, 0.5), (256, 1.0, 0.0),
            (300, 0.1, 0.934375), (300, 0.5, 0.671875), (300, 1.0, -0.34375),
            (384, 0.5, 1.0), (384, 1.0, -1.0),
            (448, 0.5, 1.0), (448, 0.75, -1.0),
        ] {
            near(bs(s, phi), want);
        }
        for (k, u, want) in [(-2.0, 0.5, 0.366025404), (-0.5, 0.25, 0.213363839), (0.0, 0.25, 0.25),
                            (0.5, 0.5, 0.550510257), (2.0, 0.5, 0.633974596), (2.0, 1.0, 1.0)] {
            near(TensionCurve::new(k).at(u), want);
        }
    }

    fn filter_unit(mode: i32, type_: i32) -> UnitRaw {
        let mut u = UnitRaw::default();
        u.p = [mode, 128, 180, 60, 640, -320, 256, 0, 0, 0];
        u.f = vec![0u8; 0x30];
        u.f[0] = if mode == 3 { 1 } else { 0 };
        u.f[1] = if mode == 5 { 1 } else { 0 };
        u.f[0x2c..0x30].copy_from_slice(&type_.to_le_bytes());
        u
    }

    #[test]
    fn filter_def_build_matches_the_cpp() {
        let d = FiltDef::build(&filter_unit(3, 3), 44100.0);
        assert_eq!((d.type_, d.mode, d.n, d.nph, d.hq, d.flat, d.os2, d.alt), (3, 3, 2, 0, true, false, true, false));
        near(d.k184, 0.5);
        near(d.qexp, 0.333333343);
        near(d.fmode, 1.03972077);
        near(d.g_l, 16105.0);
        near(d.g_b, -0.0997508168);
        near(d.g_h, 12.0);
        assert!(d.tab.is_empty());
        near(d.alt_exp(), 0.75);
        let d = FiltDef::build(&filter_unit(5, 11), 44100.0);
        assert_eq!((d.n, d.os2, d.alt), (2, true, true));
        near(d.qexp, 0.666666687);
        near(d.fmode, 1.73286796);
        // the type-0 sine table (a wave shaper) stops at the first sample ≥ 1.175
        let d = FiltDef::build(&filter_unit(1, 0), 44100.0);
        assert_eq!(d.tab.len(), 2387);
        for (got, want) in d.tab.iter().zip([0.00999999978, 0.010488281, 0.0109765623, 0.0114648435, 0.0119531248]) {
            near(*got, want);
        }
        near(d.tab.last().copied().unwrap(), 1.175);
    }

    #[test]
    fn filter_coefs_match_the_cpp() {
        // type 3 (Vanilla low-pass): a biquad per stage
        let d = FiltDef::build(&filter_unit(3, 3), 44100.0);
        let c = filter_coefs(&d, 0.3, 0.4, 0.6);
        for i in 0..3 {
            near(c.biq[i][0], 0.000167340772);
            near(c.biq[i][1], 0.000334681545);
            near(c.biq[i][2], 0.000167340772);
            near(c.biq[i][3], -1.96884111);
            near(c.biq[i][4], 0.969510473);
        }
        // type 0: the table read and its Q
        let d = FiltDef::build(&filter_unit(1, 0), 44100.0);
        let c = filter_coefs(&d, 0.3, 0.4, 0.6);
        near(c.f[0], 0.0754296854);
        near(c.q0, 0.680000007);
        // type 11 (Mango drive): the nonlinear stage's coefficients
        let d = FiltDef::build(&filter_unit(5, 11), 44100.0);
        let c = filter_coefs(&d, 0.3, 0.4, 0.6);
        for (i, want) in [(0, [0.0467542439, -0.541012824, 0.90639168, 6.36716995]),
                          (1, [0.0296128481, -0.525311768, 0.897156656, 6.36716995]),
                          (2, [0.0162426529, -0.512891948, 0.88985157, 6.36716995])] {
            for j in 0..4 {
                near(c.mango[i][j], want[j]);
            }
        }
        // type 12 (Cherry phaser)
        let d = FiltDef::build(&filter_unit(0, 12), 48000.0);
        let c = filter_coefs(&d, 0.3, 0.4, 0.6);
        near(c.ph_a, 0.957794368);
        near(c.ph_dep, 0.604068995);
        // biquad codes
        let bq = |code: i32| {
            let mut o = [0.0; 5];
            biquad_coefs(code, 1.7, 0.4, 0.6, 0.8, &mut o);
            o
        };
        for (got, want) in bq(1).iter().zip([0.0714285714, 0.142857143, 0.0714285714, -1.14285714, 0.428571429]) {
            near(*got, want);
        }
        for (got, want) in bq(6).iter().zip([1.156, -1.41828571, 0.922857143, -1.63428571, 0.862857143]) {
            near(*got, want);
        }
        for (got, want) in bq(8).iter().zip([2.5, -4.08571429, 2.15714286, -1.22689076, 0.798319328]) {
            near(*got, want);
        }
    }

    #[test]
    fn eq_reverb_dc_match_the_cpp() {
        let near_t = |got: f64, want: f64| assert!((got - want).abs() <= 1e-6 * want.abs().max(1e-3), "{got} != {want}");
        // 3-band EQ: a low shelf (type 0), a peaking band (type 2) and a silent band
        let mut e = EqBand::default();
        e.build(&[500, 4096, 300, 0], 44100.0);
        for (got, want) in e.c.iter().zip([1.00561984, -1.96628659, 0.960773942, -1.96631005, 0.966370323]) {
            near_t(*got, want);
        }
        assert_eq!(e.active, -1);
        let (mut l, mut r) = ([0.5f64, -0.25, 1.0, 0.125, -0.75, 0.3, 0.0, 0.9], [-0.1f64, 0.2, 0.3, -0.4, 0.5, -0.6, 0.7, -0.8]);
        e.process(&mut l, &mut r, 8);
        let want = [0.502809942, -0.100561984, -0.245868057, 0.200016588, 1.00822508, 0.302825987, 0.13930501, -0.397819459,
                    -0.739628673, 0.502678335, 0.307538152, -0.597962439, 0.00900408905, 0.702539861, 0.913799107, -0.798096538];
        for i in 0..8 {
            near_t(l[i], want[2 * i]);
            near_t(r[i], want[2 * i + 1]);
        }
        for (got, want) in e.st.iter().zip([0.899999976, -0.800000012, 0.0, 0.699999988, 0.913799107, -0.798096538, 0.00900408905, 0.702539861]) {
            near_t(*got, want);
        }
        let mut e = EqBand::default();
        e.build(&[500, 4096, 300, 2], 44100.0);
        for (got, want) in e.c.iter().zip([1.76834162, -3.47710789, 1.70887286, -1.95529813, 0.955404723]) {
            near_t(*got, want);
        }
        // level 0: the band runs out after rate/5 samples
        let mut e = EqBand::default();
        e.build(&[0, 4096, 300, 3], 44100.0);
        assert_eq!(e.active, 8820);
        let (mut l, mut r) = ([0.5f64, -0.25, 1.0, 0.125, -0.75, 0.3, 0.0, 0.9], [-0.1f64, 0.2, 0.3, -0.4, 0.5, -0.6, 0.7, -0.8]);
        e.process(&mut l, &mut r, 8);
        assert_eq!(e.active, 8812);

        // the plate reverb: derived fields, delay lines and a rendered block
        let mut rv = Reverb::default();
        rv.build(&[10, 200, 2, 30, 50, 80, 120, 2, 300], 0, 44100.0, 120.0);
        for (got, want) in [(rv.wet, 1.171875), (rv.c_lc, -0.998576283), (rv.c_hc, 0.825817764), (rv.c_damp, 0.751782),
                            (rv.c_in, 0.619485438), (rv.c_ap1, 0.543596923), (rv.c_ap2, 0.307087094), (rv.g, 0.936430037),
                            (rv.c48, 0.0), (rv.c44, -0.931184113)] {
            near_t(got, want);
        }
        assert_eq!(rv.rate, 44100);
        assert_eq!(rv.pre.len(), 230);
        assert_eq!(rv.l, [122, 92, 327, 238, 579, 3842, 1553, 3209, 783, 3638, 2291, 2729]);
        assert_eq!(rv.tl, [229, 2565, 1650, 2153, 1458, 161, 1351]);
        assert_eq!(rv.tr, [304, 3129, 1490, 2737, 1562, 289, 535]);
        let n = 512;
        let xl: Vec<f64> = (0..n).map(|i| if i % 32 == 0 { 0.5 } else { 0.0 }).collect();
        let xr: Vec<f64> = (0..n).map(|i| if i % 17 == 0 { -0.25 } else { 0.0 }).collect();
        let (mut ol, mut orr) = (vec![0.0; n], vec![0.0; n]);
        for _ in 0..8 {
            rv.process(&xl, &xr, n, &mut ol, &mut orr);
        }
        let idx = [0usize, 1, 2, 10, 100, 255, 256, 511];
        let want_l = [-0.109714904, 0.332697578, 0.475411593, -0.0654364724, 0.848654954, 0.1274071, -0.257620904, -0.243738557];
        let want_r = [0.0269912694, 0.0994058891, 0.702200409, 0.0244513842, 0.108830067, -0.444610598, 0.0786622716, -0.27618344];
        for (k, i) in idx.iter().enumerate() {
            near_t(ol[*i], want_l[k]);
            near_t(orr[*i], want_r[k]);
        }
        near_t(rv.last_peak, 0.575569952);
        assert_eq!((rv.quiet_in, rv.bypassed), (0, false));
        // the long tail: still above the bypass threshold after 1 024 000 silent samples
        let z = vec![0.0; n];
        let (mut zl, mut zr) = (vec![0.0; n], vec![0.0; n]);
        for _ in 0..2000 {
            zl.fill(0.0);
            zr.fill(0.0);
            rv.process(&z, &z, n, &mut zl, &mut zr);
        }
        assert_eq!((rv.bypassed, rv.quiet_in), (false, 1024000));
        near_t(rv.last_peak, 5.65083664e-08);
        // a short decay falls below 1e-9: the tank is cleared and the unit bypassed
        let mut rv2 = Reverb::default();
        rv2.build(&[10, 200, 2, 30, 50, 10, 120, 2, 300], 0, 44100.0, 120.0);
        let (mut o2, mut p2) = (vec![0.0; n], vec![0.0; n]);
        rv2.process(&xl, &xr, n, &mut o2, &mut p2);
        for _ in 0..400 {
            zl.fill(0.0);
            zr.fill(0.0);
            rv2.process(&z, &z, n, &mut zl, &mut zr);
        }
        assert_eq!((rv2.bypassed, rv2.quiet_in), (true, 204800));
        near_t(rv2.last_peak, 9.6612785e-10);
        assert_eq!((rv2.buf[0][0], rv2.pre[0]), (0.0, 0.0));

        // the DC blocker
        let mut dc = DcBlock::default();
        dc.build(44100.0);
        let (mut l, mut r) = ([0.5f64, -0.25, 1.0, 0.125, -0.75, 0.3, 0.0, 0.9], [-0.1f64, 0.2, 0.3, -0.4, 0.5, -0.6, 0.7, -0.8]);
        dc.process(&mut l, &mut r, 8);
        let want = [0.499988586, -0.0999977216, -0.250016659, 0.199999914, 0.999955475, 0.299990803, 0.124925837, -0.400008857,
                    -0.750085473, 0.499980092, 0.299896836, -0.600016832, -0.000120149227, 0.699970126, 0.899842978, -0.800024092];
        for i in 0..8 {
            near_t(l[i], want[2 * i]);
            near_t(r[i], want[2 * i + 1]);
        }
        for (got, want) in dc.st.iter().zip([0.000157006728, 3.53831994e-05, 2.40979015e-05, -5.53280125e-06]) {
            near_t(*got, want);
        }
    }

    #[test]
    fn block_assembly_noise_and_idle_match_the_cpp() {
        // lcgJump: the affine map advanced n steps at once
        for (s, n, want) in [
            (0u32, 0u64, 0u32),
            (0, 1, 1),
            (0, 2, 134775814),
            (0, 7, 1368768587),
            (1, 2, 3698175007),
            (12345, 0, 12345),
            (12345, 1, 1655067934),
            (12345, 2, 1242767767),
            (12345, 7, 1889648464),
            (12345, 1000, 917411121),
            (12345, 0x123456789, 3318966102),
            (0xffffffff, 1, 4160191484),
            (0xffffffff, 1000, 1655862071),
        ] {
            assert_eq!(lcg_jump(s, n), want, "{s} {n}");
        }
        // it equals stepping the LCG n times
        let mut x = 987654321u32;
        for _ in 0..37 {
            x = x.wrapping_mul(0x8088405).wrapping_add(1);
        }
        assert_eq!(lcg_jump(987654321, 37), x);
        // the block's sequence: reverse order, finished voices skipped
        let act = [
            VoiceNoise { state: 9, noise_ops: 1, slave_noise: 0 },
            VoiceNoise { state: 3, noise_ops: 2, slave_noise: 1 },
            VoiceNoise { state: 10, noise_ops: 5, slave_noise: 0 },
        ];
        let (got, noise) = assign_noise_sequences(&act, 4, 12345);
        assert_eq!(got, [1376306845, 12345, 0]);
        assert_eq!(noise, 1833291241);
        // idle: an empty active list and more than 2 s of silence
        assert!(idle_fast_path(true, 88201, 44100.0));
        assert!(!idle_fast_path(true, 88200, 44100.0));
        assert!(!idle_fast_path(false, 1000000, 44100.0));
    }

    #[test]
    fn op_matrix_flags_and_filters_match_the_cpp() {
        let mut st = StateRaw::default();
        st.main = vec![0u8; 962];
        st.b4f7 = vec![0, 0, 1, 0, 0, 1, 0, 1, 0];
        let set = |s: &mut StateRaw, idx: usize, v: i32| s.main[4 * idx..4 * idx + 4].copy_from_slice(&v.to_le_bytes());
        // op 1: OUT 256, FX 128, PAN 64; FM op 1 → op 2; RM op 1 → op 2
        set(&mut st, 3 + 8, 256);
        set(&mut st, 3 + 7, 128);
        set(&mut st, 3 + 6, 64);
        set(&mut st, 3 + 1, 128);
        set(&mut st, 3 + 81 + 1, 200);
        for k in 0..6 {
            st.units[k].p = [32, 200, 128, 0, 0, 0, 0, 0, 0, 0];
            st.units[k].op = vec![0u8; 0x828];
        }
        st.units[0].op[0..4].copy_from_slice(&20000i32.to_le_bytes());
        st.units[0].op[4..8].copy_from_slice(&100i32.to_le_bytes());
        st.units[0].op[8..12].copy_from_slice(&64i32.to_le_bytes());
        st.units[0].op[0x823] = 1;
        st.units[0].op[0x824] = 1;
        st.units[0].op[0x826] = 1;
        // filter 1 input op 1, OUT 128, FX 64, PAN −32; filter 2 chained from 1
        set(&mut st, 3 + 6 * 9, 256);
        set(&mut st, 3 + 6 * 9 + 8, 128);
        set(&mut st, 3 + 6 * 9 + 7, 64);
        set(&mut st, 3 + 6 * 9 + 6, -32);
        st.units[6].p[9] = 300;
        set(&mut st, 3 + 7 * 9, 100);

        let mut ops = setup_op_matrix(&st);
        setup_op_flags(&st, 44100.0, 0.0118651045, &mut ops);
        // the matrix: op 1 (index 0) gets no FM/RM, op 2 gets FM and RM from op 1
        assert_eq!((ops[0].active, ops[0].persample, ops[0].nfm, ops[0].nrm), (true, true, 0, 0));
        near(ops[0].out_gain as f64, 1.0);
        near(ops[0].fx_gain as f64, 0.231662497);
        near(ops[0].pan_cell as f64, 0.125);
        assert_eq!((ops[1].nfm, ops[1].nrm), (1, 1));
        assert_eq!((ops[1].fm_t[0], ops[1].rm_t[0]), (0, 0));
        near(ops[1].fm_amt[0] as f64, 0.926649988);
        near(ops[1].rm_a[0] as f64, 0.551010609);
        near(ops[1].rm_b[0] as f64, 0.448989391);
        for u in 2..6 {
            assert_eq!((ops[u].active, ops[u].out_gain, ops[u].fx_gain, ops[u].pan_cell), (false, 0.0, 0.0, 0.0));
        }
        // the flags and knobs
        for o in &ops {
            near(o.vol as f64, 0.78125);
            near(o.prange as f64, 0.147871405);
        }
        let o = &ops[0];
        assert_eq!((o.noise_on, o.bandlimit, o.pluck, o.dc, o.global_phase), (false, false, true, true, true));
        near(o.k8d8, 0.0118651045);
        near(o.k8d0 as f64, 2.26757365e-05);
        near(o.startph as f64, 0.125);
        near(o.dck1, 2.2835e-05);
        near(o.dck2, 0.959999979);

        let mut filts: [FiltV; 3] = std::array::from_fn(|_| FiltV::default());
        let art_out = |u: usize, k: usize| -> f32 {
            match u {
                6 => 0.1 * k as f32,
                7 => -0.05 * k as f32,
                _ => 0.02 * k as f32,
            }
        };
        setup_filters(&st, &mut ops, &mut filts, &art_out);
        assert_eq!((filts[0].active, filts[0].nin), (true, 1));
        near(filts[0].out_gain as f64, 0.231662497);
        near(filts[0].fx_gain as f64, 0.0821160302);
        near(filts[0].pan_cell as f64, -0.0625);
        near(filts[0].vprev as f64, 0.1);
        assert_eq!((filts[0].in_src[0], filts[0].in_g[0]), (0, 1.0));
        assert_eq!((filts[1].active, filts[1].nin), (true, 2));
        near(filts[1].in_g[0] as f64, 0.155149102);
        assert_eq!(filts[1].in_src[1], 6);
        near(filts[1].in_g[1] as f64, 1.56104755);
        near(filts[1].vprev as f64, -0.05);
        assert_eq!((filts[2].active, filts[2].nin), (false, 0));
        near(filts[2].vprev as f64, 0.02);
        assert!(filts.iter().all(|f| !f.ws_prev_set));
        assert_eq!((ops[0].active, ops[1].active), (true, true));
    }

    #[test]
    fn voice_scalars_and_declick_match_the_cpp() {
        let mut st = StateRaw::default();
        st.main = vec![0u8; 962];
        let set = |s: &mut StateRaw, idx: usize, v: i32| s.main[4 * idx..4 * idx + 4].copy_from_slice(&v.to_le_bytes());
        set(&mut st, 0, 128);
        set(&mut st, 180, 96);
        set(&mut st, 197, 0x00010000);
        let ov = [i32::MIN; 5];
        let note = NoteEvent { key: 60.5, cents: -13.5, ..NoteEvent::default() };
        let sc = voice_scalars(&st, &ov, &note, 44100.0);
        assert_eq!((sc.master, sc.pitch, sc.gpitch), (1.0, 36.5, true));
        near(sc.note_final, 36.5);
        near(sc.base as f64, 0.0118651045);
        near(sc.ramp_max as f64, 0.00999999978);
        near(sc.pan_max as f64, 0.00100000005);
        near(sc.fxpan as f64, 0.375);
        let sc = voice_scalars(&st, &ov, &note, 48000.0);
        near(sc.base as f64, 0.0109010655);
        near(sc.ramp_max as f64, 0.00918749999);
        near(sc.pan_max as f64, 0.000918750011);
        // overrides replace the state's ints
        let ov = [64, i32::MIN, -100, i32::MIN, i32::MIN];
        let note = NoteEvent { key: 69.3, cents: 7.25, ..NoteEvent::default() };
        let sc = voice_scalars(&st, &ov, &note, 44100.0);
        near(sc.master as f64, 0.231662497);
        near(sc.pitch as f64, -9062.75);
        near(sc.note_final, 937.250305);
        // declick: the per-operator DC guard ramp
        for (p4, fsv, op825, vel, dkn, dki) in [
            (0, 44100.0, false, 0.5f32, -1, 0.0),
            (0, 44100.0, true, 0.5, 96, 0.010416667),
            (0, 48000.0, true, 0.9, 114, 0.00877192989),
            (128, 44100.0, false, 0.5, 26400, 3.78787881e-05),
            (128, 48000.0, false, 0.5, 31276, 3.1973399e-05),
            (512, 44100.0, false, 0.5, 1702141952, 5.87495053e-10),
            (-256, 44100.0, false, 0.5, -1, 0.0),
            (1024, 44100.0, false, 0.5, -1, 0.0),
        ] {
            let d = declick_params(p4, fsv, vel, op825);
            assert_eq!(d.dkn, dkn, "p4 {p4} {fsv} {op825} {vel}");
            near(d.dki as f64, dki);
            assert_eq!((d.dkc, d.dky), (0.0, 0.0));
        }
    }

    #[test]
    fn note_routing_and_voice_setup_match_the_cpp() {
        // grouping: unison order ≥ 2 or a sub layer, only when the state's byte is set
        let mut st = StateRaw::default();
        st.main = vec![0u8; 962];
        st.b4f7 = vec![0, 0, 1, 0, 0, 1, 0, 1, 0];
        let set = |s: &mut StateRaw, idx: usize, v: i32| s.main[4 * idx..4 * idx + 4].copy_from_slice(&v.to_le_bytes());
        set(&mut st, 173, 1);
        let note = NoteEvent::default();
        assert!(!route_note(&st, &note, false, 0.0, 0.0).grouped);
        st.b4f4 = 1;
        set(&mut st, 173, 3);
        assert!(route_note(&st, &note, false, 0.0, 0.0).grouped);
        set(&mut st, 173, 1);
        assert!(!route_note(&st, &note, false, 0.0, 0.0).grouped);
        set(&mut st, 177, 64);
        assert!(route_note(&st, &note, false, 0.0, 0.0).grouped);
        // pitch: 100·key + cents − 6000, plus 100·Mod X, float32
        let mut n = NoteEvent::default();
        n.key = 60.0;
        n.cents = -13.5;
        let r = route_note(&st, &n, false, 0.0, 128.0);
        assert_eq!(r.cur_pitch, 12786.5);
        // portamento: only with a last pitch, the flag byte xor the colour-14 inversion
        st.b4f7[1] = 1;
        st.b4f7[3] = 1;
        let n = NoteEvent::default();
        let r = route_note(&st, &n, true, 12000.0, 0.0);
        assert!(r.porta && r.porta_key);
        assert_eq!(r.porta_d, 12000.0);
        let mut n14 = n;
        n14.colour = 14;
        let r = route_note(&st, &n14, true, 12000.0, 0.0);
        assert!(!r.porta && !r.porta_key);
        assert_eq!(r.porta_d, 0.0);
        st.b4f7[1] = 0;
        let r = route_note(&st, &n14, true, 12000.0, 0.0);
        assert!(r.porta);
        assert!(!r.porta_key || st.b4f7[3] != 0);
        assert!(!route_note(&st, &n, false, 12000.0, 0.0).porta);
        // MONO KEY kills the same key's unfinished voices only
        let mut pool = VoicePool { pool: vec![VoiceSlot::default(); 4] };
        pool.pool[0] = VoiceSlot { used: true, key: 60, state: 3, ..VoiceSlot::default() };
        pool.pool[1] = VoiceSlot { used: true, key: 60, state: 9, ..VoiceSlot::default() };
        pool.pool[2] = VoiceSlot { used: true, key: 61, state: 2, ..VoiceSlot::default() };
        pool.pool[3] = VoiceSlot { used: true, key: 60, state: 5, ..VoiceSlot::default() };
        assert_eq!(mono_key_kills(&pool, &[0, 1, 2, 3], 60.0, false), Vec::<usize>::new());
        assert_eq!(mono_key_kills(&pool, &[0, 1, 2, 3], 60.0, true), vec![0, 3]);
        assert_eq!(mono_key_kills(&pool, &[0, 1, 2, 3], 60.5, true), vec![2]);
        // unison layout: grouped master + slaves, or independent lanes
        let ups = [
            Uni { vol: 0.5, pan: 0.25, ..Uni::default() },
            Uni { vol: 0.3, pan: 0.5, ..Uni::default() },
            Uni { vol: 0.2, pan: 0.75, ..Uni::default() },
        ];
        let g = unison_layout(&ups, true);
        assert_eq!((g[0].w34, g[0].uvol, g[0].is_slave, g[0].pushed, g[0].pan), (0.5, 1.0, false, true, 0.5));
        assert_eq!((g[1].w34, g[1].uvol, g[1].is_slave, g[1].slot6, g[1].pushed), (0.3, 0.3, true, false, false));
        assert_eq!((g[2].w34, g[2].is_slave, g[2].slot6), (0.2, true, true));
        let p = unison_layout(&ups, false);
        for (lane, u) in p.iter().zip(&ups) {
            assert_eq!((lane.w34, lane.pan, lane.uvol, lane.is_slave, lane.pushed), (1.0, u.pan, u.vol, false, true));
        }
    }

    #[test]
    fn voice_pool_allocation_matches_the_cpp() {
        // freeVoice / countFree
        let mut p = VoicePool { pool: vec![VoiceSlot::default(); 3] };
        assert_eq!((p.free_voice(), p.count_free()), (Some(0), 3));
        p.pool[0].used = true;
        p.pool[1].used = true;
        assert_eq!((p.free_voice(), p.count_free()), (Some(2), 1));
        p.pool[2].used = true;
        assert_eq!((p.free_voice(), p.count_free()), (None, 0));
        // the polyphony limit picks the oldest group (largest age of its unfinished voices)
        let mut p = VoicePool { pool: vec![VoiceSlot::default(); 5] };
        for (i, (group, age, state)) in [(5, 2, 0), (5, 4, 0), (7, 1, 0), (9, 9, 9), (9, 0, 9)].iter().enumerate() {
            p.pool[i] = VoiceSlot { used: true, group: *group, age: *age, state: *state, key: 0 };
        }
        let act = [0usize, 1, 2, 3, 4];
        assert_eq!(p.oldest_limit_group(&act, 2), Some(5));
        assert_eq!(p.oldest_limit_group(&act, 3), None);
        // a tie keeps the first group
        p.pool[0].group = 1;
        p.pool[0].age = 3;
        p.pool[1].group = 2;
        p.pool[1].age = 3;
        p.pool[2].group = 3;
        p.pool[2].age = 1;
        assert_eq!(p.oldest_limit_group(&[0, 1, 2], 2), Some(1));
        // ages move by one, capped
        p.pool[0].age = 0x4FFFFFFF;
        p.tick_ages(&[0, 1]);
        assert_eq!(p.pool[0].age, 0x4FFFFFFF);
        assert_eq!(p.pool[1].age, 4);
        // stealOldest frees the smallest group and drops it from the act list
        let mut p = VoicePool { pool: vec![VoiceSlot::default(); 3] };
        p.pool[0] = VoiceSlot { used: true, group: 3, ..VoiceSlot::default() };
        p.pool[1] = VoiceSlot { used: true, group: 5, ..VoiceSlot::default() };
        p.pool[2] = VoiceSlot { used: true, group: 7, ..VoiceSlot::default() };
        let mut act = vec![2usize, 0, 1];
        assert!(p.steal_oldest(&mut act));
        assert_eq!(act, [2, 1]);
        assert_eq!((p.pool[0].used, p.pool[0].state), (false, 0));
        assert_eq!(p.count_free(), 1);
        assert!(p.steal_oldest(&mut act));
        assert!(p.steal_oldest(&mut act));
        assert!(!p.steal_oldest(&mut act));
        assert_eq!(p.count_free(), 3);
        // Init.Vol: 0.78125 is exactly 1.0 (1.28 · 0.78125 = 1)
        assert_eq!(init_vol(0.0), 0.0);
        assert_eq!(init_vol(0.78125), 1.0);
        assert_eq!(init_vol(2.0), init_vol(1.0));
        assert_eq!(init_vol(-1.0), 0.0);
        assert!((init_vol(0.5) - (11.0f64.powf(0.64) - 1.0) as f32 / 10.0).abs() < 1e-6);
    }

    #[test]
    fn tick_voice_glue_matches_the_cpp() {
        // C++ tickVoice over 2 operators and one filter, every art passing its stat through
        let mut arts: Vec<ArtSt> = (0..62).map(|_| ArtSt::default()).collect();
        for k in 0..6 {
            arts[k].stat = 0.1 * (k + 1) as f64;
            arts[6 + k].stat = -0.05 * (k + 1) as f64;
        }
        for k in 0..8 {
            arts[36 + k].stat = 0.02 * k as f64;
        }
        arts[0].env.stage = 3; // one unfinished art keeps the voice in state 5
        arts[11].ntabs = 1; // art 5 of op 2 is active
        let active = [0usize, 1, 2, 3, 4, 5, 36, 37, 38, 39, 40, 41, 42];
        let mut ops: [OpV; 6] = std::array::from_fn(|_| OpV::default());
        ops[0].active = true;
        ops[0].prange = 0.5;
        ops[0].mod_ = 0.2;
        ops[0].vol = 0.9;
        ops[0].cur_vol = 0.4;
        ops[0].pan_cell = 0.05;
        ops[0].out_gain = 0.7;
        ops[0].fx_gain = 0.2;
        ops[1].active = true;
        ops[1].pluck = true;
        ops[1].plen = 32;
        ops[1].fr = 220.0;
        ops[1].damp = 0.3;
        ops[1].prange = 0.25;
        ops[1].vol = 0.5;
        ops[1].cur_vol = 0.1;
        ops[1].pan_cell = -0.1;
        ops[1].out_gain = 0.3;
        let mut filts: [FiltV; 3] = std::array::from_fn(|_| FiltV::default());
        filts[0].active = true;
        filts[0].pan_cell = 0.02;
        filts[0].out_gain = 0.6;
        filts[0].fx_gain = 0.1;
        let mut gv = VoiceGainView::new();
        gv.ramp_max = 0.02;
        gv.fpan = 0.1;
        gv.upan = 0.4;
        gv.fxpan = 0.2;
        let mut state = 8;
        tick_gains(&mut state, true, 96, &active, &mut arts, &mut ops, &mut filts, &gv);
        assert_eq!(state, 5);
        for (got, want) in ops[0].art.iter().zip([0.1, 0.2, 0.3, 0.4, 0.5, 0.6]) {
            near(*got as f64, want);
        }
        near(ops[0].mod_inc as f64, 0.00104166672);
        near(ops[0].ptf as f64, 1.22140276);
        near(ops[0].ptf_art as f64, 0.4);
        near(ops[0].fm_inc as f64, 0.00520833349);
        near(ops[0].ph_art as f64, 0.5);
        near(ops[0].vol_inc as f64, -0.00229166681);
        near(ops[0].cur_vol as f64, 0.4);
        near(ops[0].damp as f64, 0.0);
        for (got, want) in [(ops[0].l, 0.411449641), (ops[0].r, 0.566311896), (ops[0].fl, 0.0), (ops[0].fr_out, 0.0),
                            (ops[0].pl, 0.411449641), (ops[0].pr, 0.566311896), (ops[0].pfl, 0.0), (ops[0].pfr, 0.0)] {
            near(got as f64, want);
        }
        assert!(ops[1].art.iter().all(|&v| v == 0.0));
        near(ops[1].mod_inc as f64, 0.0);
        near(ops[1].ptf as f64, 1.0);
        near(ops[1].fm_inc as f64, 0.0);
        near(ops[1].vol_inc as f64, -0.00104166672);
        near(ops[1].cur_vol as f64, 0.1);
        for (got, want) in [(ops[1].l, 0.255792052), (ops[1].r, 0.156749591), (ops[1].pl, 0.255792052), (ops[1].pr, 0.156749591)] {
            near(got as f64, want);
        }
        for (got, want) in [(filts[0].l, 0.443778664), (filts[0].r, 0.403807551), (filts[0].fl, 0.0), (filts[0].fr, 0.0),
                            (filts[0].pl, 0.443778664), (filts[0].pr, 0.403807551)] {
            near(got as f64, want);
        }
        // a second tick: first = false, the state already released
        tick_gains(&mut state, false, 96, &active, &mut arts, &mut ops, &mut filts, &gv);
        assert_eq!(state, 5);
        near(ops[0].vol_inc as f64, -0.00229166681);
        near(ops[0].cur_vol as f64, 0.4);
    }

    #[test]
    fn ramp_pan_and_pluck_coefficients_match_the_cpp() {
        // C++ rampInc / panGains / pluckCoef
        assert_eq!(ramp_inc(1.0, 0.5, 96, 0.02), 0.00520833349);
        assert_eq!(ramp_inc(5.0, 0.0, 10, 0.02), 0.0199999996);
        assert_eq!(ramp_inc(0.5, 0.5, 96, 0.02), 0.0);
        let mut v = VoiceGainView::new();
        v.ramp_max = 0.02;
        v.a90 = 0.1;
        v.a91 = 0.8;
        let run = |v: &VoiceGainView, fx: f32, artpan: f32, first: bool| {
            let mut o = OpV::default();
            o.pan_cell = 0.1;
            o.out_gain = 0.8;
            o.fx_gain = fx;
            pan_gains(v, &mut o, artpan, first);
            o
        };
        let o = run(&v, 0.0, 0.2, true);
        for (got, want) in [(o.l, 0.247213587), (o.r, 0.760845244), (o.fl, 0.0), (o.fr_out, 0.0), (o.pl, 0.247213587),
                            (o.pr, 0.760845244), (o.pfl, 0.0), (o.pfr, 0.0), (o.ang_o as f32, 1.25663708), (o.cos_o as f32, 0.309016977),
                            (o.sin_o as f32, 0.951056522), (o.ang_f as f32, -9.0)] {
            near(got as f64, want as f64);
        }
        let o = run(&v, 0.5, 0.2, true);
        for (got, want) in [(o.fl, 0.0625737682), (o.fr_out, 0.395075351), (o.pfl, 0.0625737682), (o.pfr, 0.395075351),
                            (o.ang_f as f32, 1.41371675)] {
            near(got as f64, want as f64);
        }
        let o = run(&v, 0.5, -0.4, false);
        for (got, want) in [(o.l, 0.760845244), (o.r, 0.247213617), (o.fl, 0.356402606), (o.fr_out, 0.181596205),
                            (o.pl, 0.0), (o.pr, 0.0), (o.pfl, 0.0), (o.pfr, 0.0), (o.ang_o as f32, 0.314159293),
                            (o.cos_o as f32, 0.951056508), (o.sin_o as f32, 0.309017021), (o.ang_f as f32, 0.471238917)] {
            near(got as f64, want as f64);
        }
        let mut v9 = v;
        v9.state = 9;
        let o = run(&v9, 0.5, 0.2, true);
        assert_eq!((o.l, o.r, o.fl, o.fr_out, o.pl, o.pr, o.pfl, o.pfr), (0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0));
        // pluck: the loop filter and the delay increment, cached per damping
        let mut pl = OpV::default();
        pl.damp = 0.5;
        pl.plen = 64;
        pl.fr = 440.0;
        pluck_coef(&mut pl);
        for (got, want) in [(pl.pa, 0.504999995), (pl.pb, 0.495000005), (pl.p12c, 64.9800415), (pl.pb_cache, 0.495000005)] {
            near(got as f64, want as f64);
        }
        assert_eq!((pl.p15c, pl.p160, pl.pb_cache_set), (28591, 939524096, true));
        pl.damp = 0.25;
        pluck_coef(&mut pl);
        for (got, want) in [(pl.pa, 0.257499993), (pl.pb, 0.742500007), (pl.p12c, 66.8823624), (pl.pb_cache, 0.742500007)] {
            near(got as f64, want as f64);
        }
        assert_eq!((pl.p15c, pl.p160), (29428, 1031798784));
        pl.fr = -10.0;
        pluck_coef(&mut pl);
        assert_eq!((pl.p15c, pl.p160), (0, 0));
    }

    #[test]
    fn voice_scheduler_and_unison_accumulation_match_the_cpp() {
        // C++ renderVoice's loop for (tcnt, tick, gridTcnt, n): the tick flags and sub-blocks
        let cases = [
            ((-1, 96, 40, 200usize), vec![(true, true, 40usize), (true, false, 96), (true, false, 64)], 32),
            ((0, 96, 0, 200), vec![(true, false, 96), (true, false, 96), (true, false, 8)], 88),
            ((10, 96, 0, 200), vec![(false, false, 10), (true, false, 96), (true, false, 94)], 2),
            ((-1, 16, 0, 40), vec![(true, true, 16), (true, false, 16), (true, false, 8)], 8),
            ((5, 8, 3, 10), vec![(false, false, 5), (true, false, 5)], 3),
        ];
        for ((tcnt, tick, grid, n), want, want_tcnt) in cases {
            let mut s = VoiceScheduler { tcnt, tick, grid_tcnt: grid, pos: 0 };
            let mut got = Vec::new();
            while let Some((need, first, m)) = s.next(n) {
                got.push((need, first, m));
                s.advance(m);
            }
            assert_eq!(got, want);
            assert_eq!(s.tcnt, want_tcnt);
            assert_eq!(s.pos, n);
        }
        // a voice in state 10 renders nothing: the scheduler is not entered at all
        // (renderVoice returns before the loop; the caller checks the state)
        // unison accumulation: later slaves sum, the first replaces; then the master merge
        let mut acc: [Vec<f32>; 6] = std::array::from_fn(|_| vec![1.0, 2.0, 3.0]);
        let active = [true, false, false, false, false, false];
        let src: [Vec<f32>; 6] = std::array::from_fn(|_| vec![2.0, 4.0, 6.0]);
        accumulate_unison(&mut acc, &src, &active, true, 0.5, 3);
        assert_eq!(acc[0], [2.0, 4.0, 6.0]);
        accumulate_unison(&mut acc, &src, &active, false, 0.25, 3);
        assert_eq!(acc[0], [0.5, 1.0, 1.5]);
        let mut out: [Vec<f32>; 6] = std::array::from_fn(|_| vec![10.0, 20.0, 30.0]);
        merge_unison_master(&acc, &mut out, &active, 0.5, 3);
        assert_eq!(out[0], [5.5, 11.0, 16.5]);
        assert_eq!(out[1], [10.0, 20.0, 30.0]);
        accumulate_unison(&mut acc, &src, &active, true, 0.5, 3);
        assert_eq!(acc[0], [1.5, 3.0, 4.5]);
        merge_unison_master(&acc, &mut out, &active, 0.5, 3);
        assert_eq!(out[0], [4.25, 8.5, 12.75]);
    }

    #[test]
    fn waveshape_and_filter_input_laws_match_the_cpp() {
        let near_w = |got: f64, want: f64| assert!((got - want).abs() <= 1e-5 * want.abs().max(1e-8), "{got} != {want}");
        // C++ waveshape: table N=16 (+guard), x from −1.5 to 1.5, both modes, both kernels, two pre gains
        let n = 16;
        let tab: Vec<f64> = (0..19).map(|i| i as f64 * 0.5 - 10.0).collect();
        let xs = [-1.5f32, -0.75, -0.2, 0.0, 0.2, 0.5, 0.75, 1.5];
        let want = [
            [6.10351562e-05, 0.000122070312, 0.000259399414, -0.000305175781, -0.000259399414, -0.000183105469, -0.000122070312, -6.10351562e-05],
            [0.000122070312, 0.000213623047, 0.000274658203, -0.000305175781, -0.000274658203, -0.000244140625, -0.000213623047, -0.000122070312],
            [6.10351562e-05, 0.000122070312, 0.000256347645, -0.000305175781, -0.000256347645, -0.000183105469, -0.000122070312, -6.10351562e-05],
            [0.000122070312, 0.000213623047, 0.000280761713, -0.000305175781, -0.000280761713, -0.000244140625, -0.000213623047, -0.000122070312],
            [-0.000305175781, -0.000274658203, -0.000213623047, -0.000183105469, -0.000152587891, -0.000122070312, -9.15527344e-05, -6.10351562e-05],
            [-0.000274658203, -0.000228881836, -0.000198364258, -0.000183105469, -0.00016784668, -0.000152587891, -0.000137329102, -9.15527344e-05],
            [-0.000305175781, -0.000274658203, -0.000207519537, -0.000183105469, -0.0001586914, -0.000122070312, -9.15527344e-05, -6.10351562e-05],
            [-0.000274658203, -0.000228881836, -0.000195312503, -0.000183105469, -0.000170898435, -0.000152587891, -0.000137329102, -9.15527344e-05],
        ];
        let mut w = 0;
        for uni in [false, true] {
            for interp in [false, true] {
                for pre in [1.0f32, 0.5] {
                    let mut sh = [0f32; 8];
                    waveshape(&xs, 8, &tab, n, uni, pre, interp, &mut sh);
                    for (got, want) in sh.iter().zip(want[w]) {
                        near_w(*got as f64, want);
                    }
                    w += 1;
                }
            }
        }
        // filter input summing: the first source sets, the rest add
        let srcs = [[1f32, 2.0, 3.0], [10.0, 20.0, 30.0]];
        let refs: Vec<&[f32]> = srcs.iter().map(|a| a.as_slice()).collect();
        let mut x = [9f32; 3];
        sum_filter_inputs(&mut x, &refs, &[0.5, -0.25], 3);
        assert_eq!(x, [-2.0, -4.0, -6.0]);
        // the volume ramp: flat, then the lane ramp
        let mut y = [1f32, 2.0, 3.0, 4.0];
        let mut g = [0f32; 4];
        apply_filter_volume(&mut y, 4, 0.5, 0.0, &mut g);
        assert_eq!(y, [0.5, 1.0, 1.5, 2.0]);
        apply_filter_volume(&mut y, 4, 0.5, 0.25, &mut g);
        assert_eq!(g, [0.5, 0.75, 1.0, 1.25]);
        assert_eq!(y, [0.25, 0.75, 1.5, 2.5]);
        let mut z = [1f32, 2.0];
        apply_filter_volume(&mut z, 2, 1.0, 0.0, &mut g);
        assert_eq!(z, [1.0, 2.0]);
    }

    #[test]
    fn voice_mix_and_end_check_match_the_cpp() {
        // C++ Voice::mix (pan max 0.1, unity unison volume) and endCheck
        let buf = [0.5f32, -0.25, 1.0, 0.125, -0.75, 0.3];
        let run = |p_l0: f32, l: f32, p_r0: f32, r: f32| {
            let mut out_l = [0.1f32; 6];
            let mut out_r = [-0.2f32; 6];
            let (mut p_l, mut p_r) = (p_l0, p_r0);
            mix(0.1, 1.0, &buf, &mut out_l, &mut out_r, 6, &mut p_l, l, &mut p_r, r);
            (out_l, out_r, p_l, p_r)
        };
        let (ol, orr, p_l, p_r) = run(0.3, 0.3, -0.1, -0.1);
        for (got, want) in ol.iter().zip([0.25, 0.0249999985, 0.400000006, 0.137500003, -0.125, 0.189999998]) {
            near(*got as f64, want);
        }
        for (got, want) in orr.iter().zip([-0.25, -0.174999997, -0.300000012, -0.212500006, -0.125, -0.230000004]) {
            near(*got as f64, want);
        }
        assert_eq!((p_l, p_r), (0.300000012, -0.100000001));
        let (ol, orr, p_l, p_r) = run(0.0, 0.5, 0.0, -0.25);
        for (got, want) in ol.iter().zip([0.100000001, 0.0791666657, 0.266666681, 0.131249994, -0.150000006, 0.225000024]) {
            near(*got as f64, want);
        }
        for (got, want) in orr.iter().zip([-0.200000003, -0.189583331, -0.283333331, -0.215625003, -0.075000003, -0.262500018]) {
            near(*got as f64, want);
        }
        assert_eq!((p_l, p_r), (0.5, -0.25));
        let (ol, orr, _, _) = run(0.1, 0.1, 0.0, 0.4);
        for (got, want) in ol.iter().zip([0.150000006, 0.075000003, 0.200000003, 0.112500004, 0.0249999985, 0.129999995]) {
            near(*got as f64, want);
        }
        for (got, want) in orr.iter().zip([-0.200000003, -0.216666669, -0.0666666627, -0.174999997, -0.400000036, -0.099999994]) {
            near(*got as f64, want);
        }
        // endCheck: early state, silent release, sounding op/filter, kept state
        let check = |state: i32, op: (bool, f32, f32, f32, f32), flt: (bool, f32, f32)| {
            let mut ops: [OpV; 6] = std::array::from_fn(|_| OpV::default());
            ops[1].active = op.0;
            ops[1].out_gain = op.1;
            ops[1].pl = op.2;
            ops[1].fx_gain = op.3;
            ops[1].pfl = op.4;
            let mut filts: [FiltV; 3] = std::array::from_fn(|_| FiltV::default());
            filts[2].active = flt.0;
            filts[2].out_gain = flt.1;
            filts[2].pl = flt.2;
            end_check(state, &ops, &filts)
        };
        assert_eq!(check(8, (true, 1.0, 1.0, 0.0, 0.0), (false, 0.0, 0.0)), 8);
        assert_eq!(check(9, (true, 0.0, 1.0, 0.0, 0.0), (false, 0.0, 0.0)), 10);
        assert_eq!(check(9, (true, 1.0, 1.0, 0.0, 0.0), (false, 0.0, 0.0)), 9);
        assert_eq!(check(9, (true, 0.0, 0.0, 1.0, -1.0), (false, 0.0, 0.0)), 9);
        assert_eq!(check(9, (false, 0.0, 0.0, 0.0, 0.0), (true, 1.0, 1.0)), 9);
        assert_eq!(check(9, (false, 0.0, 0.0, 0.0, 0.0), (true, 0.0, 1.0)), 10);
        assert_eq!(check(10, (true, 1.0, 1.0, 0.0, 0.0), (false, 0.0, 0.0)), 10);
    }

    #[test]
    fn per_sample_operator_render_matches_the_cpp() {
        // C++ perSample for one voice: 3 operators (ring target, FM source, pluck), noise on op 2
        let mut ops: [OpV; 6] = std::array::from_fn(|_| OpV::default());
        for u in 0..3 {
            let o = &mut ops[u];
            o.n = 32;
            o.table = (0..=32).map(|i| ((i + u) as f64 * 0.2).sin() as f32 + 0.01 * i as f32).collect();
            o.inc = 0.37 + 0.11 * u as f32;
            o.phi = 3.5 + 2.0 * u as f64;
            o.cur_vol = 0.8;
            o.vol_inc = -0.01;
            o.mod_ = 0.2;
            o.mod_inc = 0.05;
            if u == 0 {
                o.nrm = 1;
                o.rm_t[0] = 1;
                o.rm_a[0] = 0.3;
                o.rm_b[0] = -0.1;
            }
            if u == 1 {
                o.nfm = 1;
                o.fm_t[0] = 0;
                o.fm_amt[0] = 0.5;
            }
        }
        ops[1].noise_on = true;
        ops[1].n10c = 0.7;
        ops[1].n108 = 1.0 / 4294967296.0;
        ops[1].n110 = 0.5;
        let pl = &mut ops[2];
        pl.pluck = true;
        pl.pbuf = (0..32).map(|i| 0.1 * i as f32 - 0.5).collect();
        pl.plen = 32;
        pl.pptr = 5;
        pl.pa = 0.9;
        pl.pb = -0.4;
        pl.p148 = 0.2;
        pl.p164 = 3;
        pl.p15c = 2;
        pl.p160 = 0x40000000;
        pl.p154 = 0x12345678;
        pl.p168 = 0.3;
        pl.p16c = 0.1;
        let mut out: [Vec<f32>; 6] = std::array::from_fn(|_| vec![0f32; 16]);
        let mut lcg = 12345u32;
        per_sample(&mut ops, &[0, 1, 2], 8, &mut out, &mut lcg);
        for (u, want) in [
            [0.42723155, 0.551193833, 0.58216393, 0.608926594, 0.639780283, 0.658303618, 0.673069477, 0.685804307],
            [0.376022071, 0.313454837, 0.179907545, 0.421485692, 0.430912644, 0.264889419, 0.280522436, 0.111073337],
            [0.20989424, 0.412819356, 0.572114348, 0.727134228, 0.877879262, 1.02434921, 1.1665442, 1.30446422],
        ]
        .iter()
        .enumerate()
        {
            for (got, w) in out[u][..8].iter().zip(want) {
                near(*got as f64, *w);
            }
        }
        for (u, wp, wf, wr, wm, wc) in [
            (0, 6.46000004, 0.0555366687, 0.550000072, 0.600000083, 0.720000088),
            (1, 9.34000015, 0.0, 0.550000072, 0.600000083, 0.720000088),
            (2, 7.5, 0.0, 0.550000072, 0.600000083, 0.720000088),
        ] {
            near(ops[u].phi, wp);
            near(ops[u].fmacc as f64, wf);
            near(ops[u].rmacc as f64, wr);
            near(ops[u].mod_ as f64, wm);
            near(ops[u].cur_vol as f64, wc);
        }
        assert_eq!(lcg, 340655249);
        let pl = &ops[2];
        assert_eq!((pl.pptr, pl.p154, pl.p164), (26, 305419896, 0));
        near(pl.p148 as f64, 1.30408156);
        near(pl.p16c as f64, 1.9000001);
        near(pl.p168 as f64, 2.0);
    }

    #[test]
    fn op_block_reader_matches_the_cpp() {
        let table: Vec<f32> = (0..65).map(|i| {
            let i = i as f64;
            ((i * 0.1).sin() + 0.01 * i) as f32
        }).collect();
        let run = |inc: f32, phi: f64, cur_vol: f32, vol_inc: f32, m: usize| {
            let mut o = OpV::default();
            o.table = table.clone();
            o.n = 64;
            o.inc = inc;
            o.phi = phi;
            o.cur_vol = cur_vol;
            o.vol_inc = vol_inc;
            let mut buf = vec![0f32; 32];
            let mut gains = vec![0f32; 32];
            block_op(&mut o, &mut buf, &mut gains, m);
            (buf, o.phi, o.cur_vol, gains)
        };
        // C++ blockOp: volume ramp, four-lane phase walk, table interpolation
        let (b, phi, vol, g) = run(0.37, 12.5, 0.8, -0.01, 10);
        for (got, want) in b[..10].iter().zip([0.847510934, 0.848765433, 0.847933412, 0.845889211, 0.843608975, 0.83854264, 0.833165407, 0.82697922, 0.818666399, 0.81026423]) {
            near(*got as f64, want);
        }
        near(phi, 16.2);
        near(vol as f64, 0.700000107);
        for (got, want) in g[..10].iter().zip([0.790000021, 0.780000031, 0.770000041, 0.76000005, 0.75000006, 0.740000069, 0.730000079, 0.720000088, 0.710000098, 0.700000107]) {
            near(*got as f64, want);
        }
        let (b, phi, vol, g) = run(0.37, 12.5, 0.8, 0.0, 10);
        for (got, want) in b[..10].iter().zip([0.858238876, 0.870528638, 0.880969703, 0.890409648, 0.899849534, 0.906532466, 0.913057923, 0.918865681, 0.922440946, 0.926016152]) {
            near(*got as f64, want);
        }
        near(phi, 16.2);
        near(vol as f64, 0.800000012);
        assert!(g[..10].iter().all(|&v| v == 0.800000012f32));
        // zero volume and no ramp: the buffer is cleared and only the phase moves
        let (b, phi, vol, g) = run(0.37, 12.5, 0.0, 0.0, 10);
        assert!(b[..10].iter().all(|&v| v == 0.0));
        assert!(g[..10].iter().all(|&v| v == 0.0));
        near(phi, 16.2);
        assert_eq!(vol, 0.0);
        // a negative increment and an odd block length
        let (b, phi, vol, g) = run(-0.61, 63.75, 0.5, 0.02, 7);
        for (got, want) in b[..7].iter().zip([0.37913999, 0.357575417, 0.333289117, 0.306346983, 0.276990145, 0.245310172, 0.211351812]) {
            near(*got as f64, want);
        }
        near(phi, 59.4799999);
        near(vol as f64, 0.639999866);
        for (got, want) in g[..7].iter().zip([0.519999981, 0.539999962, 0.559999943, 0.579999924, 0.599999905, 0.619999886, 0.639999866]) {
            near(*got as f64, want);
        }
    }

    #[test]
    fn unison_params_match_the_cpp() {
        let near_t = |got: f64, want: f64| assert!((got - want).abs() <= 1e-6 * want.abs().max(1e-3), "{got} != {want}");
        let mut base = StateRaw::default();
        base.main = vec![0u8; 962];
        base.b4f7 = vec![0, 0, 1, 0, 0, 1, 0, 1, 0];
        let set = |s: &mut StateRaw, idx: usize, v: i32| s.main[4 * idx..4 * idx + 4].copy_from_slice(&v.to_le_bytes());
        set(&mut base, 173, 1);
        set(&mut base, 174, 64);
        set(&mut base, 175, 128);
        set(&mut base, 178, 64);
        let u = unison_params(&base);
        assert_eq!(u.len(), 1);
        assert_eq!((u[0].pan, u[0].vol, u[0].det, u[0].phase, u[0].sub), (0.5, 1.0, 1.0, 0.0, false));
        near_t(u[0].x, 0.5);

        let mut s = base.clone();
        set(&mut s, 173, 3);
        set(&mut s, 176, 100);
        set(&mut s, 178, 96);
        set(&mut s, 179, 40);
        let u = unison_params(&s);
        assert_eq!(u.len(), 3);
        for (i, want) in [(0, (0.25, 1.00393748)), (1, (0.5, 1.0)), (2, (0.75, 1.00417137))] {
            near_t(u[i].pan as f64, want.0);
            near_t(u[i].det as f64, want.1);
            near_t(u[i].vol as f64, 0.459958076);
            near_t(u[i].x, i as f64 / 2.0);
            assert!(!u[i].sub);
        }
        near_t(u[1].phase as f64, 0.25);
        near_t(u[2].phase as f64, 0.5);
        // the alternate detune table
        s.b4f7[8] = 1;
        let u = unison_params(&s);
        near_t(u[0].det as f64, 1.00310671);
        near_t(u[2].det as f64, 0.996719599);
        // the sub layer doubles the lanes with halved detune
        set(&mut s, 173, 5);
        set(&mut s, 177, 64);
        let u = unison_params(&s);
        assert_eq!(u.len(), 10);
        let sub_det = [0.501894057, 0.499179214, 0.5, 0.500912488, 0.498007387];
        for i in 0..5 {
            near_t(u[i].vol as f64, 0.147943825);
            near_t(u[5 + i].det as f64, sub_det[i]);
            near_t(u[5 + i].phase as f64, u[i].phase as f64);
            assert!(!u[i].sub && u[5 + i].sub);
        }
        // each unison type's detune row
        let want = [
            [1.01120174, 0.995484173, 1.00394106, 0.985111117],
            [1.01205325, 0.995143771, 1.00423956, 0.98399514],
            [1.01375532, 0.995456517, 1.00456429, 0.986431301],
            [1.01223958, 0.995110095, 1.00415981, 0.98505044],
            [1.01205325, 0.995143771, 1.00423956, 0.98399514],
        ];
        for (alt, want) in want.iter().enumerate() {
            let mut a = base.clone();
            set(&mut a, 173, 4);
            set(&mut a, 176, 180);
            set(&mut a, 178, 100);
            set(&mut a, 179, 20);
            a.b4f7[8] = alt as u8;
            let u = unison_params(&a);
            assert_eq!(u.len(), 4);
            for i in 0..4 {
                assert!((u[i].det as f64 - want[i]).abs() <= 1e-6 * want[i].abs().max(1e-3), "alt {alt} lane {i}: {} != {}", u[i].det, want[i]);
                near_t(u[i].pan as f64, [0.25, 0.416666687, 0.583333373, 0.75][i]);
                near_t(u[i].x, [0.0, 0.333333343, 0.666666687, 1.0][i]);
            }
            if alt == 3 {
                for (i, w) in [0.646509588, 0.926509619, 0.51723671, 0.321385294].iter().enumerate() {
                    near_t(u[i].phase as f64, *w);
                }
            }
        }
        // the order clamps to 1…9
        let mut c = base.clone();
        set(&mut c, 173, 0);
        assert_eq!(unison_params(&c).len(), 1);
        set(&mut c, 173, 99);
        let u = unison_params(&c);
        assert_eq!(u.len(), 9);
        for lane in &u {
            near_t(lane.vol as f64, 0.172367752);
            near_t(lane.det as f64, 1.0);
        }
    }

    #[test]
    fn env_lfo_art_state_machines_match_the_cpp() {
        let near_t = |got: f64, want: f64| assert!((got - want).abs() <= 1e-6 * want.abs().max(1e-3), "{got} != {want}");
        // the C++ harness's curve: 4 points, decay 1, sustain 2, no loop
        let mut e = EnvRaw::default();
        e.pts = vec![pt(0.1, 0.0, 0.0, 0, 0), pt(0.2, 1.0, 0.2, 0, 0), pt(0.1, 0.5, 0.0, 1, 0), pt(0.05, 0.2, 0.0, 4, 0)];
        e.on = 1;
        e.decay = 1;
        e.loop_ = -1;
        e.sus = 2;
        let mut c = Curve::default();
        c.build(&e, 0.0, true);

        let mut st = EnvSt::default();
        st.setup(&c, 1000.0, 1.0, 1.0, 0.5, 1.0);
        st.init();
        st.apply_knobs();
        assert_eq!((st.stage, st.idx, st.sub, st.susmod), (1, 0, 1, 0.5));
        near_t(st.rate, 9999.99985);
        near_t(st.out, 0.0);
        for k in 0..20 {
            st.process(1.0);
            if k == 4 || k == 9 || k == 19 {
                assert_eq!((st.stage, st.idx, st.sub, st.hold), (3, 2, 3, false));
                near_t(st.out, 1.0);
                near_t(st.rate, 0.0);
                near_t(st.start, 1.0);
                near_t(st.mod_, 0.5);
            }
        }
        st.release();
        assert_eq!((st.stage, st.idx, st.sub), (6, 2, 6));
        near_t(st.phase, 1.0);
        for _ in 0..10 {
            st.process(1.0);
        }
        assert_eq!((st.stage, st.idx, st.sub), (9, 3, 6));
        near_t(st.out, 0.200000003);
        near_t(st.start, 0.200000003);

        // LFO: the envelope drives the 32-bit phase of the wave
        let mut l = LfoSt::default();
        l.env.setup(&c, 500.0, 1.0, 1.0, 0.0, 1.0);
        l.env.init();
        l.env.apply_knobs();
        l.wave.build(64, 32, 100, false);
        l.inc = 12345;
        l.on = true;
        for k in 0..16 {
            l.process(1.0);
            if k == 0 {
                assert_eq!(l.phase, 12343);
                near_t(l.out, 0.499999851);
                near_t(l.env.out, 0.5);
                assert_eq!((l.env.idx, l.env.stage), (2, 3));
            } else if k == 5 {
                assert_eq!(l.phase, 74068);
                near_t(l.out, 0.499999076);
            } else if k == 15 {
                assert_eq!(l.phase, 197518);
                near_t(l.out, 0.499997497);
            }
        }

        // ArtSt: base + 2 map tabs, then env and LFO by the mode
        for mode in 0..2 {
            let mut a = ArtSt::default();
            a.mode = mode;
            a.envdepth = 0.7;
            a.lfodepth = 0.3;
            a.env.setup(&c, 1000.0, 1.0, 1.0, 0.5, 1.0);
            a.env.init();
            a.env.apply_knobs();
            a.lfo.env.setup(&c, 500.0, 1.0, 1.0, 0.0, 1.0);
            a.lfo.env.init();
            a.lfo.env.apply_knobs();
            a.lfo.wave.build(64, 32, 100, false);
            a.lfo.inc = 12345;
            a.lfo.on = true;
            a.stat = 0.25;
            a.tabs[0] = 0.1;
            a.tabs[1] = 0.2;
            a.ntabs = 2;
            assert!(a.active());
            assert!(!a.finished());
            let want = if mode == 0 {
                [0.0, 0.00454999832, 0.00454999739]
            } else {
                [0.550000012, 1.39999974, 1.39999962]
            };
            for (k, w) in want.iter().enumerate() {
                let ticks = if k == 0 { 1 } else if k == 1 { 5 } else { 4 };
                for _ in 0..ticks {
                    a.tick();
                }
                near_t(a.out, *w);
            }
            a.rel_mult = 0.5;
            a.release();
            near_t(a.env.knobs[3], 0.5);
            near_t(a.lfo.env.knobs[3], 0.5);
            assert_eq!(a.env.stage, 6);
        }
    }

    #[test]
    fn chorus_matches_the_cpp() {
        let near_t = |got: f64, want: f64| assert!((got - want).abs() <= 1e-6 * want.abs().max(1e-3), "{got} != {want}");
        let p = [3, 600, 400, 64, 96, -32, 100, 0, 0, 0];
        let mut c = Chorus::default();
        c.build(&p, 44100.0, 32);
        assert_eq!((c.taps.len(), c.maxdelay, c.mask, c.wpos, c.hl.len()), (6, 1724, 2047, 0, 2048));
        // gl, gr, phase, inc, p3, p8, p9, p10 per tap
        let want: [[f64; 8]; 6] = [
            [0.490563363, -0.122640841, 380021504.0, 2531.0, 1365.5636, 1.73238206e-08, 37.2026215, 18.6013107],
            [0.490563363, -0.0817605555, 253347584.0, 2760.0, 1197.07031, 1.42466732e-08, 30.5944977, 15.2972488],
            [0.490563363, -0.0408802778, 126673920.0, 3370.0, 1023.56091, 1.02869171e-08, 22.0909863, 11.0454931],
            [-0.0408802778, 0.490563363, 2274157568.0, 3137.0, 1012.55353, 1.02869171e-08, 22.0909863, 11.0454931],
            [-0.0817605555, 0.490563363, 2400831232.0, 2745.0, 1194.40442, 1.42466732e-08, 30.5944977, 15.2972488],
            [-0.122640841, 0.490563363, 2527505152.0, 2541.0, 1369.78662, 1.73238206e-08, 37.2026215, 18.6013107],
        ];
        for (i, t) in c.taps.iter().enumerate() {
            assert_eq!(t.ch, if i < 3 { 0 } else { 1 });
            for (got, w) in [t.gl as f64, t.gr as f64, t.phase as f64, t.inc as f64, t.p3 as f64, t.p8 as f64, t.p9 as f64, t.p10 as f64].iter().zip(want[i]) {
                near_t(*got, w);
            }
        }
        // a long run through the ring
        let total = 4096;
        let blk = 512;
        let xl: Vec<f64> = (0..total).map(|i| 0.5 * (i as f64 * 0.05).sin() + 0.1 * (i as f64 * 0.011).cos()).collect();
        let xr: Vec<f64> = (0..total).map(|i| 0.4 * (i as f64 * 0.031).cos() - 0.2 * (i as f64 * 0.007).sin()).collect();
        let mut yl = vec![0.0; total];
        let mut yr = vec![0.0; total];
        for i in (0..total).step_by(blk) {
            let (ylb, yrb) = (&mut yl[i..i + blk], &mut yr[i..i + blk]);
            c.process(&xl[i..i + blk], &xr[i..i + blk], blk, ylb, yrb);
        }
        assert_eq!((c.wpos, c.zero_run), (0, 0));
        for (got, w) in yl[2048..2056].iter().zip([-0.117327469, -0.112672342, -0.10773238, -0.102516603, -0.0970354471, -0.0912985541, -0.0853190608, -0.0791091267]) {
            near_t(*got, w);
        }
        for (got, w) in yr[2048..2056].iter().zip([0.350652019, 0.347522166, 0.344139646, 0.340507389, 0.336628634, 0.332508516, 0.328151225, 0.323562762]) {
            near_t(*got, w);
        }
        near_t(*yl.last().unwrap(), -0.0861000167);
        near_t(*yr.last().unwrap(), 0.0847928124);
        for (t, w) in c.taps.iter().zip([390388480u32, 264652544, 140477440, 2287006720, 2412074752, 2537913088]) {
            assert_eq!(t.phase, w);
        }
        // zero input: the output stays exactly zero, only the LFOs move
        let mut z = Chorus::default();
        z.build(&p, 44100.0, 32);
        let before: Vec<u32> = z.taps.iter().map(|t| t.phase).collect();
        let (xl0, xr0) = ([0.0; 8], [0.0; 8]);
        let (mut ol, mut orr) = ([0.0; 8], [0.0; 8]);
        z.process(&xl0, &xr0, 8, &mut ol, &mut orr);
        assert!(ol.iter().chain(orr.iter()).all(|&v| v == 0.0));
        assert_eq!((z.wpos, z.zero_run), (8, (1 << 30) + 8));
        for (t, b) in z.taps.iter().zip(before) {
            assert_eq!(t.phase - b, (t.inc * 8) as u32);
        }
    }

    #[test]
    fn filter_run_matches_the_cpp() {
        // C++ filterRun over fixed inputs and coefficients
        let near_t = |got: f64, want: f64| assert!((got - want).abs() <= 1e-6 * want.abs().max(1e-3), "{got} != {want}");
        let near_slice = |got: &[f32], want: &[f64]| {
            for (g, w) in got.iter().zip(want) {
                near_t(*g as f64, *w);
            }
        };
        // type 0 state-variable stages (2 stages)
        let mut d = FiltDef::default();
        d.type_ = 0;
        d.n = 2;
        let mut c = Coefs::default();
        c.f = [0.3, 0.2, 0.1];
        c.q0 = 0.7;
        let mut s = FiltState::default();
        let mut y = [0.5f32, -0.25, 1.0, 0.125, -0.75, 0.3];
        filter_run(&d, &mut s, &c, &mut y, 6, 0.6, -0.2, 0.9, None);
        near_slice(&y, &[0.317856014, -0.378775179, 0.614066541, -0.355876327, -0.774492562, 0.39265275]);
        for (i, want) in [[0.186228022, -0.0474674962], [0.0382704549, -0.0479868948], [0.00514767272, -0.0220301263]].iter().enumerate() {
            near_t(s.svf[i][0] as f64, want[0]);
            near_t(s.svf[i][1] as f64, want[1]);
        }
        // the same with per-sample gain ramps
        let mut s = FiltState::default();
        let ga0 = [0.1f32, 0.2, 0.3, 0.4, 0.5, 0.6];
        let ga1 = [0.6f32, 0.5, 0.4, 0.3, 0.2, 0.1];
        let ga2 = [0.2f32, 0.4, 0.6, 0.8, 1.0, 1.2];
        let ga: [&[f32]; 3] = [&ga0, &ga1, &ga2];
        let mut y = [0.5f32, -0.25, 1.0, 0.125, -0.75, 0.3];
        filter_run(&d, &mut s, &c, &mut y, 6, 0.6, -0.2, 0.9, Some(&ga));
        near_slice(&y, &[0.0158080012, -0.031473998, 0.300121069, -0.146853492, -1.24185741, 0.776094973]);
        // biquad kernel (type 5, 2 stages)
        let mut d = FiltDef::default();
        d.type_ = 5;
        d.n = 1;
        let mut c = Coefs::default();
        c.biq[0] = [0.1, -0.2, 0.3, -0.4, 0.5];
        c.biq[1] = [0.2, 0.3, -0.1, 0.25, -0.35];
        let mut s = FiltState::default();
        let mut y = [0.5f32, -0.25, 1.0, 0.125, -0.75];
        filter_run(&d, &mut s, &c, &mut y, 5, 1.0, 1.0, 1.0, None);
        near_slice(&y, &[0.00999999978, -0.00849999953, 0.0157249998, 0.0501337498, -0.0580136888]);
        for (i, want) in [[-0.75, 0.125, 0.03678, -0.1168], [0.0367799997, -0.116800003, -0.0580136875, 0.0501337481]].iter().enumerate() {
            for (g, w) in s.st[i].iter().zip(want) {
                near_t(*g, *w);
            }
        }
        // Mango ladder: linear and saturated
        for sat in [false, true] {
            let mut d = FiltDef::default();
            d.type_ = 11;
            d.n = 1;
            let mut c = Coefs::default();
            c.mango[0] = [0.2, -0.3, 0.7, if sat { 1.5 } else { 0.0 }];
            c.mango[1] = [0.1, 0.25, 0.9, if sat { 2.5 } else { 0.0 }];
            let mut s = FiltState::default();
            let mut y = [0.5f32, -0.25, 1.0, 0.125, -0.75];
            filter_run(&d, &mut s, &c, &mut y, 5, 1.0, 1.0, 1.0, None);
            if !sat {
                near_slice(&y, &[5.04000042e-08, 4.18297077e-07, 1.92600214e-06, 6.55817621e-06, 1.82294007e-05]);
                near_slice(&s.mg[0], &[0.0118744075, 0.0748497471, 0.0413358323, 0.0170202479, 0.0279616006]);
                near_slice(&s.mg[1], &[0.00360793015, 0.000610140851, 9.69918474e-05, 1.46992561e-05, 2.02548908e-05]);
            } else {
                near_slice(&y, &[3.68360276e-08, 3.08662095e-07, 1.42446208e-06, 4.84055636e-06, 1.34240327e-05]);
                near_slice(&s.mg[0], &[0.0190403908, 0.043752227, 0.0181478765, 0.00570195913, 0.00920777954]);
                near_slice(&s.mg[1], &[0.00143398927, 0.000296159298, 5.78594045e-05, 1.08179029e-05, 1.49155921e-05]);
            }
        }
        // Cherry phaser
        let mut d = FiltDef::default();
        d.type_ = 12;
        d.nph = 3;
        let mut c = Coefs::default();
        c.ph_a = -0.4;
        c.ph_dep = 0.3;
        let mut s = FiltState::default();
        s.ph[0] = 0.1;
        s.ph[1] = -0.2;
        s.ph[2] = 0.05;
        s.phfb = 0.2;
        let mut y = [0.5f32, -0.25, 1.0, 0.125, -0.75];
        filter_run(&d, &mut s, &c, &mut y, 5, 1.0, 1.0, 1.0, None);
        near_slice(&y, &[0.00139776012, 0.0161414947, 0.0929593891, 0.284733534, 0.411006689]);
        near_t(s.phfb as f64, 0.411006689);
        near_slice(&s.ph[..4], &[-0.450130939, -0.811863363, 0.440977544, 0.548882544]);
        // the gain-lane ramp
        let mut g = [0f32; 12];
        lane_ramp(0.1, 0.03, 12, &mut g);
        near_slice(&g, &[0.100000001, 0.129999995, 0.159999996, 0.189999998, 0.219999999, 0.25, 0.280000001, 0.310000002, 0.340000004, 0.370000005, 0.400000006, 0.430000007]);
        // the slope-limited ramp
        for ((prev, target, n, maxstep), want) in [
            ((0.5f32, 2.0f32, 4usize, 0.1f32), (0.5, 0.100000001, 0.899999976)),
            ((0.0, 0.0, 4, 0.1), (0.0, 0.0, 0.0)),
            ((-0.5, 1.0, 8, 1.0), (-0.5, 0.1875, 1.0)),
        ] {
            let (st, inc, np) = ramp_out(prev, target, n, maxstep);
            near_t(st as f64, want.0);
            near_t(inc as f64, want.1);
            near_t(np as f64, want.2);
        }
    }

    #[test]
    fn filter_seg_matches_the_cpp() {
        let near_t = |got: f64, want: f64| assert!((got - want).abs() <= 1e-6 * want.abs().max(1e-3), "{got} != {want}");
        let near_slice = |got: &[f32], want: &[f64]| {
            for (g, w) in got.iter().zip(want) {
                near_t(*g as f64, *w);
            }
        };
        let x = [0.5f32, -0.25, 1.0, 0.125, -0.75, 0.3, 0.0, 0.9];
        // biquad unit (type 5), two sub-blocks sharing the coefficient cache
        let mut d = FiltDef::default();
        d.type_ = 5;
        d.n = 2;
        d.k184 = 0.5;
        d.p = [0, 0, 64, 32, 512, -256, 128, 0, 0, 0];
        d.g_l = 0.8;
        d.g_b = -0.4;
        d.g_h = 0.6;
        let mut s = FiltState::default();
        let mut w = FiltScratch::default();
        w.resize(8);
        let ga = [1.0, 0.5, 0.25];
        let mut out = [0f32; 8];
        filter_seg(&d, &mut s, &mut w, &x, 8, 0.1, 0.05, &ga, 0.1, &mut out);
        near_slice(&out, &[0.5, -0.25, 1.0, 0.125, -0.75, 0.300000012, 9.99200722e-16, 0.899999976]);
        assert!(s.coefs_set);
        near_t(s.last_c, 0.349999994);
        near_t(s.last_r, 0.174999997);
        near_t(s.last_gain, 0.0);
        let st = [[0.899999976, 0.0, 0.899999976, 3.33066907e-16],
                  [0.899999976, 3.33066907e-16, 0.899999976, 6.66133815e-16],
                  [0.899999976, 6.66133815e-16, 0.899999976, 9.99200722e-16]];
        for i in 0..3 {
            for (g, want) in s.st[i].iter().zip(st[i]) {
                near_t(*g, want);
            }
        }
        let mut out = [0f32; 8];
        filter_seg(&d, &mut s, &mut w, &x, 8, 0.1, 0.05, &ga, 0.1, &mut out);
        near_slice(&out, &[0.5, -0.25, 1.0, 0.125, -0.75, 0.300000012, 4.77395901e-15, 0.899999976]);

        // state-variable unit (type 0) with a gain ramp over two sub-blocks
        let mut d = FiltDef::default();
        d.type_ = 0;
        d.n = 2;
        d.k184 = 0.5;
        d.qexp = 1.0;
        d.p = [0, 0, 1024, 512, 1024, 0, 2048, 0, 0, 0];
        d.g_l = 0.7;
        d.g_b = 0.3;
        d.g_h = 0.9;
        d.tab = (1..=64).map(|i| 0.01 * i as f64).collect();
        let mut s = FiltState::default();
        let mut w = FiltScratch::default();
        w.resize(16);
        let ga = [0.8, 0.6, 0.4];
        let mut out = [0f32; 8];
        filter_seg(&d, &mut s, &mut w, &x, 8, 0.1, 0.05, &ga, 0.0005, &mut out);
        near_slice(&out, &[0.0536536463, -0.0515851006, 0.136950791, -0.0251549035, -0.049918741, 0.11276862, -0.0119273979, 0.09246099]);
        for i in 0..3 {
            for (g, want) in s.svf[i].iter().zip([[-0.414337933, 0.521291971], [-0.0521838292, 0.242485553], [0.0231699087, 0.101029769]][i]) {
                near_t(*g as f64, want);
            }
        }
        for (g, want) in s.gprev.iter().zip([0.560000002, 0.180000007, 0.359999985]) {
            near_t(*g as f64, want);
        }
        for (g, want) in s.prev[..5].iter().zip([0.64, 0.64, 0.64, 0.200000003, 0.0]) {
            near_t(*g, want);
        }
        let mut out = [0f32; 8];
        filter_seg(&d, &mut s, &mut w, &x, 8, -0.2, 0.05, &ga, 0.0005, &mut out);
        near_slice(&out, &[0.00986836106, -0.0190794133, 0.172496647, -0.00403271616, -0.0395783633, 0.118111327, -0.00888678618, 0.0937671214]);
        for i in 0..3 {
            for (g, want) in s.svf[i].iter().zip([[-0.735882878, 0.607055545], [-0.0939855576, 0.230020091], [0.0236720443, 0.0865494311]][i]) {
                near_t(*g as f64, want);
            }
        }

        // the same at 2× oversampling (m = 4 → 8 samples through the kernels)
        let mut d = FiltDef::default();
        d.type_ = 0;
        d.n = 1;
        d.k184 = 0.5;
        d.qexp = 1.0;
        d.os2 = true;
        d.p = [0, 0, 2048, 1024, 512, 256, 1024, 0, 0, 0];
        d.g_l = 0.6;
        d.g_b = 0.2;
        d.g_h = 0.5;
        d.tab = (1..=32).map(|i| 0.02 * i as f64).collect();
        let mut s = FiltState::default();
        let mut w = FiltScratch::default();
        w.resize(8);
        let ga = [0.5, 0.25, 0.75];
        let mut out = [0f32; 4];
        filter_seg(&d, &mut s, &mut w, &x[..4], 4, 0.05, 0.02, &ga, 0.01, &mut out);
        near_slice(&out, &[0.0486130603, -0.0636439174, 0.149803296, -0.0732076466]);

        // Mango unit (type 11) with a gain articulator
        let mut d = FiltDef::default();
        d.type_ = 11;
        d.n = 1;
        d.k184 = 0.5;
        d.qexp = 0.5;
        d.p = [0, 0, 512, 1024, 768, 0, 0, 0, 0, 0];
        d.g_l = 0.4;
        d.g_b = 0.1;
        d.g_h = 0.2;
        d.flat = true;
        let mut s = FiltState::default();
        let mut w = FiltScratch::default();
        w.resize(6);
        let ga = [0.9, 0.3, 0.6];
        let mut out = [0f32; 6];
        filter_seg(&d, &mut s, &mut w, &x[..6], 6, 0.05, 0.5, &ga, 1.0, &mut out);
        near_slice(&out, &[0.0543589182, 0.130549431, 0.167560533, 0.194779828, 0.216951951, 0.235907987]);
        near_t(s.last_c, 2.04999995);
        near_t(s.last_r, 4.5);
        near_t(s.last_gain, 5.4000001);

        // Lime LP / HP ramped-biquad kernels
        for ty in [1, 2] {
            let mut d = FiltDef::default();
            d.type_ = ty;
            d.n = 1;
            d.k184 = 0.5;
            d.p = [0, 0, 4096, 512, 0, 0, 0, 0, 0, 0];
            d.g_l = 0.5;
            d.g_b = 0.25;
            d.g_h = 0.75;
            let mut s = FiltState::default();
            let mut w = FiltScratch::default();
            w.resize(8);
            let ga = [1.0, 0.5, 0.25];
            let mut out = [0f32; 8];
            filter_seg(&d, &mut s, &mut w, &x, 8, 0.3, 0.4, &ga, 0.01, &mut out);
            if ty == 1 {
                near_slice(&out, &[0.954914987, 0.657979608, 0.489748776, 0.412216872, -2.21836853, -3.07430387, 1.47266555, 7.59180784]);
                near_t(s.st[0][0], 2.68765837);
                near_t(s.st[0][1], 1.82305117);
                near_t(s.st[1][0], 7.59180799);
                near_t(s.st[1][1], 5.97527274);
            } else {
                near_slice(&out, &[0.0729490072, 0.277352571, -0.00236990652, -0.567817152, -0.0953503847, -0.816356122, -0.168759808, 3.11649132]);
                near_t(s.st[0][0], 2.68765837);
                near_t(s.st[0][1], 1.82305117);
                near_t(s.st[1][0], -4.90414967);
                near_t(s.st[1][1], -4.15222166);
            }
        }

        // a unit with no stages passes the input through
        let mut d = FiltDef::default();
        d.n = -1;
        let mut s = FiltState::default();
        let mut w = FiltScratch::default();
        w.resize(4);
        let mut out = [0f32; 4];
        filter_seg(&d, &mut s, &mut w, &x[..4], 4, 0.0, 0.0, &[0.0; 3], 0.0, &mut out);
        near_slice(&out, &[0.5, -0.25, 1.0, 0.125]);
    }

    #[test]
    fn post_chain_units_match_the_cpp() {
        // C++ Decim2 / Ramp / Delay on fixed inputs
        let mut d = Decim2::default();
        let mut l: Vec<f64> = (0..64).map(|i| 0.5 * (i as f64 * 0.3).sin() + 0.01 * i as f64).collect();
        let mut r: Vec<f64> = (0..64).map(|i| 0.25 * (i as f64 * 0.11).cos() - 0.02 * i as f64).collect();
        d.process(&mut l, &mut r, 64);
        for (got, want) in l[..16].iter().zip([0.000630535302, 0.0296582077, 0.20917362, 0.494967014, 0.553139746, 0.446313679,
                                               0.226040229, -0.0628663599, -0.264161944, -0.348850757, -0.2355441, 0.00287498254,
                                               0.325818837, 0.595994771, 0.753670752, 0.726446569]) {
            near(*got, want);
        }
        for (got, want) in r[..8].iter().zip([0.00876146369, 0.100411624, 0.252222955, 0.165424943, 0.0656138882, 0.0362371765, -0.094232671, -0.145439923]) {
            near(*got, want);
        }
        for (got, want) in d.ya[0].iter().chain(d.ya[1].iter()).zip([0.282476753, 0.201390103, 0.188016713, -0.977469444, -0.957181096, -0.952582359]) {
            near(*got, want);
        }
        for i in 0..64 {
            l[i] = if i % 7 == 0 { 1.0 } else { 0.0 };
            r[i] = 0.0;
        }
        d.process(&mut l, &mut r, 64);
        for (got, want) in l[..16].iter().zip([0.445536435, 0.65833497, 0.264507681, -0.220583364, 0.230740204, 0.347767621, 0.07735046,
                                               -0.122103229, 0.391540021, 0.250846624, -0.121432438, 0.129762977, 0.428971112,
                                               0.0172563381, -0.0792298391, 0.36149022]) {
            near(*got, want);
        }
        // zero in, zero states: exact zeros
        let mut z = Decim2::default();
        let (mut zl, mut zr) = (vec![0.0; 16], vec![0.0; 16]);
        z.process(&mut zl, &mut zr, 16);
        assert!(zl[..8].iter().all(|&v| v == 0.0));

        // ramp: slope-limited blocks
        let mut ramp = Ramp { cur: 0.5, maxslope: 1.0 };
        let (mut s0, mut sl) = (0.0, 0.0);
        ramp.block(2.0, 4, &mut s0, &mut sl);
        assert_eq!((s0, sl, ramp.cur), (0.5, 0.375, 2.0));
        ramp.block(2.0, 4, &mut s0, &mut sl);
        assert_eq!((s0, sl, ramp.cur), (2.0, 0.0, 2.0));
        ramp.block(-1.0, 4, &mut s0, &mut sl);
        assert_eq!((s0, sl, ramp.cur), (2.0, -0.75, -1.0));
        ramp.block(-1.0, 4, &mut s0, &mut sl);
        assert_eq!((s0, sl, ramp.cur), (-1.0, 0.0, -1.0));

        // delay units: derived lengths / offsets / gains and the ramp's start
        let recs = [
            (DelayRec { fb: 100, time: 144, off: 0, vol: 128, mode: 0, tempo: 1, serial: 0, on: 1 }, 16538, 0, 0, 0.78125, 1.0, 17050),
            (DelayRec { fb: -64, time: 96, off: -300, vol: 64, mode: 1, tempo: 0, serial: 0, on: 1 }, 11025, 1241, 0, -0.5, 0.231662479, 12778),
            (DelayRec { fb: 128, time: 384, off: 300, vol: 0, mode: 2, tempo: 0, serial: 1, on: 1 }, 44100, 0, 1241, 1.0, 0.0, 45853),
            (DelayRec::default(), 1, 0, 0, 0.0, 0.0, 513),
        ];
        for (rec, want_d, want_ol, want_or, want_fb, want_gain, want_size) in recs {
            let mut d = Delay::default();
            d.build(&rec, 44100.0, 512, 120.0, false);
            assert_eq!((d.d, d.o_l, d.o_r, d.size, d.rpos), (want_d, want_ol, want_or, want_size, 0));
            assert_eq!(d.ramp.cur, 0.5);
            assert_eq!(d.ramp.maxslope, 0.001);
            near(d.fb, want_fb);
            near(d.gain, want_gain);
            assert_eq!(d.bl.len(), want_size as usize);
            assert_eq!(d.zero_run, 1 << 30);
            d.build(&rec, 44100.0, 512, 120.0, true);
            assert_eq!(d.ramp.cur, want_fb);
        }

        // write / process: an impulse pair through a delay of one sample
        let rec = DelayRec { fb: 100, time: 0, off: 0, vol: 128, mode: 0, tempo: 0, serial: 0, on: 1 };
        let mut d = Delay::default();
        d.build(&rec, 44100.0, 16, 120.0, true);
        let mut xl = [0.0; 8];
        let mut xr = [0.0; 8];
        xl[0] = 1.0;
        xr[0] = -0.5;
        xl[3] = 0.25;
        xr[5] = 0.125;
        d.write(&xl, &xr, 8);
        let (mut ol, mut orr) = ([0.0; 8], [0.0; 8]);
        d.process(8, &mut ol, &mut orr);
        let want_l = [0.0, 1.0, 0.78125, 0.610351562, 0.726837158, 0.56784153, 0.443626195, 0.346582965];
        let want_r = [0.0, -0.5, -0.390625, -0.305175781, -0.238418579, -0.186264515, -0.0205191523, -0.0160305877];
        for i in 0..8 {
            near(ol[i], want_l[i]);
            near(orr[i], want_r[i]);
        }
        assert_eq!((d.rpos, d.zero_run), (8, 0));
        let (mut ol, mut orr) = ([0.0; 8], [0.0; 8]);
        d.process(8, &mut ol, &mut orr);
        let want_l = [0.270767941, 0.211537454, 0.165263636, 0.129112216, 0.100868919, 0.0788038426, 0.061565502, 0.0480980485];
        let want_r = [-0.0125238967, -0.00978429426, -0.00764397989, -0.00597185929, -0.00466551507, -0.00364493365, -0.00284760441, -0.00222469095];
        for i in 0..8 {
            near(ol[i], want_l[i]);
            near(orr[i], want_r[i]);
        }
        assert_eq!((d.rpos, d.zero_run), (16, 0));
    }

    #[test]
    fn op_wave_matches_the_cpp() {
        // C++ opWave on a 5-harmonic operator with phases, shape 192, tension 64,
        // skew 128, sine 32 and pre-filter 96, then the flag variants
        let mut u = UnitRaw::default();
        u.op = vec![0u8; 0x828];
        let mut amps = [0f32; 256];
        let mut phs = [0f32; 256];
        amps[0] = 1.0;
        amps[1] = 0.5;
        amps[2] = 0.25;
        amps[3] = 0.125;
        amps[5] = 0.0625;
        phs[1] = 0.5;
        phs[2] = 0.25;
        phs[3] = 0.75;
        for k in 0..256 {
            u.op[0xc + 4 * k..0xc + 4 * k + 4].copy_from_slice(&amps[k].to_le_bytes());
            u.op[0x40c + 4 * k..0x40c + 4 * k + 4].copy_from_slice(&phs[k].to_le_bytes());
        }
        let seti = |u: &mut UnitRaw, off: usize, v: i32| u.op[off..off + 4].copy_from_slice(&v.to_le_bytes());
        seti(&mut u, 0x80c, 192);
        seti(&mut u, 0x810, 64);
        seti(&mut u, 0x814, 128);
        seti(&mut u, 0x818, 32);
        seti(&mut u, 0x81c, 96);
        u.op[0x820] = 1;
        u.op[0x821] = 0;
        u.op[0x822] = 1;
        let near_f = |got: f64, want: f64| assert!((got - want).abs() <= 1e-8 + 1e-6 * want.abs(), "{got} != {want}");
        let idx = [0usize, 1, 2, 3, 100, 1000, 4096, 8192, 16383, 16384];
        let check = |u: &UnitRaw, gibbs: bool, sum: f64, abs: f64, vals: [f64; 10]| {
            let t = op_wave(u, gibbs);
            assert_eq!(t.len(), 16385);
            let mut s = 0.0;
            let mut sa = 0.0;
            for v in &t {
                s += *v as f64;
                sa += (*v as f64).abs();
            }
            near_f(s, sum);
            near_f(sa, abs);
            for (i, w) in idx.iter().zip(vals) {
                near_f(t[*i] as f64, w);
            }
            assert_eq!(t[16384], t[0]);
        };
        check(&u, false, 6201.40787, 6201.45532, [0.011001871, 0.000244616851, -0.00369618949, -0.00297133555, 0.000416604715, 0.0286010522, 0.000644276734, 0.0105799818, 0.0292436723, 0.011001871]);
        check(&u, true, 6201.42304, 6201.42431, [0.0261616763, 0.0142416311, 0.00641093496, 0.0020368183, 0.000538798631, 0.0286074821, 0.000654142874, 0.0241957922, 0.0423122495, 0.0261616763]);
        u.op[0x820] = 0;
        u.op[0x821] = 1;
        check(&u, false, 4150.40114, 4150.58619, [0.0456348211, 0.0604315586, 0.101058595, 0.157765031, 0.966030896, 0.0744361058, 0.0455574878, 0.0456245206, 0.0604457557, 0.0456348211]);
        seti(&mut u, 0x80c, 300);
        check(&u, false, 14035.3333, 14037.132, [0.942661047, 0.976544082, 0.999580741, 1.00890422, 0.98661381, 0.64819479, 0.879355371, 0.920202434, 0.90513283, 0.942661047]);
        seti(&mut u, 0x810, -100);
        check(&u, false, 84.573837, 87.6681731, [0.00252737524, 0.00331883598, 0.00371982506, 0.00371432467, 0.000150078529, -2.79239357e-05, 7.41277036e-05, 0.267202526, 0.00151510374, 0.00252737524]);
        seti(&mut u, 0x818, 0);
        check(&u, false, 136.808878, 139.837585, [0.00762435934, 0.0101342415, 0.011523121, 0.0116651822, 0.000480590592, -2.17101078e-05, 5.96287391e-05, 0.268271446, 0.00454565231, 0.00762435934]);
        seti(&mut u, 0x81c, 0);
        check(&u, false, 136.790034, 229.866358, [-0.0112197669, -0.01123277, -0.011245748, -0.011258699, -0.0123808486, -0.00461730501, 0.0380904227, 0.00454773102, -0.0112067359, -0.0112197669]);
    }

    #[test]
    fn build_arts_masks_defaults_and_activity() {
        let mut s = StateRaw::default();
        for u in 0..10 {
            s.units[u].art = (0..K_ARTS[u]).map(|_| ArtRaw::default()).collect();
        }
        // op 1 art 1: envelope, LFO and base level
        let a = &mut s.units[0].art[1];
        a.fl = 0.25f32.to_bits() as i32;
        a.envdepth = 0.75;
        a.knobs = [1, 2, 3, 4];
        a.env = EnvRaw { pts: vec![pt(0.0, 0.0, 0.0, 0, 0), pt(0.1, 1.0, 0.0, 0, 0)], on: 1, ..EnvRaw::default() };
        a.lfo = EnvRaw { pts: vec![pt(0.0, 0.5, 0.0, 0, 0), pt(0.2, 0.5, 0.0, 0, 0)], on: 1, flags: 4, ..EnvRaw::default() };
        a.lfo_p = [7, 64, 32, 100];
        a.lfo5 = 5;
        let (arts, active) = build_arts(&s);
        // constructor masks: arts 0 / 3 additive everywhere, filter arts 2 / 3, operator art 4
        assert_eq!((arts[0].mode, arts[1].mode, arts[3].mode, arts[4].mode), (1, 0, 1, 1));
        assert_eq!((arts[36].mode, arts[37].mode, arts[38].mode), (1, 0, 1)); // filter 1 arts 0, 1, 2
        assert_eq!((arts[60].mode, arts[61].mode), (1, 0)); // FX unit
        assert_eq!((arts[0].env.offset, arts[1].env.offset), (0.5, 0.0));
        // only the operator's art 3 is unclamped
        assert!(arts[3].clamp_on == false);
        assert!(arts[0].clamp_on && arts[4].clamp_on && arts[36].clamp_on);
        // the art 1 fields
        let d = &arts[1];
        near(d.base, 0.25);
        near(d.file_env_depth, 0.75);
        assert_eq!(d.knobs, [1, 2, 3, 4]);
        assert_eq!(d.env_flags, 0);
        assert_eq!(d.lfo_flags, 4);
        assert_eq!(d.lfo_speed, 7);
        assert!(d.lfo_on);
        assert!(d.env.on);
        assert!(d.lfo_curve.clamp); // follows the art clamp (op art 1 is clamped)
        near(d.lfo_curve.offset, 0.5);
        near(d.wave.k, 1675.16992);
        assert_eq!(d.lfo_start, d.wave.start_phase.wrapping_add(5));
        assert!(active.contains(&1));
        // an art with no envelope and empty maps is still listed: an empty map is not the default map
        assert!(active.contains(&0));
    }

    #[test]
    fn parse_patch_builds_tables_spectra_and_shapers() {
        // C++ parsePatch: wavetables only for operators that can sound (or are
        // plucked), spectra only for band-limited non-plucked ones, shapers
        // rasterised per filter unit
        assert!(parse_patch(&[1, 2, 3]).is_none());
        let mut st = StateRaw::default();
        st.main = vec![0u8; 962];
        st.b4f6 = 1; // the Gibbs flag
        for u in 0..10 {
            st.units[u].art = (0..K_ARTS[u]).map(|_| ArtRaw::default()).collect();
        }
        let set_main = |s: &mut StateRaw, idx: usize, v: i32| s.main[4 * idx..4 * idx + 4].copy_from_slice(&v.to_le_bytes());
        set_main(&mut st, 3 + 8, 256); // op 1 → OUT (cell layer 0, row 0, col 8)
        // op 1: a plain sine operator, band-limited (0x827), not plucked
        st.units[0].op = vec![0u8; 0x828];
        st.units[0].op[0xc..0x10].copy_from_slice(&1.0f32.to_le_bytes());
        st.units[0].op[0x827] = 1;
        // op 2: plucked (0x826) — built although nothing routes to it, no spectrum
        st.units[1].op = vec![0u8; 0x828];
        st.units[1].op[0xc..0x10].copy_from_slice(&1.0f32.to_le_bytes());
        st.units[1].op[0x826] = 1;
        st.units[1].op[0x827] = 1;
        // op 3: unused and not plucked — no table
        st.units[2].op = vec![0u8; 0x828];
        // an envelope that makes operator art 1 active
        st.units[0].art[1].env = EnvRaw { pts: vec![pt(0.0, 0.0, 0.0, 0, 0), pt(0.1, 1.0, 0.0, 0, 0)], on: 1, ..EnvRaw::default() };
        // filter 1: waveshaper on, unipolar, identity shape curve (0→0, 1→1 at offset 0.5 clamped 0…1)
        st.units[6].f = vec![0u8; 0x2c];
        st.units[6].f[0x28..0x2c].copy_from_slice(&1i32.to_le_bytes());
        st.units[6].fbits = 1;
        st.units[6].shape = EnvRaw { pts: vec![pt(0.0, 0.0, 0.0, 0, 0), pt(1.0, 1.0, 0.0, 0, 0)], ..EnvRaw::default() };
        // filter 2: shaper off (also unipolar, but on=0); filter 3: bipolar flag clear, on=0
        st.units[7].fbits = 1;
        let blob = crate::sytrus::write_state(&st);
        let p = parse_patch(&blob).expect("the written state parses");
        assert!(p.gibbs);
        assert_eq!(p.arts.len(), 62);
        assert!(p.active_arts.contains(&1));
        assert_eq!(p.wave[0].len(), 16385);
        assert_eq!(p.wave[1].len(), 16385); // plucked: built despite no routing
        assert!(p.wave[2].is_empty()); // unused, not plucked
        assert_eq!(p.spectrum[0].len(), 8193); // rfft bins of the 16384 table
        assert!(p.spectrum[1].is_empty()); // plucked operators get no spectrum
        // spectrum DC bin = sum of the table (the unguarded 16384 points)
        let sum: f64 = p.wave[0][..16384].iter().map(|&v| v as f64).sum();
        assert!((p.spectrum[0][0].re - sum).abs() < 1e-6 * sum.abs().max(1.0), "{} vs {sum}", p.spectrum[0][0].re);
        assert!(p.spectrum[0][1].im.abs() > 1.0); // a sine's first bin is imaginary-dominant
        // shapers
        assert!(p.ws_on[0] && p.ws_uni[0]);
        assert_eq!(p.shaper_n[0], 32767); // unipolar: 2·0x4000 − 1
        assert_eq!(p.shaper[0].len(), 32769);
        assert_eq!(p.shaper[0][32768], p.shaper[0][32767]); // the duplicated guard point
        // the identity shape at offset 0.5 rasterises −0.5…+0.5 onto the int16 range
        assert_eq!(p.shaper[0][0], -32768.0);
        assert_eq!(p.shaper[0][32767], 32767.0);
        assert!(p.shaper[0][0] < p.shaper[0][16384] && p.shaper[0][16384] < p.shaper[0][32767]);
        assert!((0..=32767).all(|i| (-32768.0..=32767.0).contains(&p.shaper[0][i])));
        assert!(!p.ws_on[1] && p.shaper[1].is_empty() && p.shaper_n[1] == 0);
        assert!(p.ws_uni[1]); // set even though the shaper is off
        assert!(!p.ws_on[2]);
    }
}

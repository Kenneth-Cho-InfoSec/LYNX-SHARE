//! Port of the Harmor engine's modulation core (`src/core/Harmor.cpp` §512–1432):
//! the generic point `Curve`, the articulator time envelope (`EnvDef`), the
//! parametric LFO (`LfoGen`) and the articulators (`Art` / `ArtState`).
//!
//! The derived `Part`/`Patch` live in `harmor_patch`; the sample `Engine`
//! render is not ported yet, see `PORTING.md`. Types follow the C++ (`f64`
//! where the model holds a Python float, rounded through `f32` at the same places).

use crate::harmor::{ArtData, CurveData, Point};

pub(crate) const PI: f64 = 3.141592653589793;
pub(crate) const LN2: f64 = std::f64::consts::LN_2;

/// `double` holding a float32 value, as the model rounds at chosen places.
pub(crate) fn f32d(x: f64) -> f64 {
    x as f32 as f64
}

/// Python `round()` / numpy `rint` via the 2^52 add-remove trick (half to even).
pub(crate) fn rnd(x: f64) -> f64 {
    if !(x.abs() < 4503599627370496.0) {
        return x;
    }
    let big = 4503599627370496.0f64.copysign(x);
    (x + big) - big
}

pub(crate) fn rndi(x: f64) -> i64 {
    rnd(x) as i64
}

pub(crate) fn sgn(x: f64) -> f64 {
    if x > 0.0 { 1.0 } else if x < 0.0 { -1.0 } else { 0.0 }
}

// ---------------------------------------------------------------------------------------------------------------
// The generic point curve (hcurve.py): shaping curves, envelopes, LFO amounts and maps.

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Curve {
    pub dx: Vec<f64>,
    pub y: Vec<f64>,
    pub t: Vec<f64>,
    pub mode: Vec<i32>,
    pub sign: Vec<i32>,
    pub k: Vec<[f64; 3]>,
    pub c: f64,
    pub length: f64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CurveSt {
    pub idx: i32,
    pub rate: f64,
    pub t: f64,
    pub ys: f64,
    pub dl: f64,
    pub v: f64,
}

impl Curve {
    pub fn new(pts: &[Point], centre: f64) -> Self {
        let mut c = Self::default();
        c.build(pts, centre);
        c
    }

    pub fn build(&mut self, pts_in: &[Point], centre: f64) {
        let mut pts: Vec<Point> = pts_in.to_vec();
        if pts.is_empty() {
            pts.push(Point::default()); // (the model needs at least one point)
        }
        let n = pts.len();
        self.dx = vec![0.0; n];
        self.y = vec![0.0; n];
        self.t = vec![0.0; n];
        self.mode = vec![0; n];
        self.sign = vec![0; n];
        self.k = vec![[0.0; 3]; n];
        self.length = 0.0;
        for i in 0..n {
            self.dx[i] = f32d(pts[i].dx);
            self.y[i] = f32d(pts[i].y);
            self.t[i] = f32d(pts[i].tension);
            self.mode[i] = pts[i].mode;
            self.length += self.dx[i];
        }
        self.c = centre;
        let ln1m = 1000001.0f64.ln();
        for i in 1..n {
            let t = self.t[i];
            let m = self.mode[i];
            let mut s: i32 = if t == 0.0 { 0 } else if t > 0.0 { 1 } else { -1 };
            let mut nn: i64 = 0;
            if (3..=6).contains(&m) {
                let v = f32d(1.0 - t.abs() * 0.6);
                nn = rndi(f32d((v * ln1m).exp() - 1.0) * 0.001);
                if m == 3 && t >= 0.0 {
                    nn += 1;
                }
            }
            let (mut k10, mut k14, mut k18) = (0.0f64, 0.0f64, 0.0f64);
            if m == 6 {
                k10 = f32d(nn as f64 + 0.5);
                k14 = f32d(2.0 * PI);
                if nn == 0 && s > 0 {
                    s = 2;
                }
            } else if m < 2 {
                if t != 0.0 {
                    let mut q = f32d((f32d(t.abs()) * ln1m).exp() - 1.0);
                    q = if t > 0.0 { q } else { -q };
                    k10 = q;
                    k14 = f32d(1.0 / q.abs());
                    k18 = f32d((q.abs() + 1.0).ln());
                }
            } else if m == 3 {
                let sg = if t < 0.0 { -1.0 } else { 1.0 };
                k18 = f32d(sg * 0.5);
                k10 = f32d((nn + 1) as f64);
                k14 = f32d(1.0 / f32d(k10 - sg));
            } else if m == 4 {
                k10 = f32d((nn + 1) as f64);
                k14 = f32d(1.0 / k10);
            } else if m == 5 {
                let sg = if t < 0.0 { -1.0 } else { 1.0 };
                k18 = f32d(sg * 0.5);
                k10 = f32d(((nn + 1) * 2) as f64);
                k14 = f32d(2.0 * PI);
            } else if m == 7 || m == 8 {
                k10 = t;
            } else if m == 9 {
                k10 = f32d(t.abs());
            } else if m == 10 {
                // monotone cubic through the neighbouring points (no loop wrapping)
                const tiny: f64 = 5.960464477539063e-08;
                let x6 = self.dx[i].max(tiny);
                let yi = self.y[i];
                let j = i as i64 - 1;
                let y9 = if j >= 0 { self.y[j as usize] } else { yi };
                let mut x8 = y9;
                let mut x7 = 1.0f64;
                if j < 0 || self.mode[j.max(0) as usize] != 10 {
                    x7 = 1.0;
                } else {
                    x7 = self.dx[j as usize] / x6;
                    if j - 1 >= 0 {
                        x8 = self.y[(j - 1) as usize];
                    }
                }
                let kk = i + 1;
                let (mut in1, mut d19) = (yi, 1.0f64);
                if kk < n && self.mode[kk] == 10 {
                    d19 = self.dx[kk] / x6;
                    in1 = self.y[kk];
                }
                let d = yi - y9;
                if d.abs() >= tiny {
                    x8 = (x8 - y9) / d;
                    let d24 = x7.max(tiny);
                    d19 = d19.max(tiny);
                    let d26 = ((in1 - y9) / d - 1.0) / d19;
                    let d21 = (-x8) / d24;
                    let (mut a10, mut a14) = (0.0f32, 0.0f32);
                    let (fd26, fd19, fd21, fd24) = (d26 as f32, d19 as f32, d21 as f32, d24 as f32);
                    if fd26 > 0.0 {
                        let f25 = fd19 * 2.0f32 + 1.0;
                        let f18 = fd19 + 2.0;
                        a10 = ((fd26 * 1.0) * (f25 + f18)) / ((f25 * fd26) + (f18 * 1.0));
                    }
                    if fd21 > 0.0 {
                        let f18 = 2.0f32 + fd24;
                        let f25 = 1.0 + fd24 * 2.0;
                        a14 = ((1.0 * fd21) * (f18 + f25)) / ((f18 * 1.0) + (f25 * fd21));
                    }
                    k10 = a10 as f64;
                    k14 = a14 as f64;
                    k18 = f32d(1.0 - t.abs());
                } else {
                    s = 2;
                }
            } else if m == 11 || m == 12 {
                let d = (t.abs() * 0.9).max(1.52587890625e-05);
                let u = 1.0 - d;
                k10 = f32d(1.0 - u * u * u);
                k14 = f32d((1.0 - k10) / k10);
                k18 = k14;
                if s > 0 {
                    k14 = -k14;
                    k18 = f32d(k14 - 1.0);
                }
                if m == 12 {
                    k14 = f32d(k14 * 0.5);
                    k18 = f32d(k18 * 0.5);
                }
            }
            if m < 16 && m >= 0 && ((0x1b83u32 >> m) & 1) != 0 && t == 0.0 {
                s = 2;
            }
            self.sign[i] = s;
            self.k[i] = [k10, k14, k18];
        }
    }

    pub fn size(&self) -> i32 {
        self.dx.len() as i32
    }
    pub fn val(&self, i: i32) -> f64 {
        self.y[i as usize] - self.c
    }

    /// Segment shape (0…1) at position `t` of segment `i` (point modes 0–12; unknown modes are linear).
    pub fn shape(&self, i: i32, t: f64) -> f64 {
        let u = i as usize;
        let m = self.mode[u];
        let s = self.sign[u];
        let (k10, k14, k18) = (self.k[u][0], self.k[u][1], self.k[u][2]);
        if s == 2 {
            return f32d(t);
        }
        match m {
            7 => {
                let w = if s > 0 { 1.0 - t } else { t };
                let w3 = w * w * w;
                f32d(t - (w3 * w3 - w) * k10)
            }
            0 => {
                if k10 != 0.0 {
                    f32d(if k10 > 0.0 {
                        1.0 - (((1.0 - t) * k18).exp() - 1.0) * k14
                    } else {
                        ((t * k18).exp() - 1.0) * k14
                    })
                } else {
                    f32d(t)
                }
            }
            2 => 0.0, // hold
            3 => (rndi(t * k10 - k18) as f32 as f64) * k14,
            5 => (rndi(t * k10 - k18) & 1) as f64,
            6 => {
                if s < 0 {
                    f32d((((t * k10 + 0.75) * k14).sin() + 1.0) * 0.5)
                } else {
                    let v = t * k10 - 0.5;
                    let r = rnd(v - 0.5);
                    f32d(((v - r) * 2.0 - 1.0).abs())
                }
            }
            9 => {
                let g = if s < 1 {
                    1.0 - (t * 1.5707963705062866).cos()
                } else {
                    (t * 1.5707963705062866).sin()
                };
                f32d(t - (t - g) * k10)
            }
            4 => {
                let v = t * k10 - 0.5;
                let r = rnd(v - 0.5);
                let mut d = (v - r) * 2.0 - 1.0;
                if s < 0 {
                    let a = 1.0 - d.abs();
                    d = (1.0 - a * a * a) * (if d >= 0.0 { 1.0 } else { -1.0 });
                } else {
                    d = d * d * d;
                }
                f32d((r + d * 0.5 + 1.0) * k14)
            }
            8 => {
                if t < 0.5 {
                    let x = t * 2.0;
                    let w = if s > 0 { 1.0 - x } else { x };
                    let w3 = w * w * w;
                    f32d((x - (w3 * w3 - w) * k10) * 0.5)
                } else {
                    let x = (1.0 - t) * 2.0;
                    let w = if s > 0 { 1.0 - x } else { x };
                    let w3 = w * w * w;
                    f32d(1.0 - (x - (w3 * w3 - w) * k10) * 0.5)
                }
            }
            1 => {
                let f = |x: f64| {
                    if k10 == 0.0 {
                        x
                    } else if k10 > 0.0 {
                        1.0 - (((1.0 - x) * k18).exp() - 1.0) * k14
                    } else {
                        ((x * k18).exp() - 1.0) * k14
                    }
                };
                if t < 0.5 {
                    f32d(f(t * 2.0) * 0.5)
                } else {
                    f32d(1.0 - f((1.0 - t) * 2.0) * 0.5)
                }
            }
            10 => {
                let t2 = t * t;
                let t1 = t - 1.0;
                f32d(t + (((t2 * 3.0 - t2 * 2.0 * t) + t2 * t1 * k10 + t * t1 * t1 * k14) - t) * k18)
            }
            11 => {
                if s < 1 {
                    f32d(k14 / (1.0 - k10 * t) - k18)
                } else {
                    f32d(k14 / (1.0 - k10 * (1.0 - t)) - k18)
                }
            }
            12 => {
                if t < 0.5 {
                    if s < 1 {
                        f32d(k14 / (1.0 - k10 * t * 2.0) - k18)
                    } else {
                        f32d(k14 / (1.0 - k10 * (1.0 - t * 2.0)) - k18)
                    }
                } else {
                    let d = (1.0 - t) * 2.0;
                    if s < 1 {
                        f32d((1.0 - k14 / (1.0 - k10 * d)) + k18)
                    } else {
                        f32d((1.0 - k14 / (1.0 - k10 * (1.0 - d))) + k18)
                    }
                }
            }
            _ => f32d(t), // (modes 13+ are not decoded: linear)
        }
    }

    pub fn start(&self) -> CurveSt {
        let mut st = CurveSt::default();
        if self.dx[0] == 0.0 {
            st.rate = 1.0;
            st.t = 1.0;
        } else {
            st.rate = 1.0 / self.dx[0];
            st.t = 0.0;
        }
        st.ys = f32d(self.val(0));
        st.dl = 0.0;
        st.v = st.ys;
        st
    }

    pub fn step(&self, st: &mut CurveSt, step: f64) -> f64 {
        let n = self.size();
        if !(0 <= st.idx && st.idx <= n - 1) {
            return st.v;
        }
        let mut t = st.t + step * st.rate;
        let mut rate = st.rate;
        let mut idx = st.idx;
        while t >= 1.0 {
            let old = idx;
            t = if rate == 0.0 { step } else { (t - 1.0) / rate };
            st.ys = f32d(self.val(idx));
            if idx < n - 1 {
                idx += 1;
            }
            st.dl = f32d(self.val(idx) - st.ys);
            if old == idx {
                t = 0.0;
                rate = 0.0;
            } else {
                let d = self.dx[idx as usize];
                if d <= 0.0 {
                    rate = 1.0;
                    t += 1.0;
                } else {
                    rate = 1.0 / d;
                    t *= rate;
                }
            }
        }
        st.t = t;
        st.rate = rate;
        st.idx = idx;
        st.v = f32d(st.ys + f32d(self.shape(idx, t)) * st.dl);
        st.v
    }

    pub fn value_at(&self, x: f64) -> f64 {
        let mut st = self.start();
        self.step(&mut st, x)
    }

    /// Values after stepping to the absolute positions `xs` (`xs[0]` may be 0 = start value).
    pub fn render_at(&self, xs: &[f64]) -> Vec<f32> {
        let mut st = self.start();
        let mut prev = 0.0;
        let mut out = Vec::with_capacity(xs.len());
        for (i, &x) in xs.iter().enumerate() {
            if x == 0.0 && i == 0 {
                out.push(st.v as f32);
                continue;
            }
            out.push(self.step(&mut st, x - prev) as f32);
            prev = x;
        }
        out
    }

    /// Table render: `n` values, step = length/(n − 1) unless given (> 0).
    pub fn render(&self, n: i32, step_in: f64) -> Vec<f32> {
        if n <= 0 {
            return Vec::new();
        }
        let mut stp = step_in;
        if !(stp > 0.0) {
            stp = self.length / (n - 1) as f64;
        }
        let mut st = self.start();
        let mut out = Vec::with_capacity(n as usize);
        for _ in 0..n {
            out.push(st.v as f32);
            self.step(&mut st, stp);
        }
        out
    }

    pub fn constant(&self) -> bool {
        self.y.iter().all(|&v| (v as f32) == (self.y[0] as f32))
    }
}

/// log2(i + 1)·length/9 for i = 0…515: per-partial sampling positions of the shaping curves.
pub fn harmonic_positions(length: f64) -> Vec<f64> {
    let l = length / 9.0;
    (0..516).map(|i| ((i + 1) as f64).log2() * l).collect()
}

// ---------------------------------------------------------------------------------------------------------------
// Time envelope of the articulators (henv.py)

#[derive(Debug, Clone, PartialEq)]
pub struct EnvState {
    pub idx: i32,
    pub stage: i32,
    pub sub: i32,
    pub mod_: f64,
    pub rate: f64,
    pub t: f64,
    pub ys: f64,
    pub dl: f64,
    pub out: f64,
    // arpeggio: chord position played, this note's place, chord size, held level, muted
    pub aidx: i32,
    pub own: i32,
    pub cnt: i32,
    pub hold: f64,
    pub muted: bool,
    pub sc: [f64; 4],
    pub susmod: f64,
    pub loopstop: bool,
}

impl Default for EnvState {
    fn default() -> Self {
        Self {
            idx: 0,
            stage: 1,
            sub: 1,
            mod_: 0.0,
            rate: 0.0,
            t: 0.0,
            ys: 0.0,
            dl: 0.0,
            out: 0.0,
            aidx: -1,
            own: -1,
            cnt: -1,
            hold: 0.0,
            muted: false,
            sc: [1.0, 1.0, 0.0, 1.0],
            susmod: 0.0,
            loopstop: false,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct EnvDef {
    pub c: Curve,
    pub flags: i32,
    pub enabled: i32,
    pub decay: i32,
    pub loop_: i32,
    pub sus: i32,
    pub rel: i32,
    pub scale: [f64; 4],
    pub rate: f64,
    pub w: Vec<f64>,
    /// point arpeggio markers (1 below, 2 same, 3 above)
    pub arp: Vec<i32>,
    pub arp_on: bool,
    pub zero_loop: bool,
}

impl EnvDef {
    pub fn new() -> Self {
        Self { scale: [1.0, 1.0, 0.0, 1.0], rate: 1.0, ..Self::default() }
    }

    pub fn build(&mut self, part: &CurveData, centre: f64, r: f64, knobs: bool) {
        self.c.build(&part.pts, centre);
        self.arp = part.pts.iter().map(|pt| pt.arp).collect();
        self.flags = part.hdr[0];
        self.enabled = part.hdr[1];
        self.decay = part.hdr[2];
        self.loop_ = part.hdr[3];
        self.sus = part.hdr[4];
        let kn = if knobs { part.adsr } else { [128, 128, 0, 128] };
        for i in 0..4 {
            self.scale[i] = f32d(kn[i] as f64 / 128.0);
        }
        self.rate = r;
        let n = self.c.size();
        self.rel = if self.sus >= 0 { self.sus } else if self.loop_ >= 0 { n - 1 } else { -1 };
        self.weights();
        let tm = |i: i32| {
            let mut t = 0.0;
            for k in 0..=i {
                if k < n {
                    t += self.c.dx[k as usize];
                }
            }
            t
        };
        self.zero_loop = self.rel >= 0 && self.loop_ >= 0 && tm(self.rel) - tm(self.loop_) <= 0.0;
        self.arp_on = false;
        for (i, &a) in self.arp.iter().enumerate() {
            self.arp_on = self.arp_on || (a != 0 && (i as i32) <= self.sus);
        }
        self.arp_on = self.arp_on && !self.zero_loop;
    }

    pub fn set_chord(&self, s: &mut EnvState, own: i32, cnt: i32) {
        s.own = own;
        s.cnt = cnt;
        if s.stage == 5 && cnt < 1 {
            self.release(s);
        }
    }

    fn weights(&mut self) {
        let d = self.c.dx.clone();
        let n = self.c.size();
        let i15 = self.decay.max(0);
        let l80 = if self.sus >= 0 { self.sus } else { n - 1 };
        let l7c = if self.loop_ >= 0 { self.loop_ } else { l80 };
        let (mut l98, mut l90, mut l88) = (0.0, 0.0, 0.0);
        for i in 0..n {
            if i <= i15 {
                l98 += d[i as usize];
            } else if i <= l7c {
                l90 += d[i as usize];
            }
            if i > l80 {
                l88 += d[i as usize];
            }
        }
        self.w = vec![0.0; n as usize];
        let mut d21 = l98;
        let mut d20 = 0.0;
        for i in 0..n {
            let di = d[i as usize];
            if i > i15 {
                self.w[i as usize] = 1.0;
                if i > l80 {
                    d20 = d21 - di;
                    self.w[i as usize] = if (self.flags & 0x80) == 0 {
                        f32d(d20 / l88.max(1.52587890625e-05))
                    } else {
                        1.0
                    };
                } else {
                    if i <= l7c {
                        self.w[i as usize] = f32d((d21 + di) / l90.max(1.52587890625e-05));
                    }
                    d20 = d21 + di;
                    if i == l80 {
                        d20 = l88;
                    }
                }
            } else {
                d20 = 0.0;
                if i != i15 {
                    d20 = d21 - di;
                    self.w[i as usize] = f32d(d20 / l98.max(1.52587890625e-05));
                }
            }
            d21 = d20;
        }
    }

    /// Point value with the sustain-level offset (clamped to [0, 1]) minus the centre.
    pub fn val(&self, i: i32, mod_: f64) -> f64 {
        let mut v = self.c.y[i as usize];
        if mod_ != 0.0 {
            v = (v + f32d(self.w[i as usize] * mod_)).clamp(0.0, 1.0);
        }
        v - self.c.c
    }

    pub fn start(&self) -> EnvState {
        let mut s = EnvState::default();
        s.idx = 0;
        s.mod_ = 0.0;
        s.stage = if self.decay < 0 { 3 } else { 1 };
        if self.c.dx[0] == 0.0 {
            s.rate = 1.0;
            s.t = 1.0;
        } else {
            s.rate = self.rate / self.c.dx[0];
            s.t = 0.0;
        }
        s.sub = s.stage;
        s.ys = f32d(self.val(0, 0.0));
        s.dl = 0.0;
        s.out = s.ys;
        for i in 0..4 {
            s.sc[i] = f32d(self.scale[i]);
        }
        s.susmod = if self.sus >= 0 { s.sc[2] } else { 0.0 };
        s.loopstop = self.zero_loop || s.sc[1] <= 0.0;
        s
    }

    /// Global envelope attack/decay scale, sustain offset, release scale.
    pub fn global_scales(&self, s: &mut EnvState, g: &[f64; 4]) {
        s.sc = [
            f32d(s.sc[0] * g[0]),
            f32d(s.sc[1] * g[1]),
            f32d(s.sc[2] + g[2]),
            f32d(s.sc[3] * g[3]),
        ];
        s.susmod = if self.sus >= 0 { s.sc[2] } else { 0.0 };
        s.loopstop = s.loopstop || s.sc[1] <= 0.0;
        if s.stage >= 2 {
            s.mod_ = s.susmod;
        }
        s.out = f32d(self.val(0, s.mod_));
    }

    pub fn step(&self, s: &mut EnvState, dt: f64) -> f64 {
        let n = self.c.size();
        if !(0 <= s.idx && s.idx <= n - 1) {
            return s.out;
        }
        s.t += dt * s.rate;
        while s.t >= 1.0 {
            s.t = if s.rate == 0.0 { dt } else { (s.t - 1.0) / s.rate };
            s.ys = f32d(self.val(s.idx, s.mod_));
            if self.arp_on && s.stage < 6 && self.arp[s.idx as usize] != 0 {
                if s.stage == 5 {
                    s.aidx = -1;
                    self.release(s);
                } else if s.cnt > 0 {
                    let a = ((s.aidx.max(0) - 2 + self.arp[s.idx as usize] + s.cnt) % s.cnt) as i32;
                    s.aidx = a;
                    s.muted = a != s.own;
                    s.hold = s.ys;
                }
            }
            let mut stop = false;
            if s.idx < self.rel || self.rel < 0 || s.stage > 5 {
                if self.decay >= 0 && s.idx >= self.decay && s.sub < 3 {
                    s.stage = s.stage.max(3);
                    s.sub = 3;
                    s.mod_ = s.susmod;
                }
                if s.idx < n - 1 {
                    s.idx += 1;
                } else {
                    s.stage = 9;
                    stop = true;
                }
            } else if self.loop_ < 0 {
                stop = true;
            } else {
                s.sub = 4;
                s.idx = self.loop_ + 1;
                stop = s.loopstop;
                if s.idx > n - 1 {
                    s.idx = n - 1;
                }
            }
            if !s.muted {
                s.dl = f32d(self.val(s.idx, s.mod_) - s.ys);
            } else {
                s.ys = s.hold;
                s.dl = 0.0;
            }
            if !stop {
                let kx = (if s.stage > 2 { 1 } else { 0 }) + (if s.stage >= 6 && self.sus >= 0 { 2 } else { 0 });
                let d = self.c.dx[s.idx as usize] * s.sc[kx as usize];
                if d <= 0.0 {
                    s.rate = 1.0;
                    s.t += 1.0;
                } else {
                    s.rate = self.rate / d;
                    s.t *= s.rate;
                }
            } else {
                s.t = 0.0;
                s.rate = 0.0;
            }
        }
        s.out = if s.dl == 0.0 {
            s.ys
        } else {
            f32d(s.ys + f32d(self.c.shape(s.idx, s.t)) * s.dl)
        };
        s.out
    }

    pub fn release(&self, s: &mut EnvState) {
        if s.stage < 6 {
            // the note playing an arpeggio carries on to the next marker (stage 5)
            let mut wait = false;
            let n = self.c.size();
            if s.aidx >= 0 && !s.muted && s.cnt >= 2 && (0..=n - 1).contains(&s.idx) {
                let mut u = s.idx;
                let mut end = s.idx;
                loop {
                    if self.arp[u as usize] != 0 {
                        wait = true;
                        break;
                    }
                    if u == self.sus && self.sus >= 0 && self.loop_ >= 0 {
                        u = self.loop_ + 1;
                        end = end.max(u);
                    } else {
                        u += 1;
                        if u > n - 1 {
                            break;
                        }
                    }
                    if u == end || u > n - 1 {
                        break;
                    }
                }
            }
            if wait {
                s.stage = 5;
            } else {
                if self.sus >= 0 {
                    s.idx = self.sus.min(self.c.size() - 1);
                    s.mod_ = f32d(s.mod_ + (s.out - self.val(s.idx, s.mod_)));
                    s.t = 1.0;
                    s.muted = false;
                    s.sub = 6;
                }
                s.stage = 6;
            }
            if s.rate == 0.0 {
                s.t = 1.0;
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Parametric LFO waveform (hart.LFOGen)

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct LfoGen {
    pub t: f64,
    pub k3: f64,
    pub k4: f64,
    pub k0: f64,
    pub k1: f64,
    pub uni: bool,
    pub e5: u32,
    pub e6: u32,
    pub e7: u32,
    pub start0: u32,
    pub start: u32,
}

const U32MASK: i64 = 0xffff_ffff;

impl LfoGen {
    pub fn build(&mut self, knobs: &[i32; 4], extra: i32, flags: i32) {
        let ten = knobs[1];
        let skew = knobs[2];
        let pw = knobs[3];
        let x = ((ten.abs() as f32) * 0.0078125f32) as f64;
        let mut d5 = f32d((x * 21.0f64.ln()).exp() - 1.0) * 0.05;
        d5 = (f32d(d5) * 999999984306749440.0f64.ln()).exp();
        self.t = f32d((d5 - 1.0) * sgn(ten as f64));
        if self.t != 0.0 {
            self.k3 = f32d(1.0 / self.t.abs());
            self.k4 = f32d((self.t.abs() + 1.0).ln());
        } else {
            self.k3 = 0.0;
            self.k4 = 0.0;
        }
        let sk = ((skew as f32) * 0.00390625f32) as f64;
        let p = ((pw as f32) * 0.0078125f32) as f64;
        self.uni = (flags & 4) != 0;
        self.e7 = if p > 0.0 {
            (rndi((((1.0 - p) as f32) * 4294967296.0f32 - 1.0) as f64) & U32MASK) as u32
        } else {
            0xffff_ffff
        };
        let mut d2 = (((1.0 - p) as f32 as f64 / 2.0) - sk * (1.0 - p.abs())) * 4294967296.0;
        if d2 > self.e7 as f64 - 1.0 {
            d2 = self.e7 as f64 - 1.0;
        } else if d2 < 1.0 {
            d2 = 1.0;
        }
        self.e5 = (rndi(d2) & U32MASK) as u32;
        if p < 0.0 {
            self.e6 = (rndi(d2 + ((p as f32) * 4294967296.0f32) as f64) & U32MASK) as u32;
            if self.e6 == 0 {
                self.e6 = 1;
            }
        } else {
            self.e6 = self.e5;
        }
        self.k0 = f32d(2.0 / self.e6 as f64);
        let span = self.e7.wrapping_sub(self.e5);
        self.k1 = if span != 0 { f32d(2.0 / span as f64) } else { 0.0 };
        self.start0 = self.e5.wrapping_add(span >> 1).wrapping_add(1);
        self.start = self.start0.wrapping_add(extra as u32);
    }

    pub fn value(&self, ph: u32) -> f64 {
        let mut x = 0.0;
        if ph > self.e7 {
            return 1.0;
        }
        if ph < self.e6 {
            x = 1.0 - ((ph as f32) * (self.k0 as f32)) as f64;
        } else if ph < self.e5 {
            return -1.0;
        } else {
            x = (((ph - self.e5) as f32) * (self.k1 as f32)) as f64 - 1.0;
        }
        let curve = |a: f64| {
            if self.t == 0.0 {
                a
            } else if self.t > 0.0 {
                1.0 - (((1.0 - a) * self.k4).exp() - 1.0) * self.k3
            } else {
                ((a * self.k4).exp() - 1.0) * self.k3
            }
        };
        if !self.uni {
            let v = f32d(curve(x.abs())).abs();
            return if x < 0.0 || (x == 0.0 && x.is_sign_negative()) { -v } else { v };
        }
        let u = ((x + 1.0) as f32 * 0.5f32) as f64;
        f32d(curve(u) * 2.0 - 1.0)
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Articulators (hart.py)

pub const MAP_IN_KEY: usize = 2;

#[derive(Debug, Clone, PartialEq)]
pub struct Art {
    pub k: i32,
    pub mode: i32,
    pub centre: f64,
    pub env_depth: f64,
    pub lfo_depth: f64,
    pub smooth: f64,
    pub base: f64,
    pub has_env: bool,
    pub env_global: bool,
    pub lfo_on: bool,
    pub lfo_global: bool,
    pub env: EnvDef,
    pub lfo_env: EnvDef,
    pub r#gen: LfoGen,
    pub lfo_inc98: f64,
    pub lfo_inc: f64,
    pub has_map_rand: bool,
    pub has_map_uni: bool,
    pub map_rand: Curve,
    pub map_uni: Curve,
    pub has_map: [bool; 11],
    pub maps: [Curve; 11],
    /// −1 env, −2 LFO, map indices
    pub order: [i32; 12],
    pub order_count: i32,
}

impl Default for Art {
    fn default() -> Self {
        Self {
            k: 0,
            mode: 0,
            centre: 0.0,
            env_depth: 0.0,
            lfo_depth: 0.0,
            smooth: 0.0,
            base: 0.0,
            has_env: false,
            env_global: false,
            lfo_on: false,
            lfo_global: false,
            env: EnvDef::new(),
            lfo_env: EnvDef::new(),
            r#gen: LfoGen::default(),
            lfo_inc98: 0.0,
            lfo_inc: 0.0,
            has_map_rand: false,
            has_map_uni: false,
            map_rand: Curve::default(),
            map_uni: Curve::default(),
            has_map: [false; 11],
            maps: std::array::from_fn(|_| Curve::default()),
            order: [0; 12],
            order_count: 0,
        }
    }
}

impl Art {
    pub fn mode_of(k: i32) -> i32 {
        const M1: [i32; 23] = [0, 2, 4, 5, 12, 13, 14, 15, 17, 18, 23, 24, 27, 28, 29, 30, 33, 36, 38, 39, 40, 41, 42];
        const M2: [i32; 9] = [2, 14, 23, 28, 30, 38, 39, 41, 42];
        if M2.contains(&k) {
            2
        } else if M1.contains(&k) {
            1
        } else {
            0
        }
    }

    pub fn comb(&self, acc: f64, v: f64) -> f64 {
        match self.mode {
            0 => f32d(acc * v),
            1 => f32d(acc + v),
            _ => f32d(f32d(acc * v) * 2.0),
        }
    }

    pub fn build(&mut self, index: i32, a: &ArtData, env_rate: f64, tempo_rate: f64) {
        self.k = index;
        self.mode = Self::mode_of(index);
        self.centre = if self.mode >= 1 { 0.5 } else { 0.0 };
        self.env_depth = f32::from_bits(a.a[1] as u32) as f64;
        self.lfo_depth = f32::from_bits(a.a[2] as u32) as f64;
        let en = |c: &CurveData| c.hdr[1] != 0;
        let ef = a.parts[0].hdr[0];
        self.has_env = en(&a.parts[0]);
        if self.has_env {
            let r = if (ef & 1) != 0 { tempo_rate } else { env_rate };
            self.env.build(&a.parts[0], self.centre, r, true);
        }
        self.env_global = self.has_env && (ef & 2) != 0;
        self.lfo_on = en(&a.parts[1]);
        if self.lfo_on {
            let lp = &a.parts[1];
            let flags = lp.hdr[0];
            self.lfo_global = (flags & 2) != 0;
            let lrate = if (flags & 1) == 0 { env_rate } else { tempo_rate };
            self.lfo_env.build(lp, 0.5, lrate, false);
            self.r#gen.build(&lp.lfo, lp.lfo2, flags);
            let v = f32d(lp.lfo[0] as f64 * 1.52587890625e-05);
            let inc = f32d((f32d(v) * 10001.0f64.ln()).exp() - 1.0) * 6871947.6736 * lrate;
            self.lfo_inc98 = rndi(inc.min(805306368.0)) as f64;
            self.lfo_inc = if (flags & 8) != 0 { 0.0 } else { self.lfo_inc98 };
        }
        self.base = if self.mode == 1 { 0.0 } else { 1.0 };
        for i in 2..11 {
            let mp = &a.parts[i];
            let mut cst = !mp.pts.is_empty();
            for p in &mp.pts {
                if (p.y as f32) != (mp.pts[0].y as f32) {
                    cst = false;
                }
            }
            if i == 7 {
                if !cst && en(mp) {
                    self.has_map_rand = true;
                    self.map_rand.build(&mp.pts, self.centre);
                }
                if !en(mp) {
                    cst = false;
                }
            } else if i == 8 {
                if !cst {
                    self.has_map_uni = true;
                    self.map_uni.build(&mp.pts, self.centre);
                }
            } else if !cst {
                self.has_map[i] = true;
                self.maps[i].build(&mp.pts, self.centre);
            }
            if cst {
                let v = f32d(f32d(mp.pts[0].y) - self.centre);
                self.base = match self.mode {
                    0 => f32d(self.base * v),
                    1 => f32d(self.base + v),
                    _ => f32d(f32d(self.base * v) * 2.0),
                };
            }
        }
        self.order_count = 0;
        if self.has_env {
            self.order[self.order_count as usize] = -1;
            self.order_count += 1;
        }
        if self.lfo_on {
            self.order[self.order_count as usize] = -2;
            self.order_count += 1;
        }
        for i in 2..11 {
            if self.has_map[i] {
                self.order[self.order_count as usize] = i as i32;
                self.order_count += 1;
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ArtInputs {
    pub in_: [f64; 11],
    pub lspeed: f64,
    pub lamt: f64,
}

impl Default for ArtInputs {
    fn default() -> Self {
        Self { in_: [0.0; 11], lspeed: 1.0, lamt: 1.0 }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ArtState<'a> {
    pub a: Option<&'a Art>,
    pub base: f64,
    pub out: f64,
    pub acc: f64,
    pub depth: f64,
    pub es_scale0: f64,
    pub lout: f64,
    pub es: EnvState,
    pub ls: EnvState,
    pub lph: u32,
    pub cache_x: [f64; 11],
    pub cache_v: [f64; 11],
    pub cached: [bool; 11],
}

impl<'a> ArtState<'a> {
    pub fn new() -> Self {
        Self {
            a: None,
            base: 0.0,
            out: 0.0,
            acc: 0.0,
            depth: 1.0,
            es_scale0: 1.0,
            lout: 0.0,
            es: EnvState::default(),
            ls: EnvState::default(),
            lph: 0,
            cache_x: [0.0; 11],
            cache_v: [0.0; 11],
            cached: [false; 11],
        }
    }

    pub fn start(&mut self, art: &'a Art, rand: f64, uni: f64, share: Option<&EnvState>, gphase: u32) {
        self.a = Some(art);
        let mut b = art.base;
        if art.has_map_rand {
            b = art.comb(b, f32d(art.map_rand.value_at(rand)));
        }
        if art.has_map_uni {
            b = art.comb(b, f32d(art.map_uni.value_at(uni)));
        }
        self.base = b;
        self.cached = [false; 11];
        if art.has_env {
            self.es = share.cloned().unwrap_or_else(|| art.env.start());
            if share.is_some() && self.es.aidx >= 0 {
                // inside an arpeggio: join muted at the last marker's level
                self.es.muted = true;
                self.es.ys = self.es.hold;
                self.es.dl = 0.0;
                self.es.out = self.es.ys;
            }
        }
        self.es_scale0 = if art.has_env { art.env.scale[0] } else { 1.0 };
        self.depth = if art.mode == 2 { 2.0 } else { 1.0 };
        if art.k == 4 || art.k == 5 {
            self.depth = 0.0; // TriggerVoice zeroes the filter-frequency envelope depth
        }
        let mut ac = b;
        if art.has_env {
            ac = f32d(ac + f32d(self.es.out * art.env_depth));
        }
        if art.lfo_on {
            self.ls = art.lfo_env.start();
            self.lph = if art.lfo_global { gphase } else { art.r#gen.start };
            self.lout = 0.0;
        }
        self.acc = if art.order_count > 0 { ac } else { b };
        self.out = self.acc;
    }

    pub fn step(&mut self, dt: f64, inputs: &ArtInputs) -> f64 {
        let art = self.a.expect("ArtState::start first");
        let mut ac = self.base;
        for o in 0..art.order_count {
            let c = art.order[o as usize];
            if c == -1 {
                let v = art.env.step(&mut self.es, dt);
                ac = if art.mode == 1 {
                    f32d(ac + f32d(v * self.depth))
                } else {
                    f32d(f32d(ac * v) * self.depth)
                };
            } else if c == -2 {
                let mut d8 = dt;
                if self.ls.idx == 0 && self.ls.stage < 9 && self.ls.t < 1.0 {
                    d8 = if self.ls.rate != 0.0 { dt + (self.ls.t - 1.0) / self.ls.rate } else { dt };
                    if d8 <= 0.0 {
                        d8 = 0.0;
                    }
                }
                art.lfo_env.step(&mut self.ls, dt);
                if self.ls.idx != 0 || self.ls.stage > 8 || self.ls.t >= 1.0 {
                    self.lph = self.lph.wrapping_add(rndi(inputs.lspeed * d8 * art.lfo_inc) as u32);
                    self.lout = f32d(self.ls.out * art.r#gen.value(self.lph));
                }
                let amt = inputs.lamt;
                ac = if art.mode == 1 {
                    f32d(ac + f32d(self.lout * amt))
                } else {
                    f32d(ac * f32d(f32d(f32d(self.lout * amt) * 2.0) + 1.0))
                };
            } else {
                let x = inputs.in_[c as usize];
                if !self.cached[c as usize] || self.cache_x[c as usize] != x {
                    self.cached[c as usize] = true;
                    self.cache_x[c as usize] = x;
                    self.cache_v[c as usize] = f32d(art.maps[c as usize].value_at(x));
                }
                ac = art.comb(ac, self.cache_v[c as usize]);
            }
        }
        self.acc = ac;
        self.out = f32d(ac + f32d((self.out - ac) * art.smooth));
        self.out
    }

    pub fn first(&mut self) {
        self.out = self.acc;
    }

    pub fn release(&mut self) {
        let art = self.a.expect("ArtState::start first");
        if art.has_env {
            art.env.release(&mut self.es);
        }
        if art.lfo_on {
            art.lfo_env.release(&mut self.ls);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pt(dx: f64, y: f64, tension: f64, mode: i32) -> Point {
        Point { dx, y, tension, mode, arp: 0 }
    }

    fn curve2(mode1: i32, tension1: f64) -> Curve {
        Curve::new(&[pt(1.0, 0.0, 0.0, 0), pt(1.0, 1.0, tension1, mode1)], 0.0)
    }

    #[test]
    fn curve_linear_and_hold_segments() {
        let lin = curve2(0, 0.0);
        assert_eq!(lin.length, 2.0);
        assert!((lin.value_at(0.5) - 0.0).abs() < 1e-12); // first segment flat (y0->y0 shape1=dl0)
        assert!((lin.value_at(1.5) - 0.5).abs() < 1e-9);
        assert!((lin.value_at(1.25) - 0.25).abs() < 1e-9);
        let hold = curve2(2, 0.5);
        assert!((hold.value_at(1.5) - 0.0).abs() < 1e-12); // hold keeps previous point
        let r = lin.render(5, -1.0);
        assert_eq!(r.len(), 5);
        assert!((r[3] as f64 - 0.5).abs() < 1e-9);
        assert!(lin.render_at(&[0.0, 1.5])[0] == 0.0);
        assert!((lin.render_at(&[0.0, 1.5])[1] as f64 - 0.5).abs() < 1e-9);
        assert!(!lin.constant());
        assert!(curve2(0, 0.0).value_at(0.0) == 0.0);
    }

    #[test]
    fn curve_shape_modes_golden() {
        // mode 7, tension 0.5: shape(0.5) = 0.7421875 exactly (binary)
        let c7 = Curve::new(&[pt(1.0, 0.0, 0.0, 0), pt(1.0, 1.0, 0.5, 7)], 0.0);
        assert!((c7.shape(1, 0.5) - 0.7421875).abs() < 1e-12, "{}", c7.shape(1, 0.5));
        // mode 0, tension 1: precomputed f32 chain (see module notes in PORTING)
        let c0 = curve2(0, 1.0);
        assert!((c0.shape(1, 0.25) - 0.9683781862258911).abs() < 1e-9, "{}", c0.shape(1, 0.25));
        assert!((c0.shape(1, 0.5) - 0.9990010261535645).abs() < 1e-9);
        assert!((c0.shape(1, 0.75) - 0.9999693632125854).abs() < 1e-9);
        // mode 3, tension 0: stepped shape, k10 = 1002, k14 = 1/1001
        let c3 = curve2(3, 0.0);
        assert_eq!(c3.shape(1, 0.0), 0.0);
        assert!((c3.shape(1, 0.001) - 0.0009990009712055326).abs() < 1e-12);
        assert!((c3.shape(1, 0.01) - 0.009990009712055326).abs() < 1e-12);
        // mode 11, tension -0.5
        let c11 = curve2(11, -0.5);
        assert!((c11.shape(1, 0.5) - 0.1426427811384201).abs() < 1e-9, "{}", c11.shape(1, 0.5));
        assert!((c11.shape(1, 1.0) - 1.0).abs() < 1e-9);
        // unknown mode is linear
        let cx = curve2(13, 0.5);
        assert!((cx.shape(1, 0.3) - 0.3).abs() < 1e-6, "{}", cx.shape(1, 0.3));
        // harmonic positions
        let hp = harmonic_positions(9.0);
        assert_eq!(hp.len(), 516);
        assert_eq!(hp[0], 0.0);
        assert!((hp[1] - 1.0).abs() < 1e-12);
        assert!((hp[3] - 2.0).abs() < 1e-12);
    }

    fn env_lin() -> EnvDef {
        let mut cd = CurveData::default();
        cd.pts = vec![pt(1.0, 0.0, 0.0, 0), pt(1.0, 1.0, 0.0, 0)];
        cd.hdr = [0, 1, -1, -1, -1];
        cd.adsr = [128, 128, 0, 128];
        let mut e = EnvDef::new();
        e.build(&cd, 0.0, 1.0, false);
        e
    }

    #[test]
    fn env_linear_step_sequence() {
        let e = env_lin();
        assert_eq!(e.rel, -1);
        assert_eq!(e.scale, [1.0, 1.0, 0.0, 1.0]);
        let mut s = e.start();
        assert_eq!(s.stage, 3);
        let got: Vec<f64> = (0..5).map(|_| e.step(&mut s, 0.5)).collect();
        assert_eq!(got, vec![0.0, 0.0, 0.5, 1.0, 1.0], "{got:?}");
        assert_eq!(s.stage, 9);
    }

    #[test]
    fn env_release_goes_to_stage_6() {
        let mut cd = CurveData::default();
        cd.pts = vec![pt(1.0, 0.0, 0.0, 0), pt(1.0, 1.0, 0.0, 0), pt(1.0, 0.5, 0.0, 0)];
        cd.hdr = [0, 1, -1, -1, 1];
        cd.adsr = [128, 128, 0, 128];
        let mut e = EnvDef::new();
        e.build(&cd, 0.0, 1.0, false);
        assert_eq!(e.rel, 1); // sus point
        let mut s = e.start();
        e.step(&mut s, 0.25);
        e.release(&mut s);
        assert_eq!(s.stage, 6);
        assert_eq!(s.idx, 1);
    }

    #[test]
    fn lfo_zero_knobs() {
        let mut g = LfoGen::default();
        g.build(&[0, 0, 0, 0], 0, 0);
        assert_eq!(g.t, 0.0);
        assert_eq!(g.e7, 0xffff_ffff);
        assert_eq!(g.e5, 0x8000_0000);
        assert_eq!(g.e6, 0x8000_0000);
        assert_eq!(g.start0, 3221225472);
        assert_eq!(g.value(0), 1.0);
        assert!((g.value(1 << 29) - 0.5).abs() < 1e-9, "value={}", g.value(1 << 29)); // ph*k0 = 0.5
        assert_eq!(g.value(0x8000_0000), -1.0);
    }

    #[test]
    fn lfo_unipolar_and_modes() {
        let mut g = LfoGen::default();
        g.build(&[0, 0, 0, 0], 7, 4); // uni flag
        assert!(g.uni);
        assert_eq!(g.start, g.start0.wrapping_add(7));
        assert_eq!(g.value(0), 1.0);
        assert_eq!(Art::mode_of(0), 1);
        assert_eq!(Art::mode_of(2), 2);
        assert_eq!(Art::mode_of(1), 0);
        assert_eq!(Art::mode_of(42), 2);
        assert_eq!(Art::mode_of(43), 0);
    }

    #[test]
    fn art_constant_map_combines_into_base() {
        let mut a = ArtData::default();
        // env curve header: enabled = 0; a[1]/a[2] are float bits
        a.a[1] = 0.5f32.to_bits() as i32;
        a.a[2] = (-0.25f32).to_bits() as i32;
        for p in &mut a.parts {
            p.adsr = [128, 128, 0, 128];
            p.pts = vec![pt(1.0, 0.0, 0.0, 0)];
        }
        a.parts[2].pts = vec![pt(1.0, 0.75, 0.0, 0)]; // constant key map
        let mut art = Art::default();
        art.build(0, &a, 1.0, 2.0); // mode 1 (add), centre 0.5 (k=0 is in m1)
        assert_eq!(art.mode, 1);
        assert_eq!(art.centre, 0.5);
        assert_eq!(art.env_depth, 0.5);
        assert_eq!(art.lfo_depth, -0.25);
        // constant maps fold into base: map 2 gives (0.75-0.5), the other seven
        // combining maps give (0-0.5) each; map 7 is disabled so skipped here
        assert!((art.base - (-3.25)).abs() < 1e-12, "base={}", art.base);
        assert_eq!(art.order_count, 0);
        let mut st = ArtState::new();
        st.start(&art, 0.3, 0.3, None, 0);
        assert_eq!(st.out, -3.25);
        assert!((st.step(0.1, &ArtInputs::default()) - (-3.25)).abs() < 1e-12);
    }

    #[test]
    fn art_env_step_adds_depth() {
        let mut a = ArtData::default();
        a.a[1] = 1.0f32.to_bits() as i32;
        a.a[2] = 0;
        for p in &mut a.parts {
            p.adsr = [128, 128, 0, 128];
            p.pts = vec![pt(1.0, 0.0, 0.0, 0)]; // constant maps: folded into base, no order slots
        }
        a.parts[0].pts = vec![pt(1.0, 0.0, 0.0, 0), pt(1.0, 1.0, 0.0, 0)];
        a.parts[0].hdr = [0, 1, -1, -1, -1]; // env enabled, stage-from-decay<0
        let mut art = Art::default();
        art.build(0, &a, 1.0, 1.0); // mode 1
        assert!(art.has_env);
        assert_eq!(art.order_count, 1);
        assert_eq!(art.order[0], -1);
        let mut st = ArtState::new();
        st.start(&art, 0.0, 0.0, None, 0);
        // env out starts 0, base (mode1, constant maps all y=0 -> v=-0.5 each?) maps i=2..10
        // constant y=0 maps combine: base = 0 + 9*(-0.5) = -4.5; env step keeps ac = base + env*depth
        let v = st.step(0.5, &ArtInputs::default());
        // env out starts at val(0) - centre = 0 - 0.5; mode 1 adds env*depth(=1)
        assert!((v - (art.base - 0.5)).abs() < 1e-9, "v={v} base={}", art.base);
    }
}

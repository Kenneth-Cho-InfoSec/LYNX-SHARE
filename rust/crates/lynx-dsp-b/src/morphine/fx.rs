//! Morphine's effects (§2.11): the tape line, overdrive, chorus, delay, reverb and EQ. Port of the effect structs of
//! `src/core/Morphine.cpp`.

use super::{clamp_d, f, flush, fmax64, fmin64, TINY_D, TWO_PI};

// CTapeDelay (FUN_1800e9550, FUN_1800e9810, FUN_1800e9750)
#[derive(Clone)]
pub struct TapeLine {
    pub n: i32,
    pub phase0: f64,
    pub minspeed: f64,
    pub target: f64,
    pub wet_t: f64,
    pub fb: f64,
    pub depth: f64,
    pub rate: f64,
    pub pos: f64,
    pub base: f64,
    pub wet: f64,
    pub ph: f64,
    pub rb_t: Vec<f64>,
    pub rb_v: Vec<f64>,
    pub wb_t: Vec<f64>,
    pub wb_v: Vec<f64>,
    pub rpre_t: [f64; 3],
    pub rpre_v: [f64; 3],
    pub wpre_t: [f64; 3],
    pub wpre_v: [f64; 3],
    pub ridx: i32,
    pub rcnt: i32,
}

impl Default for TapeLine {
    fn default() -> Self {
        Self {
            n: 4,
            phase0: 0.0,
            minspeed: 0.25,
            target: 0.0,
            wet_t: 1.0,
            fb: 0.0,
            depth: 0.0,
            rate: 0.0,
            pos: 0.0,
            base: 0.0,
            wet: 0.0,
            ph: 0.0,
            rb_t: Vec::new(),
            rb_v: Vec::new(),
            wb_t: Vec::new(),
            wb_v: Vec::new(),
            rpre_t: [0.0; 3],
            rpre_v: [0.0; 3],
            wpre_t: [0.0; 3],
            wpre_v: [0.0; 3],
            ridx: 0,
            rcnt: 0,
        }
    }
}

impl TapeLine {
    pub fn init(&mut self, size: i32, phase: f64) {
        self.n = size.max(4);
        self.phase0 = phase;
        self.minspeed = 1.0 / self.n as f64;
        self.target = 0.0;
        self.set_time(0.5);
        self.wet_t = 1.0;
        self.fb = 0.0;
        self.depth = 0.0;
        self.rate = 0.0;
        let cap = self.n as usize + 16;
        self.rb_t.reserve(cap);
        self.rb_v.reserve(cap);
        self.wb_t.reserve(cap);
        self.wb_v.reserve(cap);
        self.reset();
    }
    pub fn set_time(&mut self, t: f64) {
        let t = fmin64(fmax64(t, 0.0), 0.99);
        let mut d = 1.0 / self.n as f64;
        d = d + d;
        self.target = 1.0 / ((t * (1.0 - d) + d) * self.n as f64);
    }
    pub fn set_rate(&mut self, hz: f64, fs: f64) {
        self.rate = fmax64(hz, 0.0) / fs;
    }
    pub fn set_depth(&mut self, v: f64) {
        self.depth = f(clamp_d(v, 0.0, 1.0));
    }
    pub fn reset(&mut self) {
        self.pos = self.phase0;
        self.base = self.target;
        self.wet = 0.0;
        self.ph = 0.0;
        self.rb_t.clear();
        self.rb_v.clear();
        self.wb_t.clear();
        self.wb_v.clear();
        for i in 0..3 {
            self.rpre_t[i] = 0.0;
            self.rpre_v[i] = 0.0;
            self.wpre_t[i] = 0.0;
            self.wpre_v[i] = 0.0;
        }
        self.ridx = 0;
        self.rcnt = 0;
    }
    fn rt(&self, r: i32) -> f64 {
        let j = r - 1;
        if j < 0 {
            return if j >= -3 { self.rpre_t[(3 + j) as usize] } else { 0.0 };
        }
        if (j as usize) < self.rb_t.len() { self.rb_t[j as usize] } else { 0.0 }
    }
    fn rv(&self, r: i32) -> f64 {
        let j = r - 1;
        if j < 0 {
            return if j >= -3 { self.rpre_v[(3 + j) as usize] } else { 0.0 };
        }
        if (j as usize) < self.rb_v.len() { self.rb_v[j as usize] } else { 0.0 }
    }
    pub fn process(&mut self, xin: f64) -> f64 {
        let x = flush(xin);
        let mut p = self.ph;
        let tri = if p >= 0.5 { 1.0 - (((p - 0.5) + p) - 0.5) } else { p + p };
        p = p + self.rate;
        let mut s = ((3.0 - (tri + tri)) * tri) * (self.depth * tri) + 1.0;
        s = fmax64(s, 1.0);
        self.ph = if p >= 1.0 { p - (p as i64) as f64 } else { p };
        let mut y = 0.0;
        let cnt = self.rcnt;
        if cnt != 0 {
            loop {
                let r = self.ridx;
                if r >= cnt + 1 {
                    y = 0.0;
                    break;
                }
                let t1 = self.rt(r + 1);
                if self.pos > t1 {
                    self.ridx = r + 1;
                    continue;
                }
                let t0 = f(self.rt(r));
                let t1f = f(t1);
                let mut fr = 0.0;
                if t0 < t1f {
                    fr = (self.pos - t0) / f(t1f - t0);
                }
                let v0 = self.rv(r);
                let v1 = self.rv(r + 1);
                y = f(f(v1 - v0) * fr + v0);
                y = flush(y);
                break;
            }
        }
        let mut sp = s * self.base;
        sp = fmin64(sp, 0.2);
        sp = fmax64(sp, self.minspeed);
        let w = f(f(y * self.fb) + x);
        let out = f(y * self.wet);
        self.pos = sp + self.pos;
        if self.pos >= 1.0 {
            let n = self.rcnt;
            let all_t = |tl: &TapeLine, i: i32| -> f64 {
                if i < 3 {
                    tl.rpre_t[i as usize]
                } else if i - 3 < n && i - 3 < tl.rb_t.len() as i32 {
                    tl.rb_t[(i - 3) as usize]
                } else {
                    0.0
                }
            };
            let all_v = |tl: &TapeLine, i: i32| -> f64 {
                if i < 3 {
                    tl.rpre_v[i as usize]
                } else if i - 3 < n && i - 3 < tl.rb_v.len() as i32 {
                    tl.rb_v[(i - 3) as usize]
                } else {
                    0.0
                }
            };
            let mut nt = [0.0f64; 3];
            let mut nv = [0.0f64; 3];
            for i in 0..3 {
                nt[i] = all_t(self, n + i as i32) - 1.0;
                nv[i] = all_v(self, n + i as i32);
            }
            let wcnt = self.wb_t.len() as i32;
            self.wb_t.push(self.pos);
            self.wb_v.push(w);
            self.rcnt = wcnt;
            std::mem::swap(&mut self.rb_t, &mut self.wb_t);
            std::mem::swap(&mut self.rb_v, &mut self.wb_v);
            self.wb_t.clear();
            self.wb_v.clear();
            for i in 0..3 {
                self.wpre_t[i] = self.rpre_t[i];
                self.wpre_v[i] = self.rpre_v[i];
                self.rpre_t[i] = nt[i];
                self.rpre_v[i] = nv[i];
            }
            self.ridx = 0;
            self.pos = self.pos - 1.0;
        }
        if self.wb_t.len() < self.wb_t.capacity() {
            self.wb_t.push(self.pos);
            self.wb_v.push(w);
        }
        self.wet = flush(f(f(self.wet_t - self.wet) * 0.01 + self.wet));
        self.base = (self.target - self.base) * 0.005 + self.base;
        out
    }
}

// FUN_1800ff800 / FUN_1800ff7e0
#[derive(Default)]
pub struct Overdrive {
    pub target: f64,
    pub d: f64,
}

impl Overdrive {
    pub fn set(&mut self, p: f64) {
        self.target = f(f(f(p * p) * p) * 16.0);
    }
    fn shape(x: f64, d: f64) -> f64 {
        if x >= 0.0 {
            return f(1.0 - f(f(10.0f64.powf(f(-f(d * x)))) * f(1.0 - x)));
        }
        f(f(f(10.0f64.powf(f(d * x))) * f(x + 1.0)) - 1.0)
    }
    pub fn process(&mut self, l: &mut [f32], r: &mut [f32], n: usize) {
        for i in 0..n {
            let dd = f(f(self.target - self.d) * 0.01 + self.d);
            self.d = dd;
            if -TINY_D < dd && dd < TINY_D {
                self.d = 0.0;
                continue;
            }
            if dd > 0.01 {
                let xl = flush(l[i] as f64);
                let xr = flush(r[i] as f64);
                let mut q = f(1.0 - f(dd * 0.0625));
                q = f(q * q);
                q = f(q * q);
                q = f(q * q);
                let g = f(q * 0.7 + 0.3);
                l[i] = f(g * Self::shape(xl, dd)) as f32;
                r[i] = f(g * Self::shape(xr, dd)) as f32;
            }
        }
    }
}

// FUN_1800f2a10, FUN_1800f2960, FUN_1800f29c0, FUN_1800f28e0, FUN_1800f2bc0
pub struct Chorus {
    pub on: bool,
    pub fs: f64,
    pub l18: TapeLine,
    pub l20: TapeLine,
    pub l28: TapeLine,
}

impl Default for Chorus {
    fn default() -> Self {
        Self { on: false, fs: 44100.0, l18: TapeLine::default(), l20: TapeLine::default(), l28: TapeLine::default() }
    }
}

impl Chorus {
    pub fn init(&mut self, rate: f64) {
        self.fs = rate;
        let base = self.fs * 0.019999999552965164;
        self.l18.init((base * 1.1) as i32, 0.0);
        self.l20.init((base * 0.854) as i32, 0.467);
        self.l28.init(base as i32, 0.778);
    }
    pub fn set(&mut self, depth: f64, wet: f64, rate: f64, onv: f64, rate_change: bool) {
        for l in [&mut self.l18, &mut self.l20, &mut self.l28] {
            l.set_depth(f(f(depth * depth) * depth));
        }
        let mut w = -f(wet * wet);
        if rate_change {
            w = -f(w * w);
        }
        for l in [&mut self.l18, &mut self.l20, &mut self.l28] {
            l.wet_t = f(w);
        }
        let hz = rate * 5.0 + 0.1;
        self.l18.set_rate(hz * 0.896, self.fs);
        self.l20.set_rate(hz, self.fs);
        self.l28.set_rate(hz * 0.689, self.fs);
        self.on = onv != 0.0;
    }
    pub fn process(&mut self, l: &mut [f32], r: &mut [f32], n: usize) {
        if !self.on {
            return;
        }
        for i in 0..n {
            let x = f(l[i] as f64 + r[i] as f64);
            let a = self.l18.process(x);
            let b = self.l28.process(x);
            let c = self.l20.process(x);
            l[i] = f(f(c + a) + l[i] as f64) as f32;
            r[i] = f(f(c + b) + r[i] as f64) as f32;
        }
    }
}

// FUN_1800f2e90, FUN_1800f3080, FUN_1800f2df0, FUN_1800f2da0, FUN_1800f2e50, FUN_1800f3000
pub struct Delay {
    pub on: bool,
    pub fs: f64,
    pub ll: TapeLine,
    pub lr: TapeLine,
}

impl Default for Delay {
    fn default() -> Self {
        Self { on: false, fs: 44100.0, ll: TapeLine::default(), lr: TapeLine::default() }
    }
}

impl Delay {
    pub fn init(&mut self, rate: f64) {
        self.fs = rate;
        let n = (self.fs + self.fs) as i32;
        self.ll.init(n, 0.0);
        self.lr.init(n, 0.7);
        self.ll.set_rate(1.0, self.fs);
        self.lr.set_rate(0.876, self.fs);
    }
    pub fn set(&mut self, time: f64, stereo: f64, modv: f64, fb: f64, wet: f64, onv: f64) {
        let mut t = f(time) * 0.95 + 0.05;
        t = t * t * 0.5;
        let d = (f(stereo) - 0.5) * t;
        let a = clamp_d(d + t, 0.05, 1.0);
        let b = clamp_d(t - d, 0.05, 1.0);
        self.ll.set_time(a);
        self.lr.set_time(b);
        let m = f(f(modv * modv) * 0.02);
        self.ll.set_depth(m);
        self.lr.set_depth(m);
        let fbv = f(fb * 0.84);
        self.ll.fb = fbv;
        self.lr.fb = fbv;
        let w = f(wet * wet);
        self.ll.wet_t = w;
        self.lr.wet_t = w;
        self.on = onv != 0.0;
        self.ll.reset();
        self.lr.reset();
    }
    pub fn process(&mut self, l: &mut [f32], r: &mut [f32], n: usize) {
        if !self.on {
            return;
        }
        for i in 0..n {
            l[i] = f(self.ll.process(l[i] as f64) + l[i] as f64) as f32;
            r[i] = f(self.lr.process(r[i] as f64) + r[i] as f64) as f32;
        }
    }
}

// FUN_1801247d0
pub struct ReverbChannel {
    pub combs: [Vec<f32>; 8],
    pub aps: [Vec<f32>; 4],
    pub ci: [i32; 8],
    pub ai: [i32; 4],
    pub cs: [f64; 8],
    pub c0: f64,
    pub c1: f64,
    pub c2: f64,
    pub h: [f64; 4],
}

impl Default for ReverbChannel {
    fn default() -> Self {
        Self {
            combs: Default::default(),
            aps: Default::default(),
            ci: [0; 8],
            ai: [0; 4],
            cs: [0.0; 8],
            c0: 0.0,
            c1: 0.0,
            c2: 0.0,
            h: [0.0; 4],
        }
    }
}

impl ReverbChannel {
    pub fn init(&mut self, fs: f64, ch: usize) {
        const COMB_N: [[i32; 8]; 2] =
            [[1016, 1288, 1177, 1456, 1322, 1591, 1457, 1717], [1216, 1088, 1377, 1256, 1522, 1391, 1657, 1517]];
        const AP_N: [[i32; 4]; 2] = [[249, 210, 198, 145], [244, 220, 178, 155]];
        let k = fs * 2.4943310657596373e-05;
        for i in 0..8 {
            self.combs[i] = vec![0.0f32; ((k * COMB_N[ch][i] as f64) as i32).max(1) as usize];
            self.ci[i] = 0;
            self.cs[i] = 0.0;
        }
        for i in 0..4 {
            self.aps[i] = vec![0.0f32; ((k * AP_N[ch][i] as f64) as i32).max(1) as usize];
            self.ai[i] = 0;
        }
        // 50 Hz high-pass (FUN_1800df680, Q = 1)
        let w = f(50.0 * TWO_PI / fs);
        let sn = f(w.sin());
        let cn = f(w.cos());
        let q = 1.0;
        let inv = f(1.0 / f(sn + q));
        self.c0 = flush(f(f(cn + 1.0) / f(f(sn / q) + 2.0)));
        self.c1 = flush(f(f(f(cn * inv) * q) * -2.0));
        self.c2 = flush(f(f(q - sn) * inv));
        if fs == 44100.0 {
            self.c0 = f(0.996438086);
            self.c1 = f(-1.98580277);
            self.c2 = f(0.985853314);
        } else if fs == 48000.0 {
            self.c0 = f(0.996727586);
            self.c1 = f(-1.98695254);
            self.c2 = f(0.98699522);
        } else if fs == 88200.0 {
            self.c0 = f(0.998218954);
            self.c1 = f(-1.99288881);
            self.c2 = f(0.992901504);
        } else if fs == 96000.0 {
            self.c0 = f(0.998363674);
            self.c1 = f(-1.99346542);
            self.c2 = f(0.993476331);
        }
        self.h = [0.0; 4];
    }
    fn hp(&mut self, xin: f64) -> f64 {
        let x = flush(xin);
        let x1 = self.h[1];
        let x2 = self.h[0];
        let y1 = self.h[3];
        let y2 = self.h[2];
        let mut y = f(f(f(f(f(f(x - f(x1 + x1)) + x2) * self.c0) - f(y1 * self.c1)) - f(self.c2 * y2)));
        y = flush(y);
        self.h[0] = x1;
        self.h[1] = x;
        self.h[2] = y1;
        self.h[3] = y;
        y
    }
    pub fn process(&mut self, buf: &mut [f32], n: usize, mixv: f64, fb: f64, damp: f64) {
        for i in 0..n {
            let x = self.hp(buf[i] as f64);
            let mut acc = 0.0;
            for k in 0..8 {
                let j = self.ci[k] as usize;
                let mut s = f(f(f(self.combs[k][j] as f64 - self.cs[k]) * damp) + self.cs[k]);
                if -TINY_D < s && s < TINY_D {
                    s = 0.0;
                }
                self.cs[k] = s;
                self.combs[k][j] = f(f(s * fb) + x) as f32;
                self.ci[k] = if j + 1 < self.combs[k].len() { (j + 1) as i32 } else { 0 };
                acc = if k == 0 { s } else { f(acc + s) };
            }
            let mut y = acc;
            for k in 0..4 {
                let j = self.ai[k] as usize;
                let mut v = self.aps[k][j] as f64;
                if -TINY_D < v && v < TINY_D {
                    v = 0.0;
                }
                self.aps[k][j] = f(f(v * 0.5) + y) as f32;
                self.ai[k] = if j + 1 < self.aps[k].len() { (j + 1) as i32 } else { 0 };
                y = f(v - y);
            }
            buf[i] = f(f(y * mixv) + buf[i] as f64) as f32;
        }
    }
}

pub struct Reverb {
    pub on: bool,
    pub fs: f64,
    pub mix: f64,
    pub fb: f64,
    pub damp: f64,
    pub l: ReverbChannel,
    pub r: ReverbChannel,
}

impl Default for Reverb {
    fn default() -> Self {
        Self { on: false, fs: 44100.0, mix: 0.5, fb: f(-0.9), damp: 1.0, l: ReverbChannel::default(), r: ReverbChannel::default() }
    }
}

impl Reverb {
    pub fn init(&mut self, rate: f64) {
        self.fs = rate;
        self.l.init(self.fs, 0);
        self.r.init(self.fs, 1);
    }
    fn coefficients(&mut self, decay: f64, size: f64, mx: f64, onv: f64) {
        self.fb = f(f((decay as f32 as f64).powf(0.25f32 as f64)) * 0.67 + 0.3);
        let s = f(f((size as f32 as f64).powf(0.25f32 as f64)) * 0.8 + 0.2);
        self.damp = if s > 1.0 { 1.0 } else { s };
        let m = clamp_d(mx, 0.0, 1.0);
        self.mix = f(f(f(m * m) * m) * 0.2);
        self.on = onv != 0.0;
    }
    pub fn set(&mut self, decay: f64, size: f64, mx: f64, onv: f64) {
        self.coefficients(decay, size, mx, onv);
        self.l.init(self.fs, 0);
        self.r.init(self.fs, 1);
    }
    /// an automated knob: the same coefficients, the running tail kept
    pub fn set_live(&mut self, decay: f64, size: f64, mx: f64, onv: f64) {
        self.coefficients(decay, size, mx, onv);
    }
    pub fn process(&mut self, l: &mut [f32], r: &mut [f32], n: usize) {
        if !self.on {
            return;
        }
        self.l.process(l, n, self.mix, self.fb, self.damp);
        self.r.process(r, n, self.mix, self.fb, self.damp);
    }
}

// FUN_1800dfa60 / FUN_1800dfe00
#[derive(Clone, Default)]
pub struct EqBand {
    pub typ: i32,
    pub freq: f64,
    pub bw: f64,
    pub fs: f64,
    pub gain: f64,
    pub c: [f64; 5],
    pub s: [f64; 4],
}

impl EqBand {
    pub fn calc(&mut self) {
        let a = f(10.0f64.powf(f(f(self.gain) * f(0.05000000074505806))));
        let mut w = f((f(self.freq) * 6.283185) / f(self.fs));
        w = clamp_d(w, 0.0, 3.0);
        let sn = f(w.sin());
        let sh = if sn != 0.0 { f(((self.bw * 0.3465736 * w) / sn).sinh() * 2.0) } else { 0.0 };
        let al = f(f(sn * sh) * 0.5);
        let sa = f(f(a.sqrt()) * sh);
        let cs = f(w.cos());
        let (b0, b1, b2, a0, a1, a2);
        if self.typ == 1 {
            b0 = f(f(al * a) + 1.0);
            a0 = f(f(al / a) + 1.0);
            b1 = f(cs * -2.0);
            a1 = b1;
            a2 = f(1.0 - f(al / a));
            b2 = f(1.0 - f(al * a));
        } else if self.typ == 0 {
            let t = f(sn * sa);
            let am = f(a - 1.0);
            let ap = f(a + 1.0);
            let m = f(am * cs);
            let x2 = f(ap - m);
            let x5 = f(m + ap);
            a0 = f(t + x5);
            b0 = f(f(x2 + t) * a);
            b2 = f(f(x2 - t) * a);
            b1 = f(f(a + a) * f(am - f(ap * cs)));
            a1 = f(f(am * -2.0) - f(f(ap * cs) + f(ap * cs)));
            a2 = f(x5 - t);
        } else {
            let t = f(sn * sa);
            let am = f(a - 1.0);
            let ap = f(a + 1.0);
            let x3 = f(f(am * cs) + ap);
            let x5 = f(ap - f(am * cs));
            a0 = f(x5 + t);
            b0 = f(f(t + x3) * a);
            b2 = f(f(x3 - t) * a);
            b1 = f(f(f(f(ap * cs) + am) * a) * -2.0);
            a1 = f(f(am - f(ap * cs)) + f(am - f(ap * cs)));
            a2 = f(x5 - t);
        }
        let k = f(1.0 / a0);
        let v = [b0, b1, b2, a1, a2];
        for i in 0..5 {
            self.c[i] = flush(f(k * v[i]));
        }
    }
    pub fn process(&mut self, buf: &mut [f32], n: usize) {
        let b0 = self.c[0];
        let b1 = self.c[1];
        let b2 = self.c[2];
        let a1 = self.c[3];
        let a2 = self.c[4];
        let mut x1 = self.s[0];
        let mut x2 = self.s[1];
        let mut y1 = self.s[2];
        let mut y2 = self.s[3];
        for i in 0..n {
            let x = flush(buf[i] as f64);
            let mut y = f(f(f(f(f(x1 * b1) + f(x * b0)) + f(b2 * x2)) - f(a1 * y1)) - f(a2 * y2));
            if -TINY_D < y && y < TINY_D {
                y = 0.0;
            }
            x2 = x1;
            y2 = y1;
            x1 = x;
            y1 = y;
            buf[i] = y as f32;
        }
        self.s[0] = x1;
        self.s[1] = x2;
        self.s[2] = y1;
        self.s[3] = y2;
    }
}

pub struct Eq {
    pub on: bool,
    pub bl: [EqBand; 8],
    pub br: [EqBand; 8],
}

impl Default for Eq {
    fn default() -> Self {
        Self { on: false, bl: Default::default(), br: Default::default() }
    }
}

impl Eq {
    pub fn init(&mut self, fs: f64) {
        for k in 0..8 {
            for b in [&mut self.bl[k], &mut self.br[k]] {
                b.typ = if k == 0 { 0 } else if k == 7 { 2 } else { 1 };
                b.freq = f(250.0 * 2.0f64.powf(k as f64 - 2.0));
                b.bw = 1.0;
                b.fs = fs;
                b.gain = 0.0;
                b.s = [0.0; 4];
                b.calc();
            }
        }
    }
    pub fn set(&mut self, bands: &[f64], onv: f64) {
        for k in 0..8 {
            let d = ((f(bands[k]) - 0.5) + f(bands[k])) - 0.5;
            let g = f((d * d).copysign(d) * 12.0);
            for b in [&mut self.bl[k], &mut self.br[k]] {
                b.gain = g;
                b.calc();
            }
        }
        self.on = onv != 0.0;
    }
    pub fn process(&mut self, l: &mut [f32], r: &mut [f32], n: usize) {
        if !self.on {
            return;
        }
        for k in 0..8 {
            self.bl[k].process(l, n);
            self.br[k].process(r, n);
        }
    }
}

// FUN_1800ff630: overdrive, chorus, delay, reverb, EQ (the bypass never triggers)
#[derive(Default)]
pub struct FxHost {
    pub od: Overdrive,
    pub ch: Chorus,
    pub dl: Delay,
    pub rv: Reverb,
    pub eq: Eq,
}

impl FxHost {
    pub fn init(&mut self, a: &[f64; 40], fs: f64, rate_change: bool) {
        self.ch.init(fs);
        self.dl.init(fs);
        self.rv.init(fs);
        self.eq.init(fs);
        self.od = Overdrive::default();
        self.od.set(a[7]);
        if rate_change {
            self.od.d = self.od.target; // a rate change resets the smoother (FUN_1800ff5d0)
        }
        self.ch.set(a[13], a[14], a[15], a[16], rate_change);
        self.dl.set(a[17], a[18], a[19], a[20], a[21], a[22]);
        self.rv.set(a[23], a[24], a[25], a[26]);
        self.eq.set(&a[27..35], a[35]);
    }
    pub fn process(&mut self, l: &mut [f32], r: &mut [f32], n: usize) {
        self.od.process(l, r, n);
        self.ch.process(l, r, n);
        self.dl.process(l, r, n);
        self.rv.process(l, r, n);
        self.eq.process(l, r, n);
    }
}

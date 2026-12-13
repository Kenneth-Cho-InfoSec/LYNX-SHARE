//! Port of `src/core/PocketFx.{h,cpp}` (the effects defined there) and
//! `src/core/PocketTape.h`: Pocket Distortion, Limiter Classic, Limiter, Leveller,
//! Gate, Trance Delay and Tape Delay — FL Studio Mobile's modules as LYNX effects.
//! Every parameter is the FLM module's own 0..1 value; engines run in single
//! precision like FLM's. The remaining Pocket effects live in `PocketFxA-D.cpp` /
//! `PocketMultiFx.cpp` (see PORTING.md).

use std::any::Any;

use lynx_dsp::effects::{Effect, EffectParams};

pub use crate::pocket_fx_a::{
    autoduck_envelope, autoduck_hold_text, autoduck_param_text, autoduck_shape_name, chorus_param_text,
    grid, make_autoduck, make_chorus, make_spacer, make_stereoizer, spacer_param_text,
    stereoizer_param_text, Autoduck, Chorus, Spacer, Stereoizer, AUTODUCK_PARAMS, CHORUS_PARAMS,
    SPACER_PARAMS, STEREOIZER_PARAMS,
};

pub const DISTORTION_PARAMS: usize = 6;
pub const LIMITER_CLASSIC_PARAMS: usize = 3;
pub const LIMITER_PARAMS: usize = 4;
pub const LEVELLER_PARAMS: usize = 2;
pub const GATE_PARAMS: usize = 8;
pub const TRANCE_DELAY_PARAMS: usize = 7;
pub const TAPE_DELAY_PARAMS: usize = 4;
pub const MULTI_FX_PARAMS: usize = 6;

fn percent(v: f32) -> String {
    format!("{:.0}%", v as f64 * 100.0)
}

// ------------------------------------------------------------------------------------------ FLM tape
pub mod tape {
    #[derive(Clone, Copy, Default)]
    pub struct Point {
        pub s: f32,
        pub t: f64,
    }
    #[derive(Clone, Default)]
    pub struct Loop {
        pub points: Vec<Point>,
        pub before: Point,
        pub count: i32,
        pub cursor: i32,
    }
    impl Loop {
        fn new_point() -> Point {
            Point { s: 0.0, t: -1.0 }
        }
    }

    #[derive(Clone)]
    pub struct Tape {
        pub w: Loop,
        pub r: Loop,
        pub n: i32,
        pub pos: f64,
        pub v: f64,
        pub target: f64,
        pub fb: f32,
    }
    impl Default for Tape {
        fn default() -> Self {
            Self { w: Loop::default(), r: Loop::default(), n: 4, pos: 0.0, v: -1.0, target: 0.0, fb: 0.0 }
        }
    }
    impl Tape {
        pub fn allocate(&mut self, samples: i32) {
            self.n = samples;
            let init = || Loop { points: vec![Point::default(); (samples + 258).max(0) as usize], before: Loop::new_point(), count: 0, cursor: 0 };
            self.w = init();
            self.r = init();
        }
        pub fn clear(&mut self) {
            for l in [&mut self.w, &mut self.r] {
                l.points.fill(Point::default());
                l.before = Loop::new_point();
                l.count = 0;
                l.cursor = 0;
            }
            self.pos = 0.0;
            self.v = -1.0;
        }
        pub fn set_delay(&mut self, t: f64) {
            let t = if !t.is_finite() || t < 0.0 { 0.0 } else { t };
            let m = 2.0 / self.n as f64;
            self.target = 1.0 / (((1.0 - m) * t + m) * self.n as f64);
        }
        pub fn tick(&mut self, x: f32) -> f32 {
            let mut echo = 0.0f32;
            while self.r.cursor <= self.r.count {
                let p0 = if self.r.cursor == 0 { self.r.before } else { self.r.points[(self.r.cursor - 1) as usize] };
                let p1 = self.r.points[self.r.cursor as usize];
                if self.pos <= p1.t {
                    let (t0, t1) = (p0.t as f32, p1.t as f32);
                    let frac = if t0 < t1 { (self.pos - t0 as f64) / (t1 - t0) as f64 } else { 0.0 };
                    echo = (p0.s as f64 + (p1.s - p0.s) as f64 * frac) as f32;
                    if echo > -1e-9 && echo < 1e-9 {
                        echo = 0.0;
                    }
                    break;
                }
                self.r.cursor += 1;
            }
            let y = x + echo * 1.0 * self.fb;
            self.advance(y);
            echo
        }
        pub fn advance(&mut self, y: f32) {
            if self.v < 0.0 {
                self.v = self.target;
            }
            self.pos += self.v.clamp(1.0 / self.n as f64, 0.9);
            if self.pos >= 1.0 {
                self.w.before = if self.r.count > 0 { self.r.points[(self.r.count - 1) as usize] } else { Point::default() };
                self.w.before.t -= 1.0;
                if self.w.count < self.w.points.len() as i32 {
                    self.w.points[self.w.count as usize] = Point { s: y, t: self.pos };
                }
                self.w.cursor = 0;
                std::mem::swap(&mut self.w, &mut self.r);
                self.pos -= 1.0;
                self.w.count = 0;
            }
            if self.w.count < self.w.points.len() as i32 - 1 {
                let c = self.w.count as usize;
                self.w.points[c] = Point { s: y, t: self.pos };
                self.w.count += 1;
            }
            self.v += (self.target - self.v) * 0.001;
        }
    }
}

// ------------------------------------------------------------------------------------------------ distortion
pub fn distortion_kind_name(kind: i32) -> &'static str {
    ["Soft", "Tanh", "Exponential", "Hard clip"][kind.clamp(0, 3) as usize]
}
pub fn distortion_kind(v: f32) -> i32 {
    (v * 3.0).trunc().clamp(0.0, 3.0) as i32
}

#[derive(Clone)]
pub struct Distortion {
    fs: f64,
    dc_coef: f32,
    last: [f32; DISTORTION_PARAMS],
    kind: i32,
    k: [f32; 2],
    g: [f32; 2],
    crush: f32,
    gain: f32,
    bias: f32,
    hold: f32,
    held: [f32; 2],
    dc: [f32; 2],
}
impl Default for Distortion {
    fn default() -> Self {
        Self {
            fs: 44100.0,
            dc_coef: 0.005,
            last: [-1.0; DISTORTION_PARAMS],
            kind: 0,
            k: [0.0; 2],
            g: [1.0; 2],
            crush: 1.0,
            gain: 1.0,
            bias: 0.0,
            hold: 0.0,
            held: [0.0; 2],
            dc: [0.0; 2],
        }
    }
}
impl Distortion {
    fn shape(&self, x: f32, side: usize) -> f32 {
        match self.kind {
            0 => (x * self.g[side]) / (x.abs() * self.k[side] + 1.0),
            1 => (x * self.k[side]).tanh() * self.g[side],
            2 => {
                let y = if x >= 0.0 {
                    1.0f32 - 10.0f32.powf(-(x * self.k[side])) * (1.0f32 - x)
                } else {
                    10.0f32.powf(x * self.k[side]) * (x + 1.0) - 1.0
                };
                self.g[side] * y
            }
            _ => (x * self.k[side]).clamp(-1.0, 1.0),
        }
    }
    fn update(&mut self, p: &EffectParams) {
        let mut now = [0.0f32; DISTORTION_PARAMS];
        now.copy_from_slice(&p[..DISTORTION_PARAMS]);
        if now == self.last {
            return;
        }
        self.last = now;
        let drive = now[0];
        let sq = now[1] * now[1];
        let c = (sq * sq).clamp(0.0, 1.0);
        self.crush = c * 256.0 + 1.0;
        self.gain = 10.0f32.powf(now[2] * 24.0 * 0.05 - 1.2);
        self.kind = distortion_kind(now[4]);
        let fl = (now[3] * 2.0).min(1.0);
        let fr = ((1.0f32 - now[3]) + (1.0f32 - now[3])).min(1.0);
        let b = (now[5] - 0.5) + (now[5] - 0.5);
        self.bias = b * b * b * b * b;
        let f = [fl, fr];
        for s in 0..2 {
            match self.kind {
                0 => {
                    self.g[s] = 10.0f32.powf(drive * f[s] * 5.0);
                    self.k[s] = self.g[s] - 1.0;
                }
                1 => {
                    self.k[s] = 10.0f32.powf(drive * f[s] * 4.0) - 0.99;
                    self.g[s] = 1.0 / self.k[s].tanh();
                }
                2 => {
                    self.g[s] = 1.0;
                    self.k[s] = drive * drive * 20.0 * f[s];
                }
                _ => {
                    self.k[s] = 10.0f32.powf(drive * drive * f[s] * 3.0);
                    self.g[s] = 1.0;
                }
            }
        }
    }
}
impl Effect for Distortion {
    fn prepare(&mut self, sample_rate: f64) {
        self.fs = if sample_rate > 0.0 { sample_rate } else { 44100.0 };
        self.dc_coef = (220.5 / self.fs) as f32;
        self.reset_state();
    }
    fn reset(&mut self) {
        self.reset_state();
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, p: &EffectParams, _bpm: f64) {
        self.update(p);
        for i in 0..n {
            let (mut l, mut r) = (left[i], right[i]);
            l = self.shape(l + self.bias, 0);
            r = self.shape(r + self.bias, 1);
            if self.hold > 0.0 {
                l = self.held[0];
                r = self.held[1];
            } else {
                self.held = [l, r];
                self.hold += self.crush;
            }
            l *= self.gain;
            r *= self.gain;
            self.hold -= 1.0;
            if self.bias != 0.0 {
                self.dc[0] = (l - self.dc[0]) * self.dc_coef + self.dc[0];
                l -= self.dc[0];
                self.dc[1] = (r - self.dc[1]) * self.dc_coef + self.dc[1];
                r -= self.dc[1];
            }
            left[i] = l;
            right[i] = r;
        }
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}
impl Distortion {
    fn reset_state(&mut self) {
        self.hold = 0.0;
        self.held = [0.0; 2];
        self.dc = [0.0; 2];
    }
}

// ------------------------------------------------------------------------------------------------ limiter classic
#[derive(Clone, Default)]
pub struct LimiterClassic {
    fs: f64,
    t: f32,
    g0: f32,
}
impl LimiterClassic {
    pub fn new() -> Self {
        Self { fs: 44100.0, t: 1.0, g0: 1.0 }
    }
}
impl Effect for LimiterClassic {
    fn prepare(&mut self, sample_rate: f64) {
        self.fs = if sample_rate > 0.0 { sample_rate } else { 44100.0 };
        self.reset();
    }
    fn reset(&mut self) {
        self.t = 1.0;
        self.g0 = 1.0;
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, p: &EffectParams, _bpm: f64) {
        let threshold = 10.0f32.powf(p[0] * 1.2 - 1.2);
        let r = 0.19999999f32 - p[1] * 0.2;
        let rate = r * r * 100.0 + 1.0;
        let out = if p[2] * 36.0 - 24.0 < -60.0 { 0.0 } else { 10.0f32.powf(p[2] * 1.8 - 1.2) };
        let step = (rate as f64 / self.fs) as f32;
        let make_up = out / threshold;
        for i in 0..n {
            let level = left[i].abs().max(right[i].abs());
            let s = (self.t * 1.5707964).sin();
            let mut g = 1.0 - (1.0 - s * s) * (1.0 - self.g0);
            if threshold < g * level {
                self.t = 0.0;
                g = threshold / level;
                self.g0 = g;
            }
            g *= make_up;
            left[i] *= g;
            right[i] *= g;
            self.t = (step + self.t).min(1.0);
        }
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

// ------------------------------------------------------------------------------------------------ limiter
#[derive(Clone)]
pub struct Limiter {
    fs: f64,
    length: i32,
    at: i32,
    line_l: Vec<f32>,
    line_r: Vec<f32>,
    e: f32,
    g0: f32,
}
impl Default for Limiter {
    fn default() -> Self {
        Self { fs: 44100.0, length: 0, at: 0, line_l: vec![], line_r: vec![], e: 1.0, g0: 1.0 }
    }
}
impl Limiter {
    pub fn new() -> Self {
        Self::default()
    }
    fn do_prepare(&mut self, sample_rate: f64) {
        self.fs = if sample_rate > 0.0 { sample_rate } else { 44100.0 };
        self.length = ((self.fs * 0.002) as i32).max(1);
        self.line_l = vec![0.0; self.length as usize];
        self.line_r = vec![0.0; self.length as usize];
        self.reset();
    }
}
impl Effect for Limiter {
    fn prepare(&mut self, sample_rate: f64) {
        self.do_prepare(sample_rate);
    }
    fn reset(&mut self) {
        self.line_l.fill(0.0);
        self.line_r.fill(0.0);
        self.at = 0;
        self.e = 1.0;
        self.g0 = 1.0;
    }
    fn latency_samples(&self) -> i32 {
        self.length
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, p: &EffectParams, _bpm: f64) {
        if self.line_l.is_empty() {
            self.do_prepare(self.fs);
        }
        let g_in = 10.0f32.powf(p[0] * 2.4 - 1.2);
        let g_out = 10.0f32.powf(p[1] * 2.4 - 1.2);
        let r = p[2] as f64;
        let release = (r * r * r * r * 1.9 + 0.1) as f32;
        let thr = 10.0f32.powf((p[3] * 24.0 - 24.0) * 0.05);
        let dec = (1.0 / (release as f64 * self.fs)) as f32;
        for i in 0..n {
            let (xl, xr) = (g_in * left[i], g_in * right[i]);
            let level = xl.abs().max(xr.abs());
            let mut s = 0.0f32;
            if self.e != 0.0 {
                s = (self.e as f64 * 1.5707963267948966).sin() as f32;
                self.e -= dec;
                if self.e <= 0.0 {
                    self.e = 0.0;
                    s = 0.0;
                }
            }
            let g = (1.0 - self.g0) * (1.0 - s) + self.g0;
            if thr < level * g {
                self.e = 1.0;
                self.g0 = thr / level;
            }
            let (ol, orr) = (self.line_l[self.at as usize], self.line_r[self.at as usize]);
            self.line_l[self.at as usize] = xl;
            self.line_r[self.at as usize] = xr;
            self.at += 1;
            if self.at == self.length {
                self.at = 0;
            }
            left[i] = ol * g * g_out;
            right[i] = orr * g * g_out;
        }
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

// ------------------------------------------------------------------------------------------------ leveller
#[derive(Clone, Default)]
pub struct Leveller {
    cl: f32,
    cr: f32,
}
impl Leveller {
    pub fn new() -> Self {
        Self { cl: -1.0, cr: -1.0 }
    }
}
impl Effect for Leveller {
    fn prepare(&mut self, _sample_rate: f64) {
        self.reset();
    }
    fn reset(&mut self) {
        self.cl = -1.0;
        self.cr = -1.0;
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, p: &EffectParams, _bpm: f64) {
        let gain = 10.0f32.powf(p[0].clamp(0.0, 1.0).powf(0.6) * 3.6 - 3.0);
        let tl = gain * (2.0 * (1.0 - p[1])).clamp(0.0, 1.0);
        let tr = gain * (2.0 * p[1]).clamp(0.0, 1.0);
        if self.cl < 0.0 {
            self.cl = tl;
        }
        if self.cr < 0.0 {
            self.cr = tr;
        }
        let moving = self.cl != tl || self.cr != tr;
        for i in 0..n {
            if moving {
                self.cl += (tl - self.cl) * 0.01;
                self.cr += (tr - self.cr) * 0.01;
            }
            left[i] *= self.cl;
            right[i] *= self.cr;
        }
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

// ------------------------------------------------------------------------------------------------ gate
const GATE_RING: usize = 256;

#[derive(Clone)]
pub struct Gate {
    fs: f64,
    expo: [f32; 1024],
    logc: [f32; 1024],
    ring_l: [f32; GATE_RING],
    ring_r: [f32; GATE_RING],
    w: i32,
    hold_count: i32,
    open: bool,
    armed: bool,
    env: f32,
    g_prev: f32,
}
impl Gate {
    pub fn new() -> Self {
        let mut expo = [0.0f32; 1024];
        let mut logc = [0.0f32; 1024];
        for i in 1..1024 {
            let x = i as f32 * 9.775171e-4;
            expo[i] = (-6.9077554f32 * (1.0 - x)).exp();
            logc[i] = x.ln() * 0.14476483 + 1.0;
        }
        Self {
            fs: 44100.0,
            expo,
            logc,
            ring_l: [0.0; GATE_RING],
            ring_r: [0.0; GATE_RING],
            w: 0,
            hold_count: 0,
            open: false,
            armed: false,
            env: 0.0,
            g_prev: 0.0,
        }
    }
    fn level(r: &[f32; GATE_RING]) -> f32 {
        let mut s = [0.0f32; 4];
        let mut k = 0;
        while k < GATE_RING {
            for j in 0..4 {
                s[j] += r[k + j] * r[k + j];
            }
            k += 4;
        }
        let ms = ((s[0] + s[1]) + (s[2] + s[3])) / GATE_RING as f32;
        if ms > 0.0 { 10.0 * ms.log10() } else { -60.0 }
    }
    fn table(t: &[f32; 1024], x: f32) -> f32 {
        let pos = x * 1023.0;
        let i = pos as i32;
        let f = pos - i as f32;
        let at = |k: i32| -> f32 { if k < 0 { 0.0 } else if k > 1023 { 1.0 } else { t[k as usize] } };
        let y1 = at(i);
        let y0 = y1;
        let y2 = at(i + 1);
        let y3 = at(i + 2);
        let a1 = 0.5 * (y2 - y0);
        let a2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
        let a3 = 1.5 * (y1 - y2) + 0.5 * (y3 - y0);
        ((a3 * f + a2) * f + a1) * f + y1
    }
}
impl Default for Gate {
    fn default() -> Self {
        Self::new()
    }
}
impl Effect for Gate {
    fn prepare(&mut self, sample_rate: f64) {
        self.fs = if sample_rate > 0.0 { sample_rate } else { 44100.0 };
        self.reset();
    }
    fn reset(&mut self) {
        self.ring_l.fill(0.0);
        self.ring_r.fill(0.0);
        self.w = 0;
        self.open = false;
        self.armed = false;
        self.env = 0.0;
        self.hold_count = 0;
        self.g_prev = 0.0;
    }
    fn latency_samples(&self) -> i32 {
        (GATE_RING - 1) as i32
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, p: &EffectParams, _bpm: f64) {
        let thr = p[0] * 66.0 - 60.0;
        let hyst = p[1] * p[1] * 66.0;
        let a_inc = (1000.0 / ((p[2] * 1000.0) as f64 * self.fs)) as f32;
        let ca = p[3] * 2.0 - 1.0;
        let r_dec = (1000.0 / ((p[4] * 1000.0) as f64 * self.fs)) as f32;
        let cr = p[5] * 2.0 - 1.0;
        let m = p[6] * 2.0 - 1.0;
        let floor = 10.0f32.powf(m.abs() * -60.0 * 0.05);
        let invert = m < 0.0;
        let hold_n = (p[7] * self.fs as f32) as i32;
        for i in 0..n {
            if self.hold_count != 0 {
                self.hold_count -= 1;
            }
            self.ring_l[self.w as usize] = left[i];
            self.ring_r[self.w as usize] = right[i];
            self.w = (self.w + 1) & (GATE_RING as i32 - 1);
            if self.w == 0 {
                let (db_l, db_r) = (Self::level(&self.ring_l), Self::level(&self.ring_r));
                if !self.open {
                    self.open = db_l > thr || db_r > thr;
                }
                if self.open {
                    if !self.armed {
                        self.hold_count = hold_n;
                        self.armed = true;
                    }
                    let close = (thr - hyst).max(-60.0);
                    if self.hold_count == 0 && !(db_l >= close || db_r >= close) {
                        self.open = false;
                        self.armed = false;
                    }
                }
            }
            let curve;
            if self.open {
                if self.env < 1.0 {
                    self.env = (self.env + a_inc).min(1.0);
                }
                curve = ca;
            } else {
                if self.env > 0.0 {
                    self.env = (self.env - r_dec).max(0.0);
                }
                curve = cr;
            }
            let mut g = if curve > 0.0 {
                curve * Self::table(&self.expo, self.env) + (1.0 - curve) * self.env
            } else {
                (1.0 + curve) * self.env - curve * Self::table(&self.logc, self.env)
            };
            if invert {
                g = 1.0 - g;
            }
            let mut gain = (1.0 - floor) * g + floor;
            gain = gain * 0.1 + self.g_prev * 0.9;
            self.g_prev = gain;
            left[i] = gain * self.ring_l[self.w as usize];
            right[i] = gain * self.ring_r[self.w as usize];
        }
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

// ------------------------------------------------------------------------------------------------ trance delay
#[derive(Clone, Copy)]
enum Read {
    Delay(f64),
    Index(usize),
}

#[derive(Clone)]
pub struct TranceDelay {
    fs: f64,
    last_beats: f64,
    glide_k: f64,
    cur_lr: f64,
    cur_p: f64,
    capacity: i32,
    last_mode: i32,
    size: usize,
    w: usize,
    wp: usize,
    settled: bool,
    line_l: Vec<f32>,
    line_r: Vec<f32>,
    line_p: Vec<f32>,
    zl: f32,
    zr: f32,
    pan: f32,
}
impl Default for TranceDelay {
    fn default() -> Self {
        Self {
            fs: 44100.0,
            last_beats: -1.0,
            glide_k: 1.0,
            cur_lr: 1.0,
            cur_p: 0.0,
            capacity: 0,
            last_mode: -1,
            size: 0,
            w: 0,
            wp: 0,
            settled: false,
            line_l: vec![],
            line_r: vec![],
            line_p: vec![],
            zl: 0.0,
            zr: 0.0,
            pan: -1.0,
        }
    }
}
impl TranceDelay {
    pub fn new() -> Self {
        Self::default()
    }
    fn do_prepare(&mut self, sample_rate: f64) {
        self.fs = if sample_rate > 0.0 { sample_rate } else { 44100.0 };
        self.capacity = ((2.0 * self.fs) as i32).max(1);
        self.size = self.capacity as usize + 2;
        self.line_l = vec![0.0; self.size];
        self.line_r = vec![0.0; self.size];
        self.line_p = vec![0.0; self.size];
        self.glide_k = 1.0 - 0.01f64.powf(1.0 / (0.5 * self.fs));
        self.clear_lines();
    }
    fn clear_lines(&mut self) {
        self.line_l.fill(0.0);
        self.line_r.fill(0.0);
        self.line_p.fill(0.0);
        self.w = 0;
        self.wp = 0;
        self.zl = 0.0;
        self.zr = 0.0;
        self.pan = -1.0;
        self.settled = false;
    }
    fn read_line(line: &[f32], size: usize, at: usize, r: Read) -> f32 {
        match r {
            Read::Index(i) => line[i],
            Read::Delay(delay) => {
                let whole = delay as usize;
                let i = if at >= whole { at - whole } else { at + size - whole };
                if whole as f64 == delay {
                    line[i]
                } else {
                    let frac = (delay - whole as f64) as f32;
                    line[i] + (line[if i == 0 { size - 1 } else { i - 1 }] - line[i]) * frac
                }
            }
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn sample_one(
        &mut self,
        in_l: f32,
        in_r: f32,
        mode: i32,
        wet: f32,
        fb: f32,
        kf: f32,
        low_pass: bool,
        target_pan: f32,
        dry_pan: bool,
        read_lr: Read,
        read_p: Read,
    ) -> (f32, f32) {
        let filter = |x: f32, z: &mut f32| -> f32 {
            let e = x + 1e-30f32;
            *z = *z + (e - *z) * kf;
            if low_pass { *z } else { e - *z }
        };
        let (out_l, out_r);
        if mode == 1 {
            if self.pan < 0.0 {
                self.pan = target_pan;
            } else if self.pan != target_pan {
                self.pan += (target_pan - self.pan) * 0.01;
                if (self.pan as f64 - target_pan as f64).abs() < 0.001 {
                    self.pan = target_pan;
                }
            }
            let g_r = (2.0 * self.pan).clamp(0.0, 1.0);
            let g_l = (2.0 * (1.0 - self.pan)).clamp(0.0, 1.0);
            let (a_l, a_r) = (g_l * in_l, g_r * in_r);
            let fl = { let v = Self::read_line(&self.line_l, self.size, self.w, read_lr); filter(v, &mut self.zl) };
            out_l = wet * fl + if dry_pan { a_l } else { in_l };
            let fr = { let v = Self::read_line(&self.line_r, self.size, self.w, read_lr); filter(v, &mut self.zr) };
            out_r = wet * fr + if dry_pan { a_r } else { in_r };
            let w = self.w;
            self.line_r[w] = (fl + a_l) * fb;
            self.line_l[w] = (fr + a_r) * fb;
        } else {
            self.line_p[self.wp] = in_l;
            let xl = match read_p {
                Read::Index(idx) => self.line_p[idx],
                Read::Delay(delay) => {
                    let whole = delay as usize;
                    let at = self.wp;
                    let size = self.size;
                    let i = if at >= whole { at - whole } else { at + size - whole };
                    if whole as f64 == delay {
                        self.line_p[i]
                    } else {
                        let frac = (delay - whole as f64) as f32;
                        self.line_p[i] + (self.line_p[if i == 0 { size - 1 } else { i - 1 }] - self.line_p[i]) * frac
                    }
                }
            };
            self.wp = if self.wp + 1 == self.size { 0 } else { self.wp + 1 };
            let fl = { let v = Self::read_line(&self.line_l, self.size, self.w, read_lr); filter(v, &mut self.zl) };
            out_l = fl * wet + xl;
            let w = self.w;
            self.line_l[w] = (xl + fl) * fb;
            let fr = { let v = Self::read_line(&self.line_r, self.size, self.w, read_lr); filter(v, &mut self.zr) };
            out_r = fr * wet + in_r;
            self.line_r[w] = (in_r + fr) * fb;
        }
        self.w = if self.w + 1 == self.size { 0 } else { self.w + 1 };
        (out_l, out_r)
    }
}
impl Effect for TranceDelay {
    fn prepare(&mut self, sample_rate: f64) {
        self.do_prepare(sample_rate);
    }
    fn reset(&mut self) {
        self.clear_lines();
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, p: &EffectParams, bpm: f64) {
        if self.line_l.is_empty() {
            self.do_prepare(self.fs);
        }
        const BEATS_OF: [f64; 5] = [0.25, 0.375, 0.5, 0.75, 1.0];
        let k = (p[0] * 4.0) as i32;
        let beats = if (1..=4).contains(&k) { BEATS_OF[k as usize] } else { 0.25 };
        let mode = ((p[4] * 2.0 + 0.5) as i32).clamp(0, 2);
        if beats != self.last_beats || mode != self.last_mode {
            if self.last_mode >= 0 {
                self.clear_lines();
            }
            self.last_beats = beats;
            self.last_mode = mode;
        }
        let fb = p[1] * 0.99;
        let wet = p[2] * p[2];
        let c = 2.0f32 * p[3];
        let low_pass = c <= 1.0;
        let kf = if low_pass { c } else { (c - 1.0) * (c - 1.0) * (c - 1.0) * (c - 1.0) };
        let d = beats * self.fs * (60.0 / if bpm > 0.0 { bpm } else { 120.0 });
        let mut len_lr = if mode == 2 { (d + d) as i32 } else { d as i32 };
        let mut len_p = if mode == 2 { d as i32 } else { 0 };
        len_lr = len_lr.min(self.capacity);
        len_p = len_p.min(self.capacity);
        let target_lr = len_lr.max(1) as f64;
        let target_p = (len_p - 1).max(0) as f64;
        if !self.settled {
            self.cur_lr = target_lr;
            self.cur_p = target_p;
            self.settled = true;
        }
        let target_pan = p[5];
        let dry_pan = p[6] >= 0.5;
        let mut i = 0usize;
        while i < n && (self.cur_lr != target_lr || self.cur_p != target_p) {
            if self.cur_lr != target_lr {
                let diff = target_lr - self.cur_lr;
                self.cur_lr = if diff.abs() < 0.001 { target_lr } else { self.cur_lr + diff * self.glide_k };
            }
            if self.cur_p != target_p {
                let diff = target_p - self.cur_p;
                self.cur_p = if diff.abs() < 0.001 { target_p } else { self.cur_p + diff * self.glide_k };
            }
            let (in_l, in_r) = (left[i], right[i]);
            let (ol, orr) = self.sample_one(in_l, in_r, mode, wet, fb, kf, low_pass, target_pan, dry_pan, Read::Delay(self.cur_lr), Read::Delay(self.cur_p));
            left[i] = ol;
            right[i] = orr;
            i += 1;
        }
        if i < n {
            let d_lr = target_lr as usize;
            let d_p = target_p as usize;
            let size = self.size;
            let mut r_lr = if self.w >= d_lr { self.w - d_lr } else { self.w + size - d_lr };
            let mut r_p = if self.wp >= d_p { self.wp - d_p } else { self.wp + size - d_p };
            let pre = mode != 1;
            while i < n {
                let (in_l, in_r) = (left[i], right[i]);
                let (ol, orr) = self.sample_one(in_l, in_r, mode, wet, fb, kf, low_pass, target_pan, dry_pan, Read::Index(r_lr), Read::Index(r_p));
                left[i] = ol;
                right[i] = orr;
                i += 1;
                r_lr = if r_lr + 1 == size { 0 } else { r_lr + 1 };
                if pre {
                    r_p = if r_p + 1 == size { 0 } else { r_p + 1 };
                }
            }
        }
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

// ------------------------------------------------------------------------------------------------ tape delay
#[derive(Clone)]
pub struct TapeDelay {
    fs: f64,
    tapes: [tape::Tape; 2],
    preroll: bool,
}
impl Default for TapeDelay {
    fn default() -> Self {
        Self { fs: 44100.0, tapes: [tape::Tape::default(), tape::Tape::default()], preroll: true }
    }
}
impl TapeDelay {
    pub fn new() -> Self {
        Self::default()
    }
    fn do_prepare(&mut self, sample_rate: f64) {
        self.fs = if sample_rate > 0.0 { sample_rate } else { 44100.0 };
        let n = (self.fs as i32).max(4);
        for t in &mut self.tapes {
            t.allocate(n);
        }
        self.reset();
    }
}
impl Effect for TapeDelay {
    fn prepare(&mut self, sample_rate: f64) {
        self.do_prepare(sample_rate);
    }
    fn reset(&mut self) {
        for t in &mut self.tapes {
            t.clear();
        }
        self.preroll = true;
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, p: &EffectParams, _bpm: f64) {
        if self.tapes[0].w.points.is_empty() {
            self.do_prepare(self.fs);
        }
        let time = p[0] as f64 * p[0] as f64;
        let a = p[2] as f64 - 0.5;
        let tl = if a < 0.0 { (1.0 + a) * time } else { time };
        let tr = if a > 0.0 { (1.0 - a) * time } else { time };
        let fb = p[1];
        let wet = p[3] * p[1];
        self.tapes[0].set_delay(tl);
        self.tapes[1].set_delay(tr);
        for t in &mut self.tapes {
            t.fb = fb;
        }
        if self.preroll {
            self.preroll = false;
            for t in &mut self.tapes {
                for _ in 0..(10.0 * self.fs) as i32 {
                    t.advance(0.0);
                }
            }
        }
        for i in 0..n {
            let (in_l, in_r) = (left[i], right[i]);
            let el = self.tapes[0].tick(in_l);
            let er = self.tapes[1].tick(in_r);
            left[i] = in_l + el * wet;
            right[i] = in_r + er * wet;
        }
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

// ------------------------------------------------------------------------------------------------ factories & texts
pub fn make_distortion() -> Box<dyn Effect> {
    Box::new(Distortion::default())
}
pub fn make_limiter_classic() -> Box<dyn Effect> {
    Box::new(LimiterClassic::new())
}
pub fn make_limiter() -> Box<dyn Effect> {
    Box::new(Limiter::new())
}
pub fn make_leveller() -> Box<dyn Effect> {
    Box::new(Leveller::new())
}
pub fn make_gate() -> Box<dyn Effect> {
    Box::new(Gate::new())
}
pub fn make_trance_delay() -> Box<dyn Effect> {
    Box::new(TranceDelay::new())
}
pub fn make_tape_delay() -> Box<dyn Effect> {
    Box::new(TapeDelay::new())
}

pub fn distortion_param_text(param: i32, v: f32) -> String {
    match param {
        2 => format!("{:.1} dB", (v * 24.0 - 24.0) as f64),
        3 => format!("{:.0}", ((v - 0.5) * 200.0) as i32 as f64),
        4 => distortion_kind_name(distortion_kind(v)).into(),
        5 => format!("{:.0}", ((v * 200.0 - 100.0) as i32) as f64),
        _ => percent(v),
    }
}
pub fn limiter_classic_param_text(param: i32, v: f32) -> String {
    match param {
        0 => format!("{:.1} dB", (v * 24.0 - 24.0) as f64),
        1 => {
            let r = 0.19999999f32 - v * 0.2;
            format!("{:.0} ms", 1000.0 / ((r * r * 100.0 + 1.0) as f64))
        }
        2 => {
            if v * 36.0 - 24.0 < -60.0 {
                "Off".into()
            } else {
                format!("{:.1} dB", (v * 36.0 - 24.0) as f64)
            }
        }
        _ => percent(v),
    }
}
pub fn limiter_param_text(param: i32, v: f32) -> String {
    match param {
        0 | 1 => format!("{:.1} dB", (v * 48.0 - 24.0) as f64),
        2 => format!("{:.2} s", (v as f64) * (v as f64) * (v as f64) * (v as f64) * 1.9 + 0.1),
        3 => format!("{:.1} dB", (v * 24.0 - 24.0) as f64),
        _ => percent(v),
    }
}
pub fn leveller_param_text(param: i32, v: f32) -> String {
    if param == 1 {
        let i = (2000.0f32 * v - 1000.0) as i32;
        if i == 0 {
            "mid".into()
        } else if i < 0 {
            format!("{:.1}% L", i.abs() as f64 * 0.1)
        } else {
            format!("{:.1}% R", i.abs() as f64 * 0.1)
        }
    } else {
        let i = ((v.clamp(0.0, 1.0).powf(0.6) * 72.0 - 60.0) * 10.0) as i32;
        if i == 0 {
            "0 dB".into()
        } else if i > 0 {
            format!("+{:.1} dB", i as f64 * 0.1)
        } else {
            format!("{:.1} dB", i as f64 * 0.1)
        }
    }
}
pub fn gate_param_text(param: i32, v: f32) -> String {
    match param {
        0 => format!("{:.0} dB", (v * 66.0 - 60.0) as f64),
        1 => format!("{:.0} dB", (v * v * 66.0) as f64),
        2 | 4 | 7 => format!("{:.0} ms", (v * 1000.0) as f64),
        3 | 5 => format!("{:.1}", (v * 2.0 - 1.0) as f64),
        6 => format!("{:.0}%", ((v * 200.0 - 100.0) as f64).round()),
        _ => percent(v),
    }
}
pub fn trance_time_name(v: f32) -> &'static str {
    let names = ["1/4", "3/8", "1/2", "3/4", "1/1"];
    let k = (v * 4.0) as i32;
    if (1..=4).contains(&k) { names[k as usize] } else { names[0] }
}
pub fn trance_delay_param_text(param: i32, v: f32) -> String {
    match param {
        0 => trance_time_name(v).into(),
        4 => ["Stereo", "Ping-Pong", "Mirror"][((v * 2.0 + 0.5) as i32).clamp(0, 2) as usize].into(),
        6 => if v >= 0.5 { "On".into() } else { "Off".into() },
        _ => format!("{:.0}", ((v * 100.0) as i32) as f64),
    }
}
pub fn tape_delay_param_text(param: i32, v: f32) -> String {
    match param {
        0 => format!("{:.0} ms", ((v * v * 1000.0) as i32) as f64),
        2 => format!("{:.0}%", ((v * 200.0 - 100.0) as i32) as f64),
        _ => format!("{:.0}%", ((v * 100.0) as i32) as f64),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bits(v: &[f32]) -> Vec<u32> {
        v.iter().map(|x| x.to_bits()).collect()
    }
    fn sig(n: usize, seed: i32) -> Vec<f32> {
        (0..n).map(|i| (((i as i32 * 13 + seed) % 17) - 8) as f32 / 9.0).collect()
    }
    fn params(vals: &[f32]) -> EffectParams {
        let mut p = [0.0f32; 192];
        p[..vals.len()].copy_from_slice(vals);
        p
    }

    #[test]
    fn texts_match_cpp() {
        assert_eq!(distortion_param_text(2, 0.5), "-12.0 dB");
        assert_eq!(distortion_param_text(4, 1.0), "Hard clip");
        assert_eq!(distortion_param_text(3, 0.5), "0");
        assert_eq!(limiter_classic_param_text(2, 0.0), "-24.0 dB");
        assert_eq!(limiter_classic_param_text(0, 1.0), "0.0 dB");
        assert_eq!(leveller_param_text(1, 0.5), "mid");
        assert_eq!(gate_param_text(0, 0.0), "-60 dB");
        assert_eq!(gate_param_text(0, 1.0), "6 dB");
        assert_eq!(trance_delay_param_text(0, 0.3), "3/8");
        assert_eq!(trance_delay_param_text(4, 0.5), "Ping-Pong");
        assert_eq!(tape_delay_param_text(0, 1.0), "1000 ms");
    }

    #[test]
    fn distortion_identity_at_zero_drive() {
        // kind 3 (hard clip), drive 0 -> k = 10^0 = 1, gain 10^-1.2... use kind0 drive0: k=0,g=1 -> shape=x
        let mut e = Distortion::default();
        e.prepare(44100.0);
        let p = params(&[0.0, 0.0, 1.0, 0.5, 0.0, 0.5]);
        let mut l = sig(64, 3);
        let mut r = sig(64, 7);
        let (il, ir) = (l.clone(), r.clone());
        e.process(&mut l, &mut r, 64, &p, 120.0);
        // gain = 10^(24*0.05-1.2)=10^0=1, bias 0, crush 1 -> identical to input
        assert_eq!(bits(&l), bits(&il));
        assert_eq!(bits(&r), bits(&ir));
    }

    #[test]
    fn limiter_classic_caps() {
        let mut e = LimiterClassic::new();
        e.prepare(44100.0);
        let p = params(&[0.5, 0.7, 0.6667]);
        let mut l = vec![2.0f32; 256];
        let mut r = vec![-1.5f32; 256];
        e.process(&mut l, &mut r, 256, &p, 120.0);
        assert!(l.iter().all(|&x| x.abs() <= 1.001), "max {}", l[0]);
    }

    #[test]
    fn leveller_unity() {
        let mut e = Leveller::new();
        e.prepare(44100.0);
        // gain param for 0 dB: v^0.6 * 3.6 - 3 = 0 -> v = (5/6)^(1/0.6)
        let v = (5.0f64 / 6.0).powf(1.0 / 0.6) as f32;
        let p = params(&[v, 0.5]);
        let mut l = sig(32, 1);
        let mut r = sig(32, 4);
        let (il, ir) = (l.clone(), r.clone());
        e.process(&mut l, &mut r, 32, &p, 120.0);
        for i in 0..32 {
            assert!((l[i] - il[i]).abs() < 1e-6);
            assert!((r[i] - ir[i]).abs() < 1e-6);
        }
    }

    #[test]
    fn limiter_lookahead_delays() {
        let mut e = Limiter::new();
        e.prepare(44100.0);
        assert_eq!(e.latency_samples(), 88);
        let p = params(&[0.5, 0.5, 0.2, 1.0]);
        let mut l = vec![0.0f32; 200];
        l[0] = 0.25;
        let mut r = vec![0.0f32; 200];
        e.process(&mut l, &mut r, 200, &p, 120.0);
        assert_eq!(l[88].to_bits(), 0.25f32.to_bits());
        assert_eq!(l[0].to_bits(), 0);
    }

    #[test]
    fn gate_opens_on_loud() {
        let mut e = Gate::new();
        e.prepare(44100.0);
        let p = params(&[0.3, 0.0, 0.01, 0.5, 0.25, 0.5, 1.0, 0.25]);
        let mut l = vec![0.5f32; 2048];
        let mut r = vec![0.5f32; 2048];
        e.process(&mut l, &mut r, 2048, &p, 120.0);
        assert!(l[2047] > 0.4, "gate should open, got {}", l[2047]);
    }

    #[test]
    fn trance_and_tape_delay_echo() {
        let mut e = TranceDelay::new();
        e.prepare(44100.0);
        let p = params(&[0.0, 0.4, 1.0, 0.5, 0.0, 0.5, 0.0]);
        let mut l = vec![0.0f32; 4000];
        let mut r = vec![0.0f32; 4000];
        l[0] = 1.0;
        e.process(&mut l, &mut r, 4000, &p, 120.0);
        // 1/4 beat at 120bpm, 44100 = 5512 samples > 4000: no echo yet, dry passes
        assert_eq!(l[0].to_bits(), 1.0f32.to_bits());

        let mut t = TapeDelay::new();
        t.prepare(44100.0);
        let pt = params(&[0.2, 0.6, 0.5, 0.4]);
        let mut l = sig(4096, 2);
        let mut r = sig(4096, 9);
        let il = l.clone();
        t.process(&mut l, &mut r, 4096, &pt, 120.0);
        assert!(bits(&l) != bits(&il));
    }
}

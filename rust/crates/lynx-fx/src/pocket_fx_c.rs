//! Port of `src/core/PocketFxC.cpp`: Pocket Waveshaper (FLM module 41),
//! Pocket Compressor (module 8) and Pocket Spreader (module 44).
//!
//! FLM's laws, single precision except where FLM itself uses doubles. The
//! Spreader runs FL's engine (`src/core/SpreaderEngine.h`); the engine is
//! reproduced here because the `lynx-dsp-c` copy is private to that crate.

use std::any::Any;

use lynx_dsp::effects::{Effect, EffectParams};

use crate::pocket_fx_a::grid::TickGrid;

pub const WAVESHAPER_PARAMS: usize = 20;
pub const COMPRESSOR_PARAMS: usize = 9;
pub const SPREADER_PARAMS: usize = 4;

const TWO_PI: f64 = 6.283185307179586;
const PPQ: f64 = 960.0;

fn base_text(v: f32) -> String {
    format!("{:.0}", (v * 100.0) as i32 as f64)
}

fn hz_text(hz: f64) -> String {
    if hz >= 1000.0 {
        format!("{:.2} kHz", hz * 0.001)
    } else {
        format!("{:.1} Hz", hz)
    }
}

fn flush(x: f32) -> f32 {
    if x > -1e-9 && x < 1e-9 {
        0.0
    } else {
        x
    }
}

fn frac(x: f64) -> f64 {
    x - x.floor()
}

// =====================================================================================================================
// Waveshaper (FLM module 41)
// =====================================================================================================================

#[derive(Clone, Copy)]
struct Smooth {
    s: f32,
}

impl Smooth {
    fn next(&mut self, a: f32, target: f32) -> f32 {
        self.s = a * self.s + (1.0 - a) * target;
        self.s
    }
}

#[derive(Clone, Copy)]
struct CutFilter {
    b: f32,
    a1: f32,
    a2: f32,
    last_hz: f32,
    x1: [f32; 2],
    x2: [f32; 2],
    y1: [f32; 2],
    y2: [f32; 2],
}

impl Default for CutFilter {
    fn default() -> Self {
        Self { b: 0.0, a1: 0.0, a2: 0.0, last_hz: -1.0, x1: [0.0; 2], x2: [0.0; 2], y1: [0.0; 2], y2: [0.0; 2] }
    }
}

impl CutFilter {
    fn design(&mut self, hz: f32, fs: f64, high: bool) {
        if hz == self.last_hz {
            return;
        }
        self.last_hz = hz;
        let q = 0.7f32;
        let w = (TWO_PI * hz as f64 / fs as f32 as f64) as f32;
        let s = w.sin();
        let c = w.cos();
        let k = 1.0 / (s + q);
        self.b = flush(if high { 1.0 + c } else { 1.0 - c } / (s / q + 2.0));
        self.a1 = flush(-2.0 * c * k * q);
        self.a2 = flush((q - s) * k);
    }

    fn tick(&mut self, ch: usize, x: f32, high: bool) -> f32 {
        let x = flush(x);
        let ff = if high { x - 2.0 * self.x1[ch] + self.x2[ch] } else { x + 2.0 * self.x1[ch] + self.x2[ch] };
        let y = flush(self.b * ff - self.a1 * self.y1[ch] - self.a2 * self.y2[ch]);
        self.x2[ch] = self.x1[ch];
        self.x1[ch] = x;
        self.y2[ch] = self.y1[ch];
        self.y1[ch] = y;
        y
    }
}

#[derive(Clone, Copy)]
#[allow(dead_code)]
enum EqType {
    LowShelf,
    Peak,
    HighShelf,
}

#[derive(Clone, Copy)]
struct EqBand {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    x1: [f32; 2],
    x2: [f32; 2],
    y1: [f32; 2],
    y2: [f32; 2],
}

impl Default for EqBand {
    fn default() -> Self {
        Self { b0: 1.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0, x1: [0.0; 2], x2: [0.0; 2], y1: [0.0; 2], y2: [0.0; 2] }
    }
}

impl EqBand {
    fn design(&mut self, kind: EqType, hz: f32, db: f32, bw: f32, fs: f64) {
        let a = 10.0f32.powf(db * 0.05);
        let w = ((hz as f64 * 6.283185 / fs).clamp(0.0, 3.0)) as f32;
        let sn = w.sin();
        let cs = w.cos();
        let alpha = sn * (0.3465736 * bw * w / sn).sinh();
        let (nb0, nb1, nb2, na0, na1, na2);
        match kind {
            EqType::Peak => {
                nb0 = 1.0 + alpha * a;
                nb1 = -2.0 * cs;
                nb2 = 1.0 - alpha * a;
                na0 = 1.0 + alpha / a;
                na1 = -2.0 * cs;
                na2 = 1.0 - alpha / a;
            }
            _ => {
                let sq = 2.0 * a.sqrt() * alpha;
                let ap = a + 1.0;
                let am = a - 1.0;
                if matches!(kind, EqType::LowShelf) {
                    nb0 = a * (ap - am * cs + sq);
                    nb1 = 2.0 * a * (am - ap * cs);
                    nb2 = a * (ap - am * cs - sq);
                    na0 = ap + am * cs + sq;
                    na1 = -2.0 * (am + ap * cs);
                    na2 = ap + am * cs - sq;
                } else {
                    nb0 = a * (ap + am * cs + sq);
                    nb1 = -2.0 * a * (am + ap * cs);
                    nb2 = a * (ap + am * cs - sq);
                    na0 = ap - am * cs + sq;
                    na1 = 2.0 * (am - ap * cs);
                    na2 = ap - am * cs - sq;
                }
            }
        }
        self.b0 = flush(nb0 / na0);
        self.b1 = flush(nb1 / na0);
        self.b2 = flush(nb2 / na0);
        self.a1 = flush(na1 / na0);
        self.a2 = flush(na2 / na0);
    }

    fn tick(&mut self, ch: usize, x: f32) -> f32 {
        let x = flush(x);
        let y = flush(self.b0 * x + self.b1 * self.x1[ch] + self.b2 * self.x2[ch] - self.a1 * self.y1[ch] - self.a2 * self.y2[ch]);
        self.x2[ch] = self.x1[ch];
        self.x1[ch] = x;
        self.y2[ch] = self.y1[ch];
        self.y1[ch] = y;
        y
    }
}

#[derive(Clone, Copy, Default)]
struct Point {
    x: f32,
    y: f32,
    c: f32,
}

#[derive(Clone, Copy)]
struct Curve {
    p: [Point; 9],
    n: usize,
}

impl Default for Curve {
    fn default() -> Self {
        Self { p: [Point::default(); 9], n: 0 }
    }
}

impl Curve {
    fn eval(&self, x: f32) -> f32 {
        let mut hi = 0usize;
        while hi < self.n && !(self.p[hi].x > x) {
            hi += 1;
        }
        if hi == 0 {
            return self.p[0].y;
        }
        if hi == self.n {
            return self.p[self.n - 1].y;
        }
        let p0 = self.p[hi - 1];
        let p1 = self.p[hi];
        let mut t = p0.x;
        if p0.x != p1.x {
            t = (x - p0.x) / (p1.x - p0.x);
        }
        let w = if p1.c <= 0.0 { 1.0 - (1.0 - t).powf(p1.c + 1.0) } else { t.powf(1.0 - p1.c) };
        (p1.y - p0.y) * w + p0.y
    }
}

#[derive(Clone, Copy)]
struct Simple {
    x: f32,
    xs: f32,
    y: f32,
    ys: f32,
}

impl Default for Simple {
    fn default() -> Self {
        Self { x: 0.0, xs: 0.0, y: 1.0, ys: 1.0 }
    }
}

struct Shapes {
    a: f32,
    simple: [Simple; 7],
    cross: Curve,
    rect: Curve,
    cross_t: [f32; 11],
    cross_s: [f32; 11],
    rect_t: [f32; 4],
    rect_s: [f32; 4],
}

impl Default for Shapes {
    fn default() -> Self {
        Self {
            a: 0.999,
            simple: [Simple::default(); 7],
            cross: Curve::default(),
            rect: Curve::default(),
            cross_t: [0.0; 11],
            cross_s: [0.0; 11],
            rect_t: [0.0; 4],
            rect_s: [0.0; 4],
        }
    }
}

impl Shapes {
    const COUNT: usize = 7;

    fn prepare(&mut self, fs: f64) {
        self.a = (1.0 - 44.1 / fs) as f32;
    }

    fn init(&mut self) {
        for k in 0..Self::COUNT {
            self.simple[k] = if k == 4 { Simple { x: 0.5, xs: 0.5, y: 3.0, ys: 3.0 } } else { Simple::default() };
        }
        self.cross.n = 9;
        self.cross.p = [
            Point { x: -1.0, y: -1.0, c: 0.0 },
            Point { x: -0.75, y: -0.5, c: 0.0 },
            Point { x: -0.25, y: -0.1, c: 0.0 },
            Point { x: -0.06, y: -0.0, c: 0.5 },
            Point { x: 0.0, y: 0.0, c: -0.3 },
            Point { x: 0.06, y: 0.0, c: 0.3 },
            Point { x: 0.25, y: 0.1, c: -0.3 },
            Point { x: 0.75, y: 0.5, c: 0.0 },
            Point { x: 1.0, y: 1.0, c: 0.0 },
        ];
        self.cross_t.fill(0.0);
        self.cross_s.fill(0.0);
        self.rect.n = 5;
        self.rect.p = [Point::default(); 9];
        self.rect.p[..5].copy_from_slice(&[
            Point { x: -1.0, y: 1.0, c: 0.0 },
            Point { x: -0.999, y: 1.0, c: 0.0 },
            Point { x: 0.0, y: 0.0, c: 0.0 },
            Point { x: 0.999, y: 1.0, c: 0.0 },
            Point { x: 1.0, y: 1.0, c: 0.0 },
        ]);
        self.rect_t.fill(0.0);
        self.rect_s.fill(0.0);
    }

    fn set_x(&mut self, k: usize, v: f32) {
        let s = &mut self.simple[k];
        match k {
            0 | 1 => s.x = 2.0 * v - 1.0,
            2 => {
                const CA: f32 = 0.01;
                const CB: f32 = 0.1;
                let u = if v <= 0.5 { v } else { 1.0 - v };
                self.cross_t[0] = (CA + 2.0 * (CB - CA) * u).clamp(CA.min(CB), CA.max(CB));
                self.cross_t[1] = (-CA + 2.0 * (-CB + CA) * u).clamp(-CB, -CA);
                let p = v - 1.0;
                self.cross_t[2] = (0.13 - p * 0.12).clamp(0.13, 0.25);
                self.cross_t[3] = (-0.13 - p * -0.12).clamp(-0.25, -0.13);
            }
            3 => s.x = (2.0 - 4.0 * v) / s.ys,
            4 => s.x = 0.9 * v + 0.1,
            5 => {
                self.rect_t[0] = (4.0 * v - 1.0).clamp(-1.0, 1.0);
                self.rect_t[1] = (2.0 * (v - 0.5) * 0.999 - 0.999).clamp(-0.999, 0.0);
            }
            _ => s.x = 0.39999998 * v + 0.6,
        }
    }

    fn set_y(&mut self, k: usize, v: f32) {
        let s = &mut self.simple[k];
        match k {
            0 => s.y = (9.0 * v + 1.0).clamp(1.0, 10.0),
            1 => s.y = 9.0 * v + 1.0,
            2 => {
                const CC: f32 = 0.02;
                const CD: f32 = 0.9;
                let h = (if v < 0.5 { 0.0 } else { 1.0 }) - 0.5;
                let p = v - 0.5;
                self.cross_t[4] = ((CD - CC) * p / h + CC).clamp(CC, CD);
                self.cross_t[5] = ((-CD + CC) * p / h - CC).clamp(-CD, -CC);
                self.cross_t[6] = (0.75 - p * -0.5).clamp(0.5, 0.75);
                self.cross_t[7] = (-0.75 - 2.0 * p * 0.25).clamp(-0.75, -0.5);
                self.cross_t[8] = (-1.0 - 2.0 * p * 0.37).clamp(-1.0, -0.63);
                self.cross_t[9] = (1.0 - p * -0.74).clamp(0.63, 1.0);
                self.cross_t[10] = (p * -0.32).clamp(0.0, 0.16);
            }
            3 => s.y = 7.0 * v + 1.0,
            4 => s.y = 0.59999996 * v + 0.1,
            5 => {
                self.rect_t[2] = (2.0 * (v - 0.5) * 0.8).clamp(-1.0, 1.0);
                self.rect_t[3] = (2.0 * (v - 0.5) * -0.8).clamp(-1.0, 1.0);
            }
            _ => s.y = if v > 0.5 { 2.0 * (v - 0.5) * 3.97 + 0.03 } else { -0.03 - (v - 0.5) * -7.94 },
        }
    }

    fn tick(&mut self, k: usize) {
        let a = self.a;
        if k == 2 {
            for i in 0..self.cross_t.len() {
                self.cross_s[i] = (1.0 - a) * self.cross_t[i] + a * self.cross_s[i];
            }
            let c1 = |v: f32| v.clamp(-1.0, 1.0);
            self.cross.p[5].x = c1(self.cross_s[0]);
            self.cross.p[3].x = c1(self.cross_s[1]);
            self.cross.p[6].x = c1(self.cross_s[2]);
            self.cross.p[2].x = c1(self.cross_s[3]);
            self.cross.p[5].y = c1(self.cross_s[4]);
            self.cross.p[3].y = c1(self.cross_s[5]);
            self.cross.p[7].y = c1(self.cross_s[6]);
            self.cross.p[1].y = c1(self.cross_s[7]);
            self.cross.p[0].y = self.cross_s[8];
            self.cross.p[8].c = self.cross_s[10];
            self.cross.p[8].y = self.cross_s[9];
        } else if k == 5 {
            for i in 0..self.rect_t.len() {
                self.rect_s[i] = (1.0 - a) * self.rect_t[i] + a * self.rect_s[i];
            }
            self.rect.p[0].y = self.rect_s[0];
            self.rect.p[1].x = self.rect_s[1].clamp(-1.0, 1.0);
            self.rect.p[1].y = self.rect_s[0].clamp(-1.0, 1.0);
            self.rect.p[2].c = self.rect_s[2].clamp(-0.99, 0.99);
            self.rect.p[3].c = self.rect_s[3].clamp(-0.99, 0.99);
        } else {
            let s = &mut self.simple[k];
            s.xs = a * s.xs + (1.0 - a) * s.x;
            s.ys = a * s.ys + (1.0 - a) * s.y;
        }
    }

    fn process(&self, k: usize, x: f32) -> f32 {
        let s = self.simple[k];
        match k {
            0 => Self::soft(x, s.ys, s.xs),
            1 => {
                let t = s.ys.tanh();
                ((s.ys * x - s.xs).tanh() + s.xs.tanh()) / t * t / (s.xs.abs().tanh() + 1.0)
            }
            2 => self.cross.eval(x),
            3 => ((x + s.xs) * s.ys).sin(),
            4 => {
                let mut t = ((x + 1.0) * 0.5) / s.ys;
                t -= t.trunc();
                if t < s.xs {
                    2.0 * t / s.xs - 1.0
                } else {
                    2.0 * (1.0 - t) / (1.0 - s.xs) - 1.0
                }
            }
            5 => self.rect.eval(x),
            _ => {
                let e = 20.0f64.powf(1.0 - s.xs as f64).exp();
                let x2 = (x * x) as f64;
                ((-(e * x2).abs()).exp() * (s.ys as f64 * TWO_PI * x as f64).sin() + x as f64) as f32
            }
        }
    }

    fn soft(x: f32, k: f32, b: f32) -> f32 {
        let b = if (b as f64).abs() < 1e-4 { 1e-4f32 } else { b };
        let sg = if b > 0.0 { 1.0 } else if b < 0.0 { -1.0 } else { 0.0 };
        let sb = if b >= 0.0 { 1.0 } else { -1.0 };
        let p = ((sg / b.abs() + sg) / k) * k;
        let d0 = (sb * k - b) as f64;
        let an = ((sb * k) as f64 / (d0 * d0 + 1.0).sqrt()).abs();
        let d1 = (p - b) as f64;
        let nn = ((p as f64 / ((d1 * d1 + 1.0).sqrt() * an)).abs()) as f32;
        let d2 = (k * x - b) as f64;
        ((k * x) as f64 / (nn as f64 * ((d2 * d2 + 1.0).sqrt() * an))) as f32
    }
}

/// A shape's curve at input `x` once its X / Y knobs have settled (tests, editors).
pub fn waveshaper_curve(shape: i32, x: f32, x_knob: f32, y_knob: f32) -> f32 {
    let mut s = Shapes::default();
    s.prepare(44100.0);
    s.init();
    let shape = shape.clamp(0, Shapes::COUNT as i32 - 1) as usize;
    for i in 0..40000 {
        if i % 256 == 0 {
            s.set_x(shape, x_knob);
            s.set_y(shape, y_knob);
        }
        s.tick(shape);
    }
    s.process(shape, x)
}

pub fn waveshaper_shape_name(shape: i32) -> &'static str {
    const NAMES: [&str; 7] = ["Soft", "Tanh", "Crossover", "Fold", "Octaver", "Rectify", "CrossFold"];
    NAMES[shape.clamp(0, 6) as usize]
}

const LFO_BEATS: [f64; 10] = [0.125, 0.25, 0.375, 0.5, 0.75, 1.0, 2.0, 4.0, 8.0, 16.0];

const S_DRIVE: usize = 0;
const S_POST: usize = 1;
const S_SPREAD: usize = 2;
const S_MIX: usize = 3;
const S_HIGH_CUT: usize = 4;
const S_LOW_CUT: usize = 5;
const S_BASS: usize = 6;
const S_MID_HZ: usize = 7;
const S_MID_DB: usize = 8;
const S_TREBLE: usize = 9;
const S_LFO_X: usize = 10;
const S_LFO_Y: usize = 11;
const SMOOTHERS: usize = 12;

pub struct Waveshaper {
    fs: f64,
    song_beats: f64,
    sync_beats: f64,
    ph: f64,
    a: f32,
    a_auto: f32,
    dc_pole: f32,
    constructed: bool,
    first: bool,
    auto_gain: bool,
    sync: bool,
    shape: usize,
    wave: i32,
    x: f32,
    y: f32,
    free_hz: f32,
    lfo_out: f32,
    ag1: f32,
    ag2: f32,
    target: [f32; SMOOTHERS],
    sm: [Smooth; SMOOTHERS],
    used_bass: f32,
    used_mid_hz: f32,
    used_mid_db: f32,
    used_treble: f32,
    shapes: Shapes,
    hc: CutFilter,
    lc: CutFilter,
    eq: [EqBand; 3],
    dc_x: [f32; 2],
    dc_y: [f32; 2],
    wet: [[f32; 2048]; 2],
    grid: TickGrid,
}

impl Default for Waveshaper {
    fn default() -> Self {
        Self::new()
    }
}

impl Waveshaper {
    pub fn new() -> Self {
        Self {
            fs: 44100.0,
            song_beats: -1.0,
            sync_beats: 1.0,
            ph: 0.0,
            a: 0.999,
            a_auto: 0.99994,
            dc_pole: 0.995,
            constructed: false,
            first: true,
            auto_gain: false,
            sync: false,
            shape: 0,
            wave: 0,
            x: 0.5,
            y: 0.5,
            free_hz: 0.02,
            lfo_out: 0.0,
            ag1: 1.0,
            ag2: 1.0,
            target: [0.0; SMOOTHERS],
            sm: [Smooth { s: 0.0 }; SMOOTHERS],
            used_bass: 0.0,
            used_mid_hz: 0.0,
            used_mid_db: 0.0,
            used_treble: 0.0,
            shapes: Shapes::default(),
            hc: CutFilter::default(),
            lc: CutFilter::default(),
            eq: [EqBand::default(); 3],
            dc_x: [0.0; 2],
            dc_y: [0.0; 2],
            wet: [[0.0; 2048]; 2],
            grid: TickGrid::default(),
        }
    }

    fn set_params(&mut self, p: &EffectParams) {
        self.shape = ((6.0 * p[0]).round() as i32).clamp(0, 6) as usize;
        self.auto_gain = p[1] != 0.0;
        self.x = p[2];
        self.y = p[3];
        self.target[S_DRIVE] = p[4];
        self.target[S_POST] = (p[5] - 0.5) * 36.0;
        self.target[S_SPREAD] = p[6] * p[6] * p[6] * p[6];
        self.target[S_MIX] = p[7];
        self.target[S_HIGH_CUT] = 20.0 * 1000.0f32.powf(p[8]);
        self.target[S_LOW_CUT] = 20.0 * 1000.0f32.powf(p[9]);
        self.target[S_BASS] = (p[10] - 0.5) * 36.0;
        self.target[S_MID_HZ] = 500.0 * 4.0f32.powf(p[11]);
        self.target[S_MID_DB] = (p[12] - 0.5) * 36.0;
        self.target[S_TREBLE] = (p[13] - 0.5) * 36.0;
        self.wave = ((p[14] * 2.0) as i32).clamp(0, 2);
        self.sync = p[15] != 0.0;
        let r = (9.0 * p[16]) as i32;
        self.sync_beats = if (0..=9).contains(&r) { LFO_BEATS[r as usize] } else { 1.0 };
        self.free_hz = p[17] * p[17] * p[17] * 9.9 + 0.02;
        self.target[S_LFO_X] = p[18];
        self.target[S_LFO_Y] = p[19];
    }

    fn run(&mut self, l: &mut [f32], r: &mut [f32], m: usize, beats: f64, continuing: bool, bpm: f64) {
        let mut inc = self.free_hz as f64 / self.fs;
        if self.sync {
            let t = self.sync_beats * 60.0 / bpm;
            inc = if t > 0.0 && bpm > 0.0 { 1.0 / (t * self.fs) } else { 0.0 };
            if beats >= 0.0 && !continuing && self.sync_beats > 0.0 {
                self.ph = frac(beats / self.sync_beats);
            }
        }
        let a = self.a;
        for _ in 0..m {
            self.sm[S_LFO_X].next(a, self.target[S_LFO_X]);
            self.sm[S_LFO_Y].next(a, self.target[S_LFO_Y]);
            let q = frac(self.ph);
            self.lfo_out = if self.wave == 0 {
                (TWO_PI * q).sin() as f32
            } else if self.wave == 1 {
                (2.0 * q - 1.0) as f32
            } else if q > 0.5 {
                1.0
            } else {
                -1.0
            };
            self.ph = frac(self.ph + inc);
        }
        self.shapes.set_x(self.shape, (self.x + self.sm[S_LFO_X].s * self.lfo_out * 0.5).clamp(0.0, 1.0));
        self.shapes.set_y(self.shape, (self.y + self.sm[S_LFO_Y].s * self.lfo_out * 0.5).clamp(0.0, 1.0));

        let mut sum_l = 0.0f32;
        let mut sum_r = 0.0f32;
        for i in 0..m {
            self.wet[0][i] = l[i];
            self.wet[1][i] = r[i];
            sum_l += l[i] * l[i];
            sum_r += r[i] * r[i];
        }
        let rms_in = (sum_l / m as f32).sqrt() + (sum_r / m as f32).sqrt();

        for i in 0..m {
            self.hc.design(self.sm[S_HIGH_CUT].next(a, self.target[S_HIGH_CUT]), self.fs, false);
            let mut wl = self.hc.tick(0, self.wet[0][i], false);
            let mut wr = self.hc.tick(1, self.wet[1][i], false);
            self.lc.design(self.sm[S_LOW_CUT].next(a, self.target[S_LOW_CUT]), self.fs, true);
            wl = self.lc.tick(0, wl, true);
            wr = self.lc.tick(1, wr, true);
            let g = 10.0f32.powf(2.0 * self.sm[S_DRIVE].next(a, self.target[S_DRIVE]));
            let sp = self.sm[S_SPREAD].next(a, self.target[S_SPREAD]);
            self.shapes.tick(self.shape);
            let yl = self.shapes.process(self.shape, g * wl - sp);
            let yr = self.shapes.process(self.shape, g * wr + sp);
            self.dc_y[0] = self.dc_pole * self.dc_y[0] + (yl - self.dc_x[0]);
            self.dc_x[0] = yl;
            self.dc_y[1] = self.dc_pole * self.dc_y[1] + (yr - self.dc_x[1]);
            self.dc_x[1] = yr;
            self.wet[0][i] = self.dc_y[0];
            self.wet[1][i] = self.dc_y[1];
        }

        sum_l = 0.0;
        sum_r = 0.0;
        for i in 0..m {
            sum_l += self.wet[0][i] * self.wet[0][i];
            sum_r += self.wet[1][i] * self.wet[1][i];
        }
        let rms_out = 0.5 * ((sum_l / m as f32).sqrt() + (sum_r / m as f32).sqrt());
        let ag_target = (rms_in / rms_out.max(0.06309573)) * 0.5;
        if self.first {
            self.ag1 = ag_target;
            self.ag2 = if self.auto_gain { ag_target } else { 1.0 };
        }
        for i in 0..m {
            let mut v = 1.0;
            if self.auto_gain {
                self.ag1 = self.a_auto * self.ag1 + (1.0 - self.a_auto) * ag_target;
                v = self.ag1;
            }
            self.ag2 = a * self.ag2 + (1.0 - a) * v;
            self.wet[0][i] *= self.ag2;
            self.wet[1][i] *= self.ag2;
        }

        for i in 0..m {
            let bass = self.sm[S_BASS].next(a, self.target[S_BASS]);
            if (bass - self.used_bass).abs() > 0.001 {
                self.used_bass = bass;
                self.eq[0].design(EqType::Peak, 100.0, bass, 3.75, self.fs);
            }
            let mid_hz = self.sm[S_MID_HZ].next(a, self.target[S_MID_HZ]);
            let mid_db = self.sm[S_MID_DB].next(a, self.target[S_MID_DB]);
            if (mid_hz - self.used_mid_hz).abs() > 0.001 || (mid_db - self.used_mid_db).abs() > 0.001 {
                self.used_mid_hz = mid_hz;
                self.used_mid_db = mid_db;
                self.eq[1].design(EqType::Peak, mid_hz.max(0.0), mid_db, 3.75, self.fs);
            }
            let treble = self.sm[S_TREBLE].next(a, self.target[S_TREBLE]);
            if (treble - self.used_treble).abs() > 0.001 {
                self.used_treble = treble;
                self.eq[2].design(EqType::HighShelf, 3300.0, treble, 1.0, self.fs);
            }
            let post = 10.0f32.powf(self.sm[S_POST].next(a, self.target[S_POST]) * 0.05);
            let mix = self.sm[S_MIX].next(a, self.target[S_MIX]);
            let wet_gain = mix.sqrt();
            let dry_gain = (1.0 - mix).sqrt();
            for c in 0..2 {
                let mut v = self.wet[c][i];
                v = self.eq[0].tick(c, v);
                v = self.eq[1].tick(c, v);
                v = self.eq[2].tick(c, v);
                v *= post;
                let io = if c == 0 { &mut l[i] } else { &mut r[i] };
                *io = wet_gain * v + dry_gain * *io;
            }
        }
        self.first = false;
    }
}

impl Effect for Waveshaper {
    fn prepare(&mut self, sample_rate: f64) {
        self.fs = if sample_rate > 0.0 { sample_rate } else { 44100.0 };
        self.a = (1.0 - 44.1 / self.fs) as f32;
        self.a_auto = (-2.5132741228718345f64 / self.fs).exp() as f32;
        self.dc_pole = (-219.9114857512855f64 / self.fs).exp() as f32;
        self.shapes.prepare(self.fs);
        if !self.constructed {
            self.constructed = true;
            self.shapes.init();
            self.sm = [Smooth { s: 0.0 }; SMOOTHERS];
            self.hc = CutFilter::default();
            self.lc = CutFilter::default();
            self.eq = [EqBand::default(); 3];
            self.dc_x = [0.0; 2];
            self.dc_y = [0.0; 2];
            self.ph = 0.0;
            self.lfo_out = 0.0;
            self.used_bass = 0.0;
            self.used_mid_hz = 0.0;
            self.used_mid_db = 0.0;
            self.used_treble = 0.0;
        }
        self.first = true;
        self.grid.reset();
    }

    fn reset(&mut self) {
        self.first = true;
        self.grid.reset();
    }

    fn set_song_position(&mut self, ticks: f64) {
        self.song_beats = ticks / PPQ;
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, p: &EffectParams, bpm: f64) {
        if right.len() < n {
            return;
        }
        self.set_params(p);
        let block = self.grid.begin(self.song_beats, bpm, self.fs, n);
        block.for_each(|at, m, beats, continuing| {
            let mut done = 0;
            while done < m {
                let k = (m - done).min(2048);
                self.run(
                    &mut left[at + done..at + done + k],
                    &mut right[at + done..at + done + k],
                    k,
                    if done == 0 { beats } else { -1.0 },
                    continuing || done > 0,
                    bpm,
                );
                done += k;
            }
        });
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

pub fn make_waveshaper() -> Box<dyn Effect> {
    Box::new(Waveshaper::new())
}

pub fn waveshaper_param_text(param: i32, v: f32) -> String {
    match param {
        0 => waveshaper_shape_name((6.0 * v).round() as i32).into(),
        1 | 15 => if v != 0.0 { "On" } else { "Off" }.into(),
        5 | 10 | 12 | 13 => format!("{:.1} dB", ((v - 0.5) * 36.0) as f64),
        8 | 9 => hz_text((20.0 * 1000.0f32.powf(v)) as f64),
        11 => hz_text((500.0 * 4.0f32.powf(v)) as f64),
        14 => {
            const SHAPES: [&str; 3] = ["Sine", "Saw", "Square"];
            SHAPES[((v * 2.0) as i32).clamp(0, 2) as usize].into()
        }
        16 => {
            const RATES: [&str; 10] = ["1/8", "1/4", "3/8", "1/2", "3/4", "beat", "2 beats", "bar", "2 bars", "4 bars"];
            RATES[((v * 9.0) as i32).clamp(0, 9) as usize].into()
        }
        17 => format!("{:.2} Hz", (v * v * v * 9.9 + 0.02) as f64),
        18 | 19 => format!("{:.1} %", v as f64 * 100.0),
        _ => base_text(v),
    }
}

// =====================================================================================================================
// Compressor (FLM module 8)
// =====================================================================================================================

#[derive(Clone, Copy, Debug, Default)]
pub struct CompressorTransfer {
    pub threshold_db: f32,
    pub threshold: f32,
    pub ratio: f32,
    pub slope: f32,
    pub makeup: f32,
}

pub fn compressor_transfer(thresh: f32, ratio: f32) -> CompressorTransfer {
    let mut c = CompressorTransfer::default();
    c.threshold_db = (1.0 - thresh) * -40.0;
    c.threshold = if c.threshold_db >= -60.0 { 10.0f32.powf(c.threshold_db * 0.05) } else { 0.0 };
    c.ratio = 19.0 * ratio * ratio + 1.0;
    if c.ratio >= 20.0 {
        c.slope = 0.0;
        c.makeup = 1.0 / c.threshold;
        return c;
    }
    let d = c.threshold_db - c.threshold_db / c.ratio;
    let t2 = if d >= -60.0 { 10.0f32.powf(d * 0.05) } else { 0.0 };
    let q = if t2 - c.threshold != 0.0 { (1.0 - c.threshold) / (t2 - c.threshold) } else { 1.0 };
    c.slope = 1.0 / q;
    c.makeup = 1.0 / (c.slope * (1.0 - c.threshold) + c.threshold);
    c
}

pub struct Compressor {
    fs: f64,
    last: [f32; COMPRESSOR_PARAMS],
    thr: f32,
    slope: f32,
    makeup: f32,
    level: f32,
    atk: f32,
    rel: f32,
    in_gain: f32,
    auto_gain: bool,
    hold_n: i32,
    hold: i32,
    peak: f32,
    env: f32,
}

impl Default for Compressor {
    fn default() -> Self {
        Self::new()
    }
}

impl Compressor {
    pub fn new() -> Self {
        Self {
            fs: 44100.0,
            last: [0.0; COMPRESSOR_PARAMS],
            thr: 1.0,
            slope: 1.0,
            makeup: 1.0,
            level: 1.0,
            atk: 1.0,
            rel: 0.0,
            in_gain: 1.0,
            auto_gain: true,
            hold_n: 0,
            hold: 0,
            peak: 0.0,
            env: 0.0,
        }
    }

    fn update(&mut self, p: &EffectParams) {
        let mut now = [0.0f32; COMPRESSOR_PARAMS];
        now.copy_from_slice(&p[..COMPRESSOR_PARAMS]);
        if now == self.last {
            return;
        }
        self.last = now;
        let t = compressor_transfer(now[0], now[1]);
        self.thr = t.threshold;
        self.slope = t.slope;
        self.makeup = t.makeup;
        let ta = 0.05 * now[2] * now[2];
        self.atk = if ta as f64 >= 1e-6 { (1.0 - 0.1f64.powf(1.0 / (ta as f64 * self.fs))) as f32 } else { 1.0 };
        let tr = 0.49 * now[3] * now[3] + 0.01;
        self.rel = 0.1f64.powf(1.0 / (tr as f64 * self.fs)) as f32;
        self.auto_gain = now[6] >= 0.5;
        self.level = 10.0f32.powf(2.0 * now[4] - if self.auto_gain { 1.0 } else { 0.0 });
        self.hold_n = ((0.05 * now[5] * now[5]) as f64 * self.fs) as i32;
        self.in_gain = 10.0f32.powf(2.0 * now[7] - 1.0);
    }
}

impl Effect for Compressor {
    fn prepare(&mut self, sample_rate: f64) {
        self.fs = if sample_rate > 0.0 { sample_rate } else { 44100.0 };
        self.last.fill(-1.0);
        self.reset();
    }

    fn reset(&mut self) {
        self.hold = 0;
        self.peak = 0.0;
        self.env = 0.0;
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, p: &EffectParams, _bpm: f64) {
        self.update(p);
        let stereo = right.len() >= n;
        for i in 0..n {
            let l = left[i];
            let r = if stereo { right[i] } else { l };
            let det = (l.abs() * self.in_gain).max(r.abs() * self.in_gain);
            if det > self.peak {
                self.hold = self.hold_n;
                self.peak = det;
            } else if self.hold >= 1 {
                self.hold -= 1;
            } else {
                self.peak *= self.rel;
            }
            self.env += (self.peak - self.env) * self.atk;
            let mut g = if self.env >= self.thr { ((self.env - self.thr) * self.slope + self.thr) / self.env } else { 1.0 };
            if self.auto_gain {
                g *= self.makeup;
            }
            g *= self.level;
            left[i] = l * g;
            if stereo {
                right[i] = r * g;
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

pub fn make_compressor() -> Box<dyn Effect> {
    Box::new(Compressor::new())
}

pub fn compressor_level_text(level: f32, auto_gain: bool) -> String {
    format!("{:.1} dB", (40.0 * level - if auto_gain { 20.0 } else { 0.0 }) as f64)
}

pub fn compressor_param_text(param: i32, v: f32, auto_gain: bool) -> String {
    match param {
        0 => format!("{:.1} dB", ((1.0 - v) * -40.0) as f64),
        1 => {
            let r = 19.0 * v * v + 1.0;
            if r == 20.0 { "+inf".into() } else { format!("{:.1}:1", r as f64) }
        }
        2 => format!("{:.1} ms", 1000.0 * (0.05 * v * v) as f64),
        3 => format!("{:.1} ms", 1000.0 * (0.49 * v * v + 0.01) as f64),
        4 => compressor_level_text(v, auto_gain),
        5 => format!("{:.1} ms", 1000.0 * (0.05 * v * v) as f64),
        6 => if v >= 0.5 { "On" } else { "Off" }.into(),
        7 => format!("{:.1} dB", (40.0 * v - 20.0) as f64),
        8 => "Off".into(),
        _ => base_text(v),
    }
}

// =====================================================================================================================
// Spreader (FLM module 44): FL's Spreader engine behind FLM's control mapping
// =====================================================================================================================

#[derive(Clone)]
struct SpreaderEngine {
    width: f32,
    separation: f32,
    low_bypass: f32,
    mono_bass: f32,
    enable: f32,
    k: f32,
    k1: f32,
    wc: f32,
    max_delay: i32,
    max_delay_f: f32,
    fade_step: f32,
    cb4: f32,
    cc4: f32,
    cb8: f32,
    lb: f32,
    en: f32,
    w: f32,
    fade: f32,
    fade_step_now: f32,
    s: [f32; 8],
    b0: f32,
    bc: f32,
    c8: f32,
    d0: f32,
    d8: f32,
    e0: f32,
    sep_now: f32,
    mb_now: f32,
    idx0: i32,
    idx1: i32,
    iota: u32,
    line_a: [f32; 2048],
    line_b: [f32; 2048],
}

impl Default for SpreaderEngine {
    fn default() -> Self {
        Self {
            width: 1.0,
            separation: 0.5,
            low_bypass: 10.0,
            mono_bass: 0.0,
            enable: 0.0,
            k: 0.0,
            k1: 0.0,
            wc: 0.0,
            max_delay: 0,
            max_delay_f: 0.0,
            fade_step: 0.0,
            cb4: 0.0,
            cc4: 0.0,
            cb8: 0.0,
            lb: 0.0,
            en: 0.0,
            w: 0.0,
            fade: 0.0,
            fade_step_now: 0.0,
            s: [0.0; 8],
            b0: 0.0,
            bc: 0.0,
            c8: 0.0,
            d0: 0.0,
            d8: 0.0,
            e0: 0.0,
            sep_now: 0.0,
            mb_now: 0.0,
            idx0: 0,
            idx1: 0,
            iota: 0,
            line_a: [0.0; 2048],
            line_b: [0.0; 2048],
        }
    }
}

impl SpreaderEngine {
    fn constants(&mut self, sample_rate: i32) {
        let r = sample_rate as f32;
        let c0 = if r > 1.0 { r } else { 1.0 }.min(192000.0);
        let c1 = 1.0 / c0;
        self.k = ((c1 * -500.0) as f64).exp() as f32;
        self.k1 = 1.0 - self.k;
        self.wc = c1 * 3.1415927410125732;
        self.max_delay = (c0 * 0.0063492064364254475) as i32;
        self.max_delay_f = self.max_delay as f32;
        self.fade_step = 1.0 / (c0 * 0.02321995422244072) as i32 as f32;
        let t = ((c1 * 47123.890625) as f64).tan() as f32;
        let f = 1.0 / t;
        self.cb4 = 1.0 - f;
        self.cc4 = f * 0.5;
        self.cb8 = 1.0 / (f + 1.0);
    }

    fn clear(&mut self) {
        self.lb = 0.0;
        self.en = 0.0;
        self.w = 0.0;
        self.fade = 0.0;
        self.fade_step_now = 0.0;
        self.s = [0.0; 8];
        self.b0 = 0.0;
        self.bc = 0.0;
        self.c8 = 0.0;
        self.d0 = 0.0;
        self.d8 = 0.0;
        self.e0 = 0.0;
        self.sep_now = 0.0;
        self.mb_now = 0.0;
        self.idx0 = 0;
        self.idx1 = 0;
        self.iota = 0;
        self.line_a = [0.0; 2048];
        self.line_b = [0.0; 2048];
    }

    fn chain(e: f32, t: f32, t2: f32, g: f32, st: &mut [f32], hp: &mut f32, low: &mut f32) {
        const SQ8C: f32 = 2.8284270763397217;
        let v1 = ((e - (st[0] * t2 + st[1])) * t) * g;
        let na = (v1 + v1) + st[0];
        let u1 = st[0] + v1;
        *hp = e - u1 * SQ8C;
        let w1 = u1 * t;
        let nb = (w1 + w1) + st[1];
        let bb = w1 + st[1];
        let v2 = ((bb - (st[2] * t2 + st[3])) * t) * g;
        let nc = (v2 + v2) + st[2];
        let u2 = st[2] + v2;
        let w2 = u2 * t;
        let nd = (w2 + w2) + st[3];
        *low = st[3] + w2;
        st[0] = na;
        st[1] = nb;
        st[2] = nc;
        st[3] = nd;
    }

    fn compute(&mut self, in_l: &[f32], in_r: &[f32], out_l: &mut [f32], out_r: &mut [f32], n: usize) {
        const SQ2: f32 = 1.4142135381698608;
        const C796: f32 = 0.7962143421173096;
        const C398: f32 = 0.3981071710586548;
        let a_lb = self.k1 * self.low_bypass;
        let a_en = self.k1 * self.enable;
        let a_w = self.k1 * self.width;
        let a_sep = self.k1 * self.separation;
        let a_mb = self.k1 * self.mono_bass;
        for i in 0..n {
            self.lb = self.lb * self.k + a_lb;
            let t = ((self.lb * self.wc) as f64).tan() as f32;
            let t2 = t + SQ2;
            let g = 1.0 / (t2 * t + 1.0);
            self.en = self.en * self.k + a_en;
            let x_l = in_l[i];
            let x_r = in_r[i];
            let (mut hp_l, mut low_l, mut hp_r, mut low_r) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
            Self::chain(self.en * x_l, t, t2, g, &mut self.s[0..4], &mut hp_l, &mut low_l);
            Self::chain(self.en * x_r, t, t2, g, &mut self.s[4..8], &mut hp_r, &mut low_r);
            let io = (self.iota & 2047) as usize;
            self.line_a[io] = (low_r + hp_l) - (hp_r + low_l);
            self.w = self.w * self.k + a_w;
            let iv = (self.w * self.max_delay_f) as i32;
            let mut x = 0.0f32;
            if self.fade_step_now != 0.0 {
                x = if self.fade > 0.0 && self.fade < 1.0 { self.fade_step_now } else { 0.0 };
            } else if self.fade == 0.0 {
                x = if iv != self.idx0 { self.fade_step } else { 0.0 };
            } else if self.fade == 1.0 {
                x = if iv != self.idx1 { -self.fade_step } else { 0.0 };
            }
            self.fade_step_now = x;
            let y = self.fade + x;
            let f = if y >= 1.0 { 1.0 } else { y }.max(0.0);
            let n0 = if self.fade >= 1.0 && self.idx1 != iv { iv } else { self.idx0 };
            let n1 = if self.fade <= 0.0 && self.idx0 != iv { iv } else { self.idx1 };
            self.fade = f;
            let d1 = if n0 > 0 { n0 } else { 0 }.min(self.max_delay);
            let d2 = if n1 > 0 { n1 } else { 0 }.min(self.max_delay);
            let ia = self.iota.wrapping_sub(d1 as u32) & 2047;
            let ib = self.iota.wrapping_sub(d2 as u32) & 2047;
            let a = self.line_a[ia as usize];
            let b = self.line_a[ib as usize];
            let x10 = ((a - b) * f - a) * self.w;
            let nbc = -(((self.b0 + x10) * 0.5 + self.cb4 * self.bc) * self.cb8);
            let nc8 = -(((x10 - self.b0) * self.cc4 + self.cb4 * self.c8) * self.cb8);
            let hps = hp_r + hp_l;
            let lows = low_r + low_l;
            let hx = nc8 * C796 + hps;
            self.line_b[io] = hps - lows;
            let c = self.line_b[ia as usize];
            let d = self.line_b[ib as usize];
            let nd0 = (c - (c - d) * f) * self.w;
            let mb = self.k * self.mb_now + a_mb;
            let sep = self.k * self.sep_now + a_sep;
            let ne0 = ((nd0 - self.d0) * self.cc4 - self.cb4 * self.e0) * self.cb8;
            let nd8 = ((self.d0 + nd0) * 0.5 - self.cb4 * self.d8) * self.cb8;
            let mid = (((mb * lows + nbc) + (hx + nbc)) - lows) * 0.5;
            let side0 = (lows - ((nbc - (hp_l - low_l)) * 2.0 + hx)) * 0.5;
            let side = ((side0 + (ne0 + nc8) * C398) + (nd8 + nbc)) * (sep + sep);
            let dry = 1.0 - self.en;
            let mono = 1.0 - mb;
            out_l[i] = (dry * x_l + mid) + (mono * low_l + side);
            out_r[i] = ((mono * low_r + dry * x_r) + mid) - side;
            self.b0 = x10;
            self.bc = nbc;
            self.c8 = nc8;
            self.d0 = nd0;
            self.d8 = nd8;
            self.e0 = ne0;
            self.mb_now = mb;
            self.sep_now = sep;
            self.idx0 = n0;
            self.idx1 = n1;
            self.iota = self.iota.wrapping_add(1);
        }
    }
}

pub struct Spreader {
    latency: i32,
    engine: SpreaderEngine,
    out_l: [f32; 512],
    out_r: [f32; 512],
}

impl Default for Spreader {
    fn default() -> Self {
        Self::new()
    }
}

impl Spreader {
    pub fn new() -> Self {
        Self { latency: 280, engine: SpreaderEngine::default(), out_l: [0.0; 512], out_r: [0.0; 512] }
    }
}

impl Effect for Spreader {
    fn prepare(&mut self, sample_rate: f64) {
        let rate = (if sample_rate > 0.0 { sample_rate } else { 44100.0 }).round() as i32;
        self.latency = ((rate.clamp(1, 192000) as f32) * 0.0063492064364254475) as i32;
        self.engine.constants(rate);
        self.engine.clear();
    }

    fn reset(&mut self) {
        self.engine.clear();
    }

    fn latency_samples(&self) -> i32 {
        self.latency
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, p: &EffectParams, _bpm: f64) {
        if right.len() < n {
            return;
        }
        self.engine.width = 2.0 * p[0];
        self.engine.low_bypass = 10.0 * 1000.0f32.powf(p[1]);
        self.engine.mono_bass = p[2];
        self.engine.separation = p[3];
        self.engine.enable = 1.0;
        let mut done = 0;
        while done < n {
            let m = 512.min(n - done);
            self.engine.compute(&left[done..done + m], &right[done..done + m], &mut self.out_l[..m], &mut self.out_r[..m], m);
            for i in 0..m {
                left[done + i] = if self.out_l[i].is_finite() { self.out_l[i] } else { 0.0 };
                right[done + i] = if self.out_r[i].is_finite() { self.out_r[i] } else { 0.0 };
            }
            done += m;
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

pub fn make_spreader() -> Box<dyn Effect> {
    Box::new(Spreader::new())
}

pub fn spreader_param_text(param: i32, v: f32) -> String {
    match param {
        0 => format!("{:.1}", (2.0 * v) as f64),
        1 => {
            let f = 10.0 * 1000.0f32.powf(v);
            if f >= 1000.0 {
                if (f - 10000.0).abs() >= 0.1 {
                    format!("{:.1} kHz", (f * 0.001) as f64)
                } else {
                    "10 kHz".into()
                }
            } else {
                format!("{:.0} Hz", f as f64)
            }
        }
        3 => {
            let x = 200.0 * v - 100.0;
            if x.abs() < 0.1 {
                "Original".into()
            } else if x.abs() >= 10.0 {
                format!("{:.0} %", x as f64)
            } else {
                format!("{:.1} %", x as f64)
            }
        }
        _ => base_text(v),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WAVESHAPER_DEFAULTS: [f32; 20] = [
        0.0, 0.0, 0.5, 0.5, 0.0, 0.5, 0.0, 1.0, 1.0, 0.0, 0.5, 0.5, 0.5, 0.5, 0.0, 0.0, 0.5, 0.0, 0.0, 0.0,
    ];
    const COMPRESSOR_DEFAULTS: [f32; 9] = [0.499, 0.0, 0.6, 0.6, 0.5001, 0.0, 1.0, 0.5, 0.0];
    const SPREADER_DEFAULTS: [f32; 4] = [0.0, 0.0, 0.0, 0.5];

    fn run(mut fx: Box<dyn Effect>, defaults: &[f32], values: &[(usize, f32)], inp: Vec<[f32; 2]>) -> Vec<[f32; 2]> {
        fx.prepare(48000.0);
        let mut p = [0.0f32; 192];
        p[..defaults.len()].copy_from_slice(defaults);
        for &(k, v) in values {
            p[k] = v;
        }
        let mut l: Vec<f32> = inp.iter().map(|x| x[0]).collect();
        let mut r: Vec<f32> = inp.iter().map(|x| x[1]).collect();
        let mut at = 0;
        while at < l.len() {
            let chunk = 512.min(l.len() - at);
            fx.process(&mut l[at..at + chunk], &mut r[at..at + chunk], chunk, &p, 120.0);
            at += chunk;
        }
        l.into_iter().zip(r).map(|(a, b)| [a, b]).collect()
    }

    fn near(a: f64, b: f64, tol: f64) -> bool {
        (a - b).abs() <= tol
    }

    #[test]
    fn pocket_waveshaper_curves() {
        assert!(near(waveshaper_curve(0, 0.2, 0.5, 0.5) as f64, 0.7399769, 2e-5));
        assert!(near(waveshaper_curve(1, 0.2, 0.5, 0.5) as f64, 1.1f64.tanh(), 1e-4));
        assert!(near(waveshaper_curve(1, 0.5, 1.0, 0.0) as f64, 0.1700034, 2e-5));
        assert!(near(waveshaper_curve(2, 0.5, 0.5, 0.5) as f64, 0.4598214, 2e-5));
        assert!(near(waveshaper_curve(2, 0.05, 0.5, 0.5) as f64, 0.0123114, 2e-5));
        assert!(near(waveshaper_curve(3, 0.3, 0.5, 0.5) as f64, 1.35f64.sin(), 2e-5));
        assert!(near(waveshaper_curve(3, 0.1, 0.0, 0.0) as f64, 2.1f64.sin(), 1e-4));
        assert!(near(waveshaper_curve(4, 0.2, 0.5, 0.5) as f64, 2.0 * 0.5 / 0.55 - 1.0, 5e-4));
        assert!(near(waveshaper_curve(5, 0.5, 0.5, 0.5) as f64, 0.5 / 0.999, 2e-5));
        assert!(near(waveshaper_curve(5, -0.5, 0.5, 0.5) as f64, 0.5 / 0.999, 2e-5));
        assert!(near(waveshaper_curve(5, 0.5, 0.5, 1.0) as f64, 0.1296238, 2e-5));
        assert!(near(waveshaper_curve(6, 0.5, 0.5, 0.5) as f64, 0.4799022, 2e-5));
    }

    #[test]
    fn pocket_waveshaper_engine() {
        let tone = |i: usize| -> [f32; 2] {
            let v = 0.5 * (TWO_PI * 440.0 * i as f64 / 48000.0).sin() as f32;
            [v, -v]
        };
        {
            let inp: Vec<[f32; 2]> = (0..4800).map(tone).collect();
            let o = run(make_waveshaper(), &WAVESHAPER_DEFAULTS, &[(7, 0.0)], inp.clone());
            assert!(o.iter().zip(&inp).all(|(a, b)| a == b));
        }
        for v in [0.0f32, 1.0] {
            let all: Vec<(usize, f32)> = (0..20).map(|k| (k, v)).collect();
            let inp: Vec<[f32; 2]> = (0..9600).map(tone).collect();
            let o = run(make_waveshaper(), &WAVESHAPER_DEFAULTS, &all, inp);
            assert!(o.iter().all(|x| x[0].is_finite() && x[1].is_finite() && x[0].abs() < 100.0 && x[1].abs() < 100.0));
        }
        assert_eq!(waveshaper_param_text(5, 0.75), "9.0 dB");
        assert_eq!(waveshaper_param_text(8, 1.0), "20.00 kHz");
        assert_eq!(waveshaper_param_text(9, 0.0), "20.0 Hz");
        assert_eq!(waveshaper_param_text(11, 0.5), "1.00 kHz");
        assert_eq!(waveshaper_param_text(0, 2.0 / 6.0), "Crossover");
        assert_eq!(waveshaper_param_text(17, 1.0), "9.92 Hz");
    }

    #[test]
    fn pocket_compressor() {
        let half = |_i: usize| -> [f32; 2] { [0.5, -0.25] };
        {
            let o = run(make_compressor(), &COMPRESSOR_DEFAULTS, &[], (0..64).map(half).collect());
            let g = 10f64.powf(0.0002);
            assert!(near(o[63][0] as f64, 0.5 * g, 1e-6));
            assert!(near(o[63][1] as f64, -0.25 * g, 1e-6));
        }
        {
            let o = run(
                make_compressor(),
                &COMPRESSOR_DEFAULTS,
                &[(0, 0.5), (1, 1.0), (2, 0.0), (4, 0.5)],
                (0..16).map(half).collect(),
            );
            let rel = 0.1f64.powf(1.0 / ((0.49 * 0.36 + 0.01) * 48000.0)) as f32;
            assert!(near(o[0][0] as f64, 1.0, 1e-5));
            assert!(near(o[14][1] as f64, -0.5, 1e-5));
            assert!(near(o[15][0] as f64, 1.0 / rel as f64, 1e-5));
        }
        {
            let t = 0.1f64;
            let t2 = 10f64.powf(-0.75);
            let slope = (t2 - t) / (1.0 - t);
            let o = run(
                make_compressor(),
                &COMPRESSOR_DEFAULTS,
                &[(0, 0.5), (1, (3.0f32 / 19.0).sqrt()), (2, 0.0), (4, 0.0), (6, 0.0)],
                (0..16).map(half).collect(),
            );
            assert!(near(o[8][0] as f64, 0.4 * slope + 0.1, 1e-5));
        }
        {
            let o = run(
                make_compressor(),
                &COMPRESSOR_DEFAULTS,
                &[(0, 0.5), (1, 1.0), (2, 0.0), (4, 0.0), (6, 0.0), (7, 1.0)],
                (0..16).map(|_| [0.05, 0.05]).collect(),
            );
            assert!(near(o[4][0] as f64, 0.01, 1e-6));
        }
        {
            let o = run(
                make_compressor(),
                &COMPRESSOR_DEFAULTS,
                &[(0, 0.5), (1, 1.0), (2, 0.0), (4, 0.0), (5, 1.0), (6, 0.0)],
                (0..2500).map(|i| if i < 10 { [0.5, 0.0] } else { [0.2, 0.0] }).collect(),
            );
            let rel = 0.1f64.powf(1.0 / ((0.49 * 0.36 + 0.01) * 48000.0)) as f32;
            assert!(near(o[2000][0] as f64, 0.04, 1e-6));
            assert!(near(o[2400][0] as f64, 0.04, 1e-6));
            assert!(near(o[2401][0] as f64, 0.2 * 0.1 / (0.5 * rel as f64), 1e-6));
        }
        assert_eq!(compressor_param_text(0, 0.499, true), "-20.0 dB");
        assert_eq!(compressor_param_text(1, 1.0, true), "+inf");
        assert_eq!(compressor_param_text(1, 0.0, true), "1.0:1");
        assert_eq!(compressor_param_text(2, 0.6, true), "18.0 ms");
        assert_eq!(compressor_param_text(3, 0.6, true), "186.4 ms");
        assert_eq!(compressor_param_text(7, 0.5, true), "0.0 dB");
        assert_eq!(compressor_param_text(4, 0.75, true), "10.0 dB");
        assert_eq!(compressor_param_text(4, 0.75, false), "30.0 dB");
    }

    #[test]
    fn pocket_spreader() {
        let tone = |i: usize| -> [f32; 2] {
            [
                0.5 * (TWO_PI * 300.0 * i as f64 / 48000.0).sin() as f32,
                0.3 * (TWO_PI * 2100.0 * i as f64 / 48000.0).sin() as f32,
            ]
        };
        {
            let mut fx = Spreader::new();
            fx.prepare(48000.0);
            assert_eq!(fx.latency_samples(), 304);
            let mut p = [0.0f32; 192];
            p[..SPREADER_DEFAULTS.len()].copy_from_slice(&SPREADER_DEFAULTS);
            p[0] = 0.25;
            p[1] = 1.0 / 3.0;
            p[3] = 0.5;
            let mut l = vec![0.25f32; 512];
            let mut r = vec![-0.25f32; 512];
            fx.process(&mut l, &mut r, 512, &p, 120.0);
            assert_eq!(fx.engine.width, 0.5);
            assert!(near(fx.engine.low_bypass as f64, 100.0, 1e-3));
            assert_eq!(fx.engine.mono_bass, 0.0);
            assert_eq!(fx.engine.separation, 0.5);
            assert_eq!(fx.engine.enable, 1.0);
        }
        {
            let inp: Vec<[f32; 2]> = (0..9600).map(tone).collect();
            let wide = run(make_spreader(), &SPREADER_DEFAULTS, &[(0, 1.0)], inp.clone());
            let mid = run(make_spreader(), &SPREADER_DEFAULTS, &[(0, 0.5)], inp);
            assert!((wide[9000][0] - mid[9000][0]).abs() > 1e-3);
        }
        assert_eq!(spreader_param_text(0, 1.0), "2.0");
        assert_eq!(spreader_param_text(1, 0.0), "10 Hz");
        assert_eq!(spreader_param_text(1, 1.0), "10 kHz");
        assert_eq!(spreader_param_text(1, 0.5), "316 Hz");
        assert_eq!(spreader_param_text(3, 0.5), "Original");
        assert_eq!(spreader_param_text(3, 1.0), "100 %");
        assert_eq!(spreader_param_text(3, 0.52), "4.0 %");
    }
}

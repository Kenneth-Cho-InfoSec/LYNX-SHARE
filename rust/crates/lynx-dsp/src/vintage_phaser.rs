//! Port of `src/core/VintagePhaser.{h,cpp}`: FL Studio's Vintage Phaser as a LYNX mixer effect
//! (docs/analise/REA_rodada29.md §3; clean-room).
//!
//! Colour low shelf -> input high-pass -> drive -> windowed-sinc up-sampling (x4 / x8) -> 4-stage
//! phaser (V1 linear all-passes or V2 zero-delay-feedback tanh stages with global feedback) ->
//! dry/wet mix -> (V2) half-band IIR decimation -> /drive -> noise -> gate -> delay. The 36
//! controls are the engine's normalised values in the core's order (VST indices 22 and 23
//! swapped). Float arithmetic keeps the plugin's order and precision; designers and laws that
//! the plugin computes in double are computed in double here too.

use std::any::Any;

use crate::effects::{Effect, EffectParams};

pub const PARAM_COUNT: usize = 36;

const PI: f64 = 3.141592653589793;

// runtime constants of the engine (REA_rodada29 §3.5): tan(x) ≈ x(A − Bx²)/(C − x²)
const TAN_A: f32 = 2.47168851;
const TAN_B: f32 = 0.189759687;
const TAN_C: f32 = 2.46740103;

fn tanh_pade(v_in: f32) -> f32 {
    let v = v_in.clamp(-5.0, 5.0);
    let x2 = v * v;
    let num = (((x2 + 378.0f32) * x2 + 17325.0f32) * x2 + 135135.0f32) * v;
    let den = ((x2 * 28.0f32 + 3150.0f32) * x2 + 62370.0f32) * x2 + 135135.0f32;
    num / den
}

// V2 coefficient G = c/(1 + c), c = tan approximation of f·k
fn tan_g(f: f32, k: f32) -> f32 {
    let x = f * k;
    let c = (x * (TAN_A - TAN_B * x * x)) / (TAN_C - x * x);
    c / (c + 1.0f32)
}

fn exp2_fast(e: f32) -> f32 {
    let i = e as i32;
    let fr = e - i as f32;
    let p = ((fr * 0.0790646598f32 + 0.224328086f32) * fr + 0.69659853f32) * fr + 0.999862194f32;
    p * ldexp(1.0, i) as f32
}

fn ldexp(x: f64, e: i32) -> f64 {
    x * (2.0f64).powi(e)
}

#[derive(Clone, Copy)]
struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    st: [[f32; 4]; 2],
    second_order: bool, // summation order of the input / feedback high-pass
}

impl Default for Biquad {
    fn default() -> Self {
        Self { b0: 1.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0, st: [[0.0; 4]; 2], second_order: false }
    }
}

impl Biquad {
    fn tick(&mut self, ch: usize, x: f32) -> f32 {
        let s = self.st[ch];
        let (x1, x2, y1, y2) = (s[0], s[1], s[2], s[3]);
        let y = if self.second_order {
            ((self.a2 * y2 + self.a1 * y1) + self.b2 * x2) + (self.b0 * x + self.b1 * x1)
        } else {
            ((self.a1 * y1 + self.a2 * y2) + self.b2 * x2) + (self.b1 * x1 + self.b0 * x)
        };
        self.st[ch] = [x, x1, y, y1];
        y
    }

    fn high_pass1(&mut self, f: f64, fs: f64) {
        let t = (PI * f / fs).tan();
        let g = 1.0 / (1.0 + t);
        self.b0 = g as f32;
        self.b1 = -g as f32;
        self.b2 = 0.0;
        self.a1 = ((1.0 - t) * g) as f32;
        self.a2 = 0.0;
    }

    fn low_shelf(&mut self, f: f64, fs: f64, db: f64, q: f64) {
        let a = 10.0f64.powf(db / 40.0);
        let w = 2.0 * PI * f / fs;
        let c = w.cos();
        let sn = w.sin();
        let al = sn / (2.0 * q);
        let sa = 2.0 * a.sqrt() * al;
        let nb0 = a * ((a + 1.0) - (a - 1.0) * c + sa);
        let nb1 = 2.0 * a * ((a - 1.0) - (a + 1.0) * c);
        let nb2 = a * ((a + 1.0) - (a - 1.0) * c - sa);
        let na0 = (a + 1.0) + (a - 1.0) * c + sa;
        let na1 = -2.0 * ((a - 1.0) + (a + 1.0) * c);
        let na2 = (a + 1.0) + (a - 1.0) * c - sa;
        self.b0 = (nb0 / na0) as f32;
        self.b1 = (nb1 / na0) as f32;
        self.b2 = (nb2 / na0) as f32;
        self.a1 = (-na1 / na0) as f32;
        self.a2 = (-na2 / na0) as f32;
    }
}

// windowed-sinc up-sampler, 88·OS + 1 taps (§3.3)
struct Upsampler {
    os: usize,
    taps: usize,
    size: usize,
    pos: usize,
    h: Vec<f32>,
    buf: Vec<f32>,
}

impl Default for Upsampler {
    fn default() -> Self {
        Self { os: 8, taps: 0, size: 0, pos: 0, h: Vec::new(), buf: Vec::new() }
    }
}

impl Upsampler {
    fn setup(&mut self, oversampling: i32) {
        self.os = oversampling as usize;
        self.taps = 88 * self.os + 1;
        self.h.resize(self.taps, 0.0);
        for i in 0..self.taps {
            let u = i as f64 / self.os as f64 - 44.0;
            let sinc = if u.abs() < 1e-6 { 1.0 } else { (u * PI).sin() / (u * PI) };
            let w = (i as f64 / (self.taps - 1) as f64 * PI).sin().max(0.0);
            self.h[i] = (w * sinc) as f32;
        }
        self.size = self.taps + 2 * self.os;
        self.size -= self.size % self.os;
        self.buf.clear();
        self.buf.resize(self.size, 0.0);
        self.pos = 0;
    }

    fn push(&mut self, x: f32, out: &mut [f32]) {
        // the same multiply and add per tap, in two contiguous runs (up to the ring's end, then
        // from its start) instead of a wrap test per tap: bit-identical, less work
        let first = self.taps.min(self.size - self.pos);
        for i in 0..first {
            let hv = self.h[i];
            self.buf[self.pos + i] += x * hv;
        }
        for i in first..self.taps {
            let hv = self.h[i];
            self.buf[self.pos + i - self.size] += x * hv;
        }
        for i in 0..self.os {
            let j = (self.pos + i) % self.size;
            out[i] = self.buf[j];
            self.buf[j] = 0.0;
        }
        self.pos = (self.pos + self.os) % self.size;
    }
}

// static decimator coefficient vectors (§3.3), as (float index → 4 lanes)
type LaneInit = (usize, [f32; 4]);

const HB1_INIT: [LaneInit; 12] = [
    (0x00, [-0.934835732, -0.934835732, -0.97113204, -0.97113204]),
    (0x04, [0.229390338, 0.229390338, 0.277123123, 0.277123123]),
    (0x1c, [-1.02521265, -1.02521265, -1.08984041, -1.08984041]),
    (0x20, [0.348243773, 0.348243773, 0.433235019, 0.433235019]),
    (0x30, [-1.15824544, -1.15824544, -1.22538829, -1.22538829]),
    (0x34, [0.523193598, 0.523193598, 0.611492157, 0.611492157]),
    (0x44, [-1.28833306, -1.28833306, -1.34602785, -1.34602785]),
    (0x48, [0.694270074, 0.694270074, 0.770143688, 0.770143688]),
    (0x58, [-1.39886069, -1.39886069, -1.44824684, -1.44824684]),
    (0x5c, [0.839623451, 0.839623451, 0.904570639, 0.904570639]),
    (0x6c, [-1.496364, -1.496364, -0.461006314, -0.461006314]),
    (0x70, [0.967848837, 0.967848837, 0.0, 0.0]),
];

const HB2_INIT: [LaneInit; 6] = [
    (0x00, [0.0366815031, 0.0366815031, 0.136547625, 0.136547625]),
    (0x18, [0.274631768, 0.274631768, 0.423138618, 0.423138618]),
    (0x28, [0.561098993, 0.561098993, 0.677540064, 0.677540064]),
    (0x38, [0.769741833, 0.769741833, 0.839889646, 0.839889646]),
    (0x48, [0.89226079, 0.89226079, 0.931541979, 0.931541979]),
    (0x58, [0.962094545, 0.962094545, 0.987816393, 0.987816393]),
];

// 6-section 4-lane IIR (FUN_180016ed0)
struct Decimator1 {
    p: [f32; 0x80],
}

impl Default for Decimator1 {
    fn default() -> Self {
        let mut d = Self { p: [0.0; 0x80] };
        d.reset();
        d
    }
}

impl Decimator1 {
    fn reset(&mut self) {
        self.p.fill(0.0);
        for (at, v) in HB1_INIT {
            self.p[at..at + 4].copy_from_slice(&v);
        }
    }

    fn get(&self, a: usize) -> [f32; 4] {
        [self.p[a], self.p[a + 1], self.p[a + 2], self.p[a + 3]]
    }

    fn put(&mut self, a: usize, v: [f32; 4]) {
        self.p[a..a + 4].copy_from_slice(&v);
    }

    fn tick(&mut self, l: &mut f32, r: &mut f32) {
        let in4 = [*l, *r, *l, *r];
        let a14 = self.get(0x14);
        let a10 = self.get(0x10);
        let a3c = self.get(0x3c);
        let a18 = self.get(0x18);
        self.put(0x14, a18);
        let a2c = self.get(0x2c);
        self.put(0x10, in4);
        let a40 = self.get(0x40);
        let a0c = self.get(0x0c);
        self.put(0x08, a14);
        let a54 = self.get(0x54);
        self.put(0x3c, a40);
        self.put(0x0c, a10);
        let a68 = self.get(0x68);
        let mut s1 = [0.0f32; 4];
        for i in 0..4 {
            s1[i] = ((a10[i] - a18[i]) * self.p[i] + a0c[i]) + (in4[i] - a14[i]) * self.p[4 + i];
        }
        let a28 = self.get(0x28);
        self.put(0x28, a2c);
        self.put(0x24, a28);
        self.put(0x38, a3c);
        self.put(0x18, s1);
        let a50 = self.get(0x50);
        self.put(0x50, a54);
        self.put(0x4c, a50);
        let mut s2 = [0.0f32; 4];
        for i in 0..4 {
            s2[i] = ((a18[i] - a2c[i]) * self.p[0x1c + i] + a14[i]) + (s1[i] - a28[i]) * self.p[0x20 + i];
        }
        self.put(0x2c, s2);
        let a64 = self.get(0x64);
        self.put(0x64, a68);
        self.put(0x60, a64);
        let mut s3 = [0.0f32; 4];
        for i in 0..4 {
            s3[i] = ((a2c[i] - a40[i]) * self.p[0x30 + i] + a28[i]) + (s2[i] - a3c[i]) * self.p[0x34 + i];
        }
        self.put(0x40, s3);
        self.put(0x74, self.get(0x78));
        let mut s4 = [0.0f32; 4];
        for i in 0..4 {
            s4[i] = ((a40[i] - a54[i]) * self.p[0x44 + i] + a3c[i]) + (s3[i] - a50[i]) * self.p[0x48 + i];
        }
        let a7c = self.get(0x7c);
        self.put(0x54, s4);
        let mut s5 = [0.0f32; 4];
        for i in 0..4 {
            s5[i] = ((a54[i] - a68[i]) * self.p[0x58 + i] + a50[i]) + (s4[i] - a64[i]) * self.p[0x5c + i];
        }
        self.put(0x68, s5);
        let a78 = self.get(0x78);
        let mut s6 = [0.0f32; 4];
        for i in 0..4 {
            s6[i] = ((a68[i] - a7c[i]) * self.p[0x6c + i] + a64[i]) + (s5[i] - a78[i]) * self.p[0x70 + i];
        }
        self.put(0x7c, s6);
        self.put(0x78, a7c);
        *l = (s6[2] + a7c[0]) * 0.5;
        *r = (s6[3] + a7c[1]) * 0.5;
    }
}

// 2:1 all-pass half-band stage (FUN_180001940)
struct Decimator2 {
    q: [f32; 0x68],
}

impl Default for Decimator2 {
    fn default() -> Self {
        let mut d = Self { q: [0.0; 0x68] };
        d.reset();
        d
    }
}

impl Decimator2 {
    fn reset(&mut self) {
        self.q.fill(0.0);
        for (at, v) in HB2_INIT {
            self.q[at..at + 4].copy_from_slice(&v);
        }
    }

    fn get(&self, a: usize) -> [f32; 4] {
        [self.q[a], self.q[a + 1], self.q[a + 2], self.q[a + 3]]
    }

    fn put(&mut self, a: usize, v: [f32; 4]) {
        self.q[a..a + 4].copy_from_slice(&v);
    }

    fn tick(&mut self, l: &mut f32, r: &mut f32) {
        let in4 = [*l, *r, *l, *r];
        let a10 = self.get(0x10);
        let a20 = self.get(0x20);
        self.put(0x1c, a20);
        let u = self.get(0x0c);
        self.put(0x04, a10);
        let a30 = self.get(0x30);
        self.put(0x2c, a30);
        self.put(0x0c, in4);
        let mut t = [0.0f32; 4];
        for i in 0..4 {
            t[i] = (in4[i] - a10[i]) * self.q[i] + self.q[8 + i];
        }
        self.put(0x08, u);
        self.put(0x10, self.get(0x14));
        self.put(0x14, t);
        self.put(0x20, self.get(0x24));
        self.put(0x30, self.get(0x34));
        let mut t2 = [0.0f32; 4];
        for i in 0..4 {
            t2[i] = (t[i] - a20[i]) * self.q[0x18 + i] + a10[i];
        }
        self.put(0x24, t2);
        let mut t3 = [0.0f32; 4];
        for i in 0..4 {
            t3[i] = (t2[i] - a30[i]) * self.q[0x28 + i] + a20[i];
        }
        let a40 = self.get(0x40);
        self.put(0x40, self.get(0x44));
        self.put(0x3c, a40);
        self.put(0x34, t3);
        let mut t4 = [0.0f32; 4];
        for i in 0..4 {
            t4[i] = (t3[i] - a40[i]) * self.q[0x38 + i] + a30[i];
        }
        let a50 = self.get(0x50);
        self.put(0x50, self.get(0x54));
        let a60 = self.get(0x60);
        self.put(0x4c, a50);
        self.put(0x5c, a60);
        self.put(0x44, t4);
        let mut t5 = [0.0f32; 4];
        for i in 0..4 {
            t5[i] = (t4[i] - a50[i]) * self.q[0x48 + i] + a40[i];
        }
        let old66 = self.q[0x66];
        let old67 = self.q[0x67];
        self.put(0x60, [self.q[0x64], self.q[0x65], old66, old67]);
        self.put(0x54, t5);
        let mut t6 = [0.0f32; 4];
        for i in 0..4 {
            t6[i] = (t5[i] - a60[i]) * self.q[0x58 + i] + a50[i];
        }
        self.put(0x64, t6);
        *l = (t6[0] + old66) * 0.5;
        *r = (t6[1] + old67) * 0.5;
    }
}

// §3.6
struct Delay {
    fs: f64,
    buf_l: Vec<f32>,
    buf_r: Vec<f32>,
    w: i32,
    cs: f32,
    xstep: f32,
    target: f32,
    cur: f32,
    mixp: f32,
    stereo: f32,
    time: f32,
    d42: f32,
    d43: f32,
    xw: f32,
    xd: f32,
    fb: f32,
    lp: [f32; 3],
    hp: [f32; 3],
    st_l: [f32; 4],
    st_r: [f32; 4],
    fbl: f32,
    fbr: f32,
    tempo: f32,
    changed: bool,
    sync: bool,
    keep: bool,
    busy: bool,
    time_changed: bool,
    tap: i32,
}

impl Default for Delay {
    fn default() -> Self {
        Self {
            fs: 44100.0,
            buf_l: Vec::new(),
            buf_r: Vec::new(),
            w: 0,
            cs: 0.0,
            xstep: 0.0,
            target: 0.0,
            cur: 0.0,
            mixp: 0.0,
            stereo: 0.5,
            time: 0.0,
            d42: 0.0,
            d43: 0.0,
            xw: 1.0,
            xd: 0.0,
            fb: 0.0,
            lp: [0.0; 3],
            hp: [0.0; 3],
            st_l: [0.0; 4],
            st_r: [0.0; 4],
            fbl: 0.0,
            fbr: 0.0,
            tempo: 120.0,
            changed: false,
            sync: false,
            keep: false,
            busy: false,
            time_changed: false,
            tap: 1,
        }
    }
}

impl Delay {
    fn setup(&mut self, rate: f64) {
        self.fs = rate;
        self.buf_l = vec![0.0; 65536];
        self.buf_r = vec![0.0; 65536];
        self.w = 0;
        self.cs = (1.0 - 0.1f64.powf(10.0 / self.fs)) as f32;
        self.xstep = 1.0 / (self.fs * 0.1) as f32;
    }

    fn set_low_pass(&mut self, x: f32) {
        let f = (320.0 * 2.0f64.powf(x as f64 * 6.0)) as f32;
        let t = (f * (1.0 / self.fs as f32) * PI as f32).tan();
        let g = 1.0 / (t + 1.0);
        self.lp[0] = g * t;
        self.lp[1] = g * t;
        self.lp[2] = (1.0 - t) * g;
    }

    fn set_high_pass(&mut self, x: f32) {
        let f = (20.0 * 2.0f64.powf(x as f64 * 10.0)) as f32;
        let t = (f * (1.0 / self.fs as f32) * PI as f32).tan();
        let g = 1.0 / (t + 1.0);
        self.hp[0] = g;
        self.hp[1] = -g;
        self.hp[2] = (1.0 - t) * g;
    }

    fn tick(&mut self, left: &mut f32, right: &mut f32) {
        let l_in = *left;
        let r_in = *right;
        if self.changed {
            self.time_changed = true;
            self.changed = false;
            self.target = if !self.sync {
                (self.fs * self.time as f64) as f32
            } else {
                (1 - (self.time * -767.0) as i32) as f32 * (0.3125 / self.tempo) * self.fs as f32
            };
        }
        if self.keep && !self.busy && self.time_changed {
            let mut step = self.xstep;
            self.time_changed = false;
            self.busy = true;
            if self.tap == 0 {
                self.tap = 1;
                self.d42 = self.target as i32 as f32;
            } else {
                step = -step;
                self.tap = 0;
                self.d43 = self.target as i32 as f32;
            }
            self.xd = step;
        }
        const M: i32 = 65535;
        let w = self.w as usize;
        self.buf_l[w] = self.fb * self.fbl + l_in;
        self.buf_r[w] = self.fb * self.fbr + r_in;
        let (d_l, d_r);
        if !self.keep {
            self.cur = (self.target - self.cur) * self.cs + self.cur;
            let di = self.cur as i32;
            let fr = self.cur - di as f32;
            let i1 = (self.w - di) & M;
            let i2 = (self.w - di - 1) & M;
            d_r = (1.0 - fr) * self.buf_r[i1 as usize] + fr * self.buf_r[i2 as usize];
            d_l = (1.0 - fr) * self.buf_l[i1 as usize] + fr * self.buf_l[i2 as usize];
        } else {
            let i1 = (self.w - self.d42 as i32) & M;
            let i2 = (self.w - self.d43 as i32) & M;
            d_l = self.xw * self.buf_l[i1 as usize] + (1.0 - self.xw) * self.buf_l[i2 as usize];
            d_r = self.xw * self.buf_r[i1 as usize] + (1.0 - self.xw) * self.buf_r[i2 as usize];
            if self.busy {
                self.xw += self.xd;
                if self.xw < 0.0 {
                    self.xw = 0.0;
                    self.busy = false;
                } else if self.xw > 1.0 {
                    self.xw = 1.0;
                    self.busy = false;
                }
            }
        }
        self.w = (self.w + 1) & M;

        fn filt(d: f32, st: &mut [f32; 4], lp: &[f32; 3], hp: &[f32; 3]) -> f32 {
            let y = (lp[1] * st[0] + d * lp[0]) + lp[2] * st[1];
            let hy = (hp[1] * st[1] + y * hp[0]) + hp[2] * st[3];
            st[0] = d;
            st[1] = y;
            st[2] = y;
            st[3] = hy;
            hy
        }
        let (lp, hp) = (self.lp, self.hp);
        self.fbl = filt(d_l, &mut self.st_l, &lp, &hp);
        self.fbr = filt(d_r, &mut self.st_r, &lp, &hp);
        let g_a = (2.58557272 - (1.0 - self.stereo) * 1.17114568) * (1.0 - self.stereo);
        let g_b = (2.58557272 - self.stereo * 1.17114568) * self.stereo;
        *right = self.mixp * d_r * g_b + g_a * r_in;
        *left = self.mixp * d_l * g_a + g_b * l_in;
    }
}

// =====================================================================================================================

struct VintagePhaser {
    fs: f64,
    phase: f64,
    inc: f64,
    sync_length: f64,
    song_beats: f64,
    prev_ppq: f64,
    p: [f32; PARAM_COUNT],
    last: [f32; PARAM_COUNT],
    oversampling: i32,
    wave: i32,
    v2: bool,
    lfo_on: bool,
    mono: bool,
    gate: bool,
    delay_on: bool,
    sync: bool,
    armed: bool,
    fmin: f32,
    fmax: f32,
    range: f32,
    fbv: f32,
    manual: f32,
    k: f32,
    tens: [f32; 3],
    noise: f32,
    threshold: f32,
    hold_gain: f32,
    wl: f32,
    wr: f32,
    hold_count: i32,
    drive: f32,
    drive_target: f32,
    drive_coef: f32,
    gate_release: f32,
    seed_l: u32,
    seed_r: u32,
    shelf: Biquad,
    in_hp: Biquad,
    fb_hp: Biquad,
    noise_shelf: [Biquad; 2],
    ups: [Upsampler; 2],
    hb1: Decimator1,
    hb2: Decimator2,
    delay: Delay,
    v2s: [[f32; 5]; 2],
    yv1: [f32; 2],
    ap: [f32; 12],
    g: [f32; 2],
    a: [f64; 2],
}

impl Default for VintagePhaser {
    fn default() -> Self {
        Self::new()
    }
}

impl VintagePhaser {
    fn new() -> Self {
        let mut e = Self {
            fs: 44100.0,
            phase: 0.0,
            inc: 0.0,
            sync_length: 1.0,
            song_beats: 0.0,
            prev_ppq: -1.0,
            p: [0.0; PARAM_COUNT],
            last: [0.0; PARAM_COUNT],
            oversampling: 8,
            wave: 0,
            v2: true,
            lfo_on: true,
            mono: false,
            gate: false,
            delay_on: false,
            sync: false,
            armed: false,
            fmin: 1.25,
            fmax: 20480.0,
            range: 14.0,
            fbv: 0.0,
            manual: 1.25,
            k: 0.0,
            tens: [0.0; 3],
            noise: 0.0,
            threshold: 0.0025,
            hold_gain: 1.0,
            wl: 0.0,
            wr: 0.0,
            hold_count: 440,
            drive: 1.0,
            drive_target: 1.0,
            drive_coef: 0.0,
            gate_release: 0.99965,
            seed_l: 239894,
            seed_r: 239894 + 0x1099E,
            shelf: Biquad::default(),
            in_hp: Biquad::default(),
            fb_hp: Biquad::default(),
            noise_shelf: [Biquad::default(); 2],
            ups: [Upsampler::default(), Upsampler::default()],
            hb1: Decimator1::default(),
            hb2: Decimator2::default(),
            delay: Delay::default(),
            v2s: [[0.0; 5]; 2],
            yv1: [0.0; 2],
            ap: [0.0; 12],
            g: [0.5; 2],
            a: [0.0; 2],
        };
        e.in_hp.second_order = true;
        e.fb_hp.second_order = true;
        // engine constructor values (§3.2 / reference model)
        e.p[0] = 0.4375;
        e.p[1] = f32::from_bits(0x3f469efc);
        e.p[2] = 0.5;
        e.p[15] = 0.5;
        e.p[21] = 0.5;
        e.p[30] = 1.0;
        e.p[31] = 1.0;
        e.p[33] = 1.0;
        e.gate_release = f32::from_bits(0x3f7fe931);
        e.delay.setup(e.fs);
        e.rebuild();
        e
    }

    fn prepare(&mut self, sample_rate: f64) {
        self.fs = sample_rate;
        self.last.fill(-1.0);
        self.delay.setup(self.fs);
        self.rebuild();
    }

    fn reset(&mut self) {
        self.prepare(self.fs);
    }

    fn set_song_position(&mut self, ticks: f64) {
        self.song_beats = ticks / 960.0;
    }

    fn rebuild(&mut self) {
        for i in 0..PARAM_COUNT {
            let v = self.p[i];
            self.set(i, v, true);
        }
        let os = self.oversampling;
        self.ups[0].setup(os);
        self.ups[1].setup(os);
        self.hb1.reset();
        self.hb2.reset();
        self.k = PI as f32 / (self.fs as f32 * os as f32);
        self.drive_coef = (1.0 - 0.05f64.powf(20.0 / self.fs)) as f32;
        self.v2s = [[0.0; 5]; 2];
        self.yv1 = [0.0; 2];
        self.ap.fill(0.0);
    }

    fn set(&mut self, i: usize, v: f32, init: bool) {
        self.p[i] = v;
        match i {
            0 | 1 => {
                let a = 1.25 * 2.0f64.powf((self.p[0] * 14.0) as f64) as f32;
                let b = 1.25 * 2.0f64.powf((self.p[1] * 14.0) as f64) as f32;
                self.fmin = a.min(b);
                self.fmax = a.max(b);
                self.range = ((self.fmax / self.fmin).ln() * 1.4426950408889634) as f32;
            }
            2 | 35 => {
                self.fbv = self.p[2] * 0.9 * if self.p[35] >= 0.5 { -1.0 } else { 1.0 };
            }
            3 => self.lfo_on = v < 0.5,
            4 => self.manual = 1.25 * 2.0f64.powf((v * 14.0) as f64) as f32,
            5 => {
                let os = if v >= 0.5 { 8 } else { 4 };
                if os != self.oversampling {
                    self.oversampling = os;
                    if !init {
                        self.rebuild();
                    }
                }
            }
            7 => {
                self.sync = v >= 0.5;
                self.armed = false;
                let p6 = self.p[6];
                self.set(6, p6, false);
            }
            6 | 29 | 30 => {
                let rate_of = |x: f32| (x * x) * (x * x) * 149.975006 + 0.025;
                let r1 = rate_of(self.p[30]);
                let r2 = rate_of(self.p[29]);
                let lo = r1.min(r2);
                let hi = r1.max(r2);
                let rate = 2.0f64.powf((hi / lo).ln() as f64 * 1.4426950408889634 * self.p[6] as f64) as f32 * lo;
                self.inc = (rate / self.fs as f32) as f64;
                let steps = ((2.0f32.powf((1.0 - self.p[6]) * 7.0) - 1.0) * 48.370079 + 1.10000002) as i32;
                self.sync_length = steps as f64 * (1.0 / 192.0);
                if self.sync {
                    self.armed = false;
                }
            }
            8 => self.wave = if v >= 0.5 { 1 } else { 0 },
            9 => {
                let t = ((v + 1.0) * 0.5) * 2.0 - 1.0;
                let sg = if t > 0.0 { 0.1f32 } else { -0.1f32 };
                let kk = ((t.abs() as f64 * 8.75573753931).exp() - 1.0) as f32 * sg;
                if kk != self.tens[0] {
                    self.tens[0] = kk;
                    if kk != 0.0 {
                        self.tens[1] = 1.0 / kk.abs();
                        self.tens[2] = (kk.abs() as f64 + 1.0).ln() as f32;
                    }
                }
            }
            23 => self.mono = v >= 0.5, // core 23 = VST 22 "Mono Input"
            22 => {
                // core 22 = VST 23 "Noise"
                self.noise = if v == 0.0 { 0.0 } else { 10.0f64.powf(v as f64 * 2.5 - 4.5) as f32 * 0.35 };
                self.threshold = self.noise * 8.0;
            }
            24 => self.gate = v >= 0.5,
            25 | 26 => self.shelf.low_shelf((self.p[26] * 600.0 + 50.0) as f64, self.fs, (self.p[25] * 30.0) as f64, 0.5),
            27 => self.in_hp.high_pass1((v * v * v * 195.0 + 5.0) as f64, self.fs),
            33 => {
                self.v2 = v >= 0.5;
                let p34 = self.p[34];
                self.set(34, p34, false);
            }
            34 => self.drive_target = if self.v2 { 10.0f64.powf(self.p[34] as f64 * 1.5 - 0.75) as f32 } else { 1.0 },
            12 => self.delay_on = v >= 0.5,
            14 => self.delay.mixp = v,
            15 => self.delay.stereo = v,
            16 => {
                self.delay.time = v;
                self.delay.changed = true;
            }
            17 => self.delay.sync = v >= 0.5,
            13 => {
                self.delay.keep = v > 0.5;
                self.delay.xw = 1.0;
                self.delay.busy = false;
                if self.delay.keep {
                    self.delay.tap = 1;
                    self.delay.time_changed = false;
                    self.delay.xd = 0.0;
                    self.delay.d42 = self.delay.target as i32 as f32;
                    self.delay.d43 = self.delay.target as i32 as f32;
                } else {
                    self.delay.tap = 0;
                }
            }
            18 => self.delay.fb = v,
            19 => self.delay.set_low_pass(v),
            20 => self.delay.set_high_pass(v),
            _ => {}
        }
    }

    fn block_start(&mut self, ppq: f64, tempo: f32) {
        if self.prev_ppq < 0.0 && ppq >= 0.0 {
            self.armed = true;
        }
        self.prev_ppq = ppq;
        self.delay.tempo = tempo;
        if self.sync {
            if self.armed && ppq >= 0.0 {
                let x = ppq / self.sync_length + self.p[10] as f64;
                self.phase = x - x.floor();
            }
            self.inc = tempo as f64 / 60.0 / self.sync_length / self.fs;
        }
    }

    fn tension(&self, w: f32) -> f32 {
        let (kk, ik, c) = (self.tens[0], self.tens[1], self.tens[2]);
        if kk == 0.0 {
            return w;
        }
        if kk > 0.0 {
            (1.0 - (f32::exp((1.0 - w) * c) as f64 - 1.0) * ik as f64) as f32
        } else {
            ((f32::exp(c * w) as f64 - 1.0) * ik as f64) as f32
        }
    }

    fn wave_at(&self, ph: f32) -> f32 {
        if self.wave == 1 {
            return ((ph * (2.0 * PI) as f32).sin() + 1.0) * 0.5;
        }
        if ph < 0.25 {
            return ph + ph + 0.5;
        }
        if ph < 0.75 {
            return 1.0 - ((ph - 0.25 + ph) - 0.25);
        }
        (ph - 0.75 + ph) - 0.75
    }

    fn lfo(&mut self) {
        let (f_l, f_r);
        if self.lfo_on {
            let ph = self.phase as f32;
            self.wl = self.tension(self.wave_at(ph));
            let mut q = ph + self.p[11];
            q -= q as i32 as f32;
            self.wr = self.tension(self.wave_at(q));
            let d = (1.0 - self.p[6]) * (1.0 - self.p[31]) + self.p[31];
            let o = (1.0 - d) - (self.p[6] * self.p[32] * self.p[6]) * (self.p[6] * self.p[6]);
            f_l = exp2_fast((d * self.wl + o) * self.range) * self.fmin;
            f_r = exp2_fast((d * self.wr + o) * self.range) * self.fmin;
            self.phase += self.inc;
            self.phase -= self.phase.floor();
        } else {
            self.wl = 0.0;
            self.wr = 0.0;
            f_l = self.manual;
            f_r = self.manual;
        }
        if self.v2 {
            self.g[0] = tan_g(f_l, self.k);
            self.g[1] = tan_g(f_r, self.k);
        } else {
            let t = 1.0 / (self.fs * self.oversampling as f64);
            for c in 0..2 {
                let tn = (PI * (if c == 0 { f_l } else { f_r }) as f64 * t).tan();
                self.a[c] = (tn - 1.0) / (tn + 1.0);
            }
        }
    }

    fn v2_core(&mut self, ch: usize, x: f32) -> f32 {
        let gg = self.g[ch];
        let aa = gg + gg - 1.0;
        let bb = 1.0 - gg;
        let x3 = self.p[28] * self.p[28] * self.p[28];
        let g2 = tan_g(x3 * 195.0 + 5.0, self.k);
        let hpc = 1.0 - g2;
        let kk = 1.0 / (1.0 - aa * aa * aa * aa * self.fbv);
        let s = &mut self.v2s[ch];
        let pred = ((((((s[0] + s[0]) * bb) * aa + (s[1] + s[1]) * bb) * aa + (s[2] + s[2]) * bb) * aa
            + (s[3] + s[3]) * bb))
            + (-s[4] * hpc);
        let mut u = (pred * self.fbv + x) * kk - s[0];
        let mut y = 0.0f32;
        for j in 0..4 {
            let sg = tanh_pade(u);
            let t = gg * sg;
            let lp = s[j] + t;
            s[j] = lp + t;
            y = lp - bb * sg;
            if j < 3 {
                u = y - s[j + 1];
            }
        }
        let d = (y - s[4]) * g2;
        s[4] = s[4] + d + d;
        y
    }

    fn v1_core(&mut self, left: &mut f32, right: &mut f32) {
        let inp = [self.fbv * self.yv1[0] + *left, self.fbv * self.yv1[1] + *right];
        let mut out = [0.0f32; 2];
        for c in 0..2 {
            let mut v = self.fb_hp.tick(c, inp[c]) as f64;
            for j in 0..4 {
                let idx = 2 * j + c;
                let prev_x = self.ap[idx] as f64;
                let prev_y = self.ap[idx + 2] as f64;
                let o = (v - prev_y) * self.a[c] + prev_x;
                self.ap[idx] = v as f32;
                v = o;
            }
            self.ap[8 + c] = v as f32;
            out[c] = v as f32;
        }
        self.yv1 = [out[0], out[1]];
        *left = out[0];
        *right = out[1];
    }

    #[allow(clippy::too_many_lines)]
    fn tick(&mut self, left: &mut f32, right: &mut f32) {
        self.lfo();
        if !self.v2 {
            self.fb_hp.high_pass1((self.p[28] * self.p[28] * self.p[28] * 195.0 + 5.0) as f64, self.fs * self.oversampling as f64);
        }
        let mut l = *left;
        let mut r = *right;
        if self.mono {
            l = (l + r) * 0.5;
            r = l;
        }
        let mut x_l = self.shelf.tick(0, l);
        let mut x_r = self.shelf.tick(1, r);
        x_l = self.in_hp.tick(0, x_l);
        x_r = self.in_hp.tick(1, x_r);
        let g0 = self.drive;
        self.drive = (self.drive_target - g0) * self.drive_coef + g0;
        let mut up_l = [0.0f32; 8];
        let mut up_r = [0.0f32; 8];
        self.ups[0].push(g0 * x_l, &mut up_l);
        self.ups[1].push(g0 * x_r, &mut up_r);
        let m = self.p[21];
        for j in 0..self.oversampling as usize {
            let a_l = up_l[j];
            let b_r = up_r[j];
            let (y_l, y_r);
            if self.v2 {
                y_l = self.v2_core(0, a_l);
                y_r = self.v2_core(1, b_r);
            } else {
                let (mut yl, mut yr) = (a_l, b_r);
                self.v1_core(&mut yl, &mut yr);
                y_l = yl;
                y_r = yr;
            }
            up_l[j] = m * y_l + (1.0 - m) * a_l;
            up_r[j] = m * y_r + (1.0 - m) * b_r;
        }
        if self.v2 {
            for j in 0..self.oversampling as usize {
                self.hb1.tick(&mut up_l[j], &mut up_r[j]);
            }
            if self.oversampling == 8 {
                for j in [0usize, 4] {
                    self.hb2.tick(&mut up_l[j], &mut up_r[j]);
                }
            }
        }
        let ig = 1.0 / self.drive;
        let mut o_l = ig * up_l[0];
        let mut o_r = ig * up_r[0];
        let (mut n_l, mut n_r) = (0.0f32, 0.0f32);
        if self.noise > 0.0 {
            self.noise_shelf[0].low_shelf((exp2_fast(3.21501279 * self.wl) * 280.0) as f64, self.fs, 18.0, 0.5);
            self.noise_shelf[1].low_shelf((exp2_fast(3.21501279 * self.wr) * 280.0) as f64, self.fs, 18.0, 0.5);
            self.seed_l = self.seed_l.wrapping_mul(0x0BB38435).wrapping_add(0x3619636B);
            self.seed_r = self.seed_r.wrapping_mul(0x0BB38435).wrapping_add(0x3619636B);
            n_l = self.noise_shelf[0].tick(0, self.seed_l as i32 as f32 * 4.65661287e-10) * self.noise;
            n_r = self.noise_shelf[1].tick(0, self.seed_r as i32 as f32 * 4.65661287e-10) * self.noise;
            o_l += n_l;
            o_r += n_r;
        }
        if self.gate {
            if o_l.abs() >= self.threshold
                || o_r.abs() >= self.threshold
                || (n_l + l).abs() >= self.threshold
                || (n_r + r).abs() >= self.threshold
            {
                self.hold_count = 440;
                self.hold_gain = 1.0;
            }
            if self.hold_count > 0 {
                self.hold_count -= 1;
            } else {
                self.hold_gain *= self.gate_release;
            }
            o_l *= self.hold_gain;
            o_r *= self.hold_gain;
        }
        if self.delay_on {
            self.delay.tick(&mut o_l, &mut o_r);
        }
        *left = o_l;
        *right = o_r;
    }
}

// =====================================================================================================================
// LYNX effect

/// The engine as a LYNX mixer effect: the 36 controls are the slot's parameters.
pub struct VintagePhaserEffect {
    engine: VintagePhaser,
}

impl VintagePhaserEffect {
    pub fn new() -> Self {
        Self { engine: VintagePhaser::new() }
    }
}

impl Default for VintagePhaserEffect {
    fn default() -> Self {
        Self::new()
    }
}

pub fn make() -> VintagePhaserEffect {
    VintagePhaserEffect::new()
}

impl Effect for VintagePhaserEffect {
    fn prepare(&mut self, sample_rate: f64) {
        self.engine.prepare(sample_rate);
    }

    fn reset(&mut self) {
        self.engine.reset();
    }

    fn set_song_position(&mut self, ticks: f64) {
        self.engine.set_song_position(ticks);
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, params: &EffectParams, bpm: f64) {
        for i in 0..PARAM_COUNT {
            if params[i] != self.engine.last[i] {
                self.engine.last[i] = params[i];
                self.engine.set(i, params[i], false);
            }
        }
        self.engine.block_start(self.engine.song_beats, bpm as f32);
        let n = n.min(left.len()).min(right.len());
        for i in 0..n {
            self.engine.tick(&mut left[i], &mut right[i]);
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

// =====================================================================================================================
// FL state

// DFM ranges of the front-end controls in VST index order (§3.2); unlisted = 0…1 (switches)
const FRONT_RANGES: [[i32; 2]; PARAM_COUNT] = [
    [125, 2048000], [125, 2048000], [0, 6000], [0, 1], [125, 2048000], [0, 1], [1, 245760], [0, 1], [0, 1],
    [0, 6000], [0, 6000], [0, 6000], [0, 1], [0, 1], [0, 6000], [0, 6000], [1, 768], [0, 1], [0, 6000],
    [3200, 204800], [2000, 204800], [0, 100], [0, 1], [0, 6000], [0, 1], [0, 6000], [5000, 650000],
    [2000, 80000], [2000, 80000], [25, 150000], [25, 150000], [0, 6000], [0, 6000], [0, 1], [5000, 650000], [0, 1],
];

/// FL's saved state (version + 36 raw ints [+ 1 byte]) → the engine's 36 normalised parameters
/// (core order: VST indices 22 and 23 swapped). `None` if not a Vintage Phaser state.
pub fn params_from_fl(d: &[u8]) -> Option<[f32; PARAM_COUNT]> {
    if d.len() < 4 {
        return None;
    }
    let version = i32::from_le_bytes([d[0], d[1], d[2], d[3]]);
    let mut raw = [0i32; PARAM_COUNT];
    if version == 1 {
        const ORDER: [usize; 32] = [
            0, 1, 2, 3, 4, 6, 8, 11, 7, 10, 21, 22, 23, 5, 12, 13, 14, 15, 16, 17, 18, 19, 20, 25, 26, 27, 28, 29,
            30, 31, 32, 9,
        ];
        if d.len() < 4 + 32 * 4 {
            return None;
        }
        for (i, &o) in ORDER.iter().enumerate() {
            let at = 4 + 4 * i;
            raw[o] = i32::from_le_bytes([d[at], d[at + 1], d[at + 2], d[at + 3]]);
        }
    } else if version == 2 || version == 3 {
        if d.len() < 4 + 36 * 4 {
            return None;
        }
        for i in 0..PARAM_COUNT {
            let at = 4 + 4 * i;
            raw[i] = i32::from_le_bytes([d[at], d[at + 1], d[at + 2], d[at + 3]]);
        }
        if version < 3 {
            // older presets load as engine V1, minimum drive, feedback not inverted
            raw[33] = 0;
            raw[34] = 0;
            raw[35] = 0;
        }
    } else {
        return None;
    }
    let mut params = [0.0f32; PARAM_COUNT];
    for i in 0..PARAM_COUNT {
        let [lo, hi] = FRONT_RANGES[i];
        let x = (((raw[i] - lo) as f64) / ((hi - lo) as f64)).clamp(0.0, 1.0);
        let core = if i == 22 { 23 } else if i == 23 { 22 } else { i };
        params[core] = x as f32;
    }
    Some(params)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params(defaults: bool) -> EffectParams {
        let mut p = [0.0f32; 192];
        if defaults {
            let e = VintagePhaser::new();
            p[..PARAM_COUNT].copy_from_slice(&e.p);
        }
        p
    }

    fn run(fx: &mut VintagePhaserEffect, p: &EffectParams, n: usize) -> (Vec<f32>, Vec<f32>) {
        let mut l = vec![0.0f32; n];
        let mut r = vec![0.0f32; n];
        for i in 0..n {
            l[i] = (0.5 * (i as f64 * 0.05).sin()) as f32;
            r[i] = (0.4 * (i as f64 * 0.07).cos()) as f32;
        }
        for s in (0..n).step_by(512) {
            let m = 512.min(n - s);
            fx.process(&mut l[s..s + m], &mut r[s..s + m], m, p, 120.0);
        }
        (l, r)
    }

    fn run_case(overrides: &[(usize, f32)], ticks: f64) -> (Vec<f32>, Vec<f32>) {
        let mut p = params(true);
        for &(i, v) in overrides {
            p[i] = v;
        }
        let mut fx = VintagePhaserEffect::new();
        fx.prepare(44100.0);
        fx.set_song_position(ticks);
        run(&mut fx, &p, 2048)
    }

    fn check(out: &(Vec<f32>, Vec<f32>), golden: &[(usize, f32, f32)]) {
        check_tol(out, golden, 0.0);
    }

    fn check_tol(out: &(Vec<f32>, Vec<f32>), golden: &[(usize, f32, f32)], tol: f32) {
        for &(i, gl, gr) in golden {
            assert!((out.0[i] - gl).abs() <= tol, "frame {i} L: {} vs {gl}", out.0[i]);
            assert!((out.1[i] - gr).abs() <= tol, "frame {i} R: {} vs {gr}", out.1[i]);
        }
    }

    // Reference: the C++ engine (VintagePhaser.cpp) on the constructor defaults with the same
    // overrides, input, song position and block size; the port matches it bit for bit here.
    #[test]
    fn engine_goldens() {
        check(
            &run_case(&[], 0.0),
            &[
                (100, 0.139433503, -0.288877785),
                (500, -0.445639223, 0.518548250),
                (1000, -0.429516971, -0.516932309),
                (1500, -0.396794945, 0.391319752),
                (2047, 0.106638886, 0.107730933),
            ],
        );
        // V1, manual LFO, feedback and the feedback high-pass
        check(
            &run_case(&[(33, 0.0), (3, 1.0), (4, 0.5), (2, 0.7), (28, 0.5)], 0.0),
            &[
                (100, 0.0894051194, -0.0427533612),
                (500, -0.0509655625, 0.0537268594),
                (1000, -0.0485452041, -0.0100496411),
                (1500, -0.0252412111, -0.0283688158),
                (2047, -0.068516992, -0.0713894963),
            ],
        );
        // noise, gate and the delay (stereo, LP/HP, feedback)
        check_tol(
            &run_case(
                &[(22, 0.4), (24, 1.0), (12, 1.0), (16, 0.4), (14, 0.5), (15, 0.3), (18, 0.5), (19, 0.6), (20, 0.4)],
                0.0,
            ),
            &[
                (100, 0.0935153365, -0.357072175),
                (500, -0.298652261, 0.640777290),
                (1000, -0.287919253, -0.638812900),
                (1500, -0.266033709, 0.483770609),
                (2047, 0.0714640394, 0.133217320),
            ],
            1e-6,
        );
        // HQ off: x4 oversampling
        check(
            &run_case(&[(5, 0.0), (2, 0.8)], 0.0),
            &[
                (100, 0.142712563, -0.282715172),
                (500, -0.324749261, 0.514728665),
                (1000, -0.375331074, -0.628229141),
                (1500, -0.357122540, 0.594571888),
                (2047, 0.143363491, 0.340141475),
            ],
        );
        // tempo-synced LFO (sine, tension, phase offset) at song position 2 beats
        check(
            &run_case(&[(7, 1.0), (6, 0.4), (10, 0.3), (11, 0.2), (9, 0.5), (8, 1.0)], 1920.0),
            &[
                (100, -0.0129562179, -0.203968525),
                (500, -0.155782938, 0.0915531442),
                (1000, -0.175018579, 0.0148511929),
                (1500, -0.181447387, -0.116478376),
                (2047, 0.0616799332, -0.211037651),
            ],
        );
    }

    #[test]
    fn deterministic_engines() {
        for v2 in [0.0f32, 1.0] {
            let mut p = params(true);
            p[33] = v2;
            p[23] = 0.5; // noise on
            p[12] = 1.0; // delay on
            p[16] = 0.4;
            let mut a = VintagePhaserEffect::new();
            a.prepare(44100.0);
            let mut b = VintagePhaserEffect::new();
            b.prepare(44100.0);
            let (al, ar) = run(&mut a, &p, 2048);
            let (bl, br) = run(&mut b, &p, 2048);
            assert_eq!(al, bl);
            assert_eq!(ar, br);
            assert!(al.iter().all(|v| v.is_finite()) && ar.iter().all(|v| v.is_finite()));
        }
    }

    #[test]
    fn fl_state_versions() {
        let mut v3 = vec![3u8, 0, 0, 0];
        for i in 0..36i32 {
            v3.extend_from_slice(&(i * 100).to_le_bytes());
        }
        let p = params_from_fl(&v3).unwrap();
        // VST index 22 (Mono) lands in core 23; VST 23 (Noise) in core 22
        assert_eq!(p[23], 1.0); // a switch: raw 2200 clamps to 1
        assert!((p[22] - 2300.0 / 6000.0).abs() < 1e-6);
        // version 2 clears Engine, Drive and Invert
        let mut v2 = vec![2u8, 0, 0, 0];
        for i in 0..36i32 {
            v2.extend_from_slice(&i.to_le_bytes());
        }
        let p2 = params_from_fl(&v2).unwrap();
        assert_eq!(p2[33], 0.0);
        assert_eq!(p2[34], 0.0);
        assert_eq!(p2[35], 0.0);
        // version 1 reads its index table; other versions are rejected
        let mut v1 = vec![1u8, 0, 0, 0];
        for i in 0..32i32 {
            v1.extend_from_slice(&i.to_le_bytes());
        }
        assert!(params_from_fl(&v1).is_some());
        assert!(params_from_fl(&[4, 0, 0, 0]).is_none());
        assert!(params_from_fl(&[3, 0, 0, 0]).is_none());
    }
}

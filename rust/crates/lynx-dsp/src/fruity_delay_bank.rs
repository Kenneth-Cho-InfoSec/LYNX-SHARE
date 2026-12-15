//! Port of `src/core/FruityDelayBank.{h,cpp}`: FL Studio's Fruity Delay Bank as an exact LYNX
//! mixer effect (docs/analise/REA_rodada56.md; clean-room).
//!
//! Eight delay banks. Each bank: input pan/volume matrix, an optional send from the previous
//! bank, a biquad cascade ("filter 1") before or after the delay, a tempo-synced or free delay
//! line with a stereo time offset, a feedback path (biquad cascade "filter 2", feedback pan /
//! level / stereo matrix, normal / swapped / ping-pong routing), a stepped raised-cosine gain
//! pattern, and an output pan/volume matrix. Global dry, output, input and feedback levels, a
//! bank solo and an optional 2x oversampling. Bit-exactness with FL's plugin needs every float
//! operation in the plugin's order and precision (no contraction); the pan law's x87 extended
//! precision runs in `f64` here (crate convention for x87 paths, cf. `love_philter`).
//!
//! The LYNX slot keeps FL's saved state bytes; the four global controls are also slot parameters
//! (raw / 128). The wrapper (`DelayBankEffect`) is built from the state bytes (`make` in C++);
//! `accept_state` replaces `StateHandoff` with a directly stored pending control array (this
//! crate's `Effect::accept_state` is called on the processing thread).

use std::any::Any;

use crate::effects::{Effect, EffectParams};

pub const BANKS: usize = 8;
pub const STATE_CONTROLS: usize = 133; // 0..3 globals, 4 + 16*b + k bank controls (131 automatable), 131 solo, 132 oversampling
pub const AUTOMATABLE: usize = 131;
pub const GLOBAL_CONTROLS: usize = 4; // dry, output, input, feedback master (0..128)

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BankOptions {
    pub filter_type: [i32; 2],  // filter 1 (input) and filter 2 (feedback): type 0..7
    pub filter_order: [i32; 2], // extra sections
    pub filter_after: bool,     // filter 1 after the delay
    pub mode: i32,              // 0 no delay, 1 normal, 2 swapped outputs, 3 ping-pong feedback
    pub steps: i32,
    pub amount: i32, // gain pattern: steps per delay time (0 = off), shape -128..128
    pub enabled: bool,
    pub tap_before_feedback: bool,
    pub sync: bool,
}

#[derive(Clone, Debug)]
pub struct State {
    pub version: i32,
    pub p: [i32; STATE_CONTROLS],
    pub bank: [BankOptions; BANKS],
}

impl Default for State {
    fn default() -> Self {
        Self { version: 16, p: [0; STATE_CONTROLS], bank: [BankOptions::default(); BANKS] }
    }
}

const CTL_MIN: [i32; 20] = [0, 0, 0, 0, -128, -160, 0, 0, 0, -128, -128, -128, 0, -512, 0, 0, 0, -128, -160, -160];
const CTL_MAX: [i32; 20] = [128, 128, 128, 128, 128, 160, 65536, 65536, 256, 128, 128, 128, 7680, 512, 65536, 65536, 256, 128, 160, 160];

fn sub_of(index: i32) -> i32 {
    if index < 4 {
        index
    } else {
        index - 16 * ((index - 4) >> 4)
    }
}

// cvtsd2si: round to nearest, ties to even
fn round_even(x: f64) -> i32 {
    x.round_ties_even() as i32
}

const FLUSH_LEVEL: f32 = 5.9604644775390625e-08; // 2^-24
const K128: f32 = 0.0078125;

// FL's volume law: 1 at the unit position, else (11^x - 1)/10 (x = raw/128, ln 11 held as a float)
fn volume_law(x: f32) -> f32 {
    if x == 1.0 {
        return 1.0;
    }
    ((((x * 2.39789534f32) as f64).exp() - 1.0) * (0.1f32 as f64)) as f32
}

fn volume(raw: i32) -> f32 {
    volume_law(raw as f32 * K128)
}

// signed controls: the law on |x| with the sign of x
fn signed_volume(raw: i32) -> f32 {
    let x = raw as f32 * K128;
    let mag = (x as f64).abs() as f32;
    let sign = if x == 0.0 { 0.0 } else if x.is_sign_negative() { -1.0 } else { 1.0 };
    volume_law(mag) * sign
}

// ---- 2x2 gain matrices: c = {LL, RR, RL, LR}: outL = L*c0 + R*c2, outR = R*c1 + L*c3 -------------

// sin/cos pan law (x87 in the plugin): L = cos((1 + pan)*pi/4)*v*sqrt(2), R = sin(...)*v*sqrt(2).
fn pan_law(pan: f32, vol: f32) -> (f32, f32) {
    let v = vol * 1.41421354f32;
    let t = (1.0f64 + pan as f64) * 0.78539816339744828f64;
    ((crate::delphi_math::cos(t) * v as f64) as f32, (crate::delphi_math::sin(t) * v as f64) as f32)
}

// input / output stage: pan then the cross-feed that keeps the panned-away channel
fn io_matrix(c: &mut [f32; 4], pan: f32, vol: f32) {
    if pan.to_bits() == 0 {
        c[0] = vol;
        c[1] = vol;
        c[2] = 0.0;
        c[3] = 0.0;
        return;
    }
    if vol == 0.0 {
        *c = [0.0; 4];
        return;
    }
    let (l0, r0) = pan_law(pan, vol);
    c[0] = l0;
    c[1] = r0;
    let (mut x0, mut x1) = (0.0f32, 0.0f32);
    if pan > 0.0 {
        x1 = 1.0 - c[0] / vol;
    } else {
        x0 = 1.0 - c[1] / vol;
    }
    x0 *= 0.5;
    c[2] = c[0] * x0;
    c[0] *= 1.0 - x0;
    x1 *= 0.5;
    c[3] = c[1] * x1;
    c[1] *= 1.0 - x1;
}

// feedback stage: the same with a "cross" amount b (b > 0: 0.25*(5^b - 1))
fn feedback_matrix(c: &mut [f32; 4], pan: f32, vol: f32, b_in: f32) {
    if (pan.to_bits() | b_in.to_bits()) == 0 {
        c[0] = vol;
        c[1] = vol;
        c[2] = 0.0;
        c[3] = 0.0;
        return;
    }
    if vol == 0.0 {
        *c = [0.0; 4];
        return;
    }
    let (l0, r0) = pan_law(pan, vol);
    c[0] = l0;
    c[1] = r0;
    let (mut x0, mut x1) = (0.0f32, 0.0f32);
    let mut b = b_in;
    if pan != 0.0 {
        if pan > 0.0 {
            x1 = 1.0 - c[0] / vol;
        } else {
            x0 = 1.0 - c[1] / vol;
        }
    }
    if b != 0.0 {
        if b > 0.0 {
            // the plugin's run-time Ln(5): one ulp above libm log(5)
            let ln5 = f64::from_bits(5.0f64.ln().to_bits() + 1);
            b = (((b as f64) * ln5).exp() - 1.0) as f32 * 0.25;
        }
        x0 += b;
        x1 += b;
        if x0 > 1.0 {
            x0 = 1.0;
        }
        if x1 > 1.0 {
            x1 = 1.0;
        }
    }
    x0 *= 0.5;
    c[2] = c[0] * x0;
    c[0] *= 1.0 - x0;
    x1 *= 0.5;
    c[3] = c[1] * x1;
    c[1] *= 1.0 - x1;
}

// FL's linear gain ramp toward a target over n samples, the step limited to `maxStep` per sample
fn ramp(cur: &mut f32, target: f32, max_step: f32, n: i32, start: &mut f32, inc: &mut f32) {
    *start = *cur;
    let mut i = target - *start;
    if i.to_bits() == 0 {
        *inc = i;
        return;
    }
    *cur = target;
    i /= n as f32;
    if i.abs() > max_step {
        i = max_step.copysign(i);
        *cur = *start + i * n as f32;
        if (*cur).to_bits() & 0x7fff_ffff < 0x3380_0000 {
            *cur = 0.0;
            i = -*start / n as f32;
        }
    }
    *inc = i;
}

#[derive(Clone, Copy, Default)]
struct Ramp4 {
    start: [f32; 4],
    inc: [f32; 4],
}

impl Ramp4 {
    fn moving(&self) -> bool {
        (self.inc[0].to_bits() | self.inc[1].to_bits() | self.inc[2].to_bits() | self.inc[3].to_bits()) != 0
    }
}

fn ramp4(cur: &mut [f32; 4], target: &[f32; 4], max_step: f32, n: i32, r: &mut Ramp4) {
    for k in 0..4 {
        ramp(&mut cur[k], target[k], max_step, n, &mut r.start[k], &mut r.inc[k]);
    }
}

// dst = M*src (interleaved frames), the coefficients stepping by inc after every frame
fn apply_matrix(src: &[f32], dst: &mut [f32], n: usize, r: &Ramp4, add: bool) {
    let (mut c0, mut c1, mut c2, mut c3) = (r.start[0], r.start[1], r.start[2], r.start[3]);
    let moving = r.moving();
    if !moving && add && ((c2.to_bits() | c3.to_bits()) == 0) && ((c0.to_bits() | c1.to_bits()) == 0) {
        return;
    }
    for i in 0..n {
        let (l, rr) = (src[2 * i], src[2 * i + 1]);
        let (a, b, e, f) = (l * c0, rr * c1, rr * c2, l * c3);
        let (ol, orr) = (a + e, b + f);
        if add {
            dst[2 * i] = ol + dst[2 * i];
            dst[2 * i + 1] = orr + dst[2 * i + 1];
        } else {
            dst[2 * i] = ol;
            dst[2 * i + 1] = orr;
        }
        if moving {
            c0 += r.inc[0];
            c1 += r.inc[1];
            c2 += r.inc[2];
            c3 += r.inc[3];
        }
    }
}

// in-place variant (src == dst): each frame is read before it is stored
fn apply_matrix_in_place(buf: &mut [f32], n: usize, r: &Ramp4) {
    let (mut c0, mut c1, mut c2, mut c3) = (r.start[0], r.start[1], r.start[2], r.start[3]);
    let moving = r.moving();
    for i in 0..n {
        let (l, rr) = (buf[2 * i], buf[2 * i + 1]);
        let (a, b, e, f) = (l * c0, rr * c1, rr * c2, l * c3);
        buf[2 * i] = a + e;
        buf[2 * i + 1] = b + f;
        if moving {
            c0 += r.inc[0];
            c1 += r.inc[1];
            c2 += r.inc[2];
            c3 += r.inc[3];
        }
    }
}

// ---- biquad cascades --------------------------------------------------------------------------------------------

#[derive(Clone, Default)]
struct Section {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    x1: [f64; 2],
    x2: [f64; 2],
    y1: [f64; 2],
    y2: [f64; 2],
}

#[derive(Clone)]
struct Filter {
    type_: i32, // state type 0..7 (0 = off)
    order: i32, // extra sections
    kernel: i32,
    f168: f32,
    f16c: f32,
    sec: Vec<Section>,
}

impl Default for Filter {
    fn default() -> Self {
        Self { type_: 0, order: 0, kernel: 0, f168: 1.0, f16c: 1.0, sec: Vec::new() }
    }
}

impl Filter {
    fn run(&mut self, buf: &mut [f32], n: usize) {
        for si in 0..self.sec.len() {
            for c in 0..2 {
                let (mut x1, mut x2, mut y1, mut y2) = {
                    let s = &self.sec[si];
                    (s.x1[c], s.x2[c], s.y1[c], s.y2[c])
                };
                let (b0, b1, b2, a1, a2) = {
                    let s = &self.sec[si];
                    (s.b0, s.b1, s.b2, s.a1, s.a2)
                };
                for i in 0..n {
                    let mut acc = x1 * b1;
                    acc -= y2 * a2;
                    acc += x2 * b2;
                    acc -= y1 * a1;
                    let x = buf[2 * i + c] as f64;
                    let y = x * b0 + acc;
                    buf[2 * i + c] = y as f32;
                    x2 = x1;
                    x1 = x;
                    y2 = y1;
                    y1 = y;
                }
                let flush = |v: f64| if v.abs() < FLUSH_LEVEL as f64 { 0.0 } else { v };
                let s = &mut self.sec[si];
                s.x1[c] = flush(x1);
                s.x2[c] = flush(x2);
                s.y1[c] = flush(y1);
                s.y2[c] = flush(y2);
            }
        }
    }

    fn clear(&mut self) {
        for s in self.sec.iter_mut() {
            for c in 0..2 {
                s.x1[c] = 0.0;
                s.x2[c] = 0.0;
                s.y1[c] = 0.0;
                s.y2[c] = 0.0;
            }
        }
        self.f168 = (self.order + 1) as f32;
        self.f16c = (1.0f64 / (self.order + 1) as f64) as f32;
        if self.kernel == 3 {
            self.f168 = 1.0 / self.f168;
        }
    }
}

const KERNEL_OF_TYPE: [i32; 8] = [0, 1, 2, 3, 4, 6, 7, 8];

// One section's coefficients (cookbook forms; g = gain, a = the alpha term, s/c = sin/cos)
fn design_section(q: &mut Section, kernel: i32, g: f64, a: f64, s: f64, c: f64) {
    if (1..=5).contains(&kernel) {
        let d = 1.0 / (a + 1.0);
        q.a1 = d * c * -2.0;
        q.a2 = d * (1.0 - a);
        match kernel {
            1 => {
                q.b1 = d * (1.0 - c);
                q.b0 = q.b1 * (0.5f32 as f64);
                q.b2 = q.b0;
            }
            2 => {
                q.b1 = 0.0;
                q.b0 = d * a;
                q.b2 = d * -a;
            }
            3 => {
                q.b1 = q.a1;
                q.b0 = d;
                q.b2 = d;
            }
            4 => {
                q.b1 = d * -(c + 1.0);
                q.b0 = -q.b1 * (0.5f32 as f64);
                q.b2 = q.b0;
            }
            _ => {
                q.b1 = q.a1;
                q.b0 = 1.0;
                q.b2 = q.a2;
            }
        }
        return;
    }
    if kernel == 6 {
        let t = (g - 1.0) * c;
        let e = a * s;
        let d = 1.0 / (g + 1.0 + t + e);
        q.a1 = d * ((g - 1.0) + (g + 1.0) * c) * -2.0;
        q.a2 = d * ((g + 1.0 + t) - e);
        q.b1 = d * ((g * 2.0) * ((g - 1.0) - (g + 1.0) * c));
        q.b0 = d * (g * (((g + 1.0) - t) + e));
        q.b2 = d * (g * (((g + 1.0) - t) - e));
    } else if kernel == 7 {
        let d = 1.0 / (a / g + 1.0);
        q.a1 = d * c * -2.0;
        q.a2 = d * (1.0 - a / g);
        q.b1 = q.a1;
        q.b0 = d * (a * g + 1.0);
        q.b2 = d * (1.0 - a * g);
    } else if kernel == 8 {
        let t = (g - 1.0) * c;
        let e = a * s;
        let d = 1.0 / (((g + 1.0) - t) + e);
        q.a1 = d * ((g - 1.0) - (g + 1.0) * c) * 2.0;
        q.a2 = d * (((g + 1.0) - t) - e);
        q.b1 = d * ((g * -2.0) * ((g - 1.0) + (g + 1.0) * c));
        q.b0 = d * (g * (((g + 1.0) + t) + e));
        q.b2 = d * (g * (((g + 1.0) + t) - e));
    }
}

// Delphi's Power for the positive bases used here
fn power(base: f64, e: f64) -> f64 {
    (e * base.ln()).exp()
}

// FL's control -> filter design (frequency, resonance / bandwidth / slope, gain)
fn design_filter(f: &mut Filter, cutoff_raw: i32, res_raw: i32, gain_raw: i32, rate_ratio: f64) {
    f.kernel = if (0..8).contains(&f.type_) { KERNEL_OF_TYPE[f.type_ as usize] } else { 0 };
    f.sec.resize((f.order + 1) as usize, Section::default());
    if f.kernel == 0 {
        return;
    }
    let cut = cutoff_raw as f64 * 1.52587890625e-05;
    let mut res = res_raw as f64 * 1.52587890625e-05;
    let w0 = rate_ratio * 6.283185307179586;
    let freq = |scale: f64, top: f64| -> f64 {
        if !(cut > 0.0) {
            return 0.0;
        }
        let v = ((((cut as f32) as f64) * 1501.0f64.ln()).exp() - 1.0) as f32 as f64 * scale;
        if v > top { top } else { v }
    };
    let omega = |fr: f64, add: f64| -> f64 {
        let w = (fr + add) * w0;
        if w > 2.849517146113191 {
            2.849517146113191
        } else if w < 0.0 {
            0.0
        } else {
            w
        }
    };
    let law = |x: f64, ln_base: f64, scale: f64, add: f64| -> f64 {
        ((((x as f32) as f64) * ln_base).exp() - 1.0) as f32 as f64 * scale + add
    };
    let n = f.order;
    match f.kernel {
        1 | 4 => {
            let fr = if f.kernel == 1 { freq(0.0006646666442975402, 1e300) } else { freq(0.00039993334212340415, 0.6001) };
            let mut q = if res <= 0.0 {
                0.1
            } else if res >= 1.0 {
                50.0
            } else {
                law(res, 2001.0f64.ln(), 0.024950001388788223, 0.1)
            };
            if n > 0 {
                q = power(q, f.f16c as f64);
            }
            let k = 0.5 / q;
            let w = omega(fr, if f.kernel == 1 { 0.003 } else { 0.0001 });
            let (s, c) = (w.sin(), w.cos());
            for q2 in f.sec.iter_mut() {
                let kernel = f.kernel;
                design_section(q2, kernel, 0.0, s * k, s, c);
            }
        }
        2 | 3 => {
            let fr = freq(0.00039993334212340415, 1.0001);
            let bw = if res <= 0.0 {
                0.01
            } else if res >= 1.0 {
                12.0
            } else {
                law(res, 101.0f64.ln(), 0.11989999562501907, 0.01)
            };
            let w = omega(fr, 0.0001);
            let (s, c) = (w.sin(), w.cos());
            // the plugin's run-time Sinh behaves as (e^x - e^-x)/2
            let x = (bw * f.f168 as f64 * w) / s;
            let a = s * ((x.exp() - (-x).exp()) * 0.5);
            for q2 in f.sec.iter_mut() {
                let kernel = f.kernel;
                design_section(q2, kernel, 0.0, a, s, c);
            }
        }
        7 => {
            let fr = freq(0.00039993334212340415, 1.0001);
            res = 1.0 - res;
            let q = if res <= 0.0 {
                0.1
            } else if res >= 1.0 {
                100.0
            } else {
                law(res, 2001.0f64.ln(), 0.049949999898672104, 0.1)
            };
            let mut g = law((gain_raw as f32 * K128) as f64, 1.1111111640930176f64.ln(), 8.1, 0.1);
            if n > 0 {
                g = power(g, f.f16c as f64);
            }
            let w = omega(fr, 0.0001);
            let (s, c) = (w.sin(), w.cos());
            for q2 in f.sec.iter_mut() {
                design_section(q2, 7, g, s / (q * 2.0), s, c);
            }
        }
        6 | 8 => {
            let fr = freq(0.00039993334212340415, 1.0001);
            res = 1.0 - res;
            let slope = if res <= 0.0 {
                0.1
            } else if res >= 1.0 {
                1.0
            } else {
                law(res, 3.0f64.ln(), 0.44999998807907104, 0.1)
            };
            let mut g = law((gain_raw as f32 * K128) as f64, 1.1111111640930176f64.ln(), 8.1, 0.1);
            if n > 0 {
                g = power(g, f.f16c as f64);
            }
            let a = g.sqrt() * ((g + 1.0 / g) * (1.0 / slope - 1.0) + 2.0).sqrt();
            let w = omega(fr, 0.0001);
            let (s, c) = (w.sin(), w.cos());
            for q2 in f.sec.iter_mut() {
                let kernel = f.kernel;
                design_section(q2, kernel, g, a, s, c);
            }
        }
        _ => {}
    }
}

// ---- the half-band polyphase all-pass resampler of the oversampling option --------------------------------------

const HALF_BAND: [f64; 6] =
    [0.14737711360104661, 0.039151597734460045, 0.48246854276970014, 0.30264684832849342, 0.88300502576937312, 0.6746159185469639];

#[derive(Clone, Default)]
struct HalfBandStage {
    s: [[f64; 2]; 12], // all-pass outputs 0..5, then their inputs 6..11 (per channel)
}

impl HalfBandStage {
    // one all-pass step: y = (x - y_prev)*c + x_prev (returns (new y, new x_prev))
    fn ap(x: f64, y: f64, x_prev: f64, c: f64) -> (f64, f64) {
        let old = x_prev;
        let ny = (x - y) * c + old;
        (ny, x)
    }

    fn step(&mut self, c: usize, x: f64, yo: usize, xo: usize, coef: f64) -> f64 {
        let (ny, nx) = Self::ap(x, self.s[yo][c], self.s[xo][c], coef);
        self.s[yo][c] = ny;
        self.s[xo][c] = nx;
        ny
    }

    fn up(&mut self, src: &[f32], dst: &mut [f32], n: usize) {
        for i in 0..n {
            for c in 0..2 {
                let x = src[2 * i + c] as f64;
                let a1 = self.step(c, x, 0, 6, HALF_BAND[0]);
                let b1 = self.step(c, x, 3, 9, HALF_BAND[1]);
                let a2 = self.step(c, a1, 1, 7, HALF_BAND[2]);
                let b2 = self.step(c, b1, 4, 10, HALF_BAND[3]);
                let a3 = self.step(c, a2, 2, 8, HALF_BAND[4]);
                let b3 = self.step(c, b2, 5, 11, HALF_BAND[5]);
                dst[4 * i + 2 + c] = a3 as f32;
                dst[4 * i + c] = b3 as f32;
            }
        }
        self.flush();
    }

    fn down(&mut self, src: &[f32], dst: &mut [f32], n: usize) {
        for i in 0..n {
            for c in 0..2 {
                let a1 = self.step(c, src[4 * i + c] as f64, 0, 6, HALF_BAND[0]);
                let b1 = self.step(c, src[4 * i + 2 + c] as f64, 3, 9, HALF_BAND[1]);
                let a2 = self.step(c, a1, 1, 7, HALF_BAND[2]);
                let b2 = self.step(c, b1, 4, 10, HALF_BAND[3]);
                let a3 = self.step(c, a2, 2, 8, HALF_BAND[4]);
                let b3 = self.step(c, b2, 5, 11, HALF_BAND[5]);
                dst[2 * i + c] = ((b3 + a3) * 0.5) as f32;
            }
        }
        self.flush();
    }

    fn flush(&mut self) {
        // the plugin clears the six all-pass outputs below 2^-24 after every block
        for k in 0..6 {
            for c in 0..2 {
                if self.s[k][c].abs() < FLUSH_LEVEL as f64 {
                    self.s[k][c] = 0.0;
                }
            }
        }
    }
}

// ---- gain pattern: one raised-cosine bump per step, shaped by the amount ---------------------------------------

fn pattern_table(len: i32, amount: f32) -> Vec<f32> {
    let mut t = vec![0.0f32; len.max(0) as usize];
    let m = len - 1;
    let h = m / 2;
    let h2 = m - h;
    let s1 = (K_PI_F64 / h as f64) as f32;
    let s2 = (K_PI_F64 / h2 as f64) as f32;
    let mut e = ((amount.abs() as f64 * 10001.0f64.ln()).exp() - 1.0) as f32;
    let sign = if amount.to_bits() << 1 == 0 { 0.0 } else if amount.is_sign_negative() { -1.0 } else { 1.0 };
    e *= sign;
    let (mut inv, mut ln_e) = (0.0f32, 0.0f32);
    if e != 0.0 {
        inv = (1.0 / (e as f64).abs()) as f32;
        ln_e = ((e as f64).abs() + 1.0).ln() as f32;
    }
    for i in 0..=m {
        let x: f32 = if i < h {
            s1 * i as f32
        } else {
            ((((s2 * (i - h) as f32) as f64)) + K_PI_F64) as f32
        };
        let mut v = 0.5f64 - (x as f64).cos() * 0.5;
        if e.to_bits() != 0 {
            if !e.is_sign_negative() {
                v = 1.0 - (((1.0 - v) * ln_e as f64).exp() - 1.0) * inv as f64;
            } else {
                v = ((v * ln_e as f64).exp() - 1.0) * inv as f64;
            }
        }
        t[i as usize] = v as f32;
    }
    t
}

const K_PI_F64: f64 = 3.141592653589793;

// =====================================================================================================================

/// A new FL instance.
pub fn default_state() -> State {
    let mut s = State::default();
    s.p.fill(0);
    s.p[0] = 128;
    s.p[1] = 128;
    s.p[2] = 128;
    s.p[3] = 128;
    for b in 0..BANKS {
        let o = 16 * b;
        const VALS: [i32; 16] = [0, 128, 33145, 17500, 0, 0, 64, 0, 1440, 0, 33145, 17500, 0, 0, 128, 0];
        for (k, &v) in VALS.iter().enumerate() {
            if o + 4 + k < STATE_CONTROLS {
                s.p[o + 4 + k] = v;
            }
        }
        s.bank[b] = BankOptions::default();
    }
    s.p[131] = -1;
    s.p[132] = 0;
    s.bank[0].enabled = true;
    s
}

fn i32_at(d: &[u8], o: usize) -> i32 {
    i32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]])
}

/// FL's saved state (0xD5): u32 version (15 or 16), 133 x i32 controls, then 32 option bytes per bank.
pub fn parse(d: &[u8]) -> Option<State> {
    if d.len() < 4 + 4 * STATE_CONTROLS + 32 * BANKS {
        return None;
    }
    let mut s = State::default();
    s.version = i32_at(d, 0);
    if s.version < 15 || s.version > 16 {
        return None;
    }
    for i in 0..STATE_CONTROLS {
        s.p[i] = i32_at(d, 4 + 4 * i);
    }
    for b in 0..BANKS {
        let o = 4 + 4 * STATE_CONTROLS + 32 * b;
        let k = &mut s.bank[b];
        k.filter_type[0] = i32_at(d, o);
        k.filter_order[0] = i32_at(d, o + 4);
        k.filter_type[1] = i32_at(d, o + 8);
        k.filter_order[1] = i32_at(d, o + 12);
        k.filter_after = d[o + 16] != 0;
        k.mode = i32_at(d, o + 17) as i32;
        k.steps = i32_at(d, o + 21);
        k.amount = i32_at(d, o + 25);
        k.enabled = d[o + 29] != 0;
        k.tap_before_feedback = d[o + 30] != 0;
        k.sync = d[o + 31] != 0;
        for f in 0..2 {
            if !(0..=7).contains(&k.filter_type[f]) {
                k.filter_type[f] = 0;
            }
            k.filter_order[f] = k.filter_order[f].clamp(0, 2); // the plugin has room for three sections
        }
        k.mode = k.mode.clamp(0, 3);
        if s.version < 16 {
            // version 15 times were in units of 1/384 s (or 1/192 beat)
            s.p[16 * b + 12] *= 10;
        }
    }
    s.p[132] = s.p[132].clamp(0, 2);
    s.version = 16;
    Some(s)
}

/// Version 16 layout.
pub fn serialise(s: &State) -> Vec<u8> {
    let mut d = vec![0u8; 4 + 4 * STATE_CONTROLS + 32 * BANKS];
    let put = |d: &mut [u8], o: usize, v: i32| {
        d[o..o + 4].copy_from_slice(&v.to_le_bytes());
    };
    put(&mut d, 0, 16);
    for i in 0..STATE_CONTROLS {
        put(&mut d, 4 + 4 * i, s.p[i]);
    }
    for b in 0..BANKS {
        let o = 4 + 4 * STATE_CONTROLS + 32 * b;
        let k = &s.bank[b];
        put(&mut d, o, k.filter_type[0]);
        put(&mut d, o + 4, k.filter_order[0]);
        put(&mut d, o + 8, k.filter_type[1]);
        put(&mut d, o + 12, k.filter_order[1]);
        d[o + 16] = k.filter_after as u8;
        put(&mut d, o + 17, k.mode);
        put(&mut d, o + 21, k.steps);
        put(&mut d, o + 25, k.amount);
        d[o + 29] = k.enabled as u8;
        d[o + 30] = k.tap_before_feedback as u8;
        d[o + 31] = k.sync as u8;
    }
    d
}

pub fn control_name(index: i32) -> &'static str {
    const NAMES: [&str; 20] = [
        "Dry", "Output", "Input", "Feedback", "Input pan", "Input volume", "Filter 1 cutoff", "Filter 1 resonance",
        "Filter 1 gain", "Feedback pan", "Feedback level", "Feedback cross", "Time", "Stereo offset", "Filter 2 cutoff",
        "Filter 2 resonance", "Filter 2 gain", "Output pan", "Output volume", "Send to next",
    ];
    if (0..AUTOMATABLE as i32).contains(&index) {
        NAMES[sub_of(index) as usize]
    } else {
        ""
    }
}

pub fn control_min(index: i32) -> i32 {
    if (0..AUTOMATABLE as i32).contains(&index) {
        CTL_MIN[sub_of(index) as usize]
    } else {
        0
    }
}

pub fn control_max(index: i32) -> i32 {
    if (0..AUTOMATABLE as i32).contains(&index) {
        CTL_MAX[sub_of(index) as usize]
    } else {
        0
    }
}

// =====================================================================================================================

struct BankRt {
    opt: BankOptions,
    // control values
    in_pan: f32,
    in_vol_base: f32,
    out_pan: f32,
    out_vol_base: f32,
    fb_pan: f32,
    fb_level: f32,
    fb_cross: f32,
    send: f32,
    offset_ms: f32,
    // gain matrices: input / output (computed when dirty), feedback (every block)
    in_target: [f32; 4],
    in_cur: [f32; 4],
    out_target: [f32; 4],
    out_cur: [f32; 4],
    fb_target: [f32; 4],
    fb_cur: [f32; 4],
    in_dirty: bool,
    out_dirty: bool,
    filter: [Filter; 2],
    filter_slot: i32, // filter 1: -1 off, 0 before the delay, 1 after
    // delay line (interleaved frames)
    line: Vec<f32>,
    line_frames: i32,
    read_pos: i32,
    write_pos: i32,
    off_l: i32,
    off_r: i32,
    has_line: bool,
    time: f32,
    // pattern
    table: Vec<f32>,
    period: f64,
    pos: f64,
}

impl Default for BankRt {
    fn default() -> Self {
        Self {
            opt: BankOptions::default(),
            in_pan: 0.0,
            in_vol_base: 0.0,
            out_pan: 0.0,
            out_vol_base: 0.0,
            fb_pan: 0.0,
            fb_level: 0.0,
            fb_cross: 0.0,
            send: 0.0,
            offset_ms: 0.0,
            in_target: [0.0; 4],
            in_cur: [0.0; 4],
            out_target: [0.0; 4],
            out_cur: [0.0; 4],
            fb_target: [0.0; 4],
            fb_cur: [0.0; 4],
            in_dirty: true,
            out_dirty: true,
            filter: Default::default(),
            filter_slot: -1,
            line: Vec::new(),
            line_frames: 0,
            read_pos: 0,
            write_pos: 0,
            off_l: 0,
            off_r: 0,
            has_line: false,
            time: 0.0,
            table: Vec::new(),
            period: 0.0,
            pos: 0.0,
        }
    }
}

struct Impl {
    st: State,
    rate: f64,
    levels: i32,
    max_block: i32,
    rate_os: i32,
    rate_ratio: f64,
    max_step: f32,
    tempo: f32,
    dry: f32,
    out_master: f32,
    in_master: f32,
    fb_master: f32,
    bank: [BankRt; BANKS],
    up_stages: Vec<HalfBandStage>,
    down_stages: Vec<HalfBandStage>,
    buf: [Vec<f32>; 4],
    io_buf: Vec<f32>,
}

impl Default for Impl {
    fn default() -> Self {
        Self {
            st: State::default(),
            rate: 44100.0,
            levels: 0,
            max_block: 512,
            rate_os: 44100,
            rate_ratio: 1.0,
            max_step: 0.001,
            tempo: 140.0,
            dry: 1.0,
            out_master: 1.0,
            in_master: 1.0,
            fb_master: 1.0,
            bank: Default::default(),
            up_stages: Vec::new(),
            down_stages: Vec::new(),
            buf: Default::default(),
            io_buf: Vec::new(),
        }
    }
}

impl Impl {
    fn p(&self, b: usize, k: usize) -> i32 {
        let i = 16 * b + k;
        if i < STATE_CONTROLS {
            self.st.p[i]
        } else {
            0
        }
    }

    fn apply_control(&mut self, index: i32) {
        let v = self.st.p[index as usize];
        if index < 4 {
            if index == 0 {
                self.dry = volume(v);
            } else if index == 1 {
                self.out_master = volume(v);
                for k in self.bank.iter_mut() {
                    k.out_dirty = true;
                }
            } else if index == 2 {
                self.in_master = volume(v);
                for k in self.bank.iter_mut() {
                    k.in_dirty = true;
                }
            } else {
                self.fb_master = v as f32 * K128;
            }
            return;
        }
        let b = ((index - 4) >> 4) as usize;
        let k = index - 16 * b as i32;
        match k {
            4 => {
                let bk = &mut self.bank[b];
                bk.in_pan = v as f32 * K128;
                bk.in_dirty = true;
            }
            5 => {
                let bk = &mut self.bank[b];
                bk.in_vol_base = signed_volume(v);
                bk.in_dirty = true;
            }
            6 | 7 | 8 => self.set_up_filter(b, 0),
            9 => {
                self.bank[b].fb_pan = v as f32 * K128;
            }
            10 | 11 => {
                let (fb_level, fb_cross) = {
                    let l = self.p(b, 10) as f32 * K128;
                    let c = self.p(b, 11) as f32 * K128;
                    (l, c)
                };
                let bk = &mut self.bank[b];
                bk.fb_level = fb_level;
                bk.fb_cross = fb_cross;
                if bk.fb_cross < 0.0 {
                    bk.fb_level *= bk.fb_cross * 0.5 + 1.0;
                }
            }
            12 => {
                self.set_up_time(b);
                self.set_up_pattern(b);
            }
            13 => {
                let off = (((((v as f64).abs() * 0.001953125) as f32) as f64 * 1001.0f64.ln()).exp() - 1.0) as f32 as f64 * 50.0;
                self.bank[b].offset_ms = off as f32;
                self.set_up_time(b);
            }
            14 | 15 | 16 => self.set_up_filter(b, 1),
            17 => {
                let bk = &mut self.bank[b];
                bk.out_pan = v as f32 * K128;
                bk.out_dirty = true;
            }
            18 => {
                let solo = self.st.p[131];
                let bk = &mut self.bank[b];
                bk.out_vol_base = if solo < 0 || solo as usize == b { signed_volume(v) } else { 0.0 };
                bk.out_dirty = true;
            }
            19 => {
                self.bank[b].send = signed_volume(v);
            }
            _ => {}
        }
    }

    fn set_up_time(&mut self, b: usize) {
        let (off_l, time0) = {
            let bk = &self.bank[b];
            (round_even((bk.offset_ms * self.rate_os as f32 / 100000.0f32) as f64), (self.p(b, 12) as i64 * self.rate_os as i64) as f32)
        };
        let bk = &mut self.bank[b];
        bk.off_l = off_l;
        bk.time = time0;
        if bk.opt.sync {
            let tempo = self.tempo;
            bk.time = ((bk.time as f64) * 0.03125 / tempo as f64) as f32;
        } else {
            bk.time /= 3840.0;
        }
        let delay = round_even(bk.time as f64);
        if !bk.opt.enabled || bk.opt.mode == 0 {
            bk.has_line = false;
            bk.line.clear();
            bk.line_frames = 0;
            bk.off_r = 0;
            return;
        }
        bk.has_line = true;
        let frames = (self.max_block << self.levels) + bk.off_l + delay.max(1);
        if frames != bk.line_frames {
            bk.line_frames = frames;
            bk.line.resize(2 * frames as usize, 0.0);
            bk.read_pos = 0;
            bk.write_pos = delay.max(1);
        }
        bk.off_r = 0;
        if self.p(b, 13) > 0 {
            let bk = &mut self.bank[b];
            std::mem::swap(&mut bk.off_l, &mut bk.off_r);
        }
    }

    fn set_up_pattern(&mut self, b: usize) {
        let bk = &mut self.bank[b];
        if bk.opt.steps < 1 || !bk.opt.enabled {
            bk.table.clear();
            return;
        }
        bk.period = (bk.time / bk.opt.steps as f32) as f64;
        let len = round_even(bk.period);
        if len < 1 {
            // FL allocates no table (and applies no pattern) when a step rounds to 0 samples
            bk.table.clear();
            return;
        }
        bk.table = pattern_table(len, bk.opt.amount as f32 * K128);
    }

    fn set_up_filter(&mut self, b: usize, which: usize) {
        let base = if which == 0 { 6 } else { 14 };
        let (cut, res, gain) = (self.p(b, base), self.p(b, base + 1), self.p(b, base + 2));
        let rate_ratio = self.rate_ratio;
        let bk = &mut self.bank[b];
        design_filter(&mut bk.filter[which], cut, res, gain, rate_ratio);
        if which == 0 {
            bk.filter_slot = if bk.filter[0].type_ == 0 {
                -1
            } else if bk.opt.filter_after {
                1
            } else {
                0
            };
        }
    }

    fn build(&mut self, s: &State, sample_rate: f64, bpm: f64, block: i32, settled: bool) {
        self.st = s.clone();
        self.rate = sample_rate;
        self.max_block = block.max(1);
        self.tempo = bpm as f32;
        self.levels = self.st.p[132].clamp(0, 2);
        self.rate_os = ((self.rate.round() as i32) << self.levels) as i32;
        self.rate_ratio = 44100.0 / self.rate_os as f64;
        self.max_step = (self.rate_ratio * 0.001) as f32;
        self.up_stages.resize(self.levels as usize, HalfBandStage::default());
        self.down_stages.resize(self.levels as usize, HalfBandStage::default());
        for b in self.buf.iter_mut() {
            b.resize(2 * ((self.max_block as usize) << self.levels), 0.0);
        }
        self.io_buf.resize(2 * self.max_block as usize, 0.0);
        for b in 0..BANKS {
            let mut bk = BankRt::default();
            bk.opt = self.st.bank[b];
            for f in 0..2 {
                bk.filter[f].type_ = bk.opt.filter_type[f];
                bk.filter[f].order = bk.opt.filter_order[f];
                bk.filter[f].kernel = KERNEL_OF_TYPE[bk.filter[f].type_ as usize];
                bk.filter[f].sec.resize((bk.filter[f].order + 1) as usize, Section::default());
                bk.filter[f].clear();
            }
            self.bank[b] = bk;
        }
        for i in 0..AUTOMATABLE as i32 {
            self.apply_control(i);
        }
        for b in 0..BANKS {
            self.set_up_time(b);
            self.set_up_pattern(b);
            self.set_up_filter(b, 0);
            self.set_up_filter(b, 1);
            if settled {
                self.settle(b);
            }
        }
    }

    fn settle(&mut self, b: usize) {
        let (in_pan, in_vol, out_pan, out_vol) = {
            let bk = &self.bank[b];
            (bk.in_pan, bk.in_vol_base * self.in_master, bk.out_pan, bk.out_vol_base * self.out_master)
        };
        let bk = &mut self.bank[b];
        io_matrix(&mut bk.in_target, in_pan, in_vol);
        io_matrix(&mut bk.out_target, out_pan, out_vol);
        bk.in_dirty = false;
        bk.out_dirty = false;
        bk.in_cur = bk.in_target;
        bk.out_cur = bk.out_target;
        let fb_master = self.fb_master;
        fb_targets(bk, fb_master);
        bk.fb_cur = bk.fb_target;
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize) {
        let n = n.min(left.len()).min(right.len());
        for i in 0..n {
            self.io_buf[2 * i] = left[i];
            self.io_buf[2 * i + 1] = right[i];
        }
        // take the work buffers out so banks can borrow them independently
        let mut bufs: [Vec<f32>; 4] = Default::default();
        for i in 0..4 {
            bufs[i] = std::mem::take(&mut self.buf[i]);
        }
        let levels = self.levels;
        let mut m = n;
        if levels > 0 {
            // stage by stage, the last one writing into buf[0] at offset 0
            let mut src: Vec<f32> = self.io_buf[..2 * n].to_vec();
            for s in (0..levels as usize).rev() {
                let mut dst_tmp = vec![0.0f32; 4 * m];
                self.up_stages[s].up(&src, &mut dst_tmp, m);
                if s == 0 {
                    bufs[0][..4 * m].copy_from_slice(&dst_tmp);
                }
                src = dst_tmp;
                m <<= 1;
            }
        }
        // out = in * dry (buf[1])
        if levels > 0 {
            for i in 0..2 * m {
                let v = bufs[0][i];
                bufs[1][i] = v * self.dry;
            }
        } else {
            for i in 0..2 * m {
                let v = self.io_buf[i];
                bufs[1][i] = v * self.dry;
            }
        }
        let in_data: Vec<f32> = if levels > 0 { bufs[0][..2 * m].to_vec() } else { self.io_buf[..2 * m].to_vec() };
        let [buf0, mut buf1, mut buf2, mut buf3] = bufs;
        let mut work_is_b2 = true;
        let mut send_in = 0.0f32;
        for bi in 0..BANKS {
            if !self.bank[bi].opt.enabled {
                send_in = 0.0;
                continue;
            }
            if work_is_b2 {
                run_bank(&mut self.bank[bi], &in_data, &mut buf2, &buf3, &mut buf1, send_in, m, self.max_step, self.in_master, self.out_master, self.fb_master);
            } else {
                run_bank(&mut self.bank[bi], &in_data, &mut buf3, &buf2, &mut buf1, send_in, m, self.max_step, self.in_master, self.out_master, self.fb_master);
            }
            work_is_b2 = !work_is_b2;
            send_in = self.bank[bi].send;
        }
        if levels > 0 {
            // downsample stages back into io_buf
            let mut cur: Vec<f32> = buf1[..2 * m].to_vec();
            for s in (0..levels as usize).rev() {
                m >>= 1;
                let mut dst = vec![0.0f32; 2 * m];
                self.down_stages[s].down(&cur, &mut dst, m);
                cur = dst;
            }
            self.io_buf[..2 * n].copy_from_slice(&cur);
        } else {
            self.io_buf[..2 * n].copy_from_slice(&buf1[..2 * n]);
        }
        self.buf = [buf0, buf1, buf2, buf3];
        for i in 0..n {
            left[i] = self.io_buf[2 * i];
            right[i] = self.io_buf[2 * i + 1];
        }
    }
}

fn fb_targets(bk: &mut BankRt, fb_master: f32) {
    feedback_matrix(&mut bk.fb_target, bk.fb_pan, bk.fb_level * fb_master, bk.fb_cross);
    if bk.opt.mode == 3 {
        bk.fb_target.swap(0, 3);
        bk.fb_target.swap(1, 2);
    }
}

// adds `src` (one channel, interleaved) into the line from frame `pos`, wrapping
fn write_line(bk: &mut BankRt, src: &[f32], channel: usize, pos_in: i32, n: usize) {
    let mut pos = pos_in;
    if pos >= bk.line_frames {
        pos -= bk.line_frames;
    }
    for i in 0..n {
        let idx = 2 * pos as usize + channel;
        bk.line[idx] = src[2 * i + channel] + bk.line[idx];
        pos += 1;
        if pos == bk.line_frames {
            pos = 0;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run_bank(
    bk: &mut BankRt,
    inp: &[f32],
    work: &mut [f32],
    prev: &[f32],
    out: &mut [f32],
    send_in: f32,
    n: usize,
    max_step: f32,
    in_master: f32,
    out_master: f32,
    fb_master: f32,
) {
    let mut r = Ramp4::default();
    if bk.in_dirty {
        io_matrix(&mut bk.in_target, bk.in_pan, bk.in_vol_base * in_master);
        bk.in_dirty = false;
    }
    ramp4(&mut bk.in_cur, &bk.in_target, max_step, n as i32, &mut r);
    apply_matrix(inp, work, n, &r, false);
    if send_in != 0.0 {
        for i in 0..2 * n {
            work[i] = prev[i] * send_in + work[i];
        }
    }
    if bk.filter_slot == 0 {
        bk.filter[0].run(work, n);
    }
    if bk.has_line {
        write_line(bk, work, 0, bk.write_pos + bk.off_l, n);
        write_line(bk, work, 1, bk.write_pos + bk.off_r, n);
        fb_targets(bk, fb_master);
        let mut left = n as i32;
        let mut o_off = 0usize;
        loop {
            let mut seg = bk.write_pos - bk.read_pos;
            if seg < 1 {
                seg = bk.line_frames - bk.read_pos;
            }
            seg = seg.min(left);
            let seg_u = seg as usize;
            let rd_off = 2 * bk.read_pos as usize;
            if bk.opt.tap_before_feedback {
                work[o_off..o_off + 2 * seg_u].copy_from_slice(&bk.line[rd_off..rd_off + 2 * seg_u]);
            }
            if bk.opt.filter_type[1] > 0 {
                // run filter 2 on the line segment in place
                let seg_slice: Vec<f32> = bk.line[rd_off..rd_off + 2 * seg_u].to_vec();
                let mut tmp = seg_slice;
                bk.filter[1].run(&mut tmp, seg_u);
                bk.line[rd_off..rd_off + 2 * seg_u].copy_from_slice(&tmp);
            }
            let mut fr = Ramp4::default();
            ramp4(&mut bk.fb_cur, &bk.fb_target, max_step, seg, &mut fr);
            // applyMatrix(rd, rd) in place on the line segment
            {
                let mut seg_buf: Vec<f32> = bk.line[rd_off..rd_off + 2 * seg_u].to_vec();
                apply_matrix_in_place(&mut seg_buf, seg_u, &fr);
                bk.line[rd_off..rd_off + 2 * seg_u].copy_from_slice(&seg_buf);
            }
            for i in 0..2 * seg_u {
                if bk.line[rd_off + i].to_bits() & 0x7fff_ffff < 0x3380_0000 {
                    bk.line[rd_off + i] = 0.0;
                }
            }
            if !bk.opt.tap_before_feedback {
                work[o_off..o_off + 2 * seg_u].copy_from_slice(&bk.line[rd_off..rd_off + 2 * seg_u]);
            }
            for _ in 0..seg_u {
                let rp = 2 * bk.read_pos as usize;
                let wp = 2 * bk.write_pos as usize;
                let (l, rr) = (bk.line[rp], bk.line[rp + 1]);
                bk.line[rp] = 0.0;
                bk.line[rp + 1] = 0.0;
                bk.line[wp] += l;
                bk.line[wp + 1] += rr;
                bk.read_pos += 1;
                if bk.read_pos == bk.line_frames {
                    bk.read_pos = 0;
                }
                bk.write_pos += 1;
                if bk.write_pos == bk.line_frames {
                    bk.write_pos = 0;
                }
            }
            if bk.opt.mode == 2 {
                for i in 0..seg_u {
                    work.swap(o_off + 2 * i, o_off + 2 * i + 1);
                }
            }
            left -= seg;
            o_off += 2 * seg_u;
            if left <= 0 {
                break;
            }
        }
    }
    if !bk.table.is_empty() {
        let len = bk.table.len() as i64;
        let mut left = n as i32;
        let mut o_off = 0usize;
        loop {
            while bk.period <= bk.pos {
                bk.pos -= bk.period;
            }
            let idx = ((bk.pos.round_ties_even() as i64) % len) as usize;
            let seg = ((len as usize - idx).min(left as usize)) as usize;
            for i in 0..seg {
                let g = bk.table[idx + i];
                work[o_off + 2 * i] = g * work[o_off + 2 * i];
                work[o_off + 2 * i + 1] = g * work[o_off + 2 * i + 1];
            }
            bk.pos += seg as f64;
            left -= seg as i32;
            o_off += 2 * seg;
            if left <= 0 {
                break;
            }
        }
    }
    if bk.filter_slot == 1 {
        bk.filter[0].run(work, n);
    }
    if bk.out_dirty {
        io_matrix(&mut bk.out_target, bk.out_pan, bk.out_vol_base * out_master);
        bk.out_dirty = false;
    }
    ramp4(&mut bk.out_cur, &bk.out_target, max_step, n as i32, &mut r);
    apply_matrix(work, out, n, &r, true);
}

// ======================================================================================= public engine

/// max_block: the longest block process() will get (FL sizes the delay lines with the host
/// block). A new FL instance starts its gain ramps at 0 (fades in over ~1000 samples);
/// `settled` starts at the targets.
pub struct Engine {
    d: Impl,
}

impl Engine {
    pub fn new(s: &State, sample_rate: f64, bpm: f64, max_block: i32, settled: bool) -> Self {
        let mut d = Impl::default();
        d.build(s, sample_rate, bpm, max_block, settled);
        Self { d }
    }

    pub fn set_control(&mut self, index: i32, raw: i32) {
        if index < 0 || index >= AUTOMATABLE as i32 || self.d.st.p[index as usize] == raw {
            return;
        }
        self.d.st.p[index as usize] = raw;
        self.d.apply_control(index);
    }

    pub fn set_tempo(&mut self, bpm: f64) {
        if bpm as f32 == self.d.tempo {
            return;
        }
        self.d.tempo = bpm as f32;
        for b in 0..BANKS {
            self.d.set_up_time(b);
            self.d.set_up_pattern(b);
        }
    }

    /// In place, n <= maxBlock.
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize) {
        self.d.process(left, right, n);
    }
}

// ======================================================================================= effect wrapper

/// The LYNX effect: the slot state is FL's state bytes; params 0..3 = the global controls / 128.
pub struct DelayBankEffect {
    rate: f64,
    tempo: f64,
    state: State,
    accepted: State,
    pending: Option<[i32; STATE_CONTROLS]>,
    engine: Option<Engine>,
}

const BLOCK: usize = 512;

impl DelayBankEffect {
    pub fn new(slot_state: &[u8]) -> Self {
        let state = parse(slot_state).unwrap_or_else(default_state);
        Self { rate: 44100.0, tempo: 0.0, accepted: state.clone(), state, pending: None, engine: None }
    }
}

impl Default for DelayBankEffect {
    fn default() -> Self {
        Self::new(&[])
    }
}

/// `fldbank::make(slotState)` in C++.
pub fn make(slot_state: &[u8]) -> DelayBankEffect {
    DelayBankEffect::new(slot_state)
}

impl Effect for DelayBankEffect {
    fn prepare(&mut self, sample_rate: f64) {
        self.rate = sample_rate;
        self.engine = None;
    }

    fn reset(&mut self) {
        self.engine = None;
    }

    // the editor changed bank controls (0..130 go to the running engine as FL's ProcessParam);
    // options, the solo or the oversampling need a new engine
    fn accept_state(&mut self, bytes: &[u8]) -> bool {
        let Some(s) = parse(bytes) else { return false };
        if s.p[131] != self.accepted.p[131] || s.p[132] != self.accepted.p[132] {
            return false;
        }
        for b in 0..BANKS {
            let (x, y) = (&s.bank[b], &self.accepted.bank[b]);
            if x.filter_type != y.filter_type
                || x.filter_order != y.filter_order
                || x.filter_after != y.filter_after
                || x.mode != y.mode
                || x.steps != y.steps
                || x.amount != y.amount
                || x.enabled != y.enabled
                || x.tap_before_feedback != y.tap_before_feedback
                || x.sync != y.sync
            {
                return false;
            }
        }
        self.pending = Some(s.p);
        self.accepted = s;
        true
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, params: &EffectParams, bpm_in: f64) {
        let bpm = if bpm_in > 0.0 { bpm_in } else { 120.0 };
        let mut g = [0i32; GLOBAL_CONTROLS];
        for i in 0..GLOBAL_CONTROLS {
            g[i] = (params[i] * 128.0f32).round().clamp(0.0, 128.0) as i32;
        }
        if self.engine.is_none() {
            for i in 0..GLOBAL_CONTROLS {
                self.state.p[i] = g[i];
            }
            self.engine = Some(Engine::new(&self.state, self.rate, bpm, BLOCK as i32, true));
            self.tempo = bpm;
        }
        if let Some(p) = self.pending.take() {
            for i in GLOBAL_CONTROLS..AUTOMATABLE {
                self.state.p[i] = p[i];
                if let Some(e) = &mut self.engine {
                    e.set_control(i as i32, p[i]);
                }
            }
        }
        for i in 0..GLOBAL_CONTROLS {
            if let Some(e) = &mut self.engine {
                e.set_control(i as i32, g[i]);
            }
        }
        if bpm != self.tempo {
            if let Some(e) = &mut self.engine {
                e.set_tempo(bpm);
            }
            self.tempo = bpm;
        }
        let engine = self.engine.as_mut().expect("engine built");
        let mut done = 0usize;
        while done < n {
            let len = BLOCK.min(n - done);
            engine.process(&mut left[done..], &mut right[done..], len);
            done += len;
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

pub fn global_name(index: i32) -> &'static str {
    if (0..GLOBAL_CONTROLS as i32).contains(&index) {
        control_name(index)
    } else {
        ""
    }
}

pub fn global_text(index: i32, value: f32) -> String {
    let raw = (value * 128.0f32).round().clamp(0.0, 128.0) as i32;
    if index == 3 {
        format!("{}%", (raw as f64 * 100.0 / 128.0).round() as i32)
    } else {
        let g = volume(raw);
        if g <= 0.0 {
            "-inf dB".to_string()
        } else {
            format!("{:.1} dB", 20.0 * (g as f64).log10())
        }
    }
}

pub fn control_text(s: &State, index: i32, raw: i32) -> String {
    if index < 0 || index >= AUTOMATABLE as i32 {
        return String::new();
    }
    if index < GLOBAL_CONTROLS as i32 {
        return global_text(index, raw as f32 / 128.0);
    }
    let b = ((index - 4) >> 4) as usize;
    let k = index - 4 - 16 * b as i32;
    let db = |g: f32| -> String {
        if g == 0.0 {
            "-inf dB".to_string()
        } else {
            format!("{:.1} dB{}", 20.0 * (g as f64).abs().log10(), if g < 0.0 { " (inv.)" } else { "" })
        }
    };
    let pan = || -> String {
        if raw == 0 {
            "Centered".to_string()
        } else {
            format!("{}% {}", (raw.abs() as f64 * 100.0 / 128.0).round() as i32, if raw < 0 { "left" } else { "right" })
        }
    };
    match k {
        0 | 5 | 13 => pan(),
        1 | 14 | 15 => db(signed_volume(raw)),
        2 | 10 => {
            // the filter's corner: low-pass and the other types use different scales
            let typ = s.bank[b].filter_type[if k == 2 { 0 } else { 1 }];
            let c = raw as f64 / 65536.0;
            let f = (c * 1501.0f64.ln()).exp() - 1.0;
            let fe = f * if typ == 1 { 0.00066466664 } else { 0.00039993334 };
            format!("{:.0} Hz", (fe.min(if typ == 4 { 0.6001 } else { 1.0001 }) + (if typ == 1 { 0.003 } else { 0.0001 })) * 44100.0)
        }
        3 | 11 => format!("{}%", (raw as f64 * 100.0 / 65536.0).round() as i32),
        4 | 12 => {
            // the shelf / peak amplitude A (unity at 128), shown as the cookbook gain 40*log10 A
            let a = ((raw as f64 / 128.0 * (10.0f64 / 9.0).ln()).exp() - 1.0) * 8.1 + 0.1;
            format!("{:+.1} dB", 40.0 * a.log10())
        }
        6 | 7 => format!("{}%", (raw as f64 * 100.0 / 128.0).round() as i32),
        8 => {
            if s.bank[b].sync {
                // 1920 = one beat = four steps
                format!("{:.2} steps", raw as f64 / 480.0)
            } else {
                format!("{:.1} ms", raw as f64 * 1000.0 / 3840.0)
            }
        }
        9 => {
            let ms = ((raw.abs() as f64 / 512.0 * 1001.0f64.ln()).exp() - 1.0) * 50.0 / 100.0;
            if raw == 0 {
                "0 ms".to_string()
            } else {
                format!("{:.2} ms {}", ms, if raw < 0 { "left" } else { "right" })
            }
        }
        _ => format!("{raw}"),
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::denormals::ScopedFlushDenormals;

    fn opt(f1: i32, o1: i32, f2: i32, o2: i32, after: bool, mode: i32, steps: i32, amount: i32, tap: bool, sync: bool) -> BankOptions {
        BankOptions {
            filter_type: [f1, f2],
            filter_order: [o1, o2],
            filter_after: after,
            mode,
            steps,
            amount,
            tap_before_feedback: tap,
            sync,
            enabled: true,
        }
    }

    fn build(globals: [i32; 4], banks: &[(usize, [i32; 16], BankOptions)], oversampling: i32) -> State {
        let mut s = default_state();
        s.p[0..4].copy_from_slice(&globals);
        s.p[132] = oversampling;
        for &(b, ctl, o) in banks {
            for c in 0..16 {
                if 16 * b + 4 + c < AUTOMATABLE {
                    s.p[16 * b + 4 + c] = ctl[c];
                }
            }
            s.bank[b] = o;
            s.bank[b].enabled = true;
        }
        s
    }

    fn run(s: &State, rate: f64, block: usize, bpm: f64) -> (Vec<f32>, Vec<f32>) {
        let mut l = vec![0.0f32; 4096];
        let mut r = vec![0.0f32; 4096];
        for i in 0..4096 {
            l[i] = (1.5 * (2.0 * std::f64::consts::PI * 440.0 * i as f64 / rate).sin() * (i as f64 / 400.0).min(1.0)) as f32;
            r[i] = (1.2 * (2.0 * std::f64::consts::PI * 660.0 * i as f64 / rate).sin()) as f32;
        }
        let _ftz = ScopedFlushDenormals::new();
        let mut e = Engine::new(s, rate, bpm, block as i32, false);
        for o in (0..4096).step_by(block) {
            let m = block.min(4096 - o);
            e.process(&mut l[o..], &mut r[o..], m);
        }
        (l, r)
    }

    fn check(out: &(Vec<f32>, Vec<f32>), gold: &[(usize, f32, f32)]) {
        for &(i, gl, gr) in gold {
            assert_eq!(out.0[i], gl, "frame {i} L");
            assert_eq!(out.1[i], gr, "frame {i} R");
        }
    }

    // Goldens from tests.cpp `fruity_delay_bank_engine` (REA_rodada56; the C++ asserts ==).
    #[test]
    fn engine_goldens() {
        let a = build(
            [100, 128, 120, 110],
            &[
                (0, [-40, 140, 40000, 30000, 0, 30, 90, 50, 240, -200, 30000, 20000, 180, 20, 128, 100], opt(1, 1, 6, 0, false, 3, 4, 60, false, true)),
                (1, [0, 128, 50000, 10000, 60, 0, -70, -40, 150, 150, 25000, 40000, 0, 0, -100, 0], opt(7, 0, 2, 0, true, 1, 0, 0, true, false)),
                (2, [10, 110, 33145, 17500, 0, -60, 100, 0, 400, 0, 20000, 50000, 0, -30, 120, 0], opt(0, 0, 4, 2, false, 2, 3, -90, false, true)),
            ],
            0,
        );
        check(
            &run(&a, 44100.0, 512, 120.0),
            &[
                (100, -0.00294386433, 0.0141299525),
                (1000, -0.117360562, -0.140237048),
                (2047, 0.172598198, -0.401046395),
                (3000, 0.303020209, -0.127763838),
                (4095, 0.0093755126, 0.241272509),
            ],
        );
        let b = build(
            [0, 128, 128, 128],
            &[
                (0, [0, 128, 45000, 20000, 200, 0, 80, 0, 180, 60, 28000, 30000, 0, 0, 128, 64], opt(5, 0, 3, 1, false, 1, 0, 0, false, true)),
                (3, [64, 128, 33145, 17500, 0, 0, -64, 90, 100, -90, 33145, 17500, 0, 0, 128, 0], opt(0, 0, 0, 0, false, 3, 2, 0, true, true)),
            ],
            1,
        );
        check(
            &run(&b, 48000.0, 300, 93.0),
            &[
                (100, 0.0, 0.0),
                (1000, 0.0, 0.0),
                (2047, 0.201803684, -0.327834547),
                (3000, 0.412344277, -0.101866335),
                (4095, 0.204572573, 0.71171385),
            ],
        );

        // FL's state round-trips through the import (version 15 times are converted)
        let mut bytes = serialise(&a);
        let parsed = parse(&bytes).expect("v16 parses");
        assert_eq!(parsed.p, a.p);
        assert_eq!(parsed.bank, a.bank);
        bytes[0] = 15;
        let v15 = parse(&bytes).expect("v15 parses");
        assert_eq!(v15.p[12], 2400);
        assert_eq!(v15.p[28], 1500);
        assert!(parse(&[16, 0, 0, 0]).is_none());

        // the LYNX effect (settled ramps, 512-frame engine blocks) runs from the slot state
        let mut fx = make(&serialise(&a));
        fx.prepare(44100.0);
        let mut params: EffectParams = [0.0; 192];
        for i in 0..4 {
            params[i] = a.p[i] as f32 / 128.0;
        }
        let (mut l, mut r) = (vec![0.5f32; 1024], vec![-0.25f32; 1024]);
        fx.process(&mut l, &mut r, 1024, &params, 120.0);
        assert!(l[1023].is_finite() && r[1023].is_finite());
    }

    #[test]
    fn controls_and_texts() {
        assert_eq!(global_text(3, 0.5), "50%");
        assert_eq!(global_text(0, 1.0), "0.0 dB");
        assert_eq!(global_name(0), "Dry");
        assert_eq!(global_name(4), "");
        assert_eq!(control_name(0), "Dry");
        assert_eq!(control_name(12), "Time");
        assert_eq!(control_name(-1), "");
        assert_eq!(control_name(AUTOMATABLE as i32), "");
        assert_eq!(control_min(4), -128);
        assert_eq!(control_max(12), 7680);
        let d = default_state();
        assert_eq!(d.p[131], -1);
        assert!(d.bank[0].enabled);
        assert_eq!(d.p[4 + 8], 1440);
        assert_eq!(parse(&serialise(&d)).unwrap().p, d.p);
    }
}





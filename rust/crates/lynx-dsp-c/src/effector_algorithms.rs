//! Port of `src/core/Effector.cpp`'s per-algorithm processing, one algorithm at a time (the
//! pure slices that need no host): Distort, Lo-fi, Flanger, Phaser, Filter, Delay, Stereo,
//! Trancer, Stutter, Vowel and Ring.
//!
//! Each struct keeps exactly the state the C++ `Effector` keeps for that algorithm and processes a
//! stereo block in place. Floating point stays `f32` for the signal and `f64` for the internal
//! accumulators, with the C++ operation order. The control laws are in [`crate::effector`].
//!
//! [`Effector`] is the `Effect` wrapper: the per-block parameter mapping, the dispatch by
//! algorithm, and the Kilohearts path through `lynx-dsp::kilohearts_dsp` (the laws are not
//! duplicated here).

use std::f64::consts::PI;

use crate::effector::{
    distort_curve, distort_laws, echo_laws, filter_laws, flanger_speed, lofi_laws, phaser_coef, phaser_laws,
    ring_increment, stereo_laws, stutter_step, trance_laws, vowel_laws, BYPASS, INPUT_LEVEL, MOD_RATE, MOD_SHAPE, MOD_X,
    MOD_Y, OUTPUT_GAIN, PARAM_X, PARAM_Y, TEMPO_REDUCE, TYPE, WET_MIX,
};
use lynx_dsp::effects::EffectParams;

fn clamp01(v: f32) -> f32 {
    v.clamp(0.0, 1.0)
}

/// `nextWet`: the one-pole smoothing of the Wet Mix (shared by every algorithm in the C++ class).
#[derive(Clone, Debug)]
pub struct Wet {
    value: f32,
}

impl Wet {
    pub fn new() -> Self {
        Self { value: -1.0 }
    }

    /// `if (wetSmooth < 0) wetSmooth = wet;` at the start of a block.
    pub fn begin(&mut self, wet: f32) {
        if self.value < 0.0 {
            self.value = wet;
        }
    }

    fn next(&mut self, target: f32) -> f32 {
        self.value += 0.01 * (target - self.value);
        self.value
    }
}

impl Default for Wet {
    fn default() -> Self {
        Self::new()
    }
}

/// 0 Distort: only the low part (pole `(0.9Y + 0.1)^4`) goes through the cascade; the rest stays clean.
#[derive(Clone, Debug, Default)]
pub struct Distort {
    lp: [f64; 2],
}

impl Distort {
    pub fn new() -> Self {
        Self { lp: [0.0; 2] }
    }

    pub fn process(&mut self, smoother: &mut Wet, l: &mut [f32], r: &mut [f32], x: f32, y: f32, wet: f32) {
        let (_, k, c, g) = distort_laws(x, y);
        for i in 0..l.len() {
            let w = smoother.next(wet);
            for ch in 0..2 {
                let s = if ch == 0 { l[i] } else { r[i] };
                self.lp[ch] += c * (s as f64 - self.lp[ch]);
                let processed = g * distort_curve(self.lp[ch], k) + (s as f64 - self.lp[ch]);
                let out = ((1.0 - w as f64) * s as f64 + w as f64 * processed) as f32;
                if ch == 0 {
                    l[i] = out;
                } else {
                    r[i] = out;
                }
            }
        }
    }
}

/// 1 Lo-fi: holds `128X³ + 1` samples; `65536/(2048Y² + 1)` levels.
#[derive(Clone, Debug)]
pub struct Lofi {
    hold: [f32; 2],
    hold_count: i32,
}

impl Lofi {
    pub fn new() -> Self {
        Self { hold: [0.0; 2], hold_count: 0 }
    }

    pub fn process(&mut self, smoother: &mut Wet, l: &mut [f32], r: &mut [f32], x: f32, y: f32, wet: f32) {
        let (hold_samples, step) = lofi_laws(x, y);
        for i in 0..l.len() {
            let w = smoother.next(wet);
            self.hold_count -= 1;
            if self.hold_count <= 0 {
                self.hold_count = hold_samples;
                self.hold[0] = step * (l[i] / step + 0.5).floor();
                self.hold[1] = step * (r[i] / step + 0.5).floor();
            }
            l[i] += w * (self.hold[0] - l[i]);
            r[i] += w * (self.hold[1] - r[i]);
        }
    }
}

impl Default for Lofi {
    fn default() -> Self {
        Self::new()
    }
}

/// 3 Phaser: 6 first-order all-passes per channel with feedback `0.98·(0.6Y')^(1/3)`; dry + `w·wet`.
#[derive(Clone, Debug)]
pub struct Phaser {
    state: [[f64; 6]; 2],
    feedback: [f64; 2],
    sweep: f64,
}

impl Phaser {
    pub fn new() -> Self {
        Self { state: [[0.0; 6]; 2], feedback: [0.0; 2], sweep: -1.0 }
    }

    pub fn process(&mut self, smoother: &mut Wet, l: &mut [f32], r: &mut [f32], x: f32, lfo_x: f32, y: f32, wet: f32, fs: f64) {
        let xm = ((x as f64) + lfo_x as f64).clamp(0.0, 1.0);
        let (target, feedback) = phaser_laws(x, lfo_x, y);
        if self.sweep < 0.0 {
            self.sweep = target;
        }
        for i in 0..l.len() {
            let a = phaser_coef(self.sweep, xm, fs);
            self.sweep += 0.001 * (target - self.sweep);
            let w = smoother.next(wet);
            for ch in 0..2 {
                let s = if ch == 0 { l[i] } else { r[i] };
                let mut v = s as f64 - 1e-6 + feedback * self.feedback[ch];
                for st in &mut self.state[ch] {
                    let out = -a * v + *st;
                    *st = v + a * out;
                    v = out;
                }
                self.feedback[ch] = v;
                let out = (s as f64 + w as f64 * v) as f32;
                if ch == 0 {
                    l[i] = out;
                } else {
                    r[i] = out;
                }
            }
        }
    }
}

impl Default for Phaser {
    fn default() -> Self {
        Self::new()
    }
}

/// 4 Filter: low-pass (4 sections × 8 one-poles, resonance `k`) or high-pass (32 stages).
#[derive(Clone, Debug)]
pub struct Filter {
    low: [[[f64; 8]; 4]; 2],
    high: [[f64; 32]; 2],
}

impl Filter {
    pub fn new() -> Self {
        Self { low: [[[0.0; 8]; 4]; 2], high: [[0.0; 32]; 2] }
    }

    pub fn process(&mut self, smoother: &mut Wet, l: &mut [f32], r: &mut [f32], x: f32, y: f32, wet: f32) {
        let (_, hp, c, k, gain, high_feedback) = filter_laws(x, y);
        for i in 0..l.len() {
            let w = smoother.next(wet);
            for ch in 0..2 {
                let smp = if ch == 0 { l[i] } else { r[i] };
                let mut v = smp as f64;
                if !hp {
                    for section in &mut self.low[ch] {
                        v -= k * section[7];
                        for pole in section.iter_mut() {
                            *pole += (v - *pole) * c;
                            v = *pole;
                        }
                        v *= gain;
                    }
                } else {
                    let st = &mut self.high[ch];
                    v -= high_feedback * st[15];
                    for stage in st.iter_mut() {
                        *stage += (v - *stage) * c;
                        v -= *stage;
                    }
                }
                let out = ((1.0 - w as f64) * smp as f64 + w as f64 * v) as f32;
                if ch == 0 {
                    l[i] = out;
                } else {
                    r[i] = out;
                }
            }
        }
    }
}

impl Default for Filter {
    fn default() -> Self {
        Self::new()
    }
}

/// 8 Trancer: each period the gain drops to `Y²` within 1 % and recovers following `u⁴·(50(1 − X)² + 1)`.
#[derive(Clone, Debug)]
pub struct Trancer {
    trancer: f64,
}

impl Trancer {
    pub fn new() -> Self {
        Self { trancer: 0.0 }
    }

    /// `phase` (0..1) is the song-locked LFO position; it advances in place.
    pub fn process(&mut self, smoother: &mut Wet, l: &mut [f32], r: &mut [f32], x: f32, y: f32, phase: &mut f64, beats: f64, bpm: f64, fs: f64) {
        let (k, depth, step) = trance_laws(x, y, beats, bpm, fs);
        for i in 0..l.len() {
            let e = if *phase < 0.01 {
                100.0 * *phase
            } else {
                let u = (*phase - 0.01) / 0.99;
                1.0 - (u * u * u * u * k).min(1.0)
            };
            self.trancer += 0.01 * (e - self.trancer);
            let g = (1.0 - self.trancer * depth) as f32;
            l[i] *= g;
            r[i] *= g;
            *phase += step;
            if *phase >= 1.0 {
                *phase -= 1.0;
            }
        }
    }
}

impl Default for Trancer {
    fn default() -> Self {
        Self::new()
    }
}

/// The cookbook band-pass of the C++ `Biquad` (peak gain = Q).
#[derive(Clone, Debug, Default)]
pub struct Biquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    z1: [f64; 2],
    z2: [f64; 2],
}

impl Biquad {
    pub fn band_pass(&mut self, hz: f64, q: f64, fs: f64) {
        let w = 2.0 * PI * hz.clamp(10.0, 0.49 * fs) / fs;
        let alpha = w.sin() / (2.0 * q);
        let a0 = 1.0 + alpha;
        self.b0 = w.sin() / 2.0 / a0;
        self.b1 = 0.0;
        self.b2 = -self.b0;
        self.a1 = -2.0 * w.cos() / a0;
        self.a2 = (1.0 - alpha) / a0;
    }

    fn process(&mut self, x: f64, ch: usize) -> f64 {
        let y = self.b0 * x + self.z1[ch];
        self.z1[ch] = self.b1 * x - self.a1 * y + self.z2[ch];
        self.z2[ch] = self.b2 * x - self.a2 * y;
        y
    }
}

/// 10 Vowel: 8 parallel band-passes with `Q = 12`; `X'` sweeps A→B→C→A, `Y'` scales the bands.
#[derive(Clone, Debug)]
pub struct Vowel {
    bands: [Biquad; 8],
}

impl Vowel {
    pub fn new() -> Self {
        Self { bands: Default::default() }
    }

    pub fn process(&mut self, smoother: &mut Wet, l: &mut [f32], r: &mut [f32], x: f32, y: f32, wet: f32, fs: f64) {
        let (_, _, _, scale, hz, level) = vowel_laws(x, y);
        for b in 0..8 {
            self.bands[b].band_pass(hz[b] * scale, 12.0, fs);
        }
        for i in 0..l.len() {
            let w = smoother.next(wet);
            for ch in 0..2 {
                let s = if ch == 0 { l[i] } else { r[i] };
                let mut sum = 0.0;
                for band in &mut self.bands {
                    sum += band.process(s as f64, ch);
                }
                let out = ((1.0 - w as f64) * s as f64 + w as f64 * sum * level) as f32;
                if ch == 0 {
                    l[i] = out;
                } else {
                    r[i] = out;
                }
            }
        }
    }
}

impl Default for Vowel {
    fn default() -> Self {
        Self::new()
    }
}

/// 11 Ring: sine carrier at `2^(8.7X' + 5)` Hz; `(1 − w)·x + w·x·sin`.
#[derive(Clone, Debug)]
pub struct Ring {
    phase: f64,
}

impl Ring {
    pub fn new() -> Self {
        Self { phase: 0.0 }
    }

    pub fn process(&mut self, smoother: &mut Wet, l: &mut [f32], r: &mut [f32], x: f32, wet: f32, fs: f64) {
        let inc = ring_increment(x, fs);
        for i in 0..l.len() {
            let w = smoother.next(wet);
            let m = (2.0 * PI * self.phase).sin() as f32;
            self.phase += inc;
            self.phase -= self.phase.floor();
            l[i] = (1.0 - w) * l[i] + w * l[i] * m;
            r[i] = (1.0 - w) * r[i] + w * r[i] * m;
        }
    }
}

impl Default for Ring {
    fn default() -> Self {
        Self::new()
    }
}

/// 2 Flanger: a "tape" delay whose read position glides, with negative feedback.
#[derive(Clone)]
pub struct Flanger {
    tape_time: [f64; 4096],
    tape_value: [[f64; 4096]; 2],
    tape_write: usize,
    tape_read: usize,
    tape_position: f64,
    tape_rate: f64,
}

const TAPE_MASK: usize = 4095;

impl Flanger {
    pub fn new() -> Self {
        let mut tape_time = [-1e18; 4096];
        tape_time[0] = 0.0;
        Self {
            tape_time,
            tape_value: [[0.0; 4096]; 2],
            tape_write: 0,
            tape_read: 0,
            tape_position: 0.0,
            tape_rate: -1.0,
        }
    }

    pub fn process(&mut self, smoother: &mut Wet, l: &mut [f32], r: &mut [f32], x: f32, lfo_x: f32, y: f32, wet: f32, fs: f64) {
        let length = (fs * 0.005).floor();
        let target = flanger_speed(((x as f64) * (x as f64) + lfo_x as f64).clamp(0.0, 1.0), length);
        if self.tape_rate < 0.0 {
            self.tape_rate = flanger_speed(0.5, length);
        }
        let feedback = -0.96 * y as f64;
        for i in 0..l.len() {
            let w = smoother.next(wet);
            let q = self.tape_position - 1.0;
            while self.tape_read != self.tape_write && self.tape_time[self.tape_read] < q {
                self.tape_read = (self.tape_read + 1) & TAPE_MASK;
            }
            let previous = (self.tape_read + TAPE_MASK) & TAPE_MASK;
            let (t0, t1) = (self.tape_time[previous], self.tape_time[self.tape_read]);
            let f = if t1 > t0 { ((q - t0) / (t1 - t0)).clamp(0.0, 1.0) } else { 0.0 };
            self.tape_position += self.tape_rate.min(0.9);
            let slot = (self.tape_write + 1) & TAPE_MASK;
            for ch in 0..2 {
                let s = if ch == 0 { l[i] } else { r[i] };
                let values = &self.tape_value[ch];
                let delayed = values[previous] + (values[self.tape_read] - values[previous]) * f;
                self.tape_value[ch][slot] = feedback * delayed - s as f64;
                let out = (s as f64 + w as f64 * delayed) as f32;
                if ch == 0 {
                    l[i] = out;
                } else {
                    r[i] = out;
                }
            }
            self.tape_time[slot] = self.tape_position;
            self.tape_write = slot;
            self.tape_rate += (target - self.tape_rate) * 0.005;
        }
    }
}

impl Default for Flanger {
    fn default() -> Self {
        Self::new()
    }
}

/// 5 Delay: a stereo delay with feedback and a switchable low / high echo filter.
pub struct Echo {
    line: [Vec<f32>; 2],
    write: usize,
    filter: [f64; 2],
}

/// The C++ `delayLine`/`stutter` length: `1.5 · 192000 + 8`.
pub const DELAY_SIZE: usize = 288008;

impl Echo {
    pub fn new() -> Self {
        Self { line: [vec![0.0; DELAY_SIZE], vec![0.0; DELAY_SIZE]], write: 0, filter: [0.0; 2] }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn process(&mut self, smoother: &mut Wet, l: &mut [f32], r: &mut [f32], x: f32, y: f32, wet: f32, period_seconds: f64, fs: f64) {
        let (_, delay, fb, low_coef, high_coef) = echo_laws(x, y, period_seconds, fs, self.line[0].len());
        let size = self.line[0].len();
        for i in 0..l.len() {
            let w = smoother.next(wet);
            let read_pos = (self.write + size - delay) % size;
            for ch in 0..2 {
                let s = if ch == 0 { l[i] } else { r[i] };
                let mut e = self.line[ch][read_pos] as f64;
                self.filter[ch] += (if y < 0.5 { low_coef } else { high_coef }) * (e - self.filter[ch]);
                e = if y < 0.5 {
                    self.filter[ch]
                } else if y > 0.5 {
                    e - self.filter[ch]
                } else {
                    e
                };
                self.line[ch][self.write] = (s as f64 + fb * e) as f32;
                let out = (s as f64 + w as f64 * fb * e) as f32;
                if ch == 0 {
                    l[i] = out;
                } else {
                    r[i] = out;
                }
            }
            self.write = (self.write + 1) % size;
        }
    }
}

impl Default for Echo {
    fn default() -> Self {
        Self::new()
    }
}

/// 7 Stereo: Haas delay on the opposite side plus a level difference.
pub struct Stereo {
    short: [Vec<f32>; 2],
    write: usize,
}

const SHORT_SIZE: usize = 1160;

impl Stereo {
    pub fn new() -> Self {
        Self { short: [vec![0.0; SHORT_SIZE], vec![0.0; SHORT_SIZE]], write: 0 }
    }

    fn read_short(&self, ch: usize, delay_samples: f64) -> f32 {
        let size = self.short[0].len();
        let mut pos = self.write as f64 - delay_samples;
        while pos < 0.0 {
            pos += size as f64;
        }
        let i0 = pos as usize % size;
        let i1 = (i0 + 1) % size;
        let f = (pos - pos.floor()) as f32;
        self.short[ch][i0] + f * (self.short[ch][i1] - self.short[ch][i0])
    }

    pub fn process(&mut self, smoother: &mut Wet, l: &mut [f32], r: &mut [f32], x: f32, y: f32, wet: f32, fs: f64) {
        let (pan, delay, _, gl, gr) = stereo_laws(x, y, fs);
        let size = self.short[0].len();
        for i in 0..l.len() {
            let w = smoother.next(wet);
            self.short[0][self.write] = l[i];
            self.short[1][self.write] = r[i];
            let (mut out_l, mut out_r) = (l[i], r[i]);
            if pan > 0.0 {
                out_l = self.read_short(0, delay);
            } else if pan < 0.0 {
                out_r = self.read_short(1, delay);
            }
            self.write = (self.write + 1) % size;
            l[i] += w * (gl * out_l - l[i]);
            r[i] += w * (gr * out_r - r[i]);
        }
    }
}

impl Default for Stereo {
    fn default() -> Self {
        Self::new()
    }
}

/// 9 Stutter: records 1.5 s and repeats the start every period (192-sample cross-fade).
pub struct Stutter {
    buffer: [Vec<f32>; 2],
    recorded: usize,
    play_pos: usize,
    phase: f64,
    fade_from: usize,
    fade_left: i32,
}

const STUTTER_FADE: i32 = 192;

impl Stutter {
    pub fn new() -> Self {
        Self {
            buffer: [vec![0.0; DELAY_SIZE], vec![0.0; DELAY_SIZE]],
            recorded: 0,
            play_pos: 0,
            phase: 0.0,
            fade_from: 0,
            fade_left: 0,
        }
    }

    pub fn process(&mut self, smoother: &mut Wet, l: &mut [f32], r: &mut [f32], wet: f32, period_seconds: f64, fs: f64) {
        let capacity = (self.buffer[0].len() - 2).min((1.5 * fs) as usize);
        let step = stutter_step(period_seconds, fs);
        for i in 0..l.len() {
            let w = smoother.next(wet);
            if self.recorded < capacity {
                self.buffer[0][self.recorded] = l[i];
                self.buffer[1][self.recorded] = r[i];
                self.recorded += 1;
            }
            self.phase += step;
            if self.phase >= 1.0 || self.play_pos + 1 >= capacity {
                self.phase -= self.phase.floor();
                self.fade_from = self.play_pos;
                self.fade_left = STUTTER_FADE;
                self.play_pos = 0;
            }
            for ch in 0..2 {
                let s = if ch == 0 { l[i] } else { r[i] };
                if self.play_pos >= self.recorded {
                    continue;
                }
                let mut v = self.buffer[ch][self.play_pos];
                if self.fade_left > 0 && self.fade_from < self.recorded {
                    let f = self.fade_left as f32 / STUTTER_FADE as f32;
                    v = v * (1.0 - f) + self.buffer[ch][self.fade_from] * f;
                }
                let out = s + w * (v - s);
                if ch == 0 {
                    l[i] = out;
                } else {
                    r[i] = out;
                }
            }
            self.play_pos += 1;
            if self.fade_left > 0 {
                self.fade_left -= 1;
                self.fade_from += 1;
            }
        }
    }
}

impl Default for Stutter {
    fn default() -> Self {
        Self::new()
    }
}

/// 6 Reverb (`EffectorReverb`, REA_rodada33 §1): 12-line figure-of-eight tank with input
/// diffusion, per-line damping and an early-reflection tap set. Double precision like the C++.
#[derive(Clone)]
pub struct Reverb {
    fs: f64,
    line: [Vec<f64>; 12],
    length: [usize; 12],
    ptr: [usize; 12],
    taps: [[Tap; 7]; 2],
    c1: f64,
    c2: f64,
    c3: f64,
    c4: f64,
    hp_coef: f64,
    bandwidth: f64,
    g: f64,
    lf_mix: f64,
    lf_ap: f64,
    damping: f64,
    target: f64,
    gain: f64,
    pre_value: f64,
    s_bw: f64,
    hp_x: f64,
    hp_y: f64,
    ap_ax: f64,
    ap_ay: f64,
    ap_bx: f64,
    ap_by: f64,
    lp_a: f64,
    lp_b: f64,
    last_d: i32,
    last_damp: i32,
    last_wet: i32,
}

#[derive(Clone, Copy, Debug, Default)]
struct Tap {
    line: usize,
    offset: i32,
    sign: i32,
    weight: f64,
    gain: f64,
}

// Tap { line, offset, sign, weight }; weight < 0 = "one".
const TL: [(usize, i32, i32, f64); 7] = [
    (9, 266, 1, -1.0),
    (9, 2974, -1, 0.25),
    (10, 1913, -1, 0.7),
    (11, 2496, -1, 0.2),
    (5, 1690, 1, 0.6),
    (6, 187, 1, -1.0),
    (7, 1566, 1, 0.5),
];
const TR: [(usize, i32, i32, f64); 7] = [
    (5, 3627, 1, 0.25),
    (5, 353, 1, -1.0),
    (6, 1728, -1, 0.7),
    (7, 3173, -1, 0.2),
    (9, 1811, -1, 0.6),
    (10, 335, 1, -1.0),
    (11, 621, 1, 0.5),
];

impl Default for Reverb {
    fn default() -> Self {
        Self::new()
    }
}

impl Reverb {
    pub fn new() -> Self {
        Self {
            fs: 44100.0,
            line: Default::default(),
            length: [0; 12],
            ptr: [0; 12],
            taps: [[Tap::default(); 7]; 2],
            c1: 0.0,
            c2: 0.0,
            c3: 0.0,
            c4: 0.0,
            hp_coef: 0.0,
            bandwidth: 1.0,
            g: 0.0,
            lf_mix: 0.0,
            lf_ap: 0.0,
            damping: 1.0,
            target: 0.0,
            gain: -1000.0,
            pre_value: 0.0,
            s_bw: 0.0,
            hp_x: 0.0,
            hp_y: 0.0,
            ap_ax: 0.0,
            ap_ay: 0.0,
            ap_bx: 0.0,
            ap_by: 0.0,
            lp_a: 0.0,
            lp_b: 0.0,
            last_d: -1000,
            last_damp: -1000,
            last_wet: -1000,
        }
    }

    pub fn prepare(&mut self, rate: f64) {
        self.fs = rate;
        let ifs = rate as i64;
        let bn = ((100 + 15) * ifs) / 115; // room = 100
        const TANK: [i64; 12] = [142, 107, 379, 277, 672, 4453, 1800, 3720, 908, 4217, 2656, 3163];
        for j in 0..12 {
            self.length[j] = ((bn * TANK[j] / 20000) as i32).max(1) as usize;
            self.line[j] = vec![0.0; self.length[j]];
        }
        for k in 0..7 {
            let (line, offset, sign, weight) = TL[k];
            self.taps[0][k] = Tap { line, offset: (bn * offset as i64 / 20000) as i32, sign, weight, gain: 0.0 };
            let (line, offset, sign, weight) = TR[k];
            self.taps[1][k] = Tap { line, offset: (bn * offset as i64 / 20000) as i32, sign, weight, gain: 0.0 };
        }
        let diff = 1.0;
        self.c1 = (-49.34111022949219 / diff * (self.length[0] + self.length[1]) as f64 / rate).exp();
        self.c2 = (-31.398887634277344 / diff * (self.length[2] + self.length[3]) as f64 / rate).exp();
        self.c3 = (-3.4538776874542236 * (self.length[4] + self.length[8]) as f64 / rate * (2.857142925262451 / diff)).exp();
        self.c4 = (-3.4538776874542236 * (self.length[6] + self.length[10]) as f64 / rate * (1.9607843160629272 / diff)).exp();
        let hp = (0.1f32 * 2981.0f32 + 19.5f32).floor() as f64; // 317 Hz
        let t = (hp.min(0.5 * rate) * PI / rate).tan();
        self.hp_coef = (t - 1.0) / (t + 1.0);
        self.bandwidth = self.low_pass(Self::pint(1.0, 216.0, 5.5));
        self.last_d = -1000;
        self.last_damp = -1000;
        self.last_wet = -1000;
        self.reset();
    }

    pub fn reset(&mut self) {
        for b in &mut self.line {
            b.fill(0.0);
        }
        self.ptr = [0; 12];
        self.pre_value = 0.0;
        self.s_bw = 0.0;
        self.hp_x = 0.0;
        self.hp_y = 0.0;
        self.ap_ax = 0.0;
        self.ap_ay = 0.0;
        self.ap_bx = 0.0;
        self.ap_by = 0.0;
        self.lp_a = 0.0;
        self.lp_b = 0.0;
        self.gain = -1000.0;
    }

    pub fn configure(&mut self, x: f32, y: f32) {
        let x3 = 0.75f32 * x * x * x;
        let d = Self::pint(x3, 199.0, 1.5);
        let damp = Self::pint(y * y, 216.0, 5.5);
        let wet = Self::pint(x3 * 0.3 + 0.5, 421.0, -360.5);
        if d == self.last_d && damp == self.last_damp && wet == self.last_wet {
            return;
        }
        self.last_d = d;
        self.last_damp = damp;
        self.last_wet = wet;
        let s = (self.length[5] + self.length[7] + self.length[9] + self.length[11]) as f64 / self.fs * -6.907755374908447;
        self.g = (s / (d as f64 * 0.1)).exp().powf(0.25);
        let g2 = (10.0 / (10.0 * d as f64 * 0.1) * s).exp().powf(0.25); // low-frequency ratio 10, crossover 500 Hz
        let ratio = g2 / self.g;
        self.lf_mix = (ratio - 1.0) * 0.5;
        let rm = ratio.min(1.0);
        let t = (500.0 * PI / self.fs).tan();
        self.lf_ap = (t - rm) / (rm + t);
        self.damping = self.low_pass(damp);
        self.target = (if wet < -360 { 0.0 } else { 10.0f64.powf(0.005 * wet as f64) }) * 0.3;
        for c in 0..2 {
            for tap in &mut self.taps[c] {
                tap.gain = tap.sign as f64 * (if tap.weight < 0.0 { 1.0 } else { (1.0 - self.g) * tap.weight + self.g });
            }
        }
    }

    fn pint(v: f32, k: f32, c: f32) -> i32 {
        (v * k + c).floor() as i32
    }

    fn low_pass(&self, i100: i32) -> f64 {
        if i100 >= 221 {
            return 1.0;
        }
        let b = 2.0 - (i100 as f64 * 628.3185424804688 / self.fs).cos();
        1.0 - (b - (b * b - 1.0).sqrt())
    }

    fn step(&mut self, j: usize) {
        self.ptr[j] = if self.ptr[j] > 0 { self.ptr[j] - 1 } else { self.length[j] - 1 };
    }

    pub fn tick(&mut self, in_l: f32, in_r: f32) -> (f32, f32) {
        self.s_bw = ((in_r as f64 + in_l as f64) * 0.5 + 1e-30 - self.s_bw) * self.bandwidth + self.s_bw;
        let mut v = self.s_bw;
        let yh = (v - self.hp_y) * self.hp_coef + self.hp_x;
        self.hp_x = v;
        self.hp_y = yh;
        if self.hp_coef != 0.0 {
            v = (v - yh) * 0.5 + 1e-30;
        }
        let p = self.ptr[0];
        let mut t = self.line[0][p] - self.c1 * v;
        let p = self.ptr[0];
        self.line[0][p] = self.c1 * t + v;
        self.step(0);
        let p = self.ptr[1];
        let mut u = self.line[1][p] - t * self.c2;
        let p = self.ptr[1];
        self.line[1][p] = u * self.c1 + t;
        self.step(1);
        let p = self.ptr[2];
        t = self.line[2][p] - self.c1 * u;
        let p = self.ptr[2];
        self.line[2][p] = self.c1 * t + u;
        self.step(2);
        let p = self.ptr[3];
        u = self.line[3][p] - t * self.c2;
        let p = self.ptr[3];
        self.line[3][p] = u * self.c1 + t;
        self.step(3);
        let tin = self.pre_value + 1e-20; // 1-sample pre-delay
        self.pre_value = u;
        // tank half A
        let f = self.line[11][self.ptr[11]] * self.g;
        let y = (f - self.ap_ay) * self.lf_ap + self.ap_ax;
        self.ap_ax = f;
        self.ap_ay = y;
        self.lp_a = ((y + f) * self.lf_mix + f + tin - self.lp_a) * self.damping + self.lp_a;
        let p = self.ptr[4];
        let w = self.line[4][p] - self.c3 * self.lp_a;
        self.line[4][p] = self.c3 * w + self.lp_a;
        self.step(4);
        let p = self.ptr[5];
        let mut o = self.line[5][p];
        self.line[5][p] = w;
        self.step(5);
        o *= self.g;
        let p = self.ptr[6];
        let w = self.line[6][p] - self.c4 * o;
        self.line[6][p] = w * self.c4 + o;
        self.step(6);
        let p = self.ptr[7];
        self.line[7][p] = w;
        self.step(7);
        let o = self.line[7][self.ptr[7]] * self.g;
        // tank half B
        let y = (o - self.ap_by) * self.lf_ap + self.ap_bx;
        self.ap_bx = o;
        self.ap_by = y;
        self.lp_b = ((y + o) * self.lf_mix + o + tin - self.lp_b) * self.damping + self.lp_b;
        let p = self.ptr[8];
        let w = self.line[8][p] - self.c3 * self.lp_b;
        self.line[8][p] = self.c3 * w + self.lp_b;
        self.step(8);
        let p = self.ptr[9];
        let mut o = self.line[9][p];
        self.line[9][p] = w;
        self.step(9);
        o *= self.g;
        let p = self.ptr[10];
        let w = self.line[10][p] - self.c4 * o;
        self.line[10][p] = w * self.c4 + o;
        self.step(10);
        let p = self.ptr[11];
        self.line[11][p] = w;
        self.step(11);
        let mut acc = [0.0f64; 2];
        for c in 0..2 {
            for tap in &self.taps[c] {
                let mut i = self.ptr[tap.line] as i64 + tap.offset as i64;
                if i >= self.length[tap.line] as i64 {
                    i -= self.length[tap.line] as i64;
                }
                acc[c] += tap.gain * self.line[tap.line][i as usize];
            }
        }
        self.gain = if self.gain < -99.0 { self.target } else { (self.target - self.gain) * 0.001 + self.gain };
        let a_l = self.gain * acc[0];
        let a_r = self.gain * acc[1];
        let mid = a_l + a_r;
        let side = a_l - a_r; // width 1, dry 0
        ((side + mid) as f32, (mid - side) as f32)
    }
}

/// The per-block parameter mapping of the C++ `Effector::process`, before dispatch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlockParams {
    pub kind: i32,
    pub x: f32,
    pub y: f32,
    pub wet: f32,
    pub in_gain: f32,
    pub out_gain: f32,
    pub beats: f64,
    pub period_seconds: f64,
    pub phase: f64,
    pub lfo: f32,
    pub mx: f32,
    pub my: f32,
}

/// The Effector `Effect`: the dispatch by algorithm, the parameter mapping and the Kilohearts
/// path (the laws themselves are `lynx-dsp`'s).
pub struct Effector {
    fs: f64,
    song_beats: f64,
    wet: Wet,
    distort: Distort,
    lofi: Lofi,
    flanger: Flanger,
    phaser: Phaser,
    filter: Filter,
    echo: Echo,
    reverb: Reverb,
    stereo: Stereo,
    trancer: Trancer,
    stutter: Stutter,
    vowel: Vowel,
    ring: Ring,
    khs: lynx_dsp::kilohearts_dsp::Engine,
    khs_buffers: bool,
    khs_created: lynx_dsp::kilohearts_dsp::Law,
}

impl Effector {
    pub fn new() -> Self {
        Self::with_kilohearts(0, false)
    }

    /// `kiloheartsLawCode`: the hidden Kilohearts law the slot was created with (`lawCode / 64`).
    pub fn with_kilohearts(law_code: i32, buffers: bool) -> Self {
        let created = lynx_dsp::kilohearts_dsp::law_of(law_code as f32 / 64.0);
        Self {
            fs: 44100.0,
            song_beats: 0.0,
            wet: Wet::new(),
            distort: Distort::new(),
            lofi: Lofi::new(),
            flanger: Flanger::new(),
            phaser: Phaser::new(),
            filter: Filter::new(),
            echo: Echo::new(),
            reverb: Reverb::new(),
            stereo: Stereo::new(),
            trancer: Trancer::new(),
            stutter: Stutter::new(),
            vowel: Vowel::new(),
            ring: Ring::new(),
            khs: lynx_dsp::kilohearts_dsp::Engine::default(),
            khs_buffers: buffers,
            khs_created: created,
        }
    }

    pub fn block_params(&self, p: &EffectParams, bpm: f64) -> BlockParams {
        let kind = crate::effector::type_of(p[TYPE]);
        let x = clamp01(p[PARAM_X]);
        let y = clamp01(p[PARAM_Y]);
        let wet = clamp01(p[WET_MIX]);
        let in_gain = p[INPUT_LEVEL] * p[INPUT_LEVEL];
        let out_gain = 10.0f64.powf((p[OUTPUT_GAIN] as f64 - 0.5) * 2.4) as f32;
        let beats = crate::effector::rate_beats(p[MOD_RATE], p[TEMPO_REDUCE]);
        let period_seconds = beats * 60.0 / bpm.max(20.0);
        let phase = self.song_beats / beats - (self.song_beats / beats).floor();
        let lfo = match ((2.0 * p[MOD_SHAPE] + 0.5) as i32).clamp(0, 2) {
            0 => (2.0 * PI * phase).sin() as f32,
            1 => (1.0 - 2.0 * phase) as f32,
            _ => if phase < 0.5 { 1.0 } else { -1.0 },
        };
        let mx = clamp01(x + lfo * crate::effector::mod_amount(p[MOD_X]));
        let my = clamp01(y + lfo * crate::effector::mod_amount(p[MOD_Y]));
        BlockParams { kind, x, y, wet, in_gain, out_gain, beats, period_seconds, phase, lfo, mx, my }
    }

    fn process_inner(&mut self, l: &mut [f32], r: &mut [f32], n: usize, p: &EffectParams, bpm: f64) {
        if p[BYPASS] != 0.0 || n <= 0 {
            return;
        }
        // a Kilohearts snapin's law (hidden; 0 = FL's Effector)
        let law = lynx_dsp::kilohearts_dsp::law_of(p[lynx_dsp::kilohearts_dsp::LAW_PARAM]);
        if law != lynx_dsp::kilohearts_dsp::Law::None {
            self.khs.set_song_beats(self.song_beats);
            self.khs.process(law, l, r, n, p, clamp01(p[WET_MIX]), bpm);
            return;
        }
        let bp = self.block_params(p, bpm);
        self.wet.begin(bp.wet);
        if bp.in_gain != 1.0 {
            for i in 0..n {
                l[i] *= bp.in_gain;
                r[i] *= bp.in_gain;
            }
        }
        match bp.kind {
            0 => self.distort.process(&mut self.wet, l, r, bp.x, bp.y, bp.wet),
            1 => self.lofi.process(&mut self.wet, l, r, bp.mx, bp.my, bp.wet),
            2 => self.flanger.process(&mut self.wet, l, r, bp.x, bp.lfo * crate::effector::mod_amount(p[MOD_X]), bp.my, bp.wet, self.fs),
            3 => self.phaser.process(&mut self.wet, l, r, bp.x, bp.lfo * crate::effector::mod_amount(p[MOD_X]), bp.my, bp.wet, self.fs),
            4 => self.filter.process(&mut self.wet, l, r, bp.mx, bp.my, bp.wet),
            5 => self.echo.process(&mut self.wet, l, r, bp.x, bp.y, bp.wet, bp.period_seconds, self.fs),
            6 => {
                self.reverb.configure(bp.mx, bp.my);
                for i in 0..n {
                    let w = self.wet.next(bp.wet);
                    let (out_l, out_r) = self.reverb.tick(w * l[i], w * r[i]);
                    l[i] += out_l;
                    r[i] += out_r;
                }
            }
            7 => self.stereo.process(&mut self.wet, l, r, bp.mx, bp.my, bp.wet, self.fs),
            8 => {
                let mut phase = bp.phase;
                self.trancer.process(&mut self.wet, l, r, bp.x, bp.y, &mut phase, bp.beats, bpm, self.fs);
            }
            9 => self.stutter.process(&mut self.wet, l, r, bp.wet, bp.period_seconds, self.fs),
            10 => self.vowel.process(&mut self.wet, l, r, bp.mx, bp.my, bp.wet, self.fs),
            _ => self.ring.process(&mut self.wet, l, r, bp.mx, bp.wet, self.fs),
        }
        if bp.out_gain != 1.0 {
            for i in 0..n {
                l[i] *= bp.out_gain;
                r[i] *= bp.out_gain;
            }
        }
    }
}

impl Default for Effector {
    fn default() -> Self {
        Self::new()
    }
}

impl lynx_dsp::effects::Effect for Effector {
    fn prepare(&mut self, sample_rate: f64) {
        self.fs = sample_rate.min(192000.0); // maxRate
        self.reverb.prepare(self.fs);
        self.khs.prepare(self.fs, self.khs_buffers, self.khs_created);
        self.reset();
    }

    fn reset(&mut self) {
        self.wet = Wet::new();
        self.distort = Distort::new();
        self.lofi = Lofi::new();
        self.flanger = Flanger::new();
        self.phaser = Phaser::new();
        self.filter = Filter::new();
        self.echo = Echo::new();
        self.reverb.reset();
        self.stereo = Stereo::new();
        self.trancer = Trancer::new();
        self.stutter = Stutter::new();
        self.vowel = Vowel::new();
        self.ring = Ring::new();
        self.khs.reset();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, params: &EffectParams, bpm: f64) {
        let (l, r) = (&mut left[..n], &mut right[..n]);
        self.process_inner(l, r, n, params, bpm);
    }

    fn set_song_position(&mut self, ticks: f64) {
        self.song_beats = ticks / 960.0; // ppq
    }

    fn latency_samples(&self) -> i32 {
        lynx_dsp::kilohearts_dsp::law_latency(self.khs_created)
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn begin_wet() -> Wet {
        let mut w = Wet::new();
        w.begin(0.8);
        w
    }

    const N: usize = 512;
    const FS: f64 = 48000.0;

    fn input() -> (Vec<f32>, Vec<f32>) {
        input_n(N)
    }

    fn input_n(n: usize) -> (Vec<f32>, Vec<f32>) {
        let l = (0..n).map(|i| (((i as f64) * 0.1).sin() * 0.7) as f32).collect();
        let r = (0..n).map(|i| (((i as f64) * 0.07).cos() * 0.5) as f32).collect();
        (l, r)
    }

    fn hash(l: &[f32], r: &[f32]) -> u64 {
        let mut h: u64 = 0xcbf29ce484222325;
        for i in 0..l.len() {
            for v in [l[i], r[i]] {
                h = (h ^ v.to_bits() as u64).wrapping_mul(0x100000001b3);
            }
        }
        h
    }

    // The C++ algorithms (g++ -O2 -std=c++20) on the same input, x = 0.6, y = 0.4, wet = 0.8,
    // fs 48000, lfoX 0.1 (Phaser), phase 0.2 / 1 beat / 120 BPM (Trancer).

    #[test]
    fn distort_matches_cpp() {
        let (mut l, mut r) = input();
        Distort::new().process(&mut begin_wet(), &mut l, &mut r, 0.6, 0.4, 0.8);

        assert_eq!(hash(&l, &r), 0x52b9865526e8adc6);
        assert_eq!(l[0], 0.0);
        assert_eq!(r[100], 0.564358056);
    }

    #[test]
    fn lofi_matches_cpp() {
        let (mut l, mut r) = input();
        Lofi::new().process(&mut begin_wet(), &mut l, &mut r, 0.6, 0.4, 0.8);
        assert_eq!(hash(&l, &r), 0x88ae7feefca2f941);
        assert_eq!(l[0], 0.0);
        assert_eq!(r[100], 0.444513321);
    }

    #[test]
    fn phaser_matches_cpp() {
        let (mut l, mut r) = input();
        Phaser::new().process(&mut begin_wet(), &mut l, &mut r, 0.6, 0.1, 0.4, 0.8, FS);
        assert_eq!(hash(&l, &r), 0xc8b8922434ca36c5);
        assert_eq!(l[0], -2.67019864e-08);
        assert_eq!(r[100], 0.427308708);
    }

    #[test]
    fn filter_matches_cpp() {
        let (mut l, mut r) = input();
        Filter::new().process(&mut begin_wet(), &mut l, &mut r, 0.6, 0.4, 0.8);
        assert_eq!(hash(&l, &r), 0x39c8c31d9fa4b770);
        assert_eq!(l[0], 0.0);
        assert_eq!(r[100], 0.0183147788);
    }

    #[test]
    fn trancer_matches_cpp() {
        let (mut l, mut r) = input();
        let mut phase = 0.2;
        Trancer::new().process(&mut begin_wet(), &mut l, &mut r, 0.6, 0.4, &mut phase, 1.0, 120.0, FS);
        assert_eq!(hash(&l, &r), 0x37d550b78b8497c0);
        assert_eq!(l[0], 0.0);
        assert_eq!(r[100], 0.177647769);
    }

    #[test]
    fn vowel_matches_cpp() {
        let (mut l, mut r) = input();
        Vowel::new().process(&mut begin_wet(), &mut l, &mut r, 0.6, 0.4, 0.8, FS);
        assert_eq!(hash(&l, &r), 0xf652490332f0c27c);
        assert_eq!(l[0], 0.0);
        assert_eq!(r[100], 0.0343693793);
    }

    #[test]
    fn ring_matches_cpp() {
        let (mut l, mut r) = input();
        Ring::new().process(&mut begin_wet(), &mut l, &mut r, 0.6, 0.8, FS);
        assert_eq!(hash(&l, &r), 0x0905acb1207d087b);
        assert_eq!(l[0], 0.0);
        assert_eq!(r[100], 0.104212224);
    }

    // The delay-based algorithms need the repeat to happen: 50000 samples (the C++ oracle's length).

    #[test]
    fn flanger_matches_cpp() {
        let (mut l, mut r) = input_n(50000);
        Flanger::new().process(&mut begin_wet(), &mut l, &mut r, 0.6, 0.1, 0.4, 0.8, FS);
        assert_eq!(hash(&l, &r), 0x86773bf44639a4ff);
    }

    #[test]
    fn echo_matches_cpp() {
        let (mut l, mut r) = input_n(50000);
        Echo::new().process(&mut begin_wet(), &mut l, &mut r, 0.6, 0.4, 0.8, 0.5, FS);
        assert_eq!(hash(&l, &r), 0x2d762c38a68753d5);
    }

    #[test]
    fn stereo_matches_cpp() {
        let (mut l, mut r) = input_n(50000);
        Stereo::new().process(&mut begin_wet(), &mut l, &mut r, 0.6, 0.4, 0.8, FS);
        assert_eq!(hash(&l, &r), 0x5b0b93005e730a72);
    }

    #[test]
    fn stutter_matches_cpp() {
        let (mut l, mut r) = input_n(50000);
        Stutter::new().process(&mut begin_wet(), &mut l, &mut r, 0.8, 0.5, FS);
        assert_eq!(hash(&l, &r), 0x1a10f90e178df663);
    }

    #[test]
    fn reverb_matches_cpp() {
        let (mut l, mut r) = input_n(60000);
        let mut rev = Reverb::new();
        rev.prepare(FS);
        rev.configure(0.6, 0.4);
        for i in 0..l.len() {
            let (out_l, out_r) = rev.tick(l[i], r[i]);
            l[i] += out_l;
            r[i] += out_r;
        }
        assert_eq!(hash(&l, &r), 0x5b7ba111a049a4b4);
    }

    fn close(a: f64, b: f64) {
        assert!((a - b).abs() <= 1e-9 * b.abs().max(1.0), "{a} vs {b}");
    }

    #[test]
    fn block_params_match_cpp() {
        use lynx_dsp::effects::Effect;
        let mut p = [0.0f32; 192];
        p[TYPE] = 0.6;
        p[WET_MIX] = 0.7;
        p[PARAM_X] = 0.7;
        p[PARAM_Y] = 0.2;
        p[MOD_RATE] = 0.4;
        p[TEMPO_REDUCE] = 0.25;
        p[MOD_X] = 0.3;
        p[MOD_Y] = 0.7;
        p[MOD_SHAPE] = 0.6;
        p[INPUT_LEVEL] = 0.8;
        p[OUTPUT_GAIN] = 0.3;
        let mut fx = Effector::new();
        fx.set_song_position(1.7 * 960.0);
        let bp = fx.block_params(&p, 133.0);
        assert_eq!(bp.kind, 7);
        close(bp.x as f64, 0.69999998807907104);
        close(bp.y as f64, 0.20000000298023224);
        close(bp.wet as f64, 0.69999998807907104);
        close(bp.in_gain as f64, 0.64000004529953003);
        close(bp.out_gain as f64, 0.33113113045692444);
        close(bp.beats, 0.28125);
        close(bp.period_seconds, 0.12687969924812031);
        close(bp.phase, 0.044444444444444287);
        close(bp.lfo as f64, 0.91111111640930176);
        close(bp.mx as f64, 0.5542222261428833);
        close(bp.my as f64, 0.34577775001525879);
    }

    fn identity_params(kind: i32) -> EffectParams {
        let mut p = [0.0f32; 192];
        p[TYPE] = kind as f32 / 11.0;
        p[WET_MIX] = 1.0;
        p[PARAM_X] = 0.5;
        p[PARAM_Y] = 0.5;
        p[MOD_RATE] = 0.5;
        p[INPUT_LEVEL] = 1.0;
        p[OUTPUT_GAIN] = 0.5; // unity
        p
    }

    #[test]
    fn dispatch_routes_to_the_algorithm() {
        use lynx_dsp::effects::Effect;
        // Distort (type 0) and Ring (type 11) compared with their direct engines; the wrapper's
        // gains are unity and the LFO is 0 at song position 0.
        for (kind, direct) in [
            (0, (|w: &mut Wet, l: &mut [f32], r: &mut [f32]| Distort::new().process(w, l, r, 0.5, 0.5, 1.0)) as fn(&mut Wet, &mut [f32], &mut [f32])),
            (11, |w: &mut Wet, l: &mut [f32], r: &mut [f32]| Ring::new().process(w, l, r, 0.5, 1.0, FS)),
        ] {
            let p = identity_params(kind);
            let mut fx = Effector::new();
            fx.prepare(FS);
            let (mut l, mut r) = input_n(256);
            let (mut dl, mut dr) = (l.clone(), r.clone());
            fx.process(&mut l, &mut r, 256, &p, 120.0);
            let mut w = Wet::new();
            w.begin(1.0);
            direct(&mut w, &mut dl, &mut dr);
            assert_eq!(l, dl);
            assert_eq!(r, dr);
        }
    }

    #[test]
    fn kilohearts_law_wiring() {
        use lynx_dsp::effects::Effect;
        use lynx_dsp::kilohearts_dsp::{law_code, law_latency, law_of, law_value, Law, LAW_PARAM};
        assert_eq!(Effector::new().latency_samples(), 0);
        let comb = law_code(Law::Comb);
        let fx = Effector::with_kilohearts(comb, true);
        assert_eq!(fx.latency_samples(), law_latency(Law::Comb));
        assert_eq!(fx.latency_samples(), 7);
        assert_eq!(law_of(law_value(Law::Comb)), Law::Comb);
        // the hidden law takes the Kilohearts path: still finite and no panic
        let mut fx = Effector::with_kilohearts(comb, true);
        fx.prepare(FS);
        let mut p = identity_params(11);
        p[LAW_PARAM] = law_value(Law::Comb);
        let (mut l, mut r) = input_n(256);
        fx.process(&mut l, &mut r, 256, &p, 120.0);
        assert!(l.iter().chain(r.iter()).all(|v| v.is_finite()));
    }
}

//! Port of `src/core/PocketFxB.cpp`:
//! Pocket Wow & Flutter (FLM module 43), Pocket Phaser (FLM module 14),
//! Pocket Flanger (FLM module 13), and Pocket Tremolo (FLM module 46).

use std::any::Any;

use lynx_dsp::effects::{Effect, EffectParams};

use crate::pocket_fx::tape::Tape;
use crate::pocket_fx_a::grid::TickGrid;

pub const WOW_FLUTTER_PARAMS: usize = 10;
pub const PHASER_PARAMS: usize = 9;
pub const FLANGER_PARAMS: usize = 11;
pub const TREMOLO_PARAMS: usize = 11;

const PPQ: f64 = 960.0;
const TWO_PI: f64 = 6.283185307179586;
const HALF_PI: f64 = 1.5707963267948966;

const BEATS_10: [f64; 10] = [0.125, 0.25, 0.375, 0.5, 0.75, 1.0, 2.0, 4.0, 8.0, 16.0];
const BEATS_13: [f64; 13] = [0.25, 0.375, 0.5, 0.75, 1.0, 2.0, 4.0, 8.0, 16.0, 32.0, 64.0, 128.0, 256.0];

fn frac(x: f64) -> f64 {
    x - (x as i64) as f64
}
fn index_10(v: f32) -> usize {
    ((9.0 * v) as i32).clamp(0, 9) as usize
}
fn index_13(v: f32) -> usize {
    ((12.0 * v) as i32).clamp(0, 12) as usize
}
fn percent(v: f32) -> String {
    format!("{:.0} %", v as f64 * 100.0)
}
fn on_off(v: f32) -> String {
    if v >= 0.5 {
        "On".into()
    } else {
        "Off".into()
    }
}
fn shape_name(v: f32) -> &'static str {
    const NAMES: [&str; 3] = ["Sine", "Saw", "Square"];
    NAMES[(2.0 * v).round().clamp(0.0, 2.0) as usize]
}
fn label_10(v: f32) -> &'static str {
    const NAMES: [&str; 10] = [
        "1/8", "1/4", "3/8", "1/2", "3/4", "beat", "2 beats", "4 beats", "8 beats", "16 beats",
    ];
    NAMES[index_10(v)]
}
fn label_13(v: f32) -> &'static str {
    const NAMES: [&str; 13] = [
        "1/4", "3/8", "1/2", "3/4", "1/1", "2/1", "4/1", "8/1", "1 bar", "2 bars", "4 bars", "8 bars", "16 bars",
    ];
    NAMES[index_13(v)]
}

#[derive(Clone, Copy)]
struct LfoF {
    shape: i32,
    out: f32,
    ph: f64,
    off: f64,
    inc: f64,
    mult: f64,
    beats: f64,
    p_bend: f64,
    sm: f64,
    s_skew: f64,
    w_width: f64,
    shape_p: f64,
    shape_e: f64,
}

impl Default for LfoF {
    fn default() -> Self {
        Self {
            shape: 0,
            out: 0.0,
            ph: 0.0,
            off: 0.0,
            inc: 0.0,
            mult: 1.0,
            beats: 0.0,
            p_bend: 0.0,
            sm: 0.0,
            s_skew: 0.5,
            w_width: 0.0,
            shape_p: 0.0,
            shape_e: 1.0,
        }
    }
}

impl LfoF {
    fn clear(&mut self) {
        self.ph = 0.0;
        self.off = 0.0;
        self.inc = 0.0;
        self.out = 0.0;
        self.mult = 1.0;
    }

    fn tick(&mut self, n: i32) {
        let p = (self.ph + self.off) % 1.0;
        match self.shape {
            0 => self.out = (TWO_PI * p).sin() as f32,
            1 => self.out = (2.0 * p - 1.0) as f32,
            2 => self.out = if p > 0.5 { 1.0 } else { -1.0 },
            3 => {
                let tri = ((1.0 - p) / (1.0 - self.s_skew)).min(p / self.s_skew);
                let k = 1.0 / (1.0 - self.w_width.abs());
                let u = ((2.0 * tri - 1.0) * k - k * self.w_width).clamp(-1.0, 1.0);
                if self.p_bend != self.shape_p {
                    self.shape_p = self.p_bend;
                    self.shape_e = 16.0f32.powf(self.p_bend as f32) as f64;
                }
                let b = if self.shape_e == 1.0 {
                    u.abs()
                } else {
                    u.abs().powf(self.shape_e)
                };
                let x = if u >= 0.0 { b } else { -b };
                self.out = ((x * HALF_PI).sin() * self.sm + (1.0 - self.sm) * x) as f32;
            }
            _ => {}
        }
        let t = n as f64 * self.inc + self.ph;
        self.ph = t - (t as i64) as f64;
    }

    fn free_rate(&mut self, hz: f64, fs: f64) {
        self.inc = hz / fs;
    }

    fn synced(&mut self, bpm: f64, fs: f64, song_beats: f64) {
        let len = self.beats * self.mult;
        let period = if bpm > 0.0 { len * 60.0 / bpm } else { 0.0 };
        self.inc = if period * fs != 0.0 { 1.0 / (period * fs) } else { 0.0 };
        if song_beats >= 0.0 && len > 0.0 {
            self.ph = frac(song_beats / len);
        }
    }
}

#[derive(Clone, Copy)]
struct Changes<const N: usize> {
    last: [f32; N],
    loaded: bool,
}

impl<const N: usize> Default for Changes<N> {
    fn default() -> Self {
        Self { last: [0.0; N], loaded: false }
    }
}

impl<const N: usize> Changes<N> {
    fn apply<F: FnMut(usize, f32)>(&mut self, p: &EffectParams, mut set: F) {
        for k in 0..N {
            if !self.loaded || p[k] != self.last[k] {
                self.last[k] = p[k];
                set(k, p[k]);
            }
        }
        self.loaded = true;
    }
}

// ------------------------------------------------------------------------------------------------------ Wow & Flutter
pub struct WowFlutter {
    fs: f64,
    song_beats: f64,
    grid: TickGrid,
    changes: Changes<WOW_FLUTTER_PARAMS>,
    buf_l: Vec<f32>,
    buf_r: Vec<f32>,
    mask: usize,
    w: usize,
    wd: f32,
    fd: f32,
    c: f32,
    wow: LfoF,
    fl: LfoF,
    wow_hz: f32,
    fl_hz: f32,
    wow_amt: f32,
    fl_amt: f32,
    r_amt: f32,
    raw_random: f32,
    wow_amt_s: f32,
    fl_amt_s: f32,
    rate_s: f32,
    rate_t: f32,
    r_amt_s: f32,
    wow_beats: f64,
    fl_beats: f64,
    interval: f64,
    clock: i64,
    last_pick: i64,
    sync_index: usize,
    sync: bool,
    rng: u32,
}

impl Default for WowFlutter {
    fn default() -> Self {
        Self::new()
    }
}

impl WowFlutter {
    pub fn new() -> Self {
        Self {
            fs: 44100.0,
            song_beats: -1.0,
            grid: TickGrid::default(),
            changes: Changes::default(),
            buf_l: Vec::new(),
            buf_r: Vec::new(),
            mask: 0,
            w: 0,
            wd: 0.0,
            fd: 0.0,
            c: 0.0,
            wow: LfoF::default(),
            fl: LfoF::default(),
            wow_hz: 1.0,
            fl_hz: 6.0,
            wow_amt: 0.0,
            fl_amt: 0.0,
            r_amt: 0.0,
            raw_random: 0.0,
            wow_amt_s: 0.0,
            fl_amt_s: 0.0,
            rate_s: 0.0,
            rate_t: 0.0,
            r_amt_s: 0.0,
            wow_beats: 0.25,
            fl_beats: 0.125,
            interval: 100.0,
            clock: 0,
            last_pick: 0,
            sync_index: 1,
            sync: false,
            rng: 0x2545f491,
        }
    }

    fn do_prepare(&mut self, sample_rate: f64) {
        self.fs = if sample_rate > 0.0 { sample_rate } else { 44100.0 };
        let size = 1usize << ((0.145f32 * self.fs as f32).log2().ceil() as u32);
        self.buf_l = vec![0.0; size];
        self.buf_r = vec![0.0; size];
        self.mask = size - 1;
        self.wd = (0.142 * self.fs) as f32;
        self.fd = (0.003 * self.fs) as f32;
        self.c = (1.0 - 44.1 / self.fs) as f32;
        self.reset();
    }

    fn set(&mut self, k: usize, v: f32, p: &EffectParams, bpm: f64) {
        const HOST_FLAG: bool = true;
        self.sync_index = index_10(p[1]);
        match k {
            0 => {
                self.wow_hz = 0.1 + 4.9 * v;
                self.pick(HOST_FLAG);
            }
            1 => {
                self.wow.clear();
                self.wow_beats = BEATS_10[index_10(v)];
            }
            2 => {
                self.wow_amt = ((5.0 * v).exp() - 1.0) * 0.006783654906304231;
                if HOST_FLAG {
                    self.pick(true);
                }
            }
            3 => self.fl_hz = 5.0 + 15.0 * v,
            4 => self.fl_beats = BEATS_10[index_10(v)],
            5 => self.fl_amt = v,
            6 => {
                let on = v > 0.5;
                if on && !self.sync {
                    self.wow_beats = BEATS_10[index_10(p[1])];
                    self.fl_beats = BEATS_10[index_10(p[4])];
                }
                self.sync = on;
                self.pick(false);
            }
            7 => {
                self.interval = 1.0 / (0.1 + 9.9 * v as f64);
                self.last_pick = self.clock;
            }
            8 => {
                const R: [f64; 10] = [7.5, 15.0, 22.5, 30.0, 45.0, 60.0, 120.0, 240.0, 480.0, 960.0];
                let b = bpm as i32;
                self.interval = if b > 0 { R[index_10(v)] / b as f64 } else { 0.0 };
                self.last_pick = self.clock;
                self.wow.clear();
            }
            9 => {
                self.r_amt = v;
                self.raw_random = v;
                self.pick(HOST_FLAG);
            }
            _ => {}
        }
    }

    fn uniform(&mut self, lo: f32, hi: f32) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        lo + (self.rng >> 8) as f32 * (1.0 / 16777216.0) * (hi - lo)
    }

    fn pick(&mut self, glide: bool) {
        if !self.sync {
            let rate = self.wow_hz;
            let lo = if rate == 0.1 { rate } else { 0.1 + (rate - 0.1) * (1.0 - self.r_amt_s) };
            let hi = if rate == 5.0 { rate } else { rate + (5.0 - rate) * self.r_amt_s };
            self.rate_t = self.uniform(lo, hi);
            if !glide {
                self.rate_s = self.rate_t;
            }
        } else {
            let i = self.sync_index;
            let (lo, hi) = if i == 0 {
                (0.0, 9.0 * self.r_amt_s)
            } else if i == 9 {
                (9.0 * (1.0 - self.r_amt_s), 9.0)
            } else {
                (i as f32 * (1.0 - self.r_amt_s), (9 - i) as f32 * self.r_amt_s + i as f32)
            };
            let j = self.uniform(lo, hi).trunc() as i32;
            self.wow_beats = if (0..=9).contains(&j) { BEATS_10[j as usize] } else { 0.125 };
        }
        self.last_pick = self.clock;
    }

    fn start_call(&mut self, beats: f64, bpm: f64) {
        if !self.sync {
            self.wow.free_rate(self.rate_s as f64, self.fs);
            self.fl.free_rate(self.fl_hz as f64, self.fs);
            return;
        }
        self.wow.beats = self.wow_beats;
        self.fl.beats = self.fl_beats;
        self.wow.synced(bpm, self.fs, if self.raw_random == 0.0 { beats } else { -1.0 });
        self.fl.synced(bpm, self.fs, beats);
    }

    fn run(&mut self, left: &mut [f32], right: &mut [f32]) {
        let g = 1.0 - self.c;
        for i in 0..left.len() {
            if (self.clock - self.last_pick) as f64 / self.fs >= self.interval {
                self.pick(true);
            }
            self.buf_l[self.w] = left[i];
            self.buf_r[self.w] = right[i];
            self.w = (self.w + 1) & self.mask;
            self.wow_amt_s = g * self.wow_amt + self.c * self.wow_amt_s;
            let mut d1 = (self.wow.out + 1.0) * self.wd * self.wow_amt_s * 0.5;
            d1 = d1.min(self.wd);
            if !(d1 > 0.0) {
                d1 = 0.0;
            }
            self.fl_amt_s = g * self.fl_amt + self.c * self.fl_amt_s;
            let mut d = (self.fl.out + 1.0) * self.fd * self.fl_amt_s * 0.5 + d1;
            d = d.min(d1 + self.fd);
            if !(d > d1) {
                d = d1;
            }
            let k = d as usize;
            let f = d - k as f32;
            let a = self.w.wrapping_sub(k).wrapping_sub(2) & self.mask;
            let b = self.w.wrapping_sub(k).wrapping_sub(1) & self.mask;
            left[i] = f * self.buf_l[a] + (1.0 - f) * self.buf_l[b];
            right[i] = f * self.buf_r[a] + (1.0 - f) * self.buf_r[b];
            self.wow.tick(1);
            self.fl.tick(1);
            self.rate_s = g * self.rate_t + self.c * self.rate_s;
            self.r_amt_s = g * self.r_amt + self.c * self.r_amt_s;
            self.clock += 1;
        }
    }
}

impl Effect for WowFlutter {
    fn prepare(&mut self, sample_rate: f64) {
        self.do_prepare(sample_rate);
    }

    fn reset(&mut self) {
        self.buf_l.fill(0.0);
        self.buf_r.fill(0.0);
        self.w = 0;
        self.last_pick = self.clock;
        self.grid.reset();
    }

    fn set_song_position(&mut self, ticks: f64) {
        self.song_beats = ticks / PPQ;
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, p: &EffectParams, bpm: f64) {
        if self.buf_l.is_empty() {
            self.do_prepare(self.fs);
        }
        let mut changes = self.changes;
        changes.apply(p, |k, v| self.set(k, v, p, bpm));
        self.changes = changes;
        let block = self.grid.begin(self.song_beats, bpm, self.fs, n);
        block.for_each(|at, m, beats, continuing| {
            if !continuing {
                self.start_call(beats, bpm);
            }
            self.run(&mut left[at..at + m], &mut right[at..at + m]);
        });
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

// ------------------------------------------------------------------------------------------------------------- Phaser
#[derive(Clone, Copy, Default)]
struct PhaserChannel {
    s: [f32; 6],
    y: f32,
}

pub struct Phaser {
    fs: f64,
    song_beats: f64,
    beats: f64,
    grid: TickGrid,
    lfo: LfoF,
    ch: [PhaserChannel; 2],
    lo: f32,
    hi: f32,
    depth: f32,
    fb: f32,
    base: f32,
    mix: f32,
    rate_hz: f32,
    st: f32,
    sync: bool,
}

impl Default for Phaser {
    fn default() -> Self {
        Self::new()
    }
}

impl Phaser {
    pub fn new() -> Self {
        Self {
            fs: 44100.0,
            song_beats: -1.0,
            beats: 0.375,
            grid: TickGrid::default(),
            lfo: LfoF::default(),
            ch: [PhaserChannel::default(); 2],
            lo: 0.0,
            hi: 0.0,
            depth: 0.0,
            fb: 0.0,
            base: 0.0,
            mix: 0.0,
            rate_hz: 0.1,
            st: 0.0,
            sync: true,
        }
    }

    fn coef(&self, o: f32) -> f32 {
        let c = ((self.depth * o + self.base) * (self.hi - self.lo) + self.lo)
            .min(self.hi)
            .max(self.lo);
        (1.0 - c) / (1.0 + c)
    }

    fn stage(c: &mut PhaserChannel, fb: f32, mix: f32, x: f32, a: f32) -> f32 {
        let mut u = (x as f64 + 1e-30) as f32 + fb * c.y;
        for s in &mut c.s {
            let y = *s - a * u;
            *s = a * y + u;
            u = y;
        }
        c.y = u;
        x + mix * u
    }

    fn run(&mut self, left: &mut [f32], right: &mut [f32]) {
        for i in 0..left.len() {
            let (a_l, a_r) = if self.st == 0.0 {
                self.lfo.tick(1);
                let a = self.coef(self.lfo.out);
                (a, a)
            } else {
                let phi = self.lfo.ph;
                self.lfo.tick(1);
                let o_l = self.lfo.out;
                let next = self.lfo.ph;
                self.lfo.ph = frac(phi + self.st as f64);
                self.lfo.tick(1);
                let o_r = self.lfo.out;
                self.lfo.ph = next;
                (self.coef(o_l), self.coef(o_r))
            };
            let xr = right[i];
            left[i] = Self::stage(&mut self.ch[0], self.fb, self.mix, left[i], a_l);
            right[i] = Self::stage(&mut self.ch[1], self.fb, self.mix, xr, a_r);
        }
    }
}

impl Effect for Phaser {
    fn prepare(&mut self, sample_rate: f64) {
        self.fs = if sample_rate > 0.0 { sample_rate } else { 44100.0 };
        self.lo = (50.0 / self.fs) as f32;
        self.hi = ((16000.0 / self.fs) as f32).min(0.499);
        self.reset();
    }

    fn reset(&mut self) {
        self.ch = [PhaserChannel::default(); 2];
        self.grid.reset();
    }

    fn set_song_position(&mut self, ticks: f64) {
        self.song_beats = ticks / PPQ;
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, p: &EffectParams, bpm: f64) {
        self.beats = BEATS_13[index_13(p[0])];
        self.depth = 0.25 * p[1] * p[1] * p[1];
        self.fb = 0.95 * p[2];
        self.base = p[3] * p[3];
        self.mix = p[4] * p[4];
        self.sync = p[5] != 0.0;
        let s = p[6] as f64;
        self.rate_hz = (9.9 * s * s * s + 0.1) as f32;
        self.lfo.shape = ((2.0 * p[7]).round() as i32).clamp(0, 2);
        self.st = 0.5 * p[8];
        let block = self.grid.begin(self.song_beats, bpm, self.fs, n);
        block.for_each(|at, m, song_at, continuing| {
            if !continuing {
                if self.sync {
                    self.lfo.beats = self.beats;
                    self.lfo.synced(bpm, self.fs, song_at);
                } else {
                    self.lfo.free_rate(self.rate_hz as f64, self.fs);
                }
            }
            self.run(&mut left[at..at + m], &mut right[at..at + m]);
        });
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

// ------------------------------------------------------------------------------------------------------------ Flanger
pub struct Flanger {
    fs: f64,
    song_beats: f64,
    beats: f64,
    grid: TickGrid,
    lfo: LfoF,
    tapes: [Tape; 2],
    rate_hz: f32,
    h_a: f32,
    half: f32,
    st: f32,
    wet: f32,
    sync: bool,
}

impl Default for Flanger {
    fn default() -> Self {
        Self::new()
    }
}

impl Flanger {
    pub fn new() -> Self {
        Self {
            fs: 44100.0,
            song_beats: -1.0,
            beats: 1.0,
            grid: TickGrid::default(),
            lfo: LfoF::default(),
            tapes: [Tape::default(), Tape::default()],
            rate_hz: 1.0,
            h_a: 0.0,
            half: 0.0,
            st: 0.0,
            wet: 0.0,
            sync: false,
        }
    }

    fn do_prepare(&mut self, sample_rate: f64) {
        self.fs = if sample_rate > 0.0 { sample_rate } else { 44100.0 };
        let size = 4.max((self.fs * 0.005) as i32);
        for t in &mut self.tapes {
            t.allocate(size);
            t.set_delay(0.5);
        }
        self.reset();
    }

    fn position(&self, o: f32) -> f32 {
        (0.5 * o * self.h_a + self.half).clamp(0.0, 1.0)
    }

    fn run(&mut self, left: &mut [f32], right: &mut [f32]) {
        for i in 0..left.len() {
            let (x_l, x_r) = if self.st == 0.0 {
                self.lfo.tick(1);
                let x = self.position(self.lfo.out);
                (x, x)
            } else {
                let phi = self.lfo.ph;
                self.lfo.tick(1);
                let o_l = self.lfo.out;
                let next = self.lfo.ph;
                self.lfo.ph = frac(phi + self.st as f64);
                self.lfo.tick(1);
                let o_r = self.lfo.out;
                self.lfo.ph = next;
                (self.position(o_l), self.position(o_r))
            };
            self.tapes[0].set_delay(x_l as f64);
            self.tapes[1].set_delay(x_r as f64);
            let (in_l, in_r) = (left[i], right[i]);
            let e_l = self.tapes[0].tick(in_l);
            let e_r = self.tapes[1].tick(in_r);
            left[i] = in_l + e_l * self.wet;
            right[i] = in_r + e_r * self.wet;
        }
    }
}

impl Effect for Flanger {
    fn prepare(&mut self, sample_rate: f64) {
        self.do_prepare(sample_rate);
    }

    fn reset(&mut self) {
        for t in &mut self.tapes {
            t.clear();
        }
        self.grid.reset();
    }

    fn set_song_position(&mut self, ticks: f64) {
        self.song_beats = ticks / PPQ;
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, p: &EffectParams, bpm: f64) {
        if self.tapes[0].w.points.is_empty() {
            self.do_prepare(self.fs);
        }
        self.beats = BEATS_13[index_13(p[0])];
        self.sync = p[1] != 0.0;
        let s = p[2] as f64;
        self.rate_hz = (9.9 * s * s * s + 0.1) as f32;
        self.lfo.shape = ((2.0 * p[3]).round() as i32).clamp(0, 2);
        let h = 0.5 * (p[5] * p[5]);
        self.h_a = h * p[4];
        self.half = h;
        let fb = if p[7] != 0.0 { -p[6] } else { p[6] };
        for t in &mut self.tapes {
            t.fb = fb;
        }
        self.st = 0.5 * p[8];
        let m = p[9] * p[9];
        self.wet = if p[10] != 0.0 { -m } else { m };
        let block = self.grid.begin(self.song_beats, bpm, self.fs, n);
        block.for_each(|at, len, song_at, continuing| {
            if !continuing {
                if self.sync {
                    self.lfo.beats = self.beats;
                    self.lfo.synced(bpm, self.fs, song_at);
                } else {
                    self.lfo.free_rate(self.rate_hz as f64, self.fs);
                }
            }
            self.run(&mut left[at..at + len], &mut right[at..at + len]);
        });
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

// ------------------------------------------------------------------------------------------------------------ Tremolo
pub struct Tremolo {
    fs: f64,
    song_beats: f64,
    stored_beats: f64,
    grid: TickGrid,
    changes: Changes<TREMOLO_PARAMS>,
    lfo: [LfoF; 2],
    c_r: f32,
    c_g: f32,
    rate_t: f32,
    rate_s: f32,
    z_l: f32,
    z_r: f32,
    g_max: f32,
    g_min: f32,
    po: f32,
    so: f32,
    sync: bool,
}

impl Default for Tremolo {
    fn default() -> Self {
        Self::new()
    }
}

impl Tremolo {
    pub fn new() -> Self {
        let mut lfo = [LfoF::default(), LfoF::default()];
        lfo[0].shape = 3;
        lfo[1].shape = 3;
        Self {
            fs: 44100.0,
            song_beats: -1.0,
            stored_beats: 0.125,
            grid: TickGrid::default(),
            changes: Changes::default(),
            lfo,
            c_r: 0.0,
            c_g: 0.0,
            rate_t: 1.0,
            rate_s: 0.0,
            z_l: 0.0,
            z_r: 0.0,
            g_max: 1.0,
            g_min: 0.0,
            po: 0.0,
            so: 0.0,
            sync: false,
        }
    }

    fn set(&mut self, k: usize, v: f32) {
        match k {
            0 => self.rate_t = 0.1 + 19.9 * v,
            1 => {
                self.stored_beats = BEATS_10[index_10(v)];
                for l in &mut self.lfo {
                    l.clear();
                }
            }
            2 => {
                self.g_max = v;
                if v < self.g_min {
                    self.g_min = v;
                }
            }
            3 => {
                self.g_min = v;
                if v > self.g_max {
                    self.g_max = v;
                }
            }
            4 => self.po = v,
            5 => self.so = v,
            6 => self.sync = v > 0.5,
            7 => {
                for l in &mut self.lfo {
                    l.p_bend = (2.0 * v - 1.0) as f64;
                }
            }
            8 => {
                for l in &mut self.lfo {
                    l.sm = (0.998 * v + 0.001) as f64;
                }
            }
            9 => {
                for l in &mut self.lfo {
                    l.s_skew = (0.998 * v + 0.001) as f64;
                }
            }
            10 => {
                for l in &mut self.lfo {
                    l.w_width = (0.999 - 1.998 * v) as f64;
                }
            }
            _ => {}
        }
    }

    fn gain(&self, o: f32) -> f32 {
        ((o + 1.0) * (self.g_max - self.g_min) * 0.495 + self.g_min).clamp(self.g_min, self.g_max)
    }

    fn run(&mut self, left: &mut [f32], right: &mut [f32]) {
        let k_g = 1.0 - self.c_g;
        let k_r = 1.0 - self.c_r;
        for i in 0..left.len() {
            self.z_l = k_g * self.gain(self.lfo[0].out) + self.c_g * self.z_l;
            self.z_r = k_g * self.gain(self.lfo[1].out) + self.c_g * self.z_r;
            let xr = right[i];
            left[i] *= self.z_l;
            right[i] = self.z_r * xr;
            self.lfo[0].tick(1);
            self.lfo[1].tick(1);
            self.rate_s = k_r * self.rate_t + self.c_r * self.rate_s;
        }
    }
}

impl Effect for Tremolo {
    fn prepare(&mut self, sample_rate: f64) {
        self.fs = if sample_rate > 0.0 { sample_rate } else { 44100.0 };
        self.c_r = (1.0 - 44.1 / self.fs) as f32;
        self.c_g = (-2094.395084187993 / self.fs).exp() as f32;
        self.reset();
    }

    fn reset(&mut self) {
        for l in &mut self.lfo {
            l.clear();
        }
        self.grid.reset();
    }

    fn set_song_position(&mut self, ticks: f64) {
        self.song_beats = ticks / PPQ;
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, p: &EffectParams, bpm: f64) {
        let mut changes = self.changes;
        changes.apply(p, |k, v| self.set(k, v));
        self.changes = changes;
        let block = self.grid.begin(self.song_beats, bpm, self.fs, n);
        block.for_each(|at, m, song_at, continuing| {
            if !continuing {
                for l in &mut self.lfo {
                    if self.sync {
                        l.beats = self.stored_beats;
                        l.synced(bpm, self.fs, song_at);
                    } else {
                        l.free_rate(self.rate_s as f64, self.fs);
                    }
                }
                self.lfo[0].off = self.po as f64;
                self.lfo[1].off = self.po as f64 + self.so as f64;
            }
            self.run(&mut left[at..at + m], &mut right[at..at + m]);
        });
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

// ------------------------------------------------------------------------------------------------ factories & texts
pub fn make_wow_flutter() -> Box<dyn Effect> {
    Box::new(WowFlutter::new())
}
pub fn make_phaser() -> Box<dyn Effect> {
    Box::new(Phaser::new())
}
pub fn make_flanger() -> Box<dyn Effect> {
    Box::new(Flanger::new())
}
pub fn make_tremolo() -> Box<dyn Effect> {
    Box::new(Tremolo::new())
}

pub fn wow_flutter_param_text(param: i32, v: f32) -> String {
    match param {
        0 => format!("{:.2} Hz", (0.1 + 4.9 * v) as f64),
        1 | 4 | 8 => label_10(v).into(),
        3 => format!("{:.2} Hz", (5.0 + 15.0 * v) as f64),
        6 => on_off(v),
        7 => format!("{:.1} Hz", (0.1 + 9.9 * v) as f64),
        _ => percent(v),
    }
}

pub fn phaser_param_text(param: i32, v: f32) -> String {
    match param {
        0 => label_13(v).into(),
        3 => format!("{:.0} Hz", (15950.0 * v * v + 50.0) as f64),
        5 => on_off(v),
        6 => format!("{:.2} Hz", 9.9 * (v as f64) * (v as f64) * (v as f64) + 0.1),
        7 => shape_name(v).into(),
        _ => percent(v),
    }
}

pub fn flanger_param_text(param: i32, v: f32) -> String {
    match param {
        0 => label_13(v).into(),
        1 | 7 | 10 => on_off(v),
        2 => format!("{:.2} Hz", 9.9 * (v as f64) * (v as f64) * (v as f64) + 0.1),
        3 => shape_name(v).into(),
        5 => format!("{:.2} ms", (2.5 * v * v) as f64),
        _ => percent(v),
    }
}

pub fn tremolo_param_text(param: i32, v: f32) -> String {
    match param {
        0 => format!("{:.2} Hz", (0.1 + 19.9 * v) as f64),
        1 => label_10(v).into(),
        4 | 5 => format!("{:.2}", (360.0 * v) as f64),
        6 => on_off(v),
        7 | 8 | 10 => format!("{:.0}", (100.0 * v) as f64),
        9 => format!("{:.0}", (200.0 * v - 100.0) as f64),
        _ => percent(v),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WOW_DEFAULTS: [f32; 10] = [0.184564, 0.2, 0.25, 0.066818, 0.1, 0.25, 0.0, 0.08952, 0.8, 0.25];
    const PHASER_DEFAULTS: [f32; 9] = [0.112222, 0.25, 0.1, 0.25, 1.0, 1.0, 0.0, 0.0, 1.0];
    const FLANGER_DEFAULTS: [f32; 11] = [0.4, 0.0, 0.55, 0.0, 1.0, 0.25, 0.75, 1.0, 0.0, 1.0, 1.0];
    const TREMOLO_DEFAULTS: [f32; 11] = [0.045467, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.5, 1.0, 0.5, 0.5];

    fn run(
        mut fx: Box<dyn Effect>,
        defaults: &[f32],
        values: &[(usize, f32)],
        inp: Vec<[f32; 2]>,
    ) -> Vec<[f32; 2]> {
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

    fn impulse(n: usize, a: f32) -> Vec<[f32; 2]> {
        let mut x = vec![[0.0, 0.0]; n];
        x[0] = [a, a];
        x
    }

    fn near(a: f64, b: f64, tol: f64) -> bool {
        (a - b).abs() <= tol
    }

    #[test]
    fn pocket_wow_flutter() {
        let fs = 48000.0;
        let c = (1.0 - 44.1 / fs) as f32 as f64;
        {
            let o = run(make_wow_flutter(), &WOW_DEFAULTS, &[(2, 0.0), (5, 0.0)], vec![[0.3, -0.7], [0.1, 0.2]]);
            assert_eq!(o, vec![[0.3, -0.7], [0.1, 0.2]]);
        }
        {
            let o = run(make_wow_flutter(), &WOW_DEFAULTS, &[(2, 0.0), (5, 1.0)], vec![[0.5, 0.5]]);
            let d = 0.003 * fs * (1.0 - c) * 0.5;
            assert!(near(o[0][0] as f64, 0.5 * (1.0 - d), 1e-6));
        }
        {
            let ramp: Vec<[f32; 2]> = (0..4001).map(|i| [i as f32 * 1e-5, i as f32 * 1e-5]).collect();
            let o = run(make_wow_flutter(), &WOW_DEFAULTS, &[(0, 0.0), (2, 1.0), (5, 0.0)], ramp);
            for i in [3800usize, 4000] {
                let lfo = (TWO_PI * (i - 1) as f64 * 0.1 / fs).sin();
                let d = (lfo + 1.0) * (0.142 * fs) as f32 as f64 * (1.0 - c.powi(i as i32 + 1)) * 0.5;
                assert!(near(i as f64 - o[i][0] as f64 / 1e-5, d, 0.05));
            }
        }
        {
            let dc = vec![[0.5, -0.5]; 20000];
            let o = run(make_wow_flutter(), &WOW_DEFAULTS, &[], dc);
            assert!(near(o[19999][0] as f64, 0.5, 1e-6) && near(o[19999][1] as f64, -0.5, 1e-6));
        }
        assert_eq!(wow_flutter_param_text(0, 0.184564), "1.00 Hz");
        assert_eq!(wow_flutter_param_text(1, 0.2), "1/4");
        assert_eq!(wow_flutter_param_text(8, 0.8), "4 beats");
        assert_eq!(wow_flutter_param_text(7, 0.08952), "1.0 Hz");
    }

    #[test]
    fn pocket_phaser() {
        let fs = 48000.0;
        let lo = (50.0 / fs) as f32 as f64;
        let hi = (16000.0 / fs) as f32 as f64;
        {
            let cc = 0.0625 * (hi - lo) + lo;
            let a = (1.0 - cc) / (1.0 + cc);
            let o = run(make_phaser(), &PHASER_DEFAULTS, &[], vec![[0.4, -0.2]]);
            assert!(near(o[0][0] as f64, 0.4 * (1.0 + a.powi(6)), 1e-6));
            assert!(near(o[0][1] as f64, -0.2 * (1.0 + a.powi(6)), 1e-6));
        }
        {
            let a = (1.0 - lo) / (1.0 + lo);
            let o = run(make_phaser(), &PHASER_DEFAULTS, &[(1, 1.0), (7, 1.0), (8, 0.0)], vec![[0.4, 0.4]]);
            assert!(near(o[0][0] as f64, 0.4 * (1.0 + a.powi(6)), 1e-6));
        }
        {
            let o = run(make_phaser(), &PHASER_DEFAULTS, &[(4, 0.0)], vec![[0.4, 0.1], [-0.3, 0.2]]);
            assert_eq!(o[1], [-0.3, 0.2]);
        }
        assert_eq!(phaser_param_text(0, 0.112222), "3/8");
        assert_eq!(phaser_param_text(3, 0.25), "1047 Hz");
    }

    #[test]
    fn pocket_flanger() {
        {
            let o = run(
                make_flanger(),
                &FLANGER_DEFAULTS,
                &[(4, 0.0), (5, 1.0), (6, 0.0), (10, 0.0)],
                impulse(400, 1.0),
            );
            let mut at = 0;
            let mut peak = 0.0f32;
            let mut early = 0.0f32;
            for i in 1..400 {
                if o[i][0].abs() > peak.abs() {
                    peak = o[i][0];
                    at = i;
                }
                if i < 119 {
                    early = early.max(o[i][0].abs());
                }
            }
            assert!(o[0][0] == 1.0 && (120..=123).contains(&at) && peak > 0.5 && early == 0.0);
            let late = o[130..400].iter().map(|x| x[0].abs()).fold(0.0f32, f32::max);
            assert_eq!(late, 0.0);
        }
        {
            let o = run(
                make_flanger(),
                &FLANGER_DEFAULTS,
                &[(4, 0.0), (5, 1.0), (6, 0.5), (7, 1.0), (10, 0.0)],
                impulse(400, 1.0),
            );
            let e1: f64 = o[100..180].iter().map(|x| x[0] as f64).sum();
            let e2: f64 = o[200..300].iter().map(|x| x[0] as f64).sum();
            assert!(e1 > 0.9 && near(e2, -0.5 * e1, 0.02));
        }
        {
            let o = run(make_flanger(), &FLANGER_DEFAULTS, &[(9, 0.0)], impulse(300, 0.25));
            assert_eq!(o[0][0], 0.25);
            assert!(o[1..300].iter().all(|x| x[0] == 0.0));
        }
        assert_eq!(flanger_param_text(5, 0.25), "0.16 ms");
        assert_eq!(flanger_param_text(0, 0.4), "1/1");
    }

    #[test]
    fn pocket_tremolo() {
        let cg = (-2094.395084187993f64 / 48000.0).exp() as f32 as f64;
        {
            let o = run(make_tremolo(), &TREMOLO_DEFAULTS, &[], vec![[1.0, 1.0]]);
            assert!(near(o[0][0] as f64, (1.0 - cg) * 0.495, 1e-6));
        }
        {
            let o = run(make_tremolo(), &TREMOLO_DEFAULTS, &[(2, 0.5), (3, 0.5)], vec![[1.0, 1.0]; 2000]);
            assert!(near(o[1999][0] as f64, 0.5, 1e-6));
        }
        {
            let o = run(make_tremolo(), &TREMOLO_DEFAULTS, &[(1, 0.0), (6, 1.0)], vec![[1.0, 1.0]; 1600]);
            let g = |i: usize| ((o[i][0] as f64) - cg * (o[i - 1][0] as f64)) / (1.0 - cg);
            let shape = |u: f64| 0.999 * (u * HALF_PI).sin() + 0.001 * u;
            assert!(near(g(751), 0.495 * (shape(0.0) + 1.0), 2e-4));
            assert!(near(g(1126), 0.495 * (shape(0.5) + 1.0), 2e-4));
            assert!(near(g(1501), 0.495 * (shape(1.0) + 1.0), 2e-4));
        }
        {
            let o = run(
                make_tremolo(),
                &TREMOLO_DEFAULTS,
                &[(1, 0.0), (6, 1.0), (10, 0.75)],
                vec![[1.0, 1.0]; 1600],
            );
            let g = ((o[1200][0] as f64) - cg * (o[1199][0] as f64)) / (1.0 - cg);
            assert!(near(g, 0.99, 2e-4));
        }
        assert_eq!(tremolo_param_text(0, 0.045467), "1.00 Hz");
        assert_eq!(tremolo_param_text(1, 0.0), "1/8");
        assert_eq!(tremolo_param_text(9, 0.5), "0");
    }

    #[test]
    fn pocket_extremes() {
        let mut noise = Vec::with_capacity(20000);
        let mut s: u32 = 1;
        for _ in 0..20000 {
            s = s.wrapping_mul(1664525).wrapping_add(1013904223);
            let x0 = ((s >> 8) as f32 / 8388608.0 - 1.0) * 4.0;
            noise.push([x0, -x0]);
        }
        let cases: [(&dyn Fn() -> Box<dyn Effect>, &[f32]); 4] = [
            (&make_wow_flutter, &WOW_DEFAULTS),
            (&make_phaser, &PHASER_DEFAULTS),
            (&make_flanger, &FLANGER_DEFAULTS),
            (&make_tremolo, &TREMOLO_DEFAULTS),
        ];
        for (make, defaults) in cases {
            for v in [0.0f32, 1.0] {
                let all: Vec<(usize, f32)> = (0..12).map(|k| (k, v)).collect();
                let o = run(make(), defaults, &all, noise.clone());
                assert!(o.iter().all(|x| x[0].is_finite() && x[1].is_finite() && x[0].abs() < 1e4 && x[1].abs() < 1e4));
            }
        }
    }

    fn render_190g(
        mut fx: Box<dyn Effect>,
        defaults: &[f32],
        override_param: Option<(usize, f32)>,
        move_param: Option<(usize, f32)>,
    ) -> Vec<[f32; 2]> {
        fx.prepare(44100.0);
        let mut p = [0.0f32; 192];
        p[..defaults.len()].copy_from_slice(defaults);
        if let Some((k, v)) = override_param {
            p[k] = v;
        }
        let mut l: Vec<f32> = (0..88200).map(|i| 0.4 * ((i as f32) * 0.031).sin()).collect();
        let mut r: Vec<f32> = (0..88200).map(|i| 0.4 * ((i as f32) * 0.047).sin()).collect();
        for done in (0..88200).step_by(441) {
            if let Some((k, v)) = move_param {
                if done == 4410 {
                    p[k] = v;
                }
            }
            fx.process(&mut l[done..done + 441], &mut r[done..done + 441], 441, &p, 120.0);
        }
        l.into_iter().zip(r).map(|(a, b)| [a, b]).collect()
    }

    fn difference(a: &[[f32; 2]], b: &[[f32; 2]], channel: usize) -> f64 {
        a.iter()
            .zip(b)
            .map(|(x, y)| {
                let d = (x[channel] - y[channel]) as f64;
                d * d
            })
            .sum()
    }

    #[test]
    fn tremolo_stereo_offset_moves_the_right_channel_only() {
        let base = render_190g(make_tremolo(), &TREMOLO_DEFAULTS, None, None);
        for v in [0.25f32, 0.5] {
            let out = render_190g(make_tremolo(), &TREMOLO_DEFAULTS, Some((5, v)), None);
            assert_eq!(difference(&base, &out, 0), 0.0);
            assert!(difference(&base, &out, 1) > 1.0);
        }
        let whole = render_190g(make_tremolo(), &TREMOLO_DEFAULTS, Some((5, 1.0)), None);
        assert_eq!(difference(&base, &whole, 1), 0.0);
    }

    #[test]
    fn wow_random_rate_acts_when_moved_not_when_loaded() {
        let base = render_190g(make_wow_flutter(), &WOW_DEFAULTS, None, None);
        let same = render_190g(make_wow_flutter(), &WOW_DEFAULTS, Some((7, 1.0)), None);
        assert_eq!(difference(&base, &same, 0), 0.0);
        assert_eq!(difference(&base, &same, 1), 0.0);
        let moved = render_190g(make_wow_flutter(), &WOW_DEFAULTS, None, Some((7, 1.0)));
        assert!(difference(&base, &moved, 0) > 1e-6);
    }
}

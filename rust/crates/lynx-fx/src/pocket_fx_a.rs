//! Port of `src/core/PocketFxA.cpp` and `src/core/PocketGrid.h`:
//! Pocket Autoduck (FLM module 29), Pocket Chorus (FLM module 11),
//! Pocket Spacer (FLM module 34), and Pocket Stereoizer (FLM module 15).

use std::any::Any;

use lynx_dsp::effects::{Effect, EffectParams};

pub const AUTODUCK_PARAMS: usize = 7;
pub const CHORUS_PARAMS: usize = 4;
pub const SPACER_PARAMS: usize = 7;
pub const STEREOIZER_PARAMS: usize = 5;

const PPQ: f64 = 960.0;
const TWO_PI: f64 = 6.283185307179586;

fn flush(x: f32) -> f32 {
    if x > -1e-15 && x < 1e-15 {
        0.0
    } else {
        x
    }
}

// --------------------------------------------------------------------------------------------------------------- grid
pub mod grid {
    #[derive(Clone, Default)]
    pub struct TickGrid {
        pub free_samples: f64,
        pub expected: f64,
        pub was_playing: bool,
        pub started: bool,
    }

    pub struct Block {
        pub start: f64,
        pub tick_len: f64,
        pub first_beats: f64,
        pub on_grid: bool,
        pub contiguous: bool,
        pub playing: bool,
        pub n: usize,
    }

    impl Block {
        pub fn for_each<F: FnMut(usize, usize, f64, bool)>(&self, mut f: F) {
            if self.tick_len < 1.0 {
                f(0, self.n, if self.playing { self.first_beats } else { -1.0 }, false);
                return;
            }
            let mut beats = self.first_beats;
            let mut continuing = !self.on_grid && self.contiguous;
            let mut done = 0usize;
            while done < self.n {
                let mut k = ((self.start + done as f64) / self.tick_len).floor() as i64;
                let mut next = (k as f64 * self.tick_len + 0.5 - self.start).floor() as isize;
                while next <= done as isize {
                    k += 1;
                    next = (k as f64 * self.tick_len + 0.5 - self.start).floor() as isize;
                }
                let next_u = if next < self.n as isize { next.max(0) as usize } else { self.n };
                let m = next_u - done;
                f(done, m, beats, continuing);
                done += m;
                continuing = false;
                if self.playing {
                    beats = k as f64 / 96.0;
                }
            }
        }
    }

    impl TickGrid {
        pub fn reset(&mut self) {
            self.free_samples = 0.0;
            self.was_playing = false;
            self.started = false;
        }

        pub fn begin(&mut self, song_beats: f64, bpm: f64, fs: f64, n: usize) -> Block {
            let playing = song_beats >= 0.0;
            let tick_len = if bpm >= 1.0 { fs * 60.0 / (bpm * 96.0) } else { 0.0 };
            if tick_len < 1.0 {
                self.started = true;
                return Block {
                    start: 0.0,
                    tick_len,
                    first_beats: song_beats,
                    on_grid: true,
                    contiguous: false,
                    playing,
                    n,
                };
            }
            let mut start = if playing { song_beats * 96.0 * tick_len } else { self.free_samples };
            if (start - start.round()).abs() < 1e-6 {
                start = start.round();
            }
            let k_here = (start / tick_len + 0.5).floor() as i64;
            let on_grid = (k_here as f64 * tick_len + 0.5 - start).floor() as i64 == 0;
            let contiguous = if playing {
                self.was_playing && (start - self.expected).abs() < 0.25
            } else {
                !self.was_playing && self.started
            };
            let first_beats = if !playing {
                -1.0
            } else if on_grid {
                k_here as f64 / 96.0
            } else {
                song_beats
            };
            self.free_samples = if playing { 0.0 } else { (self.free_samples + n as f64) % tick_len };
            self.expected = start + n as f64;
            self.was_playing = playing;
            self.started = true;
            Block {
                start,
                tick_len,
                first_beats,
                on_grid,
                contiguous,
                playing,
                n,
            }
        }
    }
}

// ----------------------------------------------------------------------------------------------------------- Autoduck
pub struct Autoduck {
    fs: f64,
    ph: f64,
    song_beats: f64,
    playing: bool,
    g_prev: f32,
    ducking: f32,
    attack: f32,
    curve: f32,
    time: f32,
    shift: f32,
    hold: f32,
    shape: i32,
    grid: grid::TickGrid,
}

impl Default for Autoduck {
    fn default() -> Self {
        Self::new()
    }
}

impl Autoduck {
    pub fn new() -> Self {
        Self {
            fs: 44100.0,
            ph: 0.0,
            song_beats: -1.0,
            playing: true,
            g_prev: -1.0,
            ducking: 0.501,
            attack: 0.1,
            curve: 0.501,
            time: 1.0,
            shift: 0.5,
            hold: 0.0,
            shape: 0,
            grid: grid::TickGrid::default(),
        }
    }

    pub fn take(&mut self, p: &EffectParams) {
        self.ducking = p[0];
        self.attack = p[1];
        self.curve = p[2];
        self.time = p[3];
        self.shift = p[4];
        self.hold = p[5];
        self.shape = (p[6] * 5.0) as i32;
    }

    pub fn env(&self, pos: f32) -> f32 {
        let a = ((self.attack * 0.5) as f64 + 0.001) as f32;
        let len = 0.001f32.max(self.time);
        let h = self.hold * len;
        let mut x = pos - (self.shift - 0.5);
        if x < 0.0 {
            x += 1.0;
        } else if x > 1.0 {
            x += -1.0;
        }
        let mut e = if x < a {
            x / a
        } else if x < len {
            if x < a + h {
                1.0
            } else {
                1.0 - ((x - a) - h) / ((len - a) - h)
            }
        } else {
            0.0
        };
        if e >= 1.0 {
            e = 1.0;
        }
        if e <= 0.0 {
            return 0.0;
        }
        let c = self.curve;
        if x < a || self.shape == 0 {
            return e.powf((c + 1.0) * 0.5);
        }
        match self.shape {
            1 => e.powf(c * 0.9 + 0.1),
            2 => e.powf((1.0 - c) + (1.0 - c) + 1.0),
            3 => e.powf((1.0 - c) * 5.0 + 1.0),
            4 | 5 => {
                let q = (if self.shape == 4 { 2.0 } else { 5.0 }) * (1.0 - c) + 1.0;
                let upper = e >= 0.5;
                if upper {
                    e = 1.0 - e;
                }
                let r = (e.powf(q) as f64) * 0.5f64.powf((1.0 - q) as f64);
                if upper {
                    1.0 - r as f32
                } else {
                    r as f32
                }
            }
            _ => e,
        }
    }
}

impl Effect for Autoduck {
    fn prepare(&mut self, sample_rate: f64) {
        self.fs = if sample_rate > 0.0 { sample_rate } else { 44100.0 };
        self.reset();
    }

    fn reset(&mut self) {
        self.ph = 0.0;
        self.g_prev = -1.0;
        self.grid.reset();
    }

    fn set_song_position(&mut self, ticks: f64) {
        self.song_beats = ticks / PPQ;
    }

    fn set_playing(&mut self, on: bool) {
        self.playing = on;
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, p: &EffectParams, bpm: f64) {
        self.take(p);
        let mut dep = self.ducking;
        if dep != 0.0 {
            dep = dep.sqrt();
        }
        let inc = 0.016666666666666666 / self.fs;
        let block = self.grid.begin(if self.playing { self.song_beats } else { -1.0 }, bpm, self.fs, n);
        let mut ph = self.ph;
        let mut g_prev = self.g_prev;
        block.for_each(|at, m, beats, continuing| {
            if beats >= 0.0 && !continuing {
                ph = beats - (beats as i32) as f64;
            }
            for i in at..at + m {
                let mut g = 1.0 - self.env(ph as f32) * dep;
                ph = inc * bpm + ph;
                if ph >= 1.0 {
                    ph -= 1.0;
                }
                if g_prev >= 0.0 {
                    g = flush((g - g_prev) * 0.01 + g_prev);
                }
                g_prev = g;
                left[i] *= g;
                right[i] *= g;
            }
        });
        self.ph = ph;
        self.g_prev = g_prev;
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

// ------------------------------------------------------------------------------------------------------------- Chorus
pub struct Chorus {
    fs: f64,
    size: usize,
    w: usize,
    ph1: f32,
    ph2: f32,
    buf: Vec<f32>,
}

impl Default for Chorus {
    fn default() -> Self {
        Self::new()
    }
}

impl Chorus {
    pub fn new() -> Self {
        Self {
            fs: 44100.0,
            size: 441,
            w: 0,
            ph1: 0.62,
            ph2: 0.1,
            buf: Vec::new(),
        }
    }

    fn do_prepare(&mut self, sample_rate: f64) {
        self.fs = if sample_rate > 0.0 { sample_rate } else { 44100.0 };
        self.size = 2usize.max((self.fs * 0.01) as usize);
        self.buf = vec![0.0; self.size];
        self.reset();
    }
}

impl Effect for Chorus {
    fn prepare(&mut self, sample_rate: f64) {
        self.do_prepare(sample_rate);
    }

    fn reset(&mut self) {
        self.buf.fill(0.0);
        self.w = 0;
        self.ph1 = 0.62;
        self.ph2 = 0.1;
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, p: &EffectParams, _bpm: f64) {
        if self.buf.is_empty() {
            self.do_prepare(self.fs);
        }
        let rate = p[0] * p[0] * 4.0 + 0.2;
        let d = p[1] * 0.35999998 + 0.040000003;
        let cross = 1.0 - p[2];
        let mix = p[3] * p[3];
        let inc1 = (rate as f64 * (1.0 / self.fs)) as f32;
        let inc2 = ((rate + 0.1) as f64 * (1.0 / self.fs)) as f32;
        let len = self.size as f32;
        let size = self.size;
        let at = |i: usize| if i >= size { i - size } else { i };
        for i in 0..n {
            if self.w >= size {
                self.w = 0;
            }
            let (l, r) = (left[i], right[i]);
            self.buf[self.w] = l + r;
            let u = ((TWO_PI * self.ph1 as f64).sin() * d as f64 + 0.5) as f32;
            let pos = len * d * u * u;
            let k = pos as usize;
            let f = pos - k as f32;
            let i0 = at(self.w + k);
            let t1 = (1.0 - f) * self.buf[i0] + f * self.buf[at(i0 + 1)];
            let u2 = ((TWO_PI * self.ph2 as f64).sin() * d as f64 + 0.5) as f32;
            let k2 = u2 as usize;
            let f2 = u2 - k2 as f32;
            let i0 = at(self.w + k2);
            let t2 = (1.0 - f2) * self.buf[i0] + f2 * self.buf[at(i0 + 1)];
            self.ph1 += inc1;
            self.ph2 += inc2;
            self.ph1 -= (self.ph1 as i32) as f32;
            self.ph2 -= (self.ph2 as i32) as f32;
            left[i] = l + (t1 + t2 * cross) * mix;
            right[i] = r + (t2 + t1 * cross) * mix;
            self.w += 1;
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

// ------------------------------------------------------------------------------------------------------------- Spacer
pub struct Spacer {
    fs: f64,
    max_lr: f32,
    max_ms: f32,
    ring: [Vec<f32>; 4],
    mask_lr: usize,
    mask_ms: usize,
    w_lr: usize,
    w_ms: usize,
    smooth: [f32; 4],
}

impl Default for Spacer {
    fn default() -> Self {
        Self::new()
    }
}

impl Spacer {
    pub fn new() -> Self {
        Self {
            fs: 0.0,
            max_lr: 13230.0,
            max_ms: 4410.0,
            ring: [Vec::new(), Vec::new(), Vec::new(), Vec::new()],
            mask_lr: 0,
            mask_ms: 0,
            w_lr: 0,
            w_ms: 0,
            smooth: [0.5; 4],
        }
    }

    fn do_prepare(&mut self, sample_rate: f64) {
        let rate = if sample_rate > 0.0 { sample_rate } else { 44100.0 };
        if rate != self.fs || self.ring[0].is_empty() {
            self.fs = rate;
            self.max_lr = self.fs as f32 * 0.3;
            self.max_ms = self.fs as f32 * 0.1;
            let pow2 = |v: f32| 2.0f64.powf((v.max(4.0) as f64).log2().ceil()) as usize;
            for c in 0..4 {
                self.ring[c] = vec![0.0; pow2(if c < 2 { self.max_lr } else { self.max_ms })];
            }
            self.mask_lr = self.ring[0].len() - 1;
            self.mask_ms = self.ring[2].len() - 1;
        }
        self.reset();
    }

    fn read(r: &[f32], mask: usize, w: usize, d_max: f32, amount: f32) -> f32 {
        let d = 0.0f32.max(d_max.min(amount));
        let k = d as usize;
        let f = d - k as f32;
        let i0 = w.wrapping_sub(k).wrapping_sub(1) & mask;
        let i1 = w.wrapping_sub(k).wrapping_sub(2) & mask;
        (1.0 - f) * r[i0] + f * r[i1]
    }
}

impl Effect for Spacer {
    fn prepare(&mut self, sample_rate: f64) {
        self.do_prepare(sample_rate);
    }

    fn reset(&mut self) {
        for r in &mut self.ring {
            r.fill(0.0);
        }
        self.w_lr = 0;
        self.w_ms = 0;
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, p: &EffectParams, _bpm: f64) {
        if self.ring[0].is_empty() {
            self.do_prepare(self.fs);
        }
        let target = [p[0], p[1], p[2], p[4]];
        let inv_lr = (3.0 * p[3]).round() as i32;
        let inv_ms = (3.0 * p[5]).round() as i32;
        let mode = (2.0 * p[6]).round() as i32;
        let [rl, rr, ra, rb] = &mut self.ring;
        for i in 0..n {
            for k in 0..4 {
                let s = &mut self.smooth[k];
                *s = (target[k] - *s) * 0.001 + *s;
                if (target[k] - *s).abs() < 1e-9 {
                    *s = target[k];
                }
            }
            let x = ((self.smooth[0] - 0.5) + self.smooth[0]) - 0.5;
            let c = x * x * x;
            rl[self.w_lr] = left[i];
            rr[self.w_lr] = right[i];
            self.w_lr = (self.w_lr + 1) & self.mask_lr;
            let mut ld = Self::read(rl, self.mask_lr, self.w_lr, self.max_lr, self.max_lr * c);
            let mut rd = Self::read(rr, self.mask_lr, self.w_lr, self.max_lr, -(self.max_lr * c));
            if (inv_lr & 1) != 0 {
                ld = -ld;
            }
            if (inv_lr & 2) != 0 {
                rd = -rd;
            }
            let sep = self.smooth[2];
            if sep >= 0.5 {
                let m = (rd + ld) * 0.5;
                let dif = ld - rd;
                let t = dif * 0.5 - (dif * sep - dif * 0.5);
                ld = m + t;
                rd = m - t;
            } else {
                let k = 0.5 - sep;
                ld -= k * rd;
                rd -= k * ld;
            }
            let pan = self.smooth[1];
            if pan != 0.5 {
                ld *= 1.0f32.min((1.0 - pan) * 2.0);
                rd *= 1.0f32.min(pan * 2.0);
            }
            let (mut a, mut b) = if mode != 2 {
                ((ld + rd) * 0.5, (ld - rd) * 0.5)
            } else {
                (ld, rd)
            };
            if (inv_ms & 1) != 0 {
                a = -a;
            }
            if (inv_ms & 2) != 0 {
                b = -b;
            }
            ra[self.w_ms] = a;
            rb[self.w_ms] = b;
            self.w_ms = (self.w_ms + 1) & self.mask_ms;
            let y = ((self.smooth[3] - 0.5) + self.smooth[3]) - 0.5;
            let yy = y * y;
            let c5 = (yy * yy) * y;
            let ad = Self::read(ra, self.mask_ms, self.w_ms, self.max_ms, self.max_ms * c5);
            let bd = Self::read(rb, self.mask_ms, self.w_ms, self.max_ms, -(self.max_ms * c5));
            if mode == 1 {
                left[i] = ad;
                right[i] = bd;
            } else {
                left[i] = ad + bd;
                right[i] = ad - bd;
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

// --------------------------------------------------------------------------------------------------------- Stereoizer
pub struct Stereoizer {
    fs: f64,
    song_beats: f64,
    playing: bool,
    size_h: usize,
    size_d: usize,
    w_h: usize,
    w_d: usize,
    haas: Vec<f32>,
    side: [Vec<f32>; 2],
    last: [f32; STEREOIZER_PARAMS],
    str_amt: f32,
    delay: f32,
    kz: f32,
    z: f32,
    g_l: f32,
    g_r: f32,
    c_l: f32,
    c_r: f32,
    d_l: f32,
    d_r: f32,
    haas_on: bool,
    high_pass: bool,
    gain_on: bool,
    delay_l: bool,
    delay_r: bool,
    grid: grid::TickGrid,
}

impl Default for Stereoizer {
    fn default() -> Self {
        Self::new()
    }
}

impl Stereoizer {
    pub fn new() -> Self {
        Self {
            fs: 44100.0,
            song_beats: -1.0,
            playing: true,
            size_h: 2205,
            size_d: 1102,
            w_h: 0,
            w_d: 0,
            haas: Vec::new(),
            side: [Vec::new(), Vec::new()],
            last: [-1.0; STEREOIZER_PARAMS],
            str_amt: 0.0,
            delay: 0.0,
            kz: 1.0,
            z: 0.0,
            g_l: 1.0,
            g_r: 1.0,
            c_l: -1.0,
            c_r: -1.0,
            d_l: 0.0,
            d_r: 0.0,
            haas_on: false,
            high_pass: false,
            gain_on: false,
            delay_l: false,
            delay_r: false,
            grid: grid::TickGrid::default(),
        }
    }

    fn do_prepare(&mut self, sample_rate: f64) {
        self.fs = if sample_rate > 0.0 { sample_rate } else { 44100.0 };
        self.size_h = 2usize.max((self.fs * 0.05000000074505806) as usize);
        self.size_d = 2usize.max((self.fs * 0.02500000037252903) as usize);
        self.haas = vec![0.0; self.size_h];
        for d in &mut self.side {
            *d = vec![0.0; self.size_d];
        }
        self.last[0] = -1.0;
        self.reset();
    }

    fn update(&mut self, p: &EffectParams) {
        let mut now = [0.0f32; STEREOIZER_PARAMS];
        now.copy_from_slice(&p[..STEREOIZER_PARAMS]);
        if now == self.last {
            return;
        }
        self.last = now;
        self.str_amt = now[0] * now[0];
        self.haas_on = self.str_amt > 0.001;
        let d0 = (self.fs * 0.0005) as i32;
        self.delay = (self.size_h as i32 - d0 - 1) as f32 * now[1].powf(3.0) + d0 as f32;
        let f = 1.0 - now[2];
        self.high_pass = (f + f) - 1.0 < 0.0;
        let q = if self.high_pass { 0.99 - f * 1.98 } else { 1.0 - (f * 1.6 - 0.8) };
        self.kz = q * q * q;
        self.g_l = (2.0 * (1.0 - now[4])).clamp(0.0, 1.0);
        self.g_r = (now[4] * 2.0).clamp(0.0, 1.0);
        self.gain_on = false;
        if self.g_l >= 0.99 {
            self.g_l = 1.0;
        } else {
            self.gain_on = true;
        }
        if self.g_r >= 0.99 {
            self.g_r = 1.0;
        } else {
            self.gain_on = true;
        }
        let v = now[3] * 2.0 - 1.0;
        let c = -(v * v * v);
        self.d_l = if c > 0.0 { (self.size_d - 1) as f32 * c } else { 0.0 };
        self.d_r = if c < 0.0 { -((self.size_d - 1) as f32 * c) } else { 0.0 };
        self.delay_l = self.d_l > 0.9;
        self.delay_r = self.d_r > 0.9;
    }

    fn read(r: &[f32], size: usize, w: usize, d: f32) -> f32 {
        let mut pos = w as f32 - d;
        if pos < 0.0 {
            pos += size as f32;
        }
        let i = pos as usize;
        let j = if i + 1 == size { 0 } else { i + 1 };
        let f = pos - i as f32;
        (1.0 - f) * r[i] + f * r[j]
    }

    fn run(&mut self, left: &mut [f32], right: &mut [f32]) {
        if self.c_l < 0.0 {
            self.c_l = self.g_l;
        }
        if self.c_r < 0.0 {
            self.c_r = self.g_r;
        }
        let moving = self.c_l != self.g_l || self.c_r != self.g_r;
        let [dl, dr] = &mut self.side;
        for i in 0..left.len() {
            let (mut l, mut r) = (left[i], right[i]);
            let sum = l + r;
            if self.haas_on {
                let x = Self::read(&self.haas, self.size_h, self.w_h, self.delay);
                self.z = flush((x - self.z) * self.kz + self.z);
                let s = if self.high_pass { x - self.z } else { self.z };
                r += s * -self.str_amt;
                l += s * self.str_amt;
            }
            let mut out_l = if self.delay_l { Self::read(dl, self.size_d, self.w_d, self.d_l) } else { l };
            let mut out_r = if self.delay_r { Self::read(dr, self.size_d, self.w_d, self.d_r) } else { r };
            self.haas[self.w_h] = sum;
            self.w_h += 1;
            if self.w_h == self.size_h {
                self.w_h = 0;
            }
            dl[self.w_d] = l;
            dr[self.w_d] = r;
            self.w_d += 1;
            if self.w_d == self.size_d {
                self.w_d = 0;
            }
            if self.gain_on {
                if moving {
                    self.c_l = (self.g_l - self.c_l) * 0.01 + self.c_l;
                    self.c_r = (self.g_r - self.c_r) * 0.01 + self.c_r;
                }
                out_l *= self.c_l;
                out_r *= self.c_r;
            }
            left[i] = out_l;
            right[i] = out_r;
        }
        if (self.c_l - self.g_l).abs() < 0.001 {
            self.c_l = self.g_l;
        }
        if (self.c_r - self.g_r).abs() < 0.001 {
            self.c_r = self.g_r;
        }
    }
}

impl Effect for Stereoizer {
    fn prepare(&mut self, sample_rate: f64) {
        self.do_prepare(sample_rate);
    }

    fn reset(&mut self) {
        self.haas.fill(0.0);
        for d in &mut self.side {
            d.fill(0.0);
        }
        self.w_h = 0;
        self.w_d = 0;
        self.z = 0.0;
        self.c_l = -1.0;
        self.c_r = -1.0;
        self.grid.reset();
    }

    fn set_song_position(&mut self, ticks: f64) {
        self.song_beats = ticks / PPQ;
    }

    fn set_playing(&mut self, on: bool) {
        self.playing = on;
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, p: &EffectParams, bpm: f64) {
        if self.haas.is_empty() {
            self.do_prepare(self.fs);
        }
        self.update(p);
        let block = self.grid.begin(if self.playing { self.song_beats } else { -1.0 }, bpm, self.fs, n);
        block.for_each(|at, m, _, _| {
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
pub fn make_autoduck() -> Box<dyn Effect> {
    Box::new(Autoduck::new())
}
pub fn make_chorus() -> Box<dyn Effect> {
    Box::new(Chorus::new())
}
pub fn make_spacer() -> Box<dyn Effect> {
    Box::new(Spacer::new())
}
pub fn make_stereoizer() -> Box<dyn Effect> {
    Box::new(Stereoizer::new())
}

pub fn autoduck_envelope(p: &EffectParams, phase: f32) -> f32 {
    let mut a = Autoduck::new();
    a.take(p);
    a.env(phase)
}

pub fn autoduck_shape_name(shape: i32) -> &'static str {
    const NAMES: [&str; 6] = ["Accel", "Accel 2", "Decel", "Decel 2", "S-Curve", "S-Curve 2"];
    NAMES[shape.clamp(0, 5) as usize]
}

pub fn autoduck_hold_text(hold: f32, time: f32) -> String {
    format!("{:.0} %", (0.001f32.max(time) * hold * 100.0) as f64)
}

pub fn autoduck_param_text(param: i32, v: f32, bpm: f64) -> String {
    match param {
        0 => format!("{:.0} %", ((v * 100.0) as i32) as f64),
        1 => {
            let a = ((0.5 * v) as f64 + 0.001) as f32;
            format!("{:.0} ms", 60000.0 / (if bpm > 0.0 { bpm } else { 120.0 }) * a as f64)
        }
        2 => {
            if v == 1.0 {
                "Linear".into()
            } else {
                format!("{:.0} %", (100.0 - 100.0 * v) as f64)
            }
        }
        3 => format!("{:.0} %", (100.0 * v) as f64),
        4 => format!("{:.0} %", (100.0 * v - 50.0) as f64),
        5 => autoduck_hold_text(v, 1.0),
        6 => autoduck_shape_name((v * 5.0) as i32).into(),
        _ => format!("{:.0} %", (100.0 * v) as f64),
    }
}

pub fn chorus_param_text(param: i32, v: f32) -> String {
    if param == 0 {
        format!("{:.2} Hz", (v * v * 4.0 + 0.2) as f64)
    } else {
        format!("{:.0} %", (100.0 * v) as f64)
    }
}

pub fn spacer_param_text(param: i32, v: f32) -> String {
    let time_text = |ms: f64| -> String {
        if ms < 1.0 {
            format!("{ms:.2} ms")
        } else if ms >= 10.0 {
            format!("{ms:.0} ms")
        } else {
            format!("{ms:.1} ms")
        }
    };
    match param {
        0 => {
            let x = 2.0 * (v as f64 - 0.5).abs();
            let ms = x * x * x * 300.0;
            if ms < 0.01 {
                "off".into()
            } else {
                time_text(ms)
            }
        }
        1 => {
            if v == 0.5 {
                "Center".into()
            } else {
                format!("{:.0} %", (v as f64 - 0.5).abs() * 200.0)
            }
        }
        2 => {
            if v == 0.5 {
                "off".into()
            } else {
                let sign = if v < 0.5 { "-" } else { "+" };
                format!("{sign}{:.0} %", (v as f64 - 0.5).abs() * 200.0)
            }
        }
        3 => {
            const NAMES: [&str; 4] = ["none", "left", "right", "both"];
            NAMES[(3.0 * v).round().clamp(0.0, 3.0) as usize].into()
        }
        4 => {
            let x = 2.0 * (v as f64 - 0.5).abs();
            let ms = x * x * x * x * x * 100.0;
            if ms < 500.0 / 44100.0 {
                "off".into()
            } else if ms < 0.01 {
                format!("{:.2} us", ms * 1000.0)
            } else if ms < 0.1 {
                format!("{:.1} us", ms * 1000.0)
            } else if ms < 1.0 {
                format!("{:.0} us", ms * 1000.0)
            } else {
                time_text(ms)
            }
        }
        5 => {
            const NAMES: [&str; 4] = ["none", "mid", "side", "both"];
            NAMES[(3.0 * v).round().clamp(0.0, 3.0) as usize].into()
        }
        6 => {
            const NAMES: [&str; 3] = ["Standard", "Output M/S", "Input M/S"];
            NAMES[(2.0 * v).round().clamp(0.0, 2.0) as usize].into()
        }
        _ => format!("{:.0} %", (100.0 * v) as f64),
    }
}

pub fn stereoizer_param_text(param: i32, v: f32) -> String {
    if param <= 1 {
        format!("{:.0}", ((100.0 * v) as i32) as f64)
    } else {
        format!("{:.0}%", ((200.0 * v - 100.0) as i32) as f64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f32, b: f64, tol: f64) -> bool {
        ((a as f64) - b).abs() <= tol
    }

    fn impulse(n: usize, at: usize) -> Vec<f32> {
        let mut x = vec![0.0f32; n];
        x[at] = 1.0;
        x
    }

    fn run(
        mut fx: Box<dyn Effect>,
        defaults: &[f32],
        values: &[f32],
        mut l: Vec<f32>,
        mut r: Vec<f32>,
        pre: usize,
        block: usize,
    ) -> (Vec<f32>, Vec<f32>) {
        fx.prepare(48000.0);
        let mut p = [0.0f32; 192];
        p[..defaults.len()].copy_from_slice(defaults);
        p[..values.len()].copy_from_slice(values);
        let mut zl = vec![0.0f32; 4096];
        let mut zr = vec![0.0f32; 4096];
        let mut left = pre;
        while left > 0 {
            zl.fill(0.0);
            zr.fill(0.0);
            let chunk = left.min(4096);
            fx.process(&mut zl[..chunk], &mut zr[..chunk], chunk, &p, 120.0);
            left -= chunk;
        }
        let mut at = 0usize;
        while at < l.len() {
            let n = (if block > 0 { block } else { l.len() }).min(l.len() - at);
            fx.set_song_position(at as f64 * 0.04);
            fx.process(&mut l[at..at + n], &mut r[at..at + n], n, &p, 120.0);
            at += n;
        }
        (l, r)
    }

    const AUTODUCK_DEFAULTS: [f32; 7] = [0.501, 0.1, 0.501, 1.0, 0.5, 0.0, 0.0];
    const CHORUS_DEFAULTS: [f32; 4] = [0.4, 0.6, 1.0, 0.6];
    const SPACER_DEFAULTS: [f32; 7] = [0.5, 0.5, 0.5, 0.0, 0.5, 0.0, 0.0];
    const STEREOIZER_DEFAULTS: [f32; 5] = [0.7, 0.52, 0.75, 0.5, 0.5];

    #[test]
    fn pocket_autoduck_envelope() {
        let mut p = [0.0f32; 192];
        p[..AUTODUCK_DEFAULTS.len()].copy_from_slice(&AUTODUCK_DEFAULTS);
        assert_eq!(autoduck_envelope(&p, 0.0), 0.0);
        assert!(near(autoduck_envelope(&p, 0.0255), 0.5f64.powf(0.7505), 1e-4));
        assert_eq!(autoduck_envelope(&p, 0.051), 1.0);
        assert!(near(autoduck_envelope(&p, 0.5255), 0.5f64.powf(0.7505), 1e-4));

        p[2] = 0.0;
        p[6] = 0.6;
        assert!(near(autoduck_envelope(&p, 0.5255), 1.0 / 64.0, 1e-4));
        assert!(near(autoduck_envelope(&p, 0.0255), 0.5f64.sqrt(), 1e-4));

        p[6] = 0.8;
        let at_e = |e: f64| -> f32 { (0.051 + (1.0 - e) * 0.949) as f32 };
        assert!(near(autoduck_envelope(&p, at_e(0.25)), 0.0625, 1e-3));
        assert!(near(autoduck_envelope(&p, at_e(0.75)), 0.9375, 1e-3));

        p[6] = 0.0;
        p[3] = 0.5;
        assert_eq!(autoduck_envelope(&p, 0.6), 0.0);
        p[5] = 1.0;
        assert_eq!(autoduck_envelope(&p, 0.45), 1.0);

        p[5] = 0.0;
        p[4] = 0.75;
        assert_eq!(autoduck_envelope(&p, 0.2), 0.0);
        assert_eq!(autoduck_envelope(&p, 0.25 + 0.051), 1.0);

        assert_eq!(autoduck_param_text(1, 0.1, 100.0), "31 ms");
        assert_eq!(autoduck_param_text(2, 1.0, 120.0), "Linear");
        assert_eq!(autoduck_param_text(2, 0.25, 120.0), "75 %");
        assert_eq!(autoduck_hold_text(0.5, 0.5), "25 %");
        assert_eq!(autoduck_param_text(6, 0.8, 120.0), "S-Curve");
    }

    #[test]
    fn pocket_autoduck_gain() {
        let ones = vec![1.0f32; 48000];
        let vals = [0.25, 0.0, 0.501, 0.5, 0.5, 1.0, 0.0];
        let (ol, or) = run(make_autoduck(), &AUTODUCK_DEFAULTS, &vals, ones.clone(), ones.clone(), 0, 250);
        assert_eq!(ol[0], 1.0);
        assert!(near(ol[11000], 0.5, 1e-4) && near(or[11000], 0.5, 1e-4));
        assert!(near(ol[23500], 1.0, 1e-4));
        assert!(near(ol[35000], 0.5, 1e-4));
        for block in [64, 100, 1000, 4096] {
            let (bl, _) = run(make_autoduck(), &AUTODUCK_DEFAULTS, &vals, ones.clone(), ones.clone(), 0, block);
            assert_eq!(bl, ol);
        }
        let (ul, ur) = run(make_autoduck(), &AUTODUCK_DEFAULTS, &[0.0], ones.clone(), ones.clone(), 0, 0);
        assert_eq!(ul, ones);
        assert_eq!(ur, ones);
    }

    #[test]
    fn pocket_chorus_impulse() {
        let (ol, or) = run(
            make_chorus(),
            &CHORUS_DEFAULTS,
            &[],
            impulse(2000, 0),
            vec![0.0f32; 2000],
            0,
            0,
        );
        assert!(near(ol[0], 1.0, 1e-6));
        assert!(near(or[0], 0.36 * (0.5 - (TWO_PI * 0.1).sin() * 0.256), 1e-4));
        let ph2 = 0.1 + 479.0 * 0.94 / 48000.0;
        assert!(near(or[479], 0.36 * ((TWO_PI * ph2).sin() * 0.256 + 0.5), 1e-4));
        let mut quiet = true;
        let mut heard = false;
        for i in 1..2000 {
            if i < 405 || i > 476 {
                quiet = quiet && ol[i] == 0.0;
            } else {
                heard = heard || ol[i] != 0.0;
            }
        }
        assert!(quiet && heard);

        let (xl, xr) = run(
            make_chorus(),
            &CHORUS_DEFAULTS,
            &[0.4, 0.6, 1.0, 0.0],
            impulse(600, 0),
            impulse(600, 5),
            0,
            0,
        );
        assert_eq!(xl, impulse(600, 0));
        assert_eq!(xr, impulse(600, 5));
        assert_eq!(chorus_param_text(0, 0.4), "0.84 Hz");
    }

    #[test]
    fn pocket_spacer() {
        let in_l = impulse(20000, 10);
        let in_r = impulse(20000, 20);
        let (ol, or) = run(make_spacer(), &SPACER_DEFAULTS, &[], in_l.clone(), in_r.clone(), 0, 0);
        assert!(near(ol[10], 1.0, 1e-6) && near(or[20], 1.0, 1e-6) && ol[20] == 0.0 && or[10] == 0.0);

        let (ol, or) = run(make_spacer(), &SPACER_DEFAULTS, &[1.0], in_l.clone(), in_r.clone(), 200000, 0);
        let late: f32 = ol[14400..14411].iter().sum();
        assert!(near(late, 1.0, 1e-5) && ol[14411] == 0.0 && ol[10] == 0.0 && near(or[20], 1.0, 1e-6));

        let (ol, or) = run(
            make_spacer(),
            &SPACER_DEFAULTS,
            &[0.5, 0.5, 0.5, 1.0],
            in_l.clone(),
            in_r.clone(),
            0,
            0,
        );
        assert!(near(ol[10], -1.0, 1e-6) && near(or[20], -1.0, 1e-6));

        let (ol, or) = run(
            make_spacer(),
            &SPACER_DEFAULTS,
            &[0.5, 0.5, 0.5, 0.0, 0.5, 0.6667],
            in_l.clone(),
            in_r.clone(),
            0,
            0,
        );
        assert!(near(or[10], 1.0, 1e-6) && near(ol[20], 1.0, 1e-6) && ol[10] == 0.0);

        let (ol, or) = run(
            make_spacer(),
            &SPACER_DEFAULTS,
            &[0.5, 0.5, 0.5, 0.0, 0.5, 0.0, 0.5],
            in_l.clone(),
            in_r.clone(),
            0,
            0,
        );
        assert!(near(ol[10], 0.5, 1e-6) && near(or[10], 0.5, 1e-6) && near(or[20], -0.5, 1e-6));

        let (ol, or) = run(
            make_spacer(),
            &SPACER_DEFAULTS,
            &[0.5, 0.5, 1.0],
            in_l.clone(),
            in_r.clone(),
            200000,
            0,
        );
        assert!(near(ol[10], 0.5, 1e-4) && near(or[10], 0.5, 1e-4));

        let (ol, or) = run(make_spacer(), &SPACER_DEFAULTS, &[0.5, 0.0], in_l, in_r, 200000, 0);
        assert!(near(ol[10], 1.0, 1e-5) && or[20].abs() < 1e-5);

        assert_eq!(spacer_param_text(0, 0.5), "off");
        assert_eq!(spacer_param_text(0, 1.0), "300 ms");
        assert_eq!(spacer_param_text(0, 0.6), "2.4 ms");
        assert_eq!(spacer_param_text(4, 0.6), "32.0 us");
        assert_eq!(spacer_param_text(1, 0.5), "Center");
        assert_eq!(spacer_param_text(2, 0.25), "-50 %");
        assert_eq!(spacer_param_text(5, 1.0), "both");
        assert_eq!(spacer_param_text(6, 1.0), "Input M/S");
    }

    #[test]
    fn pocket_stereoizer() {
        let in_l = impulse(4000, 0);
        let zero = vec![0.0f32; 4000];
        let (ol, or) = run(
            make_stereoizer(),
            &STEREOIZER_DEFAULTS,
            &[0.0, 0.52, 0.75, 0.5, 0.5],
            in_l.clone(),
            zero.clone(),
            0,
            0,
        );
        assert_eq!(ol, in_l);
        assert_eq!(or, zero);

        let (ol, or) = run(
            make_stereoizer(),
            &STEREOIZER_DEFAULTS,
            &[1.0, 0.0, 0.5, 0.5, 0.5],
            in_l.clone(),
            zero.clone(),
            0,
            0,
        );
        assert_eq!(ol[0], 1.0);
        assert!(near(ol[24], 1.0, 1e-5) && near(or[24], -1.0, 1e-5) && ol[23] == 0.0 && or[25] == 0.0);

        let (ol, _) = run(
            make_stereoizer(),
            &STEREOIZER_DEFAULTS,
            &[0.0, 0.52, 0.75, 0.0, 0.5],
            in_l.clone(),
            zero,
            0,
            0,
        );
        assert_eq!(ol[0], 0.0);
        assert!(near(ol[1199], 1.0, 1e-5));

        let (ol, or) = run(
            make_stereoizer(),
            &STEREOIZER_DEFAULTS,
            &[0.0, 0.52, 0.75, 0.5, 0.0],
            in_l.clone(),
            in_l,
            0,
            0,
        );
        assert_eq!(ol[0], 1.0);
        assert_eq!(or[0], 0.0);

        assert_eq!(stereoizer_param_text(2, 0.75), "50%");
        assert_eq!(stereoizer_param_text(0, 0.7), "70");
    }
}

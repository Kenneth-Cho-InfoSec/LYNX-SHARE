//! Port of `src/core/FruityDynamics.{h,cpp}`: FL Studio's Fruity Limiter and Fruity Compressor
//! as LYNX mixer effects (docs/analise/REA_rodada48.md; clean-room).
//!
//! Fruity Limiter: gain -> compressor section (RMS detector, optional sidechain) -> limiter
//! (peak window, lookahead, release/attack curves) -> noise gate -> soft saturation or clip at
//! the ceiling. Fruity Compressor: DC blocker -> peak follower -> static curve
//! (hard/medium/vintage/soft knee, "/R" release) -> attack/release -> makeup -> fixed 64-frame
//! look-ahead brick-wall at -0.1 dB. Both keep FL's raw integer controls as their LYNX
//! parameters (raw value normalised over the control's range).
//!
//! Precision notes that matter for matching FL sample for sample: control values are computed
//! in float from the raw integers with the transcendental steps in double; the one-pole "curve"
//! stages keep their state in extended precision inside a block and as a double between blocks
//! (here `f64`, the crate's convention for x87 paths); comparisons on levels are made on the
//! float bit patterns (non-negative values), as the plugin does.

use std::any::Any;

use crate::effects::{Effect, EffectParams};

pub const LIMITER_CONTROLS: usize = 18;
pub const LIMITER_PARAMS: usize = LIMITER_CONTROLS + 1; // + the "ceiling exactly" menu option
pub const LIMITER_MIN: [i32; LIMITER_CONTROLS] = [0, 0, 0, 0, 1, 0, 1, 0, 0, -1000, -1000, 0, 0, 1, 0, 0, 0, 0];
pub const LIMITER_MAX: [i32; LIMITER_CONTROLS] =
    [2000, 1000, 2000, 10000, 8, 10000, 8, 10000, 1000, 1000, 1000, 10000, 10000, 8, 10000, 1000, 1000, 10000];
pub const LIMITER_DEFAULT: [i32; LIMITER_CONTROLS] =
    [1000, 1000, 1000, 1115, 3, 5000, 3, 2882, 1000, 0, 0, 0, 6666, 1, 650, 1000, 0, 4187];

pub const COMPRESSOR_CONTROLS: usize = 6;
pub const COMPRESSOR_PARAMS: usize = COMPRESSOR_CONTROLS + 1; // + the look-ahead flag
pub const COMPRESSOR_MIN: [i32; COMPRESSOR_CONTROLS] = [-600, 4, -300, 0, 1, 0];
pub const COMPRESSOR_MAX: [i32; COMPRESSOR_CONTROLS] = [0, 300, 300, 4000, 4000, 7];
pub const COMPRESSOR_DEFAULT: [i32; COMPRESSOR_CONTROLS] = [0, 10, 0, 150, 200, 0];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LimiterState {
    pub version: i32,
    pub p: [i32; LIMITER_CONTROLS],
    pub sidechain: i32,      // side-input index k (0 = own input)
    pub exact_ceiling: bool, // menu option: limiter threshold = ceiling (else 0.975x ceiling)
}

impl Default for LimiterState {
    fn default() -> Self {
        Self { version: 7, p: LIMITER_DEFAULT, sidechain: 0, exact_ceiling: false }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CompressorState {
    pub version: i32,
    pub p: [i32; COMPRESSOR_CONTROLS],
    pub lookahead: bool,
    pub sidechain: i32,
}

impl Default for CompressorState {
    fn default() -> Self {
        Self { version: 3, p: COMPRESSOR_DEFAULT, lookahead: true, sidechain: 0 }
    }
}

fn i32_at(d: &[u8], at: usize) -> i32 {
    i32::from_le_bytes([d[at], d[at + 1], d[at + 2], d[at + 3]])
}

fn round_even(x: f64) -> i32 {
    x.round_ties_even() as i32
}

fn ln501() -> f64 { 501.0f64.ln() }
fn ln_hundredth() -> f64 { 0.01f64.ln() }
fn ln7_f() -> f32 { 7.0f32.ln() }
fn ln3_f() -> f32 { 3.0f32.ln() }

// FL's normalised exponential laws on a raw control (scale 1000): (k^x - 1)/(k - 1)
fn law7(v: i32) -> f32 {
    let x = v as f32 * 0.001f32;
    if x == 1.0 {
        return 1.0;
    }
    ((((x * ln7_f()) as f64).exp() - 1.0) * ((1.0f32 / 6.0f32) as f64)) as f32
}

fn law3(v: i32) -> f32 {
    let x = v as f32 * 0.001f32;
    if x == 1.0 {
        return 1.0;
    }
    ((((x * ln3_f()) as f64).exp() - 1.0) * (0.5f32 as f64)) as f32
}

// Limiter time law in samples: 2*(501^(v/10000) - 1) ms
fn time_samples(v: i32, sample_rate: i32) -> f64 {
    let e = (((v as f32 * 1e-4f32) as f64) * ln501()).exp();
    ((e - 1.0) as f32) as f64 * 2.0 * 0.001 * sample_rate as f64
}

// --- one-pole curve stage (attack coefficient when rising, release when falling) -----------------

#[derive(Clone, Copy, Default)]
struct Stage {
    attack: f64,
    release: f64,
    state: f64,
    single: bool, // both coefficients equal: one coefficient for both directions
}

impl Stage {
    fn set(&mut self, a: f64, b: f64) {
        self.attack = if a <= 0.0 { 0.0 } else { (ln_hundredth() / a.max(1.0)).exp() };
        self.release = if b <= 0.0 { 0.0 } else { (ln_hundredth() / b.max(1.0)).exp() };
        self.single = self.attack == self.release;
    }

    fn run(&mut self, buf: &mut [f32], n: usize) {
        let (a, r) = (self.attack, self.release);
        let mut y = self.state;
        for i in 0..n {
            let x = buf[i] as f64;
            let c = if self.single || x >= y { a } else { r };
            y = x + (y - x) * c;
            buf[i] = y as f32;
        }
        self.state = if y.abs() > 5.960464477539063e-08f64 { y } else { 0.0 };
    }
}

// A chain of `count` stages sample by sample: the stages' recurrences overlap instead of
// running back to back (each stage's float output is the next one's input).
fn run_chain_n(st: &mut [Stage], buf: &mut [f32], n: usize) {
    let count = st.len();
    let mut y: Vec<f64> = st.iter().map(|s| s.state).collect();
    let c: Vec<[f64; 2]> = st.iter().map(|s| [if s.single { s.attack } else { s.release }, s.attack]).collect();
    for i in 0..n {
        let mut v = buf[i];
        for s in 0..count {
            let x = v as f64;
            let k = c[s][if x >= y[s] { 1 } else { 0 }];
            y[s] = x + (y[s] - x) * k;
            v = y[s] as f32;
        }
        buf[i] = v;
    }
    for s in 0..count {
        st[s].state = if y[s].abs() > 5.960464477539063e-08f64 { y[s] } else { 0.0 };
    }
}

// A block whose samples all equal every stage's state is a fixed point of the chain.
fn chain_at_rest(st: &[Stage], buf: &[f32], n: usize) -> bool {
    if n == 0 || st.is_empty() {
        return false;
    }
    let v = buf[0];
    if !((v as f64).abs() > 5.960464477539063e-08f64) {
        return false;
    }
    for s in st {
        if s.state != v as f64 {
            return false;
        }
    }
    let bits = v.to_bits();
    for i in 1..n {
        if buf[i].to_bits() != bits {
            return false;
        }
    }
    true
}

fn run_chain(st: &mut [Stage], buf: &mut [f32], n: usize) {
    if !st.is_empty() && chain_at_rest(st, buf, n) {
        return;
    }
    match st.len() {
        0 => {}
        1 => {
            let (first, rest) = st.split_at_mut(1);
            let _ = rest;
            first[0].run(buf, n);
        }
        2 | 3 | 4 => run_chain_n(st, buf, n),
        _ => {
            let (head, tail) = st.split_at_mut(4);
            run_chain_n(head, buf, n);
            run_chain(tail, buf, n);
        }
    }
}

// --- limiter peak window: running maximum over the window, kept on the bit patterns --------------

struct PeakWindow {
    ring: Vec<i32>,
    queue: Vec<i32>,
    size: i32,
    pos: i32,
    head: i32,
    tail: i32,
    count: i32,
}

impl Default for PeakWindow {
    fn default() -> Self {
        Self { ring: Vec::new(), queue: Vec::new(), size: 0, pos: 0, head: 1, tail: 0, count: 0 }
    }
}

impl PeakWindow {
    fn allocate(&mut self, max_size: i32) {
        self.ring.resize(max_size.max(1) as usize, 0);
        let n = self.ring.len();
        self.queue.resize(n, 0);
    }

    fn set_size(&mut self, w_in: i32) {
        let w = w_in.clamp(1, self.ring.len() as i32);
        if w == self.size || self.ring.is_empty() {
            return;
        }
        self.size = w;
        for v in self.ring[..w as usize].iter_mut() {
            *v = 0;
        }
        for v in self.queue[..w as usize].iter_mut() {
            *v = 0;
        }
        self.reset();
    }

    fn reset(&mut self) {
        if self.ring.is_empty() {
            return;
        }
        self.ring[0] = 0;
        self.pos = 0;
        self.head = 1;
        self.tail = 0;
        self.count = 0;
    }

    fn run(&mut self, buf: &mut [f32], n: usize) {
        let w = self.size;
        if w < 2 {
            return;
        }
        let (mut ps, mut hd, mut tl, mut ct) = (self.pos, self.head, self.tail, self.count);
        for i in 0..n {
            let x = buf[i].to_bits() as i32;
            let prev = ps;
            ps += 1;
            if ps >= w {
                ps = 0;
            }
            let refe = if ct > 0 { self.ring[self.queue[hd as usize] as usize] } else { self.ring[prev as usize] };
            if x > self.ring[prev as usize] {
                while ct > 0 {
                    if x > self.ring[self.queue[tl as usize] as usize] {
                        ct -= 1;
                        tl -= 1;
                        if tl < 0 {
                            tl = w - 1;
                        }
                        continue;
                    }
                    let t = self.queue[hd as usize] - 1;
                    if ps == t || ps == t + w {
                        ct -= 1;
                        hd += 1;
                        if hd >= w {
                            hd = 0;
                        }
                    }
                    break;
                }
            } else {
                tl += 1;
                if tl >= w {
                    tl = 0;
                }
                self.queue[tl as usize] = prev;
                let t = self.queue[hd as usize] - 1;
                if ps == t || ps == t + w {
                    hd += 1;
                    if hd >= w {
                        hd = 0;
                    }
                } else {
                    ct += 1;
                }
            }
            self.ring[ps as usize] = x;
            let y = if x < refe { refe } else { x };
            buf[i] = f32::from_bits(y as u32);
        }
        self.pos = ps;
        self.head = hd;
        self.tail = tl;
        self.count = ct;
    }
}

// --- limiter compression detector: RMS of L^2 + R^2 over the window ------------------------------

struct RmsWindow {
    ring: Vec<f32>,
    size: i32,
    pos: i32,
    scale: f32,
    sum: f64,
}

impl Default for RmsWindow {
    fn default() -> Self {
        Self { ring: Vec::new(), size: 0, pos: 0, scale: 1.0, sum: 0.0 }
    }
}

impl RmsWindow {
    fn allocate(&mut self, max_size: i32) {
        self.ring.resize(max_size.max(1) as usize, 0.0);
    }

    fn set_size(&mut self, w_in: i32) {
        let w = w_in.clamp(1, self.ring.len() as i32);
        if w == self.size || self.ring.is_empty() {
            return;
        }
        self.size = w;
        self.scale = (1.0 / (w * 2) as f64) as f32;
        self.reset();
    }

    fn reset(&mut self) {
        let n = (self.size.max(1)) as usize;
        let len = self.ring.len();
        for v in self.ring[..n.min(len)].iter_mut() {
            *v = 0.0;
        }
        self.pos = 0;
        self.sum = 0.0;
    }

    fn run(&mut self, stereo: &[f32], out: &mut [f32], n: usize) {
        let mut s = self.sum;
        let k = self.scale as f64;
        for i in 0..n {
            let (l, r) = (stereo[2 * i], stereo[2 * i + 1]);
            let sq = l * l + r * r;
            self.pos += 1;
            if self.pos >= self.size {
                self.pos = 0;
            }
            s = (s - self.ring[self.pos as usize] as f64) + sq as f64;
            self.ring[self.pos as usize] = sq;
            let v = (k * s) as f32;
            out[i] = if v < 0.0 { 0.0 } else { v }.sqrt();
        }
        self.sum = s;
    }
}

// ===================================================================================================================
// Fruity Limiter

const LIMITER_MAX_BLOCK: usize = 512;
const MIN_SILENT: i32 = i32::MIN / 2 + 1;

struct LimiterEngine {
    sample_rate: i32,
    raw: [i32; LIMITER_CONTROLS],
    exact_ceiling: bool,
    configured: bool,

    gain_lin: f32,
    ceiling: f32,
    limit_level: f32,
    gate_floor: f32,
    gate_threshold: f32,
    saturate: bool,
    sat_threshold: f32,
    sat_range: f32,
    sat_scale: f32,
    comp_on: bool,
    comp_threshold: f32,
    comp_threshold_db: f32,
    comp_clamp: f32,
    ratio_factor: f32,
    ratio_slope: f32,
    knee: i32,
    knee_amount: f32,
    knee_scale: f32,
    knee_inverse: f32,
    gate_release: f32,
    gate_gain: f32,

    lookahead: i32,
    delay_pos: i32,
    hold_samples: i32,
    silent_for: i32,
    peak: PeakWindow,
    rms: RmsWindow,
    gain_curve: [Stage; 8],
    release_curve: [Stage; 8],
    comp_curve: [Stage; 8],
    gain_stages: usize,
    release_stages: usize,
    comp_stages: usize,
    delay: Vec<f32>,
    gain: Vec<f32>,
    detect: Vec<f32>,
    level: Vec<f32>,
    work: Vec<f32>,
    side: Vec<f32>,
}

impl Default for LimiterEngine {
    fn default() -> Self {
        Self {
            sample_rate: 44100,
            raw: LIMITER_DEFAULT,
            exact_ceiling: false,
            configured: false,
            gain_lin: 1.0,
            ceiling: 1.0,
            limit_level: 0.975,
            gate_floor: 1.0,
            gate_threshold: 0.0,
            saturate: false,
            sat_threshold: 1.0,
            sat_range: 1.0,
            sat_scale: 1.0,
            comp_on: false,
            comp_threshold: 100.0,
            comp_threshold_db: 40.0,
            comp_clamp: 1e4,
            ratio_factor: 1.0,
            ratio_slope: 0.0,
            knee: 0,
            knee_amount: 0.0,
            knee_scale: 0.0,
            knee_inverse: 0.0,
            gate_release: 0.0,
            gate_gain: 1.0,
            lookahead: -1,
            delay_pos: 0,
            hold_samples: 0,
            silent_for: MIN_SILENT,
            peak: PeakWindow::default(),
            rms: RmsWindow::default(),
            gain_curve: Default::default(),
            release_curve: Default::default(),
            comp_curve: Default::default(),
            gain_stages: 0,
            release_stages: 0,
            comp_stages: 0,
            delay: Vec::new(),
            gain: Vec::new(),
            detect: Vec::new(),
            level: Vec::new(),
            work: Vec::new(),
            side: Vec::new(),
        }
    }
}

impl LimiterEngine {
    fn prepare(&mut self, rate: i32) {
        self.sample_rate = rate.max(1);
        let max_window = self.sample_rate + 2; // the time law tops at one second of samples
        self.peak.allocate(max_window);
        self.rms.allocate(max_window);
        self.delay.resize(max_window as usize * 2, 0.0);
        self.level.resize(LIMITER_MAX_BLOCK, 0.0);
        self.gain.resize(LIMITER_MAX_BLOCK, 0.0);
        self.detect.resize(LIMITER_MAX_BLOCK, 0.0);
        self.work.resize(LIMITER_MAX_BLOCK * 2, 0.0);
        self.side.resize(LIMITER_MAX_BLOCK * 2, 0.0);
        self.lookahead = -1;
        self.peak.size = 0;
        self.rms.size = 0;
        self.configured = false;
    }

    fn set_controls(&mut self, p: &[i32; LIMITER_CONTROLS], exact: bool) {
        if self.configured && *p == self.raw && exact == self.exact_ceiling {
            return;
        }
        // ProcessParam groups: gains / times / release & compressor curve / threshold / ratio / knee
        let changed = |idx: &[usize], raw: &[i32; LIMITER_CONTROLS], configured: bool, p: &[i32; LIMITER_CONTROLS]| -> bool {
            if !configured {
                return true;
            }
            idx.iter().any(|&i| p[i] != raw[i])
        };
        let configured = self.configured;
        let gains_changed = changed(&[0, 1, 2, 15, 16], &self.raw, configured, p) || exact != self.exact_ceiling;
        let times_changed = changed(&[3, 4, 7, 14], &self.raw, configured, p);
        let curves_changed = changed(&[5, 6, 11, 12, 13, 17], &self.raw, configured, p);
        let threshold_changed = changed(&[8], &self.raw, configured, p);
        let ratio_changed = changed(&[9], &self.raw, configured, p);
        let knee_changed = changed(&[10], &self.raw, configured, p);
        self.raw = *p;
        self.exact_ceiling = exact;
        if gains_changed {
            self.set_gains();
        }
        if threshold_changed {
            self.set_threshold();
        }
        if ratio_changed {
            self.set_ratio();
        }
        if knee_changed {
            self.set_knee();
        }
        if times_changed || !configured {
            self.set_times(); // includes the curves
        } else if curves_changed {
            self.set_curves();
        }
        if !configured {
            self.reset();
        }
        self.configured = true;
    }

    fn reset(&mut self) {
        for i in 0..self.gain_stages {
            self.gain_curve[i].state = 1.0;
        }
        for i in 0..self.release_stages {
            self.release_curve[i].state = 0.0;
        }
        for i in 0..self.comp_stages {
            self.comp_curve[i].state = 0.0;
        }
        self.gate_gain = 1.0;
        self.delay.fill(0.0);
        self.delay_pos = 0;
        self.silent_for = MIN_SILENT;
    }

    fn latency(&self) -> i32 {
        self.lookahead.max(0)
    }

    // interleaved stereo in place; side_in = interleaved side input or None (own input)
    fn process(&mut self, io: &mut [f32], side_in: Option<&[f32]>, n: usize) {
        // silence: after `hold_samples` of input at or below 1e-6 the plugin passes through untouched
        let mut silent = true;
        for i in 0..2 * n {
            if silent {
                silent = io[i].abs() <= 1e-6f32; // NaN counts as signal
            }
        }
        if silent {
            self.silent_for -= n as i32;
        } else {
            self.silent_for = self.hold_samples;
        }
        if self.silent_for <= -(n as i32) {
            if self.silent_for > MIN_SILENT {
                self.reset();
            }
            self.silent_for = MIN_SILENT;
            return;
        }

        for i in 0..n {
            self.level[i] = io[2 * i].abs().max(io[2 * i + 1].abs());
        }
        // peak window over the level buffer (take it out to satisfy the borrow checker)
        let mut lv = std::mem::take(&mut self.level);
        self.peak.run(&mut lv, n);
        self.level = lv;

        self.gain[..n].fill(self.gain_lin);
        if self.comp_on {
            let stereo: &[f32] = side_in.unwrap_or(io);
            let mut det = std::mem::take(&mut self.detect);
            self.rms.run(stereo, &mut det[..n], n);
            run_chain(&mut self.comp_curve[..self.comp_stages], &mut det[..n], n);
            let thr = self.comp_threshold.to_bits() as i32;
            for i in 0..n {
                if (det[i].to_bits() as i32) > thr {
                    self.gain[i] = self.compressor_gain(det[i]);
                }
            }
            self.detect = det;
        }

        // look-ahead: the audio is delayed by the attack time
        if self.lookahead > 0 {
            for i in 0..n {
                let dp = 2 * self.delay_pos as usize;
                let t = io[2 * i];
                io[2 * i] = self.delay[dp];
                self.delay[dp] = t;
                let t = io[2 * i + 1];
                io[2 * i + 1] = self.delay[dp + 1];
                self.delay[dp + 1] = t;
                self.delay_pos += 1;
                if self.delay_pos >= self.lookahead {
                    self.delay_pos = 0;
                }
            }
        }

        let mut lv = std::mem::take(&mut self.level);
        run_chain(&mut self.release_curve[..self.release_stages], &mut lv[..n], n);

        let limit_bits = self.limit_level.to_bits() as i32;
        let gate_bits = self.gate_threshold.to_bits() as i32;
        for i in 0..n {
            let l = lv[i];
            let g = self.gain[i];
            let mut r = if ((l * g).to_bits() as i32) > limit_bits { self.limit_level / l } else { g };
            if (l.to_bits() as i32) < gate_bits {
                r = self.gate_floor + (self.gate_gain - self.gate_floor) * self.gate_release;
            }
            self.gate_gain = r;
            lv[i] = r;
        }
        run_chain(&mut self.gain_curve[..self.gain_stages], &mut lv[..n], n);
        self.level = lv;

        for i in 0..n {
            io[2 * i] *= self.level[i];
            io[2 * i + 1] *= self.level[i];
        }

        if self.saturate {
            let (t, r, k) = (self.sat_threshold as f64, self.sat_range as f64, self.sat_scale as f64);
            let tb = self.sat_threshold.to_bits() as i32;
            for i in 0..2 * n {
                let a = io[i].abs();
                if (a.to_bits() as i32) <= tb {
                    continue;
                }
                let e = ((t - a as f64) * k).exp();
                let y = ((1.0 - e) * r + t) as f32;
                io[i] = if io[i].is_sign_negative() { -y } else { y };
            }
        } else {
            for i in 0..2 * n {
                if io[i].abs() > self.ceiling {
                    io[i] = if io[i].is_sign_negative() { -self.ceiling } else { self.ceiling };
                }
            }
        }
    }

    fn compressor_gain(&self, level: f32) -> f32 {
        let v = if level > self.comp_clamp { self.comp_clamp } else { level };
        let mut over = (v as f64).log10() as f32;
        over *= 20.0;
        over += -self.comp_threshold_db;
        let d = if self.knee != 0 {
            let mut c = over + 1.0f32;
            if self.knee > 0 {
                c *= self.knee_amount;
                c += 1.0;
                c = (c as f64).ln() as f32;
                c *= self.knee_scale;
            } else {
                c *= self.knee_scale;
                c = (c as f64).exp() as f32;
                c += -1.0;
                c *= self.knee_inverse;
            }
            c += -1.0;
            c *= self.ratio_factor;
            c - over
        } else {
            over * self.ratio_slope
        };
        let e = d * 0.115129255f32; // ln 10 / 20
        let g = (e as f64).exp() as f32 * self.gain_lin;
        // (a negative knee with a tiny amount overflows the curve to inf; at Gain -inf that was inf*0 = NaN)
        if g.is_finite() {
            g
        } else if self.gain_lin > 0.0 {
            f32::MAX
        } else {
            0.0
        }
    }

    fn set_gains(&mut self) {
        self.gain_lin = law7(self.raw[0]);
        self.ceiling = law3(self.raw[2]);
        self.limit_level = self.ceiling * (if self.exact_ceiling { 1.0 } else { 0.975 });
        self.gate_floor = law7(self.raw[15]);
        let gate_open = law7(self.raw[16]);
        self.gate_threshold = if self.limit_level <= gate_open { self.limit_level } else { gate_open };
        let sat = law3(self.raw[1]);
        self.saturate = (sat as f64) < 1.0;
        if self.saturate {
            let c = if self.ceiling < 1.0 { self.ceiling } else { 1.0 };
            self.sat_threshold = sat;
            self.sat_range = c - sat;
            if !(self.sat_range > 0.0) {
                self.sat_range = 1.52587890625e-05;
            }
            self.sat_scale = 1.0 / self.sat_range;
        }
    }

    fn set_threshold(&mut self) {
        self.comp_on = self.raw[8] < 1000;
        if self.comp_on {
            let t = law7(self.raw[8]);
            self.comp_threshold = if t <= 0.001 { 0.001 } else { t }; // floor -60 dB
        } else {
            self.comp_threshold = 100.0;
        }
        self.comp_threshold_db = if (self.comp_threshold.to_bits() as i32) > 0 {
            ((self.comp_threshold as f64).log10() * 20.0) as f32
        } else {
            f32::NEG_INFINITY
        };
        self.comp_clamp = self.comp_threshold * 100.0;
    }

    fn set_ratio(&mut self) {
        let v = self.raw[9];
        let e = (((v.abs() as f32 * 0.001f32) as f64) * 51.0f64.ln()).exp();
        self.ratio_factor = if v < 1 {
            (((e - 1.0) as f32) as f64 * 0.06 + 1.0) as f32
        } else {
            (1.0 / (((e - 1.0) as f32) as f64 * 0.38 + 1.0)) as f32
        };
        self.ratio_slope = self.ratio_factor - 1.0;
    }

    fn set_knee(&mut self) {
        let v = self.raw[10];
        self.knee = if v == 0 { 0 } else if v > 0 { 1 } else { -1 };
        let e = (((v as f32 * 0.001f32) as f64).abs() * 201.0f64.ln()).exp();
        if v < 1 {
            self.knee_amount = (((e - 1.0) as f32) as f64 * 0.001) as f32;
            self.knee_scale = ((self.knee_amount + 1.0f32) as f64).ln() as f32;
            self.knee_inverse = 1.0 / self.knee_amount;
        } else {
            self.knee_amount = (((e - 1.0) as f32) as f64 * 0.005) as f32;
            self.knee_scale = (1.0 / ((self.knee_amount + 1.0f32) as f64).ln()) as f32;
        }
    }

    fn set_times(&mut self) {
        let la = round_even(time_samples(self.raw[3], self.sample_rate)).clamp(0, (self.delay.len() / 2) as i32);
        if la != self.lookahead {
            self.lookahead = la;
            self.delay.fill(0.0);
            self.delay_pos = 0;
        }
        let window = la.max(1).max(round_even(time_samples(self.raw[7], self.sample_rate)));
        self.peak.set_size(window);
        self.rms.set_size(round_even(time_samples(self.raw[14], self.sample_rate)).max(1));
        if la < 1 {
            self.gain_stages = 0;
        } else {
            let count = self.raw[4].clamp(1, 8) as usize;
            if count != self.gain_stages {
                self.gain_stages = count;
                for a in self.gain_curve[..count].iter_mut() {
                    a.state = 1.0;
                }
            }
            let c = ((la as f32 * 0.8f32) as f64) / (count as f64).sqrt();
            for i in 0..count {
                let cc = c;
                self.gain_curve[i].set(cc, cc);
            }
        }
        self.set_curves();
        self.hold_samples = self.lookahead + round_even(self.sample_rate as f64 * 1.5);
    }

    fn set_curves(&mut self) {
        let release = time_samples(self.raw[5], self.sample_rate);
        if release <= 0.0 {
            self.release_stages = 0;
        } else {
            let count = self.raw[6].clamp(1, 8) as usize;
            if count != self.release_stages {
                self.release_stages = count;
                for a in self.release_curve[..count].iter_mut() {
                    a.state = 0.0;
                }
            }
            let b = release * 2.0 / (count as f64).sqrt();
            for i in 0..count {
                self.release_curve[i].set(0.0, b);
            }
        }
        let count = self.raw[13].clamp(1, 8) as usize;
        if count != self.comp_stages {
            self.comp_stages = count;
            for a in self.comp_curve[..count].iter_mut() {
                a.state = 0.0;
            }
        }
        let k = 1.0 / (count as f64).sqrt();
        let a = time_samples(self.raw[11], self.sample_rate) * k;
        let b = time_samples(self.raw[12], self.sample_rate) * 2.0 * k;
        for i in 0..count {
            self.comp_curve[i].set(a, b);
        }
        let gate = time_samples(self.raw[17], self.sample_rate).max(1.0) * 2.0;
        self.gate_release = (ln_hundredth() / gate).exp() as f32;
        self.gate_gain = 1.0;
    }
}

// ===================================================================================================================
// Fruity Compressor

struct CompressorEngine {
    sample_rate: i32,
    raw: [i32; COMPRESSOR_CONTROLS],
    dirty: bool,
    vintage: bool,
    fast_attack: f32,
    fast_release: f32,
    attack: f32,
    release_fast: f32,
    release_base: f32,
    release_slow: f32,
    threshold: f32,
    slope: f32,
    makeup: f32,
    ln_threshold: f32,
    knee_low: f32,
    knee_high: f32,
    knee_scale: f32,
    vintage_ceiling: f32,
    ap_coef: f32,
    ap: [f32; 4],
    follower: f32,
    smooth: f32,
    peak_hold: f32,
    release_now: f32,
    limit_gain: f32,
    limit_speed: f32,
    gain_read: f32,
    hold: i32,
    out_pos: usize,
    gain_pos: usize,
    gain_ring: [f32; 128],
    out_ring: [f32; 128],
}

impl Default for CompressorEngine {
    fn default() -> Self {
        let mut e = Self {
            sample_rate: 44100,
            raw: COMPRESSOR_DEFAULT,
            dirty: true,
            vintage: false,
            fast_attack: 0.0,
            fast_release: 0.0,
            attack: 0.0,
            release_fast: 0.0,
            release_base: 0.0,
            release_slow: 0.0,
            threshold: 1.0,
            slope: 0.0,
            makeup: 1.0,
            ln_threshold: 0.0,
            knee_low: 0.0,
            knee_high: 0.0,
            knee_scale: 0.0,
            vintage_ceiling: 0.0,
            ap_coef: 0.0,
            ap: [0.0; 4],
            follower: 0.0,
            smooth: 1.0,
            peak_hold: 1.0,
            release_now: 0.5,
            limit_gain: 1.0,
            limit_speed: 0.01,
            gain_read: 1.0,
            hold: 0,
            out_pos: 0,
            gain_pos: 0,
            gain_ring: [0.0; 128],
            out_ring: [0.0; 128],
        };
        e.reset();
        e
    }
}

impl CompressorEngine {
    fn prepare(&mut self, rate: i32) {
        self.sample_rate = rate.max(1);
        self.reset();
    }

    fn set_controls(&mut self, p: &[i32; COMPRESSOR_CONTROLS]) {
        if *p != self.raw {
            self.raw = *p;
            self.dirty = true;
        }
    }

    fn reset(&mut self) {
        // also what the plugin does when it is created
        self.out_pos = 0;
        self.gain_pos = 0;
        self.release_now = 0.5;
        self.gain_read = 1.0;
        self.follower = 0.0;
        self.smooth = 1.0;
        self.limit_gain = 1.0;
        self.hold = 0;
        self.gain_ring.fill(1.0);
        self.out_ring.fill(0.0);
        self.ap.fill(1e-30);
        self.dirty = true;
    }

    // interleaved stereo in place; side = interleaved side input or None (own signal)
    fn process(&mut self, io: &mut [f32], side: Option<&[f32]>, n: usize) {
        if self.dirty {
            self.setup();
        }
        let slope_k = self.slope;
        let inv = (1.0f64 / (self.knee_high - self.knee_low) as f64) as f32;
        let vintage_top = (self.knee_high - self.ln_threshold) * slope_k;
        let mut mix_k = self.ln_threshold - self.knee_low;
        if mix_k > 1.0 {
            mix_k = 1.0;
        }

        for i in 0..n {
            let xl = (io[2 * i] as f64 + 1e-30) as f32;
            let xr = (io[2 * i + 1] as f64 + 1e-30) as f32;
            self.ap[0] = (xl - self.ap[0]) * self.ap_coef + self.ap[1];
            self.ap[1] = xl;
            let hl = (((xl - self.ap[0]) as f64) * 0.5) as f32;
            self.ap[2] = (xr - self.ap[2]) * self.ap_coef + self.ap[3];
            self.ap[3] = xr;
            let hr = (((xr - self.ap[2]) as f64) * 0.5) as f32;

            let (mut a, mut b) = (hl, hr);
            if let Some(side) = side {
                a = (side[2 * i] as f64 + 1e-30) as f32;
                b = (side[2 * i + 1] as f64 + 1e-30) as f32;
            }
            a = a.abs();
            b = b.abs();
            let mut m = if b > a { b } else { a };
            m = (m as f64 + 1e-30) as f32;
            self.follower = m + (self.follower - m) * (if m > self.follower { self.fast_attack } else { self.fast_release });

            let mut g = 1.0f32;
            let l = (self.follower as f64).ln() as f32;
            if l >= self.knee_low {
                if self.vintage {
                    if l >= self.knee_high {
                        g = self.vintage_ceiling;
                    } else {
                        let u = (l - self.knee_low) * inv;
                        let t = (((u * u) as f64) * (3.0 - (u as f64) * 2.0)) as f32;
                        let w = u + (t - u) * mix_k;
                        g = ((vintage_top * w) as f64).exp() as f32;
                    }
                } else if l >= self.knee_high {
                    g = (((l - self.ln_threshold) * slope_k) as f64).exp() as f32;
                } else {
                    let dd = l - self.knee_low;
                    g = ((slope_k * dd * dd * self.knee_scale) as f64).exp() as f32;
                }
            }
            g = g + (self.smooth - g) * (if g > self.smooth { self.release_now } else { self.attack });
            self.smooth = g;
            self.peak_hold = g + (self.peak_hold - g) * self.release_slow;
            if g > self.peak_hold {
                self.peak_hold = g;
            }
            let mut r = self.peak_hold - g;
            if self.vintage {
                r = (((0.707f64 - g as f64) * 1.414)) as f32;
            }
            let mut rel = self.release_base + (self.release_fast - self.release_base) * r;
            if rel < 0.0 {
                rel = 0.0;
            }
            self.release_now = rel;
            g *= self.makeup;
            let (ol, orr) = (hl * g, hr * g);
            let mx = ol.abs().max(orr.abs());

            if (mx as f64) > 1.0 {
                let lg = (0.9885531f64 / mx as f64) as f32;
                if self.limit_gain > lg {
                    self.limit_gain = lg;
                    let from = self.gain_read;
                    if self.hold < 1 {
                        self.gain_ring.fill(self.gain_read);
                    }
                    self.hold = 64;
                    self.limit_speed = 0.0;
                    for j in 0..128 {
                        let mut idx = self.gain_pos + j;
                        if idx >= 128 {
                            idx -= 128;
                        }
                        let mut w = ((j + 1) as f64 / 64.0) as f32;
                        if (w as f64) > 1.0 {
                            w = 1.0;
                        }
                        self.gain_read = from + (lg - from) * w * w * (3.0f32 - w * 2.0f32);
                        if self.gain_ring[idx] > self.gain_read {
                            self.gain_ring[idx] = self.gain_read;
                        }
                    }
                } else if self.hold <= 0 {
                    self.limit_speed = ((self.limit_speed as f64 + (0.09 - self.limit_speed as f64) * 5e-05)) as f32;
                    self.limit_gain = self.limit_gain + (lg - self.limit_gain) * self.limit_speed;
                }
            } else if self.hold <= 0 {
                self.limit_speed = ((self.limit_speed as f64 + (0.09 - self.limit_speed as f64) * 5e-05)) as f32;
                self.limit_gain = ((self.limit_gain as f64 + (1.0 - self.limit_gain as f64) * self.limit_speed as f64)) as f32;
            }
            if self.hold > 0 {
                self.hold -= 1;
            }

            self.gain_read = self.gain_ring[self.gain_pos];
            self.gain_ring[self.gain_pos] = self.limit_gain;
            io[2 * i] = self.out_ring[self.out_pos] * self.gain_read;
            io[2 * i + 1] = self.out_ring[self.out_pos + 1] * self.gain_read;
            self.out_ring[self.out_pos] = ol;
            self.out_ring[self.out_pos + 1] = orr;
            self.out_pos += 2;
            if self.out_pos >= 128 {
                self.out_pos = 0;
            }
            self.gain_pos += 1;
            if self.gain_pos >= 128 {
                self.gain_pos = 0;
            }
        }
    }

    fn coef(&self, ms: f32) -> f32 {
        // 0.1^(1/(ms*rate/1000))
        if ms == 0.0 {
            return 0.0;
        }
        let mut t = ms * self.sample_rate as f32 / 1000.0f32;
        t = 1.0f32 / t;
        0.1f64.powf(t as f64) as f32
    }

    fn setup(&mut self) {
        const KNEE_DB: [i32; 4] = [0, 6, 7, 15];
        let [thr, ratio, gain_raw, att, rel, typ] = self.raw;
        self.peak_hold = 1.0;
        self.fast_attack = self.coef(0.01);
        self.fast_release = self.coef(1.0);
        self.attack = self.coef(((att as f64) / 10.0) as f32);
        let t3 = typ & 3;
        self.vintage = t3 == 2;
        self.release_fast = if typ >= 4 {
            self.coef(((rel as f64 * 0.1)) as f32)
        } else {
            self.coef(rel as f32)
        };
        self.release_base = self.coef(rel as f32);
        self.release_slow = self.coef(rel as f32);
        self.threshold = 10.0f64.powf(thr as f64 / 200.0) as f32;
        self.slope = (ratio as f64 / 10.0) as f32;
        self.makeup = 10.0f64.powf(gain_raw as f64 / 200.0) as f32;
        let knee_lin = 10.0f64.powf(-KNEE_DB[t3 as usize] as f64 / 20.0) as f32;
        self.slope = ((1.0f64 / self.slope as f64) + -1.0) as f32;
        self.ln_threshold = (self.threshold as f64).ln() as f32;
        self.knee_low = ((self.threshold * knee_lin) as f64).ln() as f32;
        self.knee_high = ((self.threshold / knee_lin) as f64).ln() as f32;
        self.knee_scale = (0.5f64 / (self.knee_high - self.knee_low) as f64) as f32;
        if self.vintage {
            self.knee_high = (self.ln_threshold as f64 + (ratio as f64 / 10.0).powf(0.25) * 1.25) as f32;
            self.knee_scale = (0.5f64 / (self.knee_high - self.knee_low) as f64) as f32;
            self.vintage_ceiling = (((self.knee_high - self.ln_threshold) * self.slope) as f64).exp() as f32;
            self.knee_high = (((self.knee_high as f64).exp() / knee_lin as f64).ln()) as f32;
            self.slope = (((self.vintage_ceiling as f64).ln()) / (self.knee_high - self.ln_threshold) as f64) as f32;
        }
        self.limit_gain = 1.0;
        self.hold = 0;
        self.limit_speed = 0.01;
        let t = (9.42477796076938f64 / self.sample_rate as f64).tan(); // 1st-order all-pass at 1.5 Hz
        self.ap_coef = (((t - 1.0) / (t + 1.0))) as f32;
        self.dirty = false;
    }
}

// ===================================================================================================================
// LYNX effects

fn read_limiter(params: &EffectParams) -> ([i32; LIMITER_CONTROLS], bool) {
    let mut p = [0i32; LIMITER_CONTROLS];
    for i in 0..LIMITER_CONTROLS {
        p[i] = raw(params[i], LIMITER_MIN[i], LIMITER_MAX[i]);
    }
    (p, params[LIMITER_CONTROLS] >= 0.5)
}

/// Sidechain storage for the wrappers (the trait hands borrowed slices; copy them per block).
#[derive(Default)]
struct SideBuf {
    set: bool,
    l_present: bool,
    r_present: bool,
    l: Vec<f32>,
    r: Vec<f32>,
}

impl SideBuf {
    fn set(&mut self, left: Option<&[f32]>, right: Option<&[f32]>) {
        self.l_present = left.is_some();
        self.r_present = right.is_some();
        if let Some(l) = left {
            self.l = l.to_vec();
        }
        if let Some(r) = right {
            self.r = r.to_vec();
        }
        self.set = true;
    }

    fn at(&self, off: usize, i: usize, channel_left: bool) -> f32 {
        if channel_left {
            if self.l_present {
                self.l[off + i]
            } else {
                0.0
            }
        } else if self.r_present {
            self.r[off + i]
        } else {
            0.0
        }
    }
}

/// Fruity Limiter effect. `initial` (may be `None`): the slot's parameters, so the look-ahead
/// (latency) is known after prepare(), before the first block.
pub struct FruityLimiterEffect {
    engine: LimiterEngine,
    params0: EffectParams,
    has_params0: bool,
    prepared: bool,
    side: SideBuf,
    last_latency: i32,
}

impl FruityLimiterEffect {
    pub fn new(initial: Option<&EffectParams>) -> Self {
        Self {
            engine: LimiterEngine::default(),
            params0: initial.copied().unwrap_or([0.0; 192]),
            has_params0: initial.is_some(),
            prepared: false,
            side: SideBuf::default(),
            last_latency: 0,
        }
    }
}

pub fn make_limiter(initial: Option<&EffectParams>) -> FruityLimiterEffect {
    FruityLimiterEffect::new(initial)
}

impl Effect for FruityLimiterEffect {
    fn prepare(&mut self, rate: f64) {
        self.engine.prepare(rate.round() as i32); // allocates; called off the audio thread by the host
        self.prepared = true;
        if self.has_params0 {
            let (p, exact) = read_limiter(&self.params0);
            self.engine.set_controls(&p, exact);
        }
        self.last_latency = self.engine.latency();
    }

    fn reset(&mut self) {
        self.engine.reset();
    }

    fn set_sidechain(&mut self, left: Option<&[f32]>, right: Option<&[f32]>) {
        self.side.set(left, right);
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, params: &EffectParams, _bpm: f64) {
        if !self.prepared {
            return;
        }
        let n = n.min(left.len()).min(right.len());
        let (p, exact) = read_limiter(params);
        self.engine.set_controls(&p, exact);
        self.last_latency = self.engine.latency();

        let mut off = 0usize;
        while off < n {
            let m = LIMITER_MAX_BLOCK.min(n - off);
            for i in 0..m {
                self.engine.work[2 * i] = left[off + i];
                self.engine.work[2 * i + 1] = right[off + i];
            }
            let side_slice: Option<Vec<f32>> = if self.side.set {
                // a sidechained slot: a silent source track is a zero signal, not the own input
                let mut s = vec![0.0f32; 2 * m];
                for i in 0..m {
                    s[2 * i] = self.side.at(off, i, true);
                    s[2 * i + 1] = self.side.at(off, i, false);
                }
                Some(s)
            } else {
                None
            };
            let mut io = std::mem::take(&mut self.engine.work);
            self.engine.process(&mut io, side_slice.as_deref(), m);
            for i in 0..m {
                left[off + i] = io[2 * i];
                right[off + i] = io[2 * i + 1];
            }
            self.engine.work = io;
            off += m;
        }
        self.side.set = false;
    }

    fn latency_samples(&self) -> i32 {
        self.last_latency
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

/// Fruity Compressor effect. `initial` (may be `None`): the slot's parameters, so the reported
/// look-ahead latency is known before the first block.
pub struct FruityCompressorEffect {
    engine: CompressorEngine,
    io: Vec<f32>,
    side: SideBuf,
    side_buf: Vec<f32>,
    lookahead: bool,
}

impl FruityCompressorEffect {
    pub fn new(initial: Option<&EffectParams>) -> Self {
        Self {
            engine: CompressorEngine::default(),
            io: Vec::new(),
            side: SideBuf::default(),
            side_buf: Vec::new(),
            lookahead: initial.map(|p| p[COMPRESSOR_CONTROLS] >= 0.5).unwrap_or(true),
        }
    }
}

pub fn make_compressor(initial: Option<&EffectParams>) -> FruityCompressorEffect {
    FruityCompressorEffect::new(initial)
}

impl Effect for FruityCompressorEffect {
    fn prepare(&mut self, rate: f64) {
        self.engine.prepare(rate.round() as i32);
        self.io.resize(1024, 0.0);
        self.side_buf.resize(1024, 0.0);
    }

    fn reset(&mut self) {
        self.engine.reset();
    }

    fn set_sidechain(&mut self, left: Option<&[f32]>, right: Option<&[f32]>) {
        self.side.set(left, right);
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, params: &EffectParams, _bpm: f64) {
        if self.io.is_empty() {
            return;
        }
        let n = n.min(left.len()).min(right.len());
        let mut p = [0i32; COMPRESSOR_CONTROLS];
        for i in 0..COMPRESSOR_CONTROLS {
            p[i] = raw(params[i], COMPRESSOR_MIN[i], COMPRESSOR_MAX[i]);
        }
        self.engine.set_controls(&p);
        self.lookahead = params[COMPRESSOR_CONTROLS] >= 0.5;

        let mut off = 0usize;
        while off < n {
            let m = 512.min(n - off);
            for i in 0..m {
                self.io[2 * i] = left[off + i];
                self.io[2 * i + 1] = right[off + i];
            }
            let mut side_slice: Option<Vec<f32>> = None;
            if self.side.set {
                for i in 0..m {
                    self.side_buf[2 * i] = self.side.at(off, i, true);
                    self.side_buf[2 * i + 1] = self.side.at(off, i, false);
                }
                side_slice = Some(self.side_buf[..2 * m].to_vec());
            }
            let mut io = std::mem::take(&mut self.io);
            self.engine.process(&mut io, side_slice.as_deref(), m);
            for i in 0..m {
                left[off + i] = io[2 * i];
                right[off + i] = io[2 * i + 1];
            }
            self.io = io;
            off += m;
        }
        self.side.set = false;
    }

    // the output is always 64 frames late; FL only reports it (and so compensates it) with the look-ahead option
    fn latency_samples(&self) -> i32 {
        if self.lookahead { 64 } else { 0 }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

/// Round 190mf: the compressor's static transfer (FL's curve while the KNEE knob is held):
/// the output level (linear, before the gain knob) for an input level, from the slot's
/// parameters (threshold, ratio, knee); level 1 = 0 dB.
pub fn limiter_comp_transfer(params: &EffectParams, level: f32) -> f32 {
    let (p, _exact) = read_limiter(params);
    if !(level > 0.0) {
        return 0.0;
    }
    if p[8] >= 1000 {
        // (compressor off)
        return level;
    }
    // LimiterEngine::setThreshold / setRatio / setKnee / compressorGain, without the gain knob
    let t = law7(p[8]);
    let threshold = if t <= 0.001 { 0.001 } else { t };
    let threshold_db = ((threshold as f64).log10() * 20.0) as f32;
    let clamp_level = threshold * 100.0;
    let rv = p[9];
    let re = (((rv.abs() as f32 * 0.001f32) as f64) * 51.0f64.ln()).exp();
    let ratio_factor = if rv < 1 {
        (((re - 1.0) as f32) as f64 * 0.06 + 1.0) as f32
    } else {
        (1.0 / (((re - 1.0) as f32) as f64 * 0.38 + 1.0)) as f32
    };
    let ratio_slope = ratio_factor - 1.0;
    let kv = p[10];
    let knee = if kv == 0 { 0 } else if kv > 0 { 1 } else { -1 };
    let ke = (((kv as f32 * 0.001f32) as f64).abs() * 201.0f64.ln()).exp();
    let (knee_amount, knee_scale, knee_inverse);
    if kv < 1 {
        knee_amount = (((ke - 1.0) as f32) as f64 * 0.001) as f32;
        knee_scale = ((knee_amount + 1.0f32) as f64).ln() as f32;
        knee_inverse = if knee_amount > 0.0 { 1.0 / knee_amount } else { 1.0 };
    } else {
        knee_amount = (((ke - 1.0) as f32) as f64 * 0.005) as f32;
        knee_scale = (1.0 / ((knee_amount + 1.0f32) as f64).ln()) as f32;
        knee_inverse = 1.0;
    }
    let v = if level > clamp_level { clamp_level } else { level };
    let over = (v as f64).log10() as f32 * 20.0 - threshold_db;
    let d = if knee != 0 {
        let mut c = over + 1.0f32;
        if knee > 0 {
            c = (((c * knee_amount + 1.0f32) as f64).ln()) as f32 * knee_scale;
        } else {
            c = (((c * knee_scale) as f64).exp() as f32 - 1.0) * knee_inverse;
        }
        (c - 1.0) * ratio_factor - over
    } else {
        over * ratio_slope
    };
    let g = ((d * 0.115129255f32) as f64).exp() as f32;
    if g.is_finite() {
        g.min(1.0) * level
    } else {
        level
    }
}

// --- states ----------------------------------------------------------------------------------------------------

pub fn parse_limiter(d: &[u8]) -> Option<LimiterState> {
    // FUN_006d3760: v >= 6 reads 0xA4 bytes after the version (v5: 0x9D); v <= 4 keeps the defaults
    if d.len() < 4 {
        return None;
    }
    let mut s = LimiterState::default();
    s.version = i32_at(d, 0);
    if s.version > 4 {
        if d.len() < 4 + LIMITER_CONTROLS * 4 {
            return None;
        }
        for i in 0..LIMITER_CONTROLS {
            s.p[i] = i32_at(d, 4 + 4 * i).clamp(LIMITER_MIN[i], LIMITER_MAX[i]);
        }
        if s.version >= 6 && d.len() >= 0xA8 {
            s.sidechain = i32_at(d, 0xA4);
        }
    }
    if s.version > 6 && d.len() > 0xA8 {
        s.exact_ceiling = (d[0xA8] & 1) != 0;
    }
    Some(s)
}

pub fn parse_compressor(d: &[u8]) -> Option<CompressorState> {
    // FUN_006bd9a0: versions below 4: 6 controls, then the flags word and (v >= 3) the side input
    if d.len() < 4 + COMPRESSOR_CONTROLS * 4 {
        return None;
    }
    let mut s = CompressorState::default();
    s.version = i32_at(d, 0);
    if s.version >= 4 {
        return None;
    }
    for i in 0..COMPRESSOR_CONTROLS {
        s.p[i] = i32_at(d, 4 + 4 * i).clamp(COMPRESSOR_MIN[i], COMPRESSOR_MAX[i]);
    }
    s.lookahead = d.len() >= 32 && (i32_at(d, 28) & 1) != 0;
    s.sidechain = if s.version > 2 && d.len() >= 36 { i32_at(d, 32) } else { 0 };
    Some(s)
}

pub fn normalised(r: i32, min: i32, max: i32) -> f32 {
    if max > min {
        (r.clamp(min, max) - min) as f32 / (max - min) as f32
    } else {
        0.0
    }
}

pub fn raw(v: f32, min: i32, max: i32) -> i32 {
    min + ((v as f64).clamp(0.0, 1.0) * (max - min) as f64).round() as i32
}

pub fn limiter_to_params(s: &LimiterState, params: &mut [f32]) {
    for i in 0..LIMITER_CONTROLS {
        params[i] = normalised(s.p[i], LIMITER_MIN[i], LIMITER_MAX[i]);
    }
    params[LIMITER_CONTROLS] = if s.exact_ceiling { 1.0 } else { 0.0 };
}

pub fn compressor_to_params(s: &CompressorState, params: &mut [f32]) {
    for i in 0..COMPRESSOR_CONTROLS {
        params[i] = normalised(s.p[i], COMPRESSOR_MIN[i], COMPRESSOR_MAX[i]);
    }
    params[COMPRESSOR_CONTROLS] = if s.lookahead { 1.0 } else { 0.0 };
}

pub fn limiter_param_name(i: i32) -> &'static str {
    const NAMES: [&str; LIMITER_PARAMS] = [
        "Gain", "Saturation", "Ceiling", "Attack", "Attack curve", "Release", "Release curve", "Sustain",
        "Comp. threshold", "Ratio", "Knee", "Comp. attack", "Comp. release", "Comp. curve", "RMS window",
        "Gate gain", "Gate threshold", "Gate release", "Exact ceiling",
    ];
    if (0..LIMITER_PARAMS as i32).contains(&i) {
        NAMES[i as usize]
    } else {
        ""
    }
}

pub fn compressor_param_name(i: i32) -> &'static str {
    const NAMES: [&str; COMPRESSOR_PARAMS] = ["Threshold", "Ratio", "Gain", "Attack", "Release", "Type", "Look-ahead"];
    if (0..COMPRESSOR_PARAMS as i32).contains(&i) {
        NAMES[i as usize]
    } else {
        ""
    }
}

pub fn limiter_param_text(i: i32, v: f32) -> String {
    if i == LIMITER_CONTROLS as i32 {
        return if v >= 0.5 { "on".to_string() } else { "off".to_string() };
    }
    if i < 0 || i > LIMITER_CONTROLS as i32 {
        return String::new();
    }
    let r = raw(v, LIMITER_MIN[i as usize], LIMITER_MAX[i as usize]);
    let db = |g: f32| -> String {
        if g <= 0.0 {
            "-inf dB".to_string()
        } else {
            format!("{:+.1} dB", 20.0 * (g as f64).log10())
        }
    };
    let ms = |factor: f64| format!("{:.1} ms", factor * 2.0 * (501.0f64.powf(r as f64 / 10000.0) - 1.0));
    match i {
        0 | 8 | 15 | 16 => db(law7(r)),
        1 | 2 => db(law3(r)),
        3 | 7 | 11 | 14 => ms(1.0),
        5 | 12 | 17 => ms(2.0),
        4 | 6 | 13 => format!("{r}"),
        9 => {
            if r > 0 {
                format!("{:.1}:1", 1.0 + 0.38 * (51.0f64.powf(r as f64 / 1000.0) - 1.0))
            } else {
                format!("1:{:.2}", 1.0 + 0.06 * (51.0f64.powf(-(r as f64) / 1000.0) - 1.0))
            }
        }
        10 => format!("{:.1}%", r as f64 / 10.0),
        _ => String::new(),
    }
}

pub fn compressor_param_text(i: i32, v: f32) -> String {
    if i == COMPRESSOR_CONTROLS as i32 {
        return if v >= 0.5 { "on".to_string() } else { "off".to_string() };
    }
    if i < 0 || i > COMPRESSOR_CONTROLS as i32 {
        return String::new();
    }
    let r = raw(v, COMPRESSOR_MIN[i as usize], COMPRESSOR_MAX[i as usize]);
    const TYPES: [&str; 8] = ["Hard", "Medium", "Vintage", "Soft", "Hard/R", "Medium/R", "Vintage/R", "Soft/R"];
    match i {
        0 | 2 => format!("{:+.1} dB", r as f64 / 10.0),
        1 => format!("{:.1}:1", r as f64 / 10.0),
        3 => format!("{:.1} ms", r as f64 / 10.0),
        4 => format!("{r} ms"),
        5 => TYPES[r.clamp(0, 7) as usize].to_string(),
        _ => String::new(),
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    fn signal() -> (Vec<f32>, Vec<f32>, Vec<f32>) {
        let (mut l, mut r, mut side) = (vec![0.0f32; 4096], vec![0.0f32; 4096], vec![0.0f32; 4096]);
        for i in 0..4096 {
            l[i] = (1.5 * (2.0 * std::f64::consts::PI * 440.0 * i as f64 / 44100.0).sin() * (i as f64 / 400.0).min(1.0)) as f32;
            r[i] = (1.2 * (2.0 * std::f64::consts::PI * 660.0 * i as f64 / 44100.0).sin()) as f32;
            side[i] = (0.9 * (2.0 * std::f64::consts::PI * 55.0 * i as f64 / 44100.0).sin()) as f32;
        }
        (l, r, side)
    }

    fn limiter_state(p: [i32; 18], k: i32, exact: u8) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(&7i32.to_le_bytes());
        for v in p {
            b.extend_from_slice(&v.to_le_bytes());
        }
        b.resize(0xA4, 0);
        b.extend_from_slice(&k.to_le_bytes());
        b.push(exact);
        b
    }

    fn compressor_state(version: i32, p: [i32; 6], flags: i32, k: i32) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(&version.to_le_bytes());
        for v in p {
            b.extend_from_slice(&v.to_le_bytes());
        }
        b.extend_from_slice(&flags.to_le_bytes());
        if version > 2 {
            b.extend_from_slice(&k.to_le_bytes());
        }
        b
    }

    fn check(out_l: &[f32], out_r: &[f32], gold: &[(usize, f32, f32)]) {
        for &(i, gl, gr) in gold {
            assert!((out_l[i] - gl).abs() < 2e-6, "frame {i} L: {} vs {gl}", out_l[i]);
            assert!((out_r[i] - gr).abs() < 2e-6, "frame {i} R: {} vs {gr}", out_r[i]);
        }
    }

    // Goldens from tests.cpp `fruity_dynamics_engines` (REA_rodada48; tolerance 2e-6 as there).
    #[test]
    fn engine_goldens() {
        let (in_l, in_r, side) = signal();

        // look-ahead limiter: +4 dB gain into a -2.5 dB ceiling, 2 ms attack (88 samples of latency)
        let st = limiter_state([1300, 1000, 800, 1115, 3, 5000, 3, 2882, 1000, 0, 0, 0, 6666, 1, 650, 1000, 0, 4187], 0, 0);
        let parsed = parse_limiter(&st).unwrap();
        let mut params: EffectParams = [0.0; 192];
        limiter_to_params(&parsed, &mut params);
        let (mut l, mut r) = (in_l.clone(), in_r.clone());
        let mut fx = make_limiter(Some(&params));
        fx.prepare(44100.0);
        assert_eq!(fx.latency_samples(), 88);
        for s in (0..4096).step_by(512) {
            fx.process(&mut l[s..], &mut r[s..], 512, &params, 120.0);
        }
        check(&l, &r, &[
            (100, 0.0176312141, 0.621841073),
            (1000, 0.401142687, -0.442239583),
            (2047, -0.19392401, 0.499310732),
            (3000, 0.22835508, -0.267458469),
            (4095, -0.089728713, -0.107289009),
        ]);

        // compressor section with a positive knee, 2 compressor curve stages and soft saturation
        let st = limiter_state([1000, 900, 1000, 0, 3, 5000, 3, 2882, 400, 600, 400, 1115, 6666, 2, 650, 1000, 0, 4187], 0, 0);
        let parsed = parse_limiter(&st).unwrap();
        limiter_to_params(&parsed, &mut params);
        let (mut l, mut r) = (in_l.clone(), in_r.clone());
        let mut fx = make_limiter(Some(&params));
        fx.prepare(44100.0);
        for s in (0..4096).step_by(512) {
            fx.process(&mut l[s..], &mut r[s..], 512, &params, 120.0);
        }
        check(&l, &r, &[
            (100, -0.00208989787, 0.0100310864),
            (1000, -0.0545219742, -0.0651496574),
            (2047, 0.177322432, -0.230846375),
            (3000, -0.159136176, -0.183688983),
            (4095, -0.300143838, 0.299418598),
        ]);

        // sidechained compressor (side input 1) with a negative knee, noise gate and the exact-ceiling option
        let st = limiter_state([1000, 1000, 1000, 0, 3, 3000, 5, 2882, 300, 1000, -500, 500, 5000, 1, 1000, 0, 250, 4187], 1, 1);
        let parsed = parse_limiter(&st).unwrap();
        assert!(parsed.exact_ceiling);
        limiter_to_params(&parsed, &mut params);
        let (mut l, mut r) = (in_l.clone(), in_r.clone());
        let mut fx = make_limiter(Some(&params));
        fx.prepare(44100.0);
        for s in (0..4096).step_by(512) {
            fx.set_sidechain(Some(&side[s..s + 512]), Some(&side[s..s + 512]));
            fx.process(&mut l[s..], &mut r[s..], 512, &params, 120.0);
        }
        check(&l, &r, &[
            (100, -0.00186592329, 0.00895605329),
            (1000, -0.0375732854, -0.0448972471),
            (2047, 0.124697573, -0.162336946),
            (3000, -0.111069582, -0.128206298),
            (4095, -0.218446419, 0.21791859),
        ]);

        // Vintage type, look-ahead flag, side input 1
        let st = compressor_state(3, [-200, 40, 30, 50, 300, 2], 1, 1);
        let parsed = parse_compressor(&st).unwrap();
        compressor_to_params(&parsed, &mut params);
        let (mut l, mut r) = (in_l.clone(), in_r.clone());
        let mut fx = make_compressor(Some(&params));
        fx.prepare(44100.0);
        assert_eq!(fx.latency_samples(), 64);
        for s in (0..4096).step_by(512) {
            fx.set_sidechain(Some(&side[s..s + 512]), Some(&side[s..s + 512]));
            fx.process(&mut l[s..], &mut r[s..], 512, &params, 120.0);
        }
        check(&l, &r, &[
            (100, 0.0795554966, -0.230549783),
            (1000, 0.483903229, 0.0241768137),
            (2047, -0.596430957, -0.441769004),
            (3000, 0.597724319, -0.18129006),
            (4095, 0.607042372, 0.435067475),
        ]);

        // Soft/R, version 2 without the flag (the output is still 64 frames late, but not reported)
        let st = compressor_state(2, [-150, 80, 0, 150, 100, 7], 0, 0);
        let parsed = parse_compressor(&st).unwrap();
        compressor_to_params(&parsed, &mut params);
        let (mut l, mut r) = (in_l.clone(), in_r.clone());
        let mut fx = make_compressor(Some(&params));
        fx.prepare(44100.0);
        assert_eq!(fx.latency_samples(), 0);
        for s in (0..4096).step_by(512) {
            fx.process(&mut l[s..], &mut r[s..], 512, &params, 120.0);
        }
        check(&l, &r, &[
            (100, 0.0813739002, -0.235819489),
            (1000, 0.264188439, 0.0131994039),
            (2047, -0.260424435, -0.192893147),
            (3000, 0.251500547, -0.0762802213),
            (4095, 0.252972007, 0.181305125),
        ]);
    }

    #[test]
    fn params_round_trip_and_texts() {
        let st = limiter_state([1261, 995, 1303, 1115, 3, 5000, 3, 2882, 264, 244, -590, 1115, 6666, 1, 650, 1000, 0, 4187], 1, 0);
        let parsed = parse_limiter(&st).unwrap();
        assert_eq!(parsed.sidechain, 1);
        assert!(!parsed.exact_ceiling);
        let mut params: EffectParams = [0.0; 192];
        limiter_to_params(&parsed, &mut params);
        for i in 0..LIMITER_CONTROLS {
            // the slot's parameters carry FL's raw controls exactly (and survive the 4-decimal project file)
            let rounded = (params[i] * 10000.0).round() / 10000.0;
            assert_eq!(raw(rounded, LIMITER_MIN[i], LIMITER_MAX[i]), parsed.p[i], "control {i}");
        }
        assert_eq!(limiter_param_text(3, params[3]), "2.0 ms");
        assert_eq!(compressor_param_text(5, 2.0f32 / 7.0), "Vintage");
        assert!(parse_limiter(&[7, 0, 0, 0]).is_none());
        assert!(parse_compressor(&[4, 0, 0, 0]).is_none());
        assert_eq!(limiter_param_name(8), "Comp. threshold");
        assert_eq!(compressor_param_name(6), "Look-ahead");
        assert_eq!(limiter_param_text(LIMITER_CONTROLS as i32, 1.0), "on");
        // static transfer: compressor off passes the level through; non-positive level gives 0
        let mut off: EffectParams = [0.0; 192];
        let mut s = LimiterState::default();
        s.p[8] = 1000;
        limiter_to_params(&s, &mut off);
        assert_eq!(limiter_comp_transfer(&off, 0.5), 0.5);
        assert_eq!(limiter_comp_transfer(&off, 0.0), 0.0);
    }
}



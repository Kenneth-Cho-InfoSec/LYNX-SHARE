//! Port of `src/core/StereoFx.{h,cpp}` and `src/core/SpreaderEngine.h`.
//!
//! FL Studio's small stereo / dynamics mixer effects: Fruity Stereo Shaper, Fruity Stereo Enhancer,
//! Transient Processor and Spreader. Parameters are FL's controls over their ranges,
//! value = (raw − min) / (max − min); saved states are FL's plugin records (0xD5).
//!
//! The engines are single-precision code whose results depend on the order of operations: the
//! port keeps every expression's type (f32 / f64) and order, without FMA contraction.

use std::any::Any;

use lynx_dsp::denormals::ScopedFlushDenormals;
use lynx_dsp::effects::{Effect, EffectParams};

const FL_BLOCK: usize = 512; // FL's usual block size: longer host blocks are split into calls of this size
const TINY: f32 = 5.9604644775390625e-08; // 2⁻²⁴

fn i32_at(d: &[u8], pos: usize) -> i32 {
    i32::from_le_bytes(d[pos..pos + 4].try_into().unwrap())
}

fn to_unit(raw: i32, lo: i32, hi: i32) -> f32 {
    (raw.clamp(lo, hi) - lo) as f32 / (hi - lo) as f32
}

fn from_unit(v: f32, lo: i32, hi: i32) -> i32 {
    lo + (v.clamp(0.0, 1.0) as f64 * (hi - lo) as f64).round() as i32
}

// ---- the shared plugin framework of Stereo Shaper and Stereo Enhancer (REA_rodada54 §1) ----------

/// per-block linear ramp of a gain towards its target, slope limited to `max_slope` per sample
#[derive(Clone, Copy, Default)]
struct Ramp {
    current: f32,
    target: f32,
}

impl Ramp {
    fn next(&mut self, n: i32, max_slope: f32) -> (f32, f32) {
        let start = self.current;
        let mut inc = self.target - start;
        if inc.to_bits() == 0 {
            return (start, 0.0);
        }
        self.current = self.target;
        inc /= n as f32;
        if inc.abs() > max_slope {
            inc = max_slope.copysign(inc);
            self.current = start + inc * n as f32;
            if self.current.abs() < TINY {
                self.current = 0.0;
                inc = -start / n as f32;
            }
        }
        (start, inc)
    }
}

/// all-pass biquad (direct form I, double state, float in / out)
#[derive(Clone, Copy, Default)]
struct AllPass {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    x1: f64,
    x2: f64,
    y1: f64,
    y2: f64,
}

impl AllPass {
    fn new() -> Self {
        Self { b0: 1.0, ..Default::default() }
    }

    fn design(&mut self, alpha: f64, cosw: f64) {
        let d = 1.0 / (alpha + 1.0);
        self.a1 = d * cosw * -2.0;
        self.a2 = d * (1.0 - alpha);
        self.b1 = self.a1;
        self.b0 = self.a2;
        self.b2 = 1.0;
    }

    fn clear(&mut self) {
        self.x1 = 0.0;
        self.x2 = 0.0;
        self.y1 = 0.0;
        self.y2 = 0.0;
    }

    fn run(&mut self, x: &mut [f32], n: usize, stride: usize) {
        for i in 0..n {
            let mut acc = self.x1 * self.b1 - self.y2 * self.a2;
            acc += self.x2 * self.b2;
            acc -= self.y1 * self.a1;
            let input = x[i * stride] as f64;
            let y = input * self.b0 + acc;
            x[i * stride] = y as f32;
            self.x2 = self.x1;
            self.x1 = input;
            self.y2 = self.y1;
            self.y1 = y;
        }
        for v in [&mut self.x1, &mut self.x2, &mut self.y1, &mut self.y2] {
            if v.abs() < TINY as f64 {
                *v = 0.0;
            }
        }
    }
}

/// knob law shared by the delay controls: time in units of 10 µs, (1001^x − 1)·50 (0…500 ms)
fn delay_units(x: f64) -> f32 {
    let xf = x as f32;
    let e = ((xf as f64) * 1001.0f64.ln()).exp() - 1.0;
    let ef = e as f32;
    (ef as f64 * 50.0) as f32
}

/// a 2×2 gain matrix with ramped gains, a delay on one channel and an optional all-pass on one
/// channel; the delay and the all-pass run before or after the matrix
struct MatrixCore {
    max_slope: f32,
    max_hz: f32,
    rate_scale: f32,
    fs: f64,
    gains: [Ramp; 4], // L←L, R←R, L←R, R←L
    ring: Vec<f32>,
    ring_pos: usize,
    delay_right: bool,
    phase_side: i32, // 0 off, < 0 left, > 0 right
    ap: AllPass,
    post: bool,
}

impl Default for MatrixCore {
    fn default() -> Self {
        Self {
            max_slope: 0.001,
            max_hz: 22045.59,
            rate_scale: 0.441,
            fs: 44100.0,
            gains: [Ramp::default(); 4],
            ring: Vec::new(),
            ring_pos: 0,
            delay_right: false,
            phase_side: 0,
            ap: AllPass::new(),
            post: false,
        }
    }
}

impl MatrixCore {
    fn prepare(&mut self, sample_rate: f64) {
        let rate = (if sample_rate > 0.0 { sample_rate } else { 44100.0 }).round() as i32;
        self.fs = rate as f64;
        self.max_slope = (44100.0 / rate as f64 * 0.001) as f32;
        self.max_hz = (rate as f64 * 0.4999) as f32;
        self.rate_scale = (rate as f64 / 100000.0) as f32;
        // the delay's longest setting (50000 units: 0.5 s), so a delay change never allocates on
        // the audio thread
        self.ring.reserve((50000.0 * self.rate_scale as f64).round_ties_even() as usize + 2);
        self.ap.clear();
        for g in &mut self.gains {
            g.current = 0.0; // the plugins fade the matrix in when they are created
        }
    }

    fn set_delay(&mut self, units: f32, right: bool) {
        let samples = ((units as f64 * self.rate_scale as f64).round_ties_even() as i32).max(0);
        self.ring.clear();
        self.ring.resize(samples as usize, 0.0);
        self.ring_pos = 0;
        self.delay_right = right;
    }

    fn set_phase(&mut self, side: i32, mut hz: f32) {
        self.phase_side = side;
        if side == 0 {
            self.ap.clear();
            return;
        }
        if self.max_hz <= hz && hz != self.max_hz {
            hz = self.max_hz;
        }
        let w = hz as f64 * (1.0 / self.fs * std::f64::consts::TAU);
        self.ap.design(w.sin(), w.cos());
    }

    fn snap(&mut self) {
        self.ap.clear();
        for g in &mut self.gains {
            g.current = g.target;
        }
    }

    fn effects(&mut self, x: &mut [f32], n: usize) {
        if !self.ring.is_empty() {
            let off = if self.delay_right { 1 } else { 0 };
            let len = self.ring.len();
            for i in 0..n {
                let pos = self.ring_pos;
                std::mem::swap(&mut x[2 * i + off], &mut self.ring[pos]);
                self.ring_pos += 1;
                if self.ring_pos >= len {
                    self.ring_pos = 0;
                }
            }
        }
        if self.phase_side != 0 {
            let off = if self.phase_side > 0 { 1 } else { 0 };
            self.ap.run(&mut x[off..], n, 2);
        }
    }

    fn matrix(&mut self, x: &mut [f32], n: usize) {
        let mut c = [0.0f32; 4];
        let mut inc = [0.0f32; 4];
        let mut ramping = false;
        for k in 0..4 {
            let (start, step) = self.gains[k].next(n as i32, self.max_slope);
            c[k] = start;
            inc[k] = step;
            ramping = ramping || step != 0.0;
        }
        if !ramping && c[2] == 0.0 && c[3] == 0.0 {
            for i in 0..n {
                x[2 * i] *= c[0];
                x[2 * i + 1] *= c[1];
            }
            return;
        }
        for i in 0..n {
            let l = x[2 * i];
            let r = x[2 * i + 1];
            x[2 * i] = l * c[0] + r * c[2];
            x[2 * i + 1] = r * c[1] + l * c[3];
            if ramping {
                for k in 0..4 {
                    c[k] += inc[k];
                }
            }
        }
    }

    fn block(&mut self, x: &mut [f32], n: usize) {
        if !self.post {
            self.effects(x, n);
        }
        self.matrix(x, n);
        if self.post {
            self.effects(x, n);
        }
    }
}

/// stereo, in place, split into FL-sized blocks; `difference` outputs input − output
fn run_matrix(core: &mut MatrixCore, left: &mut [f32], right: &mut [f32], n: usize, difference: bool) {
    let _ftz = ScopedFlushDenormals::new();
    let mut buf = [0.0f32; 2 * FL_BLOCK];
    let mut dry = [0.0f32; 2 * FL_BLOCK];
    let mut done = 0;
    while done < n {
        let m = FL_BLOCK.min(n - done);
        for i in 0..m {
            buf[2 * i] = left[done + i];
            buf[2 * i + 1] = right[done + i];
        }
        if difference {
            dry[..2 * m].copy_from_slice(&buf[..2 * m]);
        }
        core.block(&mut buf[..2 * m], m);
        for i in 0..m {
            left[done + i] = if difference { dry[2 * i] - buf[2 * i] } else { buf[2 * i] };
            right[done + i] = if difference { dry[2 * i + 1] - buf[2 * i + 1] } else { buf[2 * i + 1] };
        }
        done += m;
    }
}

// ------------------------------------------------------------------------------- Fruity Stereo Shaper

/// FL's raw controls (new instance)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StereoShaperState {
    pub right_to_left: i32,
    pub left: i32,
    pub right: i32,
    pub left_to_right: i32,
    pub delay: i32,
    pub phase: i32,
    pub send: i32,
    pub post: i32,
}

impl Default for StereoShaperState {
    fn default() -> Self {
        Self { right_to_left: 0, left: 12800, right: 12800, left_to_right: 0, delay: 0, phase: 0, send: 0, post: 0 }
    }
}

pub const STEREO_SHAPER_PARAMS: usize = 8;

/// record 0xD5: i32 version (0; ignored by FL) + 8 × i32 (the eight parameters in FL's order)
pub fn parse_stereo_shaper(d: &[u8]) -> Option<StereoShaperState> {
    if d.len() < 36 {
        return None;
    }
    let mut s = StereoShaperState::default();
    let v: [&mut i32; 8] = [
        &mut s.right_to_left,
        &mut s.left,
        &mut s.right,
        &mut s.left_to_right,
        &mut s.delay,
        &mut s.phase,
        &mut s.send,
        &mut s.post,
    ];
    for (i, f) in v.into_iter().enumerate() {
        *f = i32_at(d, 4 + 4 * i);
    }
    Some(s)
}

pub fn stereo_shaper_to_params(s: &StereoShaperState, p: &mut [f32]) {
    p[0] = to_unit(s.right_to_left, -25600, 25600);
    p[1] = to_unit(s.left, -25600, 25600);
    p[2] = to_unit(s.right, -25600, 25600);
    p[3] = to_unit(s.left_to_right, -25600, 25600);
    p[4] = to_unit(s.delay, -4096, 4096);
    p[5] = to_unit(s.phase, -4096, 4096);
    p[6] = if s.post > 0 { 1.0 } else { 0.0 };
    p[7] = 0.0;
}

pub fn stereo_shaper_from_params(p: &[f32]) -> StereoShaperState {
    StereoShaperState {
        right_to_left: from_unit(p[0], -25600, 25600),
        left: from_unit(p[1], -25600, 25600),
        right: from_unit(p[2], -25600, 25600),
        left_to_right: from_unit(p[3], -25600, 25600),
        delay: from_unit(p[4], -4096, 4096),
        phase: from_unit(p[5], -4096, 4096),
        post: if p[6] >= 0.5 { 1 } else { 0 },
        ..Default::default()
    }
}

/// knob law of the matrix gains: x = raw / 12800; |g| = (3^|x| − 1) / 2, exactly 1 at |x| = 1
fn matrix_gain(raw: i32) -> f32 {
    let x = (raw as f64 * 7.8125e-05) as f32;
    let a = x.abs();
    let mut g = a;
    if a != 1.0 {
        let ln3 = 3.0f64.ln() as f32;
        g = ((((a * ln3) as f64).exp() - 1.0) * 0.5) as f32;
    }
    let s = if x > 0.0 { 1.0 } else if x < 0.0 { -1.0 } else { 0.0 };
    g * s
}

fn shaper_delay_units(raw: i32) -> f32 {
    delay_units(raw.unsigned_abs() as f64 * 0.000244140625)
}

/// phase knob: all-pass frequency (5001^(1 − |v|/4096) − 1)·4.398 + 10 Hz (22 kHz … 10 Hz)
fn shaper_phase_hz(raw: i32) -> f32 {
    let x = (1.0 - raw.unsigned_abs() as f64 * 0.000244140625) as f32;
    let e = ((x as f64) * 5001.0f64.ln()).exp() - 1.0;
    let ef = e as f32;
    (ef as f64 * 4.398 + 10.0) as f32
}

pub fn stereo_shaper_param_text(param: usize, v: f32) -> String {
    let p = [v; 8];
    let s = stereo_shaper_from_params(&p);
    match param {
        0..=3 => {
            let raw = match param {
                0 => s.right_to_left,
                1 => s.left,
                2 => s.right,
                _ => s.left_to_right,
            };
            let v = matrix_gain(raw) * 100.0;
            format!("{}%", v.round() as i32)
        }
        4 => {
            if s.delay == 0 {
                "off".to_string()
            } else {
                format!("{} {:.1} ms", if s.delay > 0 { "R" } else { "L" }, shaper_delay_units(s.delay) as f64 / 100.0)
            }
        }
        5 => {
            if s.phase == 0 {
                "off".to_string()
            } else {
                format!("{} {:.0} Hz", if s.phase > 0 { "R" } else { "L" }, shaper_phase_hz(s.phase))
            }
        }
        6 => if s.post != 0 { "post" } else { "pre" }.to_string(),
        7 => if v >= 0.5 { "difference" } else { "output" }.to_string(),
        _ => String::new(),
    }
}

#[derive(Default)]
pub struct StereoShaperEffect {
    core: MatrixCore,
    st: StereoShaperState,
    have: bool,
}

impl StereoShaperEffect {
    pub fn new() -> Self {
        Self::default()
    }

    fn apply(&mut self, s: StereoShaperState, all: bool) {
        let old = self.st;
        self.st = s;
        self.have = true;
        if all || old.delay != s.delay {
            self.core.set_delay(shaper_delay_units(s.delay), s.delay > 0);
        }
        if all || old.phase != s.phase {
            self.core.set_phase(if s.phase > 0 { 1 } else if s.phase < 0 { -1 } else { 0 }, shaper_phase_hz(s.phase));
        }
        self.core.post = s.post > 0;
        self.core.gains[0].target = matrix_gain(s.left);
        self.core.gains[1].target = matrix_gain(s.right);
        self.core.gains[2].target = matrix_gain(s.right_to_left);
        self.core.gains[3].target = matrix_gain(s.left_to_right);
    }
}

impl Effect for StereoShaperEffect {
    fn prepare(&mut self, sample_rate: f64) {
        self.core.prepare(sample_rate);
        if self.have {
            let st = self.st;
            self.apply(st, true);
        }
    }

    fn reset(&mut self) {
        self.core.snap();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, params: &EffectParams, _bpm: f64) {
        let s = stereo_shaper_from_params(params);
        self.apply(s, !self.have);
        run_matrix(&mut self.core, left, right, n, params[7] >= 0.5);
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

pub fn make_stereo_shaper() -> Box<dyn Effect> {
    Box::new(StereoShaperEffect::new())
}

// ---------------------------------------------------------------------------- Fruity Stereo Enhancer

/// FL's raw controls (new instance)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StereoEnhancerState {
    pub pan: i32,
    pub volume: i32,
    pub separation: i32,
    pub delay: i32,
    pub post: i32,
    pub invert: i32,
}

impl Default for StereoEnhancerState {
    fn default() -> Self {
        Self { pan: 0, volume: 256, separation: 0, delay: 0, post: 1, invert: 0 }
    }
}

pub const STEREO_ENHANCER_PARAMS: usize = 6;

/// record 0xD5: 6 × i32 (the six parameters in FL's order; no version word)
pub fn parse_stereo_enhancer(d: &[u8]) -> Option<StereoEnhancerState> {
    if d.len() < 24 {
        return None;
    }
    let mut s = StereoEnhancerState::default();
    let v: [&mut i32; 6] = [&mut s.pan, &mut s.volume, &mut s.separation, &mut s.delay, &mut s.post, &mut s.invert];
    for (i, f) in v.into_iter().enumerate() {
        *f = i32_at(d, 4 * i);
    }
    Some(s)
}

pub fn stereo_enhancer_to_params(s: &StereoEnhancerState, p: &mut [f32]) {
    p[0] = to_unit(s.pan, -128, 128);
    p[1] = to_unit(s.volume, 0, 320);
    p[2] = to_unit(s.separation, -96, 96);
    p[3] = to_unit(s.delay, -512, 512);
    p[4] = if s.post > 0 { 1.0 } else { 0.0 };
    p[5] = to_unit(s.invert, 0, 2);
}

pub fn stereo_enhancer_from_params(p: &[f32]) -> StereoEnhancerState {
    StereoEnhancerState {
        pan: from_unit(p[0], -128, 128),
        volume: from_unit(p[1], 0, 320),
        separation: from_unit(p[2], -96, 96),
        delay: from_unit(p[3], -512, 512),
        post: if p[4] >= 0.5 { 1 } else { 0 },
        invert: from_unit(p[5], 0, 2),
    }
}

/// volume knob: x = raw/256, (11^x − 1)/10, exactly 1 at x = 1
fn enhancer_volume(raw: i32) -> f32 {
    let x = raw as f32 * 0.00390625;
    if x == 1.0 {
        return 1.0;
    }
    let e = ((x * 2.39789534) as f64).exp() - 1.0;
    (e * 0.1) as f32
}

fn enhancer_delay_units(raw: i32) -> f32 {
    delay_units(raw.unsigned_abs() as f64 * 0.001953125)
}

fn enhancer_gains(s: &StereoEnhancerState) -> [f32; 4] {
    let pan = s.pan as f32 * 0.0078125;
    let sep = s.separation as f32 * 0.0078125;
    let a = enhancer_volume(s.volume) * (1.0 - sep * 0.5);
    let mut c = [a, a, a * sep, a * sep]; // L←L, R←R, L←R, R←L
    if pan < 0.0 {
        let f = pan + 1.0;
        c[1] *= f;
        c[3] *= f;
    } else {
        let f = 1.0 - pan;
        c[0] *= f;
        c[2] *= f;
    }
    if s.invert == 1 {
        c[0] = -c[0];
        c[2] = -c[2];
    } else if s.invert == 2 {
        c[1] = -c[1];
        c[3] = -c[3];
    }
    c
}

pub fn stereo_enhancer_param_text(param: usize, v: f32) -> String {
    let p = [v; 6];
    let s = stereo_enhancer_from_params(&p);
    match param {
        0 => {
            let side = if s.pan < 0 { "L" } else if s.pan > 0 { "R" } else { "" };
            format!("{}% {}", s.pan.abs() * 100 / 128, side)
        }
        1 => {
            let vol = 1e-9f32.max(enhancer_volume(s.volume));
            let l = (vol as f64).log10() as f32;
            format!("{:.1} dB", 20.0 * l as f64)
        }
        2 => format!("{}%", s.separation * 100 / 96),
        3 => {
            if s.delay == 0 {
                "off".to_string()
            } else {
                format!("{} {:.1} ms", if s.delay > 0 { "R" } else { "L" }, enhancer_delay_units(s.delay) as f64 / 100.0)
            }
        }
        4 => if s.post != 0 { "post" } else { "pre" }.to_string(),
        5 => match s.invert {
            1 => "invert L",
            2 => "invert R",
            _ => "none",
        }
        .to_string(),
        _ => String::new(),
    }
}

#[derive(Default)]
pub struct StereoEnhancerEffect {
    core: MatrixCore,
    st: StereoEnhancerState,
    have: bool,
}

impl StereoEnhancerEffect {
    pub fn new() -> Self {
        Self::default()
    }

    fn apply(&mut self, s: StereoEnhancerState, all: bool) {
        let old = self.st;
        self.st = s;
        self.have = true;
        if all || old.delay != s.delay {
            self.core.set_delay(enhancer_delay_units(s.delay), s.delay > 0);
        }
        self.core.post = s.post > 0; // without a delay the order does not matter
        let c = enhancer_gains(&s);
        for k in 0..4 {
            self.core.gains[k].target = c[k];
        }
    }
}

impl Effect for StereoEnhancerEffect {
    fn prepare(&mut self, sample_rate: f64) {
        self.core.prepare(sample_rate);
        if self.have {
            let st = self.st;
            self.apply(st, true);
        }
    }

    fn reset(&mut self) {
        self.core.snap();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, params: &EffectParams, _bpm: f64) {
        let s = stereo_enhancer_from_params(params);
        self.apply(s, !self.have);
        run_matrix(&mut self.core, left, right, n, false);
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

pub fn make_stereo_enhancer() -> Box<dyn Effect> {
    Box::new(StereoEnhancerEffect::new())
}

// --------------------------------------------------------------------------------- Transient Processor

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TransientProcessorState {
    pub attack: i32,
    pub drive: i32,
    pub release: i32,
    pub gain: i32,
    pub attack_shape: i32,
    pub release_shape: i32,
    pub split: i32,
    pub balance: i32,
    pub on: i32,
}

impl Default for TransientProcessorState {
    fn default() -> Self {
        Self { attack: 80, drive: 0, release: 80, gain: 80, attack_shape: 1, release_shape: 1, split: 80, balance: 80, on: 1 }
    }
}

pub const TRANSIENT_PROCESSOR_PARAMS: usize = 9;
const TP_MAX: [i32; 9] = [160, 160, 160, 160, 2, 2, 160, 160, 1];

/// record 0xD5: i32 version (1) + 9 × i32 + editor options (ignored: they only drive FL's meters)
pub fn parse_transient_processor(d: &[u8]) -> Option<TransientProcessorState> {
    if d.len() < 40 || i32_at(d, 0) >= 2 {
        return None; // FL reads nothing from versions ≥ 2
    }
    let mut s = TransientProcessorState::default();
    let v: [&mut i32; 9] = [
        &mut s.attack,
        &mut s.drive,
        &mut s.release,
        &mut s.gain,
        &mut s.attack_shape,
        &mut s.release_shape,
        &mut s.split,
        &mut s.balance,
        &mut s.on,
    ];
    for (i, f) in v.into_iter().enumerate() {
        *f = i32_at(d, 4 + 4 * i);
    }
    Some(s)
}

pub fn transient_processor_to_params(s: &TransientProcessorState, p: &mut [f32]) {
    let raw = [s.attack, s.drive, s.release, s.gain, s.attack_shape, s.release_shape, s.split, s.balance, s.on];
    for i in 0..9 {
        p[i] = to_unit(raw[i], 0, TP_MAX[i]);
    }
}

pub fn transient_processor_from_params(p: &[f32]) -> TransientProcessorState {
    TransientProcessorState {
        attack: from_unit(p[0], 0, TP_MAX[0]),
        drive: from_unit(p[1], 0, TP_MAX[1]),
        release: from_unit(p[2], 0, TP_MAX[2]),
        gain: from_unit(p[3], 0, TP_MAX[3]),
        attack_shape: from_unit(p[4], 0, TP_MAX[4]),
        release_shape: from_unit(p[5], 0, TP_MAX[5]),
        split: from_unit(p[6], 0, TP_MAX[6]),
        balance: from_unit(p[7], 0, TP_MAX[7]),
        on: from_unit(p[8], 0, TP_MAX[8]),
    }
}

pub fn transient_processor_param_text(param: usize, v: f32) -> String {
    if param > 8 {
        return String::new();
    }
    let raw = from_unit(v, 0, TP_MAX[param]);
    let x = ((raw as f64 / TP_MAX[param] as f64) as f32) as f64;
    match param {
        0 | 2 => format!("{:.1}%", x * 200.0 - 100.0),
        1 => format!("{:.1} %", x * 100.0),
        3 => format!("{:.1} dB", (x - 0.5) * 18.0),
        4 | 5 => if raw == 0 { "Sharp" } else if raw == 1 { "Mid" } else { "Slow" }.to_string(),
        6 => format!("{:.1} Hz", x * x * 995.0 + 5.0),
        7 => {
            let dry = 1.0f64.min(2.0 * (1.0 - x));
            let wet = 1.0f64.min(2.0 * x);
            format!("{}% Dry/{}% Wet", (dry * 100.0) as i32, (wet * 100.0) as i32)
        }
        8 => if raw != 0 { "on" } else { "off" }.to_string(),
        _ => String::new(),
    }
}

fn powf_(a: f64, b: f64) -> f32 {
    a.powf(b) as f32
}

/// the transient engine (REA_rodada54 §4): a one-pole split, a detector driving a gain on the high
/// band, a soft saturator, all in single precision; parameters glide every 8 samples
struct TransientEngine {
    queue: [(i32, f32); 30],
    queued: usize,
    counter: i32,
    shown: [f32; 8],
    actual: [f32; 8],
    k: f32,
    inv: f32,
    fs_d: f32,
    lp: [f32; 3],
    hp: [f32; 3],
    lx1_l: f32,
    lx1_r: f32,
    ly1_l: f32,
    ly1_r: f32,
    hx1_l: f32,
    hx1_r: f32,
    hy1_l: f32,
    hy1_r: f32,
    gain: f32,
    g1: f32,
    g2: f32,
    drive: f32,
    drive_target: f32,
    attack_amt: f32,
    attack_target: f32,
    release_amt: f32,
    release_target: f32,
    out_scale: f32,
    out_scale_target: f32,
    out_unit: f32,
    attack_shape: f32,
    release_shape: f32,
    decay: f32,
    env_attack: f32,
    rel_base: f32,
    rel_range: f32,
    hold_decay: f32,
    peak_decay: f32,
    pk: f32,
    env: f32,
    hold: f32,
    slow: f32,
    peak: f32,
}

impl TransientEngine {
    fn new() -> Self {
        let mut e = Self {
            queue: [(0, 0.0); 30],
            queued: 0,
            counter: 0,
            shown: [0.5; 8],
            actual: [0.0; 8],
            k: 1e-05,
            inv: 0.0,
            fs_d: 44100.0,
            lp: [0.0; 3],
            hp: [0.0; 3],
            lx1_l: 0.0,
            lx1_r: 0.0,
            ly1_l: 0.0,
            ly1_r: 0.0,
            hx1_l: 0.0,
            hx1_r: 0.0,
            hy1_l: 0.0,
            hy1_r: 0.0,
            gain: 1.0,
            g1: 1.0,
            g2: 1.0,
            drive: 0.01,
            drive_target: 0.1,
            attack_amt: 0.0,
            attack_target: 0.0,
            release_amt: 0.0,
            release_target: 0.0,
            out_scale: 1.0,
            out_scale_target: 1.0,
            out_unit: 1.0,
            attack_shape: 1.0,
            release_shape: 1.0,
            decay: 0.0,
            env_attack: 0.0,
            rel_base: 0.0,
            rel_range: 0.0,
            hold_decay: 0.0,
            peak_decay: 0.0,
            pk: 0.0,
            env: 0.0,
            hold: 0.0,
            slow: 0.0,
            peak: 0.0,
        };
        e.detector_coefficients(44100.0);
        for i in 0..8 {
            e.apply(i, 0.5);
        }
        e
    }

    /// the host's parameter call: smoothed parameters are queued, the shapes apply at once
    fn set_parameter(&mut self, i: i32, x: f32) {
        if i == 4 || i == 5 {
            self.apply(i, x);
        } else if (0..8).contains(&i) {
            let mut found = false;
            for k in 0..self.queued {
                if self.queue[k].0 == i {
                    self.queue[k].1 = x;
                    found = true;
                    break;
                }
            }
            if !found && self.queued < 30 {
                self.queue[self.queued] = (i, x);
                self.queued += 1;
            }
        }
        if (0..8).contains(&i) {
            self.shown[i as usize] = x;
        }
    }

    /// the wrapper's call after a state load: every value at once
    fn apply_all(&mut self) {
        for i in 0..8 {
            self.apply(i, self.shown[i as usize]);
        }
    }

    fn set_sample_rate(&mut self, fs: f32) {
        self.k = 1.0 - powf_(0.1, 200.0 / fs as f64);
        self.detector_coefficients(fs);
        self.inv = 1.0 / fs;
        self.actual[6] = self.shown[6];
        self.crossover(self.shown[6]);
    }

    fn process(&mut self, in_l: &[f32], in_r: &[f32], out_l: &mut [f32], out_r: &mut [f32], n: usize) {
        for i in 0..n {
            self.counter += 1;
            if self.counter == 8 {
                self.counter = 0;
                let mut j = 0;
                while j < self.queued {
                    let idx = self.queue[j].0;
                    let target = self.queue[j].1;
                    let cur = self.actual[idx as usize];
                    let next = cur + (target - cur) * self.k;
                    if (next - target).abs() < 9.999999747378752e-05 {
                        self.apply(idx, target);
                        for m in j..self.queued - 1 {
                            self.queue[m] = self.queue[m + 1];
                        }
                        self.queued -= 1;
                    } else {
                        self.apply(idx, next);
                        j += 1;
                    }
                }
            }
            let l = in_l[i];
            let r = in_r[i];
            let y_r = self.lp[0] * r + self.lp[1] * self.lx1_r + self.lp[2] * self.ly1_r;
            let y_l = self.lp[0] * l + self.lp[1] * self.lx1_l + self.lp[2] * self.ly1_l;
            self.lx1_l = l;
            self.lx1_r = r;
            self.ly1_l = y_l;
            self.ly1_r = y_r;
            let h_r = self.hp[0] * r + self.hp[1] * self.hx1_r + self.hp[2] * self.hy1_r;
            let h_l = self.hp[1] * self.hx1_l + self.hp[0] * l + self.hp[2] * self.hy1_l;
            self.hx1_l = l;
            self.hx1_r = r;
            self.hy1_l = h_l;
            self.hy1_r = h_r;
            let (mut pa, mut pb) = (0.0f32, 0.0f32);
            self.detector(h_l, h_r, &mut pa, &mut pb);
            out_l[i] = (self.g1 * y_l + self.g2 * pa) * self.gain;
            out_r[i] = (self.g1 * y_r + self.g2 * pb) * self.gain;
        }
    }

    fn detector_coefficients(&mut self, fs: f32) {
        self.fs_d = fs;
        let d = fs as f64;
        self.decay = 0.1f64.powf(5.0 / d) as f32;
        self.env_attack = 1.0 - 0.1f64.powf(1.0 / (self.attack_shape as f64 * 0.01 * d)) as f32;
        self.rel_range = 0.1f64.powf(1.0 / (self.release_shape as f64 * 0.02 * d)) as f32;
        self.rel_base = 1.0 - self.rel_range;
        self.hold_decay = 0.1f64.powf(1.0 / (self.release_shape as f64 * 0.1 * d)) as f32;
        self.peak_decay = 0.1f64.powf(1.0 / (fs as f64 * 4.0)) as f32;
    }

    fn crossover(&mut self, v: f32) {
        let w = v * v * self.inv * 3125.884765625 + self.inv * 15.707963943481445;
        let t = (w as f64).tan() as f32;
        let d = 1.0 / (t + 1.0);
        self.hp[0] = d;
        self.hp[1] = -d;
        self.hp[2] = -((t - 1.0) * d);
        self.lp[0] = d * t;
        self.lp[1] = d * t;
        self.lp[2] = -((t - 1.0) * d);
    }

    fn apply(&mut self, i: i32, x: f32) {
        self.actual[i as usize] = x;
        match i {
            0 | 2 => {
                let u = ((x - 0.5) + x) - 0.5;
                let mut q = u * u;
                if !(u >= 0.0) {
                    q = -q;
                }
                if i == 0 {
                    self.attack_target = (if q >= 0.0 { 0.4000000059604645 } else { 0.6000000238418579 }) * q;
                } else {
                    self.release_target = if q >= 0.0 { q * 0.6000000238418579 } else { q };
                }
            }
            1 => {
                self.drive_target = if x < 0.10000000149011612 {
                    x * 9.0 + 0.10000000149011612
                } else {
                    powf_(15.0, ((x - 0.10000000149011612) * 1.111111044883728) as f64)
                };
            }
            3 => self.gain = powf_(10.0, ((x - 0.5) * 0.9000000357627869) as f64),
            4 | 5 => {
                let shape = if (x as f64) < 0.333 {
                    0.5
                } else if (x as f64) < 0.666 {
                    1.0
                } else {
                    2.0
                };
                if i == 4 {
                    self.attack_shape = shape;
                } else {
                    self.release_shape = shape;
                }
                let fs = self.fs_d;
                self.detector_coefficients(fs);
            }
            6 => self.crossover(x),
            7 => {
                self.g1 = ((1.0 - x) + (1.0 - x)).min(1.0);
                self.g2 = (x + x).min(1.0);
            }
            _ => {}
        }
    }

    fn saturate(v: f32) -> f32 {
        if v < -3.0 {
            return -1.0;
        }
        if v > 3.0 {
            return 1.0;
        }
        ((v * v + 27.0) * v) / (v * 9.0 * v + 27.0)
    }

    fn detector(&mut self, a: f32, b: f32, oa: &mut f32, ob: &mut f32) {
        let d_scale = self.out_unit * self.out_scale_target - self.out_scale;
        let d_attack = self.attack_target - self.attack_amt;
        let d_release = self.release_target - self.release_amt;
        let d_drive = self.drive_target - self.drive;
        let m = (b.abs() + a.abs()) * 0.5;
        self.pk = if m > self.pk { m } else { self.pk * self.decay };
        self.env = if m > self.env { (m - self.env) * self.env_attack + self.env } else { self.env * self.decay };
        let mut r = 1.0;
        if self.env > 0.0 {
            r = self.pk / self.env;
            if r >= 1.0 {
                if self.attack_amt >= 0.0 {
                    r = if r > 10.0 { 6.599999904632568 } else { r * (0.9600000381469727 - r * 0.003000000026077032 * r) };
                }
            } else {
                r = 1.0;
            }
        }
        self.peak = if m >= self.peak { m } else { self.peak * self.peak_decay };
        self.hold = if m >= self.hold { m } else { self.hold * self.hold_decay };
        let x6 = self.hold - self.slow;
        let mut q = 1.0;
        if self.release_amt >= 0.0 && self.hold > 0.0 {
            let h = self.hold + 9.999999747378752e-05;
            q = (h - self.slow) / h;
        }
        q = (q * 3.0).max(0.0).min(1.0);
        self.slow = (q * self.rel_range + self.rel_base) * x6 + self.slow;
        let mut t = 1.0;
        if self.slow > 9.999999974752427e-07 {
            t = self.peak / self.slow;
            if t >= 1.0 {
                if self.release_amt >= 0.0 {
                    t = if t > 20.0 { 12.0 } else { t * 0.8399999737739563 - (t * t) * (t * 0.0006000000284984708) };
                }
            } else {
                t = 1.0;
            }
        }
        let mut g = (t - 1.0) * self.release_amt + (r - 1.0) * self.attack_amt;
        g = if g >= 0.0 { g + 1.0 } else { 1.0 / (1.0 - g) };
        let ag = a * g;
        let bg = b * g;
        *oa = Self::saturate(self.drive * ag) / self.drive * self.out_scale;
        *ob = Self::saturate(self.drive * bg) / self.drive * self.out_scale;
        self.out_scale = d_scale + self.out_scale;
        self.attack_amt = d_attack + self.attack_amt;
        self.release_amt = d_release + self.release_amt;
        self.drive = d_drive + self.drive;
    }
}

pub struct TransientProcessorEffect {
    fs: f64,
    tail: i32,
    quiet: i32,
    fresh: bool,
    st: TransientProcessorState,
    engine: Option<TransientEngine>,
    out_l: [f32; FL_BLOCK],
    out_r: [f32; FL_BLOCK],
}

impl Default for TransientProcessorEffect {
    fn default() -> Self {
        Self {
            fs: 44100.0,
            tail: 66238,
            quiet: 0,
            fresh: true,
            st: TransientProcessorState::default(),
            engine: None,
            out_l: [0.0; FL_BLOCK],
            out_r: [0.0; FL_BLOCK],
        }
    }
}

impl TransientProcessorEffect {
    pub fn new() -> Self {
        Self::default()
    }

    fn unit(raw: i32, i: usize) -> f32 {
        (raw as f64 * (1.0 / TP_MAX[i] as f64)).clamp(0.0, 1.0) as f32
    }

    fn start(&mut self, s: TransientProcessorState) {
        let mut engine = TransientEngine::new();
        let raw = [s.attack, s.drive, s.release, s.gain, s.attack_shape, s.release_shape, s.split, s.balance, s.on];
        for i in 0..8 {
            engine.set_parameter(i as i32, Self::unit(raw[i], i));
        }
        engine.apply_all();
        engine.set_sample_rate(self.fs.round() as f32);
        self.engine = Some(engine);
        self.st = s;
        self.quiet = 0;
        self.fresh = false;
    }

    fn update(&mut self, s: TransientProcessorState) {
        let now = [s.attack, s.drive, s.release, s.gain, s.attack_shape, s.release_shape, s.split, s.balance, s.on];
        let was = [
            self.st.attack,
            self.st.drive,
            self.st.release,
            self.st.gain,
            self.st.attack_shape,
            self.st.release_shape,
            self.st.split,
            self.st.balance,
            self.st.on,
        ];
        if let Some(engine) = &mut self.engine {
            for i in 0..8 {
                if now[i] != was[i] {
                    engine.set_parameter(i as i32, Self::unit(now[i], i));
                }
            }
        }
        self.st = s;
    }

    fn block(&mut self, left: &mut [f32], right: &mut [f32], n: usize) {
        // after 1.5 s (+88 samples) of input within ±10⁻⁶ the plugin passes its input and the engine stops
        let mut silent = true;
        for i in 0..n {
            if silent {
                silent = left[i].abs() <= 9.999999974752427e-07 && right[i].abs() <= 9.999999974752427e-07;
            }
        }
        self.quiet = if silent { self.quiet - n as i32 } else { self.tail };
        if !(-(n as i32) < self.quiet) {
            self.quiet = -0x3fff_ffff;
            return;
        }
        if self.st.on == 0 {
            return;
        }
        if let Some(engine) = &mut self.engine {
            engine.process(left, right, &mut self.out_l, &mut self.out_r, n);
            left[..n].copy_from_slice(&self.out_l[..n]);
            right[..n].copy_from_slice(&self.out_r[..n]);
        }
    }
}

impl Effect for TransientProcessorEffect {
    fn prepare(&mut self, sample_rate: f64) {
        self.fs = if sample_rate > 0.0 { sample_rate } else { 44100.0 };
        self.tail = ((self.fs.round() as i64) as f64 * 1.5).round_ties_even() as i32 + 88;
        self.fresh = true;
    }

    fn reset(&mut self) {} // FL's Flush showed no effect on this plugin (REA_rodada54 §4.6)

    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, params: &EffectParams, _bpm: f64) {
        let s = transient_processor_from_params(params);
        if self.fresh {
            self.start(s);
        } else {
            self.update(s);
        }
        let _ftz = ScopedFlushDenormals::new();
        let mut done = 0;
        while done < n {
            let m = FL_BLOCK.min(n - done);
            self.block(&mut left[done..], &mut right[done..], m);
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

pub fn make_transient_processor() -> Box<dyn Effect> {
    Box::new(TransientProcessorEffect::new())
}

// ----------------------------------------------------------------------------------------------------- Spreader

/// FL's raw controls (new instance)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpreaderState {
    pub width: i32,
    pub separation: i32,
    pub low_bypass: i32,
    pub mono_bass: i32,
    pub enable: i32,
}

impl Default for SpreaderState {
    fn default() -> Self {
        Self { width: 5000, separation: 0, low_bypass: 10990, mono_bass: 0, enable: 1 }
    }
}

pub const SPREADER_PARAMS: usize = 5;

/// record 0xD5: u32 version (0x10002 / 0x10003) + 5 × i32 + editor options (ignored)
pub fn parse_spreader(d: &[u8]) -> Option<SpreaderState> {
    if d.len() < 24 {
        return None;
    }
    let version = i32_at(d, 0) as u32;
    if version != 0x10002 && version != 0x10003 {
        return None; // older layouts occur in no installation state
    }
    let mut s = SpreaderState::default();
    let v: [&mut i32; 5] = [&mut s.width, &mut s.separation, &mut s.low_bypass, &mut s.mono_bass, &mut s.enable];
    for (i, f) in v.into_iter().enumerate() {
        *f = i32_at(d, 4 + 4 * i);
    }
    Some(s)
}

const SP_LO: [i32; 5] = [0, -10000, 1000, 0, 0];
const SP_HI: [i32; 5] = [10000, 10000, 1000000, 1, 1];

/// FL's normalised control value (double, clamped), as the plugin hands it on
fn spreader_unit(raw: i32, i: usize) -> f64 {
    ((raw - SP_LO[i]) as f64 * (1.0 / (SP_HI[i] - SP_LO[i]) as f64)).clamp(0.0, 1.0)
}

/// low bypass control → Hz: 0…500 Hz over the first half, 500 Hz…10 kHz over the second, at least 10 Hz
fn spreader_low_hz(unit: f32) -> f32 {
    let mut x = unit as f64;
    let (mut lo, mut hi) = (0.0, 1000.0);
    if !(0.5 >= x) {
        x = (x - 0.5) * 2.0;
        lo = 500.0;
        hi = 10000.0;
    }
    let v = if x > 0.0 { x.ln().exp() } else { 0.0 };
    let hz = (lo + (hi - lo) * v) as f32;
    if hz.is_nan() || hz < 10.0 {
        10.0
    } else {
        hz
    }
}

pub fn spreader_to_params(s: &SpreaderState, p: &mut [f32]) {
    let raw = [s.width, s.separation, s.low_bypass, s.mono_bass, s.enable];
    for i in 0..5 {
        p[i] = to_unit(raw[i], SP_LO[i], SP_HI[i]);
    }
}

pub fn spreader_from_params(p: &[f32]) -> SpreaderState {
    SpreaderState {
        width: from_unit(p[0], SP_LO[0], SP_HI[0]),
        separation: from_unit(p[1], SP_LO[1], SP_HI[1]),
        low_bypass: from_unit(p[2], SP_LO[2], SP_HI[2]),
        mono_bass: from_unit(p[3], SP_LO[3], SP_HI[3]),
        enable: from_unit(p[4], SP_LO[4], SP_HI[4]),
    }
}

pub fn spreader_param_text(param: usize, v: f32) -> String {
    if param > 4 {
        return String::new();
    }
    let raw = from_unit(v, SP_LO[param], SP_HI[param]);
    match param {
        0 | 1 => format!("{:.0}%", raw as f64 / 100.0),
        2 => format!("{:.0} Hz", spreader_low_hz(spreader_unit(raw, 2) as f32) as f64),
        _ => if raw != 0 { "on" } else { "off" }.to_string(),
    }
}

/// FL's Spreader engine (REA_rodada54 §5): a Faust-built single-precision stereo widener with
/// smoothed controls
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
        let c0 = (if r > 1.0 { r } else { 1.0 }).min(192000.0);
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
            let d1 = (if n0 > 0 { n0 } else { 0 }).min(self.max_delay);
            let d2 = (if n1 > 0 { n1 } else { 0 }).min(self.max_delay);
            let a = self.line_a[((self.iota as i32 - d1) & 2047) as usize];
            let b = self.line_a[((self.iota as i32 - d2) & 2047) as usize];
            let x10 = ((a - b) * f - a) * self.w;
            let nbc = -(((self.b0 + x10) * 0.5 + self.cb4 * self.bc) * self.cb8);
            let nc8 = -(((x10 - self.b0) * self.cc4 + self.cb4 * self.c8) * self.cb8);
            let hps = hp_r + hp_l;
            let lows = low_r + low_l;
            let hx = nc8 * C796 + hps;
            self.line_b[io] = hps - lows;
            let c = self.line_b[((self.iota as i32 - d1) & 2047) as usize];
            let d = self.line_b[((self.iota as i32 - d2) & 2047) as usize];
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

const SQ8C: f32 = 2.8284270763397217;

pub struct SpreaderEffect {
    rate: i32,
    engine: SpreaderEngine,
    out_l: [f32; FL_BLOCK],
    out_r: [f32; FL_BLOCK],
}

impl Default for SpreaderEffect {
    fn default() -> Self {
        Self { rate: 44100, engine: SpreaderEngine::default(), out_l: [0.0; FL_BLOCK], out_r: [0.0; FL_BLOCK] }
    }
}

impl SpreaderEffect {
    pub fn new() -> Self {
        Self::default()
    }
}

impl Effect for SpreaderEffect {
    fn prepare(&mut self, sample_rate: f64) {
        self.rate = (if sample_rate > 0.0 { sample_rate } else { 44100.0 }).round() as i32;
        self.engine.constants(self.rate);
        self.engine.clear(); // the plugin clears its engine when the sample rate is set
    }

    fn reset(&mut self) {
        self.engine.clear(); // FL's Flush clears the engine too
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, params: &EffectParams, _bpm: f64) {
        let s = spreader_from_params(params);
        self.engine.width = spreader_unit(s.width, 0) as f32;
        self.engine.separation = spreader_unit(s.separation, 1) as f32;
        self.engine.low_bypass = spreader_low_hz(spreader_unit(s.low_bypass, 2) as f32);
        self.engine.mono_bass = s.mono_bass as f32;
        self.engine.enable = s.enable as f32;
        let _ftz = ScopedFlushDenormals::new();
        let mut done = 0;
        while done < n {
            let m = FL_BLOCK.min(n - done);
            self.engine.compute(&left[done..], &right[done..], &mut self.out_l, &mut self.out_r, m);
            // FL's engine diverges where its fixed 15 kHz section passes Nyquist: keep NaN/inf out of the mixer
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
    Box::new(SpreaderEffect::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params(v: f32) -> EffectParams {
        [v; 192]
    }

    #[test]
    fn shaper_state_round_trips() {
        assert!(parse_stereo_shaper(&[0; 35]).is_none());
        let mut d = vec![0u8; 36];
        let raw = [0i32, 12800, 12800, 0, 0, 0, 0, 0];
        for (i, v) in raw.iter().enumerate() {
            d[4 + 4 * i..8 + 4 * i].copy_from_slice(&v.to_le_bytes());
        }
        let s = parse_stereo_shaper(&d).unwrap();
        assert_eq!(s, StereoShaperState::default());
        let mut p = [0.0f32; 8];
        stereo_shaper_to_params(&s, &mut p);
        assert_eq!(stereo_shaper_from_params(&p), s);
    }

    #[test]
    fn enhancer_state_round_trips() {
        assert!(parse_stereo_enhancer(&[0; 23]).is_none());
        let s = StereoEnhancerState::default();
        let mut d = vec![0u8; 24];
        let raw = [s.pan, s.volume, s.separation, s.delay, s.post, s.invert];
        for (i, v) in raw.iter().enumerate() {
            d[4 * i..4 + 4 * i].copy_from_slice(&v.to_le_bytes());
        }
        assert_eq!(parse_stereo_enhancer(&d).unwrap(), s);
        let mut p = [0.0f32; 6];
        stereo_enhancer_to_params(&s, &mut p);
        assert_eq!(stereo_enhancer_from_params(&p), s);
    }

    #[test]
    fn transient_state_versions_and_params() {
        assert!(parse_transient_processor(&[0; 39]).is_none());
        let mut d = vec![0u8; 40];
        d[0..4].copy_from_slice(&2i32.to_le_bytes());
        assert!(parse_transient_processor(&d).is_none()); // FL reads nothing from versions ≥ 2
        d[0..4].copy_from_slice(&1i32.to_le_bytes());
        let s = parse_transient_processor(&d).unwrap();
        assert_eq!(s.attack, 0);
        let mut p = [0.5f32; 9];
        transient_processor_to_params(&TransientProcessorState::default(), &mut p);
        assert_eq!(transient_processor_from_params(&p), TransientProcessorState::default());
    }

    #[test]
    fn spreader_state_versions() {
        assert!(parse_spreader(&[0; 23]).is_none());
        let mut d = vec![0u8; 24];
        d[0..4].copy_from_slice(&0x10001i32.to_le_bytes());
        assert!(parse_spreader(&d).is_none());
        d[0..4].copy_from_slice(&0x10003i32.to_le_bytes());
        let def = SpreaderState::default();
        for (i, v) in [def.width, def.separation, def.low_bypass, def.mono_bass, def.enable].iter().enumerate() {
            d[4 + 4 * i..8 + 4 * i].copy_from_slice(&v.to_le_bytes());
        }
        assert_eq!(parse_spreader(&d).unwrap(), def);
        let mut p = [0.0f32; 5];
        spreader_to_params(&SpreaderState::default(), &mut p);
        assert_eq!(spreader_from_params(&p), SpreaderState::default());
    }

    #[test]
    fn knob_laws() {
        assert_eq!(matrix_gain(12800), 1.0);
        assert_eq!(matrix_gain(-12800), -1.0);
        assert_eq!(matrix_gain(0), 0.0);
        assert_eq!(delay_units(0.0), 0.0);
        assert!(shaper_phase_hz(0) >= 21999.0 && shaper_phase_hz(4096) <= 10.0 + 1e-4);
        assert_eq!(enhancer_volume(256), 1.0);
        assert_eq!(spreader_low_hz(0.0), 10.0);
        assert!(spreader_low_hz(1.0) > 9000.0);
    }

    #[test]
    fn shaper_delay_and_difference() {
        let mut fx = StereoShaperEffect::new();
        fx.prepare(48000.0);
        let mut p = params(0.0);
        // left gain 1, delay on the right channel
        stereo_shaper_to_params(&StereoShaperState { delay: 4096, ..Default::default() }, &mut p);
        p[7] = 0.0;
        let n = 64;
        let mut l: Vec<f32> = (0..n).map(|i| i as f32).collect();
        let mut r: Vec<f32> = (0..n).map(|i| i as f32).collect();
        fx.process(&mut l, &mut r, n, &p, 120.0);
        // the right channel is delayed, so it lags the left
        assert!(r[0] == 0.0 && l[0] == 0.0);
        assert!(r[n - 1] < l[n - 1]);

        // difference: input − output
        let mut fx = StereoShaperEffect::new();
        fx.prepare(48000.0);
        let mut p = params(0.5);
        p[7] = 1.0;
        let mut l = vec![1.0f32; 8];
        let mut r = vec![1.0f32; 8];
        fx.process(&mut l, &mut r, 8, &p, 120.0);
        assert!(l.iter().all(|v| v.is_finite()) && r.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn enhancer_and_transient_and_spreader_run_finite() {
        let mut fx = StereoEnhancerEffect::new();
        fx.prepare(44100.0);
        let p = params(0.5);
        let mut l = vec![0.25f32; 100];
        let mut r = vec![-0.5f32; 100];
        fx.process(&mut l, &mut r, 100, &p, 120.0);
        assert!(l.iter().chain(r.iter()).all(|v| v.is_finite()));

        let mut fx = TransientProcessorEffect::new();
        fx.prepare(44100.0);
        let p = params(0.5);
        let mut l = vec![0.5f32; 700];
        let mut r = vec![0.25f32; 700];
        fx.process(&mut l, &mut r, 700, &p, 120.0);
        assert!(l.iter().chain(r.iter()).all(|v| v.is_finite()));

        let mut fx = SpreaderEffect::new();
        fx.prepare(44100.0);
        let p = params(0.5);
        let mut l = vec![0.5f32; 700];
        let mut r = vec![0.25f32; 700];
        fx.process(&mut l, &mut r, 700, &p, 120.0);
        assert!(l.iter().chain(r.iter()).all(|v| v.is_finite()));
    }

    #[test]
    fn param_texts() {
        assert_eq!(stereo_shaper_param_text(4, 0.5), "off");
        assert_eq!(stereo_shaper_param_text(6, 0.0), "pre");
        assert_eq!(stereo_shaper_param_text(7, 1.0), "difference");
        assert!(stereo_enhancer_param_text(1, 1.0).ends_with("dB"));
        assert_eq!(transient_processor_param_text(4, 0.0), "Sharp");
        assert_eq!(transient_processor_param_text(8, 1.0), "on");
        assert_eq!(spreader_param_text(3, 0.0), "off");
    }
}

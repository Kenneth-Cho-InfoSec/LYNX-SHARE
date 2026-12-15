//! Port of `src/core/KiloheartsDsp.h`: the Kilohearts snap-in laws of FL's Effector
//! (Ring Mod, Reverser, Resonator, Phase Distortion, Shaper, Comb Filter, Chorus, Trance Gate,
//! Phaser, Distortion, Bitcrush, Frequency Shifter, Ensemble, Nonlinear Filter, Flanger,
//! Dual Delay, Ensemble 2, Ring Mod 2x, Formant Filter, Delay and Clipper), one law at a time,
//! stereo (docs/analise/REA_rodada190nb/nh/oc/py/qz; clean-room: LYNX's own formulas).
//!
//! Hidden Effector parameters: `[12]` law code / 64, then the law's values from `[13]`; the mix
//! is Effector's own Wet knob. Float arithmetic keeps the header's order and precision.

#![allow(clippy::needless_range_loop, clippy::too_many_arguments, clippy::manual_range_contains)]

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Law {
    None = 0,
    RingMod,
    Reverser,
    Resonator,
    PhaseDistortion,
    Shaper,
    Comb,
    Chorus,
    TranceGate,
    Distortion,
    Bitcrush,
    FreqShift,
    Phaser,
    Ensemble,
    NonlinearFilter,
    Flanger,
    DualDelay,
    Ensemble2,
    RingMod2,
    Formant,
    Delay,
    Clipper,
}

pub const LAW_PARAM: usize = 12;
pub const VALUE_PARAM: usize = 13;
pub const SHAPER_COUNT_PARAM: usize = 17;
pub const SHAPER_POINT_PARAM: usize = 18;
pub const MAX_SHAPER_POINTS: usize = 12;
pub const GATE_STEP_PARAM: usize = 24;
pub const MAX_GATE_STEPS: usize = 64;
pub const LAST_PARAM: usize = GATE_STEP_PARAM + MAX_GATE_STEPS;

pub fn law_code(l: Law) -> i32 {
    let k = l as i32;
    if k <= 5 {
        8 * k
    } else {
        41 + (k - 6)
    }
}

pub fn law_of(v: f32) -> Law {
    let c = (v as f64 * 64.0).round() as i32;
    if (8..=40).contains(&c) && c % 8 == 0 {
        return law_from_code(c / 8);
    }
    if (41..=56).contains(&c) {
        return law_from_code(6 + c - 41);
    }
    Law::None
}

fn law_from_code(k: i32) -> Law {
    match k {
        0 => Law::None,
        1 => Law::RingMod,
        2 => Law::Reverser,
        3 => Law::Resonator,
        4 => Law::PhaseDistortion,
        5 => Law::Shaper,
        6 => Law::Comb,
        7 => Law::Chorus,
        8 => Law::TranceGate,
        9 => Law::Distortion,
        10 => Law::Bitcrush,
        11 => Law::FreqShift,
        12 => Law::Phaser,
        13 => Law::Ensemble,
        14 => Law::NonlinearFilter,
        15 => Law::Flanger,
        16 => Law::DualDelay,
        17 => Law::Ensemble2,
        18 => Law::RingMod2,
        19 => Law::Formant,
        20 => Law::Delay,
        21 => Law::Clipper,
        _ => Law::None,
    }
}

pub fn law_value(l: Law) -> f32 {
    law_code(l) as f32 / 64.0
}

pub fn law_latency(l: Law) -> i32 {
    if l == Law::Comb || l == Law::RingMod2 {
        7
    } else if l == Law::Flanger {
        16
    } else {
        0
    }
}

pub const PI: f64 = 3.141592653589793;
pub const TWO_PI: f64 = 6.283185307179586;

pub mod enc {
    use super::{clamp01_pub, PI};

    pub fn clamp01(v: f64) -> f64 {
        clamp01_pub(v)
    }
    pub fn ring_hz(v: f32) -> f64 {
        10.0 * 2048.0f64.powf(clamp01(v as f64))
    }
    pub fn ring_hz_value(hz: f64) -> f32 {
        clamp01((hz.max(1e-3) / 10.0).ln() / 2048.0f64.ln()) as f32
    }
    pub fn reverser_beats(index: i32) -> f64 {
        const BEATS: [f64; 7] = [1.0, 2.0 / 3.0, 0.5, 1.0 / 3.0, 0.25, 1.0 / 6.0, 0.125];
        BEATS[index.clamp(0, 6) as usize]
    }
    pub fn resonator_decay(v: f32) -> f64 {
        0.001 * 10.0f64.powf(4.0 * clamp01(v as f64))
    }
    pub fn resonator_decay_value(s: f64) -> f32 {
        clamp01((s.max(1e-6) / 0.001).log10() / 4.0) as f32
    }
    pub fn tone_hz(v: f32) -> f64 {
        20.0 * 500.0f64.powf(clamp01(v as f64))
    }
    pub fn tone_value(hz: f64) -> f32 {
        clamp01((hz.max(1e-3) / 20.0).ln() / 500.0f64.ln()) as f32
    }
    pub fn logv(v: f32, lo: f64, hi: f64) -> f64 {
        lo * (hi / lo).powf(clamp01(v as f64))
    }
    pub fn log_value(x: f64, lo: f64, hi: f64) -> f32 {
        clamp01((x.max(lo) / lo).ln() / (hi / lo).ln()) as f32
    }
    pub fn time_s(v: f32) -> f64 {
        let c = clamp01(v as f64);
        10.0 * c * c
    }
    pub fn time_value(t: f64) -> f32 {
        clamp01((t.max(0.0) / 10.0).sqrt()) as f32
    }
    pub const COMB_LO: f64 = 10.0;
    pub const COMB_HI: f64 = 24000.0;
    pub const RATE_LO: f64 = 0.01;
    pub const RATE_HI: f64 = 20.0;
    pub const DRIVE_LO: f64 = 0.25;
    pub const DRIVE_HI: f64 = 16.0;
    pub const CRUSH_LO: f64 = 100.0;
    pub const CRUSH_HI: f64 = 50000.0;
    pub const NLF_CUT_LO: f64 = 20.0;
    pub const NLF_CUT_HI: f64 = 20480.0;
    pub const NLF_Q_LO: f64 = 0.5;
    pub const NLF_Q_HI: f64 = 24.0;
    pub const FL_SECONDS: f32 = 64.0;
    pub const FL_RATE_HZ: f32 = 32.0;
    pub const DD_SECONDS: f32 = 16.0;
    pub const DD_RATIO: f32 = 4.0;

    pub fn gate_steps_per_beat(v: f32) -> f64 {
        const STEPS: [f64; 7] = [2.0, 3.0, 4.0, 6.0, 8.0, 12.0, 16.0];
        STEPS[((6.0 * clamp01(v as f64)).round() as i32).clamp(0, 6) as usize]
    }

    #[allow(unused)]
    fn _pi() -> f64 {
        PI
    }
}

pub(crate) fn clamp01_pub(v: f64) -> f64 {
    v.clamp(0.0, 1.0)
}

// ---- a delay line read back with a 4-point Catmull-Rom interpolation (Resonator) ----

#[derive(Clone, Default)]
pub struct Ring {
    d: Vec<f32>,
    mask: u32,
    w: u32,
}

impl Ring {
    pub fn allocate(&mut self, min_size: usize) {
        let mut n = 16usize;
        while n < min_size {
            n <<= 1;
        }
        self.d = vec![0.0; n];
        self.mask = n as u32 - 1;
        self.w = 0;
    }
    pub fn clear(&mut self) {
        self.d.fill(0.0);
        self.w = 0;
    }
    pub fn ready(&self) -> bool {
        !self.d.is_empty()
    }
    pub fn push(&mut self, v: f32) {
        self.w = self.w.wrapping_add(1) & self.mask;
        self.d[self.w as usize] = v;
    }
    pub fn back(&self, i: u32) -> f32 {
        self.d[(self.w.wrapping_sub(i) & self.mask) as usize]
    }
    // the value `delay` samples before the next sample (delay >= 2)
    pub fn read(&self, delay: f64) -> f32 {
        let delay = delay.clamp(2.0, self.mask as f64 - 4.0);
        let i0 = delay as u32;
        let t = (1.0 - (delay - i0 as f64)) as f32;
        let p0 = self.back(i0 + 1);
        let p1 = self.back(i0);
        let p2 = self.back(i0 - 1);
        let p3 = self.back(i0 - 2);
        p1 + 0.5 * t * (p2 - p0 + t * (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3 + t * (3.0 * (p1 - p2) + p3 - p0)))
    }
}

#[derive(Clone, Copy)]
struct Ramp {
    start: f32,
    target: f32,
    value: f32,
    inc: f32,
    t: f32,
    fresh: bool,
}

impl Default for Ramp {
    fn default() -> Self {
        Self { start: 0.0, target: 0.0, value: 0.0, inc: 0.0, t: 0.0, fresh: true }
    }
}

impl Ramp {
    fn set(&mut self, v: f32, steps: i32) {
        self.t = 0.0;
        if self.fresh {
            self.start = v;
            self.target = v;
            self.value = v;
            self.inc = 0.0;
            self.fresh = false;
        } else if ((v - self.target).abs() as f64) < 1e-15 {
            self.start = v;
            self.target = v;
            self.value = v;
            self.inc = 0.0;
        } else {
            self.start = self.target;
            self.value = self.target;
            self.target = v;
            self.inc = 1.0 / steps as f32;
        }
    }
    fn snap(&mut self, v: f32) {
        self.start = v;
        self.target = v;
        self.value = v;
        self.inc = 0.0;
        self.t = 0.0;
        self.fresh = false;
    }
    fn step(&mut self) -> f32 {
        self.t += 1.0;
        self.value = (self.target - self.start) * self.t * self.inc + self.start;
        self.value
    }
}

#[derive(Clone, Copy)]
struct RampD {
    start: f64,
    target: f64,
    value: f64,
    inc: f64,
    t: f64,
    fresh: bool,
}

impl Default for RampD {
    fn default() -> Self {
        Self { start: 0.0, target: 0.0, value: 0.0, inc: 0.0, t: 0.0, fresh: true }
    }
}

impl RampD {
    fn set(&mut self, v: f64, steps: i32) {
        self.t = 0.0;
        if self.fresh {
            self.start = v;
            self.target = v;
            self.value = v;
            self.inc = 0.0;
            self.fresh = false;
        } else if (v - self.target).abs() < 1e-15 {
            self.start = v;
            self.target = v;
            self.value = v;
            self.inc = 0.0;
        } else {
            self.start = self.target;
            self.value = self.target;
            self.target = v;
            self.inc = 1.0f32 as f64 / steps as f32 as f64;
        }
    }
    fn step(&mut self) -> f64 {
        self.t += 1.0;
        self.value = (self.target - self.start) * self.t * self.inc + self.start;
        self.value
    }
}

// a delay line as the snapins keep it: read before the write, the read clamped to what has been written (from 3)
#[derive(Clone, Default)]
struct Line {
    ring: usize, // index into Engine's rings (set in the resets)
    fill: u32,
}

impl Line {
    fn at(&self, ring: &Ring, d: u32) -> f32 {
        ring.back(d.min(self.fill))
    }
    fn catmull(&self, ring: &Ring, d: f32) -> f32 {
        let i0 = d as i32 as u32;
        let i = (i0 + 2).min(self.fill);
        let t = (1.0 - d) + d as i32 as f32;
        let t2 = t * t;
        let p0 = ring.back(i);
        let p1 = ring.back(i - 1);
        let p2 = ring.back(i - 2);
        let p3 = ring.back(i - 3);
        (-0.5 * t + (-0.5 * t + 1.0) * t2) * p0
            + (1.0 + (1.5 * t - 2.5) * t2) * p1
            + (0.5 * t + (-1.5 * t + 2.0) * t2) * p2
            + ((0.5 * t - 0.5) * t2) * p3
    }
}

#[derive(Clone, Copy, Default)]
struct Hilbert {
    xa: [f64; 4],
    ya: [f64; 4],
    xb: [f64; 4],
    yb: [f64; 4],
    xa2: [f64; 4],
    ya2: [f64; 4],
    xb2: [f64; 4],
    yb2: [f64; 4],
    b_delay: f64,
}

#[derive(Clone, Copy, Default)]
struct BiquadD {
    x1: f64,
    x2: f64,
    y1: f64,
    y2: f64,
}

#[derive(Clone, Copy, Default)]
struct ShaperState {
    f1: f64,
    f2: f64,
    t1: f64,
    ty: f64,
    x1: f64,
    x2: f64,
    y1: f64,
    y2: f64,
}

#[derive(Clone, Copy)]
struct PhaserStage {
    s1: [f64; 2],
    s2: [f64; 2],
    g: [f64; 2],
    fresh: bool,
}

impl Default for PhaserStage {
    fn default() -> Self {
        Self { s1: [0.0; 2], s2: [0.0; 2], g: [0.0; 2], fresh: true }
    }
}

impl Default for EnsVoice2 {
    fn default() -> Self {
        Self { g_old: [0.0; 2], g_new: [0.0; 2], g_t: 0.0, g_inc: 0.0, g_fresh: true, cut: Ramp::default(), s1: [0.0; 2], s2: [0.0; 2] }
    }
}

#[derive(Clone, Copy, Default)]
struct EnsVoice {
    s1: [f64; 2],
    s2: [f64; 2],
}

#[derive(Clone, Copy, Default)]
struct FlUp {
    x: [f32; 32],
}

#[derive(Clone, Copy)]
struct EnsVoice2 {
    g_old: [f32; 2],
    g_new: [f32; 2],
    g_t: f32,
    g_inc: f32,
    g_fresh: bool,
    cut: Ramp,
    s1: [f64; 2],
    s2: [f64; 2],
}

#[derive(Clone, Copy, Default)]
struct FmSection {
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

impl FmSection {
    fn run(&mut self, c: usize, x: f64) -> f64 {
        let y = self.b2 * self.x2[c] + self.b1 * self.x1[c] + self.b0 * x
            - (self.a2 * self.y2[c] + self.a1 * self.y1[c]);
        self.x2[c] = self.x1[c];
        self.x1[c] = x;
        self.y2[c] = self.y1[c];
        self.y1[c] = y;
        y
    }
    fn clear(&mut self) {
        for c in 0..2 {
            self.x1[c] = 0.0;
            self.x2[c] = 0.0;
            self.y1[c] = 0.0;
            self.y2[c] = 0.0;
        }
    }
}

#[derive(Clone, Copy, Default)]
struct CrushState {
    held: [f32; 2],
    prev: [f32; 2],
    phase: [f64; 2],
}

#[derive(Clone, Copy, Default)]
struct Rm2Channel {
    x: [f32; 8],
    u: [f32; 15],
    m_prev: f32,
    w1: f64,
    w2: f64,
}

#[derive(Clone, Copy, Default)]
struct NlfCoefs {
    g: f64,
    k: f64,
    drive: f64,
    c_lp: f64,
    c_bp: f64,
    c_hp: f64,
    c_in: f64,
}

#[derive(Clone, Copy, Default)]
struct Cheby2 {
    b0: [f64; 5],
    b1: [f64; 5],
    b2: [f64; 5],
    a1: [f64; 5],
    a2: [f64; 5],
    x1: [f64; 5],
    x2: [f64; 5],
    y1: [f64; 5],
    y2: [f64; 5],
}

impl Cheby2 {
    fn design(&mut self, edge_hz: f64, rate: f64, stop_db: f64) {
        const ORDER: i32 = 10;
        let eps = 1.0 / (10.0f64.powf(stop_db / 10.0) - 1.0).sqrt();
        let mu = (1.0 / eps).asinh() / ORDER as f64;
        let k = 1.0 / (PI * edge_hz / rate).tan();
        for s in 0..5 {
            let th = PI * (2.0 * s as f64 + 1.0) / (2.0 * ORDER as f64);
            let sr = -mu.sinh() * th.sin();
            let si = mu.cosh() * th.cos();
            let den = sr * sr + si * si;
            let pr = sr / den;
            let pim = -si / den;
            let z = 1.0 / (th.cos() * th.cos());
            let b = -2.0 * pr;
            let c = pr * pr + pim * pim;
            let g = c / z;
            let a0 = k * k + b * k + c;
            self.b0[s] = g * (k * k + z) / a0;
            self.b1[s] = g * 2.0 * (z - k * k) / a0;
            self.b2[s] = self.b0[s];
            self.a1[s] = 2.0 * (c - k * k) / a0;
            self.a2[s] = (k * k - b * k + c) / a0;
        }
    }
    fn clear(&mut self) {
        for s in 0..5 {
            self.x1[s] = 0.0;
            self.x2[s] = 0.0;
            self.y1[s] = 0.0;
            self.y2[s] = 0.0;
        }
    }
    fn run(&mut self, input: f32) -> f32 {
        let mut v = input;
        for s in 0..5 {
            let x = v as f64;
            let y = self.b0[s] * x + self.b1[s] * self.x1[s] + self.b2[s] * self.x2[s]
                - self.a1[s] * self.y1[s]
                - self.a2[s] * self.y2[s];
            self.x2[s] = self.x1[s];
            self.x1[s] = x;
            self.y2[s] = self.y1[s];
            self.y1[s] = y;
            v = y as f32;
        }
        v
    }
}

#[derive(Clone, Copy, Default)]
struct Cheby2x2 {
    c: Cheby2,
    x1: [[f64; 2]; 5],
    x2: [[f64; 2]; 5],
    y1: [[f64; 2]; 5],
    y2: [[f64; 2]; 5],
}

impl Cheby2x2 {
    fn clear(&mut self) {
        self.x1 = [[0.0; 2]; 5];
        self.x2 = [[0.0; 2]; 5];
        self.y1 = [[0.0; 2]; 5];
        self.y2 = [[0.0; 2]; 5];
    }
    fn run(&mut self, a: &mut f32, b: &mut f32) {
        let mut v = [*a, *b];
        for s in 0..5 {
            let b0 = self.c.b0[s];
            let b1 = self.c.b1[s];
            let b2 = self.c.b2[s];
            let a1 = self.c.a1[s];
            let a2 = self.c.a2[s];
            for k in 0..2 {
                let x = v[k] as f64;
                let y = b0 * x + b1 * self.x1[s][k] + b2 * self.x2[s][k] - a1 * self.y1[s][k] - a2 * self.y2[s][k];
                self.x2[s][k] = self.x1[s][k];
                self.x1[s][k] = x;
                self.y2[s][k] = self.y1[s][k];
                self.y1[s][k] = y;
                v[k] = y as f32;
            }
        }
        *a = v[0];
        *b = v[1];
    }
}

#[derive(Clone, Copy, Default)]
struct Oversampler {
    up: Cheby2,
    down: Cheby2,
    factor: i32,
    for_rate: f64,
    for_up: f64,
    for_down: f64,
    for_stop: f64,
}

impl Oversampler {
    fn configure(&mut self, rate: f64, up_hz: f64, down_hz: f64, stop_db: f64) {
        if rate == self.for_rate && up_hz == self.for_up && down_hz == self.for_down && stop_db == self.for_stop {
            return;
        }
        self.for_rate = rate;
        self.for_up = up_hz;
        self.for_down = down_hz;
        self.for_stop = stop_db;
        self.factor = ((150000.0f32 / rate as f32).ceil() as i32).clamp(1, 16);
        self.up.design(up_hz.max(1.0).min(0.55 * rate), self.factor as f64 * rate, stop_db);
        self.down.design(down_hz.max(1.0).min(0.55 * rate), self.factor as f64 * rate, stop_db);
    }
    fn clear(&mut self) {
        self.up.clear();
        self.down.clear();
    }
}

#[derive(Clone, Copy, Default)]
struct Cheby2Hp {
    b0: [f64; 6],
    b1: [f64; 6],
    b2: [f64; 6],
    a1: [f64; 6],
    a2: [f64; 6],
    x1: [f64; 6],
    x2: [f64; 6],
    y1: [f64; 6],
    y2: [f64; 6],
}

impl Cheby2Hp {
    fn design(&mut self, edge_hz: f64, rate: f64) {
        const ORDER: i32 = 12;
        const STOP_DB: f64 = 55.0;
        let eps = 1.0 / (10.0f64.powf(STOP_DB / 10.0) - 1.0).sqrt();
        let mu = (1.0 / eps).asinh() / ORDER as f64;
        let k = 1.0 / (PI * edge_hz.min(0.49 * rate) / rate).tan();
        for s in 0..6 {
            let th = PI * (2.0 * s as f64 + 1.0) / (2.0 * ORDER as f64);
            let sr = -mu.sinh() * th.sin();
            let si = mu.cosh() * th.cos();
            let den = sr * sr + si * si;
            let pr = sr / den;
            let pim = -si / den;
            let z = 1.0 / (th.cos() * th.cos());
            let b = -2.0 * pr;
            let c = pr * pr + pim * pim;
            let g = c / z;
            let kk = k * k;
            let a0 = 1.0 + b * k + c * kk;
            self.b0[s] = g * (1.0 + z * kk) / a0;
            self.b1[s] = g * (2.0 - 2.0 * z * kk) / a0;
            self.b2[s] = self.b0[s];
            self.a1[s] = (2.0 - 2.0 * c * kk) / a0;
            self.a2[s] = (1.0 - b * k + c * kk) / a0;
        }
    }
    fn clear(&mut self) {
        for s in 0..6 {
            self.x1[s] = 0.0;
            self.x2[s] = 0.0;
            self.y1[s] = 0.0;
            self.y2[s] = 0.0;
        }
    }
    fn run(&mut self, input: f64) -> f64 {
        let mut v = input;
        for s in 0..6 {
            let y = self.b0[s] * v + self.b1[s] * self.x1[s] + self.b2[s] * self.x2[s]
                - self.a1[s] * self.y1[s]
                - self.a2[s] * self.y2[s];
            self.x2[s] = self.x1[s];
            self.x1[s] = v;
            self.y2[s] = self.y1[s];
            self.y1[s] = y;
            v = y;
        }
        v
    }
}

const NLF_HALF_BAND_COEFS: usize = 8;
const NLF_HALF_BAND_TBW: f64 = 0.054;

#[derive(Clone, Copy)]
struct NlfHalfBand {
    a: [f64; NLF_HALF_BAND_COEFS],
}

impl Default for NlfHalfBand {
    fn default() -> Self {
        let n = NLF_HALF_BAND_COEFS;
        let order = 2 * n + 1;
        let k = ((1.0 - 2.0 * NLF_HALF_BAND_TBW) * PI / 4.0).tan().powi(2);
        let kp = (1.0 - k * k).powf(0.25);
        let e = 0.5 * (1.0 - kp) / (1.0 + kp);
        let q = e + 2.0 * e.powi(5) + 15.0 * e.powi(9) + 150.0 * e.powi(13);
        let mut a = [0.0f64; NLF_HALF_BAND_COEFS];
        for i in 1..=n {
            let mut num = 0.0;
            let mut den = 0.0;
            for m in 0..12 {
                num += (if m % 2 == 0 { 1.0 } else { -1.0 })
                    * q.powf((m * (m + 1)) as f64)
                    * ((2 * m + 1) as f64 * i as f64 * PI / order as f64).sin();
            }
            for m in 1..12 {
                den += (if m % 2 == 0 { 1.0 } else { -1.0 }) * q.powf((m * m) as f64) * (2.0 * m as f64 * i as f64 * PI / order as f64).cos();
            }
            let w = 2.0 * q.powf(0.25) * num / (1.0 + 2.0 * den);
            let w2 = w * w;
            let x = ((1.0 - w2 * k) * (1.0 - w2 / k)).sqrt() / (1.0 + w2);
            a[i - 1] = (1.0 - x) / (1.0 + x);
        }
        Self { a }
    }
}

#[derive(Clone, Copy, Default)]
struct NlfBranch {
    x1: [f64; NLF_HALF_BAND_COEFS],
    y1: [f64; NLF_HALF_BAND_COEFS],
}

impl NlfBranch {
    fn run(&mut self, a: &[f64; NLF_HALF_BAND_COEFS], first: usize, mut v: f64) -> f64 {
        let mut j = 0;
        let mut s = first;
        while s < NLF_HALF_BAND_COEFS {
            let y = a[s] * (v - self.y1[j]) + self.x1[j];
            self.x1[j] = v;
            self.y1[j] = y;
            v = y;
            s += 2;
            j += 1;
        }
        v
    }
}

#[derive(Clone, Copy, Default)]
struct NlfChannel {
    up0: NlfBranch,
    up1: NlfBranch,
    dn0: NlfBranch,
    dn1: NlfBranch,
    hist: [f32; 4],
    lp: f64,
    bp: f64,
    c1: [f64; 3],
    c2: [f64; 3],
    d1: [f64; 3],
    d2: [f64; 3],
    dc: [f64; 4],
}

const R_LINE_L: usize = 0;
const R_LINE_R: usize = 1;
const R_RES_L: usize = 2;
const R_RES_R: usize = 3;
const R_REV_L: usize = 4;
const R_REV_R: usize = 5;
const R_DD2_L: usize = 6;
const R_DD2_R: usize = 7;
const RINGS: usize = 8;

const FL_A_L: usize = 0;
const FL_A_R: usize = 1;
const FL_B_L: usize = 2;
const FL_B_R: usize = 3;
const DD1_L: usize = 4;
const DD1_R: usize = 5;
const DD2_L: usize = 6;
const DD2_R: usize = 7;
const ENS_L: usize = 8;
const ENS_R: usize = 9;
const DL_L: usize = 10;
const DL_R: usize = 11;
const LINES: usize = 12;

// ---- the engine: one law at a time, stereo ----

pub struct Engine {
    fs: f64,
    song_beats: f64,
    song_known: bool,
    rings: [Ring; RINGS],
    lines: [Line; LINES],

    ring_phase: f64,
    ring_asleep: bool,
    ring_silent: i32,

    rev_a: f64,
    rev_count_a: i64,
    rev_count_b: i64,
    rev_fill: u32,
    rev_waiting: bool,

    hil: [Hilbert; 2],
    tone: [BiquadD; 2],
    shaper_state: [ShaperState; 2],

    comb_fill: u32,
    comb_w: [f64; 16],
    comb_w_for: f64,

    lfo_phase: f32,
    quiet_run: i64,

    gate_pos: f64,
    last_song: f64,
    gate_step: i32,
    gate_env_state: i32,
    gate_env: f32,
    gate_open: bool,

    phaser_phase: f32,
    phaser_stages: [PhaserStage; 7],

    overs: [Oversampler; 2],

    dist_env: [f32; 2],
    dist_prev: [f32; 2],
    dist_up: Cheby2x2,
    dist_down: Cheby2x2,
    dist_prev_set: bool,
    dist_dc: [BiquadD; 2],

    crush_seed: u64,
    crush: CrushState,

    shift_hp: [Cheby2Hp; 2],
    shift_hp_for: f64,
    shift_phase: f64,

    ens_pos: f64,
    ens_ap: [EnsVoice; 16],

    fl_up: [FlUp; 2],
    fl_hil: [Hilbert; 2],
    fl_delay: Ramp,
    fl_depth: Ramp,
    fl_feedback: Ramp,
    fl_offset: Ramp,
    fl_dry: Ramp,
    fl_wet: Ramp,
    fl_spread_old: [f32; 2],
    fl_spread_new: [f32; 2],
    fl_spread_t: f32,
    fl_spread_inc: f32,
    fl_spread_fresh: bool,
    fl_barber: bool,
    fl_phase: f64,
    fl_scroll: f64,

    dd_t: [i32; 2],
    dd_prev: [i32; 2],
    dd_xf_left: i32,
    dd_fb: Ramp,
    dd_ct: Ramp,
    dd_dry: Ramp,
    dd_wet: Ramp,
    dd_duck: Ramp,
    dd_spread: [f32; 2],
    dd_spread_fresh: bool,
    dd_env: f32,
    dd_s1: [[f64; 2]; 2],
    dd_s2: [[f64; 2]; 2],

    ens2: [EnsVoice2; 16],
    ens_up2: [FlUp; 2],
    ens_speed: RampD,
    ens_dry: Ramp,
    ens_u: f64,
    ens_w: f64,
    ens_voices_was: i32,

    nlf_ch: [NlfChannel; 2],
    nlf_now: NlfCoefs,
    nlf_mode: i32,
    nlf_for_rate: f64,
    nlf_b0: [f64; 3],
    nlf_b1: [f64; 3],
    nlf_a1: [f64; 3],
    nlf_a2: [f64; 3],
    nlf_dc: [f64; 5],

    rm2: [Rm2Channel; 2],
    rm2_inc: RampD,
    rm2_spread: Ramp,
    rm2_bias: Ramp,
    rm2_rect: Ramp,
    rm2_mix: Ramp,
    rm2_phase: f64,
    rm2_hp_for: f64,
    rm2_hp: [f64; 5],
    rm2_prev_inc: f64,

    fm: [FmSection; 2],
    fm_for: [f32; 6],

    dl_time: f32,
    dl_from: f32,
    dl_target: f32,
    dl_glide: f32,
    dl_glide_fresh: bool,
    dl_t: Ramp,
    dl_fb: Ramp,
    dl_duck: Ramp,
    dl_mix: Ramp,
    dl_pan_old: [f32; 2],
    dl_pan_new: [f32; 2],
    dl_pan_t: f32,
    dl_pan_inc: f32,
    dl_pan_fresh: bool,
    dl_env: f32,
    dl_asleep: bool,
    dl_s1: [f64; 2],
    dl_s2: [f64; 2],

    cl_t: Ramp,
    cl_k: Ramp,
    cl_pre: Ramp,
    cl_post: Ramp,
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

impl Engine {
    pub fn new() -> Self {
        let mut e = Self {
            fs: 48000.0,
            song_beats: 0.0,
            song_known: false,
            rings: Default::default(),
            lines: Default::default(),
            ring_phase: 0.0,
            ring_asleep: false,
            ring_silent: 0,
            rev_a: 0.0,
            rev_count_a: 0,
            rev_count_b: 0,
            rev_fill: 0,
            rev_waiting: false,
            hil: Default::default(),
            tone: Default::default(),
            shaper_state: Default::default(),
            comb_fill: 0,
            comb_w: [0.0; 16],
            comb_w_for: 0.0,
            lfo_phase: 0.0,
            quiet_run: 0,
            gate_pos: 0.0,
            last_song: 0.0,
            gate_step: 0,
            gate_env_state: 0,
            gate_env: 0.0,
            gate_open: false,
            phaser_phase: 0.0,
            phaser_stages: Default::default(),
            overs: Default::default(),
            dist_env: [0.0; 2],
            dist_prev: [0.0; 2],
            dist_up: Default::default(),
            dist_down: Default::default(),
            dist_prev_set: false,
            dist_dc: Default::default(),
            crush_seed: 0,
            crush: Default::default(),
            shift_hp: Default::default(),
            shift_hp_for: 0.0,
            shift_phase: 0.0,
            ens_pos: 0.0,
            ens_ap: Default::default(),
            fl_up: Default::default(),
            fl_hil: Default::default(),
            fl_delay: Default::default(),
            fl_depth: Default::default(),
            fl_feedback: Default::default(),
            fl_offset: Default::default(),
            fl_dry: Default::default(),
            fl_wet: Default::default(),
            fl_spread_old: [0.0; 2],
            fl_spread_new: [0.0; 2],
            fl_spread_t: 0.0,
            fl_spread_inc: 0.0,
            fl_spread_fresh: false,
            fl_barber: false,
            fl_phase: 0.0,
            fl_scroll: 0.0,
            dd_t: [0; 2],
            dd_prev: [0; 2],
            dd_xf_left: 0,
            dd_fb: Default::default(),
            dd_ct: Default::default(),
            dd_dry: Default::default(),
            dd_wet: Default::default(),
            dd_duck: Default::default(),
            dd_spread: [0.0; 2],
            dd_spread_fresh: false,
            dd_env: 0.0,
            dd_s1: [[0.0; 2]; 2],
            dd_s2: [[0.0; 2]; 2],
            ens2: Default::default(),
            ens_up2: Default::default(),
            ens_speed: Default::default(),
            ens_dry: Default::default(),
            ens_u: 0.0,
            ens_w: 0.0,
            ens_voices_was: 0,
            nlf_ch: Default::default(),
            nlf_now: Default::default(),
            nlf_mode: 0,
            nlf_for_rate: 0.0,
            nlf_b0: [0.0; 3],
            nlf_b1: [0.0; 3],
            nlf_a1: [0.0; 3],
            nlf_a2: [0.0; 3],
            nlf_dc: [0.0; 5],
            rm2: Default::default(),
            rm2_inc: Default::default(),
            rm2_spread: Default::default(),
            rm2_bias: Default::default(),
            rm2_rect: Default::default(),
            rm2_mix: Default::default(),
            rm2_phase: 0.0,
            rm2_hp_for: 0.0,
            rm2_hp: [0.0; 5],
            rm2_prev_inc: 0.0,
            fm: Default::default(),
            fm_for: [-1.0; 6],
            dl_time: 0.0,
            dl_from: 0.0,
            dl_target: 0.0,
            dl_glide: 0.0,
            dl_glide_fresh: false,
            dl_t: Default::default(),
            dl_fb: Default::default(),
            dl_duck: Default::default(),
            dl_mix: Default::default(),
            dl_pan_old: [0.0; 2],
            dl_pan_new: [0.0; 2],
            dl_pan_t: 0.0,
            dl_pan_inc: 0.0,
            dl_pan_fresh: false,
            dl_env: 0.0,
            dl_asleep: false,
            dl_s1: [0.0; 2],
            dl_s2: [0.0; 2],
            cl_t: Default::default(),
            cl_k: Default::default(),
            cl_pre: Default::default(),
            cl_post: Default::default(),
        };
        e.reset();
        e
    }

    pub fn prepare(&mut self, sample_rate: f64, allocate: bool, created_with: Law) {
        self.fs = sample_rate;
        if allocate {
            for c in 0..2 {
                self.rings[R_REV_L + c].allocate((4.0 * 5.0 * self.fs) as usize + 16);
                self.rings[R_RES_L + c].allocate((self.fs / 8.0) as usize + 16);
                self.rings[R_LINE_L + c].allocate((0.25 * self.fs) as usize + 64);
                if created_with == Law::DualDelay {
                    self.rings[R_DD2_L + c].allocate((5.2 * self.fs) as usize + 16);
                }
            }
        }
        self.reset();
    }

    pub fn reset(&mut self) {
        for c in &mut self.rings {
            c.clear();
        }
        self.ring_phase = 0.0;
        self.ring_asleep = true;
        self.ring_silent = 0;
        self.rev_a = 0.0;
        self.rev_count_a = -1;
        self.rev_count_b = -1;
        self.rev_fill = 0;
        self.rev_waiting = true;
        self.hil = Default::default();
        self.tone = Default::default();
        self.shaper_state = Default::default();
        for l in &mut self.lines {
            l.fill = 0;
        }
        self.comb_fill = 0;
        self.lfo_phase = 0.0;
        self.gate_pos = 0.0;
        self.gate_step = -1;
        self.gate_env_state = 4;
        self.gate_env = 0.0;
        self.gate_open = false;
        self.last_song = -1e300;
        self.quiet_run = 1i64 << 40;
        self.phaser_phase = 0.0;
        self.phaser_stages = Default::default();
        for o in &mut self.overs {
            o.clear();
        }
        self.dist_env = [1e-4, 1e-4];
        self.dist_prev = [0.0, 0.0];
        self.dist_prev_set = false;
        self.dist_up.clear();
        self.dist_down.clear();
        self.dist_dc = Default::default();
        self.crush_seed = 1;
        self.crush = Default::default();
        self.shift_phase = 0.0;
        for h in &mut self.shift_hp {
            h.clear();
        }
        self.shift_hp_for = -1.0;
        self.ens_pos = 0.0;
        self.ens_ap = Default::default();
        self.nlf_reset();
        self.fl_reset();
        self.dd_reset();
        self.ens2_reset();
        self.rm2_reset();
        self.fm_reset();
        self.dl_reset();
        self.cl_reset();
    }

    pub fn set_song_beats(&mut self, b: f64) {
        self.song_beats = b;
        self.song_known = true;
    }

    pub fn process(&mut self, law: Law, l: &mut [f32], r: &mut [f32], n: usize, p: &[f32], mix: f32, bpm: f64) {
        match law {
            Law::RingMod => self.ring_mod(l, r, n, p, mix),
            Law::Reverser => self.reverser(l, r, n, p, mix, bpm),
            Law::Resonator => self.resonator(l, r, n, p, mix),
            Law::PhaseDistortion => self.phase_distortion(l, r, n, p, mix),
            Law::Shaper => self.shaper(l, r, n, p, mix),
            Law::Comb => self.comb(l, r, n, p, mix),
            Law::Chorus => self.chorus(l, r, n, p, mix),
            Law::TranceGate => self.trance_gate(l, r, n, p, mix, bpm),
            Law::Phaser => self.phaser(l, r, n, p, mix),
            Law::Distortion => self.distortion(l, r, n, p, mix),
            Law::Bitcrush => self.bitcrush(l, r, n, p, mix),
            Law::FreqShift => self.freq_shift(l, r, n, p, mix),
            Law::Ensemble => self.ensemble(l, r, n, p, mix),
            Law::NonlinearFilter => self.nonlinear_filter(l, r, n, p, mix),
            Law::Flanger => self.flanger(l, r, n, p, mix),
            Law::DualDelay => self.dual_delay(l, r, n, p, mix, bpm),
            Law::Ensemble2 => self.ensemble2(l, r, n, p, mix),
            Law::RingMod2 => self.ring_mod2(l, r, n, p, mix),
            Law::Formant => self.formant(l, r, n, p, mix),
            Law::Delay => self.delay(l, r, n, p, mix, bpm),
            Law::Clipper => self.clipper(l, r, n, p, mix),
            Law::None => {}
        }
    }

    fn lpush(&mut self, line: usize, v: f32) {
        let ri = self.lines[line].ring;
        let fill = self.lines[line].fill;
        let mask = self.rings[ri].mask;
        self.rings[ri].push(v);
        self.lines[line].fill = (fill + 1).min(mask + 1);
    }
}

impl Engine {
    // ---- Ring Mod ------------------------------------------------------------------------------------------------
    fn ring_mod(&mut self, l: &mut [f32], r: &mut [f32], n: usize, p: &[f32], mix: f32) {
        let mut silent = true;
        for i in 0..n {
            if silent {
                silent = l[i] == 0.0 && r[i] == 0.0;
            }
        }
        if silent {
            if self.ring_asleep || {
                self.ring_silent += 1;
                self.ring_silent > 1
            } {
                self.ring_asleep = true;
                return;
            }
        } else {
            self.ring_asleep = false;
            self.ring_silent = 0;
        }
        let inc = enc::ring_hz(p[VALUE_PARAM]) / self.fs;
        let lead = 3.5 * enc::ring_hz(p[VALUE_PARAM]) / self.fs;
        let spread = 0.25 * (p[VALUE_PARAM + 1] as f64).clamp(0.0, 1.0);
        let bias = (p[VALUE_PARAM + 2] as f64).clamp(0.0, 1.0);
        let rect = 2.0 * (p[VALUE_PARAM + 3] as f64).clamp(0.0, 1.0) - 1.0;
        let gp = 1.0f64.min(1.0 + 2.0 * rect);
        let gn = 1.0f64.min(1.0 - 2.0 * rect);
        let f = |m: f64| if m > 0.0 { gp * m } else { gn * m };
        for i in 0..n {
            let ml = f((TWO_PI * (self.ring_phase + lead + spread)).sin());
            let mr = f((TWO_PI * (self.ring_phase + lead - spread)).sin());
            l[i] = (l[i] as f64 * (1.0 + mix as f64 * (bias - 1.0 + ml))) as f32;
            r[i] = (r[i] as f64 * (1.0 + mix as f64 * (bias - 1.0 + mr))) as f32;
            self.ring_phase += inc;
            self.ring_phase -= self.ring_phase.floor();
        }
    }

    // ---- Reverser ------------------------------------------------------------------------------------------------
    fn reverser(&mut self, l: &mut [f32], r: &mut [f32], n: usize, p: &[f32], mix: f32, bpm: f64) {
        if !self.rings[R_REV_L].ready() {
            return;
        }
        let sync = p[VALUE_PARAM + 1] >= 0.5;
        let (mut len, mut beats) = (0.0f64, 1.0f64);
        if sync {
            beats = (64.0 * (p[VALUE_PARAM + 2] as f64).clamp(0.0, 1.0)).round().max(1.0)
                * enc::reverser_beats((6.0 * (p[VALUE_PARAM + 3] as f64).clamp(0.0, 1.0)).round() as i32);
            len = beats * 60.0 / bpm.max(1.0) * self.fs;
        } else {
            len = 5.0 * (p[VALUE_PARAM] as f64).clamp(0.0, 1.0) * self.fs;
        }
        len = len.clamp(1.0, (self.rings[R_REV_L].mask as f64 - 8.0) / 4.0);
        const GRID_OFFSET: f64 = 2.0;
        let fs = self.fs;
        let bpm_eff = bpm.max(1.0);
        let rev_a = self.rev_a;
        let _ = rev_a;
        // a synced Reverser follows a jump of the song position at once
        if sync && self.song_known && !self.rev_waiting {
            let mut ph = self.song_beats / beats - GRID_OFFSET / len;
            ph -= ph.floor();
            let d = (ph - self.rev_a).abs();
            if d > 2.0 / len && d < 1.0 - 2.0 / len {
                self.lock_to_song(len, beats, bpm_eff);
            }
        }
        let xf = (p[VALUE_PARAM + 4] as f64).clamp(0.0, 1.0);
        let step = 1.0 / len;
        const QUIET: f32 = 9.5367431640625e-07;
        for i in 0..n {
            if self.rev_waiting {
                if l[i].abs() < QUIET && r[i].abs() < QUIET {
                    continue;
                }
                self.rev_waiting = false;
                if sync && self.song_known {
                    self.lock_to_song(len, beats, bpm_eff);
                } else {
                    self.rev_a = 0.0;
                    self.rev_count_a = 0;
                    self.rev_count_b = len.floor() as i64;
                }
            }
            if self.rev_a >= 1.0 {
                self.rev_count_b = self.rev_count_a;
                self.rev_count_a = 0;
                self.rev_a = 0.0;
            }
            self.rings[R_REV_L].push(l[i]);
            self.rings[R_REV_R].push(r[i]);
            let mask = self.rings[R_REV_L].mask;
            self.rev_fill = (self.rev_fill + 1).min(mask);
            let a = (2 * self.rev_count_a + 2).min(self.rev_fill as i64 - 1) as u32;
            let b = (2 * self.rev_count_b + 2).min(self.rev_fill as i64 - 1) as u32;
            let th = if xf <= 0.0 { 0.5 * PI } else { 0.5 * PI * (self.rev_a / xf).clamp(0.0, 1.0) };
            let g_new = th.sin() as f32;
            let g_old = th.cos() as f32;
            let yl = g_new * self.rings[R_REV_L].back(a) + g_old * self.rings[R_REV_L].back(b);
            let yr = g_new * self.rings[R_REV_R].back(a) + g_old * self.rings[R_REV_R].back(b);
            l[i] += mix * (yl - l[i]);
            r[i] += mix * (yr - r[i]);
            self.rev_count_a += 1;
            self.rev_count_b += 1;
            self.rev_a += step;
        }
    }

    fn lock_to_song(&mut self, len: f64, beats: f64, bpm: f64) {
        let pos = self.song_beats;
        let mut ph = pos / beats - 2.0 / len;
        ph -= ph.floor();
        self.rev_a = ph;
        self.rev_count_a = (ph * len).floor() as i64;
        self.rev_count_b = self.rev_count_a + len.floor() as i64;
        let _ = bpm;
    }

    // ---- Resonator -----------------------------------------------------------------------------------------------
    fn resonator(&mut self, l: &mut [f32], r: &mut [f32], n: usize, p: &[f32], mix: f32) {
        if !self.rings[R_RES_L].ready() {
            return;
        }
        let odd = p[VALUE_PARAM + 3] >= 0.5;
        let hz = 440.0 * 2.0f64.powf((128.0 * p[VALUE_PARAM] as f64 - 69.0) / 12.0) * if odd { 2.0 } else { 1.0 };
        let period = 1.0 / hz.max(1.0);
        let mut g = (-period / enc::resonator_decay(p[VALUE_PARAM + 1]).max(1e-6)).exp2();
        if odd {
            g = -g;
        }
        let k = g * ((p[VALUE_PARAM + 2] as f64).clamp(0.0, 1.0) - 1.0);
        let delay = period * self.fs;
        let wet = if odd { mix } else { -mix };
        let fs = self.fs;
        let _ = fs;
        for c in 0..2 {
            for i in 0..n {
                let x = if c == 0 { l[i] } else { r[i] } as f64;
                let tap = self.rings[R_RES_L + c].read(delay) as f64;
                let w = x + g * tap;
                self.rings[R_RES_L + c].push(w as f32);
                let y = wet as f64 * (k * w + tap) + (1.0 - mix as f64) * x;
                if c == 0 {
                    l[i] = y as f32;
                } else {
                    r[i] = y as f32;
                }
            }
        }
    }

    // ---- Phase Distortion ----------------------------------------------------------------------------------------
    fn section(a: f64, x: f64, x1: &mut f64, x2: &mut f64, y1: &mut f64, y2: &mut f64) -> f64 {
        let y = a * x - *x2 + a * *y2;
        *x2 = *x1;
        *x1 = x;
        *y2 = *y1;
        *y1 = y;
        y
    }
    fn analytic(h: &mut Hilbert, x: f64, re: &mut f64, im: &mut f64) {
        const A: [f64; 4] = [0.2103138494, 0.8090148606, 0.9688736554, 0.9928531669];
        const B: [f64; 4] = [0.5546664279, 0.9274817547, 0.9841642629, 0.9981473638];
        let mut a = x;
        let mut b = x;
        for k in 0..4 {
            a = Self::section(A[k], a, &mut h.xa[k], &mut h.xa2[k], &mut h.ya[k], &mut h.ya2[k]);
            b = Self::section(B[k], b, &mut h.xb[k], &mut h.xb2[k], &mut h.yb[k], &mut h.yb2[k]);
        }
        *re = a;
        *im = h.b_delay;
        h.b_delay = b;
    }
    fn phase_distortion(&mut self, l: &mut [f32], r: &mut [f32], n: usize, p: &[f32], mix: f32) {
        let drive = (p[VALUE_PARAM] as f64).clamp(0.0, 1.0);
        let depth = 4.0 * PI * drive * drive;
        let spread = 0.5 * PI * (p[VALUE_PARAM + 1] as f64).clamp(0.0, 1.0);
        let norm = (p[VALUE_PARAM + 2] as f64).clamp(0.0, 1.0);
        let bias = TWO_PI * ((p[VALUE_PARAM + 4] as f64).clamp(0.0, 1.0) - 0.5);
        let fc = enc::tone_hz(p[VALUE_PARAM + 3]).min(0.45 * self.fs);
        let w0 = TWO_PI * fc / self.fs;
        let cs = w0.cos();
        let al = w0.sin() / (2.0 * 0.7071067811865476);
        let a0 = 1.0 + al;
        let b0 = (1.0 - cs) / 2.0 / a0;
        let b1 = (1.0 - cs) / a0;
        let a1 = -2.0 * cs / a0;
        let a2 = (1.0 - al) / a0;
        for c in 0..2 {
            let off = if c == 0 { bias - spread } else { bias + spread };
            for i in 0..n {
                let x = if c == 0 { l[i] } else { r[i] } as f64;
                let (mut re, mut im) = (0.0, 0.0);
                Self::analytic(&mut self.hil[c], x, &mut re, &mut im);
                let g = 3.0 + norm * (1.0 / (re * re + im * im + 1e-6).sqrt() - 3.0);
                let v = g * re;
                let t = &mut self.tone[c];
                let m = b0 * v + b1 * t.x1 + b0 * t.x2 - a1 * t.y1 - a2 * t.y2;
                t.x2 = t.x1;
                t.x1 = v;
                t.y2 = t.y1;
                t.y1 = m;
                let ph = depth * m + off;
                let y = ph.cos() * re - ph.sin() * im;
                let out = x + mix as f64 * (y - x);
                if c == 0 {
                    l[i] = out as f32;
                } else {
                    r[i] = out as f32;
                }
            }
        }
    }

    // ---- Shaper --------------------------------------------------------------------------------------------------
    fn fold(v: f64, mode: i32) -> f64 {
        if mode == 0 {
            return v.clamp(-1.0, 1.0);
        }
        if mode == 1 {
            let mut u = (v + 1.0) % 4.0;
            if u < 0.0 {
                u += 4.0;
            }
            return if u <= 2.0 { u - 1.0 } else { 3.0 - u };
        }
        let mut u = (v + 1.0) % 2.0;
        if u < 0.0 {
            u += 2.0;
        }
        u - 1.0
    }
    fn shaper(&mut self, l: &mut [f32], r: &mut [f32], n: usize, p: &[f32], mix: f32) {
        let drive = 10.0 * (p[VALUE_PARAM] as f64).clamp(0.0, 1.0);
        let dc = p[VALUE_PARAM + 1] >= 0.5;
        let mode = (2.0 * p[VALUE_PARAM + 2]).round() as i32;
        let mode = mode.clamp(0, 2);
        let count = (16.0 * p[SHAPER_COUNT_PARAM]).round() as i32;
        let count = count.clamp(0, MAX_SHAPER_POINTS as i32) as usize;
        let mut px = [0.0f64; MAX_SHAPER_POINTS];
        let mut py = [0.0f64; MAX_SHAPER_POINTS];
        for k in 0..count {
            px[k] = 2.0 * p[SHAPER_POINT_PARAM + 2 * k] as f64 - 1.0;
            py[k] = 2.0 * p[SHAPER_POINT_PARAM + 2 * k + 1] as f64 - 1.0;
        }
        let curve = |v: f64| -> f64 {
            if count < 2 {
                return v;
            }
            if v <= px[0] {
                return py[0];
            }
            for k in 1..count {
                if v <= px[k] {
                    return if px[k] > px[k - 1] {
                        py[k - 1] + (py[k] - py[k - 1]) * (v - px[k - 1]) / (px[k] - px[k - 1])
                    } else {
                        py[k]
                    };
                }
            }
            py[count - 1]
        };
        const DROOP: f64 = 0.048;
        const THIRAN: f64 = 1.0 / 3.0;
        let w0 = TWO_PI * 30.0f64.min(0.45 * self.fs) / self.fs;
        let cs = w0.cos();
        let al = w0.sin() / (2.0 * 0.7071067811865476);
        let a0 = 1.0 + al;
        let hb0 = (1.0 + cs) / 2.0 / a0;
        let hb1 = -(1.0 + cs) / a0;
        let ha1 = -2.0 * cs / a0;
        let ha2 = (1.0 - al) / a0;
        for c in 0..2 {
            for i in 0..n {
                let input = if c == 0 { l[i] } else { r[i] } as f64;
                let st = &mut self.shaper_state[c];
                let fir = DROOP * (input + st.f2) + (1.0 - 2.0 * DROOP) * st.f1;
                st.f2 = st.f1;
                st.f1 = input;
                let x = THIRAN * fir + st.t1 - THIRAN * st.ty;
                st.t1 = fir;
                st.ty = x;
                let mut y = curve(Self::fold(x * drive, mode));
                if dc {
                    let h = hb0 * y + hb1 * st.x1 + hb0 * st.x2 - ha1 * st.y1 - ha2 * st.y2;
                    st.x2 = st.x1;
                    st.x1 = y;
                    st.y2 = st.y1;
                    st.y1 = h;
                    y = h;
                }
                let out = x + mix as f64 * (y - x);
                if c == 0 {
                    l[i] = out as f32;
                } else {
                    r[i] = out as f32;
                }
            }
        }
    }
}

impl Engine {
    fn sleeping(&mut self, l: &[f32], r: &[f32], n: usize, tail_samples: f64) -> bool {
        let mut last = -1i32;
        if n > 0 {
            for i in (0..n).rev() {
                if l[i] != 0.0 || r[i] != 0.0 {
                    last = i as i32;
                    break;
                }
            }
        }
        let asleep = last < 0 && self.quiet_run as f64 >= tail_samples;
        self.quiet_run = if last < 0 { (self.quiet_run + n as i64).min(1i64 << 40) } else { (n - 1 - last as usize) as i64 };
        asleep
    }

    // ---- Comb Filter ---------------------------------------------------------------------------------------------
    fn comb(&mut self, l: &mut [f32], r: &mut [f32], n: usize, p: &[f32], mix: f32) {
        if !self.rings[R_LINE_L].ready() {
            return;
        }
        let mut period = self.fs / enc::logv(p[VALUE_PARAM], enc::COMB_LO, enc::COMB_HI);
        if period > 1000.0 {
            period = (period + 0.5).floor();
        }
        let d = (period + 7.0).min(self.rings[R_LINE_L].mask as f64 - 24.0);
        let i0 = d as u32;
        let f = d - i0 as f64;
        if f != self.comb_w_for {
            self.comb_w_for = f;
            for k in 0..16 {
                let u = f - 8.0 + k as f64;
                let win = 0.5 * (u * PI / 8.0).clamp(-PI, PI).cos() + 0.5;
                self.comb_w[k] = win * if u == 0.0 { 1.0 } else { (PI * u).sin() / (PI * u) };
            }
        }
        let gl = (if p[VALUE_PARAM + 1] >= 0.5 { -1.0 } else { 1.0 }) * mix as f64;
        let gr = (if p[VALUE_PARAM + 2] >= 0.5 { -1.0 } else { 1.0 }) * gl;
        for i in 0..n {
            self.rings[R_LINE_L].push(l[i]);
            self.rings[R_LINE_R].push(r[i]);
            let mask = self.rings[R_LINE_L].mask;
            self.comb_fill = (self.comb_fill + 1).min(mask);
            let (mut yl, mut yr) = (0.0f64, 0.0f64);
            for k in 0..16 {
                let age = i0 + 8 - k as u32;
                yl += self.comb_w[k] * self.rings[R_LINE_L].back(age) as f64;
                yr += self.comb_w[k] * self.rings[R_LINE_R].back(age) as f64;
            }
            l[i] = (self.rings[R_LINE_L].back(7) as f64 + gl * yl) as f32;
            r[i] = (self.rings[R_LINE_R].back(7) as f64 + gr * yr) as f32;
        }
    }

    // ---- Chorus --------------------------------------------------------------------------------------------------
    fn catmull(c: &Ring, delay_samples: f64) -> f32 {
        let i0 = delay_samples as u32;
        let t = (1.0 - (delay_samples - i0 as f64)) as f32;
        let t2 = t * t;
        let p0 = c.back(i0 + 2);
        let p1 = c.back(i0 + 1);
        let p2 = c.back(i0);
        let p3 = c.back(i0.wrapping_sub(1));
        (-0.5 * t + (-0.5 * t + 1.0) * t2) * p0
            + (1.0 + (1.5 * t - 2.5) * t2) * p1
            + (0.5 * t + (-1.5 * t + 2.0) * t2) * p2
            + ((0.5 * t - 0.5) * t2) * p3
    }

    const TWO_PI_F: f32 = 6.2831854820251465;
    const INV_TWO_PI_F: f32 = 0.15915493667125702;

    fn lfo_advance(ph: &mut f32, n: usize, rate: f32, fs: f64) {
        let v = n as f32 * Self::TWO_PI_F * rate / fs as f32 + *ph;
        *ph = v - (Self::INV_TWO_PI_F * v).floor() * Self::TWO_PI_F;
    }

    fn chorus(&mut self, l: &mut [f32], r: &mut [f32], n: usize, p: &[f32], mix: f32) {
        if !self.rings[R_LINE_L].ready() {
            return;
        }
        let delay = enc::time_s(p[VALUE_PARAM]);
        let depth = enc::time_s(p[VALUE_PARAM + 2]);
        let rate = enc::logv(p[VALUE_PARAM + 1], enc::RATE_LO, enc::RATE_HI) as f32;
        let spread = (p[VALUE_PARAM + 3] as f64).clamp(0.0, 1.0);
        let taps3 = p[VALUE_PARAM + 4] >= 0.5;
        if self.sleeping(l, r, n, (delay + depth) * self.fs + 3.0) {
            for _ in 0..n {
                self.rings[R_LINE_L].push(0.0);
                self.rings[R_LINE_R].push(0.0);
            }
            Self::lfo_advance(&mut self.lfo_phase, n, rate, self.fs);
            return;
        }
        let inc = rate * Self::TWO_PI_F / self.fs as f32;
        self.lfo_phase -= (self.lfo_phase * Self::INV_TWO_PI_F).floor() * Self::TWO_PI_F;
        let max_d = self.rings[R_LINE_L].mask as f64 - 8.0;
        let one_s = 1.0 / self.fs;
        let at = |seconds: f64| (seconds * self.fs).clamp(1.0, max_d);
        for i in 0..n {
            self.lfo_phase += inc;
            self.rings[R_LINE_L].push(l[i]);
            self.rings[R_LINE_R].push(r[i]);
            let ph = self.lfo_phase as f64;
            if !taps3 {
                let dl = (0.5 * ph.sin() + 0.5) * depth + delay + one_s;
                let dr = (0.5 * (ph + spread * PI).sin() + 0.5) * depth + delay + one_s;
                l[i] += 0.5 * mix * (Self::catmull(&self.rings[R_LINE_L], at(dl)) - l[i]);
                r[i] += 0.5 * mix * (Self::catmull(&self.rings[R_LINE_R], at(dr)) - r[i]);
            } else {
                let a = (0.5 * ph.sin() + 0.5) * depth + one_s;
                let b = 0.5 * delay + one_s + (0.5 * (ph + 2.0 * PI / 3.0).sin() + 0.5) * depth;
                let c = delay + one_s + (0.5 * (ph - 2.0 * PI / 3.0).sin() + 0.5) * depth;
                let ks = (1.0 - spread) as f32;
                let wl = 0.6
                    * (Self::catmull(&self.rings[R_LINE_L], at(b))
                        + Self::catmull(&self.rings[R_LINE_R], at(a))
                        + ks * Self::catmull(&self.rings[R_LINE_L], at(c)));
                let wr = 0.6
                    * (Self::catmull(&self.rings[R_LINE_R], at(c))
                        + Self::catmull(&self.rings[R_LINE_L], at(a))
                        + ks * Self::catmull(&self.rings[R_LINE_R], at(b)));
                l[i] += mix * (wl - l[i]);
                r[i] += mix * (wr - r[i]);
            }
        }
    }
}

impl Engine {
    // ---- Trance Gate ---------------------------------------------------------------------------------------------
    fn gate_envelope(&mut self, mut dt: f32, a: f32, d: f32, s: f32, rl: f32) -> f32 {
        loop {
            match self.gate_env_state {
                0 => {
                    if self.gate_open {
                        let rate = if a.abs() >= 1e-10 { dt / a } else { 1.0 };
                        let step = (1.0f32.min((1.0 - self.gate_env) / rate)) as f32;
                        self.gate_env += rate * step;
                        if step == 1.0 {
                            return self.gate_env;
                        }
                        dt -= step * dt;
                    }
                    self.gate_env_state = 1;
                }
                1 => {
                    if s < 1.0 && self.gate_open {
                        let k = if d != 0.0 { (dt * -3.0 / d).exp() } else { 0.0 };
                        self.gate_env = (self.gate_env - s) * k + s;
                        return self.gate_env;
                    }
                    self.gate_env_state = 2;
                }
                2 => {
                    if self.gate_open {
                        self.gate_env = s;
                        return self.gate_env;
                    }
                    self.gate_env_state = 3;
                }
                3 => {
                    if self.gate_env <= s {
                        let k = if rl != 0.0 { (dt * -3.0 / rl).exp() } else { 0.0 };
                        self.gate_env *= k;
                    } else {
                        let kd = if d != 0.0 { (-3.0 * dt / d).exp() } else { 0.0 };
                        let kr = if rl != 0.0 { (dt * -3.0 / rl).exp() } else { 0.0 };
                        self.gate_env = (kd * (self.gate_env - s) + s).min(kr * self.gate_env);
                    }
                    if self.gate_env > 9.5367431640625e-07 {
                        return self.gate_env;
                    }
                    self.gate_env_state = 4;
                }
                _ => {
                    self.gate_env = 0.0;
                    return 0.0;
                }
            }
        }
    }

    fn trance_gate(&mut self, l: &mut [f32], r: &mut [f32], n: usize, p: &[f32], mix: f32, bpm: f64) {
        let a = enc::time_s(p[VALUE_PARAM]) as f32;
        let d = enc::time_s(p[VALUE_PARAM + 1]) as f32;
        let s = (p[VALUE_PARAM + 2] as f64).clamp(0.0, 1.0) as f32;
        let rl = enc::time_s(p[VALUE_PARAM + 3]) as f32;
        let spb = enc::gate_steps_per_beat(p[VALUE_PARAM + 4]);
        let swing = (p[VALUE_PARAM + 5] as f64).clamp(0.01, 0.99);
        let len = ((64.0 * p[VALUE_PARAM + 6] as f64).round() as i32).clamp(1, MAX_GATE_STEPS as i32);
        let step_on = |k: i32| ((3.0 * p[GATE_STEP_PARAM + k as usize]).round() as i32) & 1;
        let step_tie = |k: i32| ((3.0 * p[GATE_STEP_PARAM + k as usize]).round() as i32) & 2 != 0;
        if self.song_known && self.song_beats != self.last_song {
            self.gate_pos = self.song_beats * spb;
            self.last_song = self.song_beats;
        }
        let inc = bpm.max(1.0) / 60.0 * spb / self.fs;
        let dt = (1.0 / self.fs) as f32;
        for i in 0..n {
            let u = self.gate_pos / spb;
            let whole = u.floor();
            let fr = u - whole;
            let w = if fr >= swing { (fr - swing) * 0.5 / (1.0 - swing) + 0.5 } else { fr * 0.5 / swing };
            let mut k = ((whole + w) * spb).floor() as i32;
            k = ((k % len) + len) % len;
            self.gate_pos += inc;
            if k != self.gate_step {
                let not_tied = self.gate_step < 0 || !step_tie(self.gate_step);
                self.gate_step = k;
                if step_on(k) != 0 && (!self.gate_open || not_tied) {
                    self.gate_open = true;
                    self.gate_env_state = 0;
                } else if step_on(k) == 0 {
                    self.gate_open = false;
                }
            }
            let env = self.gate_envelope(dt, a, d, s, rl);
            let g = (env - 1.0) * mix + 1.0;
            l[i] *= g;
            r[i] *= g;
        }
    }

    // ---- Phaser --------------------------------------------------------------------------------------------------
    fn phaser(&mut self, l: &mut [f32], r: &mut [f32], n: usize, p: &[f32], mix: f32) {
        let order = (7.0 * p[VALUE_PARAM]).round().clamp(1.0, 7.0) as i32;
        let c = (p[VALUE_PARAM + 1] as f64).clamp(0.0, 1.0) as f32;
        let depth = (p[VALUE_PARAM + 2] as f64).clamp(0.0, 1.0) as f32;
        let rate = enc::logv(p[VALUE_PARAM + 3], enc::RATE_LO, enc::RATE_HI) as f32;
        let spread = (p[VALUE_PARAM + 4] as f64).clamp(0.0, 1.0) as f32;
        self.phaser_phase -= self.phaser_phase.floor();
        self.phaser_phase = rate * n as f32 / self.fs as f32 + self.phaser_phase;
        let tri = |v: f32| {
            let u = v - v.floor();
            (if 0.5 < u { 1.0 - u } else { u }) * 4.0 - 1.0
        };
        const LO: f32 = 3.6888794541139363;
        const SPAN: f32 = 5.521460917862246;
        let fmax = 0.49 * self.fs;
        let fq = [
            (((tri(self.phaser_phase) * (depth * 0.5) + c) * SPAN + LO).exp() as f64).min(fmax),
            (((tri(spread * 0.5 + self.phaser_phase) * (depth * 0.5) + c) * SPAN + LO).exp() as f64).min(fmax),
        ];
        let mut g_new = [0.0f64; 2];
        for ch in 0..2 {
            g_new[ch] = (PI * fq[ch].max(1.0) / self.fs).tan();
        }
        const RR: f64 = 0.7071067811865476;
        for k in order..7 {
            self.phaser_stages[k as usize] = PhaserStage::default();
        }
        for ch in 0..2 {
            let mut g = [0.0f64; 7];
            let mut dg = [0.0f64; 7];
            for k in 0..order as usize {
                let st = &self.phaser_stages[k];
                g[k] = if st.fresh { g_new[ch] } else { st.g[ch] };
                dg[k] = if st.fresh { 0.0 } else { (g_new[ch] - st.g[ch]) / n as f64 };
            }
            for i in 0..n {
                let mut v = if ch == 0 { l[i] } else { r[i] } as f64;
                for k in 0..order as usize {
                    let st = &mut self.phaser_stages[k];
                    let gk = g[k];
                    let hp = (v - (2.0 * RR + gk) * st.s1[ch] - st.s2[ch]) / (1.0 + 2.0 * RR * gk + gk * gk);
                    let bp = gk * hp + st.s1[ch];
                    let lp = gk * bp + st.s2[ch];
                    st.s1[ch] = gk * hp + bp;
                    st.s2[ch] = gk * bp + lp;
                    v = hp - 2.0 * RR * bp + lp;
                    g[k] += dg[k];
                }
                if ch == 0 {
                    l[i] += 0.5 * mix * (v as f32 - l[i]);
                } else {
                    r[i] += 0.5 * mix * (v as f32 - r[i]);
                }
            }
        }
        for k in 0..order as usize {
            let st = &mut self.phaser_stages[k];
            st.g[0] = g_new[0];
            st.g[1] = g_new[1];
            st.fresh = false;
        }
    }
}

impl Engine {
    // ---- Distortion ----------------------------------------------------------------------------------------------
    fn quant_f(z: f64) -> f64 {
        let a = z.floor();
        a * a + ((a + 1.0) * (a + 1.0) - a * a) * (z - a)
    }
    fn dist_shape(kind: i32, v: f64, vp: f64) -> f64 {
        match kind {
            0 => return (v as f32).tanh() as f64,
            1 => {
                let t = v.clamp(-1.0, 1.0) * 0.5 + 0.5;
                return 2.0 * t * t * t * ((6.0 * t - 15.0) * t + 10.0) - 1.0;
            }
            2 => return 2.0 * v / (v * v + 1.0),
            _ => {}
        }
        const CLOSE: f64 = 9.5367431640625e-07;
        const H: f64 = 4.76837158203125e-07;
        let mut a = v;
        let mut b = vp;
        if (a - b).abs() < CLOSE {
            let mid = 0.5 * (a + b);
            a = mid - H;
            b = mid + H;
        }
        if kind == 3 {
            return ((a * 1.5707963705062866).cos() - (b * 1.5707963705062866).cos()) * -0.6366197546520227 / (a - b);
        }
        if kind == 4 {
            let f = |z: f64| if z.abs() < 1.0 { 0.5 * z * z } else { z.abs() - 0.5 };
            return (f(a) - f(b)) / (a - b);
        }
        0.5 * (Self::quant_f(a) - Self::quant_f(b)) / (a - b)
    }

    fn distortion(&mut self, l: &mut [f32], r: &mut [f32], n: usize, p: &[f32], mix: f32) {
        let drive = enc::logv(p[VALUE_PARAM], enc::DRIVE_LO, enc::DRIVE_HI);
        let bias = 2.0 * (p[VALUE_PARAM + 1] as f64).clamp(0.0, 1.0) - 1.0;
        let kind = (5.0 * p[VALUE_PARAM + 3]).round().clamp(0.0, 5.0) as i32;
        let spread = (p[VALUE_PARAM + 2] as f64).clamp(0.0, 1.0) * if kind == 5 { 0.5 } else { 1.0 };
        let dyn_ = (p[VALUE_PARAM + 4] as f64).clamp(0.0, 1.0) as f32;
        let dc_on = p[VALUE_PARAM + 5] >= 0.5;
        self.overs[0].configure(self.fs, 25000.0, 25000.0, 55.0);
        self.overs[1].configure(self.fs, 25000.0, 25000.0, 55.0);
        let nn = self.overs[0].factor;
        let att = (1.0 - (-1.0 / (0.004 * self.fs)).exp()) as f32;
        let rel = (1.0 - (-1.0 / (0.1 * self.fs)).exp()) as f32;
        let k = if kind == 5 { 8.0 / drive } else { drive };
        let w0 = TWO_PI * 30.0 / self.fs;
        let cs = w0.cos();
        let al = w0.sin() / (2.0 * 0.7071067811865476);
        let a0 = 1.0 + al;
        let hb0 = (1.0 + cs) / 2.0 / a0;
        let hb1 = -(1.0 + cs) / a0;
        let ha1 = -2.0 * cs / a0;
        let ha2 = (1.0 - al) / a0;
        let mut bb = [0.0f64; 2];
        let mut fb = [0.0f64; 2];
        for c in 0..2 {
            bb[c] = if c == 0 { bias + spread } else { bias - spread };
            if kind == 5 {
                fb[c] = if dc_on { 0.5 * bb[c] } else { (0.5 * bb[c]).floor() + 0.5 };
            } else {
                fb[c] = Self::dist_shape(kind, bb[c], bb[c]);
            }
            if !self.dist_prev_set {
                self.dist_prev[c] = bb[c] as f32;
            }
        }
        self.dist_up.c = self.overs[0].up;
        self.dist_down.c = self.overs[0].down;
        for i in 0..n {
            let mut out_s = [0.0f32; 2];
            for j in 0..nn {
                let (mut u0, mut u1) = (l[i], r[i]);
                self.dist_up.run(&mut u0, &mut u1);
                let u = [u0, u1];
                let mut m0 = 0.0f32;
                let mut m1 = 0.0f32;
                for c in 0..2 {
                    let env = &mut self.dist_env[c];
                    let au = 1e-4f32.max(u[c].abs());
                    *env += (au - *env) * if *env < au { att } else { rel };
                    let g = dyn_ * (*env - 1.0) + 1.0;
                    let v = u[c] as f64 * k / g as f64 + bb[c];
                    let v = v as f32;
                    let mut y = Self::dist_shape(kind, v as f64, self.dist_prev[c] as f64);
                    self.dist_prev[c] = v;
                    y = (y - fb[c]) * g as f64;
                    if kind == 5 {
                        y /= k;
                    }
                    let mv = (u[c] as f64 + mix as f64 * (y - u[c] as f64)) as f32;
                    if c == 0 {
                        m0 = mv;
                    } else {
                        m1 = mv;
                    }
                }
                self.dist_down.run(&mut m0, &mut m1);
                if j == 0 {
                    out_s = [m0, m1];
                }
            }
            for c in 0..2 {
                let mut o = out_s[c] as f64;
                if dc_on {
                    let dc = &mut self.dist_dc[c];
                    let h = hb0 * o + hb1 * dc.x1 + hb0 * dc.x2 - ha1 * dc.y1 - ha2 * dc.y2;
                    dc.x2 = dc.x1;
                    dc.x1 = o;
                    dc.y2 = dc.y1;
                    dc.y1 = h;
                    o = h;
                }
                if c == 0 {
                    l[i] = o as f32;
                } else {
                    r[i] = o as f32;
                }
            }
        }
        self.dist_prev_set = true;
    }

    // ---- Bitcrush -------------------------------------------------------------------------------------------------
    fn bitcrush(&mut self, l: &mut [f32], r: &mut [f32], n: usize, p: &[f32], mix: f32) {
        let rate = enc::logv(p[VALUE_PARAM], enc::CRUSH_LO, enc::CRUSH_HI) as f32;
        let bits = (16.0 * p[VALUE_PARAM + 1]).clamp(1.0, 16.0) as f32;
        let adc = (p[VALUE_PARAM + 2] as f64).clamp(0.0, 1.0);
        let dac = (p[VALUE_PARAM + 3] as f64).clamp(0.0, 1.0);
        let dither = (p[VALUE_PARAM + 4] as f64).clamp(0.0, 1.0) as f32;
        let amount = (p[VALUE_PARAM + 5] as f64).clamp(0.0, 1.0) as f32;
        if self.sleeping(l, r, n, 1.0) {
            return;
        }
        let for_up = if self.overs[0].for_up < 0.0 { 25000.0 } else { self.overs[0].for_up };
        let for_down = if self.overs[0].for_down < 0.0 { 25000.0 } else { self.overs[0].for_down };
        self.overs[0].configure(self.fs, for_up, for_down, 45.0);
        let nn = self.overs[0].factor;
        let fos = nn as f32 as f64 * self.fs;
        let step = rate as f64 / fos;
        let plain = rate >= 44100.0f32 - 9.5367431640625e-07 || step >= 1.0;
        let top = (self.fs * 0.499).min(22000.0);
        let mut up_hz = top;
        let mut down_hz = top;
        if !plain {
            let span = ((rate * 0.5f32) as f64).ln() - 9.998797732340453;
            up_hz = top.min((adc * span + 9.998797732340453).exp());
            down_hz = top.min((dac * span + 9.998797732340453).exp());
        }
        self.overs[0].configure(self.fs, up_hz, down_hz, 45.0);
        self.overs[1].configure(self.fs, up_hz, down_hz, 45.0);
        let quant_on = amount >= 9.5367431640625e-07 && bits < 16.0f32 - 9.5367431640625e-07;
        let ll = (bits - 1.0).exp2();
        let inv_l = 1.0 / ll;
        let lo = 0.5 - 0.5 * dither;
        let hi = 0.5 + 0.5 * dither;
        let quant = |v: f32, noise: f32| {
            let t = v * ll + noise;
            v + amount * (t.floor() * inv_l - v)
        };
        for i in 0..n {
            self.crush_seed = (self.crush_seed.wrapping_mul(0x5DEECE66D).wrapping_add(0xB)) & 0xFFFFFFFFFFFF;
            let noise = ((self.crush_seed >> 24) as i32 as f32) * ((hi - lo) * 5.960464477539063e-08) + lo;
            for c in 0..2 {
                let x = if c == 0 { l[i] } else { r[i] };
                let mut out0 = 0.0f32;
                for j in 0..nn {
                    let s_in = self.overs[c].up.run(x);
                    let mut o = s_in;
                    if plain {
                        if quant_on {
                            o = quant(s_in, noise);
                        }
                    } else {
                        let ph = &mut self.crush.phase[c];
                        let h = &mut self.crush.held[c];
                        *ph -= step;
                        o = *h;
                        if *ph <= 0.0 {
                            let f = (-*ph * (1.0 / step)) as f32;
                            let mut v = (self.crush.prev[c] - s_in) * f + s_in;
                            if quant_on {
                                v = quant(v, noise);
                            }
                            o = (v - *h) * f + *h;
                            *h = v;
                            *ph += 1.0;
                        }
                        self.crush.prev[c] = s_in;
                    }
                    let d = self.overs[c].down.run(o);
                    if j == 0 {
                        out0 = d;
                    }
                }
                let y = x + mix * (out0 - x);
                if c == 0 {
                    l[i] = y;
                } else {
                    r[i] = y;
                }
            }
        }
    }
}

impl Engine {
    // ---- Frequency Shifter ---------------------------------------------------------------------------------------
    fn freq_shift(&mut self, l: &mut [f32], r: &mut [f32], n: usize, p: &[f32], mix: f32) {
        let shift = 10000.0 * ((p[VALUE_PARAM] as f64).clamp(0.0, 1.0) - 0.5);
        let edge = 20.0f64.max((shift as f32 * -0.95f32) as f64);
        if edge != self.shift_hp_for {
            self.shift_hp_for = edge;
            for h in &mut self.shift_hp {
                h.design(edge, self.fs);
            }
        }
        self.shift_phase -= self.shift_phase.floor();
        let inc = shift / self.fs;
        for i in 0..n {
            self.shift_phase += inc;
            let c = (TWO_PI * self.shift_phase).cos();
            let sn = (TWO_PI * self.shift_phase).sin();
            for ch in 0..2 {
                let x = if ch == 0 { l[i] } else { r[i] } as f64;
                let hp = self.shift_hp[ch].run(x);
                let (mut re, mut im) = (0.0, 0.0);
                Self::analytic(&mut self.hil[ch], hp, &mut re, &mut im);
                let y = x + mix as f64 * (c * re - sn * im - x);
                if ch == 0 {
                    l[i] = y as f32;
                } else {
                    r[i] = y as f32;
                }
            }
        }
    }

    // ---- Ensemble ------------------------------------------------------------------------------------------------
    fn ens_motion(v: i32, motion: i32, u: f64) -> f64 {
        let pair = if motion == 1 { v / 2 } else { v } as f64;
        let r1 = 0.047 * (1.0 + 0.173 * pair);
        let r2 = 0.031 * (1.0 + 0.291 * pair);
        let p1 = 2.39996 * pair;
        let p2 = 1.1 + 3.7 * pair;
        let mut m = if motion == 2 {
            0.5 + 0.5 * (TWO_PI * 0.06 * u + TWO_PI * v as f64 / 16.0).sin()
        } else {
            0.5 + 0.3 * (TWO_PI * r1 * u + p1).sin() + 0.2 * (TWO_PI * r2 * u + p2).sin()
        };
        if motion == 1 && (v & 1) != 0 {
            m = 1.0 - m;
        }
        m
    }

    fn ensemble(&mut self, l: &mut [f32], r: &mut [f32], n: usize, p: &[f32], mix: f32) {
        if !self.rings[R_LINE_L].ready() {
            return;
        }
        let voices = (16.0 * p[VALUE_PARAM]).round().clamp(2.0, 16.0) as i32;
        let detune = (p[VALUE_PARAM + 1] as f64).clamp(0.0, 1.0);
        let spread = (p[VALUE_PARAM + 2] as f64).clamp(0.0, 1.0);
        let motion = (2.0 * p[VALUE_PARAM + 3]).round().clamp(0.0, 2.0) as i32;
        let b = (0.016 * self.fs).ceil();
        let d = 0.015 * self.fs;
        let speed = (8.0 * detune * detune + 0.4) / self.fs;
        let mut gl = [0.0f64; 16];
        let mut gr = [0.0f64; 16];
        let mut g = [0.0f64; 16];
        let gain = mix as f64 / (voices as f64).sqrt() * 1.4142135381698608;
        for v in 0..voices {
            let mut th = 0.7853981852531433;
            if !(v == 0 && (voices & 1) != 0) {
                th += spread * if (v & 1) == 0 { 0.7853981852531433 } else { -0.7853981852531433 };
            }
            let sg = if (v & 2) != 0 && !(v == 0 && (voices & 1) != 0) { -gain } else { gain };
            gl[v as usize] = sg * th.cos();
            gr[v as usize] = sg * th.sin();
            g[v as usize] = (PI * (50.0 * 20.0f64.powf((v as f64 + 0.5) / 16.0)).min(0.4999 * self.fs) / self.fs).tan();
        }
        const RR: f64 = 0.7071067811865476;
        const HOP: usize = 32;
        let mut d_now = [0.0f64; 16];
        let mut d_inc = [0.0f64; 16];
        for i in 0..n {
            self.rings[R_LINE_L].push(l[i]);
            self.rings[R_LINE_R].push(r[i]);
            self.ens_pos += speed;
            if i % HOP == 0 {
                for v in 0..voices as usize {
                    let d0 = (b - d) + 2.0 * d * Self::ens_motion(v as i32, motion, self.ens_pos);
                    let d1 = (b - d) + 2.0 * d * Self::ens_motion(v as i32, motion, self.ens_pos + HOP as f64 * speed);
                    d_now[v] = d0;
                    d_inc[v] = (d1 - d0) / HOP as f64;
                }
            }
            let (mut sl, mut sr) = (0.0f64, 0.0f64);
            let mask = self.rings[R_LINE_L].mask as f64;
            for v in 0..voices as usize {
                let dd = d_now[v].clamp(2.0, mask - 8.0);
                d_now[v] += d_inc[v];
                let inp = [Self::catmull(&self.rings[R_LINE_L], dd), Self::catmull(&self.rings[R_LINE_R], dd)];
                let st = &mut self.ens_ap[v];
                for c in 0..2 {
                    let gk = g[v];
                    let hp = (inp[c] as f64 - (2.0 * RR + gk) * st.s1[c] - st.s2[c]) / (1.0 + 2.0 * RR * gk + gk * gk);
                    let bp = gk * hp + st.s1[c];
                    let lp = gk * bp + st.s2[c];
                    st.s1[c] = gk * hp + bp;
                    st.s2[c] = gk * bp + lp;
                    let o = hp - 2.0 * RR * bp + lp;
                    if c == 0 {
                        sl += gl[v] * o;
                    } else {
                        sr += gr[v] * o;
                    }
                }
            }
            let bi = b as u32;
            l[i] = ((1.0 - mix as f64) * self.rings[R_LINE_L].back(bi) as f64 + sl) as f32;
            r[i] = ((1.0 - mix as f64) * self.rings[R_LINE_R].back(bi) as f64 + sr) as f32;
        }
    }

    // ---- Nonlinear Filter ----------------------------------------------------------------------------------------
    fn nlf_reset(&mut self) {
        for ch in &mut self.nlf_ch {
            *ch = NlfChannel::default();
        }
        self.nlf_mode = -1;
    }

    fn nlf_design(kind: i32, mode: i32, cutoff: f64, q: f64, drive: f64, rate8: f64) -> NlfCoefs {
        let mut c = NlfCoefs { drive: 1.0, ..Default::default() };
        let mut bp = 1.0;
        let (mut lp_on, mut hp_on) = (false, false);
        match kind {
            1 => c.c_bp = 1.0,
            2 => {
                c.c_hp = 1.0;
                hp_on = true;
                bp = 0.0;
            }
            3 => {
                if mode == 6 || mode == 8 {
                    c.c_bp = -1.0 / q;
                    bp = c.c_bp;
                    c.c_in = 1.0;
                } else {
                    c.c_lp = 1.0;
                    c.c_hp = 1.0;
                    lp_on = true;
                    hp_on = true;
                    bp = 0.0;
                }
            }
            4 => {
                c.c_lp = 1.0;
                c.c_hp = 1.0;
                lp_on = true;
                hp_on = true;
                c.c_bp = (if mode == 8 { -2.0 } else { -1.0 }) / q;
                bp = c.c_bp;
            }
            _ => {
                c.c_lp = 1.0;
                lp_on = true;
                bp = 0.0;
            }
        }
        let dd = drive.clamp(0.0, 1.0);
        let d2 = dd * dd;
        let db = |v: f64| 10.0f64.powf(v / 20.0);
        let mut scale = 1.0;
        let (mut lo, mut hi) = (0.0, 0.0);
        match mode {
            1 => {
                scale = 0.66f64.powf(d2);
                lo = -12.0;
                hi = 24.0;
                if lp_on {
                    c.c_lp = db(7.0 * d2);
                }
            }
            2 => {
                lo = -12.0;
                hi = 16.0;
            }
            3 => {
                lo = 3.0;
                hi = -16.0;
            }
            4 => {
                scale = 1.5f64.powf(d2);
                lo = 24.0;
                hi = 0.0;
                if kind != 2 && bp != 0.0 {
                    c.c_bp = bp * db(10.0 * dd);
                }
                if hp_on {
                    c.c_hp = db(15.0 * dd + 2.0);
                }
            }
            5 => {
                lo = -16.0;
                hi = 24.0;
            }
            6 => {
                lo = 0.0;
                hi = 36.0;
                if bp != 0.0 {
                    c.c_bp = bp * db(20.0 * d2);
                }
            }
            7 => {
                scale = 1.2f64.powf(d2);
                lo = -12.0;
                hi = 24.0;
                if bp != 0.0 {
                    c.c_bp = bp * db(5.0 * d2);
                }
                if hp_on {
                    c.c_hp = db(7.0 * d2 * d2);
                }
            }
            8 => {
                lo = 24.0;
                hi = 0.0;
            }
            _ => {}
        }
        c.drive = db(lo + dd * (hi - lo));
        let w = scale * TWO_PI * cutoff / rate8;
        let s = (144.0 * w * w + 512.0).sqrt();
        c.g = (12.0 * w + s).cbrt() + (12.0 * w - s).cbrt();
        c.k = (1.0 - (c.g / q).exp()) / c.g;
        c
    }

    fn nlf_tanh(v: f64) -> f64 {
        let v = v.clamp(-4.373000144958496, 4.373000144958496);
        let v2 = v * v;
        v * ((21.0 * v2 + 1260.0) * v2 + 10395.0) / (((v2 + 210.0) * v2 + 4725.0) * v2 + 10395.0)
    }
    fn nlf_floor_int(u: f64) -> f64 {
        let f = u.floor();
        0.5 * f * (2.0 * u - f - 1.0)
    }
    fn nlf_step(ch: &mut NlfChannel, x: f64, mode: i32, c: &NlfCoefs) -> f32 {
        let lp = ch.lp;
        let bp = ch.bp;
        let g = c.g;
        let d = c.drive;
        let hp;
        match mode {
            1 => {
                let a = d * lp;
                let f = if a < -1.0 {
                    3.0 * a + 22.0 / 15.0
                } else if a > 1.0 {
                    3.0 * a - 22.0 / 15.0
                } else {
                    a + a * a * a * (a * a / 5.0 + 1.0 / 3.0)
                };
                hp = c.k * bp + (x - f / d);
            }
            4 => {
                let v = d * (x - lp);
                hp = c.k * bp + (v - 0.9 * Self::nlf_tanh(v)) / d;
            }
            5 => {
                let a = -d * lp;
                let h = if a < -1.0 {
                    (a + 2.0) / 2.718281828459045
                } else if a > 1.0 {
                    2.718281828459045 * a
                } else {
                    a.exp()
                };
                hp = c.k * bp + x + (h - 1.0) / d;
            }
            7 => {
                let v = d * (x - lp);
                hp = c.k * bp + (0.75 * v.sin() + 0.25 * v) / d;
            }
            8 => {
                let v = d * (x - lp);
                hp = c.k * bp + (10.0 * (Self::nlf_floor_int(v + 0.05) - Self::nlf_floor_int(v - 0.05)) + 0.5) / d;
            }
            _ => hp = c.k * bp + (x - lp),
        }
        let mut nbp = bp + g * hp;
        let nlp;
        match mode {
            2 => {
                nlp = lp + g * nbp;
                let rr = d * (nlp * nlp + nbp * nbp).sqrt();
                let s = if rr < 1.0 { 1.0 } else { 1.0 / rr };
                nbp *= s;
                let nlp2 = nlp * s;
                ch.lp = nlp2;
                ch.bp = nbp;
                return c.c_in as f32 * x as f32 + (c.c_lp * lp) as f32 + (c.c_bp * bp) as f32 + c.c_hp as f32 * hp as f32;
            }
            3 => {
                nbp = nbp.clamp(-d, d);
                nlp = (lp + g * nbp).clamp(-d, d);
            }
            6 => {
                nbp = (d * nbp).clamp(-1.0, 1.0) / d;
                nlp = lp + g * nbp;
            }
            _ => nlp = lp + g * nbp,
        }
        ch.lp = nlp;
        ch.bp = nbp;
        c.c_in as f32 * x as f32 + (c.c_lp * lp) as f32 + (c.c_bp * bp) as f32 + c.c_hp as f32 * hp as f32
    }

    fn nonlinear_filter(&mut self, l: &mut [f32], r: &mut [f32], n: usize, p: &[f32], mix: f32) {
        if n == 0 {
            return;
        }
        let kind = (4.0 * p[VALUE_PARAM]).round().clamp(0.0, 4.0) as i32;
        let mode = (8.0 * p[VALUE_PARAM + 1]).round().clamp(0.0, 8.0) as i32;
        let rate8 = 8.0 * self.fs;
        let target = Self::nlf_design(
            kind,
            mode,
            enc::logv(p[VALUE_PARAM + 2], enc::NLF_CUT_LO, enc::NLF_CUT_HI),
            enc::logv(p[VALUE_PARAM + 3], enc::NLF_Q_LO, enc::NLF_Q_HI),
            p[VALUE_PARAM + 4] as f64,
            rate8,
        );
        if self.nlf_for_rate != self.fs {
            self.nlf_for_rate = self.fs;
            const ORDER: i32 = 6;
            let eps = 1.0 / (10.0f64.powf(85.0 / 10.0) - 1.0).sqrt();
            let mu = (1.0 / eps).asinh() / ORDER as f64;
            let kk = 1.0 / (PI * 1.5 * self.fs / rate8).tan();
            for s in 0..3 {
                let th = PI * (2.0 * s as f64 + 1.0) / (2.0 * ORDER as f64);
                let sr = -mu.sinh() * th.sin();
                let si = mu.cosh() * th.cos();
                let den = sr * sr + si * si;
                let pr = sr / den;
                let pim = -si / den;
                let z = 1.0 / (th.cos() * th.cos());
                let bb = -2.0 * pr;
                let cc = pr * pr + pim * pim;
                let gg = cc / z;
                let a0 = kk * kk + bb * kk + cc;
                self.nlf_b0[s] = gg * (kk * kk + z) / a0;
                self.nlf_b1[s] = gg * 2.0 * (z - kk * kk) / a0;
                self.nlf_a1[s] = 2.0 * (cc - kk * kk) / a0;
                self.nlf_a2[s] = (kk * kk - bb * kk + cc) / a0;
            }
            let w0 = TWO_PI * 17.0f64.min(0.49 * self.fs) / self.fs;
            let cs = w0.cos();
            let al = w0.sin() / (2.0 * 0.7071067811865476);
            let a0 = 1.0 + al;
            self.nlf_dc[0] = (1.0 + cs) / 2.0 / a0;
            self.nlf_dc[1] = -(1.0 + cs) / a0;
            self.nlf_dc[2] = self.nlf_dc[0];
            self.nlf_dc[3] = -2.0 * cs / a0;
            self.nlf_dc[4] = (1.0 - al) / a0;
        }
        let mut step = NlfCoefs::default();
        if mode != self.nlf_mode {
            self.nlf_now = target;
            self.nlf_mode = mode;
        } else {
            let inv = 1.0 / (8.0 * n as f64);
            step = NlfCoefs {
                g: (target.g - self.nlf_now.g) * inv,
                k: (target.k - self.nlf_now.k) * inv,
                drive: (target.drive - self.nlf_now.drive) * inv,
                c_lp: (target.c_lp - self.nlf_now.c_lp) * inv,
                c_bp: (target.c_bp - self.nlf_now.c_bp) * inv,
                c_hp: (target.c_hp - self.nlf_now.c_hp) * inv,
                c_in: (target.c_in - self.nlf_now.c_in) * inv,
            };
        }
        let ramp = mode == self.nlf_mode
            && (step.g != 0.0 || step.k != 0.0 || step.drive != 0.0 || step.c_lp != 0.0 || step.c_bp != 0.0 || step.c_hp != 0.0 || step.c_in != 0.0);
        let hb = NlfHalfBand::default();
        let a = hb.a;
        const CATMULL: [[f32; 4]; 4] = [
            [-0.0703125, 0.8671875, 0.2265625, -0.0234375],
            [-0.0625, 0.5625, 0.5625, -0.0625],
            [-0.0234375, 0.2265625, 0.8671875, -0.0703125],
            [0.0, 0.0, 1.0, 0.0],
        ];
        for i in 0..n {
            let mut ramped = [NlfCoefs::default(); 8];
            if ramp {
                for j in 0..8 {
                    self.nlf_now.g += step.g;
                    self.nlf_now.k += step.k;
                    self.nlf_now.drive += step.drive;
                    self.nlf_now.c_lp += step.c_lp;
                    self.nlf_now.c_bp += step.c_bp;
                    self.nlf_now.c_hp += step.c_hp;
                    self.nlf_now.c_in += step.c_in;
                    ramped[j] = self.nlf_now;
                }
            }
            for c in 0..2 {
                let ch = &mut self.nlf_ch[c];
                let x = if c == 0 { l[i] } else { r[i] };
                let u = [ch.up0.run(&a, 0, x as f64), ch.up1.run(&a, 1, x as f64)];
                let mut half = [0.0f64; 2];
                for h in 0..2 {
                    ch.hist[0] = ch.hist[1];
                    ch.hist[1] = ch.hist[2];
                    ch.hist[2] = ch.hist[3];
                    ch.hist[3] = u[h] as f32;
                    let mut y = 0.0;
                    for j in 0..4 {
                        let wj = CATMULL[j];
                        let xi = wj[0] * ch.hist[0] + wj[1] * ch.hist[1] + wj[2] * ch.hist[2] + wj[3] * ch.hist[3];
                        let coef = if ramp { ramped[4 * h + j] } else { self.nlf_now };
                        let mut v = Self::nlf_step(ch, xi as f64, mode, &coef) as f64;
                        for s in 0..3 {
                            let out = self.nlf_b0[s] * v + self.nlf_b1[s] * ch.c1[s] + self.nlf_b0[s] * ch.c2[s]
                                - self.nlf_a1[s] * ch.d1[s]
                                - self.nlf_a2[s] * ch.d2[s];
                            ch.c2[s] = ch.c1[s];
                            ch.c1[s] = v;
                            ch.d2[s] = ch.d1[s];
                            ch.d1[s] = out;
                            v = out as f32 as f64;
                        }
                        y = v;
                    }
                    half[h] = y;
                }
                let down = 0.5 * (ch.dn0.run(&a, 0, half[1]) + ch.dn1.run(&a, 1, half[0]));
                let o = self.nlf_dc[0] * down + self.nlf_dc[1] * ch.dc[0] + self.nlf_dc[2] * ch.dc[1]
                    - self.nlf_dc[3] * ch.dc[2]
                    - self.nlf_dc[4] * ch.dc[3];
                ch.dc[1] = ch.dc[0];
                ch.dc[0] = down;
                ch.dc[3] = ch.dc[2];
                ch.dc[2] = o;
                let y = x + mix * (o as f32 - x);
                if c == 0 {
                    l[i] = y;
                } else {
                    r[i] = y;
                }
            }
        }
    }
}

fn kaiser_i0(x: f64) -> f64 {
    let mut s = 1.0;
    let mut t = 1.0;
    for k in 1..40 {
        t *= (x / (2.0 * k as f64)) * (x / (2.0 * k as f64));
        s += t;
    }
    s
}

fn fl_up_taps() -> &'static [f32; 32] {
    use std::sync::OnceLock;
    static TAPS: OnceLock<[f32; 32]> = OnceLock::new();
    TAPS.get_or_init(|| {
        let beta = 5.5;
        let mut h = [0.0f64; 32];
        let mut sum = 0.0;
        for k in 0..32 {
            let u = k as f64 - 15.5;
            let r = u / 16.0;
            h[k] = (PI * u).sin() / (PI * u) * kaiser_i0(beta * (1.0 - r * r).max(0.0).sqrt()) / kaiser_i0(beta);
            sum += h[k];
        }
        let mut f = [0.0f32; 32];
        for k in 0..32 {
            f[k] = (h[k] / sum) as f32;
        }
        f
    })
}

impl Engine {
    fn lat(&self, line: usize, d: u32) -> f32 {
        self.rings[self.lines[line].ring].back(d.min(self.lines[line].fill))
    }
    fn lcatmull(&self, line: usize, d: f32) -> f32 {
        let ring = &self.rings[self.lines[line].ring];
        let i0 = d as i32 as u32;
        let i = (i0 + 2).min(self.lines[line].fill);
        let t = (1.0f32 - d) + d as i32 as f32;
        let t2 = t * t;
        let p0 = ring.back(i);
        let p1 = ring.back(i - 1);
        let p2 = ring.back(i - 2);
        let p3 = ring.back(i - 3);
        ((-0.5 * t + 0.0) + (-0.5 * t + 1.0) * t2) * p0
            + ((0.0 * t + 1.0) + (1.5 * t - 2.5) * t2) * p1
            + ((0.5 * t + 0.0) + (-1.5 * t + 2.0) * t2) * p2
            + ((0.0 * t + 0.0) + (0.5 * t - 0.5) * t2) * p3
    }

    // ---- Flanger ------------------------------------------------------------------------------------------------
    fn fl_clear_lines(&mut self) {
        for i in [R_LINE_L, R_LINE_R, R_RES_L, R_RES_R] {
            self.rings[i].clear();
        }
        for idx in FL_A_L..=FL_B_R {
            self.lines[idx].fill = 3;
        }
    }

    fn fl_reset(&mut self) {
        self.lines[FL_A_L].ring = R_LINE_L;
        self.lines[FL_A_R].ring = R_LINE_R;
        self.lines[FL_B_L].ring = R_RES_L;
        self.lines[FL_B_R].ring = R_RES_R;
        for idx in FL_A_L..=FL_B_R {
            self.lines[idx].fill = 3;
        }
        self.fl_up = Default::default();
        self.fl_hil = Default::default();
        self.fl_delay = Ramp::default();
        self.fl_depth = Ramp::default();
        self.fl_feedback = Ramp::default();
        self.fl_offset = Ramp::default();
        self.fl_dry = Ramp::default();
        self.fl_wet = Ramp::default();
        self.fl_spread_old = [0.0; 2];
        self.fl_spread_new = [0.0; 2];
        self.fl_spread_t = 0.0;
        self.fl_spread_inc = 0.0;
        self.fl_spread_fresh = true;
        self.fl_barber = false;
        self.fl_phase = 0.0;
        self.fl_scroll = 0.0;
    }

    fn flanger(&mut self, l: &mut [f32], r: &mut [f32], n: usize, p: &[f32], mix: f32) {
        if !self.rings[R_LINE_L].ready() || !self.rings[R_RES_L].ready() {
            return;
        }
        let sr = self.fs as f32;
        let sr2 = sr + sr;
        let delay = p[VALUE_PARAM].clamp(0.0, 1.0) / enc::FL_SECONDS;
        let depth = p[VALUE_PARAM + 1].clamp(0.0, 1.0) / enc::FL_SECONDS;
        let rate = p[VALUE_PARAM + 2].clamp(0.0, 1.0) * enc::FL_RATE_HZ;
        let offset = 2.0 * p[VALUE_PARAM + 3].clamp(0.0, 1.0) - 1.0;
        let scroll = 20.0 * p[VALUE_PARAM + 4].clamp(0.0, 1.0) - 10.0;
        let fb = 2.0 * p[VALUE_PARAM + 5].clamp(0.0, 1.0) - 1.0;
        let spread = p[VALUE_PARAM + 6].clamp(0.0, 1.0);
        let barber = p[VALUE_PARAM + 7] >= 0.5;
        let a = mix * 0.7853981852531433;
        let dry_v = a.cos();
        let wet_v = a.sin();
        let sv = [spread * -0.25, spread * 0.25];
        if self.sleeping(l, r, n, (0.01 * self.fs + 0.01).ceil() - 61.0) {
            self.fl_offset.snap(-offset);
            self.fl_delay.snap(delay);
            self.fl_depth.snap(depth);
            self.fl_feedback.snap(fb);
            self.fl_dry.snap(dry_v);
            self.fl_wet.snap(wet_v);
            self.fl_spread_old = sv;
            self.fl_spread_new = sv;
            self.fl_spread_t = 0.0;
            self.fl_spread_inc = 0.0;
            self.fl_spread_fresh = false;
            let ds = if barber { -scroll as f64 / sr2 as f64 } else { 0.0 };
            if barber != self.fl_barber {
                self.fl_clear_lines();
            }
            self.fl_barber = barber;
            self.fl_phase += n as f64 * rate as f64 / sr as f64;
            self.fl_scroll = if barber { ds * n as f64 + self.fl_scroll } else { 0.0 };
            self.fl_scroll -= self.fl_scroll.floor();
            self.fl_phase -= self.fl_phase.floor();
            return;
        }
        self.fl_offset.set(-offset, 2 * n as i32);
        self.fl_delay.set(delay, 2 * n as i32);
        self.fl_depth.set(depth, 2 * n as i32);
        self.fl_feedback.set(fb, 2 * n as i32);
        if self.fl_spread_fresh {
            self.fl_spread_old = sv;
            self.fl_spread_new = sv;
            self.fl_spread_inc = 0.0;
            self.fl_spread_fresh = false;
        } else {
            self.fl_spread_old = self.fl_spread_new;
            self.fl_spread_new = sv;
            self.fl_spread_inc = 1.0 / (2 * n) as f32;
        }
        self.fl_spread_t = 0.0;
        self.fl_dry.set(dry_v, n as i32);
        self.fl_wet.set(wet_v, n as i32);
        let ds = if barber { scroll as f64 / (-4.0 * sr) as f64 } else { 0.0 };
        if !barber {
            self.fl_scroll = 0.0;
        }
        if barber != self.fl_barber {
            self.fl_clear_lines();
        }
        self.fl_barber = barber;
        let d_rate = rate as f64 / sr2 as f64;
        let lead = 1.5 / sr;
        let taps = *fl_up_taps();
        for i in 0..n {
            let dry = self.fl_dry.step();
            let wet = self.fl_wet.step();
            let mut sub = [[0.0f32; 2]; 2];
            for c in 0..2 {
                let h = &mut self.fl_up[c].x;
                for k in (1..32).rev() {
                    h[k] = h[k - 1];
                }
                h[0] = if c == 0 { l[i] } else { r[i] };
                let mut odd = 0.0f32;
                for k in 0..32 {
                    odd += taps[k] * h[k];
                }
                sub[0][c] = h[16];
                sub[1][c] = odd;
            }
            for s in 0..2 {
                let dep = self.fl_depth.step();
                let fbv = self.fl_feedback.step();
                let del = self.fl_delay.step();
                let off = self.fl_offset.step();
                self.fl_spread_t += 1.0;
                let f = self.fl_spread_t * self.fl_spread_inc;
                let g = 1.0 - f;
                let vec = [
                    f * self.fl_spread_new[0] + g * self.fl_spread_old[0],
                    f * self.fl_spread_new[1] + g * self.fl_spread_old[1],
                ];
                self.fl_phase += d_rate;
                let ph = self.fl_phase as f32;
                let mut d = [0.0f32; 2];
                for c in 0..2 {
                    d[c] = ((del - lead) + dep * (((ph + vec[c]) * Self::TWO_PI_F).sin() * 0.5 + 0.5)) * sr2;
                }
                if !barber {
                    for c in 0..2 {
                        let w = self.lcatmull(c, d[c]);
                        self.lpush(c, fbv * w + sub[s][c]);
                        if s == 0 {
                            if c == 0 {
                                l[i] = dry * sub[0][c] + wet * w;
                            } else {
                                r[i] = dry * sub[0][c] + wet * w;
                            }
                        }
                    }
                    continue;
                }
                self.fl_scroll += ds;
                let th = self.fl_scroll as f32;
                for c in 0..2 {
                    let (mut re, mut im) = (0.0, 0.0);
                    Self::analytic(&mut self.fl_hil[c], sub[s][c] as f64, &mut re, &mut im);
                    let input = re as f32;
                    let q = im as f32;
                    let psi = (th + (off - vec[c]) * 0.5) * Self::TWO_PI_F;
                    let sn = psi.sin();
                    let cs = psi.cos();
                    let ra = self.lcatmull(c, d[c]);
                    let rb = self.lcatmull(c + 2, d[c]);
                    let w = cs * ra - sn * rb;
                    self.lpush(c, w * fbv + input);
                    self.lpush(c + 2, (rb * cs + ra * sn) * fbv + q);
                    if s == 0 {
                        let y = dry * (sn * q + cs * input) + wet * w;
                        if c == 0 {
                            l[i] = y;
                        } else {
                            r[i] = y;
                        }
                    }
                }
            }
        }
        self.fl_scroll -= self.fl_scroll.floor();
        self.fl_phase -= self.fl_phase.floor();
    }
}

impl Engine {
    fn dd_follow(&self) -> f32 {
        0.5 - (-1.0 / (self.fs as f32 * 0.05)).exp2() * 0.5
    }

    fn dd_reset(&mut self) {
        self.lines[DD1_L].ring = R_REV_L;
        self.lines[DD1_R].ring = R_REV_R;
        self.lines[DD2_L].ring = R_DD2_L;
        self.lines[DD2_R].ring = R_DD2_R;
        for idx in DD1_L..=DD2_R {
            self.lines[idx].fill = 3;
        }
        self.dd_t = [-1, -1];
        self.dd_prev = [-1, -1];
        self.dd_xf_left = 0;
        self.dd_fb = Ramp::default();
        self.dd_ct = Ramp::default();
        self.dd_dry = Ramp::default();
        self.dd_wet = Ramp::default();
        self.dd_duck = Ramp::default();
        self.dd_spread = [0.0; 2];
        self.dd_spread_fresh = true;
        self.dd_env = 0.005;
        self.dd_s1 = [[0.0; 2]; 2];
        self.dd_s2 = [[0.0; 2]; 2];
    }

    // ---- Dual Delay ----------------------------------------------------------------------------------------------
    fn dual_delay(&mut self, l: &mut [f32], r: &mut [f32], n: usize, p: &[f32], mix: f32, bpm: f64) {
        if !self.rings[R_REV_L].ready() || !self.rings[R_DD2_L].ready() {
            return;
        }
        let sr = self.fs as f32;
        let time = p[VALUE_PARAM].clamp(0.0, 1.0) * enc::DD_SECONDS;
        let ratio = p[VALUE_PARAM + 1].clamp(0.0, 1.0) * enc::DD_RATIO;
        let sync = p[VALUE_PARAM + 4] >= 0.5;
        let fbk = p[VALUE_PARAM + 5].clamp(0.0, 1.0);
        let cross = p[VALUE_PARAM + 6].clamp(0.0, 1.0);
        let spread = p[VALUE_PARAM + 7].clamp(0.0, 1.0);
        let tone = 2.0 * p[VALUE_PARAM + 8].clamp(0.0, 1.0) - 1.0;
        let duck = p[VALUE_PARAM + 9].clamp(0.0, 1.0);
        let xf_len = (sr * 0.05).round() as i32;
        if self.dd_xf_left < 1 {
            self.dd_prev = self.dd_t;
            let mut t;
            if !sync {
                t = time;
            } else {
                let steps = (64.0 * (p[VALUE_PARAM + 2] as f64).clamp(0.0, 1.0)).round().max(1.0) as i32;
                let den = (6.0 * (p[VALUE_PARAM + 3] as f64).clamp(0.0, 1.0)).round() as i32;
                t = (steps as f64 * enc::reverser_beats(den) / (bpm.max(1.0) / 60.0)) as f32;
            }
            let max_t = self.rings[R_REV_L].mask as f64 as f32 / sr - 0.01;
            let max_t2 = self.rings[R_DD2_L].mask as f32 / sr - 0.01;
            t = t.max(0.0).min(max_t);
            let t2 = (ratio * t).max(0.0).min(max_t2);
            let n1 = (t * sr).round() as i32;
            let n2 = (t2 * sr).round() as i32;
            if n1 != self.dd_t[0] || n2 != self.dd_t[1] {
                let first = self.dd_t[0] < 0;
                self.dd_t = [n1, n2];
                if first {
                    self.dd_prev = [n1, n2];
                } else {
                    self.dd_xf_left = xf_len;
                }
            }
        }
        let inv_fs = 1.0 / sr;
        let mean_now = (self.dd_t[0] + self.dd_t[1]) as f32 * 0.5 * inv_fs;
        let mean_was = (self.dd_prev[0] + self.dd_prev[1]) as f32 * 0.5;
        let xf = (1.0f32).min((0.0f32).max((self.dd_xf_left - n as i32).max(0) as f32 / xf_len as f32));
        let mean_t = xf * xf * (mean_was * inv_fs - mean_now) * (3.0 - (xf + xf)) + mean_now;
        let ang = cross * 0.7853981852531433;
        self.dd_fb.set(ang.cos() * fbk, n as i32);
        self.dd_ct.set(ang.sin() * fbk, n as i32);
        self.dd_dry.set(1.0 - mix, n as i32);
        self.dd_wet.set(mix, n as i32);
        self.dd_duck.set(duck * duck * 10.0, n as i32);
        let be = spread * 0.7853981852531433 + 0.7853981852531433;
        let sp = [be.sin() * 1.4142135381698608, be.cos() * 1.4142135381698608];
        let mut sp_use = self.dd_spread;
        if self.dd_spread_fresh {
            sp_use = sp;
            self.dd_spread_fresh = false;
        }
        self.dd_spread = sp;
        let x = mean_t * 48.0 * tone;
        let (mut g_h, mut g_l) = (1.0f64, 1.0f64);
        let g_b;
        if x >= 0.0 {
            let g = (x * -0.16609640419483185).exp2();
            g_l = g as f64;
            g_b = (g * 0.5857864618301392 + 1.4142135381698608) as f64;
        } else {
            let g = (x * 0.16609640419483185).exp2();
            g_h = g as f64;
            g_b = (g * 0.5857864618301392 + 1.4142135381698608) as f64;
        }
        let gc = ((0.4999 * sr as f64).min(800.0) * PI / sr as f64).tan();
        let aa = 2.0 + gc;
        let dd = 1.0 / (aa * gc + 1.0);
        let ee = dd * gc;
        let gg = gc + gc;
        let k = self.dd_follow();
        if self.sleeping(l, r, n, self.dd_t[0].max(self.dd_t[1]) as f64 + 3.0) {
            return;
        }
        let mut peak = 0.0f32;
        for i in 0..n {
            let fbv = self.dd_fb.step();
            let ctv = self.dd_ct.step();
            let dry = self.dd_dry.step();
            let wet = self.dd_wet.step();
            let dk = self.dd_duck.step();
            let x0 = [l[i], r[i]];
            let mut a1 = [0.0f32; 2];
            let mut a2 = [0.0f32; 2];
            for c in 0..2 {
                a1[c] = self.lat(DD1_L + c, self.dd_t[0] as u32);
                a2[c] = self.lat(DD2_L + c, self.dd_t[1] as u32);
            }
            if self.dd_xf_left > 0 {
                self.dd_xf_left -= 1;
                let mut f = (1.0f32).min((0.0f32).max(self.dd_xf_left as f32 / xf_len as f32));
                f = (3.0 - (f + f)) * f * f;
                for c in 0..2 {
                    a1[c] += (self.lat(DD1_L + c, self.dd_prev[0] as u32) - a1[c]) * f;
                    a2[c] += (self.lat(DD2_L + c, self.dd_prev[1] as u32) - a2[c]) * f;
                }
            }
            for c in 0..2 {
                let u = [
                    (fbv * a1[c] + x0[c]) as f64 - a2[c] as f64 * ctv as f64,
                    (ctv * a1[c] + fbv * a2[c] + x0[c]) as f64,
                ];
                for j in 0..2 {
                    let v = gc * u[j] + self.dd_s1[j][c];
                    let hp = u[j] - (v * aa + self.dd_s2[j][c]) * dd;
                    let bp = hp * gc + self.dd_s1[j][c];
                    let lp = (v - self.dd_s2[j][c] * gc) * ee + self.dd_s2[j][c];
                    self.dd_s1[j][c] = ((u[j] - lp) - (bp + bp)) * gg + self.dd_s1[j][c];
                    self.dd_s2[j][c] = bp * gg + self.dd_s2[j][c];
                    self.lpush(DD1_L + c + 2 * j, (hp * g_h + lp * g_l + bp * g_b) as f32);
                }
            }
            let wl = a1[0] * sp_use[0] + a2[0] * sp_use[1];
            let wr = a1[1] * sp_use[1] + a2[1] * sp_use[0];
            peak = peak.max(wl.abs()).max(wr.abs());
            let pw = (((x0[0] * x0[0] + x0[1] * x0[1]) * 0.5) as f32).max(9.5367431640625e-07);
            self.dd_env = (pw / self.dd_env - self.dd_env) * k + self.dd_env;
            let gain = (1.0f32).min((0.0f32).max(1.0 - self.dd_env * dk)) * wet;
            l[i] = gain * wl + dry * x0[0];
            r[i] = gain * wr + dry * x0[1];
        }
        if peak > 9.5367431640625e-07 {
            self.quiet_run = 0;
        }
    }
}

const ENS_POINTS: usize = 1024;
const ENS_STRIDE: usize = 1028;

fn ens_curves() -> &'static Vec<f32> {
    use std::sync::OnceLock;
    static CURVES: OnceLock<Vec<f32>> = OnceLock::new();
    CURVES.get_or_init(|| {
        let mut c = vec![0.0f32; 3 * 16 * 2 * ENS_STRIDE];
        let at = |motion: usize, voice: usize, curve: usize| -> usize {
            ((motion * 16 + voice) * 2 + curve) * ENS_STRIDE
        };
        const MASK: u64 = (1u64 << 48) - 1;
        let mut s: u64 = 0x756bad7 & MASK;
        let mut next = || {
            s = (s.wrapping_mul(0x5DEECE66D).wrapping_add(0xB)) & MASK;
            (s >> 24) as i32 as f32 * 5.9604644775390625e-08
        };
        let mut a = vec![0.0f32; ENS_POINTS];
        for v in 0..16 {
            for curve in 0..2 {
                for motion in 0..3 {
                    let t0 = at(motion, v, curve);
                    if motion == 0 || (motion == 1 && ((v & 1) == 0 || curve == 1)) {
                        for x in a.iter_mut() {
                            *x = next();
                        }
                        let smooth = |from: &[f32], to: &mut [f32]| {
                            for i in 0..ENS_POINTS {
                                to[i] = (from[i] + from[(i + 1) & (ENS_POINTS - 1)]) * 0.5;
                            }
                        };
                        smooth(&a, &mut c[t0..t0 + ENS_POINTS]);
                        smooth(&c[t0..t0 + ENS_POINTS], &mut a);
                        smooth(&a, &mut c[t0..t0 + ENS_POINTS]);
                        let mut lo = 1.0f32;
                        let mut hi = 0.0f32;
                        for i in 0..ENS_POINTS {
                            lo = lo.min(c[t0 + i]);
                            hi = hi.max(c[t0 + i]);
                        }
                        let k = 1.0 / (hi - lo);
                        for i in 0..ENS_POINTS {
                            c[t0 + i] = (c[t0 + i] - lo) * k;
                        }
                    } else if motion == 1 {
                        let before = at(1, v - 1, curve);
                        for i in 0..ENS_POINTS {
                            c[t0 + i] = 1.0 - c[before + i];
                        }
                    } else {
                        let ph = (curve * 16 + v) as f32 * 0.6180340051651001;
                        for i in 0..ENS_POINTS {
                            c[t0 + i] = ((i as f32 * 0.09765625 + ph) * 6.2831854820251465).sin() * 0.5 + 0.5;
                        }
                    }
                    for i in 0..4 {
                        c[t0 + ENS_POINTS + i] = c[t0 + i];
                    }
                }
            }
        }
        c
    })
}

fn ens_at(t: &[f32], i: i32, f: f32) -> f32 {
    let f2 = f * f;
    let q = &t[(i as usize) & (ENS_POINTS - 1)..];
    let w0 = (f * -0.5 + 0.0) + (f * -0.5 + 1.0) * f2;
    let w1 = (f * 0.0 + 1.0) + (f * 1.5 - 2.5) * f2;
    let w2 = (f * 0.5 + 0.0) + (f * -1.5 + 2.0) * f2;
    let w3 = (f * 0.0 + 0.0) + (f * 0.5 - 0.5) * f2;
    w0 * q[0] + w1 * q[1] + w2 * q[2] + w3 * q[3]
}

impl Engine {
    // ---- Ensemble (round 190py: the plug-in's own voice motions) -------------------------------------------------
    fn ens2_reset(&mut self) {
        self.lines[ENS_L].ring = R_LINE_L;
        self.lines[ENS_R].ring = R_LINE_R;
        self.ens2 = Default::default();
        self.ens_up2 = Default::default();
        self.ens_speed = RampD::default();
        self.ens_dry = Ramp::default();
        self.ens_u = 0.0;
        self.ens_w = 0.0;
        self.ens_voices_was = 0;
    }

    fn ensemble2(&mut self, l: &mut [f32], r: &mut [f32], n: usize, p: &[f32], mix: f32) {
        if !self.rings[R_LINE_L].ready() {
            return;
        }
        let voices = (16.0 * p[VALUE_PARAM]).round().clamp(2.0, 16.0) as i32;
        let detune = p[VALUE_PARAM + 1].clamp(0.0, 1.0);
        let spread = p[VALUE_PARAM + 2].clamp(0.0, 1.0);
        let motion = (2.0 * p[VALUE_PARAM + 3]).round().clamp(0.0, 2.0) as i32;
        let sr = self.fs as f32;
        if self.sleeping(l, r, n, 0.0375 * self.fs) {
            return;
        }
        self.ens_dry.set(1.0 - mix, n as i32);
        if self.ens_voices_was == 0 {
            self.ens_voices_was = voices;
        }
        let active = self.ens_voices_was.max(voices);
        self.ens_voices_was = voices;
        let curves = ens_curves();
        let delay_curve0 = motion as usize * 16 * 2 * ENS_STRIDE;
        {
            let w = self.ens_w * 1024.0;
            let wi = w as f32 as i32;
            let wf = w as f32 - wi as f32;
            for v in 0..16 {
                let e = &mut self.ens2[v];
                if v as i32 >= active {
                    *e = EnsVoice2::default();
                    continue;
                }
                let mut g = if (v as i32) < voices { mix / (voices as f32).sqrt() } else { 0.0 };
                let centred = (voices & 1) != 0 && v == 0;
                if !centred && (v as i32 & 2) != 0 {
                    g = -g;
                }
                let mut th = 0.7853981852531433f32;
                if !centred {
                    th += spread * if (v as i32 & 1) == 0 { 0.7853981852531433 } else { -0.7853981852531433 };
                }
                g *= 1.4142135381698608;
                let pair = [g * th.cos(), g * th.sin()];
                if e.g_fresh {
                    e.g_old = pair;
                    e.g_new = pair;
                    e.g_inc = 0.0;
                    e.g_fresh = false;
                } else {
                    e.g_old = e.g_new;
                    e.g_new = pair;
                    e.g_inc = 1.0 / n as f32;
                }
                e.g_t = 0.0;
                let c = ens_at(&curves[delay_curve0 + (v * 2 + 1) * ENS_STRIDE..], wi, wf);
                let hz = (c as f64 * 2.995732307434082f64 + 3.9120230674743652).exp().min(sr as f64 * 0.4999);
                e.cut.set((hz * PI / sr as f64).tan() as f32, n as i32);
            }
        }
        self.ens_speed.set(((detune * detune * 8.0 + 0.4000000059604645) / (1024.0 * sr)) as f64, n as i32);
        let b = (0.016f32 * sr).ceil() as i32;
        let d = sr * 0.015;
        let taps = *fl_up_taps();
        const SQ2: f64 = 1.4142135865763297;
        for i in 0..n {
            let speed = self.ens_speed.step();
            let dry = self.ens_dry.step();
            self.ens_u += speed;
            for c in 0..2 {
                let (even, odd) = {
                    let h = &mut self.ens_up2[c].x;
                    for k in (1..32).rev() {
                        h[k] = h[k - 1];
                    }
                    h[0] = if c == 0 { l[i] } else { r[i] };
                    let mut odd = 0.0f32;
                    for k in 0..32 {
                        odd += taps[k] * h[k];
                    }
                    (h[16], odd)
                };
                self.lpush(ENS_L + c, even);
                self.lpush(ENS_L + c, odd);
            }
            let mut wet = [0.0f32; 2];
            let u = self.ens_u * 1024.0;
            let ui = u as f32 as i32;
            let uf = u as f32 - ui as f32;
            for v in 0..active as usize {
                let e = &mut self.ens2[v];
                e.g_t += 1.0;
                let f = e.g_t * e.g_inc;
                let fo = 1.0 - f;
                let gl = f * e.g_new[0] + fo * e.g_old[0];
                let gr = f * e.g_new[1] + fo * e.g_old[1];
                let g = e.cut.step() as f64;
                let m = ens_at(&curves[delay_curve0 + v * 2 * ENS_STRIDE..], ui, uf);
                let mut pos = (d + d) as f64 * m as f64 + (b as f64 - d as f64);
                pos += pos;
                let pi0 = pos.floor() as i32;
                let t = pos as f32 - pi0 as f32;
                let t2 = t * t;
                let w0 = (t * -0.5 + 0.0) + (t * -0.5 + 1.0) * t2;
                let w1 = (t * 0.0 + 1.0) + (t * 1.5 - 2.5) * t2;
                let w2 = (t * 0.5 + 0.0) + (t * -1.5 + 2.0) * t2;
                let w3 = (t * 0.0 + 0.0) + (t * 0.5 - 0.5) * t2;
                let aa = g + SQ2;
                let dn = 1.0 / (aa * g + 1.0);
                let g2 = g + g;
                for c in 0..2 {
                    let rg = &self.rings[R_LINE_L + c];
                    let bb = (pi0 - 2) as u32;
                    let x = (w0 * rg.back(bb) + w1 * rg.back(bb + 1)) as f64
                        + (w2 * rg.back(bb + 2) + w3 * rg.back(bb + 3)) as f64;
                    let s1 = e.s1[c];
                    let s2 = e.s2[c];
                    let v1 = g * x + s1;
                    let hp = x - (aa * v1 + s2) * dn;
                    let bp = hp * g + s1;
                    let lp = dn * g * (v1 - g * s2) + s2;
                    let bk = bp * -SQ2;
                    e.s1[c] = ((x - lp) + bk) * g2 + s1;
                    e.s2[c] = bp * g2 + s2;
                    wet[c] += (lp + hp + bk) as f32 * if c == 0 { gl } else { gr };
                }
            }
            let bd = ((2.0f32 * b as f32 + 1.0).round() as u32).wrapping_sub(2);
            for c in 0..2 {
                let y = dry * self.rings[R_LINE_L + c].back(bd) + wet[c];
                if c == 0 {
                    l[i] = y;
                } else {
                    r[i] = y;
                }
            }
        }
        self.ens_w += n as f64 * (0.0078125f32 / sr) as f64;
        self.ens_w -= self.ens_w.floor();
        self.ens_u -= self.ens_u.floor();
    }
}

fn rm2_taps() -> &'static [f32; 4] {
    use std::sync::OnceLock;
    static TAPS: OnceLock<[f32; 4]> = OnceLock::new();
    TAPS.get_or_init(|| {
        let beta = 4.55;
        let mut h = [0.0f64; 4];
        let mut sum = 0.0;
        for k in 0..4 {
            let u = 2.0 * k as f64 + 1.0;
            let r = u / 8.0;
            h[k] = (0.5 * PI * u).sin() / (PI * u) * kaiser_i0(beta * (1.0 - r * r).max(0.0).sqrt()) / kaiser_i0(beta);
            sum += h[k];
        }
        let mut f = [0.0f32; 4];
        for k in 0..4 {
            f[k] = (0.25 * h[k] / sum) as f32;
        }
        f
    })
}

impl Engine {
    fn rm2_reset(&mut self) {
        self.rm2 = Default::default();
        self.rm2_inc = RampD::default();
        self.rm2_spread = Ramp::default();
        self.rm2_bias = Ramp::default();
        self.rm2_rect = Ramp::default();
        self.rm2_mix = Ramp::default();
        self.rm2_phase = 0.0;
    }

    // ---- Ring Mod 2x (law 53) -------------------------------------------------------------------------------------
    fn ring_mod2(&mut self, l: &mut [f32], r: &mut [f32], n: usize, p: &[f32], mix: f32) {
        let mut silent = true;
        for i in 0..n {
            if silent {
                silent = l[i] == 0.0 && r[i] == 0.0;
            }
        }
        if silent {
            if self.ring_asleep || {
                self.ring_silent += 1;
                self.ring_silent > 1
            } {
                self.ring_asleep = true;
                return;
            }
        } else {
            self.ring_asleep = false;
            self.ring_silent = 0;
        }
        if self.rm2_hp_for != self.fs {
            self.rm2_hp_for = self.fs;
            let w0 = TWO_PI * 15.0 / self.fs;
            let cs = w0.cos();
            let al = w0.sin() / (2.0 * 0.7071067811865476);
            let a0 = 1.0 + al;
            self.rm2_hp[0] = (1.0 + cs) / 2.0 / a0;
            self.rm2_hp[1] = -(1.0 + cs) / a0;
            self.rm2_hp[2] = self.rm2_hp[0];
            self.rm2_hp[3] = -2.0 * cs / a0;
            self.rm2_hp[4] = (1.0 - al) / a0;
        }
        let n2 = 2 * n;
        let hz = p[VALUE_PARAM].clamp(0.0, 1.0) as f64 * 32768.0;
        self.rm2_inc.set(hz / (2.0 * self.fs), n2 as i32);
        self.rm2_spread.set(0.25 * p[VALUE_PARAM + 1].clamp(0.0, 1.0), n2 as i32);
        self.rm2_bias.set(p[VALUE_PARAM + 2].clamp(0.0, 1.0), n2 as i32);
        self.rm2_rect.set(2.0 * (2.0 * p[VALUE_PARAM + 3].clamp(0.0, 1.0) - 1.0), n2 as i32);
        self.rm2_mix.set(mix.clamp(0.0, 1.0), n2 as i32);
        let t = *rm2_taps();
        for i in 0..n {
            let mut m = [[0.0f32; 2]; 2];
            let mut g = [0.0f32; 2];
            let mut b = [0.0f32; 2];
            let mut rp = [0.0f32; 2];
            let mut rn = [0.0f32; 2];
            for k in 0..2 {
                let inc = self.rm2_inc.step();
                let ph = if k == 0 { self.rm2_phase } else { self.rm2_phase + self.rm2_prev_inc };
                if k == 1 {
                    self.rm2_phase += self.rm2_prev_inc + inc;
                } else {
                    self.rm2_prev_inc = inc;
                }
                let s = self.rm2_spread.step();
                let pf = ph as f32;
                m[k][0] = ((pf + s) * 6.2831855).sin();
                m[k][1] = ((pf - s) * 6.2831855).sin();
                b[k] = self.rm2_bias.step();
                let rr = self.rm2_rect.step();
                rp[k] = 1.0f32.min(1.0 + rr);
                rn[k] = 1.0f32.min(1.0 - rr);
                g[k] = self.rm2_mix.step();
            }
            for c in 0..2 {
                let ch = &mut self.rm2[c];
                for j in (1..8).rev() {
                    ch.x[j] = ch.x[j - 1];
                }
                ch.x[0] = if c == 0 { l[i] } else { r[i] };
                let odd = 2.0
                    * (t[0] * (ch.x[4] + ch.x[3])
                        + t[1] * (ch.x[5] + ch.x[2])
                        + t[2] * (ch.x[6] + ch.x[1])
                        + t[3] * (ch.x[7] + ch.x[0]));
                let up = [ch.x[4], odd];
                for k in 0..2 {
                    let mv = m[k][c];
                    let mp = ch.m_prev;
                    ch.m_prev = mv;
                    let d = mv - mp;
                    let y;
                    if d.abs() < 4.9999999e-06 {
                        let a = (mv + mp) * 0.5;
                        y = if a < 0.0 { rn[k] } else { rp[k] } * a;
                    } else {
                        let ap = mv.max(0.0);
                        let an = mv.min(0.0);
                        let bp = mp.max(0.0);
                        let bn = mp.min(0.0);
                        y = ((ap * ap - bp * bp) * rp[k] + (an * an - bn * bn) * rn[k]) * 0.5 / d;
                    }
                    let md = g[k] * (b[k] - 1.0 + y) + 1.0;
                    for j in (1..15).rev() {
                        ch.u[j] = ch.u[j - 1];
                    }
                    ch.u[0] = up[k] * md;
                }
                let dn = 0.5 * ch.u[7]
                    + t[0] * (ch.u[8] + ch.u[6])
                    + t[1] * (ch.u[10] + ch.u[4])
                    + t[2] * (ch.u[12] + ch.u[2])
                    + t[3] * (ch.u[14] + ch.u[0]);
                let w = dn as f64 - (self.rm2_hp[4] * ch.w2 + self.rm2_hp[3] * ch.w1);
                let o = self.rm2_hp[2] * ch.w2 + self.rm2_hp[1] * ch.w1 + self.rm2_hp[0] * w;
                ch.w2 = ch.w1;
                ch.w1 = w;
                if c == 0 {
                    l[i] = o as f32;
                } else {
                    r[i] = o as f32;
                }
            }
        }
        self.rm2_phase -= self.rm2_phase.floor();
    }
}

impl Engine {
    // ---- Formant Filter -------------------------------------------------------------------------------------------
    fn fm_reset(&mut self) {
        for s in &mut self.fm {
            s.clear();
        }
    }

    fn fm_design(s: &mut FmSection, shape: i32, rate: f64, hz: f64, q: f64, db: f64) {
        let f = hz.min(0.49 * rate);
        let w0 = f * TWO_PI / rate;
        let cs = w0.cos();
        let sn = w0.sin();
        let al = sn / (q + q);
        let (mut b0, mut b1, mut b2, mut a0, mut a1, mut a2);
        if shape == 5 {
            let aa = (db * 0.08304820237218406).exp2();
            b0 = 1.0 + al * aa;
            b1 = -2.0 * cs;
            b2 = 1.0 - al * aa;
            a0 = 1.0 + al / aa;
            a1 = -2.0 * cs;
            a2 = 1.0 - al / aa;
        } else if shape == 2 {
            b0 = (1.0 + cs) * 0.5;
            b1 = -(1.0 + cs);
            b2 = (1.0 + cs) * 0.5;
            a0 = 1.0 + al;
            a1 = -2.0 * cs;
            a2 = 1.0 - al;
        } else {
            b0 = (1.0 - cs) * 0.5;
            b1 = 1.0 - cs;
            b2 = (1.0 - cs) * 0.5;
            a0 = 1.0 + al;
            a1 = -2.0 * cs;
            a2 = 1.0 - al;
        }
        let g = 1.0 / a0;
        s.b0 = b0 * g;
        s.b1 = b1 * g;
        s.b2 = b2 * g;
        s.a1 = a1 * g;
        s.a2 = a2 * g;
    }

    fn formant(&mut self, l: &mut [f32], r: &mut [f32], n: usize, p: &[f32], mix: f32) {
        let c1 = p[VALUE_PARAM].clamp(0.0, 1.0) * 32768.0;
        let c2 = p[VALUE_PARAM + 1].clamp(0.0, 1.0) * 32768.0;
        let q = (p[VALUE_PARAM + 2].clamp(0.0, 1.0) * 64.0).max(1.0e-3);
        let lows = if p[VALUE_PARAM + 3] >= 0.5 { 1.0 } else { 0.0 };
        let highs = if p[VALUE_PARAM + 4] >= 0.5 { 1.0 } else { 0.0 };
        let key = [c1, c2, q, lows, highs, self.fs as f32];
        if key != self.fm_for {
            self.fm_for = key;
            let db = q.log10() * 20.0;
            Self::fm_design(&mut self.fm[0], if lows > 0.0 { 5 } else { 2 }, self.fs, c1.min(c2) as f64, q as f64, db as f64);
            Self::fm_design(&mut self.fm[1], if highs > 0.0 { 5 } else { 0 }, self.fs, c1.max(c2) as f64, q as f64, db as f64);
        }
        for c in 0..2 {
            for i in 0..n {
                let x = if c == 0 { l[i] } else { r[i] };
                let v = self.fm[0].run(c, x as f64) as f32;
                let y = self.fm[1].run(c, v as f64) as f32;
                let out = if mix >= 1.0 { y } else { x + mix * (y - x) };
                if c == 0 {
                    l[i] = out;
                } else {
                    r[i] = out;
                }
            }
        }
    }

    // ---- Delay ---------------------------------------------------------------------------------------------------
    fn dl_reset(&mut self) {
        self.lines[DL_L].ring = R_REV_L;
        self.lines[DL_R].ring = R_REV_R;
        for idx in DL_L..=DL_R {
            self.lines[idx].fill = 15;
        }
        self.dl_time = 0.0;
        self.dl_from = 0.0;
        self.dl_target = -1.0;
        self.dl_glide = 1.0;
        self.dl_glide_fresh = true;
        self.dl_t = Ramp::default();
        self.dl_fb = Ramp::default();
        self.dl_duck = Ramp::default();
        self.dl_mix = Ramp::default();
        self.dl_pan_old = [0.0; 2];
        self.dl_pan_new = [0.0; 2];
        self.dl_pan_t = 0.0;
        self.dl_pan_inc = 0.0;
        self.dl_pan_fresh = true;
        self.dl_env = 0.005;
        self.dl_asleep = true;
        self.dl_s1 = [0.0; 2];
        self.dl_s2 = [0.0; 2];
    }

    fn delay(&mut self, l: &mut [f32], r: &mut [f32], n: usize, p: &[f32], mix: f32, bpm: f64) {
        if !self.rings[R_REV_L].ready() {
            return;
        }
        let sr = self.fs as f32;
        let mut t;
        if p[VALUE_PARAM + 3] < 0.5 {
            t = p[VALUE_PARAM].clamp(0.0, 1.0) * enc::DD_SECONDS;
        } else {
            let steps = (64.0 * (p[VALUE_PARAM + 1] as f64).clamp(0.0, 1.0)).round().max(1.0) as i32;
            let den = (6.0 * (p[VALUE_PARAM + 2] as f64).clamp(0.0, 1.0)).round() as i32;
            t = (steps as f64 * enc::reverser_beats(den) / (bpm.max(1.0) / 60.0)) as f32;
        }
        t = t.max(0.0).min(5.0);
        if (t - self.dl_target).abs() >= 1.1920928955078125e-07 {
            self.dl_from = self.dl_time;
            self.dl_glide = 0.0;
        }
        self.dl_target = t;
        if self.dl_glide_fresh {
            self.dl_time = t;
            self.dl_glide = 1.0;
            self.dl_glide_fresh = false;
        } else if self.dl_glide < 1.0 {
            self.dl_glide = n as f32 / (0.05 * sr) + self.dl_glide;
            if self.dl_glide < 1.0 {
                t = (t - self.dl_from) * self.dl_glide + self.dl_from;
            }
            self.dl_time = t;
        }
        let moving = !self.dl_t.fresh && (t - self.dl_t.target).abs() >= 1e-15;
        self.dl_t.set(t, n as i32);
        let fbk = p[VALUE_PARAM + 4].clamp(0.0, 1.0);
        self.dl_fb.set(fbk, n as i32);
        let pan = p[VALUE_PARAM + 5].clamp(0.0, 1.0);
        let ang = pan * 1.5707963705062866;
        let pg = [(ang.cos() as f64 * 1.4142135623730951) as f32, (ang.sin() as f64 * 1.4142135623730951) as f32];
        if self.dl_pan_fresh {
            self.dl_pan_old = pg;
            self.dl_pan_new = pg;
            self.dl_pan_inc = 0.0;
            self.dl_pan_fresh = false;
        } else {
            self.dl_pan_old = self.dl_pan_new;
            self.dl_pan_new = pg;
            self.dl_pan_inc = 1.0 / n as f32;
        }
        self.dl_pan_t = 0.0;
        let bounce = p[VALUE_PARAM + 6] >= 0.5;
        let duck = p[VALUE_PARAM + 7].clamp(0.0, 1.0);
        self.dl_duck.set(duck * duck * 10.0, n as i32);
        self.dl_mix.set(mix.clamp(0.0, 1.0), n as i32);
        let tone = 2.0 * p[VALUE_PARAM + 8].clamp(0.0, 1.0) - 1.0;
        let x = t * 48.0 * tone;
        let (mut g_h, mut g_l) = (1.0f64, 1.0f64);
        let g_b;
        if x >= 0.0 {
            let g = (x * -0.16609640419483185).exp2();
            g_l = g as f64;
            g_b = (g * 0.5857864618301392 + 1.4142135381698608) as f64;
        } else {
            let g = (x * 0.16609640419483185).exp2();
            g_h = g as f64;
            g_b = (g * 0.5857864618301392 + 1.4142135381698608) as f64;
        }
        let gc = ((0.4999 * sr as f64).min(800.0) * PI / sr as f64).tan();
        let aa = 2.0 + gc;
        let dd = 1.0 / (aa * gc + 1.0);
        let ee = dd * gc;
        let gg = gc + gc;
        let k = self.dd_follow();
        let was_asleep = self.dl_asleep;
        self.dl_asleep = self.sleeping(l, r, n, t as f64 * sr as f64 + 3.0);
        let mut from = 0usize;
        if was_asleep && !self.dl_asleep {
            while from < n && l[from] == 0.0 && r[from] == 0.0 {
                from += 1;
            }
        }
        if self.dl_asleep || from > 0 {
            let steps = if self.dl_asleep { n } else { from } as f64;
            self.dl_env = ((1.0 - k as f64).powf(steps) * (self.dl_env as f64 - 9.5367431640625e-07) + 9.5367431640625e-07) as f32;
            if self.dl_asleep {
                return;
            }
        }
        let max_read = self.rings[R_REV_L].mask;
        let mut peak = 0.0f32;
        for i in from..n {
            let tv = self.dl_t.step();
            self.dl_pan_t += 1.0;
            let pf = self.dl_pan_t * self.dl_pan_inc;
            let pa = 1.0 - pf;
            let pl = pf * self.dl_pan_new[0] + pa * self.dl_pan_old[0];
            let pr = pf * self.dl_pan_new[1] + pa * self.dl_pan_old[1];
            let fb = self.dl_fb.step();
            let dk = self.dl_duck.step();
            let mx = self.dl_mix.step();
            let x0 = [l[i], r[i]];
            let mut a = [0.0f32; 2];
            if moving {
                let d = (tv * sr - 1.0).max(0.0);
                for c in 0..2 {
                    a[c] = self.lcatmull(DL_L + c, d.min(max_read as f32 - 4.0));
                }
            } else {
                let d = (((tv * sr - 7.0).round() as i32 + 7).min(max_read as i32)).max(0) as u32;
                for c in 0..2 {
                    a[c] = self.lat(DL_L + c, d);
                }
            }
            let u = [
                (fb * a[0] + if bounce { pr } else { pl } * x0[0]) as f64,
                (fb * a[1] + if bounce { pl } else { pr } * x0[1]) as f64,
            ];
            let mut w = [0.0f32; 2];
            for c in 0..2 {
                let v = gc * u[c] + self.dl_s1[c];
                let hp = u[c] - (v * aa + self.dl_s2[c]) * dd;
                let bp = hp * gc + self.dl_s1[c];
                let lp = (v - self.dl_s2[c] * gc) * ee + self.dl_s2[c];
                self.dl_s1[c] = ((u[c] - lp) - (bp + bp)) * gg + self.dl_s1[c];
                self.dl_s2[c] = bp * gg + self.dl_s2[c];
                w[c] = (hp * g_h + lp * g_l + bp * g_b) as f32;
            }
            if bounce {
                w.swap(0, 1);
            }
            self.lpush(DL_L, w[0]);
            self.lpush(DL_R, w[1]);
            peak = peak.max(a[0].abs()).max(a[1].abs());
            let pw = (((x0[0] * x0[0] + x0[1] * x0[1]) * 0.5) as f32).max(9.5367431640625e-07);
            self.dl_env = (pw / self.dl_env - self.dl_env) * k + self.dl_env;
            let gain = (1.0f32).min((0.0f32).max(1.0 - self.dl_env * dk)) * mx;
            l[i] = gain * (a[0] - x0[0]) + x0[0];
            r[i] = gain * (a[1] - x0[1]) + x0[1];
        }
        if peak > 9.5367431640625e-07 {
            self.quiet_run = 0;
        }
    }

    // ---- Clipper -------------------------------------------------------------------------------------------------
    fn cl_reset(&mut self) {
        self.cl_t = Ramp::default();
        self.cl_k = Ramp::default();
        self.cl_pre = Ramp::default();
        self.cl_post = Ramp::default();
    }

    fn clipper(&mut self, l: &mut [f32], r: &mut [f32], n: usize, p: &[f32], mix: f32) {
        self.cl_t.set(p[VALUE_PARAM].clamp(0.0, 1.0) * 2.0, n as i32);
        self.cl_k.set(p[VALUE_PARAM + 1].clamp(0.0, 1.0), n as i32);
        self.cl_pre.set(p[VALUE_PARAM + 2].clamp(0.0, 1.0) * 16.0, n as i32);
        self.cl_post.set(p[VALUE_PARAM + 3].clamp(0.0, 1.0) * 16.0, n as i32);
        let shape = |u: f32, t: f32, k: f32| -> f32 {
            let sg = if u < 0.0 { -1.0 } else { 1.0 };
            let a = sg * u;
            let mut y = t;
            if a <= (k + 1.0) * t {
                if a <= (1.0 - k) * t {
                    y = a;
                } else {
                    let z = (-1.0 - k) + a / t;
                    y = ((z * z) / (k * -4.0) + 1.0) * t;
                }
            }
            y * sg
        };
        for i in 0..n {
            let t = self.cl_t.step();
            let k = self.cl_k.step();
            let pre = self.cl_pre.step();
            let post = self.cl_post.step();
            let xl = l[i];
            let xr = r[i];
            let yl = shape(xl * pre, t, k) * post;
            let yr = shape(pre * xr, t, k) * post;
            l[i] = if mix >= 1.0 { yl } else { xl + mix * (yl - xl) };
            r[i] = if mix >= 1.0 { yr } else { xr + mix * (yr - xr) };
        }
    }
}

// ---- public vectors for tests and docs ----------------------------------------------------------------------------

impl Engine {
    // the Nonlinear Filter's half-band all-pass coefficients (A0's at the even places, A1's at the odd ones)
    pub fn nonlinear_half_band() -> Vec<f64> {
        let h = NlfHalfBand::default();
        h.a.to_vec()
    }
    // the Ring Mod law's half-band odd taps (one side)
    pub fn ring_mod2_taps() -> Vec<f32> {
        rm2_taps().to_vec()
    }
    // one of the Ensemble law's voice curves (motion 0 random / 1 symmetric / 2 sine, voice 0…15, curve 0 delay / 1 cutoff)
    pub fn ensemble_curve(motion: i32, voice: i32, curve: i32) -> Vec<f32> {
        let t = ens_curves();
        let at = ((motion.clamp(0, 2) * 16 + voice.clamp(0, 15)) * 2 + curve.clamp(0, 1)) as usize * ENS_STRIDE;
        t[at..at + ENS_POINTS].to_vec()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(law: Law, set: &[(usize, f32)]) -> (Vec<f32>, Vec<f32>) {
        run_n(law, set, 2048)
    }

    fn run_n(law: Law, set: &[(usize, f32)], n: usize) -> (Vec<f32>, Vec<f32>) {
        let n = n;
        let mut e = Engine::new();
        e.prepare(48000.0, true, law);
        let mut p = [0.0f32; LAST_PARAM];
        for &(i, v) in set {
            p[i] = v;
        }
        let mut l = vec![0.0f32; n];
        let mut r = vec![0.0f32; n];
        for i in 0..n {
            l[i] = (0.5 * (i as f64 * 0.05).sin()) as f32;
            r[i] = (0.4 * (i as f64 * 0.07).cos()) as f32;
        }
        for s in (0..n).step_by(512) {
            let m = 512.min(n - s);
            e.process(law, &mut l[s..s + m], &mut r[s..s + m], m, &p, 1.0, 120.0);
        }
        (l, r)
    }

    fn check(law: Law, set: &[(usize, f32)], golden: &[(usize, f32, f32)]) {
        let (l, r) = run(law, set);
        for &(i, gl, gr) in golden {
            assert!((l[i] - gl).abs() <= 2e-5, "{law:?} frame {i} L: {} vs {gl}", l[i]);
            assert!((r[i] - gr).abs() <= 2e-5, "{law:?} frame {i} R: {} vs {gr}", r[i]);
        }
    }

    // Reference: KiloheartsDsp.h's Engine at 48 kHz, 512-frame blocks, mix 1 (the same parameters).
    #[test]
    fn engine_goldens() {
        check(Law::RingMod, &[(13, 0.5), (14, 0.3), (15, 0.2), (16, 0.7)], &[
            (100, -0.246365637, 0.0251095369), (500, -0.00133296917, -0.00850048289),
            (1000, -0.0203389283, 0.21689032), (1500, -0.232668921, -0.0759951919), (2047, 0.363541752, 0.163335398)]);
        check(Law::Reverser, &[(13, 0.5), (14, 0.5), (15, 0.3)], &[
            (100, 0.0, 0.400000006), (500, 0.0, 0.400000006), (1000, 0.0, 0.400000006),
            (1500, 0.0, 0.399999976), (2047, 0.0, 0.399999976)]);
        check(Law::Resonator, &[(13, 0.5), (14, 0.5), (15, 0.7), (16, 0.0)], &[
            (100, -0.140845567, 0.0885857567), (500, 0.604047179, -0.169475213), (1000, -0.0608254038, 0.287976533),
            (1500, 0.22586441, -0.00746735372), (2047, -0.051008258, -0.079808563)]);
        check(Law::PhaseDistortion, &[(13, 0.4), (14, 0.3), (15, 0.5), (16, 0.5), (17, 0.6)], &[
            (100, -0.412083715, 0.344833434), (500, -0.398953199, -0.055636771), (1000, -0.354141533, 0.267572731),
            (1500, -0.341503412, -0.11986582), (2047, 0.449826717, -0.128689781)]);
        check(Law::Shaper, &[(13, 0.5), (14, 1.0), (15, 0.5), (17, 3.0 / 16.0), (18, 0.0), (19, 0.0),
                             (20, 0.5), (21, 0.75), (22, 1.0), (23, 1.0)], &[
            (100, 0.550238788, 0.523488522), (500, -0.599506795, -0.031562455), (1000, -1.05234611, 0.446554929),
            (1500, -1.08513606, -0.779703856), (2047, -0.471040279, 0.485752463)]);
        check(Law::Comb, &[(13, 0.5), (14, 0.0), (15, 0.5)], &[
            (100, -0.499034166, 0.389400631), (500, 0.16001448, -0.0746731758), (1000, 0.0589334108, -0.0243031681),
            (1500, -0.0431845114, 0.118598297), (2047, 0.639599919, 0.206313983)]);
        check(Law::Chorus, &[(13, 0.3), (14, 0.3), (15, 0.4), (16, 0.3), (17, 0.0)], &[
            (100, -0.239731073, 0.150780454), (500, -0.033087939, -0.180738434), (1000, -0.065593712, 0.126663834),
            (1500, -0.0969454125, -0.0481918082), (2047, 0.242336661, 0.0681161061)]);
        let mut gate = vec![(13, 0.2), (14, 0.3), (15, 0.5), (16, 0.3), (17, 0.5), (18, 0.5), (19, 0.5)];
        for j in 0..64 {
            gate.push((GATE_STEP_PARAM + j, if j % 8 < 4 { 1.0 } else { 0.0 }));
        }
        check(Law::TranceGate, &gate, &[
            (100, -0.00252216659, 0.00158633338), (500, -0.00172677496, -0.00943227671),
            (1000, -0.00683950214, 0.0132073266), (1500, -0.0151580181, -0.00753508881), (2047, 0.0516999699, 0.0145318527)]);
        check(Law::Phaser, &[(13, 0.5), (14, 0.5), (15, 0.6), (16, 0.3), (17, 0.4)], &[
            (100, -0.158131897, 0.117376119), (500, -0.147609711, -0.23249507), (1000, -0.151552945, 0.264925897),
            (1500, -0.152153701, -0.239575818), (2047, 0.0869018734, -0.117161229)]);
        check(Law::Distortion, &[(13, 0.5), (14, 0.3), (15, 0.4), (16, 0.4), (17, 0.5), (18, 1.0)], &[
            (100, -0.649847507, 0.785278916), (500, -0.401354104, -0.29661116), (1000, -0.528875232, 0.425009042),
            (1500, -0.611495972, -0.306323975), (2047, 0.686884105, -0.260261774)]);
        check(Law::Bitcrush, &[(13, 0.5), (14, 0.5), (15, 0.3), (16, 0.3), (17, 0.2), (18, 0.8)], &[
            (100, -0.438065767, 0.380977273), (500, -0.274956167, -0.453068942), (1000, -0.448500574, 0.386172622),
            (1500, -0.499482572, -0.380179048), (2047, 0.529408634, -0.141851649)]);
        check(Law::FreqShift, &[(13, 0.7)], &[
            (100, 0.0928769857, 0.0926636308), (500, -0.419996917, -0.203526095), (1000, -0.423237711, -0.0317954384),
            (1500, 0.0929385647, 0.24417159), (2047, -0.313010067, 0.386606276)]);
        check(Law::Ensemble, &[(13, 0.5), (14, 0.4), (15, 0.3), (16, 0.5)], &[
            (100, 0.0, 0.0), (500, 0.0, 0.0), (1000, -0.0376470983, 0.231254131),
            (1500, -0.0190912262, 0.048999358), (2047, -0.524927974, 0.160940573)]);
        // the Nonlinear Filter's nonlinear feedback diverges after a few ulps of libm difference: compare its
        // first samples (the C++ engine agrees to 1e-7 up to sample 33)
        let (nl, nr) = run_n(Law::NonlinearFilter, &[(13, 0.4), (14, 0.4), (15, 0.5), (16, 0.5), (17, 0.5)], 64);
        for &(i, gl, gr) in &[(10, 0.116932303f32, 0.269013107f32), (20, 0.203151777, -0.144666329), (30, 0.0754933357, -0.439525396)] {
            assert!((nl[i] - gl).abs() <= 1e-5, "NonlinearFilter frame {i} L: {} vs {gl}", nl[i]);
            assert!((nr[i] - gr).abs() <= 1e-5, "NonlinearFilter frame {i} R: {} vs {gr}", nr[i]);
        }
        check(Law::Flanger, &[(13, 0.3), (14, 0.3), (15, 0.3), (16, 0.5), (17, 0.5), (18, 0.5), (19, 0.3)], &[
            (100, -0.308148563, 0.260163218), (500, -0.210850149, -0.499427319), (1000, -0.351934552, 0.554737151),
            (1500, 0.0242418945, -0.0496060699), (2047, -0.042691648, -0.186212316)]);
        check(Law::DualDelay, &[(13, 0.01), (14, 0.5), (15, 0.5), (16, 0.5), (18, 0.5), (19, 0.3), (20, 0.3), (21, 0.5), (22, 0.3)], &[
            (100, 0.0, 0.0), (500, 0.0, 0.0), (1000, 0.0, 0.0), (1500, 0.0, 0.0), (2047, 0.0, 0.0)]);
        check(Law::Ensemble2, &[(13, 0.5), (14, 0.4), (15, 0.3), (16, 0.5)], &[
            (100, 0.0, 0.0), (500, -0.052790489, 0.0253494885), (1000, -0.263494104, -0.189918652),
            (1500, -0.0441546366, -0.127552763), (2047, 0.0143806934, -0.24420251)]);
        check(Law::RingMod2, &[(13, 0.5), (14, 0.3), (15, 0.2), (16, 0.7)], &[
            (100, -0.373049408, 0.103316508), (500, -0.00820889417, -0.194876209), (1000, -0.255153447, 0.307020932),
            (1500, -0.0989230126, 0.0138175637), (2047, -0.00760645419, -0.0151029015)]);
        check(Law::Formant, &[(13, 0.5), (14, 0.6), (15, 0.4), (16, 1.0), (17, 1.0)], &[
            (100, -0.479950696, 0.337180138), (500, -0.0641525462, -0.366979361), (1000, -0.129161611, 0.248728365),
            (1500, -0.192047387, -0.0944299623), (2047, 0.484192997, 0.138067514)]);
        check(Law::Delay, &[(13, 0.01), (18, 0.5), (19, 0.5), (21, 0.3), (22, 0.5)], &[
            (100, 0.0, 0.0), (500, 0.0, 0.0), (1000, 0.0, 0.0), (1500, 0.0, 0.0), (2047, 0.0, 0.0)]);
        check(Law::Clipper, &[(13, 0.6), (14, 0.4), (15, 0.5), (16, 0.5)], &[
            (100, -9.60000038, 9.60000038), (500, -4.2352562, -9.60000038), (1000, -7.94362068, 9.60000038),
            (1500, -9.53079891, -6.1576848), (2047, 9.60000038, 8.14888382)]);
    }

    #[test]
    fn law_codes_round_trip() {
        for k in 0..=21 {
            let l = law_from_code(k);
            if l != Law::None {
                assert_eq!(law_of(law_value(l)), l);
            }
        }
        assert_eq!(law_of(0.0), Law::None);
        assert_eq!(law_of(8.0 / 64.0), Law::RingMod);
        assert_eq!(law_of(41.0 / 64.0), Law::Comb);
        assert_eq!(law_of(56.0 / 64.0), Law::Clipper);
    }
}


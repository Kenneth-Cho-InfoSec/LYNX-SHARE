//! Port of `src/core/EquoFx.{h,cpp}`.
//!
//! FL Studio's EQUO (morphing graphic equalizer): 31 band-pass bands (20 Hz · 2^(b/3)), each with
//! a volume, a pan and a send level drawn in one of eight banks plus a master bank, morphed
//! between the banks and summed back. The state is FL's saved record (0xD5); the knobs live in
//! the slot parameters.
//!
//! Arithmetic follows the plug-in: f32 / f64 steps in their order, one rounding each, no FMA
//! contraction. The "motion smoothness" smoother runs once per song tick.

use std::any::Any;
use std::sync::Mutex;

use lynx_dsp::denormals::ScopedFlushDenormals;
use lynx_dsp::effects::{Effect, EffectParams};

pub const NUM_BANDS: usize = 31;
pub const NUM_TARGETS: usize = 3;
pub const NUM_BANKS: usize = 9; // bank 8 = master
pub const NUM_PARAMS: usize = 9;

const MAX_BLOCK: usize = 512;
const TWO_PI: f64 = 6.283185307179586;
const LN2: f64 = 0.69314718055994529;
const HALF_LN2: f64 = 0.34657359027997264;
const LN3: f64 = 1.0986122886681098;
/// 2^-24
const FLUSH_BELOW: f32 = 5.9604644775390625e-08;

fn i32_at(d: &[u8], o: usize) -> i32 {
    i32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]])
}

fn f32_at(d: &[u8], o: usize) -> f32 {
    f32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]])
}

fn bits_of_f(v: f32) -> u32 {
    v.to_bits()
}

/// normalised value (0..2) -> volume / pan, and back
fn to_value(t: usize, v: f32) -> f32 {
    if t == 1 {
        return v - 1.0;
    }
    ((dmath_exp(v as f64 * LN3) - 1.0) as f32 as f64 * 0.5) as f32
}

fn to_norm(t: usize, g: f32) -> f32 {
    if t == 1 {
        return g + 1.0;
    }
    let a = (g as f64 / 0.5) as f32 + 1.0;
    ((a as f64).ln() / LN3) as f32
}

fn sinh_rtl(x: f64) -> f64 {
    if x.abs() <= 1.0e-12 {
        return 0.0;
    }
    (x.exp() - (-x).exp()) / 2.0
}

/// the plugin's run-time sine/cosine round like the extended-precision results
fn sin_rtl(x: f64) -> f64 {
    x.sin()
}
fn cos_rtl(x: f64) -> f64 {
    x.cos()
}

fn dmath_exp(x: f64) -> f64 {
    x.exp()
}

/// one gain stage's ramp: returns the increment per frame, sets `start` (the gain at frame 0) and
/// moves `now`
fn ramp(now: &mut f32, start: &mut f32, target: f32, max_step: f32, n: i32) -> f32 {
    *start = *now;
    let mut inc = target - *start;
    if bits_of_f(inc) != 0 {
        *now = target;
        inc /= n as f32;
        if inc.abs() > max_step {
            inc = max_step.copysign(inc);
            *now = *start + inc * n as f32;
            if (bits_of_f(*now) & 0x7fff_ffff) < bits_of_f(FLUSH_BELOW) {
                *now = 0.0;
                inc = -*start / n as f32;
            }
        }
    }
    inc
}

/// the per-frame gains of a ramp: even and odd frames on separate running sums for each group of
/// eight frames, the remaining frames one by one from the even sum
fn ramp_frames(n: i32, g0: f32, inc: f32, mut apply: impl FnMut(usize, f32)) {
    let mut even = g0 + 0.0;
    let mut odd = g0 + inc;
    let two = inc + inc;
    let mut i = 0i32;
    while i + 8 <= n {
        apply(i as usize, even);
        apply(i as usize + 1, odd);
        let mut e = even;
        let mut o = odd;
        let mut k = 2;
        while k < 8 {
            e += two;
            o += two;
            apply((i + k) as usize, e);
            apply((i + k + 1) as usize, o);
            k += 2;
        }
        even = e + two;
        odd = o + two;
        i += 8;
    }
    while i < n {
        apply(i as usize, even);
        even += inc;
        i += 1;
    }
}

// 2:1 polyphase half-band (shared with Parametric EQ 2); 24 doubles per stage: outputs A1 A2 A3
// B1 B2 B3 (L,R pairs), then the input delays
const HB_A: [f64; 3] = [0.14737711360104661, 0.48246854276970014, 0.88300502576937312];
const HB_B: [f64; 3] = [0.039151597734460045, 0.30264684832849342, 0.6746159185469639];

fn flush_half_band(s: &mut [f64; 24]) {
    for v in s.iter_mut().take(12) {
        if v.abs() < FLUSH_BELOW as f64 {
            *v = 0.0;
        }
    }
}

fn upsample(s: &mut [f64; 24], input: &[f32], output: &mut [f32], n: usize) {
    for i in 0..n {
        for c in 0..2 {
            let v = input[2 * i + c] as f64;
            let a1 = s[12 + c] + (v - s[c]) * HB_A[0];
            s[12 + c] = v;
            s[c] = a1;
            let b1 = s[18 + c] + (v - s[6 + c]) * HB_B[0];
            s[18 + c] = v;
            s[6 + c] = b1;
            let a2 = s[14 + c] + (a1 - s[2 + c]) * HB_A[1];
            s[14 + c] = a1;
            s[2 + c] = a2;
            let b2 = s[20 + c] + (b1 - s[8 + c]) * HB_B[1];
            s[20 + c] = b1;
            s[8 + c] = b2;
            let a3 = s[16 + c] + (a2 - s[4 + c]) * HB_A[2];
            s[4 + c] = a3;
            let b3 = s[22 + c] + (b2 - s[10 + c]) * HB_B[2];
            s[10 + c] = b3;
            s[16 + c] = a2;
            s[22 + c] = b2;
            output[4 * i + c] = b3 as f32;
            output[4 * i + 2 + c] = a3 as f32;
        }
    }
    flush_half_band(s);
}

fn downsample(s: &mut [f64; 24], input: &[f32], output: &mut [f32], n: usize) {
    for i in 0..n {
        for c in 0..2 {
            let e = input[4 * i + c] as f64;
            let od = input[4 * i + 2 + c] as f64;
            let a1 = s[12 + c] + (e - s[c]) * HB_A[0];
            s[12 + c] = e;
            s[c] = a1;
            let b1 = s[18 + c] + (od - s[6 + c]) * HB_B[0];
            s[18 + c] = od;
            s[6 + c] = b1;
            let a2 = s[14 + c] + (a1 - s[2 + c]) * HB_A[1];
            s[14 + c] = a1;
            s[2 + c] = a2;
            let b2 = s[20 + c] + (b1 - s[8 + c]) * HB_B[1];
            s[20 + c] = b1;
            s[8 + c] = b2;
            let a3 = s[16 + c] + (a2 - s[4 + c]) * HB_A[2];
            s[16 + c] = a2;
            s[4 + c] = a3;
            let b3 = s[22 + c] + (b2 - s[10 + c]) * HB_B[2];
            s[22 + c] = b2;
            s[10 + c] = b3;
            output[2 * i + c] = ((b3 + a3) * 0.5) as f32;
        }
    }
    flush_half_band(s);
}

#[derive(Clone, Copy, Debug)]
struct BandFilter {
    freq: f32,
    off: bool,     // at or above the processing Nyquist frequency
    doubled: bool, // run at twice the processing rate
    b0: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    s: [f64; 8], // x1 L/R, x2 L/R, y1 L/R, y2 L/R
    vol: [f32; 2],
    send: [f32; 2],
}

impl Default for BandFilter {
    fn default() -> Self {
        Self { freq: 0.0, off: false, doubled: false, b0: 0.0, b2: 0.0, a1: 0.0, a2: 0.0, s: [0.0; 8], vol: [0.0; 2], send: [0.0; 2] }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Target {
    pub value: f32,
    pub mode: i32, // 0 = on (drawn banks), 1 = off, 2 = locked to `value`
}

impl Default for Target {
    fn default() -> Self {
        Self { value: 1.0, mode: 0 }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct State {
    pub version: i32,
    /// [band][target]
    pub target: [[Target; NUM_TARGETS]; NUM_BANDS],
    /// [bank][band][target], normalised 0..2
    pub table: [[[f32; NUM_TARGETS]; NUM_BANDS]; NUM_BANKS],
    /// shift, mix, morph, smoothness, volume (raw)
    pub knob: [i32; 5],
    pub oversample: i32, // x2^oversample around the whole EQ
    pub bandwidth: i32,  // percent of an octave (raw 80..500)
    pub send_track: i32, // the "send" levels' mixer insert minus 1 (-1 = none)
    pub send_only: bool,
    pub add_mode: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            version: 4,
            target: [[Target::default(); NUM_TARGETS]; NUM_BANDS],
            table: [[[0.0; NUM_TARGETS]; NUM_BANDS]; NUM_BANKS],
            knob: [0, 128, 0, 170, 128],
            oversample: 0,
            bandwidth: 150,
            send_track: -1,
            send_only: false,
            add_mode: false,
        }
    }
}

impl State {
    pub fn cell(&self, bank: usize, band: usize, t: usize) -> f32 {
        self.table[bank][band][t]
    }
    fn cell_mut(&mut self, bank: usize, band: usize, t: usize) -> &mut f32 {
        &mut self.table[bank][band][t]
    }
}

/// FL's saved state; `None` = not an EQUO state (versions 3 and 4 are read)
pub fn parse(b: &[u8]) -> Option<State> {
    const BODY: usize = 4 + NUM_BANDS * NUM_TARGETS * 8 + 0xD14 + 0x14 + 0x17;
    if b.len() < BODY {
        return None;
    }
    let mut s = State::default();
    s.version = i32_at(b, 0);
    if !(3..=4).contains(&s.version) {
        return None;
    }
    let mut o = 4;
    for band in 0..NUM_BANDS {
        for t in 0..NUM_TARGETS {
            s.target[band][t].value = f32_at(b, o);
            s.target[band][t].mode = i32_at(b, o + 4);
            o += 8;
        }
    }
    for bank in 0..NUM_BANKS {
        for band in 0..NUM_BANDS {
            for t in 0..NUM_TARGETS {
                *s.cell_mut(bank, band, t) = f32_at(b, o);
                o += 4;
            }
        }
    }
    for k in s.knob.iter_mut() {
        *k = i32_at(b, o);
        o += 4;
    }
    s.oversample = i32_at(b, o);
    s.bandwidth = i32_at(b, o + 4);
    s.send_track = i32_at(b, o + 8);
    s.send_only = b[o + 20] != 0;
    s.add_mode = b[o + 21] != 0;
    Some(s)
}

const SEND_TRACK_AT: usize = 4 + NUM_BANDS * NUM_TARGETS * 8 + NUM_BANKS * NUM_BANDS * NUM_TARGETS * 4 + 5 * 4 + 8;

/// the state's send track as a mixer insert (1..; 0 = none)
pub fn send_insert(state: &[u8]) -> i32 {
    match parse(state) {
        Some(s) if s.send_track >= 0 => s.send_track + 1,
        _ => 0,
    }
}

/// sets the send track from a mixer insert; false = not an EQUO state
pub fn set_send_insert(state: &mut [u8], insert: i32) -> bool {
    if parse(state).is_none() || state.len() < SEND_TRACK_AT + 4 {
        return false;
    }
    let v: i32 = if insert > 0 { insert - 1 } else { -1 };
    state[SEND_TRACK_AT..SEND_TRACK_AT + 4].copy_from_slice(&v.to_le_bytes());
    true
}

const KNOB_RANGE: [(i32, i32); 5] = [(-12000, 12000), (-128, 128), (0, 7000), (0, 1024), (0, 256)];

fn raw_of(v: f32, r: (i32, i32)) -> i32 {
    r.0 + (v.clamp(0.0, 1.0) as f64 * (r.1 - r.0) as f64).round() as i32
}

pub fn to_params(s: &State, p: &mut EffectParams) {
    for i in 0..5 {
        p[i] = (s.knob[i] - KNOB_RANGE[i].0) as f32 / (KNOB_RANGE[i].1 - KNOB_RANGE[i].0) as f32;
    }
    p[5] = (s.bandwidth - 80) as f32 / 420.0;
    p[6] = if s.oversample > 0 { 1.0 } else { 0.0 };
    p[7] = if s.add_mode { 1.0 } else { 0.0 };
    p[8] = if s.send_only { 1.0 } else { 0.0 };
}

pub fn apply_params(p: &EffectParams, s: &mut State) {
    for i in 0..5 {
        s.knob[i] = raw_of(p[i], KNOB_RANGE[i]);
    }
    s.bandwidth = raw_of(p[5], (80, 500));
    let ovs = p[6] >= 0.5;
    if ovs != (s.oversample > 0) {
        s.oversample = if ovs { 1 } else { 0 };
    }
    s.add_mode = p[7] >= 0.5;
    s.send_only = p[8] >= 0.5;
}

pub fn param_text(param: i32, v: f32) -> String {
    if (0..5).contains(&param) {
        let raw = raw_of(v, KNOB_RANGE[param as usize]);
        return match param {
            0 => format!("{:+.2} bands", raw as f64 * 0.0025),
            1 => format!("{}%", (raw as f64 * 100.0 / 128.0).round() as i32),
            2 => format!("bank {:.2}", 1.0 + raw as f64 * 0.001),
            3 => format!("{}%", (raw as f64 * 100.0 / 1024.0).round() as i32),
            _ => {
                let x = raw as f32 * 0.0078125;
                let g = if x == 1.0 { 1.0 } else { (dmath_exp((x * 2.39789534) as f64) - 1.0) * 0.1 };
                if g <= 0.0 {
                    return "-inf dB".into();
                }
                format!("{:+.1} dB", 20.0 * g.log10())
            }
        };
    }
    if param == 5 {
        return format!("{}%", raw_of(v, (80, 500)));
    }
    if (6..=8).contains(&param) {
        return if v >= 0.5 { "on" } else { "off" }.into();
    }
    String::new()
}

/// One value handed from another thread to the audio thread (the C++ `StateHandoff`).
struct StateHandoff<T> {
    slot: Mutex<Option<T>>,
}

impl<T: Clone> StateHandoff<T> {
    fn new() -> Self {
        Self { slot: Mutex::new(None) }
    }
    fn offer(&self, value: &T) -> bool {
        let mut slot = self.slot.lock().unwrap();
        if slot.is_some() {
            return false;
        }
        *slot = Some(value.clone());
        true
    }
    fn take(&self) -> Option<T> {
        self.slot.lock().unwrap().take()
    }
}

pub struct Engine {
    st: State,
    rate: f64,
    hq: bool,
    factor: i32,
    order: usize,
    max_step: f32,
    silence_reset: i32,
    silence: i32,
    snap: bool,
    norm: f32,
    volume: f32,
    volume_now: f32,
    band: [BandFilter; NUM_BANDS],
    value: [[f32; NUM_TARGETS]; NUM_BANDS],
    now: [[f32; NUM_TARGETS]; NUM_BANDS],
    /// the motion smoother's states, as FL's constructor leaves them (volume 1, pan 0, send 1)
    glide: [[f64; NUM_TARGETS]; NUM_BANDS],
    samples_per_tick: f64,
    tick_left: f64,
    smooth_coef: f64,
    smooth_on: bool,
    up: Vec<[f64; 24]>,
    down: Vec<[f64; 24]>,
    send_down: Vec<[f64; 24]>,
    io: Vec<f32>,
    x: Vec<f32>,
    up2: Vec<f32>,
    acc: Vec<f32>,
    tmp: Vec<f32>,
    send_acc: Vec<f32>,
    send_io: Vec<f32>,
}

impl Default for Engine {
    fn default() -> Self {
        let mut e = Self {
            st: State::default(),
            rate: 44100.0,
            hq: false,
            factor: 1,
            order: 0,
            max_step: 0.001,
            silence_reset: 8820,
            silence: 0,
            snap: false,
            norm: 0.0,
            volume: 1.0,
            volume_now: 0.0,
            band: [BandFilter::default(); NUM_BANDS],
            value: [[0.0; NUM_TARGETS]; NUM_BANDS],
            now: [[0.0; NUM_TARGETS]; NUM_BANDS],
            glide: [[1.0, 0.0, 1.0]; NUM_BANDS],
            samples_per_tick: 0.0,
            tick_left: 0.0,
            smooth_coef: 0.0,
            smooth_on: false,
            up: Vec::new(),
            down: Vec::new(),
            send_down: Vec::new(),
            io: Vec::new(),
            x: Vec::new(),
            up2: Vec::new(),
            acc: Vec::new(),
            tmp: Vec::new(),
            send_acc: Vec::new(),
            send_io: Vec::new(),
        };
        e.configure();
        e
    }
}

impl Engine {
    pub fn new() -> Self {
        Self::default()
    }

    fn configure(&mut self) {
        self.order = if self.hq { 1 } else { self.st.oversample.max(0) as usize };
        self.factor = 1 << self.order;
        let r = self.rate as i32 * self.factor;
        self.max_step = (44100.0 / r as f64 * 0.001) as f32;
        self.up = vec![[0.0; 24]; self.order];
        self.down = vec![[0.0; 24]; self.order];
        self.send_down = vec![[0.0; 24]; self.order];
        let cap = MAX_BLOCK * (1 << self.order.max(1)) * 4;
        self.x = vec![0.0; cap];
        self.up2 = vec![0.0; cap];
        self.acc = vec![0.0; cap];
        self.tmp = vec![0.0; cap];
        self.io = vec![0.0; MAX_BLOCK * 2];
        self.send_acc = vec![0.0; cap];
        self.send_io = vec![0.0; MAX_BLOCK * 2];
        self.design();
        self.compute_values();
        self.compute_volume();
        self.compute_smoother();
    }

    /// band layout and filters
    fn design(&mut self) {
        let w = self.st.bandwidth as f64 / 100.0;
        let bw = w as f32 / 3.0;
        self.norm = (dmath_exp((0.115129255f32 * -3.0) as f64) as f32) / w as f32;
        let r = self.rate as i32 * self.factor;
        let nyquist = r as f64 / 2.0;
        let double_above = (self.factor * 22100) as f64 / 2.0;
        let k = (1.0 / r as f64) * TWO_PI;
        for b in 0..NUM_BANDS {
            let f = &mut self.band[b];
            f.freq = (((b as f64 / 3.0) * LN2).exp() * 20.0) as f32;
            f.off = f.freq as f64 >= nyquist;
            if f.off {
                continue;
            }
            f.doubled = f.freq as f64 > double_above;
            let fd = if f.doubled { f.freq * 0.5 } else { f.freq };
            let om = fd as f64 * k;
            let sn = sin_rtl(om);
            let cs = cos_rtl(om);
            let alpha = sn * sinh_rtl(((HALF_LN2 * bw as f64) * om) / sn);
            let dn = 1.0 / (alpha + 1.0);
            f.b0 = dn * alpha;
            f.b2 = dn * -alpha;
            f.a1 = (dn * cs) * -2.0;
            f.a2 = dn * (1.0 - alpha);
        }
    }

    /// each band's volume / pan / send from the banks
    fn compute_values(&mut self) {
        let shift = (self.st.knob[0] as f64 * 0.0025) as f32;
        let mix = 1.0 - self.st.knob[1] as f32 * 0.0078125;
        let morph = (self.st.knob[2] as f64 * 0.001) as f32;
        for b in 0..NUM_BANDS {
            for t in 0..NUM_TARGETS {
                let tg = self.st.target[b][t];
                let mut r;
                if tg.mode == 1 {
                    r = to_value(t, 1.0);
                } else if tg.mode == 2 {
                    r = to_value(t, tg.value);
                } else {
                    let mut pos = b as f32 - shift;
                    if !(pos > 0.0) {
                        pos = 0.0;
                    }
                    let bi = pos as i32;
                    let bf = pos - bi as f32;
                    let mi = morph as i32;
                    let mf = morph - mi as f32;
                    let mixed = |st: &State, bank: usize, bb: usize| {
                        let v = st.cell(bank, bb.min(30), t);
                        to_value(t, v + (1.0 - v) * mix)
                    };
                    let bank_value = |st: &State, bank: usize| {
                        let mut v = mixed(st, bank, bi.max(0) as usize);
                        if bf != 0.0 {
                            v += (mixed(st, bank, (bi + 1).max(0) as usize) - v) * bf;
                        }
                        v
                    };
                    let mut g = bank_value(&self.st, (mi.max(0) as usize).min(NUM_BANKS - 1));
                    if mf != 0.0 {
                        let g2 = bank_value(&self.st, ((mi + 1).max(0) as usize).min(NUM_BANKS - 1));
                        let n1 = to_norm(t, g);
                        let n2 = to_norm(t, g2);
                        g = to_value(t, n1 + (n2 - n1) * mf);
                    }
                    let master = to_value(t, self.st.cell(8, b, t));
                    if t == 1 {
                        r = g + master;
                        r = if -1.0 > r { -1.0 } else if r > 1.0 { 1.0 } else { r };
                    } else {
                        r = g * master;
                    }
                }
                self.value[b][t] = r;
            }
        }
    }

    /// motion smoothness: a one-pole per tick
    fn compute_smoother(&mut self) {
        let spt = if self.samples_per_tick > 0.0 { self.samples_per_tick } else { 196.875 };
        let k = self.st.knob[3].abs() as f32 * 0.0009765625;
        let e = (dmath_exp(k as f64 * 11.0f64.ln()) - 1.0) as f32;
        let t = ((e as f64 * 40000.0) / spt as f32 as f64) as f32;
        self.smooth_on = t as f64 > 0.0;
        self.smooth_coef = if self.smooth_on { (-4.6051701859880918 / t.max(1.0) as f64).exp() } else { 0.0 };
    }

    /// one call of the motion smoother (FL calls it once per song tick)
    pub fn tick(&mut self) {
        for b in 0..NUM_BANDS {
            for t in 0..NUM_TARGETS {
                let target = self.value[b][t] as f64;
                let g = &mut self.glide[b][t];
                if self.smooth_on {
                    *g = target + (*g - target) * self.smooth_coef;
                    self.now[b][t] = *g as f32;
                } else {
                    self.now[b][t] = target as f32;
                }
            }
        }
    }

    fn settle(&mut self, glides: bool) {
        self.now = self.value;
        if glides {
            for b in 0..NUM_BANDS {
                for t in 0..NUM_TARGETS {
                    self.glide[b][t] = self.value[b][t] as f64;
                }
            }
        }
    }

    fn compute_volume(&mut self) {
        let x = self.st.knob[4] as f32 * 0.0078125;
        self.volume = if x == 1.0 { 1.0 } else { ((dmath_exp((x * 2.39789534) as f64) - 1.0) * 0.1) as f32 };
    }

    fn clear_filters(&mut self) {
        for f in self.band.iter_mut() {
            f.s = [0.0; 8];
        }
    }

    fn fresh(&mut self) {
        self.clear_filters();
        for f in self.band.iter_mut() {
            f.vol = [0.0; 2];
            f.send = [0.0; 2];
        }
        for s in self.up.iter_mut() {
            *s = [0.0; 24];
        }
        for s in self.down.iter_mut() {
            *s = [0.0; 24];
        }
        for s in self.send_down.iter_mut() {
            *s = [0.0; 24];
        }
        self.volume_now = 0.0;
        self.snap = false;
        self.silence = 0;
    }

    fn run_filter(f: &mut BandFilter, input: &[f32], output: &mut [f32], n: usize) {
        let (mut x1l, mut x1r, mut x2l, mut x2r) = (f.s[0], f.s[1], f.s[2], f.s[3]);
        let (mut y1l, mut y1r, mut y2l, mut y2r) = (f.s[4], f.s[5], f.s[6], f.s[7]);
        for i in 0..n {
            let xl = input[2 * i] as f64;
            let xr = input[2 * i + 1] as f64;
            let tl = (x2l * f.b2 - y2l * f.a2) - y1l * f.a1;
            let tr = (x2r * f.b2 - y2r * f.a2) - y1r * f.a1;
            let yl = xl * f.b0 + tl;
            let yr = xr * f.b0 + tr;
            x2l = x1l;
            x2r = x1r;
            x1l = xl;
            x1r = xr;
            y2l = y1l;
            y2r = y1r;
            y1l = yl;
            y1r = yr;
            output[2 * i] = yl as f32;
            output[2 * i + 1] = yr as f32;
        }
        f.s = [x1l, x1r, x2l, x2r, y1l, y1r, y2l, y2r];
    }

    fn run_filter_in_place(f: &mut BandFilter, buf: &mut [f32], n: usize) {
        let (mut x1l, mut x1r, mut x2l, mut x2r) = (f.s[0], f.s[1], f.s[2], f.s[3]);
        let (mut y1l, mut y1r, mut y2l, mut y2r) = (f.s[4], f.s[5], f.s[6], f.s[7]);
        for i in 0..n {
            let xl = buf[2 * i] as f64;
            let xr = buf[2 * i + 1] as f64;
            let tl = (x2l * f.b2 - y2l * f.a2) - y1l * f.a1;
            let tr = (x2r * f.b2 - y2r * f.a2) - y1r * f.a1;
            let yl = xl * f.b0 + tl;
            let yr = xr * f.b0 + tr;
            x2l = x1l;
            x2r = x1r;
            x1l = xl;
            x1r = xr;
            y2l = y1l;
            y2r = y1r;
            y1l = yl;
            y1r = yr;
            buf[2 * i] = yl as f32;
            buf[2 * i + 1] = yr as f32;
        }
        f.s = [x1l, x1r, x2l, x2r, y1l, y1r, y2l, y2r];
    }

    /// dst += src · gain (L, R), the gains ramping towards the target
    fn add_gained(&self, src: &[f32], dst: &mut [f32], n: usize, tl: f32, tr: f32, now: &mut [f32; 2]) {
        let mut sl = 0.0;
        let mut sr = 0.0;
        let il = ramp(&mut now[0], &mut sl, tl, self.max_step, n as i32);
        let ir = ramp(&mut now[1], &mut sr, tr, self.max_step, n as i32);
        if bits_of_f(il) == 0 && bits_of_f(ir) == 0 {
            if bits_of_f(sl) == 0 && bits_of_f(sr) == 0 {
                return;
            }
            if sl == 1.0 && sr == 1.0 {
                for i in 0..2 * n {
                    dst[i] = src[i] + dst[i];
                }
            } else {
                for i in 0..n {
                    dst[2 * i] = src[2 * i] * sl + dst[2 * i];
                    dst[2 * i + 1] = src[2 * i + 1] * sr + dst[2 * i + 1];
                }
            }
            return;
        }
        ramp_frames(n as i32, sl, il, |i, g| dst[2 * i] = src[2 * i] * g + dst[2 * i]);
        ramp_frames(n as i32, sr, ir, |i, g| dst[2 * i + 1] = src[2 * i + 1] * g + dst[2 * i + 1]);
    }

    fn block(&mut self, buf: &mut [f32], n: usize) {
        // silence gate
        let mut silent = true;
        for i in 0..2 * n {
            if silent {
                silent = (bits_of_f(buf[i]) << 1) <= (bits_of_f(1.0e-6) << 1);
            }
        }
        self.silence = if silent { self.silence - n as i32 } else { self.silence_reset };
        if !(-(n as i32) < self.silence) {
            self.snap = true;
            return; // passed through unchanged
        }
        let mut m = n;
        let resample = self.st.oversample > 0 && self.order > 0;
        let mut in_buf: Vec<f32> = buf.to_vec();
        if resample {
            for k in (0..self.order).rev() {
                let mut dst = vec![0.0f32; 4 * m];
                upsample(&mut self.up[k], &in_buf[..2 * m], &mut dst, m);
                in_buf = dst;
                m *= 2;
            }
        }
        let send_on = self.st.send_track >= 0;
        if send_on {
            if self.st.add_mode {
                self.send_acc[..2 * m].copy_from_slice(&in_buf[..2 * m]);
            } else {
                self.send_acc[..2 * m].fill(0.0);
            }
        }
        if self.st.add_mode {
            self.acc[..2 * m].copy_from_slice(&in_buf[..2 * m]);
        } else {
            self.acc[..2 * m].fill(0.0);
        }

        for b in 0..NUM_BANDS {
            let tv = self.st.target[b];
            let main_on = tv[0].mode != 1 || tv[1].mode != 1;
            if self.band[b].off || !(main_on || (send_on && tv[2].mode != 1)) {
                continue;
            }
            if !self.band[b].doubled {
                let mut f = self.band[b];
                let mut tmp = std::mem::take(&mut self.tmp);
                Self::run_filter(&mut f, &in_buf, &mut tmp, m);
                self.band[b] = f;
                self.tmp = tmp;
            } else {
                let mut tmp = std::mem::take(&mut self.tmp);
                for i in (0..m).rev() {
                    tmp[4 * i] = in_buf[2 * i];
                    tmp[4 * i + 2] = in_buf[2 * i];
                    tmp[4 * i + 1] = in_buf[2 * i + 1];
                    tmp[4 * i + 3] = in_buf[2 * i + 1];
                }
                let mut f = self.band[b];
                Self::run_filter_in_place(&mut f, &mut tmp, 2 * m);
                self.band[b] = f;
                for i in 0..m {
                    tmp[2 * i] = (tmp[4 * i] + tmp[4 * i + 2]) * 0.5;
                    tmp[2 * i + 1] = (tmp[4 * i + 1] + tmp[4 * i + 3]) * 0.5;
                }
                self.tmp = tmp;
            }
            if !self.st.send_only && tv[0].mode != 1 {
                let pan = self.now[b][1];
                let level = self.now[b][0] * self.norm;
                let (mut l, mut r);
                if (bits_of_f(pan) & 0x8000_0000) == 0 {
                    r = level;
                    l = ((1.0 - pan as f64) * level as f64) as f32;
                } else {
                    l = level;
                    r = ((pan as f64 + 1.0) * level as f64) as f32;
                }
                if self.st.add_mode {
                    l -= self.norm;
                    r -= self.norm;
                }
                if self.snap {
                    self.band[b].vol = [l, r];
                }
                let mut vol = self.band[b].vol;
                let tmp = std::mem::take(&mut self.tmp);
                let mut acc = std::mem::take(&mut self.acc);
                self.add_gained(&tmp, &mut acc, m, l, r, &mut vol);
                self.tmp = tmp;
                self.acc = acc;
                self.band[b].vol = vol;
            }
            if send_on && tv[2].mode != 1 {
                let pan = self.now[b][1];
                let level = self.now[b][2] * self.norm;
                let (mut l, mut r);
                if (bits_of_f(pan) & 0x8000_0000) == 0 {
                    r = level;
                    l = ((1.0 - pan as f64) * level as f64) as f32;
                } else {
                    l = level;
                    r = ((pan as f64 + 1.0) * level as f64) as f32;
                }
                if self.st.add_mode {
                    l -= self.norm;
                    r -= self.norm;
                }
                if self.snap {
                    self.band[b].send = [l, r];
                }
                let mut send = self.band[b].send;
                let tmp = std::mem::take(&mut self.tmp);
                let mut acc = std::mem::take(&mut self.send_acc);
                self.add_gained(&tmp, &mut acc, m, l, r, &mut send);
                self.tmp = tmp;
                self.send_acc = acc;
                self.band[b].send = send;
            }
        }

        if send_on {
            let mut src = self.send_acc[..2 * m].to_vec();
            if resample {
                let mut k = m;
                for s in (0..self.order).rev() {
                    k /= 2;
                    let mut dst = vec![0.0f32; 2 * k];
                    downsample(&mut self.send_down[s], &src, &mut dst, k);
                    src = dst;
                }
            }
            self.send_io[..2 * n].copy_from_slice(&src[..2 * n]);
        }

        if !self.st.send_only {
            if !resample {
                buf[..2 * n].copy_from_slice(&self.acc[..2 * n]);
            } else {
                let mut src = self.acc[..2 * m].to_vec();
                let mut k = m;
                for s in (0..self.order).rev() {
                    k /= 2;
                    let mut dst = vec![0.0f32; 2 * k];
                    downsample(&mut self.down[s], &src, &mut dst, k);
                    src = dst;
                    if s == 0 {
                        buf[..2 * n].copy_from_slice(&src[..2 * n]);
                    }
                }
            }
        }

        // output volume
        if self.snap {
            self.volume_now = self.volume;
            self.snap = false;
        }
        let mut start = 0.0;
        let inc = ramp(&mut self.volume_now, &mut start, self.volume, self.max_step / self.factor as f32, n as i32);
        if bits_of_f(inc) == 0 {
            if bits_of_f(start) == 0 {
                buf[..2 * n].fill(0.0);
            } else if start != 1.0 {
                for v in buf[..2 * n].iter_mut() {
                    *v *= start;
                }
            }
        } else {
            ramp_frames(n as i32, start, inc, |i, g| {
                buf[2 * i] *= g;
                buf[2 * i + 1] *= g;
            });
        }
    }

    pub fn prepare(&mut self, sample_rate: f64, hq_render: bool) {
        self.rate = if sample_rate > 0.0 { sample_rate.round() } else { 44100.0 };
        self.hq = hq_render;
        self.silence_reset = (self.rate / 5.0).round_ties_even() as i32;
        self.configure();
        self.fresh();
    }

    /// a newly loaded state (as after FL's state load)
    pub fn set(&mut self, s: &State) {
        self.st = s.clone();
        self.configure();
        self.fresh();
        self.settle(false);
    }

    /// knob / option changes on the running engine
    pub fn set_knobs(&mut self, s: &State) {
        let layout = s.bandwidth != self.st.bandwidth || s.oversample != self.st.oversample;
        self.st.knob = s.knob;
        self.st.bandwidth = s.bandwidth;
        self.st.oversample = s.oversample;
        self.st.add_mode = s.add_mode;
        self.st.send_only = s.send_only;
        self.st.send_track = s.send_track;
        if layout {
            let up_keep = self.up.clone();
            let down_keep = self.down.clone();
            self.configure();
            for i in 0..self.up.len().min(up_keep.len()) {
                self.up[i] = up_keep[i];
                self.down[i] = down_keep[i];
            }
        } else {
            self.compute_values();
            self.compute_volume();
            self.compute_smoother();
        }
    }

    /// band table / band mode changes on the running engine (values glide)
    pub fn set_bands(&mut self, s: &State) {
        self.st.table = s.table;
        self.st.target = s.target;
        self.compute_values();
        self.compute_volume();
        self.compute_smoother();
    }

    /// as freshly loaded: filters cleared, gains ramp in from zero (smoother kept)
    pub fn reset(&mut self) {
        self.fresh();
        self.settle(false);
        self.tick_left = 0.0;
    }

    /// FL's Flush message: filters cleared, gains jump to their targets
    pub fn flush(&mut self) {
        self.clear_filters();
        self.settle(false);
        self.snap = true;
    }

    pub fn band_value(&self, b: usize, t: usize) -> f32 {
        self.now[b][t]
    }


    pub fn set_samples_per_tick(&mut self, spt: f64) {
        if spt == self.samples_per_tick {
            return;
        }
        if self.samples_per_tick <= 0.0 || spt <= 0.0 {
            self.tick_left = 0.0;
        }
        self.samples_per_tick = spt;
        self.compute_smoother();
    }

    /// puts the smoother's states back to FL's constructor values
    pub fn start_from_construction(&mut self) {
        for g in self.glide.iter_mut() {
            *g = [1.0, 0.0, 1.0];
        }
    }

    /// stereo, in place, any n; the send (when a send track is set) is added into the send buffers
    pub fn process(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        n: usize,
        mut send_left: Option<&mut [f32]>,
        mut send_right: Option<&mut [f32]>,
    ) {
        let _ftz = ScopedFlushDenormals::new();
        let mut i0 = 0;
        while i0 < n {
            let mut m = MAX_BLOCK.min(n - i0);
            if self.samples_per_tick > 0.0 {
                // FL calls the plugin's NewTick once per song tick, between render calls
                if self.tick_left <= 0.0 {
                    self.tick();
                    self.tick_left += self.samples_per_tick;
                }
                m = m.min((self.tick_left.ceil() as i32).max(1) as usize);
                self.tick_left -= m as f64;
            }
            for i in 0..m {
                self.io[2 * i] = left[i0 + i];
                self.io[2 * i + 1] = right[i0 + i];
            }
            let sending = send_left.is_some() && send_right.is_some();
            if sending {
                self.send_io[..2 * m].fill(0.0); // (a silent block sends nothing)
            }
            let mut io = std::mem::take(&mut self.io);
            self.block(&mut io, m);
            self.io = io;
            for i in 0..m {
                left[i0 + i] = self.io[2 * i];
                right[i0 + i] = self.io[2 * i + 1];
            }
            if sending {
                if let (Some(sl), Some(sr)) = (send_left.as_mut(), send_right.as_mut()) {
                    for i in 0..m {
                        sl[i0 + i] += self.send_io[2 * i];
                        sr[i0 + i] += self.send_io[2 * i + 1];
                    }
                }
            }
            i0 += m;
        }
    }
}
// --------------------------------------------------------------------------------- the effect

pub struct EquoEffect {
    state: State,
    next: State,
    incoming: StateHandoff<State>,
    valid: bool,
    have_params: bool,
    rate: f64,
    send_left: Option<Vec<f32>>,
    send_right: Option<Vec<f32>>,
    last_params: EffectParams,
    engine: Engine,
}

impl EquoEffect {
    pub fn new(fl_state: &[u8]) -> Self {
        let state = parse(fl_state).unwrap_or_default();
        let valid = parse(fl_state).is_some();
        let mut engine = Engine::new();
        engine.set(&state);
        Self {
            state,
            next: State::default(),
            incoming: StateHandoff::new(),
            valid,
            have_params: false,
            rate: 44100.0,
            send_left: None,
            send_right: None,
            last_params: [0.0; lynx_dsp::effects::MAX_EFFECT_PARAMS],
            engine,
        }
    }
}

impl Effect for EquoEffect {
    fn prepare(&mut self, sample_rate: f64) {
        // the plain design, live and in exports (FL's "HQ non-realtime" mode is not sent)
        self.rate = sample_rate;
        self.engine.prepare(sample_rate, false);
        self.engine.set(&self.state);
    }

    fn reset(&mut self) {
        self.engine.reset();
    }

    // the editor drew in the band table: the running engine glides to the new values
    fn accept_state(&mut self, bytes: &[u8]) -> bool {
        match parse(bytes) {
            Some(s) if self.valid => self.incoming.offer(&s),
            _ => false,
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, p: &EffectParams, bpm: f64) {
        if !self.valid {
            return; // not an EQUO state: pass the signal through
        }
        if let Some(next) = self.incoming.take() {
            self.next = next;
            self.state.table = self.next.table;
            self.state.target = self.next.target;
            self.engine.set_bands(&self.state);
            if self.next.send_track != self.state.send_track {
                self.state.send_track = self.next.send_track;
                self.engine.set_knobs(&self.state);
            }
        }
        if !self.have_params || *p != self.last_params {
            self.last_params = *p;
            self.have_params = true;
            let mut s = self.state.clone();
            apply_params(p, &mut s);
            if s.knob != self.state.knob
                || s.bandwidth != self.state.bandwidth
                || s.oversample != self.state.oversample
                || s.add_mode != self.state.add_mode
                || s.send_only != self.state.send_only
            {
                self.state = s;
                self.engine.set_knobs(&self.state);
            }
        }
        if bpm > 0.0 {
            self.engine.set_samples_per_tick(self.rate * 60.0 / (bpm * 96.0)); // FL's default 96 ticks per beat
        }
        let sl = self.send_left.as_deref_mut();
        let sr = self.send_right.as_deref_mut();
        self.engine.process(left, right, n, sl, sr);
    }

    // the send's destination insert, or None = not routed this block
    fn set_send_output(&mut self, left: Option<&mut [f32]>, right: Option<&mut [f32]>) {
        self.send_left = left.map(|s| s.to_vec());
        self.send_right = right.map(|s| s.to_vec());
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

pub fn make(fl_state: &[u8]) -> Box<dyn Effect> {
    Box::new(EquoEffect::new(fl_state))
}

#[cfg(test)]
mod tests {
    use super::*;

    // Golden vectors from the C++ oracle (`src/core/EquoFx.cpp` linked into a harness).

    pub const PARAMS: [u32; 9] = [0x3f0ccccd, 0x3f640000, 0x3eb6db6e, 0x3f2f0000, 0x3f480000, 0x3e924925, 0x00000000, 0x00000000, 0x00000000, ];
    pub const EQ_B0_L: [u32; 128] = [0x00000000, 0x3499b011, 0x35e580e0, 0xb65c195a, 0xb78bd653, 0x374b7cb8, 0x37b572d2, 0xb72846b0, 0xb86e565a, 0x385bbedd, 0x389f5808, 0xb6c9100d, 0xb8dc65c3, 0x390e301f, 0x393c5438, 0x37c9afd3, 0xb91ac922, 0xb9b5b6f6, 0x38e24666, 0x3925a404, 0xb91c3fad, 0xb9f10cc2, 0x3978a067, 0x39a6ff13, 0xb8fc4380, 0xba11c75e, 0x39e65e56, 0x3a117bb7, 0xb82bdc56, 0xba214f50, 0x3a3dd7fb, 0x3a673fbc, 0x38e14825, 0xba252e10, 0xbab59e49, 0x39d6d641, 0x3a14a968, 0xba062521, 0xbac57c2a, 0x3a4373e0, 0x3a7ce306, 0xb9b7ca8e, 0xbacddb78, 0x3a9d4794, 0x3ac0fd09, 0xb8de5a59, 0xbacacf28, 0x3ae922a2, 0x3b0aa2fd, 0x3983bb03, 0xbabdca30, 0xbb4c6cc4, 0x3a6cd1d1, 0x3aa11021, 0xba8ed43a, 0xbb4ed2c3, 0x3ac98233, 0x3b005834, 0xba383755, 0xbb4b37f6, 0x3b19031d, 0x3b396505, 0xb9535fc0, 0xbb3e2e47, 0x3b583251, 0x3b7e480f, 0x39ef32a6, 0xbb2a6b44, 0xbbb5c152, 0x3ad03188, 0x3b0c4a97, 0xbaf7505c, 0xbbb14f3b, 0x3b2b1318, 0x3b583e52, 0xba9a0644, 0xbba89215, 0x3b7c1ae2, 0x3b979fef, 0xb9aab53c, 0xbb994c17, 0x3bad2850, 0x3bca4f24, 0x3a3c91fd, 0xbb860b0b, 0xbc0e1034, 0x3b216936, 0x3b5867c8, 0xbb3e3d8e, 0xbc07850b, 0x3b81ee90, 0x3ba37580, 0xbae7cc19, 0xbbfc6483, 0x3bbbe8bb, 0x3be0fd86, 0xb9fadc2b, 0xbbe14ce9, 0x3bfd8572, 0x3c137520, 0x3a88d518, 0xbbc1d5ab, 0xbc4c9d0c, 0x3b674a29, 0x3b9a77ce, 0xbb8798c1, 0xbc4054a7, 0x3bb77584, 0x3be60c4b, 0xbb23089f, 0xbc309fc2, 0x3c02f37e, 0x3c1c50d3, 0xba2e3243, 0xbc1b9ab8, 0x3c2e8f76, 0x3c4a77be, 0x3abb8ca6, 0xbc0440bf, 0xbc8b3b6d, 0x3b9d09dc, 0x3bd1268b, 0xbbb705e4, 0xbc817b64, 0x3bf65d20, 0x3c1a0eca, 0xbb5a0830, 0xbc6b7f20, ];
    pub const EQ_B0_R: [u32; 128] = [0x00000000, 0x321b1e21, 0xb40f784a, 0x35b72b33, 0x35d9e34a, 0xb6349eca, 0x3670ff1c, 0x363e191a, 0xb7232f7c, 0x3694fe28, 0x35a194a5, 0xb7c70c38, 0x35b5fc81, 0xb6bf1e3b, 0x37fb24a2, 0x37bf70c3, 0xb7e8b17d, 0x37f32310, 0x379c4db9, 0xb865c702, 0x37b8dbc1, 0x36a98aab, 0xb8c709c1, 0x36adbea2, 0xb7a29559, 0x38c81179, 0x388faeeb, 0xb8a5c756, 0x38a4d43e, 0x384b2b72, 0xb90f0c55, 0x385e78e1, 0x3743c698, 0xb9601cb4, 0x373af97e, 0xb82d01f8, 0x394f94ae, 0x3911bc88, 0xb923fb79, 0x391ff0c7, 0x38c1029d, 0xb985b66d, 0x38cbb39a, 0x37afbe38, 0xb9c72ff5, 0x37a566a2, 0xb894d999, 0x39b10a61, 0x39756cbb, 0xb988554e, 0x39835d4a, 0x391ca00e, 0xb9d738b9, 0x3921fb72, 0x380a4437, 0xba1b98cf, 0x3800e6ea, 0xb8e3f773, 0x3a06e1a5, 0x39b98784, 0xb9cc564c, 0x39c388f4, 0x39675edc, 0xba1e0166, 0x396bef69, 0x3847473d, 0xba601cea, 0x38380756, 0xb9223a4d, 0x3a3eec5b, 0x3a02a23b, 0xba0efdf3, 0x3a08497d, 0x39a0879e, 0xba59ef79, 0x39a216e6, 0x38885c1d, 0xba988671, 0x3878ed02, 0xb95b26b7, 0x3a804baa, 0x3a2edaf8, 0xba3ec93c, 0x3a351202, 0x39d48254, 0xba8fc576, 0x39d52b3e, 0x38b30c72, 0xbac72f5c, 0x38a2a683, 0xb98e0cc0, 0x3aa60b2e, 0x3a61a5ce, 0xba755775, 0x3a684b26, 0x3a07ef63, 0xbab7629d, 0x3a07960e, 0x38e2fee1, 0xbafc1ca5, 0x38ccfad5, 0xb9b2fe1b, 0x3ad096ad, 0x3a8d654e, 0xba996bdd, 0x3a90e978, 0x3a293c84, 0xbae3cf77, 0x3a281d9e, 0x390c9c88, 0xbb1b9bae, 0x38fd2de6, 0xb9dbee67, 0x3b000660, 0x3aad415d, 0xbabb8c40, 0x3ab0e7ef, 0x3a4e418f, 0xbb0a837a, 0x3a4c2726, 0x392a8ea8, 0xbb3c47f0, 0x3918f283, 0xba04a1e0, 0x3b1a28d1, 0x3ad04ade, 0xbae127f1, 0x3ad4089d, ];
    pub const EQ_B1_L: [u32; 128] = [0x3c2e0ebb, 0x3c4dac38, 0xba6497f5, 0xbc48e124, 0x3c5ee6c7, 0x3c80078a, 0x3aea57d1, 0xbc243588, 0xbcab34f9, 0x3bbf0a55, 0x3bfc32c0, 0xbbdae7f9, 0xbc9969e6, 0x3c1080ff, 0x3c332c2b, 0xbb7b7c8b, 0xbc8697cc, 0x3c451ed5, 0x3c68c9eb, 0xba81059f, 0xbc62f48a, 0x3c7b9e47, 0x3c906f2b, 0x3b046f89, 0xbc38d1c5, 0xbcc09da7, 0x3bd6a819, 0x3c0d9dab, 0xbbf5c2ae, 0xbcac19ba, 0x3c21cb1b, 0x3c488843, 0xbb8ce3ca, 0xbc968fdf, 0x3c5c12aa, 0x3c81e640, 0xba909dde, 0xbc7d2653, 0x3c8c1c88, 0x3ca0cb5c, 0x3b136712, 0xbc4d7f46, 0xbcd60f2e, 0x3bee290d, 0x3c1d1a74, 0xbc0851f3, 0xbcbeca75, 0x3c331802, 0x3c5deebf, 0xbb9bebc4, 0xbca68004, 0x3c731a10, 0x3c8f747e, 0xba9f509e, 0xbc8b9e1b, 0x3c9a78b9, 0x3cb13875, 0x3b22e85a, 0xbc620d38, 0xbceb7417, 0x3c02ea9e, 0x3c2cac03, 0xbc15b1db, 0xbcd1766c, 0x3c446a56, 0x3c7359b2, 0xbbaaf266, 0xbcb67319, 0x3c850c40, 0x3c9cfe72, 0xbaae5917, 0xbc98b0b5, 0x3ca8cccc, 0x3cc19ecc, 0x3b323529, 0xbc76aa47, 0xbd00715c, 0x3c0eac9f, 0x3c3c2c89, 0xbc23222c, 0xbce42b84, 0x3c55ac1f, 0x3c845cad, 0xbbba0a60, 0xbcc66a89, 0x3c9088c3, 0x3caa88ff, 0xbabd3a03, 0xbca5c069, 0x3cb725c2, 0x3cd20d91, 0x3b41d56d, 0xbc8598c4, 0xbd0b23c7, 0x3c1a8303, 0x3c4bc520, 0xbc3079f0, 0xbcf6d5b1, 0x3c6703f2, 0x3c8f190c, 0xbbc8f077, 0xbcd6572a, 0x3c9c0fe1, 0x3cb81f6b, 0xbacb61e4, 0xbcb2c665, 0x3cc5881b, 0x3ce286e9, 0x3b51c7bf, 0xbc8fd3ed, 0xbd15d394, 0x3c26608c, 0x3c5b64cb, 0xbc3dcd81, 0xbd04c04b, 0x3c7857f9, 0x3c99d40a, 0xbbd7df78, 0xbce64837, 0x3ca7921c, 0x3cc5b22d, 0xbad9c5d8, 0xbcbfd18b, 0x3cd3e596, 0x3cf2fd6b, 0x3b61a913, 0xbc9a11d5, 0xbd2085ba, ];
    pub const EQ_B1_R: [u32; 128] = [0x3a76d5d2, 0xbb24438b, 0x3a6fe045, 0x39469f26, 0xbb59492f, 0x392ec1dd, 0xba166992, 0x3b2d3f4f, 0x3ae81ab2, 0xbaf8a9f8, 0x3ae84324, 0x3a861ea1, 0xbb323dda, 0x3a822333, 0x3957e2e5, 0xbb6b6340, 0x393d0980, 0xba22ce8b, 0x3b3b5de5, 0x3afaf1f4, 0xbb064b2d, 0x3afad346, 0x3a90d2a0, 0xbb4039d6, 0x3a8c50c9, 0x3968f655, 0xbb7d8218, 0x394af55b, 0xba2f4b0b, 0x3b497742, 0x3b06e0d7, 0xbb10452f, 0x3b06ae9b, 0x3a9b8351, 0xbb4e3795, 0x3a967c04, 0x397a0af9, 0xbb87d0a0, 0x3958dfc9, 0xba3bc494, 0x3b5792c2, 0x3b104cc7, 0xbb1a3aea, 0x3b0ff891, 0x3aa6407c, 0xbb5c2fa5, 0x3aa0b289, 0x3985c099, 0xbb90ddd1, 0x396709fb, 0xba482f54, 0x3b65b234, 0x3b19bd70, 0xbb242cdb, 0x3b1945f6, 0x3ab104f4, 0xbb6a257f, 0x3aaaebd2, 0x398e8549, 0xbb99eb50, 0x397517b4, 0xba54a317, 0x3b73cf98, 0x3b232cf5, 0xbb2e20a4, 0x3b229183, 0x3abbc722, 0xbb781d5e, 0x3ab520b2, 0x39973c6d, 0xbba2fa34, 0x39817967, 0xba612263, 0x3b80f587, 0x3b2c9c26, 0xbb3814c4, 0x3b2bdd5a, 0x3ac68c6d, 0xbb830a0a, 0x3abf585e, 0x39a0058b, 0xbbac0861, 0x39887073, 0xba6d9b71, 0x3b880485, 0x3b360f68, 0xbb420502, 0x3b352d7c, 0x3ad15c48, 0xbb8a031e, 0x3ac998d8, 0x39a8f535, 0xbbb514ca, 0x398f7e24, 0xba7a09b3, 0x3b8f1516, 0x3b3f86d7, 0xbb4bf1b5, 0x3b3e811a, 0x3adc342d, 0xbb90fac1, 0x3ad3de08, 0x39b1f878, 0xbbbe20c1, 0x39968b6d, 0xba833cb1, 0x3b9625a4, 0x3b48ff38, 0xbb55de22, 0x3b47d4f6, 0x3ae70dcd, 0xbb97f276, 0x3ade223d, 0x39bafa30, 0xbbc72d7c, 0x399d871f, 0xba8978f8, 0x3b9d3567, 0x3b52774b, 0xbb5fcb3b, 0x3b512875, 0x3af1e895, 0xbb9eea3a, 0x3ae8661a, 0x39c3ff38, 0xbbd03a89, 0x39a47a46, 0xba8fb6f3, ];
    pub const SEND_L: [u32; 128] = [0x3e253dbe, 0x3e440bfd, 0xbc3b30b6, 0xbe40ed8e, 0x3e4b8586, 0x3e78624c, 0x3d0db698, 0xbe1e7ab8, 0xbea9a390, 0x3dccbe3d, 0x3e07160e, 0xbdd1cbf8, 0xbe9a75e8, 0x3e1dfaa4, 0x3e43dc9f, 0xbd6188ef, 0xbe8907cb, 0x3e129b5e, 0x3e6934ad, 0x3aba2778, 0xbe664cf9, 0x3e43828b, 0x3e9414dc, 0x3d6dc6da, 0xbe392f64, 0xbecd0b0f, 0x3e07b073, 0x3e2fac34, 0xbdeedb75, 0xbeb89522, 0x3e49cc1c, 0x3e775e4a, 0xbd6fed8e, 0xbea1f6f9, 0x3dffdaf5, 0x3e8723a1, 0x3c676f40, 0xbe85e951, 0x3e3b5609, 0x3eabe925, 0x3da6d7b9, 0xbe53e2b1, 0xbef07cec, 0x3e28d0fc, 0x3e582288, 0xbe05eb0c, 0xbed6a87c, 0x3e75a1cc, 0x3e95725c, 0xbd7df3e4, 0xbebadc00, 0x3dda8019, 0x3e99acde, 0x3cdc85bb, 0xbe989693, 0x3e335312, 0x3ec3ca3e, 0x3dd6e5a8, 0xbe6e8a7e, 0xbf09f309, 0x3e4a0758, 0x3e805672, 0xbe145a8c, 0xbef4b7cc, 0x3e90bed6, 0x3eaf3943, 0xbd85ed81, 0xbed3bf2e, 0x3db5197e, 0x3eac2cbe, 0x3d222e79, 0xbeab570d, 0x3e2b28d9, 0x3edb9a8e, 0x3e03621e, 0xbe849f95, 0xbf1ba8ae, 0x3e6b3da3, 0x3e949b59, 0xbe22cefa, 0xbf096667, 0x3ea6a3c4, 0x3ec8f4a4, 0xbd8d13cc, 0xbeecaeb2, 0x3d8f8844, 0x3ebea490, 0x3d55f22b, 0xbebe1976, 0x3e230029, 0x3ef36de1, 0x3e1b5b1e, 0xbe91f388, 0xbf2d5a76, 0x3e864309, 0x3ea8eab4, 0xbe312ba1, 0xbf186a48, 0x3ebc9716, 0x3ee2bf26, 0xbd93fd1f, 0xbf02c7cb, 0x3d545760, 0x3ed12750, 0x3d84fb4b, 0xbed0d718, 0x3e1ad9d6, 0x3f059f78, 0x3e33497d, 0xbe9f4f3a, 0xbf3f10ee, 0x3e96dd0a, 0x3ebd3003, 0xbe3f9a36, 0xbf2771bc, 0x3ed2857e, 0x3efc8757, 0xbd9ae4f2, 0xbf0f36d4, 0x3d09c440, 0x3ee3b022, 0x3d9f17ba, 0xbee38e84, 0x3e12bdc4, 0x3f11899c, 0x3e4b3925, 0xbeacad58, 0xbf50ca46, ];
    pub const SEND_R: [u32; 128] = [0x3d84a46a, 0xbe324f27, 0x3d811f9b, 0x3c8b22da, 0xbe678510, 0x3c013738, 0xbd08f9b0, 0x3e40623e, 0x3de5468a, 0xbe026a25, 0x3dfe108f, 0x3d51cd1f, 0xbe4076c9, 0x3d859c48, 0x3d07a2a4, 0xbe70f61e, 0xbadb0fc0, 0xbcdb534e, 0x3e5576aa, 0x3ddb423b, 0xbe07b047, 0x3e0a2841, 0x3d1a4a17, 0xbe4e8ec4, 0x3d8a1928, 0x3d496729, 0xbe7a7138, 0xbc382962, 0xbca5364c, 0x3e6a8fcd, 0x3dd14205, 0xbe0cfa60, 0x3e154c1d, 0x3cc50052, 0xbe5cc079, 0x3d8e8958, 0x3d85abaa, 0xbe81ede0, 0xbcaa0174, 0xbc5ddc1c, 0x3e7f9fcb, 0x3dc71ccc, 0xbe1252ec, 0x3e207014, 0x3c2bcb00, 0xbe6adbd5, 0x3d9320d2, 0x3da6b902, 0xbe86a296, 0xbcf8128e, 0xbbe33f70, 0x3e8a56a0, 0x3dbcf991, 0xbe17a844, 0x3e2b9773, 0xbb491980, 0xbe78f62e, 0x3d97b988, 0x3dc7c909, 0xbe8b55ed, 0xbd23028f, 0xb9a50500, 0x3e94de48, 0x3db2d304, 0xbe1d03bf, 0x3e36b446, 0xbc8899f8, 0xbe838fbb, 0x3d9c36ec, 0x3de8c4ce, 0xbe900bca, 0xbd49f97a, 0x3bcf53f0, 0x3e9f6a93, 0x3da8c244, 0xbe2254ee, 0x3e41d8cf, 0xbcf7f340, 0xbe8aa4e7, 0x3da0a8d6, 0x3e04d6b0, 0xbe94c7ab, 0xbd71233c, 0x3c53c38c, 0x3ea9f286, 0x3d9ea858, 0xbe27a5e8, 0x3e4d0282, 0xbd337f9a, 0xbe91b379, 0x3da539bc, 0x3e155b4c, 0xbe997bb4, 0xbd8c0af8, 0x3ca04478, 0x3eb47df7, 0x3d94942c, 0xbe2cf806, 0x3e582763, 0xbd6b24fe, 0xbe98c705, 0x3da9b477, 0x3e25d4b6, 0xbe9e34e1, 0xbd9f95da, 0x3cd67320, 0x3ebf076c, 0x3d8a7da4, 0xbe324894, 0x3e63501d, 0xbd91598f, 0xbe9fd6f2, 0x3dae3ee8, 0x3e365609, 0xbea2ea74, 0xbdb3147f, 0x3d0662a8, 0x3ec99224, 0x3d8067ae, 0xbe379b3b, 0x3e6e74a8, 0xbdad2d00, 0xbea6ead6, 0x3db2b72a, 0x3e46cd75, 0xbea7a51e, 0xbdc6a734, 0x3d216622, ];
    pub const EQ_OS_L: [u32; 128] = [0x80000000, 0xb147b9f4, 0xb3d52909, 0xb538d440, 0xb52b18fc, 0x3639e104, 0xb5aebc6c, 0xb73ef05a, 0x3681cf5d, 0x3764d67b, 0xb6507ccb, 0xb7be65a3, 0x37225450, 0x382f4c28, 0xb698aba7, 0xb803099c, 0x37bc30e2, 0x38b9e701, 0xb6350b8f, 0xb887b996, 0xb8a67402, 0xb6e3d723, 0x38807986, 0x3685f88b, 0xb9540d92, 0x38bf4320, 0x38b04633, 0x37a4c306, 0xb957043c, 0x38c763ba, 0x3961d3e2, 0xb6dfaf41, 0xb92d912a, 0x38dcbed3, 0x39c43b34, 0xb797a025, 0xb973cddc, 0xb99979f2, 0xb6e2315b, 0x393ca8ab, 0x3820d451, 0xba2736ae, 0x399adc24, 0x395976bc, 0x38a9b5a8, 0xba14cb31, 0x398af657, 0x3a08a459, 0xb6231e30, 0xb9d5d134, 0x39854d6b, 0x3a5ec0cf, 0xb81dbec9, 0xba069ccd, 0xba251259, 0xb773e769, 0x39c3da79, 0x38b46acd, 0xbaaa887b, 0x3a1d3410, 0x39d17e2a, 0x392c09ef, 0xba8f7b8f, 0x3a041ef0, 0x3a7fbf77, 0xb70316e4, 0xba429f2d, 0x39ed8525, 0x3ac8c34a, 0xb8a2ffab, 0xba698205, 0xba911854, 0xb75ec37f, 0x3a23bcf2, 0x392acbf3, 0xbb10cf88, 0x3a85b82c, 0x3a28e601, 0x3995cc5c, 0xbaec1b15, 0x3a591767, 0x3acd01ee, 0xb7012b9b, 0xba9b17f7, 0x3a3b76ec, 0x3b1db501, 0xb904ae1b, 0xbab488f4, 0xbae09ca9, 0xb774c297, 0x3a775e34, 0x3987baa9, 0xbb5bc925, 0x3acae33a, 0x3a791a9a, 0x39e5538e, 0xbb2fa5c0, 0x3aa12d62, 0x3b164b5b, 0xb71210a9, 0xbae1f8ab, 0x3a87b1d8, 0x3b6411c7, 0xb94554b4, 0xbb00f432, 0xbb20c819, 0xb7675b20, 0x3aadee48, 0x39c5e6a9, 0xbb9b3905, 0x3b0f3394, 0x3aac27e0, 0x3a22aaee, 0xbb74c775, 0x3ae0141f, 0x3b4f15ba, 0xb726ac1b, 0xbb1b2581, 0x3ab96c9e, 0x3b9badb9, 0xb988d3a7, 0xbb2e7ada, 0xbb59d2fb, 0xb732039e, 0x3ae8f7db, 0x3a0832c5, 0xbbd04d21, 0x3b4034d3, ];
    pub const EQ_OS_R: [u32; 128] = [0x80000000, 0xb00e3196, 0xb29b82c7, 0xb411e510, 0xb46e9e94, 0x34a3e3b7, 0x3535a705, 0x35569e8a, 0x3486db07, 0xb5c8a946, 0x366983e0, 0xb6138118, 0xb69a1c92, 0x36d59166, 0xb712aeb6, 0xb6c1ab1d, 0x36f0fe74, 0x3690236e, 0x36c71f97, 0x367f2775, 0xb74b9964, 0x37b06329, 0xb7557dfe, 0xb7880513, 0x37bbb502, 0xb7f02533, 0xb7a15a83, 0x37be8a41, 0x3737dc57, 0x3786f5f6, 0x372d3cb3, 0xb8039478, 0x38588368, 0xb7fc953a, 0xb8182abc, 0x384ebc4c, 0xb87f4254, 0xb827bf3a, 0x3842eef7, 0x37aee214, 0x3803df98, 0x37a4ee06, 0xb876cf17, 0x38c6b967, 0xb8621118, 0xb88994de, 0x38b887ab, 0xb8df48f4, 0xb88bbaf5, 0x38a1bfb1, 0x381523fa, 0x38527fd1, 0x380cf2fb, 0xb8caa081, 0x391ff151, 0xb8b4d7a8, 0xb8d5ab55, 0x390ed29f, 0xb92b1660, 0xb8d4ed0d, 0x38f54e86, 0x385d458d, 0x389c9be5, 0x38518655, 0xb9154e39, 0x3969a347, 0xb903092e, 0xb91a5dd6, 0x394d6533, 0xb974426d, 0xb915ddcd, 0x392c1dba, 0x389b6644, 0x38d8876c, 0x38936701, 0xb94f3024, 0x39a10278, 0xb933a800, 0xb951ed56, 0x398b6b8b, 0xb9a4efb2, 0xb949258d, 0x39665139, 0x38cebec9, 0x390f51a7, 0x38c451a5, 0xb989296e, 0x39d41217, 0xb96bb649, 0xb98923d7, 0x39b5e0e0, 0xb9d63ad1, 0xb981d20e, 0x39947759, 0x390505db, 0x393743d0, 0x38fcc19f, 0xb9af73df, 0x3a071e42, 0xb995bc9c, 0xb9ad940d, 0x39e5e257, 0xba06fbda, 0xb9a2e64f, 0x39b9f77f, 0x39263488, 0x39640ebc, 0x391e005f, 0xb9da745d, 0x3a27b3ac, 0xb9b96697, 0xb9d64c95, 0x3a0dc82b, 0xba260d34, 0xb9c7a60e, 0x39e3be1a, 0x394b3f3a, 0x398aeda7, 0x39414aac, 0xba050fba, 0x3a4bd2bc, 0xb9e0db78, 0xba01a5bf, 0x3a2b6d0a, 0xba48580c, 0xb9f02d29, 0x3a08da0b, 0x3973e42d, ];

    fn bits(v: &[f32]) -> Vec<u32> {
        v.iter().map(|x| x.to_bits()).collect()
    }
    fn ramp(n: usize, off: usize) -> (Vec<f32>, Vec<f32>) {
        let mut l = vec![0.0f32; n];
        let mut r = vec![0.0f32; n];
        for i in 0..n {
            let t = off + i;
            l[i] = (((t * 13 % 17) as i32) - 8) as f32 / 9.0;
            r[i] = (((t * 7 % 11) as i32) - 5) as f32 / 7.0;
        }
        (l, r)
    }

    fn test_state() -> State {
        let mut s = State::default();
        s.knob = [1200, 100, 2500, 700, 200];
        s.bandwidth = 200;
        s.oversample = 0;
        s.send_track = 2;
        s.send_only = false;
        s.add_mode = false;
        for b in 0..NUM_BANDS {
            s.table[0][b][0] = 0.3 + 0.01 * b as f32;
            s.table[0][b][1] = 0.5;
            s.table[0][b][2] = 0.1;
            s.table[1][b] = [1.4, 1.5, 0.4];
            s.table[8][b] = [1.2, 1.0, 0.8];
        }
        s.target[3][0] = Target { value: 1.5, mode: 2 };
        s.target[4][1] = Target { value: 0.2, mode: 2 };
        s.target[5][2] = Target { value: 1.8, mode: 2 };
        s.target[6][0] = Target { value: 1.0, mode: 1 };
        s
    }

    fn serialize(s: &State) -> Vec<u8> {
        let mut bytes = vec![0u8; 4 + NUM_BANDS * NUM_TARGETS * 8 + 0xD14 + 0x14 + 0x17];
        bytes[0..4].copy_from_slice(&4i32.to_le_bytes());
        let mut o = 4;
        for b in 0..NUM_BANDS {
            for t in 0..NUM_TARGETS {
                bytes[o..o + 4].copy_from_slice(&s.target[b][t].value.to_le_bytes());
                bytes[o + 4..o + 8].copy_from_slice(&s.target[b][t].mode.to_le_bytes());
                o += 8;
            }
        }
        for bank in 0..NUM_BANKS {
            for b in 0..NUM_BANDS {
                for t in 0..NUM_TARGETS {
                    bytes[o..o + 4].copy_from_slice(&s.table[bank][b][t].to_le_bytes());
                    o += 4;
                }
            }
        }
        for k in 0..5 {
            bytes[o..o + 4].copy_from_slice(&s.knob[k].to_le_bytes());
            o += 4;
        }
        bytes[o..o + 4].copy_from_slice(&s.oversample.to_le_bytes());
        bytes[o + 4..o + 8].copy_from_slice(&s.bandwidth.to_le_bytes());
        bytes[o + 8..o + 12].copy_from_slice(&s.send_track.to_le_bytes());
        bytes[o + 20] = s.send_only as u8;
        bytes[o + 21] = s.add_mode as u8;
        bytes
    }

    #[test]
    fn state_round_trip_and_send_insert() {
        let s = test_state();
        let mut bytes = serialize(&s);
        let back = parse(&bytes).unwrap();
        assert_eq!(back.version, 4);
        assert_eq!(back.knob, [1200, 100, 2500, 700, 200]);
        assert_eq!(back.bandwidth, 200);
        assert_eq!(back.send_track, 2);
        assert_eq!(back.cell(0, 5, 0).to_bits(), 0x3eb33334);
        assert_eq!(send_insert(&bytes), 3);
        assert!(set_send_insert(&mut bytes, 7));
        assert_eq!(send_insert(&bytes), 7);
        assert!(parse(&[0u8; 8]).is_none());
        let mut bad = serialize(&s);
        bad[0..4].copy_from_slice(&2i32.to_le_bytes());
        assert!(parse(&bad).is_none());
    }

    #[test]
    fn params_and_texts_match_the_cpp() {
        let s = test_state();
        let back = parse(&serialize(&s)).unwrap();
        let mut p: EffectParams = [0.0; lynx_dsp::effects::MAX_EFFECT_PARAMS];
        to_params(&back, &mut p);
        assert_eq!(bits(&p[..9]), PARAMS);
        let mut s2 = back.clone();
        apply_params(&p, &mut s2);
        assert_eq!(s2.knob, [1200, 100, 2500, 700, 200]);
        assert_eq!(s2.bandwidth, 200);
        assert_eq!(s2.oversample, 0);
        assert_eq!(s2.add_mode, false);
        assert_eq!(s2.send_only, false);
        assert_eq!(param_text(0, 0.5), "+0.00 bands");
        assert_eq!(param_text(1, 0.5), "0%");
        assert_eq!(param_text(2, 0.5), "bank 4.50");
        assert_eq!(param_text(3, 0.5), "50%");
        assert_eq!(param_text(4, 0.5), "+0.0 dB");
        assert_eq!(param_text(5, 0.5), "290%");
    }

    #[test]
    fn engine_matches_the_cpp() {
        let s = test_state();
        let mut e = Engine::new();
        e.prepare(44100.0, false);
        e.set(&s);
        for blk in 0..2 {
            let (mut l, mut r) = ramp(128, blk * 128);
            e.process(&mut l, &mut r, 128, None, None);
            let (gl, gr) = if blk == 0 { (&EQ_B0_L[..], &EQ_B0_R[..]) } else { (&EQ_B1_L[..], &EQ_B1_R[..]) };
            assert_eq!(bits(&l), gl.to_vec(), "block {blk} L");
            assert_eq!(bits(&r), gr.to_vec(), "block {blk} R");
        }
        assert_eq!(e.band_value(3, 0).to_bits(), 0x400646e1);
        assert_eq!(e.band_value(3, 1).to_bits(), 0xbf480000);
        assert_eq!(e.band_value(3, 2).to_bits(), 0x3dc3de48);
    }

    #[test]
    fn send_and_smoother_match_the_cpp() {
        let s = test_state();
        let mut e = Engine::new();
        e.prepare(44100.0, false);
        e.set(&s);
        e.set_samples_per_tick(44100.0 * 60.0 / (120.0 * 96.0));
        let mut sl = vec![0.0f32; 128];
        let mut sr = vec![0.0f32; 128];
        for blk in 0..2 {
            let (mut l, mut r) = ramp(128, blk * 128);
            e.process(&mut l, &mut r, 128, Some(&mut sl), Some(&mut sr));
        }
        assert_eq!(bits(&sl), SEND_L);
        assert_eq!(bits(&sr), SEND_R);
        assert_eq!(e.band_value(3, 0).to_bits(), 0x3f81c789);
        assert_eq!(e.band_value(3, 1).to_bits(), 0xbc220ccd);
    }

    #[test]
    fn oversampled_engine_matches_the_cpp() {
        let mut s = test_state();
        s.oversample = 1;
        let mut e = Engine::new();
        e.prepare(44100.0, false);
        e.set(&s);
        let (mut l, mut r) = ramp(128, 0);
        e.process(&mut l, &mut r, 128, None, None);
        assert_eq!(bits(&l), EQ_OS_L);
        assert_eq!(bits(&r), EQ_OS_R);
    }
}

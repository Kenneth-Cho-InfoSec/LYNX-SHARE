//! Port of `src/core/FruityBasicFx.{h,cpp}`: Fruity PanOMatic, Fruity Balance, Fruity Blood Overdrive and
//! Fruity Send as LYNX mixer effects.
//!
//! Every parameter is FL's control over its range (value = (raw − min) / (max − min)). Arithmetic
//! follows the plugins operation by operation (float / double steps in their order, one rounding
//! each, no contraction).
//!
//! Not ported here: the `Song`-dependent helpers (`sendToTargetOf`, `saveSendSpanOf` over the song)
//! and the `SendEffect` wrapper, whose C++ holds raw send-buffer pointers between virtual calls;
//! `SendEngine` is ported with the send buffers as explicit arguments.

use std::sync::OnceLock;

use lynx_dsp::effects::{Effect, EffectParams};

const K_PI: f64 = 3.141592653589793;
const ENGINE_BLOCK: usize = 512;

/// `maxMixerTracks` (Song.h): 0 = Master, 1..500 inserts
pub const MAX_MIXER_TRACKS: i32 = 501;
/// Files saved before round 166d used 0..127 for "Send to"
pub const LEGACY_SEND_SPAN: i32 = 127;

pub const PAN_O_MATIC_PARAMS: usize = 6;
pub const BALANCE_PARAMS: usize = 2;
pub const BLOOD_OVERDRIVE_PARAMS: usize = 6;
pub const SEND_PARAMS: usize = 4;

fn i32_at(d: &[u8], o: usize) -> i32 {
    i32::from_le_bytes(d[o..o + 4].try_into().unwrap())
}

fn bits_of(f: f32) -> u32 {
    f.to_bits()
}

fn from_bits(b: u32) -> f32 {
    f32::from_bits(b)
}

fn raw_from(v: f32, lo: i32, hi: i32) -> i32 {
    lo + (v.clamp(0.0, 1.0) as f64 * (hi - lo) as f64).round() as i32
}

fn norm(raw: i32, lo: i32, hi: i32) -> f32 {
    ((raw - lo) as f64 / (hi - lo) as f64).clamp(0.0, 1.0) as f32
}

/// FL's level law L11 with a float ln 11 and a float 0.1 (volume 0…320, 256 = 1 exactly)
fn volume_gain(raw: i32) -> f32 {
    let f = raw as f32 * 0.00390625;
    if f == 1.0 {
        return f;
    }
    ((((f * 2.39789534) as f64).exp() - 1.0) * 0.1) as f32
}

/// The host's gain-ramp step: 0.001 per sample at 44.1 kHz, scaled by 44100/fs
fn ramp_step(rate: i32) -> f32 {
    (44100.0 / rate as f64 * 0.001) as f32
}

/// One gain's per-call ramp: start, per-sample delta
fn ramp(cur: &mut f32, target: f32, n: i32, max_step: f32) -> (f32, f32) {
    let start = *cur;
    let mut d = target - start;
    if bits_of(d) == 0 {
        return (start, 0.0);
    }
    *cur = target;
    d /= n as f32;
    if d.abs() > max_step {
        d = from_bits((bits_of(d) & 0x8000_0000) | bits_of(max_step));
        *cur = start + d * n as f32;
        if (bits_of(*cur) & 0x7fff_ffff) < 0x3380_0000 {
            // below 2^-24: lands on 0
            *cur = 0.0;
            d = -start / n as f32;
        }
    }
    (start, d)
}

/// The stereo gain-matrix kernel: outL = L·g0 + R·g2, outR = R·g1 + L·g3, gains stepping per frame
fn matrix(left: &mut [f32], right: &mut [f32], n: usize, g0: &[f32; 4], d: &[f32; 4]) {
    let mut g = *g0;
    if (bits_of(d[0]) | bits_of(d[1]) | bits_of(d[2]) | bits_of(d[3])) != 0 {
        for i in 0..n {
            let l = left[i];
            let r = right[i];
            left[i] = l * g[0] + r * g[2];
            right[i] = r * g[1] + l * g[3];
            for k in 0..4 {
                g[k] += d[k];
            }
        }
        return;
    }
    if (bits_of(g[2]) | bits_of(g[3])) != 0 {
        for i in 0..n {
            let l = left[i];
            let r = right[i];
            left[i] = l * g[0] + r * g[2];
            right[i] = r * g[1] + l * g[3];
        }
        return;
    }
    if bits_of(g[0]) == 0x3f80_0000 && bits_of(g[1]) == 0x3f80_0000 {
        return; // in place with unit gains: untouched
    }
    for i in 0..n {
        left[i] *= g[0];
        right[i] *= g[1];
    }
}

/// FL's host LFO tables (WaveTables[0…2] of the plugin host, 16384 points each)
struct HostTables {
    t: [[f32; 16384]; 3],
}

fn host_tables() -> &'static HostTables {
    static TABLES: OnceLock<HostTables> = OnceLock::new();
    TABLES.get_or_init(|| {
        let mut t = [[0.0f32; 16384]; 3];
        for i in 0..16384 {
            t[0][i] = ((2 * i) as f64 * K_PI / 16384.0).sin() as f32;
        }
        for i in 0..0x2000 {
            t[1][(i + 0x3000) & 0x3fff] = ((i * 4) as f64 / 16384.0 + -1.0) as f32;
        }
        for i in 0x2000..0x4000 {
            t[1][(i + 0x3000) & 0x3fff] = (1.0 - ((i - 0x2000) * 4) as f64 / 16384.0) as f32;
        }
        for i in 0..16384 {
            t[2][i] = if i < 0x2000 { 1.0 } else { -1.0 };
        }
        HostTables { t }
    })
}

/// Blood Overdrive's shaper: 65536 points, a half sine from −1 to 1
struct OverdriveTable {
    t: [f32; 65536],
}

fn overdrive_table() -> &'static OverdriveTable {
    static TABLE: OnceLock<OverdriveTable> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut t = [0.0f32; 65536];
        for k in 0..0x8000 {
            let s = (k as f64 * K_PI / 65536.0).sin() as f32;
            t[0x8000 + k] = s;
            t[0x7fff - k] = from_bits(bits_of(s) ^ 0x8000_0000);
        }
        OverdriveTable { t }
    })
}

// -------------------------------------------------------------------------------------------------- state parsing

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PanOMaticState {
    pub pan: i32,
    pub vol: i32,
    pub shape: i32,
    pub target: i32,
    pub amount: i32,
    pub speed: i32,
}

impl Default for PanOMaticState {
    fn default() -> Self {
        Self { pan: 128, vol: 256, shape: 0, target: 0, amount: 64, speed: 27500 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BalanceState {
    pub pan: i32,
    pub vol: i32,
}

impl Default for BalanceState {
    fn default() -> Self {
        Self { pan: 0, vol: 256 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BloodOverdriveState {
    pub raw: [i32; 6],
}

impl Default for BloodOverdriveState {
    fn default() -> Self {
        Self { raw: [0, 5000, 0, 0, 0, 10000] }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SendState {
    pub pan: i32,
    pub vol: i32,
    pub dry: i32,
    pub track: i32,
}

impl Default for SendState {
    fn default() -> Self {
        Self { pan: 0, vol: 256, dry: 256, track: 0 }
    }
}

pub fn parse_pan_o_matic(d: &[u8]) -> Option<PanOMaticState> {
    if d.len() < 24 {
        return None;
    }
    Some(PanOMaticState { pan: i32_at(d, 0), vol: i32_at(d, 4), shape: i32_at(d, 8), target: i32_at(d, 12), amount: i32_at(d, 16), speed: i32_at(d, 20) })
}

pub fn parse_balance(d: &[u8]) -> Option<BalanceState> {
    if d.len() < 8 {
        return None;
    }
    Some(BalanceState { pan: i32_at(d, 0), vol: i32_at(d, 4) })
}

pub fn parse_send(d: &[u8]) -> Option<SendState> {
    // pan, volume, dry (the plugin's three controls) and the insert it sends to
    if d.len() < 16 {
        return None;
    }
    Some(SendState { pan: i32_at(d, 0), vol: i32_at(d, 4), dry: i32_at(d, 8), track: i32_at(d, 12) })
}

pub fn parse_blood_overdrive(d: &[u8]) -> Option<BloodOverdriveState> {
    // i32 version (the plugin reads versions < 4; 3 today), 6 × i32 controls, then an editor-only i32
    if d.len() < 28 || i32_at(d, 0) >= 4 {
        return None;
    }
    let mut s = BloodOverdriveState::default();
    for i in 0..6 {
        s.raw[i] = i32_at(d, 4 + 4 * i);
    }
    Some(s)
}

const POM_LO: [i32; PAN_O_MATIC_PARAMS] = [0, 0, 0, 0, 0, 0];
const POM_HI: [i32; PAN_O_MATIC_PARAMS] = [256, 320, 2, 2, 128, 55000];
const OD_HI: [i32; BLOOD_OVERDRIVE_PARAMS] = [10000, 10000, 10000, 1, 10000, 10000];

pub fn pan_o_matic_to_params(s: &PanOMaticState, p: &mut [f32]) {
    let v = [s.pan, s.vol, s.shape, s.target, s.amount, s.speed];
    for i in 0..6 {
        p[i] = norm(v[i], POM_LO[i], POM_HI[i]);
    }
}

pub fn pan_o_matic_from_params(p: &[f32]) -> PanOMaticState {
    let mut v = [0i32; 6];
    for i in 0..6 {
        v[i] = raw_from(p[i], POM_LO[i], POM_HI[i]);
    }
    PanOMaticState { pan: v[0], vol: v[1], shape: v[2], target: v[3], amount: v[4], speed: v[5] }
}

pub fn balance_to_params(s: &BalanceState, p: &mut [f32]) {
    p[0] = norm(s.pan, -128, 128);
    p[1] = norm(s.vol, 0, 320);
}

pub fn balance_from_params(p: &[f32]) -> BalanceState {
    BalanceState { pan: raw_from(p[0], -128, 128), vol: raw_from(p[1], 0, 320) }
}

pub fn send_track_value(track: i32) -> f32 {
    norm(track.clamp(0, MAX_MIXER_TRACKS - 1), 0, MAX_MIXER_TRACKS - 1)
}

pub fn send_track(value: f32) -> i32 {
    raw_from(value, 0, MAX_MIXER_TRACKS - 1)
}

pub fn rescale_send_track_value(value: f32, saved_span: i32) -> f32 {
    if saved_span <= 0 || saved_span == MAX_MIXER_TRACKS - 1 {
        return value;
    }
    send_track_value(raw_from(value, 0, saved_span))
}

pub fn send_track_value_in_span(value: f32, span: i32) -> f32 {
    if span <= 0 || span == MAX_MIXER_TRACKS - 1 {
        return value;
    }
    norm(send_track(value).clamp(0, span), 0, span)
}

/// The span a file stores "Send to" values in: the legacy 0..127 when every one targets an insert ≤ 127.
pub fn save_send_span(values: &[f32]) -> i32 {
    for v in values {
        if send_track(*v) > LEGACY_SEND_SPAN {
            return MAX_MIXER_TRACKS - 1;
        }
    }
    LEGACY_SEND_SPAN
}

pub fn send_to_params(s: &SendState, p: &mut [f32]) {
    p[0] = norm(s.pan, -128, 128);
    p[1] = norm(s.vol, 0, 320);
    p[2] = norm(s.dry, 0, 256);
    p[3] = send_track_value(s.track);
}

pub fn send_from_params(p: &[f32]) -> SendState {
    SendState { pan: raw_from(p[0], -128, 128), vol: raw_from(p[1], 0, 320), dry: raw_from(p[2], 0, 256), track: send_track(p[3]) }
}

pub fn blood_overdrive_to_params(s: &BloodOverdriveState, p: &mut [f32]) {
    for i in 0..6 {
        p[i] = norm(s.raw[i], 0, OD_HI[i]);
    }
}

pub fn blood_overdrive_from_params(p: &[f32]) -> BloodOverdriveState {
    let mut s = BloodOverdriveState::default();
    for i in 0..6 {
        s.raw[i] = raw_from(p[i], 0, OD_HI[i]);
    }
    s
}

// ---------------------------------------------------------------------------------------------------- param texts

fn db_text(g: f32) -> String {
    if g <= 0.0 {
        return "-inf dB".to_string();
    }
    format!("{:+.1} dB", 20.0 * (g as f64).log10())
}

fn pan_text(v: i32, centre: i32, half: i32) -> String {
    if v == centre {
        return "Centre".to_string();
    }
    format!("{}% {}", ((v - centre).abs() as f64 * 100.0 / half as f64).round() as i32, if v < centre { "L" } else { "R" })
}

/// the LFO period at 44.1 kHz (samples → seconds)
fn lfo_period_seconds(speed: i32) -> f64 {
    let s = 65536 - speed;
    let x = ((s as f64 / 65536.0) as f32 as f64) * 50001.0f64.ln();
    let per = (((x.exp() - 1.0) as f32) * s as f32) * (2048.0 / 44100.0) as f32;
    (per as f64).round_ties_even() / 44100.0
}

pub fn pan_o_matic_param_text(param: i32, v01: f32) -> String {
    if !(0..PAN_O_MATIC_PARAMS as i32).contains(&param) {
        return String::new();
    }
    let v = raw_from(v01, POM_LO[param as usize], POM_HI[param as usize]);
    match param {
        0 => pan_text(v, 128, 128),
        1 => db_text(volume_gain(v)),
        2 => if v == 0 { "Sine" } else if v == 1 { "Triangle" } else { "Square" }.to_string(),
        3 => if v == 0 { "Off" } else if v == 1 { "Pan" } else { "Volume" }.to_string(),
        4 => format!("{}%", (v as f64 * 100.0 / 128.0).round() as i32),
        _ => format!("{:.2} s", lfo_period_seconds(v)),
    }
}

pub fn balance_param_text(param: i32, v01: f32) -> String {
    if param == 0 {
        return pan_text(raw_from(v01, -128, 128), 0, 128);
    }
    db_text(volume_gain(raw_from(v01, 0, 320)))
}

pub fn send_param_text(param: i32, v01: f32) -> String {
    match param {
        0 => pan_text(raw_from(v01, -128, 128), 0, 128),
        1 => db_text(volume_gain(raw_from(v01, 0, 320))),
        2 => format!("{:.0}%", raw_from(v01, 0, 256) as f64 * 100.0 / 256.0),
        3 => {
            if send_track(v01) <= 0 {
                "None".to_string()
            } else {
                format!("Insert {}", send_track(v01))
            }
        }
        _ => String::new(),
    }
}

pub fn blood_overdrive_param_text(param: i32, v01: f32) -> String {
    if param == 3 {
        return if v01 >= 0.5 { "On" } else { "Off" }.to_string();
    }
    format!("{:.0}%", (v01 as f64).clamp(0.0, 1.0) * 100.0)
}

// ------------------------------------------------------------------------------------------------------- PanOMatic

pub struct PanOMaticEngine {
    raw: PanOMaticState,
    known: bool,
    pan: f32,
    vol: f32,
    amount: f32,
    step: f32,
    table: Option<&'static [f32; 16384]>,
    phase: u32,
    inc: u32,
    rate: i32,
    dirty: bool,
    cur: [f32; 4],
    target: [f32; 4],
}

impl Default for PanOMaticEngine {
    fn default() -> Self {
        Self {
            raw: PanOMaticState::default(),
            known: false,
            pan: 0.0,
            vol: 1.0,
            amount: 0.25,
            step: 0.001,
            table: None,
            phase: 0,
            inc: 0,
            rate: 44100,
            dirty: true,
            cur: [0.0; 4],
            target: [0.0; 4],
        }
    }
}

impl PanOMaticEngine {
    pub fn new() -> Self {
        Self::default()
    }

    /// FL's sample-rate notification
    pub fn prepare(&mut self, sample_rate: i32) {
        self.rate = sample_rate.max(1);
        self.step = ramp_step(self.rate);
        if self.known {
            let s = self.raw;
            self.known = false;
            self.set(s); // the rate notification recomputes the LFO increment
        }
    }

    /// FL's ProcessParam for every control that changed
    pub fn set(&mut self, input: PanOMaticState) {
        let mut s = input;
        s.pan = s.pan.clamp(0, 256);
        s.vol = s.vol.clamp(0, 320);
        s.shape = s.shape.clamp(0, 2);
        s.target = s.target.clamp(0, 2);
        s.amount = s.amount.clamp(0, 128);
        s.speed = s.speed.clamp(0, 55000);
        let all = !self.known;
        if all || s.pan != self.raw.pan {
            self.pan = (s.pan - 128) as f32 * 0.0078125;
        }
        if all || s.vol != self.raw.vol {
            self.vol = volume_gain(s.vol);
        }
        if all || s.shape != self.raw.shape {
            self.table = Some(&host_tables().t[s.shape as usize]);
        }
        if all || s.target != self.raw.target || s.amount != self.raw.amount {
            self.amount = s.amount as f32 * if s.target == 1 { 0.0078125 } else { 0.00390625 };
        }
        if all || s.speed != self.raw.speed {
            // LFO period in samples: (50001^(s/65536) − 1)·s·(2048/fs), s = 65536 − speed
            let sp = 65536 - s.speed;
            let x = ((sp as f64 / 65536.0) as f32 as f64) * 50001.0f64.ln();
            let per = (((x.exp() - 1.0) as f32) * sp as f32) * (2048.0 / self.rate as f64) as f32;
            let samples = (per as f64).round_ties_even().max(2.0) as u32;
            self.inc = ((1u64 << 32) / samples as u64) as u32;
        }
        if all
            || s.pan != self.raw.pan
            || s.vol != self.raw.vol
            || s.shape != self.raw.shape
            || s.target != self.raw.target
            || s.amount != self.raw.amount
            || s.speed != self.raw.speed
        {
            self.dirty = true;
        }
        self.raw = s;
        self.known = true;
    }

    fn gains(&mut self, p: f32, v: f32) {
        if p >= 0.0 {
            let a = 1.0 - p;
            self.target[3] = ((1.0 - a) * 0.5) * v;
            self.target[0] = a * v;
            self.target[1] = v - self.target[3];
            self.target[2] = 0.0;
        } else {
            let b = 1.0 + p;
            self.target[2] = ((1.0 - b) * 0.5) * v;
            self.target[1] = b * v;
            self.target[0] = v - self.target[2];
            self.target[3] = 0.0;
        }
        self.dirty = false;
    }

    /// FL's flush: gains snap to their targets, LFO phase 0
    pub fn flush(&mut self) {
        self.cur = self.target;
        self.phase = 0;
    }

    /// LYNX's start: one silent frame, then a flush
    pub fn prime(&mut self) {
        let mut l = [0.0f32];
        let mut r = [0.0f32];
        self.process(&mut l, &mut r, 1);
        self.flush();
    }

    /// one FL render call (any n; no splitting here)
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize) {
        if n == 0 {
            return;
        }
        if self.raw.target > 0 && self.table.is_some() {
            self.phase = self.phase.wrapping_add((self.inc as u64 * n as u64) as u32);
            let table = self.table.unwrap();
            let l = table[(self.phase >> 18) as usize] * self.amount;
            if self.raw.target == 1 {
                let mut p = l + self.pan;
                if !(-1.0 <= p) {
                    p = -1.0;
                } else if p > 1.0 {
                    p = 1.0;
                }
                let v = self.vol;
                self.gains(p, v);
            } else {
                let mut v = l + self.vol;
                if !(0.0 <= v) {
                    v = 0.0;
                }
                let p = self.pan;
                self.gains(p, v);
            }
        } else if self.dirty {
            let (p, v) = (self.pan, self.vol);
            self.gains(p, v);
        }

        let mut start = [0.0f32; 4];
        let mut delta = [0.0f32; 4];
        for k in 0..4 {
            let (s, d) = ramp(&mut self.cur[k], self.target[k], n as i32, self.step);
            start[k] = s;
            delta[k] = d;
        }
        matrix(left, right, n, &start, &delta);
    }
}

// ------------------------------------------------------------------------------------------------------- Balance

pub struct BalanceEngine {
    raw: BalanceState,
    known: bool,
    step: f32,
    target: [f64; 4],
    cur: [f32; 4],
}

impl Default for BalanceEngine {
    fn default() -> Self {
        Self { raw: BalanceState::default(), known: false, step: 0.01, target: [0.0; 4], cur: [0.0; 4] }
    }
}

impl BalanceEngine {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn prepare(&mut self, sample_rate: i32) {
        self.step = ramp_step(sample_rate.max(1)) * 10.0;
    }

    pub fn set(&mut self, input: BalanceState) {
        let s = BalanceState { pan: input.pan.clamp(-128, 128), vol: input.vol.clamp(0, 320) };
        if self.known && s.pan == self.raw.pan && s.vol == self.raw.vol {
            return;
        }
        self.raw = s;
        self.known = true;
        let a = ((s.pan + 128) as f32 * 0.00390625) as f64;
        let b = (s.pan as f32 * 0.0078125) as f64;
        let c190 = 1.0 / (0.78539816339744828f64.cos() * 10.0);
        let k = (1.0 - ((a - 0.5).abs() * K_PI).sin() * 0.5) * c190;
        let r = s.vol as f64 / 320.0;
        let x = (r * 1.25) as f32;
        let gg = ((x as f64 * 11.0f64.ln()).exp() - 1.0) as f32;
        let g = gg as f64 * k;
        let angle = (b + 1.0) * 0.78539816339744828;
        let sn = angle.sin();
        let cs = angle.cos();
        self.target = [g * cs, g * sn, 0.0, 0.0];
        if a >= 0.5 {
            self.target[3] = self.target[1] - self.target[0];
        } else {
            self.target[2] = self.target[0] - self.target[1];
        }
    }

    pub fn flush(&mut self) {
        for k in 0..4 {
            self.cur[k] = self.target[k] as f32;
        }
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize) {
        if n == 0 {
            return;
        }
        let mut start = [0.0f32; 4];
        let mut delta = [0.0f32; 4];
        for k in 0..4 {
            let (s, d) = ramp(&mut self.cur[k], self.target[k] as f32, n as i32, self.step);
            start[k] = s;
            delta[k] = d;
        }
        matrix(left, right, n, &start, &delta);
    }
}

// ---------------------------------------------------------------------------------------------------------- Send

/// Fruity Send: the send (input × the 2×2 pan matrix × volume, ramped) is added into the send buffers,
/// then the signal continues × dry (not ramped). Nothing is sent while the insert is 0 (none).
pub struct SendEngine {
    raw: SendState,
    known: bool,
    dirty: bool,
    step: f32,
    pan: f32,
    volume: f32,
    dry: f32,
    target: [f32; 4],
    cur: [f32; 4],
}

impl Default for SendEngine {
    fn default() -> Self {
        Self {
            raw: SendState::default(),
            known: false,
            dirty: true,
            step: 0.001,
            pan: 0.0,
            volume: 1.0,
            dry: 1.0,
            target: [0.0; 4],
            cur: [0.0; 4],
        }
    }
}

impl SendEngine {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn prepare(&mut self, sample_rate: i32) {
        self.step = ramp_step(sample_rate.max(1));
    }

    pub fn set(&mut self, input: SendState) {
        let s = SendState {
            pan: input.pan.clamp(-128, 128),
            vol: input.vol.clamp(0, 320),
            dry: input.dry.clamp(0, 256),
            track: input.track,
        };
        if self.known && s.pan == self.raw.pan && s.vol == self.raw.vol && s.dry == self.raw.dry && s.track == self.raw.track {
            return;
        }
        if !self.known || s.pan != self.raw.pan {
            self.pan = s.pan as f32 * 0.0078125;
            self.dirty = true;
        }
        if !self.known || s.vol != self.raw.vol {
            self.volume = volume_gain(s.vol);
            self.dirty = true;
        }
        if !self.known || s.dry != self.raw.dry {
            self.dry = volume_gain(s.dry);
        }
        self.raw = s;
        self.known = true;
    }

    pub fn flush(&mut self) {
        self.dirty = true;
        // the targets now (only computed while an insert is chosen, as in FL), the current gains at them
        self.process(None, None, None, None, 0);
        self.cur = self.target;
    }

    pub fn dry_gain(&self) -> f32 {
        self.dry
    }

    pub fn process(
        &mut self,
        left: Option<&[f32]>,
        right: Option<&[f32]>,
        send_left: Option<&mut [f32]>,
        send_right: Option<&mut [f32]>,
        n: usize,
    ) {
        if self.raw.track <= 0 {
            return;
        }
        if self.dirty {
            if self.pan < 0.0 {
                let kept = self.pan + 1.0;
                self.target[2] = ((1.0 - kept) * 0.5) * self.volume;
                self.target[1] = kept * self.volume;
                self.target[0] = self.volume - self.target[2];
                self.target[3] = 0.0;
            } else {
                let kept = 1.0 - self.pan;
                self.target[3] = ((1.0 - kept) * 0.5) * self.volume;
                self.target[0] = kept * self.volume;
                self.target[1] = self.volume - self.target[3];
                self.target[2] = 0.0;
            }
            self.dirty = false;
        }
        if n == 0 {
            return;
        }
        let (Some(left), Some(right), Some(send_left), Some(send_right)) = (left, right, send_left, send_right) else {
            return;
        };
        let mut g = [0.0f32; 4];
        let mut d = [0.0f32; 4];
        for k in 0..4 {
            let (gg, dd) = ramp(&mut self.cur[k], self.target[k], n as i32, self.step);
            g[k] = gg;
            d[k] = dd;
        }
        if (bits_of(d[0]) | bits_of(d[1]) | bits_of(d[2]) | bits_of(d[3])) != 0 {
            for i in 0..n {
                let l = left[i];
                let r = right[i];
                send_left[i] = l * g[0] + r * g[2] + send_left[i];
                send_right[i] = r * g[1] + l * g[3] + send_right[i];
                for k in 0..4 {
                    g[k] += d[k];
                }
            }
        } else if (bits_of(g[2]) | bits_of(g[3])) != 0 {
            for i in 0..n {
                let l = left[i];
                let r = right[i];
                send_left[i] = l * g[0] + r * g[2] + send_left[i];
                send_right[i] = r * g[1] + l * g[3] + send_right[i];
            }
        } else if (bits_of(g[0]) | bits_of(g[1])) != 0 {
            for i in 0..n {
                send_left[i] = left[i] * g[0] + send_left[i];
                send_right[i] = right[i] * g[1] + send_right[i];
            }
        }
    }
}

// ------------------------------------------------------------------------------------------------- Blood Overdrive

const K_SMOOTH: f32 = f32::from_bits(0x3f7fef9e);
const K_SMOOTH_IN: f32 = f32::from_bits(0x3983126f);
const K_CLIP: f32 = f32::from_bits(0x3f7ffcb9);

fn shape(x: f32) -> f32 {
    let v = (x * 32767.0) as f64;
    let t: i64 = if v.abs() < 9.2233720368547758e18 { v as i64 } else { (1u64 << 63) as i64 };
    let i = (t as u32).wrapping_add(0x8000) as i32;
    overdrive_table().t[i.clamp(0, 0xffff) as usize]
}

pub struct BloodOverdriveEngine {
    raw: BloodOverdriveState,
    p: [f32; 6],
    s158: f32,
    s15c: f32,
    s160: f32,
    s178: f32,
    c14c: f32,
    c150: f32,
    c154: f32,
    c17c: f32,
    c164: f32,
    c168: f32,
    l: [f32; 6],
    r: [f32; 6],
    lp: [f32; 4],
}

impl Default for BloodOverdriveEngine {
    fn default() -> Self {
        Self {
            raw: BloodOverdriveState::default(),
            p: [0.0, 0.5, 0.0, 0.0, 0.0, 1.0],
            s158: 1.0,
            s15c: 1.0,
            s160: 1.0,
            s178: 0.0,
            c14c: 0.0,
            c150: 0.0,
            c154: 0.0,
            c17c: 0.0,
            c164: 0.0,
            c168: 0.0,
            l: [0.0; 6],
            r: [0.0; 6],
            lp: [0.0; 4],
        }
    }
}

impl BloodOverdriveEngine {
    pub fn new() -> Self {
        Self::default()
    }

    fn derive(&mut self) {
        let pb = self.p[0];
        let x100 = self.p[3];
        let col = self.p[1];
        let pre = self.p[2];
        let filt = self.p[4];
        let post = self.p[5];
        let c148 = (pre * pre) * pre;
        self.c17c = ((col * col) * col) * K_SMOOTH_IN;
        let sw = if x100 as f64 <= 0.5 { 25.0f32 } else { 2500.0f32 };
        self.c14c = (sw * c148 + 1.0) * K_SMOOTH_IN;
        self.c150 = (1.0 - pb) * K_SMOOTH_IN;
        self.c154 = (post * post) * K_SMOOTH_IN;
        self.c164 = filt * 0.7 + from_bits(0x3e4ccccd);
        self.c168 = 1.0 - self.c164;
    }

    pub fn set(&mut self, s: &BloodOverdriveState) {
        for i in 0..6 {
            let d = s.raw[i] as f64 * if i == 3 { 1.0 } else { 1.0 / 10000.0 };
            self.p[i] = d.clamp(0.0, 1.0) as f32;
        }
        self.raw = *s;
        self.derive();
    }

    /// rate first, then the state's controls; the smoothers settle for `rate` samples as FL's state load does
    pub fn start(&mut self, sample_rate: i32, s: &BloodOverdriveState) {
        self.s158 = 1.0;
        self.s15c = 1.0;
        self.s160 = 1.0;
        self.s178 = 0.0;
        self.l = [0.0; 6];
        self.r = [0.0; 6];
        self.lp = [0.0; 4];
        self.set(s);
        for _ in 0..sample_rate {
            self.smooth();
        }
    }

    fn smooth(&mut self) {
        self.s158 = self.s158 * K_SMOOTH + self.c14c;
        self.s15c = self.s15c * K_SMOOTH + self.c150;
        self.s160 = self.s160 * K_SMOOTH + self.c154;
        self.s178 = self.s178 * K_SMOOTH + self.c17c;
    }

    fn channel(st: &mut [f32], x: f32, s178: f32, s158: f32, s15c: f32, s160: f32) -> f32 {
        st[0] += s178 * st[1];
        st[2] = (x - st[0]) - st[1];
        st[1] += s178 * st[2];
        st[3] += st[4] * 0.25;
        st[5] = ((((st[2] + st[0]) * s15c + st[1]) * s158) - st[3]) - st[4];
        st[4] += st[5] * 0.25;
        let mut y = ((shape(st[3]) + shape(st[4])) + shape(st[5])) * s160;
        if y > K_CLIP {
            y = K_CLIP;
        }
        if y < -K_CLIP {
            y = -K_CLIP;
        }
        y
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize) {
        for i in 0..n {
            self.smooth();
            let yl = Self::channel(&mut self.l, left[i], self.s178, self.s158, self.s15c, self.s160);
            self.lp[0] = yl * self.c168 + self.lp[0] * self.c164;
            self.lp[1] = self.lp[0] * self.c168 + self.lp[1] * self.c164;
            left[i] = self.lp[1];
            let yr = Self::channel(&mut self.r, right[i], self.s178, self.s158, self.s15c, self.s160);
            self.lp[2] = yr * self.c168 + self.lp[2] * self.c164;
            self.lp[3] = self.lp[2] * self.c168 + self.lp[3] * self.c164;
            right[i] = self.lp[3];
        }
    }
}

// -------------------------------------------------------------------------------------------------- mixer effects

pub struct PanOMaticEffect {
    engine: PanOMaticEngine,
    rate: i32,
    ready: bool,
}

impl Default for PanOMaticEffect {
    fn default() -> Self {
        Self { engine: PanOMaticEngine::new(), rate: 44100, ready: false }
    }
}

impl PanOMaticEffect {
    pub fn new() -> Self {
        Self::default()
    }
}

impl Effect for PanOMaticEffect {
    fn prepare(&mut self, sample_rate: f64) {
        self.rate = sample_rate.round() as i32;
        self.ready = false;
    }

    fn reset(&mut self) {
        if self.ready {
            self.engine.flush();
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, params: &EffectParams, _bpm: f64) {
        if !self.ready {
            self.engine = PanOMaticEngine::new();
            self.engine.prepare(self.rate);
            self.engine.set(pan_o_matic_from_params(params));
            self.engine.prime();
            self.ready = true;
        } else {
            self.engine.set(pan_o_matic_from_params(params));
        }
        let mut done = 0;
        while done < n {
            let m = ENGINE_BLOCK.min(n - done);
            let (l, r) = (&mut left[done..], &mut right[done..]);
            self.engine.process(l, r, m);
            done += m;
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

pub struct BalanceEffect {
    engine: BalanceEngine,
    rate: i32,
    ready: bool,
}

impl Default for BalanceEffect {
    fn default() -> Self {
        Self { engine: BalanceEngine::new(), rate: 44100, ready: false }
    }
}

impl BalanceEffect {
    pub fn new() -> Self {
        Self::default()
    }
}

impl Effect for BalanceEffect {
    fn prepare(&mut self, sample_rate: f64) {
        self.rate = sample_rate.round() as i32;
        self.ready = false;
    }

    fn reset(&mut self) {
        if self.ready {
            self.engine.flush();
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, params: &EffectParams, _bpm: f64) {
        self.engine.set(balance_from_params(params));
        if !self.ready {
            self.engine.prepare(self.rate);
            self.engine.flush();
            self.ready = true;
        }
        let mut done = 0;
        while done < n {
            let m = ENGINE_BLOCK.min(n - done);
            let (l, r) = (&mut left[done..], &mut right[done..]);
            self.engine.process(l, r, m);
            done += m;
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

pub struct BloodOverdriveEffect {
    engine: BloodOverdriveEngine,
    current: [i32; 6],
    rate: i32,
    ready: bool,
}

impl Default for BloodOverdriveEffect {
    fn default() -> Self {
        Self { engine: BloodOverdriveEngine::new(), current: [0; 6], rate: 44100, ready: false }
    }
}

impl BloodOverdriveEffect {
    pub fn new() -> Self {
        Self::default()
    }
}

impl Effect for BloodOverdriveEffect {
    fn prepare(&mut self, sample_rate: f64) {
        self.rate = sample_rate.round() as i32;
        self.ready = false;
    }

    fn reset(&mut self) {} // the plugin has no flush: its filters keep their state

    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, params: &EffectParams, _bpm: f64) {
        let s = blood_overdrive_from_params(params);
        if !self.ready {
            self.engine.start(self.rate, &s);
            self.current = s.raw;
            self.ready = true;
        } else if s.raw != self.current {
            self.engine.set(&s);
            self.current = s.raw;
        }
        self.engine.process(left, right, n);
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

pub fn make_pan_o_matic() -> Box<dyn Effect> {
    Box::new(PanOMaticEffect::new())
}

pub fn make_balance() -> Box<dyn Effect> {
    Box::new(BalanceEffect::new())
}

pub fn make_blood_overdrive() -> Box<dyn Effect> {
    Box::new(BloodOverdriveEffect::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params(v: f32) -> EffectParams {
        [v; 192]
    }

    #[test]
    fn state_parse_and_round_trips() {
        assert!(parse_pan_o_matic(&[0; 23]).is_none());
        assert!(parse_balance(&[0; 7]).is_none());
        assert!(parse_send(&[0; 15]).is_none());
        let mut d = vec![0u8; 28];
        d[0..4].copy_from_slice(&4i32.to_le_bytes());
        assert!(parse_blood_overdrive(&d).is_none()); // version 4 is refused
        d[0..4].copy_from_slice(&3i32.to_le_bytes());
        assert!(parse_blood_overdrive(&d).is_some());

        let mut p = [0.0f32; 8];
        pan_o_matic_to_params(&PanOMaticState::default(), &mut p);
        assert_eq!(pan_o_matic_from_params(&p), PanOMaticState::default());
        balance_to_params(&BalanceState::default(), &mut p);
        assert_eq!(balance_from_params(&p), BalanceState::default());
        send_to_params(&SendState::default(), &mut p);
        assert_eq!(send_from_params(&p), SendState::default());
        blood_overdrive_to_params(&BloodOverdriveState::default(), &mut p);
        assert_eq!(blood_overdrive_from_params(&p), BloodOverdriveState::default());
    }

    #[test]
    fn send_spans() {
        assert_eq!(send_track_value(0), 0.0);
        assert_eq!(send_track_value(MAX_MIXER_TRACKS - 1), 1.0);
        assert_eq!(send_track(1.0), MAX_MIXER_TRACKS - 1);
        assert_eq!(save_send_span(&[0.0, 0.2]), LEGACY_SEND_SPAN);
        assert_eq!(save_send_span(&[1.0]), MAX_MIXER_TRACKS - 1);
        let v = rescale_send_track_value(1.0, LEGACY_SEND_SPAN);
        assert_eq!(send_track(v), LEGACY_SEND_SPAN);
        assert_eq!(send_track_value_in_span(1.0, LEGACY_SEND_SPAN), 1.0);
    }

    #[test]
    fn texts() {
        assert_eq!(balance_param_text(0, 0.5), "Centre");
        assert_eq!(pan_o_matic_param_text(0, 0.5), "Centre");
        assert_eq!(pan_o_matic_param_text(2, 0.0), "Sine");
        assert_eq!(pan_o_matic_param_text(3, 1.0), "Volume");
        assert_eq!(blood_overdrive_param_text(3, 1.0), "On");
        assert_eq!(send_param_text(3, 0.0), "None");
        assert!(send_param_text(3, 1.0).starts_with("Insert "));
        assert_eq!(balance_param_text(1, 0.0), "-inf dB");
    }

    #[test]
    fn engines_run_finite() {
        let p = params(0.75);
        let mut fx = make_pan_o_matic();
        fx.prepare(44100.0);
        let mut l = vec![0.2f32; 700];
        let mut r = vec![-0.2f32; 700];
        fx.process(&mut l, &mut r, 700, &p, 120.0);
        assert!(l.iter().chain(r.iter()).all(|v| v.is_finite()));

        let mut fx = make_balance();
        fx.prepare(44100.0);
        let mut l = vec![0.2f32; 700];
        let mut r = vec![-0.2f32; 700];
        fx.process(&mut l, &mut r, 700, &p, 120.0);
        assert!(l.iter().chain(r.iter()).all(|v| v.is_finite()));

        let mut fx = make_blood_overdrive();
        fx.prepare(44100.0);
        let mut l = vec![0.2f32; 700];
        let mut r = vec![-0.2f32; 700];
        fx.process(&mut l, &mut r, 700, &p, 120.0);
        assert!(l.iter().chain(r.iter()).all(|v| v.is_finite()));

        let mut en = SendEngine::new();
        en.prepare(44100);
        en.set(SendState { track: 3, ..Default::default() });
        en.flush();
        let l = vec![0.5f32; 64];
        let r = vec![0.25f32; 64];
        let mut sl = vec![0.0f32; 64];
        let mut sr = vec![0.0f32; 64];
        en.process(Some(&l), Some(&r), Some(&mut sl), Some(&mut sr), 64);
        assert!(sl.iter().chain(sr.iter()).all(|v| v.is_finite()));
    }
}

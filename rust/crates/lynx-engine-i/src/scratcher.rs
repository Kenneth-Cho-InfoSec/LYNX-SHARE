//! Fruity Scratcher (EffectKind::scratcher). Port of `src/core/Scratcher.{h,cpp}`.
//!
//! A turntable over a sample, added to the slot's input (output = input + the turntable's sound).
//! The sample is one "turn" of the platter and loops. Two modes:
//!  - motor (Hold off): the platter turns at 2 · Speed × the sample's rate (Speed 0.5 = 1×) in the
//!    Transport's direction, reaching that speed through the Acceleration's inertia;
//!  - hold (Hold on): the platter follows Wave position (+ whole turns from Rotations) through FL's
//!    2nd-order smoother (Smooth 1…4); a still platter is silent (the DC blocker).
//! The sample is held as 16-bit stereo at 44.1 kHz. The engine works per sample, like FL's.
//!
//! LYNX's parameters (0…1 each) and FL's controls (their raw integer ranges):
//!  [0] Wave position 0…30000 · [1] Mute 0/1 · [2] Speed 0…100 · [3] Acceleration 0…100 ·
//!  [4] Pan −128…128 · [5] Volume 0…255 · [6] Hold 0/1 · [7] Sensitivity 0…100 ·
//!  [8] Transport −1/0/+1 · [9…12] Smooth 1…4 0…1000 · [13] Rotations 0…18 (9 = none).
//! [14] Timecode type (FL's list entry / 8, stored state) · [15] RIAA preamp (0/1).
//!
//! No JUCE here (tests/FlScratch165Tests.inc, DVS cases in tests/Dvs167Tests.inc).

use std::sync::Arc;

use lynx_engine::time_stretch::SampleData;

use crate::dvs;

pub mod param {
    pub const WAVE_POS: usize = 0;
    pub const MUTE: usize = 1;
    pub const SPEED: usize = 2;
    pub const ACCEL: usize = 3;
    pub const PAN: usize = 4;
    pub const VOLUME: usize = 5;
    pub const HOLD: usize = 6;
    pub const SENSITIVITY: usize = 7;
    pub const TRANSPORT: usize = 8;
    pub const SMOOTH1: usize = 9;
    pub const SMOOTH2: usize = 10;
    pub const SMOOTH3: usize = 11;
    pub const SMOOTH4: usize = 12;
    pub const ROTATIONS: usize = 13;
    /// FL's 14 controls (pattern events, automation).
    pub const COUNT: usize = 14;
    // LYNX parameters for FL's two DVS settings (stored in FL's state, not controls)
    pub const TIMECODE_TYPE: usize = 14;
    pub const RIAA_PREAMP: usize = 15;
    pub const PARAM_COUNT: usize = 16;
}
pub use param::{
    ACCEL, COUNT, HOLD, MUTE, PAN, PARAM_COUNT, RIAA_PREAMP, ROTATIONS, SENSITIVITY, SMOOTH1,
    SMOOTH2, SMOOTH3, SMOOTH4, SPEED, TIMECODE_TYPE, TRANSPORT, VOLUME, WAVE_POS,
};

/// FL's control range of each parameter (the raw integer of its knob / switch / selector).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range {
    pub lo: i32,
    pub hi: i32,
}

const RANGES: [Range; COUNT] = [
    Range { lo: 0, hi: 30000 },   // Wave position
    Range { lo: 0, hi: 1 },       // Mute
    Range { lo: 0, hi: 100 },     // Speed
    Range { lo: 0, hi: 100 },     // Acceleration
    Range { lo: -128, hi: 128 },  // Pan
    Range { lo: 0, hi: 255 },     // Volume
    Range { lo: 0, hi: 1 },       // Hold
    Range { lo: 0, hi: 100 },     // Sensitivity
    Range { lo: -1, hi: 1 },      // Transport
    Range { lo: 0, hi: 1000 },    // Smooth 1
    Range { lo: 0, hi: 1000 },    // Smooth 2
    Range { lo: 0, hi: 1000 },    // Smooth 3
    Range { lo: 0, hi: 1000 },    // Smooth 4
    Range { lo: 0, hi: 18 },      // Rotations
];

fn delphi_round(x: f64) -> i64 {
    x.round_ties_even() as i64
}

pub fn control_range(param: usize) -> Range {
    if param < COUNT { RANGES[param] } else { Range { lo: 0, hi: 1 } }
}

/// LYNX's value (0…1) for FL's raw control integer.
pub fn value_of_raw(param: usize, raw: i32) -> f32 {
    let r = control_range(param);
    let raw = raw.clamp(r.lo, r.hi);
    ((raw - r.lo) as f64 * (1.0 / (r.hi - r.lo) as f64)) as f32
}

/// FL's control integer of a value (rounded to the nearest step).
pub fn raw_of_value(param: usize, value: f32) -> i32 {
    let r = control_range(param);
    let raw = r.lo as i64 + delphi_round(value as f64 * (r.hi - r.lo) as f64);
    (raw as i32).clamp(r.lo, r.hi)
}

/// FL's control step of a value (round to the control's integer, then back).
pub fn quantize(param: usize, value: f32) -> f32 {
    value_of_raw(param, raw_of_value(param, value.clamp(0.0, 1.0)))
}

pub fn transport_of(value: f32) -> i32 {
    raw_of_value(TRANSPORT, value)
}

pub fn transport_value(direction: i32) -> f32 {
    value_of_raw(TRANSPORT, direction)
}

pub fn rotations_of(value: f32) -> i32 {
    raw_of_value(ROTATIONS, value)
}

/// The state's timecode index (−1 = off) for the Timecode type parameter, and back.
pub fn timecode_of(value: f32) -> i32 {
    dvs::state_of_combo((value.clamp(0.0, 1.0) * (dvs::COMBO_COUNT - 1) as f32).round() as i32)
}

pub fn timecode_value(state: i32) -> f32 {
    dvs::combo_of_state(state) as f32 / (dvs::COMBO_COUNT - 1) as f32
}

pub fn param_text(param: usize, value: f32) -> String {
    if param == TIMECODE_TYPE {
        return dvs::combo_name(dvs::combo_of_state(timecode_of(value))).to_string();
    }
    if param == RIAA_PREAMP {
        return if value >= 0.5 { "On".into() } else { "Off".into() };
    }
    let raw = raw_of_value(param, value);
    match param {
        WAVE_POS => format!("{:.1}%", 100.0 * raw as f64 / 30000.0),
        MUTE | HOLD => if raw != 0 { "On".into() } else { "Off".into() },
        SPEED => format!("{:.2}x", 2.0 * raw as f64 / 100.0),
        ACCEL | SENSITIVITY => format!("{}%", raw),
        PAN => {
            if raw == 0 {
                "Centered".into()
            } else {
                format!("{}% {}", (raw.abs() as f64 * 100.0 / 128.0).round() as i32, if raw < 0 { "left" } else { "right" })
            }
        }
        VOLUME => {
            let g = raw as f64 / 255.0;
            if g <= 0.0 { "-inf dB".into() } else { format!("{:.1} dB", 20.0 * g.log10()) }
        }
        TRANSPORT => if raw < 0 { "Backwards".into() } else if raw > 0 { "Forwards".into() } else { "Stopped".into() },
        SMOOTH1 | SMOOTH2 | SMOOTH3 | SMOOTH4 => format!("{:.1}%", raw as f64 / 10.0),
        ROTATIONS => format!("{:+}", raw - 9),
        _ => String::new(),
    }
}

/// FL's defaults (DFM): Wave position 690, Speed 50, Acceleration 25, Pan 0, Volume 199,
/// Sensitivity 50, transport stopped, Smooth 500 / 908 / 999 / 400, Rotations 9; not muted, Hold off.
pub fn defaults() -> [f32; COUNT] {
    let raw: [i32; COUNT] = [690, 0, 50, 25, 0, 199, 0, 50, 0, 500, 908, 999, 400, 9];
    let mut d = [0.0f32; COUNT];
    for i in 0..COUNT {
        d[i] = value_of_raw(i, raw[i]);
    }
    d
}

// ------------------------------------------------------------------------------------------------ FL's state

/// FL's state (record 0xD5).
#[derive(Clone, Debug, PartialEq)]
pub struct State {
    pub version: u32,
    pub values: [f32; COUNT], // LYNX's parameters, quantized like FL's controls after a load
    pub sample_path: String,  // as stored (macros not expanded)
    pub timecode: i32,        // the state's timecode index (−1 = off)
    pub riaa: bool,
}

fn u32_at(s: &[u8], at: usize) -> Option<u32> {
    if at + 4 > s.len() { return None; }
    Some(u32::from_le_bytes(s[at..at + 4].try_into().ok()?))
}

pub fn parse(s: &[u8]) -> Option<State> {
    let version = u32_at(s, 0)?;
    // 0xF4628 … 0xF462A
    if !(0xF4628u32..=0xF462Au32).contains(&version) || s.len() < 4 + 14 * 4 + 4 {
        return None;
    }
    let mut st = State {
        version,
        values: [0.0; COUNT],
        sample_path: String::new(),
        timecode: -1,
        riaa: false,
    };
    let mut fl = [0.0f32; COUNT];
    for i in 0..COUNT {
        let at = 4 + i * 4;
        fl[i] = f32::from_le_bytes(s[at..at + 4].try_into().ok()?);
    }
    for i in 0..COUNT {
        let v = fl[i];
        st.values[i] = match i {
            MUTE => if (v as i32) == 0 { 1.0 } else { 0.0 },
            HOLD => if (v as i32) != 0 { 1.0 } else { 0.0 },
            TRANSPORT => value_of_raw(i, v as i32),
            ROTATIONS => value_of_raw(i, v as i32),
            _ => value_of_raw(i, raw_of_value(i, v.clamp(0.0, 1.0))),
        };
    }
    let mut at = 4 + 14 * 4;
    let len = u32_at(s, at)? as i32;
    at += 4;
    if len > 0 {
        let len = len as usize;
        if at + len > s.len() { return None; }
        st.sample_path = String::from_utf8_lossy(&s[at..at + len]).into_owned();
        at += len;
    }
    if version > 0xF4628u32 {
        at += 1; // editor's size option
    }
    if version >= 0xF462Au32 {
        if let Some(tc) = u32_at(s, at) {
            st.timecode = (tc as i32).clamp(-1, dvs::COMBO_COUNT - 2);
            if at + 4 < s.len() {
                st.riaa = s[at + 4] != 0;
            }
        }
    }
    Some(st)
}

/// FL's state for these parameters and path (version 0xF462A) with the DVS settings.
pub fn to_fl(values: &[f32; COUNT], sample_path: &str, timecode_state: i32, riaa_on: bool) -> Vec<u8> {
    let mut out = Vec::new();
    let put_u32 = |out: &mut Vec<u8>, v: u32| out.extend_from_slice(&v.to_le_bytes());
    let put_i32 = |out: &mut Vec<u8>, v: i32| out.extend_from_slice(&v.to_le_bytes());
    let put_f32 = |out: &mut Vec<u8>, v: f32| out.extend_from_slice(&v.to_le_bytes());
    put_u32(&mut out, 0xF462Au32);
    for i in 0..COUNT {
        let v = values[i];
        let fl: f32 = match i {
            MUTE => if raw_of_value(i, v) != 0 { 0.0 } else { 1.0 },
            HOLD => raw_of_value(i, v) as f32,
            TRANSPORT | ROTATIONS => raw_of_value(i, v) as f32,
            _ => quantize(i, v),
        };
        put_f32(&mut out, fl);
    }
    put_i32(&mut out, sample_path.len() as i32);
    out.extend_from_slice(sample_path.as_bytes());
    out.push(0u8); // editor
    put_i32(&mut out, timecode_state);
    out.push(if riaa_on { 1 } else { 0 });
    out
}

// ------------------------------------------------------------------------------------------------ the sample

/// The sample as FL's host hands it to the plugin: 16-bit stereo at 44.1 kHz, as floats (k / 32768),
/// plus one extra frame for the interpolation.
#[derive(Clone, Debug)]
pub struct Turntable {
    /// interleaved L R, (n + 1) frames
    pub frames: Vec<f32>,
    /// the sample's frames
    pub n: usize,
}

pub fn prepare_sample_channels(
    left: &[f32],
    right: Option<&[f32]>,
    frames: usize,
    sample_rate: f64,
) -> Option<Arc<Turntable>> {
    if frames < 2 || left.is_empty() {
        return None;
    }
    let right = right.unwrap_or(left);

    // 16-bit grid check / rounding as FL's sample class
    let mut on_grid = true;
    for i in 0..frames {
        let a = left[i] as f64 * 32768.0;
        let b = right[i] as f64 * 32768.0;
        if !(a == a.floor() && b == b.floor() && a.abs() <= 32768.0 && b.abs() <= 32768.0) {
            on_grid = false;
            break;
        }
    }
    let to16 = |x: f32| -> f32 {
        if on_grid {
            x
        } else {
            let k = ((x as f64) * 32767.0).round().clamp(-32768.0, 32767.0) as i64;
            (k as f64 / 32768.0) as f32
        }
    };

    let resample = sample_rate > 0.0 && (sample_rate - 44100.0).abs() > 0.5;
    let n = if resample {
        ((frames as f64 * 44100.0 / sample_rate).floor()) as usize
    } else {
        frames
    };
    if n < 2 || n > 0x3FFF_FFFF {
        return None;
    }
    let mut t = Turntable {
        frames: vec![0.0; (n + 1) * 2],
        n,
    };
    for i in 0..n {
        let (l, r) = if !resample {
            (left[i], right[i])
        } else {
            let pos = i as f64 * sample_rate / 44100.0;
            let k = (pos as usize).min(frames - 1);
            let k1 = (k + 1).min(frames - 1);
            let f = (pos - k as f64) as f32;
            (left[k] + (left[k1] - left[k]) * f, right[k] + (right[k1] - right[k]) * f)
        };
        t.frames[2 * i] = to16(l);
        t.frames[2 * i + 1] = to16(r);
    }
    // the extra frame: FL copies frame 0's right channel into both sides
    t.frames[2 * n] = t.frames[1];
    t.frames[2 * n + 1] = t.frames[1];
    Some(Arc::new(t))
}

pub fn prepare_sample(sample: &SampleData) -> Option<Arc<Turntable>> {
    let right = if sample.is_stereo() { Some(sample.right_data()) } else { None };
    prepare_sample_channels(sample.left_data(), right, sample.frames() as usize, sample.sample_rate)
}

// ------------------------------------------------------------------------------------------------ the engine

/// FL's RIAA preamp coefficients [b0, b1, a1, a2] for y = b0 x + b1 x₋₁ − a1 y₋₁ − a2 y₋₂
/// (poles 3180 µs / 75 µs, zero 318 µs, gain 20).
pub fn riaa_coefficients(sample_rate: f64) -> [f64; 4] {
    let p1 = (-1.0 / (sample_rate * 0.00318)).exp();
    let p2 = (-1.0 / (sample_rate * 7.5e-5)).exp();
    let z1 = (-1.0 / (sample_rate * 3.18e-4)).exp();
    [20.0, -20.0 * z1, -(p1 + p2), p1 * p2]
}

fn frame_index(x: f32) -> i32 {
    let y = (x - 0.5f32) as f64;
    let i = y as i32; // trunc toward zero like C cast
    // but C cast of negative differs in some cases; y can be slightly negative? x >= 0 in our use.
    // Use trunc behavior:
    let i = y.trunc() as i32;
    if y - (i as f64) > 0.5 { i + 1 } else { i }
}

fn flush(v: &mut f32) {
    if (v.abs() as f64) < 1.0e-14 {
        *v = 0.0;
    }
}

pub struct Engine {
    playing: Option<Arc<Turntable>>,
    pending: Option<Arc<Turntable>>,
    swap_pending: bool,

    wave_pos_in: f32,
    wave_pos_used: f32,
    vol_target: f32,
    vol_set: f32,
    pan_set: f32,
    pan_target: f32,
    spd: f32,
    acc: f32,
    sen: f32,
    vol: f32,
    pan_now: f32,
    smooth: [f32; 4],
    audible: bool,
    hold_on: bool,
    direction: i32,
    rotation_count: i32,
    phi: f32,
    velocity: f32,
    last_pos: f32,
    dc_l: f32,
    dc_l_in: f32,
    dc_r: f32,
    dc_r_in: f32,
    inv_span: f32,
    motor_scale: f32,
    span: i32,

    // DVS
    rate: f64,
    timecode: i32,
    riaa_on: bool,
    decoder: dvs::Decoder,
    riaa: [f64; 4],
    riaa_state: [[f64; 3]; 2], // x1, y1, y2 per side
    hold_limit: i32,
    dvs_stuck: i32,
    hold_decay: f32,
    dvs_out_l: f32,
    dvs_out_r: f32,
    dvs_last: f64,
}

impl Default for Engine {
    fn default() -> Self {
        let mut e = Self {
            playing: None,
            pending: None,
            swap_pending: false,
            wave_pos_in: 0.0,
            wave_pos_used: 0.0,
            vol_target: 0.0,
            vol_set: 0.0,
            pan_set: 0.0,
            pan_target: 0.0,
            spd: 0.5,
            acc: 0.25,
            sen: 0.5,
            vol: 0.0,
            pan_now: 0.0,
            smooth: [0.0; 4],
            audible: true,
            hold_on: false,
            direction: 0,
            rotation_count: 9,
            phi: 0.0,
            velocity: 0.0,
            last_pos: 0.0,
            dc_l: 0.0,
            dc_l_in: 0.0,
            dc_r: 0.0,
            dc_r_in: 0.0,
            inv_span: 0.0,
            motor_scale: 0.0,
            span: 0,
            rate: 44100.0,
            timecode: -1,
            riaa_on: false,
            decoder: dvs::Decoder::new(),
            riaa: [0.0; 4],
            riaa_state: [[0.0; 3]; 2],
            hold_limit: 4410,
            dvs_stuck: 0,
            hold_decay: 1.0,
            dvs_out_l: 0.0,
            dvs_out_r: 0.0,
            dvs_last: 0.0,
        };
        e.reset();
        e
    }
}

impl Engine {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        self.wave_pos_in = 0.0;
        self.wave_pos_used = 0.0;
        self.audible = true;
        self.hold_on = false;
        self.direction = 0;
        self.rotation_count = 9;
        self.smooth[0] = 0.5;
        self.smooth[1] = 0.908;
        self.smooth[2] = 0.999;
        self.smooth[3] = 0.4;
        self.vol_target = 200.0 / 255.0;
        self.vol = 200.0 / 255.0;
        self.vol_set = 200.0 / 255.0;
        self.pan_target = 0.0;
        self.pan_now = 0.0;
        self.pan_set = 0.0;
        self.sen = 0.5;
        self.acc = 0.25;
        self.spd = 0.5;
        self.phi = 0.0;
        self.velocity = 0.0;
        self.last_pos = 0.0;
        self.dc_l = 0.0;
        self.dc_l_in = 0.0;
        self.dc_r = 0.0;
        self.dc_r_in = 0.0;
    }

    pub fn set_sample(&mut self, sample: Option<Arc<Turntable>>) {
        self.pending = sample;
        self.swap_pending = true;
    }

    pub fn set_param(&mut self, param: usize, value: f32) {
        if param >= COUNT {
            // timecode/riaa are not control-quantized here; handled by set_timecode
            return;
        }
        let v = quantize(param, value);
        match param {
            WAVE_POS => self.wave_pos_in = v,
            MUTE => self.audible = raw_of_value(MUTE, value) == 0,
            SPEED => self.spd = v,
            ACCEL => self.acc = v,
            PAN => self.pan_set = v * 2.0 - 1.0,
            VOLUME => self.vol_set = v,
            HOLD => self.hold_on = raw_of_value(HOLD, value) != 0,
            SENSITIVITY => self.sen = v,
            TRANSPORT => self.direction = transport_of(value),
            SMOOTH1 | SMOOTH2 | SMOOTH3 | SMOOTH4 => self.smooth[param - SMOOTH1] = v,
            ROTATIONS => self.rotation_count = rotations_of(value),
            _ => {}
        }
    }

    pub fn set_sample_rate(&mut self, sample_rate: f64) {
        if sample_rate > 0.0 && sample_rate != self.rate {
            self.rate = sample_rate;
            self.setup_dvs();
        }
    }

    pub fn set_timecode(&mut self, state: i32, riaa: bool) {
        if state != self.timecode || riaa != self.riaa_on {
            self.timecode = state;
            self.riaa_on = riaa;
            self.setup_dvs();
        }
    }

    pub fn timecode_state(&self) -> i32 {
        self.timecode
    }

    pub fn position(&self) -> f32 {
        self.last_pos
    }

    pub fn loaded(&self) -> bool {
        self.playing.is_some()
    }

    fn setup_dvs(&mut self) {
        self.decoder.configure(self.timecode, self.rate);
        self.riaa = riaa_coefficients(self.rate);
        self.riaa_state = [[0.0; 3]; 2];
        self.hold_limit = (self.rate / 10.0) as i32;
        self.hold_decay = 0.1f64.powf(1.0 / (0.05 * self.rate)) as f32;
        self.dvs_last = 0.0;
        self.dvs_stuck = 0;
        self.dvs_out_l = 0.0;
        self.dvs_out_r = 0.0;
    }

    fn process_dvs(&mut self, left: &mut [f32], right: &mut [f32], n: usize) {
        if self.riaa_on {
            for c in 0..2 {
                for i in 0..n {
                    let x_in = if c == 0 { left[i] as f64 } else { right[i] as f64 };
                    let s = &mut self.riaa_state[c];
                    let y = self.riaa[0] * x_in + self.riaa[1] * s[0] - self.riaa[2] * s[1] - self.riaa[3] * s[2];
                    s[0] = x_in;
                    s[2] = s[1];
                    s[1] = y;
                    if c == 0 { left[i] = y as f32; } else { right[i] = y as f32; }
                }
            }
        }
        let (buf, frames) = {
            let p = self.playing.as_ref().unwrap();
            (p.frames.as_slice(), p.n as i64)
        };
        let mut fade = |this: &mut Engine| {
            this.dvs_out_l = if (this.dvs_out_l as f64).abs() <= 1e-6 { 0.0 } else { this.dvs_out_l * this.hold_decay };
            this.dvs_out_r = if (this.dvs_out_r as f64).abs() <= 1e-6 { 0.0 } else { this.dvs_out_r * this.hold_decay };
        };
        for i in 0..n {
            self.decoder.process(left[i], right[i]);
            let place = if self.decoder.active() { self.decoder.position() } else { -1.0 };
            if place >= 0.0 {
                self.dvs_stuck = if (place - self.dvs_last).abs() < 1.0e-7 { self.dvs_stuck + 1 } else { 0 };
                if self.dvs_stuck < self.hold_limit {
                    let x = place * self.rate;
                    let k = x.floor() as i64;
                    let f = (x - k as f64) as f32;
                    let a = ((k % frames) + frames) % frames;
                    let b = (((k + 1) % frames) + frames) % frames;
                    let a = a as usize;
                    let b = b as usize;
                    self.dvs_out_l = (buf[2 * a] as f64 * (1.0 - f as f64) + (buf[2 * b] as f64 * f as f64)) as f32;
                    self.dvs_out_r = (buf[2 * a + 1] as f64 * (1.0 - f as f64) + (buf[2 * b + 1] as f64 * f as f64)) as f32;
                    self.last_pos = (a as f64 / frames as f64) as f32;
                } else {
                    fade(self);
                }
                self.dvs_last = place;
            } else {
                self.dvs_stuck = 0;
                fade(self);
                self.dvs_last = 0.0;
            }
            left[i] = self.dvs_out_l;
            right[i] = self.dvs_out_r;
        }
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize) {
        if n == 0 {
            return;
        }
        if self.playing.is_some() && self.timecode != -1 {
            self.process_dvs(left, right, n);
            // swap still happens? in C++ the swap is after the motor/hold block only when not in dvs branch?
            // Look: in C++: if (playing != nullptr && n > 0 && timecode != -1) processDvs(...);
            // else if (playing != nullptr && n > 0) { ... motor/hold ... wavePosUsed=... panTarget=... volTarget=...; if (swapPending) {...} }
            // So DVS branch does NOT do the end-of-block copy/swap. That matches C++.
            return;
        }
        if self.playing.is_some() {
            let playing = self.playing.clone().unwrap();
            let buf: &[f32] = &playing.frames;

            let mut emit = |this: &mut Self, i: usize, sl: f32, sr: f32| {
                this.dc_l = ((sl - this.dc_l_in) as f64 + this.dc_l as f64 * 0.99) as f32;
                this.dc_l_in = sl;
                flush(&mut this.dc_l);
                this.dc_r = ((sr - this.dc_r_in) as f64 + this.dc_r as f64 * 0.99) as f32;
                this.dc_r_in = sr;
                flush(&mut this.dc_r);
                this.vol = (this.vol as f64 * 0.99 + this.vol_target as f64 * 0.01) as f32;
                flush(&mut this.vol);
                let l = this.dc_l * this.vol;
                let r = this.dc_r * this.vol;
                this.pan_now = (this.pan_now as f64 * 0.99 + this.pan_target as f64 * 0.01) as f32;
                flush(&mut this.pan_now);
                if this.pan_now <= 0.0 {
                    left[i] = l + left[i];
                    right[i] = r * (this.pan_now + 1.0) + right[i];
                } else {
                    left[i] = l * (1.0 - this.pan_now) + left[i];
                    right[i] = r + right[i];
                }
            };
            let span = self.span;
            let read = |w: f32| -> (f32, f32) {
                let x = w * (span + 1) as f32;
                let k = frame_index(x);
                let f = x - k as f32;
                let a = (2 * k) as usize;
                let sl = buf[a] + (buf[a + 2] - buf[a]) * f;
                let sr = buf[a + 1] + (buf[a + 3] - buf[a + 1]) * f;
                (sl, sr)
            };

            if !self.hold_on {
                let target = self.motor_scale * self.spd * self.direction as f32;
                let a = (0.99999 - self.acc as f64 * 0.0005) as f32;
                for i in 0..n {
                    self.velocity = a * (self.velocity - target) + target;
                    flush(&mut self.velocity);
                    while self.phi > 1.0 { self.phi -= 1.0; }
                    while self.phi < 0.0 { self.phi += 1.0; }
                    let w = self.phi;
                    self.last_pos = self.phi;
                    self.phi += self.velocity;
                    let (sl, sr) = read(w);
                    emit(self, i, sl, sr);
                    self.wave_pos_in = self.phi;
                }
            } else {
                let n1 = frame_index(self.smooth[0] * 2500.0);
                let c2 = (self.smooth[1] as f64 * 0.0099 + 0.99) as f32;
                let c3 = (self.smooth[2] as f64 * 0.00999 + 0.99) as f32;
                let s4 = self.smooth[3];
                let gain = ((1.0 - c2 as f64) / (n1 + 250) as f64) as f32;
                let direct = 1.0 - c3;
                let rest = 1.0 - s4;
                let turns = (self.rotation_count - 9) as f32;
                for i in 0..n {
                    let e = (self.wave_pos_used + turns) - self.phi;
                    self.velocity = c2 * self.velocity + gain * e;
                    self.phi += s4 * self.velocity + e * direct * rest;
                    let mut w = self.phi;
                    while w > 1.0 { w -= 1.0; }
                    while w < 0.0 { w += 1.0; }
                    let (sl, sr) = read(w);
                    self.last_pos = w;
                    emit(self, i, sl, sr);
                }
            }

            self.wave_pos_used = self.wave_pos_in;
            self.pan_target = self.pan_set;
            self.vol_target = if self.audible { self.vol_set } else { 0.0 };
            if self.swap_pending {
                self.swap_pending = false;
                self.playing = self.pending.take();
                if let Some(p) = &self.playing {
                    self.span = p.n as i32 - 1;
                    self.inv_span = (1.0 / self.span as f64) as f32;
                    self.motor_scale = self.inv_span * 2.0;
                } else {
                    self.span = 0;
                    self.inv_span = 0.0;
                    self.motor_scale = 0.0;
                }
                self.vol_target = 0.0;
            }
        }
    }
}

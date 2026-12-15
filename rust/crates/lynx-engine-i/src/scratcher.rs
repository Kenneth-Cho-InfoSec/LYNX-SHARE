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
    let i = y.trunc() as i32; // trunc toward zero, like C's cast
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
        let fade = |this_l: &mut f32, this_r: &mut f32, decay: f32| {
            *this_l = if (*this_l as f64).abs() <= 1e-6 { 0.0 } else { *this_l * decay };
            *this_r = if (*this_r as f64).abs() <= 1e-6 { 0.0 } else { *this_r * decay };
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
                    fade(&mut self.dvs_out_l, &mut self.dvs_out_r, self.hold_decay);
                }
                self.dvs_last = place;
            } else {
                self.dvs_stuck = 0;
                fade(&mut self.dvs_out_l, &mut self.dvs_out_r, self.hold_decay);
                self.dvs_last = 0.0;
            }
            left[i] = self.dvs_out_l;
            right[i] = self.dvs_out_r;
        }
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize) {
        if self.playing.is_some() && n > 0 && self.timecode != -1 {
            self.process_dvs(left, right, n);
        } else if self.playing.is_some() && n > 0 {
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
                let gain = (1.0 - c2) / (n1 + 250) as f32;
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
        }

        // the end of FL's block: Wave position, Pan and Volume (or 0 when muted) become the next block's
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

// ------------------------------------------------------------------------------------------------ the slot's effect

/// The slot's effect (`Scratcher.cpp`'s `ScratcherEffect`, without the host's `Effect` base):
/// forwards a parameter to the [`Engine`] only when it changed since the last block (FL hands the
/// plugin a parameter only when it changes, so the motor's own Wave position stays until the platter
/// is moved), then applies the Timecode type / RIAA preamp settings, processes the block and keeps
/// the platter's position for `control_output(0)`.
pub struct ScratcherEffect {
    engine: Engine,
    last: [f32; COUNT],
    first: bool,
    position: f32,
}

impl ScratcherEffect {
    /// `sample` may be `None` (no sample / not found: the input passes, as in the C++).
    pub fn new(sample: Option<&SampleData>) -> Self {
        let mut engine = Engine::new();
        if let Some(sample) = sample {
            engine.set_sample(prepare_sample(sample));
        }
        Self { engine, last: [0.0; COUNT], first: true, position: 0.0 }
    }

    /// The wrapped engine (its `prepare` in the C++ is [`Self::prepare`]).
    pub fn engine(&self) -> &Engine {
        &self.engine
    }

    pub fn prepare(&mut self, sample_rate: f64) {
        self.engine.set_sample_rate(sample_rate);
    }

    pub fn reset(&mut self) {
        self.engine.reset();
        // the parameters are re-sent on the next block even if unchanged (the engine is back at its
        // defaults); `last` itself is left alone, as in the C++.
        self.first = true;
    }

    /// `params` is the slot's full parameter array ([`COUNT`] controls plus the Timecode type and
    /// RIAA preamp settings, [`PARAM_COUNT`] values); `n` is clamped to the buffers' lengths.
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, params: &[f32; PARAM_COUNT]) {
        // FL hands the plugin a parameter only when it changes (ProcessParam): the motor's own Wave
        // position stays until the platter is moved
        for i in 0..COUNT {
            if self.first || params[i] != self.last[i] {
                self.last[i] = params[i];
                self.engine.set_param(i, params[i]);
            }
        }
        self.first = false;
        self.engine.set_timecode(timecode_of(params[TIMECODE_TYPE]), params[RIAA_PREAMP] >= 0.5);
        let n = n.min(left.len()).min(right.len());
        self.engine.process(left, right, n);
        self.position = self.engine.position();
    }

    /// Output 0: the platter's position (0...1), for the editor; every other output is 0.
    pub fn control_output(&self, output: i32) -> f32 {
        if output == 0 { self.position } else { 0.0 }
    }
}

impl Default for ScratcherEffect {
    fn default() -> Self {
        Self::new(None)
    }
}

/// The slot's effect for `sample` (may be `None`: no sample / not found, the input passes).
pub fn make(sample: Option<&SampleData>) -> ScratcherEffect {
    ScratcherEffect::new(sample)
}

/// Whether a file dropped on the editor (an OS file drop or a drag from LYNX's Browser) is loaded
/// onto the platter: LYNX's sample files (`core/SampleFiles.h`, the list `SampleLibrary::isSampleFile`
/// and the Browser use), by extension.
pub fn loads_dropped_file(path: &str) -> bool {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    match name.rfind('.') {
        Some(dot) if dot + 1 < name.len() => lynx_core::samplefiles::is_sample_extension(&name[dot + 1..]),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dvs::{self, next_state, warm, Format};
    use lynx_engine::time_stretch::SampleData;

    // tests/FlScratch165Tests.inc: FL's state as the installation's render test holds it
    fn fl_state(version: u32, values: &[f32], path: &str) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&version.to_le_bytes());
        for v in values {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.extend_from_slice(&(path.len() as i32).to_le_bytes());
        out.extend_from_slice(path.as_bytes());
        out
    }

    // a stereo sine of `cycles` periods over `frames` frames, on the 16-bit grid
    fn sine(frames: usize, cycles: usize, amp: f32) -> SampleData {
        let mut s = SampleData::default();
        s.sample_rate = 44100.0;
        s.left = (0..frames)
            .map(|i| {
                let v = (amp as f64 * 32767.0 * (2.0 * std::f64::consts::PI * cycles as f64 * i as f64 / frames as f64).sin()).round();
                (v / 32768.0) as f32
            })
            .collect();
        s.right = s.left.clone();
        s
    }

    // zero crossings (rising) per second of a block
    fn rising_per_second(x: &[f32], rate: f64) -> f64 {
        let mut n = 0;
        for i in 1..x.len() {
            n += (x[i - 1] < 0.0 && x[i] >= 0.0) as i32;
        }
        n as f64 * rate / x.len() as f64
    }

    fn rms(x: &[f32]) -> f64 {
        let s: f64 = x.iter().map(|v| (*v as f64) * (*v as f64)).sum();
        if x.is_empty() { 0.0 } else { (s / x.len() as f64).sqrt() }
    }

    // runs the engine for `blocks` blocks of 256 on a silent input, setting `params` each block;
    // returns the last `keep` samples (left, right)
    fn run(e: &mut Engine, params: &[(usize, f32)], blocks: usize, keep: usize) -> (Vec<f32>, Vec<f32>) {
        let (mut l, mut r) = (Vec::new(), Vec::new());
        for _ in 0..blocks {
            let (mut bl, mut br) = (vec![0.0f32; 256], vec![0.0f32; 256]);
            for &(k, v) in params {
                e.set_param(k, v);
            }
            e.process(&mut bl, &mut br, 256);
            l.extend_from_slice(&bl);
            r.extend_from_slice(&br);
        }
        let from = l.len() - keep.min(l.len());
        (l[from..].to_vec(), r[from..].to_vec())
    }

    // makes an engine with the sample, at 44.1 kHz
    fn engine(sample: Option<&SampleData>) -> Engine {
        let mut e = Engine::new();
        e.set_sample_rate(44100.0);
        if let Some(s) = sample {
            e.set_sample(prepare_sample(s));
        }
        e
    }

    // flscr165_controls_and_state (the Effect slot's checks belong to the host)
    #[test]
    fn controls_and_state() {
        // FL's control ranges (the editor's DFM) and their steps
        assert_eq!(control_range(WAVE_POS).hi, 30000);
        assert_eq!(control_range(PAN).lo, -128);
        assert_eq!(control_range(VOLUME).hi, 255);
        assert_eq!(raw_of_value(VOLUME, 0.78), 199);
        assert_eq!(raw_of_value(WAVE_POS, 0.111), 3330);
        assert_eq!(raw_of_value(PAN, 0.5), 0);
        assert_eq!(value_of_raw(WAVE_POS, 30000), 1.0);
        assert_eq!(value_of_raw(TRANSPORT, -1), 0.0);
        assert_eq!(value_of_raw(TRANSPORT, 1), 1.0);
        assert_eq!(transport_of(0.0), -1);
        assert_eq!(transport_of(0.5), 0);
        assert_eq!(transport_of(1.0), 1);
        assert_eq!(rotations_of(0.5), 9);
        assert_eq!(quantize(SPEED, 0.504), value_of_raw(SPEED, 50));
        let d = defaults();
        assert_eq!(raw_of_value(WAVE_POS, d[WAVE_POS]), 690);
        assert_eq!(raw_of_value(VOLUME, d[VOLUME]), 199);
        assert_eq!(transport_of(d[TRANSPORT]), 0);
        assert_eq!(param_text(TRANSPORT, 1.0), "Forwards");
        assert_eq!(param_text(SPEED, 0.5), "1.00x");
        assert_eq!(param_text(ROTATIONS, 0.5), "+0");

        // the render test's state: Wave position 0.111, sound on (1), Hold on, transport stopped,
        // Rotations 9
        let path = "%FLStudioFactoryData%\\Data\\Patches\\Packs\\Loops\\DL Breaker.wav";
        let blob = fl_state(
            0xF4628,
            &[0.111, 1.0, 0.5, 0.25, 0.5, 0.78, 1.0, 0.5, 0.0, 0.5, 0.908, 0.999, 0.4, 9.0],
            path,
        );
        let st = parse(&blob).expect("the render test's state");
        assert_eq!(st.values[WAVE_POS], value_of_raw(WAVE_POS, 3330));
        assert_eq!(st.values[MUTE], 0.0);
        assert_eq!(st.values[HOLD], 1.0);
        assert_eq!(st.values[VOLUME], value_of_raw(VOLUME, 199));
        assert_eq!(transport_of(st.values[TRANSPORT]), 0);
        assert_eq!(rotations_of(st.values[ROTATIONS]), 9);
        assert_eq!(st.sample_path, path);
        assert_eq!(st.timecode, -1);
        // LYNX writes FL 2026's version; reading it back gives the same values
        let again = parse(&to_fl(&st.values, &st.sample_path, -1, false)).expect("written state reads back");
        assert_eq!(again.values, st.values);
        assert_eq!(again.sample_path, st.sample_path);
        assert_eq!(again.version, 0xF462A);

        // FL's sound flag 0 = muted; unknown versions are refused
        let muted = parse(&fl_state(
            0xF4628,
            &[0.0, 0.0, 0.5, 0.25, 0.5, 0.78, 0.0, 0.5, 1.0, 0.5, 0.908, 0.999, 0.4, 9.0],
            "",
        ))
        .expect("muted state");
        assert_eq!(muted.values[MUTE], 1.0);
        assert_eq!(transport_of(muted.values[TRANSPORT]), 1);
        assert!(muted.sample_path.is_empty());
        assert!(parse(&fl_state(0xF4627, &[], "")).is_none());
        assert!(parse(&[1, 2, 3]).is_none());
    }

    // flscr165_sample_as_fl_hosts_it
    #[test]
    fn sample_as_fl_hosts_it() {
        // 16-bit values stay; others are rounded as round(x · 32767) / 32768; the extra frame is
        // frame 0's right side
        let (l, r) = ([0.5f32, -0.25, 0.1], [0.125f32, 0.0, 0.3]);
        let t = prepare_sample_channels(&l, Some(&r), 3, 44100.0).expect("turntable");
        assert_eq!(t.n, 3);
        assert_eq!(t.frames.len(), 8);
        assert_eq!(t.frames[0], ((0.5f64 * 32767.0).round() / 32768.0) as f32);
        assert_eq!(t.frames[1], ((0.125f64 * 32767.0).round() / 32768.0) as f32);
        assert_eq!(t.frames[6], t.frames[1]);
        assert_eq!(t.frames[7], t.frames[1]);
        let g = [16384.0f32 / 32768.0, -3.0 / 32768.0];
        let grid = prepare_sample_channels(&g, None, 2, 44100.0).expect("on the grid");
        assert_eq!(grid.frames[0], g[0]);
        assert_eq!(grid.frames[1], g[0]);
        assert_eq!(grid.frames[2], g[1]);
        assert_eq!(grid.frames[4], g[0]);
        // another rate: resampled to 44.1 kHz
        let long48 = vec![0.0f32; 48000];
        let r48 = prepare_sample_channels(&long48, None, long48.len(), 48000.0).expect("resampled");
        assert_eq!(r48.n, 44100);
    }

    // flscr165_motor_mode
    #[test]
    fn motor_mode() {
        // a 441 Hz sine: Speed 0.5 = 1×, Speed 1 = 2× (2 · Speed / (n − 1) turns per sample)
        let smp = sine(44100, 441, 0.5);
        for (spd, want) in [(0.5f32, 441.0), (1.0, 882.0), (0.25, 220.5)] {
            let mut e = engine(Some(&smp));
            let params = [(TRANSPORT, 1.0), (SPEED, spd), (ACCEL, 1.0), (VOLUME, 1.0)];
            let (l, r) = run(&mut e, &params, 600, 44100); // the inertia (≈ 2000 samples at Acceleration 1) has settled
            let hz = rising_per_second(&l, 44100.0);
            assert!((hz - want).abs() < 2.0, "motor speed {spd}: {hz:.2} Hz (want {want:.2})");
            assert!(rms(&l) > 0.3 && (rms(&l) - rms(&r)).abs() < 1e-6); // centred
        }
        // backwards: the position runs down (or stays near 0); stopped: silence once the DC blocker
        // has settled
        {
            let mut e = engine(Some(&smp));
            let p = [(TRANSPORT, 0.0), (ACCEL, 1.0)];
            run(&mut e, &p, 40, 16);
            let a = e.position();
            run(&mut e, &p, 4, 16);
            let b = e.position();
            assert!(a != b && (b < a || a < 0.05));
            let mut s = engine(Some(&smp));
            let (l, _) = run(&mut s, &[], 400, 4096);
            assert!(rms(&l) < 1e-6);
        }
        // the input passes with gain 1; without a sample nothing is added
        {
            let mut e = engine(None);
            let (mut l, mut r) = (vec![0.25f32; 64], vec![-0.5f32; 64]);
            e.set_param(TRANSPORT, 1.0);
            e.process(&mut l, &mut r, 64);
            assert_eq!(l[10], 0.25);
            assert_eq!(r[63], -0.5);
        }
        // like FL, the sample takes over at the end of the first block: that block adds nothing
        {
            let mut e = engine(Some(&smp));
            let (mut l, mut r) = (vec![0.0f32; 256], vec![0.0f32; 256]);
            e.set_param(TRANSPORT, 1.0);
            e.set_param(ACCEL, 1.0);
            e.process(&mut l, &mut r, 256);
            assert_eq!(rms(&l), 0.0);
            assert!(e.loaded()); // and it did take over
        }
    }

    // Scratcher.cpp `Engine::process`: the end of the block runs even for n == 0, so the pending
    // sample (and the block's parameter copies) apply on the next block
    #[test]
    fn empty_block_still_ends_the_block() {
        let smp = sine(44100, 441, 0.5);
        let mut e = engine(Some(&smp));
        e.process(&mut [], &mut [], 0);
        assert!(e.loaded()); // the sample took over at the end of the empty block
        let (mut l, mut r) = (vec![0.0f32; 256], vec![0.0f32; 256]);
        e.set_param(TRANSPORT, 1.0);
        e.set_param(ACCEL, 1.0);
        e.process(&mut l, &mut r, 256);
        assert!(rms(&l) > 0.0); // it plays in the first non-empty block, not after it
    }

    // the slot's parameters: the scratcher defaults (the kind's slot defaults) with `set` applied
    fn fx_params(set: &[(usize, f32)]) -> [f32; PARAM_COUNT] {
        let mut p = [0.0f32; PARAM_COUNT];
        p[..COUNT].copy_from_slice(&defaults());
        for &(k, v) in set {
            p[k] = v;
        }
        p
    }

    // runs the slot effect for `blocks` blocks of 256 on a silent input; returns the last `keep`
    fn run_fx(e: &mut ScratcherEffect, params: &[f32; PARAM_COUNT], blocks: usize, keep: usize) -> (Vec<f32>, Vec<f32>) {
        let (mut l, mut r) = (Vec::new(), Vec::new());
        for _ in 0..blocks {
            let (mut bl, mut br) = (vec![0.0f32; 256], vec![0.0f32; 256]);
            e.process(&mut bl, &mut br, 256, params);
            l.extend_from_slice(&bl);
            r.extend_from_slice(&br);
        }
        let from = l.len() - keep.min(l.len());
        (l[from..].to_vec(), r[from..].to_vec())
    }

    // Scratcher.cpp `ScratcherEffect` / `make` (the slot cases of flscr165_motor_mode, driven
    // through the wrapper instead of the bare engine in `motor_mode` above)
    #[test]
    fn slot_wrapper_motor_mode() {
        let smp = sine(44100, 441, 0.5);
        // Speed 0.5 = 1x through the slot: 441 Hz once the inertia has settled
        let mut e = make(Some(&smp));
        e.prepare(44100.0);
        let p = fx_params(&[(TRANSPORT, 1.0), (SPEED, 0.5), (ACCEL, 1.0), (VOLUME, 1.0)]);
        // like FL, the sample takes over at the end of the first block: that block adds nothing
        let (mut l, mut r) = (vec![0.0f32; 256], vec![0.0f32; 256]);
        e.process(&mut l, &mut r, 256, &p);
        assert_eq!(rms(&l), 0.0);
        let (l, r) = run_fx(&mut e, &p, 600, 44100);
        let hz = rising_per_second(&l, 44100.0);
        assert!((hz - 441.0).abs() < 2.0, "slot motor: {hz:.2} Hz (want 441)");
        assert!(rms(&l) > 0.3 && (rms(&l) - rms(&r)).abs() < 1e-6); // centred
        // output 0 is the platter's position for the editor (0...1); the others are silent
        let pos = e.control_output(0);
        assert!((0.0..=1.0).contains(&pos));
        assert_eq!(e.control_output(1), 0.0);
        assert_eq!(e.control_output(-1), 0.0);
        // backwards: the reported position runs down (or stays near 0), as in the C++ case
        let mut b = make(Some(&smp));
        let pb = fx_params(&[(TRANSPORT, 0.0), (ACCEL, 1.0)]);
        run_fx(&mut b, &pb, 40, 16);
        let a = b.control_output(0);
        run_fx(&mut b, &pb, 4, 16);
        let bpos = b.control_output(0);
        assert!(a != bpos && (bpos < a || a < 0.05), "backwards position {a} -> {bpos}");
    }

    // ScratcherEffect with no sample: the input passes with gain 1, nothing is added
    #[test]
    fn slot_wrapper_without_a_sample_passes_the_input() {
        let mut e = make(None);
        let (mut l, mut r) = (vec![0.25f32; 64], vec![-0.5f32; 64]);
        e.process(&mut l, &mut r, 64, &fx_params(&[(TRANSPORT, 1.0)]));
        assert_eq!(l[10], 0.25);
        assert_eq!(r[63], -0.5);
        assert_eq!(e.control_output(0), 0.0);
    }

    // ScratcherEffect::reset re-sends the parameters on the next block (`first` again), and a
    // changed parameter reaches the engine while an unchanged one leaves the motor alone
    #[test]
    fn slot_wrapper_reset_resends_and_changes_apply() {
        let smp = sine(44100, 441, 0.5);
        let mut e = make(Some(&smp));
        e.prepare(44100.0);
        let p = fx_params(&[(TRANSPORT, 1.0), (SPEED, 0.5), (ACCEL, 1.0), (VOLUME, 1.0)]);
        let (l, _) = run_fx(&mut e, &p, 100, 4096);
        assert!(rms(&l) > 0.1); // playing forwards
        // reset: the engine is back at its defaults (transport stopped); the same parameters are
        // re-sent because `first` is set again, so the platter plays forwards once more. Without
        // the re-send it would stay stopped (and silent) forever.
        e.reset();
        let (l, _) = run_fx(&mut e, &p, 100, 4096);
        assert!(rms(&l) > 0.1);
        // a changed Timecode type / RIAA setting reaches the engine on the next block
        let mut p2 = p;
        p2[TIMECODE_TYPE] = timecode_value(1); // Serato Mk2, Side A
        p2[RIAA_PREAMP] = 1.0;
        let (mut l, mut r) = (vec![0.0f32; 16], vec![0.0f32; 16]);
        e.process(&mut l, &mut r, 16, &p2);
        assert_eq!(e.engine().timecode_state(), 1);
        // and back off (the value 0.0 is FL's "Off" list entry, state -1)
        let mut p3 = p2;
        p3[TIMECODE_TYPE] = 0.0;
        p3[RIAA_PREAMP] = 0.0;
        e.process(&mut l, &mut r, 16, &p3);
        assert_eq!(e.engine().timecode_state(), -1);
    }

    // flscr165_hold_mute_pan
    #[test]
    fn hold_mute_pan() {
        let smp = sine(44100, 441, 0.5);
        // Hold: a still platter is silent (DC blocker); moving Wave position plays the sample
        {
            let mut e = engine(Some(&smp));
            let still = [(HOLD, 1.0), (WAVE_POS, 0.3), (VOLUME, 1.0)];
            let (l, _) = run(&mut e, &still, 2000, 4096); // the smoother converges within ~2 s
            assert!(rms(&l) < 1e-3);
            let mut moving = 0.0f64;
            for b in 0..400 {
                let p = [(HOLD, 1.0), (WAVE_POS, 0.3 + 0.2 * b as f32 / 400.0), (VOLUME, 1.0)];
                let (ml, _) = run(&mut e, &p, 1, 256);
                moving = moving.max(rms(&ml));
            }
            assert!(moving > 0.05);
        }
        // Mute: the gain glides to 0; Pan fully right: the left side is silent (linear balance)
        {
            let mut e = engine(Some(&smp));
            let (l, r) = run(&mut e, &[(TRANSPORT, 1.0), (ACCEL, 1.0), (MUTE, 1.0)], 300, 4096);
            assert!(rms(&l) < 1e-6 && rms(&r) < 1e-6);
            let mut p = engine(Some(&smp));
            let (pl, pr) = run(&mut p, &[(TRANSPORT, 1.0), (ACCEL, 1.0), (PAN, 1.0)], 300, 4096);
            assert!(rms(&pl) < 1e-6 && rms(&pr) > 0.2);
        }
    }

    // flscr165_editor_takes_sample_drops: the editor loads a dropped sample (OS drop or LYNX's
    // Browser) instead of letting it fall to the Playlist: the same list as
    // SampleLibrary::isSampleFile (core/SampleFiles.h), FL's .wv packs included, any case
    #[test]
    fn editor_takes_sample_drops() {
        for ok in ["C:\\Samples\\DL Breaker.wav", "/home/u/loop.WAV", "kick.aiff", "pad.flac", "x.ogg", "y.mp3", "C:\\FL\\Packs\\a.wv", "b.aif"] {
            assert!(loads_dropped_file(ok), "{ok}");
        }
        for no in ["song.flp", "beat.mid", "C:\\dir.wav\\readme", "noext", "trailing.", "preset.fst", ""] {
            assert!(!loads_dropped_file(no), "{no}");
        }
    }

    // dvs167_types_and_state (the Scratcher's part)
    #[test]
    fn timecode_type_and_state() {
        // the Timecode type parameter ↔ the state's index
        for st in -1..=7 {
            assert_eq!(timecode_of(timecode_value(st)), st, "state {st}");
        }
        assert_eq!(param_text(TIMECODE_TYPE, timecode_value(4)), "Traktor Skratch Mk1, Side A");
        assert_eq!(param_text(RIAA_PREAMP, 1.0), "On");

        // FL's state keeps the type and the RIAA byte (version 0xF462A)
        let d = defaults();
        let blob = to_fl(&d, "x.wav", 2, true);
        let st = parse(&blob).expect("state");
        assert_eq!((st.timecode, st.riaa, st.sample_path.as_str()), (2, true, "x.wav"));
        let off = parse(&to_fl(&d, "", -1, false)).expect("off");
        assert_eq!((off.timecode, off.riaa), (-1, false));
    }

    // tests/DvsSignal.h: a generated control record, copied from dvs.rs's tests
    struct Signal {
        left: Vec<f32>,
        right: Vec<f32>,
        place: Vec<f64>, // the record's place under the needle at each frame
    }

    fn make_signal(f: &Format, start: f64, frames: usize, rate: f64) -> Signal {
        let (amp, quiet) = (0.5f64, 0.7f64);
        let mut c = (start + f.offset) * f.resolution as f64;
        let (mut lo, mut hi) = (c, c);
        for _ in 0..frames {
            c += f.resolution as f64 / rate;
            lo = lo.min(c);
            hi = hi.max(c);
        }
        let first = (0.0f64).max(lo.floor() - 2.0) as i64;
        let last = hi.ceil() as i64 + 2;
        let mut bits = vec![0u8; (last - first + 1) as usize];
        let mut s = f.seed;
        for i in 0..=last {
            if i >= first {
                bits[(i - first) as usize] = (s & 1) as u8;
            }
            s = next_state(s, f);
        }
        let mut c = (start + f.offset) * f.resolution as f64;
        let mut out = Signal { left: vec![0.0; frames], right: vec![0.0; frames], place: vec![0.0; frames] };
        let flip = (f.flags & 0x10) != 0;
        let left_primary = (f.flags & 0x40) != 0;
        for i in 0..frames {
            let cycle = c.floor() as i64;
            let phase = 2.0 * std::f64::consts::PI * (c - cycle as f64);
            let bit = if (first..=last).contains(&cycle) { bits[(cycle - first) as usize] } else { 0 };
            let a = amp * if bit != 0 { 1.0 } else { quiet };
            let primary = (a * phase.sin()) as f32;
            let secondary = (a * if flip { phase.cos() } else { -phase.cos() }) as f32;
            out.left[i] = if left_primary { primary } else { secondary };
            out.right[i] = if left_primary { secondary } else { primary };
            out.place[i] = c / f.resolution as f64 - f.offset;
            c += f.resolution as f64 / rate;
        }
        out
    }

    // dvs167_scratcher_plays_the_record
    #[test]
    fn scratcher_plays_the_record() {
        // a sample whose frame k holds k / n (a ramp), so the output names the frame played
        let n = 44100usize;
        let ramp: Vec<f32> = (0..n).map(|i| ((i as f64 / n as f64 * 32767.0).round() / 32768.0) as f32).collect();
        let table = prepare_sample_channels(&ramp, Some(&ramp), n, 44100.0).expect("turntable");
        let mut eng = Engine::new();
        eng.set_sample(Some(table));
        eng.set_sample_rate(44100.0);
        warm(1, true);
        eng.set_timecode(1, false);
        let (mut zl, mut zr) = (vec![0.0f32; 256], vec![0.0f32; 256]);
        eng.process(&mut zl, &mut zr, 256); // (the sample takes over at the end of the first block)

        // 2 s of record from 10.25 s: the output is the sample at the record's place (looping every
        // second)
        let sig = make_signal(dvs::format(1).unwrap(), 10.25, 44100 * 2, 44100.0);
        let (mut l, mut r) = (sig.left.clone(), sig.right.clone());
        let mut at = 0;
        while at < l.len() {
            let m = 256.min(l.len() - at);
            eng.process(&mut l[at..at + m], &mut r[at..at + m], m);
            at += m;
        }
        let mut worst = 0.0f64;
        for i in (44100..l.len()).step_by(97) {
            let want = sig.place[i].rem_euclid(1.0);
            let mut diff = (l[i] as f64 - want).abs();
            diff = diff.min(1.0 - diff); // (the loop's seam)
            worst = worst.max(diff);
            assert_eq!(l[i], r[i]); // the sample only: the timecode input is not passed
        }
        assert!(worst < 0.003, "worst {worst}");
        let back = sig.place.last().unwrap().rem_euclid(1.0);
        assert!((eng.position() as f64 - back).abs() < 0.003);

        // the needle lifts (silence): the place stops, the last frame holds 0.1 s then fades to
        // nothing in ~0.3 s
        let (mut sl, mut sr) = (vec![0.0f32; 44100], vec![0.0f32; 44100]);
        let mut at = 0;
        while at < 44100 {
            let m = 256.min(44100 - at);
            eng.process(&mut sl[at..at + m], &mut sr[at..at + m], m);
            at += m;
        }
        assert!(sl[100].abs() > 0.0);
        assert_eq!(sl[30000], 0.0);
    }

    // dvs167_riaa_preamp
    #[test]
    fn riaa_preamp() {
        // FL's RIAA preamp: y = 20 x − 20 z₁ x₋₁ + (p₁ + p₂) y₋₁ − p₁ p₂ y₋₂ (an impulse shows it)
        let rate = 44100.0f64;
        let p1 = (-1.0 / (rate * 0.00318)).exp();
        let p2 = (-1.0 / (rate * 7.5e-5)).exp();
        let z1 = (-1.0 / (rate * 3.18e-4)).exp();
        let mut eng = Engine::new();
        let ramp = vec![0.0f32; 1000];
        eng.set_sample(prepare_sample_channels(&ramp, Some(&ramp), ramp.len(), 44100.0));
        eng.set_sample_rate(rate);
        eng.set_timecode(6, true); // (a type LYNX does not decode: the preamp still runs, the platter stays silent)
        let (mut l, mut r) = (vec![0.0f32; 64], vec![0.0f32; 64]);
        eng.process(&mut l, &mut r, 64);
        let mut x = vec![0.0f32; 64];
        let mut y = vec![0.0f32; 64];
        x[0] = 0.001;
        eng.process(&mut x, &mut y, 64);
        assert_eq!(x[0], 0.0); // the output is the (silent) platter, never the input
        // the filter: RIAA playback, about +19.3 dB at 20 Hz and −19.6 dB at 20 kHz around 0 dB at
        // 1 kHz
        let c = riaa_coefficients(rate);
        assert_eq!(c[0], 20.0);
        assert!((c[1] + 20.0 * z1).abs() < 1e-12);
        assert!((c[2] + p1 + p2).abs() < 1e-12);
        assert!((c[3] - p1 * p2).abs() < 1e-12);
        let gain_db = |hz: f64| {
            let zr = (-2.0 * std::f64::consts::PI * hz / rate).cos();
            let zi = (-2.0 * std::f64::consts::PI * hz / rate).sin();
            // (c0 + c1 z) / (1 + c2 z + c3 z²) with z on the unit circle
            let (nr, ni) = (c[0] + c[1] * zr, c[1] * zi);
            let z2r = zr * zr - zi * zi;
            let z2i = 2.0 * zr * zi;
            let (dr, di) = (1.0 + c[2] * zr + c[3] * z2r, c[2] * zi + c[3] * z2i);
            let num = (nr * nr + ni * ni).sqrt();
            let den = (dr * dr + di * di).sqrt();
            20.0 * (num / den).log10()
        };
        let reference = gain_db(1000.0);
        assert!((gain_db(20.0) - reference - 19.3).abs() < 0.5);
        assert!(gain_db(10000.0) - reference < -12.0);
    }
}

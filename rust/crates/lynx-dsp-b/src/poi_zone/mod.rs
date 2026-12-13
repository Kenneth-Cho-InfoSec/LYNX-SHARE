//! FL Studio's PoiZone. Port of `src/core/PoiZone.{h,cpp}` (REA_rodada44).
//!
//! The engine keeps the plugin's raw saved state ("SSLF" + "Ver4"/"Ver3" + 156 floats) and renders it: per
//! 64-sample chunk the parameter smoothers, the voice pool at 8x oversampling, the decimator, the gate, the
//! shelves, chorus, tape delay and the arpeggiator. Every operation keeps the C++ float/double types and order.

mod engine;
mod fx;
mod plugin;

pub use engine::{Engine, Voice, VOICE_COUNT};
pub use fx::{Biq, Chorus, Delay, Gate, Shelf, Tape, TapeBuf};
pub use plugin::{Plugin, Slot};

use std::sync::OnceLock;

use crate::host_slide::{fmax, fmax64, fmin, fmin64};

pub const PARAM_COUNT: usize = 156;
pub const MOD_WHEEL_PARAM: i32 = 157;
pub const BEND_WHEEL_PARAM: i32 = 158;

const TINY_F: f32 = 9.99999972e-10;

/// the DLL's denormal guard
#[inline]
pub fn fl(x: f32) -> f32 {
    if x < TINY_F && x > -TINY_F { 0.0 } else { x }
}
#[inline]
pub fn lcg(s: u32) -> u32 {
    s.wrapping_mul(0x0bb38435).wrapping_add(0x3619636b)
}
/// the DLL's powf behaves as the correctly rounded power of the two floats
#[inline]
pub fn powf32(a: f32, b: f32) -> f32 {
    (a as f64).powf(b as f64) as f32
}
#[inline]
pub fn clampf(x: f32, lo: f32, hi: f32) -> f32 {
    if x <= lo { lo } else if x >= hi { hi } else { x }
}
#[inline]
pub fn u01(r: u32) -> f32 {
    r as f32 * 2.32830644e-10
}
/// cvttsd2si: truncation toward zero; out of range or NaN -> INT_MIN
#[inline]
pub fn i32_(x: f64) -> i32 {
    if x.is_nan() || x >= 2147483648.0 || x < -2147483648.0 { i32::MIN } else { x as i32 }
}
pub fn f32_from(p: &[u8]) -> f32 {
    f32::from_le_bytes([p[0], p[1], p[2], p[3]])
}

/// "SSLF" + u32 + tag + 156 x f32 (+ name); tags "Ver4", "Ver3" (and the demo variants "EDV4"/"EDV3").
/// Returns the parameter count when the state is usable.
pub fn state_header(s: &[u8]) -> Option<usize> {
    if s.len() < 16 || &s[0..4] != b"SSLF" {
        return None;
    }
    let tag = u32::from_le_bytes([s[8], s[9], s[10], s[11]]);
    if tag != 0x56657234 && tag != 0x56657233 && tag != 0x56344445 && tag != 0x56334445 {
        return None;
    }
    Some(((s.len() - 12) / 4).min(PARAM_COUNT))
}

pub fn state_usable(state: &[u8]) -> bool {
    state_header(state).is_some()
}

pub fn param_offset(state: &[u8], index: i32) -> i32 {
    let Some(n) = state_header(state) else { return -1 };
    if index < 0 || index as usize >= n {
        return -1;
    }
    12 + 4 * index
}

pub fn param(state: &[u8], index: i32) -> Option<f32> {
    let o = param_offset(state, index);
    if o < 0 {
        return None;
    }
    Some(f32_from(&state[o as usize..]))
}

pub fn vel_from_init_vol(iv: f64) -> i32 {
    let x = iv as f32 * 10.0 + 1.0;
    let v = ((x as f64).ln() as f32 * 0.328458726) * 127.0;
    i32_(v as f64).clamp(0, 127)
}

/// the engine's constructor values (§1.3): "SSLF" + size + "Ver4" + 156 floats (the MIDI-controller slots -1)
pub fn default_state() -> Vec<u8> {
    let mut s = vec![0u8; 12 + 4 * PARAM_COUNT];
    s[0..4].copy_from_slice(b"SSLF");
    let size = (s.len() - 8) as u32;
    s[4..8].copy_from_slice(&size.to_le_bytes());
    s[8..12].copy_from_slice(b"4reV");
    for i in 0..PARAM_COUNT {
        let v = if (0x51..0x51 + 0x4a).contains(&i) { -1.0 } else { Engine::default_param(i as i32) };
        s[12 + 4 * i..16 + 4 * i].copy_from_slice(&v.to_le_bytes());
    }
    s
}

// ----------------------------------------------------------------------------------------------- parameters
#[derive(Clone, Debug, PartialEq)]
pub struct EngineParam {
    pub index: i32,
    pub name: String,
    pub low: f32,
    pub high: f32,
    pub stepped: bool,
}

impl EngineParam {
    pub fn normalised(&self, raw: f32) -> f32 {
        if self.high > self.low {
            if raw <= self.low {
                0.0
            } else if raw >= self.high {
                1.0
            } else {
                (raw - self.low) / (self.high - self.low)
            }
        } else {
            0.0
        }
    }
    pub fn raw(&self, value01: f32) -> f32 {
        let v = if value01 <= 0.0 { 0.0 } else if value01 >= 1.0 { 1.0 } else { value01 };
        let r = self.low + v * (self.high - self.low);
        if self.stepped {
            let r = r + if r >= 0.0 { 0.5 } else { -0.5 };
            r as i32 as f32
        } else {
            r
        }
    }
}

pub fn find_engine_param(table: &[EngineParam], index: i32) -> Option<&EngineParam> {
    table.iter().find(|p| p.index == index)
}

pub fn poizone_params() -> &'static [EngineParam] {
    static TABLE: OnceLock<Vec<EngineParam>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut t: Vec<EngineParam> = Vec::new();
        let mut add = |index: i32, name: &str, low: f32, high: f32, stepped: bool| {
            t.push(EngineParam { index, name: name.to_string(), low, high, stepped });
        };

        // REA_rodada44 §1.3
        add(0, "Osc A shape", 0.0, 1.0, true);
        add(1, "Osc A pulse width", 0.0, 1.0, false);
        add(2, "Sync", 0.0, 1.0, true);
        add(3, "Ring mod", 0.0, 1.0, true);
        add(4, "Osc B shape", 0.0, 1.0, true);
        add(5, "Osc B pulse width", 0.0, 1.0, false);
        add(6, "Osc B semitones", 0.0, 1.0, false);
        add(7, "Osc B detune", 0.0, 1.0, false);
        add(8, "Osc balance", 0.0, 1.0, false);
        add(9, "Noise", 0.0, 1.0, false);
        add(10, "Mod env amount", 0.0, 1.0, false);
        add(11, "Mod env attack", 0.0, 1.0, false);
        add(12, "Mod env decay", 0.0, 1.0, false);
        add(13, "Mod env sustain", 0.0, 1.0, false);
        add(14, "Mod env release", 0.0, 1.0, false);
        add(15, "Gain", 0.0, 1.0, false);
        add(16, "Fine", 0.0, 1.0, false);
        add(17, "Transpose", 0.0, 1.0, false);
        add(18, "Cutoff", 0.0, 1.0, false);
        add(19, "Resonance", 0.0, 1.0, false);
        add(20, "Key tracking", 0.0, 1.0, false);
        add(21, "Velocity tracking", 0.0, 1.0, false);
        add(22, "Amp attack", 0.0, 1.0, false);
        add(23, "Amp decay", 0.0, 1.0, false);
        add(24, "Amp sustain", 0.0, 1.0, false);
        add(25, "Amp release", 0.0, 1.0, false);
        add(26, "LFO amount", 0.0, 1.0, false);
        add(27, "LFO retrigger", 0.0, 1.0, true);
        add(28, "LFO rate", 0.0, 1.0, false);
        add(29, "Unison detune", 0.0, 1.0, false);
        add(30, "Unison pan", 0.0, 1.0, false);
        add(31, "Delay on", 0.0, 1.0, true);
        add(32, "Delay time L", 0.0, 1.0, false);
        add(33, "Delay time R", 0.0, 1.0, false);
        add(34, "Delay feedback", 0.0, 1.0, false);
        add(35, "Delay modulation", 0.0, 1.0, false);
        add(36, "Delay low cut", 0.0, 1.0, false);
        add(37, "Delay high cut", 0.0, 1.0, false);
        add(38, "Delay wet", 0.0, 1.0, false);
        add(39, "Chorus on", 0.0, 1.0, true);
        add(40, "Chorus rate", 0.0, 1.0, false);
        add(41, "Chorus depth", 0.0, 1.0, false);
        add(42, "Chorus wet", 0.0, 1.0, false);
        add(43, "Mod wheel amount", 0.0, 1.0, false);
        add(44, "Mono", 0.0, 1.0, true);
        add(45, "Octaver", 0.0, 1.0, true);
        add(46, "Glide time", 0.0, 1.0, false);
        add(47, "Gate mix", 0.0, 1.0, false);
        add(48, "Gate smooth", 0.0, 1.0, false);
        for i in 0..16 {
            add(49 + i, &format!("Gate step {}", i + 1), 0.0, 1.0, false);
        }
        add(65, "Mod env destination", 0.0, 1.0, false);
        add(66, "Filter mode", 0.0, 1.0, false);
        add(67, "LFO destination", 0.0, 1.0, false);
        add(68, "LFO shape", 0.0, 1.0, false);
        add(69, "Arpeggiator mode", 0.0, 1.0, false);
        add(70, "Arpeggiator range", 0.0, 1.0, false);
        add(71, "Mod wheel destination", 0.0, 1.0, false);
        add(72, "Glide held", 0.0, 1.0, true);
        add(73, "Glide static", 0.0, 1.0, true);
        add(75, "Unison voices", 0.0, 6.0, true);
        add(76, "Polyphony", 0.0, 63.0, true);
        add(77, "Arpeggiator speed", 0.0, 6.0, true);
        add(78, "Bend range", 0.0, 23.0, true);
        add(79, "Gate speed", 0.0, 6.0, true);
        add(80, "LFO sync", 0.0, 10.0, true);
        add(MOD_WHEEL_PARAM, "Mod wheel", 0.0, 1.0, false);
        add(BEND_WHEEL_PARAM, "Pitch bend", 0.0, 1.0, false);
        t
    })
}

// ------------------------------------------------------------------------------------------------ the wheels
/// the channel's modelParams { mod wheel, pitch bend } (empty: 0 and the centre ½)
pub fn wheels_of(model_params: &[f32]) -> (f32, f32) {
    let at = |i: usize, none: f32| -> f32 {
        match model_params.get(i) {
            Some(&v) if v.is_finite() => v.clamp(0.0, 1.0),
            _ => none,
        }
    };
    (at(0, 0.0), at(1, 0.5))
}

pub fn set_wheel(model_params: &mut Vec<f32>, index: i32, raw: f32) -> bool {
    if index != MOD_WHEEL_PARAM && index != BEND_WHEEL_PARAM {
        return false;
    }
    let (mw, pb) = wheels_of(model_params);
    *model_params = vec![mw, pb];
    let v = if raw.is_finite() {
        raw.clamp(0.0, 1.0)
    } else if index == MOD_WHEEL_PARAM {
        0.0
    } else {
        0.5
    };
    model_params[if index == MOD_WHEEL_PARAM { 0 } else { 1 }] = v;
    true
}

// ------------------------------------------------------------------------------------------ reference render
/// One note for the reference renderer (drives the engine like the round-44 Python model).
#[derive(Clone, Copy, Debug)]
pub struct RefNote {
    pub start: i32,
    pub key: i32,
    pub init_vol: f64,
    pub final_vol: f64,
    pub final_pan: f64,
    pub pitch_cents: f64,
    pub release: i32, // sample of the note-off (-1: held)
}

impl Default for RefNote {
    fn default() -> Self {
        Self { start: 0, key: 60, init_vol: 1.0, final_vol: 1.0, final_pan: 0.0, pitch_cents: 0.0, release: -1 }
    }
}

/// Renders like the reference model: the plugin is created at 44 100 Hz, the state is loaded, then the rate is
/// set (the engine resets only if it differs), host blocks of `block` samples split at every event, chunks of 64,
/// host pan law A when `pan_law` (else L = R = Final.Vol), tempo `bpm`, max-polyphony event value `max_poly`
/// (0 -> 64). Interleaved stereo float samples (2*length); empty if the state is unusable.
pub fn render_reference(
    state: &[u8],
    notes: &[RefNote],
    sample_rate: f64,
    length: i32,
    block: i32,
    bpm: f64,
    max_poly: i32,
    pan_law: bool,
) -> Vec<f32> {
    if state_header(state).is_none() || length <= 0 {
        return Vec::new();
    }
    let mut plugin = Plugin::default();
    plugin.pan_law = pan_law;
    plugin.init(state, sample_rate, max_poly);
    plugin.eng.tempo = bpm;
    let mut evs: Vec<i32> = Vec::new();
    for nt in notes {
        evs.push(nt.start);
        if nt.release >= 0 {
            evs.push(nt.release);
        }
    }
    let block = block.max(1);
    let mut out = vec![0.0f32; 2 * length as usize];
    let mut l = vec![0.0f32; block as usize];
    let mut r = vec![0.0f32; block as usize];
    let mut n0 = 0;
    while n0 < length {
        // events at this sample in the model's order: sorted by sample, (on, off) per note in list order
        for nt in notes {
            if nt.start == n0 {
                plugin.note_on(nt.key, nt.init_vol, nt.final_vol, nt.final_pan, nt.pitch_cents);
            }
            if nt.release == n0 {
                plugin.note_off(nt.key.clamp(0, 127));
            }
        }
        let mut ln = block.min(length - n0);
        for e in &evs {
            if n0 < *e && *e < n0 + ln {
                ln = *e - n0;
            }
        }
        for x in l[..ln as usize].iter_mut() {
            *x = 0.0;
        }
        for x in r[..ln as usize].iter_mut() {
            *x = 0.0;
        }
        plugin.render(&mut l[..ln as usize], &mut r[..ln as usize], ln as usize, -1.0);
        for j in 0..ln as usize {
            out[2 * (n0 as usize + j)] = l[j];
            out[2 * (n0 as usize + j) + 1] = r[j];
        }
        n0 += ln;
    }
    out
}

#[cfg(test)]
mod tests;

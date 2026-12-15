//! The Harmless engine parameter table and the pure `EngineParam` conversions
//! of `src/core/ModelParamsSynths.cpp` / `src/core/EngineParams.h`: every knob
//! and combo of `harmlessEngineParams`, its raw range, and the 0…1 ↔ raw and
//! unit conversions the editors and automation clips use.
//!
//! Not ported: the `Table` get/set hooks (they need a `ChannelDef`).
//! See `PORTING.md`.

use crate::harmless::{harmless_default_model_params, HARMLESS_CUSTOM_FLAG_INDEX, HARMLESS_PARAM_COUNT};

/// One automatable engine parameter (`EngineParam`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EngineParam {
    /// the engine's own parameter number
    pub index: i32,
    /// unique within the engine, English
    pub name: &'static str,
    /// raw range stored in the state
    pub low: f32,
    pub high: f32,
    /// whole numbers only
    pub stepped: bool,
    pub unit_low: i32,
    pub unit_high: i32,
}

impl EngineParam {
    pub fn has_units(&self) -> bool {
        self.unit_high > self.unit_low
    }

    /// The 0…1 parameter the engine reads in whole units, truncated and clamped.
    pub fn unit_of(&self, raw: f32) -> i32 {
        let v = (self.unit_high - self.unit_low) as f32 * raw + self.unit_low as f32;
        let u = if v.is_nan() {
            self.unit_low
        } else if v >= 2147483647.0 {
            self.unit_high
        } else if v <= -2147483647.0 {
            self.unit_low
        } else {
            v as i32
        };
        u.clamp(self.unit_low, self.unit_high)
    }

    /// The raw value whose unit is `unit` (the middle of its interval).
    pub fn raw_of_unit(&self, unit: i32) -> f32 {
        let unit = unit.clamp(self.unit_low, self.unit_high);
        let target = unit as f64 + if unit >= 0 { 0.5 } else { -0.5 };
        let x = ((target - self.unit_low as f64) / (self.unit_high - self.unit_low) as f64) as f32;
        if x <= 0.0 {
            0.0
        } else if x >= 1.0 {
            1.0
        } else {
            x
        }
    }

    pub fn unit_string(&self, unit: i32) -> String {
        unit.to_string()
    }

    /// The raw value as 0…1 over the parameter's range.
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

    /// The raw value of a 0…1 parameter (rounded for stepped ones).
    pub fn raw(&self, value01: f32) -> f32 {
        let v = if value01 <= 0.0 { 0.0 } else if value01 >= 1.0 { 1.0 } else { value01 };
        let r = self.low + v * (self.high - self.low);
        if self.stepped {
            (r + if r >= 0.0 { 0.5 } else { -0.5 }) as i32 as f32
        } else {
            r
        }
    }
}

/// The parameter of `index` in a table sorted by index (`findEngineParam`).
pub fn find_engine_param(table: &[EngineParam], index: i32) -> Option<&EngineParam> {
    let mut lo = 0;
    let mut hi = table.len();
    while lo < hi {
        let mid = (lo + hi) / 2;
        if table[mid].index < index {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    table.get(lo).filter(|p| p.index == index)
}

/// The Harmless controls (`harmlessEngineParams`), sorted by index: the 100
/// knobs, then the 7 combos at 100…106.
pub const HARMLESS_ENGINE_PARAMS: &[EngineParam] = &[
    EngineParam { index: 0, name: "Phase randomness", low: -1000.0, high: 1000.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 1, name: "Low harmonics protection", low: 0.0, high: 1024.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 2, name: "Sub harmonic 1", low: 0.0, high: 2048.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 3, name: "Sub harmonic 3", low: 0.0, high: 2048.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 4, name: "Sub harmonic 4", low: 0.0, high: 2048.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 5, name: "Timbre EQ band 1", low: -1024.0, high: 1024.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 6, name: "Timbre EQ band 2", low: -1024.0, high: 1024.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 7, name: "Timbre EQ band 3", low: -1024.0, high: 1024.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 8, name: "Timbre EQ band 4", low: -1024.0, high: 1024.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 9, name: "Timbre EQ band 5", low: -1024.0, high: 1024.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 10, name: "Timbre EQ band 6", low: -1024.0, high: 1024.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 11, name: "Harmonic mask 1", low: 0.0, high: 1000.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 12, name: "Harmonic mask 2", low: 0.0, high: 1000.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 13, name: "Harmonic mask 3", low: 0.0, high: 1000.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 14, name: "Harmonic mask 4", low: 0.0, high: 1000.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 15, name: "Harmonic mask 5", low: 0.0, high: 1000.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 16, name: "Harmonic mask 6", low: 0.0, high: 1000.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 17, name: "Harmonic mask 7", low: 0.0, high: 1000.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 18, name: "Harmonic mask 8", low: 0.0, high: 1000.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 19, name: "Harmonic mask 9", low: 0.0, high: 1000.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 20, name: "Harmonic mask 10", low: 0.0, high: 1000.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 21, name: "Harmonic mask 11", low: 0.0, high: 1000.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 22, name: "Harmonic mask 12", low: 0.0, high: 1000.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 23, name: "Harmonic mask mix", low: 0.0, high: 1000.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 24, name: "Mask mix LFO amount", low: -1000.0, high: 1000.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 25, name: "Stereo tremolo depth", low: 0.0, high: 1000.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 26, name: "Volume attack", low: 0.0, high: 1000.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 27, name: "Volume decay", low: 0.0, high: 1000.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 28, name: "Volume release", low: 0.0, high: 1000.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 29, name: "Velocity to attack", low: 0.0, high: 1.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 30, name: "Release velocity to release", low: 0.0, high: 1.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 31, name: "Pluck decay", low: 0.0, high: 1000.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 32, name: "Velocity to pluck decay", low: 0.0, high: 1.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 33, name: "Alternate pluck mode", low: 0.0, high: 1.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 34, name: "Pluck uses harmonic mask", low: 0.0, high: 1.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 35, name: "Pluck only on release", low: 0.0, high: 1.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 36, name: "Master volume", low: 0.0, high: 2000.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 37, name: "Velocity to volume", low: 0.0, high: 1.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 38, name: "Master pitch", low: -2400.0, high: 2400.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 39, name: "Detuning", low: -2400.0, high: 2400.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 40, name: "Grittiness", low: -1000.0, high: 1000.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 41, name: "Vibrato depth", low: 0.0, high: 1000.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 42, name: "Pitch LFO amount", low: -1000.0, high: 1000.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 43, name: "Portamento", low: 0.0, high: 1.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 44, name: "Monophonic", low: 0.0, high: 1.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 45, name: "Portamento time", low: -1000.0, high: 1000.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 46, name: "Velocity to portamento time", low: 0.0, high: 1.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 47, name: "Adaptive filter envelope", low: 0.0, high: 1.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 48, name: "Filter env attack", low: 0.0, high: 1000.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 49, name: "Filter env decay", low: 0.0, high: 1000.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 50, name: "Filter env attack slope", low: -1000.0, high: 1000.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 51, name: "Filter env decay slope", low: -1000.0, high: 1000.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 52, name: "Filter env amount", low: -1000.0, high: 1000.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 53, name: "Velocity to filter env amount", low: 0.0, high: 1.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 54, name: "Filter frequency", low: 0.0, high: 8192.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 55, name: "Filter scale", low: 0.0, high: 1.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 56, name: "Filter width", low: 0.0, high: 1000.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 57, name: "Key to filter frequency", low: -2000.0, high: 2000.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 58, name: "Filter LFO amount", low: -1000.0, high: 1000.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 59, name: "Resonance amount", low: 0.0, high: 1000.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 60, name: "Resonance scale", low: 0.0, high: 1.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 61, name: "Resonance offset", low: -2400.0, high: 2400.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 62, name: "Resonance self-oscillation", low: 0.0, high: 2048.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 63, name: "Adaptive resonance width", low: 0.0, high: 1.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 64, name: "Track filter frequency motion", low: 0.0, high: 1.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 65, name: "Unison order", low: 1.0, high: 9.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 66, name: "Unison panning", low: 0.0, high: 128.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 67, name: "Unison pitch thickness", low: 0.0, high: 256.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 68, name: "Unison phase", low: 0.0, high: 128.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 69, name: "Unison variation", low: 0.0, high: 128.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 70, name: "Unison type", low: 0.0, high: 2.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 71, name: "Phaser mix", low: 0.0, high: 1000.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 72, name: "Phaser scale", low: 0.0, high: 1.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 73, name: "Phaser width", low: 0.0, high: 10000.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 74, name: "Phaser width LFO amount", low: -1000.0, high: 1000.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 75, name: "Phaser offset", low: 0.0, high: 999.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 76, name: "Phaser offset LFO amount", low: -1000.0, high: 1000.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 77, name: "Phaser motion speed", low: -8000.0, high: 8000.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 78, name: "Key to phaser offset", low: -2000.0, high: 2000.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 79, name: "Harmonizer mix", low: 0.0, high: 1000.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 80, name: "Harmonizer width", low: 0.0, high: 1000.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 81, name: "Harmonizer width LFO amount", low: -1000.0, high: 1000.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 82, name: "Velocity to harmonizer width", low: 0.0, high: 1.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 83, name: "Harmonizer strength", low: 0.0, high: 1024.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 84, name: "Harmonizer type", low: 0.0, high: 4.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 85, name: "Harmonizer position", low: 0.0, high: 3.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 86, name: "LFO shape", low: 0.0, high: 13.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 87, name: "Global LFO", low: 0.0, high: 1.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 88, name: "LFO attack", low: 0.0, high: 1000.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 89, name: "LFO speed", low: -8000.0, high: 8000.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 90, name: "Chorus type", low: 0.0, high: 9.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 91, name: "Chorus mix", low: 0.0, high: 1000.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 92, name: "Delay type", low: 0.0, high: 3.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 93, name: "Delay input level", low: 0.0, high: 1000.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 94, name: "Delay feedback", low: 0.0, high: 900.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 95, name: "Delay time", low: 0.0, high: 384.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 96, name: "Reverb type", low: 0.0, high: 6.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 97, name: "Reverb wet level", low: 0.0, high: 1000.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 98, name: "Compression level", low: 0.0, high: 1000.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 99, name: "Velocity to unison pitch thickness", low: 0.0, high: 1.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 100, name: "Filter type", low: 0.0, high: 16.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 101, name: "Resonance type", low: 0.0, high: 8.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 102, name: "Phaser type", low: 0.0, high: 9.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 103, name: "Compression type", low: 0.0, high: 4.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 104, name: "Timbre color", low: 0.0, high: 11.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 105, name: "Threaded", low: 0.0, high: 1.0, stepped: true, unit_low: 0, unit_high: 0 },
    EngineParam { index: 106, name: "High quality", low: 0.0, high: 1.0, stepped: true, unit_low: 0, unit_high: 0 },
];

/// The Harmless parameter table (`harmlessEngineParams`).
pub fn harmless_engine_params() -> &'static [EngineParam] {
    HARMLESS_ENGINE_PARAMS
}

/// The Harmless parameter of `index` (`findEngineParam`).
pub fn harmless_param(index: i32) -> Option<&'static EngineParam> {
    find_engine_param(HARMLESS_ENGINE_PARAMS, index)
}

/// The Harmless parameter named `name`.
pub fn harmless_param_by_name(name: &str) -> Option<&'static EngineParam> {
    HARMLESS_ENGINE_PARAMS.iter().find(|p| p.name == name)
}

/// Reads a parameter from a channel's model parameters (`harmlessGet`):
/// nothing for an index outside the raw knobs, the default patch for an
/// empty list (a channel saved before parameters were kept), nothing for a
/// short list, `low` for a non-finite stored value.
pub fn harmless_get(params: &[f32], p: &EngineParam) -> Option<f32> {
    if p.index < 0 || p.index >= HARMLESS_CUSTOM_FLAG_INDEX as i32 {
        return None;
    }
    if params.is_empty() {
        return Some(harmless_default_model_params()[p.index as usize]);
    }
    if params.len() < HARMLESS_PARAM_COUNT {
        return None;
    }
    let v = params[p.index as usize];
    Some(if v.is_finite() { v } else { p.low })
}

/// Writes a parameter into a channel's model parameters (`harmlessSet`): an
/// empty list first becomes the default patch, the value is rounded.
pub fn harmless_set(params: &mut Vec<f32>, p: &EngineParam, raw: f32) -> bool {
    if p.index < 0 || p.index >= HARMLESS_CUSTOM_FLAG_INDEX as i32 {
        return false;
    }
    if params.is_empty() {
        *params = harmless_default_model_params();
    }
    if params.len() < HARMLESS_PARAM_COUNT {
        return false;
    }
    params[p.index as usize] = raw.round();
    true
}

/// The raw value of parameter `index` (`rawValue`).
pub fn raw_value(params: &[f32], index: i32) -> Option<f32> {
    harmless_get(params, harmless_param(index)?)
}

/// Writes a raw value (already clamped to the parameter's range) (`setRawValue`).
pub fn set_raw_value(params: &mut Vec<f32>, index: i32, raw: f32) -> bool {
    let Some(p) = harmless_param(index) else {
        return false;
    };
    if !raw.is_finite() {
        return false;
    }
    harmless_set(params, p, p.raw(p.normalised(raw)))
}

/// The parameter as 0…1 (`value01`).
pub fn value01(params: &[f32], index: i32) -> Option<f32> {
    let p = harmless_param(index)?;
    let raw = raw_value(params, index)?;
    Some(p.normalised(raw))
}

/// Writes a 0…1 value (`setValue01`).
pub fn set_value01(params: &mut Vec<f32>, index: i32, value: f32) -> bool {
    let Some(p) = harmless_param(index) else {
        return false;
    };
    value.is_finite() && set_raw_value(params, index, p.raw(value))
}

/// A get hook (`Table::get`): the channel's model parameters, the parameter.
pub type ModelGet = fn(&[f32], &EngineParam) -> Option<f32>;
/// A set hook (`Table::set`).
pub type ModelSet = fn(&mut Vec<f32>, &EngineParam, f32) -> bool;

/// One engine's parameter table with its state hooks (`modelparams::Table`).
#[derive(Clone, Copy)]
pub struct ModelTable {
    pub params: &'static [EngineParam],
    pub get: Option<ModelGet>,
    pub set: Option<ModelSet>,
}

/// The Harmless table (`harmlessModelTable`).
pub const HARMLESS_MODEL_TABLE: ModelTable = ModelTable {
    params: HARMLESS_ENGINE_PARAMS,
    get: Some(harmless_get),
    set: Some(harmless_set),
};

/// The channel fields the parameter dispatch reads: its engine kind (the C++
/// `InstrumentKind` integer) and its model parameters.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ModelChannel {
    pub instrument: i32,
    pub model_params: Vec<f32>,
}

/// The registered engine tables, a caller view of `ModelParamList.inc`
/// (`(InstrumentKind, Table)` pairs).
#[derive(Clone, Copy)]
pub struct ModelParamTables<'a> {
    pub tables: &'a [(i32, ModelTable)],
}

impl<'a> ModelParamTables<'a> {
    pub fn new(tables: &'a [(i32, ModelTable)]) -> Self {
        Self { tables }
    }

    /// The table of an engine (`tableOf`).
    pub fn table_of(&self, kind: i32) -> Option<&'a ModelTable> {
        self.tables.iter().find(|(k, _)| *k == kind).map(|(_, t)| t)
    }

    /// The parameter of an engine by index (`find`).
    pub fn find(&self, kind: i32, index: i32) -> Option<&'a EngineParam> {
        find_engine_param(self.table_of(kind)?.params, index)
    }

    /// The parameter of an engine by name (`findByName`).
    pub fn find_by_name(&self, kind: i32, name: &str) -> Option<&'a EngineParam> {
        self.table_of(kind)?.params.iter().find(|p| p.name == name)
    }

    /// The raw value of a parameter (`rawValue`).
    pub fn raw_value(&self, channel: &ModelChannel, index: i32) -> Option<f32> {
        let t = self.table_of(channel.instrument)?;
        let p = find_engine_param(t.params, index)?;
        t.get?(channel.model_params.as_slice(), p)
    }

    /// Writes a raw value (`setRawValue`): refused for an unknown parameter,
    /// no set hook or a non-finite value; clamped through normalised/raw.
    pub fn set_raw_value(&self, channel: &mut ModelChannel, index: i32, raw: f32) -> bool {
        let Some(t) = self.table_of(channel.instrument) else {
            return false;
        };
        let Some(p) = find_engine_param(t.params, index) else {
            return false;
        };
        let Some(set) = t.set else {
            return false;
        };
        if !raw.is_finite() {
            return false;
        }
        set(&mut channel.model_params, p, p.raw(p.normalised(raw)))
    }

    /// The parameter as 0…1 (`value01`).
    pub fn value01(&self, channel: &ModelChannel, index: i32) -> Option<f32> {
        let p = self.find(channel.instrument, index)?;
        let raw = self.raw_value(channel, index)?;
        Some(p.normalised(raw))
    }

    /// Writes a 0…1 value (`setValue01`).
    pub fn set_value01(&self, channel: &mut ModelChannel, index: i32, value: f32) -> bool {
        let Some(p) = self.find(channel.instrument, index) else {
            return false;
        };
        value.is_finite() && self.set_raw_value(channel, index, p.raw(value))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parameter_table_matches_the_cpp() {
        // harmlessEngineParams(): 100 knobs + 7 combos, sorted by index
        assert_eq!(harmless_engine_params().len(), 107);
        assert!(HARMLESS_ENGINE_PARAMS.iter().all(|p| (p.index as usize) < HARMLESS_PARAM_COUNT));
        for (i, p) in HARMLESS_ENGINE_PARAMS.iter().enumerate() {
            assert_eq!(p.index, i as i32);
        }
        let p = harmless_param(0).unwrap();
        assert_eq!((p.name, p.low, p.high, p.stepped), ("Phase randomness", -1000.0, 1000.0, true));
        let p = harmless_param(65).unwrap();
        assert_eq!((p.name, p.low, p.high), ("Unison order", 1.0, 9.0));
        let p = harmless_param(100).unwrap();
        assert_eq!((p.name, p.low, p.high), ("Filter type", 0.0, 16.0));
        assert_eq!(harmless_param(104).unwrap().name, "Timbre color");
        assert_eq!(harmless_param(106).unwrap().name, "High quality");
        assert_eq!(harmless_param(107), None);
        assert_eq!(harmless_param(-1), None);
        assert_eq!(harmless_param_by_name("Volume attack").unwrap().index, 26);
        assert_eq!(harmless_param_by_name("Nope"), None);
        // every index is unique
        for i in 1..HARMLESS_ENGINE_PARAMS.len() {
            assert_ne!(HARMLESS_ENGINE_PARAMS[i - 1].index, HARMLESS_ENGINE_PARAMS[i].index);
        }
    }

    #[test]
    fn channel_dispatch_matches_the_cpp() {
        // two engines: Harmless with hooks, one with a table but no hooks
        let bare = ModelTable { params: HARMLESS_ENGINE_PARAMS, get: None, set: None };
        let tables = [(3, HARMLESS_MODEL_TABLE), (7, bare)];
        let d = ModelParamTables::new(&tables);
        assert_eq!(d.table_of(3).unwrap().params.len(), 107);
        assert!(d.table_of(4).is_none());
        assert_eq!(d.find(3, 26).unwrap().name, "Volume attack");
        assert!(d.find(7, 26).is_some());
        assert!(d.find(4, 26).is_none());
        assert_eq!(d.find_by_name(3, "Unison order").unwrap().index, 65);
        assert!(d.find_by_name(3, "Nope").is_none());
        // rawValue / setRawValue through the hooks
        let defaults = harmless_default_model_params();
        let mut c = ModelChannel { instrument: 3, model_params: defaults.clone() };
        assert_eq!(d.raw_value(&c, 26), Some(defaults[26]));
        assert_eq!(d.raw_value(&c, 107), None);
        assert!(d.set_raw_value(&mut c, 26, 500.0));
        assert_eq!(c.model_params[26], 500.0);
        assert_eq!(d.value01(&c, 26), Some(0.5));
        assert!(d.set_value01(&mut c, 26, 0.25));
        assert_eq!(c.model_params[26], 250.0);
        assert!(!d.set_raw_value(&mut c, 26, f32::NAN));
        assert!(!d.set_raw_value(&mut c, 107, 1.0));
        // an engine without hooks: reads nothing, writes nothing
        let mut b = ModelChannel { instrument: 7, model_params: defaults.clone() };
        assert_eq!(d.raw_value(&b, 26), None);
        assert!(!d.set_raw_value(&mut b, 26, 1.0));
        assert_eq!(d.value01(&b, 26), None);
        assert!(!d.set_value01(&mut b, 26, 0.5));
        // an unknown engine
        let mut u = ModelChannel { instrument: 4, model_params: defaults };
        assert_eq!(d.raw_value(&u, 26), None);
        assert!(!d.set_raw_value(&mut u, 26, 1.0));
        assert_eq!(d.value01(&u, 26), None);
        assert!(!d.set_value01(&mut u, 26, 0.5));
    }

    #[test]
    fn table_get_set_hooks_match_the_cpp() {
        // C++ harmlessGet / harmlessSet with defaults default[i] = i·10 + 1
        let p0 = HARMLESS_ENGINE_PARAMS[0];
        let p5 = HARMLESS_ENGINE_PARAMS[5];
        let p106 = HARMLESS_ENGINE_PARAMS[106];
        let mut out107 = p0;
        out107.index = 107;
        let d = harmless_default_model_params();
        assert_eq!(harmless_get(&[], &p0), Some(d[0]));
        assert_eq!(harmless_get(&[], &p106), Some(d[106]));
        assert_eq!(harmless_get(&[], &out107), None);
        assert_eq!(harmless_get(&[1.0; 10], &p5), None);
        let mut full = d.clone();
        full[5] = f32::NAN;
        assert_eq!(harmless_get(&full, &p5), Some(p5.low));
        full[5] = 12.5;
        assert_eq!(harmless_get(&full, &p5), Some(12.5));
        // set: an empty list becomes the whole default patch, the value is rounded
        let mut e: Vec<f32> = Vec::new();
        assert!(harmless_set(&mut e, &p5, 7.4));
        assert_eq!(e.len(), HARMLESS_PARAM_COUNT);
        assert_eq!(e[5], 7.0);
        assert!(harmless_set(&mut e, &p5, -7.5));
        assert_eq!(e[5], -8.0); // std::round: half away from zero
        assert_eq!(e[4], d[4]); // the rest untouched
        assert!(!harmless_set(&mut vec![1.0; 10], &p5, 3.0));
        assert!(!harmless_set(&mut e, &out107, 3.0));
        // the table wrappers
        assert_eq!(raw_value(&[], 26), Some(d[26]));
        assert_eq!(raw_value(&[], 107), None);
        let mut v = d.clone();
        v[26] = 500.0;
        assert_eq!(value01(&v, 26), Some(0.5));
        assert_eq!(value01(&v, 107), None);
        assert!(!set_raw_value(&mut v, 26, f32::NAN));
        assert!(set_raw_value(&mut v, 26, 99999.0)); // clamped through normalised/raw
        assert_eq!(v[26], 1000.0);
        assert!(!set_raw_value(&mut v, 107, 0.0));
        let mut w: Vec<f32> = Vec::new();
        assert!(set_value01(&mut w, 26, 0.5));
        assert_eq!(w[26], 500.0);
        assert!(set_value01(&mut w, 65, 0.25));
        assert_eq!(w[65], 3.0);
        assert!(!set_value01(&mut w, 65, f32::INFINITY));
        assert!(!set_value01(&mut w, 107, 0.5));
    }

    #[test]
    fn engine_param_conversions_match_the_cpp() {
        let p = harmless_param(26).unwrap(); // Volume attack 0…1000
        assert_eq!(p.normalised(500.0), 0.5);
        assert_eq!(p.normalised(-1.0), 0.0);
        assert_eq!(p.normalised(5000.0), 1.0);
        assert_eq!(p.raw(0.25), 250.0);
        assert_eq!(p.raw(-1.0), 0.0);
        assert_eq!(p.raw(2.0), 1000.0);
        // a stepped range rounds to whole numbers
        let p = harmless_param(65).unwrap(); // Unison order 1…9
        for (x, want) in [(-1.0, 1.0), (0.0, 1.0), (0.25, 3.0), (0.5, 5.0), (1.0, 9.0), (2.0, 9.0)] {
            assert_eq!(p.raw(x), want, "{x}");
        }
        let p = harmless_param(102).unwrap(); // Phaser type 0…9
        for (x, want) in [(-1.0, 0.0), (0.0, 0.0), (0.25, 2.0), (0.5, 5.0), (1.0, 9.0), (2.0, 9.0)] {
            assert_eq!(p.raw(x), want, "{x}");
        }
        // normalised() of every table entry at the C++ test raws
        let raws = [-2000.0f32, -0.5, 0.0, 0.5, 1.0, 2.5, 999.0, 4096.0];
        for p in HARMLESS_ENGINE_PARAMS {
            for raw in raws {
                let got = p.normalised(raw);
                let want = if p.high > p.low {
                    if raw <= p.low {
                        0.0
                    } else if raw >= p.high {
                        1.0
                    } else {
                        (raw - p.low) / (p.high - p.low)
                    }
                } else {
                    0.0
                };
                assert_eq!(got, want, "{} {raw}", p.name);
            }
        }
        // no Harmless entry has units (unitLow == unitHigh)
        for p in HARMLESS_ENGINE_PARAMS {
            assert!(!p.has_units(), "{}", p.name);
            assert_eq!(p.unit_of(0.5), 0);
            // no unit span: the C++ divides by zero, giving +inf, clamped to 1
            assert_eq!(p.raw_of_unit(0), 1.0);
            assert_eq!(p.unit_string(3), "3");
        }
    }
}

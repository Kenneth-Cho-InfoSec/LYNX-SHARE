//! FL's Frequency Shifter front end — the pure part of `src/core/FreqShifterFl.{h,cpp}`: FL's saved
//! state (record 0xD5: i32 version ≤ 4, then 10 i32 controls, an i32 flags word and an i32
//! side-chain track), the control ↔ slot-parameter laws and the parameter texts.
//! The audio engine stays in the DSP crates.
//!
//! Parameters (`EffectKind::FlFrequencyShifter`) are FL's controls over their range,
//! value = (raw − min) / (max − min):
//!   [0] Mix 0…10000   [1] Type 0…2 (HQ shifter, shifter, ring modulator)
//!   [2] Frequency −70000…70000   [3] L/R phase offset 0…10000   [4] L shape 0…10000
//!   [5] R shape 0…10000   [6] Feedback 0…10000   [7] Mono↔Stereo 0…10000
//!   [8] Range 0…2 (20 kHz, 200 Hz, tempo)   [9] Left phase offset 0…10000

use lynx_core::song::mixer::{EffectKind, EffectSlot};

pub const NUM_PARAMS: usize = 10;
pub const RAW_MIN: [i32; NUM_PARAMS] = [0, 0, -70000, 0, 0, 0, 0, 0, 0, 0];
pub const RAW_MAX: [i32; NUM_PARAMS] = [10000, 2, 70000, 10000, 10000, 10000, 10000, 10000, 2, 10000];
/// A new instance's raw controls: mix, type, frequency, L/R offset, L/R shape, feedback,
/// mono/stereo, range, left phase offset.
pub const RAW_DEFAULT: [i32; NUM_PARAMS] = [10000, 1, 70000, 0, 10000, 10000, 5000, 10000, 1, 5000];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct State {
    pub raw: [i32; NUM_PARAMS],
}
impl Default for State {
    fn default() -> Self {
        Self { raw: RAW_DEFAULT }
    }
}

fn i32_at(d: &[u8], at: usize) -> Option<i32> {
    if at + 4 > d.len() {
        return None;
    }
    Some(i32::from_le_bytes(d[at..at + 4].try_into().unwrap()))
}

/// FL's saved state: i32 version (≤ 4), then the 10 controls, each clamped to min…max.
/// Shorter states are unreadable.
pub fn parse(d: &[u8]) -> Option<State> {
    if d.len() < 4 + 4 * NUM_PARAMS {
        return None;
    }
    if i32_at(d, 0)? > 4 {
        return None;
    }
    let mut raw = [0; NUM_PARAMS];
    for k in 0..NUM_PARAMS {
        raw[k] = i32_at(d, 4 + 4 * k)?.clamp(RAW_MIN[k], RAW_MAX[k]);
    }
    Some(State { raw })
}

/// FL: `toParams` — value = (raw − min) / (max − min) (in double, stored as f32).
pub fn to_params(s: &State, p: &mut [f32]) {
    for k in 0..NUM_PARAMS {
        p[k] = ((s.raw[k] - RAW_MIN[k]) as f64 / (RAW_MAX[k] - RAW_MIN[k]) as f64) as f32;
    }
}

/// FL: the inverse of `toParams` (the engine's raw reconstruction): min + lround(clamp(v) · range).
pub fn from_params(p: &[f32]) -> State {
    let mut raw = [0; NUM_PARAMS];
    for k in 0..NUM_PARAMS {
        raw[k] = RAW_MIN[k]
            + (p[k].clamp(0.0, 1.0) as f64 * (RAW_MAX[k] - RAW_MIN[k]) as f64).round() as i32;
    }
    State { raw }
}

/// FL's frequency law for the text: s = 2v − 1; 0 at s = 0, else ±0.1 · 2^(17.60964·|s|) Hz
/// (the 20 kHz range law the parameter text reports).
pub fn frequency_hz(v01: f32) -> f64 {
    let v = v01.clamp(0.0, 1.0);
    let s = 2.0f32 * v - 1.0f32;
    if s == 0.0 {
        0.0
    } else {
        (if s < 0.0 { -0.1 } else { 0.1 }) * (17.60964f64 * (s as f64).abs()).exp2()
    }
}

/// FL: `paramText`.
pub fn param_text(param: i32, v01: f32) -> String {
    let v = v01.clamp(0.0, 1.0);
    match param {
        0 => format!("{:.0}%", v as f64 * 100.0),
        1 => {
            if v < 1.0f32 / 3.0f32 {
                "Frequency shifter HQ".to_string()
            } else if v < 2.0f32 / 3.0f32 {
                "Frequency shifter".to_string()
            } else {
                "Ring modulator".to_string()
            }
        }
        2 => format!("{:.1} Hz (20 kHz range)", frequency_hz(v)),
        3 => format!("{:.0}°", v as f64 * 90.0),
        6 => format!("{:+.0}%", (2.0f32 * v - 1.0f32) as f64 * 100.0),
        8 => {
            if v < 1.0f32 / 3.0f32 {
                "20 kHz".to_string()
            } else if v < 2.0f32 / 3.0f32 {
                "200 Hz".to_string()
            } else {
                "Tempo".to_string()
            }
        }
        9 => {
            let a = v as f64 + 0.5;
            let deg = a * 360.0 - if a >= 1.0 { 360.0 } else { 0.0 };
            format!("{:.0}°", deg)
        }
        _ => format!("{:.0}%", v as f64 * 100.0),
    }
}

/// FL's import (REA_rodada154 §4): "Frequency Shifter" on its exact kind when the state is
/// readable (the caller keeps its generic shifter for an unreadable state).
pub fn from_fl(plugin_name: &str, state: &[u8]) -> Option<EffectSlot> {
    if plugin_name != "Frequency Shifter" {
        return None;
    }
    let s = parse(state)?;
    let mut slot = crate::fl_effects::make_effect_slot(EffectKind::FlFrequencyShifter);
    to_params(&s, &mut slot.params);
    Some(slot)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state_of(version: i32, raw: &[i32]) -> Vec<u8> {
        let mut d = Vec::with_capacity((raw.len() + 1) * 4);
        d.extend_from_slice(&version.to_le_bytes());
        for r in raw {
            d.extend_from_slice(&r.to_le_bytes());
        }
        d
    }

    #[test]
    fn import_matches_fl_tests_cpp() {
        // tests.cpp (fl_round15_effects_convert_known_values): "+800 Hz", 100% wet.
        let words = [4, 10000, 0, 51542, 0, 10000, 10000, 5000, 10000, 0, 5000, 0, 0];
        let slot = from_fl("Frequency Shifter", &state_of(words[0], &words[1..])).unwrap();
        assert_eq!(slot.kind, EffectKind::FlFrequencyShifter);
        assert!((slot.params[0] - 1.0f32).abs() < 1e-6);
        assert_eq!(slot.params[1], 0.0);
        assert!((slot.params[2] - (51542.0f32 + 70000.0) / 140000.0).abs() < 1e-6);
        // a truncated state imports nothing here (the generic shifter catches it in effectFromFl)
        assert!(from_fl("Frequency Shifter", &state_of(4, &[10000, 0])).is_none());
    }

    #[test]
    fn parse_clamps_and_versions() {
        assert!(parse(&state_of(5, &RAW_DEFAULT)).is_none());
        assert!(parse(&state_of(4, &RAW_DEFAULT[..9])).is_none());
        let mut raw = RAW_DEFAULT;
        raw[2] = 999_999;
        raw[0] = -4;
        let s = parse(&state_of(0, &raw)).unwrap(); // version 0 is read (only > 4 is rejected)
        assert_eq!(s.raw[2], 70000);
        assert_eq!(s.raw[0], 0);
        let s = parse(&state_of(-1, &RAW_DEFAULT)).unwrap();
        assert_eq!(s.raw, RAW_DEFAULT);
    }

    #[test]
    fn params_roundtrip() {
        let s = State { raw: [2500, 1, -12345, 3333, 10000, 0, 5000, 9999, 2, 5000] };
        let mut p = [0.0f32; NUM_PARAMS];
        to_params(&s, &mut p);
        assert_eq!(from_params(&p), s);
        assert_eq!(p[2], (-12345 + 70000) as f32 / 140000.0f32);
        // the defaults land on the effect's named defaults
        let mut p = [0.0f32; NUM_PARAMS];
        to_params(&State::default(), &mut p);
        assert_eq!(p[0], 1.0);
        assert_eq!(p[1], 0.5);
        assert_eq!(p[2], 1.0);
        assert_eq!(p[8], 0.5);
    }

    #[test]
    fn param_texts_match_fl() {
        // tests.cpp (fl_frequency_shifter_matches_fl_engine): the type at 1.0 is the ring modulator.
        assert_eq!(param_text(1, 1.0), "Ring modulator");
        assert_eq!(param_text(1, 0.0), "Frequency shifter HQ");
        assert_eq!(param_text(1, 0.5), "Frequency shifter");
        assert_eq!(param_text(0, 0.25), "25%");
        assert_eq!(param_text(4, 1.0), "100%"); // the default case is a plain percentage
        assert_eq!(param_text(3, 1.0), "90°");
        assert_eq!(param_text(2, 0.5), "0.0 Hz (20 kHz range)");
        assert_eq!(param_text(2, 1.0), "20000.0 Hz (20 kHz range)"); // 0.1 · 2^17.60964 ≈ 20 kHz
        assert_eq!(param_text(2, 0.0), "-20000.0 Hz (20 kHz range)");
        assert_eq!(param_text(6, 1.0), "+100%");
        assert_eq!(param_text(6, 0.0), "-100%");
        assert_eq!(param_text(6, 0.5), "+0%");
        assert_eq!(param_text(8, 0.0), "20 kHz");
        assert_eq!(param_text(8, 0.5), "200 Hz");
        assert_eq!(param_text(8, 1.0), "Tempo");
        assert_eq!(param_text(9, 0.0), "180°");
        assert_eq!(param_text(9, 0.5), "0°");
        assert_eq!(param_text(9, 1.0), "180°");
        // values clamp into 0…1 first
        assert_eq!(param_text(0, 1.7), "100%");
        assert_eq!(param_text(0, -0.2), "0%");
    }

    #[test]
    fn frequency_law() {
        assert_eq!(frequency_hz(0.5), 0.0);
        assert!((frequency_hz(1.0) - 20000.0).abs() < 200.0); // the top of the 20 kHz range
        assert!((frequency_hz(0.0) + 20000.0).abs() < 200.0);
        assert!(frequency_hz(0.75) > 0.0 && frequency_hz(0.25) < 0.0);
        // the +800 Hz case from tests.cpp: raw 51542 in the 20 kHz range
        let v = (51542f32 + 70000.0) / 140000.0;
        assert!((frequency_hz(v) - 800.0).abs() < 2.0, "{}", frequency_hz(v));
    }
}

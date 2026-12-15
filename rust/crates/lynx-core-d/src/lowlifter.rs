//! FL's Low Lifter front end — the pure part of `src/core/LowLifterFl.{h,cpp}`: FL's saved state
//! (record 0xD5: i32 version, exactly 6, + 15 i32 controls + UI bytes), the control ↔
//! slot-parameter laws, the engine values the front end sends, and the parameter texts.
//! The Faust audio engine stays in the DSP crates.
//!
//! Parameters (`EffectKind::FlLowLifter`) are FL's controls over their range, value = raw / max:
//!   [0] On 0/1   [1] Dry/Wet 0…10000   [2] Low band gain 0…10000 (−120…+12 dB)
//!   [3] Slope 0…10000 (−60…0 dB)   [4] Look-ahead 0/1   [5] Invert polarity 0/1
//!   [6] Pre gain 0…10000 (0…18 dB)   [7] Diffuser mix 0…10000   [8] Diffuser depth (−0.99…0.99)
//!   [9] High band gain (−120…0 dB)   [10] Crossover 0…10000 (20…120 Hz)
//!   [11] Low cut 0…10000 (20…120 Hz)   [12] Multiband 0/1   [13] High band on 0/1   [14] Low band on 0/1
//! Hidden parameters after the named ones (round 190mm) carry the psycho-acoustic bass law.

use lynx_core::song::mixer::{EffectKind, EffectSlot};

pub const NUM_PARAMS: usize = 15;
pub const RAW_MAX: [i32; NUM_PARAMS] = [1, 10000, 10000, 10000, 1, 1, 10000, 10000, 10000, 10000, 10000, 10000, 1, 1, 1];
/// A new instance (FL's "Default" preset).
pub const RAW_DEFAULT: [i32; NUM_PARAMS] = [1, 10000, 4999, 6993, 1, 0, 4998, 0, 5000, 10000, 8920, 0, 0, 1, 1];

/// Hidden parameter indices (after the named ones): the psycho-acoustic bass law
/// (`bassFreq` is log 16…1000 Hz; the level values are (dB + 72) / 96, 0 = off).
pub mod bass_law {
    pub const LAW: usize = 15;
    pub const MAXX: usize = 16;
    pub const FREQ: usize = 17;
    pub const INPUT: usize = 18;
    pub const ORIG: usize = 19;
    pub const HARM: usize = 20;
    pub const OUT: usize = 21;
    pub const END: usize = 22;
}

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

/// FL (round 190mm): `(dB + 72) / 96` clamped to [1e-4, 1], and 0 at or below −71.9 dB.
pub fn bass_level_value(db: f64) -> f32 {
    if db <= -71.9 {
        0.0
    } else {
        (((db + 72.0) / 96.0) as f32).clamp(1.0e-4, 1.0)
    }
}

/// FL (round 190mm): the inverse, −200 (off) at v ≤ 0, else clamp(v) · 96 − 72.
pub fn bass_level_db(v: f32) -> f64 {
    if v <= 0.0 {
        -200.0
    } else {
        (v as f64).clamp(0.0, 1.0) * 96.0 - 72.0
    }
}

/// FL (round 190mm): log(Hz clamped ≥ 16, over 16) / log(1000/16), clamped to [1e-4, 1].
pub fn bass_freq_value(hz: f64) -> f32 {
    (((hz.max(16.0) / 16.0).ln() / (1000.0f64 / 16.0).ln()) as f32).clamp(1.0e-4, 1.0)
}

/// FL (round 190mm): 16 · (1000/16)^clamp(v) Hz.
pub fn bass_freq_hz(v: f32) -> f64 {
    16.0 * (1000.0f64 / 16.0).powf((v as f64).clamp(0.0, 1.0))
}

/// FL's saved state: i32 version (must be exactly 6), then the 15 controls, each clamped to
/// 0…rawMax. Shorter states are unreadable.
pub fn parse(d: &[u8]) -> Option<State> {
    if d.len() < 4 + 4 * NUM_PARAMS {
        return None;
    }
    if i32_at(d, 0)? != 6 {
        return None;
    }
    let mut raw = [0; NUM_PARAMS];
    for k in 0..NUM_PARAMS {
        raw[k] = i32_at(d, 4 + 4 * k)?.clamp(0, RAW_MAX[k]);
    }
    Some(State { raw })
}

/// FL: `toParams` — value = raw / max (in double, stored as f32).
pub fn to_params(s: &State, p: &mut [f32]) {
    for k in 0..NUM_PARAMS {
        p[k] = (s.raw[k] as f64 / RAW_MAX[k] as f64) as f32;
    }
}

/// The engine value the front end sends for control `k` at raw value `v` (dB / Hz / amounts;
/// the switches as their raw). FL's `lerp` curves through x^(1/c) in double.
pub fn engine_value(k: i32, raw: i32) -> f32 {
    let kk = k.clamp(0, NUM_PARAMS as i32 - 1) as usize;
    let x = ((raw as f64) * (1.0 / RAW_MAX[kk] as f64)).clamp(0.0, 1.0) as f32;
    let lerp = |a: f64, b: f64, c: f64| -> f32 {
        let p = if x > 0.0 { ((x as f64).ln() / c).exp() } else { 0.0 };
        (a + (b - a) * p) as f32
    };
    match k {
        1 | 7 => x,
        2 => lerp(-120.0, 12.0, 7.275),
        3 => lerp(-60.0, 0.0, 3.105),
        6 => lerp(0.0, 18.0, 1.0),
        8 => lerp(-0.99, 0.99, 1.0),
        9 => lerp(-120.0, 0.0, 5.0),
        10 | 11 => lerp(20.0, 120.0, 0.498918),
        _ => raw as f32,
    }
}

/// FL: `paramText`. The raw is lround(clamp(v01) · rawMax[clamp(param)]); the switch on the
/// (unclamped) parameter falls through to On/Off outside the named cases.
pub fn param_text(param: i32, v01: f32) -> String {
    let k = param.clamp(0, NUM_PARAMS as i32 - 1) as usize;
    let raw = (v01.clamp(0.0, 1.0) * RAW_MAX[k] as f32).round() as i32;
    match param {
        1 | 7 => format!("{:.0}%", raw as f64 / 100.0),
        2 | 3 | 6 | 9 => format!("{:.1} dB", engine_value(param, raw) as f64),
        8 => format!("{:.2}", engine_value(param, raw) as f64),
        10 | 11 => format!("{:.0} Hz", engine_value(param, raw) as f64),
        _ => {
            if raw != 0 {
                "On".to_string()
            } else {
                "Off".to_string()
            }
        }
    }
}

/// FL's import (REA_rodada154 §5): "Low Lifter" on its exact kind when the state is readable
/// (the caller keeps its generic approximation for an unreadable state).
pub fn from_fl(plugin_name: &str, state: &[u8]) -> Option<EffectSlot> {
    if plugin_name != "Low Lifter" {
        return None;
    }
    let s = parse(state)?;
    let mut slot = crate::fl_effects::make_effect_slot(EffectKind::FlLowLifter);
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
    fn parse_requires_version_6_and_room_for_all_controls() {
        assert!(parse(&state_of(6, &RAW_DEFAULT)).is_some());
        assert!(parse(&state_of(5, &RAW_DEFAULT)).is_none());
        assert!(parse(&state_of(7, &RAW_DEFAULT)).is_none());
        assert!(parse(&state_of(6, &RAW_DEFAULT[..14])).is_none());
        assert!(parse(&[]).is_none());
        // controls clamp into range
        let mut raw = RAW_DEFAULT;
        raw[1] = 99_999;
        raw[2] = -5;
        let s = parse(&state_of(6, &raw)).unwrap();
        assert_eq!(s.raw[1], 10000);
        assert_eq!(s.raw[2], 0);
    }

    #[test]
    fn defaults_and_to_params() {
        let mut p = [0.0f32; NUM_PARAMS];
        to_params(&State::default(), &mut p);
        assert_eq!(p[0], 1.0);
        assert_eq!(p[1], 1.0);
        assert!((p[2] - 0.4999).abs() < 1e-6);
        assert!((p[10] - 0.892).abs() < 1e-6);
        assert_eq!(p[13], 1.0);
        assert_eq!(p[4], 1.0);
        assert_eq!(p[5], 0.0);
    }

    #[test]
    fn param_texts_match_fl_tests_cpp() {
        // tests.cpp (fl_low_lifter_matches_fl_engine): crossover at 0.775 is "80 Hz",
        // slope at 0.721 is "-6.0 dB".
        assert_eq!(param_text(10, 0.775), "80 Hz");
        assert_eq!(param_text(3, 0.721), "-6.0 dB");
        assert_eq!(param_text(1, 0.5), "50%");
        assert_eq!(param_text(7, 1.0), "100%");
        assert_eq!(param_text(8, 0.5), "0.00");
        assert_eq!(param_text(8, 1.0), "0.99");
        assert_eq!(param_text(0, 1.0), "On");
        assert_eq!(param_text(0, 0.4), "Off"); // lround(0.4 · 1) = 0
        assert_eq!(param_text(4, 0.6), "On"); // lround(0.6 · 1) = 1
        // an out-of-range parameter still takes the On/Off default, with its index clamped for the raw
        assert_eq!(param_text(99, 1.0), "On");
        assert_eq!(param_text(-1, 0.0), "Off");
    }

    #[test]
    fn engine_values_at_the_ends() {
        assert_eq!(engine_value(1, 5000), 0.5);
        assert!((engine_value(2, 0) - -120.0).abs() < 1e-4);
        assert!((engine_value(2, 10000) - 12.0).abs() < 1e-3);
        assert!((engine_value(3, 10000) - 0.0).abs() < 1e-3);
        assert!((engine_value(9, 10000) - 0.0).abs() < 1e-3);
        assert!((engine_value(10, 0) - 20.0).abs() < 1e-4);
        assert!((engine_value(10, 10000) - 120.0).abs() < 1e-2);
        assert_eq!(engine_value(0, 1), 1.0);
        assert_eq!(engine_value(12, 0), 0.0);
        // an out-of-range control index clamps for the normalising max but falls to the raw default
        assert_eq!(engine_value(99, 7), 7.0);
    }

    #[test]
    fn bass_law_roundtrips() {
        assert_eq!(bass_level_value(-72.0), 0.0);
        assert_eq!(bass_level_value(-71.9), 0.0);
        assert!((bass_level_db(bass_level_value(-24.0)) - -24.0).abs() < 1e-4);
        assert_eq!(bass_level_db(0.0), -200.0);
        assert_eq!(bass_level_value(-200.0), 0.0);
        assert_eq!(bass_level_value(24.0), 1.0); // clamped
        // the value passes through an f32 parameter, so the round trip is f32-accurate, not exact
        assert!(((bass_freq_hz(bass_freq_value(100.0)) - 100.0) / 100.0).abs() < 1e-6);
        assert!((bass_freq_hz(0.0) - 16.0).abs() < 1e-12);
        assert!((bass_freq_hz(1.0) - 1000.0).abs() < 1e-9);
        assert_eq!(bass_freq_value(1.0), 1.0e-4f32.min(1.0).max(1.0e-4)); // clamped low end (raw log is 0)
    }

    #[test]
    fn from_fl_imports_exact_kind() {
        // tests.cpp (REA_rodada154 §5 cases): version 6 + the 15 raw controls (+ UI padding).
        let raw: [i32; 15] = [1, 7506, 5000, 3277, 1, 0, 6757, 5053, 9608, 10000, 7778, 5281, 1, 1, 1];
        let mut d = state_of(6, &raw);
        d.extend_from_slice(&[0u8; 18]);
        let slot = from_fl("Low Lifter", &d).unwrap();
        assert_eq!(slot.kind, EffectKind::FlLowLifter);
        assert!((slot.params[1] - 0.7506).abs() < 1e-6);
        assert!((slot.params[3] - 0.3277).abs() < 1e-6);
        assert!(from_fl("low lifter", &d).is_none()); // FL's import matches the spelling exactly
        assert!(from_fl("Low Lifter", &state_of(5, &raw)).is_none());
        assert!(from_fl("Low Lifter", &state_of(6, &raw[..3])).is_none());
    }
}

//! FL's Pitch Shifter front end — the pure part of `src/core/PitchShifterFl.{h,cpp}`: FL's saved
//! state (record 0xD5: 75 bytes for version 7, 69 for version 6 — version, 13 parameters, a
//! formant-correction knob copy, the tempo-sync byte, engine and detector, then version 7's
//! spectrum speed and display bytes), the knob ↔ slot-parameter laws and the parameter texts.
//! The two audio engines stay in the DSP crates.
//!
//! Slot parameters (`EffectKind::FlPitchShifter`): [0…12] = FL's 13 knobs as
//! (raw − min) / range, [13] engine (≥ 0.5 = granular), [14] accurate detector,
//! [15] delay tempo sync.

use lynx_core::song::mixer::{EffectKind, EffectSlot};

pub const NUM_PARAMS: usize = 16;
pub const KNOB_PARAMS: usize = 13;
pub const RAW_MIN: [i32; KNOB_PARAMS] = [-1200, -1200, 0, 0, 2000, 100, 0, 0, 1, 0, 0, 0, 0];
pub const RAW_MAX: [i32; KNOB_PARAMS] = [1200, 1200, 2, 2400, 15000, 500, 100, 100, 768, 100, 3, 65536, 3];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct State {
    pub version: i32,
    /// 0 pitch (cents), 1 formant (cents), 2 analysis channel, 3 mix, 4 grain duration,
    /// 5 grain density, 6 jitter, 7 random, 8 delay, 9 delay feedback, 10 delay mode,
    /// 11 formant correction, 12 pitch mode.
    pub params: [i32; KNOB_PARAMS],
    pub tempo_sync: bool,
    pub engine: i32,   // 0 = PSOLA ("FFT"), 1 = granular
    pub detector: i32, // 0 = fast, 1 = accurate
}
impl Default for State {
    fn default() -> Self {
        Self {
            version: 7,
            params: [0, 0, 0, 2400, 8500, 200, 0, 0, 768, 0, 0, 65536, 0],
            tempo_sync: false,
            engine: 0,
            detector: 0,
        }
    }
}

fn i32_at(d: &[u8], at: usize) -> i32 {
    i32::from_le_bytes([d[at], d[at + 1], d[at + 2], d[at + 3]])
}

/// FL: `rawMin(i)` — 0 outside the 13 knobs.
pub fn raw_min(i: i32) -> i32 {
    if (0..13).contains(&i) {
        RAW_MIN[i as usize]
    } else {
        0
    }
}
/// FL: `rawMax(i)` — 1 outside the 13 knobs.
pub fn raw_max(i: i32) -> i32 {
    if (0..13).contains(&i) {
        RAW_MAX[i as usize]
    } else {
        1
    }
}

/// FL: `normalised` — (raw − min) · (1 / range) in double, clamped to 0…1, as f32
/// (0 outside the 13 knobs).
pub fn normalised(i: i32, raw: i32) -> f32 {
    if !(0..13).contains(&i) {
        return 0.0;
    }
    let (lo, hi) = (RAW_MIN[i as usize], RAW_MAX[i as usize]);
    (((raw - lo) as f64) * (1.0 / (hi - lo) as f64)).clamp(0.0, 1.0) as f32
}

/// FL's saved state: at least 69 bytes, version 6 or 7. The 13 parameters are read unclamped;
/// the engine/detector read as 0/1 flags off their i32s.
pub fn parse(d: &[u8]) -> Option<State> {
    if d.len() < 69 {
        return None;
    }
    let version = i32_at(d, 0);
    if version != 6 && version != 7 {
        return None;
    }
    let mut params = [0; KNOB_PARAMS];
    for k in 0..KNOB_PARAMS {
        params[k] = i32_at(d, 4 + 4 * k);
    }
    Some(State {
        version,
        params,
        tempo_sync: d[60] != 0,
        engine: if i32_at(d, 61) != 0 { 1 } else { 0 },
        detector: if i32_at(d, 65) != 0 { 1 } else { 0 },
    })
}

/// FL: `toParams`.
pub fn to_params(s: &State, p: &mut [f32]) {
    for i in 0..13 {
        p[i] = normalised(i as i32, s.params[i]);
    }
    p[13] = if s.engine == 1 { 1.0 } else { 0.0 };
    p[14] = if s.detector == 1 { 1.0 } else { 0.0 };
    p[15] = if s.tempo_sync { 1.0 } else { 0.0 };
}
/// FL: `fromParams` — min + lround(clamp(v) · range) in double; the switches at ≥ 0.5.
pub fn from_params(p: &[f32]) -> State {
    let mut s = State::default();
    for i in 0..13 {
        let v = p[i].clamp(0.0, 1.0) as f64;
        s.params[i] = RAW_MIN[i] + (v * (RAW_MAX[i] - RAW_MIN[i]) as f64).round() as i32;
    }
    s.engine = if p[13] >= 0.5 { 1 } else { 0 };
    s.detector = if p[14] >= 0.5 { 1 } else { 0 };
    s.tempo_sync = p[15] >= 0.5;
    s
}

/// FL: `paramText`.
pub fn param_text(param: i32, v: f32) -> String {
    if (13..NUM_PARAMS as i32).contains(&param) {
        const NAMES: [[&str; 2]; 3] = [["FFT", "granular"], ["fast", "accurate"], ["off", "on"]];
        return NAMES[(param - 13) as usize][if v >= 0.5 { 1 } else { 0 }].to_string();
    }
    if !(0..13).contains(&param) {
        return String::new();
    }
    let k = param as usize;
    let raw = RAW_MIN[k] + ((v.clamp(0.0, 1.0) as f64) * (RAW_MAX[k] - RAW_MIN[k]) as f64).round() as i32;
    match param {
        0 | 1 => format!("{:+.2} st", raw as f64 / 100.0),
        2 => {
            if raw == 0 {
                "left".to_string()
            } else if raw == 1 {
                "right".to_string()
            } else {
                "left + right".to_string()
            }
        }
        3 => format!("{:.0}%", raw as f64 / 24.0),
        4 => format!("{:.0} ms", raw as f64 / 100.0),
        5 => format!("{raw}%"),
        8 => format!("{:.0} ms", 1.0 + 999.0 * (raw - 1) as f64 / 767.0),
        10 => match raw {
            0 => "off".to_string(),
            1 => "post".to_string(),
            2 => "pre".to_string(),
            _ => "no shift".to_string(),
        },
        11 => format!("{:.0}%", raw as f64 * 100.0 / 65536.0),
        12 => match raw {
            0 => "relative".to_string(),
            1 => "C4".to_string(),
            2 => "C5".to_string(),
            _ => "C6".to_string(),
        },
        _ => format!("{raw}%"),
    }
}

/// FL's import (REA_rodada61): "Pitch Shifter" on its exact kind when the state is readable
/// (the caller keeps its generic pitch shifter otherwise).
pub fn from_fl(plugin_name: &str, state: &[u8]) -> Option<EffectSlot> {
    if plugin_name != "Pitch Shifter" {
        return None;
    }
    let s = parse(state)?;
    let mut slot = crate::fl_effects::make_effect_slot(EffectKind::FlPitchShifter);
    to_params(&s, &mut slot.params);
    Some(slot)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// FL's test-state builder (tests.cpp `pitchShifterTestState`, REA_rodada61).
    fn test_state(p: [i32; 13], engine: i32, detector: i32) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(&7i32.to_le_bytes());
        for v in p {
            b.extend_from_slice(&v.to_le_bytes());
        }
        b.extend_from_slice(&p[11].to_le_bytes());
        b.push(0);
        b.extend_from_slice(&engine.to_le_bytes());
        b.extend_from_slice(&detector.to_le_bytes());
        b.extend_from_slice(&1000i32.to_le_bytes());
        b.push(1);
        b.push(0);
        b
    }

    #[test]
    fn import_matches_fl_test() {
        // tests.cpp (fl_round15_effects_convert_known_values): +12 st at 100% mix.
        let st = test_state([1200, 0, 0, 2400, 8500, 200, 0, 0, 768, 0, 0, 65536, 0], 0, 0);
        assert_eq!(st.len(), 75);
        let slot = from_fl("Pitch Shifter", &st).unwrap();
        assert_eq!(slot.kind, EffectKind::FlPitchShifter);
        assert_eq!(slot.params[0], 1.0);
        assert_eq!(slot.params[3], 1.0);
        // the two engine cases of tests.cpp (pitch_shifter_exact) round-trip through the params
        for (p, engine, detector) in [
            ([500, -300, 2, 1900, 8500, 200, 0, 0, 768, 0, 0, 32768, 0], 0, 1),
            ([-700, 0, 2, 2400, 6000, 300, 30, 20, 200, 40, 1, 65536, 0], 1, 0),
        ] {
            let s = parse(&test_state(p, engine, detector)).unwrap();
            assert_eq!(s.params, p);
            assert_eq!(s.engine, engine);
            assert_eq!(s.detector, detector);
            let mut params = [0.0f32; NUM_PARAMS];
            to_params(&s, &mut params);
            assert_eq!(from_params(&params), s);
        }
    }

    #[test]
    fn parse_versions_and_floor() {
        let mut st = test_state([0; 13], 0, 0);
        assert!(parse(&st[..68]).is_none());
        assert!(parse(&st[..69]).is_some()); // the version-6 length reads too
        st[0..4].copy_from_slice(&6i32.to_le_bytes());
        assert_eq!(parse(&st).unwrap().version, 6);
        st[0..4].copy_from_slice(&5i32.to_le_bytes());
        assert!(parse(&st).is_none());
        st[0..4].copy_from_slice(&8i32.to_le_bytes());
        assert!(parse(&st).is_none());
        // the tempo-sync byte and the engine/detector flags
        let mut st = test_state([0; 13], 0, 0);
        st[60] = 1;
        let s = parse(&st).unwrap();
        assert!(s.tempo_sync);
        assert_eq!(raw_min(3), 0);
        assert_eq!(raw_max(3), 2400);
        assert_eq!(raw_min(99), 0);
        assert_eq!(raw_max(99), 1);
        assert_eq!(normalised(99, 5), 0.0);
        assert_eq!(normalised(0, -1200), 0.0);
        assert_eq!(normalised(0, 1200), 1.0);
        assert_eq!(normalised(0, 9999), 1.0); // clamped
        // defaults round-trip
        let mut p = [0.0f32; NUM_PARAMS];
        to_params(&State::default(), &mut p);
        assert_eq!(from_params(&p), State::default());
    }

    #[test]
    fn param_texts_match_fl_test() {
        // tests.cpp: "+6.00 st" at 0.75 of the pitch knob.
        assert_eq!(param_text(0, 0.75), "+6.00 st");
        assert_eq!(param_text(0, 0.0), "-12.00 st");
        assert_eq!(param_text(1, 1.0), "+12.00 st");
        assert_eq!(param_text(2, 0.0), "left");
        assert_eq!(param_text(2, 0.5), "right");
        assert_eq!(param_text(2, 1.0), "left + right");
        assert_eq!(param_text(3, 1.0), "100%");
        assert_eq!(param_text(4, 0.0), "20 ms");
        assert_eq!(param_text(5, 0.0), "100%");
        assert_eq!(param_text(8, 0.0), "1 ms"); // raw 1: the bottom of the delay range
        assert_eq!(param_text(8, 1.0), "1000 ms");
        assert_eq!(param_text(10, 0.0), "off");
        assert_eq!(param_text(10, 0.5), "pre"); // raw 2 (lround(1.5) = 2)
        assert_eq!(param_text(10, 1.0), "no shift");
        assert_eq!(param_text(11, 0.5), "50%");
        assert_eq!(param_text(12, 0.0), "relative");
        assert_eq!(param_text(12, 1.0), "C6");
        assert_eq!(param_text(6, 0.5), "50%");
        assert_eq!(param_text(13, 0.0), "FFT");
        assert_eq!(param_text(13, 1.0), "granular");
        assert_eq!(param_text(14, 1.0), "accurate");
        assert_eq!(param_text(15, 0.0), "off");
        assert_eq!(param_text(16, 0.0), "");
        assert_eq!(param_text(-1, 0.0), "");
    }
}

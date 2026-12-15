//! FL's Emphasis and Emphasizer front ends: FL's saved state, its controls and the values the
//! front end sends to the engine. Port of the pure part of `src/core/EmphasisFx.{h,cpp}` and
//! `src/core/EmphasizerFx.{h,cpp}` (the DSP engines stay in the DSP crates).
//!
//! Emphasis parameters (`EffectKind::FlEmphasis`) are FL's controls over their range,
//! value = (raw − min) / (max − min):
//!   [0] Bypass 0/1   [1] Delta 0/1   [2] Envelope order 1…4   [3] True peak 0/1   [4] Channel mode 0 L/R, 1 M/S
//!   [5] Mode 0…3 (Versatile / Loud / Transient / Steady)   [6] Input gain 0…10000 (0…+24 dB, linear in dB)
//!   [7] Linking 0…10000 (0…100 %)   [8] Emphasis 0…10000 (0…100 %)   [9] Ceiling 0…10000 (FL's volume curve, 10000 = 0 dB)
//!   [10] Level matching 0/1   [11] Oversampling 0…4 (off, 2×, 4×, 8×, 16×)   [12] Hardness 0…9
//!   [13] Loudness compensation 0/1   [14] Instant recovery 0/1   [15] DC block 0/1

pub const NUM_PARAMS: usize = 16;
pub const RAW_MIN: [i32; NUM_PARAMS] = [0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
pub const RAW_MAX: [i32; NUM_PARAMS] = [1, 1, 4, 1, 1, 3, 10000, 10000, 10000, 10000, 1, 4, 9, 1, 1, 1];
/// A new instance (FL's "Default" preset): 1st order, linking and emphasis 100 %, ceiling −0.2 dB, 4×, hardness 7,
/// instant recovery and DC block on.
pub const RAW_DEFAULT: [i32; NUM_PARAMS] = [0, 0, 1, 0, 0, 0, 0, 10000, 10000, 9912, 0, 2, 7, 0, 1, 1];
/// The engine's parameter index for each control.
pub const ENGINE_INDEX: [i32; NUM_PARAMS] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 25, 26, 27];

/// The plug-in's saved state (record 0xD5): i32 version (≤ 10) · 13 i32 controls · i32 UI page · i32 (v ≥ 7) ·
/// u8 loudness compensation (v ≥ 9) · u8 instant recovery, u8 DC block (v ≥ 10); before version 8 the envelope
/// order is stored 0-based.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct State {
    pub version: i32,
    pub raw: [i32; NUM_PARAMS],
}

impl Default for State {
    fn default() -> Self {
        Self { version: 10, raw: RAW_DEFAULT }
    }
}

fn i32_at(d: &[u8], offset: usize) -> i32 {
    i32::from_le_bytes(d[offset..offset + 4].try_into().unwrap())
}

fn clamp_raw(k: usize, raw: i32) -> i32 {
    raw.clamp(RAW_MIN[k], RAW_MAX[k])
}

pub fn parse(d: &[u8]) -> Option<State> {
    if d.len() < 4 + 13 * 4 {
        return None;
    }
    let mut s = State::default();
    s.version = i32_at(d, 0);
    if !(1..=10).contains(&s.version) {
        return None;
    }
    for k in 0..13 {
        s.raw[k] = i32_at(d, 4 + 4 * k);
    }
    if s.version < 8 {
        // the envelope order was stored 0-based
        s.raw[2] += 1;
    }
    // the three option bytes after the UI fields; a state without them leaves the options off
    let mut o = 4 + 13 * 4 + 4 + if s.version >= 7 { 4 } else { 0 };
    s.raw[13] = 0;
    s.raw[14] = 0;
    s.raw[15] = 0;
    if s.version >= 9 && d.len() > o {
        s.raw[13] = (d[o] != 0) as i32;
        o += 1;
    }
    if s.version >= 10 && d.len() >= o + 2 {
        s.raw[14] = (d[o] != 0) as i32;
        s.raw[15] = (d[o + 1] != 0) as i32;
    }
    for k in 0..NUM_PARAMS {
        s.raw[k] = clamp_raw(k, s.raw[k]);
    }
    Some(s)
}

pub fn to_params(s: &State, params: &mut [f32]) {
    for k in 0..NUM_PARAMS {
        let lo = RAW_MIN[k];
        let hi = RAW_MAX[k];
        params[k] = (((s.raw[k] - lo) as f64) / ((hi - lo) as f64)).clamp(0.0, 1.0) as f32;
    }
}

pub fn raw_value(param: i32, v01: f32) -> i32 {
    let k = param.clamp(0, (NUM_PARAMS - 1) as i32) as usize;
    RAW_MIN[k] + (v01.clamp(0.0, 1.0) as f64 * ((RAW_MAX[k] - RAW_MIN[k]) as f64)).round() as i32
}

/// FL's volume curve (e^(x·ln 11) − 1) / 10 in dB, for a 0…1 control value as f32.
fn volume_curve_db(x: f32) -> f32 {
    let v: f32 = if x == 1.0 {
        1.0
    } else {
        ((((x * 2.39789534f32) as f64).exp() - 1.0) * (0.1f32 as f64)) as f32
    };
    if !(v > 0.0) {
        return f32::NEG_INFINITY;
    }
    ((v as f64).ln() * 0.4342944819032518 * 20.0) as f32
}

/// What the front end sends to the engine for control `k` at raw value `raw` (dB for input gain and ceiling, the
/// amount for linking and emphasis, the 0-based order for the envelope, the raw switch / choice otherwise).
pub fn engine_value(k_in: i32, raw_in: i32) -> f32 {
    let k = k_in.clamp(0, (NUM_PARAMS - 1) as i32) as usize;
    let raw = clamp_raw(k, raw_in);
    // the front end's control value: raw · (1 / 10000) as float for the 0…10000 controls
    let x = (raw as f64 * (1.0 / 10000.0)) as f32;
    match k_in.clamp(0, (NUM_PARAMS - 1) as i32) {
        2 => (raw - 1) as f32,
        6 => (x as f64 * 24.0) as f32,
        7 | 8 => x,
        9 => volume_curve_db(x),
        _ => raw as f32,
    }
}

pub fn param_text(param: i32, v01: f32) -> String {
    let raw = raw_value(param, v01);
    match param {
        0 | 1 | 3 | 10 | 13 | 14 | 15 => {
            if raw != 0 {
                "On".to_string()
            } else {
                "Off".to_string()
            }
        }
        2 | 12 => format!("{}", raw),
        4 => {
            if raw != 0 {
                "M/S".to_string()
            } else {
                "L/R".to_string()
            }
        }
        5 => ["Versatile", "Loud", "Transient", "Steady"][(raw.clamp(0, 3)) as usize].to_string(),
        6 => format!("{:+.1} dB", engine_value(6, raw) as f64),
        7 => format!("{:.0}%", raw as f64 / 100.0),
        8 => {
            if raw == 0 {
                "Off".to_string()
            } else {
                format!("{:.0}%", raw as f64 / 100.0)
            }
        }
        9 => {
            let db = engine_value(9, raw);
            if !db.is_finite() {
                "-inf dB".to_string()
            } else {
                format!("{:.2} dB", db as f64)
            }
        }
        11 => {
            if raw == 0 {
                "Off".to_string()
            } else {
                format!("{}x", 1 << raw)
            }
        }
        _ => String::new(),
    }
}

/// FL's Emphasizer (FL 2025+, the one-knob sibling of Emphasis): the front end over the limiter engine.
///
/// Parameters (`EffectKind::Emphasizer`) are FL's controls over their range, value = raw / max:
///   [0] Input gain 0…10000 (0…+24 dB)   [1] Emphasis 0…10000 (0…100 %, default 5013)
///   [2] Soft clipping 0/1   [3] Level matching 0/1   [4] Bypass 0/1   [5] Output 0…10000 (FL's volume curve, 10000 = 0 dB)
pub mod emphasizer {
    pub const NUM_PARAMS: usize = 6;
    pub const RAW_MAX: [i32; NUM_PARAMS] = [10000, 10000, 1, 1, 1, 10000];
    pub const RAW_DEFAULT: [i32; NUM_PARAMS] = [0, 5013, 0, 0, 0, 10000];

    /// The plug-in's saved state (record 0xD5): i32 version (1 or 2) + 5 (v1) or 6 (v2) i32 controls + u8 loudness meter.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct State {
        pub raw: [i32; NUM_PARAMS],
        pub loudness_meter: bool,
    }

    impl Default for State {
        fn default() -> Self {
            Self { raw: RAW_DEFAULT, loudness_meter: true }
        }
    }

    fn i32_at(d: &[u8], offset: usize) -> i32 {
        i32::from_le_bytes(d[offset..offset + 4].try_into().unwrap())
    }

    pub fn parse(d: &[u8]) -> Option<State> {
        if d.len() < 4 {
            return None;
        }
        let version = i32_at(d, 0);
        if version >= 3 {
            return None;
        }
        let controls = if version < 2 { 5 } else { 6 };
        if d.len() < 4 + 4 * controls {
            return None;
        }
        let mut s = State::default();
        for k in 0..controls {
            s.raw[k] = i32_at(d, 4 + 4 * k);
        }
        // version 1 has no output control: the plug-in keeps the control's default (0 dB)
        if d.len() > 4 + 4 * controls {
            s.loudness_meter = d[4 + 4 * controls] != 0;
        }
        Some(s)
    }

    pub fn to_params(s: &State, params: &mut [f32]) {
        for k in 0..NUM_PARAMS {
            params[k] = ((s.raw[k] as f64) / (RAW_MAX[k] as f64)).clamp(0.0, 1.0) as f32;
        }
    }

    pub fn raw_value(param: i32, v01: f32) -> i32 {
        let k = param.clamp(0, (NUM_PARAMS - 1) as i32) as usize;
        (v01.clamp(0.0, 1.0) * (RAW_MAX[k] as f32)).round() as i32
    }

    /// What the front end sends to the engine for control `k` at raw value `raw` (dB for 0 and 5, the amount for 1,
    /// the raw switch for 2…4).
    pub fn engine_value(k: i32, raw: i32) -> f32 {
        // the front end's control value: raw · (1 / max), clipped to 0…1, as float
        let kc = k.clamp(0, (NUM_PARAMS - 1) as i32) as usize;
        let x = (raw as f64 * (1.0 / (RAW_MAX[kc] as f64))).clamp(0.0, 1.0) as f32;
        match k {
            0 => {
                // 0 + (24 − 0) · x^(1/1), through the run-time's Exp(Ln(x) / 1)
                let p = if x > 0.0 { ((x as f64).ln() / 1.0).exp() } else { 0.0 };
                (24.0 * p) as f32
            }
            1 => x,
            5 => super::volume_curve_db(x),
            _ => raw as f32,
        }
    }

    pub fn param_text(param: i32, v01: f32) -> String {
        let raw = raw_value(param, v01);
        match param {
            0 => format!("{:+.1} dB", engine_value(0, raw) as f64),
            1 => format!("{:.0}%", raw as f64 / 100.0),
            2 => {
                if raw != 0 {
                    "Soft".to_string()
                } else {
                    "Hard".to_string()
                }
            }
            3 | 4 => {
                if raw != 0 {
                    "On".to_string()
                } else {
                    "Off".to_string()
                }
            }
            5 => {
                let db = engine_value(5, raw);
                if !db.is_finite() {
                    "-inf dB".to_string()
                } else {
                    format!("{:.1} dB", db as f64)
                }
            }
            _ => String::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::emphasizer;
    use lynx_core::song::mixer::EffectKind;

    // emphasisState from Emphasis167fTests.inc: i32 version · 13 i32 controls · i32 UI page · i32 (v ≥ 7) · option bytes
    fn emphasis_state(version: i32, raw: [i32; 13], options: &[u8]) -> Vec<u8> {
        let mut d = vec![0u8; 4 + 13 * 4 + 8];
        d[0..4].copy_from_slice(&version.to_le_bytes());
        for (k, v) in raw.iter().enumerate() {
            d[4 + 4 * k..8 + 4 * k].copy_from_slice(&v.to_le_bytes());
        }
        d[60..64].copy_from_slice(&1i32.to_le_bytes());
        if version >= 9 {
            d.extend_from_slice(options);
        }
        d
    }

    // emphasis_state_and_engine_values_match_fl (Emphasis167fTests.inc; the sly layout check is UI-side)
    #[test]
    fn emphasis_state_and_engine_values_match_fl() {
        let def = emphasis_state(10, [0, 0, 1, 0, 0, 0, 0, 10000, 10000, 9912, 0, 2, 7], &[0, 1, 1]);
        let s = super::parse(&def).expect("default preset parses");
        assert_eq!(s.raw, super::RAW_DEFAULT);

        let slot = crate::fl_effects::effect_from_fl("Emphasis", &def, 120.0).expect("slot");
        assert_eq!(slot.kind, EffectKind::FlEmphasis);
        let info = crate::effectinfo::effect_info(EffectKind::FlEmphasis);
        for k in 0..16 {
            assert!(
                (slot.params[k] - info.params[k].default_value).abs() < 1e-6,
                "param {k}: {} vs {}",
                slot.params[k],
                info.params[k].default_value
            );
        }

        // versions before 8 store the envelope order 0-based; before 9 / 10 the option bytes are missing (off)
        let v7 = super::parse(&emphasis_state(7, [0, 0, 0, 0, 0, 0, 0, 10000, 10000, 9912, 0, 2, 7], &[])).unwrap();
        assert_eq!(v7.raw[2], 1);
        assert_eq!((v7.raw[13], v7.raw[14], v7.raw[15]), (0, 0, 0));
        let v9 = super::parse(&emphasis_state(9, [0, 0, 3, 0, 0, 0, 0, 10000, 10000, 9912, 0, 2, 7], &[1, 1, 1])).unwrap();
        assert_eq!(v9.raw[2], 3);
        assert_eq!((v9.raw[13], v9.raw[14], v9.raw[15]), (1, 0, 0));
        assert!(super::parse(&vec![0u8; 20]).is_none());

        // what FL's front end sends to the engine (EXEC: the plug-in's calls logged in the harness)
        assert_eq!(super::engine_value(2, 4), 3.0);
        assert_eq!(super::engine_value(6, 625), 1.5);
        assert_eq!(super::engine_value(6, 2081), 4.9944);
        assert_eq!(super::engine_value(7, 7475), 0.7475);
        assert_eq!(super::engine_value(8, 5033), 0.5033);
        for (raw, bits) in [
            (1000, 0xc1fabac9u32),
            (3000, 0xc19c6707),
            (7000, 0xc0e6e0c7),
            (9500, 0xbf938d0a),
            (9900, 0xbe6ae35b),
            (9912, 0xbe4eabd5),
        ] {
            assert_eq!(super::engine_value(9, raw).to_bits(), bits, "ceiling raw {raw}");
        }
        assert_eq!(super::engine_value(9, 10000), 0.0);
        assert!(super::engine_value(9, 0).is_infinite());

        assert_eq!(super::param_text(5, 1.0), "Steady");
        assert_eq!(super::param_text(11, 1.0), "16x");
        assert_eq!(super::param_text(4, 1.0), "M/S");
        assert_eq!(super::param_text(8, 0.0), "Off");
        assert_eq!(super::param_text(2, 1.0), "4");
    }

    #[test]
    fn emphasis_edges() {
        // out-of-range controls clamp to their raw range; a bogus version is rejected
        let wild = emphasis_state(10, [9, -3, 99, 0, 7, 42, 20000, -1, 10000, 9912, 0, 99, 99], &[5, 0, 2]);
        let s = super::parse(&wild).unwrap();
        assert_eq!(s.raw, [1, 0, 4, 0, 1, 3, 10000, 0, 10000, 9912, 0, 4, 9, 1, 0, 1]);
        assert!(super::parse(&emphasis_state(0, [0; 13], &[])).is_none());
        assert!(super::parse(&emphasis_state(11, [0; 13], &[])).is_none());
        // raw_value round-trips the default state
        let def = emphasis_state(10, [0, 0, 1, 0, 0, 0, 0, 10000, 10000, 9912, 0, 2, 7], &[0, 1, 1]);
        let s = super::parse(&def).unwrap();
        for k in 0..16 {
            assert_eq!(super::raw_value(k as i32, (s.raw[k] - super::RAW_MIN[k]) as f32 / (super::RAW_MAX[k] - super::RAW_MIN[k]) as f32), s.raw[k], "k={k}");
        }
        assert_eq!(super::param_text(9, 0.0), "-inf dB");
        assert_eq!(super::param_text(11, 0.0), "Off");
        assert_eq!(super::param_text(16, 0.5), "");
        // an unreadable Emphasis state keeps the limiter approximation (FlEffects.cpp)
        let slot = crate::fl_effects::effect_from_fl("Emphasis", &[0u8; 8], 120.0);
        assert_eq!(slot.map(|s| s.kind), Some(EffectKind::Limiter));
    }

    fn emphasizer_state(version: i32, raw: &[i32], loudness: Option<u8>) -> Vec<u8> {
        let mut d = version.to_le_bytes().to_vec();
        for v in raw {
            d.extend_from_slice(&v.to_le_bytes());
        }
        if let Some(b) = loudness {
            d.push(b);
        }
        d
    }

    #[test]
    fn emphasizer_state_and_engine_values() {
        // v2 default: emphasis 5013, output 10000, loudness meter on
        let def = emphasizer_state(2, &emphasizer::RAW_DEFAULT, Some(1));
        let s = emphasizer::parse(&def).unwrap();
        assert_eq!(s.raw, emphasizer::RAW_DEFAULT);
        assert!(s.loudness_meter);

        let slot = crate::fl_effects::effect_from_fl("Emphasizer", &def, 120.0).expect("slot");
        assert_eq!(slot.kind, EffectKind::Emphasizer);
        assert!((slot.params[1] - 0.5013).abs() < 1e-6);
        assert_eq!(slot.params[5], 1.0);

        // v1 has five controls and no output: the output keeps its default (0 dB)
        let v1 = emphasizer::parse(&emphasizer_state(1, &[2500, 5000, 1, 0, 1], Some(0))).unwrap();
        assert_eq!(v1.raw, [2500, 5000, 1, 0, 1, 10000]);
        assert!(!v1.loudness_meter);
        let mut p = [0.0f32; 6];
        emphasizer::to_params(&v1, &mut p);
        assert_eq!(p, [0.25, 0.5, 1.0, 0.0, 1.0, 1.0]);

        assert!(emphasizer::parse(&emphasizer_state(3, &[0; 6], None)).is_none());
        assert!(emphasizer::parse(&emphasizer_state(2, &[0; 5], None)).is_none());
        assert!(emphasizer::parse(&[]).is_none());

        // engine values: input gain is linear in dB, emphasis is the amount, output is the volume curve in dB
        assert_eq!(emphasizer::engine_value(0, 0), 0.0);
        assert!((emphasizer::engine_value(0, 5000) - 12.0).abs() < 1e-5);
        assert!((emphasizer::engine_value(0, 10000) - 24.0).abs() < 1e-5);
        assert_eq!(emphasizer::engine_value(1, 7475), 0.7475);
        assert_eq!(emphasizer::engine_value(2, 1), 1.0);
        assert_eq!(emphasizer::engine_value(5, 10000), 0.0);
        assert!(emphasizer::engine_value(5, 0).is_infinite());
        for (raw, bits) in [(1000, 0xc1fabac9u32), (9912, 0xbe4eabd5)] {
            assert_eq!(emphasizer::engine_value(5, raw).to_bits(), bits, "output raw {raw}");
        }

        assert_eq!(emphasizer::param_text(0, 0.5), "+12.0 dB");
        assert_eq!(emphasizer::param_text(1, 0.7475), "75%");
        assert_eq!(emphasizer::param_text(2, 1.0), "Soft");
        assert_eq!(emphasizer::param_text(2, 0.0), "Hard");
        assert_eq!(emphasizer::param_text(3, 1.0), "On");
        assert_eq!(emphasizer::param_text(5, 0.0), "-inf dB");
        assert_eq!(emphasizer::param_text(6, 0.5), "");
    }
}

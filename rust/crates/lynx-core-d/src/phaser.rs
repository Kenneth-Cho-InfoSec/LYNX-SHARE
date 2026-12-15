//! FL's Fruity Phaser front end — the pure part of `src/core/FruityPhaser.{h,cpp}`: FL's saved
//! state (i32 version < 2, then nine i32 controls), its serialisation, the control ↔
//! slot-parameter laws, the sweep-frequency law and the parameter texts. The audio engine
//! stays in the DSP crates.
//!
//! Controls (all from 0; max, a new instance's default):
//!   [0] sweep freq. (5000, 2500)  [1] min depth (1000, 100)  [2] max depth (1000, 800)
//!   [3] freq. range (1024, 0)     [4] stereo (1024, 512)     [5] stages − 1 (22, 7)
//!   [6] feedback (1000, 400)      [7] dry-wet (1024, 512)    [8] out gain (5000, 4000)

use lynx_core::song::mixer::{EffectKind, EffectSlot};

pub const PARAMS: usize = 9;
pub const MAX_STAGES: i32 = 23;
pub type State = [i32; PARAMS]; // raw controls
pub const DEFAULTS: State = [2500, 100, 800, 0, 512, 7, 400, 512, 4000];
pub const RAW_MAX: State = [5000, 1000, 1000, 1024, 1024, 22, 1000, 1024, 5000];

fn i32_at(d: &[u8], at: usize) -> Option<i32> {
    if at + 4 > d.len() {
        return None;
    }
    Some(i32::from_le_bytes(d[at..at + 4].try_into().unwrap()))
}
/// FL: lround(clamp(v01, 0, 1) · hi) — the product in double.
fn raw_from(v01: f32, hi: i32) -> i32 {
    ((v01 as f64).clamp(0.0, 1.0) * hi as f64).round() as i32
}
/// FL: clamp(raw / hi, 0, 1) — in double, stored as f32.
fn norm(raw: i32, hi: i32) -> f32 {
    ((raw as f64) / (hi as f64)).clamp(0.0, 1.0) as f32
}

/// The LFO rate in Hz of a sweep control (0…1) in the small or large frequency range:
/// (exp(4·v) − 1) / (exp(4) − 1) · (2 or 10), the exp of the float product in double.
pub fn sweep_hz(sweep01: f32, large: bool) -> f32 {
    let a = ((sweep01 * 4.0f32) as f64).exp();
    let b = 4.0f64.exp();
    (((a - 1.0) / (b - 1.0)) * if large { 10.0 } else { 2.0 }) as f32
}

/// FL: `sweepText` — the sweep value through the raw/norm round trip, then "%.3f Hz".
pub fn sweep_text(sweep01: f32, large: bool) -> String {
    format!("{:.3} Hz", sweep_hz(norm(raw_from(sweep01, RAW_MAX[0]), RAW_MAX[0]), large) as f64)
}

/// FL's saved state: i32 version (FL reads only versions below 2), then nine i32 controls.
pub fn parse(d: &[u8]) -> Option<State> {
    if d.len() < 4 + 4 * PARAMS || i32_at(d, 0)? >= 2 {
        return None;
    }
    let mut s = [0; PARAMS];
    for i in 0..PARAMS {
        s[i] = i32_at(d, 4 + 4 * i)?;
    }
    Some(s)
}

/// FL: `serialize` — i32 version 1, then the nine raw controls.
pub fn serialize(s: &State) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + 4 * PARAMS);
    out.extend_from_slice(&1i32.to_le_bytes());
    for v in s {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

pub fn to_params(s: &State, p: &mut [f32]) {
    for i in 0..PARAMS {
        p[i] = norm(s[i], RAW_MAX[i]);
    }
}
pub fn from_params(p: &[f32]) -> State {
    let mut s = [0; PARAMS];
    for i in 0..PARAMS {
        s[i] = raw_from(p[i], RAW_MAX[i]);
    }
    s
}
pub fn param_name(param: i32) -> &'static str {
    const NAMES: [&str; PARAMS] = [
        "Sweep freq.", "Min depth", "Max depth", "Freq. range", "Stereo", "Stages", "Feedback", "Dry-wet",
        "Out gain",
    ];
    if (0..PARAMS as i32).contains(&param) {
        NAMES[param as usize]
    } else {
        ""
    }
}

/// FL: `paramText` (case 0 always takes the small sweep range here; the slot-aware formatter
/// in the host knows the range switch).
pub fn param_text(param: i32, value01: f32) -> String {
    let p = param.clamp(0, PARAMS as i32 - 1) as usize;
    let raw = raw_from(value01, RAW_MAX[p]);
    let x = norm(raw, RAW_MAX[p]);
    match p {
        0 => sweep_text(x, false),
        3 => if x > 0.5 { "large".to_string() } else { "small".to_string() },
        4 => format!("{:.0}°", x as f64 * 180.0),
        5 => format!("{}", (raw + 1).clamp(3, MAX_STAGES)),
        7 => format!("{}% wet", 100 - ((x * 100.0f32) as f64).round_ties_even() as i32),
        8 => {
            let g = x as f64 * 2.0;
            if g <= 0.0 {
                "-inf dB".to_string()
            } else {
                format!("{:+.1} dB", 20.0 * g.log10())
            }
        }
        _ => format!("{}%", (100.0 * x as f64).round() as i32),
    }
}

/// FL's import (REA_rodada105_phaser): "Fruity Phaser" on its exact kind when the state is
/// readable (the caller keeps its generic chorus otherwise).
pub fn from_fl(plugin_name: &str, state: &[u8]) -> Option<EffectSlot> {
    if plugin_name != "Fruity Phaser" {
        return None;
    }
    let s = parse(state)?;
    let mut slot = crate::fl_effects::make_effect_slot(EffectKind::FruityPhaser);
    to_params(&s, &mut slot.params);
    Some(slot)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sweep_law_matches_fl_test() {
        // tests.cpp (fruity_phaser_engine)
        assert!((sweep_hz(0.5, false) - 0.238405839f32).abs() < 1.0e-6);
        assert!((sweep_hz(1.0, true) - 10.0).abs() < 1.0e-5);
        assert_eq!(sweep_hz(0.0, false), 0.0);
        assert_eq!(sweep_text(1.0, true), "10.000 Hz");
        assert_eq!(sweep_text(0.0, false), "0.000 Hz");
    }

    #[test]
    fn param_texts_match_fl_test() {
        // tests.cpp formatEffectParam checks for the Phaser
        assert_eq!(param_text(5, 11.0 / 22.0), "12");
        assert_eq!(param_text(5, 0.0), "3");
        assert_eq!(param_text(7, 0.0), "100% wet");
        assert_eq!(param_text(7, 1.0), "0% wet");
        assert_eq!(param_text(8, 0.5), "+0.0 dB");
        assert_eq!(param_text(8, 0.0), "-inf dB");
        assert_eq!(param_text(3, 0.0), "small");
        assert_eq!(param_text(3, 1.0), "large");
        assert_eq!(param_text(4, 0.5), "90°");
        assert_eq!(param_text(1, 0.5), "50%");
        assert_eq!(param_name(0), "Sweep freq.");
        assert_eq!(param_name(9), "");
    }

    #[test]
    fn import_roundtrips_the_fl_test_state() {
        // tests.cpp: this exact state, serialised by FL's own writer, round-trips through the slot.
        let ouch: State = [417, 995, 1000, 0, 1024, 3, 705, 0, 2943];
        let bytes = serialize(&ouch);
        assert_eq!(parse(&bytes).unwrap(), ouch);
        let slot = from_fl("Fruity Phaser", &bytes).unwrap();
        assert_eq!(slot.kind, EffectKind::FruityPhaser);
        assert_eq!(from_params(&slot.params), ouch);
        // version 2 is not read by FL, and neither is a truncated state
        let mut v2 = bytes.clone();
        v2[0] = 2;
        assert!(from_fl("Fruity Phaser", &v2).is_none());
        assert!(from_fl("Fruity Phaser", &bytes[..20]).is_none());
        // defaults round-trip
        let mut p = [0.0f32; PARAMS];
        to_params(&DEFAULTS, &mut p);
        assert_eq!(from_params(&p), DEFAULTS);
    }
}

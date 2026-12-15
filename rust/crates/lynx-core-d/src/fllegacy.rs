//! FL's small legacy Fruity effects — Fruity Phase Inverter, Fruity Center, Fruity Bass Boost,
//! Fruity 7 Band EQ and Fruity Delay (v1) — the pure front-end part of
//! `src/core/FlLegacyFx.{h,cpp}`: FL's saved state (record 0xD5: i32 version ≤ 1, then one i32
//! per control), the control ↔ slot-parameter laws and the parameter texts. The audio engines
//! stay in the DSP crates (`lynx-fx::fl_legacy_fx`).
//!
//! Every parameter is FL's control over its range (value = (raw − min) / (max − min)):
//!   Phase Inverter: [0] Invert 0…1024 (1024): None / Left / Right, a third of the range each.
//!   Center:         [0] On 0/1 (1).
//!   Bass Boost:     [0] Frequency 0…1024 (512: 20…100 Hz in whole Hz), [1] Amount 0…1024 (768).
//!   Delay (v1):     [0] Input 0…1024 (338), [1] Feedback 0…1024 (512), [2] Cutoff 0…1024 (1024),
//!                   [3] Tempo 0…1024 (0 = host; else 60…280 BPM), [4] Time 1…16 sixteenths (3),
//!                   [5] Mode 0…1024 (0): Normal / Inverted stereo / Ping-pong.
//!   7 Band EQ:      [0…6] band gains −1800…1800 (0 = ±0 dB, ±18 dB) at
//!                   63, 250, 500, 1500, 3000, 5000, 8000 Hz.

use lynx_core::song::mixer::{EffectKind, EffectSlot};

pub const PHASE_INVERTER_PARAMS: usize = 1;
pub const CENTER_PARAMS: usize = 1;
pub const BASS_BOOST_PARAMS: usize = 2;
pub const EQ7_PARAMS: usize = 7;
pub const EQ7_BANDS: usize = 7;
pub const DELAY1_PARAMS: usize = 6;

/// The 7 Band EQ's band frequencies (Hz), low shelf, five peaks, high shelf.
pub const EQ7_BAND_HZ: [f32; EQ7_BANDS] = [63.0, 250.0, 500.0, 1500.0, 3000.0, 5000.0, 8000.0];
/// The 7 Band EQ's band bandwidths, as designed by the engine.
pub const EQ7_BAND_BW: [f32; EQ7_BANDS] = [0.5, 2.0, 2.0, 2.0, 1.0, 1.0, 0.5];
/// The 7 Band EQ's band types: 5 = low shelf, 6 = peak, 7 = high shelf.
pub const EQ7_BAND_TYPE: [i32; EQ7_BANDS] = [5, 6, 6, 6, 6, 6, 7];

pub const DELAY1_LO: [i32; DELAY1_PARAMS] = [0, 0, 0, 0, 1, 0];
pub const DELAY1_HI: [i32; DELAY1_PARAMS] = [1024, 1024, 1024, 1024, 16, 1024];
/// A new Delay (v1) instance's raw controls: input, feedback, cutoff, tempo, time, mode.
pub const DELAY1_DEFAULT_RAW: [i32; DELAY1_PARAMS] = [338, 512, 1024, 0, 3, 0];

fn i32_at(d: &[u8], at: usize) -> Option<i32> {
    if at + 4 > d.len() {
        return None;
    }
    Some(i32::from_le_bytes(d[at..at + 4].try_into().unwrap()))
}

/// FL: lo + lround(clamp(v, 0, 1) · (hi − lo)) — `lround` rounds half away from zero.
/// (The C++ computes the product in double from the float value.)
fn raw_from(v: f32, lo: i32, hi: i32) -> i32 {
    lo + ((v as f64).clamp(0.0, 1.0) * (hi - lo) as f64).round() as i32
}

/// FL: clamp((raw − min) / (max − min), 0, 1) in double, stored as f32 (the `toParams` law).
fn norm(raw: i32, lo: i32, hi: i32) -> f32 {
    (((raw - lo) as f64) / ((hi - lo) as f64)).clamp(0.0, 1.0) as f32
}

/// FL: clamp((raw − min) · (1 / range), 0, 1) in double, stored as f32 (the `ProcessParam` law,
/// used inside the parameter texts).
fn unit(raw: i32, lo: i32, hi: i32) -> f32 {
    (((raw - lo) as f64) * (1.0 / (hi - lo) as f64)).clamp(0.0, 1.0) as f32
}

/// Delphi's `Round`: to nearest, ties to even.
fn delphi_round(x: f64) -> i32 {
    x.round_ties_even() as i32
}

// ================================================================================================ states

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PhaseInverterState {
    pub invert: i32,
}
impl Default for PhaseInverterState {
    fn default() -> Self {
        Self { invert: 1024 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CenterState {
    pub on: i32,
}
impl Default for CenterState {
    fn default() -> Self {
        Self { on: 1 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BassBoostState {
    pub freq: i32,
    pub amount: i32,
}
impl Default for BassBoostState {
    fn default() -> Self {
        Self { freq: 512, amount: 768 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Eq7State {
    pub gain: [i32; EQ7_BANDS],
}
impl Default for Eq7State {
    fn default() -> Self {
        Self { gain: [0; EQ7_BANDS] }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Delay1State {
    pub raw: [i32; DELAY1_PARAMS],
}
impl Default for Delay1State {
    fn default() -> Self {
        Self { raw: DELAY1_DEFAULT_RAW }
    }
}

// ================================================================================================ state readers
// i32 version (the plug-in reads version ≤ 1), then one i32 per control.

/// FL: `parsePhaseInverter`.
pub fn parse_phase_inverter(d: &[u8]) -> Option<PhaseInverterState> {
    if d.len() < 8 || i32_at(d, 0)? > 1 {
        return None;
    }
    Some(PhaseInverterState { invert: i32_at(d, 4)? })
}

/// FL: `parseCenter`.
pub fn parse_center(d: &[u8]) -> Option<CenterState> {
    if d.len() < 8 || i32_at(d, 0)? > 1 {
        return None;
    }
    Some(CenterState { on: i32_at(d, 4)? })
}

/// FL: `parseBassBoost`.
pub fn parse_bass_boost(d: &[u8]) -> Option<BassBoostState> {
    if d.len() < 12 || i32_at(d, 0)? > 1 {
        return None;
    }
    Some(BassBoostState { freq: i32_at(d, 4)?, amount: i32_at(d, 8)? })
}

/// FL: `parseEq7`.
pub fn parse_eq7(d: &[u8]) -> Option<Eq7State> {
    if d.len() < 32 || i32_at(d, 0)? > 1 {
        return None;
    }
    let mut gain = [0; EQ7_BANDS];
    for (b, g) in gain.iter_mut().enumerate() {
        *g = i32_at(d, 4 + 4 * b)?;
    }
    Some(Eq7State { gain })
}

/// FL: `parseDelay1`.
pub fn parse_delay1(d: &[u8]) -> Option<Delay1State> {
    if d.len() < 4 + 4 * DELAY1_PARAMS || i32_at(d, 0)? > 1 {
        return None;
    }
    let mut raw = [0; DELAY1_PARAMS];
    for (k, r) in raw.iter_mut().enumerate() {
        *r = i32_at(d, 4 + 4 * k)?;
    }
    Some(Delay1State { raw })
}

// ================================================================================================ parameter laws

/// FL: `toParams` for the Phase Inverter.
pub fn phase_inverter_to_params(s: &PhaseInverterState, p: &mut [f32]) {
    p[0] = norm(s.invert, 0, 1024);
}

/// FL: `toParams` for Center (any nonzero raw is On).
pub fn center_to_params(s: &CenterState, p: &mut [f32]) {
    p[0] = if s.on != 0 { 1.0 } else { 0.0 };
}

/// FL: `toParams` for Bass Boost.
pub fn bass_boost_to_params(s: &BassBoostState, p: &mut [f32]) {
    p[0] = norm(s.freq, 0, 1024);
    p[1] = norm(s.amount, 0, 1024);
}

/// FL: `toParams` for the 7 Band EQ.
pub fn eq7_to_params(s: &Eq7State, p: &mut [f32]) {
    for b in 0..EQ7_BANDS {
        p[b] = norm(s.gain[b], -1800, 1800);
    }
}

/// FL: `toParams` for Delay (v1).
pub fn delay1_to_params(s: &Delay1State, p: &mut [f32]) {
    for k in 0..DELAY1_PARAMS {
        p[k] = norm(s.raw[k], DELAY1_LO[k], DELAY1_HI[k]);
    }
}

/// FL: `phaseInverterFromParams`.
pub fn phase_inverter_from_params(p: &[f32]) -> PhaseInverterState {
    PhaseInverterState { invert: raw_from(p[0], 0, 1024) }
}

/// FL: `centerFromParams` (the value at or over 0.5 is On).
pub fn center_from_params(p: &[f32]) -> CenterState {
    CenterState { on: if p[0] >= 0.5 { 1 } else { 0 } }
}

/// FL: `bassBoostFromParams`.
pub fn bass_boost_from_params(p: &[f32]) -> BassBoostState {
    BassBoostState { freq: raw_from(p[0], 0, 1024), amount: raw_from(p[1], 0, 1024) }
}

/// FL: `eq7FromParams`.
pub fn eq7_from_params(p: &[f32]) -> Eq7State {
    let mut gain = [0; EQ7_BANDS];
    for b in 0..EQ7_BANDS {
        gain[b] = raw_from(p[b], -1800, 1800);
    }
    Eq7State { gain }
}

/// FL: `delay1FromParams`.
pub fn delay1_from_params(p: &[f32]) -> Delay1State {
    let mut raw = [0; DELAY1_PARAMS];
    for k in 0..DELAY1_PARAMS {
        raw[k] = raw_from(p[k], DELAY1_LO[k], DELAY1_HI[k]);
    }
    Delay1State { raw }
}

// ================================================================================================ value laws and texts

/// FL: `phaseInverterMode` — 0 none, 1 left, 2 right: nearbyint(unit · 3 − ½), ties to even.
/// (The plug-in multiplies in float, then rounds the double.)
pub fn phase_inverter_mode(raw: i32) -> i32 {
    let x = unit(raw, 0, 1024);
    delphi_round((x * 3.0f32 - 0.5f32) as f64)
}

/// FL: `phaseInverterParamText`.
pub fn phase_inverter_param_text(param: i32, v01: f32) -> String {
    if param != 0 {
        return String::new();
    }
    ["None", "Left", "Right"][phase_inverter_mode(raw_from(v01, 0, 1024)).clamp(0, 2) as usize].to_string()
}

/// FL: `centerParamText`.
pub fn center_param_text(param: i32, v01: f32) -> String {
    if param == 0 {
        if v01 >= 0.5 { "On".to_string() } else { "Off".to_string() }
    } else {
        String::new()
    }
}

/// FL's Bass Boost frequency in whole Hz: nearbyint(unit · 80 + 20), the multiply in float.
pub fn bass_hz(raw: i32) -> i32 {
    delphi_round((unit(raw, 0, 1024) * 80.0f32 + 20.0f32) as f64)
}

/// FL's Bass Boost amount law: (exp(unit · ln 11) − 1) · ½ — 0 at raw 0, 5 at raw 1024.
pub fn bass_gain(raw: i32) -> f32 {
    let v = unit(raw, 0, 1024) as f64;
    ((v * 11.0f64.ln()).exp() - 1.0) as f32 * 0.5
}

/// FL: `bassBoostParamText`.
pub fn bass_boost_param_text(param: i32, v01: f32) -> String {
    if param == 0 {
        format!("{} Hz", bass_hz(raw_from(v01, 0, 1024)))
    } else if param == 1 {
        format!("{}%", (v01.clamp(0.0, 1.0) * 100.0f32).round() as i32)
    } else {
        String::new()
    }
}

/// FL's 7 Band EQ band law in dB: unit · 36 − 18 (the multiply in float).
pub fn eq7_db(raw: i32) -> f32 {
    unit(raw, -1800, 1800) * 36.0f32 + -18.0f32
}

/// FL: `eq7ParamText` — `"%+.1f dB"`.
pub fn eq7_param_text(param: i32, v01: f32) -> String {
    if !(0..EQ7_BANDS as i32).contains(&param) {
        return String::new();
    }
    format!("{:+.1} dB", eq7_db(raw_from(v01, -1800, 1800)) as f64)
}

/// FL's Delay (v1) tempo law: Delphi Round(unit · 220 + 60) BPM (the multiply in float).
pub fn delay_tempo(v: f32) -> i32 {
    delphi_round((v * 220.0f32 + 60.0f32) as f64)
}

/// FL's Delay (v1) mode law: Delphi Round(unit · 3 − ½) — 0 normal, 1 inverted, 2 ping-pong.
pub fn delay_mode(v: f32) -> i32 {
    delphi_round((v * 3.0f32 - 0.5f32) as f64)
}

/// FL: `delay1ParamText`.
pub fn delay1_param_text(param: i32, v01: f32) -> String {
    if !(0..DELAY1_PARAMS as i32).contains(&param) {
        return String::new();
    }
    let k = param as usize;
    let raw = raw_from(v01, DELAY1_LO[k], DELAY1_HI[k]);
    let v = unit(raw, DELAY1_LO[k], DELAY1_HI[k]);
    if param == 3 {
        if raw == 0 {
            return "Host".to_string();
        }
        format!("{} BPM", delay_tempo(v))
    } else if param == 4 {
        format!("{raw}/16")
    } else if param == 5 {
        ["Normal", "Inverted stereo", "Ping-pong"][delay_mode(v).clamp(0, 2) as usize].to_string()
    } else {
        format!("{}%", (v * 100.0f32).round() as i32)
    }
}

// ================================================================================================ FL state import

/// FL's import (REA_rodada165k): the legacy plug-ins on their exact kinds when the state is
/// readable — case-insensitive on the plug-in name, as FL 3 presets spell some names in lower
/// case. An unreadable state imports nothing (the caller keeps its generic approximation).
pub fn from_fl(plugin_name: &str, state: &[u8]) -> Option<EffectSlot> {
    let lower = plugin_name.to_lowercase();
    let exact = |kind: EffectKind| crate::fl_effects::make_effect_slot(kind);
    if lower == "fruity phase inverter" {
        let s = parse_phase_inverter(state)?;
        let mut slot = exact(EffectKind::FlPhaseInverter);
        phase_inverter_to_params(&s, &mut slot.params);
        return Some(slot);
    }
    if lower == "fruity center" {
        let s = parse_center(state)?;
        let mut slot = exact(EffectKind::FlCenter);
        center_to_params(&s, &mut slot.params);
        return Some(slot);
    }
    if lower == "fruity bass boost" {
        let s = parse_bass_boost(state)?;
        let mut slot = exact(EffectKind::FlBassBoost);
        bass_boost_to_params(&s, &mut slot.params);
        return Some(slot);
    }
    if lower == "fruity 7 band eq" {
        let s = parse_eq7(state)?;
        let mut slot = exact(EffectKind::Fl7BandEq);
        eq7_to_params(&s, &mut slot.params);
        return Some(slot);
    }
    if lower == "fruity delay" {
        let s = parse_delay1(state)?;
        let mut slot = exact(EffectKind::FlDelay1);
        delay1_to_params(&s, &mut slot.params);
        return Some(slot);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state_i32s(values: &[i32]) -> Vec<u8> {
        let mut d = Vec::with_capacity(values.len() * 4);
        for v in values {
            d.extend_from_slice(&v.to_le_bytes());
        }
        d
    }

    #[test]
    fn phase_inverter_mode_boundaries_match_fl() {
        // tests.cpp: the default Phase Inverter of FL inverts the right side only;
        // mode(1024)==2, mode(341)==0, mode(342)==1, mode(683)==2.
        assert_eq!(phase_inverter_mode(1024), 2);
        assert_eq!(phase_inverter_mode(341), 0);
        assert_eq!(phase_inverter_mode(342), 1);
        assert_eq!(phase_inverter_mode(683), 2);
        assert_eq!(phase_inverter_mode(0), 0); // nearbyint(-0.5) ties to even = 0
        assert_eq!(phase_inverter_mode(-1024), 0); // unit clamps the raw to 0 first, so the same -0.5
    }

    #[test]
    fn param_texts_match_fl_tests_cpp() {
        // tests.cpp formatEffectParam checks for the legacy kinds.
        assert_eq!(phase_inverter_param_text(0, 0.3), "None");
        assert_eq!(phase_inverter_param_text(0, 0.5), "Left");
        assert_eq!(phase_inverter_param_text(0, 1.0), "Right");
        assert_eq!(phase_inverter_param_text(1, 0.5), "");
        assert_eq!(bass_boost_param_text(0, 0.5), "60 Hz");
        assert_eq!(bass_boost_param_text(1, 0.75), "75%");
        assert_eq!(bass_boost_param_text(2, 0.5), "");
        assert_eq!(eq7_param_text(3, 1.0), "+18.0 dB");
        assert_eq!(eq7_param_text(3, 0.5), "+0.0 dB");
        assert_eq!(eq7_param_text(0, 0.0), "-18.0 dB");
        assert_eq!(eq7_param_text(7, 0.5), "");
        assert_eq!(eq7_param_text(-1, 0.5), "");
        assert_eq!(delay1_param_text(3, 0.0), "Host");
        assert_eq!(delay1_param_text(3, 1.0), "280 BPM");
        assert_eq!(delay1_param_text(3, 0.5), "170 BPM");
        assert_eq!(delay1_param_text(4, 2.0 / 15.0), "3/16");
        assert_eq!(delay1_param_text(4, 0.0), "1/16");
        assert_eq!(delay1_param_text(5, 1.0), "Ping-pong");
        assert_eq!(delay1_param_text(5, 0.0), "Normal");
        assert_eq!(delay1_param_text(0, 0.5), "50%");
        assert_eq!(delay1_param_text(6, 0.5), "");
        assert_eq!(center_param_text(0, 0.5), "On");
        assert_eq!(center_param_text(0, 0.49), "Off");
        assert_eq!(center_param_text(1, 1.0), "");
    }

    #[test]
    fn state_roundtrips_through_params() {
        // Phase Inverter
        let d = state_i32s(&[1, 342]);
        let s = parse_phase_inverter(&d).unwrap();
        assert_eq!(s.invert, 342);
        let mut p = [0.0f32; 1];
        phase_inverter_to_params(&s, &mut p);
        assert_eq!(phase_inverter_from_params(&p).invert, 342);
        // Center: any nonzero raw is on; the params law thresholds at 0.5.
        let s = parse_center(&state_i32s(&[1, 7])).unwrap();
        assert_eq!(s.on, 7);
        let mut p = [0.0f32; 1];
        center_to_params(&s, &mut p);
        assert_eq!(p, [1.0]);
        assert_eq!(center_from_params(&[0.5]).on, 1);
        assert_eq!(center_from_params(&[0.49]).on, 0);
        // Bass Boost
        let s = parse_bass_boost(&state_i32s(&[1, 512, 768])).unwrap();
        let mut p = [0.0f32; 2];
        bass_boost_to_params(&s, &mut p);
        assert_eq!(p, [0.5, 0.75]);
        assert_eq!(bass_boost_from_params(&p), s);
        // 7 Band EQ
        let s = Eq7State { gain: [-1800, -900, 0, 900, 1800, 450, -450] };
        let mut d = state_i32s(&[1]);
        for g in s.gain {
            d.extend_from_slice(&g.to_le_bytes());
        }
        assert_eq!(parse_eq7(&d).unwrap(), s);
        let mut p = [0.0f32; 7];
        eq7_to_params(&s, &mut p);
        assert_eq!(eq7_from_params(&p), s);
        // Delay (v1)
        let s = Delay1State { raw: [100, 200, 300, 400, 5, 600] };
        let mut d = state_i32s(&[1]);
        for r in s.raw {
            d.extend_from_slice(&r.to_le_bytes());
        }
        assert_eq!(parse_delay1(&d).unwrap(), s);
        let mut p = [0.0f32; 6];
        delay1_to_params(&s, &mut p);
        assert_eq!(delay1_from_params(&p), s);
    }

    #[test]
    fn defaults_match_effectinfo_defaults() {
        let mut p = [0.0f32; 6];
        phase_inverter_to_params(&PhaseInverterState::default(), &mut p[..1]);
        assert_eq!(p[0], 1.0);
        center_to_params(&CenterState::default(), &mut p[..1]);
        assert_eq!(p[0], 1.0);
        bass_boost_to_params(&BassBoostState::default(), &mut p[..2]);
        assert_eq!(&p[..2], &[0.5, 0.75]);
        let mut p7 = [0.0f32; 7];
        eq7_to_params(&Eq7State::default(), &mut p7);
        assert!(p7.iter().all(|&v| v == 0.5));
        delay1_to_params(&Delay1State::default(), &mut p);
        assert_eq!(p, [338.0 / 1024.0, 0.5, 1.0, 0.0, 2.0 / 15.0, 0.0]);
    }

    #[test]
    fn parse_rejects_bad_versions_and_truncation() {
        // version > 1, and short states, are unreadable for every legacy plug-in.
        assert!(parse_phase_inverter(&state_i32s(&[2, 0])).is_none());
        assert!(parse_center(&state_i32s(&[2, 1])).is_none());
        assert!(parse_bass_boost(&state_i32s(&[2, 0, 0])).is_none());
        assert!(parse_eq7(&state_i32s(&[2, 0, 0, 0, 0, 0, 0, 0])).is_none());
        assert!(parse_delay1(&state_i32s(&[2, 0, 0, 0, 0, 0, 0])).is_none());
        assert!(parse_phase_inverter(&[0u8; 4]).is_none());
        assert!(parse_center(&[0u8; 7]).is_none());
        assert!(parse_bass_boost(&[0u8; 8]).is_none());
        assert!(parse_eq7(&[0u8; 28]).is_none());
        assert!(parse_delay1(&[0u8; 24]).is_none());
        // tests.cpp: a 4-i32 "Fruity Delay" state must not import as Delay (v1).
        assert!(from_fl("Fruity Delay", &state_i32s(&[1, 0, 0, 0])).is_none());
        // version 0 and negative versions are read (the C++ rejects only version > 1).
        assert_eq!(parse_center(&state_i32s(&[0, 0])).unwrap().on, 0);
        assert_eq!(parse_center(&state_i32s(&[-3, 1])).unwrap().on, 1);
    }

    #[test]
    fn value_laws() {
        assert_eq!(bass_hz(0), 20);
        assert_eq!(bass_hz(512), 60);
        assert_eq!(bass_hz(1024), 100);
        assert_eq!(bass_gain(0), 0.0);
        assert!((bass_gain(1024) - 5.0).abs() < 1e-6);
        assert_eq!(eq7_db(-1800), -18.0);
        assert_eq!(eq7_db(0), 0.0);
        assert_eq!(eq7_db(1800), 18.0);
        assert_eq!(delay_tempo(0.0), 60);
        assert_eq!(delay_tempo(1.0), 280);
        assert_eq!(delay_mode(0.0), 0); // Round(-0.5) ties to even = 0
        assert_eq!(delay_mode(1.0), 2); // Round(2.5) ties to even = 2
    }

    #[test]
    fn from_fl_imports_exact_kinds() {
        let slot = from_fl("Fruity Phase Inverter", &state_i32s(&[1, 1024])).unwrap();
        assert_eq!(slot.kind, EffectKind::FlPhaseInverter);
        assert_eq!(slot.params[0], 1.0);

        let slot = from_fl("fruity center", &state_i32s(&[1, 0])).unwrap();
        assert_eq!(slot.kind, EffectKind::FlCenter);
        assert_eq!(slot.params[0], 0.0);

        let slot = from_fl("Fruity Bass Boost", &state_i32s(&[1, 512, 768])).unwrap();
        assert_eq!(slot.kind, EffectKind::FlBassBoost);
        assert_eq!(&slot.params[..2], &[0.5, 0.75]);

        let mut d = state_i32s(&[1, -1800, 0, 0, 1800, 0, 0, 0]);
        let slot = from_fl("Fruity 7 Band EQ", &d).unwrap();
        assert_eq!(slot.kind, EffectKind::Fl7BandEq);
        assert_eq!(slot.params[0], 0.0);
        assert_eq!(slot.params[3], 1.0);

        d = state_i32s(&[1, 338, 512, 1024, 0, 3, 0]);
        let slot = from_fl("Fruity Delay", &d).unwrap();
        assert_eq!(slot.kind, EffectKind::FlDelay1);
        assert_eq!(slot.params[4], 2.0 / 15.0);

        assert!(from_fl("Fruity Limiter", &state_i32s(&[1, 0])).is_none());
        assert!(from_fl("Fruity Delay", &state_i32s(&[2, 0, 0, 0, 0, 0, 0])).is_none());
    }
}

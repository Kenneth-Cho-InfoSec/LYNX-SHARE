//! Port of the pure-logic part of src/core/AlsDevicesFm.cpp (round 190hs): Live's Operator ->
//! Tetra parameter laws that need no Song model.
//!
//! Boundary: `operatorToTetra` writes the state into a `ChannelDef` (lynx-core's model, which
//! depends on this crate) starting from `tetraDefaults()` (core/FmSynth.cpp). What is ported
//! here is the translator body itself: the per-operator and global copies (Tetra keeps
//! Operator's units, so values are copied as Live stores them), the 14-value envelopes, the
//! 64 user-wave partials clamped to 0..1, the pitch-bend range, and every dropped/approximated
//! report line with its gating. The device is read through three closures mirroring the C++
//! `Reader` (`has`, `manual`, `manualBool` over `path`s), and the defaults are the caller's --
//! exactly the seam the C++ leaves at `tetraDefaults()` / `ChannelDef`.

// --- Tetra parameter layout (core/FmSynth.h, fm::) ----------------------------------------------
pub const FM_OP_COUNT: usize = 4;
pub const FM_HARMONICS: usize = 64;
pub const FM_WAVE_USER: i32 = 22;
pub mod fm_env {
    pub const ATTACK: usize = 0;
    pub const INITIAL: usize = 1;
    pub const ATTACK_SLOPE: usize = 2;
    pub const DECAY: usize = 3;
    pub const PEAK: usize = 4;
    pub const DECAY_SLOPE: usize = 5;
    pub const SUSTAIN: usize = 6;
    pub const RELEASE: usize = 7;
    pub const END: usize = 8;
    pub const RELEASE_SLOPE: usize = 9;
    pub const LOOP_MODE: usize = 10;
    pub const LOOP_TIME: usize = 11;
    pub const REPEAT: usize = 12;
    pub const TIME_VEL: usize = 13;
    pub const COUNT: usize = 14;
}
/// The envelope elements, in `fm::env` order (the C++ Reader's `names[]`).
pub const FM_ENVELOPE_NAMES: [&str; fm_env::COUNT] = [
    "AttackTime",
    "AttackLevel",
    "AttackSlope",
    "DecayTime",
    "DecayLevel",
    "DecaySlope",
    "SustainLevel",
    "ReleaseTime",
    "ReleaseLevel",
    "ReleaseSlope",
    "LoopMode",
    "LoopTime",
    "RepeatTime",
    "TimeVelScale",
];
pub mod fm_op {
    pub const ON: usize = 0;
    pub const LEVEL: usize = 1;
    pub const WAVE: usize = 2;
    pub const COARSE: usize = 3;
    pub const FINE: usize = 4;
    pub const FIXED: usize = 5;
    pub const FIXED_FREQ: usize = 6;
    pub const FIXED_MULTI: usize = 7;
    pub const FEEDBACK: usize = 8;
    pub const PHASE: usize = 9;
    pub const RETRIG: usize = 10;
    pub const VEL_SCALE: usize = 11;
    pub const KEY_SCALE: usize = 12;
    pub const LFO_ON: usize = 13;
    pub const PITCH_ENV_ON: usize = 14;
    pub const ENV_BASE: usize = 15;
    pub const STRIDE: usize = ENV_BASE + super::fm_env::COUNT;
}
pub const fn fm_op_base(k: usize) -> usize {
    k * fm_op::STRIDE
}
pub const FM_GLOBAL_BASE: usize = FM_OP_COUNT * fm_op::STRIDE;
pub mod fm_g {
    use super::FM_GLOBAL_BASE;
    use super::fm_env;
    pub const ALGORITHM: usize = FM_GLOBAL_BASE;
    pub const VOLUME: usize = ALGORITHM + 1;
    pub const PAN: usize = ALGORITHM + 2;
    pub const TRANSPOSE: usize = ALGORITHM + 3;
    pub const TONE: usize = ALGORITHM + 4;
    pub const SPREAD: usize = ALGORITHM + 5;
    pub const VOICES: usize = ALGORITHM + 6;
    pub const RETRIGGER: usize = ALGORITHM + 7;
    pub const GLIDE_ON: usize = ALGORITHM + 8;
    pub const GLIDE_TIME: usize = ALGORITHM + 9;
    pub const ENV_TIME: usize = ALGORITHM + 10;
    pub const LFO_ON: usize = ALGORITHM + 11;
    pub const LFO_TYPE: usize = ALGORITHM + 12;
    pub const LFO_RANGE: usize = ALGORITHM + 13;
    pub const LFO_RATE: usize = ALGORITHM + 14;
    pub const LFO_SYNCED: usize = ALGORITHM + 15;
    pub const LFO_RETRIG: usize = ALGORITHM + 16;
    pub const LFO_AMOUNT: usize = ALGORITHM + 17;
    pub const LFO_AMOUNT_A: usize = ALGORITHM + 18;
    pub const LFO_FILTER: usize = ALGORITHM + 19;
    pub const LFO_ENV: usize = ALGORITHM + 20;
    pub const PENV_ON: usize = LFO_ENV + fm_env::COUNT;
    pub const PENV_AMOUNT_A: usize = PENV_ON + 1;
    pub const PENV_AMOUNT: usize = PENV_ON + 2;
    pub const PENV: usize = PENV_ON + 3;
    pub const FILTER_ON: usize = PENV + fm_env::COUNT;
    pub const FILTER_TYPE: usize = FILTER_ON + 1;
    pub const FILTER_SLOPE: usize = FILTER_ON + 2;
    pub const FILTER_CIRCUIT: usize = FILTER_ON + 3;
    pub const FILTER_CIRCUIT_BP: usize = FILTER_ON + 4;
    pub const FILTER_FREQ: usize = FILTER_ON + 5;
    pub const FILTER_RES: usize = FILTER_ON + 6;
    pub const FILTER_MORPH: usize = FILTER_ON + 7;
    pub const FILTER_DRIVE: usize = FILTER_ON + 8;
    pub const FILTER_VEL: usize = FILTER_ON + 9;
    pub const FILTER_KEY: usize = FILTER_ON + 10;
    pub const FILTER_ENV_AMOUNT: usize = FILTER_ON + 11;
    pub const FILTER_ENV: usize = FILTER_ON + 12;
    pub const SHAPER_TYPE: usize = FILTER_ENV + fm_env::COUNT;
    pub const SHAPER_DRIVE: usize = SHAPER_TYPE + 1;
    pub const SHAPER_MIX: usize = SHAPER_TYPE + 2;
}
pub const FM_PARAM_COUNT: usize = fm_g::SHAPER_MIX + 1;
pub const FM_HARMONICS_BASE: usize = FM_PARAM_COUNT;
pub const FM_STATE_SIZE: usize = FM_HARMONICS_BASE + FM_OP_COUNT * FM_HARMONICS;

/// `nonZero`: the set carries the path and its Manual differs from the neutral value by more
/// than 1e-4.
pub fn fm_non_zero(has: bool, manual: f64, neutral: f64) -> bool {
    has && (manual - neutral).abs() > 1.0e-4
}

/// The translator's gate: an Operator carrying an operator envelope and the globals algorithm.
pub fn operator_is_tetra(has_operator_envelope: bool, has_globals_algorithm: bool) -> bool {
    has_operator_envelope && has_globals_algorithm
}

/// Operator on Tetra as data (the state starts from the caller's `tetraDefaults()`).
#[derive(Clone, Debug, PartialEq)]
pub struct TetraPlan {
    pub state: Vec<f32>,
    pub pitch_range: Option<i32>,
    pub dropped: Vec<String>,
    pub approximated: Vec<String>,
}

struct Reader<'a> {
    has: &'a dyn Fn(&str) -> bool,
    manual: &'a dyn Fn(&str, f64) -> f64,
    manual_bool: &'a dyn Fn(&str, bool) -> bool,
    state: &'a mut [f32],
}
impl Reader<'_> {
    fn put(&mut self, index: usize, path: &str) {
        if (self.has)(path) {
            self.state[index] = (self.manual)(path, 0.0) as f32;
        }
    }
    fn flag(&mut self, index: usize, path: &str) {
        if (self.has)(path) {
            self.state[index] = if (self.manual_bool)(path, false) { 1.0 } else { 0.0 };
        }
    }
    fn envelope(&mut self, base: usize, path: &str) {
        for (e, name) in FM_ENVELOPE_NAMES.iter().enumerate() {
            self.put(base + e, &format!("{path}/{name}"));
        }
    }
    fn non_zero(&self, path: &str, neutral: f64) -> bool {
        fm_non_zero((self.has)(path), (self.manual)(path, neutral), neutral)
    }
    fn on(&self, path: &str, fallback: bool) -> bool {
        (self.manual_bool)(path, fallback)
    }
}

/// `operatorToTetra`, minus the ChannelDef writes: None when the device is not an Operator
/// (no `Operator.0/Envelope`, or no `Globals/Algorithm`).
pub fn operator_to_tetra_plan(
    defaults: &[f32],
    has: &dyn Fn(&str) -> bool,
    manual: &dyn Fn(&str, f64) -> f64,
    manual_bool: &dyn Fn(&str, bool) -> bool,
) -> Option<TetraPlan> {
    if !operator_is_tetra(has("Operator.0/Envelope"), has("Globals/Algorithm")) {
        return None;
    }
    let mut state = vec![0.0f32; FM_STATE_SIZE];
    for (i, v) in defaults.iter().enumerate().take(state.len()) {
        state[i] = *v;
    }
    let mut dropped: Vec<String> = Vec::new();
    let mut approximated: Vec<String> = Vec::new();
    {
        let mut r = Reader {
            has,
            manual,
            manual_bool,
            state: &mut state,
        };
        for k in 0..FM_OP_COUNT {
            let b = fm_op_base(k);
            let s = format!("Operator.{k}/");
            r.flag(b + fm_op::ON, &format!("{s}IsOn"));
            r.put(b + fm_op::LEVEL, &format!("{s}Volume"));
            r.put(b + fm_op::WAVE, &format!("{s}WaveForm"));
            r.put(b + fm_op::COARSE, &format!("{s}Tune/Coarse"));
            r.put(b + fm_op::FINE, &format!("{s}Tune/Fine"));
            r.flag(b + fm_op::FIXED, &format!("{s}Tune/FixedFrequencyOn"));
            r.put(b + fm_op::FIXED_FREQ, &format!("{s}Tune/FixedFrequency"));
            r.put(b + fm_op::FIXED_MULTI, &format!("{s}Tune/FixedFrequencyMulti"));
            r.put(b + fm_op::FEEDBACK, &format!("{s}Feedback"));
            r.put(b + fm_op::PHASE, &format!("{s}Phase"));
            r.flag(b + fm_op::RETRIG, &format!("{s}Retrigger"));
            r.put(b + fm_op::VEL_SCALE, &format!("{s}VelScale"));
            r.put(b + fm_op::KEY_SCALE, &format!("{s}KeyScale"));
            r.flag(b + fm_op::LFO_ON, &format!("{s}LfoOn"));
            r.flag(b + fm_op::PITCH_ENV_ON, &format!("{s}PitchEnvOn"));
            r.envelope(b + fm_op::ENV_BASE, &format!("{s}Envelope"));
            // the user wave's partials [DATA: UserHarmonics/Harmonics.0 ... 63, 0 ... 1]
            for h in 0..FM_HARMONICS {
                let path = format!("{s}UserHarmonics/Harmonics.{h}");
                if (r.has)(&path) {
                    r.state[FM_HARMONICS_BASE + k * FM_HARMONICS + h] = (r.manual)(&path, 0.0).clamp(0.0, 1.0) as f32;
                }
            }
            let on = r.on(&format!("{s}IsOn"), k == 0);
            let letter = "ABCD".as_bytes()[k] as char;
            if on && r.non_zero(&format!("{s}Tune/VelCoarseScale"), 0.0) {
                dropped.push(format!("operator {letter}: Osc < Vel (frequency by velocity)"));
            }
            if on && (r.manual)(&format!("{s}WaveForm"), 0.0) as i32 == FM_WAVE_USER && !(r.manual_bool)(&format!("{s}UserHarmonics/Normalize"), true) {
                approximated.push(format!("operator {letter}: user wave normalised (Live's Normalize is off)"));
            }
        }
        // global [DATA: Globals/...]
        r.put(fm_g::ALGORITHM, "Globals/Algorithm");
        r.put(fm_g::VOLUME, "Globals/Volume");
        r.put(fm_g::PAN, "Globals/Panorama");
        r.put(fm_g::TRANSPOSE, "Globals/Transpose");
        r.put(fm_g::TONE, "Globals/Tone");
        r.put(fm_g::SPREAD, "Globals/SpreadAmount");
        if (r.has)("Globals/NumVoices") {
            r.state[fm_g::VOICES] = (r.manual)("Globals/NumVoices", 5.0) as f32;
        }
        if (r.has)("Globals/RetriggerMode") {
            r.state[fm_g::RETRIGGER] = if r.on("Globals/RetriggerMode", true) { 1.0 } else { 0.0 };
        }
        r.flag(fm_g::GLIDE_ON, "Globals/PortamentoOn");
        r.put(fm_g::GLIDE_TIME, "Globals/PortamentoTime");
        r.put(fm_g::ENV_TIME, "EnvScale/EnvTime");
        // LFO, pitch envelope, filter, shaper
        r.flag(fm_g::LFO_ON, "Lfo/LfoOn");
        r.put(fm_g::LFO_TYPE, "Lfo/LfoType");
        r.put(fm_g::LFO_RANGE, "Lfo/LfoRange");
        r.put(fm_g::LFO_RATE, "Lfo/LfoRate");
        r.put(fm_g::LFO_SYNCED, "Lfo/LfoRateSynced");
        r.flag(fm_g::LFO_RETRIG, "Lfo/LfoRetrigger");
        r.put(fm_g::LFO_AMOUNT, "Lfo/LfoAmount");
        r.put(fm_g::LFO_AMOUNT_A, "Lfo/LfoAmountA");
        r.flag(fm_g::LFO_FILTER, "Filter/LfoOn");
        r.envelope(fm_g::LFO_ENV, "Lfo/LfoEnv");
        r.flag(fm_g::PENV_ON, "PitchEnv/PitchEnvOn");
        r.put(fm_g::PENV_AMOUNT_A, "PitchEnv/PitchEnvAmountA");
        r.put(fm_g::PENV_AMOUNT, "PitchEnv/PitchEnv/EnvelopeAmount");
        r.envelope(fm_g::PENV, "PitchEnv/PitchEnv");
        r.flag(fm_g::FILTER_ON, "Filter/OnOff");
        r.put(fm_g::FILTER_TYPE, "Filter/Type");
        r.flag(fm_g::FILTER_SLOPE, "Filter/Slope");
        r.put(fm_g::FILTER_CIRCUIT, "Filter/CircuitLpHp");
        r.put(fm_g::FILTER_CIRCUIT_BP, "Filter/CircuitBpNoMo");
        r.put(fm_g::FILTER_FREQ, "Filter/Frequency");
        r.put(fm_g::FILTER_RES, "Filter/Resonance");
        r.put(fm_g::FILTER_MORPH, "Filter/Morph");
        r.put(fm_g::FILTER_DRIVE, "Filter/Drive");
        r.put(fm_g::FILTER_VEL, "Filter/FrequencyVelScale");
        r.put(fm_g::FILTER_KEY, "Filter/FrequencyKeyScale");
        r.put(fm_g::FILTER_ENV_AMOUNT, "Filter/EnvelopeAmount");
        r.envelope(fm_g::FILTER_ENV, "Filter/Envelope");
        r.put(fm_g::SHAPER_TYPE, "Shaper/Type");
        r.put(fm_g::SHAPER_DRIVE, "Shaper/Drive");
        r.put(fm_g::SHAPER_MIX, "Shaper/DryWet");
        // what Tetra has no place for (only when it changes the sound)
        if r.non_zero("Globals/PanoramaKeyScale", 0.0) || r.non_zero("Globals/PanoramaRndScale", 0.0) {
            dropped.push("pan by key / random pan".to_string());
        }
        if r.non_zero("EnvScale/EnvTimeKeyScale", 0.0) {
            dropped.push("envelope time by key".to_string());
        }
        if r.on("Lfo/LfoOn", false) {
            if r.non_zero("Lfo/LfoRateKeyScale", 0.0) {
                dropped.push("LFO rate by key".to_string());
            }
            if r.non_zero("Lfo/LfoAmountVelScale", 0.0) {
                dropped.push("LFO amount by velocity".to_string());
            }
            if r.non_zero("Lfo/ModDst/Amount", 0.0) && (r.manual)("Lfo/ModDst/Connection", 0.0) as i32 != 0 {
                dropped.push("LFO destination B".to_string());
            }
        }
        if r.on("PitchEnv/PitchEnvOn", false) && r.non_zero("PitchEnv/ModDst/Amount", 0.0) && (r.manual)("PitchEnv/ModDst/Connection", 0.0) as i32 != 0 {
            dropped.push("pitch envelope destination B".to_string());
        }
        let mut midi_mod = false;
        for dst in ["MidiCtrl/KeyDst", "MidiCtrl/VelDst", "MidiCtrl/MidiCtrl.0", "MidiCtrl/MidiCtrl.1", "MidiCtrl/MidiCtrl.2"] {
            for c in 0..2 {
                let path = format!("{dst}/ModConnections.{c}");
                if (r.manual)(&format!("{path}/Amount"), 0.0).abs() > 1.0e-4 && (r.manual)(&format!("{path}/Connection"), 0.0) != 0.0 {
                    midi_mod = true;
                }
            }
        }
        if midi_mod {
            dropped.push("MIDI modulation routings (key, velocity, wheel, pressure, bend)".to_string());
        }
        if r.on("Globals/LegacyMode", false) {
            approximated.push("legacy filter mode (the current filter plays)".to_string());
        }
    }
    // the wheel's range [DATA: Globals/PitchBendRange, semitones]
    let pitch_range = if has("Globals/PitchBendRange") {
        Some((manual("Globals/PitchBendRange", 5.0).round() as i32).clamp(0, 48))
    } else {
        None
    };
    Some(TetraPlan {
        state,
        pitch_range,
        dropped,
        approximated,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    /// A device as maps of Manual values / bools, mirroring the test builder in
    /// AlsDevices190edTests.inc (`par` / `flag` in Tetra190hsTests.inc's operatorDevice).
    #[derive(Default)]
    struct Device {
        values: HashMap<String, f64>,
        bools: HashMap<String, bool>,
        present: Vec<String>,
    }
    impl Device {
        fn par(&mut self, path: &str, v: f64) {
            self.values.insert(path.into(), v);
            self.present.push(path.into());
        }
        fn flag(&mut self, path: &str, v: bool) {
            self.bools.insert(path.into(), v);
            self.present.push(path.into());
        }
        fn touch(&mut self, path: &str) {
            self.present.push(path.into());
        }
        fn plan(&self, defaults: &[f32]) -> Option<TetraPlan> {
            let has = |p: &str| self.present.iter().any(|x| x == p) || self.values.contains_key(p) || self.bools.contains_key(p);
            let manual = |p: &str, fallback: f64| self.values.get(p).copied().unwrap_or(fallback);
            let manual_bool = |p: &str, fallback: bool| self.bools.get(p).copied().unwrap_or(fallback);
            operator_to_tetra_plan(defaults, &has, &manual, &manual_bool)
        }
    }

    fn operator_device() -> Device {
        // Tetra190hsTests.inc: operator A at ratio 2, B into it, the filter on, the shaper.
        let mut d = Device::default();
        d.touch("Operator.0/Envelope");
        d.par("Globals/Algorithm", 0.0);
        d.par("Globals/Volume", 0.5);
        for (k, (level, coarse)) in [(0.8f64, 2.0f64), (0.251188643, 1.0), (0.000316227757, 1.0), (0.000316227757, 1.0)].iter().enumerate() {
            d.flag(&format!("Operator.{k}/IsOn"), k == 0);
            d.par(&format!("Operator.{k}/Volume"), *level);
            d.par(&format!("Operator.{k}/Tune/Coarse"), *coarse);
        }
        // A's envelope: attack 2 ms, decay 400 ms, sustain 0.5, release slope 1 (the builder's curve)
        d.par("Operator.0/Envelope/AttackTime", 2.0);
        d.par("Operator.0/Envelope/DecayTime", 400.0);
        d.par("Operator.0/Envelope/SustainLevel", 0.5);
        d.par("Operator.0/Envelope/ReleaseSlope", 1.0);
        // the user wave's partials (the builder: 1, 0, 0.5)
        d.par("Operator.0/UserHarmonics/Harmonics.0", 1.0);
        d.par("Operator.0/UserHarmonics/Harmonics.1", 0.0);
        d.par("Operator.0/UserHarmonics/Harmonics.2", 0.5);
        d.flag("Filter/OnOff", true);
        d.par("Filter/Type", 1.0);
        d.par("Filter/Frequency", 880.0);
        d.par("Filter/Resonance", 0.6);
        d.flag("Filter/Slope", true);
        d.par("Shaper/Type", 2.0);
        d.par("Shaper/Drive", 6.0);
        d.par("Shaper/DryWet", 50.0);
        d
    }

    // Tetra190hsTests.inc tetra190hs_operator_imports_onto_tetra
    #[test]
    fn operator_imports_onto_tetra() {
        let d = operator_device();
        let plan = d.plan(&[]).expect("an Operator imports");
        assert_eq!(plan.state.len(), FM_STATE_SIZE);
        let v = |i: usize| plan.state[i] as f64;
        assert_eq!(v(fm_op_base(0) + fm_op::COARSE), 2.0);
        assert!((v(fm_op_base(0) + fm_op::LEVEL) - 0.8).abs() < 1e-6);
        assert!((v(fm_op_base(1) + fm_op::LEVEL) - 0.251188643) < 1e-6);
        assert!((v(fm_op_base(0) + fm_op::ENV_BASE + fm_env::ATTACK) - 2.0).abs() < 1e-6);
        assert!((v(fm_op_base(0) + fm_op::ENV_BASE + fm_env::DECAY) - 400.0).abs() < 1e-3);
        assert_eq!(v(fm_op_base(0) + fm_op::ENV_BASE + fm_env::SUSTAIN), 0.5);
        assert_eq!(v(fm_op_base(0) + fm_op::ENV_BASE + fm_env::RELEASE_SLOPE), 1.0);
        assert_eq!(v(fm_g::FILTER_ON), 1.0);
        assert_eq!(v(fm_g::FILTER_TYPE), 1.0);
        assert_eq!(v(fm_g::FILTER_FREQ), 880.0);
        assert_eq!(v(fm_g::FILTER_SLOPE), 1.0);
        assert!((v(fm_g::FILTER_RES) - 0.6).abs() < 1e-6);
        assert!((v(fm_g::VOLUME) - 0.5).abs() < 1e-6);
        assert_eq!(v(fm_g::SHAPER_TYPE), 2.0);
        assert_eq!(v(fm_g::SHAPER_DRIVE), 6.0);
        assert_eq!(v(fm_g::SHAPER_MIX), 50.0);
        assert_eq!(v(FM_HARMONICS_BASE), 1.0);
        assert_eq!(v(FM_HARMONICS_BASE + 1), 0.0);
        assert_eq!(v(FM_HARMONICS_BASE + 2), 0.5);
        assert!(plan.dropped.is_empty(), "{:?}", plan.dropped);
        assert_eq!(plan.pitch_range, None);
    }

    #[test]
    fn what_tetra_has_no_place_for_is_listed() {
        // Tetra190hsTests.inc second case: pan by key + an LFO destination B.
        let mut d = operator_device();
        d.par("Globals/PanoramaKeyScale", 20.0);
        d.flag("Lfo/LfoOn", true);
        d.par("Lfo/ModDst/Amount", 50.0);
        d.par("Lfo/ModDst/Connection", 3.0);
        let plan = d.plan(&[]).expect("imports");
        assert!(plan.dropped.iter().any(|n| n == "pan by key / random pan"), "{:?}", plan.dropped);
        assert!(plan.dropped.iter().any(|n| n == "LFO destination B"), "{:?}", plan.dropped);
    }

    #[test]
    fn gate_and_pitch_range() {
        // Tetra190hsTests.inc: not an Operator -> false
        let mut d = Device::default();
        d.touch("Globals/Algorithm");
        assert!(d.plan(&[]).is_none());
        let mut d = Device::default();
        d.touch("Operator.0/Envelope");
        assert!(d.plan(&[]).is_none());
        assert!(operator_is_tetra(true, true) && !operator_is_tetra(true, false));

        let mut d = operator_device();
        d.par("Globals/PitchBendRange", 7.4);
        assert_eq!(d.plan(&[]).unwrap().pitch_range, Some(7)); // lround, clamped 0..48
        let mut d = operator_device();
        d.par("Globals/PitchBendRange", 99.0);
        assert_eq!(d.plan(&[]).unwrap().pitch_range, Some(48));
        let mut d = operator_device();
        d.par("Globals/PitchBendRange", -3.0);
        assert_eq!(d.plan(&[]).unwrap().pitch_range, Some(0));
    }

    #[test]
    fn report_laws() {
        // nonZero: present and more than 1e-4 from neutral
        assert!(fm_non_zero(true, 0.001, 0.0));
        assert!(!fm_non_zero(true, 0.00005, 0.0));
        assert!(!fm_non_zero(false, 5.0, 0.0));

        let mut d = operator_device();
        // operator A on, user wave, Normalize off -> approximated; VelCoarseScale -> dropped
        d.par("Operator.0/WaveForm", 22.0);
        d.flag("Operator.0/UserHarmonics/Normalize", false);
        d.par("Operator.0/Tune/VelCoarseScale", 10.0);
        // an off operator's VelCoarseScale says nothing (B is off in the builder)
        d.par("Operator.1/Tune/VelCoarseScale", 10.0);
        d.flag("EnvScale/EnvTimeKeyScale", false); // present-but-false bool path: no value law fires
        d.par("EnvScale/EnvTimeKeyScale", 0.5);
        d.flag("Globals/LegacyMode", true);
        d.par("MidiCtrl/KeyDst/ModConnections.1/Amount", 20.0);
        d.par("MidiCtrl/KeyDst/ModConnections.1/Connection", 2.0);
        // user-partial values clamp to 0..1
        d.par("Operator.0/UserHarmonics/Harmonics.3", 1.7);
        let plan = d.plan(&[]).unwrap();
        assert!(plan.dropped.iter().any(|n| n == "operator A: Osc < Vel (frequency by velocity)"), "{:?}", plan.dropped);
        assert!(!plan.dropped.iter().any(|n| n.starts_with("operator B")), "{:?}", plan.dropped);
        assert!(plan.approximated.iter().any(|n| n == "operator A: user wave normalised (Live's Normalize is off)"), "{:?}", plan.approximated);
        assert!(plan.dropped.iter().any(|n| n == "envelope time by key"), "{:?}", plan.dropped);
        assert!(plan.approximated.iter().any(|n| n == "legacy filter mode (the current filter plays)"), "{:?}", plan.approximated);
        assert!(plan
            .dropped
            .iter()
            .any(|n| n == "MIDI modulation routings (key, velocity, wheel, pressure, bend)"), "{:?}", plan.dropped);
        assert_eq!(plan.state[FM_HARMONICS_BASE + 3], 1.0);
    }

    #[test]
    fn envelope_names_and_layout() {
        assert_eq!(FM_ENVELOPE_NAMES.len(), fm_env::COUNT);
        assert_eq!(FM_ENVELOPE_NAMES[fm_env::ATTACK], "AttackTime");
        assert_eq!(FM_ENVELOPE_NAMES[fm_env::PEAK], "DecayLevel");
        assert_eq!(FM_ENVELOPE_NAMES[fm_env::TIME_VEL], "TimeVelScale");
        assert_eq!(fm_op::STRIDE, 29);
        assert_eq!(FM_GLOBAL_BASE, 116);
        assert_eq!(FM_PARAM_COUNT, 196);
        assert_eq!(FM_STATE_SIZE, 452);
        assert_eq!(fm_g::FILTER_FREQ, 172);
    }
}

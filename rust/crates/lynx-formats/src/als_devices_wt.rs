//! Port of the pure-logic part of src/core/AlsDevicesWt.cpp (round 190ja): Live's Wavetable ->
//! Helix parameter laws that need no Song model.
//!
//! Boundary: `wavetableToHelix` writes the state into a `ChannelDef` (lynx-core's model, which
//! depends on this crate) and resolves Live table names through `wt::matchLiveTable` /
//! `wt::tableByName` (core/WavetableTables.cpp, ported in lynx-core-g). What is ported here is
//! every law around them: the Live element names in Helix's order, the stored-value reader
//! (Manual, else a plain Value menu, "true"/"false", finite `stod`), the filter-type clamp, the
//! table/annotation note handling, the modulation matrix placement and the pitch-bend range.
//! The caller supplies the defaults (`helixDefaults()`) and the resolved table index/name/note
//! per oscillator, which is exactly the seam the C++ translator leaves at `matchLiveTable`.

// --- Helix parameter layout (core/WavetableSynth.h, wt::) ---------------------------------------
pub const HELIX_OSC_STRIDE: usize = 9;
pub const HELIX_SUB_ON: usize = 2 * HELIX_OSC_STRIDE;
pub const HELIX_FILTER_STRIDE: usize = 9;
pub const fn helix_osc_base(k: usize) -> usize {
    k * HELIX_OSC_STRIDE
}
pub const fn helix_filter_base(k: usize) -> usize {
    22 + k * HELIX_FILTER_STRIDE
}
pub const HELIX_ROUTING: usize = helix_filter_base(2);
pub const HELIX_AMP_ENV: usize = HELIX_ROUTING + 1;
pub const HELIX_ENV_AMP_COUNT: usize = 8;
pub const HELIX_ENV_COUNT: usize = 11;
pub const fn helix_env_base(k: usize) -> usize {
    if k == 0 {
        HELIX_AMP_ENV
    } else {
        HELIX_AMP_ENV + HELIX_ENV_AMP_COUNT + (k - 1) * HELIX_ENV_COUNT
    }
}
pub const HELIX_LFO_STRIDE: usize = 9;
pub const fn helix_lfo_base(k: usize) -> usize {
    helix_env_base(2) + HELIX_ENV_COUNT + k * HELIX_LFO_STRIDE
}
pub const HELIX_TIME_SCALE: usize = helix_lfo_base(2);
pub const HELIX_UNISON_MODE: usize = HELIX_TIME_SCALE + 2;
pub const HELIX_UNISON_VOICES: usize = HELIX_TIME_SCALE + 3;
pub const HELIX_VOLUME: usize = HELIX_TIME_SCALE + 7;
pub const HELIX_MONO_POLY: usize = HELIX_TIME_SCALE + 8;
pub const HELIX_HI_Q: usize = HELIX_TIME_SCALE + 10;
pub const HELIX_PARAM_COUNT: usize = HELIX_HI_Q + 1;
pub const HELIX_TABLE_BASE: usize = HELIX_PARAM_COUNT;
pub const HELIX_SOURCE_COUNT: usize = 13;
pub const HELIX_TARGET_COUNT: usize = 52;
pub const HELIX_MATRIX_BASE: usize = HELIX_TABLE_BASE + 2;
pub const fn helix_matrix_index(target: usize, source: usize) -> usize {
    HELIX_MATRIX_BASE + target * HELIX_SOURCE_COUNT + source
}
/// Live Wavetable's values (778): the automatable block, both table slots, the 52x13 matrix.
pub const HELIX_LIVE_STATE_SIZE: usize = HELIX_MATRIX_BASE + HELIX_TARGET_COUNT * HELIX_SOURCE_COUNT;

// oscillator / filter field offsets (wt::osc / wt::flt)
pub mod helix_osc {
    pub const ON: usize = 0;
    pub const POSITION: usize = 3;
    pub const EFFECT_MODE: usize = 4;
    pub const EFFECT1: usize = 5;
}
pub mod helix_flt {
    pub const TYPE: usize = 1;
    pub const FREQ: usize = 5;
}
/// Modulation targets/sources the import reads back (wt::tgt::pitch, wt::src::pitchBend).
pub const HELIX_TGT_PITCH: usize = 50;
pub const HELIX_SRC_PITCH_BEND: usize = 7;

/// Live's names of Helix's automatable values, in Helix's order [DATA: InstrumentVector's elements]
/// (`helixLiveNames()` in AlsDevicesWt.cpp).
pub fn helix_live_names() -> Vec<String> {
    let mut n: Vec<String> = Vec::new();
    for k in 1..=2 {
        let o = format!("Voice_Oscillator{k}_");
        for s in [
            "On",
            "Pitch_Transpose",
            "Pitch_Detune",
            "Wavetables_WavePosition",
            "Effects_EffectMode",
            "Effects_Effect1",
            "Effects_Effect2",
            "Pan",
            "Gain",
        ] {
            n.push(format!("{o}{s}"));
        }
    }
    for s in ["On", "Tone", "Gain", "Transpose"] {
        n.push(format!("Voice_SubOscillator_{s}"));
    }
    for k in 1..=2 {
        for s in ["On", "Type", "CircuitLpHp", "CircuitBpNoMo", "Slope", "Frequency", "Resonance", "Drive", "Morph"] {
            n.push(format!("Voice_Filter{k}_{s}"));
        }
    }
    n.push("Voice_Global_FilterRouting".to_string());
    for e in ["AmpEnvelope", "Envelope2", "Envelope3"] {
        let b = format!("Voice_Modulators_{e}_");
        for s in ["Times_Attack", "Times_Decay", "Times_Release", "Slopes_Attack", "Slopes_Decay", "Slopes_Release"] {
            n.push(format!("{b}{s}"));
        }
        n.push(format!("{b}{}", if e == "AmpEnvelope" { "Sustain" } else { "Values_Sustain" }));
        n.push(format!("{b}LoopMode"));
        if e != "AmpEnvelope" {
            for s in ["Values_Initial", "Values_Peak", "Values_Final"] {
                n.push(format!("{b}{s}"));
            }
        }
    }
    for k in 1..=2 {
        let b = format!("Voice_Modulators_Lfo{k}_");
        for s in [
            "Retrigger",
            "Shape_Type",
            "Shape_Amount",
            "Shape_Shaping",
            "Shape_PhaseOffset",
            "Time_Sync",
            "Time_Rate",
            "Time_SyncedRate",
            "Time_AttackTime",
        ] {
            n.push(format!("{b}{s}"));
        }
    }
    for s in [
        "Voice_Modulators_TimeScale",
        "Voice_Modulators_Amount",
        "Voice_Unison_Mode",
        "Voice_Unison_VoiceCount",
        "Voice_Unison_Amount",
        "Voice_Global_Transpose",
        "Voice_Global_Glide",
        "Volume",
        "MonoPoly",
        "PolyVoices",
        "HiQ",
    ] {
        n.push(s.to_string());
    }
    n
}

/// `std::stod` then `std::isfinite`: strtod's longest valid prefix (leading whitespace and sign
/// allowed, "inf"/"nan" spellings recognised and then rejected as non-finite), None when no
/// conversion is possible at all.
fn stod_finite(text: &str) -> Option<f64> {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() && matches!(bytes[i], b' ' | b'\t' | b'\n' | b'\x0b' | b'\x0c' | b'\r') {
        i += 1;
    }
    let start = i;
    if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
        i += 1;
    }
    let lower: String = text[start..].chars().take_while(|c| c.is_ascii_alphabetic()).collect::<String>().to_ascii_lowercase();
    let word_len = if lower.starts_with("infinity") {
        8
    } else if lower.starts_with("inf") {
        3
    } else if lower.starts_with("nan") {
        3
    } else {
        0
    };
    if word_len > 0 {
        return text[start..start + i - start + word_len].parse::<f64>().ok().filter(|v| v.is_finite());
    }
    let mut digits = false;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
        digits = true;
    }
    if i < bytes.len() && bytes[i] == b'.' {
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
            digits = true;
        }
    }
    if !digits {
        return None;
    }
    if i < bytes.len() && (bytes[i] == b'e' || bytes[i] == b'E') {
        let mut j = i + 1;
        if j < bytes.len() && (bytes[j] == b'+' || bytes[j] == b'-') {
            j += 1;
        }
        let exp_start = j;
        while j < bytes.len() && bytes[j].is_ascii_digit() {
            j += 1;
        }
        if j > exp_start {
            i = j;
        }
    }
    text[start..i].parse::<f64>().ok().filter(|v| v.is_finite())
}

/// A value as Live stores it: the parameter's Manual value when the element carries one, else its
/// plain Value (`read()` in AlsDevicesWt.cpp). "true"/"false" are 1/0; anything else goes through
/// `stod` and must be finite.
pub fn read_live_value(manual: Option<&str>, plain: Option<&str>) -> Option<f64> {
    let v = manual.or(plain)?;
    if v == "true" {
        return Some(1.0);
    }
    if v == "false" {
        return Some(0.0);
    }
    stod_finite(v)
}

/// The translator's gate: an `InstrumentVector` carrying `Voice_Oscillator1_On`.
pub fn wavetable_is_helix(tag: &str, has_oscillator1_on: bool) -> bool {
    tag == "InstrumentVector" && has_oscillator1_on
}

/// Filter types above Morph (an older set) play as Morph's neighbour: clamp each filter's type
/// to 4 and report it. Returns the approximated notes, in filter order.
pub fn helix_clamp_filter_types(state: &mut [f32]) -> Vec<String> {
    let mut notes = Vec::new();
    for k in 0..2 {
        let idx = helix_filter_base(k) + helix_flt::TYPE;
        if let Some(t) = state.get_mut(idx) {
            if *t > 4.0 {
                notes.push(format!("filter {} type {} (played as Morph)", k + 1, *t as i32));
                *t = 4.0;
            }
        }
    }
    notes
}

/// The wheel: Pitch <- Pitch Bend is Live's bend range (1 = 48 semitones). Returns the channel
/// pitch range (whole semitones, 1..48) and whether the import reports it as approximated
/// (a fractional bend, or a downward one). None when the matrix carries no bend.
pub fn helix_pitch_range(bend: f32) -> Option<(i32, bool)> {
    if bend.abs() <= 1.0e-6 {
        return None;
    }
    let st = bend.abs() * 48.0;
    let range = st.round().clamp(1.0, 48.0) as i32;
    let approximated = (st - st.round()).abs() > 0.05 || bend < 0.0;
    Some((range, approximated))
}

/// A set LYNX exported names its LYNX tables in the device's info text: "LYNX Helix tables: A | B"
/// (the prefix is 19 characters; no " | " means the second name is empty). Returns both names.
pub fn parse_lynx_helix_tables(info: &str) -> Option<[String; 2]> {
    let list = info.strip_prefix("LYNX Helix tables: ")?;
    match list.find(" | ") {
        Some(bar) => Some([list[..bar].to_string(), list[bar + 3..].to_string()]),
        None => Some([list.to_string(), String::new()]),
    }
}

/// One oscillator's table resolution, as `wt::matchLiveTable` returns it (resolved by the caller).
#[derive(Clone, Debug, PartialEq)]
pub struct HelixTableMatch {
    pub table: i32,
    pub table_name: String,
    pub note: String,
}

/// Apply the annotation: for each oscillator whose named LYNX table resolves (`tableByName` >= 0),
/// set its table slot and drop that oscillator's earlier "oscillator N: ..." approximated note.
/// Returns the (oscillator, table) pairs applied, in order.
pub fn apply_lynx_table_annotation(
    state: &mut [f32],
    approximated: &mut Vec<String>,
    info: &str,
    table_by_name: &dyn Fn(&str) -> i32,
) -> Vec<(usize, i32)> {
    let mut applied = Vec::new();
    let Some(names) = parse_lynx_helix_tables(info) else {
        return applied;
    };
    for (k, name) in names.iter().enumerate() {
        let t = table_by_name(name);
        if t >= 0 {
            if let Some(slot) = state.get_mut(HELIX_TABLE_BASE + k) {
                *slot = t as f32;
            }
            let prefix = format!("oscillator {}: ", k + 1);
            approximated.retain(|n| !n.starts_with(&prefix));
            applied.push((k, t));
        }
    }
    applied
}

/// Wavetable on Helix as data.
#[derive(Clone, Debug, PartialEq)]
pub struct HelixPlan {
    pub state: Vec<f32>,
    pub pitch_range: Option<i32>,
    pub approximated: Vec<String>,
    pub dropped: Vec<String>,
}

/// The translator's body, minus the Song writes: copy every present value (in `helix_live_names`
/// order, already read from the set) over the defaults, clamp the filter types, place the tables
/// (a user table is dropped when its oscillator is on; a mapped table's note is approximated),
/// let the annotation override the tables, lay the 52x13 matrix, then the bend range and HiQ.
/// `oscillators[k]` is the caller-resolved `matchLiveTable` result plus whether the user table
/// has content; `osc_on[k]` is the copied On value > 0.5.
pub fn wavetable_plan(
    defaults: &[f32],
    values: &[Option<f64>],
    matrix_rows: &[[f64; HELIX_SOURCE_COUNT]],
    oscillators: &[(HelixTableMatch, bool); 2],
    annotation: Option<&str>,
    table_by_name: &dyn Fn(&str) -> i32,
    hi_q_element: bool,
) -> HelixPlan {
    let mut state = vec![0.0f32; HELIX_LIVE_STATE_SIZE];
    for (i, v) in defaults.iter().enumerate().take(state.len()) {
        state[i] = *v;
    }
    for (i, v) in values.iter().take(HELIX_PARAM_COUNT).enumerate() {
        if let Some(v) = v {
            state[i] = *v as f32;
        }
    }
    let mut approximated = helix_clamp_filter_types(&mut state);
    let mut dropped = Vec::new();
    for k in 0..2 {
        let (m, user_table) = &oscillators[k];
        state[HELIX_TABLE_BASE + k] = m.table as f32;
        let on = state[helix_osc_base(k) + helix_osc::ON] > 0.5;
        if !on {
            continue;
        }
        if *user_table {
            dropped.push(format!(
                "oscillator {}'s user wave table (LYNX table \"{}\" plays)",
                k + 1,
                m.table_name
            ));
        } else if !m.note.is_empty() {
            approximated.push(format!("oscillator {}: {}", k + 1, m.note));
        }
    }
    if let Some(info) = annotation {
        apply_lynx_table_annotation(&mut state, &mut approximated, info, table_by_name);
    }
    for (row, amounts) in matrix_rows.iter().take(HELIX_TARGET_COUNT).enumerate() {
        for s in 0..HELIX_SOURCE_COUNT {
            state[helix_matrix_index(row, s)] = amounts[s] as f32;
        }
    }
    let bend = state[helix_matrix_index(HELIX_TGT_PITCH, HELIX_SRC_PITCH_BEND)];
    let (pitch_range, bend_note) = match helix_pitch_range(bend) {
        Some((range, approximated_bend)) => (Some(range), approximated_bend),
        None => (None, false),
    };
    if bend_note {
        approximated.push("pitch bend range (whole semitones, upwards)".to_string());
    }
    if hi_q_element || state[HELIX_HI_Q] > 0.5 {
        approximated.push("HiQ (Helix is always band-limited)".to_string());
    }
    HelixPlan {
        state,
        pitch_range,
        approximated,
        dropped,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Helix190jaTests.inc helix190ja_wavetable_imports_and_round_trips (the import-law parts):
    // a Wavetable as Live stores it -- parameters (Manual), menus (Value), tables by name, the 52 x 13 matrix.
    #[test]
    fn helix_live_names_match_param_layout() {
        let names = helix_live_names();
        assert_eq!(names.len(), HELIX_PARAM_COUNT);
        assert_eq!(names[helix_osc_base(0) + helix_osc::ON], "Voice_Oscillator1_On");
        assert_eq!(names[helix_osc_base(0) + helix_osc::POSITION], "Voice_Oscillator1_Wavetables_WavePosition");
        assert_eq!(names[helix_osc_base(0) + helix_osc::EFFECT_MODE], "Voice_Oscillator1_Effects_EffectMode");
        assert_eq!(names[helix_osc_base(1) + helix_osc::ON], "Voice_Oscillator2_On");
        assert_eq!(names[HELIX_SUB_ON], "Voice_SubOscillator_On");
        assert_eq!(names[helix_filter_base(0) + helix_flt::FREQ], "Voice_Filter1_Frequency");
        assert_eq!(names[helix_filter_base(1) + helix_flt::TYPE], "Voice_Filter2_Type");
        assert_eq!(names[HELIX_ROUTING], "Voice_Global_FilterRouting");
        assert_eq!(names[helix_env_base(0) + 6], "Voice_Modulators_AmpEnvelope_Sustain");
        assert_eq!(names[helix_env_base(1) + 6], "Voice_Modulators_Envelope2_Values_Sustain");
        assert_eq!(names[helix_env_base(1) + 9], "Voice_Modulators_Envelope2_Values_Peak");
        assert_eq!(names[helix_lfo_base(0)], "Voice_Modulators_Lfo1_Retrigger");
        assert_eq!(names[HELIX_UNISON_MODE], "Voice_Unison_Mode");
        assert_eq!(names[HELIX_UNISON_VOICES], "Voice_Unison_VoiceCount");
        assert_eq!(names[HELIX_VOLUME], "Volume");
        assert_eq!(names[HELIX_MONO_POLY], "MonoPoly");
        assert_eq!(names[HELIX_HI_Q], "HiQ");
    }

    #[test]
    fn read_live_value_laws() {
        // a Manual wins over a plain Value; "true"/"false" are 1/0
        assert_eq!(read_live_value(Some("0.375"), Some("9")), Some(0.375));
        assert_eq!(read_live_value(Some("true"), None), Some(1.0));
        assert_eq!(read_live_value(None, Some("false")), Some(0.0));
        assert_eq!(read_live_value(None, Some("3")), Some(3.0));
        // stod edges: a numeric prefix parses, no conversion does not, non-finite is rejected
        assert_eq!(read_live_value(Some("  -12.5e2x"), None), Some(-1250.0));
        assert_eq!(read_live_value(Some(".5"), None), Some(0.5));
        assert_eq!(read_live_value(Some("5."), None), Some(5.0));
        assert_eq!(read_live_value(Some(""), None), None);
        assert_eq!(read_live_value(Some("abc"), None), None);
        assert_eq!(read_live_value(Some("1e"), None), Some(1.0)); // stod stops before the bare exponent
        assert_eq!(read_live_value(Some("inf"), None), None);
        assert_eq!(read_live_value(Some("-Infinity"), None), None);
        assert_eq!(read_live_value(Some("nan"), None), None);
        assert_eq!(read_live_value(None, None), None);
    }

    #[test]
    fn wavetable_gate_and_filter_clamp() {
        assert!(wavetable_is_helix("InstrumentVector", true));
        assert!(!wavetable_is_helix("InstrumentVector", false));
        assert!(!wavetable_is_helix("Operator", true)); // Helix190jaTests: not a Wavetable -> false

        let mut state = vec![0.0f32; HELIX_LIVE_STATE_SIZE];
        state[helix_filter_base(0) + helix_flt::TYPE] = 5.0; // [DATA: 1 of 271 presets stores Type 5]
        state[helix_filter_base(1) + helix_flt::TYPE] = 4.0;
        let notes = helix_clamp_filter_types(&mut state);
        assert_eq!(notes, ["filter 1 type 5 (played as Morph)"]);
        assert_eq!(state[helix_filter_base(0) + helix_flt::TYPE], 4.0);
        assert_eq!(state[helix_filter_base(1) + helix_flt::TYPE], 4.0);
    }

    #[test]
    fn pitch_range_laws() {
        // Pitch <- Pitch Bend 0.25 = 12 semitones (Helix190jaTests), exact, no note
        assert_eq!(helix_pitch_range(0.25), Some((12, false)));
        assert_eq!(helix_pitch_range(0.0), None);
        assert_eq!(helix_pitch_range(1.0e-7), None);
        // 7/48 with a fractional tail over 0.05 st, and any downward bend, are approximated
        assert_eq!(helix_pitch_range(0.16), Some((8, true))); // 7.68 st rounds to 8, off by 0.32
        assert_eq!(helix_pitch_range(-0.25), Some((12, true)));
        assert_eq!(helix_pitch_range(2.0), Some((48, false))); // clamped at the top, still whole
    }

    #[test]
    fn annotation_parse_and_apply() {
        assert_eq!(
            parse_lynx_helix_tables("LYNX Helix tables: Shapes | Fold Saw"),
            Some(["Shapes".to_string(), "Fold Saw".to_string()])
        );
        assert_eq!(parse_lynx_helix_tables("LYNX Helix tables: Shapes"), Some(["Shapes".to_string(), String::new()]));
        assert_eq!(parse_lynx_helix_tables("LYNX Helix tables:Shapes"), None); // the prefix includes the space
        assert_eq!(parse_lynx_helix_tables("other"), None);

        let by_name = |n: &str| match n {
            "Shapes" => 3,
            "Fold Saw" => 7,
            _ => -1,
        };
        let mut state = vec![0.0f32; HELIX_LIVE_STATE_SIZE];
        let mut notes = vec![
            "oscillator 1: \"FOF\" plays as \"Twin Formants\"".to_string(),
            "oscillator 2: something else".to_string(),
            "unrelated".to_string(),
        ];
        let applied = apply_lynx_table_annotation(&mut state, &mut notes, "LYNX Helix tables: Shapes | Fold Saw", &by_name);
        assert_eq!(applied, [(0, 3), (1, 7)]);
        assert_eq!(state[HELIX_TABLE_BASE], 3.0);
        assert_eq!(state[HELIX_TABLE_BASE + 1], 7.0);
        assert_eq!(notes, ["unrelated"]); // both oscillator notes are superseded by the exact tables

        // an unresolvable name (incl. the empty second slot) leaves state and notes alone
        let applied = apply_lynx_table_annotation(&mut state, &mut notes, "LYNX Helix tables: Nope", &by_name);
        assert!(applied.is_empty());
    }

    #[test]
    fn wavetable_plan_laws() {
        // Helix190jaTests.inc: osc1 position 0.375 / effect mode 3 / effect1 -0.25; osc2 on, effect mode 1;
        // filter1 freq 880 type 2; Envelope2 peak 0.75; Lfo1 retrigger false; unison mode 4 voices 6;
        // routing 2, MonoPoly 0, Volume 0.5; matrix filterFreq<-Env2 0.5; "Basic Shapes" -> Shapes.
        let names = helix_live_names();
        let mut values = vec![None; HELIX_PARAM_COUNT];
        let put = |values: &mut Vec<Option<f64>>, name: &str, v: f64| {
            let i = names.iter().position(|n| n == name).unwrap();
            values[i] = Some(v);
        };
        put(&mut values, "Voice_Oscillator1_On", 1.0);
        put(&mut values, "Voice_Oscillator1_Wavetables_WavePosition", 0.375);
        put(&mut values, "Voice_Oscillator1_Effects_EffectMode", 3.0);
        put(&mut values, "Voice_Oscillator1_Effects_Effect1", -0.25);
        put(&mut values, "Voice_Oscillator2_On", 1.0);
        put(&mut values, "Voice_Oscillator2_Effects_EffectMode", 1.0);
        put(&mut values, "Voice_Filter1_Frequency", 880.0);
        put(&mut values, "Voice_Filter1_Type", 2.0);
        put(&mut values, "Voice_Modulators_Envelope2_Values_Peak", 0.75);
        put(&mut values, "Voice_Modulators_Lfo1_Retrigger", 0.0);
        put(&mut values, "Voice_Unison_Mode", 4.0);
        put(&mut values, "Voice_Unison_VoiceCount", 6.0);
        put(&mut values, "Voice_Global_FilterRouting", 2.0);
        put(&mut values, "MonoPoly", 0.0);
        put(&mut values, "Volume", 0.5);

        let mut matrix = [[0.0; HELIX_SOURCE_COUNT]; HELIX_TARGET_COUNT];
        matrix[14][1] = 0.5; // filterFreq <- Env2
        matrix[HELIX_TGT_PITCH][HELIX_SRC_PITCH_BEND] = 0.25;

        let oscillators = [
            (HelixTableMatch { table: 0, table_name: "Shapes".into(), note: String::new() }, false),
            (HelixTableMatch { table: 1, table_name: "Twin Formants".into(), note: "\"FOF\" plays as \"Twin Formants\"".into() }, false),
        ];
        let by_name = |n: &str| if n == "Shapes" { 0 } else if n == "Fold Saw" { 9 } else { -1 };
        let plan = wavetable_plan(&[], &values, &matrix, &oscillators, None, &by_name, false);
        let v = |i: usize| plan.state[i] as f64;
        assert_eq!(plan.state.len(), 778);
        assert_eq!(v(helix_osc_base(0) + helix_osc::POSITION), 0.375);
        assert_eq!(v(helix_osc_base(0) + helix_osc::EFFECT_MODE), 3.0);
        assert_eq!(v(helix_osc_base(0) + helix_osc::EFFECT1), -0.25);
        assert_eq!(v(helix_osc_base(1) + helix_osc::ON), 1.0);
        assert_eq!(v(helix_osc_base(1) + helix_osc::EFFECT_MODE), 1.0);
        assert_eq!(v(helix_filter_base(0) + helix_flt::FREQ), 880.0);
        assert_eq!(v(helix_filter_base(0) + helix_flt::TYPE), 2.0);
        assert_eq!(v(helix_env_base(1) + 9), 0.75);
        assert_eq!(v(helix_lfo_base(0) + 0), 0.0);
        assert_eq!(v(HELIX_UNISON_MODE), 4.0);
        assert_eq!(v(HELIX_UNISON_VOICES), 6.0);
        assert_eq!(v(HELIX_ROUTING), 2.0);
        assert_eq!(v(HELIX_MONO_POLY), 0.0);
        assert_eq!(v(HELIX_VOLUME), 0.5);
        assert_eq!(v(helix_matrix_index(14, 1)), 0.5);
        assert_eq!(v(helix_matrix_index(1, 9)), 0.0); // oscPos <- modWheel: the test's zero cell
        assert_eq!(v(HELIX_TABLE_BASE), 0.0);
        assert_eq!(plan.pitch_range, Some(12));
        assert!(plan.approximated.iter().any(|n| n.contains("\"FOF\"")), "{:?}", plan.approximated);
        assert!(plan.dropped.is_empty());

        // a user wave table on a sounding oscillator is dropped, quoting the table that plays
        let oscillators = [
            (HelixTableMatch { table: 0, table_name: "Shapes".into(), note: String::new() }, true),
            (HelixTableMatch { table: 1, table_name: "Twin Formants".into(), note: String::new() }, false),
        ];
        let plan = wavetable_plan(&[], &values, &matrix, &oscillators, None, &by_name, false);
        assert_eq!(plan.dropped, ["oscillator 1's user wave table (LYNX table \"Shapes\" plays)"]);

        // the annotation brings an unmapped LYNX table back exactly and clears its note
        let plan = wavetable_plan(
            &[],
            &values,
            &matrix,
            &[
                (HelixTableMatch { table: 0, table_name: "Shapes".into(), note: String::new() }, false),
                (HelixTableMatch { table: 1, table_name: "Twin Formants".into(), note: "\"FOF\" plays as \"Twin Formants\"".into() }, false),
            ],
            Some("LYNX Helix tables: Shapes | Fold Saw"),
            &by_name,
            false,
        );
        assert_eq!(plan.state[HELIX_TABLE_BASE + 1] as i32, 9);
        assert!(!plan.approximated.iter().any(|n| n.contains("\"FOF\"")), "{:?}", plan.approximated);
    }

    #[test]
    fn hi_q_note_law() {
        let oscillators = [
            (HelixTableMatch { table: 0, table_name: "Shapes".into(), note: String::new() }, false),
            (HelixTableMatch { table: 0, table_name: "Shapes".into(), note: String::new() }, false),
        ];
        let by_name = |_: &str| -1;
        // the HiQ element alone, and the copied HiQ value alone, each earn the note
        let plan = wavetable_plan(&[], &[], &[], &oscillators, None, &by_name, true);
        assert!(plan.approximated.iter().any(|n| n == "HiQ (Helix is always band-limited)"));
        let mut values = vec![None; HELIX_PARAM_COUNT];
        values[HELIX_HI_Q] = Some(1.0);
        let plan = wavetable_plan(&[], &values, &[], &oscillators, None, &by_name, false);
        assert!(plan.approximated.iter().any(|n| n == "HiQ (Helix is always band-limited)"));
        let plan = wavetable_plan(&[], &[], &[], &oscillators, None, &by_name, false);
        assert!(plan.approximated.is_empty());
    }
}

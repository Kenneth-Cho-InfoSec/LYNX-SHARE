//! The built-in LYNX Synth page's control model. Port of the logic of `SynthPanel` in
//! `src/ui/ChannelSettings.cpp`; the JUCE widgets and the preset file I/O stay with the host.
//!
//! Knob ranges/skews and parameter ids come from `lynx_core::song::synthparams`; this module
//! describes how the panel is composed (which controls exist, their order, labels and lists).

use lynx_core::song::synthparams::{self, Range};

pub const OSC_COUNT: i32 = 3;
pub const OSC_KNOBS: i32 = synthparams::OSC_FIELDS; // Octave, Semitone, Fine, Pan, Level

/// Wave shapes of one oscillator, in combo order (1-based id in the C++ menu).
pub const WAVES: [&str; 6] = ["Sine", "Triangle", "Saw", "Square", "Noise", "Harmonics"];

/// Filter types, in combo order (1-based id).
pub const FILTER_TYPES: [&str; 4] = ["Low-pass", "Band-pass", "High-pass", "Notch"];

/// Generator folders shown under "FL presets..." (Patches/Plugin presets/Generators/<name>),
/// in the C++ menu order.
pub const FL_PRESET_GENERATORS: [&str; 14] = [
    "Sytrus",
    "Harmor",
    "GMS",
    "Harmless",
    "MiniSynth",
    "Fruity DX10",
    "Fruit Kick",
    "Ogun",
    "Sakura",
    "Kepler",
    "Kepler Exo",
    "PoiZone",
    "Toxic Biohazard",
    "BassDrum",
];

/// Special items at the end of the preset box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresetAction {
    Save,
    DeleteLastSaved,
    ShowFolder,
}

/// Ids of the preset box's entries (C++ `userPresetId`, `savePresetId`, `deletePresetId`, `showFolderId`).
pub const USER_PRESET_ID_BASE: i32 = 1001;
pub const SAVE_PRESET_ID: i32 = 3001;
pub const DELETE_PRESET_ID: i32 = 3002;
pub const SHOW_FOLDER_ID: i32 = 3003;

/// One entry of the preset box, in the order `fillPresetBox` adds them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PresetBoxItem {
    /// A factory preset (id 1…n).
    Factory { id: i32, name: String },
    /// A section caption ("Your presets").
    Section(&'static str),
    /// One of the user's presets (id 1001…).
    User { id: i32, name: String },
    Separator,
    Save,
    /// "Delete preset \"name\"" for the user preset loaded or saved last.
    Delete(String),
    ShowFolder,
}

/// The preset box's list: FL's synth presets, then the user's own, then the actions.
pub fn preset_box_items(factory: &[&str], users: &[&str], last_user: Option<&str>) -> Vec<PresetBoxItem> {
    let mut out: Vec<PresetBoxItem> = factory
        .iter()
        .enumerate()
        .map(|(i, name)| PresetBoxItem::Factory { id: i as i32 + 1, name: (*name).to_owned() })
        .collect();
    if !users.is_empty() {
        out.push(PresetBoxItem::Section("Your presets"));
        for (i, name) in users.iter().enumerate() {
            out.push(PresetBoxItem::User { id: USER_PRESET_ID_BASE + i as i32, name: (*name).to_owned() });
        }
    }
    out.push(PresetBoxItem::Separator);
    out.push(PresetBoxItem::Save);
    if let Some(name) = last_user {
        out.push(PresetBoxItem::Delete(name.to_owned()));
    }
    out.push(PresetBoxItem::ShowFolder);
    out
}

/// What picking a preset box id does (C++ `presetBox.onChange`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PresetBoxAction {
    #[default]
    None,
    LoadFactory(usize),
    LoadUser(usize),
    Save,
    Delete,
    ShowFolder,
}

/// Resolves a picked id. `has_last_user`: the user's last preset still exists.
pub fn preset_box_action(id: i32, factory_count: i32, user_count: i32, has_last_user: bool) -> PresetBoxAction {
    if id >= 1 && id <= factory_count {
        PresetBoxAction::LoadFactory((id - 1) as usize)
    } else if id >= USER_PRESET_ID_BASE && id - USER_PRESET_ID_BASE < user_count {
        PresetBoxAction::LoadUser((id - USER_PRESET_ID_BASE) as usize)
    } else if id == SAVE_PRESET_ID {
        PresetBoxAction::Save
    } else if id == DELETE_PRESET_ID && has_last_user {
        PresetBoxAction::Delete
    } else if id == SHOW_FOLDER_ID {
        PresetBoxAction::ShowFolder
    } else {
        PresetBoxAction::None
    }
}

/// A knob on the synth page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Knob {
    /// Synth parameter index (synthparams::k), or -1 for a control not wired as a synth param.
    pub param: i32,
    pub label: &'static str,
    pub suffix: &'static str,
}

const fn k(param: i32, label: &'static str, suffix: &'static str) -> Knob {
    Knob { param, label, suffix }
}

/// Knobs of one oscillator row, in order.
pub const OSC_ROW: [Knob; 5] = [
    k(synthparams::OCTAVE, "Octave", " oct"),
    k(synthparams::SEMITONES, "Semitone", " st"),
    k(synthparams::DETUNE, "Fine", " ct"),
    k(synthparams::PAN, "Pan", ""),
    k(synthparams::LEVEL, "Level", ""),
];

/// The main (envelope/filter/FM) knob row, in order.
pub const MAIN_ROW: [Knob; 9] = [
    k(synthparams::ATTACK, "Attack", " s"),
    k(synthparams::DECAY, "Decay", " s"),
    k(synthparams::SUSTAIN, "Sustain", ""),
    k(synthparams::RELEASE, "Release", " s"),
    k(synthparams::CUTOFF, "Cutoff", " Hz"),
    k(synthparams::RESONANCE, "Resonance", ""),
    k(synthparams::PORTA, "Porta time", " t"),
    k(synthparams::FM, "FM", ""),
    k(synthparams::FM_DECAY, "FM decay", " s"),
];

/// The second knob row, in order.
pub const SECOND_ROW: [Knob; 6] = [
    k(synthparams::KEY_TRACK, "Keytrack", ""),
    k(synthparams::SWEEP, "Sweep", ""),
    k(synthparams::SWEEP_TIME, "Sweep time", " s"),
    k(synthparams::BAND_LOW, "Low", ""),
    k(synthparams::BAND_MID, "Mid", ""),
    k(synthparams::BAND_HIGH, "High", ""),
];

/// All panel knobs in display order (osc labels then main then second), matching the C++ label list.
pub const LABELS: [&str; 20] = [
    "Octave", "Semitone", "Fine", "Pan", "Level",
    "Attack", "Decay", "Sustain", "Release", "Cutoff", "Resonance", "Porta time", "FM", "FM decay",
    "Keytrack", "Sweep", "Sweep time", "Low", "Mid", "High",
];

/// The synthparam index for an oscillator-row knob (osc 0-based, field one of OSC_ROW).
pub fn osc_param(osc: i32, field: i32) -> i32 {
    synthparams::osc_param(osc, field)
}

/// Range/spec for a synth param, sourced from lynx-core (single source of truth).
pub fn range_of(param: i32) -> &'static Range {
    synthparams::range_of(param)
}

/// Suffix for a panel knob (UI text); empty when none.
pub fn suffix_for(param: i32) -> &'static str {
    match param {
        synthparams::OCTAVE => " oct",
        synthparams::SEMITONES => " st",
        synthparams::DETUNE => " ct",
        synthparams::ATTACK | synthparams::DECAY | synthparams::RELEASE | synthparams::FM_DECAY | synthparams::SWEEP_TIME => " s",
        synthparams::CUTOFF => " Hz",
        synthparams::PORTA => " t",
        _ => "",
    }
}

/// The param indices wired by the panel for a rack channel (all osc knobs + the main/second rows).
pub fn wired_params() -> Vec<i32> {
    let mut out = Vec::with_capacity((OSC_COUNT * OSC_KNOBS) as usize + MAIN_ROW.len() + SECOND_ROW.len());
    for o in 0..OSC_COUNT {
        for f in 0..OSC_KNOBS {
            out.push(osc_param(o, f));
        }
    }
    for k in MAIN_ROW.iter().chain(SECOND_ROW.iter()) {
        out.push(k.param);
    }
    out
}

/// A Patcher node has no automation target wiring (C++ guards on ref.index >= 0).
pub fn wires_automation(is_rack_channel: bool) -> bool {
    is_rack_channel
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::synthparams;

    #[test]
    fn waves_and_filters_match_cpp() {
        assert_eq!(WAVES, ["Sine", "Triangle", "Saw", "Square", "Noise", "Harmonics"]);
        assert_eq!(FILTER_TYPES, ["Low-pass", "Band-pass", "High-pass", "Notch"]);
    }

    #[test]
    fn fl_preset_generators_match_cpp_order() {
        assert_eq!(FL_PRESET_GENERATORS.len(), 14);
        assert_eq!(FL_PRESET_GENERATORS[0], "Sytrus");
        assert_eq!(FL_PRESET_GENERATORS[5], "Fruity DX10");
        assert_eq!(FL_PRESET_GENERATORS[13], "BassDrum");
    }

    #[test]
    fn osc_row_maps_to_synthparam_fields() {
        assert_eq!(OSC_ROW.len(), OSC_KNOBS as usize);
        assert_eq!(OSC_ROW[0].param, synthparams::OCTAVE);
        assert_eq!(OSC_ROW[1].param, synthparams::SEMITONES);
        assert_eq!(OSC_ROW[2].param, synthparams::DETUNE);
        assert_eq!(OSC_ROW[3].param, synthparams::PAN);
        assert_eq!(OSC_ROW[4].param, synthparams::LEVEL);
        assert_eq!(osc_param(2, synthparams::LEVEL), synthparams::osc_param(2, synthparams::LEVEL));
    }

    #[test]
    fn wired_params_cover_every_synth_param_once_in_panel_order() {
        let w = wired_params();
        assert_eq!(w.len() as i32, synthparams::COUNT);
        // first 15 are the 3 osc rows
        for osc in 0..3 {
            for f in 0..5 {
                assert_eq!(w[(osc * 5 + f) as usize], osc_param(osc, f));
            }
        }
        // then the main and second rows
        let tail: Vec<i32> = MAIN_ROW.iter().chain(SECOND_ROW.iter()).map(|k| k.param).collect();
        assert_eq!(&w[15..], tail.as_slice());
        // covers 0..COUNT exactly once
        let mut seen = vec![false; synthparams::COUNT as usize];
        for p in w {
            assert!(p >= 0 && p < synthparams::COUNT);
            assert!(!seen[p as usize], "duplicate {p}");
            seen[p as usize] = true;
        }
        assert!(seen.iter().all(|&v| v));
    }

    #[test]
    fn labels_match_knob_names() {
        assert_eq!(LABELS.len(), 20);
        let mut names: Vec<&str> = OSC_ROW.iter().map(|k| k.label).collect();
        names.extend(MAIN_ROW.iter().map(|k| k.label));
        names.extend(SECOND_ROW.iter().map(|k| k.label));
        assert_eq!(names, LABELS.to_vec());
    }

    #[test]
    fn suffixes_and_ranges_follow_synthparams() {
        assert_eq!(suffix_for(synthparams::CUTOFF), " Hz");
        assert_eq!(suffix_for(synthparams::PORTA), " t");
        assert_eq!(suffix_for(synthparams::ATTACK), " s");
        assert_eq!(suffix_for(synthparams::PAN), "");
        // range is the single source of truth from lynx-core
        let r = range_of(synthparams::CUTOFF);
        assert_eq!(r.lo, 20.0);
        assert_eq!(r.hi, 20000.0);
        assert_eq!(r.name, "Cutoff");
        let porta = range_of(synthparams::PORTA);
        assert_eq!(porta.hi, 2.0);
    }

    #[test]
    fn automation_wiring_only_for_rack_channels() {
        assert!(wires_automation(true));
        assert!(!wires_automation(false)); // Patcher node: no automation target
        assert_eq!(USER_PRESET_ID_BASE, 1001);
        assert_eq!((SAVE_PRESET_ID, DELETE_PRESET_ID, SHOW_FOLDER_ID), (3001, 3002, 3003));
    }

    #[test]
    fn the_preset_box_lists_factory_then_users_then_actions() {
        let items = preset_box_items(&["Bass", "Pad"], &["Mine", "Other"], Some("Mine"));
        assert_eq!(
            items,
            vec![
                PresetBoxItem::Factory { id: 1, name: "Bass".into() },
                PresetBoxItem::Factory { id: 2, name: "Pad".into() },
                PresetBoxItem::Section("Your presets"),
                PresetBoxItem::User { id: 1001, name: "Mine".into() },
                PresetBoxItem::User { id: 1002, name: "Other".into() },
                PresetBoxItem::Separator,
                PresetBoxItem::Save,
                PresetBoxItem::Delete("Mine".into()),
                PresetBoxItem::ShowFolder,
            ]
        );
        // no user presets: no section; no last preset: no Delete
        let bare = preset_box_items(&["Bass"], &[], None);
        assert_eq!(bare, vec![PresetBoxItem::Factory { id: 1, name: "Bass".into() }, PresetBoxItem::Separator, PresetBoxItem::Save, PresetBoxItem::ShowFolder]);
    }

    #[test]
    fn a_picked_preset_id_resolves_to_its_action() {
        assert_eq!(preset_box_action(1, 3, 2, true), PresetBoxAction::LoadFactory(0));
        assert_eq!(preset_box_action(3, 3, 2, true), PresetBoxAction::LoadFactory(2));
        assert_eq!(preset_box_action(1001, 3, 2, true), PresetBoxAction::LoadUser(0));
        assert_eq!(preset_box_action(1002, 3, 2, true), PresetBoxAction::LoadUser(1));
        assert_eq!(preset_box_action(3001, 3, 2, true), PresetBoxAction::Save);
        assert_eq!(preset_box_action(3002, 3, 2, true), PresetBoxAction::Delete);
        assert_eq!(preset_box_action(3002, 3, 2, false), PresetBoxAction::None); // nothing to delete
        assert_eq!(preset_box_action(3003, 3, 2, true), PresetBoxAction::ShowFolder);
        assert_eq!(preset_box_action(0, 3, 2, true), PresetBoxAction::None);
        assert_eq!(preset_box_action(1003, 3, 2, true), PresetBoxAction::None); // past the user presets
    }
}

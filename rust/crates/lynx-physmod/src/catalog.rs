//! The LYNX Model entries of `src/core/NativeEngines.cpp` (the engine list) and
//! `src/core/PluginCatalog.cpp` (the browser's category).

use lynx_core::song::InstrumentKind;

/// `lynx::natives::Needs`: what an engine reaches for beyond LYNX itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Needs {
    /// LYNX's own default state: always available.
    Nothing,
    /// The Default preset (and data files) of the user's FL installation.
    FlStudio,
}

/// One engine of the generator list (`InstrumentEngine`).
#[derive(Clone, Copy, Debug)]
pub struct InstrumentEngine {
    pub name: &'static str,
    pub preset_folder: &'static str,
    pub own: bool, // LYNX's own engine (its sounds come from LYNX's bank)
    pub needs: Needs,
    pub beta: bool, // partly reproduced: shown with a "(beta)" tag
}

/// `lynx::natives::instrumentEngine`: this crate knows LYNX Model.
pub fn instrument_engine(kind: InstrumentKind) -> Option<&'static InstrumentEngine> {
    const LYNX_MODEL: InstrumentEngine = InstrumentEngine {
        name: "LYNX Model",
        preset_folder: "",
        own: true,
        needs: Needs::Nothing, // `own` in the C++ list: LYNX's own physical models
        beta: false,
    };
    if kind == InstrumentKind::LynxModel { Some(&LYNX_MODEL) } else { None }
}

/// `lynx::natives::presetFolderOf`: the FL preset folder of `kind` ("" = none).
pub fn preset_folder_of(kind: InstrumentKind) -> &'static str {
    if kind == InstrumentKind::MidiOut {
        return "MIDI Out";
    }
    instrument_engine(kind).map(|e| e.preset_folder).unwrap_or("")
}

/// `lynx::natives::available` without asking FL: an engine that needs nothing,
/// or one with a LYNX preset bank (LYNX Model starts from its bank's Marimba),
/// is available with no FL on the machine. `None` for an engine this crate
/// does not know (the C++ answers those from the FL installation).
pub fn available_without_fl(kind: InstrumentKind) -> Option<bool> {
    let engine = instrument_engine(kind)?;
    Some(engine.needs == Needs::Nothing || crate::banks::has_bank(kind))
}

/// `plugincatalog::squash` (PluginCatalog.cpp): letters and digits only,
/// lower case, ASCII as in the C++ `isalnum`/`tolower` under the "C" locale
/// ("Fruity X-Y Controller" -> "fruityxycontroller").
fn squash(name: &str) -> String {
    let mut out = String::new();
    for b in name.bytes() {
        if b.is_ascii_alphanumeric() {
            out.push(b.to_ascii_lowercase() as char);
        }
    }
    out
}

/// `lynx::plugincatalog::flCategory`: the browser folder of a plugin name.
/// LYNX Model is one of LYNX's own synths, listed under "Synth special" in
/// FL's generator folders; the C++ matches on the squashed name, so
/// "lynx-model" or "LYNXMODEL" land there too. (Names this crate does not
/// know keep this crate's Synth/Effect fallback; the full folder tables
/// belong to the PluginCatalog port.)
pub fn fl_category(name: &str, is_synth: bool) -> &'static str {
    if is_synth && squash(name) == "lynxmodel" {
        "Synth special"
    } else if is_synth {
        "Synth"
    } else {
        "Effect"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fl_category_matches_the_squashed_name() {
        assert_eq!(squash("Fruity X-Y Controller"), "fruityxycontroller");
        assert_eq!(squash("LYNX Model"), "lynxmodel");
        assert_eq!(squash(" "), "");
        assert_eq!(fl_category("LYNX Model", true), "Synth special");
        assert_eq!(fl_category("lynx-model", true), "Synth special");
        assert_eq!(fl_category("LYNXMODEL", true), "Synth special");
        assert_eq!(fl_category("  LYNX   Model  ", true), "Synth special");
        assert_eq!(fl_category("LYNX Model", false), "Effect");
        assert_eq!(fl_category("Something Else", true), "Synth");
        assert_eq!(fl_category("Something Else", false), "Effect");
    }

    #[test]
    fn lynx_model_engine_entry() {
        let e = instrument_engine(InstrumentKind::LynxModel).expect("LYNX Model engine");
        assert_eq!(e.name, "LYNX Model");
        assert_eq!(e.preset_folder, "");
        assert!(e.own);
        assert_eq!(e.needs, Needs::Nothing);
        assert!(!e.beta);
        assert!(instrument_engine(InstrumentKind::Synth).is_none());
        assert_eq!(preset_folder_of(InstrumentKind::LynxModel), "");
        assert_eq!(preset_folder_of(InstrumentKind::MidiOut), "MIDI Out");
        assert_eq!(preset_folder_of(InstrumentKind::Synth), "");
        assert_eq!(available_without_fl(InstrumentKind::LynxModel), Some(true));
        assert_eq!(available_without_fl(InstrumentKind::Synth), None);
    }
}

//! The LYNX Model entries of `src/core/NativeEngines.cpp` (the engine list) and
//! `src/core/PluginCatalog.cpp` (the browser's category).

use lynx_core::song::InstrumentKind;

/// One engine of the generator list (`InstrumentEngine`).
#[derive(Clone, Copy, Debug)]
pub struct InstrumentEngine {
    pub name: &'static str,
    pub preset_folder: &'static str,
    pub own: bool, // LYNX's own engine (its sounds come from LYNX's bank)
}

/// `lynx::natives::instrumentEngine`: this crate knows LYNX Model.
pub fn instrument_engine(kind: InstrumentKind) -> Option<&'static InstrumentEngine> {
    const LYNX_MODEL: InstrumentEngine =
        InstrumentEngine { name: "LYNX Model", preset_folder: "", own: true };
    if kind == InstrumentKind::LynxModel { Some(&LYNX_MODEL) } else { None }
}

/// `lynx::plugincatalog::flCategory`: the browser folder of a plugin name.
/// LYNX Model is one of LYNX's own synths, listed under "Synth special".
pub fn fl_category(name: &str, is_synth: bool) -> &'static str {
    if name == "LYNX Model" {
        "Synth special"
    } else if is_synth {
        "Synth"
    } else {
        "Effect"
    }
}

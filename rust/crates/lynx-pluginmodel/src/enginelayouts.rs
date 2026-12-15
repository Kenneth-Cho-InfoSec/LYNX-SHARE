//! Port of `src/core/EngineLayouts.{h,cpp}`: the designed channel pages of the
//! FL engines Kepler, Kepler Exo, Transistor Bass, Sawer, BeepMap, Fruity
//! Granulizer and the Wasp / Wasp XT placeholder.
//!
//! The item tables themselves were transcribed the same way as the rest of
//! this crate's layout tables (see `PORTING.md`): a reference dumper called
//! the C++ builders and emitted their exact contents into
//! `pluginlayout_data.rs`, from where `pluginlayout::instrument_layout`
//! serves them. This module ports the named public API of `EngineLayouts.h`
//! (the names C++ tests call directly, e.g. `plugui::keplerLayout` in
//! `tests/Design168qTests.inc`) on top of that captured data, plus the one
//! piece of real logic in the C++ file: `transistorBassMobileLayout` is
//! `transistorBassLayout` with the FLM-build parts erased, ported below
//! exactly as the C++ `std::erase_if`.

use lynx_core::song::channel::InstrumentKind;

use crate::pluginlayout::{self, Layout};

fn layout_of(kind: InstrumentKind) -> Layout {
    // `instrumentLayout` (PluginLayout.cpp) returns these very layouts for
    // these kinds; the captured data is complete for every kind named here.
    pluginlayout::instrument_layout(kind).unwrap_or_default()
}

/// Kepler's designed channel page (`keplerLayout`).
pub fn kepler_layout() -> Layout {
    layout_of(InstrumentKind::Kepler)
}

/// Kepler Exo's designed channel page (`keplerExoLayout`).
pub fn kepler_exo_layout() -> Layout {
    layout_of(InstrumentKind::KeplerExo)
}

/// Sawer's designed channel page (`sawerLayout`).
pub fn sawer_layout() -> Layout {
    layout_of(InstrumentKind::Sawer)
}

/// Transistor Bass's designed channel page (`transistorBassLayout`): FL's
/// program row, the 16-step sequence editor and the voice / tweaks /
/// distortion / delay / reverb dials.
pub fn transistor_bass_layout() -> Layout {
    layout_of(InstrumentKind::Transistorbass)
}

/// Transistor Bass on a channel imported from a .flm
/// (`transistorBassMobileLayout`): FL Studio Mobile's build of the engine has
/// no sequencer, programs, delay, reverb or recorded 303 cycles, so the page
/// is the desktop one with those parts removed and the height cut to 266.
pub fn transistor_bass_mobile_layout() -> Layout {
    let mut layout = transistor_bass_layout();
    layout.height = 266;
    layout.items.retain(|item| {
        !(item.y >= 262.0f32
            || item
                .display
                .is_some_and(|d| d == "tbprogram" || d.starts_with("tbrow"))
            || item.param.is_some_and(|p| {
                p == "303 pulse"
                    || p == "Program"
                    || p == "Auto follow"
                    || p.starts_with("Sequence ")
                    || p == "Patch number"
            })
            || (item.label.is_some() && item.param.is_none() && item.y >= 39.0f32 && item.y <= 41.0f32))
    });
    layout
}

/// BeepMap's designed channel page (`beepMapLayout`).
pub fn beep_map_layout() -> Layout {
    layout_of(InstrumentKind::Beepmap)
}

/// Fruity Granulizer's designed channel page (`granulizerLayout`).
pub fn granulizer_layout() -> Layout {
    layout_of(InstrumentKind::Granulizer)
}

/// Wasp / Wasp XT (`waspLayout`): FL 2026 ships Wasp as a 64-bit placeholder
/// saying the plugin has no 64-bit version; the settings are kept and no
/// item carries a parameter.
pub fn wasp_layout() -> Layout {
    layout_of(InstrumentKind::Wasp)
}

//! Slice of `src/ui/ChannelSettings.cpp`: which instrument kinds have a settings window, the channel
//! frame's header geometry, and its tab model. The windows themselves stay host glue.

use lynx_core::song::channel::{ChannelDef, InstrumentKind};

/// Whether a channel button of this kind opens a settings window (a hosted plugin, the Patcher,
/// DirectWave and the video player have their own windows instead).
pub fn has_channel_settings(kind: InstrumentKind) -> bool {
    use InstrumentKind::*;
    !matches!(kind, Plugin | Patcher | Videoplayer | Directwave)
}

/// The channel frame's header strip height (FL's 46 px strip).
pub const CHANNEL_FRAME_HEADER_HEIGHT: i32 = 46;
/// The ON/PAN/VOL/PITCH/RANGE/TRACK strip's width (from the window's right edge).
pub const CHANNEL_HEADER_CONTROLS_WIDTH: i32 = 232;
/// An effect slot's ON/MIX LEVEL strip width.
pub const EFFECT_HEADER_CONTROLS_WIDTH: i32 = 82;
/// FL's icon tabs are 44 px wide, side by side, with a 1 px line closing each.
pub const CHANNEL_TAB_WIDTH: i32 = 44;

/// One tab of the channel frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChannelTab {
    /// The instrument page: "Sample" for the Sampler / audio clip, "Plugin" for everything else.
    Instrument,
    /// "Envelope / instrument" (or "Plugin options" for a plugin voice processor).
    Envelope,
    /// The wrench tab: levels, polyphony, time, cut groups, arpeggiator.
    Misc,
}

/// The frame's tabs in order: the instrument page (when it is shown inline), the envelope page (when
/// there is one), and — for a real channel, not a Patcher node — Misc last.
pub fn channel_tabs(has_instrument_page: bool, has_envelope_page: bool, is_node: bool) -> Vec<ChannelTab> {
    let mut tabs = Vec::new();
    if has_instrument_page {
        tabs.push(ChannelTab::Instrument);
    }
    if has_envelope_page {
        tabs.push(ChannelTab::Envelope);
    }
    if !is_node {
        tabs.push(ChannelTab::Misc);
    }
    tabs
}

/// Resolves a requested tab index: the channel window's `tab < 0` means Misc.
pub fn channel_tab_index(requested: i32, tab_count: usize) -> Option<usize> {
    if tab_count == 0 {
        return None;
    }
    if requested < 0 {
        Some(tab_count - 1)
    } else {
        Some((requested as usize).min(tab_count - 1))
    }
}

/// The instrument tab's title: Sampler and audio-clip channels take FL's "Sample settings" sheet.
pub fn instrument_tab_title(kind: InstrumentKind) -> &'static str {
    if matches!(kind, InstrumentKind::Sampler | InstrumentKind::AudioClip) {
        "Sample"
    } else {
        "Plugin"
    }
}

/// FL 2026's Sampler window keeps one size on all its tabs; every other channel window takes the
/// shown tab's size.
pub fn channel_tabs_one_size(kind: InstrumentKind) -> bool {
    kind == InstrumentKind::Sampler
}

/// Whether the channel has LYNX's "Envelope / instrument" page: the synth and the sampler.
pub fn has_envelope_tab(kind: InstrumentKind) -> bool {
    matches!(kind, InstrumentKind::Synth | InstrumentKind::Sampler)
}

/// Whether the instrument page is the model page (a knob list) rather than the sampler settings.
/// The C++ also asks `lynxdrums::isDrum`; that is the four LYNX drums, listed here.
pub fn is_model_kind(kind: InstrumentKind) -> bool {
    use InstrumentKind::*;
    matches!(
        kind,
        Sakura
            | Drumpad
            | Boobass
            | Drumsynth
            | Harmless
            | Harmor
            | Gms
            | Morphine
            | Ogun
            | Minisynth
            | Dx10
            | Kepler
            | KeplerExo
            | Poizone
            | Fruitkick
            | Bassdrum
            | Toxic
            | Threeosc
            | Autogun
            | Transistorbass
            | Simsynth
            | Wasp
            | Plucked
            | Beepmap
            | Sawer
            | Flkeys
            | Granulizer
            | Drumaxx
            | Slayer
            | Fruitydance
            | Sytrus
            | PocketSuperSaw
            | Braid
            | Kick
            | Snare
            | Clap
            | Hat
    )
}

/// Whether a Patcher node has a built-in generator editor: the instrument page of a channel, plus
/// the envelope tab for the synth and the sampler.
pub fn has_node_editor(channel: &ChannelDef) -> bool {
    let kind = channel.instrument;
    matches!(kind, InstrumentKind::Synth | InstrumentKind::Sampler)
        || is_model_kind(kind)
        || matches!(kind, InstrumentKind::Tetra | InstrumentKind::Helix | InstrumentKind::LynxModel)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_with_settings_windows() {
        // ChannelSettings.cpp `hasChannelSettings`: everything but the hosted/own-window kinds
        for k in [InstrumentKind::Synth, InstrumentKind::Sampler, InstrumentKind::AudioClip, InstrumentKind::Sytrus,
                  InstrumentKind::Kick, InstrumentKind::Hat, InstrumentKind::Clap, InstrumentKind::Snare] {
            assert!(has_channel_settings(k), "{k:?}");
        }
        for k in [InstrumentKind::Plugin, InstrumentKind::Patcher, InstrumentKind::Videoplayer, InstrumentKind::Directwave] {
            assert!(!has_channel_settings(k), "{k:?}");
        }
    }

    #[test]
    fn header_geometry() {
        assert_eq!(CHANNEL_FRAME_HEADER_HEIGHT, 46);
        assert_eq!(CHANNEL_HEADER_CONTROLS_WIDTH, 232);
        assert_eq!(EFFECT_HEADER_CONTROLS_WIDTH, 82);
        assert_eq!(CHANNEL_TAB_WIDTH, 44);
    }

    #[test]
    fn tab_model() {
        assert_eq!(channel_tabs(true, true, false), vec![ChannelTab::Instrument, ChannelTab::Envelope, ChannelTab::Misc]);
        assert_eq!(channel_tabs(false, false, false), vec![ChannelTab::Misc], "a hosted plugin: the Misc tab alone");
        assert_eq!(channel_tabs(true, true, true), vec![ChannelTab::Instrument, ChannelTab::Envelope], "a Patcher node: no Misc");
        assert_eq!(channel_tab_index(-1, 3), Some(2), "tab < 0 = Misc");
        assert_eq!(channel_tab_index(9, 3), Some(2), "clamped to the last tab");
        assert_eq!(channel_tab_index(0, 0), None);
        assert_eq!(instrument_tab_title(InstrumentKind::Sampler), "Sample");
        assert_eq!(instrument_tab_title(InstrumentKind::AudioClip), "Sample");
        assert_eq!(instrument_tab_title(InstrumentKind::Harmless), "Plugin");
        assert!(channel_tabs_one_size(InstrumentKind::Sampler));
        assert!(!channel_tabs_one_size(InstrumentKind::Synth));
    }

    #[test]
    fn envelope_tab_only_for_synth_and_sampler() {
        // ChannelSettings.cpp `hasEnvelopeTab`
        assert!(has_envelope_tab(InstrumentKind::Synth));
        assert!(has_envelope_tab(InstrumentKind::Sampler));
        for k in [
            InstrumentKind::Plugin,
            InstrumentKind::AudioClip,
            InstrumentKind::Fruityslicer,
            InstrumentKind::Sytrus,
            InstrumentKind::Kick,
        ] {
            assert!(!has_envelope_tab(k), "{k:?}");
        }
        // having a settings window does not imply an envelope tab
        assert!(has_channel_settings(InstrumentKind::Fruityslicer));
        assert!(!has_envelope_tab(InstrumentKind::Fruityslicer));
    }

    #[test]
    fn model_kinds_match_the_cpp_list() {
        // ChannelSettings.cpp `isModelKind`: every listed kind, the drums via lynxdrums::isDrum
        for k in [
            InstrumentKind::Sakura,
            InstrumentKind::Drumpad,
            InstrumentKind::Boobass,
            InstrumentKind::Drumsynth,
            InstrumentKind::Harmless,
            InstrumentKind::Harmor,
            InstrumentKind::Gms,
            InstrumentKind::Morphine,
            InstrumentKind::Ogun,
            InstrumentKind::Minisynth,
            InstrumentKind::Dx10,
            InstrumentKind::Kepler,
            InstrumentKind::KeplerExo,
            InstrumentKind::Poizone,
            InstrumentKind::Fruitkick,
            InstrumentKind::Bassdrum,
            InstrumentKind::Toxic,
            InstrumentKind::Threeosc,
            InstrumentKind::Autogun,
            InstrumentKind::Transistorbass,
            InstrumentKind::Simsynth,
            InstrumentKind::Wasp,
            InstrumentKind::Plucked,
            InstrumentKind::Beepmap,
            InstrumentKind::Sawer,
            InstrumentKind::Flkeys,
            InstrumentKind::Granulizer,
            InstrumentKind::Drumaxx,
            InstrumentKind::Slayer,
            InstrumentKind::Fruitydance,
            InstrumentKind::Sytrus,
            InstrumentKind::PocketSuperSaw,
            InstrumentKind::Braid,
            InstrumentKind::Kick,
            InstrumentKind::Snare,
            InstrumentKind::Clap,
            InstrumentKind::Hat,
        ] {
            assert!(is_model_kind(k), "{k:?}");
        }
        for k in [
            InstrumentKind::Synth,
            InstrumentKind::Sampler,
            InstrumentKind::AudioClip,
            InstrumentKind::Plugin,
            InstrumentKind::Patcher,
            InstrumentKind::Directwave,
            InstrumentKind::Videoplayer,
            InstrumentKind::Soundfont,
            InstrumentKind::Layer,
            InstrumentKind::Dashboard,
            InstrumentKind::Voltage,
            InstrumentKind::Vfx,
            InstrumentKind::Wavetraveller,
            InstrumentKind::Fruityslicer,
            InstrumentKind::Slicex,
            InstrumentKind::Fpc,
            InstrumentKind::Tetra,
            InstrumentKind::Helix,
            InstrumentKind::LynxModel,
            InstrumentKind::Controller,
            InstrumentKind::MidiOut,
        ] {
            assert!(!is_model_kind(k), "{k:?}");
        }
    }

    #[test]
    fn patcher_node_editors() {
        // ChannelSettings.cpp `hasNodeEditor`: synth / sampler, the model kinds, Tetra, Helix and LynxModel
        let node = |kind| ChannelDef { instrument: kind, ..ChannelDef::default() };
        for k in [
            InstrumentKind::Synth,
            InstrumentKind::Sampler,
            InstrumentKind::Sytrus,
            InstrumentKind::Kick,
            InstrumentKind::Tetra,
            InstrumentKind::Helix,
            InstrumentKind::LynxModel,
        ] {
            assert!(has_node_editor(&node(k)), "{k:?}");
        }
        for k in [
            InstrumentKind::Plugin,
            InstrumentKind::Patcher,
            InstrumentKind::AudioClip,
            InstrumentKind::Fpc,
            InstrumentKind::Soundfont,
            InstrumentKind::MidiOut,
        ] {
            assert!(!has_node_editor(&node(k)), "{k:?}");
        }
    }
}

//! Slice of `src/ui/ChannelSettings.cpp`: which instrument kinds have a settings window, the channel
//! frame's header geometry, and its tab model. The windows themselves stay host glue.

use lynx_core::song::channel::InstrumentKind;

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
}

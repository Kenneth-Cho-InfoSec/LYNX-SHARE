//! The channel window's frame: its tabs, their sizes and the page of each tab. Port of the logic of
//! `ChannelFrame` (and its helpers) in `src/ui/ChannelSettings.cpp`; the strip and the pages are drawn by
//! the host.

use lynx_core::song::channel::InstrumentKind;
use lynx_platform::window_places::Rect;


pub const HEADER_HEIGHT: i32 = 46;
pub const TAB_WIDTH: i32 = 44;
pub const TAB_GAP: i32 = 1;
pub const MENU_ARROW_WIDTH: i32 = 20;
pub const PRESET_MAX_WIDTH: i32 = 280;
/// The preset bar moved into the window's title bar.
pub const TITLE_PRESETS_WIDTH: i32 = 190;

/// What a tab shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabKind {
    /// The Sampler / audio clip sheet.
    Sample,
    /// The instrument's own settings.
    Plugin,
    /// The envelopes and LFOs (or FL's plugin voice page).
    Envelope,
    /// The same tab, named for a plugin generator's voice processor.
    PluginOptions,
    /// Levels, polyphony, time, tracking, cut groups, arpeggiator, echo.
    Misc,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tab {
    pub kind: TabKind,
    pub title: &'static str,
}

impl Tab {
    pub fn new(kind: TabKind) -> Self {
        let title = match kind {
            TabKind::Sample => "Sample",
            TabKind::Plugin => "Plugin",
            TabKind::Envelope => "Envelope / instrument",
            TabKind::PluginOptions => "Plugin options",
            TabKind::Misc => "Misc",
        };
        Self { kind, title }
    }
}

/// FL's Envelope / instrument tab exists for LYNX's synth and sampler.
pub fn has_envelope_tab(kind: InstrumentKind) -> bool {
    matches!(kind, InstrumentKind::Synth | InstrumentKind::Sampler)
}

/// The instrument page's tab: FL's "Sample settings" sheet for the Sampler and an audio clip, a
/// "Plugin editor" sheet for every other generator.
pub fn instrument_tab(kind: InstrumentKind) -> Tab {
    Tab::new(if matches!(kind, InstrumentKind::Sampler | InstrumentKind::AudioClip) { TabKind::Sample } else { TabKind::Plugin })
}

/// The envelope page's tab, named "Plugin options" for a plugin generator's voice processor.
pub fn envelope_tab(plugin_voice: bool) -> Tab {
    Tab::new(if plugin_voice { TabKind::PluginOptions } else { TabKind::Envelope })
}

/// The frame's tabs, in order. `node`: a Patcher node's frame (no channel header, no Misc tab).
pub fn tabs(has_instrument_page: bool, kind: InstrumentKind, has_envelope_page: bool, plugin_voice: bool, node: bool) -> Vec<Tab> {
    let mut out = Vec::new();
    if has_instrument_page {
        out.push(instrument_tab(kind));
    }
    if has_envelope_page {
        out.push(envelope_tab(plugin_voice));
    }
    if !node {
        out.push(Tab::new(TabKind::Misc));
    }
    out
}

/// The instrument page a channel's kind gets (the C++ `makeChannelSettingsPanel` dispatch).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstrumentPage {
    Synth,
    /// The sampler/audio-clip settings panel (and the C++ fallback).
    SamplerSettings,
    /// Controller editor; host picks keyboard vs envelope controller from state.
    Controller,
    MidiOut,
    SoundFont,
    Layer,
    Dashboard,
    Voltage,
    Vfx,
    FruityDance,
    VideoPlayer,
    WaveTraveller,
    FruitySlicer,
    Slicex,
    Fpc,
    Tetra,
    LynxModel,
    DirectWave,
    Helix,
    Model,
}

pub fn instrument_page(kind: InstrumentKind) -> InstrumentPage {
    use InstrumentKind::*;
    match kind {
        Synth => InstrumentPage::Synth,
        Controller => InstrumentPage::Controller,
        MidiOut => InstrumentPage::MidiOut,
        Soundfont => InstrumentPage::SoundFont,
        Layer => InstrumentPage::Layer,
        Dashboard => InstrumentPage::Dashboard,
        Voltage => InstrumentPage::Voltage,
        Vfx => InstrumentPage::Vfx,
        Fruitydance => InstrumentPage::FruityDance,
        Videoplayer => InstrumentPage::VideoPlayer,
        Wavetraveller => InstrumentPage::WaveTraveller,
        Fruityslicer => InstrumentPage::FruitySlicer,
        Slicex => InstrumentPage::Slicex,
        Fpc => InstrumentPage::Fpc,
        Tetra => InstrumentPage::Tetra,
        LynxModel => InstrumentPage::LynxModel,
        Directwave => InstrumentPage::DirectWave,
        Helix => InstrumentPage::Helix,
        _ if is_model_kind(kind) => InstrumentPage::Model,
        // Sampler, AudioClip, and the C++ fallback.
        _ => InstrumentPage::SamplerSettings,
    }
}

/// The kinds the knob-list model panel edits.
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

/// The kinds a Patcher node can edit with the same pages.
pub fn has_node_editor(kind: InstrumentKind) -> bool {
    kind == InstrumentKind::Synth
        || kind == InstrumentKind::Sampler
        || is_model_kind(kind)
        || kind == InstrumentKind::Tetra
        || kind == InstrumentKind::Helix
        || kind == InstrumentKind::LynxModel
}

/// The header's height: 46, or 0 when collapsed.
pub fn header_height(collapsed: bool) -> i32 {
    if collapsed { 0 } else { HEADER_HEIGHT }
}

/// A shown tab is clamped into the frame's tabs.
pub fn clamp_tab(index: i32, count: i32) -> i32 {
    index.clamp(0, (count - 1).max(0))
}

/// The window's size: the shown tab's own size under the header; a Sampler window keeps one size on all
/// its tabs (the largest page's).
pub fn desired_size(one_size: bool, current: i32, sizes: &[(i32, i32)], collapsed: bool) -> (i32, i32) {
    let hh = header_height(collapsed);
    if one_size {
        let mut width = 1;
        let mut height = 1;
        for &(w, h) in sizes {
            width = width.max(w);
            height = height.max(h);
        }
        return (width, hh + height);
    }
    if current < 0 || current as usize >= sizes.len() {
        return (1, hh + 1);
    }
    let (w, h) = sizes[current as usize];
    (w.max(1), hh + h.max(1))
}

/// A page's place: its own size, centred under the header.
pub fn page_rect(body: Rect, page: (i32, i32)) -> Rect {
    let w = page.0.min(body.w).max(0);
    let h = page.1.min(body.h).max(0);
    Rect::new(body.x + (body.w - w) / 2, body.y, w, h)
}

/// The tabs' places in the header strip (after the ▸ arrow when it shows).
pub fn tab_rects(width: i32, count: usize, menu_arrow: bool) -> Vec<Rect> {
    let mut x = if menu_arrow { MENU_ARROW_WIDTH } else { 0 };
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        out.push(Rect::new(x, 0, TAB_WIDTH.min(width - x).max(0), HEADER_HEIGHT - 1));
        x += TAB_WIDTH + TAB_GAP;
    }
    out
}

/// The preset bar's place in the strip: after the tabs, up to 280 px, before the header controls.
pub fn preset_rect(width: i32, controls_x: i32, tabs_end: i32) -> Rect {
    let x = tabs_end + 8;
    let room = (if controls_x > 0 { controls_x } else { width }) - 8 - x;
    let w = room.clamp(0, PRESET_MAX_WIDTH);
    Rect::new(x, (HEADER_HEIGHT - 1 - 22) / 2, w, 22)
}

/// The window's title after a preset loaded: the channel's old name at the start becomes the preset's.
pub fn preset_rename_title(old_name: &str, new_name: &str, title: &str) -> Option<String> {
    if old_name.is_empty() || !title.starts_with(old_name) {
        return None;
    }
    Some(format!("{new_name}{}", &title[old_name.len()..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_lists() {
        assert_eq!(tabs(true, InstrumentKind::Sampler, true, false, false).iter().map(|t| t.kind).collect::<Vec<_>>(), [TabKind::Sample, TabKind::Envelope, TabKind::Misc]);
        assert_eq!(tabs(true, InstrumentKind::Threeosc, false, true, false)[0].kind, TabKind::Plugin);
        assert_eq!(tabs(true, InstrumentKind::Threeosc, true, true, false)[1].kind, TabKind::PluginOptions);
        assert_eq!(tabs(false, InstrumentKind::Plugin, false, false, true), vec![]);
        assert_eq!(tabs(false, InstrumentKind::Plugin, false, false, false), vec![Tab::new(TabKind::Misc)]);
        assert!(has_envelope_tab(InstrumentKind::Synth));
        assert!(!has_envelope_tab(InstrumentKind::Threeosc));
        assert_eq!(instrument_tab(InstrumentKind::AudioClip).kind, TabKind::Sample);
        assert_eq!(instrument_tab(InstrumentKind::Wasp).kind, TabKind::Plugin);
        assert_eq!(envelope_tab(false), Tab::new(TabKind::Envelope));
        assert_eq!(envelope_tab(true), Tab::new(TabKind::PluginOptions));
        assert_eq!(Tab::new(TabKind::Sample).title, "Sample");
    }

    #[test]
    fn model_kinds_and_node_editors() {
        assert!(is_model_kind(InstrumentKind::Sakura));
        assert!(is_model_kind(InstrumentKind::Autogun));
        assert!(is_model_kind(InstrumentKind::Braid));
        assert!(is_model_kind(InstrumentKind::Kick));
        assert!(!is_model_kind(InstrumentKind::Sampler));
        assert!(!is_model_kind(InstrumentKind::Plugin));
        assert!(has_node_editor(InstrumentKind::Tetra));
        assert!(has_node_editor(InstrumentKind::LynxModel));
        assert!(has_node_editor(InstrumentKind::Wasp)); // a model kind
        assert!(!has_node_editor(InstrumentKind::Plugin));
        assert_eq!(instrument_page(InstrumentKind::Synth), InstrumentPage::Synth);
        assert_eq!(instrument_page(InstrumentKind::Sampler), InstrumentPage::SamplerSettings);
        assert_eq!(instrument_page(InstrumentKind::Sakura), InstrumentPage::Model);
        assert_eq!(instrument_page(InstrumentKind::Helix), InstrumentPage::Helix);
        assert_eq!(instrument_page(InstrumentKind::Plugin), InstrumentPage::SamplerSettings);
    }

    #[test]
    fn desired_sizes_follow_the_tab() {
        let sizes = [(100, 50), (300, 20), (120, 80)];
        assert_eq!(desired_size(false, 0, &sizes, false), (100, 96));
        assert_eq!(desired_size(false, 2, &sizes, true), (120, 80));
        assert_eq!(desired_size(false, 7, &sizes, false), (1, 47));
        assert_eq!(desired_size(true, 1, &sizes, false), (300, 126)); // the largest, one size
        assert_eq!(desired_size(true, 1, &[], true), (1, 1));
        assert_eq!(header_height(false), 46);
        assert_eq!(header_height(true), 0);
        assert_eq!(clamp_tab(9, 3), 2);
        assert_eq!(clamp_tab(-1, 3), 0);
        assert_eq!(clamp_tab(0, 0), 0);
    }

    #[test]
    fn page_is_centred() {
        let body = Rect::new(0, 46, 400, 200);
        assert_eq!(page_rect(body, (100, 50)), Rect::new(150, 46, 100, 50));
        assert_eq!(page_rect(body, (500, 50)), Rect::new(0, 46, 400, 50));
        assert_eq!(page_rect(body, (100, 500)), Rect::new(150, 46, 100, 200));
    }

    #[test]
    fn strip_layout() {
        let tabs = tab_rects(400, 3, true);
        assert_eq!(tabs[0], Rect::new(20, 0, 44, 45));
        assert_eq!(tabs[1].x, 65);
        assert_eq!(tabs[2].x, 110);
        assert_eq!(tab_rects(30, 2, false)[1], Rect::new(45, 0, 0, 45)); // clipped
        let p = preset_rect(800, 0, 110 + 44);
        assert_eq!(p, Rect::new(162, 11, 280, 22));
        let p = preset_rect(300, 250, 110 + 44);
        assert_eq!(p.w, 80);
    }

    #[test]
    fn preset_title_rename() {
        assert_eq!(preset_rename_title("Kick", "Snare", "Kick (Master)"), Some("Snare (Master)".into()));
        assert_eq!(preset_rename_title("Kick", "Snare", "Bass (Master)"), None);
        assert_eq!(preset_rename_title("", "Snare", "Kick"), None);
    }
}

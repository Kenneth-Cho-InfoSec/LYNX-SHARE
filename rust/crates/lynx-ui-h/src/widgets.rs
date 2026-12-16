//! Widget trees as data: what a page holds, where, its caption and whether it shows or is enabled.
//!
//! The JUCE components stay with the host ([`crate::render::RenderHost`] draws them); the pages'
//! arrangements are here. Port of the layout decisions of `PrecomputePanel::resized` and of the
//! visibility rules of `SettingsPanel` in `src/ui/ChannelSettings.cpp`.

use crate::geom::{centred, contains, cut_left, cut_right, cut_top, reduced, shrunk, RectF};
use lynx_platform::window_places::Rect;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WidgetKind {
    Group,
    Knob,
    Label,
    Toggle,
    Combo,
    Waveform,
    Button,
    Led,
}

/// One placed widget.
#[derive(Clone, Debug, PartialEq)]
pub struct Widget {
    pub id: &'static str,
    pub kind: WidgetKind,
    pub rect: Rect,
    pub caption: &'static str,
    pub visible: bool,
    pub enabled: bool,
}

impl Widget {
    pub fn new(id: &'static str, kind: WidgetKind, rect: Rect) -> Self {
        Self { id, kind, rect, caption: "", visible: true, enabled: true }
    }
    pub fn caption(mut self, caption: &'static str) -> Self {
        self.caption = caption;
        self
    }
}

/// A page's widgets in drawing order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WidgetTree {
    pub widgets: Vec<Widget>,
}

impl WidgetTree {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, widget: Widget) {
        self.widgets.push(widget);
    }

    pub fn get(&self, id: &str) -> Option<&Widget> {
        self.widgets.iter().find(|w| w.id == id)
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut Widget> {
        self.widgets.iter_mut().find(|w| w.id == id)
    }

    pub fn set_visible(&mut self, id: &str, visible: bool) -> bool {
        match self.get_mut(id) {
            Some(w) => {
                w.visible = visible;
                true
            }
            None => false,
        }
    }

    pub fn set_enabled(&mut self, id: &str, enabled: bool) -> bool {
        match self.get_mut(id) {
            Some(w) => {
                w.enabled = enabled;
                true
            }
            None => false,
        }
    }

    /// The widget under a point: the last drawn one wins (as the components stack).
    pub fn hit(&self, x: i32, y: i32) -> Option<&Widget> {
        self.widgets.iter().rev().find(|w| w.visible && contains(w.rect, x, y))
    }

    /// What the host draws, in order.
    pub fn paint_order(&self) -> impl Iterator<Item = &Widget> {
        self.widgets.iter().filter(|w| w.visible)
    }
}

/// The Precomputed effects page's layout (the C++ `PrecomputePanel::resized`, 500 × 560).
pub fn precompute_page(width: i32, height: i32) -> WidgetTree {
    let mut t = WidgetTree::new();
    let mut area = reduced(Rect::new(0, 0, width, height), 12, 12);
    let mut rows = cut_top(&mut area, 4 * 26);
    let half = rows.w / 2;
    let mut left = cut_left(&mut rows, half);
    for (id, caption) in [("removeDc", "Remove DC offset"), ("normalize", "Normalize"), ("polarity", "Reverse polarity"), ("fadeStereo", "Fade stereo")] {
        t.push(Widget::new(id, WidgetKind::Toggle, cut_top(&mut left, 26)).caption(caption));
    }
    for (id, caption) in [("swapStereo", "Swap stereo"), ("useLoops", "Use loop points"), ("pingPong", "Ping pong loop")] {
        t.push(Widget::new(id, WidgetKind::Toggle, cut_top(&mut rows, 26)).caption(caption));
    }
    cut_top(&mut area, 10);
    let mut knob_row = cut_top(&mut area, 110);
    let w = knob_row.w / 4;
    for (id, caption) in [("fadeIn", "Fade in"), ("fadeOut", "Fade out"), ("crossfade", "Crossfade"), ("trim", "Trim")] {
        let mut column = cut_left(&mut knob_row, w);
        t.push(Widget::new(format_label(id), WidgetKind::Label, cut_top(&mut column, 18)).caption(caption));
        t.push(Widget::new(id, WidgetKind::Knob, column));
    }
    cut_top(&mut area, 12);
    let mut row = cut_top(&mut area, 26);
    t.push(Widget::new("declickLabel", WidgetKind::Label, cut_left(&mut row, 140)).caption("Declicking mode"));
    t.push(Widget::new("declick", WidgetKind::Combo, cut_left(&mut row, 220)));
    cut_top(&mut area, 14);
    t.push(Widget::new("legacyHeader", WidgetKind::Label, cut_top(&mut area, 20)).caption("Legacy effects"));
    let mut layout_row = |r: Rect, ids: &[(&'static str, &'static str)]| -> Rect {
        let mut r = r;
        let w = r.w / 5;
        for &(id, _caption) in ids {
            let column = cut_left(&mut r, w);
            t.push(Widget::new(id, WidgetKind::Knob, column));
        }
        r
    };
    layout_row(cut_top(&mut area, 96), &[("boost", "Boost"), ("eq", "EQ"), ("ringMix", "RM mix"), ("ringFreq", "RM freq"), ("pogo", "Pogo")]);
    cut_top(&mut area, 6);
    let mut last = layout_row(cut_top(&mut area, 96), &[("cutoff", "Cut"), ("resonance", "Res"), ("stereoDelay", "Stereo delay"), ("reverbAmount", "Reverb")]);
    cut_top(&mut last, 22);
    t.push(Widget::new("reverbType", WidgetKind::Combo, reduced(cut_top(&mut last, 24), 4, 0)).caption("Reverb type"));
    cut_top(&mut last, 8);
    t.push(Widget::new("clip", WidgetKind::Toggle, reduced(cut_top(&mut last, 24), 4, 0)).caption("Clip"));
    t
}

/// The LYNX Synth page's layout (the C++ `SynthPanel::resized`).
pub fn synth_page(width: i32, height: i32) -> WidgetTree {
    let mut t = WidgetTree::new();
    let mut area = reduced(Rect::new(0, 0, width, height), 10, 10);
    let mut top_row = cut_top(&mut area, 24);
    t.push(Widget::new("presetBox", WidgetKind::Combo, cut_left(&mut top_row, 200)));
    t.push(Widget::new("mono", WidgetKind::Toggle, shrunk(cut_left(&mut top_row, 90), 16, 0, 0, 0)));
    t.push(Widget::new("am", WidgetKind::Toggle, cut_left(&mut top_row, 52)));
    t.push(Widget::new("ring", WidgetKind::Toggle, cut_left(&mut top_row, 60)));
    t.push(Widget::new("flPresets", WidgetKind::Button, reduced(cut_left(&mut top_row, 130), 4, 0)));
    t.push(Widget::new("portaOn", WidgetKind::Toggle, cut_left(&mut top_row, 70)));
    t.push(Widget::new("filterTypeBox", WidgetKind::Combo, cut_right(&mut top_row, 140)));

    cut_top(&mut area, 6);
    let mut header = cut_top(&mut area, 16);
    cut_left(&mut header, 150);
    for id in ["oscLabelOctave", "oscLabelSemitones", "oscLabelDetune", "oscLabelPan", "oscLabelLevel"] {
        t.push(Widget::new(id, WidgetKind::Label, cut_left(&mut header, 88)));
    }

    let osc_rows = [
        ("osc1Title", "osc1Wave", ["osc1Octave", "osc1Semitones", "osc1Detune", "osc1Pan", "osc1Level"]),
        ("osc2Title", "osc2Wave", ["osc2Octave", "osc2Semitones", "osc2Detune", "osc2Pan", "osc2Level"]),
        ("osc3Title", "osc3Wave", ["osc3Octave", "osc3Semitones", "osc3Detune", "osc3Pan", "osc3Level"]),
    ];
    for (title_id, wave_id, knob_ids) in osc_rows {
        let mut line = cut_top(&mut area, 64);
        t.push(Widget::new(title_id, WidgetKind::Label, centred(cut_left(&mut line, 50), 50, 24)));
        t.push(Widget::new(wave_id, WidgetKind::Combo, centred(cut_left(&mut line, 100), 96, 24)));
        for id in knob_ids {
            t.push(Widget::new(id, WidgetKind::Knob, cut_left(&mut line, 88)));
        }
    }

    cut_top(&mut area, 10);
    let mut names = cut_top(&mut area, 16);
    let w = area.w / 9;
    let main_knobs = [
        ("attackLabel", "attack"),
        ("decayLabel", "decay"),
        ("sustainLabel", "sustain"),
        ("releaseLabel", "release"),
        ("cutoffLabel", "cutoff"),
        ("resonanceLabel", "resonance"),
        ("portaLabel", "porta"),
        ("fmLabel", "fm"),
        ("fmDecayLabel", "fmDecay"),
    ];
    for (label_id, _) in main_knobs {
        t.push(Widget::new(label_id, WidgetKind::Label, cut_left(&mut names, w)));
    }
    let mut knobs_row = cut_top(&mut area, 80);
    for (_, knob_id) in main_knobs {
        t.push(Widget::new(knob_id, WidgetKind::Knob, cut_left(&mut knobs_row, w)));
    }

    cut_top(&mut area, 6);
    let mut names2 = cut_top(&mut area, 16);
    let second_knobs = [
        ("keyTrackLabel", "keyTrack"),
        ("sweepLabel", "sweep"),
        ("sweepTimeLabel", "sweepTime"),
        ("bandLowLabel", "bandLow"),
        ("bandMidLabel", "bandMid"),
        ("bandHighLabel", "bandHigh"),
    ];
    for (label_id, _) in second_knobs {
        t.push(Widget::new(label_id, WidgetKind::Label, cut_left(&mut names2, w)));
    }
    let mut knobs_row2 = cut_top(&mut area, 80);
    for (_, knob_id) in second_knobs {
        t.push(Widget::new(knob_id, WidgetKind::Knob, cut_left(&mut knobs_row2, w)));
    }

    cut_top(&mut area, 12);
    t.push(Widget::new("modulationButton", WidgetKind::Button, centred(cut_top(&mut area, 26), 260, 26)));
    t
}

/// The physical-model / generator knob-grid page's layout (the C++ `ModelPanel::resized` fallback grid).
pub fn model_grid_page(width: i32, knob_count: i32, has_sample_button: bool, granulizer_modes: bool) -> WidgetTree {
    let mut t = WidgetTree::new();
    if has_sample_button {
        t.push(Widget::new("sampleButton", WidgetKind::Button, Rect::new(width - 128, 4, 120, 24)));
    }
    let columns = 7;
    let w = 96;
    let h = 92;
    for i in 0..knob_count.max(0) {
        t.push(Widget::new("knob", WidgetKind::Knob, Rect::new(12 + (i % columns) * (w + 4), 46 + (i / columns) * (h + 18), w, h)));
    }
    if granulizer_modes {
        let rows = (knob_count.max(0) + columns - 1) / columns;
        let y = 46 + rows * (h + 18) + 4;
        t.push(Widget::new("granKeyToLabel", WidgetKind::Label, Rect::new(12, y, 150, 18)));
        t.push(Widget::new("granKeyTo", WidgetKind::Combo, Rect::new(12, y + 20, 150, 24)));
        t.push(Widget::new("granTransientsLabel", WidgetKind::Label, Rect::new(174, y, 150, 18)));
        t.push(Widget::new("granTransients", WidgetKind::Combo, Rect::new(174, y + 20, 150, 24)));
        t.push(Widget::new("granTempoLocked", WidgetKind::Toggle, Rect::new(336, y + 20, 140, 24)));
        t.push(Widget::new("granBeatsLabel", WidgetKind::Label, Rect::new(488, y, 200, 18)));
        t.push(Widget::new("granBeats", WidgetKind::Combo, Rect::new(488, y + 20, 200, 24)));
    }
    t
}

fn format_label(id: &str) -> &'static str {
    // the label ids are the knob ids with a suffix; they are only looked up, never shown
    match id {
        "fadeIn" => "fadeInLabel",
        "fadeOut" => "fadeOutLabel",
        "crossfade" => "crossfadeLabel",
        _ => "trimLabel",
    }
}

/// The Sampler page's controls an audio clip's channel leaves out (the C++ hides them).
pub const AUDIO_CLIP_HIDDEN: [&str; 27] = [
    "startOffsetKnob",
    "startOffsetLabel",
    "loopStartKnob",
    "loopStartLabel",
    "loopEndKnob",
    "loopEndLabel",
    "useLoops",
    "pingPong",
    "gain",
    "gainLabel",
    "attack",
    "attackLabel",
    "decay",
    "decayLabel",
    "sustain",
    "sustainLabel",
    "release",
    "releaseLabel",
    "cutoff",
    "cutoffLabel",
    "resonance",
    "resonanceLabel",
    "filterType",
    "cut",
    "porta",
    "modulationButton",
    // the placeholder keeps the list length honest if one is added
    "",
];

/// Hides the controls an audio clip's page has no use for.
pub fn hide_for_audio_clip(tree: &mut WidgetTree, clip_channel: bool) {
    if !clip_channel {
        return;
    }
    for id in AUDIO_CLIP_HIDDEN {
        if !id.is_empty() {
            tree.set_visible(id, false);
        }
    }
}

/// The Content box's enable rules from a loaded sample (FL greys them all without one).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ContentAvailability {
    pub has_sample: bool,
    pub has_loop: bool,
    pub sample_rate: f64,
    pub project_rate: f64,
    pub has_regions: bool,
    pub has_slice_markers: bool,
}

impl ContentAvailability {
    pub fn keep_on_disk(&self) -> bool {
        self.has_sample && crate::sampler_page::keep_on_disk_available(&lynx_core::song::channel::SamplerSettings::default(), self.has_loop)
    }
    pub fn resample(&self) -> bool {
        crate::sampler_page::resample_available(self.has_sample, self.sample_rate, self.project_rate)
    }
    pub fn load_regions(&self) -> bool {
        crate::sampler_page::load_regions_available(self.has_sample, self.has_regions)
    }
    pub fn load_slice_markers(&self) -> bool {
        crate::sampler_page::load_slice_markers_available(self.has_sample, self.has_slice_markers)
    }
}

/// Applies the Content rules to a tree's toggles.
pub fn apply_content_availability(tree: &mut WidgetTree, availability: ContentAvailability) {
    tree.set_enabled("keepOnDisk", availability.keep_on_disk());
    tree.set_enabled("resample", availability.resample());
    tree.set_enabled("loadRegions", availability.load_regions());
    tree.set_enabled("loadMarkers", availability.load_slice_markers());
}

/// One of the Sampler page's FL boxes (`SettingsPanel::Group`): its area, its caption
/// ("" for the File row, which has none) and where the caption tab starts, in form units.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsGroup {
    pub area: Rect,
    pub caption: &'static str,
    pub caption_left: i32,
}

/// The Sampler page's layout (`SettingsPanel::resized`): the widget tree, the FL boxes
/// the host paints behind the controls, the loop glyph's place, and the page scale.
#[derive(Clone, Debug, PartialEq)]
pub struct SettingsLayout {
    pub tree: WidgetTree,
    pub groups: Vec<SettingsGroup>,
    /// The loop glyph between the START and END captions; None on an audio clip's page.
    pub loop_glyph: Option<Rect>,
    pub scale: f32,
    pub offset_x: i32,
    /// The knob captions' font size: FL's 8.6 units scaled, clamped to 8…13.
    pub caption_font_size: f32,
    /// The file / mode texts' font size: FL's 12 units scaled, clamped to 9…17.
    pub text_font_size: f32,
}

/// Shows one side of the Precomputed effects box and hides the other
/// (the C++ `SettingsPanel::showLegacy`): cell 1 shows the legacy effects over
/// the effects, cell 0 shows the effects. Controls not in either list keep
/// their visibility.
pub fn apply_effects_target(tree: &mut WidgetTree, target: i32) {
    let legacy = crate::settings_panel::legacy_shown(target);
    for id in crate::settings_panel::EFFECTS_CONTROLS {
        tree.set_visible(id, !legacy);
    }
    for id in crate::settings_panel::LEGACY_CONTROLS {
        tree.set_visible(id, legacy);
    }
}

/// The Sampler page's layout (the C++ `SettingsPanel::resized`).
///
/// `file_extra` / `declick_extra` are the form-unit extras the File and Declicking-mode captions
/// take from their translations (at most 40 units, the file name / combo giving the room up;
/// [`crate::settings_panel::file_extra`] computes them in the C++'s terms). Every control is
/// placed — including the audio-clip page's, which the caller hides with [`hide_for_audio_clip`]
/// — and the legacy effects start hidden, as `showLegacy` leaves them at cell 0.
pub fn settings_page(width: i32, height: i32, clip_channel: bool, file_extra: i32, declick_extra: i32) -> SettingsLayout {
    use crate::settings_panel::{knob_and_label, page_offset_x, page_rect, page_scale};
    let scale = page_scale(width, height, clip_channel);
    let offset_x = page_offset_x(width, scale);
    let r = |x: i32, y: i32, w: i32, h: i32| page_rect(x, y, w, h, scale, offset_x);
    let file_extra = file_extra.clamp(0, 40);
    let declick_extra = declick_extra.clamp(0, 40);
    let mut t = WidgetTree::new();
    let knob = |t: &mut WidgetTree, id: &'static str, label_id: &'static str, caption: &'static str, x: i32, y: i32, label_x: i32, label_w: i32, size: i32| {
        let (k, l) = knob_and_label(x, y, label_x, label_w, size, scale, offset_x);
        t.push(Widget::new(id, WidgetKind::Knob, k));
        t.push(Widget::new(label_id, WidgetKind::Label, l).caption(caption));
    };
    // left column: File row, Content, Playback
    t.push(Widget::new("removeButton", WidgetKind::Button, r(243, 13, 19, 23)));
    t.push(Widget::new("locateButton", WidgetKind::Button, r(224, 13, 19, 23)));
    t.push(Widget::new("loadButton", WidgetKind::Button, r(192, 13, 32, 23)));
    t.push(Widget::new("fileLabel", WidgetKind::Label, r(11, 15, 24 + file_extra, 15)).caption("File"));
    t.push(Widget::new("fileName", WidgetKind::Label, r(38 + file_extra, 13, 152 - file_extra, 21)));
    t.push(Widget::new("keepOnDisk", WidgetKind::Toggle, r(12, 75, 126, 21)).caption("Keep on disk"));
    t.push(Widget::new("resample", WidgetKind::Toggle, r(12, 96, 126, 21)).caption("Resample"));
    t.push(Widget::new("loadRegions", WidgetKind::Toggle, r(140, 75, 128, 21)).caption("Load regions"));
    t.push(Widget::new("loadMarkers", WidgetKind::Toggle, r(140, 96, 128, 21)).caption("Load slice markers"));
    t.push(Widget::new("declickLabel", WidgetKind::Label, r(14, 126, 100 + declick_extra, 23)).caption("Declicking mode"));
    t.push(Widget::new("declick", WidgetKind::Combo, r(116 + declick_extra, 126, 152 - declick_extra, 23)));
    knob(&mut t, "startOffsetKnob", "startOffsetLabel", "START OFFSET", 26, 194, 9, 68, 34);
    knob(&mut t, "loopStartKnob", "loopStartLabel", "START", 80, 194, 66, 40, 34);
    knob(&mut t, "loopEndKnob", "loopEndLabel", "END", 118, 194, 112, 30, 34);
    t.push(Widget::new("useLoops", WidgetKind::Toggle, r(150, 191, 122, 21)).caption("Use loop points"));
    t.push(Widget::new("pingPong", WidgetKind::Toggle, r(150, 213, 122, 21)).caption("Ping pong loop"));
    // right column: Time stretching, Precomputed effects
    knob(&mut t, "stretchPitchKnob", "stretchPitchLabel", "PITCH", 291, 33, 285, 44, 32);
    knob(&mut t, "mulKnob", "mulLabel", "MUL", 333, 33, 327, 44, 32);
    knob(&mut t, "stretch", "stretchLabel", "TIME", 373, 33, 367, 44, 32);
    t.push(Widget::new("modeLabel", WidgetKind::Label, r(410, 31, 40, 23)).caption("Mode"));
    t.push(Widget::new("stretchMethod", WidgetKind::Combo, r(450, 31, 96, 23)));
    t.push(Widget::new("effectsTarget", WidgetKind::Button, r(284, 92, 46, 18)));
    t.push(Widget::new("removeDc", WidgetKind::Toggle, r(288, 116, 126, 23)).caption("Remove DC offset"));
    t.push(Widget::new("normalize", WidgetKind::Toggle, r(288, 138, 126, 23)).caption("Normalize"));
    t.push(Widget::new("reverse", WidgetKind::Toggle, r(288, 160, 126, 23)).caption("Reverse"));
    t.push(Widget::new("polarity", WidgetKind::Toggle, r(416, 116, 130, 23)).caption("Reverse polarity"));
    t.push(Widget::new("fadeStereo", WidgetKind::Toggle, r(416, 138, 130, 23)).caption("Fade stereo"));
    t.push(Widget::new("swapStereo", WidgetKind::Toggle, r(416, 160, 130, 23)).caption("Swap stereo"));
    knob(&mut t, "regionStart", "regionStartLabel", "SMP START", 290, 195, 280, 54, 34);
    knob(&mut t, "lengthKnob", "lengthLabel", "LENGTH", 332, 195, 326, 46, 34);
    knob(&mut t, "fadeIn", "fadeInLabel", "IN", 386, 195, 383, 40, 34);
    knob(&mut t, "fadeOut", "fadeOutLabel", "OUT", 425, 195, 422, 40, 34);
    knob(&mut t, "crossfade", "crossfadeLabel", "CROSSFADE", 472, 195, 459, 60, 34);
    knob(&mut t, "trim", "trimLabel", "TRIM", 511, 195, 508, 40, 34);
    // the legacy panel over the same box (FXLegacyPanel at 284, 113)
    knob(&mut t, "boost", "boostLabel", "BOOST", 291, 118, 285, 46, 34);
    knob(&mut t, "eq", "eqLabel", "EQ", 333, 118, 327, 46, 34);
    knob(&mut t, "ringMix", "ringMixLabel", "RM MIX", 381, 118, 375, 46, 34);
    knob(&mut t, "ringFreq", "ringFreqLabel", "RM FREQ", 421, 118, 415, 46, 34);
    knob(&mut t, "legacyCut", "legacyCutLabel", "CUT", 472, 117, 466, 46, 34);
    knob(&mut t, "legacyRes", "legacyResLabel", "RES", 511, 117, 505, 46, 34);
    t.push(Widget::new("clip", WidgetKind::Toggle, r(287, 167, 52, 16)).caption("Clip"));
    t.push(Widget::new("reverbType", WidgetKind::Combo, r(288, 199, 44, 22)));
    knob(&mut t, "reverbAmount", "reverbLabel", "REVERB", 333, 195, 324, 52, 34);
    knob(&mut t, "stereoDelay", "stereoDelayLabel", "STEREO DELAY", 381, 195, 362, 72, 34);
    knob(&mut t, "pogo", "pogoLabel", "POGO", 511, 195, 505, 46, 34);
    // the waveform under both columns, with its scroll bar
    t.push(Widget::new("wave", WidgetKind::Waveform, r(7, 255, 544, 112)));
    t.push(Widget::new("waveScroll", WidgetKind::Group, r(7, 368, 544, 14)));
    // LYNX extras (FL's page has no place for them)
    let extras = [
        ("gain", "gainLabel", "GAIN"),
        ("attack", "attackLabel", "ATTACK"),
        ("decay", "decayLabel", "DECAY"),
        ("sustain", "sustainLabel", "SUSTAIN"),
        ("release", "releaseLabel", "RELEASE"),
        ("cutoff", "cutoffLabel", "CUTOFF"),
        ("resonance", "resonanceLabel", "RESONANCE"),
    ];
    for (i, (id, label_id, caption)) in extras.iter().enumerate() {
        let x = 18 + 58 * i as i32;
        knob(&mut t, id, label_id, caption, x, 418, x - 12, 58, 36);
    }
    t.push(Widget::new("filterType", WidgetKind::Combo, r(432, 420, 110, 22)));
    t.push(Widget::new("cut", WidgetKind::Toggle, r(432, 446, 110, 21)).caption("Cut itself"));
    t.push(Widget::new("porta", WidgetKind::Toggle, r(432, 468, 110, 21)).caption("Porta"));
    t.push(Widget::new("modulationButton", WidgetKind::Button, r(18, 488, 260, 22)).caption("Modulation (envelopes and LFOs)..."));
    // the constructor shows the effects side first (showLegacy at cell 0)
    apply_effects_target(&mut t, 0);
    let mut groups = vec![
        SettingsGroup { area: r(7, 7, 268, 35), caption: "", caption_left: 0 },
        SettingsGroup { area: r(7, 50, 268, 110), caption: "Content", caption_left: 0 },
    ];
    if !clip_channel {
        groups.push(SettingsGroup { area: r(7, 168, 268, 79), caption: "Playback", caption_left: 0 });
    }
    groups.push(SettingsGroup { area: r(283, 7, 268, 76), caption: "Time stretching", caption_left: 0 });
    groups.push(SettingsGroup { area: r(283, 91, 268, 156), caption: "Precomputed effects", caption_left: 49 });
    if !clip_channel {
        groups.push(SettingsGroup { area: r(7, 390, 544, 128), caption: "LYNX extras", caption_left: 0 });
    }
    SettingsLayout {
        loop_glyph: if clip_channel { None } else { Some(r(105, 229, 10, 10)) },
        tree: t,
        groups,
        scale,
        offset_x,
        caption_font_size: crate::settings_panel::caption_font_size(scale),
        text_font_size: crate::settings_panel::text_font_size(scale),
    }
}

/// The caption font size of a group tab (`SettingsPanel::paint`): FL's 12.5 units scaled,
/// clamped to 10…18 (the host sets it bold, as `theme::font (…, true)` does).
pub fn settings_paint_caption_font_size(scale: f32) -> f32 {
    (12.5 * scale).clamp(10.0, 18.0)
}

/// One FL box as `SettingsPanel::paint` draws it: the rounded-rectangle area and its border
/// (the area reduced a fixed 0.5 px a side, radius 3, stroke 1 — none of these scale), plus
/// the caption tab when the box has a caption. Colours are the host's theme roles:
/// the box fills `bg3`, its border is `border`, its tab `bg4`.
#[derive(Clone, Debug, PartialEq)]
pub struct SettingsGroupPaint {
    pub area: RectF,
    pub border_area: RectF,
    pub corner_radius: f32,
    pub stroke_width: f32,
    pub caption_tab: Option<SettingsCaptionTab>,
}

/// A group box's caption tab (`SettingsPanel::paint`): a quadrilateral across the box's top
/// edge, slanted back by `0.45 × height` at its bottom-right, and the text rectangle inside it
/// (the caption, left-centred, `textPrimary`, starting 6 scaled units in).
#[derive(Clone, Debug, PartialEq)]
pub struct SettingsCaptionTab {
    pub caption: &'static str,
    /// The tab outline in order: top-left, top-right, bottom-right (slanted), bottom-left.
    pub points: [(f32, f32); 4],
    pub text_area: RectF,
    pub font_size: f32,
}

/// `SettingsPanel::paint` as data: every group box in `resized` order (the host first fills the
/// page `bg2`), and the loop glyph between the START and END captions (`textSecondary`; absent
/// on an audio clip's page, whose layout has none). The host makes the draw calls.
#[derive(Clone, Debug, PartialEq)]
pub struct SettingsPaint {
    pub groups: Vec<SettingsGroupPaint>,
    pub loop_glyph: Option<RectF>,
}

/// One group box's paint geometry at the page `scale`. `text_width` is the width of the caption
/// in the tab font, measured by the host (`GlyphArrangement::getStringWidth` in the C++); it is
/// unused for a box with no caption (the File row), which gets no tab.
pub fn settings_group_paint(group: &SettingsGroup, scale: f32, text_width: f32) -> SettingsGroupPaint {
    let area = RectF::new(group.area.x as f32, group.area.y as f32, group.area.w as f32, group.area.h as f32);
    let caption_tab = if group.caption.is_empty() {
        None
    } else {
        let h = 19.0 * scale;
        let w = text_width + 16.0 * scale;
        let x0 = area.x + group.caption_left as f32 * scale;
        Some(SettingsCaptionTab {
            caption: group.caption,
            points: [(x0, area.y), (x0 + w, area.y), (x0 + w - h * 0.45, area.y + h), (x0, area.y + h)],
            text_area: RectF::new(x0 + 6.0 * scale, area.y, w, h),
            font_size: settings_paint_caption_font_size(scale),
        })
    };
    SettingsGroupPaint {
        area,
        border_area: RectF::new(area.x + 0.5, area.y + 0.5, area.w - 1.0, area.h - 1.0),
        corner_radius: 3.0,
        stroke_width: 1.0,
        caption_tab,
    }
}

/// The whole page's paint geometry (`SettingsPanel::paint`), measuring each caption's text width
/// with `measure` (the host's font metrics at [`settings_paint_caption_font_size`]). A captionless
/// box is never measured, as in the C++.
pub fn settings_paint(layout: &SettingsLayout, mut measure: impl FnMut(&str) -> f32) -> SettingsPaint {
    SettingsPaint {
        groups: layout.groups.iter().map(|g| settings_group_paint(g, layout.scale, if g.caption.is_empty() { 0.0 } else { measure(g.caption) })).collect(),
        loop_glyph: layout.loop_glyph.map(|r| RectF::new(r.x as f32, r.y as f32, r.w as f32, r.h as f32)),
    }
}

/// The Misc page's layout (the C++ `MiscPanel::resized`, 800 × 360).
pub fn misc_page(width: i32, height: i32, two_lines: bool, reset_width: i32) -> WidgetTree {
    let mut t = WidgetTree::new();
    let mut area = reduced(Rect::new(0, 0, width, height), 8, 8);
    let knob_w = 50;
    let knob_h = if two_lines { 70 } else { 64 };
    let section = |t: &mut WidgetTree, id: &'static str, r: Rect, title: &'static str| -> Rect {
        t.push(Widget::new(id, WidgetKind::Group, r).caption(title));
        reduced(shrunk(r, 0, 20, 0, 0), 6, 4)
    };
    let row = |t: &mut WidgetTree, r: &mut Rect, ids: &[&'static str]| {
        let mut line = cut_top(r, knob_h);
        for &id in ids {
            t.push(Widget::new(id, WidgetKind::Knob, cut_left(&mut line, knob_w)));
        }
    };

    let mut top = cut_top(&mut area, if two_lines { 124 } else { 118 });
    {
        let mut levels = section(&mut t, "levelsSection", cut_left(&mut top, 4 * knob_w + 12), "Levels adjustment");
        row(&mut t, &mut levels, &["pan", "volume", "modX", "modY"]);
    }
    cut_left(&mut top, 6);
    {
        let mut poly = section(&mut t, "polySection", cut_left(&mut top, 2 * knob_w + 30), "Polyphony");
        row(&mut t, &mut poly, &["maxPoly", "slide"]);
        let mut toggles = cut_top(&mut poly, 22);
        t.push(Widget::new("porta", WidgetKind::Toggle, cut_left(&mut toggles, 64)));
        t.push(Widget::new("mono", WidgetKind::Toggle, toggles));
    }
    cut_left(&mut top, 6);
    {
        let mut time = section(&mut t, "timeSection", cut_left(&mut top, 3 * knob_w + 12), "Time");
        row(&mut t, &mut time, &["timeGate", "timeShift", "swing"]);
        t.push(Widget::new("fullPorta", WidgetKind::Toggle, cut_top(&mut time, 22)));
    }
    cut_left(&mut top, 6);
    {
        let title = top;
        let mut track = section(&mut t, "trackingSection", top, "Tracking");
        t.push(Widget::new("trackVol", WidgetKind::Button, Rect::new(title.x + title.w - 84, title.y + 2, 38, 16)));
        t.push(Widget::new("trackKey", WidgetKind::Button, Rect::new(title.x + title.w - 44, title.y + 2, 38, 16)));
        row(&mut t, &mut track, &["trackPan", "trackModX", "trackModY", "trackMid"]);
    }

    cut_top(&mut area, 6);
    let mut bottom = cut_top(&mut area, 130);
    {
        let mut group = section(&mut t, "groupSection", cut_left(&mut bottom, 2 * knob_w + 16), "Group");
        row(&mut t, &mut group, &["cut", "cutBy"]);
        t.push(Widget::new("cutSelf", WidgetKind::Button, reduced(cut_top(&mut group, 24), 4, 0)));
    }
    cut_left(&mut bottom, 6);
    {
        let mut arp = section(&mut t, "arpSection", cut_left(&mut bottom, 330), "Arpeggiator");
        let mut boxes = cut_left(&mut arp, 118);
        t.push(Widget::new("arpDirection", WidgetKind::Combo, cut_top(&mut boxes, 22)));
        cut_top(&mut boxes, 4);
        t.push(Widget::new("arpTime", WidgetKind::Combo, cut_top(&mut boxes, 22)));
        cut_top(&mut boxes, 4);
        t.push(Widget::new("arpChord", WidgetKind::Combo, cut_top(&mut boxes, 22)));
        cut_top(&mut boxes, 4);
        t.push(Widget::new("arpSlide", WidgetKind::Toggle, cut_top(&mut boxes, 22)));
        cut_left(&mut arp, 6);
        row(&mut t, &mut arp, &["arpRange", "arpGate", "arpRepeat"]);
    }
    cut_left(&mut bottom, 6);
    {
        let mut echo = section(&mut t, "echoSection", bottom, "Echo delay / fat mode");
        let mut line = cut_top(&mut echo, knob_h);
        let w = knob_w.min(line.w / 7);
        for id in ["echoFeed", "echoPan", "echoModX", "echoModY", "echoPitch", "echoTime", "echoCount"] {
            t.push(Widget::new(id, WidgetKind::Knob, cut_left(&mut line, w)));
        }
        let mut toggles = cut_top(&mut echo, 22);
        t.push(Widget::new("pingPong", WidgetKind::Toggle, cut_left(&mut toggles, 100)));
        t.push(Widget::new("fatMode", WidgetKind::Toggle, cut_left(&mut toggles, 100)));
    }

    cut_top(&mut area, 6);
    {
        let mut root_row = section(&mut t, "rootSection", cut_top(&mut area, 74), "Root note");
        let mut toggles = cut_left(&mut root_row, 100 + reset_width);
        t.push(Widget::new("mainPitch", WidgetKind::Toggle, cut_top(&mut toggles, 22)));
        let mut line = cut_top(&mut toggles, 22);
        t.push(Widget::new("rootReset", WidgetKind::Button, reduced(cut_right(&mut line, reset_width), 0, 1)));
        t.push(Widget::new("addToKey", WidgetKind::Toggle, line));
        let mut fine = cut_left(&mut root_row, 58);
        row(&mut t, &mut fine, &["fineTune"]);
        t.push(Widget::new("rootKeys", WidgetKind::Button, reduced(root_row, 4, 2)));
    }
    t
}


/// The physical-model / generator knob-grid page's layout (the C++ `ModelPanel::resized` fallback grid).

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hit_test_prefers_the_last_drawn() {
        let mut t = WidgetTree::new();
        t.push(Widget::new("a", WidgetKind::Group, Rect::new(0, 0, 100, 100)));
        t.push(Widget::new("b", WidgetKind::Knob, Rect::new(10, 10, 20, 20)));
        t.push(Widget::new("c", WidgetKind::Knob, Rect::new(15, 15, 20, 20)));
        assert_eq!(t.hit(5, 5).unwrap().id, "a");
        assert_eq!(t.hit(16, 16).unwrap().id, "c");
        assert_eq!(t.hit(12, 12).unwrap().id, "b");
        assert_eq!(t.hit(200, 200), None);
        t.set_visible("c", false);
        assert_eq!(t.hit(16, 16).unwrap().id, "b");
        assert_eq!(t.paint_order().count(), 2);
        assert!(!t.set_visible("nope", false));
        assert!(t.set_enabled("b", false));
        assert!(!t.get("b").unwrap().enabled);
        assert!(t.get_mut("b").is_some());
        assert!(t.get_mut("nope").is_none());
    }

    #[test]
    fn widget_builder_sets_the_caption() {
        let w = Widget::new("k", WidgetKind::Knob, Rect::new(1, 2, 3, 4)).caption("Gain");
        assert_eq!(w.caption, "Gain");
        assert!(w.visible && w.enabled);
        assert_eq!(w.rect, Rect::new(1, 2, 3, 4));
    }

    #[test]
    fn precompute_page_is_four_26px_toggle_rows_then_knobs() {
        let t = precompute_page(500, 560);
        let remove = t.get("removeDc").unwrap();
        assert_eq!(remove.rect, Rect::new(12, 12, 238, 26));
        let normalize = t.get("normalize").unwrap();
        assert_eq!(normalize.rect.y, 38);
        assert_eq!(t.get("swapStereo").unwrap().rect.x, 250);
        // the four quick-fade knobs split a 110 px row
        let fade = t.get("fadeIn").unwrap();
        assert_eq!(fade.rect.w, 119);
        assert_eq!(t.get("fadeInLabel").unwrap().rect.h, 18);
        assert_eq!(t.get("trim").unwrap().rect.x, 12 + 3 * 119);
        assert_eq!(t.get("declickLabel").unwrap().rect.w, 140);
        assert_eq!(t.get("declick").unwrap().rect.x, 152);
        assert!(t.get("legacyHeader").is_some());
        assert_eq!(t.get("boost").unwrap().rect.w, 95); // 476 / 5
        assert!(t.get("reverbType").unwrap().rect.w < 95);
        assert!(t.get("clip").is_some());
        // the page is all inside its bounds
        for w in &t.widgets {
            assert!(w.rect.y >= 0 && w.rect.y + w.rect.h <= 560, "{:?}", w);
        }
    }

    #[test]
    fn precompute_page_odd_width_keeps_juce_integer_remainders() {
        // PrecomputePanel::resized at an odd width: integer division leaves the last pixels unused.
        let t = precompute_page(501, 560);
        assert_eq!(t.get("removeDc").unwrap().rect.w, 238); // (501 - 24) / 2
        assert_eq!(t.get("swapStereo").unwrap().rect.x, 12 + 238);
        assert_eq!(t.get("swapStereo").unwrap().rect.w, 239);
        assert_eq!(t.get("fadeIn").unwrap().rect.w, 119); // 477 / 4
        assert_eq!(t.get("trim").unwrap().rect.x + t.get("trim").unwrap().rect.w, 12 + 4 * 119); // 1 px unused
        assert_eq!(t.get("boost").unwrap().rect.w, 95); // 477 / 5
        assert_eq!(t.get("pogo").unwrap().rect.x + t.get("pogo").unwrap().rect.w, 12 + 5 * 95); // 2 px unused
        assert_eq!(t.get("reverbType").unwrap().rect.x, 396); // 12 + 4 * 95 + 4
        assert_eq!(t.get("reverbType").unwrap().rect.w, 89); // 477 - 4 * 95 - 8
        assert_eq!(t.get("clip").unwrap().rect, Rect::new(396, 464, 89, 24));
    }

    #[test]
    fn hit_is_half_open_and_ignores_hidden_or_empty() {
        // JUCE's Rectangle::contains: the left / top edge is inside, the right / bottom edge is not.
        let mut t = WidgetTree::new();
        t.push(Widget::new("under", WidgetKind::Group, Rect::new(0, 0, 10, 10)));
        t.push(Widget::new("top", WidgetKind::Knob, Rect::new(10, 10, 20, 20)));
        t.push(Widget::new("empty", WidgetKind::Knob, Rect::new(15, 15, 0, 0)));
        assert_eq!(t.hit(10, 10).unwrap().id, "top");
        assert_eq!(t.hit(29, 29).unwrap().id, "top");
        assert_eq!(t.hit(30, 30), None);
        assert_eq!(t.hit(9, 9).unwrap().id, "under");
        assert_eq!(t.hit(15, 15).unwrap().id, "top"); // an empty rectangle never wins
        t.set_visible("top", false);
        assert_eq!(t.hit(10, 10), None); // "under" ends at 10, exclusive
        assert_eq!(t.hit(9, 9).unwrap().id, "under");
    }

    #[test]
    fn an_audio_clip_hides_the_playback_and_extra_controls() {
        let mut t = WidgetTree::new();
        for id in ["startOffsetKnob", "gain", "modulationButton", "keepOnDisk"] {
            t.push(Widget::new(id, WidgetKind::Knob, Rect::new(0, 0, 10, 10)));
        }
        hide_for_audio_clip(&mut t, false);
        assert!(t.get("gain").unwrap().visible);
        hide_for_audio_clip(&mut t, true);
        assert!(!t.get("startOffsetKnob").unwrap().visible);
        assert!(!t.get("gain").unwrap().visible);
        assert!(!t.get("modulationButton").unwrap().visible);
        assert!(t.get("keepOnDisk").unwrap().visible);
    }

    #[test]
    fn content_toggles_follow_the_sample() {
        let mut t = WidgetTree::new();
        for id in ["keepOnDisk", "resample", "loadRegions", "loadMarkers"] {
            t.push(Widget::new(id, WidgetKind::Toggle, Rect::new(0, 0, 10, 10)));
        }
        let none = ContentAvailability::default();
        apply_content_availability(&mut t, none);
        assert!(t.widgets.iter().all(|w| !w.enabled));
        let full = ContentAvailability {
            has_sample: true,
            has_loop: false,
            sample_rate: 48000.0,
            project_rate: 44100.0,
            has_regions: true,
            has_slice_markers: true,
        };
        apply_content_availability(&mut t, full);
        assert!(t.widgets.iter().all(|w| w.enabled));
        let looped = ContentAvailability { has_loop: true, ..full };
        apply_content_availability(&mut t, looped);
        assert!(!t.get("keepOnDisk").unwrap().enabled);
        assert!(!ContentAvailability { sample_rate: 44100.0, ..full }.resample());
        // the rules themselves, not only through the tree
        assert!(full.keep_on_disk());
        assert!(!looped.keep_on_disk());
        assert!(full.load_regions());
        assert!(!none.load_regions());
        assert!(full.load_slice_markers());
        assert!(!none.load_slice_markers());
    }

    #[test]
    fn misc_page_places_sections_and_root_keyboard() {
        let t = misc_page(800, 360, false, 50);
        let levels = t.get("levelsSection").unwrap().rect;
        assert_eq!(levels, Rect::new(8, 8, 212, 118));
        let root_sec = t.get("rootSection").unwrap().rect;
        assert_eq!(root_sec.y, 8 + 118 + 6 + 130 + 6);
        assert_eq!(root_sec.h, 74);
        assert_eq!(t.get("rootReset").unwrap().rect.w, 50);
        assert!(t.get("rootKeys").unwrap().rect.w > 400);

        let t2 = misc_page(800, 360, true, 70);
        assert_eq!(t2.get("levelsSection").unwrap().rect.h, 124);
        assert_eq!(t2.get("pan").unwrap().rect.h, 70);
    }

    #[test]
    fn synth_page_places_rows_and_knobs() {
        let t = synth_page(820, 500);
        assert_eq!(t.get("presetBox").unwrap().rect, Rect::new(10, 10, 200, 24));
        assert_eq!(t.get("filterTypeBox").unwrap().rect, Rect::new(670, 10, 140, 24));
        assert_eq!(t.get("osc1Octave").unwrap().rect, Rect::new(160, 56, 88, 64));
        assert_eq!(t.get("osc2Octave").unwrap().rect, Rect::new(160, 120, 88, 64));
        assert_eq!(t.get("attack").unwrap().rect.w, 800 / 9);
        assert_eq!(t.get("modulationButton").unwrap().rect.w, 260);
    }

    #[test]
    fn settings_page_places_the_file_content_and_playback_rows() {
        // at the design size the scale is 1, so form units are pixels
        let l = settings_page(558, 524, false, 0, 0);
        assert_eq!(l.scale, 1.0);
        assert_eq!(l.offset_x, 0);
        // the resized() fonts at scale 1: the 8.6-unit captions and the 12-unit text
        assert_eq!(l.caption_font_size, 8.6);
        assert_eq!(l.text_font_size, 12.0);
        let t = &l.tree;
        assert_eq!(t.get("loadButton").unwrap().rect, Rect::new(192, 13, 32, 23));
        assert_eq!(t.get("locateButton").unwrap().rect, Rect::new(224, 13, 19, 23));
        assert_eq!(t.get("removeButton").unwrap().rect, Rect::new(243, 13, 19, 23));
        assert_eq!(t.get("fileLabel").unwrap().rect, Rect::new(11, 15, 24, 15));
        assert_eq!(t.get("fileName").unwrap().rect, Rect::new(38, 13, 152, 21));
        assert_eq!(t.get("keepOnDisk").unwrap().rect, Rect::new(12, 75, 126, 21));
        assert_eq!(t.get("resample").unwrap().rect, Rect::new(12, 96, 126, 21));
        assert_eq!(t.get("loadRegions").unwrap().rect, Rect::new(140, 75, 128, 21));
        assert_eq!(t.get("loadMarkers").unwrap().rect, Rect::new(140, 96, 128, 21));
        assert_eq!(t.get("declickLabel").unwrap().rect, Rect::new(14, 126, 100, 23));
        assert_eq!(t.get("declick").unwrap().rect, Rect::new(116, 126, 152, 23));
        assert_eq!(t.get("startOffsetKnob").unwrap().rect, Rect::new(26, 194, 34, 34));
        let sl = t.get("startOffsetLabel").unwrap();
        assert_eq!(sl.rect, Rect::new(9, 227, 68, 13));
        assert_eq!(sl.caption, "START OFFSET");
        assert_eq!(t.get("loopEndKnob").unwrap().rect, Rect::new(118, 194, 34, 34));
        assert_eq!(t.get("useLoops").unwrap().rect, Rect::new(150, 191, 122, 21));
        assert_eq!(t.get("pingPong").unwrap().rect, Rect::new(150, 213, 122, 21));
        assert_eq!(l.loop_glyph, Some(Rect::new(105, 229, 10, 10)));
    }

    #[test]
    fn settings_page_translation_extras_move_the_file_row_and_declick() {
        let l = settings_page(558, 524, false, 40, 10);
        let t = &l.tree;
        assert_eq!(t.get("fileLabel").unwrap().rect, Rect::new(11, 15, 64, 15));
        assert_eq!(t.get("fileName").unwrap().rect, Rect::new(78, 13, 112, 21));
        assert_eq!(t.get("declickLabel").unwrap().rect, Rect::new(14, 126, 110, 23));
        assert_eq!(t.get("declick").unwrap().rect, Rect::new(126, 126, 142, 23));
        // the extras are capped at 40 units and never negative
        let l = settings_page(558, 524, false, 99, -5);
        assert_eq!(l.tree.get("fileLabel").unwrap().rect.w, 64);
        assert_eq!(l.tree.get("declickLabel").unwrap().rect.w, 100);
        assert_eq!(l.tree.get("declick").unwrap().rect.x, 116);
    }

    #[test]
    fn settings_page_places_stretch_effects_waveform_and_extras() {
        let l = settings_page(558, 524, false, 0, 0);
        let t = &l.tree;
        assert_eq!(t.get("stretchPitchKnob").unwrap().rect, Rect::new(291, 33, 32, 32));
        assert_eq!(t.get("stretchPitchLabel").unwrap().rect, Rect::new(285, 64, 44, 13));
        assert_eq!(t.get("modeLabel").unwrap().rect, Rect::new(410, 31, 40, 23));
        assert_eq!(t.get("stretchMethod").unwrap().rect, Rect::new(450, 31, 96, 23));
        assert_eq!(t.get("effectsTarget").unwrap().rect, Rect::new(284, 92, 46, 18));
        assert_eq!(t.get("removeDc").unwrap().rect, Rect::new(288, 116, 126, 23));
        assert_eq!(t.get("polarity").unwrap().rect, Rect::new(416, 116, 130, 23));
        assert_eq!(t.get("regionStart").unwrap().rect, Rect::new(290, 195, 34, 34));
        assert_eq!(t.get("regionStartLabel").unwrap().caption, "SMP START");
        assert_eq!(t.get("trim").unwrap().rect, Rect::new(511, 195, 34, 34));
        assert_eq!(t.get("legacyCut").unwrap().rect, Rect::new(472, 117, 34, 34));
        assert_eq!(t.get("clip").unwrap().rect, Rect::new(287, 167, 52, 16));
        assert_eq!(t.get("reverbType").unwrap().rect, Rect::new(288, 199, 44, 22));
        assert_eq!(t.get("reverbAmount").unwrap().rect, Rect::new(333, 195, 34, 34));
        assert_eq!(t.get("reverbLabel").unwrap().rect, Rect::new(324, 228, 52, 13));
        assert_eq!(t.get("wave").unwrap().rect, Rect::new(7, 255, 544, 112));
        assert_eq!(t.get("wave").unwrap().kind, WidgetKind::Waveform);
        assert_eq!(t.get("waveScroll").unwrap().rect, Rect::new(7, 368, 544, 14));
        assert_eq!(t.get("gain").unwrap().rect, Rect::new(18, 418, 36, 36));
        assert_eq!(t.get("gainLabel").unwrap().rect, Rect::new(6, 453, 58, 13));
        assert_eq!(t.get("resonance").unwrap().rect, Rect::new(366, 418, 36, 36));
        assert_eq!(t.get("resonanceLabel").unwrap().rect, Rect::new(354, 453, 58, 13));
        assert_eq!(t.get("filterType").unwrap().rect, Rect::new(432, 420, 110, 22));
        assert_eq!(t.get("cut").unwrap().rect, Rect::new(432, 446, 110, 21));
        assert_eq!(t.get("porta").unwrap().rect, Rect::new(432, 468, 110, 21));
        assert_eq!(t.get("modulationButton").unwrap().rect, Rect::new(18, 488, 260, 22));
        // every legacy / effects control is placed, so the visibility lists apply
        for id in crate::settings_panel::EFFECTS_CONTROLS.iter().chain(crate::settings_panel::LEGACY_CONTROLS.iter()) {
            assert!(t.get(id).is_some(), "{id}");
        }
        // all inside the design bounds
        for w in &t.widgets {
            assert!(w.rect.x >= 0 && w.rect.y >= 0 && w.rect.x + w.rect.w <= 558 && w.rect.y + w.rect.h <= 524, "{:?}", w);
        }
    }

    #[test]
    fn settings_page_groups_and_the_audio_clip_page() {
        let l = settings_page(558, 524, false, 0, 0);
        assert_eq!(l.groups.len(), 6);
        assert_eq!(l.groups[0].caption, "");
        assert_eq!(l.groups[0].area, Rect::new(7, 7, 268, 35));
        assert_eq!(l.groups[1].caption, "Content");
        assert_eq!(l.groups[2].caption, "Playback");
        assert_eq!(l.groups[2].area, Rect::new(7, 168, 268, 79));
        assert_eq!(l.groups[3].caption, "Time stretching");
        assert_eq!(l.groups[4].caption, "Precomputed effects");
        assert_eq!(l.groups[4].caption_left, 49);
        assert_eq!(l.groups[5].caption, "LYNX extras");
        assert_eq!(l.groups[5].area, Rect::new(7, 390, 544, 128));
        // an audio clip's page: no Playback box, no extras box, no loop glyph
        let mut c = settings_page(558, 390, true, 0, 0);
        assert_eq!(c.groups.len(), 4);
        assert!(c.groups.iter().all(|g| g.caption != "Playback" && g.caption != "LYNX extras"));
        assert_eq!(c.loop_glyph, None);
        // the controls are still placed; hiding them is hide_for_audio_clip's law
        assert!(c.tree.get("startOffsetKnob").unwrap().visible);
        hide_for_audio_clip(&mut c.tree, true);
        assert!(!c.tree.get("startOffsetKnob").unwrap().visible);
        assert!(!c.tree.get("gain").unwrap().visible);
        assert!(!c.tree.get("modulationButton").unwrap().visible);
        assert!(c.tree.get("keepOnDisk").unwrap().visible);
        assert!(c.tree.get("stretchPitchKnob").unwrap().visible);
    }

    #[test]
    fn settings_page_effects_target_swaps_the_legacy_panel() {
        let mut l = settings_page(558, 524, false, 0, 0);
        // the constructor leaves cell 0 showing: effects visible, legacy hidden
        assert!(l.tree.get("removeDc").unwrap().visible);
        assert!(!l.tree.get("boost").unwrap().visible);
        assert!(!l.tree.get("clip").unwrap().visible);
        apply_effects_target(&mut l.tree, 1);
        assert!(!l.tree.get("removeDc").unwrap().visible);
        assert!(!l.tree.get("regionStartLabel").unwrap().visible);
        assert!(l.tree.get("boost").unwrap().visible);
        assert!(l.tree.get("legacyResLabel").unwrap().visible);
        assert!(l.tree.get("reverbType").unwrap().visible);
        // controls in neither list keep their visibility
        assert!(l.tree.get("stretchPitchKnob").unwrap().visible);
        apply_effects_target(&mut l.tree, 0);
        assert!(l.tree.get("removeDc").unwrap().visible);
        assert!(!l.tree.get("boost").unwrap().visible);
        // any target other than 1 is the effects side (showLegacy tests == 1)
        apply_effects_target(&mut l.tree, 7);
        assert!(l.tree.get("removeDc").unwrap().visible);
        assert!(!l.tree.get("boost").unwrap().visible);
    }

    #[test]
    fn settings_page_scales_and_centres() {
        let l = settings_page(1116, 1048, false, 0, 0);
        assert_eq!(l.scale, 2.0);
        assert_eq!(l.tree.get("wave").unwrap().rect, Rect::new(14, 510, 1088, 224));
        assert_eq!(l.tree.get("trim").unwrap().rect, Rect::new(1022, 390, 68, 68));
        // the fonts follow the scale into their clamps (8…13 captions, 9…17 text)
        assert_eq!(l.caption_font_size, 13.0);
        assert_eq!(l.text_font_size, 17.0);
        // tiny windows keep the 0.55 floor and the page starts at the left edge
        let tiny = settings_page(100, 100, false, 0, 0);
        assert_eq!(tiny.scale, 0.55);
        assert_eq!(tiny.offset_x, 0);
        assert_eq!(tiny.caption_font_size, 8.0);
        assert_eq!(tiny.text_font_size, 9.0);
        // a wider than tall window centres horizontally
        let wide = settings_page(700, 524, false, 0, 0);
        assert_eq!(wide.scale, 1.0);
        assert_eq!(wide.offset_x, 71);
        assert_eq!(wide.tree.get("wave").unwrap().rect.x, 71 + 7);
    }

    #[test]
    fn settings_paint_draws_the_fl_boxes_and_caption_tabs() {
        // at the design size the scale is 1; the host's measure is 10 px per character
        let l = settings_page(558, 524, false, 0, 0);
        let mut measured: Vec<String> = Vec::new();
        let p = settings_paint(&l, |s| {
            measured.push(s.to_owned());
            s.len() as f32 * 10.0
        });
        assert_eq!(p.groups.len(), 6);
        // the File row has no caption: it is never measured and gets no tab (the C++ `continue`)
        let measured: Vec<&str> = measured.iter().map(String::as_str).collect();
        assert_eq!(measured, ["Content", "Playback", "Time stretching", "Precomputed effects", "LYNX extras"]);
        let file = &p.groups[0];
        assert_eq!(file.area, RectF::new(7.0, 7.0, 268.0, 35.0));
        // the border is the area reduced a fixed 0.5 px a side, radius 3, stroke 1 (unscaled)
        assert_eq!(file.border_area, RectF::new(7.5, 7.5, 267.0, 34.0));
        assert_eq!((file.corner_radius, file.stroke_width), (3.0, 1.0));
        assert_eq!(file.caption_tab, None);
        // Content at scale 1: tab height 19, width = text 70 + 16, text starting 6 units in
        let tab = p.groups[1].caption_tab.as_ref().unwrap();
        assert_eq!(tab.caption, "Content");
        assert_eq!(tab.font_size, 12.5);
        assert_eq!(tab.text_area, RectF::new(13.0, 50.0, 86.0, 19.0));
        assert_eq!(tab.points[0], (7.0, 50.0));
        assert_eq!(tab.points[1], (93.0, 50.0));
        assert_eq!(tab.points[3], (7.0, 69.0));
        // the bottom-right corner slants back by 0.45 * height
        assert_eq!(tab.points[2].1, 69.0);
        assert!((tab.points[1].0 - tab.points[2].0 - 19.0 * 0.45).abs() < 1e-4);
        // Precomputed effects: the tab starts at the box's caption offset of 49 units
        let fx = p.groups[4].caption_tab.as_ref().unwrap();
        assert_eq!(fx.caption, "Precomputed effects");
        assert_eq!(fx.points[0], (283.0 + 49.0, 91.0));
        assert_eq!(fx.text_area, RectF::new(338.0, 91.0, 206.0, 19.0));
        assert_eq!(p.loop_glyph, Some(RectF::new(105.0, 229.0, 10.0, 10.0)));
    }

    #[test]
    fn settings_paint_scales_tabs_and_gates_the_loop_glyph() {
        // the tab font: 12.5 units scaled, clamped to 10...18
        assert_eq!(settings_paint_caption_font_size(0.55), 10.0);
        assert_eq!(settings_paint_caption_font_size(1.25), 15.625);
        assert_eq!(settings_paint_caption_font_size(2.0), 18.0);
        // at scale 2 the tab height / padding / slant double, the font clamps, the border inset does not
        let l = settings_page(1116, 1048, false, 0, 0);
        let p = settings_paint(&l, |s| s.len() as f32 * 10.0);
        let content = &p.groups[1];
        assert_eq!(content.area, RectF::new(14.0, 100.0, 536.0, 220.0));
        assert_eq!(content.border_area, RectF::new(14.5, 100.5, 535.0, 219.0));
        let tab = content.caption_tab.as_ref().unwrap();
        assert_eq!(tab.font_size, 18.0);
        assert_eq!(tab.text_area, RectF::new(26.0, 100.0, 102.0, 38.0));
        assert_eq!(tab.points[0], (14.0, 100.0));
        assert_eq!(tab.points[1], (116.0, 100.0));
        assert_eq!(tab.points[3], (14.0, 138.0));
        assert!((tab.points[1].0 - tab.points[2].0 - 38.0 * 0.45).abs() < 1e-3);
        assert_eq!(p.loop_glyph, Some(RectF::new(210.0, 458.0, 20.0, 20.0)));
        // an audio clip's page paints its four boxes and no loop glyph
        let c = settings_page(558, 390, true, 0, 0);
        let p = settings_paint(&c, |_| 0.0);
        assert_eq!(p.groups.len(), 4);
        assert_eq!(p.loop_glyph, None);
    }

    #[test]
    fn model_grid_page_places_knobs_and_granulizer_row() {
        let t = model_grid_page(720, 10, true, true);
        assert_eq!(t.get("sampleButton").unwrap().rect, Rect::new(720 - 128, 4, 120, 24));
        let knobs: Vec<&Widget> = t.widgets.iter().filter(|w| w.id == "knob").collect();
        assert_eq!(knobs.len(), 10);
        assert_eq!(knobs[0].rect, Rect::new(12, 46, 96, 92));
        assert_eq!(knobs[7].rect, Rect::new(12, 46 + 110, 96, 92));
        // 2 rows -> y = 46 + 2 * 110 + 4 = 270
        assert_eq!(t.get("granKeyTo").unwrap().rect, Rect::new(12, 290, 150, 24));
        assert_eq!(t.get("granBeats").unwrap().rect, Rect::new(488, 290, 200, 24));
    }
}

//! Widget trees as data: what a page holds, where, its caption and whether it shows or is enabled.
//!
//! The JUCE components stay with the host ([`crate::render::RenderHost`] draws them); the pages'
//! arrangements are here. Port of the layout decisions of `PrecomputePanel::resized` and of the
//! visibility rules of `SettingsPanel` in `src/ui/ChannelSettings.cpp`.

use crate::geom::{centred, contains, cut_left, cut_right, cut_top, reduced, shrunk};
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
    t.push(Widget::new("reverbType", WidgetKind::Combo, cut_top(&mut last, 24)).caption("Reverb type"));
    cut_top(&mut last, 8);
    t.push(Widget::new("clip", WidgetKind::Toggle, cut_top(&mut last, 24)).caption("Clip"));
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
        assert_eq!(t.get("osc1Octave").unwrap().rect, Rect::new(160, 62, 88, 64));
        assert_eq!(t.get("osc2Octave").unwrap().rect, Rect::new(160, 126, 88, 64));
        assert_eq!(t.get("attack").unwrap().rect.w, 800 / 9);
        assert_eq!(t.get("modulationButton").unwrap().rect.w, 260);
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

//! The Sampler page's controls (Channel settings › Sampler): their ranges and texts, and what one changed
//! control does to the channel. Port of the logic of `SettingsPanel` in `src/ui/ChannelSettings.cpp`.
//!
//! The widget tree, the waveform and the file dialogs stay with the host. The laws the controls apply are in
//! [`crate::sampler_page`]; this module maps a control to them.

use lynx_core::song::channel::SamplerSettings;
use lynx_core::song::samplerparam;
use lynx_platform::window_places::Rect;

use crate::sampler_page;

/// The page in FL's form units (FL's 561 x 399 sheet, then LYNX's extras below it).
pub const DESIGN_WIDTH: i32 = 558;
pub const DESIGN_HEIGHT: i32 = 524;
/// An audio clip's page: FL's sheet without LYNX's extras under it.
pub const CLIP_DESIGN_HEIGHT: i32 = 390;
pub const DEFAULT_SCALE: f32 = 1.25;

/// A control of the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SamplerControl {
    KeepOnDisk,
    Resample,
    LoadRegions,
    LoadMarkers,
    Declick,
    StartOffset,
    LoopStart,
    LoopEnd,
    UseLoops,
    PingPong,
    StretchPitch,
    StretchPitchRelease,
    Mul,
    Time,
    Mode,
    RemoveDc,
    Normalize,
    Reverse,
    Polarity,
    FadeStereo,
    SwapStereo,
    RegionStart,
    Length,
    FadeIn,
    FadeOut,
    Crossfade,
    Trim,
    Boost,
    Eq,
    RingMix,
    RingFreq,
    LegacyCut,
    LegacyRes,
    ReverbAmount,
    ReverbType,
    StereoDelay,
    Pogo,
    Clip,
    Gain,
    Attack,
    Decay,
    Sustain,
    Release,
    Cutoff,
    Resonance,
    FilterType,
    Cut,
    Porta,
}

/// What the page needs from around it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Context {
    /// The shown sample's frames (0 when there is none).
    pub shown_frames: i64,
    /// The file's loop, end exclusive (−1 = none).
    pub file_loop: (i64, i64),
    /// Shift held (FL moves the whole loop).
    pub shift: bool,
    /// The sample's own length in beats (for MUL without a TIME).
    pub sample_beats: f64,
    /// The channel cuts itself before this change.
    pub cut_before: bool,
    /// FL Studio Mobile's DW Sampler channel (an ADSR edit drops its pad envelope).
    pub is_flm_channel: bool,
}

/// What a change did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outcome {
    pub changed: bool,
    pub cut_changed: bool,
    pub cut_on: bool,
    pub drop_fl_voice: bool,
    /// The sampler parameters an automation clip follows that moved.
    pub tweaked: Vec<i32>,
}

/// One control changed: `value` is the slider's value (or the combo's selected id − 1), `on` a toggle's state.
pub fn apply(s: &mut SamplerSettings, control: SamplerControl, value: f64, on: bool, ctx: &Context) -> Outcome {
    let old = s.clone();
    let mut out = Outcome { cut_on: ctx.cut_before, ..Outcome::default() };
    let mut cut_changed = false;
    let mut p = s.precompute.clone();

    match control {
        SamplerControl::KeepOnDisk => s.keep_on_disk = on,
        SamplerControl::Resample => s.resample_on_load = on,
        SamplerControl::LoadRegions => s.load_regions = on,
        SamplerControl::LoadMarkers => s.load_slice_markers = on,
        SamplerControl::Declick => s.declick_mode = (value as i32).clamp(0, 5),
        SamplerControl::StartOffset => s.start_offset = value as f32,
        SamplerControl::LoopStart | SamplerControl::LoopEnd => {
            let keep = ctx.shift;
            if control == SamplerControl::LoopStart {
                sampler_page::set_loop_start(s, value.round() as i64, ctx.shown_frames, ctx.file_loop.0, ctx.file_loop.1, keep);
            } else {
                sampler_page::set_loop_end(s, value.round() as i64, ctx.shown_frames, ctx.file_loop.0, ctx.file_loop.1, keep);
            }
        }
        SamplerControl::UseLoops => {
            s.use_loop_points = on;
            // FL's LoopBoxClick: switching loop points on makes the channel cut itself
            if s.use_loop_points && !out.cut_on {
                out.cut_on = true;
                cut_changed = true;
            }
        }
        SamplerControl::PingPong => p.ping_pong = on,
        SamplerControl::StretchPitch => sampler_page::turn_stretch_pitch(s, value.round() as i32, true),
        SamplerControl::StretchPitchRelease => sampler_page::release_stretch_pitch(s),
        SamplerControl::Mul => sampler_page::set_stretch_mul(s, value.round() as i32, ctx.sample_beats),
        SamplerControl::Time => sampler_page::set_stretch_time(s, value as f32),
        SamplerControl::Mode => sampler_page::select_mode(s, value as i32),
        SamplerControl::RemoveDc => p.remove_dc = on,
        SamplerControl::Normalize => p.normalize = on,
        SamplerControl::Reverse => s.reverse = on,
        SamplerControl::Polarity => p.reverse_polarity = on,
        SamplerControl::FadeStereo => p.fade_stereo = on,
        SamplerControl::SwapStereo => p.swap_stereo = on,
        SamplerControl::RegionStart => sampler_page::set_smp_start(s, value as f32),
        SamplerControl::Length => sampler_page::set_length(s, value as f32),
        SamplerControl::FadeIn => p.fade_in = value.round() as i32,
        SamplerControl::FadeOut => p.fade_out = value.round() as i32,
        SamplerControl::Crossfade => {
            let loops_before = s.use_loop_points;
            sampler_page::turn_crossfade(s, value.round() as i32, ctx.shown_frames, ctx.file_loop.0, ctx.file_loop.1);
            // FL ticks "Use loop points" the way a click does, so the channel cuts itself
            if s.use_loop_points && !loops_before && !out.cut_on {
                out.cut_on = true;
                cut_changed = true;
            }
        }
        SamplerControl::Trim => p.trim = value.round() as i32,
        SamplerControl::Boost => p.boost = value.round() as i32,
        SamplerControl::Eq => p.eq = value.round() as i32,
        SamplerControl::RingMix => p.ring_mix = value.round() as i32,
        SamplerControl::RingFreq => p.ring_freq = value.round() as i32,
        SamplerControl::LegacyCut => p.cutoff = value.round() as i32,
        SamplerControl::LegacyRes => p.resonance = value.round() as i32,
        SamplerControl::ReverbAmount => p.reverb = value.round() as i32,
        SamplerControl::ReverbType => p.reverb_type = if value as i32 == 0 { 0 } else { 1 },
        SamplerControl::StereoDelay => p.stereo_delay = value.round() as i32,
        SamplerControl::Pogo => p.pogo = value.round() as i32,
        SamplerControl::Clip => p.clip = on,
        SamplerControl::Gain => s.gain_db = if value.abs() < 0.05 { 0.0 } else { value as f32 },
        SamplerControl::Attack => s.attack = value as f32,
        SamplerControl::Decay => s.decay = value as f32,
        SamplerControl::Sustain => s.sustain = value as f32,
        SamplerControl::Release => s.release = value as f32,
        SamplerControl::Cutoff => s.cutoff = value as f32,
        SamplerControl::Resonance => s.resonance = value as f32,
        SamplerControl::FilterType => s.filter_type = (value as i32).clamp(0, 3),
        SamplerControl::Cut => {
            out.cut_on = on;
            cut_changed = on != ctx.cut_before;
        }
        SamplerControl::Porta => s.porta = on,
    }
    // `turn_crossfade` writes the precompute of the channel itself: keep its value over the local copy
    p.crossfade = s.precompute.crossfade;
    s.precompute = p;

    // Leaving Beats (or Resample): an imported clip's offline transposition moves to the Pitch knob.
    s.move_baked_pitch_to_knob();
    {
        let moved = |a: f32, b: f32| (a - b).abs() > 1.0e-4;
        let adsr = moved(s.attack, old.attack) || moved(s.decay, old.decay) || moved(s.sustain, old.sustain) || moved(s.release, old.release);
        if adsr {
            // an ADSR edited by hand replaces FL's imported volume envelope
            s.fl_volume_envelope.clear();
            s.flm_pad.clear();
            out.drop_fl_voice = ctx.is_flm_channel;
        }
        if adsr || moved(s.cutoff, old.cutoff) || moved(s.resonance, old.resonance) || s.filter_type != old.filter_type {
            s.fl_channel.clear();
        }
    }
    if cut_changed {
        s.cut = out.cut_on;
    }
    out.cut_changed = cut_changed;
    out.changed = *s != old || cut_changed;
    if out.changed {
        for param in samplerparam::ATTACK..samplerparam::COUNT {
            if (samplerparam::get(&old, param) - samplerparam::get(s, param)).abs() > 1.0e-6 {
                out.tweaked.push(param);
            }
        }
    }
    out
}

// ---- The page's texts -----------------------------------------------------------------------------------------

/// START OFFSET: its share ("25.0 %").
pub fn percent_text(v: f64) -> String {
    format!("{:.1} %", v * 100.0)
}

/// A loop knob: the frame number.
pub fn loop_frame_text(v: f64) -> String {
    format!("{}", v.round() as i64)
}

/// PITCH: cents, with a sign.
pub fn stretch_pitch_text(v: f64) -> String {
    format!("{}{} cents", if v > 0.5 { "+" } else { "" }, v.round() as i32)
}

/// TIME: "(none)" or the beats.
pub fn stretch_time_text(v: f64) -> String {
    if v <= 0.0 { "(none)".into() } else { format!("{v:.2} beats") }
}

/// GAIN: dB, "+" above 0.
pub fn gain_text(v: f64) -> String {
    format!("{}{:.1} dB", if v > 0.04 { "+" } else { "" }, if v.abs() < 0.05 { 0.0 } else { v })
}

/// Reads a typed GAIN: its number, a comma as the decimal mark.
pub fn parse_gain(text: &str) -> f64 {
    let cleaned: String = text.chars().filter(|c| "+-0123456789.,".contains(*c)).collect();
    cleaned.replace(',', ".").parse().unwrap_or(0.0)
}

/// A seconds knob's text.
pub fn seconds_text(v: f64) -> String {
    format!("{v:.3} s")
}

/// CUTOFF's text.
pub fn hz_text(v: f64) -> String {
    format!("{} Hz", v.round() as i32)
}

/// A percentage knob's text of a range `hi` ("50.0 %" of 1024).
pub fn percent_of_text(v: f64, hi: f64) -> String {
    format!("{:.1} %", if hi == 0.0 { 0.0 } else { v / hi * 100.0 })
}

/// TRIM's text: "Off" at 0, else the threshold in dB (FL's 16-bit scale).
pub fn trim_text(v: f64) -> String {
    if v <= 0.0 {
        "Off".into()
    } else {
        format!("{:.1} dB", 20.0 * (v / 32768.0).log10())
    }
}

/// The handle of the sampler's waveform a drag takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaveHandle {
    Start,
    LoopStart,
    LoopEnd,
}

/// What a dragged waveform handle turns: the knob's value and whether the whole loop moves (Shift).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HandleDrag {
    pub handle: WaveHandle,
    pub value: f64,
    pub keep_length: bool,
}

/// A drag on the waveform's handles (C++ `wave.onHandleDrag`): the Start marker turns the Start
/// offset knob; the loop lines turn the loop Start / End knobs in frames, Shift moving the whole loop.
/// No loop is moved without a shown sample or while the loop Start knob is disabled.
pub fn wave_handle_drag(handle: WaveHandle, v: f64, shift: bool, shown_frames: i64, loop_start_enabled: bool) -> Option<HandleDrag> {
    match handle {
        WaveHandle::Start => Some(HandleDrag { handle, value: v, keep_length: false }),
        WaveHandle::LoopStart | WaveHandle::LoopEnd => {
            if shown_frames <= 1 || !loop_start_enabled {
                return None;
            }
            let frame = (v * (shown_frames - 1) as f64).round();
            Some(HandleDrag { handle, value: frame, keep_length: shift })
        }
    }
}

/// FL's EffectsTargetSelect at the head of the Precomputed effects box: two cells.
pub const EFFECTS_TARGET_CELLS: i32 = 2;

/// The cell a press at `x` picks (0: the effects, 1: the legacy effects).
pub fn effects_target_at_x(width: i32, x: i32) -> i32 {
    if x < width / 2 { 0 } else { 1 }
}

/// Whether the legacy effects panel is shown over the effects (cell 1).
pub fn legacy_shown(target: i32) -> bool {
    target == 1
}

/// The controls the effects panel shows (the legacy panel hides them).
pub const EFFECTS_CONTROLS: [&str; 18] = [
    "removeDc", "normalize", "reverse", "polarity", "fadeStereo", "swapStereo", "regionStart", "regionStartLabel", "lengthKnob",
    "lengthLabel", "fadeIn", "fadeInLabel", "fadeOut", "fadeOutLabel", "crossfade", "crossfadeLabel", "trim", "trimLabel",
];

/// The controls the legacy effects panel shows.
pub const LEGACY_CONTROLS: [&str; 20] = [
    "boost", "boostLabel", "eq", "eqLabel", "ringMix", "ringMixLabel", "ringFreq", "ringFreqLabel", "legacyCut", "legacyCutLabel",
    "legacyRes", "legacyResLabel", "reverbAmount", "reverbLabel", "stereoDelay", "stereoDelayLabel", "pogo", "pogoLabel",
    "reverbType", "clip",
];

/// Which controls are visible for an effects-target cell: (the effects', the legacy ones').
pub fn effects_target_controls(target: i32) -> (&'static [&'static str], &'static [&'static str]) {
    if legacy_shown(target) { (&[], &LEGACY_CONTROLS) } else { (&EFFECTS_CONTROLS, &[]) }
}

// ---- The page's scale, the waveform and the File row ----------------------------------------------------------

/// The design height of a page: an audio clip's sheet has no LYNX extras.
pub fn page_height(clip_channel: bool) -> i32 {
    if clip_channel { CLIP_DESIGN_HEIGHT } else { DESIGN_HEIGHT }
}

/// The page's scale: the smaller of its width and height fits, never below 0.55.
pub fn page_scale(width: i32, height: i32, clip_channel: bool) -> f32 {
    (width as f32 / DESIGN_WIDTH as f32)
        .min(height as f32 / page_height(clip_channel) as f32)
        .max(0.55)
}

/// The caption font size of the page: FL's 8.6 units scaled, clamped to 8…13.
/// (The C++ `resized` takes `theme::font (jlimit (8.0f, 13.0f, scaled (8.6f)), true)`.)
pub fn caption_font_size(scale: f32) -> f32 {
    (8.6 * scale).clamp(8.0, 13.0)
}

/// The text font size of the page: FL's 12 units scaled, clamped to 9…17.
pub fn text_font_size(scale: f32) -> f32 {
    (12.0 * scale).clamp(9.0, 17.0)
}

/// The horizontal centring of the scaled page.
pub fn page_offset_x(width: i32, scale: f32) -> i32 {
    (width - (DESIGN_WIDTH as f32 * scale).round() as i32).max(0) / 2
}

/// A form rectangle in the page's own units, scaled and centred.
pub fn page_rect(x: i32, y: i32, w: i32, h: i32, scale: f32, offset_x: i32) -> Rect {
    Rect::new(
        offset_x + (x as f32 * scale).round() as i32,
        (y as f32 * scale).round() as i32,
        (w as f32 * scale).round() as i32,
        (h as f32 * scale).round() as i32,
    )
}

/// A knob and its caption in the page's form units (the C++ `place`): the knob is `size` square at
/// `(x, y)`, the caption 13 units high at `(label_x, y + size − 1)`.
pub fn knob_and_label(
    x: i32,
    y: i32,
    label_x: i32,
    label_w: i32,
    size: i32,
    scale: f32,
    offset_x: i32,
) -> (Rect, Rect) {
    (
        page_rect(x, y, size, size, scale, offset_x),
        page_rect(label_x, y + size - 1, label_w, 13, scale, offset_x),
    )
}

/// The waveform's loop lines as 0…1 of the shown sample: −1 for a line that is off (no loop, loop
/// points not used). No shown sample: both off.
pub fn wave_loop_fraction(s: &SamplerSettings, file_loop: (i64, i64), frames: i64) -> (f32, f32) {
    if frames <= 1 {
        return (-1.0, -1.0);
    }
    let (a, b) = sampler_page::shown_loop(s, file_loop.0, file_loop.1);
    let denom = (frames - 1) as f32;
    let line = |v: i64| if v >= 0 && s.use_loop_points { v as f32 / denom } else { -1.0 };
    (line(a), line(b))
}

/// The waveform's view after its scroll bar moved: the same width from the new start.
pub fn scroll_view(start: f64, view_start: f64, view_end: f64) -> (f64, f64) {
    (start, start + (view_end - view_start))
}

/// The extra width a File caption takes from its translation (at most 40 units; the name gives it up).
pub fn file_extra(translation_extra: f32, scale: f32) -> i32 {
    ((translation_extra / scale).ceil() as i32).min(40)
}

/// FL's window title of the Sampler page: the channel's name, and its zone count for a multi-sample.
pub fn window_title(channel_name: &str, zones: usize) -> String {
    let mut text = format!("Sampler settings - {channel_name}");
    if zones > 0 {
        text.push_str(&format!(" (multi-sample: {zones} zones)"));
    }
    text
}

/// One sample history entry: its file name, its path, and whether a click loads it (the channel's own
/// sample is not loaded again).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryItem {
    pub label: String,
    pub path: String,
    pub loads: bool,
}

/// FL's right-click Sample history menu: empty without history, else its caption and one item a sample.
pub fn sample_history_menu(paths: &[String], current_path: &str) -> Vec<HistoryItem> {
    paths
        .iter()
        .map(|p| HistoryItem {
            label: crate::sample_host::file_name(p).to_owned(),
            path: p.clone(),
            loads: p != current_path,
        })
        .collect()
}

/// What a waveform-menu item does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaveMenuAction {
    Reload,
    SaveAs,
    LocateFile,
    CopyAudio,
    PasteAudio,
    AudioEditor,
    PitchCorrector,
    TimeWarper,
    NewChannel(lynx_core::song::channel::InstrumentKind),
    DetectTempo,
    GetProperties,
    SpectrumView,
    MultichannelView,
}

/// A shown waveform-menu entry: FL's separator or an item with its state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WaveMenuItem {
    Separator,
    Item { text: &'static str, shortcut: &'static str, enabled: bool, checked: bool, action: WaveMenuAction },
}

/// What the waveform menu needs of the page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WaveMenuContext {
    pub file_exists: bool,
    pub has_sample: bool,
    pub clipboard_has_audio: bool,
    pub channel_index: i32,
    pub open_new_channel: bool,
    /// Explorer's Properties exists on this system.
    pub file_properties: bool,
    pub views: sampler_page::WaveViews,
}

/// FL's waveform menu, in its order and groups, with the items LYNX performs and their enabled /
/// checked state (the actions are the host's).
pub fn wave_menu_plan(ctx: WaveMenuContext) -> Vec<WaveMenuItem> {
    let mut out = Vec::new();
    let mut pending_line = false;
    for entry in sampler_page::wave_menu() {
        let Some(text) = entry.text else {
            pending_line = !out.is_empty();
            continue;
        };
        if !entry.have {
            continue;
        }
        let Some((enabled, checked, action)) = wave_menu_item(text, ctx) else {
            continue;
        };
        if pending_line {
            out.push(WaveMenuItem::Separator);
        }
        pending_line = false;
        out.push(WaveMenuItem::Item { text, shortcut: entry.shortcut, enabled, checked, action });
    }
    out
}

fn wave_menu_item(text: &str, ctx: WaveMenuContext) -> Option<(bool, bool, WaveMenuAction)> {
    use lynx_core::song::channel::InstrumentKind;
    let item = match text {
        "Reload" => (ctx.file_exists, false, WaveMenuAction::Reload),
        "Save as..." => (ctx.has_sample, false, WaveMenuAction::SaveAs),
        "Locate file" => (ctx.file_exists, false, WaveMenuAction::LocateFile),
        "Copy audio to clipboard" => (ctx.has_sample, false, WaveMenuAction::CopyAudio),
        "Paste audio from clipboard" => (ctx.clipboard_has_audio, false, WaveMenuAction::PasteAudio),
        "Edit in audio editor" => (ctx.has_sample && ctx.channel_index >= 0, false, WaveMenuAction::AudioEditor),
        "Open in new sampler channel" => {
            (ctx.file_exists && ctx.open_new_channel, false, WaveMenuAction::NewChannel(InstrumentKind::Sampler))
        }
        "Open in new Fruity Granulizer channel" => {
            (ctx.file_exists && ctx.open_new_channel, false, WaveMenuAction::NewChannel(InstrumentKind::Granulizer))
        }
        "Open in new Fruity Slicer channel" => {
            (ctx.file_exists && ctx.open_new_channel, false, WaveMenuAction::NewChannel(InstrumentKind::Fruityslicer))
        }
        "Open in new Slicex channel" => {
            (ctx.file_exists && ctx.open_new_channel, false, WaveMenuAction::NewChannel(InstrumentKind::Slicex))
        }
        "Edit in pitch corrector" => (ctx.has_sample && ctx.file_exists, false, WaveMenuAction::PitchCorrector),
        "Edit in time warper" => (ctx.has_sample && ctx.file_exists, false, WaveMenuAction::TimeWarper),
        "Spectrum view" => (true, ctx.views.spectrum, WaveMenuAction::SpectrumView),
        "Multichannel waveform view" => (true, ctx.views.multichannel, WaveMenuAction::MultichannelView),
        "Get properties" => {
            if !ctx.file_properties {
                return None;
            }
            (ctx.file_exists, false, WaveMenuAction::GetProperties)
        }
        "Detect tempo" => (ctx.has_sample, false, WaveMenuAction::DetectTempo),
        _ => return None,
    };
    Some(item)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> Context {
        Context { shown_frames: 100, file_loop: (-1, -1), shift: false, sample_beats: 0.0, cut_before: false, is_flm_channel: false }
    }

    #[test]
    fn gain_zeroes_near_zero() {
        let mut s = SamplerSettings::default();
        apply(&mut s, SamplerControl::Gain, 0.04, false, &ctx());
        assert_eq!(s.gain_db, 0.0);
        apply(&mut s, SamplerControl::Gain, -6.5, false, &ctx());
        assert_eq!(s.gain_db, -6.5);
        assert_eq!(parse_gain("abc-6,5dB"), -6.5);
        assert_eq!(gain_text(0.0), "0.0 dB");
        assert_eq!(gain_text(3.0), "+3.0 dB");
        assert_eq!(stretch_pitch_text(25.0), "+25 cents");
        assert_eq!(stretch_pitch_text(-25.0), "-25 cents");
        assert_eq!(stretch_time_text(0.0), "(none)");
        assert_eq!(stretch_time_text(2.5), "2.50 beats");
        assert_eq!(percent_text(0.25), "25.0 %");
        assert_eq!(loop_frame_text(3.6), "4");
        assert_eq!(hz_text(1000.4), "1000 Hz");
        assert_eq!(seconds_text(0.5), "0.500 s");
    }

    #[test]
    fn declick_and_filter_type_are_clamped() {
        let mut s = SamplerSettings::default();
        apply(&mut s, SamplerControl::Declick, 9.0, false, &ctx());
        assert_eq!(s.declick_mode, 5);
        apply(&mut s, SamplerControl::FilterType, -3.0, false, &ctx());
        assert_eq!(s.filter_type, 0);
        apply(&mut s, SamplerControl::FilterType, 9.0, false, &ctx());
        assert_eq!(s.filter_type, 3);
    }

    #[test]
    fn loop_knobs_clamp_and_shift_moves_the_loop() {
        let mut s = SamplerSettings::default();
        let c = ctx();
        apply(&mut s, SamplerControl::LoopStart, 10.0, false, &c);
        assert_eq!((s.loop_start, s.loop_end), (10, 11));
        apply(&mut s, SamplerControl::LoopEnd, 50.0, false, &c);
        assert_eq!((s.loop_start, s.loop_end), (10, 50));
        let shifted = Context { shift: true, ..c };
        apply(&mut s, SamplerControl::LoopStart, 20.0, false, &shifted);
        assert_eq!((s.loop_start, s.loop_end), (20, 60));
    }

    #[test]
    fn switching_loop_points_on_makes_the_channel_cut_itself() {
        let mut s = SamplerSettings::default();
        let out = apply(&mut s, SamplerControl::UseLoops, 0.0, true, &ctx());
        assert!(s.use_loop_points);
        assert!(out.cut_changed && out.cut_on);
        assert!(s.cut);
        let mut t = SamplerSettings::default();
        let out = apply(&mut t, SamplerControl::UseLoops, 0.0, true, &Context { cut_before: true, ..ctx() });
        assert!(!out.cut_changed);
    }

    #[test]
    fn crossfade_also_switches_loop_points_on() {
        let mut s = SamplerSettings::default();
        s.use_loop_points = false;
        let out = apply(&mut s, SamplerControl::Crossfade, 500.0, false, &ctx());
        assert_eq!(s.precompute.crossfade, 500);
        assert!(s.use_loop_points);
        assert!(out.cut_changed);
        assert_eq!((s.loop_start, s.loop_end), (0, 99));
    }

    #[test]
    fn a_hand_edited_adsr_replaces_fl_s_voice() {
        let mut s = SamplerSettings::default();
        s.fl_volume_envelope = vec![1, 2, 3];
        s.fl_channel = vec![4, 5];
        s.flm_pad = vec![0.5];
        let out = apply(&mut s, SamplerControl::Attack, 0.5, false, &Context { is_flm_channel: true, ..ctx() });
        assert!(out.changed && out.drop_fl_voice);
        assert!(s.fl_volume_envelope.is_empty() && s.fl_channel.is_empty() && s.flm_pad.is_empty());
        assert!(out.tweaked.contains(&samplerparam::ATTACK));
        // a cutoff edit clears the FL channel voice only
        let mut t = SamplerSettings::default();
        t.fl_volume_envelope = vec![1];
        t.fl_channel = vec![2];
        let out = apply(&mut t, SamplerControl::Cutoff, 1000.0, false, &ctx());
        assert!(!out.drop_fl_voice);
        assert_eq!(t.fl_volume_envelope, vec![1]);
        assert!(t.fl_channel.is_empty());
        assert!(out.tweaked.contains(&samplerparam::CUTOFF));
    }

    #[test]
    fn mode_and_stretch_controls() {
        let mut s = SamplerSettings::default();
        apply(&mut s, SamplerControl::Mode, 7.0, false, &ctx()); // Beats
        assert!(s.keep_pitch);
        assert_eq!(s.stretch_method, lynx_core::song::values::StretchMethod::Beats);
        apply(&mut s, SamplerControl::Time, 4.0, false, &ctx());
        assert!(s.stretch_beats > 0.0);
        apply(&mut s, SamplerControl::Mul, 10000.0, false, &Context { sample_beats: 3.0, ..ctx() });
        assert!((s.stretch_beats - 8.0).abs() < 1e-4); // TIME kept
    }

    #[test]
    fn cut_toggle_and_no_change() {
        let mut s = SamplerSettings::default();
        let out = apply(&mut s, SamplerControl::Cut, 0.0, true, &ctx());
        assert!(out.cut_changed && out.cut_on && s.cut);
        let out = apply(&mut s, SamplerControl::Cut, 0.0, true, &Context { cut_before: true, ..ctx() });
        assert!(!out.changed && !out.cut_changed);
        // an unchanged value changes nothing
        let sustain = s.sustain as f64;
        let out = apply(&mut s, SamplerControl::Sustain, sustain, false, &ctx());
        assert!(!out.changed);
    }

    #[test]
    fn design_sizes_are_fl_s() {
        assert_eq!((DESIGN_WIDTH, DESIGN_HEIGHT), (558, 524));
        assert_eq!(CLIP_DESIGN_HEIGHT, 390);
        assert_eq!(DEFAULT_SCALE, 1.25);
    }

    #[test]
    fn fade_crossfade_and_trim_texts() {
        // the C++ text laws: fade in / out over 1024, crossfade over 2048 (half the loop), trim in dB
        assert_eq!(percent_of_text(512.0, 1024.0), "50.0 %");
        assert_eq!(percent_of_text(1024.0, 1024.0), "100.0 %");
        assert_eq!(percent_of_text(1024.0, 2048.0), "50.0 %");
        assert_eq!(percent_of_text(10.0, 0.0), "0.0 %");
        assert_eq!(trim_text(0.0), "Off");
        assert_eq!(trim_text(-5.0), "Off");
        assert_eq!(trim_text(32768.0), "0.0 dB");
        assert_eq!(trim_text(3276.8), "-20.0 dB");
    }

    #[test]
    fn waveform_handles_turn_the_knobs() {
        // the Start marker: the Start offset knob, no loop move
        assert_eq!(
            wave_handle_drag(WaveHandle::Start, 0.25, true, 100, false),
            Some(HandleDrag { handle: WaveHandle::Start, value: 0.25, keep_length: false })
        );
        // the loop lines: frames over the shown sample, Shift keeps the loop's length
        assert_eq!(
            wave_handle_drag(WaveHandle::LoopEnd, 0.5, false, 101, true),
            Some(HandleDrag { handle: WaveHandle::LoopEnd, value: 50.0, keep_length: false })
        );
        assert_eq!(
            wave_handle_drag(WaveHandle::LoopStart, 0.5, true, 101, true),
            Some(HandleDrag { handle: WaveHandle::LoopStart, value: 50.0, keep_length: true })
        );
        // no shown sample, or the loop Start knob disabled: nothing
        assert_eq!(wave_handle_drag(WaveHandle::LoopStart, 0.5, false, 1, true), None);
        assert_eq!(wave_handle_drag(WaveHandle::LoopEnd, 0.5, false, 100, false), None);
    }

    #[test]
    fn the_effects_target_picks_a_cell_and_its_panel() {
        assert_eq!(EFFECTS_TARGET_CELLS, 2);
        assert_eq!(effects_target_at_x(100, 0), 0);
        assert_eq!(effects_target_at_x(100, 49), 0);
        assert_eq!(effects_target_at_x(100, 50), 1);
        assert_eq!(effects_target_at_x(100, 99), 1);
        assert!(!legacy_shown(0));
        assert!(legacy_shown(1));
        // cell 0: the effects controls; cell 1: the legacy panel over them
        let (fx, legacy) = effects_target_controls(0);
        assert_eq!(fx, &EFFECTS_CONTROLS);
        assert!(legacy.is_empty());
        let (fx, legacy) = effects_target_controls(1);
        assert!(fx.is_empty());
        assert_eq!(legacy, &LEGACY_CONTROLS);
        // the C++ lists: every legacy knob is there, and the effects' loop / region controls
        for id in ["boost", "eq", "ringMix", "ringFreq", "legacyCut", "legacyRes", "reverbAmount", "stereoDelay", "pogo", "reverbType", "clip"] {
            assert!(LEGACY_CONTROLS.contains(&id), "{id}");
        }
        for id in ["removeDc", "normalize", "fadeIn", "fadeOut", "crossfade", "trim", "regionStart", "lengthKnob"] {
            assert!(EFFECTS_CONTROLS.contains(&id), "{id}");
        }
    }

    #[test]
    fn the_page_scales_to_fit_and_stays_centred() {
        assert_eq!(page_height(false), 524);
        assert_eq!(page_height(true), 390);
        assert_eq!(page_scale(558, 524, false), 1.0);
        assert_eq!(page_scale(279, 524, false), 0.55); // below 0.55: clamped
        assert_eq!(page_scale(558, 262, false), 0.55);
        assert_eq!(page_scale(558, 390, true), 1.0); // an audio clip's sheet
        assert_eq!(page_offset_x(558, 1.0), 0);
        assert_eq!(page_offset_x(600, 1.0), 21);
        assert_eq!(page_offset_x(500, 1.0), 0);
        assert_eq!(page_rect(7, 255, 544, 112, 1.0, 0), Rect::new(7, 255, 544, 112));
        assert_eq!(page_rect(10, 20, 100, 10, 1.25, 4), Rect::new(17, 25, 125, 13));
        assert_eq!(file_extra(0.0, 1.0), 0);
        assert_eq!(file_extra(12.5, 1.25), 10);
        assert_eq!(file_extra(1000.0, 1.0), 40);
        // the resized() fonts: caption 8.6 scaled into 8…13, text 12 scaled into 9…17
        assert_eq!(caption_font_size(1.0), 8.6);
        assert_eq!(caption_font_size(0.55), 8.0);
        assert_eq!(caption_font_size(2.0), 13.0);
        assert_eq!(text_font_size(1.0), 12.0);
        assert_eq!(text_font_size(0.55), 9.0);
        assert_eq!(text_font_size(2.0), 17.0);
    }

    #[test]
    fn a_knob_and_its_caption_are_placed_in_form_units() {
        // the C++ place(): a 34 px knob, its caption 13 units high under it
        assert_eq!(knob_and_label(26, 194, 9, 68, 34, 1.0, 0), (Rect::new(26, 194, 34, 34), Rect::new(9, 227, 68, 13)));
        assert_eq!(knob_and_label(26, 194, 9, 68, 34, 1.25, 5), (Rect::new(38, 243, 43, 43), Rect::new(16, 284, 85, 16)));
    }

    #[test]
    fn the_waveform_shows_the_loop_only_when_used() {
        let mut s = SamplerSettings::default();
        s.use_loop_points = false;
        assert_eq!(wave_loop_fraction(&s, (10, 20), 100), (-1.0, -1.0)); // points off
        s.use_loop_points = true;
        let (a, b) = wave_loop_fraction(&s, (10, 20), 100);
        assert!((a - 10.0 / 99.0).abs() < 1e-6);
        assert!((b - 19.0 / 99.0).abs() < 1e-6); // the file's end is exclusive
        assert_eq!(wave_loop_fraction(&s, (10, 20), 1), (-1.0, -1.0)); // no shown sample
        assert_eq!(scroll_view(0.25, 0.0, 0.5), (0.25, 0.75)); // the width kept
        assert_eq!(scroll_view(0.5, 0.1, 0.1), (0.5, 0.5)); // a zero width stays zero
    }

    #[test]
    fn the_window_title_names_the_channel_and_its_zones() {
        assert_eq!(window_title("Kick", 0), "Sampler settings - Kick");
        assert_eq!(window_title("Kit", 3), "Sampler settings - Kit (multi-sample: 3 zones)");
    }

    #[test]
    fn the_sample_history_lists_the_files_and_skips_the_current_one() {
        let paths = vec!["/a/kick.wav".to_string(), "/b/snare.wav".to_string()];
        let menu = sample_history_menu(&paths, "/a/kick.wav");
        assert_eq!(menu.len(), 2);
        assert_eq!(menu[0], HistoryItem { label: "kick.wav".into(), path: "/a/kick.wav".into(), loads: false });
        assert_eq!(menu[1].label, "snare.wav");
        assert!(menu[1].loads);
        assert!(sample_history_menu(&[], "").is_empty());
    }

    #[test]
    fn the_waveform_menu_keeps_fl_s_order_and_its_state() {
        let none = wave_menu_plan(WaveMenuContext::default());
        // nothing to act on: the file items are off, the two view switches stay
        let texts: Vec<&str> = none
            .iter()
            .filter_map(|e| match e {
                WaveMenuItem::Item { text, .. } => Some(*text),
                _ => None,
            })
            .collect();
        assert_eq!(texts, ["Reload", "Save as...", "Locate file", "Copy audio to clipboard", "Paste audio from clipboard",
                           "Edit in audio editor", "Edit in pitch corrector", "Edit in time warper",
                           "Open in new sampler channel", "Open in new Fruity Granulizer channel",
                           "Open in new Fruity Slicer channel", "Open in new Slicex channel",
                           "Detect tempo", "Spectrum view", "Multichannel waveform view"]);
        assert!(!none.iter().any(|e| matches!(e, WaveMenuItem::Item { enabled: true, action: WaveMenuAction::Reload, .. })));
        let ctx = WaveMenuContext {
            file_exists: true,
            has_sample: true,
            clipboard_has_audio: true,
            channel_index: 2,
            open_new_channel: true,
            file_properties: true,
            views: sampler_page::WaveViews { spectrum: true, multichannel: false },
        };
        let menu = wave_menu_plan(ctx);
        let item = |text: &str| {
            menu.iter().find_map(|e| match e {
                WaveMenuItem::Item { text: t, enabled, checked, action, .. } if *t == text => Some((*enabled, *checked, *action)),
                _ => None,
            })
        };
        assert_eq!(item("Reload"), Some((true, false, WaveMenuAction::Reload)));
        assert_eq!(item("Edit in audio editor"), Some((true, false, WaveMenuAction::AudioEditor)));
        assert_eq!(item("Open in new Slicex channel"), Some((true, false, WaveMenuAction::NewChannel(lynx_core::song::channel::InstrumentKind::Slicex))));
        assert_eq!(item("Spectrum view"), Some((true, true, WaveMenuAction::SpectrumView)));
        assert_eq!(item("Multichannel waveform view"), Some((true, false, WaveMenuAction::MultichannelView)));
        assert_eq!(item("Get properties"), Some((true, false, WaveMenuAction::GetProperties)));
        // the separators sit between the shown groups only
        assert!(menu.iter().any(|e| *e == WaveMenuItem::Separator));
        assert!(!menu.ends_with(&[WaveMenuItem::Separator]));
        // no Properties window on this system: its item is left out
        let no_props = wave_menu_plan(WaveMenuContext { file_properties: false, ..ctx });
        assert!(!no_props.iter().any(|e| matches!(e, WaveMenuItem::Item { text: "Get properties", .. })));
    }
}

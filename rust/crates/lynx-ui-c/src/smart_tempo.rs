//! Slice of `src/ui/SmartTempo190pf.h`: the Smart Tempo preview graph's geometry and the
//! "Make the project tempo follow this clip" window's pure decisions (the downbeat / pulse
//! choices, the Smooth row, the replan text and the Follow button's enabled state).
//!
//! The analysis and plan themselves are `core/SmartTempo.h`'s (ported in `lynx-engine-i`);
//! here they arrive as the plain [`PlanSummary`] the window reads. The JUCE AlertWindow,
//! its combos and the sample loading stay host glue; this module keeps the values they
//! exchange (mono mix, clip eligibility, tempo factor) and every geometry/text law.

use crate::render::Rect;

/// A float rectangle (JUCE `Rectangle<float>`, the graph's units).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl FRect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    /// JUCE `reduced(delta)`: inset on every side (size clamped at 0, as JUCE does via its own clamp in `reduced` for floats it does not clamp — kept exact here as plain arithmetic).
    pub fn reduced(&self, delta: f32) -> FRect {
        FRect::new(self.x + delta, self.y + delta, self.w - 2.0 * delta, self.h - 2.0 * delta)
    }
    pub fn with_trimmed_left(&self, amount: f32) -> FRect {
        FRect::new(self.x + amount, self.y, self.w - amount, self.h)
    }
    pub fn with_trimmed_bottom(&self, amount: f32) -> FRect {
        FRect::new(self.x, self.y, self.w, self.h - amount)
    }
}

/// The graph component's fixed size (`SmartTempoGraph`'s constructor).
pub const GRAPH_WIDTH: i32 = 460;
pub const GRAPH_HEIGHT: i32 = 150;
/// The graph background's corner radius.
pub const GRAPH_RADIUS: f32 = 4.0;
/// A bar column's colour: `0xff5b8fc9` at 0.75 alpha (191 = 0xBF).
pub const COLUMN_ARGB: u32 = 0xBF5B_8FC9;
/// The smoothed line's stroke width.
pub const SMOOTH_LINE_WIDTH: f32 = 1.6;

/// The graph as data: a column per bar (`raw`) and the smoothed tempo line (`smooth`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SmartTempoGraph {
    pub raw: Vec<f64>,
    pub smooth: Vec<f64>,
}

/// What the window text reads when there are no bars to draw.
pub const NO_BEATS_TEXT: &str = "No beats were found in this clip.";

impl SmartTempoGraph {
    pub fn new(raw: Vec<f64>, smooth: Vec<f64>) -> Self {
        Self { raw, smooth }
    }
    pub fn set(&mut self, raw: Vec<f64>, smooth: Vec<f64>) {
        self.raw = raw;
        self.smooth = smooth;
    }
    pub fn is_empty(&self) -> bool {
        self.raw.is_empty()
    }

    /// The BPM axis bounds: the lowest bar tempo floored minus 2, the highest ceiled plus 2.
    /// `None` when empty (the C++ draws the "no beats" text and returns).
    pub fn lo_hi(&self) -> Option<(f64, f64)> {
        let lo = self.raw.iter().cloned().fold(f64::INFINITY, f64::min);
        let hi = self.raw.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
        if self.raw.is_empty() {
            None
        } else {
            Some((lo.floor() - 2.0, hi.ceil() + 2.0))
        }
    }

    /// The plot area inside `bounds`: inset 8, left trim 40 (the BPM labels), bottom trim 14.
    pub fn plot_rect(bounds: FRect) -> FRect {
        bounds.reduced(8.0).with_trimmed_left(40.0).with_trimmed_bottom(14.0)
    }

    /// The y of a BPM value in the plot: bottom at `lo`, top at `hi`, the span never below 1.
    pub fn y_of(plot: FRect, lo: f64, hi: f64, bpm: f64) -> f32 {
        plot.bottom() - ((bpm - lo) / (hi - lo).max(1.0)) as f32 * plot.h
    }

    /// The width of one bar column.
    pub fn column_width(plot: FRect, bars: usize) -> f32 {
        if bars == 0 {
            0.0
        } else {
            plot.w / bars as f32
        }
    }

    /// One column rectangle per bar: half a pixel in, at least 1 px wide, from the bar's
    /// tempo down to the plot's bottom.
    pub fn columns(&self, bounds: FRect) -> Vec<FRect> {
        let Some((lo, hi)) = self.lo_hi() else { return Vec::new() };
        let plot = Self::plot_rect(bounds);
        let w = Self::column_width(plot, self.raw.len());
        self.raw
            .iter()
            .enumerate()
            .map(|(k, &bpm)| {
                let top = Self::y_of(plot, lo, hi, bpm);
                FRect::new(plot.x + w * k as f32 + 0.5, top, (w - 1.0).max(1.0), plot.bottom() - top)
            })
            .collect()
    }

    /// The centre points of the smoothed line, drawn only when it has one point per bar.
    pub fn smooth_points(&self, bounds: FRect) -> Vec<(f32, f32)> {
        if self.smooth.len() != self.raw.len() {
            return Vec::new();
        }
        let Some((lo, hi)) = self.lo_hi() else { return Vec::new() };
        let plot = Self::plot_rect(bounds);
        let w = Self::column_width(plot, self.raw.len());
        self.smooth
            .iter()
            .enumerate()
            .map(|(k, &bpm)| (plot.x + w * (k as f32 + 0.5), Self::y_of(plot, lo, hi, bpm)))
            .collect()
    }

    /// The range labels: the highest BPM above the plot at the left, the lowest at its bottom
    /// (`String(hi, 0)` / `String(lo, 0)` — whole numbers, the bounds being floored/ceiled).
    pub fn range_labels(&self, bounds: FRect) -> Option<((String, FRect), (String, FRect))> {
        let (lo, hi) = self.lo_hi()?;
        let plot = Self::plot_rect(bounds);
        Some((
            (format!("{hi:.0}"), FRect::new(bounds.x + 4.0, plot.y - 6.0, 40.0, 12.0)),
            (format!("{lo:.0}"), FRect::new(bounds.x + 4.0, plot.bottom() - 6.0, 40.0, 12.0)),
        ))
    }

    /// The bar-number labels under the plot: bar 1 first, then every `max(1, n / 8)`-th bar.
    pub fn bar_labels(&self, bounds: FRect) -> Vec<(String, FRect)> {
        if self.raw.is_empty() {
            return Vec::new();
        }
        let plot = Self::plot_rect(bounds);
        let w = Self::column_width(plot, self.raw.len());
        let step = (self.raw.len() / 8).max(1);
        let mut out = Vec::new();
        let mut k = 0;
        while k < self.raw.len() {
            out.push((
                format!("{}", k + 1),
                FRect::new(plot.x + w * k as f32, plot.bottom() + 1.0, 30.0, 12.0),
            ));
            k += step;
        }
        out
    }
}

/// The bars per bar for the window: the meter's numerator where the clip starts, clamped
/// to the combo's 1..=16 range (`std::clamp (signatureAt (song, start).first, 1, 16)`).
pub fn beats_per_bar_for(numerator: i32) -> i32 {
    numerator.clamp(1, 16)
}

/// The pulse combo's tempo factor: As detected 1, Half 0.5, Double 2 (anything else 1).
pub fn tempo_factor_for_pulse(pulse_index: i32) -> f64 {
    match pulse_index {
        1 => 0.5,
        2 => 2.0,
        _ => 1.0,
    }
}

/// The downbeat combo's shift into the analysis options: the selected index, never below 0.
pub fn downbeat_shift_for(downbeat_index: i32) -> i32 {
    downbeat_index.max(0)
}

/// The clip's whole file, mono: the left channel as-is, or the average of both channels
/// (`0.5f * (left + right)`, in `f32`, the C++'s order).
pub fn mono_mix(left: &[f32], right: Option<&[f32]>) -> Vec<f32> {
    match right {
        None => left.to_vec(),
        Some(right) => {
            let n = left.len().min(right.len());
            // The C++ walks the sample's frames; a shorter right channel is a broken sample,
            // and the host passes equal lengths. Mine the common length rather than panic.
            (0..n).map(|i| 0.5f32 * (left[i] + right[i])).collect()
        }
    }
}

/// Whether the clip has an audio file to analyse at all (`smartTempoAudio`'s guards):
/// a valid clip index, an audio clip, a valid channel, and a sample with frames.
pub fn clip_audio_eligible(
    clip_index: i32,
    playlist_len: usize,
    is_audio_clip: bool,
    channel: i32,
    channel_count: usize,
    sample_frames: i64,
) -> bool {
    clip_index >= 0
        && (clip_index as usize) < playlist_len
        && is_audio_clip
        && channel >= 0
        && (channel as usize) < channel_count
        && sample_frames > 0
}

/// The part of a Smart Tempo plan the window reads (`smarttempo::Plan`'s preview fields).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlanSummary {
    pub ok: bool,
    /// The bars' tempos before smoothing.
    pub raw_bpm: Vec<f64>,
    /// The marks' BPMs after smoothing (the graph's line).
    pub mark_bpm: Vec<f64>,
    /// The farthest a bar line ends from its downbeat (0 without smoothing).
    pub max_error_ms: f64,
    /// The clip's channel was stretched to the tempo: it now plays unstretched.
    pub unwarp: bool,
}

/// The info text `replan()` writes. A blocked project (another tempo automation) is named
/// first; otherwise a failed plan, else the bar count and BPM range, how far the smoothed
/// bar lines drift (under half a millisecond counts as on the downbeats), and the unwarp.
pub fn replan_text(plan: &PlanSummary, blocked: bool) -> String {
    if blocked {
        return "Something else moves the project's tempo (a tempo automation clip or pattern tempo events): remove it first.".to_string();
    }
    if !plan.ok {
        return "No bars were found in this clip.".to_string();
    }
    let lo = plan.raw_bpm.iter().cloned().fold(f64::INFINITY, f64::min);
    let hi = plan.raw_bpm.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
    // An ok plan always has bars (the C++ dereferences the range); a summary built by hand
    // without any reads as 0.0 rather than infinity leaking into the text.
    let (lo, hi) = if plan.raw_bpm.is_empty() { (0.0, 0.0) } else { (lo, hi) };
    let mut text = format!("{} bars, {lo:.1} to {hi:.1} BPM.", plan.raw_bpm.len());
    if plan.max_error_ms < 0.5 {
        text.push_str(" Every bar line is on its downbeat.");
    } else {
        text.push_str(&format!(" The bar lines end up to {:.1} ms from the downbeats.", plan.max_error_ms));
    }
    if plan.unwarp {
        text.push_str(" The clip's channel stops stretching to the tempo.");
    }
    text
}

/// The window's texts and choices, with the slider's range law (0..=100, step 1).
#[derive(Clone, Debug)]
pub struct SmartTempoWindow {
    pub beats_per_bar: i32,
    pub downbeat_index: i32,
    pub pulse_index: i32,
    /// The Smooth slider, percent.
    pub smooth_percent: f64,
    pub graph: SmartTempoGraph,
    pub info_text: String,
    /// Follow is enabled exactly while the current plan is ok.
    pub follow_enabled: bool,
    pub plan_ok: bool,
}

pub const WINDOW_TITLE: &str = "Make the project tempo follow this clip";
pub const WINDOW_MESSAGE: &str =
    "The bars follow the recording: a tempo marker on each bar, and the clip plays exactly as recorded.";
pub const DOWNBEAT_LABEL: &str = "Bar 1 starts on beat";
pub const PULSE_LABEL: &str = "Tempo";
pub const PULSE_ITEMS: [&str; 3] = ["As detected", "Half", "Double"];
pub const SMOOTH_LABEL: &str = "Smooth";
pub const SMOOTH_TOOLTIP: &str =
    "0 %: every bar line on its downbeat. More: steadier tempos, the bar lines drift from the downbeats.";
pub const FOLLOW_LABEL: &str = "Follow";
pub const CANCEL_LABEL: &str = "Cancel";
/// The Smooth row's fixed height, label height, and the slider's top offset and height.
pub const SMOOTH_ROW_HEIGHT: i32 = 46;
pub const SMOOTH_LABEL_HEIGHT: i32 = 18;
pub const SMOOTH_SLIDER_TOP: i32 = 20;
pub const SMOOTH_SLIDER_HEIGHT: i32 = 24;
pub const INFO_WIDTH: i32 = 460;
pub const INFO_HEIGHT: i32 = 40;

impl SmartTempoWindow {
    /// A fresh window for a clip starting under a meter of `numerator` beats per bar:
    /// downbeat and pulse at their first items, Smooth at 0.
    pub fn new(numerator: i32) -> Self {
        Self {
            beats_per_bar: beats_per_bar_for(numerator),
            downbeat_index: 0,
            pulse_index: 0,
            smooth_percent: 0.0,
            graph: SmartTempoGraph::default(),
            info_text: String::new(),
            follow_enabled: false,
            plan_ok: false,
        }
    }

    /// The downbeat combo's items: "1" through the beats per bar.
    pub fn downbeat_items(&self) -> Vec<String> {
        (1..=self.beats_per_bar).map(|b| b.to_string()).collect()
    }

    /// The analysis options the current choices give (`analyse()`'s `Options`).
    pub fn downbeat_shift(&self) -> i32 {
        downbeat_shift_for(self.downbeat_index)
    }
    pub fn tempo_factor(&self) -> f64 {
        tempo_factor_for_pulse(self.pulse_index)
    }
    /// The Smooth slider as the plan's fraction (percent / 100).
    pub fn smooth_fraction(&self) -> f64 {
        self.smooth_percent / 100.0
    }

    /// Sets the Smooth slider (JUCE clamps it to its 0..100 range); the change replans.
    pub fn set_smooth_percent(&mut self, percent: f64) {
        self.smooth_percent = percent.clamp(0.0, 100.0);
    }

    /// `replan()` for a freshly computed plan: the graph takes the bars' tempos and the
    /// marks' smoothed ones, the info text is rewritten, Follow follows `plan.ok`.
    pub fn replan(&mut self, plan: &PlanSummary, blocked: bool) {
        self.graph.set(plan.raw_bpm.clone(), plan.mark_bpm.clone());
        self.info_text = replan_text(plan, blocked);
        self.plan_ok = plan.ok;
        self.follow_enabled = plan.ok;
    }

    /// `apply()`: nothing is written without an ok plan. The edit itself is the host's.
    pub fn can_apply(&self) -> bool {
        self.plan_ok
    }
}

/// The Smooth row's layout at a width: the label full-width on top, the slider below it.
pub fn smooth_row_layout(width: i32) -> (Rect, Rect) {
    (
        Rect::new(0, 0, width, SMOOTH_LABEL_HEIGHT),
        Rect::new(0, SMOOTH_SLIDER_TOP, width, SMOOTH_SLIDER_HEIGHT),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bounds() -> FRect {
        FRect::new(0.0, 0.0, GRAPH_WIDTH as f32, GRAPH_HEIGHT as f32)
    }

    #[test]
    fn graph_axis_bounds_and_plot() {
        // tests/ChordLane190pfTests.inc `smarttempo190pf_accelerando_bars_and_plan`:
        // the raw bar tempos run from just under 101 to just under 119 BPM.
        let mut g = SmartTempoGraph::default();
        assert!(g.is_empty() && g.lo_hi().is_none() && g.columns(bounds()).is_empty());
        g.set(vec![100.4, 110.0, 118.6], vec![101.0, 110.0, 118.0]);
        // lo = floor(100.4) - 2 = 98, hi = ceil(118.6) + 2 = 121
        assert_eq!(g.lo_hi(), Some((98.0, 121.0)));
        // plot = (0,0,460,150) reduced 8 -> trimmed left 40, bottom 14: (48, 8, 404, 120)
        let plot = SmartTempoGraph::plot_rect(bounds());
        assert_eq!(plot, FRect::new(48.0, 8.0, 404.0, 120.0));
        // yOf: lo at the bottom (128), hi at the top (8)
        assert_eq!(SmartTempoGraph::y_of(plot, 98.0, 121.0, 98.0), 128.0);
        assert_eq!(SmartTempoGraph::y_of(plot, 98.0, 121.0, 121.0), 8.0);
        // a single bar: the span floor is 1, so the tempo sits 2 (the pad) below the top
        let one = SmartTempoGraph::new(vec![100.0], vec![]);
        assert_eq!(one.lo_hi(), Some((98.0, 102.0)));
        assert_eq!(SmartTempoGraph::y_of(plot, 98.0, 102.0, 100.0), 68.0);
    }

    #[test]
    fn graph_columns_line_and_labels() {
        let g = SmartTempoGraph::new(vec![100.0, 100.0, 100.0, 100.0], vec![100.0, 100.0, 100.0, 100.0]);
        let cols = g.columns(bounds());
        assert_eq!(cols.len(), 4);
        // column width 404/4 = 101; each column 0.5 px in and max(1, 100) wide
        assert_eq!(cols[0].x, 48.5);
        assert_eq!(cols[0].w, 100.0);
        assert_eq!(cols[1].x, 48.0 + 101.0 + 0.5);
        // all tempos equal: lo=98, hi=102, y = 128 - (2/4)*120 = 68, height to the bottom = 60
        assert_eq!((cols[0].y, cols[0].h), (68.0, 60.0));
        // the smooth line takes the centre of each column, only at one point per bar
        let pts = g.smooth_points(bounds());
        assert_eq!(pts.len(), 4);
        assert_eq!(pts[0].0, 48.0 + 50.5);
        let short = SmartTempoGraph::new(vec![100.0, 100.0], vec![100.0]);
        assert!(short.smooth_points(bounds()).is_empty(), "a short line is not drawn");
        // range labels: whole numbers at the left, hi above the plot, lo at its bottom
        let ((hi_text, hi_rect), (lo_text, lo_rect)) = g.range_labels(bounds()).unwrap();
        assert_eq!((hi_text.as_str(), lo_text.as_str()), ("102", "98"));
        assert_eq!(hi_rect, FRect::new(4.0, 2.0, 40.0, 12.0));
        assert_eq!(lo_rect, FRect::new(4.0, 122.0, 40.0, 12.0));
        // bar labels step by max(1, n/8): 4 bars -> every bar; 32 bars -> every 4th
        let labels = g.bar_labels(bounds());
        assert_eq!(labels.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>(), ["1", "2", "3", "4"]);
        assert_eq!(labels[0].1, FRect::new(48.0, 129.0, 30.0, 12.0));
        let many = SmartTempoGraph::new(vec![100.0; 32], vec![]);
        let stepped_labels = many.bar_labels(bounds());
        let stepped: Vec<&str> = stepped_labels.iter().map(|(t, _)| t.as_str()).collect();
        assert_eq!(stepped, ["1", "5", "9", "13", "17", "21", "25", "29"]);
        assert_eq!(COLUMN_ARGB, 0xBF5B_8FC9);
    }

    #[test]
    fn window_choices_match_analyse_options() {
        // `analyse()`'s options from the combos, and the half/double/shift cases of
        // `smarttempo190pf_half_double_shift_and_map`.
        assert_eq!(tempo_factor_for_pulse(0), 1.0);
        assert_eq!(tempo_factor_for_pulse(1), 0.5);
        assert_eq!(tempo_factor_for_pulse(2), 2.0);
        assert_eq!(tempo_factor_for_pulse(-1), 1.0);
        assert_eq!(downbeat_shift_for(-1), 0);
        assert_eq!(downbeat_shift_for(3), 3);
        // beatsPerBar = clamp(signature numerator, 1, 16)
        assert_eq!(beats_per_bar_for(4), 4);
        assert_eq!(beats_per_bar_for(0), 1);
        assert_eq!(beats_per_bar_for(17), 16);

        let mut w = SmartTempoWindow::new(4);
        assert_eq!(w.downbeat_items(), ["1", "2", "3", "4"]);
        assert_eq!(PULSE_ITEMS, ["As detected", "Half", "Double"]);
        assert_eq!((w.downbeat_shift(), w.tempo_factor(), w.smooth_fraction()), (0, 1.0, 0.0));
        w.downbeat_index = 1; // "Bar 1 starts on beat 2": the shifted bars of the C++ test
        w.pulse_index = 2; // Double
        assert_eq!((w.downbeat_shift(), w.tempo_factor()), (1, 2.0));
        w.set_smooth_percent(150.0);
        assert_eq!(w.smooth_fraction(), 1.0, "the slider clamps to 100 %");
        w.set_smooth_percent(-5.0);
        assert_eq!(w.smooth_fraction(), 0.0);
        w.set_smooth_percent(37.0);
        assert_eq!(w.smooth_fraction(), 0.37);
    }

    #[test]
    fn replan_text_laws() {
        // The unsmoothed accelerando plan: maxErrorMs < 0.5, every bar line on its downbeat.
        let plan = PlanSummary {
            ok: true,
            raw_bpm: vec![100.8, 118.9],
            mark_bpm: vec![100.8],
            max_error_ms: 0.2,
            unwarp: false,
        };
        assert_eq!(
            replan_text(&plan, false),
            "2 bars, 100.8 to 118.9 BPM. Every bar line is on its downbeat."
        );
        // The fully smoothed plan drifts more than half a millisecond (the C++ test's
        // `smooth.maxErrorMs > 0.5`): the drift sentence, with one decimal.
        let smooth = PlanSummary { max_error_ms: 12.34, ..plan.clone() };
        assert_eq!(
            replan_text(&smooth, false),
            "2 bars, 100.8 to 118.9 BPM. The bar lines end up to 12.3 ms from the downbeats."
        );
        // Exactly 0.5 is not "under 0.5": the drift wording.
        let half = PlanSummary { max_error_ms: 0.5, ..plan.clone() };
        assert!(replan_text(&half, false).contains("end up to 0.5 ms"));
        // An unwarped clip adds its sentence in the ok branch only.
        let unwarped = PlanSummary { unwarp: true, ..plan.clone() };
        assert!(replan_text(&unwarped, false).ends_with("The clip's channel stops stretching to the tempo."));
        // Blocked wins over everything, and a failed plan names the missing bars.
        assert_eq!(
            replan_text(&plan, true),
            "Something else moves the project's tempo (a tempo automation clip or pattern tempo events): remove it first."
        );
        let failed = PlanSummary { ok: false, unwarp: true, ..plan.clone() };
        assert_eq!(replan_text(&failed, false), "No bars were found in this clip.");
        assert!(replan_text(&failed, true).starts_with("Something else"));
    }

    #[test]
    fn replan_drives_graph_and_follow() {
        let mut w = SmartTempoWindow::new(3);
        assert_eq!(w.downbeat_items().len(), 3);
        assert!(!w.follow_enabled && !w.can_apply());
        let plan = PlanSummary {
            ok: true,
            raw_bpm: vec![100.0, 110.0, 120.0],
            mark_bpm: vec![105.0, 115.0],
            max_error_ms: 0.0,
            unwarp: true,
        };
        w.replan(&plan, false);
        assert_eq!(w.graph.raw, plan.raw_bpm);
        assert_eq!(w.graph.smooth, plan.mark_bpm);
        assert!(w.follow_enabled && w.can_apply(), "Follow is enabled while the plan is ok");
        assert!(w.info_text.contains("3 bars, 100.0 to 120.0 BPM."));
        // A failed plan (or a blocked project) disables Follow and `apply()` writes nothing.
        w.replan(&PlanSummary::default(), true);
        assert!(!w.follow_enabled && !w.can_apply());
        assert!(w.info_text.contains("Something else moves"));
        assert!(w.graph.is_empty());
    }

    #[test]
    fn smooth_row_layout_and_window_texts() {
        let (label, slider) = smooth_row_layout(460);
        assert_eq!(label, Rect::new(0, 0, 460, 18));
        assert_eq!(slider, Rect::new(0, 20, 460, 24));
        assert_eq!(SMOOTH_ROW_HEIGHT, 46);
        assert_eq!((GRAPH_WIDTH, GRAPH_HEIGHT, INFO_WIDTH, INFO_HEIGHT), (460, 150, 460, 40));
        assert_eq!(WINDOW_TITLE, "Make the project tempo follow this clip");
        assert_eq!(FOLLOW_LABEL, "Follow");
        assert_eq!(CANCEL_LABEL, "Cancel");
        assert_eq!(NO_BEATS_TEXT, "No beats were found in this clip.");
    }

    #[test]
    fn mono_mix_and_clip_eligibility() {
        // `smartTempoAudio`: stereo is halved-left-plus-right, mono passes through.
        assert_eq!(mono_mix(&[1.0, -1.0], Some(&[0.5, 0.5])), [0.75, -0.25]);
        assert_eq!(mono_mix(&[1.0, 2.0], None), [1.0, 2.0]);
        assert!(mono_mix(&[], Some(&[])).is_empty());
        // The guards: index, audio kind, channel, and a sample with frames.
        assert!(clip_audio_eligible(0, 1, true, 0, 1, 44100));
        assert!(!clip_audio_eligible(-1, 1, true, 0, 1, 44100));
        assert!(!clip_audio_eligible(1, 1, true, 0, 1, 44100));
        assert!(!clip_audio_eligible(0, 1, false, 0, 1, 44100));
        assert!(!clip_audio_eligible(0, 1, true, -1, 1, 44100));
        assert!(!clip_audio_eligible(0, 1, true, 1, 1, 44100));
        assert!(!clip_audio_eligible(0, 1, true, 0, 1, 0));
    }
}

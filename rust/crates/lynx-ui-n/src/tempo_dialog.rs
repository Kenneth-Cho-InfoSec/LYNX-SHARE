//! FL's "Tempo detection" dialog's content. Port of `src/core/TempoDialog.h`: the estimate, the four ranges,
//! "Type in (BPM)", "Type in (beats)", the project's tempo and "No tempo", and the sample's length in beats.
//! The JUCE dialog and its buttons are host glue.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Estimated,
    Range,
    TypeBpm,
    TypeBeats,
    Project,
    NoTempo,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Button {
    pub choice: Choice,
    pub low: f64,
    pub high: f64,
    pub bpm: f64,
}

/// FL's ranges, in its order.
pub const RANGES: [[f64; 2]; 4] = [[50.0, 100.0], [75.0, 150.0], [100.0, 200.0], [150.0, 300.0]];

/// A tempo as FL writes it on the buttons: at most two decimals, no trailing zeros ("117.5", "100").
pub fn bpm_text(bpm: f64) -> String {
    let mut s = format!("{:.2}", (bpm * 100.0).round() / 100.0);
    while s.ends_with('0') {
        s.pop();
    }
    if s.ends_with('.') {
        s.pop();
    }
    s
}

/// The buttons, top to bottom. `estimated_bpm` <= 0 (nothing found): no estimate button.
pub fn buttons(estimated_bpm: f64, project_bpm: f64) -> Vec<Button> {
    let mut out = Vec::new();
    if estimated_bpm > 0.0 {
        out.push(Button { choice: Choice::Estimated, low: 0.0, high: 0.0, bpm: estimated_bpm });
    }
    for r in RANGES {
        out.push(Button { choice: Choice::Range, low: r[0], high: r[1], bpm: 0.0 });
    }
    out.push(Button { choice: Choice::TypeBpm, low: 0.0, high: 0.0, bpm: 0.0 });
    out.push(Button { choice: Choice::TypeBeats, low: 0.0, high: 0.0, bpm: 0.0 });
    out.push(Button { choice: Choice::Project, low: 0.0, high: 0.0, bpm: project_bpm });
    out.push(Button { choice: Choice::NoTempo, low: 0.0, high: 0.0, bpm: 0.0 });
    out
}

/// The sample's length in beats at `bpm` (0 for no tempo).
pub fn beats_at(seconds: f64, bpm: f64) -> f64 {
    if seconds > 0.0 && bpm > 0.0 { seconds * bpm / 60.0 } else { 0.0 }
}

/// The dialog's title: "Tempo detection - <name>".
pub fn title(name: &str) -> String {
    format!("Tempo detection - {name}")
}

/// A button's text: "117.5 (estimated)", "50 to 100", "Type in (BPM)", "100 (project)", "No tempo".
pub fn button_label(b: Button) -> String {
    match b.choice {
        Choice::Estimated => format!("{} (estimated)", bpm_text(b.bpm)),
        Choice::Range => format!("{} to {}", bpm_text(b.low), bpm_text(b.high)),
        Choice::TypeBpm => "Type in (BPM)".to_string(),
        Choice::TypeBeats => "Type in (beats)".to_string(),
        Choice::Project => format!("{} (project)", bpm_text(b.bpm)),
        Choice::NoTempo => "No tempo".to_string(),
    }
}

/// The panel's text: the range advice, then (without the file's own tempo) the estimate advice, then the project
/// and the no-tempo lines.
pub fn body_text(has_tempo_info: bool, estimate_bpm: f64, estimate_beats: f64) -> String {
    let mut body = String::from(
        "Please select the tempo range (in BPM) this sample is the most likely to be in, or choose to keep the tempo this sample is currently assigned to.",
    );
    if !has_tempo_info {
        body.push_str("\n\n");
        if estimate_bpm > 0.0 {
            body.push_str(&format!(
                "This sample did not come with tempo information, so it is advised that you select a range if the estimated tempo ({} BPM, {} beats) doesn't look correct.",
                bpm_text(estimate_bpm),
                bpm_text(estimate_beats)
            ));
        } else {
            body.push_str("This sample did not come with tempo information, so it is advised that you select a range.");
        }
    }
    body.push_str("\n\n");
    body.push_str("If you simply wish to synchronize this sample with the project, select the project's tempo.");
    body.push_str("\n\n");
    body.push_str("If you believe this sample should not be tempo-synchronized, select no tempo.");
    body
}

/// The text panel's height (FL's).
pub const PANEL_HEIGHT: i32 = 300;
/// The dialog's width.
pub const DIALOG_WIDTH: i32 = 552;

/// A press: the button's text, and whether it chooses (the typed ones open their box instead).
pub fn press_action(b: Button) -> (String, bool) {
    let chooses = !matches!(b.choice, Choice::TypeBpm | Choice::TypeBeats);
    (button_label(b), chooses)
}

/// The panel's size: the text panel, then the buttons' column.
pub fn panel_size(choice_count: usize) -> (i32, i32) {
    (DIALOG_WIDTH, PANEL_HEIGHT + 14 + choice_count as i32 * 37 + 8)
}

/// The text area inside the panel (left of the "?").
pub fn text_bounds() -> (i32, i32, i32, i32) {
    (88, 18, DIALOG_WIDTH - 88 - 16, PANEL_HEIGHT - 18 - 8)
}

/// The centred button `index`: (x, y, w, h).
pub fn button_bounds(index: usize) -> (i32, i32, i32, i32) {
    let y = PANEL_HEIGHT + 14 + index as i32 * 37;
    (((DIALOG_WIDTH - 104) / 2), y + 2, 104, 27)
}

/// What pressing a button does (the typed ones open their box instead).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Outcome {
    /// Synchronise the sample to this many beats (0: no tempo).
    Apply(f64),
    /// Re-detect inside this range first.
    Range(f64, f64),
    /// Type in a BPM, starting from this value.
    TypeBpm(f64),
    /// Type in a length in beats, starting from this value.
    TypeBeats(f64),
    /// The range's re-detection found no steady tempo: the dialog says so and stays open.
    NoSteadyTempo,
}

/// The outcome of a button, given the estimate and the sample's length.
pub fn outcome(b: Button, estimate_bpm: f64, estimate_beats: f64, seconds: f64, project_bpm: f64) -> Outcome {
    match b.choice {
        Choice::Estimated => Outcome::Apply(estimate_beats),
        Choice::Project => Outcome::Apply(beats_at(seconds, project_bpm)),
        Choice::NoTempo => Outcome::Apply(0.0),
        Choice::Range => Outcome::Range(b.low, b.high),
        Choice::TypeBpm => Outcome::TypeBpm(if estimate_bpm > 0.0 { estimate_bpm } else { project_bpm }),
        Choice::TypeBeats => Outcome::TypeBeats(beats_at(seconds, if estimate_bpm > 0.0 { estimate_bpm } else { project_bpm })),
    }
}

/// The dialog's state: the estimate, the sample's length and the buttons.
#[derive(Clone, Debug)]
pub struct DialogState {
    pub estimate_bpm: f64,
    pub estimate_beats: f64,
    pub seconds: f64,
    pub project_bpm: f64,
    pub choices: Vec<Button>,
    pub pressed: Option<usize>,
}

impl DialogState {
    pub fn new(estimate_bpm: f64, estimate_beats: f64, seconds: f64, project_bpm: f64) -> Self {
        Self { estimate_bpm, estimate_beats, seconds, project_bpm, choices: buttons(estimate_bpm, project_bpm), pressed: None }
    }

    /// A click on button `index`; `found_bpm` / `found_beats` are the range's re-detection (ignored for the
    /// others). The typed buttons leave the dialog open; the others are an outcome to apply.
    pub fn press(&mut self, index: usize, found_bpm: f64, found_beats: f64) -> Option<Outcome> {
        let b = *self.choices.get(index)?;
        let outcome = match outcome(b, self.estimate_bpm, self.estimate_beats, self.seconds, self.project_bpm) {
            Outcome::Range(low, high) => {
                let _ = (low, high);
                if found_bpm > 0.0 { Outcome::Apply(found_beats) } else { Outcome::NoSteadyTempo }
            }
            other => other,
        };
        if !matches!(outcome, Outcome::TypeBpm(_) | Outcome::TypeBeats(_) | Outcome::NoSteadyTempo) {
            self.pressed = Some(index);
        }
        Some(outcome)
    }
}

/// What the dialog window does after a button's outcome.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WindowAction {
    /// Apply the beats and close.
    Close,
    /// Open the text box (true: BPM, false: beats) with this starting value.
    OpenTyping { bpm: bool, initial: f64 },
    /// An information box, the dialog stays open.
    ShowNotice(&'static str),
    /// Nothing (a range still to be detected).
    Stay,
}

pub const NO_STEADY_TEMPO: &str = "No steady tempo was found in this sample.";

pub fn window_action(outcome: Outcome) -> WindowAction {
    match outcome {
        Outcome::Apply(_) => WindowAction::Close,
        Outcome::TypeBpm(v) => WindowAction::OpenTyping { bpm: true, initial: v },
        Outcome::TypeBeats(v) => WindowAction::OpenTyping { bpm: false, initial: v },
        Outcome::NoSteadyTempo => WindowAction::ShowNotice(NO_STEADY_TEMPO),
        Outcome::Range(_, _) => WindowAction::Stay,
    }
}

/// The dialog window's state.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WindowState {
    pub open: bool,
    pub seconds: f64,
    /// The open text box: true for BPM, false for beats, and its starting value.
    pub typing: Option<(bool, f64)>,
    pub notice: Option<&'static str>,
}

impl WindowState {
    pub fn open(seconds: f64) -> Self {
        Self { open: true, seconds, typing: None, notice: None }
    }

    /// What an outcome does to the window.
    pub fn apply(&mut self, outcome: Outcome) {
        match window_action(outcome) {
            WindowAction::Close => {
                self.open = false;
                self.typing = None;
                self.notice = None;
            }
            WindowAction::OpenTyping { bpm, initial } => self.typing = Some((bpm, initial)),
            WindowAction::ShowNotice(text) => self.notice = Some(text),
            WindowAction::Stay => {}
        }
    }

    /// OK in the text box with a typed value (<= 0 is ignored): the beats to apply.
    pub fn commit_typing(&mut self, value: f64) -> Option<f64> {
        let (bpm, _) = self.typing.take()?;
        if value <= 0.0 {
            self.typing = None;
            return None;
        }
        let beats = if bpm { beats_at(self.seconds, value) } else { value };
        self.open = false;
        Some(beats)
    }
}

/// The detect options of a range button.
pub fn range_options(b: Button) -> Option<crate::tempo_detect::Options> {
    if b.choice != Choice::Range {
        return None;
    }
    Some(crate::tempo_detect::Options { min_bpm: b.low, max_bpm: b.high, ..Default::default() })
}

/// Range re-detection through the sample (the dialog's "50 to 100" / ... buttons).
pub fn detect_range(sample: &lynx_engine::time_stretch::SampleData, b: Button) -> Option<crate::tempo_detect::Result> {
    Some(crate::tempo_detect::detect_of(sample, range_options(b)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/FlFix190eyTests.inc: flfix190ey_tempo_dialog_buttons
    #[test]
    fn tempo_dialog_buttons() {
        let b = buttons(117.5, 100.0);
        assert_eq!(b.len(), 9);
        assert!(b[0].choice == Choice::Estimated && bpm_text(b[0].bpm) == "117.5");
        assert!(b[1].choice == Choice::Range && b[1].low == 50.0 && b[1].high == 100.0);
        assert!(b[4].choice == Choice::Range && b[4].low == 150.0 && b[4].high == 300.0);
        assert!(b[5].choice == Choice::TypeBpm && b[6].choice == Choice::TypeBeats);
        assert!(b[7].choice == Choice::Project && bpm_text(b[7].bpm) == "100" && b[8].choice == Choice::NoTempo);
        assert_eq!(buttons(0.0, 120.0).len(), 8);
        assert_eq!(buttons(0.0, 120.0)[0].choice, Choice::Range);
        assert_eq!(bpm_text(128.0), "128");
        assert_eq!(bpm_text(99.95), "99.95");
        assert_eq!(bpm_text(117.504), "117.5");
        assert!((beats_at(51.063, 117.5) - 100.0).abs() < 0.01);
        assert_eq!(beats_at(10.0, 0.0), 0.0);
        assert_eq!(title("Kick"), "Tempo detection - Kick");
        assert_eq!(outcome(Button { choice: Choice::Project, low: 0.0, high: 0.0, bpm: 100.0 }, 117.5, 100.0, 51.063, 100.0), Outcome::Apply(beats_at(51.063, 100.0)));
        assert_eq!(outcome(Button { choice: Choice::NoTempo, low: 0.0, high: 0.0, bpm: 0.0 }, 117.5, 100.0, 51.063, 100.0), Outcome::Apply(0.0));
        assert_eq!(outcome(Button { choice: Choice::TypeBpm, low: 0.0, high: 0.0, bpm: 0.0 }, 0.0, 0.0, 10.0, 100.0), Outcome::TypeBpm(100.0));
        assert_eq!(outcome(Button { choice: Choice::TypeBeats, low: 0.0, high: 0.0, bpm: 0.0 }, 120.0, 2.0, 1.0, 100.0), Outcome::TypeBeats(2.0));
    }

    // TempoDetectionDialog.cpp: label(), the text body and resized()
    #[test]
    fn detection_panel_content() {
        let b = buttons(117.5, 100.0);
        assert_eq!(button_label(b[0]), "117.5 (estimated)");
        assert_eq!(button_label(b[1]), "50 to 100");
        assert_eq!(button_label(b[4]), "150 to 300");
        assert_eq!(button_label(b[5]), "Type in (BPM)");
        assert_eq!(button_label(b[6]), "Type in (beats)");
        assert_eq!(button_label(b[7]), "100 (project)");
        assert_eq!(button_label(b[8]), "No tempo");

        let body = body_text(true, 117.5, 100.0);
        assert!(body.starts_with("Please select the tempo range (in BPM)"));
        assert!(!body.contains("did not come with tempo information"));
        assert!(body.contains("select the project's tempo."));
        assert!(body.ends_with("select no tempo."));

        let body = body_text(false, 117.5, 100.0);
        assert!(body.contains("(117.5 BPM, 100 beats)"));
        let body = body_text(false, 0.0, 0.0);
        assert!(body.contains("it is advised that you select a range."));
        assert!(!body.contains("BPM, "));

        assert_eq!(press_action(b[0]), ("117.5 (estimated)".to_string(), true));
        assert_eq!(press_action(b[5]), ("Type in (BPM)".to_string(), false));
        assert_eq!(press_action(b[6]), ("Type in (beats)".to_string(), false));
        assert_eq!(press_action(b[8]), ("No tempo".to_string(), true));

        assert_eq!(panel_size(9), (552, 655));
        assert_eq!(panel_size(8), (552, 618));
        assert_eq!(text_bounds(), (88, 18, 448, 274));
        assert_eq!(button_bounds(0), (224, 316, 104, 27));
        assert_eq!(button_bounds(8), (224, 612, 104, 27));
    }

    #[test]
    fn dialog_press_state() {
        let mut d = DialogState::new(117.5, 100.0, 51.063, 100.0);
        assert_eq!(d.press(0, 0.0, 0.0), Some(Outcome::Apply(100.0)));
        assert_eq!(d.pressed, Some(0));
        // a range: the re-detected result, or a message
        assert_eq!(d.press(1, 0.0, 0.0), Some(Outcome::NoSteadyTempo));
        assert_eq!(d.pressed, Some(0));
        assert_eq!(d.press(1, 98.0, 80.0), Some(Outcome::Apply(80.0)));
        assert_eq!(d.pressed, Some(1));
        // the typed ones open their box instead
        assert_eq!(d.press(5, 0.0, 0.0), Some(Outcome::TypeBpm(117.5)));
        assert_eq!(d.pressed, Some(1));
        assert_eq!(d.press(99, 0.0, 0.0), None);
        let b = d.choices[1];
        assert_eq!(range_options(b).unwrap().min_bpm, 50.0);
        assert!(range_options(d.choices[0]).is_none());
        assert_eq!(window_action(Outcome::Apply(8.0)), WindowAction::Close);
        assert_eq!(window_action(Outcome::TypeBpm(120.0)), WindowAction::OpenTyping { bpm: true, initial: 120.0 });
        assert_eq!(window_action(Outcome::TypeBeats(4.0)), WindowAction::OpenTyping { bpm: false, initial: 4.0 });
        assert_eq!(window_action(Outcome::NoSteadyTempo), WindowAction::ShowNotice(NO_STEADY_TEMPO));
        assert_eq!(window_action(Outcome::Range(50.0, 100.0)), WindowAction::Stay);
    }

    #[test]
    fn range_re_detects_through_the_sample() {
        use lynx_engine::time_stretch::SampleData;
        // a simple 100 BPM click loop (same shape as the detect tests)
        let rate = 44100.0;
        let beat = (rate * 60.0 / 100.0) as usize;
        let mut left = vec![0.0f32; beat * 16];
        for b in 0..16 {
            for i in 0..600.min(beat) {
                left[b * beat + i] = (if b % 4 == 0 { 0.9 } else { 0.5 }) * (-(i as f32) / 120.0).exp() * if i % 20 < 10 { 1.0 } else { -1.0 };
            }
        }
        let sample = SampleData { sample_rate: rate, left: left.clone(), right: left, cropped: false, crop_from: 0, crop_to: 0, acid_beats: 0.0, loop_start: 0, loop_end: 0 };
        let b = buttons(0.0, 120.0);
        // 75..150 finds 100
        let r = detect_range(&sample, b[1]).unwrap();
        assert!((r.bpm - 100.0).abs() < 0.5, "got {}", r.bpm);
        // not a range button
        assert!(detect_range(&sample, b[4]).is_none());
    }

    #[test]
    fn window_state_machine() {
        let mut w = WindowState::open(30.0);
        assert!(w.open);
        w.apply(Outcome::TypeBpm(120.0));
        assert_eq!(w.typing, Some((true, 120.0)));
        assert_eq!(w.commit_typing(150.0), Some(75.0));
        assert!(!w.open && w.typing.is_none());
        let mut w = WindowState::open(30.0);
        w.apply(Outcome::TypeBeats(4.0));
        assert_eq!(w.commit_typing(8.0), Some(8.0));
        let mut w = WindowState::open(30.0);
        w.apply(Outcome::TypeBpm(120.0));
        assert_eq!(w.commit_typing(0.0), None);
        assert!(w.open);
        w.apply(Outcome::NoSteadyTempo);
        assert_eq!(w.notice, Some(NO_STEADY_TEMPO));
        assert!(w.open);
        w.apply(Outcome::Apply(8.0));
        assert!(!w.open && w.notice.is_none());
    }
}

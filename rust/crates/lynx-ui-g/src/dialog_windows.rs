//! The specific dialog windows' models: the rename dialog's colour swatches, the record-choice
//! dialog, the gradient editor and the sample-pitch dialog. Port of the pure parts of
//! `src/ui/Dialogs.cpp` (the windows, painting and widgets are host glue).

use crate::dialogs::Rect;

// --- the rename dialog's swatches (`Swatches` / `NameAndColourWindow`) --------------------------

/// A swatch cell's edge (`Swatches::size`).
pub const SWATCH_SIZE: i32 = 22;
/// The gap between swatches (`Swatches::gap`).
pub const SWATCH_GAP: i32 = 6;
/// The row: "automatic" plus the 12 palette colours, 13 cells (`Swatches` sets a fixed size).
pub const SWATCH_CELLS: i32 = 13;
/// The swatches row's size (`setSize (13 * (size + gap), size + 4)`).
pub const SWATCHES_WIDTH: i32 = SWATCH_CELLS * (SWATCH_SIZE + SWATCH_GAP);
pub const SWATCHES_HEIGHT: i32 = SWATCH_SIZE + 4;

pub const NAME_COLOUR_HINT: &str = "Click a color, pick any color below, or press F2 for a random one";
pub const NAME_COLOUR_ICON_TITLE: &str = "Icon  (F5)";

/// Cell `i` (0 = "automatic", then the palette): `{ 2 + i * (size + gap), 2, size, size }`.
pub fn swatch_cell(i: i32) -> Rect {
    Rect { x: 2 + i * (SWATCH_SIZE + SWATCH_GAP), y: 2, w: SWATCH_SIZE, h: SWATCH_SIZE }
}

/// The colour cell `i` stands for: 0 for "automatic", else the palette entry before it.
pub fn swatch_colour(i: i32) -> Option<u32> {
    let palette = lynx_core::song::rackops::lynx_palette();
    if i == 0 {
        Some(0)
    } else if i >= 1 && (i as usize) <= palette.len() {
        Some(palette[i as usize - 1])
    } else {
        None
    }
}

/// The cell under a point: the loop covers cells `0..=palette.len()`, each hit-tested expanded by 1 px.
pub fn swatch_at(x: i32, y: i32) -> Option<i32> {
    let palette_len = lynx_core::song::rackops::lynx_palette().len() as i32;
    for i in 0..=palette_len {
        let c = swatch_cell(i);
        if x >= c.x - 1 && x < c.x + c.w + 1 && y >= c.y - 1 && y < c.y + c.h + 1 {
            return Some(i);
        }
    }
    None
}

/// F2's random palette colour (`pickRandom`, seeded by the millisecond counter in the C++).
pub fn swatch_pick_random(current: u32, seed_ms: u32) -> u32 {
    lynx_core::song::rackops::random_palette_colour(current, seed_ms)
}

/// The colour picker takes a picked swatch's colour, unless it is "automatic" (0).
pub fn picker_colour_after_pick(colour: u32) -> Option<u32> {
    (colour != 0).then_some(colour)
}

/// The icon picker's columns: `jmax (8, (swatches.getWidth() - 12) / 30)`.
pub fn name_colour_icon_columns(swatches_width: i32) -> i32 {
    8.max((swatches_width - 12) / 30)
}

/// What a key does in the rename window: F2 picks a random colour, F5 focuses the icon search
/// (only with an icon section); anything else goes to the dialog frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NameColourKey {
    PickRandom,
    FocusIcons,
    Frame,
}

pub fn name_colour_key(f2: bool, f5: bool, has_icons: bool) -> NameColourKey {
    if f2 {
        NameColourKey::PickRandom
    } else if f5 && has_icons {
        NameColourKey::FocusIcons
    } else {
        NameColourKey::Frame
    }
}

/// The rename window's state: one at a time (a second request brings the open one to the front).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NameColourWindow {
    pub open: bool,
    pub name: String,
    pub colour: u32,
    /// FL's icon index; -1 = no icon section, 0 = none picked.
    pub icon: i32,
}

impl NameColourWindow {
    pub fn new(name: &str, colour: u32, icon: i32) -> Self {
        NameColourWindow { open: false, name: name.to_string(), colour, icon }
    }

    pub fn has_icon_section(&self) -> bool {
        self.icon >= 0
    }

    /// True when this request opened the window; false when one was already open (brought to front).
    pub fn request_open(&mut self) -> bool {
        if self.open {
            return false;
        }
        self.open = true;
        true
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    /// Accept (result 1) with a non-empty trimmed name gives the typed name, colour and icon.
    pub fn accepted(&self, result: i32, typed_name: &str) -> Option<(String, u32, i32)> {
        let typed = typed_name.trim();
        if result == 1 && !typed.is_empty() {
            Some((typed.to_string(), self.colour, self.icon))
        } else {
            None
        }
    }
}

// --- the record-choice dialog (`RecordChoiceButton` / `RecordChoiceWindow`) ---------------------

/// The four choices' results (`RecordChoice` in Dialogs.h); 0 = Cancel / closed.
pub const RECORD_CHOICE_AUDIO: i32 = 1;
pub const RECORD_CHOICE_NOTES: i32 = 2;
pub const RECORD_CHOICE_EVERYTHING: i32 = 3;
pub const RECORD_CHOICE_AUDIO_EDITOR: i32 = 4;

pub const RECORD_CHOICE_MIN_WIDTH: i32 = 380;
pub const RECORD_CHOICE_MAX_WIDTH: i32 = 620;
pub const RECORD_CHOICE_PAD: i32 = 12;

pub const RECORD_DIALOG_TITLE: &str = "Recording";
pub const RECORD_DIALOG_SENTENCE: &str = "What would you like to record?";
pub const RECORD_DONT_ASK_TEXT: &str = "Remember my choice (right-click the record button for the recording filter)";

/// One big choice: a title line and a note below it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecordChoice {
    pub result: i32,
    pub title: &'static str,
    pub note: &'static str,
}

/// The four choices, in window order.
pub fn record_choices() -> [RecordChoice; 4] {
    [
        RecordChoice {
            result: RECORD_CHOICE_AUDIO,
            title: "Audio, into the Playlist as an audio clip",
            note: "Arms the selected mixer insert; choose its audio input (microphone) if it has none",
        },
        RecordChoice {
            result: RECORD_CHOICE_NOTES,
            title: "Notes and automation",
            note: "Notes played on a MIDI keyboard or the PC keyboard, and the controls you move",
        },
        RecordChoice {
            result: RECORD_CHOICE_EVERYTHING,
            title: "Everything",
            note: "Notes, automation, and audio from the armed inserts",
        },
        RecordChoice {
            result: RECORD_CHOICE_AUDIO_EDITOR,
            title: "Audio, into the audio editor",
            note: "Records the audio input into a new audio editor while the song plays",
        },
    ]
}

/// The width at which neither text is cut nor wrapped: `2 * pad + 4 + max(title, note)` (measured).
pub fn record_choice_wanted_width(title_width: i32, note_width: i32) -> i32 {
    2 * RECORD_CHOICE_PAD + 4 + title_width.max(note_width)
}

/// The note layout's width at a choice width: `jmax (40, width - 2 * pad)`.
pub fn record_choice_note_width(width: i32) -> i32 {
    (width - 2 * RECORD_CHOICE_PAD).max(40)
}

/// A choice's height: `24 + noteHeight (width) + 6`, the note height at least 16 px.
pub fn record_choice_height(note_height: f64) -> i32 {
    24 + (note_height.ceil() as i32).max(16) + 6
}

/// The window's width: as wide as the longest text needs (the "don't ask" box plus 44, or a
/// choice's wanted width), between the choices' limits.
pub fn record_choice_window_width(dont_ask_width: i32, wanted_widths: &[i32]) -> i32 {
    let mut width = RECORD_CHOICE_MIN_WIDTH.max(dont_ask_width + 44);
    for w in wanted_widths {
        width = width.max(*w);
    }
    width.min(RECORD_CHOICE_MAX_WIDTH)
}

/// The callback's answer: a choice (result > 0) reports itself and the "don't ask" toggle.
pub fn record_choice_answer(result: i32, dont_ask_again: bool) -> Option<(i32, bool)> {
    (result > 0).then_some((result, dont_ask_again))
}

// --- the gradient editor (`GradientPanel` / `GradientWindow`) -----------------------------------

pub const GRADIENT_WIDTH: i32 = 360;
pub const GRADIENT_HEIGHT: i32 = 132;
/// The swatch row is the panel trimmed at the bottom by 36 (the button row under it).
pub const GRADIENT_SWATCH_ROW_HEIGHT: i32 = GRADIENT_HEIGHT - 36;
pub const GRADIENT_SWATCH_WIDTH: i32 = 72;
pub const GRADIENT_BUTTON_WIDTH: i32 = 56;
pub const GRADIENT_BUTTON_ROW_HEIGHT: i32 = 28;

/// Step `k` of `n` between two colours (FL's blend, `mixerops::gradientColourStep`): the same law
/// as `core/MixerOps.cpp`, kept here because this crate does not depend on that crate; the first
/// step is `from`, the last is `to` (alpha forced to 0xFF), and fewer than two tracks give `from`.
pub fn gradient_colour_step(from: u32, to: u32, k: i32, n: i32) -> u32 {
    if n < 2 {
        return from;
    }
    let amount = (k << 8) / (n - 1);
    let mut out = 0xff00_0000u32;
    for shift in (0..=16).step_by(8) {
        let a = ((from >> shift) & 0xff) as i32;
        let b = ((to >> shift) & 0xff) as i32;
        let c = a + (((b - a) * 16 * (amount * 16)) >> 16);
        out |= (c.clamp(0, 255) as u32) << shift;
    }
    out
}

/// JUCE's perceived brightness: `sqrt (0.299 R² + 0.587 G² + 0.114 B²) / 255`.
pub fn perceived_brightness(argb: u32) -> f64 {
    let r = ((argb >> 16) & 0xff) as f64;
    let g = ((argb >> 8) & 0xff) as f64;
    let b = (argb & 0xff) as f64;
    (0.299 * r * r + 0.587 * g * g + 0.114 * b * b).sqrt() / 255.0
}

/// A swatch's label is drawn black on a light swatch (brightness over 0.6), white otherwise.
pub fn gradient_label_is_light(argb: u32) -> bool {
    perceived_brightness(argb) > 0.6
}

/// The gradient panel's state: First and Last, the opened pair ("Reset all" returns to it), the
/// swatch being edited and the number of preview steps (at least 2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GradientState {
    pub first: u32,
    pub last: u32,
    opened_first: u32,
    opened_last: u32,
    pub editing_first: bool,
    pub steps: i32,
}

impl GradientState {
    pub fn new(first: u32, last: u32, count: i32) -> Self {
        GradientState { first, last, opened_first: first, opened_last: last, editing_first: true, steps: count.max(2) }
    }

    pub fn editing(&self) -> u32 {
        if self.editing_first { self.first } else { self.last }
    }

    /// The picker edits the swatch being edited.
    pub fn set_editing(&mut self, colour: u32) {
        if self.editing_first {
            self.first = colour;
        } else {
            self.last = colour;
        }
    }

    /// Clicking First or Last makes it the edited swatch; the picker is told its colour.
    pub fn select_swatch(&mut self, first: bool) -> u32 {
        self.editing_first = first;
        self.editing()
    }

    /// "→": copy First into Last. The picker is told the edited colour.
    pub fn copy_first_to_last(&mut self) -> u32 {
        self.last = self.first;
        self.editing()
    }

    /// "←": copy Last into First.
    pub fn copy_last_to_first(&mut self) -> u32 {
        self.first = self.last;
        self.editing()
    }

    /// "⇄": swap First and Last.
    pub fn swap(&mut self) -> u32 {
        std::mem::swap(&mut self.first, &mut self.last);
        self.editing()
    }

    /// "Reset all": both swatches back to the colours the editor opened with (it does not close).
    pub fn reset_all(&mut self) -> u32 {
        self.first = self.opened_first;
        self.last = self.opened_last;
        self.editing()
    }

    pub fn first_area(&self) -> Rect {
        Rect { x: 0, y: 0, w: GRADIENT_SWATCH_WIDTH, h: GRADIENT_SWATCH_ROW_HEIGHT }
    }

    pub fn last_area(&self) -> Rect {
        Rect { x: GRADIENT_WIDTH - GRADIENT_SWATCH_WIDTH, y: 0, w: GRADIENT_SWATCH_WIDTH, h: GRADIENT_SWATCH_ROW_HEIGHT }
    }

    /// The preview between the swatches, reduced by 10 top and bottom.
    pub fn preview_area(&self) -> Rect {
        Rect {
            x: 82,
            y: 10,
            w: GRADIENT_WIDTH - 82 - 82,
            h: GRADIENT_SWATCH_ROW_HEIGHT - 20,
        }
    }

    /// The preview bands, one per step, each with its blended colour.
    pub fn preview_bands(&self) -> Vec<(Rect, u32)> {
        let p = self.preview_area();
        (0..self.steps)
            .map(|k| {
                let x0 = p.x + p.w * k / self.steps;
                let x1 = p.x + p.w * (k + 1) / self.steps;
                (Rect { x: x0, y: p.y, w: x1 - x0, h: p.h }, gradient_colour_step(self.first, self.last, k, self.steps))
            })
            .collect()
    }

    /// The bottom row's buttons (56 px): copy-to-last under First, swap centred on the preview,
    /// copy-to-first under Last's right edge.
    pub fn button_rects(&self) -> (Rect, Rect, Rect) {
        let y = GRADIENT_HEIGHT - GRADIENT_BUTTON_ROW_HEIGHT;
        let row = |x| Rect { x, y, w: GRADIENT_BUTTON_WIDTH, h: GRADIENT_BUTTON_ROW_HEIGHT };
        let preview_centre = self.preview_area().x + self.preview_area().w / 2;
        (
            row(self.first_area().x),
            row(preview_centre - GRADIENT_BUTTON_WIDTH / 2),
            row(self.last_area().x + self.last_area().w - GRADIENT_BUTTON_WIDTH),
        )
    }
}

// --- the sample-pitch dialog (`SamplePitchWindow`) ----------------------------------------------

pub const SAMPLE_PITCH_SEMITONES_LABEL: &str = "Semitones (-24 to +24)";
pub const SAMPLE_PITCH_CENTS_LABEL: &str = "Cents (-100 to +100)";
pub const SAMPLE_PITCH_KEEP_TEXT: &str = "Keep length (stretch engine)";
pub const SAMPLE_PITCH_NOTE: &str = "Off: resample, like a tape: higher is shorter, lower is longer.";

/// The dialog's results: OK 1, Reset 2, Cancel 0.
pub const SAMPLE_PITCH_OK: i32 = 1;
pub const SAMPLE_PITCH_RESET: i32 = 2;
pub const SAMPLE_PITCH_CANCEL: i32 = 0;

/// The sentence: an audio clip's file is transposed, a sample's playback is.
pub fn sample_pitch_message(audio_clip: bool) -> &'static str {
    if audio_clip {
        "Transposes this audio clip's file (every clip of it follows)."
    } else {
        "Transposes the sample. The Piano Roll's keys still play it chromatically around its root note."
    }
}

/// The field texts a pitch opens with: `lround (pitch)` semitones, `lround` of the rest in cents.
pub fn sample_pitch_split(pitch: f32) -> (i32, i32) {
    let semitones = pitch.round() as i32;
    let cents = ((pitch - semitones as f32) * 100.0).round() as i32;
    (semitones, cents)
}

/// One field's number: trimmed, commas become points, only `+-0123456789.` are kept, then read as
/// JUCE's `getDoubleValue` reads (a sign, digits, an optional fraction; no digits reads 0).
pub fn sample_pitch_number(text: &str) -> f64 {
    let kept: String = text.trim().replace(',', ".").chars().filter(|c| "+-0123456789.".contains(*c)).collect();
    let bytes = kept.as_bytes();
    let mut i = 0;
    if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
        i += 1;
    }
    let int_start = i;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    let mut digits = i > int_start;
    if i < bytes.len() && bytes[i] == b'.' {
        i += 1;
        let frac_start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        digits = digits || i > frac_start;
    }
    if !digits {
        return 0.0;
    }
    kept[..i].parse().unwrap_or(0.0)
}

/// The dialog's pitch: semitones clamped to ±24, plus cents clamped to ±100 over 100, clamped again.
pub fn sample_pitch(semitones_text: &str, cents_text: &str) -> f64 {
    let semitones = sample_pitch_number(semitones_text).clamp(-24.0, 24.0);
    let cents = sample_pitch_number(cents_text).clamp(-100.0, 100.0);
    (semitones + cents / 100.0).clamp(-24.0, 24.0)
}

/// What closing the dialog applies: Cancel applies nothing; Reset applies 0 kept-length as ticked;
/// OK applies the typed pitch. The keep-length toggle is read either way.
pub fn sample_pitch_answer(result: i32, semitones_text: &str, cents_text: &str, keep_length: bool) -> Option<(f64, bool)> {
    match result {
        SAMPLE_PITCH_CANCEL => None,
        SAMPLE_PITCH_RESET => Some((0.0, keep_length)),
        _ => Some((sample_pitch(semitones_text, cents_text), keep_length)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swatches_are_automatic_then_the_palette_in_13_cells() {
        assert_eq!((SWATCHES_WIDTH, SWATCHES_HEIGHT), (364, 26));
        assert_eq!(swatch_cell(0), Rect { x: 2, y: 2, w: 22, h: 22 });
        assert_eq!(swatch_cell(1).x, 30);
        assert_eq!(swatch_cell(12).x, 2 + 12 * 28);
        let palette = lynx_core::song::rackops::lynx_palette();
        assert_eq!(swatch_colour(0), Some(0));
        assert_eq!(swatch_colour(1), Some(palette[0]));
        assert_eq!(swatch_colour(12), Some(palette[11]));
        assert_eq!(swatch_colour(13), None);
        assert_eq!(swatch_colour(-1), None);
        // hit testing expands the cell by 1 px
        assert_eq!(swatch_at(2, 2), Some(0));
        assert_eq!(swatch_at(1, 1), Some(0));
        assert_eq!(swatch_at(25, 2), None); // the gap between automatic and the first colour
        assert_eq!(swatch_at(29, 2), Some(1));
        assert_eq!(swatch_at(0, 100), None);
        // F2 never repeats the current colour and is seeded
        let c = swatch_pick_random(0, 7);
        assert!(palette.contains(&c));
        assert_ne!(swatch_pick_random(palette[0], 7), palette[0]);
        assert_eq!(swatch_pick_random(0, 7), c);
        // the picker ignores "automatic"
        assert_eq!(picker_colour_after_pick(0), None);
        assert_eq!(picker_colour_after_pick(0xff00ff00), Some(0xff00ff00));
    }

    #[test]
    fn the_rename_window_opens_once_and_accepts_a_trimmed_name() {
        let mut w = NameColourWindow::new("Kick", lynx_core::song::rackops::lynx_palette()[1], 5);
        assert!(w.has_icon_section());
        assert!(!NameColourWindow::new("x", 0, -1).has_icon_section());
        assert!(w.request_open());
        assert!(!w.request_open()); // already open: brought to the front instead
        w.close();
        assert!(w.request_open());
        assert_eq!(w.accepted(1, "  Snare "), Some(("Snare".into(), w.colour, 5)));
        assert_eq!(w.accepted(1, "   "), None);
        assert_eq!(w.accepted(0, "Snare"), None);
        assert_eq!(w.accepted(2, "Snare"), None);
        // F2 always picks random; F5 only focuses icons that exist
        assert_eq!(name_colour_key(true, true, true), NameColourKey::PickRandom);
        assert_eq!(name_colour_key(false, true, true), NameColourKey::FocusIcons);
        assert_eq!(name_colour_key(false, true, false), NameColourKey::Frame);
        assert_eq!(name_colour_key(false, false, true), NameColourKey::Frame);
        // the icon grid: at least 8 columns, 30 px each after a 12 px margin
        assert_eq!(name_colour_icon_columns(SWATCHES_WIDTH), 11);
        assert_eq!(name_colour_icon_columns(100), 8);
    }

    #[test]
    fn the_record_choices_measure_fit_and_answer() {
        let choices = record_choices();
        assert_eq!(choices.iter().map(|c| c.result).collect::<Vec<_>>(), vec![1, 2, 3, 4]);
        assert_eq!(choices[0].title, "Audio, into the Playlist as an audio clip");
        assert_eq!(choices[3].note, "Records the audio input into a new audio editor while the song plays");
        // wanted width: both pads, the 4 px, and the wider of title / note
        assert_eq!(record_choice_wanted_width(100, 160), 28 + 160);
        assert_eq!(record_choice_wanted_width(200, 160), 28 + 200);
        assert_eq!(record_choice_note_width(380), 356);
        assert_eq!(record_choice_note_width(40), 40);
        // height: title row 24, note at least 16, gap 6
        assert_eq!(record_choice_height(16.0), 46);
        assert_eq!(record_choice_height(33.2), 24 + 34 + 6);
        assert_eq!(record_choice_height(0.0), 46);
        // window width: at least 380 and the "don't ask" box + 44, at most 620
        assert_eq!(record_choice_window_width(44, &[400]), 400);
        assert_eq!(record_choice_window_width(1000, &[]), RECORD_CHOICE_MAX_WIDTH);
        assert_eq!(record_choice_window_width(0, &[]), RECORD_CHOICE_MIN_WIDTH);
        assert_eq!(record_choice_window_width(0, &[700]), RECORD_CHOICE_MAX_WIDTH);
        // only a choice answers; Cancel (0) does not, and the toggle rides along
        assert_eq!(record_choice_answer(3, true), Some((3, true)));
        assert_eq!(record_choice_answer(0, true), None);
        assert_eq!(record_choice_answer(-1, false), None);
    }

    #[test]
    fn the_gradient_blend_runs_from_first_to_last() {
        // the --snapshot colours: e5383b -> 3a7bd5 over 8 tracks
        assert_eq!(gradient_colour_step(0xffe5383b, 0xff3a7bd5, 0, 8), 0xffe5383b);
        assert_eq!(gradient_colour_step(0xffe5383b, 0xff3a7bd5, 7, 8), 0xff3a7bd5);
        assert_eq!(gradient_colour_step(0xff000000, 0xffffffff, 0, 2), 0xff000000);
        assert_eq!(gradient_colour_step(0xff000000, 0xffffffff, 1, 2), 0xffffffff);
        assert_eq!(gradient_colour_step(0xff112233, 0xff445566, 0, 1), 0xff112233); // fewer than two
        assert_eq!(gradient_colour_step(0x00112233, 0x00445566, 1, 3), 0xff2a3b4c); // alpha forced, midpoint (FL's blend)
        // panel state-machine: copy / swap / reset, and the edited swatch follows the picker
        let mut g = GradientState::new(0xffe5383b, 0xff3a7bd5, 8);
        assert!(g.editing_first);
        assert_eq!(g.editing(), 0xffe5383b);
        assert_eq!(g.copy_first_to_last(), 0xffe5383b);
        assert_eq!(g.last, 0xffe5383b);
        assert_eq!(g.swap(), 0xffe5383b); // editing First, now holding the copy
        assert_eq!((g.first, g.last), (0xffe5383b, 0xffe5383b));
        assert_eq!(g.select_swatch(false), 0xffe5383b);
        g.set_editing(0xff00ff00);
        assert_eq!(g.last, 0xff00ff00);
        assert_eq!(g.copy_last_to_first(), 0xff00ff00);
        assert_eq!(g.reset_all(), 0xff3a7bd5); // back to the opened pair, editing Last
        assert_eq!((g.first, g.last), (0xffe5383b, 0xff3a7bd5));
        // fewer than two tracks still previews two steps
        assert_eq!(GradientState::new(1, 2, 0).steps, 2);
        assert_eq!(GradientState::new(1, 2, 1).steps, 2);
        // geometry: 360x132, swatch row 96, preview inset by 82 and 10
        assert_eq!(g.first_area(), Rect { x: 0, y: 0, w: 72, h: 96 });
        assert_eq!(g.last_area(), Rect { x: 288, y: 0, w: 72, h: 96 });
        assert_eq!(g.preview_area(), Rect { x: 82, y: 10, w: 196, h: 76 });
        let bands = GradientState::new(0xffe5383b, 0xff3a7bd5, 8).preview_bands();
        assert_eq!(bands.len(), 8);
        assert_eq!(bands[0], (Rect { x: 82, y: 10, w: 24, h: 76 }, 0xffe5383b)); // 196/8 truncated per step
        assert_eq!(bands[7].0.x + bands[7].0.w, 82 + 196);
        assert_eq!(bands[7].1, 0xff3a7bd5);
        let (to_last, swap, to_first) = g.button_rects();
        assert_eq!((to_last.x, to_last.y, to_last.w, to_last.h), (0, 104, 56, 28));
        assert_eq!(swap.x, 82 + 98 - 28);
        assert_eq!(to_first.x + to_first.w, 360);
        // label contrast: white, black and red swatches
        assert!(!gradient_label_is_light(0xff000000));
        assert!(gradient_label_is_light(0xffffffff));
        assert!(!gradient_label_is_light(0xffe5383b));
    }

    #[test]
    fn the_sample_pitch_splits_clamps_and_reads_its_fields() {
        // the --snapshot pitch: 7.25 semitones opens as 7 and +25 cents
        assert_eq!(sample_pitch_split(7.25), (7, 25));
        assert_eq!(sample_pitch_split(-1.5), (-2, 50)); // lround goes away from zero
        assert_eq!(sample_pitch_split(0.0), (0, 0));
        assert_eq!(sample_pitch_split(2.0), (2, 0));
        // field reading: commas are points, other junk is dropped, JUCE reads a prefix number
        assert_eq!(sample_pitch_number("1,5"), 1.5);
        assert_eq!(sample_pitch_number(" -12 "), -12.0);
        assert_eq!(sample_pitch_number("abc"), 0.0);
        assert_eq!(sample_pitch_number("--3"), 0.0);
        assert_eq!(sample_pitch_number("12abc"), 12.0);
        assert_eq!(sample_pitch_number("1.2.3"), 1.2);
        assert_eq!(sample_pitch_number(".5"), 0.5);
        assert_eq!(sample_pitch_number("."), 0.0);
        assert_eq!(sample_pitch_number(""), 0.0);
        assert_eq!(sample_pitch_number("+3"), 3.0);
        // clamps: semitones ±24 first, then cents ±100, then the sum ±24
        assert_eq!(sample_pitch("7", "25"), 7.25);
        assert_eq!(sample_pitch("30", "0"), 24.0);
        assert_eq!(sample_pitch("-30", "0"), -24.0);
        assert_eq!(sample_pitch("0", "150"), 1.0);
        assert_eq!(sample_pitch("0", "-150"), -1.0);
        assert_eq!(sample_pitch("24", "100"), 24.0);
        assert_eq!(sample_pitch("23", "150"), 24.0);
        assert_eq!(sample_pitch("-23", "-150"), -24.0);
        // answers: Cancel nothing, Reset 0, OK the typed pitch; keep-length rides along
        assert_eq!(sample_pitch_answer(SAMPLE_PITCH_CANCEL, "7", "25", true), None);
        assert_eq!(sample_pitch_answer(SAMPLE_PITCH_RESET, "7", "25", false), Some((0.0, false)));
        assert_eq!(sample_pitch_answer(SAMPLE_PITCH_OK, "7", "25", true), Some((7.25, true)));
        assert!(sample_pitch_message(true).starts_with("Transposes this audio clip"));
        assert!(sample_pitch_message(false).starts_with("Transposes the sample"));
    }
}

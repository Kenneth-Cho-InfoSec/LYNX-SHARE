//! The Simple top bar's tuner panel: the reference tuning (410–470 Hz in 0.1 Hz steps, dragged, double-click 440.0),
//! the needle geometry on a ±50 cent arc, the keynote / cents texts, the hint, and which device input a track's insert
//! feeds. Port of `src/ui/SimpleTuner.cpp` plus the header-only display rules of `src/core/SimpleTuner.h` (and
//! `LiveInput.h`'s `inputChannelsOf`); the pitch detector, the tap and the dial painting are host glue.

use crate::paths::settings_file;
use lynx_core::song::Song;
use std::path::PathBuf;

pub const DEFAULT_REFERENCE: f64 = 440.0;
pub const MIN_REFERENCE: f64 = 410.0;
pub const MAX_REFERENCE: f64 = 470.0;
pub const REFERENCE_STEP: f64 = 0.1;
/// The needle's green zone (GarageBand: green at 0 cents; ±3 is the ear's limit).
pub const IN_TUNE_CENTS: f64 = 3.0;
pub const MAX_ANGLE: f64 = 1.0472;
pub const PANEL_WIDTH: i32 = 360;
pub const PANEL_HEIGHT: i32 = 268;

pub fn clamp_reference(hz: f64) -> f64 {
    if !hz.is_finite() {
        return DEFAULT_REFERENCE;
    }
    (hz.clamp(MIN_REFERENCE, MAX_REFERENCE) / REFERENCE_STEP).round() * REFERENCE_STEP
}

pub fn reference_text(hz: f64) -> String {
    format!("{:.1} Hz", clamp_reference(hz))
}

pub fn in_tune(cents: f64) -> bool {
    cents.abs() <= IN_TUNE_CENTS
}

/// The keynote: the letter and whether it carries a sharp ("D#" -> ("D", true)).
pub fn keynote(midi_note: i32) -> (&'static str, bool) {
    const LETTERS: [&str; 12] = ["C", "C", "D", "D", "E", "F", "F", "G", "G", "A", "A", "B"];
    const SHARPS: [bool; 12] = [false, true, false, true, false, false, true, false, true, false, true, false];
    let pc = midi_note.rem_euclid(12) as usize;
    (LETTERS[pc], SHARPS[pc])
}

/// FL's octave numbering used by the panel (C4 = 60).
pub fn octave_of(midi_note: i32) -> i32 {
    midi_note.div_euclid(12) - 1
}

/// The Tune Deviation: "+20 cents", "−7 cents" (U+2212), "0 cents" (whole cents, clamped to ±50).
pub fn cents_text(cents: f64) -> String {
    let c = cents.clamp(-50.0, 50.0).round() as i32;
    if c == 0 {
        "0 cents".to_string()
    } else if c > 0 {
        format!("+{c} cents")
    } else {
        format!("\u{2212}{} cents", c.abs())
    }
}

/// The needle's angle in radians from straight up: −50 cents = −maxAngle, +50 = +maxAngle.
pub fn needle_angle(cents: f64) -> f64 {
    cents.clamp(-50.0, 50.0) / 50.0 * MAX_ANGLE
}

/// The device input channels an insert's source uses: {first, count} (count 0 = none or not available).
pub fn input_channels_of(track_input: i32, stereo: bool, device_channels: i32) -> (i32, i32) {
    if track_input < 0 || track_input >= device_channels {
        return (0, 0);
    }
    (track_input, if stereo && track_input + 1 < device_channels { 2 } else { 1 })
}

/// The device input the tuner listens to for a track's insert: the insert's own input, else the device's first
/// (mono); count 0 = the device has no input.
pub fn input_for(song: &Song, insert: i32, device_channels: i32) -> (i32, i32) {
    if device_channels <= 0 {
        return (0, 0);
    }
    if insert > 0 && (insert as usize) < song.mixer.len() {
        let t = &song.mixer[insert as usize];
        let (first, count) = input_channels_of(t.input_channel, t.input_stereo, device_channels);
        if count > 0 {
            return (first, count);
        }
    }
    (0, 1)
}

/// FL's Bass range: a track named (in any shown language) "Bass…" gets it.
pub fn is_bass_track(track_name: &str, bass_word: &str) -> bool {
    let n = track_name.to_lowercase();
    n.contains("bass") || (!bass_word.is_empty() && track_name.to_lowercase().contains(&bass_word.to_lowercase()))
}

/// The hint under the dial.
pub fn hint(valid: bool, cents: f64) -> &'static str {
    if !valid {
        "Play one string or sing one note"
    } else if in_tune(cents) {
        "In tune"
    } else if cents < 0.0 {
        "Flat: tune up"
    } else {
        "Sharp: tune down"
    }
}

/// The tick labels on the dial's scale: −50…+50 every 10 cents, at `needle_angle`.
pub fn scale_ticks() -> Vec<(i32, f64, bool)> {
    (-50..=50).step_by(10).map(|c| (c, needle_angle(c as f64), c == 0)).collect()
}

/// The reference file's text: the saved value with one decimal, as `set_reference` writes it.
pub fn reference_file_text(hz: f64) -> String {
    format!("{:.1}", clamp_reference(hz))
}

pub fn reference_file() -> PathBuf {
    settings_file("simple-tuner.txt")
}

/// The saved reference (410–470, default 440.0 when the file is empty or unreadable).
pub fn load_reference() -> f64 {
    let text = std::fs::read_to_string(reference_file()).unwrap_or_default();
    let t = text.trim();
    if t.is_empty() {
        DEFAULT_REFERENCE
    } else {
        clamp_reference(t.parse::<f64>().unwrap_or(0.0))
    }
}

/// The panel's reading (the detector's output, host-fed).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Reading {
    pub valid: bool,
    pub note: i32,
    pub cents: f64,
    pub hz: f64,
}

impl Reading {
    /// A snapshot panel's fake reading: at `hz` for midi note `midi_note` off by `cents`.
    pub fn for_snapshot(midi_note: i32, cents: f64, hz: f64) -> Self {
        Self {
            valid: midi_note >= 0,
            note: midi_note.max(0),
            cents,
            hz: hz * 2f64.powf((midi_note as f64 + cents / 100.0 - 69.0) / 12.0),
        }
    }
    /// The panel's timer only repaints when the reading really moved (validity, note, or > 0.3 cents).
    pub fn differs(&self, other: &Reading) -> bool {
        self.valid != other.valid || self.note != other.note || (self.cents - other.cents).abs() > 0.3
    }
}

/// Reference drag law: 0.1 Hz per 2 px up (0.01 per px with Shift).
pub fn dragged_reference(start: f64, drag_dy_px: f64, shift: bool) -> f64 {
    let per_pixel = if shift { 0.01 } else { 0.05 };
    clamp_reference(start - per_pixel * drag_dy_px)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::MixerTrack;

    #[test]
    fn reference_clamps_steps_and_texts() {
        // tests/SimpleGb190ke (core SimpleTuner): 410..470 in 0.1 steps, "440.0 Hz"
        assert_eq!(clamp_reference(440.04), 440.0);
        assert_eq!(clamp_reference(440.06), 440.1);
        assert_eq!(clamp_reference(300.0), 410.0);
        assert_eq!(clamp_reference(900.0), 470.0);
        assert_eq!(clamp_reference(f64::NAN), 440.0);
        assert_eq!(clamp_reference(f64::INFINITY), 440.0);
        assert_eq!(reference_text(442.26), "442.3 Hz");
        assert_eq!(reference_file_text(441.0), "441.0");
    }

    #[test]
    fn keynote_sharp_octave_and_cents_text() {
        assert_eq!(keynote(60), ("C", false));
        assert_eq!(keynote(61), ("C", true));
        assert_eq!(keynote(69), ("A", false));
        assert_eq!(keynote(70), ("A", true));
        assert_eq!(keynote(-1), ("B", false));
        assert_eq!(octave_of(60), 4);
        assert_eq!(octave_of(59), 3);
        assert_eq!(cents_text(0.0), "0 cents");
        assert_eq!(cents_text(20.4), "+20 cents");
        assert_eq!(cents_text(-7.2), "\u{2212}7 cents");
        assert_eq!(cents_text(90.0), "+50 cents");
        assert_eq!(cents_text(-0.4), "0 cents");
    }

    #[test]
    fn needle_and_in_tune_zone() {
        assert_eq!(needle_angle(0.0), 0.0);
        assert!((needle_angle(50.0) - MAX_ANGLE).abs() < 1e-12);
        assert!((needle_angle(-50.0) + MAX_ANGLE).abs() < 1e-12);
        assert!((needle_angle(25.0) - MAX_ANGLE / 2.0).abs() < 1e-12);
        assert_eq!(needle_angle(500.0), MAX_ANGLE);
        assert!(in_tune(3.0) && in_tune(-3.0));
        assert!(!in_tune(3.1));
        assert_eq!(scale_ticks().len(), 11);
        assert!(scale_ticks()[5].2);
    }

    #[test]
    fn hint_words() {
        assert_eq!(hint(false, 0.0), "Play one string or sing one note");
        assert_eq!(hint(true, 1.0), "In tune");
        assert_eq!(hint(true, -20.0), "Flat: tune up");
        assert_eq!(hint(true, 20.0), "Sharp: tune down");
    }

    #[test]
    fn input_for_prefers_the_insert_then_the_first_device_input() {
        let mut song = Song::default();
        song.mixer.push(MixerTrack::default());
        let mut armed = MixerTrack::default();
        armed.input_channel = 2;
        armed.input_stereo = true;
        song.mixer.push(armed);
        assert_eq!(input_for(&song, 1, 4), (2, 2));
        assert_eq!(input_for(&song, 1, 3), (2, 1));
        assert_eq!(input_for(&song, 0, 4), (0, 1)); // insert 0 (the master) never counts
        assert_eq!(input_for(&song, -1, 4), (0, 1));
        assert_eq!(input_for(&song, 9, 4), (0, 1));
        assert_eq!(input_for(&song, 1, 0), (0, 0));
        let mut none = MixerTrack::default();
        none.input_channel = -1;
        song.mixer.push(none);
        assert_eq!(input_for(&song, 2, 4), (0, 1));
    }

    #[test]
    fn bass_names_and_reference_drag() {
        assert!(is_bass_track("Bass 2", "Basse"));
        assert!(is_bass_track("Ma basse", "Basse"));
        assert!(!is_bass_track("Lead", "Basse"));
        assert_eq!(dragged_reference(440.0, -20.0, false), 441.0);
        assert_eq!(dragged_reference(440.0, -20.0, true), 440.2);
        assert_eq!(dragged_reference(440.0, 20.0, false), 439.0);
    }

    #[test]
    fn reading_differs_only_when_it_moved() {
        let a = Reading { valid: true, note: 69, cents: 5.0, hz: 442.0 };
        assert!(!a.differs(&Reading { cents: 5.2, ..a }));
        assert!(a.differs(&Reading { cents: 5.4, ..a }));
        assert!(a.differs(&Reading { note: 70, ..a }));
        assert!(a.differs(&Reading { valid: false, ..a }));
        let snap = Reading::for_snapshot(69, 0.0, 440.0);
        assert!(snap.valid);
        assert!((snap.hz - 440.0).abs() < 1e-9);
        assert!(!Reading::for_snapshot(-1, 0.0, 440.0).valid);
    }
}

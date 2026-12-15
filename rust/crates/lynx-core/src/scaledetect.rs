//! FL Studio's Piano roll View › Scale highlighting › Automatic: FL's Krumhansl-Schmuckler key guess.
//! Port of `core/ScaleDetect.h`.

use crate::song::note::Note;

pub const NONE: i32 = -1;
pub const MIN_NOTES: i32 = 3;

const MAJOR_PROFILE: [f64; 12] = [6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88];
const MINOR_PROFILE: [f64; 12] = [6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17];
const MAJOR_MEAN: f64 = 3.4825;
const MINOR_MEAN: f64 = 3.709167;

fn square(v: f64) -> f64 {
    let f = v as f32;
    (f * f) as f64
}

/// The guessed key from a pitch-class histogram: 0..=11 = C..B major, 12..=23 = C..B minor, `NONE` without a guess.
pub fn detect(histogram: &[f64; 12], counted: i32) -> i32 {
    if counted < MIN_NOTES {
        return NONE;
    }
    let mean: f64 = histogram.iter().sum::<f64>() * (1.0 / 12.0);
    let mut r = [0.0f64; 24];
    for root in 0..12 {
        let (mut sum_major, mut sum_minor, mut hist_sq, mut major_sq, mut minor_sq) = (0.0, 0.0, 0.0, 0.0, 0.0);
        for i in 0..12 {
            let h = histogram[(root + i) % 12] - mean;
            hist_sq += square(h);
            sum_major += (MAJOR_PROFILE[i] - MAJOR_MEAN) * h;
            major_sq += square(MAJOR_PROFILE[i] - MAJOR_MEAN);
            sum_minor += (MINOR_PROFILE[i] - MINOR_MEAN) * h;
            minor_sq += square(MINOR_PROFILE[i] - MINOR_MEAN);
        }
        let d_major = (major_sq * hist_sq).sqrt();
        let d_minor = (minor_sq * hist_sq).sqrt();
        r[root] = if d_major > 0.0 { sum_major / d_major } else { 0.0 };
        r[root + 12] = if d_minor > 0.0 { sum_minor / d_minor } else { 0.0 };
    }
    let mut best = 0usize;
    for k in 1..24 {
        if r[k] > r[best] {
            best = k;
        }
    }
    best as i32
}

/// The notes FL counts: the edited channel's (`edits`), only the selected ones when any of those is selected.
pub fn detect_notes<E: Fn(&Note) -> bool, S: Fn(usize) -> bool>(notes: &[Note], edits: E, selected: S) -> i32 {
    let any_selected = notes.iter().enumerate().any(|(i, n)| edits(n) && selected(i));
    let mut histogram = [0.0f64; 12];
    let mut counted = 0i32;
    for (i, n) in notes.iter().enumerate() {
        if !edits(n) || (any_selected && !selected(i)) {
            continue;
        }
        histogram[n.key.rem_euclid(12) as usize] += 0.25;
        counted += 1;
    }
    detect(&histogram, counted)
}

pub fn root_of(key: i32) -> i32 {
    if key < 0 { -1 } else { key % 12 }
}

pub fn is_minor(key: i32) -> bool {
    key >= 12
}

/// Whether MIDI `note` is in the guessed key's highlighted scale (always false without a guess).
pub fn in_scale(key: i32, note: i32) -> bool {
    if !(0..=23).contains(&key) {
        return false;
    }
    const MAJOR: [bool; 12] = [true, false, true, false, true, true, false, true, false, true, false, true];
    const MINOR: [bool; 12] = [true, false, true, true, false, true, false, true, true, false, false, true];
    let degree = (note - key % 12).rem_euclid(12) as usize;
    if is_minor(key) { MINOR[degree] } else { MAJOR[degree] }
}

/// "A Minor": FL's caption for the guess (English, sharps).
pub fn name(key: i32) -> String {
    if !(0..=23).contains(&key) {
        return String::new();
    }
    const ROOTS: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    format!("{} {}", ROOTS[(key % 12) as usize], if is_minor(key) { "Minor" } else { "Major" })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notes_of(keys: &[i32], channel: i32) -> Vec<Note> {
        keys.iter()
            .enumerate()
            .map(|(i, &k)| Note { key: k, channel, start: (i as i64) * 24, ..Default::default() })
            .collect()
    }

    // pr190jv_auto_scale_fl_profiles_and_threshold
    #[test]
    fn fl_profiles_and_threshold() {
        let any = |_: &Note| true;
        let none_sel = |_: usize| false;
        assert_eq!(detect_notes(&notes_of(&[60, 64], 0), any, none_sel), NONE);
        assert!(notes_of(&[], 0).is_empty());
        assert_eq!(detect_notes(&notes_of(&[], 0), any, none_sel), NONE);
        assert_eq!(detect_notes(&notes_of(&[60, 62, 64, 65, 67, 69, 71], 0), any, none_sel), 0);
        assert_eq!(detect_notes(&notes_of(&[60, 64, 67], 0), any, none_sel), 0);
        assert_eq!(detect_notes(&notes_of(&[57, 60, 64], 0), any, none_sel), 21);
        assert_eq!(detect_notes(&notes_of(&[57, 57, 57, 60, 64, 64, 59, 62, 68], 0), any, none_sel), 21);
        assert_eq!(detect_notes(&notes_of(&[62, 66, 69, 62, 64, 66, 67, 69, 71, 73], 0), any, none_sel), 2);
        assert_eq!(detect_notes(&notes_of(&[66, 66, 69, 73, 66, 69, 73, 65, 68], 0), any, none_sel), 18);
        assert_eq!(
            detect_notes(&notes_of(&[60, 61, 62, 63, 64, 65, 66, 67, 68, 69, 70, 71], 0), any, none_sel),
            0
        );
        assert_eq!(detect_notes(&notes_of(&[45, 72, 88], 0), any, none_sel), 21);
    }

    // pr190jv_auto_scale_counts_the_edited_channel_and_the_selection
    #[test]
    fn counts_the_edited_channel_and_the_selection() {
        let mut notes = notes_of(&[57, 60, 64], 0);
        notes.extend(notes_of(&[62, 66, 69, 62, 66, 69], 1));
        let no_sel = |_: usize| false;
        assert_eq!(detect_notes(&notes, |n: &Note| n.channel == 0, no_sel), 21);
        assert_eq!(detect_notes(&notes, |n: &Note| n.channel == 1, no_sel), 2);
        assert_eq!(detect_notes(&notes, |n: &Note| n.channel == 1, |i| (3..6).contains(&i)), 2);
        assert_eq!(detect_notes(&notes, |n: &Note| n.channel == 0, |i| i == 4), 21);
        assert_eq!(detect_notes(&notes, |n: &Note| n.channel == 0, |i| i < 2), NONE);
    }

    // pr190jv_auto_scale_highlighted_rows_are_fl_sets
    #[test]
    fn highlighted_rows_are_fl_sets() {
        let major = [0, 2, 4, 5, 7, 9, 11];
        let minor = [0, 2, 3, 5, 7, 8, 11];
        for root in 0..12 {
            for degree in 0..12 {
                assert_eq!(in_scale(root, 60 + root + degree), major.contains(&degree), "major root {root} degree {degree}");
                assert_eq!(in_scale(12 + root, 48 + root + degree), minor.contains(&degree), "minor root {root} degree {degree}");
            }
        }
        assert!(in_scale(21, 68));
        assert!(!in_scale(21, 67));
        for key in 0..128 {
            assert!(!in_scale(NONE, key));
        }
        assert_eq!(name(21), "A Minor");
        assert_eq!(name(6), "F# Major");
        assert_eq!(name(-1), "");
        assert_eq!(root_of(-1), -1);
        assert_eq!(root_of(21), 9);
        assert!(is_minor(21) && !is_minor(6));
    }
}

//! FL Studio's Piano roll View › Scale highlighting › Automatic (Krumhansl-Schmuckler key
//! finding). Port of `src/core/ScaleDetect.h`.

use lynx_core::song::Note;

/// Fewer than 3 notes counted: no key guess.
pub const NONE: i32 = -1;
pub const MIN_NOTES: usize = 3;

const MAJOR_PROFILE: [f64; 12] = [
    6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88,
];
const MINOR_PROFILE: [f64; 12] = [
    6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17,
];
const MAJOR_MEAN: f64 = 3.4825;
const MINOR_MEAN: f64 = 3.709167;

#[inline]
fn square_f32(v: f64) -> f64 {
    let f = v as f32;
    (f * f) as f64
}

/// The guessed key from a 12-bin pitch-class histogram: `0..=11` = C..B major, `12..=23` = C..B
/// minor, or [`NONE`] when `counted < MIN_NOTES`.
pub fn detect_histogram(histogram: &[f64; 12], counted: usize) -> i32 {
    if counted < MIN_NOTES {
        return NONE;
    }

    let mean = histogram.iter().sum::<f64>() * (1.0 / 12.0);
    let mut r = [0.0_f64; 24];

    for root in 0..12 {
        let mut sum_major = 0.0;
        let mut sum_minor = 0.0;
        let mut hist_sq = 0.0;
        let mut major_sq = 0.0;
        let mut minor_sq = 0.0;
        for i in 0..12 {
            let h = histogram[(root + i) % 12] - mean;
            hist_sq += square_f32(h);
            sum_major += (MAJOR_PROFILE[i] - MAJOR_MEAN) * h;
            major_sq += square_f32(MAJOR_PROFILE[i] - MAJOR_MEAN);
            sum_minor += (MINOR_PROFILE[i] - MINOR_MEAN) * h;
            minor_sq += square_f32(MINOR_PROFILE[i] - MINOR_MEAN);
        }
        let d_major = (major_sq * hist_sq).sqrt();
        let d_minor = (minor_sq * hist_sq).sqrt();
        r[root] = if d_major > 0.0 { sum_major / d_major } else { 0.0 };
        r[root + 12] = if d_minor > 0.0 { sum_minor / d_minor } else { 0.0 };
    }

    let mut best = 0;
    for k in 1..24 {
        if r[k] > r[best] {
            best = k;
        }
    }
    best as i32
}

/// Counts the edited channel's notes (or only the selected ones among them when any is selected)
/// and returns the guessed key (`0..=23` or [`NONE`]).
pub fn detect<E, S>(notes: &[Note], mut edits: E, mut selected: S) -> i32
where
    E: FnMut(&Note) -> bool,
    S: FnMut(usize) -> bool,
{
    let any_selected = notes
        .iter()
        .enumerate()
        .any(|(i, n)| edits(n) && selected(i));

    let mut histogram = [0.0_f64; 12];
    let mut counted = 0usize;
    for (i, n) in notes.iter().enumerate() {
        if !edits(n) || (any_selected && !selected(i)) {
            continue;
        }
        histogram[n.key.rem_euclid(12) as usize] += 0.25;
        counted += 1;
    }
    detect_histogram(&histogram, counted)
}

#[inline]
pub fn root_of(key: i32) -> i32 {
    if key < 0 { -1 } else { key % 12 }
}

#[inline]
pub fn is_minor(key: i32) -> bool {
    key >= 12
}

/// Whether MIDI `note` is in the guessed key's highlighted scale (always `false` without a guess).
/// FL's Automatic minor is the harmonic minor (`0 2 3 5 7 8 11`).
pub fn in_scale(key: i32, note: i32) -> bool {
    if !(0..=23).contains(&key) {
        return false;
    }
    const MAJOR: [bool; 12] = [
        true, false, true, false, true, true, false, true, false, true, false, true,
    ];
    const MINOR: [bool; 12] = [
        true, false, true, true, false, true, false, true, true, false, false, true,
    ];
    let degree = (note - (key % 12)).rem_euclid(12) as usize;
    if is_minor(key) {
        MINOR[degree]
    } else {
        MAJOR[degree]
    }
}

/// Caption for the guessed key (e.g. `"A Minor"`, `"F# Major"`), or empty when none.
pub fn name(key: i32) -> String {
    if !(0..=23).contains(&key) {
        return String::new();
    }
    const ROOTS: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    format!(
        "{} {}",
        ROOTS[(key % 12) as usize],
        if is_minor(key) { "Minor" } else { "Major" }
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notes_of(keys: &[i32], channel: i32) -> Vec<Note> {
        keys.iter()
            .enumerate()
            .map(|(i, &key)| {
                let mut n = Note::default();
                n.key = key;
                n.channel = channel;
                n.start = i as i64 * 24;
                n
            })
            .collect()
    }

    // tests/Pr190jvTests.inc: pr190jv_auto_scale_fl_profiles_and_threshold
    #[test]
    fn fl_profiles_and_threshold() {
        let any_note = |_: &Note| true;
        let no_sel = |_: usize| false;

        assert_eq!(detect(&notes_of(&[60, 64], 0), any_note, no_sel), NONE);
        assert_eq!(detect(&notes_of(&[], 0), any_note, no_sel), NONE);

        // C major scale and triad -> C major (0)
        assert_eq!(
            detect(&notes_of(&[60, 62, 64, 65, 67, 69, 71], 0), any_note, no_sel),
            0
        );
        assert_eq!(detect(&notes_of(&[60, 64, 67], 0), any_note, no_sel), 0);

        // A minor triad and line with G# -> A minor (12 + 9 = 21)
        assert_eq!(detect(&notes_of(&[57, 60, 64], 0), any_note, no_sel), 21);
        assert_eq!(
            detect(
                &notes_of(&[57, 57, 57, 60, 64, 64, 59, 62, 68], 0),
                any_note,
                no_sel
            ),
            21
        );

        // D major (2), F# minor (12 + 6 = 18)
        assert_eq!(
            detect(
                &notes_of(&[62, 66, 69, 62, 64, 66, 67, 69, 71, 73], 0),
                any_note,
                no_sel
            ),
            2
        );
        assert_eq!(
            detect(
                &notes_of(&[66, 66, 69, 73, 66, 69, 73, 65, 68], 0),
                any_note,
                no_sel
            ),
            18
        );

        // Every pitch class once -> tie keeps C major (0)
        assert_eq!(
            detect(
                &notes_of(&[60, 61, 62, 63, 64, 65, 66, 67, 68, 69, 70, 71], 0),
                any_note,
                no_sel
            ),
            0
        );

        // Only pitch class counts across octaves
        assert_eq!(detect(&notes_of(&[45, 72, 88], 0), any_note, no_sel), 21);
    }

    // tests/Pr190jvTests.inc: pr190jv_auto_scale_counts_the_edited_channel_and_the_selection
    #[test]
    fn counts_edited_channel_and_selection() {
        let mut notes = notes_of(&[57, 60, 64], 0);
        notes.extend(notes_of(&[62, 66, 69, 62, 66, 69], 1));

        let ch0 = |n: &Note| n.channel == 0;
        let ch1 = |n: &Note| n.channel == 1;
        let no_sel = |_: usize| false;

        assert_eq!(detect(&notes, ch0, no_sel), 21);
        assert_eq!(detect(&notes, ch1, no_sel), 2);

        // Selected on channel 1
        assert_eq!(detect(&notes, ch1, |i| (3..6).contains(&i)), 2);
        // Selection on another channel does not narrow channel 0
        assert_eq!(detect(&notes, ch0, |i| i == 4), 21);
        // Two selected notes on channel 0 -> fewer than 3 -> NONE
        assert_eq!(detect(&notes, ch0, |i| i < 2), NONE);
    }

    // tests/Pr190jvTests.inc: pr190jv_auto_scale_highlighted_rows_are_fl_sets
    #[test]
    fn highlighted_rows_are_fl_sets() {
        let major = [0, 2, 4, 5, 7, 9, 11];
        let minor = [0, 2, 3, 5, 7, 8, 11];
        for root in 0..12 {
            for degree in 0..12 {
                assert_eq!(in_scale(root, 60 + root + degree), major.contains(&degree));
                assert_eq!(
                    in_scale(12 + root, 48 + root + degree),
                    minor.contains(&degree)
                );
            }
        }
        assert!(in_scale(21, 68)); // A minor: G# in (harmonic)
        assert!(!in_scale(21, 67)); // G out
        for key in 0..128 {
            assert!(!in_scale(NONE, key));
        }
        assert_eq!(name(21), "A Minor");
        assert_eq!(name(6), "F# Major");
        assert!(name(-1).is_empty());
    }
}

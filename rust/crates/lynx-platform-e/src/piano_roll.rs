//! The pure helpers of `src/ui/PianoRollComponent.cpp`: FL-style key names, black keys, the chord
//! picker's interval table, the chord name of a detected set of keys and the file-extension checks.
//! The component, its painting and the engine-facing edits stay in the host.

use lynx_core::{notenames, pianokeys};

use crate::chord_readout;

/// FL-style name of a key (key 60 = C5), in the user's note-name setting.
pub fn key_name(key: i32) -> String {
    notenames::key_name(key)
}

/// Whether a key is a black one.
pub fn is_black_key(key: i32) -> bool {
    pianokeys::is_black(key)
}

/// The chord picker's entries: English name (the UI translates it) and semitone intervals.
pub const CHORD_INTERVALS: &[(&str, &[i32])] = &[
    ("Note", &[0]),
    ("Major", &[0, 4, 7]),
    ("Minor", &[0, 3, 7]),
    ("Dim", &[0, 3, 6]),
    ("Aug", &[0, 4, 8]),
    ("Sus2", &[0, 2, 7]),
    ("Sus4", &[0, 5, 7]),
    ("7", &[0, 4, 7, 10]),
    ("Maj7", &[0, 4, 7, 11]),
    ("m7", &[0, 3, 7, 10]),
    ("m9", &[0, 3, 7, 10, 14]),
    ("Octave", &[0, 12]),
];

pub fn chord_intervals(name: &str) -> Option<&'static [i32]> {
    CHORD_INTERVALS.iter().find(|(n, _)| *n == name).map(|(_, i)| *i)
}

/// FL's name for a detected set of keys, in the user's note names (`chordName`): the chord panel's
/// `nameKeys` with ♯ / ♭. Empty when there are fewer than two or more than ten keys.
pub fn chord_name(keys: &[i32]) -> String {
    if !(chord_readout::MIN_KEYS..=chord_readout::MAX_KEYS).contains(&keys.len()) {
        return String::new();
    }
    let notes: [String; 12] = std::array::from_fn(|pc| {
        let name = notenames::pitch_name_current(pc as i32);
        if let Some(stem) = name.strip_suffix('#') {
            format!("{stem}♯")
        } else if name.len() > 1 && name.ends_with('b') {
            format!("{}♭", &name[..name.len() - 1])
        } else {
            name
        }
    });
    let options = chord_readout::NameOptions { notes: Some(notes), ..Default::default() };
    chord_readout::name_keys(keys, &options).text
}

/// JUCE's `File::hasFileExtension` for a file name: one of the `;`-separated extensions, case kept
/// out of the comparison.
pub fn has_file_extension(name: &str, extensions: &str) -> bool {
    let Some((_, ext)) = name.rsplit_once('.') else {
        return false;
    };
    extensions.split(';').any(|e| e.eq_ignore_ascii_case(ext))
}

pub fn is_score_file(name: &str) -> bool {
    has_file_extension(name, "fsc")
}

pub fn is_midi_file(name: &str) -> bool {
    has_file_extension(name, "mid;midi")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_and_names() {
        for key in [1, 3, 6, 8, 10, 13, 61] {
            assert!(is_black_key(key));
        }
        for key in [0, 2, 4, 5, 7, 9, 11, 60] {
            assert!(!is_black_key(key));
        }
        assert_eq!(key_name(60), "C5"); // FL's octaves (`tests/Rea165fTests.inc`)
        assert_eq!(key_name(60), notenames::key_name(60));
    }

    #[test]
    fn chord_table() {
        assert_eq!(CHORD_INTERVALS.len(), 12);
        // `PianoRollComponent.cpp`'s `chords()` table, in order
        let want: [(&str, &[i32]); 12] = [
            ("Note", &[0]),
            ("Major", &[0, 4, 7]),
            ("Minor", &[0, 3, 7]),
            ("Dim", &[0, 3, 6]),
            ("Aug", &[0, 4, 8]),
            ("Sus2", &[0, 2, 7]),
            ("Sus4", &[0, 5, 7]),
            ("7", &[0, 4, 7, 10]),
            ("Maj7", &[0, 4, 7, 11]),
            ("m7", &[0, 3, 7, 10]),
            ("m9", &[0, 3, 7, 10, 14]),
            ("Octave", &[0, 12]),
        ];
        for (name, intervals) in want {
            assert_eq!(chord_intervals(name), Some(intervals), "{name}");
        }
        assert_eq!(chord_intervals("nope"), None);
    }

    #[test]
    fn chord_name_of_keys() {
        // C++ `PianoRollComponent.cpp` `chordName` over `chordread::nameKeys`
        // `tests/Logger181bTests.inc`: chord181b_names
        assert_eq!(chord_name(&[60, 64]), "M 3rd");
        assert_eq!(chord_name(&[60, 67]), "5th");
        assert_eq!(chord_name(&[60, 72]), "Octave");
        assert_eq!(chord_name(&[60, 84]), "Octave +");
        assert_eq!(chord_name(&[64, 60]), "M 3rd");
        assert_eq!(chord_name(&[60, 64, 67]), "C");
        assert_eq!(chord_name(&[69, 72, 76]), "Am");
        assert_eq!(chord_name(&[69, 72, 76, 79]), "Am 7");
        assert_eq!(chord_name(&[67, 71, 74, 77]), "G 7");
        assert_eq!(chord_name(&[60, 64, 67, 71]), "C ∆");
        assert_eq!(chord_name(&[61, 65, 68]), "C♯");
        assert_eq!(chord_name(&[48, 64, 67, 72]), "C"); // the bass is the root
        assert_eq!(chord_name(&[40, 60, 67, 72]), "C/E"); // a bass far below
        assert_eq!(chord_name(&[60, 65, 67]), "Csus4");
        assert_eq!(chord_name(&[60, 62, 67]), "Gsus4"); // (the same notes as Csus2: sus4 is likelier)
        assert_eq!(chord_name(&[60, 63, 67]), "Cm");
        assert_eq!(chord_name(&[60, 63]), "m 3rd");
        assert_eq!(chord_name(&[60]), "");
        assert_eq!(chord_name(&[]), "");
        assert_eq!(
            chord_name(&[60, 61, 62, 63, 64, 65, 66, 67, 68, 69, 70, 71]),
            ""
        );
    }

    #[test]
    fn file_extensions() {        assert!(is_score_file("a.fsc"));
        assert!(is_score_file("a.FSC"));
        assert!(!is_score_file("a.mid"));
        assert!(is_midi_file("a.mid"));
        assert!(is_midi_file("a.MIDI"));
        assert!(!is_midi_file("a.fsc"));
        assert!(!is_midi_file("noext"));
        assert!(!has_file_extension("a.tar.gz", "mid"));
        assert!(has_file_extension("a.tar.gz", "gz"));
    }
}

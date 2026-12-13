//! Ableton Live 12's scale list, for the .als round trip of the project key. Port of the data
//! part of `core/LiveScales.h` (`Scale`, `scales`, `indexOfName`).
//!
//! A Live 12 set stores the scale as an index into the list its Scale choosers show:
//! `LiveSet/ScaleInformation { Root 0 = C … 11, Name = index }` + `LiveSet/InKey` (Scale Mode on),
//! and the same pair per clip. The index is the chooser's order (… Super Locrian 20, 8-Tone
//! Spanish 21, Bhairav 22, Hungarian Minor 23 …).
//!
//! `keyFor` / `indexFor` map between Live's index and the project key. The key and FL's
//! reference scale table are vendored here/in `note_tools` (verbatim from
//! `lynx-engine-h`'s `project_key`, which keeps the Song store: `get`/`set`/retuning);
//! the .als XML snippet pair is in [`crate::als_scale`]. See PORTING.md.

use crate::note_tools;

/// The project key: a root (0 = C … 11 = B) and an index into FL's reference scales
/// (vendored copy of `projectkey::Key`'s shape; the Song store stays in `lynx-engine-h`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Key {
    pub root: i32,
    pub fl_scale: i32,
}

pub fn valid_fl_scale(fl_scale: i32) -> bool {
    (0..crate::note_tools::FL_REFERENCE_SCALES.len() as i32).contains(&fl_scale)
}

/// The scale's degrees above the root (FL's table), empty for an unknown FL index.
pub fn intervals(key: &Key) -> &'static [i32] {
    if valid_fl_scale(key.fl_scale) {
        crate::note_tools::FL_REFERENCE_SCALES[key.fl_scale as usize].1
    } else {
        &[]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scale {
    pub name: &'static str,
    pub intervals: &'static [i32],
}

pub const SCALES: [Scale; 35] = [
    Scale { name: "Major", intervals: &[0, 2, 4, 5, 7, 9, 11] },
    Scale { name: "Minor", intervals: &[0, 2, 3, 5, 7, 8, 10] },
    Scale { name: "Dorian", intervals: &[0, 2, 3, 5, 7, 9, 10] },
    Scale { name: "Mixolydian", intervals: &[0, 2, 4, 5, 7, 9, 10] },
    Scale { name: "Lydian", intervals: &[0, 2, 4, 6, 7, 9, 11] },
    Scale { name: "Phrygian", intervals: &[0, 1, 3, 5, 7, 8, 10] },
    Scale { name: "Locrian", intervals: &[0, 1, 3, 5, 6, 8, 10] },
    Scale { name: "Whole Tone", intervals: &[0, 2, 4, 6, 8, 10] },
    Scale { name: "Half-whole Dim.", intervals: &[0, 1, 3, 4, 6, 7, 9, 10] },
    Scale { name: "Whole-half Dim.", intervals: &[0, 2, 3, 5, 6, 8, 9, 11] },
    Scale { name: "Minor Blues", intervals: &[0, 3, 5, 6, 7, 10] },
    Scale { name: "Minor Pentatonic", intervals: &[0, 3, 5, 7, 10] },
    Scale { name: "Major Pentatonic", intervals: &[0, 2, 4, 7, 9] },
    Scale { name: "Harmonic Minor", intervals: &[0, 2, 3, 5, 7, 8, 11] },
    Scale { name: "Harmonic Major", intervals: &[0, 2, 4, 5, 7, 8, 11] },
    Scale { name: "Dorian #4", intervals: &[0, 2, 3, 6, 7, 9, 10] },
    Scale { name: "Phrygian Dominant", intervals: &[0, 1, 4, 5, 7, 8, 10] },
    Scale { name: "Melodic Minor", intervals: &[0, 2, 3, 5, 7, 9, 11] },
    Scale { name: "Lydian Augmented", intervals: &[0, 2, 4, 6, 8, 9, 11] },
    Scale { name: "Lydian Dominant", intervals: &[0, 2, 4, 6, 7, 9, 10] },
    Scale { name: "Super Locrian", intervals: &[0, 1, 3, 4, 6, 8, 10] },
    Scale { name: "8-Tone Spanish", intervals: &[0, 1, 3, 4, 5, 6, 8, 10] },
    Scale { name: "Bhairav", intervals: &[0, 1, 4, 5, 7, 8, 11] },
    Scale { name: "Hungarian Minor", intervals: &[0, 2, 3, 6, 7, 8, 11] },
    Scale { name: "Hirajoshi", intervals: &[0, 2, 3, 7, 8] },
    Scale { name: "In-Sen", intervals: &[0, 1, 5, 7, 10] },
    Scale { name: "Iwato", intervals: &[0, 1, 5, 6, 10] },
    Scale { name: "Kumoi", intervals: &[0, 2, 3, 7, 9] },
    Scale { name: "Pelog Selisir", intervals: &[0, 1, 3, 7, 8] },
    Scale { name: "Pelog Tembung", intervals: &[0, 1, 5, 7, 8] },
    Scale { name: "Messiaen 3", intervals: &[0, 2, 3, 4, 6, 7, 8, 10, 11] },
    Scale { name: "Messiaen 4", intervals: &[0, 1, 2, 5, 6, 7, 8, 11] },
    Scale { name: "Messiaen 5", intervals: &[0, 1, 5, 6, 7, 11] },
    Scale { name: "Messiaen 6", intervals: &[0, 2, 4, 5, 6, 8, 10, 11] },
    Scale { name: "Messiaen 7", intervals: &[0, 1, 2, 3, 5, 6, 7, 8, 9, 11] },
];

pub fn scales() -> &'static [Scale] {
    &SCALES
}

// The project key with the same degrees as Live's scale `index` (FL's reference list holds the key: the first FL
// scale with exactly these degrees); None when Live's index is unknown or FL's list has no such scale.
pub fn key_for(root: i32, index: i32) -> Option<Key> {
    if index < 0 || index as usize >= SCALES.len() {
        return None;
    }
    let degrees = SCALES[index as usize].intervals;
    let fl = note_tools::fl_reference_scales();
    fl.iter().position(|s| s.1 == degrees).map(|i| Key {
        root: ((root % 12) + 12) % 12,
        fl_scale: i as i32,
    })
}

// Live's scale index for a project key (the same degrees); -1 when Live has no such scale.
pub fn index_for(key: &Key) -> i32 {
    let degrees = intervals(key);
    if degrees.is_empty() {
        return -1;
    }
    SCALES.iter().position(|s| s.intervals == degrees).map(|i| i as i32).unwrap_or(-1)
}

// Live's index of a scale name (Live 11 sets store the name); -1 = not one of Live's.
pub fn index_of_name(name: &str) -> i32 {
    for (i, s) in SCALES.iter().enumerate() {
        if name == s.name {
            return i as i32;
        }
    }
    -1
}

#[cfg(test)]
mod tests {
    use super::*;

    // From MidiTools190oTests.inc (the list part of the .als test).
    #[test]
    fn the_live_scale_list_is_well_formed() {
        let list = scales();
        assert_eq!(list.len(), 35);
        assert_eq!(list[20].name, "Super Locrian");
        assert_eq!(list[21].name, "8-Tone Spanish");
        assert_eq!(list[22].name, "Bhairav");
        assert_eq!(list[23].name, "Hungarian Minor");
        assert_eq!(list[34].name, "Messiaen 7");
        assert_eq!(index_of_name("Minor"), 1);
        assert_eq!(index_of_name("nope"), -1);
        for s in list {
            // every scale starts on its root, rises, stays inside the octave
            assert_eq!(s.intervals.first(), Some(&0));
            assert!(s.intervals.windows(2).all(|w| w[0] < w[1]));
            assert!(*s.intervals.last().unwrap() < 12);
        }
    }
}

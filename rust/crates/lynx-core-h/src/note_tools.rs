//! The parts of the Piano Roll note tools that the MIDI Transformations need. Port of the
//! scale helpers of `core/NoteTools.{h,cpp}` (`scales`, `inScale`, `stepOnScale`).
//! `MidiTools.cpp` calls only `stepOnScale` from NoteTools, so the rest (levels, strum,
//! arpeggiate, flip, randomise, limit, selection helpers) is not ported here; the part of it
//! the Piano Roll uses lives in `lynx-ui-c/src/note_tools.rs`. FL's reference scale table
//! (`flReferenceScales`) is in `lynx-engine-h/src/project_key.rs`.

pub const SCALES: [(&str, &[i32]); 9] = [
    ("No scale", &[]),
    ("Major", &[0, 2, 4, 5, 7, 9, 11]),
    ("Natural minor", &[0, 2, 3, 5, 7, 8, 10]),
    ("Harmonic minor", &[0, 2, 3, 5, 7, 8, 11]),
    ("Major pentatonic", &[0, 2, 4, 7, 9]),
    ("Minor pentatonic", &[0, 3, 5, 7, 10]),
    ("Blues", &[0, 3, 5, 6, 7, 10]),
    ("Dorian", &[0, 2, 3, 5, 7, 9, 10]),
    ("Phrygian", &[0, 1, 3, 5, 7, 8, 10]),
];

pub fn scale_intervals(scale: i32) -> &'static [i32] {
    if scale <= 0 || scale as usize >= SCALES.len() { &[] } else { SCALES[scale as usize].1 }
}

pub fn in_scale(key: i32, root: i32, scale: i32) -> bool {
    if scale <= 0 || scale as usize >= SCALES.len() {
        return true;
    }
    let degree = ((key - root) % 12 + 12) % 12;
    scale_intervals(scale).contains(&degree)
}

pub fn snap_to_scale(key: i32, root: i32, scale: i32) -> i32 {
    let key = key.clamp(0, 127);
    if scale <= 0 || scale as usize >= SCALES.len() {
        return key;
    }
    for d in 0..12 {
        if key - d >= 0 && in_scale(key - d, root, scale) {
            return key - d;
        }
        if key + d <= 127 && in_scale(key + d, root, scale) {
            return key + d;
        }
    }
    key
}

/// FL Studio's reference scales, in its menu order (what .flp 0xF3 holds): name and degrees above the root.
/// Vendored verbatim from `lynx-engine-h/src/project_key.rs` (`fl_reference_scales`, itself from
/// `core/NoteTools.cpp`) so this crate needs no engine dependency; `live_scales` maps Live's indices onto it.
pub const FL_REFERENCE_SCALES: [(&str, &[i32]); 37] = [
    ("Major (Ionian)", &[0, 2, 4, 5, 7, 9, 11]),
    ("Major Bebop", &[0, 2, 4, 5, 7, 8, 9, 11]),
    ("Major Bulgarian", &[0, 2, 5, 6, 8, 9, 11]),
    ("Major Hexatonic", &[0, 2, 4, 5, 7, 9]),
    ("Major Pentatonic", &[0, 2, 4, 7, 9]),
    ("Major Persian", &[0, 1, 4, 5, 6, 8, 11]),
    ("Major Polymode", &[0, 2, 3, 5, 6, 8, 10, 11]),
    ("Minor Harmonic", &[0, 2, 3, 5, 7, 8, 11]),
    ("Minor Hungarian", &[0, 2, 3, 6, 7, 8, 11]),
    ("Minor Melodic", &[0, 2, 3, 5, 7, 9, 11]),
    ("Minor Natural (Aeolian)", &[0, 2, 3, 5, 7, 8, 10]),
    ("Minor Neapolitan", &[0, 1, 3, 5, 7, 8, 11]),
    ("Minor Pentatonic", &[0, 3, 5, 7, 10]),
    ("Minor Polymode", &[0, 1, 2, 4, 5, 7, 8, 10]),
    ("Minor Romanian", &[0, 2, 3, 6, 7, 9, 10]),
    ("Other Arabic", &[0, 1, 4, 5, 7, 8, 11]),
    ("Other Bebop Dominant", &[0, 2, 4, 5, 7, 9, 10, 11]),
    ("Other Blues Nonatonic", &[0, 2, 3, 4, 5, 6, 7, 9, 10]),
    ("Other Blues", &[0, 3, 5, 6, 7, 10]),
    ("Other Diminished", &[0, 2, 3, 5, 6, 8, 9, 11]),
    ("Other Dorian", &[0, 2, 3, 5, 7, 9, 10]),
    ("Other Eastern", &[0, 2, 3, 5, 7, 8, 10, 11]),
    ("Other Egyptian", &[0, 2, 5, 7, 10]),
    ("Other Enigmatic", &[0, 1, 4, 6, 8, 10, 11]),
    ("Other Hirajoshi", &[0, 2, 3, 7, 8]),
    ("Other Iwato", &[0, 1, 5, 6, 10]),
    ("Other Japanese Insen", &[0, 1, 5, 7, 10]),
    ("Other Locrian Super", &[0, 1, 3, 4, 6, 8, 10]),
    ("Other Locrian", &[0, 1, 3, 5, 6, 8, 10]),
    ("Other Lydian", &[0, 2, 4, 6, 7, 9, 11]),
    ("Other Mixolydian", &[0, 2, 4, 5, 7, 9, 10]),
    ("Other Neapolitan", &[0, 1, 3, 5, 7, 9, 11]),
    ("Other Phrygian Dominant", &[0, 1, 4, 5, 7, 8, 10]),
    ("Other Phrygian", &[0, 1, 3, 5, 7, 8, 10]),
    ("Other Piongio", &[0, 2, 5, 7, 9, 10]),
    ("Other Prometheus", &[0, 2, 4, 6, 9, 10]),
    ("Other Whole Tone", &[0, 2, 4, 6, 8, 10]),
];

pub fn fl_reference_scales() -> &'static [(&'static str, &'static [i32])] {
    &FL_REFERENCE_SCALES
}

pub fn step_on_scale(key: i32, direction: i32, root: i32, scale: i32) -> i32 {
    if direction == 0 {
        return key;
    }
    let step = if direction > 0 { 1 } else { -1 };
    let mut k = key + step;
    while (0..=127).contains(&k) {
        if scale <= 0 || in_scale(k, root, scale) {
            return k;
        }
        k += step;
    }
    key
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scales_step_and_snap() {
        // C major: C D E F G A B
        assert!(in_scale(60, 0, 1) && !in_scale(61, 0, 1) && in_scale(62, 0, 1));
        assert_eq!(step_on_scale(60, 1, 0, 1), 62);
        assert_eq!(step_on_scale(62, -1, 0, 1), 60);
        assert_eq!(step_on_scale(61, 1, 0, 1), 62);
        assert_eq!(step_on_scale(61, -1, 0, 1), 60);
        assert_eq!(snap_to_scale(61, 0, 1), 60);
        // no scale: unchanged
        assert_eq!(step_on_scale(61, 1, 0, 0), 62);
        assert_eq!(snap_to_scale(61, 0, 0), 61);
        // stays in 0..127
        assert_eq!(step_on_scale(127, 1, 0, 1), 127);
    }
}

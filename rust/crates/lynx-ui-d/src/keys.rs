//! The Piano roll's scales and key rows. Port of `src/core/NoteTools.{h,cpp}`'s scale helpers
//! (`scales`, `inScale`, `snapToScale`, `stepOnScale`, `KeyRows`), the part the editor's rows,
//! scale snap and folded view use. No JUCE.

/// A scale of the editor's list: `[0]` is "no scale".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScaleInfo {
    pub name: &'static str,
    pub intervals: &'static [i32],
}

/// The editor's scale list (NoteTools.cpp `scales()`): FL's short list, not the 37 reference scales.
pub const SCALES: &[ScaleInfo] = &[
    ScaleInfo { name: "No scale", intervals: &[] },
    ScaleInfo { name: "Major", intervals: &[0, 2, 4, 5, 7, 9, 11] },
    ScaleInfo { name: "Natural minor", intervals: &[0, 2, 3, 5, 7, 8, 10] },
    ScaleInfo { name: "Harmonic minor", intervals: &[0, 2, 3, 5, 7, 8, 11] },
    ScaleInfo { name: "Major pentatonic", intervals: &[0, 2, 4, 7, 9] },
    ScaleInfo { name: "Minor pentatonic", intervals: &[0, 3, 5, 7, 10] },
    ScaleInfo { name: "Blues", intervals: &[0, 3, 5, 6, 7, 10] },
    ScaleInfo { name: "Dorian", intervals: &[0, 2, 3, 5, 7, 9, 10] },
    ScaleInfo { name: "Phrygian", intervals: &[0, 1, 3, 5, 7, 8, 10] },
];

/// FL Studio's Piano Roll reference scales (its Data/Patches/Scores/Reference scales folder; FL's
/// alphabetical order is what .flp event 0xF3 saves).
pub const FL_REFERENCE_SCALES: &[ScaleInfo] = &[
    ScaleInfo { name: "Major (Ionian)", intervals: &[0, 2, 4, 5, 7, 9, 11] },
    ScaleInfo { name: "Major Bebop", intervals: &[0, 2, 4, 5, 7, 8, 9, 11] },
    ScaleInfo { name: "Major Bulgarian", intervals: &[0, 2, 5, 6, 8, 9, 11] },
    ScaleInfo { name: "Major Hexatonic", intervals: &[0, 2, 4, 5, 7, 9] },
    ScaleInfo { name: "Major Pentatonic", intervals: &[0, 2, 4, 7, 9] },
    ScaleInfo { name: "Major Persian", intervals: &[0, 1, 4, 5, 6, 8, 11] },
    ScaleInfo { name: "Major Polymode", intervals: &[0, 2, 3, 5, 6, 8, 10, 11] },
    ScaleInfo { name: "Minor Harmonic", intervals: &[0, 2, 3, 5, 7, 8, 11] },
    ScaleInfo { name: "Minor Hungarian", intervals: &[0, 2, 3, 6, 7, 8, 11] },
    ScaleInfo { name: "Minor Melodic", intervals: &[0, 2, 3, 5, 7, 9, 11] },
    ScaleInfo { name: "Minor Natural (Aeolian)", intervals: &[0, 2, 3, 5, 7, 8, 10] },
    ScaleInfo { name: "Minor Neapolitan", intervals: &[0, 1, 3, 5, 7, 8, 11] },
    ScaleInfo { name: "Minor Pentatonic", intervals: &[0, 3, 5, 7, 10] },
    ScaleInfo { name: "Minor Polymode", intervals: &[0, 1, 2, 4, 5, 7, 8, 10] },
    ScaleInfo { name: "Minor Romanian", intervals: &[0, 2, 3, 6, 7, 9, 10] },
    ScaleInfo { name: "Other Arabic", intervals: &[0, 1, 4, 5, 7, 8, 11] },
    ScaleInfo { name: "Other Bebop Dominant", intervals: &[0, 2, 4, 5, 7, 9, 10, 11] },
    ScaleInfo { name: "Other Blues Nonatonic", intervals: &[0, 2, 3, 4, 5, 6, 7, 9, 10] },
    ScaleInfo { name: "Other Blues", intervals: &[0, 3, 5, 6, 7, 10] },
    ScaleInfo { name: "Other Diminished", intervals: &[0, 2, 3, 5, 6, 8, 9, 11] },
    ScaleInfo { name: "Other Dorian", intervals: &[0, 2, 3, 5, 7, 9, 10] },
    ScaleInfo { name: "Other Eastern", intervals: &[0, 2, 3, 5, 7, 8, 10, 11] },
    ScaleInfo { name: "Other Egyptian", intervals: &[0, 2, 5, 7, 10] },
    ScaleInfo { name: "Other Enigmatic", intervals: &[0, 1, 4, 6, 8, 10, 11] },
    ScaleInfo { name: "Other Hirajoshi", intervals: &[0, 2, 3, 7, 8] },
    ScaleInfo { name: "Other Iwato", intervals: &[0, 1, 5, 6, 10] },
    ScaleInfo { name: "Other Japanese Insen", intervals: &[0, 1, 5, 7, 10] },
    ScaleInfo { name: "Other Locrian Super", intervals: &[0, 1, 3, 4, 6, 8, 10] },
    ScaleInfo { name: "Other Locrian", intervals: &[0, 1, 3, 5, 6, 8, 10] },
    ScaleInfo { name: "Other Lydian", intervals: &[0, 2, 4, 6, 7, 9, 11] },
    ScaleInfo { name: "Other Mixolydian", intervals: &[0, 2, 4, 5, 7, 9, 10] },
    ScaleInfo { name: "Other Neapolitan", intervals: &[0, 1, 3, 5, 7, 9, 11] },
    ScaleInfo { name: "Other Phrygian Dominant", intervals: &[0, 1, 4, 5, 7, 8, 10] },
    ScaleInfo { name: "Other Phrygian", intervals: &[0, 1, 3, 5, 7, 8, 10] },
    ScaleInfo { name: "Other Piongio", intervals: &[0, 2, 5, 7, 9, 10] },
    ScaleInfo { name: "Other Prometheus", intervals: &[0, 2, 4, 6, 9, 10] },
    ScaleInfo { name: "Other Whole Tone", intervals: &[0, 2, 4, 6, 8, 10] },
];

/// The `SCALES` index with the same degrees as FL's reference scale `fl_index`; 0 = none.
pub fn scale_for_fl_reference(fl_index: i32) -> i32 {
    if fl_index < 0 || fl_index as usize >= FL_REFERENCE_SCALES.len() {
        return 0;
    }
    let intervals = FL_REFERENCE_SCALES[fl_index as usize].intervals;
    for (i, s) in SCALES.iter().enumerate().skip(1) {
        if s.intervals == intervals {
            return i as i32;
        }
    }
    0
}

/// FL's reference scale index by name; -1 when it is not there.
pub fn fl_scale_named(name: &str) -> i32 {
    FL_REFERENCE_SCALES.iter().position(|s| s.name == name).map(|i| i as i32).unwrap_or(-1)
}

/// The scale's index in [`SCALES`] by its English name; 0 when it is not there.
pub fn scale_named(name: &str) -> i32 {
    SCALES.iter().position(|s| s.name == name).unwrap_or(0) as i32
}

pub fn scale_count() -> usize {
    SCALES.len()
}

/// Whether `key` is a note of the scale on `root` (`scale` 0 / out of range: every key is).
pub fn in_scale(key: i32, root: i32, scale: i32) -> bool {
    if scale <= 0 || scale as usize >= SCALES.len() {
        return true;
    }
    let degree = ((key - root) % 12 + 12) % 12;
    SCALES[scale as usize].intervals.contains(&degree)
}

/// The in-scale key nearest to `key` (a tie goes down); `key` itself without a scale. Stays in 0..=127.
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

/// The keyboard's up / down by one: with a scale, the next in-scale key in that direction.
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

/// Moves every note to the nearest in-scale key.
pub fn snap_notes_to_scale(pattern: &mut lynx_core::song::pattern::Pattern, indices: &[usize], root: i32, scale: i32) {
    for &i in indices {
        if let Some(n) = pattern.notes.edit().get_mut(i) {
            n.key = snap_to_scale(n.key, root, scale);
        }
    }
}

/// Snap to scale while moving notes: each note goes to the in-scale key nearest to its own key + `delta_keys`.
pub fn move_keys_on_scale(
    pattern: &mut lynx_core::song::pattern::Pattern,
    indices: &[usize],
    originals: &[lynx_core::song::Note],
    delta_keys: i32,
    root: i32,
    scale: i32,
) {
    if delta_keys == 0 {
        return;
    }
    for (j, &i) in indices.iter().enumerate().take(originals.len()) {
        if let Some(n) = pattern.notes.edit().get_mut(i) {
            n.key = snap_to_scale((originals[j].key + delta_keys).clamp(0, 127), root, scale);
        }
    }
}

/// The Piano Roll's key rows, top to bottom. "Fold to scale" keeps only the in-scale keys.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyRows {
    pub key_of_row: [i32; 128],
    /// -1: folded away.
    pub row_of_key: [i32; 128],
    pub count: usize,
}

impl Default for KeyRows {
    fn default() -> Self {
        Self::all()
    }
}

impl KeyRows {
    pub fn all() -> Self {
        key_rows(0, 0, false)
    }

    pub fn shown(&self, key: i32) -> bool {
        (0..128).contains(&key) && self.row_of_key[key as usize] >= 0
    }

    /// The key `rows` rows above (+) or below (−) `key` (the nearest shown key for a folded one).
    pub fn step(&self, key: i32, mut rows: i32) -> i32 {
        let key = key.clamp(0, 127);
        if self.count == 0 {
            return key;
        }
        let mut row = self.row_of_key[key as usize];
        if row < 0 {
            // a folded key sits between two rows: one step reaches the shown key above or below it
            let mut above = key;
            while above < 127 && self.row_of_key[above as usize] < 0 {
                above += 1;
            }
            row = if self.row_of_key[above as usize] >= 0 { self.row_of_key[above as usize] } else { -1 };
            if rows > 0 {
                rows -= 1;
            } else if rows == 0 {
                row = row.max(0);
            }
        }
        self.key_of_row[(row - rows).clamp(0, self.count as i32 - 1) as usize]
    }
}

pub fn key_rows(root: i32, scale: i32, fold: bool) -> KeyRows {
    let mut rows = KeyRows { key_of_row: [0; 128], row_of_key: [-1; 128], count: 0 };
    for key in (0..128).rev() {
        let shown = !fold || scale <= 0 || in_scale(key, root, scale);
        rows.row_of_key[key as usize] = if shown { rows.count as i32 } else { -1 };
        if shown {
            rows.key_of_row[rows.count] = key;
            rows.count += 1;
        }
    }
    rows
}

/// Rows of these keys only, highest at the top; every key when `keys` is empty.
pub fn key_rows_of(keys: &[i32]) -> KeyRows {
    if keys.is_empty() {
        return key_rows(0, 0, false);
    }
    let mut shown = [false; 128];
    for &k in keys {
        if (0..128).contains(&k) {
            shown[k as usize] = true;
        }
    }
    let mut rows = KeyRows { key_of_row: [0; 128], row_of_key: [-1; 128], count: 0 };
    for key in (0..128).rev() {
        rows.row_of_key[key as usize] = if shown[key as usize] { rows.count as i32 } else { -1 };
        if shown[key as usize] {
            rows.key_of_row[rows.count] = key;
            rows.count += 1;
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn major_scale_membership() {
        let major = scale_named("Major");
        for k in [60, 62, 64, 65, 67, 69, 71] {
            assert!(in_scale(k, 0, major), "{k}");
        }
        for k in [61, 63, 66, 68, 70] {
            assert!(!in_scale(k, 0, major), "{k}");
        }
        // the same pitch classes an octave up, and a root shift
        assert!(in_scale(72, 0, major) && in_scale(61, 1, major));
        assert!(in_scale(61, 0, 0), "no scale: every key");
    }

    #[test]
    fn snap_and_step() {
        let major = scale_named("Major");
        assert_eq!(snap_to_scale(61, 0, major), 60); // tie goes down
        assert_eq!(snap_to_scale(66, 0, major), 65); // down is tried first
        assert_eq!(snap_to_scale(61, 0, 0), 61);
        assert_eq!(step_on_scale(64, 1, 0, major), 65);
        assert_eq!(step_on_scale(65, -1, 0, major), 64);
        assert_eq!(step_on_scale(60, 1, 0, major), 62);
        assert_eq!(step_on_scale(60, 1, 0, 0), 61);
        assert_eq!(step_on_scale(127, 1, 0, major), 127);
    }

    #[test]
    fn folded_rows_keep_the_scale() {
        let major = scale_named("Major");
        let rows = key_rows(0, major, true);
        assert_eq!(rows.count, 75); // C major over keys 0..=127
        assert!(rows.shown(60) && !rows.shown(61));
        // a folded key steps to the shown key above / below
        assert_eq!(rows.step(61, 0), 62);
        assert_eq!(rows.step(61, 1), 62);
        assert_eq!(rows.step(61, -1), 60);
        assert_eq!(rows.step(60, 1), 62);
    }

    #[test]
    fn rows_of_pads() {
        let rows = key_rows_of(&[36, 38, 42]);
        assert_eq!(rows.count, 3);
        assert_eq!(rows.key_of_row[0], 42);
        assert_eq!(rows.key_of_row[2], 36);
        assert!(rows.shown(38) && !rows.shown(37));
    }
}

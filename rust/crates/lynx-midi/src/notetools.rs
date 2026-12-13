//! The Piano roll's scale helpers. Port of `core/NoteTools.{h,cpp}`'s scale model: `inScale`,
//! `snapToScale`, `stepOnScale`, `snapNotesToScale`, `moveKeysOnScale`, `KeyRows` and `keyRowsOf`.
//! The UI drawing stays in the editors.

use lynx_core::song::note::Note;
use lynx_core::song::pattern::Pattern;

use crate::keyregions::{LynxScale, LYNX_SCALES};

pub type ScaleInfo = LynxScale;

pub fn scales() -> &'static [LynxScale] {
    LYNX_SCALES
}

// The scale's index by its English name; 0 when it is not there.
pub fn scale_named(name: &str) -> i32 {
    LYNX_SCALES.iter().position(|s| s.name == name).unwrap_or(0) as i32
}

pub fn in_scale(key: i32, root: i32, scale: i32) -> bool {
    if scale <= 0 || scale as usize >= LYNX_SCALES.len() {
        return true;
    }
    let degree = ((key - root) % 12 + 12) % 12;
    LYNX_SCALES[scale as usize].intervals.contains(&degree)
}

// The in-scale key nearest to `key` (a tie goes down); `key` itself without a scale. Stays in 0..=127.
pub fn snap_to_scale(key: i32, root: i32, scale: i32) -> i32 {
    let key = key.clamp(0, 127);
    if scale <= 0 || scale as usize >= LYNX_SCALES.len() {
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

// The keyboard's up / down by one: with a scale, the next in-scale key in that direction.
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

// Valid indices, sorted and unique (NoteTools.cpp validSorted).
fn valid_sorted(pattern: &Pattern, indices: &[i32]) -> Vec<usize> {
    let mut out: Vec<usize> = indices
        .iter()
        .filter(|&&i| i >= 0 && (i as usize) < pattern.notes.size())
        .map(|&i| i as usize)
        .collect();
    out.sort();
    out.dedup();
    out
}

// Moves every note to the nearest in-scale key.
pub fn snap_notes_to_scale(pattern: &mut Pattern, indices: &[i32], root: i32, scale: i32) {
    for i in valid_sorted(pattern, indices) {
        pattern.notes[i].key = snap_to_scale(pattern.notes[i].key, root, scale);
    }
}

// Snap to scale while moving notes: each note goes to the in-scale key nearest to its own key + delta.
pub fn move_keys_on_scale(pattern: &mut Pattern, indices: &[i32], originals: &[Note], delta_keys: i32, root: i32, scale: i32) {
    if delta_keys == 0 {
        return;
    }
    for (j, &i) in indices.iter().enumerate().take(originals.len()) {
        if i < 0 {
            continue;
        }
        if let Some(n) = pattern.notes.edit().get_mut(i as usize) {
            n.key = snap_to_scale((originals[j].key + delta_keys).clamp(0, 127), root, scale);
        }
    }
}

// The Piano Roll's key rows, top to bottom. "Fold to scale" keeps only the in-scale keys.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyRows {
    pub key_of_row: [i32; 128],
    // -1: folded away.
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

    // The key `rows` rows above (+) or below (−) `key` (the nearest shown key for a folded one).
    pub fn step(&self, key: i32, mut rows: i32) -> i32 {
        let key = key.clamp(0, 127);
        if self.count == 0 {
            return key;
        }
        let mut row = self.row_of_key[key as usize];
        if row < 0 {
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

// Rows of these keys only, highest at the top; every key when `keys` is empty.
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
    

    fn pattern(keys: &[i32]) -> Pattern {
        let mut p = Pattern::default();
        for &k in keys {
            p.notes.push(Note { key: k, ..Default::default() });
        }
        p
    }

    #[test]
    fn scale_snap_and_steps() {
        let major = scale_named("Major");
        assert!(in_scale(60, 0, major) && !in_scale(61, 0, major));
        assert!(in_scale(61, 0, 0)); // no scale: every key
        assert_eq!(snap_to_scale(61, 0, major), 60); // a tie goes down
        assert_eq!(snap_to_scale(66, 0, major), 65);
        assert_eq!(snap_to_scale(60, 0, major), 60);
        assert_eq!(snap_to_scale(200, 0, major), 127);
        assert_eq!(snap_to_scale(61, 0, 0), 61);
        assert_eq!(step_on_scale(60, 1, 0, major), 62);
        assert_eq!(step_on_scale(60, -1, 0, major), 59);
        assert_eq!(step_on_scale(0, -1, 0, major), 0);
        assert_eq!(step_on_scale(60, 1, 0, 0), 61);
    }

    #[test]
    fn snapping_notes_uses_valid_sorted_indices() {
        let mut p = pattern(&[61, 63, 65]);
        snap_notes_to_scale(&mut p, &[1, 0, 99, 1, -1], 0, scale_named("Major"));
        assert_eq!(p.notes[0].key, 60);
        assert_eq!(p.notes[1].key, 62);

        let originals = p.notes.iter().cloned().collect::<Vec<_>>();
        move_keys_on_scale(&mut p, &[0, 1], &originals, 2, 0, scale_named("Major"));
        assert_eq!(p.notes[0].key, 62); // 60 + 2
        assert_eq!(p.notes[1].key, 64); // 62 + 2
        move_keys_on_scale(&mut p, &[0], &originals, 0, 0, scale_named("Major")); // delta 0 changes nothing
        assert_eq!(p.notes[0].key, 62);
    }

    #[test]
    fn key_rows_fold_and_step() {
        let all = key_rows(0, 0, false);
        assert_eq!(all.count, 128);
        assert_eq!(all.key_of_row[0], 127);
        assert_eq!(all.step(60, 1), 61);
        assert_eq!(all.step(60, -1), 59);
        assert_eq!(all.step(-5, 0), 0);
        assert_eq!(all.step(200, 0), 127);

        let folded = key_rows(0, scale_named("Major"), true);
        assert!(folded.shown(60));
        assert!(!folded.shown(61));
        assert_eq!(folded.step(61, 1), 62);
        assert_eq!(folded.step(61, -1), 60);
        assert_eq!(folded.step(0, 1), 2);

        let picked = key_rows_of(&[36, 38, 40]);
        assert_eq!(picked.count, 3);
        assert_eq!(picked.key_of_row[0], 40);
        assert_eq!(picked.row_of_key[36], 2);
        assert!(!picked.shown(37));
        assert_eq!(key_rows_of(&[]).count, 128);
        assert_eq!(scale_named("Dorian"), 7);
        assert_eq!(scale_named("nope"), 0);
        assert_eq!(scales().len(), 9);
    }
}

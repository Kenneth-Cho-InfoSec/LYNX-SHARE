//! The Piano roll's scale helpers. Port of `core/NoteTools.{h,cpp}`'s scale model: `inScale`,
//! `snapToScale`, `stepOnScale`, `snapNotesToScale`, `moveKeysOnScale`, `KeyRows` and `keyRowsOf`.
//! The UI drawing stays in the editors.

use lynx_core::song::note::{Note, NOTE_COLOUR_COUNT};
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

fn valid(pattern: &Pattern, i: i32) -> bool {
    i >= 0 && (i as usize) < pattern.notes.size()
}

// Small deterministic generator (same seed -> same result on every compiler), matching NoteTools.cpp.
struct Random {
    state: u32,
}

impl Random {
    fn new(seed: u32) -> Self {
        Self { state: seed.wrapping_mul(2_654_435_761).wrapping_add(0x6d2b_79f5) }
    }

    fn next(&mut self) -> f32 {
        self.state ^= self.state << 13;
        self.state ^= self.state >> 17;
        self.state ^= self.state << 5;
        (self.state >> 8) as f32 / (1u32 << 24) as f32
    }
}

fn in_time_order(pattern: &Pattern, indices: &[i32]) -> Vec<usize> {
    let mut list = valid_sorted(pattern, indices);
    list.sort_by(|&a, &b| {
        let (na, nb) = (&pattern.notes[a], &pattern.notes[b]);
        (na.start, na.key).cmp(&(nb.start, nb.key))
    });
    list
}

fn next_group(pattern: &Pattern) -> i32 {
    pattern.notes.iter().fold(0, |top, n| top.max(n.group)) + 1
}

// Moves every note to the nearest in-scale key.
// The General MIDI 1 percussion key map (a public standard): keys 35…81 have a name.
pub fn general_midi_drum_name(key: i32) -> Option<&'static str> {
    const NAMES: [&str; 47] = [
        "Acoustic Bass Drum", "Bass Drum 1", "Side Stick", "Acoustic Snare", "Hand Clap", "Electric Snare",
        "Low Floor Tom", "Closed Hi-Hat", "High Floor Tom", "Pedal Hi-Hat", "Low Tom", "Open Hi-Hat",
        "Low-Mid Tom", "Hi-Mid Tom", "Crash Cymbal 1", "High Tom", "Ride Cymbal 1", "Chinese Cymbal",
        "Ride Bell", "Tambourine", "Splash Cymbal", "Cowbell", "Crash Cymbal 2", "Vibraslap",
        "Ride Cymbal 2", "Hi Bongo", "Low Bongo", "Mute Hi Conga", "Open Hi Conga", "Low Conga",
        "High Timbale", "Low Timbale", "High Agogo", "Low Agogo", "Cabasa", "Maracas",
        "Short Whistle", "Long Whistle", "Short Guiro", "Long Guiro", "Claves", "Hi Wood Block",
        "Low Wood Block", "Mute Cuica", "Open Cuica", "Mute Triangle", "Open Triangle",
    ];
    if (35..=81).contains(&key) {
        Some(NAMES[(key - 35) as usize])
    } else {
        None
    }
}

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

// Puts the notes into colour group `colour` (0..15); out-of-range colours clamp.
pub fn set_colour(pattern: &mut Pattern, indices: &[i32], colour: i32) {
    let c = colour.clamp(0, NOTE_COLOUR_COUNT - 1);
    for i in valid_sorted(pattern, indices) {
        pattern.notes[i].colour = c;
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
        self.key_of_row[(row.saturating_sub(rows)).clamp(0, self.count as i32 - 1) as usize]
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

// One step of the Euclidean (Bjorklund) rhythm: the Bresenham form, a hit where the
// running multiple wraps (NoteTools.cpp euclideanHit). More pulses than steps fills every step.
pub fn euclidean_hit(steps: i32, pulses: i32, rotation: i32, step: i32) -> bool {
    if steps <= 0 || pulses <= 0 {
        return false;
    }
    let steps = steps as i64;
    let pulses = (pulses as i64).min(steps);
    let s = (((step as i64 + rotation as i64) % steps) + steps) % steps;
    (s * pulses) % steps < pulses
}

// --- selection helpers (FL's piano roll Select menu, Rea153 / Rea143a) ------------------------

pub fn invert_selection(all: &[i32], selected: &[i32]) -> Vec<i32> {
    let mut a = all.to_vec();
    let mut b = selected.to_vec();
    a.sort();
    a.dedup();
    b.sort();
    b.dedup();
    let mut out = Vec::new();
    let (mut i, mut j) = (0usize, 0usize);
    while i < a.len() {
        if j < b.len() && b[j] < a[i] {
            j += 1;
        } else if j < b.len() && b[j] == a[i] {
            i += 1;
            j += 1;
        } else {
            out.push(a[i]);
            i += 1;
        }
    }
    out
}

pub fn select_by_colour(pattern: &Pattern, indices: &[i32], colour: i32) -> Vec<i32> {
    valid_sorted(pattern, indices)
        .into_iter()
        .filter(|&i| pattern.notes[i].colour == colour)
        .map(|i| i as i32)
        .collect()
}

pub fn select_odd(pattern: &Pattern, indices: &[i32]) -> Vec<i32> {
    let list = in_time_order(pattern, indices);
    let mut out: Vec<i32> = list.iter().step_by(2).map(|&i| i as i32).collect();
    out.sort();
    out
}

pub fn select_random(pattern: &Pattern, indices: &[i32], fraction: f32, seed: u32) -> Vec<i32> {
    let mut random = Random::new(seed);
    let f = fraction.clamp(0.0, 1.0);
    valid_sorted(pattern, indices)
        .into_iter()
        .filter(|_| random.next() < f)
        .map(|i| i as i32)
        .collect()
}

pub fn select_muted(pattern: &Pattern, indices: &[i32]) -> Vec<i32> {
    valid_sorted(pattern, indices)
        .into_iter()
        .filter(|&i| pattern.notes[i].muted)
        .map(|i| i as i32)
        .collect()
}

pub fn select_overlapping(pattern: &Pattern, indices: &[i32]) -> Vec<i32> {
    // Per key, in time order: a note starting before the furthest end so far overlaps an earlier one.
    let list = in_time_order(pattern, indices);
    let mut reach: std::collections::BTreeMap<i32, i64> = std::collections::BTreeMap::new();
    let mut out: Vec<i32> = Vec::new();
    for i in list {
        let n = &pattern.notes[i];
        let end = n.start + n.length;
        if let Some(r) = reach.get_mut(&n.key) {
            if n.start < *r {
                out.push(i as i32);
                *r = (*r).max(end);
            } else {
                *r = end;
            }
        } else {
            reach.insert(n.key, end);
        }
    }
    out.sort();
    out
}

pub fn select_stacked(pattern: &Pattern, indices: &[i32]) -> Vec<i32> {
    let list = in_time_order(pattern, indices);
    let mut out: Vec<i32> = Vec::new();
    for (a, &ia) in list.iter().enumerate() {
        let n = &pattern.notes[ia];
        let mut stacked = false;
        for (b, &ib) in list.iter().enumerate() {
            if a == b {
                continue;
            }
            let o = &pattern.notes[ib];
            if o.key != n.key || o.start > n.start || (o.start + o.length) < (n.start + n.length) {
                continue;
            }
            let same = o.start == n.start && (o.start + o.length) == (n.start + n.length);
            if !same || b < a {
                stacked = true;
                break;
            }
        }
        if stacked {
            out.push(ia as i32);
        }
    }
    out.sort();
    out
}

pub fn select_by_velocity(pattern: &Pattern, indices: &[i32], low: f32, high: f32) -> Vec<i32> {
    valid_sorted(pattern, indices)
        .into_iter()
        .filter(|&i| {
            let v = pattern.notes[i].velocity;
            v >= low - 1.0e-6 && v <= high + 1.0e-6
        })
        .map(|i| i as i32)
        .collect()
}

pub fn select_loudest(pattern: &Pattern, indices: &[i32], fraction: f32, loudest: bool) -> Vec<i32> {
    let mut list = valid_sorted(pattern, indices);
    if list.is_empty() {
        return Vec::new();
    }
    list.sort_by(|&a, &b| {
        let (va, vb) = (pattern.notes[a].velocity, pattern.notes[b].velocity);
        if loudest { vb.total_cmp(&va) } else { va.total_cmp(&vb) }
    });
    let keep = ((list.len() as f64) * (fraction.clamp(0.0, 1.0) as f64)).round().max(1.0) as usize;
    list.truncate(keep.min(list.len()));
    let mut out: Vec<i32> = list.into_iter().map(|i| i as i32).collect();
    out.sort();
    out
}

// --- note groups (Rea153) ---------------------------------------------------------------------

pub fn group_notes(pattern: &mut Pattern, indices: &[i32]) {
    let list = valid_sorted(pattern, indices);
    if list.len() < 2 {
        return;
    }
    let id = next_group(pattern);
    for i in list {
        pattern.notes[i].group = id;
    }
}

pub fn ungroup_notes(pattern: &mut Pattern, indices: &[i32]) {
    for i in valid_sorted(pattern, indices) {
        pattern.notes[i].group = 0;
    }
}

pub fn group_chance(pattern: &mut Pattern, indices: &[i32], play_one: bool) {
    let list = valid_sorted(pattern, indices);
    if list.len() < 2 {
        return;
    }
    let mut id = 1i32;
    for n in pattern.notes.iter() {
        id = id.max(n.chance_group + 1);
    }
    for i in list {
        let n = &mut pattern.notes[i];
        n.chance_group = id;
        n.chance_one = play_one;
        n.chance = 1.0; // a new group plays at 100 %
    }
}

pub fn ungroup_chance(pattern: &mut Pattern, indices: &[i32]) {
    for i in valid_sorted(pattern, indices) {
        let n = &mut pattern.notes[i];
        n.chance_group = 0;
        n.chance_one = false;
    }
}

pub fn group_of(pattern: &Pattern, index: i32) -> Vec<i32> {
    if !valid(pattern, index) {
        return Vec::new();
    }
    let n = &pattern.notes[index as usize];
    if n.group == 0 {
        return vec![index];
    }
    pattern
        .notes
        .iter()
        .enumerate()
        .filter(|(_, m)| m.group == n.group && m.channel == n.channel)
        .map(|(i, _)| i as i32)
        .collect()
}

pub fn regroup(pattern: &mut Pattern, indices: &[i32]) {
    let list = valid_sorted(pattern, indices);
    let mut renamed: std::collections::BTreeMap<i32, i32> = std::collections::BTreeMap::new();
    let mut next = next_group(pattern);
    for &i in &list {
        let g = pattern.notes[i].group;
        if g == 0 {
            continue;
        }
        let new = *renamed.entry(g).or_insert_with(|| {
            let id = next;
            next += 1;
            id
        });
        pattern.notes[i].group = new;
    }
    // the copies' probability groups too (round 187c)
    let mut renamed_chance: std::collections::BTreeMap<i32, i32> = std::collections::BTreeMap::new();
    let mut next_chance = pattern.notes.iter().fold(1i32, |top, n| top.max(n.chance_group + 1));
    for &i in &list {
        let g = pattern.notes[i].chance_group;
        if g == 0 {
            continue;
        }
        let new = *renamed_chance.entry(g).or_insert_with(|| {
            let id = next_chance;
            next_chance += 1;
            id
        });
        pattern.notes[i].chance_group = new;
    }
}

pub fn spread_group_chance(pattern: &mut Pattern, edited: &[i32]) {
    let list = valid_sorted(pattern, edited);
    for &i in &list {
        let from = pattern.notes[i].clone();
        if from.chance_group == 0 {
            continue;
        }
        for n in pattern.notes.iter_mut() {
            if n.chance_group == from.chance_group {
                n.chance = from.chance;
            }
        }
    }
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
    fn general_midi_drum_names_cover_the_percussion_map() {
        // (the GM 1 percussion map: 35 is the first name, 81 the last)
        assert_eq!(general_midi_drum_name(35), Some("Acoustic Bass Drum"));
        assert_eq!(general_midi_drum_name(38), Some("Acoustic Snare"));
        assert_eq!(general_midi_drum_name(62), Some("Mute Hi Conga"));
        assert_eq!(general_midi_drum_name(81), Some("Open Triangle"));
        for key in [-1, 0, 34, 82, 127, i32::MIN, i32::MAX] {
            assert_eq!(general_midi_drum_name(key), None);
        }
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

    #[test]
    fn set_colour_clamps_and_uses_valid_sorted_indices() {
        // C++ setColour: clamp(colour, 0, noteColourCount - 1) over validSorted(indices)
        let mut p = pattern(&[60, 61, 62]);
        set_colour(&mut p, &[2, 0, 0, 99, -1], 3);
        assert_eq!(p.notes[0].colour, 3);
        assert_eq!(p.notes[1].colour, 0); // untouched
        assert_eq!(p.notes[2].colour, 3);

        set_colour(&mut p, &[1], -5);
        assert_eq!(p.notes[1].colour, 0);
        set_colour(&mut p, &[1], 99);
        assert_eq!(p.notes[1].colour, NOTE_COLOUR_COUNT - 1);
    }

    fn n153(start: i64, length: i64, key: i32, colour: i32, muted: bool) -> Note {
        Note { start, length, key, colour, muted, ..Default::default() }
    }

    #[test]
    fn rea153_select_helpers_follow_fls_select_menu() {
        // Rea153Tests.inc: select helpers follow FL's Select menu
        let mut p = Pattern::default();
        p.notes = vec![
            n153(0, 96, 60, 1, false),
            n153(0, 96, 64, 2, false),
            n153(96, 96, 60, 1, true),
            n153(192, 96, 60, 0, false),
            n153(192, 96, 60, 0, false), // exact duplicate of note 3: stacked
            n153(200, 40, 60, 0, false), // inside note 3: stacked and overlapping
            n153(250, 100, 60, 0, false), // starts inside note 3: overlapping, not stacked
        ].into();
        let all = vec![0, 1, 2, 3, 4, 5, 6];
        assert_eq!(invert_selection(&all, &[1, 3]), vec![0, 2, 4, 5, 6]);
        assert_eq!(invert_selection(&[2, 0, 2], &[]), vec![0, 2]);
        assert_eq!(select_by_colour(&p, &all, 1), vec![0, 2]);
        assert_eq!(select_muted(&p, &all), vec![2]);
        // time order: 0 (t0 k60), 1 (t0 k64), 2, 3, 4, 5, 6 -> every other one from the first
        assert_eq!(select_odd(&p, &all), vec![0, 2, 4, 6]);
        assert_eq!(select_stacked(&p, &all), vec![4, 5]);
        assert_eq!(select_overlapping(&p, &all), vec![4, 5, 6]);
        // deleting the stacked notes leaves what is heard: the remaining notes still cover the same key/time
        let half = select_random(&p, &all, 0.5, 7);
        assert_eq!(half, select_random(&p, &all, 0.5, 7)); // deterministic for a seed
        assert!(select_random(&p, &all, 0.0, 3).is_empty());
        assert_eq!(select_random(&p, &all, 1.0, 3), all);
        set_colour(&mut p, &[3, 4], 9);
        assert_eq!(p.notes[3].colour, 9);
        assert_eq!(p.notes[4].colour, 9);
        assert_eq!(p.notes[5].colour, 0);
        set_colour(&mut p, &[0], 40);
        assert_eq!(p.notes[0].colour, NOTE_COLOUR_COUNT - 1);
    }

    #[test]
    fn rea153_note_groups() {
        // Rea153Tests.inc: note groups
        let mut p = Pattern::default();
        p.notes = vec![n153(0, 96, 60, 0, false), n153(0, 96, 64, 0, false), n153(96, 96, 67, 0, false), n153(192, 96, 60, 0, false)].into();
        p.notes[3].channel = 1;
        group_notes(&mut p, &[0, 1]);
        assert_eq!(p.notes[0].group, 1);
        assert_eq!(p.notes[1].group, 1);
        assert_eq!(p.notes[2].group, 0);
        assert_eq!(group_of(&p, 0), vec![0, 1]);
        assert_eq!(group_of(&p, 2), vec![2]);
        group_notes(&mut p, &[2]); // one note is no group
        assert_eq!(p.notes[2].group, 0);
        group_notes(&mut p, &[2, 3]);
        assert_eq!(p.notes[2].group, 2);
        assert_eq!(group_of(&p, 2), vec![2]); // groups never span channels
        // copies of the group form a group of their own
        p.notes.push(p.notes[0].clone());
        p.notes.push(p.notes[1].clone());
        regroup(&mut p, &[4, 5]);
        assert_eq!(p.notes[4].group, 3);
        assert_eq!(p.notes[5].group, 3);
        assert_eq!(p.notes[0].group, 1);
        ungroup_notes(&mut p, &[0, 1]);
        assert_eq!(p.notes[0].group, 0);
        assert_eq!(p.notes[1].group, 0);
    }

    #[test]
    fn rea143a_select_by_velocity_and_loudest() {
        // Rea143aTests.inc: select by velocity
        let mut v = Pattern::default();
        for vel in [0.1f32, 0.4, 0.6, 0.9] {
            v.notes.push(Note { velocity: vel, ..Default::default() });
        }
        assert_eq!(select_by_velocity(&v, &[0, 1, 2, 3], 0.5, 1.0), vec![2, 3]);
        assert_eq!(select_loudest(&v, &[0, 1, 2, 3], 0.25, true), vec![3]);
        assert_eq!(select_loudest(&v, &[0, 1, 2, 3], 0.5, false), vec![0, 1]);
        assert!(select_loudest(&v, &[], 0.5, true).is_empty());
    }

    #[test]
    fn chance_group_ops_match_cpp() {
        // groupChance / ungroupChance / spreadGroupChance / regroup chance map (NoteTools.cpp)
        let mut p = Pattern::default();
        p.notes = vec![Note::default(), Note::default(), Note::default(), Note::default()].into();
        group_chance(&mut p, &[0, 1], true);
        assert_eq!((p.notes[0].chance_group, p.notes[0].chance_one, p.notes[0].chance), (1, true, 1.0));
        assert_eq!(p.notes[1].chance_group, 1);
        p.notes[0].chance = 0.25;
        spread_group_chance(&mut p, &[0]);
        assert_eq!(p.notes[1].chance, 0.25);
        assert_eq!(p.notes[2].chance, 1.0);
        // copies get a fresh chance group
        p.notes.push(p.notes[0].clone());
        p.notes.push(p.notes[1].clone());
        regroup(&mut p, &[4, 5]);
        assert_eq!(p.notes[4].chance_group, 2);
        assert_eq!(p.notes[5].chance_group, 2);
        assert_eq!(p.notes[0].chance_group, 1);
        ungroup_chance(&mut p, &[0, 1]);
        assert_eq!(p.notes[0].chance_group, 0);
        assert!(!p.notes[0].chance_one);
        // one note is no group
        group_chance(&mut p, &[2], false);
        assert_eq!(p.notes[2].chance_group, 0);
    }

    #[test]
    fn euclidean_hits_follow_the_bresenham_rhythm() {
        // (Rea143a: E(3,8) = x..x..x., E(5,16) has 5 hits, rotation moves the pattern)
        let e38: String = (0..8).map(|s| if euclidean_hit(8, 3, 0, s) { 'x' } else { '.' }).collect();
        assert_eq!(e38, "x..x..x.");
        assert_eq!((0..16).filter(|&s| euclidean_hit(16, 5, 0, s)).count(), 5);
        assert!(!euclidean_hit(8, 0, 0, 0)); // no pulses: silence
        assert!(euclidean_hit(4, 9, 0, 3)); // pulses > steps: every step
        assert!(euclidean_hit(8, 3, 1, 2) && !euclidean_hit(8, 3, 1, 0));
        // out-of-range rotations and steps wrap; no overflow at the extremes
        assert_eq!(euclidean_hit(8, 3, 8, 0), euclidean_hit(8, 3, 0, 0));
        assert_eq!(euclidean_hit(8, 3, -1, 0), euclidean_hit(8, 3, 7, 0));
        assert!(!euclidean_hit(i32::MAX, 1, i32::MIN, i32::MAX));
        assert!(!euclidean_hit(0, 1, 0, 0) && !euclidean_hit(-4, 1, 0, 0));
    }

    // NoteTools.cpp inScale / snapToScale / stepOnScale over every key of every scale.
    #[test]
    fn scale_and_snap_cover_every_key() {
        let n = scales().len() as i32;
        for scale in 0..=n {
            for root in [-1, 0, 5, 11] {
                for key in 0..128 {
                    let snapped = snap_to_scale(key, root, scale);
                    assert!((0..128).contains(&snapped));
                    if scale > 0 && scale < n {
                        assert!(in_scale(snapped, root, scale), "key {key} root {root} scale {scale}");
                        assert!((snapped - key).abs() <= 11);
                    } else {
                        assert_eq!(snapped, key);
                    }
                    let up = step_on_scale(key, 1, root, scale);
                    let down = step_on_scale(key, -1, root, scale);
                    assert!((0..128).contains(&up) && (0..128).contains(&down));
                    if scale <= 0 || scale >= n {
                        assert_eq!(up, (key + 1).min(127));
                        assert_eq!(down, (key - 1).max(0));
                    } else {
                        assert!(up == key || in_scale(up, root, scale));
                        assert!(down == key || in_scale(down, root, scale));
                    }
                }
            }
        }
        assert!(in_scale(61, 0, -1) && in_scale(61, 0, 99));
        // direction 0 returns the key unchanged, even out of range
        assert_eq!(step_on_scale(200, 0, 0, 1), 200);
        assert_eq!(step_on_scale(-5, 0, 0, 1), -5);
        assert_eq!(step_on_scale(127, 1, 0, 1), 127);
        assert_eq!(step_on_scale(0, -1, 0, 1), 0);
        // names are exact and case-sensitive
        assert_eq!(scale_named("Major"), 1);
        assert_eq!(scale_named("major"), 0);
        assert_eq!(scale_named(""), 0);
    }

    // NoteTools.cpp KeyRows::step: the folded key between rows, rows past the ends, an empty list.
    #[test]
    fn key_rows_step_edges() {
        let all = key_rows(0, 0, false);
        assert_eq!(all.step(60, 1000), 127);
        assert_eq!(all.step(60, -1000), 0);
        let none = KeyRows { key_of_row: [0; 128], row_of_key: [-1; 128], count: 0 };
        assert_eq!(none.step(60, 5), 60);
        assert_eq!(none.step(-5, -5), 0);
        let picked = key_rows_of(&[36, 38, 40, 200, -1, 36]);
        assert_eq!(picked.count, 3);
        assert_eq!(picked.step(37, 1), 38); // one step reaches the shown key above
        assert_eq!(picked.step(37, 2), 40);
        assert_eq!(picked.step(37, 0), 38);
        assert_eq!(picked.step(37, -1), 36);
        assert_eq!(picked.step(127, 1), 40); // above the top row
        assert_eq!(picked.step(127, -1), 40);
        assert_eq!(picked.step(0, 0), 36); // below the bottom row
        assert_eq!(picked.step(0, 1), 36);
        // no scale with Fold to scale: every key stays
        assert_eq!(key_rows(0, 0, true).count, 128);
        assert_eq!(key_rows(0, 99, true).count, 128);
    }

    // NoteTools.cpp moveKeysOnScale: originals pair by position, bad indices are skipped, +delta clamps.
    #[test]
    fn move_keys_on_scale_originals_and_bounds() {
        let major = scale_named("Major");
        let mut p = pattern(&[10, 125, 60]);
        let originals = vec![Note { key: 0, ..Default::default() }, Note { key: 126, ..Default::default() }];
        move_keys_on_scale(&mut p, &[1, 2, 0], &originals, 10, 0, major);
        assert_eq!(p.notes[0].key, 10); // no original left
        assert_eq!(p.notes[1].key, 9); // 0 + 10
        assert_eq!(p.notes[2].key, 127); // 126 + 10 clamps to 127
        move_keys_on_scale(&mut p, &[-1, 99], &originals, 5, 0, major);
        assert_eq!([p.notes[0].key, p.notes[1].key, p.notes[2].key], [10, 9, 127]);
        move_keys_on_scale(&mut p, &[0], &originals, 0, 0, major);
        assert_eq!(p.notes[0].key, 10);
    }

    // NoteTools.cpp selection: time-order ties, the overlap boundary, same-start nesting,
    // the velocity tolerance, fraction clamps and the random draw order.
    #[test]
    fn select_helpers_ties_and_boundaries() {
        let mut p = Pattern::default();
        p.notes = vec![
            n153(0, 10, 60, 3, false),
            n153(10, 5, 60, 0, false),
            n153(9, 1, 60, 0, false),
            n153(0, 5, 61, 1, false),
            n153(0, 10, 65, 1, false),
            n153(0, 5, 60, 1, false),
        ]
        .into();
        // a tie on (start, key) keeps the pattern order: [0, 5, 4], every other one
        assert_eq!(select_odd(&p, &[0, 4, 5]), vec![0, 4]);
        assert_eq!(select_overlapping(&p, &[0, 1, 2, 3]), vec![2]);
        assert_eq!(select_stacked(&p, &[0, 5]), vec![5]); // the shorter note inside the longer one
        // the 1e-6 tolerance of selectByVelocity
        p.notes[0].velocity = 0.5;
        assert_eq!(select_by_velocity(&p, &[0], 0.4999995, 0.5000005), vec![0]);
        assert!(select_by_velocity(&p, &[0], 0.500002, 1.0).is_empty());
        assert!(select_by_velocity(&p, &[0], 0.0, 0.499998).is_empty());
        // loudest keeps at least one, clamps the fraction, and ties keep the lower index
        let mut v = Pattern::default();
        for vel in [0.5f32, 0.5, 0.9] {
            v.notes.push(Note { velocity: vel, ..Default::default() });
        }
        assert_eq!(select_loudest(&v, &[0, 1, 2], 0.0, true), vec![2]);
        assert_eq!(select_loudest(&v, &[0, 1, 2], 0.5, true), vec![0, 2]);
        assert_eq!(select_loudest(&v, &[0, 1, 2], 0.5, false), vec![0, 1]);
        assert_eq!(select_loudest(&v, &[0, 1, 2], 2.0, true), vec![0, 1, 2]);
        // random: fraction clamps and invalid indices use no draw
        let all = vec![0, 1, 2, 3, 4, 5];
        let half = select_random(&p, &all, 0.5, 7);
        assert_eq!(select_random(&p, &[0, 1, 2, 3, 4, 5, 99, -1], 0.5, 7), half);
        assert_eq!(select_random(&p, &all, 2.0, 7), all);
        assert!(select_random(&p, &all, -1.0, 7).is_empty());
        // invert: selected values outside `all` are ignored
        assert_eq!(invert_selection(&[0, 1], &[1, 5]), vec![0]);
        assert_eq!(invert_selection(&[2, 0, 2], &[0, 0]), vec![2]);
        let mut q = pattern(&[60]);
        set_colour(&mut q, &[0], i32::MIN);
        assert_eq!(q.notes[0].colour, 0);
        set_colour(&mut q, &[0], i32::MAX);
        assert_eq!(q.notes[0].colour, NOTE_COLOUR_COUNT - 1);
    }

    // NoteTools.cpp groups / chance groups: ids count past the highest, a new chance group
    // plays at 100 %, ungroup keeps the chance, regroup renames chance-only notes.
    #[test]
    fn group_and_chance_edges() {
        let mut p = Pattern::default();
        p.notes = vec![Note::default(); 6].into();
        p.notes[0].chance = 0.25;
        group_chance(&mut p, &[0, 1], true);
        assert_eq!((p.notes[0].chance_group, p.notes[0].chance_one, p.notes[0].chance), (1, true, 1.0));
        group_chance(&mut p, &[2, 3], false);
        assert_eq!((p.notes[2].chance_group, p.notes[2].chance_one), (2, false));
        p.notes[0].chance = 0.4;
        ungroup_chance(&mut p, &[0]);
        assert_eq!((p.notes[0].chance_group, p.notes[0].chance_one, p.notes[0].chance), (0, false, 0.4));
        // chance-only notes are renamed too
        p.notes[4].chance_group = 2;
        p.notes[5].chance_group = 2;
        regroup(&mut p, &[4, 5]);
        assert_eq!((p.notes[4].chance_group, p.notes[5].chance_group), (3, 3));
        assert_eq!(p.notes[2].chance_group, 2); // not edited: keeps its id
        // spread copies the edited note's chance inside its chance group
        p.notes[2].chance_group = 10;
        p.notes[3].chance_group = 10;
        p.notes[2].chance = 0.3;
        spread_group_chance(&mut p, &[2]);
        assert_eq!(p.notes[3].chance, 0.3);
        p.notes[2].chance_group = 0;
        p.notes[2].chance = 0.9;
        spread_group_chance(&mut p, &[2]);
        assert_eq!(p.notes[2].chance, 0.9);
        // a group id counts past the highest one
        p.notes[1].group = 5;
        group_notes(&mut p, &[2, 3]);
        assert_eq!(p.notes[2].group, 6);
        group_notes(&mut p, &[0, 0]); // one unique index is no group
        assert_eq!(p.notes[0].group, 0);
        assert!(group_of(&p, -1).is_empty());
        assert_eq!(group_of(&p, 2), vec![2, 3]);
    }

    // NoteTools.cpp keyRows / keyRowsOf / KeyRows::step: the row tables over every scale, a
    // folded key above the top row, and an empty list.
    #[test]
    fn key_rows_tables_cover_every_scale_and_an_empty_list() {
        let n = scales().len() as i32;
        for scale in 1..n {
            for root in [-1, 0, 5, 11] {
                let rows = key_rows(root, scale, true);
                let expected = (0..128).filter(|&k| in_scale(k, root, scale)).count();
                assert_eq!(rows.count, expected, "root {root} scale {scale}");
                let mut row = 0;
                for key in (0..128).rev() {
                    if in_scale(key, root, scale) {
                        assert_eq!(rows.row_of_key[key as usize], row);
                        assert_eq!(rows.key_of_row[row as usize], key);
                        row += 1;
                    } else {
                        assert_eq!(rows.row_of_key[key as usize], -1);
                    }
                }
                assert_eq!(row as usize, rows.count);
            }
        }
        // a folded key above the top row: zero rows stays on the top row (C++ max(row, 0))
        let top = key_rows_of(&[36, 38, 40]);
        assert_eq!(top.step(41, 0), 40);
        assert_eq!(top.step(41, 1), 40);
        // no valid key: an empty table, and step keeps the clamped key
        let none = key_rows_of(&[200, -1]);
        assert_eq!(none.count, 0);
        assert_eq!(none.step(60, 3), 60);
        assert_eq!(none.step(-5, -3), 0);
        assert!(!none.shown(60));
    }

    // NoteTools.cpp KeyRows::step: `row - rows` is clamped to the table, so an extreme row
    // count must not overflow: far below is the last row, far above the first.
    #[test]
    fn key_rows_step_saturates_at_the_extremes() {
        let all = key_rows(0, 0, false);
        assert_eq!(all.step(60, i32::MIN), 0);
        assert_eq!(all.step(60, i32::MAX), 127);
        let folded = key_rows(0, scale_named("Major"), true);
        assert_eq!(folded.step(61, i32::MIN), 0); // a folded key too
        assert_eq!(folded.step(61, i32::MAX), 127);
    }

    // NoteTools.cpp euclideanHit: a full cycle has min(pulses, steps) hits, rotation is a phase.
    #[test]
    fn euclidean_hits_wrap_and_clamp() {
        for s in -8..16 {
            assert_eq!(euclidean_hit(8, 3, 0, s), euclidean_hit(8, 3, 0, (s % 8 + 8) % 8));
        }
        for s in 0..4 {
            assert!(euclidean_hit(4, 9, 0, s));
        }
        for steps in 1..=32 {
            for pulses in 0..=steps + 2 {
                for rotation in [-33, -1, 0, 1, 32] {
                    let hits = (0..steps).filter(|&s| euclidean_hit(steps, pulses, rotation, s)).count() as i32;
                    assert_eq!(hits, pulses.min(steps), "steps {steps} pulses {pulses} rot {rotation}");
                }
            }
        }
        for rot in -40..=40 {
            for s in 0..8 {
                assert_eq!(euclidean_hit(8, 3, rot, s), euclidean_hit(8, 3, 0, s + rot));
            }
        }
    }
}

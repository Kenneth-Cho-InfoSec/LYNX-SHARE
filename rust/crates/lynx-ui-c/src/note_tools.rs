//! Slice of `src/core/NoteTools.cpp`: the note-tool operations the Piano Roll's menus run on a selection. Chord
//! grouping, strum, arpeggiate, flip, repeat, the selection helpers and the note / chance groups. They edit
//! `lynx-core`'s real `Pattern` / `Note`.

use lynx_core::song::note::Note;
use lynx_core::song::pattern::Pattern;
use std::collections::{BTreeMap, HashMap, HashSet};

/// The valid indices, sorted and unique.
pub fn valid_sorted(pattern: &Pattern, mut indices: Vec<i32>) -> Vec<i32> {
    indices.retain(|&i| i >= 0 && (i as usize) < pattern.notes.size());
    indices.sort();
    indices.dedup();
    indices
}

/// Groups the notes into chords: same channel and same start. Each group is sorted by key (low first); the groups are
/// in start order.
pub fn chords_of(pattern: &Pattern, indices: &[i32]) -> Vec<Vec<i32>> {
    let mut groups: BTreeMap<(i64, i32), Vec<i32>> = BTreeMap::new();
    for i in valid_sorted(pattern, indices.to_vec()) {
        let n = &pattern.notes[i as usize];
        groups.entry((n.start, n.channel)).or_default().push(i);
    }
    groups
        .into_values()
        .map(|mut group| {
            group.sort_by_key(|&i| pattern.notes[i as usize].key);
            group
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StrumOptions {
    /// ticks from one chord note to the next
    pub spread: i64,
    /// -1..1: < 0 the strum speeds up, > 0 it slows down
    pub curve: f32,
    /// added to each successive note's velocity (-0.25..0.25)
    pub velocity_step: f32,
    pub downward: bool,
    pub alternate: bool,
    /// notes keep their end (they get shorter); otherwise they keep their length
    pub keep_ends: bool,
}

impl Default for StrumOptions {
    fn default() -> Self {
        Self { spread: 40, curve: 0.0, velocity_step: 0.0, downward: false, alternate: false, keep_ends: true }
    }
}

pub fn strum(pattern: &mut Pattern, indices: &[i32], o: &StrumOptions) {
    let chords = chords_of(pattern, indices);
    let mut chord_number = 0;
    let exponent = 2.0f64.powf(o.curve.clamp(-1.0, 1.0) as f64 * 2.0);
    for chord in chords {
        if chord.len() < 2 {
            continue;
        }
        let mut downward = o.downward;
        if o.alternate && chord_number % 2 == 1 {
            downward = !downward;
        }
        chord_number += 1;
        let count = chord.len();
        let total = o.spread as f64 * (count - 1) as f64;
        for k in 0..count {
            let i = chord[if downward { count - 1 - k } else { k }] as usize;
            let x = k as f64 / (count - 1) as f64;
            let offset = (total * x.powf(exponent)).round() as i64;
            let offset = offset.max(0);
            let n = &mut pattern.notes.edit()[i];
            let end = n.start + n.length;
            n.start += offset;
            if o.keep_ends {
                n.length = n.length.min(10).max(end - n.start);
            }
            n.velocity = (n.velocity + o.velocity_step * k as f32).clamp(0.0, 1.0);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArpDirection {
    Up,
    Down,
    UpDown,
    DownUp,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArpeggiateOptions {
    /// time between arpeggio notes
    pub step: i64,
    /// fraction of the step each note sounds (0.05..1)
    pub gate: f32,
    pub direction: ArpDirection,
    /// 1..4
    pub octaves: i32,
}

impl Default for ArpeggiateOptions {
    fn default() -> Self {
        Self { step: lynx_core::song::meter::TICKS_PER_STEP, gate: 0.8, direction: ArpDirection::Up, octaves: 1 }
    }
}

/// Replaces each chord (and, with more than one octave, each single note) by a run over its span. Returns the new
/// notes' indices (not re-sorted).
pub fn arpeggiate(pattern: &mut Pattern, indices: &[i32], o: &ArpeggiateOptions) -> Vec<i32> {
    let step = o.step.max(1);
    let octaves = o.octaves.clamp(1, 4);
    let note_length = ((step as f64 * o.gate.clamp(0.05, 1.0) as f64).round() as i64).max(1);
    let mut doomed = Vec::new();
    let mut created = Vec::new();
    for chord in chords_of(pattern, indices) {
        if chord.len() < 2 && octaves == 1 {
            continue;
        }
        let mut base = Vec::new();
        let mut span = 0;
        for &i in &chord {
            let n = &pattern.notes[i as usize];
            base.push(n.clone());
            span = span.max(n.length);
            doomed.push(i);
        }
        let mut run = Vec::new();
        for oct in 0..octaves {
            for n in &base {
                if n.key + 12 * oct <= 127 {
                    let mut n = n.clone();
                    n.key += 12 * oct;
                    run.push(n);
                }
            }
        }
        let mut down = run.clone();
        down.reverse();
        let sequence = match o.direction {
            ArpDirection::Down => down,
            ArpDirection::UpDown => {
                let mut s = run.clone();
                if down.len() > 2 {
                    s.extend_from_slice(&down[1..down.len() - 1]);
                }
                s
            }
            ArpDirection::DownUp => {
                let mut s = down.clone();
                if run.len() > 2 {
                    s.extend_from_slice(&run[1..run.len() - 1]);
                }
                s
            }
            ArpDirection::Up => run,
        };
        if sequence.is_empty() {
            continue;
        }
        let start = base[0].start;
        let mut t = 0;
        let mut k = 0usize;
        while t < span {
            let mut n = sequence[k % sequence.len()].clone();
            n.start = start + t;
            n.length = note_length.min(span - t);
            created.push(n);
            t += step;
            k += 1;
        }
    }
    doomed.sort();
    for &i in doomed.iter().rev() {
        pattern.notes.edit().remove(i as usize);
    }
    let base = pattern.notes.size() as i32;
    pattern.notes.edit().extend(created);
    (0..(pattern.notes.size() as i32 - base)).map(|k| base + k).collect()
}

/// Horizontal: mirrors the notes in time inside their span. Vertical: mirrors the keys around the middle of their
/// range. With `preserve_starts` the horizontal flip mirrors the start times between the first and the last start.
pub fn flip(pattern: &mut Pattern, indices: &[i32], horizontal: bool, vertical: bool, preserve_starts: bool) {
    let targets = valid_sorted(pattern, indices.to_vec());
    if targets.is_empty() {
        return;
    }
    let mut from = i64::MAX;
    let mut to = i64::MIN;
    let mut last_start = i64::MIN;
    let mut low = 127;
    let mut high = 0;
    for &i in &targets {
        let n = &pattern.notes[i as usize];
        from = from.min(n.start);
        to = to.max(n.start + n.length);
        last_start = last_start.max(n.start);
        low = low.min(n.key);
        high = high.max(n.key);
    }
    for &i in &targets {
        let n = &mut pattern.notes.edit()[i as usize];
        if horizontal {
            n.start = if preserve_starts { last_start - (n.start - from) } else { from + (to - (n.start + n.length)) }.max(0);
        }
        if vertical {
            n.key = (low + high - n.key).clamp(0, 127);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RepeatOptions {
    pub rate: i64,
    pub gate: f32,
    pub decay: f32,
    /// semitones added at each repeat
    pub pitch_step: i32,
}

impl Default for RepeatOptions {
    fn default() -> Self {
        Self { rate: lynx_core::song::meter::TICKS_PER_STEP, gate: 0.5, decay: 0.9, pitch_step: 0 }
    }
}

pub fn repeat_notes(pattern: &mut Pattern, indices: &[i32], o: &RepeatOptions) -> Vec<i32> {
    let rate = o.rate.max(1);
    let targets = valid_sorted(pattern, indices.to_vec());
    let mut added = Vec::new();
    for &i in &targets {
        let n = pattern.notes[i as usize].clone();
        let end = n.start + n.length;
        let gate = ((rate as f64 * o.gate.clamp(0.05, 1.0) as f64).round() as i64).max(1);
        let mut velocity = n.velocity;
        let mut k = 1;
        let mut t = n.start + rate;
        while t < end {
            velocity *= o.decay.clamp(0.0, 1.5);
            let mut copy = n.clone();
            copy.start = t;
            copy.length = gate.min(end - t);
            copy.velocity = velocity.clamp(0.0, 1.0);
            copy.key = (n.key + k * o.pitch_step).clamp(0, 127);
            added.push(copy);
            t += rate;
            k += 1;
        }
        pattern.notes.edit()[i as usize].length = gate.min(n.length);
    }
    let mut out = targets;
    let base = pattern.notes.size() as i32;
    pattern.notes.edit().extend(added);
    for k in 0..(pattern.notes.size() as i32 - base) {
        out.push(base + k);
    }
    out
}

// --- selection helpers ------------------------------------------------------------------------------------------------

pub fn select_by_velocity(pattern: &Pattern, indices: &[i32], low: f32, high: f32) -> Vec<i32> {
    valid_sorted(pattern, indices.to_vec())
        .into_iter()
        .filter(|&i| {
            let v = pattern.notes[i as usize].velocity;
            v >= low - 1.0e-6 && v <= high + 1.0e-6
        })
        .collect()
}

pub fn select_loudest(pattern: &Pattern, indices: &[i32], fraction: f32, loudest: bool) -> Vec<i32> {
    let mut list = valid_sorted(pattern, indices.to_vec());
    if list.is_empty() {
        return list;
    }
    list.sort_by(|&a, &b| {
        let (va, vb) = (pattern.notes[a as usize].velocity, pattern.notes[b as usize].velocity);
        if loudest { vb.total_cmp(&va) } else { va.total_cmp(&vb) }
    });
    let keep = ((list.len() as f64 * fraction.clamp(0.0, 1.0) as f64).round() as usize).max(1);
    list.truncate(keep.min(list.len()));
    list.sort();
    list
}

pub fn invert_selection(all: &[i32], selected: &[i32]) -> Vec<i32> {
    let mut a = all.to_vec();
    a.sort();
    a.dedup();
    let mut b = selected.to_vec();
    b.sort();
    let set: HashSet<i32> = b.drain(..).collect();
    a.into_iter().filter(|i| !set.contains(i)).collect()
}

pub fn select_by_colour(pattern: &Pattern, indices: &[i32], colour: i32) -> Vec<i32> {
    valid_sorted(pattern, indices.to_vec()).into_iter().filter(|&i| pattern.notes[i as usize].colour == colour).collect()
}

fn in_time_order(pattern: &Pattern, indices: &[i32]) -> Vec<i32> {
    let mut list = valid_sorted(pattern, indices.to_vec());
    list.sort_by(|&a, &b| {
        let (na, nb) = (&pattern.notes[a as usize], &pattern.notes[b as usize]);
        na.start.cmp(&nb.start).then(na.key.cmp(&nb.key))
    });
    list
}

pub fn select_odd(pattern: &Pattern, indices: &[i32]) -> Vec<i32> {
    let list = in_time_order(pattern, indices);
    let mut out: Vec<i32> = list.iter().step_by(2).copied().collect();
    out.sort();
    out
}

/// A small deterministic generator (the same seed gives the same result everywhere).
pub struct Random {
    state: u32,
}

impl Random {
    pub fn new(seed: u32) -> Self {
        Self { state: seed.wrapping_mul(2654435761).wrapping_add(0x6d2b79f5) }
    }

    /// 0..1
    pub fn next(&mut self) -> f32 {
        self.state = self.state.wrapping_add(0x6d2b79f5);
        let mut t = self.state;
        t = (t ^ (t >> 15)).wrapping_mul(t | 1);
        t ^= t.wrapping_add((t ^ (t >> 7)).wrapping_mul(t | 61));
        ((t ^ (t >> 14)) as f32) / (u32::MAX as f32)
    }
}

pub fn select_random(pattern: &Pattern, indices: &[i32], fraction: f32, seed: u32) -> Vec<i32> {
    let mut random = Random::new(seed);
    let f = fraction.clamp(0.0, 1.0);
    valid_sorted(pattern, indices.to_vec()).into_iter().filter(|_| random.next() < f).collect()
}

pub fn select_muted(pattern: &Pattern, indices: &[i32]) -> Vec<i32> {
    valid_sorted(pattern, indices.to_vec()).into_iter().filter(|&i| pattern.notes[i as usize].muted).collect()
}

pub fn select_overlapping(pattern: &Pattern, indices: &[i32]) -> Vec<i32> {
    let list = in_time_order(pattern, indices);
    let mut reach: HashMap<i32, i64> = HashMap::new();
    let mut out = Vec::new();
    for i in list {
        let n = &pattern.notes[i as usize];
        match reach.get_mut(&n.key) {
            Some(end) if n.start < *end => {
                out.push(i);
                *end = (*end).max(n.start + n.length);
            }
            _ => {
                reach.insert(n.key, n.start + n.length);
            }
        }
    }
    out.sort();
    out
}

pub fn select_stacked(pattern: &Pattern, indices: &[i32]) -> Vec<i32> {
    let list = in_time_order(pattern, indices);
    let mut out = Vec::new();
    for a in 0..list.len() {
        let n = &pattern.notes[list[a] as usize];
        for b in 0..list.len() {
            if a == b {
                continue;
            }
            let o = &pattern.notes[list[b] as usize];
            if o.key != n.key || o.start > n.start || (o.start + o.length) < (n.start + n.length) {
                continue;
            }
            let same = o.start == n.start && (o.start + o.length) == (n.start + n.length);
            if !same || b < a {
                out.push(list[a]);
                break;
            }
        }
    }
    out.sort();
    out
}

fn next_group(pattern: &Pattern) -> i32 {
    pattern.notes.iter().map(|n| n.group).max().unwrap_or(0) + 1
}

pub fn group_notes(pattern: &mut Pattern, indices: &[i32]) {
    let list = valid_sorted(pattern, indices.to_vec());
    if list.len() < 2 {
        return;
    }
    let id = next_group(pattern);
    for i in list {
        pattern.notes.edit()[i as usize].group = id;
    }
}

pub fn ungroup_notes(pattern: &mut Pattern, indices: &[i32]) {
    for i in valid_sorted(pattern, indices.to_vec()) {
        pattern.notes.edit()[i as usize].group = 0;
    }
}

pub fn group_chance(pattern: &mut Pattern, indices: &[i32], play_one: bool) {
    let list = valid_sorted(pattern, indices.to_vec());
    if list.len() < 2 {
        return;
    }
    let mut id = 1;
    for n in pattern.notes.iter() {
        id = id.max(n.chance_group + 1);
    }
    for i in list {
        let n = &mut pattern.notes.edit()[i as usize];
        n.chance_group = id;
        n.chance_one = play_one;
        n.chance = 1.0;
    }
}

pub fn ungroup_chance(pattern: &mut Pattern, indices: &[i32]) {
    for i in valid_sorted(pattern, indices.to_vec()) {
        let n = &mut pattern.notes.edit()[i as usize];
        n.chance_group = 0;
        n.chance_one = false;
    }
}

/// The notes of `index`'s group (same channel), or just it when it is in no group.
pub fn group_of(pattern: &Pattern, index: i32) -> Vec<i32> {
    let Some(i) = usize::try_from(index).ok().filter(|&i| i < pattern.notes.size()) else { return Vec::new() };
    let n = &pattern.notes[i];
    if n.group == 0 {
        return vec![index];
    }
    (0..pattern.notes.size() as i32)
        .filter(|&i| {
            let o = &pattern.notes[i as usize];
            o.group == n.group && o.channel == n.channel
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(start: i64, length: i64, key: i32, velocity: f32) -> Note {
        Note { start, length, key, velocity, ..Note::default() }
    }

    fn patterned(notes: Vec<Note>) -> Pattern {
        let mut p = Pattern::default();
        p.notes.edit().extend(notes);
        p
    }

    #[test]
    fn valid_sorted_drops_bad_indices() {
        let p = patterned(vec![note(0, 1, 60, 0.5), note(0, 1, 61, 0.5)]);
        assert_eq!(valid_sorted(&p, vec![1, -1, 1, 0, 9]), vec![0, 1]);
    }

    #[test]
    fn chords_group_by_start_and_channel() {
        let mut p = patterned(vec![note(0, 10, 64, 0.5), note(0, 10, 60, 0.5), note(10, 10, 60, 0.5)]);
        p.notes.edit()[2].channel = 1;
        p.notes.edit().push(note(0, 10, 62, 0.5));
        p.notes.edit()[3].channel = 1;
        let chords = chords_of(&p, &[0, 1, 2, 3]);
        assert_eq!(chords.len(), 3);
        assert_eq!(chords[0], vec![1, 0], "low key first");
        assert_eq!(chords[1], vec![3]);
        assert_eq!(chords[2], vec![2]);
    }

    #[test]
    fn strum_offsets_by_spread_and_curve() {
        let mut p = patterned(vec![note(0, 100, 60, 0.5), note(0, 100, 64, 0.5), note(0, 100, 67, 0.5)]);
        strum(&mut p, &[0, 1, 2], &StrumOptions { spread: 10, keep_ends: true, velocity_step: 0.1, ..StrumOptions::default() });
        assert_eq!((p.notes[0].start, p.notes[1].start, p.notes[2].start), (0, 10, 20));
        assert_eq!(p.notes[2].velocity, 0.7);
        assert!(p.notes[2].length < 100, "keep ends shortens the later notes");
    }

    #[test]
    fn strum_down_and_alternate() {
        let mut p = patterned(vec![note(0, 50, 60, 0.5), note(0, 50, 64, 0.5)]);
        strum(&mut p, &[0, 1], &StrumOptions { spread: 10, downward: true, ..StrumOptions::default() });
        assert_eq!(p.notes[1].start, 0);
        assert_eq!(p.notes[0].start, 10);
    }

    #[test]
    fn arpeggiate_replaces_the_chord_with_a_run() {
        let mut p = patterned(vec![note(0, 60, 60, 0.5), note(0, 60, 64, 0.5)]);
        let added = arpeggiate(&mut p, &[0, 1], &ArpeggiateOptions { step: 20, gate: 0.5, direction: ArpDirection::Up, octaves: 1 });
        assert_eq!(p.notes.size(), 3);
        assert_eq!(added, vec![0, 1, 2]);
        assert_eq!((p.notes[0].start, p.notes[1].start, p.notes[2].start), (0, 20, 40));
        assert_eq!((p.notes[0].key, p.notes[1].key, p.notes[2].key), (60, 64, 60));
        assert_eq!(p.notes[0].length, 10);
    }

    #[test]
    fn arpeggiate_up_down_does_not_repeat_the_ends() {
        let mut p = patterned(vec![note(0, 60, 60, 0.5), note(0, 60, 64, 0.5), note(0, 60, 67, 0.5)]);
        arpeggiate(&mut p, &[0, 1, 2], &ArpeggiateOptions { step: 10, gate: 1.0, direction: ArpDirection::UpDown, octaves: 1 });
        let keys: Vec<i32> = p.notes.iter().map(|n| n.key).collect();
        assert_eq!(&keys[..5], &[60, 64, 67, 64, 60]);
    }

    #[test]
    fn flip_mirrors_time_and_keys() {
        let mut p = patterned(vec![note(0, 10, 60, 0.5), note(20, 10, 64, 0.5)]);
        flip(&mut p, &[0, 1], true, true, false);
        assert_eq!((p.notes[0].start, p.notes[1].start), (20, 0), "mirrored inside the span");
        assert_eq!((p.notes[0].key, p.notes[1].key), (64, 60), "keys mirrored around the middle");
        let mut p = patterned(vec![note(0, 10, 60, 0.5), note(20, 10, 64, 0.5)]);
        flip(&mut p, &[0, 1], true, false, true);
        assert_eq!((p.notes[0].start, p.notes[1].start), (20, 0));
    }

    #[test]
    fn repeat_adds_copies_inside_the_note() {
        let mut p = patterned(vec![note(0, 100, 60, 0.8)]);
        let out = repeat_notes(&mut p, &[0], &RepeatOptions { rate: 25, gate: 0.5, decay: 0.5, pitch_step: 2 });
        assert_eq!(out, vec![0, 1, 2, 3]);
        assert_eq!(p.notes[0].length, 13, "the original is gated too");
        assert_eq!(p.notes[1].start, 25);
        assert_eq!(p.notes[1].key, 62);
        assert_eq!(p.notes[1].velocity, 0.4);
        assert_eq!(p.notes[2].velocity, 0.2);
        assert_eq!(p.notes[3].start, 75);
        assert_eq!(p.notes[3].length, 13);
    }

    #[test]
    fn selection_helpers() {
        let p = patterned(vec![note(0, 10, 60, 0.2), note(5, 10, 60, 0.9), note(20, 10, 62, 0.5)]);
        assert_eq!(select_by_velocity(&p, &[0, 1, 2], 0.5, 1.0), vec![1, 2]);
        assert_eq!(select_loudest(&p, &[0, 1, 2], 0.5, true), vec![1, 2], "the loudest half, in index order");
        assert_eq!(select_loudest(&p, &[0, 1, 2], 0.5, false), vec![0, 2]);
        assert_eq!(invert_selection(&[0, 1, 2, 3], &[1, 3]), vec![0, 2]);
        assert_eq!(select_odd(&p, &[0, 1, 2]), vec![0, 2], "every other in time order");
        assert_eq!(select_overlapping(&p, &[0, 1, 2]), vec![1]);
        let mut m = p.clone();
        m.notes.edit()[2].muted = true;
        assert_eq!(select_muted(&m, &[0, 1, 2]), vec![2]);
        let stacked = patterned(vec![note(0, 20, 60, 0.5), note(5, 5, 60, 0.5), note(0, 20, 60, 0.5)]);
        assert_eq!(select_stacked(&stacked, &[0, 1, 2]), vec![1, 2], "the later duplicate only");
        let random = select_random(&p, &[0, 1, 2], 1.0, 7);
        assert_eq!(random, vec![0, 1, 2]);
        assert!(select_random(&p, &[0, 1, 2], 0.0, 7).is_empty());
        assert_eq!(select_random(&p, &[0, 1, 2], 0.5, 7), select_random(&p, &[0, 1, 2], 0.5, 7), "deterministic");
        assert_eq!(select_by_colour(&p, &[0, 1, 2], 0), vec![0, 1, 2]);
    }

    #[test]
    fn groups_bring_their_members() {
        let mut p = patterned(vec![note(0, 10, 60, 0.5), note(0, 10, 64, 0.5), note(0, 10, 67, 0.5)]);
        group_notes(&mut p, &[0, 1]);
        assert_eq!(group_of(&p, 0), vec![0, 1]);
        assert_eq!(group_of(&p, 2), vec![2]);
        ungroup_notes(&mut p, &[0]);
        assert_eq!(group_of(&p, 0), vec![0]);
        group_chance(&mut p, &[0, 1], true);
        assert_eq!(p.notes[0].chance_group, p.notes[1].chance_group);
        assert!(p.notes[0].chance_one);
        assert_eq!(p.notes[0].chance, 1.0);
        ungroup_chance(&mut p, &[0]);
        assert_eq!((p.notes[0].chance_group, p.notes[0].chance_one), (0, false));
        assert_eq!(group_of(&p, 99), Vec::<i32>::new());
    }
}

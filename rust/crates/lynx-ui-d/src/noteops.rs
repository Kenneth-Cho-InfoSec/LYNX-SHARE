//! The Piano roll's note editing operations. Port of `src/core/NoteEdit.{h,cpp}`'s note half and the
//! note group helpers of `src/core/NoteTools.cpp` (`groupOf`, `regroup`). They work on `Pattern` and
//! indices into `Pattern::notes`, with no JUCE.

use std::collections::{BTreeMap, BTreeSet};

use lynx_core::song::pattern::Pattern;
use lynx_core::song::{Meter, Note};
use lynx_core::notecurves::{self, NoteCurveLane};

fn valid(p: &Pattern, i: usize) -> bool {
    i < p.notes.size()
}

/// Sorts the notes by start and updates `tracked` (indices) to their new positions.
pub fn sort_tracking(pattern: &mut Pattern, tracked: &mut [usize]) {
    let notes = pattern.notes.edit();
    let mut order: Vec<usize> = (0..notes.len()).collect();
    order.sort_by_key(|&i| notes[i].start);
    let mut new_index = vec![0usize; notes.len()];
    let mut sorted = Vec::with_capacity(notes.len());
    for (j, &i) in order.iter().enumerate() {
        new_index[i] = j;
        sorted.push(notes[i].clone());
    }
    *notes = sorted;
    for i in tracked {
        if *i < new_index.len() {
            *i = new_index[*i];
        }
    }
}

/// Removes the notes at the given indices (in any order, duplicates ignored).
pub fn remove(pattern: &mut Pattern, mut indices: Vec<usize>) {
    indices.sort_unstable();
    indices.dedup();
    for i in indices.into_iter().rev() {
        if valid(pattern, i) {
            pattern.notes.erase(i);
        }
    }
}

/// Copies of the notes at the given indices, in start order.
pub fn copy(pattern: &Pattern, indices: &[usize]) -> Vec<Note> {
    let mut out: Vec<Note> = indices.iter().filter_map(|&i| pattern.notes.get(i).cloned()).collect();
    out.sort_by_key(|n| n.start);
    out
}

/// Appends `notes` shifted by `offset` ticks; `channel >= 0` forces the channel. Returns the new indices.
pub fn paste(pattern: &mut Pattern, notes: &[Note], offset: i64, channel: i32) -> Vec<usize> {
    let mut added = Vec::with_capacity(notes.len());
    for n in notes {
        let mut n = n.clone();
        n.start = (n.start + offset).max(0);
        if channel >= 0 {
            n.channel = channel;
        }
        added.push(pattern.notes.size());
        pattern.notes.push(n);
    }
    added
}

/// Start of the first note and end of the last (0, 0 if empty).
pub fn span(notes: &[Note]) -> (i64, i64) {
    if notes.is_empty() {
        return (0, 0);
    }
    let start = notes.iter().map(|n| n.start).min().unwrap_or(0);
    let end = notes.iter().map(|n| n.start + n.length).max().unwrap_or(0);
    (start, end)
}

/// Duplicates the notes right after themselves, the offset being the span rounded up to `grid`.
pub fn duplicate(pattern: &mut Pattern, indices: &[usize], grid: i64) -> Vec<usize> {
    let notes = copy(pattern, indices);
    if notes.is_empty() {
        return Vec::new();
    }
    let (start, end) = span(&notes);
    let grid = grid.max(1);
    let offset = grid.max((end - start + grid - 1) / grid * grid);
    paste(pattern, &notes, offset, -1)
}

/// FL's Ctrl+B: the copy goes whole bars later (the selection's span rounded up to bars).
pub fn duplicate_bars(pattern: &mut Pattern, indices: &[usize], meter: Meter) -> Vec<usize> {
    duplicate(pattern, indices, meter.bar())
}

/// Rounds the notes' start to the nearest multiple of `grid` (length kept).
pub fn quantize(pattern: &mut Pattern, indices: &[usize], grid: i64) {
    let grid = grid.max(1);
    for &i in indices {
        if let Some(n) = pattern.notes.edit().get_mut(i) {
            n.start = (n.start + grid / 2) / grid * grid;
        }
    }
}

/// Rounds start and end to the nearest multiple of `grid` (the length stays at least one grid unit).
pub fn quantize_full(pattern: &mut Pattern, indices: &[usize], grid: i64) {
    let grid = grid.max(1);
    for &i in indices {
        if let Some(n) = pattern.notes.edit().get_mut(i) {
            let end = (n.start + n.length + grid / 2) / grid * grid;
            n.start = (n.start + grid / 2) / grid * grid;
            n.length = grid.max(end - n.start);
        }
    }
}

/// Moves the notes by (`delta_ticks`, `delta_keys`), clamping so none leaves `[0, ...)` / `[0, 127]`.
/// Returns the offset actually applied.
pub fn move_notes(pattern: &mut Pattern, indices: &[usize], delta_ticks: i64, delta_keys: i32) -> (i64, i32) {
    let mut min_start = i64::MAX;
    let mut min_key = 127;
    let mut max_key = 0;
    for &i in indices {
        if let Some(n) = pattern.notes.get(i) {
            min_start = min_start.min(n.start);
            min_key = min_key.min(n.key);
            max_key = max_key.max(n.key);
        }
    }
    if min_start == i64::MAX {
        return (0, 0);
    }
    let dt = delta_ticks.max(-min_start);
    let dk = delta_keys.clamp(-min_key, 127 - max_key);
    for &i in indices {
        if let Some(n) = pattern.notes.edit().get_mut(i) {
            n.start += dt;
            n.key += dk;
        }
    }
    (dt, dk)
}

/// Splits note `index` at `tick` when it is strictly inside. Returns the tail's index, or None.
pub fn split(pattern: &mut Pattern, index: usize, tick: i64) -> Option<usize> {
    if !valid(pattern, index) {
        return None;
    }
    let n = pattern.notes.get(index)?.clone();
    if tick <= n.start || tick >= n.start + n.length {
        return None;
    }
    let mut tail = n.clone();
    tail.start = tick;
    tail.length = n.start + n.length - tick;
    tail.slide = false;
    tail.porta = false;
    if n.curves.has() {
        tail.curves = notecurves::slice(&n.curves, (tick - n.start) as f64, n.length as f64);
        pattern.notes.edit()[index].curves = notecurves::slice(&n.curves, 0.0, (tick - n.start) as f64);
    }
    pattern.notes.edit()[index].length = tick - n.start;
    let tail_index = pattern.notes.size();
    pattern.notes.push(tail);
    Some(tail_index)
}

/// Chop to grid: cuts every note at each multiple of `grid` inside it. Returns all pieces.
pub fn chop(pattern: &mut Pattern, indices: &[usize], grid: i64) -> Vec<usize> {
    let grid = grid.max(1);
    let mut pieces = Vec::new();
    for &i in indices {
        if !valid(pattern, i) {
            continue;
        }
        pieces.push(i);
        let mut current = i;
        let start = pattern.notes.get(i).map(|n| n.start).unwrap_or(0);
        let end = start + pattern.notes.get(i).map(|n| n.length).unwrap_or(0);
        let mut t = (start / grid + 1) * grid;
        while t < end {
            match split(pattern, current, t) {
                Some(tail) => {
                    current = tail;
                    pieces.push(tail);
                }
                None => break,
            }
            t += grid;
        }
    }
    pieces
}

fn curve_base(n: &Note, lane: NoteCurveLane) -> f32 {
    match lane {
        NoteCurveLane::Pitch => 0.0,
        NoteCurveLane::Timbre => n.mod_x,
        NoteCurveLane::Pressure => ((n.mod_y - 0.5) * 2.0).clamp(0.0, 1.0),
    }
}

/// A joined note keeps both notes' curves: from the second note's start on, its own curve.
fn join_curves(k: &mut Note, n: &Note) {
    if !k.curves.has() && !n.curves.has() {
        return;
    }
    let off = (n.start - k.start) as f64;
    let mut joined = k.curves.get().cloned().unwrap_or_default();
    for lane in [NoteCurveLane::Pitch, NoteCurveLane::Timbre, NoteCurveLane::Pressure] {
        let from: Vec<_> = n.curves.lane(lane).clone();
        if from.is_empty() && joined.lane(lane).is_empty() {
            continue;
        }
        let base_k = curve_base(k, lane);
        let base_n = curve_base(n, lane);
        let held = joined.value_at(lane, off, base_k);
        let to = joined.lane_mut(lane);
        if to.is_empty() {
            to.push(notecurves::NoteCurvePoint { tick: 0.0, value: base_k });
        }
        to.retain(|q| (q.tick as f64) < off);
        to.push(notecurves::NoteCurvePoint { tick: (off - 1.0).max(0.0) as f32, value: held });
        if from.is_empty() {
            to.push(notecurves::NoteCurvePoint { tick: off as f32, value: base_n });
        }
        for q in from {
            to.push(notecurves::NoteCurvePoint { tick: (off + q.tick as f64) as f32, value: q.value });
        }
    }
    k.curves.set(joined);
}

/// Join: merges notes of the same channel and key that touch or overlap. Returns how many were removed.
pub fn join(pattern: &mut Pattern, indices: &[usize]) -> usize {
    let mut order: Vec<usize> = indices.iter().copied().filter(|&i| valid(pattern, i)).collect();
    order.sort_unstable();
    order.dedup();
    order.sort_by_key(|&i| {
        let n = &pattern.notes[i];
        (n.channel, n.key, n.start)
    });
    let mut doomed = Vec::new();
    let mut keeper: Option<usize> = None;
    for i in order {
        if let Some(k) = keeper {
            let (kn, nn) = (&pattern.notes[k], &pattern.notes[i]);
            if kn.channel == nn.channel && kn.key == nn.key && nn.start <= kn.start + kn.length {
                let n = pattern.notes[i].clone();
                let kk = &mut pattern.notes.edit()[k];
                join_curves(kk, &n);
                kk.length = (kk.start + kk.length).max(n.start + n.length) - kk.start;
                doomed.push(i);
                continue;
            }
        }
        keeper = Some(i);
    }
    let count = doomed.len();
    remove(pattern, doomed);
    count
}

/// Legato: each note lasts until the next later start among the given notes (per channel).
pub fn legato(pattern: &mut Pattern, indices: &[usize]) {
    let mut starts: BTreeMap<i32, BTreeSet<i64>> = BTreeMap::new();
    for &i in indices {
        if let Some(n) = pattern.notes.get(i) {
            starts.entry(n.channel).or_default().insert(n.start);
        }
    }
    for &i in indices {
        if let Some(n) = pattern.notes.edit().get_mut(i) {
            if let Some(next) = starts.get(&n.channel).and_then(|s| s.range((n.start + 1)..).next()) {
                n.length = *next - n.start;
            }
        }
    }
}

/// Shrink to grid: every length becomes one grid unit.
pub fn shrink_to_grid(pattern: &mut Pattern, indices: &[usize], grid: i64) {
    let grid = grid.max(1);
    for &i in indices {
        if let Some(n) = pattern.notes.edit().get_mut(i) {
            n.length = grid;
        }
    }
}

/// Rotate within the bars the notes start in.
pub fn rotate(pattern: &mut Pattern, indices: &[usize], grid: i64, bar: i64, steps: i32) {
    let grid = grid.max(1);
    let bar = bar.max(1);
    let mut first = i64::MAX;
    let mut last = -1;
    for &i in indices {
        if let Some(n) = pattern.notes.get(i) {
            first = first.min(n.start);
            last = last.max(n.start);
        }
    }
    if last < 0 {
        return;
    }
    let from = first / bar * bar;
    let span = (last / bar + 1) * bar - from;
    for &i in indices {
        if let Some(n) = pattern.notes.edit().get_mut(i) {
            let shifted = (n.start - from + steps as i64 * grid) % span;
            n.start = from + if shifted < 0 { shifted + span } else { shifted };
        }
    }
}

/// `Shift` (or no Shift with "Monophonic painting").
pub fn monophonic_paint(shift_down: bool, monophonic_option: bool) -> bool {
    shift_down != monophonic_option
}

/// The notes of a group (FL's note groups), or just this note when it is in none.
pub fn group_of(pattern: &Pattern, index: usize) -> Vec<usize> {
    let Some(n) = pattern.notes.get(index) else { return Vec::new() };
    if n.group == 0 {
        return vec![index];
    }
    (0..pattern.notes.size())
        .filter(|&i| {
            let o = &pattern.notes[i];
            o.group == n.group && o.channel == n.channel
        })
        .collect()
}

fn next_group(pattern: &Pattern) -> i32 {
    pattern.notes.iter().map(|n| n.group).max().unwrap_or(0) + 1
}

/// Gives copies of grouped notes groups of their own.
pub fn regroup(pattern: &mut Pattern, indices: &[usize]) {
    let mut renamed: BTreeMap<i32, i32> = BTreeMap::new();
    let mut next = next_group(pattern);
    let mut sorted: Vec<usize> = indices.iter().copied().filter(|&i| valid(pattern, i)).collect();
    sorted.sort_unstable();
    sorted.dedup();
    for &i in &sorted {
        let g = pattern.notes[i].group;
        if g == 0 {
            continue;
        }
        let entry = *renamed.entry(g).or_insert_with(|| {
            let v = next;
            next += 1;
            v
        });
        pattern.notes.edit()[i].group = entry;
    }
    let mut renamed_chance: BTreeMap<i32, i32> = BTreeMap::new();
    let mut next_chance = pattern.notes.iter().map(|n| n.chance_group + 1).max().unwrap_or(1);
    for &i in &sorted {
        let g = pattern.notes[i].chance_group;
        if g == 0 {
            continue;
        }
        let entry = *renamed_chance.entry(g).or_insert_with(|| {
            let v = next_chance;
            next_chance += 1;
            v
        });
        pattern.notes.edit()[i].chance_group = entry;
    }
}

/// The end of the last note (Start + at least 1 tick of length).
pub fn notes_end(pattern: &Pattern) -> i64 {
    pattern
        .notes
        .iter()
        .chain(pattern.auto_notes.iter())
        .map(|n| n.start + n.length.max(1))
        .max()
        .unwrap_or(0)
}

/// An edit took the notes past a set length: grow it to whole bars (RackOps `growSetLengthToNotes`).
pub fn grow_set_length_to_notes(pattern: &mut Pattern, end_before: i64, bar_ticks: i64) -> bool {
    if pattern.set_length() <= 0 || bar_ticks <= 0 {
        return false;
    }
    let end = notes_end(pattern);
    if end <= pattern.length_ticks || (end <= end_before && !pattern.track_clip) {
        return false;
    }
    if pattern.markers.iter().any(|m| m.action == lynx_core::song::Marker::PATTERN_LENGTH) {
        return false;
    }
    pattern.length_ticks = (end + bar_ticks - 1) / bar_ticks * bar_ticks;
    true
}

/// The note properties a click remembers and the next drawn note takes (core/NoteEdit.h NoteTemplate).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NoteTemplate {
    pub velocity: f32,
    pub pan: f32,
    pub release: f32,
    pub fine_pitch: f32,
    pub mod_x: f32,
    pub mod_y: f32,
}

impl Default for NoteTemplate {
    fn default() -> Self {
        let n = Note::default();
        Self { velocity: n.velocity, pan: n.pan, release: n.release, fine_pitch: n.fine_pitch, mod_x: n.mod_x, mod_y: n.mod_y }
    }
}

impl NoteTemplate {
    pub fn take_from(&mut self, n: &Note) {
        self.velocity = n.velocity;
        self.pan = n.pan;
        self.release = n.release;
        self.fine_pitch = n.fine_pitch;
        self.mod_x = n.mod_x;
        self.mod_y = n.mod_y;
    }

    pub fn apply_to(&self, n: &mut Note) {
        n.velocity = self.velocity;
        n.pan = self.pan;
        n.release = self.release;
        n.fine_pitch = self.fine_pitch;
        n.mod_x = self.mod_x;
        n.mod_y = self.mod_y;
    }
}

/// FL's Alt+wheel with nothing selected: the note of `candidates` nearest to the mouse at (tick, key),
/// measured in pixels to the note's rectangle; −1 when there are none.
pub fn nearest_note(
    notes: &[Note],
    candidates: &[i32],
    tick: f64,
    key: i32,
    pixels_per_tick: f64,
    row_height: f64,
) -> i32 {
    let mut best = -1;
    let mut best_distance = 0.0;
    for &i in candidates {
        if i < 0 || i as usize >= notes.len() {
            continue;
        }
        let n = &notes[i as usize];
        let dx = (n.start as f64 - tick).max(tick - (n.start + n.length) as f64).max(0.0) * pixels_per_tick;
        let dy = (n.key - key).abs() as f64 * row_height;
        let d = dx * dx + dy * dy;
        if best < 0 || d < best_distance {
            best = i;
            best_distance = d;
        }
    }
    best
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrow {
    Up,
    Down,
    Left,
    Right,
}

/// FL's editor arrow keys on a selection: Shift+Up/Down = a semitone, Ctrl+Up/Down = an octave,
/// Shift+Left/Right = one grid step. Plain arrows act like Shift (a LYNX extra).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ArrowMove {
    pub handled: bool,
    pub keys: i32,
    pub grid_steps: i32,
}

pub fn arrow_move(arrow: Arrow, ctrl: bool, shift: bool, alt: bool) -> ArrowMove {
    if alt {
        return ArrowMove::default();
    }
    if matches!(arrow, Arrow::Up | Arrow::Down) {
        if ctrl && shift {
            return ArrowMove::default();
        }
        let sign = if arrow == Arrow::Up { 1 } else { -1 };
        return ArrowMove { handled: true, keys: sign * if ctrl { 12 } else { 1 }, grid_steps: 0 };
    }
    if ctrl {
        return ArrowMove::default();
    }
    ArrowMove { handled: true, keys: 0, grid_steps: if arrow == Arrow::Right { 1 } else { -1 } }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pattern() -> Pattern {
        let mut p = Pattern::default();
        for (i, (start, key, length)) in [(0, 60, 100), (100, 62, 100), (200, 64, 100)].into_iter().enumerate() {
            p.notes.push(Note { start, key, length, channel: i as i32 % 2, ..Default::default() });
        }
        p
    }

    #[test]
    fn remove_copy_paste() {
        let mut p = pattern();
        remove(&mut p, vec![2, 0, 0]);
        assert_eq!(p.notes.size(), 1);
        assert_eq!(p.notes[0].key, 62);
        let c = copy(&p, &[0]);
        assert_eq!(c.len(), 1);
        let added = paste(&mut p, &c, 50, 7);
        assert_eq!(added, vec![1]);
        assert_eq!(p.notes[1].start, 150);
        assert_eq!(p.notes[1].channel, 7);
    }

    #[test]
    fn quantize_and_move() {
        let mut p = pattern();
        quantize(&mut p, &[1], 64);
        assert_eq!(p.notes[1].start, 128);
        let (dt, dk) = move_notes(&mut p, &[0, 1], -1000, 10);
        assert_eq!(dt, 0); // the first note is already at 0
        assert_eq!(dk, 10);
        assert_eq!(p.notes[0].key, 70);
    }

    #[test]
    fn split_chop_join_legato_rotate() {
        let mut p = pattern();
        let tail = split(&mut p, 0, 40).unwrap();
        assert_eq!(p.notes[tail].start, 40);
        assert_eq!(p.notes[tail].length, 60);
        assert_eq!(p.notes[0].length, 40);

        let mut q = pattern();
        let pieces = chop(&mut q, &[0], 40);
        assert_eq!(pieces.len(), 3); // 0..40, 40..80, 80..100
        assert_eq!(join(&mut q, &pieces), 2);
        assert_eq!(q.notes.size(), 3);

        let mut r = pattern();
        legato(&mut r, &[0, 1, 2]);
        assert_eq!(r.notes[0].length, 200);
        assert_eq!(r.notes[1].length, 100);

        let mut s = pattern();
        rotate(&mut s, &[0, 1, 2], 100, 400, 1);
        assert_eq!(s.notes[0].start, 100);
        assert_eq!(s.notes[2].start, 300);
    }

    #[test]
    fn groups() {
        let mut p = pattern();
        p.notes.edit()[0].group = 5;
        p.notes.edit()[2].group = 5;
        assert_eq!(group_of(&p, 0), vec![0, 2]);
        let copied = copy(&p, &[0, 2]);
        let added = paste(&mut p, &copied, 0, -1);
        regroup(&mut p, &added);
        assert_ne!(p.notes[added[0]].group, 5);
        assert_eq!(p.notes[added[0]].group, p.notes[added[1]].group);
    }

    #[test]
    fn set_length_grows_to_bars() {
        let mut p = pattern();
        p.length_ticks = 200;
        assert!(grow_set_length_to_notes(&mut p, 200, 100));
        assert_eq!(p.length_ticks, 300);
        assert!(!grow_set_length_to_notes(&mut p, 300, 100));
    }
}

// --- pattern markers (NoteEdit.cpp) ----------------------------------------------------------

use lynx_core::song::Marker;
use lynx_core::song::meter::meter_unit;

/// Stable sort of a marker list by tick.
pub fn sort_markers(markers: &mut [Marker]) {
    markers.sort_by_key(|m| m.tick);
}

/// Adds a marker (its tick at least 0), keeping the list sorted; returns its index.
pub fn add_pattern_marker(pattern: &mut Pattern, marker: Marker) -> i32 {
    let mut m = marker;
    m.tick = m.tick.max(0);
    pattern.markers.push(m.clone());
    sort_markers(&mut pattern.markers);
    for i in (0..pattern.markers.len()).rev() {
        if pattern.markers[i] == m {
            return i as i32;
        }
    }
    -1
}

/// Adds a marker every `bars` bars (from `from` to `to`, else the whole pattern of `end` ticks). Returns how many.
pub fn add_pattern_markers_every(pattern: &mut Pattern, bars: i32, from: i64, to: i64, end: i64, meter: Meter) -> i32 {
    let bars = bars.max(1);
    let bar = meter.bar().max(1);
    let (from, to) = if from < 0 || to <= from { (0, end.max(bar)) } else { (from, to) };
    let mut added = 0;
    let mut tick = (from + bar - 1) / bar * bar;
    while tick < to {
        let number = tick / bar + 1;
        if (number - 1) % bars as i64 == 0 && !pattern.markers.iter().any(|m| m.tick == tick) {
            let mut m = Marker::default();
            m.tick = tick;
            m.name = number.to_string();
            add_pattern_marker(pattern, m);
            added += 1;
        }
        tick += bar;
    }
    added
}

/// Adds a start / end pair named after `base`.
pub fn add_pattern_marker_pair(pattern: &mut Pattern, from: i64, to: i64, base: &str) -> i32 {
    if from < 0 || to <= from {
        return 0;
    }
    let name = |part: &str| if base.is_empty() { part.to_string() } else { format!("{base} - {part}") };
    let mut start = Marker::default();
    start.tick = from;
    start.name = name("start");
    add_pattern_marker(pattern, start);
    let mut end = Marker::default();
    end.tick = to;
    end.name = name("end");
    add_pattern_marker(pattern, end);
    2
}

/// Deletes the markers in `[from, to)`, or every marker without a time selection. Returns how many.
pub fn delete_pattern_markers_in(pattern: &mut Pattern, from: i64, to: i64) -> i32 {
    let before = pattern.markers.len() as i32;
    if from >= 0 && to > from {
        pattern.markers.retain(|m| !(m.tick >= from && m.tick < to));
    } else {
        pattern.markers.clear();
    }
    before - pattern.markers.len() as i32
}

/// Adds FL's "auto" marker at `tick` (or returns the one already there).
pub fn add_pattern_auto_marker(pattern: &mut Pattern, tick: i64) -> i32 {
    let tick = tick.max(0);
    for i in 0..pattern.markers.len() {
        if pattern.markers[i].tick == tick {
            return i as i32;
        }
    }
    let mut name = String::new();
    let mut n = 1;
    loop {
        name = if n == 1 { "Auto".to_string() } else { format!("Auto #{n}") };
        if !pattern.markers.iter().any(|m| m.name == name) {
            break;
        }
        n += 1;
    }
    let mut m = Marker::default();
    m.tick = tick;
    m.name = name;
    add_pattern_marker(pattern, m)
}

/// The time signature in force at `tick` (the last signature marker at or before it).
pub fn pattern_signature_at(pattern: &Pattern, tick: i64, meter: Meter) -> (i32, i32) {
    let mut out = (meter.beats.max(1), meter_unit(meter.unit));
    for m in &pattern.markers {
        if m.is_signature() && m.tick <= tick {
            out = (m.numerator, m.denominator);
        }
    }
    out
}

/// Adds a time signature change at `from`, and back to the previous one at `to` when there is a time selection.
pub fn add_pattern_signature_change(pattern: &mut Pattern, from: i64, to: i64, numerator: i32, denominator: i32, meter: Meter) {
    use lynx_core::song::meter::PPQ;
    let numerator = numerator.clamp(1, 32);
    let denominator = denominator.clamp(1, 32);
    let from = (from.max(0) / PPQ) * PPQ;
    let before = pattern_signature_at(pattern, from, meter);
    let mut add = |pattern: &mut Pattern, tick: i64, n: i32, d: i32| {
        pattern.markers.retain(|m| !(m.is_signature() && m.tick == tick));
        let mut m = Marker::default();
        m.tick = tick;
        m.numerator = n;
        m.denominator = d;
        m.name = format!("{n}/{d}");
        add_pattern_marker(pattern, m);
    };
    let had_end =
        to > from && pattern.markers.iter().any(|m| m.is_signature() && m.tick == (to / PPQ) * PPQ);
    add(pattern, from, numerator, denominator);
    if to > from && !had_end {
        add(pattern, (to / PPQ) * PPQ, before.0, before.1);
    }
}

#[test]
fn markers_are_sorted_and_paired() {
        let mut p = Pattern::default();
        let mut m = Marker::default();
        m.tick = 200;
        m.name = "b".into();
        assert_eq!(add_pattern_marker(&mut p, m), 0);
        let mut a = Marker::default();
        a.tick = 100;
        a.name = "a".into();
        assert_eq!(add_pattern_marker(&mut p, a), 0);
        assert_eq!(p.markers[1].name, "b");
        assert_eq!(add_pattern_marker_pair(&mut p, 10, 20, "x"), 2);
        assert_eq!(p.markers[0].name, "x - start");
        assert_eq!(delete_pattern_markers_in(&mut p, 10, 20), 1);
        assert_eq!(delete_pattern_markers_in(&mut p, -1, -1), 3);

        let mut q = Pattern::default();
        let four_bars = 4 * Meter::default().bar();
        assert_eq!(add_pattern_markers_every(&mut q, 1, -1, -1, four_bars, Meter::default()), 4);
        assert_eq!(q.markers.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), vec!["1", "2", "3", "4"]);
        assert_eq!(add_pattern_markers_every(&mut q, 2, -1, -1, four_bars, Meter::default()), 0);
    }

    #[test]
    fn signature_changes() {
        let mut p = Pattern::default();
        let meter = Meter::default();
        assert_eq!(pattern_signature_at(&p, 0, meter), (4, 4));
        add_pattern_signature_change(&mut p, 960, 1920, 6, 8, meter);
        assert_eq!(pattern_signature_at(&p, 959, meter), (4, 4));
        assert_eq!(pattern_signature_at(&p, 960, meter), (6, 8));
        assert_eq!(pattern_signature_at(&p, 1920, meter), (4, 4));
    }

    // tests/Round166eTests.inc: the NoteTemplate and nearestNote parts
    #[test]
    fn note_template_and_nearest_note() {
        use lynx_core::song::meter::TICKS_PER_STEP;
        let clicked = Note {
            velocity: 0.3,
            pan: -0.5,
            release: 0.9,
            fine_pitch: 20.0,
            mod_x: 0.1,
            mod_y: 0.8,
            ..Default::default()
        };
        let mut t = NoteTemplate::default();
        let mut fresh = Note::default();
        t.apply_to(&mut fresh); // the defaults before any click
        assert_eq!(fresh.velocity, Note::default().velocity);
        assert_eq!(fresh.pan, 0.0);
        t.take_from(&clicked);
        t.apply_to(&mut fresh);
        assert_eq!(
            (fresh.velocity, fresh.pan, fresh.release, fresh.fine_pitch, fresh.mod_x, fresh.mod_y),
            (0.3, -0.5, 0.9, 20.0, 0.1, 0.8)
        );

        let notes = [
            Note { start: 0, length: 96, key: 60, ..Default::default() },
            Note { start: 960, length: 96, key: 72, ..Default::default() },
            Note { start: 480, length: 96, key: 40, ..Default::default() },
        ];
        let all = [0, 1, 2];
        let ppt = 24.0 / TICKS_PER_STEP as f64;
        assert_eq!(nearest_note(&notes, &all, 30.0, 60, ppt, 14.0), 0); // on it
        assert_eq!(nearest_note(&notes, &all, 900.0, 70, ppt, 14.0), 1); // near the second
        assert_eq!(nearest_note(&notes, &all, 520.0, 45, ppt, 14.0), 2);
        assert!(nearest_note(&notes, &[0, 1], 520.0, 45, ppt, 14.0) >= 0); // only candidates count
        assert_eq!(nearest_note(&notes, &[1], 0.0, 60, ppt, 14.0), 1);
        assert_eq!(nearest_note(&notes, &[], 0.0, 60, ppt, 14.0), -1);
        assert_eq!(nearest_note(&notes, &all, 500.0, 127, ppt, 0.0), 2); // the velocity lane: by time only
    }

    // tests/Rea167jTests.inc: rea167j_piano_roll_arrow_keys_are_fl_s
    #[test]
    fn piano_roll_arrow_keys_are_fls() {
        assert!(arrow_move(Arrow::Up, false, true, false).handled);
        assert_eq!(arrow_move(Arrow::Up, false, true, false).keys, 1);
        assert_eq!(arrow_move(Arrow::Down, false, true, false).keys, -1);
        assert_eq!(arrow_move(Arrow::Up, true, false, false).keys, 12);
        assert_eq!(arrow_move(Arrow::Down, true, false, false).keys, -12);
        assert_eq!(arrow_move(Arrow::Up, false, false, false).keys, 1); // plain arrows = Shift (LYNX extra)
        // Shift+Left/Right = one grid step, not a bar
        assert_eq!(arrow_move(Arrow::Right, false, true, false).grid_steps, 1);
        assert_eq!(arrow_move(Arrow::Left, false, true, false).grid_steps, -1);
        assert_eq!(arrow_move(Arrow::Left, false, true, false).keys, 0);
        // Ctrl+Shift+Left/Right rotates, Ctrl+Left/Right and Alt+arrows are not moves
        assert!(!arrow_move(Arrow::Right, true, true, false).handled);
        assert!(!arrow_move(Arrow::Right, true, false, false).handled);
        assert!(!arrow_move(Arrow::Up, false, false, true).handled);
        assert!(!arrow_move(Arrow::Up, true, true, false).handled);
    }

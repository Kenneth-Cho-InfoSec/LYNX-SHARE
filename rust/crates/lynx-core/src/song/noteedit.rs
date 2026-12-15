//! Note and Playlist editing helpers. Port of `core/NoteEdit.{h,cpp}` (the Playlist time
//! commands, the track-folder model and round 168g's Piano roll Select/Edit space and
//! pattern-marker commands).

use super::clip::{split_clip, Clip};
use super::marker::Marker;
use super::playlist::PlaylistTrack;
use super::song::Song;

fn clamp_fades(c: &mut Clip) {
    c.fade_in = c.fade_in.clamp(0, c.length);
    c.fade_out = c.fade_out.clamp(0, c.length - c.fade_in);
}

// Moves the clip's left edge to `new_start` without moving its content (the offset follows).
pub fn trim_start(clip: &mut Clip, new_start: i64, min_length: i64) {
    let min_length = min_length.min(clip.length).max(1);
    let mut delta = new_start - clip.start;
    delta = delta.max(-clip.offset);
    delta = delta.max(-clip.start);
    delta = delta.min(clip.length - min_length);
    clip.start += delta;
    clip.offset += delta;
    clip.length -= delta;
    clamp_fades(clip);
}

// Slip: moves the content under the clip by `delta` ticks; the clip stays put.
pub fn slip(clip: &mut Clip, delta: i64) {
    clip.offset = (clip.offset - delta).max(0);
}

// `length` ticks of silence at `at`: clips starting at or after it (and markers) move right.
pub fn insert_time(clips: &mut [Clip], markers: &mut [Marker], at: i64, length: i64) {
    if length <= 0 {
        return;
    }
    for c in clips.iter_mut() {
        if c.start >= at {
            c.start += length;
        }
    }
    for m in markers.iter_mut() {
        if m.tick >= at {
            m.tick += length;
        }
    }
}

// "Slice & insert space": the clips crossing `at` are cut there first, then `length` ticks are inserted.
pub fn slice_insert_time(clips: &mut Vec<Clip>, markers: &mut Vec<Marker>, at: i64, length: i64) {
    if length <= 0 {
        return;
    }
    let count = clips.len();
    for i in 0..count {
        if clips[i].start < at && clips[i].end() > at {
            let mut rest = split_clip(&mut clips[i], at, 0);
            clamp_fades(&mut clips[i]);
            clamp_fades(&mut rest);
            clips.push(rest);
        }
    }
    insert_time(clips, markers, at, length);
}

// Trim selection: the space after `to` and before `from` is deleted, so only the selection is left.
pub fn trim_time(clips: &mut Vec<Clip>, markers: &mut Vec<Marker>, from: i64, to: i64) {
    if to <= from {
        return;
    }
    let mut end = to;
    for c in clips.iter() {
        end = end.max(c.end());
    }
    for m in markers.iter() {
        end = end.max(m.tick + 1);
    }
    delete_time(clips, markers, to, end);
    delete_time(clips, markers, 0, from);
}

// [from, to) leaves the timeline: what lies inside is deleted, clips crossing an edge are cut, and
// everything after `to` (clips and markers) moves left.
pub fn delete_time(clips: &mut Vec<Clip>, markers: &mut Vec<Marker>, from: i64, to: i64) {
    let length = to - from;
    if length <= 0 {
        return;
    }
    let mut out = Vec::with_capacity(clips.len() + 4);
    for c in clips.iter() {
        let end = c.end();
        if end <= from {
            out.push(c.clone());
        } else if c.start >= to {
            let mut c = c.clone();
            c.start -= length;
            out.push(c);
        } else if c.start >= from && end <= to {
            // entirely inside: deleted
        } else {
            if c.start < from {
                let mut head = c.clone();
                head.length = from - c.start;
                clamp_fades(&mut head);
                out.push(head);
            }
            if end > to {
                let mut tail = c.clone();
                tail.offset = c.offset + (to - c.start);
                tail.length = end - to;
                tail.start = from;
                clamp_fades(&mut tail);
                out.push(tail);
            }
        }
    }
    *clips = out;

    let mut out = Vec::with_capacity(markers.len());
    for m in markers.iter() {
        if m.tick < from {
            out.push(m.clone());
        } else if m.tick >= to {
            let mut m = m.clone();
            m.tick -= length;
            out.push(m);
        }
    }
    *markers = out;
}

pub fn clips_in_time(clips: &[Clip], from: i64, to: i64) -> Vec<i32> {
    let mut out = Vec::new();
    for (i, c) in clips.iter().enumerate() {
        if c.start < to && c.end() > from {
            out.push(i as i32);
        }
    }
    out
}

pub fn repeat_time(clips: &mut Vec<Clip>, from: i64, to: i64, sources: &[i32]) -> Vec<i32> {
    let length = to - from;
    if length <= 0 {
        return Vec::new();
    }
    let sources: Vec<i32> = if sources.is_empty() {
        clips
            .iter()
            .enumerate()
            .filter(|(_, c)| c.start >= from && c.start < to)
            .map(|(i, _)| i as i32)
            .collect()
    } else {
        sources.to_vec()
    };
    let mut added = Vec::new();
    for i in sources {
        if i >= 0 && (i as usize) < clips.len() {
            let mut c = clips[i as usize].clone();
            c.start += length;
            added.push(clips.len() as i32);
            clips.push(c);
        }
    }
    added
}

pub fn ripple_delete(clips: &mut Vec<Clip>, indices_in: &[i32]) {
    let mut indices: Vec<i32> = indices_in.iter().copied().filter(|&i| i >= 0 && (i as usize) < clips.len()).collect();
    indices.sort();
    indices.dedup();
    // gaps per track, latest first, so each shift sees the positions the later ones left
    let mut removed: Vec<Clip> = Vec::new();
    for &i in indices.iter().rev() {
        removed.push(clips.remove(i as usize));
    }
    removed.sort_by(|a, b| b.start.cmp(&a.start));
    for gap in &removed {
        for c in clips.iter_mut() {
            if c.track == gap.track && c.start >= gap.end() {
                c.start -= gap.length;
            }
        }
    }
}

pub fn ripple_resize(clips: &mut Vec<Clip>, index: i32, new_length_in: i64) {
    if index < 0 || (index as usize) >= clips.len() {
        return;
    }
    let new_length = new_length_in.max(1);
    let (old_end, delta, track) = {
        let c = &clips[index as usize];
        (c.end(), new_length - c.length, c.track)
    };
    clips[index as usize].length = new_length;
    clamp_fades(&mut clips[index as usize]);
    for (i, c) in clips.iter_mut().enumerate() {
        if i as i32 != index && c.track == track && c.start >= old_end {
            c.start = (c.start + delta).max(0);
        }
    }
}

pub fn move_time_range(clips: &mut Vec<Clip>, from: i64, to: i64, delta_in: i64, copy: bool) -> Vec<i32> {
    if to <= from {
        return Vec::new();
    }
    let delta = delta_in.max(-from); // nothing before 0
    // cut at the edges so only the inside moves
    for edge in [from, to] {
        let n = clips.len();
        for i in 0..n {
            if clips[i].start < edge && clips[i].end() > edge {
                let mut rest = split_clip(&mut clips[i], edge, 0);
                clamp_fades(&mut clips[i]);
                clamp_fades(&mut rest);
                clips.push(rest);
            }
        }
    }
    let mut moved = Vec::new();
    let n = clips.len();
    for i in 0..n {
        let c = clips[i].clone();
        if c.start < from || c.end() > to {
            continue;
        }
        if copy {
            let mut duplicate = c;
            duplicate.start += delta;
            moved.push(clips.len() as i32);
            clips.push(duplicate);
        } else {
            clips[i].start += delta;
            moved.push(i as i32);
        }
    }
    moved
}

pub fn chop_clip(clips: &mut Vec<Clip>, index: i32, grid: i64) -> Vec<i32> {
    if index < 0 || (index as usize) >= clips.len() || grid <= 0 {
        return Vec::new();
    }
    let mut pieces = vec![index];
    let mut current = index;
    let mut cut = (clips[index as usize].start / grid + 1) * grid;
    while cut < clips[current as usize].end() {
        let mut rest = split_clip(&mut clips[current as usize], cut, 0);
        clamp_fades(&mut clips[current as usize]);
        clamp_fades(&mut rest);
        clips.push(rest);
        current = clips.len() as i32 - 1;
        pieces.push(current);
        cut += grid;
    }
    pieces
}

// ---- grid / snap ----

pub fn snap_down(tick: f64, step: i64) -> i64 {
    if step <= 1 {
        return tick.floor() as i64;
    }
    (tick / step as f64).floor() as i64 * step
}

pub fn snap_round(tick: f64, step: i64) -> i64 {
    if step <= 1 {
        return (tick + 0.5).floor() as i64;
    }
    (tick / step as f64 + 0.5).floor() as i64 * step
}

pub fn paint_stride(length: i64, grid: i64) -> i64 {
    let length = length.max(1);
    if grid <= 1 {
        return length;
    }
    (length + grid - 1) / grid * grid
}

pub fn paint_would_stack(playlist: &[Clip], c: &Clip) -> bool {
    use super::clip::ClipKind;
    for other in playlist {
        if other.track != c.track
            || other.kind != c.kind
            || other.start >= c.end()
            || c.start >= other.end()
        {
            continue;
        }
        let same = match c.kind {
            ClipKind::Pattern => other.pattern == c.pattern,
            ClipKind::Audio => other.channel == c.channel,
            ClipKind::Automation => other.automation == c.automation,
        };
        if same {
            return true;
        }
    }
    false
}

pub fn snap_nearest(tick: f64, candidates: &[i64], max_distance: f64, fallback_step: i64) -> i64 {
    let mut best: Option<f64> = None;
    let mut best_tick: i64 = 0;
    for &c in candidates {
        let d = ((c as f64) - tick).abs();
        if d <= max_distance && (best.is_none() || d < best.unwrap()) {
            best = Some(d);
            best_tick = c;
        }
    }
    match best {
        Some(_) => best_tick,
        None => snap_down(tick, fallback_step),
    }
}

pub fn screen_step(pixels_per_tick: f64, bar: i64, min_pixels: f64) -> i64 {
    use super::meter::{PPQ, TICKS_PER_STEP};
    for step in [TICKS_PER_STEP / 4, TICKS_PER_STEP / 2, TICKS_PER_STEP, PPQ] {
        if (step as f64) * pixels_per_tick >= min_pixels && step < bar {
            return step;
        }
    }
    let mut step = bar.max(1);
    while (step as f64) * pixels_per_tick < min_pixels && step < bar * 1024 {
        step *= 2;
    }
    step
}

pub fn fl_line_step(pixels_per_tick: f64, numerator: i32, denominator: i32, min_pixels: f64) -> i64 {
    use super::meter::TICKS_PER_STEP;
    let numerator = numerator.max(1);
    let denominator = denominator.clamp(1, 16);
    let step = TICKS_PER_STEP;
    let beat = (16 / denominator as i64).max(1) * step;
    let bar = numerator as i64 * beat;
    let min = min_pixels.max(1.0).floor(); // (FL compares against a whole number of pixels)
    if !(pixels_per_tick > 0.0) {
        return bar;
    }
    let step_pixels = step as f64 * pixels_per_tick;
    let beat_pixels = beat as f64 * pixels_per_tick;
    let odd = (numerator & 1) != 0;
    if step_pixels >= min {
        return step;
    }
    if min <= step_pixels * 2.0 && !(denominator == 16 && odd) {
        return step * 2;
    }
    if beat_pixels >= min {
        return beat;
    }
    if min <= beat_pixels * 2.0 && !odd {
        return beat * 2;
    }
    let mut bars = bar;
    while (bars as f64) * pixels_per_tick < min && bars <= bar * 16 {
        bars *= 2;
    }
    bars
}

// ---- note operations (Piano roll) ----

use super::meter::{Meter, TICKS_PER_STEP};
use super::pattern::Pattern;
use super::note::Note;

fn valid(pattern: &Pattern, i: i32) -> bool {
    i >= 0 && (i as usize) < pattern.notes.size()
}

/// Sorts items by their `start` (notes, clips) and updates `tracked` (indices) to the new
/// positions. Port of the C++ template `sortByStartTracking` (a stable sort; `start` is the
/// accessor the template reads as the `.start` field).
pub fn sort_by_start_tracking<T: Clone>(items: &mut Vec<T>, tracked: &mut [i32], start: impl Fn(&T) -> i64) {
    let starts: Vec<i64> = items.iter().map(&start).collect();
    let mut order: Vec<usize> = (0..items.len()).collect();
    order.sort_by(|&a, &b| starts[a].cmp(&starts[b])); // (stable: equal starts keep their order)
    let mut new_index = vec![0usize; order.len()];
    let mut sorted: Vec<T> = Vec::with_capacity(order.len());
    for (j, &old) in order.iter().enumerate() {
        new_index[old] = j;
        sorted.push(items[old].clone());
    }
    *items = sorted;
    for t in tracked.iter_mut() {
        if *t >= 0 && (*t as usize) < new_index.len() {
            *t = new_index[*t as usize] as i32;
        }
    }
}

pub fn sort_tracking(pattern: &mut Pattern, tracked: &mut [i32]) {
    sort_by_start_tracking(pattern.notes.edit(), tracked, |n| n.start);
}

pub fn remove_notes(pattern: &mut Pattern, mut indices: Vec<i32>) {
    indices.sort();
    indices.dedup();
    for &i in indices.iter().rev() {
        if valid(pattern, i) {
            pattern.notes.edit().remove(i as usize);
        }
    }
}

pub fn copy_notes(pattern: &Pattern, indices: &[i32]) -> Vec<Note> {
    let mut out = Vec::new();
    for &i in indices {
        if valid(pattern, i) {
            out.push(pattern.notes.as_slice()[i as usize].clone());
        }
    }
    out.sort_by(|a, b| a.start.cmp(&b.start));
    out
}

pub fn paste(pattern: &mut Pattern, notes: &[Note], offset: i64, channel: i32) -> Vec<i32> {
    let mut added = Vec::new();
    for n in notes {
        let mut n = n.clone();
        n.start = (n.start + offset).max(0);
        if channel >= 0 {
            n.channel = channel;
        }
        let idx = pattern.notes.size() as i32;
        pattern.notes.push(n);
        added.push(idx);
    }
    added
}

pub fn span(notes: &[Note]) -> (i64, i64) {
    if notes.is_empty() {
        return (0, 0);
    }
    let mut start = notes[0].start;
    let mut end: i64 = 0;
    for n in notes {
        start = start.min(n.start);
        end = end.max(n.start + n.length);
    }
    (start, end)
}

pub fn duplicate(pattern: &mut Pattern, indices: &[i32], grid: i64) -> Vec<i32> {
    let notes = copy_notes(pattern, indices);
    if notes.is_empty() {
        return Vec::new();
    }
    let (start, end) = span(&notes);
    let grid = grid.max(1);
    let offset = ((end - start + grid - 1) / grid * grid).max(grid);
    paste(pattern, &notes, offset, -1)
}

pub fn duplicate_bars(pattern: &mut Pattern, indices: &[i32], meter: Meter) -> Vec<i32> {
    duplicate(pattern, indices, meter.bar())
}

pub fn quantize(pattern: &mut Pattern, indices: &[i32], grid: i64) {
    let grid = grid.max(1);
    for &i in indices {
        if valid(pattern, i) {
            let n = &mut pattern.notes.edit()[i as usize];
            n.start = (n.start + grid / 2) / grid * grid;
        }
    }
}

pub fn quantize_full(pattern: &mut Pattern, indices: &[i32], grid: i64) {
    let grid = grid.max(1);
    for &i in indices {
        if valid(pattern, i) {
            let n = &mut pattern.notes.edit()[i as usize];
            let end = (n.start + n.length + grid / 2) / grid * grid;
            n.start = (n.start + grid / 2) / grid * grid;
            n.length = (end - n.start).max(grid);
        }
    }
}

/// Moves notes by (delta_ticks, delta_keys), clamped so none leaves [0, ..) and [0, 127].
/// Returns the offset actually applied.
pub fn move_notes(pattern: &mut Pattern, indices: &[i32], delta_ticks: i64, delta_keys: i32) -> (i64, i32) {
    let mut min_start: i64 = i64::MAX;
    let mut min_key: i32 = 127;
    let mut max_key: i32 = 0;
    for &i in indices {
        if valid(pattern, i) {
            let n = &pattern.notes.as_slice()[i as usize];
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
        if valid(pattern, i) {
            let n = &mut pattern.notes.edit()[i as usize];
            n.start += dt;
            n.key += dk;
        }
    }
    (dt, dk)
}

pub fn split_note(pattern: &mut Pattern, index: i32, tick: i64) -> i32 {
    if !valid(pattern, index) {
        return -1;
    }
    let (start, length, has_curves) = {
        let n = &pattern.notes.as_slice()[index as usize];
        (n.start, n.length, n.curves.has())
    };
    if tick <= start || tick >= start + length {
        return -1;
    }
    let mut tail = pattern.notes.as_slice()[index as usize].clone();
    tail.start = tick;
    tail.length = start + length - tick;
    tail.slide = false; // the tail continues the note; it does not glide again
    tail.porta = false;
    if has_curves {
        let n = &pattern.notes.as_slice()[index as usize];
        tail.curves = crate::notecurves::slice(&n.curves, (tick - start) as f64, length as f64);
        let head_curves = crate::notecurves::slice(&n.curves, 0.0, (tick - start) as f64);
        let nmut = &mut pattern.notes.edit()[index as usize];
        nmut.curves = head_curves;
        nmut.length = tick - start;
    } else {
        let nmut = &mut pattern.notes.edit()[index as usize];
        nmut.length = tick - start;
    }
    pattern.notes.push(tail);
    (pattern.notes.size() - 1) as i32
}

pub fn chop(pattern: &mut Pattern, indices: &[i32], grid: i64) -> Vec<i32> {
    let grid = grid.max(1);
    let mut pieces = Vec::new();
    for &i in indices {
        if !valid(pattern, i) {
            continue;
        }
        pieces.push(i);
        let mut current = i;
        let start = pattern.notes.as_slice()[i as usize].start;
        let end = start + pattern.notes.as_slice()[i as usize].length;
        let mut t = (start / grid + 1) * grid;
        while t < end {
            current = split_note(pattern, current, t);
            if current < 0 {
                break;
            }
            pieces.push(current);
            t += grid;
        }
    }
    pieces
}

fn join_curves(k: &mut Note, n: &Note) {
    use crate::notecurves::{clamp_value, NoteCurveLane, NoteCurvePoint, NoteCurves, NOTE_CURVE_LANE_COUNT};
    if !k.curves.has() && !n.curves.has() {
        return;
    }
    let off = (n.start - k.start) as f64;
    let base = |m: &Note, l: NoteCurveLane| -> f32 {
        match l {
            NoteCurveLane::Pitch => 0.0,
            NoteCurveLane::Timbre => m.mod_x,
            NoteCurveLane::Pressure => ((m.mod_y - 0.5) * 2.0).clamp(0.0, 1.0),
        }
    };
    let mut joined: NoteCurves = (*k.curves).clone();
    let lanes = [NoteCurveLane::Pitch, NoteCurveLane::Timbre, NoteCurveLane::Pressure];
    for &l in &lanes {
        let from = n.curves.lane(l).clone();
        if from.is_empty() && joined.lane(l).is_empty() {
            continue;
        }
        if joined.lane(l).is_empty() {
            joined.lane_mut(l).push(NoteCurvePoint { tick: 0.0, value: base(k, l) });
        }
        let held = joined.value_at(l, off, base(k, l));
        let to = joined.lane_mut(l);
        to.retain(|q| (q.tick as f64) < off);
        to.push(NoteCurvePoint { tick: (off - 1.0).max(0.0) as f32, value: held });
        if from.is_empty() {
            to.push(NoteCurvePoint { tick: off as f32, value: base(n, l) });
        } else {
            for q in &from {
                to.push(NoteCurvePoint { tick: (off + q.tick as f64) as f32, value: q.value });
            }
        }
        // keep values sane
        for q in to.iter_mut() {
            q.value = clamp_value(l, q.value);
            q.tick = q.tick.max(0.0);
        }
    }
    k.curves.set(joined);
}

pub fn join(pattern: &mut Pattern, indices: &[i32]) -> i32 {
    let mut order: Vec<i32> = indices.iter().copied().filter(|&i| valid(pattern, i)).collect();
    order.sort();
    order.dedup();
    order.sort_by(|&a, &b| {
        let x = &pattern.notes.as_slice()[a as usize];
        let y = &pattern.notes.as_slice()[b as usize];
        (x.channel, x.key, x.start).cmp(&(y.channel, y.key, y.start))
    });

    let mut doomed: Vec<i32> = Vec::new();
    let mut keeper: i32 = -1;
    for &i in &order {
        let n = pattern.notes.as_slice()[i as usize].clone();
        if keeper >= 0 {
            let k = pattern.notes.as_slice()[keeper as usize].clone();
            if k.channel == n.channel && k.key == n.key && n.start <= k.start + k.length {
                let mut k2 = k.clone();
                join_curves(&mut k2, &n);
                k2.length = (k.start + k.length).max(n.start + n.length) - k.start;
                pattern.notes.edit()[keeper as usize] = k2;
                doomed.push(i);
                continue;
            }
        }
        keeper = i;
    }
    remove_notes(pattern, doomed.clone());
    doomed.len() as i32
}

pub fn legato(pattern: &mut Pattern, indices: &[i32]) {
    use std::collections::{BTreeSet, BTreeMap};
    let mut starts: BTreeMap<i32, BTreeSet<i64>> = BTreeMap::new();
    for &i in indices {
        if valid(pattern, i) {
            let n = &pattern.notes.as_slice()[i as usize];
            starts.entry(n.channel).or_default().insert(n.start);
        }
    }
    for &i in indices {
        if valid(pattern, i) {
            let (channel, start) = {
                let n = &pattern.notes.as_slice()[i as usize];
                (n.channel, n.start)
            };
            if let Some(s) = starts.get(&channel) {
                if let Some(&next) = s.range((start + 1)..).next() {
                    pattern.notes.edit()[i as usize].length = next - start;
                }
            }
        }
    }
}

pub fn shrink_to_grid(pattern: &mut Pattern, indices: &[i32], grid: i64) {
    let grid = grid.max(1);
    for &i in indices {
        if valid(pattern, i) {
            pattern.notes.edit()[i as usize].length = grid;
        }
    }
}

pub fn rotate(pattern: &mut Pattern, indices: &[i32], grid: i64, bar: i64, steps: i32) {
    let grid = grid.max(1);
    let bar = bar.max(1);
    let mut first: i64 = i64::MAX;
    let mut last: i64 = -1;
    for &i in indices {
        if valid(pattern, i) {
            let s = pattern.notes.as_slice()[i as usize].start;
            first = first.min(s);
            last = last.max(s);
        }
    }
    if last < 0 {
        return;
    }
    let from = first / bar * bar;
    let span = (last / bar + 1) * bar - from;
    for &i in indices {
        if valid(pattern, i) {
            let n = &mut pattern.notes.edit()[i as usize];
            let shifted = (n.start - from + (steps as i64) * grid) % span;
            n.start = from + if shifted < 0 { shifted + span } else { shifted };
        }
    }
}

pub fn format_time(ticks: i64, meter: Meter, is_length: bool) -> String {
    let bar = meter.bar();
    let ticks = ticks.max(0);
    let base: i64 = if is_length { 0 } else { 1 };
    format!(
        "{}:{}:{}",
        ticks / bar + base,
        ticks % bar / TICKS_PER_STEP + base,
        ticks % TICKS_PER_STEP
    )
}

pub fn parse_time(text: &str, meter: Meter, is_length: bool) -> Option<i64> {
    let mut parts: [i64; 3] = [0, 0, 0];
    let mut count: usize = 0;
    let mut field = String::new();
    let chars: Vec<char> = text.chars().collect();
    for i in 0..=chars.len() {
        let c = if i < chars.len() { chars[i] } else { ':' };
        if c == ':' {
            if field.is_empty() || count >= 3 {
                return None;
            }
            let v: i64 = field.parse().ok()?;
            parts[count] = v;
            count += 1;
            field.clear();
        } else if c.is_ascii_digit() {
            if field.len() > 9 {
                return None;
            }
            field.push(c);
        } else if c != ' ' {
            return None;
        }
    }
    let base: i64 = if is_length { 0 } else { 1 };
    let steps_per_bar = meter.bar() / TICKS_PER_STEP;
    if count == 0
        || parts[0] < base
        || (count >= 2 && (parts[1] < base || parts[1] - base >= steps_per_bar))
        || (count == 3 && parts[2] >= TICKS_PER_STEP)
    {
        return None;
    }
    let bar = meter.bar();
    let ticks = (parts[0] - base) * bar
        + if count >= 2 { (parts[1] - base) * TICKS_PER_STEP } else { 0 }
        + if count == 3 { parts[2] } else { 0 };
    Some(ticks)
}

// ---- track folders (nested track groups) ----

fn grouped_flag(song: &Song, track: i32) -> bool {
    track > 0 && (track as usize) < song.playlist_tracks.len() && song.playlist_tracks[track as usize].grouped
}

pub fn folder_depth(song: &Song, track: i32) -> i32 {
    if !grouped_flag(song, track) {
        return 0;
    }
    1 + song.playlist_tracks[track as usize].nest.max(0)
}

pub fn folder_parent(song: &Song, track: i32) -> i32 {
    let d = folder_depth(song, track);
    if d == 0 {
        return -1;
    }
    let mut t = track - 1;
    while t >= 0 {
        if folder_depth(song, t) < d {
            return t;
        }
        t -= 1;
    }
    -1
}

pub fn folder_end(song: &Song, header: i32) -> i32 {
    if header < 0 {
        return header;
    }
    let d = folder_depth(song, header);
    let mut last = header;
    while ((last + 1) as usize) < song.playlist_tracks.len() && folder_depth(song, last + 1) > d {
        last += 1;
    }
    last
}

pub fn folder_children(song: &Song, header: i32) -> Vec<i32> {
    let end = folder_end(song, header);
    (header + 1..=end).filter(|&t| folder_parent(song, t) == header).collect()
}

pub fn is_group_header(song: &Song, track: i32) -> bool {
    track >= 0 && folder_depth(song, track + 1) > folder_depth(song, track)
}

pub fn group_header_of(song: &Song, track: i32) -> i32 {
    if track < 0 {
        return -1;
    }
    if is_group_header(song, track) {
        return track;
    }
    folder_parent(song, track)
}

pub fn group_members(song: &Song, header: i32) -> Vec<i32> {
    if header < 0 || !is_group_header(song, header) {
        return Vec::new();
    }
    let end = folder_end(song, header);
    (header + 1..=end).collect()
}

// The deepest `move_folder` allows there: the rows above the drop place after the folder of
// `track` is taken out.
pub fn max_folder_depth_at(song: &Song, before: i32, track: i32) -> i32 {
    let end = folder_end(song, track);
    let mut t = before - 1;
    while t >= 0 {
        if t >= track && t <= end {
            t -= 1;
            continue;
        }
        return folder_depth(song, t) + 1;
    }
    0
}

pub fn is_folded_away(song: &Song, track: i32) -> bool {
    let mut p = folder_parent(song, track);
    while p >= 0 {
        if (p as usize) < song.playlist_tracks.len() && song.playlist_tracks[p as usize].collapsed {
            return true;
        }
        p = folder_parent(song, p);
    }
    false
}

fn set_depth(song: &mut Song, track: i32, mut depth: i32) {
    if track <= 0 && depth > 0 {
        depth = 0; // (the first track is never grouped)
    }
    if song.playlist_tracks.len() <= track as usize {
        song.playlist_tracks.resize(track as usize + 1, PlaylistTrack::default());
    }
    let t = &mut song.playlist_tracks[track as usize];
    t.grouped = depth > 0;
    t.nest = (depth - 1).max(0);
}

// Every track is at most one level deeper than the track above it. True when it changed.
pub fn normalize_folders(song: &mut Song) -> bool {
    let mut changed = false;
    let mut previous = -1; // (none yet: the first track is 0)
    for t in 0..song.playlist_tracks.len() as i32 {
        if !song.playlist_tracks[t as usize].grouped && song.playlist_tracks[t as usize].nest != 0 {
            song.playlist_tracks[t as usize].nest = 0;
            changed = true;
        }
        let d = folder_depth(song, t);
        let allowed = previous + 1;
        if d > allowed {
            set_depth(song, t, allowed);
            changed = true;
        }
        previous = folder_depth(song, t);
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(start: i64, length: i64) -> Clip {
        Clip { start, length, offset: 0, ..Default::default() }
    }

    #[test]
    fn time_commands_cut_and_close() {
        let mut clips = vec![clip(0, 100), clip(100, 100), clip(50, 100)];
        let mut markers = vec![Marker { tick: 0, ..Default::default() }, Marker { tick: 120, ..Default::default() }];
        delete_time(&mut clips, &mut markers, 50, 150);
        // the first clip keeps its head, the second is cut and its tail moves to 50, the third is deleted
        assert_eq!(clips.len(), 2);
        assert_eq!((clips[0].start, clips[0].length), (0, 50));
        assert_eq!((clips[1].start, clips[1].length), (50, 50));
        assert_eq!(markers.len(), 1);
        assert_eq!(markers[0].tick, 0);

        let mut clips = vec![clip(0, 100)];
        let mut markers = vec![];
        slice_insert_time(&mut clips, &mut markers, 50, 25);
        assert_eq!(clips.len(), 2);
        assert_eq!(clips[0].length, 50);
        assert_eq!(clips[1].start, 75);
        assert_eq!(clips[1].length, 50);

        let mut clips = vec![clip(0, 100), clip(300, 100)];
        let mut markers = vec![Marker { tick: 400, ..Default::default() }];
        trim_time(&mut clips, &mut markers, 50, 200);
        // everything after `to` goes, the selection is left at the start
        assert_eq!(clips.len(), 1);
        assert_eq!((clips[0].start, clips[0].length), (0, 50));
        assert!(markers.is_empty());
    }

    #[test]
    fn trim_and_slip()
    {
        let mut c = clip(100, 200);
        c.offset = 20;
        trim_start(&mut c, 150, 10);
        assert_eq!((c.start, c.offset, c.length), (150, 70, 150));
        trim_start(&mut c, 0, 10); // (cannot go before the content)
        assert_eq!((c.start, c.offset, c.length), (80, 0, 220));
        let mut d = clip(0, 100);
        d.offset = 50;
        slip(&mut d, 40);
        assert_eq!(d.offset, 10);
        slip(&mut d, -100);
        assert_eq!(d.offset, 110);
    }

    #[test]
    fn insert_track_grows_to_a_sparse_index() {
        // C++ headers(song, track) grows the header list to `track` first, then inserts there
        let mut s = Song::default();
        s.playlist.push(Clip { track: 5, ..Default::default() });
        insert_track(&mut s, 5);
        assert_eq!(s.playlist_tracks.len(), 6);
        assert_eq!(s.playlist[0].track, 6);
        // an ordinary insert still shifts the tracks at and below it
        let mut t = Song::default();
        t.playlist_tracks.resize(2, PlaylistTrack::default());
        t.playlist.push(Clip { track: 1, ..Default::default() });
        insert_track(&mut t, 1);
        assert_eq!(t.playlist_tracks.len(), 3);
        assert_eq!(t.playlist[0].track, 2);
    }

    #[test]
    fn nested_folders() {
        let mut s = Song::default();
        s.playlist_tracks.resize(5, PlaylistTrack::default());
        // header 0, member 1, header 2 inside it, member 3, then 4 outside
        s.playlist_tracks[1].grouped = true;
        s.playlist_tracks[2].grouped = true;
        s.playlist_tracks[2].nest = 1;
        s.playlist_tracks[3].grouped = true;
        s.playlist_tracks[3].nest = 2;
        assert_eq!(folder_depth(&s, 0), 0);
        assert_eq!(folder_depth(&s, 1), 1);
        assert_eq!(folder_depth(&s, 3), 3);
        assert_eq!(folder_parent(&s, 3), 2);
        assert_eq!(folder_end(&s, 0), 3);
        assert_eq!(folder_children(&s, 0), vec![1]);
        assert_eq!(folder_children(&s, 1), vec![2]);
        assert!(is_group_header(&s, 0));
        assert!(is_group_header(&s, 1)); // (a sub-folder)
        assert_eq!(group_header_of(&s, 3), 2);
        assert_eq!(group_members(&s, 0), vec![1, 2, 3]);
        s.playlist_tracks[0].collapsed = true;
        assert!(is_folded_away(&s, 3));
        // normalize: at most one level deeper than the track above
        s.playlist_tracks[1].grouped = false;
        s.playlist_tracks[2].nest = 5;
        assert!(normalize_folders(&mut s));
        assert_eq!(folder_depth(&s, 2), 1);
        assert!(!normalize_folders(&mut s));
    }
}

/// Inserts an empty track at `track` (the clips there and below move down); every arrangement follows.
/// Port of `noteedit::insertTrack` (`core/NoteEdit.{h,cpp}`).
pub fn insert_track(song: &mut Song, track: i32) {
    let track = track.max(0) as usize;
    song.for_each_clip_list(|clips| {
        for c in clips.iter_mut() {
            if c.track >= track as i32 {
                c.track += 1;
            }
        }
    });
    // C++ headers(song, track): grow to `track` first, then insert there.
    if song.playlist_tracks.len() < track {
        song.playlist_tracks.resize(track, PlaylistTrack::default());
    }
    song.playlist_tracks.insert(track, PlaylistTrack::default());
}

/// Removes track `track` and its clips (the tracks below move up), in every arrangement.
pub fn remove_track(song: &mut Song, track: i32) {
    if track < 0 {
        return;
    }
    song.for_each_clip_list(|clips| {
        clips.retain(|c| c.track != track);
        for c in clips.iter_mut() {
            if c.track > track {
                c.track -= 1;
            }
        }
    });
    if (track as usize) < song.playlist_tracks.len() {
        song.playlist_tracks.remove(track as usize);
    }
}

// --- Piano roll note template and Alt+wheel (round 166e) ---

/// FL: clicking a note makes its properties the ones new notes get.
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

/// FL's Alt+wheel with nothing selected: the note of `candidates` nearest to the mouse at
/// (tick, key), measured in pixels to the note's rectangle; −1 when there are none.
pub fn nearest_note(notes: &[Note], candidates: &[i32], tick: f64, key: i32, pixels_per_tick: f64, row_height: f64) -> i32 {
    let mut best = -1i32;
    let mut best_distance = 0.0f64;
    for &i in candidates {
        if i < 0 || (i as usize) >= notes.len() {
            continue;
        }
        let n = &notes[i as usize];
        let dx = (n.start as f64 - tick).max(tick - (n.start + n.length) as f64).max(0.0) * pixels_per_tick;
        let dy = ((n.key - key).abs() as f64) * row_height;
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ArrowMove {
    pub handled: bool,
    pub keys: i32,       // semitones
    pub grid_steps: i32, // multiples of the grid
}

/// FL's editor arrow keys on a selection (round 167j): Shift+Up/Down = a semitone, Ctrl+Up/Down =
/// an octave, Shift+Left/Right = one grid step. The plain arrows act like Shift (a LYNX extra).
/// Ctrl+Shift+Left/Right (rotate), Ctrl+Left/Right and Alt are not arrow moves.
pub fn arrow_move(arrow: Arrow, ctrl: bool, shift: bool, alt: bool) -> ArrowMove {
    if alt {
        return ArrowMove::default();
    }
    match arrow {
        Arrow::Up | Arrow::Down => {
            if ctrl && shift {
                return ArrowMove::default();
            }
            let sign = if arrow == Arrow::Up { 1 } else { -1 };
            ArrowMove { handled: true, keys: sign * if ctrl { 12 } else { 1 }, grid_steps: 0 }
        }
        Arrow::Left | Arrow::Right => {
            if ctrl {
                return ArrowMove::default();
            }
            ArrowMove { handled: true, keys: 0, grid_steps: if arrow == Arrow::Right { 1 } else { -1 } }
        }
    }
}

/// FL's Paint tool mono paint (round 189o): mode on when Shift != the "Monophonic painting" option.
pub fn monophonic_paint(shift_down: bool, monophonic_option: bool) -> bool {
    shift_down != monophonic_option
}

// ---- track moves, solos and folder editing (NoteEdit.cpp 777-1297) ----

/// `flsettings::SoloMemory` (`core/FlSettings.h`): what a solo remembers — the mute state of every
/// row before the solo, and which row was soloed. A documented local view, as in `sessionops`:
/// FlSettings itself is not ported into this crate yet (its SoloMemory lives in lynx-ui-g).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SoloMemory {
    pub muted: Vec<bool>, // [row] before the solo
    pub row: i32,         // the soloed row (−1: nothing remembered)
}

impl SoloMemory {
    pub fn new() -> Self {
        Self { muted: Vec::new(), row: -1 }
    }
    pub fn clear(&mut self) {
        self.muted.clear();
        self.row = -1;
    }
    pub fn valid(&self, solo_row: i32, rows: usize) -> bool {
        self.row == solo_row && self.row >= 0 && self.muted.len() == rows
    }
}

impl Default for SoloMemory {
    fn default() -> Self {
        Self::new()
    }
}

fn headers(song: &mut Song, at_least: i32) -> &mut Vec<PlaylistTrack> {
    let at_least = at_least.max(0) as usize;
    if song.playlist_tracks.len() < at_least {
        song.playlist_tracks.resize(at_least, PlaylistTrack::default());
    }
    &mut song.playlist_tracks
}

pub fn swap_tracks(song: &mut Song, a: i32, b: i32) {
    if a < 0 || b < 0 || a == b {
        return;
    }
    song.for_each_clip_list(|clips| {
        for c in clips.iter_mut() {
            c.track = if c.track == a { b } else if c.track == b { a } else { c.track };
        }
    });
    let h = headers(song, a.max(b) + 1);
    h.swap(a as usize, b as usize);
}

pub fn move_track_block(song: &mut Song, tracks_in: &[i32], direction: i32, count: i32) -> Vec<i32> {
    let mut tracks: Vec<i32> = tracks_in.to_vec();
    tracks.sort();
    tracks.dedup();
    if tracks.is_empty() || tracks[0] < 0 || direction == 0 {
        return tracks;
    }
    let (first, last) = (tracks[0], *tracks.last().unwrap());
    let contiguous = last - first + 1 == tracks.len() as i32;
    if !contiguous {
        if (direction < 0 && first <= 0) || (direction > 0 && last + 1 >= count) {
            return tracks;
        }
        if direction > 0 {
            for &t in tracks.iter().rev() {
                swap_tracks(song, t, t + 1);
            }
        } else {
            for &t in &tracks {
                swap_tracks(song, t, t - 1);
            }
        }
        for t in tracks.iter_mut() {
            *t += direction;
        }
        return tracks;
    }
    // the unit to pass: the next row, or its whole group
    let (mut from, mut to) = (0i32, 0i32);
    if direction > 0 {
        from = last + 1;
        to = from;
        if from >= count {
            return tracks;
        }
        while to + 1 < count && ((to + 1) as usize) < song.playlist_tracks.len() && song.playlist_tracks[(to + 1) as usize].grouped {
            to += 1;
        }
    } else {
        from = first - 1;
        to = from;
        if to < 0 {
            return tracks;
        }
        while from > 0 && (from as usize) < song.playlist_tracks.len() && song.playlist_tracks[from as usize].grouped {
            from -= 1;
        }
    }
    let size = to - from + 1;
    if direction > 0 {
        // each row of the unit, top first, bubbles up over the block
        for r in from..=to {
            let mut k = r;
            while k > r - tracks.len() as i32 {
                swap_tracks(song, k - 1, k);
                k -= 1;
            }
        }
    } else {
        // each row of the unit, bottom first, bubbles down under the block
        for r in (from..=to).rev() {
            let mut k = r;
            while k < r + tracks.len() as i32 {
                swap_tracks(song, k, k + 1);
                k += 1;
            }
        }
    }
    for t in tracks.iter_mut() {
        *t += direction * size;
    }
    tracks
}

// FL's solo with its memory (round 190bx): a solo remembers which rows were on (a solo moved to
// another row keeps the memory of before the first one), and the un-solo switches on either every
// row or only the rows that were on before (`restore`). `touched[i]` says whether the solo may
// change row i. The C++ reads/writes the rows through lambdas; here they are the muted flags
// themselves (the touched/lock flags never change during a solo).
fn solo_rows(muted_flags: &mut [bool], touched: &[bool], row: i32, mut memory: Option<&mut SoloMemory>, restore: bool) {
    let rows = muted_flags.len() as i32;
    if row < 0 || row >= rows {
        return;
    }
    let mut alone = !muted_flags[row as usize];
    for i in 0..rows {
        if alone && i != row && touched[i as usize] && !muted_flags[i as usize] {
            alone = false;
        }
    }
    if !alone {
        if let Some(mem) = memory.as_mut() {
            let mem = &mut **mem;
            // a solo already on (exactly the remembered row heard) moves: the memory of before the first solo stays
            let mut moved = mem.valid(mem.row, rows as usize) && mem.row != row && !muted_flags[mem.row as usize];
            for i in 0..rows {
                if moved && i != mem.row && touched[i as usize] && !muted_flags[i as usize] {
                    moved = false;
                }
            }
            if !moved {
                mem.muted = muted_flags.to_vec();
            }
            mem.row = row;
        }
        for i in 0..rows {
            if i == row || touched[i as usize] {
                muted_flags[i as usize] = i != row;
            }
        }
        return;
    }
    let back = restore
        && match memory.as_mut() {
            Some(mem) => mem.valid(row, rows as usize),
            None => false,
        };
    for i in 0..rows {
        if i == row || touched[i as usize] {
            muted_flags[i as usize] = back && memory.as_deref().map_or(false, |mem| mem.muted[i as usize]);
        }
    }
    if let Some(mem) = memory.as_mut() {
        mem.clear();
    }
}

pub fn solo_track(song: &mut Song, track: i32, track_count: i32, memory: Option<&mut SoloMemory>, restore: bool) {
    let track_count = track_count.max(track + 1);
    headers(song, track_count);
    let touched: Vec<bool> = song.playlist_tracks.iter().map(|t| !t.solo_lock).collect();
    let mut muted_flags: Vec<bool> = song.playlist_tracks.iter().map(|t| t.muted).collect();
    solo_rows(&mut muted_flags, &touched, track, memory, restore);
    for (t, m) in song.playlist_tracks.iter_mut().zip(muted_flags.iter()) {
        t.muted = *m;
    }
}

pub fn solo_channel(song: &mut Song, channel: i32, memory: Option<&mut SoloMemory>, restore: bool) {
    let rows = song.channels.size();
    if channel < 0 || (channel as usize) >= rows {
        return;
    }
    let touched: Vec<bool> = song.channels.as_slice().iter().map(|c| !c.solo_lock).collect();
    let mut muted_flags: Vec<bool> = song.channels.as_slice().iter().map(|c| c.muted).collect();
    solo_rows(&mut muted_flags, &touched, channel, memory, restore);
    for (c, m) in song.channels.edit().iter_mut().zip(muted_flags.iter()) {
        c.muted = *m;
    }
}

pub fn solo_channel_in_group(song: &mut Song, channel: i32) {
    let rows = song.channels.size();
    if channel < 0 || (channel as usize) >= rows {
        return;
    }
    let group = if song.channels.as_slice()[channel as usize].group < 0 {
        -1
    } else {
        song.channels.as_slice()[channel as usize].group
    };
    let touched: Vec<bool> = song
        .channels
        .as_slice()
        .iter()
        .map(|c| {
            let g = if c.group < 0 { -1 } else { c.group };
            g == group && !c.solo_lock
        })
        .collect();
    let mut muted_flags: Vec<bool> = song.channels.as_slice().iter().map(|c| c.muted).collect();
    solo_rows(&mut muted_flags, &touched, channel, None, false);
    for (c, m) in song.channels.edit().iter_mut().zip(muted_flags.iter()) {
        c.muted = *m;
    }
}

pub fn group_with_above(song: &mut Song, track: i32) {
    if track <= 0 {
        return;
    }
    let t = &mut headers(song, track + 1)[track as usize];
    t.grouped = true;
    t.nest = 0;
    normalize_folders(song);
}

pub fn ungroup_track(song: &mut Song, track: i32) {
    if grouped_flag(song, track) {
        song.playlist_tracks[track as usize].grouped = false;
        song.playlist_tracks[track as usize].nest = 0;
        normalize_folders(song);
    }
}

pub fn set_group_collapsed(song: &mut Song, track: i32, collapsed: bool) {
    let header = group_header_of(song, track);
    if header < 0 {
        return;
    }
    headers(song, header + 1)[header as usize].collapsed = collapsed;
}

pub fn colour_group(song: &mut Song, track: i32) {
    let header = group_header_of(song, track);
    if header < 0 {
        return;
    }
    let colour = if (header as usize) < song.playlist_tracks.len() {
        song.playlist_tracks[header as usize].colour
    } else {
        0
    };
    for t in group_members(song, header) {
        song.playlist_tracks[t as usize].colour = colour;
    }
}

pub fn group_mute_set(song: &Song, track: i32) -> Vec<i32> {
    let header = group_header_of(song, track);
    if header < 0 {
        return Vec::new();
    }
    let end = folder_end(song, header);
    (header..=end).collect()
}

pub fn mute_group(song: &mut Song, track: i32, insert_of: &[i32]) -> bool {
    let set = group_mute_set(song, track);
    if set.is_empty() {
        return false;
    }
    // (rollup 0.1.30) a linked header's insert: its mute lights the same LED
    let mixer_len = song.mixer.size() as i32;
    let insert = |t: i32| -> i32 {
        let i = if t >= 0 && (t as usize) < insert_of.len() { insert_of[t as usize] } else { -1 };
        if i > 0 && i < mixer_len { i } else { -1 }
    };
    let lit = ((track as usize) < song.playlist_tracks.len() && track >= 0 && song.playlist_tracks[track as usize].muted)
        || (insert(track) > 0 && song.mixer.as_slice()[insert(track) as usize].muted);
    let muted = !lit;
    headers(song, *set.last().unwrap() + 1);
    for &t in &set {
        song.playlist_tracks[t as usize].muted = muted;
        if !muted && insert(t) > 0 {
            song.mixer.edit()[insert(t) as usize].muted = false;
        }
    }
    true
}

pub fn solo_group(song: &mut Song, track: i32, track_count: i32, mut memory: Option<&mut SoloMemory>, restore: bool) -> bool {
    let set = group_mute_set(song, track);
    if set.is_empty() {
        return false;
    }
    let track_count = track_count.max(*set.last().unwrap() + 1);
    headers(song, track_count);
    let rows = song.playlist_tracks.len();
    let in_set = |t: i32| set.contains(&t);
    // "alone": every track of the group plays and every other track is muted (then the group solo switches off)
    let mut alone = true;
    for t in 0..rows as i32 {
        alone = song.playlist_tracks[t as usize].muted != in_set(t);
        if !alone {
            break;
        }
    }
    let header = set[0];
    if !alone {
        if let Some(mem) = memory.as_mut() {
            let mem = &mut **mem;
            if !mem.valid(header, rows) {
                mem.muted = song.playlist_tracks.iter().map(|t| t.muted).collect();
                mem.row = header;
            }
        }
        for t in 0..rows as i32 {
            song.playlist_tracks[t as usize].muted = !in_set(t);
        }
        return true;
    }
    let back = restore
        && match memory.as_mut() {
            Some(mem) => mem.valid(header, rows),
            None => false,
        };
    for t in 0..rows as i32 {
        song.playlist_tracks[t as usize].muted = back && memory.as_deref().map_or(false, |mem| mem.muted[t as usize]);
    }
    if let Some(mem) = memory.as_mut() {
        mem.clear();
    }
    true
}

// Puts the tracks in the order `order` (order[i] = the old index of the new track i; a permutation of
// 0…n−1); the clips follow their tracks.
fn reorder_tracks(song: &mut Song, order: &[i32]) {
    let n = order.len() as i32;
    let mut new_index = vec![-1i32; n as usize];
    for (i, &o) in order.iter().enumerate() {
        if o >= 0 && o < n {
            new_index[o as usize] = i as i32;
        }
    }
    song.for_each_clip_list(|clips| {
        for c in clips.iter_mut() {
            if c.track >= 0 && c.track < n {
                c.track = new_index[c.track as usize];
            }
        }
    });
    let h = headers(song, n);
    let moved: Vec<PlaylistTrack> = order.iter().filter(|&&o| o >= 0 && (o as usize) < h.len()).map(|&o| h[o as usize].clone()).collect();
    for (dst, src) in h.iter_mut().zip(moved.iter()) {
        *dst = src.clone();
    }
}

pub fn move_folder(song: &mut Song, track: i32, before_in: i32, depth_in: i32) -> i32 {
    let count = song.playlist_tracks.len() as i32;
    if track < 0 || track >= count {
        return -1;
    }
    let end = folder_end(song, track);
    let mut before = before_in.clamp(0, count);
    if before > track && before <= end + 1 {
        before = track; // (dropped inside itself: the place stays, only the depth changes)
    }
    let depth = depth_in.clamp(0, max_folder_depth_at(song, before, track));
    let block: Vec<i32> = (track..=end).collect();
    let mut order: Vec<i32> = Vec::with_capacity(count as usize);
    for t in 0..count {
        if t == before {
            order.extend(block.iter().copied());
        }
        if t < track || t > end {
            order.push(t);
        }
    }
    if before >= count {
        order.extend(block.iter().copied());
    }
    let shift = depth - folder_depth(song, track);
    let depths: Vec<i32> = block.iter().map(|&t| folder_depth(song, t) + shift).collect();
    reorder_tracks(song, &order);
    let at = order.iter().position(|&x| x == track).map(|i| i as i32).unwrap_or(-1);
    for (i, d) in depths.iter().enumerate() {
        set_depth(song, at + i as i32, (*d).max(0));
    }
    normalize_folders(song);
    at
}

pub fn nest_track(song: &mut Song, track: i32) -> bool {
    if track <= 0 || track >= song.playlist_tracks.len() as i32 {
        return false;
    }
    let d = folder_depth(song, track);
    if d + 1 > folder_depth(song, track - 1) + 1 {
        return false; // (already one level under the track above)
    }
    let end = folder_end(song, track);
    let depths: Vec<i32> = (track..=end).map(|t| folder_depth(song, t) + 1).collect();
    for (i, d) in depths.iter().enumerate() {
        set_depth(song, track + i as i32, *d);
    }
    true
}

pub fn unnest_track(song: &mut Song, track: i32) -> bool {
    let parent = folder_parent(song, track);
    if parent < 0 {
        return false;
    }
    // out of its folder: the track (and its own folder) goes below the parent's folder, one level up
    let parent_end = folder_end(song, parent);
    move_folder(song, track, parent_end + 1, folder_depth(song, parent));
    true
}

// ---- round 168g: FL's editor Select / Edit items (notes in a pattern's own time) ----

pub fn select_random_more(pattern: &Pattern, channel_notes: &[i32], selection: &[i32], more: bool, seed: u32) -> Vec<i32> {
    use std::collections::BTreeSet;
    let mut chosen: BTreeSet<i32> = selection.iter().copied().collect();
    let mut valid: Vec<i32> = channel_notes.iter().copied().filter(|&i| valid(pattern, i)).collect();
    valid.sort();
    valid.dedup();
    // FUN_00eb2510: the count is the channel's note count / 2 for "more" (one round otherwise); each round
    // picks a random note among the not yet selected ones (none left: the round does nothing)
    let rounds = if more { valid.len() as i32 / 2 } else { 1 };
    let mut state: u64 = if seed == 0 { 0x9E37_79B9_7F4A_7C15 } else { seed as u64 };
    for _ in 0..rounds {
        let free: Vec<i32> = valid.iter().copied().filter(|i| !chosen.contains(i)).collect();
        if free.is_empty() {
            break;
        }
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let pick = free[((state >> 33) % free.len() as u64) as usize];
        chosen.insert(pick);
    }
    chosen.into_iter().collect()
}

pub fn select_odd_steps(pattern: &Pattern, channel_notes: &[i32], selection: &[i32], step: i64) -> Vec<i32> {
    use std::collections::BTreeSet;
    let mut chosen: BTreeSet<i32> = selection.iter().copied().collect();
    let step = step.max(1);
    for &i in channel_notes {
        if valid(pattern, i) {
            // FUN_00eb2b70: ((start + step / 2) / step) is odd (the start rounded to the nearest step)
            let s = pattern.notes.as_slice()[i as usize].start + step / 2;
            let q = if s >= 0 { s / step } else { -((-s + step - 1) / step) };
            if (q & 1) != 0 {
                chosen.insert(i);
            }
        }
    }
    chosen.into_iter().collect()
}

// Cuts the given notes at `tick` (strictly inside); the tails are appended and added to `indices`.
fn slice_at(pattern: &mut Pattern, indices: &mut Vec<i32>, tick: i64) {
    let count = indices.len();
    for k in 0..count {
        let tail = split_note(pattern, indices[k], tick);
        if tail >= 0 {
            indices.push(tail);
        }
    }
}

pub fn insert_space(pattern: &mut Pattern, channel_notes: &[i32], from: i64, to: i64, slice: bool) -> Vec<i32> {
    let mut moved = Vec::new();
    if to <= from {
        return moved;
    }
    let mut indices: Vec<i32> = channel_notes.iter().copied().filter(|&i| valid(pattern, i)).collect();
    if slice {
        slice_at(pattern, &mut indices, from);
    }
    for &i in &indices {
        let n = &mut pattern.notes.edit()[i as usize];
        if n.start >= from {
            n.start += to - from;
            moved.push(i);
        }
    }
    for m in pattern.markers.iter_mut() {
        // (FUN_00e3b2b0: the pattern's markers move with the notes)
        if m.tick >= from {
            m.tick += to - from;
        }
    }
    moved.sort();
    moved
}

pub fn delete_space(pattern: &mut Pattern, channel_notes: &[i32], from: i64, to: i64) -> Vec<i32> {
    let mut moved = Vec::new();
    if to <= from {
        return moved;
    }
    let mut indices: Vec<i32> = channel_notes.iter().copied().filter(|&i| valid(pattern, i)).collect();
    slice_at(pattern, &mut indices, from);
    slice_at(pattern, &mut indices, to);

    let mut removed = Vec::new();
    for &i in &indices {
        let n = &mut pattern.notes.edit()[i as usize];
        if n.start >= from && n.start < to {
            removed.push(i);
        } else if n.start >= to {
            n.start -= to - from;
            moved.push(i);
        }
    }

    // the moved indices after the removal
    removed.sort();
    let mut shifted: Vec<i32> = moved
        .iter()
        .map(|&i| i - removed.partition_point(|&r| r < i) as i32)
        .collect();
    remove_notes(pattern, removed);
    // the pattern's markers in the space go, the later ones move left (FUN_00e3b2b0)
    let markers = &mut pattern.markers;
    markers.retain(|m| !(m.tick >= from && m.tick < to));
    for m in markers.iter_mut() {
        if m.tick >= to {
            m.tick -= to - from;
        }
    }
    shifted.sort();
    shifted
}

pub fn trim_to_selection(pattern: &mut Pattern, channel: i32, from: i64, to: i64, end: i64) {
    fn notes_of(pattern: &Pattern, channel: i32) -> Vec<i32> {
        let mut out = Vec::new();
        for i in 0..pattern.notes.size() as i32 {
            if channel < 0 || pattern.notes.as_slice()[i as usize].channel == channel {
                out.push(i);
            }
        }
        out
    }
    // (FUN_00eb35f0: delete space [to, end], then [0, from])
    let mut last = end;
    for i in notes_of(pattern, channel) {
        last = last.max(pattern.notes.as_slice()[i as usize].start + 1);
    }
    for m in pattern.markers.iter() {
        last = last.max(m.tick + 1);
    }
    delete_space(pattern, &notes_of(pattern, channel), to, last);
    delete_space(pattern, &notes_of(pattern, channel), 0, from);
}

// --- the Piano roll's pattern time markers (round 168g) ---

fn sort_markers(markers: &mut [Marker]) {
    markers.sort_by(|x, y| x.tick.cmp(&y.tick));
}

pub fn add_pattern_marker(pattern: &mut Pattern, marker: &Marker) -> i32 {
    let mut m = marker.clone();
    m.tick = m.tick.max(0);
    pattern.markers.push(m.clone());
    sort_markers(&mut pattern.markers);
    for i in (0..pattern.markers.len() as i32).rev() {
        if pattern.markers[i as usize] == m {
            return i;
        }
    }
    -1
}

pub fn add_pattern_markers_every(pattern: &mut Pattern, bars: i32, from_in: i64, to_in: i64, end: i64, meter: Meter) -> i32 {
    let bars = bars.max(1);
    let bar = meter.bar().max(1);
    let (mut from, mut to) = (from_in, to_in);
    if from < 0 || to <= from {
        from = 0;
        to = end.max(bar);
    }
    let mut added = 0;
    let mut tick = (from + bar - 1) / bar * bar;
    while tick < to {
        let number = tick / bar + 1;
        if (number - 1) % bars as i64 == 0 && !pattern.markers.iter().any(|m| m.tick == tick) {
            let m = Marker { tick, name: number.to_string(), ..Default::default() };
            add_pattern_marker(pattern, &m);
            added += 1;
        }
        tick += bar;
    }
    added
}

pub fn add_pattern_marker_pair(pattern: &mut Pattern, from: i64, to: i64, base: &str) -> i32 {
    if from < 0 || to <= from {
        return 0;
    }
    let name = |part: &str| if base.is_empty() { part.to_string() } else { format!("{base} - {part}") };
    // FL 2026: "<base> - start" at the selection's start, "<base> - end" at its end, plain markers
    add_pattern_marker(pattern, &Marker { tick: from, name: name("start"), ..Default::default() });
    add_pattern_marker(pattern, &Marker { tick: to, name: name("end"), ..Default::default() });
    2
}

pub fn delete_pattern_markers_in(pattern: &mut Pattern, from: i64, to: i64) -> i32 {
    let before = pattern.markers.len();
    if from >= 0 && to > from {
        pattern.markers.retain(|m| !(m.tick >= from && m.tick < to));
    } else {
        pattern.markers.clear();
    }
    (before - pattern.markers.len()) as i32
}

pub fn span_of(notes: &[Note], selected: &[i32]) -> (i64, i64) {
    let (mut from, mut to) = (-1i64, -1i64);
    for &i in selected {
        if i >= 0 && (i as usize) < notes.len() {
            let n = &notes[i as usize];
            from = if from < 0 { n.start } else { from.min(n.start) };
            to = to.max(n.start + n.length.max(1));
        }
    }
    (from, if from < 0 { -1 } else { to })
}

pub fn moved_time_selection(from: i64, to: i64, direction: i32) -> (i64, i64) {
    if from < 0 || to <= from || direction == 0 {
        return (-1, -1);
    }
    let length = to - from;
    let start = if direction < 0 { from - length } else { from + length };
    if start < 0 {
        return (-1, -1);
    }
    (start, start + length)
}

pub fn add_pattern_auto_marker(pattern: &mut Pattern, tick_in: i64) -> i32 {
    let tick = tick_in.max(0);
    for (i, m) in pattern.markers.iter().enumerate() {
        if m.tick == tick {
            return i as i32;
        }
    }
    let mut n = 1;
    let name = loop {
        let name = if n == 1 { "Auto".to_string() } else { format!("Auto #{n}") };
        if !pattern.markers.iter().any(|m| m.name == name) {
            break name;
        }
        n += 1;
    };
    add_pattern_marker(pattern, &Marker { tick, name, ..Default::default() })
}

pub fn pattern_signature_at(pattern: &Pattern, tick: i64, meter: Meter) -> (i32, i32) {
    use super::meter::meter_unit;
    let mut out = (meter.beats.max(1), meter_unit(meter.unit));
    for m in pattern.markers.iter() {
        if m.is_signature() && m.tick <= tick {
            out = (m.numerator, m.denominator);
        }
    }
    out
}

pub fn add_pattern_signature_change(pattern: &mut Pattern, from_in: i64, to: i64, numerator_in: i32, denominator_in: i32, meter: Meter) {
    use super::meter::PPQ;
    let numerator = numerator_in.clamp(1, 32);
    let denominator = denominator_in.clamp(1, 32);
    let from = (from_in.max(0) / PPQ) * PPQ; // (floored to a beat, like the Playlist's)
    let before = pattern_signature_at(pattern, from, meter);
    let had_end = to > from && pattern.markers.iter().any(|m| m.is_signature() && m.tick == to / PPQ * PPQ);
    fn add(pattern: &mut Pattern, tick: i64, n: i32, d: i32) {
        pattern.markers.retain(|m| !(m.is_signature() && m.tick == tick));
        let m = Marker { tick, numerator: n, denominator: d, name: format!("{n}/{d}"), ..Default::default() };
        add_pattern_marker(pattern, &m);
    }
    add(pattern, from, numerator, denominator);
    if to > from && !had_end {
        add(pattern, to / PPQ * PPQ, before.0, before.1);
    }
}

#[cfg(test)]
mod snap_tests {
    use super::*;
    use crate::song::meter::{PPQ, TICKS_PER_STEP};

    fn at(pixels_per_bar: f64, numerator: i32, denominator: i32) -> i64 {
        let bar = numerator as f64 * (16.0 / denominator as f64) * TICKS_PER_STEP as f64;
        fl_line_step(pixels_per_bar / bar, numerator, denominator, 10.0)
    }
    fn at44(pixels_per_bar: f64) -> i64 { at(pixels_per_bar, 4, 4) }

    #[test]
    fn s190ax_fl_line_and_cell_step_by_zoom_in_4_4() {
        let step = TICKS_PER_STEP;
        let beat = PPQ;
        let bar = 4 * beat;
        let table: &[(f64, i64)] = &[
            (800.0, step),
            (512.0, step),
            (256.0, step),
            (161.0, step),
            (159.0, 2 * step),
            (96.0, 2 * step),
            (87.0, 2 * step),
            (81.0, 2 * step),
            (79.0, beat),
            (64.0, beat),
            (41.0, beat),
            (39.0, 2 * beat),
            (21.0, 2 * beat),
            (19.0, bar),
            (16.0, bar),
            (11.0, bar),
            (9.0, 2 * bar),
            (8.25, 2 * bar),
            (6.0, 2 * bar),
            (4.5, 4 * bar),
            (4.0, 4 * bar),
            (2.0, 8 * bar),
            (1.0, 16 * bar),
            (0.5, 32 * bar),
            (0.01, 32 * bar),
        ];
        for &(pixels_per_bar, ticks) in table {
            let got = at44(pixels_per_bar);
            assert_eq!(got, ticks, "{pixels_per_bar} px per bar");
            assert!(
                (got as f64) * pixels_per_bar / (bar as f64) >= 10.0
                    || got == step
                    || got == 32 * bar
            );
        }
        // the step never shrinks as the view zooms out
        let mut last = at44(800.0);
        let mut p = 800.0;
        while p >= 1.0 {
            let now = at44(p);
            assert!(now >= last && now % step == 0);
            last = now;
            p *= 0.97;
        }
        // no zoom at all: a bar, and no endless loop
        assert!(fl_line_step(0.0, 4, 4, 10.0) == bar && fl_line_step(-1.0, 4, 4, 10.0) == bar);
    }

    #[test]
    fn s190ax_fl_line_step_in_other_time_signatures() {
        let step = TICKS_PER_STEP;
        let beat = PPQ;
        // 3/4
        assert_eq!(at(3.0 * 12.0, 3, 4), beat);
        assert_eq!(at(3.0 * 9.0, 3, 4), 3 * beat);
        assert_eq!(at(4.0 * 9.0, 4, 4), 2 * beat);
        assert_eq!(at(3.0 * 22.0, 3, 4), 2 * step);
        assert_eq!(at(3.0 * 3.0, 3, 4), 2 * 3 * beat);
        // 6/8
        assert_eq!(at(6.0 * 2.0 * 6.0, 6, 8), 2 * step);
        assert_eq!(at(6.0 * 2.0 * 3.0, 6, 8), 4 * step);
        assert_eq!(at(6.0 * 2.0 * 10.5, 6, 8), step);
        // x/16 odd numerator
        assert_eq!(at(7.0 * 10.5, 7, 16), step);
        assert_eq!(at(7.0 * 6.0, 7, 16), 7 * step);
        assert_eq!(at(8.0 * 6.0, 8, 16), 2 * step);
        assert_eq!(at(7.0 * 1.0, 7, 16), 2 * 7 * step);
        // odd values held
        assert_eq!(fl_line_step(1.0, 0, 4, 10.0), step);
        assert_eq!(fl_line_step(1.0, 4, 64, 10.0), step);
    }

    #[test]
    fn s190ax_the_line_step_is_no_longer_screen_steps() {
        let step = TICKS_PER_STEP;
        let beat = PPQ;
        let bar = 4 * beat;
        assert_eq!(screen_step(87.0 / (bar as f64), bar, 16.0), beat);
        assert_eq!(at44(87.0), 2 * step);
        assert_eq!(screen_step(600.0 / (bar as f64), bar, 16.0), step / 2);
        assert_eq!(at44(600.0), step);
        assert_eq!(screen_step(30.0 / (bar as f64), bar, 16.0), bar);
        assert_eq!(at44(30.0), 2 * beat);
    }

    // From tests/Proll168gTests.inc and tests/Rea033_190taTests.inc (round 168g / 190ta).
    fn space_pattern(notes: &[(i64, i64)], channel: i32) -> Pattern {
        let mut p = Pattern::default();
        let mut key = 60;
        for &(start, length) in notes {
            p.notes.push(Note { start, length, channel, key, ..Default::default() });
            key += 1;
        }
        p
    }
    fn all_indices(p: &Pattern) -> Vec<i32> {
        (0..p.notes.size() as i32).collect()
    }
    fn starts_lengths(p: &Pattern) -> Vec<(i64, i64)> {
        let mut v: Vec<(i64, i64)> = p.notes.as_slice().iter().map(|n| (n.start, n.length)).collect();
        v.sort();
        v
    }

    #[test]
    fn proll168g_select_random_adds_one_or_half_of_the_channel() {
        let p = space_pattern(&[(0, 10), (100, 10), (200, 10), (300, 10), (400, 10), (500, 10), (600, 10)], 0);
        let one = select_random_more(&p, &all_indices(&p), &[2], false, 7);
        assert_eq!(one.len(), 2);
        assert!(one.contains(&2));
        let more = select_random_more(&p, &all_indices(&p), &[2], true, 7);
        assert_eq!(more.len(), 1 + 3); // 7 / 2 = 3 rounds
        // every note already selected: nothing to add
        assert_eq!(select_random_more(&p, &all_indices(&p), &all_indices(&p), true, 3).len(), 7);
        // only the channel's notes are candidates
        let some = select_random_more(&p, &[0, 1], &[], true, 11);
        assert_eq!(some.len(), 1);
        assert!(some[0] <= 1);
    }

    #[test]
    fn proll168g_select_odd_takes_the_notes_on_odd_steps() {
        let s = TICKS_PER_STEP;
        let p = space_pattern(&[(0, 10), (s, 10), (2 * s, 10), (3 * s - s / 4, 10), (3 * s + s / 2, 10)], 0);
        assert_eq!(select_odd_steps(&p, &all_indices(&p), &[0], s), vec![0, 1, 3]);
    }

    #[test]
    fn proll168g_insert_and_delete_space_move_the_later_notes() {
        let s = TICKS_PER_STEP;
        // insert [4s, 6s): notes at or after 4s move right by 2s; a note crossing 4s stays (no slice)
        let mut p = space_pattern(&[(0, s), (3 * s, 2 * s), (4 * s, s), (8 * s, s)], 0);
        let indices = all_indices(&p);
        let moved = insert_space(&mut p, &indices, 4 * s, 6 * s, false);
        assert_eq!(moved, vec![2, 3]);
        assert_eq!((p.notes.as_slice()[1].start, p.notes.as_slice()[1].length), (3 * s, 2 * s));
        assert_eq!(p.notes.as_slice()[2].start, 6 * s);
        assert_eq!(p.notes.as_slice()[3].start, 10 * s);
        // Slice & insert: the crossing note is cut at 4s and its tail moves too
        let mut p = space_pattern(&[(3 * s, 2 * s)], 0);
        let indices = all_indices(&p);
        let moved = insert_space(&mut p, &indices, 4 * s, 6 * s, true);
        assert_eq!(p.notes.size(), 2);
        assert_eq!(moved.len(), 1);
        assert_eq!((p.notes.as_slice()[0].start, p.notes.as_slice()[0].length), (3 * s, s));
        assert_eq!(p.notes.as_slice()[1].start, 6 * s);
        assert_eq!(p.notes.as_slice()[1].length, s);
        assert_eq!(p.notes.as_slice()[1].key, p.notes.as_slice()[0].key);
        // Delete [2s, 4s): cut at both edges, the inside removed, the rest moves left by 2s
        let mut p = space_pattern(&[(0, s), (s, 2 * s), (2 * s, s), (3 * s, 2 * s), (6 * s, s)], 0);
        let indices = all_indices(&p);
        let moved = delete_space(&mut p, &indices, 2 * s, 4 * s);
        let got: Vec<(i64, i64)> = starts_lengths(&p).iter().map(|&(a, l)| (a / s, l / s)).collect();
        assert_eq!(got, vec![(0, 1), (1, 1), (2, 1), (4, 1)]);
        assert_eq!(moved.len(), 2);
        // Trim [2s, 4s): only the selection is left, at the start
        let mut p = space_pattern(&[(0, s), (2 * s, s), (3 * s, s), (5 * s, s)], 0);
        trim_to_selection(&mut p, 0, 2 * s, 4 * s, 16 * s);
        assert_eq!(p.notes.size(), 2);
        assert_eq!(starts_lengths(&p), vec![(0, s), (s, s)]);
        // another channel's notes are left alone (only the given indices)
        let mut p = space_pattern(&[(4 * s, s)], 0);
        p.notes.push(Note { channel: 3, ..p.notes.as_slice()[0].clone() });
        insert_space(&mut p, &[0], 0, s, false);
        assert_eq!(p.notes.as_slice()[0].start, 5 * s);
        assert_eq!(p.notes.as_slice()[1].start, 4 * s);
    }

    #[test]
    fn proll168g_pattern_markers_add_auto_signature_and_follow_the_space() {
        let bar = 4 * PPQ;
        let mut p = Pattern::default();
        assert_eq!(add_pattern_auto_marker(&mut p, bar), 0);
        assert_eq!(p.markers[0].name, "Auto");
        assert_eq!(add_pattern_auto_marker(&mut p, bar), 0);
        assert_eq!(p.markers.len(), 1); // one already there: kept
        add_pattern_auto_marker(&mut p, 0);
        assert_eq!(p.markers.len(), 2);
        assert_eq!((p.markers[0].tick, p.markers[0].name.as_str()), (0, "Auto #2"));
        // a 3/4 change over [bar, 2 bars): the old 4/4 comes back at its end; names are FL's "%d/%d"
        add_pattern_signature_change(&mut p, bar + 10, 2 * bar, 3, 4, Meter::new(4, 4));
        assert_eq!(p.markers.len(), 4);
        assert_eq!(pattern_signature_at(&p, bar + PPQ, Meter::new(4, 4)), (3, 4));
        assert_eq!(pattern_signature_at(&p, 2 * bar, Meter::new(4, 4)), (4, 4));
        assert_eq!(pattern_signature_at(&p, 0, Meter::new(4, 4)), (4, 4));
        let sig = p.markers.iter().find(|m| m.is_signature() && m.numerator == 3).unwrap();
        assert_eq!(sig.tick, bar);
        assert_eq!(sig.name, "3/4");
        // Insert / Delete space move the markers like the notes; the ones inside a deleted space go
        let mut q = Pattern::default();
        let mk = |tick: i64, name: &str| Marker { tick, name: name.to_string(), ..Default::default() };
        add_pattern_marker(&mut q, &mk(bar, "A"));
        add_pattern_marker(&mut q, &mk(3 * bar, "B"));
        insert_space(&mut q, &[], bar, 2 * bar, false);
        assert_eq!(q.markers[0].tick, 2 * bar);
        assert_eq!(q.markers[1].tick, 4 * bar);
        delete_space(&mut q, &[], 0, 3 * bar);
        assert_eq!(q.markers.len(), 1);
        assert_eq!(q.markers[0].name, "B");
        assert_eq!(q.markers[0].tick, bar);
    }

    #[test]
    fn rea190ta_pattern_markers_every_pair_and_delete() {
        let meter = Meter::new(4, 4);
        let bar = meter.bar();
        let mut p = Pattern::default();
        assert_eq!(add_pattern_markers_every(&mut p, 2, -1, -1, 8 * bar, meter), 4);
        assert_eq!(p.markers.len(), 4);
        assert_eq!((p.markers[0].tick, p.markers[0].name.as_str()), (0, "1"));
        assert_eq!((p.markers[3].tick, p.markers[3].name.as_str()), (6 * bar, "7"));
        assert_eq!(p.markers[1].action, 0);
        assert!(!p.markers[1].is_signature());
        assert_eq!(add_pattern_markers_every(&mut p, 2, -1, -1, 8 * bar, meter), 0);
        assert_eq!(add_pattern_markers_every(&mut p, 1, -1, -1, 8 * bar, meter), 4);
        assert_eq!(p.markers.len(), 8);
        let mut q = Pattern::default();
        assert_eq!(add_pattern_markers_every(&mut q, 1, bar + bar / 2, 4 * bar, 8 * bar, meter), 2);
        assert_eq!(q.markers.len(), 2);
        assert_eq!((q.markers[0].tick, q.markers[0].name.as_str()), (2 * bar, "3"));
        assert_eq!(q.markers[1].tick, 3 * bar);
        let mut e = Pattern::default();
        assert_eq!(add_pattern_markers_every(&mut e, 4, -1, -1, 0, meter), 1);
        assert_eq!(e.markers[0].name, "1");
        let mut w = Pattern::default();
        let m34 = Meter::new(3, 4);
        assert_eq!(add_pattern_markers_every(&mut w, 1, -1, -1, 3 * m34.bar(), m34), 3);
        assert_eq!(w.markers[2].tick, 2 * m34.bar());
        // pair
        let mut p = Pattern::default();
        assert_eq!(add_pattern_marker_pair(&mut p, -1, -1, "Verse"), 0);
        assert_eq!(add_pattern_marker_pair(&mut p, bar, bar, "Verse"), 0);
        assert!(p.markers.is_empty());
        assert_eq!(add_pattern_marker_pair(&mut p, bar, 4 * bar + 37, "Verse"), 2);
        assert_eq!(p.markers.len(), 2);
        assert_eq!((p.markers[0].tick, p.markers[0].name.as_str(), p.markers[0].action), (bar, "Verse - start", 0));
        assert_eq!((p.markers[1].tick, p.markers[1].name.as_str()), (4 * bar + 37, "Verse - end"));
        assert_eq!(add_pattern_marker_pair(&mut p, bar, 4 * bar + 37, ""), 2);
        assert_eq!(p.markers.len(), 4);
        assert_eq!(p.markers.iter().filter(|m| m.name == "start").count(), 1);
        assert_eq!(p.markers.iter().filter(|m| m.tick == bar).count(), 2);
        // delete in selection / all
        let mut p = Pattern::default();
        for i in 0..4 {
            let m = Marker { tick: i * bar, name: i.to_string(), ..Default::default() };
            add_pattern_marker(&mut p, &m);
        }
        assert_eq!(delete_pattern_markers_in(&mut p, bar, 3 * bar), 2);
        assert_eq!(p.markers.len(), 2);
        assert_eq!(p.markers[0].tick, 0);
        assert_eq!(p.markers[1].tick, 3 * bar);
        assert_eq!(delete_pattern_markers_in(&mut p, bar, 2 * bar), 0);
        assert_eq!(delete_pattern_markers_in(&mut p, -1, -1), 2);
        assert!(p.markers.is_empty());
    }

    #[test]
    fn rea190ta_span_of_and_moved_time_selection() {
        let bar = Meter::new(4, 4).bar();
        let notes = [
            Note { start: bar, length: bar / 2, ..Default::default() },
            Note { start: 3 * bar, length: bar, ..Default::default() },
            Note { start: 0, length: 0, ..Default::default() }, // (a step note counts one tick)
        ];
        assert_eq!(span_of(&notes, &[0, 1]), (bar, 4 * bar));
        assert_eq!(span_of(&notes, &[2]), (0, 1));
        assert!(span_of(&notes, &[]).0 < 0);
        assert!(span_of(&notes, &[7]).0 < 0);
        assert_eq!(moved_time_selection(bar, 3 * bar, 1), (3 * bar, 5 * bar));
        assert_eq!(moved_time_selection(2 * bar, 3 * bar, -1), (bar, 2 * bar));
        assert!(moved_time_selection(bar, 3 * bar, -1).0 < 0);
        assert!(moved_time_selection(-1, -1, 1).0 < 0);
        assert!(moved_time_selection(bar, bar, 1).0 < 0);
    }

    fn mk_clip(track: i32, start: i64, length: i64) -> Clip {
        Clip { track, start, length, ..Default::default() }
    }

    #[test]
    fn p2_ripple_and_time_range() {
        // From tests/WorkflowP2Tests.inc (p2_ripple_and_time_range); Clip{pattern,track,start,length}.
        let mut clips = vec![mk_clip(0, 0, 100), mk_clip(0, 0, 50), mk_clip(0, 200, 50), mk_clip(1, 120, 50)];
        clips[1].start = 100;
        ripple_delete(&mut clips, &[1]);
        assert_eq!(clips.len(), 3);
        assert_eq!(clips[1].start, 150);
        assert_eq!(clips[2].start, 120);
        ripple_resize(&mut clips, 0, 140);
        assert_eq!(clips[0].length, 140);
        assert_eq!(clips[1].start, 190);
        assert_eq!(clips[2].start, 120);

        let mut t = vec![mk_clip(0, 0, 400), mk_clip(1, 150, 50)];
        let moved = move_time_range(&mut t, 100, 300, 500, false);
        // clip 0 was cut at 100 and 300; its middle part and clip 1 moved by 500
        assert_eq!(t.len(), 4);
        assert_eq!(moved.len(), 2);
        assert_eq!((t[0].start, t[0].length), (0, 100));
        let middle = t.iter().any(|c| c.track == 0 && c.start == 600 && c.length == 200 && c.offset == 100);
        let tail = t.iter().any(|c| c.track == 0 && c.start == 300 && c.length == 100 && c.offset == 300);
        assert!(middle && tail);
        assert_eq!(t[1].start, 650);

        let mut u = vec![mk_clip(0, 100, 100)];
        let copies = move_time_range(&mut u, 0, 400, -1000, true);
        assert_eq!(copies.len(), 1);
        assert_eq!(u.len(), 2);
        assert_eq!(u[1].start, 100); // clamped: the selection starts at 0
        assert_eq!(u[0].start, 100);
    }

    #[test]
    fn p2_chop_clip() {
        // From tests/WorkflowP2Tests.inc (p2_playlist_tracks_and_chop, chop half).
        let mut clips = vec![mk_clip(0, 100, 1000)];
        let pieces = chop_clip(&mut clips, 0, 480);
        assert_eq!(pieces.len(), 3);
        assert_eq!(clips[0].length, 380);
        assert_eq!((clips[1].start, clips[1].length), (480, 480));
        assert_eq!((clips[2].start, clips[2].length, clips[2].offset), (960, 140, 860));
        assert!(chop_clip(&mut clips, 9, 480).is_empty());
        assert!(chop_clip(&mut clips, 0, 0).is_empty());
    }

    #[test]
    fn clips_in_time_and_repeat_time() {
        let clips = vec![mk_clip(0, 0, 100), mk_clip(0, 100, 100), mk_clip(1, 300, 50)];
        assert_eq!(clips_in_time(&clips, 50, 150), vec![0, 1]);
        assert_eq!(clips_in_time(&clips, 100, 100), Vec::<i32>::new()); // start < to && end > from, literally
        assert_eq!(clips_in_time(&clips, 200, 300), Vec::<i32>::new());
        // no sources: the clips starting in [from, to) repeat one range later
        let mut clips = clips;
        let added = repeat_time(&mut clips, 0, 200, &[]);
        assert_eq!(added, vec![3, 4]);
        assert_eq!((clips[3].start, clips[4].start), (200, 300));
        // explicit sources repeat even when they start outside the range; bad indices are skipped
        let mut clips = vec![mk_clip(0, 0, 100), mk_clip(1, 500, 50)];
        let added = repeat_time(&mut clips, 0, 100, &[1, 9, 0]);
        assert_eq!(added, vec![2, 3]);
        assert_eq!(clips[2].start, 600);
        assert_eq!(clips[3].start, 100);
        assert!(repeat_time(&mut clips, 100, 100, &[]).is_empty());
    }

    fn folder_song(depths: &[i32]) -> Song {
        let mut s = Song::default();
        s.playlist_tracks.resize(depths.len(), PlaylistTrack::default());
        for (i, &d) in depths.iter().enumerate() {
            s.playlist_tracks[i].name = i.to_string();
            s.playlist_tracks[i].grouped = d > 0;
            s.playlist_tracks[i].nest = if d > 0 { d - 1 } else { 0 };
        }
        s
    }
    fn depths_of(s: &Song) -> Vec<i32> {
        (0..s.playlist_tracks.len() as i32).map(|t| folder_depth(s, t)).collect()
    }
    fn names_of(s: &Song) -> String {
        s.playlist_tracks.iter().map(|t| format!("{},", t.name)).collect()
    }

    #[test]
    fn folders190jf_flat_groups_behave_as_before() {
        // From tests/Folders190jfTests.inc + tests/UiFl104Tests.inc (group editing half).
        let mut s = folder_song(&[0, 1, 1, 0, 0, 1]);
        assert!(is_group_header(&s, 0) && !is_group_header(&s, 1) && !is_group_header(&s, 3) && is_group_header(&s, 4));
        assert_eq!(group_header_of(&s, 2), 0);
        assert_eq!(group_header_of(&s, 3), -1);
        assert_eq!(group_members(&s, 0), vec![1, 2]);
        assert!(group_members(&s, 1).is_empty());
        set_group_collapsed(&mut s, 2, true);
        assert!(s.playlist_tracks[0].collapsed && is_folded_away(&s, 1) && is_folded_away(&s, 2) && !is_folded_away(&s, 0));
        assert!(!normalize_folders(&mut s));
        group_with_above(&mut s, 3);
        assert_eq!(depths_of(&s), vec![0, 1, 1, 1, 0, 1]);
        ungroup_track(&mut s, 1); // (a member leaves: 2 and 3 now follow the ungrouped 1)
        assert_eq!(depths_of(&s), vec![0, 0, 1, 1, 0, 1]);
        assert_eq!(group_header_of(&s, 2), 1);
    }

    #[test]
    fn folders190jf_normalize_and_nest() {
        let mut s = folder_song(&[0, 3, 1, 4]);
        assert!(normalize_folders(&mut s));
        assert_eq!(depths_of(&s), vec![0, 1, 1, 2]);
        let mut n = folder_song(&[0, 1, 1, 2, 0]);
        assert!(nest_track(&mut n, 2)); // 2 (with its child 3) under 1
        assert_eq!(depths_of(&n), vec![0, 1, 2, 3, 0]);
        assert!(!nest_track(&mut n, 2)); // already one under the track above
        assert!(!nest_track(&mut n, 0));
        let mut u = folder_song(&[0, 1, 2, 2, 0]);
        assert!(unnest_track(&mut u, 2));
        assert_eq!(names_of(&u), "0,1,3,2,4,");
        assert_eq!(depths_of(&u), vec![0, 1, 2, 1, 0]);
        assert!(!unnest_track(&mut u, 4));
    }

    #[test]
    fn folders190jf_move_folder_keeps_clips() {
        let mut s = folder_song(&[0, 1, 1, 0, 0]);
        for t in 0..5 {
            s.playlist.push(mk_clip(t, t as i64 * PPQ, PPQ));
        }
        assert_eq!(move_folder(&mut s, 0, 5, 0), 2);
        assert_eq!(names_of(&s), "3,4,0,1,2,");
        assert_eq!(depths_of(&s), vec![0, 0, 0, 1, 1]);
        for c in s.playlist.as_slice() {
            // each clip on its old track's new row
            assert_eq!(s.playlist_tracks[c.track as usize].name, (c.start / PPQ).to_string());
        }
        assert_eq!(move_folder(&mut s, 1, 3, 1), 2);
        assert_eq!(names_of(&s), "3,0,4,1,2,");
        assert_eq!(depths_of(&s), vec![0, 0, 1, 1, 1]);
        assert_eq!(move_folder(&mut s, 0, 0, 5), 0);
        assert_eq!(folder_depth(&s, 0), 0);
        let mut t = folder_song(&[0, 1, 1, 1]);
        assert_eq!(move_folder(&mut t, 2, 3, 2), 2);
        assert_eq!(depths_of(&t), vec![0, 1, 2, 1]);
        assert_eq!(move_folder(&mut t, 9, 0, 0), -1);
    }

    #[test]
    fn folders190jf_fl_group_mute_and_solo() {
        let mut s = folder_song(&[0, 1, 1, 0, 0]);
        assert_eq!(group_mute_set(&s, 2), vec![0, 1, 2]);
        assert!(group_mute_set(&s, 3).is_empty());
        assert!(mute_group(&mut s, 2, &[]));
        assert!(s.playlist_tracks[0].muted && s.playlist_tracks[1].muted && s.playlist_tracks[2].muted && !s.playlist_tracks[3].muted);
        s.playlist_tracks[1].muted = false;
        assert!(mute_group(&mut s, 1, &[])); // 1 was on: everything mutes
        assert!(s.playlist_tracks[0].muted && s.playlist_tracks[1].muted && s.playlist_tracks[2].muted);
        assert!(mute_group(&mut s, 0, &[])); // 0 was muted: everything plays
        assert!(!s.playlist_tracks[0].muted && !s.playlist_tracks[1].muted && !s.playlist_tracks[2].muted);
        assert!(!mute_group(&mut s, 4, &[]));
        s.playlist_tracks[4].muted = true;
        let mut memory = SoloMemory::new();
        assert!(solo_group(&mut s, 1, 5, Some(&mut memory), true));
        assert!(!s.playlist_tracks[0].muted && !s.playlist_tracks[2].muted && s.playlist_tracks[3].muted && s.playlist_tracks[4].muted);
        assert!(solo_group(&mut s, 1, 5, Some(&mut memory), true));
        assert!(!s.playlist_tracks[3].muted && s.playlist_tracks[4].muted); // restored
        assert!(solo_group(&mut s, 0, 5, None, false));
        assert!(solo_group(&mut s, 0, 5, None, false));
        assert!(!s.playlist_tracks[4].muted); // without restore: everything plays
        let n = folder_song(&[0, 1, 2, 2, 1]);
        assert_eq!(group_mute_set(&n, 1), vec![1, 2, 3]);
        assert_eq!(group_mute_set(&n, 3), vec![1, 2, 3]);
        assert_eq!(group_mute_set(&n, 4), vec![0, 1, 2, 3, 4]);
    }

    #[test]
    fn flui104_track_group_rules() {
        let mut song = Song::default();
        song.playlist_tracks.resize(8, PlaylistTrack::default());
        group_with_above(&mut song, 2);
        group_with_above(&mut song, 3);
        group_with_above(&mut song, 6);
        group_with_above(&mut song, 0); // track 0 can't join a group
        assert!(!song.playlist_tracks[0].grouped);
        assert!(is_group_header(&song, 1) && is_group_header(&song, 5));
        assert!(!is_group_header(&song, 0) && !is_group_header(&song, 2) && !is_group_header(&song, 4));
        assert_eq!(group_header_of(&song, 3), 1);
        assert_eq!(group_header_of(&song, 4), -1);
        assert_eq!(group_header_of(&song, 6), 5);
        assert_eq!(group_members(&song, 1), vec![2, 3]);
        assert!(group_members(&song, 2).is_empty());
        set_group_collapsed(&mut song, 3, true); // any track of the group folds it
        assert!(song.playlist_tracks[1].collapsed);
        assert!(is_folded_away(&song, 2) && is_folded_away(&song, 3));
        assert!(!is_folded_away(&song, 1) && !is_folded_away(&song, 6));
        song.playlist_tracks[5].colour = 0xFF12_3456;
        colour_group(&mut song, 6);
        assert_eq!(song.playlist_tracks[6].colour, 0xFF12_3456);
        assert_eq!(song.playlist_tracks[4].colour, 0);
        ungroup_track(&mut song, 2);
        assert!(!song.playlist_tracks[2].grouped && group_header_of(&song, 3) == 2);
        assert!(!is_group_header(&song, 1));
        ungroup_track(&mut song, 1); // a header stays as it is (ungrouped already)
        assert!(!song.playlist_tracks[1].grouped);
    }

    #[test]
    fn community190ri_move_selected_tracks() {
        // From tests/Community190riTests.inc (moveTrackBlock past a whole group at once).
        let mut s = Song::default();
        s.playlist_tracks.resize(10, PlaylistTrack::default());
        for i in 0..10 {
            s.playlist_tracks[i].name = (i + 1).to_string();
        }
        s.playlist_tracks[5].grouped = true;
        s.playlist_tracks[6].grouped = true; // (5 heads 6 and 7)
        let mut moved = move_track_block(&mut s, &[1, 2, 3], 1, 10);
        assert_eq!(moved, vec![4, 5, 6]);
        assert_eq!(names_of(&s), "1,5,6,7,2,3,4,8,9,10,");
        assert!(s.playlist_tracks[2].grouped && s.playlist_tracks[3].grouped && !s.playlist_tracks[4].grouped);
        moved = move_track_block(&mut s, &moved, -1, 10); // (and back up, past the group again)
        assert_eq!(moved, vec![1, 2, 3]);
        assert_eq!(names_of(&s), "1,2,3,4,5,6,7,8,9,10,");
        assert_eq!(move_track_block(&mut s, &[0, 2], -1, 10), vec![0, 2]); // (the top: nothing)
        assert_eq!(move_track_block(&mut s, &[0, 2], 1, 10), vec![1, 3]);
    }

    #[test]
    fn p2_swap_and_solo_tracks() {
        // From tests/WorkflowP2Tests.inc (p2_playlist_tracks_and_chop, track half).
        let mut song = Song::default();
        song.playlist_tracks.resize(2, PlaylistTrack::default());
        song.playlist_tracks[1].name = "B".to_string();
        song.playlist = crate::cowvector::CowVector::from_vec(vec![mk_clip(0, 0, 100), mk_clip(1, 0, 100), mk_clip(2, 0, 100)]);
        insert_track(&mut song, 1);
        assert_eq!(song.playlist.as_slice()[1].track, 2);
        assert_eq!(song.playlist.as_slice()[2].track, 3);
        assert_eq!(song.playlist_tracks[2].name, "B");
        assert!(song.playlist_tracks[1].name.is_empty());
        swap_tracks(&mut song, 2, 3);
        assert_eq!(song.playlist.as_slice()[1].track, 3);
        assert_eq!(song.playlist.as_slice()[2].track, 2);
        assert_eq!(song.playlist_tracks[3].name, "B");
        remove_track(&mut song, 2);
        assert_eq!(song.playlist.size(), 2);
        assert_eq!(song.playlist.as_slice()[1].track, 2);
        assert_eq!(song.playlist_tracks[2].name, "B");
        song.playlist_tracks.resize(4, PlaylistTrack::default());
        // keep the names/mutes the C++ test leaves behind: tracks 0..3, "B" at 2
        solo_track(&mut song, 1, 4, None, false);
        assert!(!song.playlist_tracks[1].muted && song.playlist_tracks[0].muted && song.playlist_tracks[3].muted);
        solo_track(&mut song, 1, 4, None, false); // again: everything plays
        assert!(!song.playlist_tracks[0].muted && !song.playlist_tracks[3].muted);
    }

    #[test]
    fn round166e_note_template_and_nearest_note() {
        // From tests/Round166eTests.inc.
        let clicked = Note { velocity: 0.3, pan: -0.5, release: 0.9, fine_pitch: 20.0, mod_x: 0.1, mod_y: 0.8, ..Default::default() };
        let mut t = NoteTemplate::default();
        let mut fresh = Note::default();
        t.apply_to(&mut fresh); // the defaults before any click
        assert_eq!(fresh.velocity, Note::default().velocity);
        assert_eq!(fresh.pan, 0.0);
        t.take_from(&clicked);
        t.apply_to(&mut fresh);
        assert_eq!((fresh.velocity, fresh.pan, fresh.release, fresh.fine_pitch, fresh.mod_x, fresh.mod_y), (0.3, -0.5, 0.9, 20.0, 0.1, 0.8));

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

    #[test]
    fn rea167j_arrow_move_and_monophonic_paint() {
        // From tests/Rea167jTests.inc and tests/Playlist189nTests.inc.
        assert!(arrow_move(Arrow::Up, false, true, false).handled && arrow_move(Arrow::Up, false, true, false).keys == 1);
        assert_eq!(arrow_move(Arrow::Down, false, true, false).keys, -1);
        assert_eq!(arrow_move(Arrow::Up, true, false, false).keys, 12);
        assert_eq!(arrow_move(Arrow::Down, true, false, false).keys, -12);
        assert_eq!(arrow_move(Arrow::Up, false, false, false).keys, 1); // plain arrows = Shift (LYNX extra)
        assert_eq!(arrow_move(Arrow::Right, false, true, false).grid_steps, 1);
        assert_eq!(arrow_move(Arrow::Left, false, true, false).grid_steps, -1);
        assert_eq!(arrow_move(Arrow::Left, false, true, false).keys, 0);
        assert!(!arrow_move(Arrow::Right, true, true, false).handled);
        assert!(!arrow_move(Arrow::Right, true, false, false).handled);
        assert!(!arrow_move(Arrow::Up, false, false, true).handled);
        assert!(!arrow_move(Arrow::Up, true, true, false).handled);
        assert!(!monophonic_paint(false, false)); // FL's default: plain strokes layer notes
        assert!(monophonic_paint(true, false)); // Shift paints monophonically
        assert!(monophonic_paint(false, true)); // the option on: plain strokes are monophonic
        assert!(!monophonic_paint(true, true)); // and Shift layers
    }

    #[test]
    fn sort_by_start_tracking_is_stable_and_updates_tracked() {
        // The generic behind sortTracking (NoteEdit.h), as PlaylistComponent uses it on clips.
        let mut clips = vec![mk_clip(2, 300, 10), mk_clip(0, 100, 10), mk_clip(1, 100, 10), mk_clip(3, 200, 10)];
        let mut tracked = vec![0, 2, 3, 9, -1];
        sort_by_start_tracking(&mut clips, &mut tracked, |c| c.start);
        assert_eq!(clips.iter().map(|c| c.track).collect::<Vec<_>>(), vec![0, 1, 3, 2]); // stable at 100
        assert_eq!(tracked, vec![3, 1, 2, 9, -1]);
        let mut p = space_pattern(&[(300, 10), (100, 10), (200, 10)], 0);
        let mut tracked = vec![0, 1];
        sort_tracking(&mut p, &mut tracked);
        assert_eq!(starts_lengths(&p), vec![(100, 10), (200, 10), (300, 10)]);
        assert_eq!(tracked, vec![2, 0]);
    }

    #[test]
    fn paint_stride_rounds_up_to_the_snap_190sq() {
        assert_eq!(paint_stride(624, 960), 960);        // a 0.65-beat one-shot, Beat snap: every beat
        assert_eq!(paint_stride(1664, 960), 1920);      // 1.73 beats: every 2 beats
        assert_eq!(paint_stride(1664, 240), 1680);      // Step snap: 7 steps
        assert_eq!(paint_stride(2688, 240), 2880);      // 2.8 beats: 12 steps
        assert_eq!(paint_stride(1920, 960), 1920);      // a whole multiple stays
        assert_eq!(paint_stride(624, 1), 624);
        assert_eq!(paint_stride(624, 0), 624); // no snap: end to end
        assert_eq!(paint_stride(0, 960), 960);
        assert_eq!(paint_stride(0, 1), 1);
    }
}

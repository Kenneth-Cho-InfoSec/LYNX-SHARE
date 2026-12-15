//! Note and Playlist editing helpers. Port of `core/NoteEdit.{h,cpp}` (the Playlist time
//! commands and the track-folder model; the Piano roll tools come in their own batches).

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

pub fn sort_tracking(pattern: &mut Pattern, tracked: &mut [i32]) {
    // sort notes by start and update tracked indices to the new positions
    let notes_vec = pattern.notes.edit();
    let mut order: Vec<usize> = (0..notes_vec.len()).collect();
    order.sort_by(|&a, &b| notes_vec[a].start.cmp(&notes_vec[b].start));
    let mut new_index = vec![0usize; order.len()];
    let mut sorted: Vec<Note> = Vec::with_capacity(order.len());
    for (j, &old) in order.iter().enumerate() {
        new_index[old] = j;
        sorted.push(notes_vec[old].clone());
    }
    *notes_vec = sorted;
    for t in tracked.iter_mut() {
        if *t >= 0 && (*t as usize) < new_index.len() {
            *t = new_index[*t as usize] as i32;
        }
    }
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

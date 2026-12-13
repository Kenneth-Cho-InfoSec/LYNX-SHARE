//! Pattern and Channel Rack operations. Port of `src/core/RackOps.h` + `RackOps.cpp`.

use std::sync::atomic::{AtomicBool, Ordering};

use super::channel::{ChannelDef, InstrumentKind};
use super::clip::{Clip, ClipKind};
use super::note::Note;
use super::pattern::Pattern;
use super::meter::Meter;
use super::values::StretchMethod;
use super::song::Song;
use crate::midicontrols;
use crate::layoutstyle;

pub const TICKS_PER_STEP: i64 = super::meter::TICKS_PER_STEP;

// LYNX's colour palette for patterns, channels and inserts.
pub fn lynx_palette() -> [u32; 12] {
    [
        0xffd94a4f, 0xffe07a3f, 0xffd9b23c, 0xff8fbf45, 0xff3fae6a, 0xff35a8a0, 0xff3d8fd1, 0xff5b6ee0,
        0xff8a5cd6, 0xffc25bb0, 0xffd9668c, 0xff7d8794,
    ]
}

pub fn random_palette_colour(current: u32, seed: u32) -> u32 {
    let palette = lynx_palette();
    let mut x = seed.wrapping_mul(2654435761).wrapping_add(0x9e3779b9);
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    let mut index = (x as usize) % palette.len();
    if palette[index] == current {
        index = (index + 1 + ((x >> 8) as usize) % (palette.len() - 1)) % palette.len();
    }
    palette[index]
}

pub fn restretchable_channels(song: &Song) -> i32 {
    song.channels
        .iter()
        .filter(|c| {
            (c.instrument == InstrumentKind::Sampler || c.instrument == InstrumentKind::AudioClip)
                && !c.sample_path.is_empty()
                && c.sampler.keep_pitch
                && c.sampler.stretch_beats > 0.0
        })
        .count() as i32
}

// ---- local boundaries -------------------------------------------------------------
// CopyName is not ported yet; the lines this module needs are here.

pub fn set_track_clips_shown(on: bool) {
    super::trackclips::set_shown_in_selector(on);
}

fn listed_in_selector(song: &Song, pattern: i32) -> bool {
    super::trackclips::listed_in_selector(song, pattern)
}

fn step_listed(song: &Song, delta: i32) -> i32 {
    super::trackclips::step_listed(song, delta)
}

fn copy_number(name: &str) -> (String, i32) {
    let base = name.to_string();
    if let Some(hash) = name.rfind(" #") {
        if hash > 0 {
            let digits = &name[hash + 2..];
            if !digits.is_empty()
                && digits.len() <= 6
                && digits.bytes().all(|b| b.is_ascii_digit())
            {
                if let Ok(n) = digits.parse::<i32>() {
                    if n >= 1 {
                        return (name[..hash].to_string(), n);
                    }
                }
            }
        }
    }
    (base, 0)
}

fn copy_name_next(name: &str, taken: impl Fn(&str) -> bool) -> String {
    let (base, n) = copy_number(name);
    let mut n = n.max(1) + 1;
    loop {
        let made = format!("{base} #{n}");
        if !taken(&made) {
            return made;
        }
        n += 1;
    }
}

fn default_pattern_number(name: &str) -> i32 {
    const PREFIX: &str = "Pattern ";
    if name.len() <= PREFIX.len() || name.len() > PREFIX.len() + 6 || !name.starts_with(PREFIX) {
        return 0;
    }
    let digits = &name[PREFIX.len()..];
    if digits.starts_with('0') || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return 0;
    }
    digits.parse().unwrap_or(0)
}

// ---- patterns ---------------------------------------------------------------------

pub fn is_pattern_empty(pattern: &Pattern) -> bool {
    pattern.notes.is_empty()
}

pub fn step_pattern(song: &Song, delta: i32) -> i32 {
    if song.patterns.is_empty() {
        return 0;
    }
    step_listed(song, delta)
}

pub fn find_next_empty_pattern(song: &Song, from: i32) -> i32 {
    let count = song.patterns.len() as i32;
    for i in 1..count {
        let index = (((from + i) % count) + count) % count;
        if is_pattern_empty(&song.patterns[index as usize]) && !song.patterns[index as usize].track_clip {
            return index;
        }
    }
    -1
}

pub fn new_pattern_name(song: &Song) -> String {
    let mut n = 1;
    loop {
        let name = format!("Pattern {n}");
        if !song.patterns.iter().any(|p| p.name == name) {
            return name;
        }
        n += 1;
    }
}

pub fn goto_next_empty_pattern(song: &mut Song) -> i32 {
    let mut index = find_next_empty_pattern(song, song.current_pattern);
    if index < 0 {
        if !song.patterns.is_empty()
            && is_pattern_empty(&song.active_pattern())
            && !song.active_pattern().track_clip
        {
            return song.current_pattern;
        }
        let name = new_pattern_name(song);
        song.patterns.push(Pattern { name, ..Default::default() });
        index = song.patterns.len() as i32 - 1;
    }
    song.current_pattern = index;
    index
}

pub fn goto_first_empty_pattern(song: &mut Song) -> i32 {
    for i in 0..song.patterns.len() {
        if is_pattern_empty(&song.patterns[i]) && !song.patterns[i].track_clip {
            song.current_pattern = i as i32;
            return i as i32;
        }
    }
    let name = new_pattern_name(song);
    song.patterns.push(Pattern { name, ..Default::default() });
    song.current_pattern = song.patterns.len() as i32 - 1;
    song.current_pattern
}

fn shift_pattern_clips(song: &mut Song, index: i32, delta: i32) {
    song.for_each_clip_list(|clips| {
        for c in clips {
            if c.kind == ClipKind::Pattern && c.pattern >= index {
                c.pattern += delta;
            }
        }
    });
    super::patternblocks::shift_patterns(song, index, delta);
}

pub fn insert_pattern(song: &mut Song, index: i32, name: &str) -> i32 {
    let index = index.clamp(0, song.patterns.len() as i32);
    shift_pattern_clips(song, index, 1);
    song.patterns.insert(index as usize, Pattern { name: name.to_string(), ..Default::default() });
    song.current_pattern = index;
    index
}

pub fn split_pattern_by_channel(song: &mut Song, index: i32, keep_pattern_name: bool) -> i32 {
    if index < 0 || index as usize >= song.patterns.len() {
        return 0;
    }
    let source = song.patterns[index as usize].clone();
    let mut channels: Vec<i32> = Vec::new();
    for n in source.notes.iter() {
        if !channels.contains(&n.channel) {
            channels.push(n.channel);
        }
    }
    channels.sort();
    if channels.len() < 2 {
        return 0;
    }
    let length = if source.length_ticks != 0 { source.length_ticks } else { source.effective_length(song.meter()) };
    let channel_name = |song: &Song, channel: i32| -> String {
        if channel >= 0 && (channel as usize) < song.channels.size() {
            song.channels[channel as usize].name.clone()
        } else {
            format!("Channel {}", channel + 1)
        }
    };
    let name_for = |song: &Song, channel: i32| {
        if keep_pattern_name {
            format!("{} - {}", source.name, channel_name(song, channel))
        } else {
            channel_name(song, channel)
        }
    };
    let only = |p: &mut Pattern, channel: i32| {
        p.notes = crate::cowvector::CowVector::from_vec(
            source.notes.iter().filter(|n| n.channel == channel).cloned().collect(),
        );
        p.channel_loops = source.channel_loops.iter().filter(|l| l.channel == channel).cloned().collect();
    };

    let first_name = name_for(song, channels[0]);
    {
        let first = &mut song.patterns[index as usize];
        only(first, channels[0]);
        first.name = first_name;
        first.length_ticks = length;
    }
    let mut created = Vec::new();
    for &channel in &channels[1..] {
        let mut p = Pattern {
            name: name_for(song, channel),
            length_ticks: length,
            colour: source.colour,
            loop_on: source.loop_on,
            loop_mode: source.loop_mode,
            ..Default::default()
        };
        only(&mut p, channel);
        created.push(p);
    }
    shift_pattern_clips(song, index + 1, created.len() as i32);
    let count = created.len() as i32;
    for (k, p) in created.into_iter().enumerate() {
        song.patterns.insert(index as usize + 1 + k, p);
    }
    if song.current_pattern > index {
        song.current_pattern += count;
    }
    count
}

pub mod patternclone {
    use std::sync::atomic::{AtomicBool, Ordering};
    static KEEP_NAMES: AtomicBool = AtomicBool::new(true);
    pub fn keep_names() -> bool {
        KEEP_NAMES.load(Ordering::Relaxed)
    }
    pub fn set_keep_names(on: bool) {
        KEEP_NAMES.store(on, Ordering::Relaxed);
    }
}

pub fn clone_pattern(song: &mut Song, index: i32, keep_names: bool) -> i32 {
    if index < 0 || index as usize >= song.patterns.len() {
        return -1;
    }
    let mut copy = song.patterns[index as usize].clone();
    let taken = |song: &Song, name: &str| song.patterns.iter().any(|p| p.name == name);
    if keep_names || default_pattern_number(&copy.name) == 0 {
        copy.name = copy_name_next(&copy.name, |n| taken(song, n));
    } else if copy.name == format!("Pattern {}", index + 1) {
        let mut i = song.patterns.len();
        while i > index as usize + 1 {
            i -= 1;
            if song.patterns[i].name == format!("Pattern {}", i + 1) && !taken(song, &format!("Pattern {}", i + 2)) {
                song.patterns[i].name = format!("Pattern {}", i + 2);
            }
        }
        copy.name = format!("Pattern {}", index + 2);
        if taken(song, &copy.name) {
            copy.name = new_pattern_name(song);
        }
    } else {
        copy.name = new_pattern_name(song);
    }
    shift_pattern_clips(song, index + 1, 1);
    song.patterns.insert(index as usize + 1, copy);
    song.current_pattern = index + 1;
    index + 1
}

pub fn transpose_patterns(song: &mut Song, patterns: &[i32], channels: &[i32], semitones: i32) -> i32 {
    let mut changed = 0;
    for p in 0..song.patterns.len() {
        if !patterns.contains(&(p as i32)) {
            continue;
        }
        for n in song.patterns[p].notes.edit() {
            if !channels.is_empty() && !channels.contains(&n.channel) {
                continue;
            }
            let key = (n.key + semitones.clamp(-127, 127)).clamp(0, 127);
            if key != n.key {
                changed += 1;
            }
            n.key = key;
        }
    }
    changed
}

pub fn move_pattern(song: &mut Song, index: i32, delta: i32) -> bool {
    let other = index + if delta < 0 { -1 } else { 1 };
    if delta == 0 || index < 0 || index as usize >= song.patterns.len() || other < 0 || other as usize >= song.patterns.len() {
        return false;
    }
    song.patterns.swap(index as usize, other as usize);
    song.for_each_clip_list(|clips| {
        for c in clips {
            if c.kind == ClipKind::Pattern {
                c.pattern = if c.pattern == index { other } else if c.pattern == other { index } else { c.pattern };
            }
        }
    });
    super::patternblocks::swap_patterns(song, index, other);
    if song.current_pattern == index {
        song.current_pattern = other;
    } else if song.current_pattern == other {
        song.current_pattern = index;
    }
    true
}

// ---- pattern hygiene --------------------------------------------------------------

pub fn unused_patterns(song: &Song) -> Vec<i32> {
    let mut used = vec![false; song.patterns.len()];
    let mark = |used: &mut Vec<bool>, c: &Clip| {
        if c.kind == ClipKind::Pattern && c.pattern >= 0 && (c.pattern as usize) < used.len() {
            used[c.pattern as usize] = true;
        }
    };
    for c in song.playlist.iter() {
        mark(&mut used, c);
    }
    for a in &song.arrangements {
        for c in a.clips.iter() {
            mark(&mut used, c);
        }
    }
    for list in &song.blocks {
        if list.pattern >= 0 && (list.pattern as usize) < used.len() {
            used[list.pattern as usize] = true;
        }
    }
    for a in &song.arrangements {
        for b in &a.blocks {
            if b.pattern >= 0 && (b.pattern as usize) < used.len() {
                used[b.pattern as usize] = true;
            }
        }
    }
    for c in song.channels.iter() {
        if c.loop_starter_pattern >= 0 && (c.loop_starter_pattern as usize) < used.len() {
            used[c.loop_starter_pattern as usize] = true;
        }
    }
    (0..used.len() as i32).filter(|&p| !used[p as usize]).collect()
}

pub fn delete_patterns(song: &mut Song, mut indices: Vec<i32>) -> i32 {
    indices.sort();
    indices.dedup();
    let mut removed = 0;
    for &i in indices.iter().rev() {
        if i >= 0 && (i as usize) < song.patterns.len() && song.patterns.len() > 1 {
            song.remove_pattern(i);
            removed += 1;
        }
    }
    removed
}

pub fn reorder_patterns(song: &mut Song, order: &[i32]) {
    let n = song.patterns.len() as i32;
    if order.len() as i32 != n {
        return;
    }
    let mut where_ = vec![-1; n as usize];
    for (k, &old) in order.iter().enumerate() {
        if old < 0 || old >= n || where_[old as usize] >= 0 {
            return;
        }
        where_[old as usize] = k as i32;
    }
    let moved: Vec<Pattern> = order.iter().map(|&old| song.patterns[old as usize].clone()).collect();
    song.patterns = moved;
    let remap = |p: i32| if p >= 0 && p < n { where_[p as usize] } else { p };
    song.for_each_clip_list(|clips| {
        for c in clips {
            if c.kind == ClipKind::Pattern {
                c.pattern = remap(c.pattern);
            }
        }
    });
    song.for_each_block_list(|list| {
        for b in list.iter_mut() {
            b.pattern = remap(b.pattern);
        }
        super::patternblocks::normalize(list, n);
    });
    for c in song.channels.edit() {
        if c.loop_starter_pattern >= 0 {
            c.loop_starter_pattern = remap(c.loop_starter_pattern);
        }
    }
    song.current_pattern = remap(song.current_pattern);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PatternSort {
    Name,
    Colour,
}

fn colour_key(argb: u32) -> (i32, i32) {
    let r = ((argb >> 16) & 0xff) as i32;
    let g = ((argb >> 8) & 0xff) as i32;
    let b = (argb & 0xff) as i32;
    let hi = r.max(g).max(b);
    let lo = r.min(g).min(b);
    let mut hue = 0;
    if hi != lo {
        let d = (hi - lo) as f64;
        let mut h = if hi == r {
            (g - b) as f64 / d
        } else if hi == g {
            2.0 + (b - r) as f64 / d
        } else {
            4.0 + (r - g) as f64 / d
        };
        hue = (h * 60.0).round() as i32;
        if hue < 0 {
            hue += 360;
        }
    }
    (if hi == lo { 361 } else { hue }, hi + lo)
}

fn same_content(a: &Pattern, b: &Pattern) -> bool {
    a.notes.as_slice() == b.notes.as_slice()
        && a.set_length() == b.set_length()
        && a.events == b.events
        && a.loop_on == b.loop_on
        && a.loop_mode == b.loop_mode
        && a.channel_loops == b.channel_loops
        && a.markers == b.markers
        && a.loop_starter_genre == b.loop_starter_genre
        && a.auto_notes.as_slice() == b.auto_notes.as_slice()
}

pub fn sort_patterns(song: &mut Song, by: PatternSort) {
    let mut order: Vec<i32> = (0..song.patterns.len() as i32).collect();
    match by {
        PatternSort::Name => {
            let keys: Vec<String> = song.patterns.iter().map(|p| p.name.to_lowercase()).collect();
            order.sort_by(|&a, &b| keys[a as usize].cmp(&keys[b as usize]));
        }
        PatternSort::Colour => {
            order.sort_by(|&a, &b| {
                let ca = song.patterns[a as usize].colour;
                let cb = song.patterns[b as usize].colour;
                if (ca == 0) != (cb == 0) {
                    return if cb == 0 { std::cmp::Ordering::Less } else { std::cmp::Ordering::Greater };
                }
                if ca != 0 {
                    return colour_key(ca).cmp(&colour_key(cb));
                }
                std::cmp::Ordering::Equal
            });
        }
    }
    reorder_patterns(song, &order);
}

pub fn identical_patterns(song: &Song) -> Vec<Vec<i32>> {
    let mut groups = Vec::new();
    let mut grouped = vec![false; song.patterns.len()];
    for a in 0..song.patterns.len() {
        let pa = &song.patterns[a];
        if grouped[a] || (pa.notes.is_empty() && pa.events.is_empty() && pa.auto_notes.is_empty()) {
            continue;
        }
        let mut group = vec![a as i32];
        for b in a + 1..song.patterns.len() {
            if !grouped[b] && same_content(pa, &song.patterns[b]) {
                group.push(b as i32);
                grouped[b] = true;
            }
        }
        if group.len() > 1 {
            groups.push(group);
        }
    }
    groups
}

pub fn merge_identical_patterns(song: &mut Song) -> i32 {
    let groups = identical_patterns(song);
    if groups.is_empty() {
        return 0;
    }
    let mut target: Vec<i32> = (0..song.patterns.len() as i32).collect();
    let mut duplicates = Vec::new();
    for g in &groups {
        for &k in &g[1..] {
            target[k as usize] = g[0];
            duplicates.push(k);
        }
    }
    let count = target.len() as i32;
    song.for_each_clip_list(|clips| {
        for c in clips {
            if c.kind == ClipKind::Pattern && c.pattern >= 0 && (c.pattern as usize) < target.len() {
                c.pattern = target[c.pattern as usize];
            }
        }
    });
    song.for_each_block_list(|list| {
        for b in list.iter_mut() {
            if b.pattern >= 0 && (b.pattern as usize) < target.len() {
                b.pattern = target[b.pattern as usize];
            }
        }
        super::patternblocks::normalize(list, count);
    });
    for c in song.channels.edit() {
        if c.loop_starter_pattern >= 0 && (c.loop_starter_pattern as usize) < target.len() {
            c.loop_starter_pattern = target[c.loop_starter_pattern as usize];
        }
    }
    if song.current_pattern >= 0 && (song.current_pattern as usize) < target.len() {
        song.current_pattern = target[song.current_pattern as usize];
    }
    delete_patterns(song, duplicates)
}

// ---- step sequencer ---------------------------------------------------------------

pub fn pattern_steps(song: &Song, pattern: &Pattern) -> i32 {
    ((pattern.effective_length(song.meter()) / TICKS_PER_STEP) as i32).clamp(1, 512)
}

pub fn shows_note_preview(pattern: &Pattern, channel: i32) -> bool {
    pattern.notes.iter().any(|n| {
        n.channel == channel && (n.start % TICKS_PER_STEP != 0 || n.length > TICKS_PER_STEP || n.key != 60 || n.slide || n.porta)
    })
}

pub fn shows_note_preview_in_view(pattern: &Pattern, channel: i32, piano_roll_view: bool) -> bool {
    piano_roll_view || shows_note_preview(pattern, channel)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PreviewSpan {
    pub x: i32,
    pub width: i32,
    pub fitted: bool,
}

pub fn note_preview_span(grid_width: i32, visible_width: i32, scroll_x: i32, complete: bool) -> PreviewSpan {
    if !complete || visible_width <= 0 || grid_width <= visible_width {
        return PreviewSpan { x: 0, width: grid_width, fitted: false };
    }
    PreviewSpan { x: scroll_x.max(0), width: visible_width, fitted: true }
}

pub fn channel_key_range(pattern: &Pattern, channel: i32) -> (i32, i32) {
    let mut low = 128;
    let mut high = -1;
    for n in pattern.notes.iter() {
        if n.channel == channel {
            low = low.min(n.key);
            high = high.max(n.key);
        }
    }
    if high < 0 { (60, 60) } else { (low, high) }
}

pub fn euclidean_rhythm(pulses: i32, steps: i32, rotation: i32) -> Vec<bool> {
    if steps <= 0 {
        return Vec::new();
    }
    let pulses = pulses.clamp(0, steps);
    let mut out = vec![false; steps as usize];
    for i in 0..steps {
        out[i as usize] = pulses > 0 && (i * pulses) % steps < pulses;
    }
    let rotation = ((rotation % steps) + steps) % steps;
    out.rotate_right(rotation as usize);
    out
}

pub fn fill_every_steps(pattern: &mut Pattern, channel: i32, every: i32, steps: i32, offset: i32) {
    let every = every.max(1);
    let mut s = offset.max(0);
    while s < steps {
        if !pattern.has_step(channel, s) {
            pattern.toggle_step(channel, s, false);
        }
        s += every;
    }
}

pub fn length_with_step(length_ticks: i64, step: i32, ticks_per_step: i64, bar_ticks: i64) -> i64 {
    let end = (step as i64 + 1) * ticks_per_step;
    if length_ticks <= 0 || step < 0 || end <= length_ticks || bar_ticks <= 0 {
        return length_ticks;
    }
    (end + bar_ticks - 1) / bar_ticks * bar_ticks
}

pub fn notes_end(pattern: &Pattern) -> i64 {
    let mut end = 0;
    for n in pattern.notes.iter().chain(pattern.auto_notes.iter()) {
        end = end.max(n.start + n.length.max(1));
    }
    end
}

pub fn grow_set_length_to_notes(pattern: &mut Pattern, end_before: i64, bar_ticks: i64) -> bool {
    if pattern.set_length() <= 0 || bar_ticks <= 0 {
        return false;
    }
    let end = notes_end(pattern);
    if end <= pattern.length_ticks || (end <= end_before && !pattern.track_clip) {
        return false;
    }
    if pattern.markers.iter().any(|m| m.action == super::marker::Marker::PATTERN_LENGTH) {
        return false;
    }
    pattern.length_ticks = (end + bar_ticks - 1) / bar_ticks * bar_ticks;
    true
}

pub fn set_step_rhythm(pattern: &mut Pattern, channel: i32, rhythm: &[bool], steps: i32) {
    let end = steps as i64 * TICKS_PER_STEP;
    let notes = pattern.notes.edit();
    notes.retain(|n| !(n.channel == channel && n.start < end && n.start % TICKS_PER_STEP == 0));
    if !rhythm.is_empty() {
        for s in 0..steps {
            if rhythm[s as usize % rhythm.len()] {
                notes.push(Note { start: s as i64 * TICKS_PER_STEP, channel, ..Default::default() });
            }
        }
    }
    pattern.sort_notes();
}

pub fn rotate_steps(pattern: &mut Pattern, channel: i32, delta: i32, steps: i32) {
    if steps <= 0 {
        return;
    }
    let length = steps as i64 * TICKS_PER_STEP;
    let shift = delta as i64 * TICKS_PER_STEP;
    for n in pattern.notes.edit() {
        if n.channel == channel && n.start < length {
            n.start = ((n.start + shift) % length + length) % length;
        }
    }
    pattern.sort_notes();
}

pub fn has_piano_roll_notes(pattern: &Pattern) -> bool {
    pattern
        .notes
        .iter()
        .any(|n| n.start % TICKS_PER_STEP != 0 || n.key != 60 || n.length > TICKS_PER_STEP)
}

pub fn notes_in_step(pattern: &Pattern, channel: i32, step: i32) -> Vec<i32> {
    let from = step as i64 * TICKS_PER_STEP;
    (0..pattern.notes.size() as i32)
        .filter(|&i| {
            let n = &pattern.notes[i as usize];
            n.channel == channel && n.start >= from && n.start < from + TICKS_PER_STEP
        })
        .collect()
}

// ---- channel organisation ---------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChannelSort {
    Name,
    Colour,
    Insert,
    Type,
}

pub fn channel_sort_order(song: &Song, by: ChannelSort) -> Vec<i32> {
    let mut order: Vec<i32> = (0..song.channels.size() as i32).collect();
    let hue = |argb: u32| -> f64 {
        if argb == 0 {
            return 1000.0;
        }
        let r = ((argb >> 16) & 0xff) as f64 / 255.0;
        let g = ((argb >> 8) & 0xff) as f64 / 255.0;
        let b = (argb & 0xff) as f64 / 255.0;
        let mx = r.max(g).max(b);
        let mn = r.min(g).min(b);
        let d = mx - mn;
        if d <= 1e-9 {
            return 400.0 + mx;
        }
        let mut h = if mx == r {
            ((g - b) / d) % 6.0
        } else if mx == g {
            (b - r) / d + 2.0
        } else {
            (r - g) / d + 4.0
        };
        h = if h < 0.0 { h * 60.0 + 360.0 } else { h * 60.0 };
        if h >= 345.0 { h - 360.0 } else { h }
    };
    let c = &song.channels;
    order.sort_by(|&a, &b| {
        let x = &c[a as usize];
        let y = &c[b as usize];
        match by {
            ChannelSort::Name => x.name.to_lowercase().cmp(&y.name.to_lowercase()),
            ChannelSort::Colour => hue(x.colour).partial_cmp(&hue(y.colour)).unwrap_or(std::cmp::Ordering::Equal),
            ChannelSort::Insert => {
                let kx = if x.mixer_track <= 0 { 1 << 20 } else { x.mixer_track };
                let ky = if y.mixer_track <= 0 { 1 << 20 } else { y.mixer_track };
                kx.cmp(&ky)
            }
            ChannelSort::Type => (x.instrument as i32).cmp(&(y.instrument as i32)),
        }
    });
    order
}

pub fn unused_channels(song: &Song) -> Vec<i32> {
    let mut used = vec![false; song.channels.size()];
    let mut mark = |used: &mut Vec<bool>, channel: i32| {
        if channel >= 0 && (channel as usize) < used.len() {
            used[channel as usize] = true;
        }
    };
    for p in &song.patterns {
        for n in p.notes.iter() {
            mark(&mut used, n.channel);
        }
    }
    let mut mark_clips = |used: &mut Vec<bool>, clips: &[Clip]| {
        for clip in clips {
            if clip.kind == ClipKind::Audio {
                mark(used, clip.channel);
            }
        }
    };
    mark_clips(&mut used, song.playlist.as_slice());
    for a in &song.arrangements {
        mark_clips(&mut used, a.clips.as_slice());
    }
    for a in song.automations.iter() {
        mark(&mut used, a.source.channel);
    }
    for c in 0..song.channels.size() {
        if used[c] && song.channels[c].instrument == InstrumentKind::Layer {
            for &k in &song.channels[c].layer.children {
                mark(&mut used, k);
            }
        }
    }
    (0..used.len() as i32).filter(|&i| !used[i as usize]).collect()
}

// ---- channel selection ------------------------------------------------------------

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChannelSelection {
    pub rows: Vec<i32>,
    pub anchor: i32,
}

impl ChannelSelection {
    pub fn contains(&self, row: i32) -> bool {
        self.rows.binary_search(&row).is_ok()
    }

    pub fn select_only(&mut self, row: i32) {
        self.rows = vec![row];
        self.anchor = row;
    }

    pub fn toggle(&mut self, row: i32) {
        match self.rows.binary_search(&row) {
            Ok(at) => {
                if self.rows.len() > 1 {
                    self.rows.remove(at);
                }
            }
            Err(at) => self.rows.insert(at, row),
        }
        self.anchor = row;
    }

    pub fn extend_to(&mut self, row: i32) {
        self.rows.clear();
        for r in self.anchor.min(row)..=self.anchor.max(row) {
            self.rows.push(r);
        }
    }

    pub fn select_all(&mut self, count: i32) {
        self.rows = (0..count.max(0)).collect();
    }

    pub fn clamp(&mut self, count: i32) {
        self.rows.retain(|&r| r >= 0 && r < count);
        if self.rows.is_empty() && count > 0 {
            self.rows = vec![self.anchor.clamp(0, count - 1)];
        }
        self.anchor = self.anchor.clamp(0, (count - 1).max(0));
    }
}

// ---- channel operations -----------------------------------------------------------

pub fn permute_channels(song: &mut Song, new_order: &[i32]) {
    let count = song.channels.size() as i32;
    if new_order.len() as i32 != count {
        return;
    }
    let mut new_index_of = vec![-1i32; count as usize];
    for (i, &old) in new_order.iter().enumerate() {
        if old < 0 || old >= count || new_index_of[old as usize] >= 0 {
            return;
        }
        new_index_of[old as usize] = i as i32;
    }
    let map = |channel: i32| {
        if channel >= 0 && channel < count { new_index_of[channel as usize] } else { channel }
    };
    let reordered: Vec<ChannelDef> = new_order.iter().map(|&old| song.channels[old as usize].clone()).collect();
    song.channels = crate::cowvector::CowVector::from_vec(reordered);
    for p in &mut song.patterns {
        for n in p.notes.edit() {
            n.channel = map(n.channel);
        }
        for l in &mut p.channel_loops {
            l.channel = map(l.channel);
        }
        p.sort_notes();
    }
    song.for_each_clip_list(|clips| {
        for c in clips {
            if c.kind == ClipKind::Audio {
                c.channel = map(c.channel);
            }
        }
    });
    song.for_each_target(|t| {
        if matches!(
            t.kind,
            super::automation::AutomationTargetKind::ChannelVolume
                | super::automation::AutomationTargetKind::ChannelPan
                | super::automation::AutomationTargetKind::ChannelParam
                | super::automation::AutomationTargetKind::ChannelAdjust
        ) {
            t.index = map(t.index);
        }
    });
    for a in song.automations.edit() {
        if a.source.channel >= 0 {
            a.source.channel = map(a.source.channel);
        }
    }
    for c in song.channels.edit() {
        for k in &mut c.layer.children {
            *k = map(*k);
        }
    }
}

pub fn move_channels(song: &mut Song, selection: &mut Vec<i32>, delta: i32) -> bool {
    let count = song.channels.size() as i32;
    selection.sort();
    selection.dedup();
    selection.retain(|&r| r >= 0 && r < count);
    if selection.is_empty()
        || delta == 0
        || (delta < 0 && selection[0] == 0)
        || (delta > 0 && selection[selection.len() - 1] == count - 1)
    {
        return false;
    }
    let mut order: Vec<i32> = (0..count).collect();
    let mut selected = vec![false; count as usize];
    for &r in selection.iter() {
        selected[r as usize] = true;
    }
    if delta < 0 {
        for i in 1..count {
            if selected[i as usize] && !selected[(i - 1) as usize] {
                order.swap(i as usize, (i - 1) as usize);
                selected.swap(i as usize, (i - 1) as usize);
            }
        }
    } else {
        for i in (0..count - 1).rev() {
            if selected[i as usize] && !selected[(i + 1) as usize] {
                order.swap(i as usize, (i + 1) as usize);
                selected.swap(i as usize, (i + 1) as usize);
            }
        }
    }
    permute_channels(song, &order);
    selection.clear();
    for i in 0..count {
        if selected[i as usize] {
            selection.push(i);
        }
    }
    true
}

fn unique_channel_name(song: &Song, name: &str) -> String {
    let taken = |n: &str| song.channels.iter().any(|c| c.name == n);
    if name.is_empty() || !taken(name) {
        return name.to_string();
    }
    copy_name_next(name, taken)
}

pub fn add_channel_routed(song: &mut Song, mut channel: ChannelDef, insert: i32) -> i32 {
    if insert >= 0 && (insert as usize) < song.mixer.size() {
        if !channel.name.is_empty() && song.channels.iter().any(|c| c.name == channel.name) {
            channel.name = copy_name_next(&channel.name, |n| song.channels.iter().any(|c| c.name == n));
        }
        let track = &mut song.mixer.edit()[insert as usize].name;
        if !channel.name.is_empty() && (track.is_empty() || *track == if insert == 0 { "Master".to_string() } else { format!("Insert {insert}") }) {
            *track = channel.name.clone();
        }
        channel.mixer_track = insert;
    } else {
        channel.mixer_track = song.claim_free_insert();
    }
    song.channels.push(channel);
    song.channels.size() as i32 - 1
}

pub fn new_channel_insert(song: &mut Song, style: layoutstyle::Style) -> i32 {
    if style == layoutstyle::Style::Pattern { 0 } else { song.claim_free_insert() }
}

pub fn insert_channel(song: &mut Song, index: i32, channel: ChannelDef) -> i32 {
    let count = song.channels.size() as i32;
    let index = index.clamp(0, count);
    song.channels.push(channel);
    let mut order: Vec<i32> = (0..index).collect();
    order.push(count);
    order.extend(index..count);
    permute_channels(song, &order);
    // RackAutomation's channelsInserted: the automation rows below stay below.
    for a in song.automations.edit() {
        if a.rack_slot >= index {
            a.rack_slot += 1;
        }
    }
    index
}

pub fn clone_channel(song: &mut Song, index: i32) -> i32 {
    if index < 0 || index as usize >= song.channels.size() {
        return -1;
    }
    let mut copy = song.channels[index as usize].clone();
    copy.freeze = Default::default();
    copy.name = unique_channel_name(song, &copy.name);
    insert_channel(song, index + 1, copy)
}

pub fn remove_channels(song: &mut Song, mut channels: Vec<i32>) -> i32 {
    channels.sort();
    channels.dedup();
    let mut removed = 0;
    for &c in channels.iter().rev() {
        if c >= 0 && (c as usize) < song.channels.size() {
            song.remove_channel(c);
            removed += 1;
        }
    }
    removed
}

pub fn is_insert_free(song: &Song, track: i32) -> bool {
    if track <= 0 || track as usize >= song.mixer.size() || song.mixer[track as usize].current {
        return false;
    }
    if song.channels.iter().any(|c| c.mixer_track == track) {
        return false;
    }
    if !song.mixer[track as usize].effects.is_empty() {
        return false;
    }
    for t in 1..song.mixer.size() as i32 {
        if t != track && song.routes(t, track) {
            return false;
        }
    }
    !song.insert_in_use(track)
}

pub fn send_channels_to_free_inserts(song: &mut Song, channels: &[i32]) -> Vec<i32> {
    let mut result = Vec::new();
    if song.mixer.is_empty() {
        song.mixer = crate::cowvector::CowVector::from_vec(Song::default_mixer(0));
    }
    for &channel in channels {
        if channel < 0 || channel as usize >= song.channels.size() {
            result.push(0);
            continue;
        }
        let mut track = 0;
        let own = song.channels[channel as usize].mixer_track;
        if own > 0
            && (own as usize) < song.mixer.size()
            && !(0..song.channels.size() as i32).any(|c| c != channel && song.channels[c as usize].mixer_track == own)
        {
            track = own;
        }
        let mut t = 1;
        while t < song.mixer.size() as i32 && track == 0 {
            if is_insert_free(song, t) {
                track = t;
            }
            t += 1;
        }
        if track == 0 && (song.mixer.size() as i32) < super::meter::MAX_MIXER_TRACKS {
            song.mixer.push(Default::default());
            track = song.mixer.size() as i32 - 1;
        }
        if track > 0 {
            let c = &song.channels[channel as usize];
            let (name, colour) = (c.name.clone(), c.colour);
            song.channels.edit()[channel as usize].mixer_track = track;
            song.mixer.edit()[track as usize].name = name;
            song.mixer.edit()[track as usize].colour = colour;
        }
        result.push(track);
    }
    result
}

// ---- Channel settings "Misc" tab ---------------------------------------------------

pub fn channel_has_mono(c: &ChannelDef) -> bool {
    !matches!(
        c.instrument,
        InstrumentKind::AudioClip
            | InstrumentKind::Controller
            | InstrumentKind::MidiOut
            | InstrumentKind::Layer
            | InstrumentKind::Dashboard
            | InstrumentKind::Voltage
            | InstrumentKind::Vfx
            | InstrumentKind::Videoplayer
            | InstrumentKind::Fruitydance
            | InstrumentKind::Wasp
    )
}

pub fn channel_has_portamento(c: &ChannelDef) -> bool {
    channel_has_mono(c)
}

pub fn channel_mono(c: &ChannelDef) -> bool {
    if c.instrument == InstrumentKind::Synth {
        c.synth.mono
    } else {
        channel_has_mono(c) && c.misc.mono
    }
}

pub fn set_channel_mono(c: &mut ChannelDef, on: bool) {
    c.misc.mono = on;
    c.synth.mono = on;
}

pub fn channel_portamento(c: &ChannelDef) -> bool {
    match c.instrument {
        InstrumentKind::Synth => c.synth.porta,
        InstrumentKind::Sampler => c.sampler.porta,
        _ => channel_has_portamento(c) && c.misc.porta,
    }
}

pub fn channel_portamento_beats(c: &ChannelDef) -> f32 {
    match c.instrument {
        InstrumentKind::Synth => c.synth.porta_beats,
        InstrumentKind::Sampler => c.sampler.porta_beats,
        _ => c.misc.porta_beats,
    }
}

pub fn set_channel_portamento(c: &mut ChannelDef, on: bool, beats: f32) {
    let beats = beats.clamp(0.0, 4.0);
    c.misc.porta = on;
    c.synth.porta = on;
    c.sampler.porta = on;
    c.misc.porta_beats = beats;
    c.synth.porta_beats = beats;
    c.sampler.porta_beats = beats;
}

pub fn channel_cuts_itself(c: &ChannelDef) -> bool {
    (c.cut_group != 0 && c.cut_group == c.cut_by && !c.cut_others_only) || c.sampler.cut
}

pub fn set_channel_cuts_itself(c: &mut ChannelDef, channel: i32, on: bool) {
    c.cut_group = if on { 1000 + channel } else { 0 };
    c.cut_by = c.cut_group;
    c.cut_others_only = false;
    c.cut_at_note_end = false;
    c.sampler.cut = on;
}

pub fn cut_group_text(group: i32, channel: i32) -> String {
    if group <= 0 {
        "--".to_string()
    } else if group == 1000 + channel {
        "self".to_string()
    } else {
        group.to_string()
    }
}

pub fn step_position_text(tick: i64, meter: Meter) -> String {
    let tick = tick.max(0);
    let bar_ticks = meter.bar();
    let bar = tick / bar_ticks + 1;
    let in_bar = tick % bar_ticks;
    let step = in_bar / TICKS_PER_STEP + 1;
    let fl_tick = (in_bar % TICKS_PER_STEP) * 24 / TICKS_PER_STEP;
    format!("{bar}:{step:02}:{fl_tick:02}")
}

pub fn replace_generator(song: &mut Song, index: i32, mut generator: ChannelDef) -> bool {
    if index < 0 || index as usize >= song.channels.size() {
        return false;
    }
    let c = &song.channels[index as usize];
    generator.mixer_track = c.mixer_track;
    generator.volume = c.volume;
    generator.pan = c.pan;
    generator.muted = c.muted;
    generator.group = c.group;
    generator.swing_mix = c.swing_mix;
    if c.colour != 0 {
        generator.colour = c.colour;
    }
    song.channels.edit()[index as usize] = generator;
    true
}

// ---- Channel Rack Cut / Copy / Paste -----------------------------------------------

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChannelStepsClipboard {
    pub slots: Vec<ChannelStepsSlot>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChannelStepsSlot {
    pub copied: bool,
    pub notes: Vec<Note>,
    pub loops: bool,
    pub loop_setting: i32,
}

impl ChannelStepsClipboard {
    pub fn empty(&self) -> bool {
        self.slots.is_empty()
    }
}

pub fn copy_channel_steps(pattern: &Pattern, selected: &[i32], channel_count: i32) -> ChannelStepsClipboard {
    let mut clip = ChannelStepsClipboard::default();
    let mut first = channel_count;
    for &c in selected {
        if c >= 0 && c < channel_count {
            first = first.min(c);
        }
    }
    if first >= channel_count {
        return clip;
    }
    clip.slots = vec![ChannelStepsSlot::default(); (channel_count - first) as usize];
    for &c in selected {
        if c >= first && c < channel_count {
            clip.slots[(c - first) as usize].copied = true;
        }
    }
    for n in pattern.notes.iter() {
        if n.channel >= first && n.channel < channel_count && clip.slots[(n.channel - first) as usize].copied {
            let mut copy = n.clone();
            copy.channel = 0;
            clip.slots[(n.channel - first) as usize].notes.push(copy);
        }
    }
    for l in &pattern.channel_loops {
        if l.channel >= first && l.channel < channel_count && clip.slots[(l.channel - first) as usize].copied {
            let slot = &mut clip.slots[(l.channel - first) as usize];
            slot.loops = true;
            slot.loop_setting = l.setting;
        }
    }
    clip
}

pub fn clear_channel_steps(pattern: &mut Pattern, selected: &[i32]) -> bool {
    let before = pattern.notes.size();
    pattern.notes.edit().retain(|n| !selected.contains(&n.channel));
    pattern.notes.size() != before
}

pub fn paste_channel_steps(
    pattern: &mut Pattern,
    clipboard: &ChannelStepsClipboard,
    selected: &[i32],
    channel_count: i32,
) -> bool {
    let mut first = channel_count;
    for &c in selected {
        if c >= 0 && c < channel_count {
            first = first.min(c);
        }
    }
    if clipboard.empty() || first >= channel_count {
        return false;
    }
    let mut targets = Vec::new();
    for k in 0..clipboard.slots.len() as i32 {
        if first + k < channel_count && clipboard.slots[k as usize].copied {
            targets.push(first + k);
        }
    }
    clear_channel_steps(pattern, &targets);
    for channel in targets {
        let slot = &clipboard.slots[(channel - first) as usize];
        for n in &slot.notes {
            let mut n = n.clone();
            n.channel = channel;
            pattern.notes.push(n);
        }
        pattern.channel_loops.retain(|l| l.channel != channel);
        if slot.loops {
            pattern.channel_loops.push(super::pattern::ChannelLoop { channel, setting: slot.loop_setting });
        }
    }
    pattern.sort_notes();
    true
}

pub fn step_creates_pattern(song: &Song, delta: i32) -> bool {
    if delta <= 0 || song.patterns.is_empty() {
        return false;
    }
    let mut after = 0;
    let mut last_listed = -1;
    for i in 0..song.patterns.len() as i32 {
        if listed_in_selector(song, i) {
            last_listed = i;
            if i > song.current_pattern {
                after += 1;
            }
        }
    }
    after < delta && (last_listed < 0 || !is_pattern_empty(&song.patterns[last_listed as usize]))
}

pub fn step_pattern_creating(song: &mut Song, delta: i32) -> i32 {
    if song.patterns.is_empty() {
        return 0;
    }
    if step_creates_pattern(song, delta) {
        let name = new_pattern_name(song);
        song.patterns.push(Pattern { name, ..Default::default() });
        return song.patterns.len() as i32 - 1;
    }
    step_pattern(song, delta)
}

pub fn audio_clips_among(song: &Song, channels: &[i32]) -> i32 {
    channels
        .iter()
        .filter(|&&c| c >= 0 && (c as usize) < song.channels.size() && song.channels[c as usize].instrument == InstrumentKind::AudioClip)
        .count() as i32
}

pub fn set_declick_of_audio_clips(song: &mut Song, channels: &[i32], mode: i32) -> i32 {
    let mut count = 0;
    for &c in channels {
        if c >= 0 && (c as usize) < song.channels.size() && song.channels[c as usize].instrument == InstrumentKind::AudioClip {
            song.channels.edit()[c as usize].sampler.declick_mode = mode.clamp(0, 5);
            count += 1;
        }
    }
    count
}

pub fn set_stretch_of_audio_clips(song: &mut Song, channels: &[i32], keep_pitch: bool, method: StretchMethod) -> i32 {
    let mut count = 0;
    for &c in channels {
        if c >= 0 && (c as usize) < song.channels.size() && song.channels[c as usize].instrument == InstrumentKind::AudioClip {
            let s = &mut song.channels.edit()[c as usize].sampler;
            s.keep_pitch = keep_pitch;
            if keep_pitch {
                s.stretch_method = method;
            }
            s.move_baked_pitch_to_knob();
            count += 1;
        }
    }
    count
}

pub fn prepare_for_midi_export(song: &mut Song) {
    const DRUMS: i32 = 9;
    let mut next = 0;
    for c in song.channels.edit() {
        let mut settings = midicontrols::MidiOutSettings::new();
        if c.plugin.name == "FPC" || c.instrument == InstrumentKind::Fpc {
            settings.channel = DRUMS;
        } else {
            settings.channel = next;
            next = (next + 1) & 15;
            if next == DRUMS {
                next += 1;
            }
        }
        c.instrument = InstrumentKind::MidiOut;
        c.plugin = Default::default();
        let state = midicontrols::write_midi_out(c.plugin_state.as_slice(), &settings);
        c.plugin_state = crate::cowvector::CowVector::from_vec(state);
    }
}

// ---- pattern selector drag / wheel ------------------------------------------------

pub mod patterndrag {
    pub const THRESHOLD: i32 = 3;
    pub const PIXELS_PER_PATTERN: f32 = 10.0;

    pub fn steps(drag_y: f32) -> i32 {
        (-drag_y / PIXELS_PER_PATTERN) as i32
    }

    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct Wheel {
        pub pending: f32,
    }

    impl Wheel {
        pub const NOTCH: f32 = 0.1;

        pub fn take(&mut self, delta: f32) -> i32 {
            if delta >= Self::NOTCH || delta <= -Self::NOTCH {
                self.pending = 0.0;
                return if delta > 0.0 { 1 } else { -1 };
            }
            if (delta > 0.0) != (self.pending > 0.0) && self.pending != 0.0 {
                self.pending = 0.0;
            }
            self.pending += delta;
            if self.pending >= Self::NOTCH || self.pending <= -Self::NOTCH {
                let n = if self.pending > 0.0 { 1 } else { -1 };
                self.pending = 0.0;
                return n;
            }
            0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::channel::ChannelDef;
    use crate::song::pattern::Pattern;

    fn note(channel: i32, start: i64, key: i32) -> Note {
        Note { channel, start, key, ..Default::default() }
    }

    #[test]
    fn palette_is_stable_and_never_the_same_colour() {
        assert_eq!(lynx_palette().len(), 12);
        let c = random_palette_colour(0, 7);
        assert_ne!(random_palette_colour(c, 7), c);
        assert_eq!(random_palette_colour(c, 7), random_palette_colour(c, 7));
    }

    #[test]
    fn pattern_steps_and_previews() {
        let mut s = Song::default();
        let mut p = Pattern::default();
        assert_eq!(pattern_steps(&s, &p), 16);
        s.beats_per_bar = 3;
        assert_eq!(pattern_steps(&s, &p), 12);
        p.notes.push(note(0, 0, 60));
        assert!(!shows_note_preview(&p, 0));
        p.notes.push(note(0, 1, 60));
        assert!(shows_note_preview(&p, 0));
        assert!(shows_note_preview_in_view(&p, 1, true));
        assert!(!shows_note_preview_in_view(&p, 1, false));
        p.notes.push(note(0, 0, 64));
        assert_eq!(channel_key_range(&p, 0), (60, 64));
        assert_eq!(channel_key_range(&p, 3), (60, 60));
    }

    #[test]
    fn euclidean_and_step_rhythms() {
        assert_eq!(euclidean_rhythm(3, 8, 0), vec![true, false, false, true, false, false, true, false]);
        let r0 = euclidean_rhythm(3, 8, 0);
        let r1 = euclidean_rhythm(3, 8, 1);
        assert_eq!(r1[0], r0[7]); // (rotated right by one)
        let mut p = Pattern::default();
        fill_every_steps(&mut p, 0, 4, 16, 0);
        assert_eq!(p.notes.size(), 4);
        let mut p = Pattern::default();
        set_step_rhythm(&mut p, 0, &[true, false], 4);
        assert_eq!(p.notes.size(), 2);
        rotate_steps(&mut p, 0, 1, 16);
        assert_eq!(p.notes[0].start, TICKS_PER_STEP);
    }

    #[test]
    fn lengths_follow_steps_and_notes() {
        let bar = 16 * TICKS_PER_STEP;
        assert_eq!(length_with_step(bar, 20, TICKS_PER_STEP, bar), 2 * bar);
        assert_eq!(length_with_step(bar, 2, TICKS_PER_STEP, bar), bar);
        assert_eq!(length_with_step(0, 20, TICKS_PER_STEP, bar), 0);
        let mut p = Pattern { length_ticks: bar, ..Default::default() };
        p.notes.push(Note { start: bar, length: 1, ..Default::default() });
        assert_eq!(notes_end(&p), bar + 1);
        assert!(grow_set_length_to_notes(&mut p, 0, bar));
        assert_eq!(p.length_ticks, 2 * bar);
        assert!(!grow_set_length_to_notes(&mut p, 0, bar)); // already long enough
    }

    #[test]
    fn pattern_insert_clone_move_and_delete() {
        let mut s = Song::default();
        s.patterns.push(Pattern { name: "a".into(), notes: crate::cowvector::CowVector::from_vec(vec![note(0, 0, 60)]), ..Default::default() });
        s.patterns.push(Pattern { name: "b".into(), ..Default::default() });
        s.playlist.push(Clip { kind: ClipKind::Pattern, pattern: 1, ..Default::default() });
        let i = insert_pattern(&mut s, 0, "new");
        assert_eq!(i, 0);
        assert_eq!(s.playlist[0].pattern, 2);
        assert_eq!(s.current_pattern, 0);
        let clone = clone_pattern(&mut s, 2, true);
        assert_eq!(clone, 3);
        assert_eq!(s.patterns[3].name, "b #2");
        assert!(move_pattern(&mut s, 3, -1));
        assert_eq!(s.patterns[2].name, "b #2");
        let n = delete_patterns(&mut s, vec![2, 2]);
        assert_eq!(n, 1);
    }

    #[test]
    fn pattern_split_by_channel() {
        let mut s = Song::default();
        s.channels.push(ChannelDef { name: "kick".into(), ..Default::default() });
        s.channels.push(ChannelDef { name: "hat".into(), ..Default::default() });
        s.patterns.push(Pattern {
            name: "beat".into(),
            notes: crate::cowvector::CowVector::from_vec(vec![note(1, 0, 60), note(0, 0, 36), note(0, 4, 36)]),
            ..Default::default()
        });
        assert_eq!(split_pattern_by_channel(&mut s, 0, false), 1);
        assert_eq!(s.patterns[0].name, "kick");
        assert_eq!(s.patterns[0].notes.size(), 2);
        assert_eq!(s.patterns[1].name, "hat");
        assert_eq!(s.patterns[1].notes.size(), 1);
    }

    #[test]
    fn transpose_and_hygiene() {
        let mut s = Song::default();
        s.patterns.push(Pattern { notes: crate::cowvector::CowVector::from_vec(vec![note(0, 0, 126), note(1, 0, 10)]), ..Default::default() });
        assert_eq!(transpose_patterns(&mut s, &[0], &[], 4), 2); // (the 126 stops at 127)
        assert_eq!(s.patterns[0].notes[0].key, 127);
        assert_eq!(s.patterns[0].notes[1].key, 14);
        assert_eq!(unused_patterns(&s), vec![0]);
        let mut dup = s.patterns[0].clone();
        dup.name = "other".into();
        s.patterns.push(dup);
        assert_eq!(identical_patterns(&s), vec![vec![0, 1]]);
        assert_eq!(merge_identical_patterns(&mut s), 1);
        assert_eq!(s.patterns.len(), 1);
    }

    #[test]
    fn channel_selection() {
        let mut sel = ChannelSelection::default();
        sel.select_only(3);
        assert_eq!((sel.rows.clone(), sel.anchor), (vec![3], 3));
        sel.toggle(1);
        assert_eq!(sel.rows, vec![1, 3]);
        sel.toggle(1);
        assert_eq!(sel.rows, vec![3]); // (one always stays selected)
        sel.extend_to(5);
        assert_eq!(sel.rows, vec![1, 2, 3, 4, 5]); // (from the anchor the last toggle set)
        sel.select_all(2);
        assert_eq!(sel.rows, vec![0, 1]);
        sel.anchor = 9;
        sel.clamp(4);
        assert_eq!(sel.anchor, 3); // (clamped)
    }

    #[test]
    fn permute_and_move_channels_follow_references() {
        let mut s = Song::default();
        s.channels.push(ChannelDef { name: "a".into(), ..Default::default() });
        s.channels.push(ChannelDef { name: "b".into(), ..Default::default() });
        s.patterns.push(Pattern { notes: crate::cowvector::CowVector::from_vec(vec![note(0, 0, 60), note(1, 0, 61)]), ..Default::default() });
        permute_channels(&mut s, &[1, 0]);
        assert_eq!(s.channels[0].name, "b");
        assert_eq!(s.patterns[0].notes[0].channel, 1);
        let mut selection = vec![1];
        assert!(move_channels(&mut s, &mut selection, -1));
        assert_eq!(selection, vec![0]);
        assert_eq!(s.channels[0].name, "a");
    }

    #[test]
    fn inserts_and_channel_clipboard() {
        let mut s = Song::default();
        s.mixer = crate::cowvector::CowVector::from_vec(Song::default_mixer(2));
        s.channels.push(ChannelDef { name: "x".into(), ..Default::default() });
        s.channels.push(ChannelDef { name: "x".into(), ..Default::default() });
        let added = add_channel_routed(&mut s, ChannelDef { name: "x".into(), ..Default::default() }, 1);
        assert_eq!(added, 2);
        assert_eq!(s.channels[2].name, "x #2");
        assert_eq!(s.mixer[1].name, "x #2"); // (the channel's made-unique name)
        assert!(is_insert_free(&s, 2));
        let inserts = send_channels_to_free_inserts(&mut s, &[0, 1]);
        assert_eq!(inserts[0], 2);
        assert_eq!(inserts[1], 3);

        let mut p = Pattern::default();
        p.notes.push(note(0, 0, 60));
        p.notes.push(note(1, 4, 62));
        p.channel_loops.push(crate::song::pattern::ChannelLoop { channel: 1, setting: 2 });
        let clip = copy_channel_steps(&p, &[0, 1], 4);
        assert_eq!(clip.slots.len(), 4);
        assert!(clip.slots[1].loops);
        assert!(clear_channel_steps(&mut p, &[0]));
        assert_eq!(p.notes.size(), 1);
        assert!(paste_channel_steps(&mut p, &clip, &[0], 4));
        assert_eq!(p.notes.size(), 2);
    }

    #[test]
    fn misc_tab_and_midi_export() {
        let mut c = ChannelDef::default();
        assert!(channel_has_mono(&c));
        set_channel_mono(&mut c, true);
        assert!(channel_mono(&c));
        set_channel_portamento(&mut c, true, 9.0);
        assert_eq!(channel_portamento_beats(&c), 4.0);
        assert_eq!(cut_group_text(1003, 3), "self");
        assert_eq!(cut_group_text(0, 3), "--");
        set_channel_cuts_itself(&mut c, 3, true);
        assert!(channel_cuts_itself(&c));
        assert_eq!(cut_group_text(c.cut_group, 3), "self");

        let mut s = Song::default();
        s.channels.push(ChannelDef { name: "kick".into(), ..Default::default() });
        s.channels.push(ChannelDef { name: "snare".into(), instrument: InstrumentKind::Fpc, ..Default::default() });
        prepare_for_midi_export(&mut s);
        assert!(s.channels.iter().all(|c| c.instrument == InstrumentKind::MidiOut));
        assert_eq!(midicontrols::parse_midi_out(s.channels[0].plugin_state.as_slice()).channel, 0);
        assert_eq!(midicontrols::parse_midi_out(s.channels[1].plugin_state.as_slice()).channel, 9);
        assert_eq!(s.channels[0].name, "kick");
    }

    #[test]
    fn step_position_and_selector() {
        let m = Meter::new(4, 4);
        assert_eq!(step_position_text(0, m), "1:01:00");
        assert_eq!(step_position_text(TICKS_PER_STEP, m), "1:02:00");
        let mut s = Song::default();
        s.patterns.push(Pattern { name: "a".into(), ..Default::default() });
        s.patterns.push(Pattern { name: "b".into(), ..Default::default() });
        assert_eq!(step_pattern(&s, 1), 1);
        assert_eq!(step_pattern(&s, 5), 1); // (clamped to the last)
        s.patterns[1].notes.push(note(0, 0, 60));
        s.current_pattern = 1;
        assert!(step_creates_pattern(&s, 1));
        assert_eq!(step_pattern_creating(&mut s, 1), 2);
        assert_eq!(s.patterns[2].name, "Pattern 1");
    }
}

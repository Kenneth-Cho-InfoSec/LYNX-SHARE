//! Slice of `src/core/NoteTools.cpp`: the note-tool operations the Piano Roll's menus run on a selection. Chord
//! grouping, strum, arpeggiate, flip, repeat, the selection helpers and the note / chance groups. They edit
//! `lynx-core`'s real `Pattern` / `Note`.

use lynx_core::song::meter::TICKS_PER_STEP;
use lynx_core::song::note::Note;
use lynx_core::song::noterepeat;
use lynx_core::song::pattern::Pattern;
use std::collections::{BTreeMap, HashMap, HashSet};

// --- per-note levels (the Piano Roll lane and the Channel Rack graph lanes) ---------------------

/// A per-note value, normalised to 0..1 (`core/NoteTools.h` `Level`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Velocity,
    /// -1..1 stored, 0..1 shown
    Pan,
    Release,
    /// -120..120 cents stored, 0..1 shown
    FinePitch,
    ModX,
    ModY,
    /// key 0..127
    NotePitch,
    /// the start's offset in its step
    Shift,
    /// the repeat rate index
    Repeat,
}

/// The Piano roll's lanes (velocity .. Mod Y).
pub const LEVEL_COUNT: i32 = 6;

/// The Channel Rack graph editor's lane count (FL's nine tabs).
pub const STEP_LEVEL_COUNT: i32 = 9;
pub const GRAPH_LANE_COUNT: i32 = STEP_LEVEL_COUNT;
pub const GRAPH_NOTE: i32 = Level::NotePitch as i32;
pub const GRAPH_SHIFT: i32 = Level::Shift as i32;
pub const GRAPH_REPEAT: i32 = Level::Repeat as i32;

/// FL's tab order: Note pitch, Velocity, Release, Fine pitch, Panning, Mod X, Mod Y, Shift, Repeat.
pub const GRAPH_TAB_ORDER: [i32; 9] = [
    GRAPH_NOTE,
    Level::Velocity as i32,
    Level::Release as i32,
    Level::FinePitch as i32,
    Level::Pan as i32,
    Level::ModX as i32,
    Level::ModY as i32,
    GRAPH_SHIFT,
    GRAPH_REPEAT,
];

pub fn level_name(level: Level) -> &'static str {
    match level {
        Level::Velocity => "Velocity",
        Level::Pan => "Pan",
        Level::Release => "Release",
        Level::FinePitch => "Fine pitch",
        Level::ModX => "Mod X",
        Level::ModY => "Mod Y",
        Level::NotePitch => "Note pitch",
        Level::Shift => "Shift",
        Level::Repeat => "Repeat",
    }
}

/// The graph editor's tab `tab` (0..8) as a level.
pub fn step_level(tab: i32) -> Level {
    const ORDER: [Level; 9] = [
        Level::NotePitch,
        Level::Velocity,
        Level::Release,
        Level::FinePitch,
        Level::Pan,
        Level::ModX,
        Level::ModY,
        Level::Shift,
        Level::Repeat,
    ];
    ORDER[tab.clamp(0, STEP_LEVEL_COUNT - 1) as usize]
}

/// FL's tab name: `size` 2 = full, 1 = medium, 0 = short.
pub fn step_level_name(tab: i32, size: i32) -> &'static str {
    const FULL: [&str; 9] = ["Note pitch", "Velocity", "Release velocity", "Fine pitch", "Panning", "Mod X", "Mod Y", "Shift", "Repeat"];
    const MEDIUM: [&str; 9] = ["Note pitch", "Velocity", "Release", "Fine pitch", "Pan", "Mod X", "Mod Y", "Shift", "Repeats"];
    const BRIEF: [&str; 9] = ["Note", "Vel", "Rel", "Fine", "Pan", "X", "Y", "Shift", "Rep"];
    let tab = tab.clamp(0, STEP_LEVEL_COUNT - 1) as usize;
    if size >= 2 {
        FULL[tab]
    } else if size == 1 {
        MEDIUM[tab]
    } else {
        BRIEF[tab]
    }
}

/// The full tab name of a graph lane id ("" when it is not one).
pub fn graph_lane_name(lane: i32) -> &'static str {
    for tab in 0..STEP_LEVEL_COUNT {
        if step_level(tab) as i32 == lane {
            return step_level_name(tab, 2);
        }
    }
    ""
}

/// A lane id is a `Level` value (not a tab index: the tab order differs).
fn level_of(lane: i32) -> Level {
    match lane.clamp(0, STEP_LEVEL_COUNT - 1) {
        0 => Level::Velocity,
        1 => Level::Pan,
        2 => Level::Release,
        3 => Level::FinePitch,
        4 => Level::ModX,
        5 => Level::ModY,
        6 => Level::NotePitch,
        7 => Level::Shift,
        _ => Level::Repeat,
    }
}

fn wrapped_in_step(start: i64, step: i64) -> i64 {
    ((start % step) + step) % step
}

/// The lane's normalised value (FL's Shift is the offset in the step; with `step_ticks` its own step size).
pub fn graph_value(n: &Note, lane: i32, step_ticks: i64) -> f32 {
    if lane == GRAPH_SHIFT && step_ticks != TICKS_PER_STEP && step_ticks > 0 {
        return (((wrapped_in_step(n.start, step_ticks) as f64) / (0.99 * step_ticks as f64)) as f32).clamp(0.0, 1.0);
    }
    level_value(n, level_of(lane))
}

/// Sets the lane from a normalised value; Shift moves the note inside its step.
pub fn set_graph_value(n: &mut Note, lane: i32, v: f32, step_ticks: i64) {
    if lane == GRAPH_SHIFT && step_ticks != TICKS_PER_STEP && step_ticks > 0 {
        let base = n.start - wrapped_in_step(n.start, step_ticks);
        n.start = base + (v.clamp(0.0, 1.0) as f64 * 0.99 * step_ticks as f64).round() as i64;
        return;
    }
    set_level_value(n, level_of(lane), v);
}

pub fn graph_default(lane: i32) -> f32 {
    level_default(level_of(lane))
}

pub fn graph_is_bipolar(lane: i32) -> bool {
    level_is_bipolar(level_of(lane))
}

/// FL's hint-bar text of the graph's own lanes: Note pitch "C5", Shift "0.25", Repeat "1/32 triplet"; "" otherwise.
pub fn level_text(level: Level, v: f32) -> String {
    let v = v.clamp(0.0, 1.0);
    match level {
        Level::NotePitch => {
            const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
            let key = (v * 127.0).round() as i32; // FL: C5 = key 60
            format!("{}{}", NAMES[(key % 12) as usize], key / 12)
        }
        Level::Shift => format!("{v:.2}"),
        Level::Repeat => noterepeat::rate_name((v * noterepeat::RATE_COUNT as f32).round() as i32).to_string(),
        _ => String::new(),
    }
}

pub fn level_value(n: &Note, level: Level) -> f32 {
    match level {
        Level::Velocity => n.velocity,
        Level::Pan => (n.pan + 1.0) * 0.5,
        Level::Release => n.release,
        Level::FinePitch => (n.fine_pitch + 120.0) / 240.0,
        Level::ModX => n.mod_x,
        Level::ModY => n.mod_y,
        Level::NotePitch => n.key.clamp(0, 127) as f32 / 127.0,
        // FL's manual: "100% shift equals 99% of the note position equal to one 16th note"
        Level::Shift => ((wrapped_in_step(n.start, TICKS_PER_STEP) as f64 / (0.99 * TICKS_PER_STEP as f64)) as f32).clamp(0.0, 1.0),
        Level::Repeat => n.repeat.clamp(0, noterepeat::RATE_COUNT) as f32 / noterepeat::RATE_COUNT as f32,
    }
}

pub fn set_level_value(n: &mut Note, level: Level, v: f32) {
    let v = v.clamp(0.0, 1.0);
    match level {
        Level::Velocity => n.velocity = v,
        Level::Pan => n.pan = v * 2.0 - 1.0,
        Level::Release => n.release = v,
        Level::FinePitch => n.fine_pitch = v * 240.0 - 120.0,
        Level::ModX => n.mod_x = v,
        Level::ModY => n.mod_y = v,
        Level::NotePitch => n.key = (v * 127.0).round() as i32,
        Level::Shift => {
            // the note stays in its step: FL's 100 % is the step's last tick
            let step = n.start - wrapped_in_step(n.start, TICKS_PER_STEP);
            n.start = step + ((v as f64 * 0.99 * TICKS_PER_STEP as f64).round() as i64).min(TICKS_PER_STEP - 1);
        }
        Level::Repeat => n.repeat = (v * noterepeat::RATE_COUNT as f32).round() as i32,
    }
}

pub fn level_default(level: Level) -> f32 {
    level_value(&Note::default(), level)
}

pub fn level_is_bipolar(level: Level) -> bool {
    matches!(level, Level::Pan | Level::FinePitch)
}

/// Each value becomes value * scale + offset (pan and fine pitch around their centre), the scale ramping from
/// `scale_start` at the first note to `scale_end` at the last: a fade in or out.
pub fn scale_levels(pattern: &mut Pattern, indices: &[i32], level: Level, scale_start: f32, scale_end: f32, offset: f32) {
    let targets = valid_sorted(pattern, indices.to_vec());
    if targets.is_empty() {
        return;
    }
    let mut first = i64::MAX;
    let mut last = i64::MIN;
    for &i in &targets {
        let n = &pattern.notes[i as usize];
        first = first.min(n.start);
        last = last.max(n.start);
    }
    let centre = if level_is_bipolar(level) { 0.5f32 } else { 0.0 };
    for &i in &targets {
        let n = &mut pattern.notes.edit()[i as usize];
        let t = if last > first { (n.start - first) as f32 / (last - first) as f32 } else { 0.0 };
        let scale = scale_start + (scale_end - scale_start) * t;
        let v = centre + (level_value(n, level) - centre) * scale + offset;
        set_level_value(n, level, v);
    }
}

/// FL's "level scaling" law on a normalised value x: Center, Multiply, Offset and Tension.
pub fn fl_level_scale(x: f64, center: f64, multiply: f64, offset: f64, tension: f64) -> f64 {
    let center = center.clamp(0.0, 1.0);
    let reach = center.max(1.0 - center);
    let delta = (x - center) as f32; // FL takes the side from the single-precision difference
    let side = if delta > 0.0 { 1.0 } else if delta < 0.0 { -1.0 } else { 0.0 };
    let mut f = (x - center).abs() / reach;
    // the bend: single-precision parameters, as FL keeps them
    let amount = tension.clamp(-1.0, 1.0).abs();
    let p = (1001.0f64.ln() * amount).exp() - 1.0;
    let p = p as f32;
    if p != 0.0 {
        let inverse = (1.0 / p as f64) as f32 as f64;
        let log = ((p as f64) + 1.0).ln() as f32 as f64;
        f = if tension > 0.0 {
            1.0 - (((1.0 - f) * log).exp() - 1.0) * inverse
        } else {
            ((f * log).exp() - 1.0) * inverse
        };
    }
    (side * f * (multiply * reach) + (offset + center)).clamp(0.0, 1.0)
}

/// The same tool with FL's Center and Tension; the multiplier still ramps through time.
pub fn scale_levels_fl(
    pattern: &mut Pattern,
    indices: &[i32],
    level: Level,
    scale_start: f32,
    scale_end: f32,
    offset: f32,
    center: f32,
    tension: f32,
) {
    let targets = valid_sorted(pattern, indices.to_vec());
    if targets.is_empty() {
        return;
    }
    let mut first = i64::MAX;
    let mut last = i64::MIN;
    for &i in &targets {
        let n = &pattern.notes[i as usize];
        first = first.min(n.start);
        last = last.max(n.start);
    }
    for &i in &targets {
        let n = &mut pattern.notes.edit()[i as usize];
        let t = if last > first { (n.start - first) as f32 / (last - first) as f32 } else { 0.0 };
        let scale = scale_start + (scale_end - scale_start) * t;
        let v = fl_level_scale(level_value(n, level) as f64, center as f64, scale as f64, offset as f64, tension as f64) as f32;
        set_level_value(n, level, v);
    }
}

/// Euclidean rhythm: true at a step that hits (`pulses` hits spread over `steps`, rotated by `rotation`).
pub fn euclidean_hit(steps: i32, pulses: i32, rotation: i32, step: i32) -> bool {
    if steps <= 0 || pulses <= 0 {
        return false;
    }
    let pulses = pulses.min(steps);
    let s = (((step + rotation) % steps) + steps) % steps;
    // Bresenham form of the Euclidean (Bjorklund) rhythm: a hit where the running multiple wraps
    (s * pulses) % steps < pulses
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EuclideanOptions {
    pub steps: i32,
    pub pulses: i32,
    pub rotation: i32,
    pub step_ticks: i64,
    pub start: i64,
    pub length: i64,
    pub channel: i32,
    pub key: i32,
    pub velocity: f32,
    /// note length as a fraction of a step
    pub gate: f32,
    /// extra velocity on the first hit of each cycle
    pub accent: f32,
}

impl Default for EuclideanOptions {
    fn default() -> Self {
        Self {
            steps: 16,
            pulses: 5,
            rotation: 0,
            step_ticks: TICKS_PER_STEP,
            start: 0,
            length: 4 * 4 * TICKS_PER_STEP,
            channel: 0,
            key: 60,
            velocity: 0.78,
            gate: 1.0,
            accent: 0.0,
        }
    }
}

/// Removes `replace` (note indices) and writes the rhythm; returns the new notes' indices.
pub fn euclidean(pattern: &mut Pattern, replace: &[i32], o: &EuclideanOptions) -> Vec<i32> {
    let doomed = valid_sorted(pattern, replace.to_vec());
    for &i in doomed.iter().rev() {
        pattern.notes.edit().remove(i as usize);
    }
    let step_ticks = o.step_ticks.max(1);
    let count = (o.length.max(0) / step_ticks) as i32;
    let mut added = Vec::new();
    let mut first = true;
    for step in 0..count {
        if step % o.steps.max(1) == 0 {
            first = true;
        }
        if !euclidean_hit(o.steps, o.pulses, o.rotation, step) {
            continue;
        }
        let mut n = Note::default();
        n.start = o.start + step as i64 * step_ticks;
        n.length = ((step_ticks as f64 * o.gate.clamp(0.05, 1.0) as f64).round() as i64).max(1);
        n.channel = o.channel;
        n.key = o.key.clamp(0, 127);
        n.velocity = (o.velocity + if first { o.accent } else { 0.0 }).clamp(0.0, 1.0);
        first = false;
        added.push(n);
    }
    let base = pattern.notes.size() as i32;
    pattern.notes.edit().extend(added.iter().cloned());
    (0..added.len() as i32).map(|k| base + k).collect()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HumanizeOptions {
    pub timing: i64,
    pub velocity: f32,
    pub length: f32,
    pub softer_offbeats: bool,
    pub seed: u32,
}

impl Default for HumanizeOptions {
    fn default() -> Self {
        Self { timing: 6, velocity: 0.08, length: 0.05, softer_offbeats: true, seed: 1 }
    }
}

/// The small deterministic generator (the same seed gives the same result on every compiler). NoteTools.cpp's
/// xorshift, kept apart from the generator `select_random` uses.
struct HumanizeRandom {
    state: u32,
}

impl HumanizeRandom {
    fn new(seed: u32) -> Self {
        Self { state: seed.wrapping_mul(2654435761).wrapping_add(0x6d2b79f5) }
    }

    /// 0..1
    fn next(&mut self) -> f32 {
        self.state ^= self.state << 13;
        self.state ^= self.state >> 17;
        self.state ^= self.state << 5;
        (self.state >> 8) as f32 / (1u32 << 24) as f32
    }

    fn bipolar(&mut self, both: bool) -> f32 {
        if both {
            self.next() * 2.0 - 1.0
        } else {
            -self.next()
        }
    }
}

/// Nudges the selected notes: start (a chord moves together), velocity and length; the same seed repeats it.
pub fn humanize(pattern: &mut Pattern, indices: &[i32], o: &HumanizeOptions) {
    let mut random = HumanizeRandom::new(o.seed);
    let mut chord_shift: BTreeMap<i64, i64> = BTreeMap::new(); // notes starting together move together
    for i in valid_sorted(pattern, indices.to_vec()) {
        // a softer, triangular spread (two draws) instead of a flat one: most notes move a little
        let rt = (random.bipolar(true) + random.bipolar(true)) * 0.5;
        let rv = (random.bipolar(true) + random.bipolar(true)) * 0.5;
        let rl = random.bipolar(true);
        let n = &mut pattern.notes.edit()[i as usize];
        if o.timing > 0 {
            let shift = match chord_shift.get(&n.start) {
                Some(&s) => s,
                None => {
                    let s = (o.timing as f64 * rt as f64).round() as i64;
                    chord_shift.insert(n.start, s);
                    s
                }
            };
            n.start = (n.start + shift).max(0);
        }
        let mut v = n.velocity + o.velocity * rv;
        if o.softer_offbeats && n.start % lynx_core::song::meter::PPQ != 0 {
            v -= o.velocity * 0.5;
        }
        n.velocity = v.clamp(0.0, 1.0);
        if o.length > 0.0 {
            n.length = ((n.length as f64 * (1.0 + o.length as f64 * rl as f64)).round() as i64).max(1);
        }
    }
}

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

    // Details190lxTests.inc `details190lx_graph_note_and_shift_lanes` + NoteTools.cpp's level laws
    #[test]
    fn graph_note_and_shift_lanes() {
        let mut n = Note { start: 3 * TICKS_PER_STEP, key: 60, ..Default::default() };
        assert!((graph_value(&n, GRAPH_NOTE, TICKS_PER_STEP) - 60.0 / 127.0).abs() < 1e-5);
        set_graph_value(&mut n, GRAPH_NOTE, 1.0, TICKS_PER_STEP);
        assert_eq!(n.key, 127);
        assert_eq!(graph_value(&n, GRAPH_SHIFT, TICKS_PER_STEP), 0.0);
        set_graph_value(&mut n, GRAPH_SHIFT, 1.0, TICKS_PER_STEP);
        assert!(n.start > 3 * TICKS_PER_STEP && n.start < 4 * TICKS_PER_STEP);
        assert!((graph_value(&n, GRAPH_SHIFT, TICKS_PER_STEP) - 1.0).abs() < 0.01);
        set_graph_value(&mut n, GRAPH_SHIFT, 0.0, TICKS_PER_STEP);
        assert_eq!(n.start, 3 * TICKS_PER_STEP);
        set_graph_value(&mut n, Level::Velocity as i32, 0.25, TICKS_PER_STEP);
        assert!((n.velocity - 0.25).abs() < 1e-6);
        assert!((graph_value(&n, Level::Velocity as i32, TICKS_PER_STEP) - 0.25).abs() < 1e-6);
        assert!(graph_is_bipolar(Level::Pan as i32));
        assert!(!graph_is_bipolar(GRAPH_NOTE) && !graph_is_bipolar(GRAPH_SHIFT));
        assert_eq!(graph_default(GRAPH_SHIFT), 0.0);
        assert!((graph_default(GRAPH_NOTE) - 60.0 / 127.0).abs() < 1e-5);
        assert_eq!(GRAPH_TAB_ORDER[0], GRAPH_NOTE);
        assert_eq!(GRAPH_TAB_ORDER[GRAPH_LANE_COUNT as usize - 2], GRAPH_SHIFT);
        assert_eq!(GRAPH_TAB_ORDER[GRAPH_LANE_COUNT as usize - 1], GRAPH_REPEAT);
        // a Shift lane with its own step size measures and moves in that step
        let mut w = Note { start: 500, ..Default::default() };
        set_graph_value(&mut w, GRAPH_SHIFT, 0.5, 100);
        assert_eq!(w.start, 500 - 500 % 100 + (0.5f64 * 0.99 * 100.0).round() as i64);
        assert!((graph_value(&w, GRAPH_SHIFT, 100) - 0.5).abs() < 0.011);
    }

    #[test]
    fn level_names_order_and_text() {
        assert_eq!(step_level(0), Level::NotePitch);
        assert_eq!(step_level(8), Level::Repeat);
        assert_eq!(step_level(-1), Level::NotePitch, "clamped");
        assert_eq!(step_level(99), Level::Repeat, "clamped");
        assert_eq!(step_level_name(2, 2), "Release velocity");
        assert_eq!(step_level_name(2, 1), "Release");
        assert_eq!(step_level_name(2, 0), "Rel");
        assert_eq!(step_level_name(8, 1), "Repeats");
        assert_eq!(graph_lane_name(GRAPH_SHIFT), "Shift");
        assert_eq!(graph_lane_name(999), "");
        assert_eq!(level_name(Level::FinePitch), "Fine pitch");
        assert_eq!(level_text(Level::NotePitch, 60.0 / 127.0), "C5", "key 60 is C5");
        assert_eq!(level_text(Level::NotePitch, 1.0), "G10");
        assert_eq!(level_text(Level::Shift, 0.25), "0.25");
        assert_eq!(level_text(Level::Repeat, 0.0), "No repeat");
        assert_eq!(level_text(Level::Velocity, 0.5), "");
        // every level round-trips through its setter, and its default reads back
        for level in [Level::Velocity, Level::Pan, Level::Release, Level::FinePitch, Level::ModX, Level::ModY,
                      Level::NotePitch, Level::Shift, Level::Repeat] {
            let mut n = Note::default();
            let tolerance = if level == Level::Repeat { 0.04 } else { 0.011 }; // Repeat rounds to its 14 rates
            for v in [0.0f32, 0.1, 0.25, 0.5, 0.75, 0.9, 1.0] {
                set_level_value(&mut n, level, v);
                assert!((level_value(&n, level) - v).abs() < tolerance, "{level:?} {v}");
            }
            assert!((level_default(level) - level_value(&Note::default(), level)).abs() < 1e-6);
        }
        assert!(level_is_bipolar(Level::Pan) && level_is_bipolar(Level::FinePitch));
        assert!(!level_is_bipolar(Level::Velocity) && !level_is_bipolar(Level::Repeat));
    }

    // Rea143aTests.inc `rea143_euclidean_humanize_repeat_and_select_by_velocity`
    #[test]
    fn euclidean_rhythm_hits() {
        let e38: String = (0..8).map(|s| if euclidean_hit(8, 3, 0, s) { 'x' } else { '.' }).collect();
        assert_eq!(e38, "x..x..x.");
        let hits = (0..16).filter(|&s| euclidean_hit(16, 5, 0, s)).count();
        assert_eq!(hits, 5);
        assert!(!euclidean_hit(8, 0, 0, 0), "no pulses: silence");
        assert!(euclidean_hit(4, 9, 0, 3), "pulses > steps: every step");
        assert!(euclidean_hit(8, 3, 1, 2) && !euclidean_hit(8, 3, 1, 0), "rotation moves the pattern");
        assert!(!euclidean_hit(0, 3, 0, 0));

        // Rea143aTests.inc: the tool replaces the note and writes two cycles with an accent per cycle
        let mut p = patterned(vec![Note { channel: 2, key: 38, ..Default::default() }]);
        let o = EuclideanOptions {
            steps: 8,
            pulses: 3,
            step_ticks: TICKS_PER_STEP,
            length: 16 * TICKS_PER_STEP,
            channel: 2,
            key: 38,
            accent: 0.2,
            ..Default::default()
        };
        let made = euclidean(&mut p, &[0], &o);
        assert_eq!(made.len(), 6);
        assert_eq!(p.notes.size(), 6, "the replaced note is gone");
        assert_eq!(p.notes[0].start, 0);
        assert_eq!(p.notes[1].start, 3 * TICKS_PER_STEP);
        assert_eq!(p.notes[3].start, 8 * TICKS_PER_STEP);
        assert!(p.notes[0].velocity > p.notes[1].velocity && p.notes[3].velocity > p.notes[4].velocity, "accent per cycle");
        assert_eq!((p.notes[2].key, p.notes[2].channel, p.notes[2].length), (38, 2, TICKS_PER_STEP));
    }

    // Curves190bwTests.inc `curves190bw_level_scaling_follows_fls_law`
    #[test]
    fn fl_level_scaling_law() {
        let cases: [(f64, f64, f64, f64, f64, f64); 11] = [
            (0.25, 0.0, 1.0, 0.0, 0.0, 0.25),
            (0.5, 0.0, 1.0, 0.0, 0.5, 0.8490524701655657),
            (0.5, 0.0, 1.0, 0.0, -0.5, 0.15094752983443427),
            (0.25, 0.0, 1.0, 0.0, 1.0, 0.8230387047047818),
            (0.8, 0.5, 0.5, 0.0, 0.0, 0.65),
            (0.2, 0.5, 1.0, 0.1, 0.3, 0.1929459259302101),
            (0.9, 0.25, 2.0, -0.2, -0.7, 0.8314339767072285),
            (0.6, 1.0, 1.0, 0.0, 0.4, 0.28604890907218294),
            (0.3, 0.5, -1.0, 0.0, 0.0, 0.7),
            (0.5, 0.5, 2.0, 0.0, 0.9, 0.5),
            (0.1, 0.0, 2.0, 0.9, 0.0, 1.0),
        ];
        for (x, center, multiply, offset, tension, expected) in cases {
            assert!((fl_level_scale(x, center, multiply, offset, tension) - expected).abs() < 2e-6, "{x} {center} {multiply} {offset} {tension}");
        }
        // on the notes: velocity with tension, the multiplier ramping through time
        let mut p = patterned(vec![note(0, 10, 60, 0.5), note(96, 10, 60, 0.5), note(192, 10, 60, 0.5)]);
        scale_levels_fl(&mut p, &[0, 1, 2], Level::Velocity, 1.0, 0.0, 0.0, 0.0, 0.5);
        assert!((p.notes[0].velocity - 0.8490525).abs() < 1e-5);
        assert!((p.notes[1].velocity - 0.8490525 * 0.5).abs() < 1e-5);
        assert_eq!(p.notes[2].velocity, 0.0);
        // without tension and with the centre on the level's centre line the two forms agree
        let notes: Vec<Note> = (0..4).map(|i| Note { start: i * 48, pan: -0.6 + 0.4 * i as f32, ..Default::default() }).collect();
        let mut a = patterned(notes);
        let mut b = a.clone();
        scale_levels(&mut a, &[0, 1, 2, 3], Level::Pan, 0.5, 1.5, 0.05);
        scale_levels_fl(&mut b, &[0, 1, 2, 3], Level::Pan, 0.5, 1.5, 0.05, 0.5, 0.0);
        for i in 0..4 {
            assert!((a.notes[i].pan - b.notes[i].pan).abs() < 1e-5);
        }
    }

    // Rea143aTests.inc `rea143_euclidean_humanize_repeat_and_select_by_velocity`
    #[test]
    fn humanize_is_a_deterministic_chord_move() {
        use lynx_core::song::meter::PPQ;
        let chord = || patterned(vec![note(PPQ, 100, 60, 0.5), note(PPQ, 100, 64, 0.5), note(PPQ, 100, 67, 0.5)]);
        let mut h = chord();
        let mut h2 = chord();
        let o = HumanizeOptions { timing: 40, velocity: 0.3, ..Default::default() };
        humanize(&mut h, &[0, 1, 2], &o);
        humanize(&mut h2, &[0, 1, 2], &o);
        assert_eq!(h.notes[0].start, h.notes[1].start);
        assert_eq!(h.notes[1].start, h.notes[2].start, "a chord moves together");
        assert!((h.notes[0].start - PPQ).abs() <= 40);
        assert_eq!(h.notes[0].start, h2.notes[0].start, "the same seed gives the same result");
        assert_eq!(h.notes[2].velocity, h2.notes[2].velocity);
        assert!(h.notes.iter().all(|n| (0.0..=1.0).contains(&n.velocity)));
        // never before 0
        let mut low = patterned(vec![note(5, 100, 60, 0.5)]);
        humanize(&mut low, &[0], &HumanizeOptions { timing: 1000, ..Default::default() });
        assert!(low.notes[0].start >= 0);
        // an off-beat note is softer by half the velocity amount (the draws depend on the seed, not the start)
        let mut on = patterned(vec![note(0, 100, 60, 0.5)]);
        let mut off = patterned(vec![note(1, 100, 60, 0.5)]);
        let o = HumanizeOptions { timing: 0, velocity: 0.08, length: 0.0, ..Default::default() };
        humanize(&mut on, &[0], &o);
        humanize(&mut off, &[0], &o);
        assert!((on.notes[0].velocity - off.notes[0].velocity - 0.04).abs() < 1e-6);
        // the length amount stretches or shortens, but never to 0
        let mut len = patterned(vec![note(0, 100, 60, 0.5)]);
        humanize(&mut len, &[0], &HumanizeOptions { timing: 0, velocity: 0.0, length: 0.5, seed: 7, ..Default::default() });
        assert!(len.notes[0].length >= 1);
    }
}

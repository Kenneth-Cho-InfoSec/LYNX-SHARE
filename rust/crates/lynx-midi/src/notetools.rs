//! The Piano roll's scale helpers and note tools. Port of `core/NoteTools.{h,cpp}`: `inScale`,
//! `snapToScale`, `stepOnScale`, `snapNotesToScale`, `moveKeysOnScale`, `KeyRows` and `keyRowsOf`,
//! the per-note levels and graph lanes, `chordsOf`, strum, arpeggiate and flip. The UI drawing
//! stays in the editors.

use lynx_core::song::meter::{PPQ, TICKS_PER_STEP};
use lynx_core::song::note::{Note, NOTE_COLOUR_COUNT};
use lynx_core::song::noterepeat::{rate_name, RATE_COUNT};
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

    fn bipolar(&mut self, both: bool) -> f32 {
        if both { self.next() * 2.0 - 1.0 } else { -self.next() }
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

// --- per-note levels, normalised to 0..1 (NoteTools.cpp) --------------------------------------

/// A per-note level lane. The discriminants are the C++ enum values (graph lane ids).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum Level {
    Velocity = 0,
    Pan = 1,
    Release = 2,
    FinePitch = 3,
    ModX = 4,
    ModY = 5,
    NotePitch = 6,
    Shift = 7,
    Repeat = 8,
}

impl Level {
    pub const fn index(self) -> i32 {
        self as i32
    }
    /// The level of graph lane id `lane`, clamped to 0..=Repeat (as the C++ casts do).
    pub fn from_lane(lane: i32) -> Self {
        match lane.clamp(0, 8) {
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
}

pub const LEVEL_COUNT: i32 = 6; // the Piano roll's lanes (velocity .. Mod Y)
pub const STEP_LEVEL_COUNT: i32 = 9;
pub const GRAPH_LANE_COUNT: i32 = STEP_LEVEL_COUNT;
pub const GRAPH_NOTE: i32 = Level::NotePitch.index();
pub const GRAPH_SHIFT: i32 = Level::Shift.index();
pub const GRAPH_REPEAT: i32 = Level::Repeat.index();
/// The Channel Rack graph editor's lanes in FL's tab order (lane ids are [`Level`] values).
pub const GRAPH_TAB_ORDER: [i32; 9] = [GRAPH_NOTE, 0, 2, 3, 1, 4, 5, GRAPH_SHIFT, GRAPH_REPEAT];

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

/// The level of Channel Rack graph tab `tab` (clamped to the tabs).
pub fn step_level(tab: i32) -> Level {
    const ORDER: [Level; 9] = [
        Level::NotePitch, Level::Velocity, Level::Release, Level::FinePitch, Level::Pan,
        Level::ModX, Level::ModY, Level::Shift, Level::Repeat,
    ];
    ORDER[tab.clamp(0, STEP_LEVEL_COUNT - 1) as usize]
}

/// FL's tab names: `size` 2 = full ("Release velocity"), 1 = medium ("Release", "Repeats"),
/// 0 = short ("Rel", "Rep").
pub fn step_level_name(tab: i32, size: i32) -> &'static str {
    const FULL: [&str; 9] = ["Note pitch", "Velocity", "Release velocity", "Fine pitch", "Panning", "Mod X", "Mod Y", "Shift", "Repeat"];
    const MEDIUM: [&str; 9] = ["Note pitch", "Velocity", "Release", "Fine pitch", "Pan", "Mod X", "Mod Y", "Shift", "Repeats"];
    const BRIEF: [&str; 9] = ["Note", "Vel", "Rel", "Fine", "Pan", "X", "Y", "Shift", "Rep"];
    let tab = tab.clamp(0, STEP_LEVEL_COUNT - 1) as usize;
    if size >= 2 { FULL[tab] } else if size == 1 { MEDIUM[tab] } else { BRIEF[tab] }
}

/// FL's full tab name for a graph lane; "" when `lane` is no level.
pub fn graph_lane_name(lane: i32) -> &'static str {
    for tab in 0..GRAPH_LANE_COUNT {
        if step_level(tab).index() == lane {
            return step_level_name(tab, 2);
        }
    }
    ""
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
        Level::Shift => ((n.start.rem_euclid(TICKS_PER_STEP) as f64 / (0.99 * TICKS_PER_STEP as f64)) as f32).clamp(0.0, 1.0),
        Level::Repeat => n.repeat.clamp(0, RATE_COUNT) as f32 / RATE_COUNT as f32,
    }
}

pub fn set_level_value(n: &mut Note, level: Level, value: f32) {
    let v = value.clamp(0.0, 1.0);
    match level {
        Level::Velocity => n.velocity = v,
        Level::Pan => n.pan = v * 2.0 - 1.0,
        Level::Release => n.release = v,
        Level::FinePitch => n.fine_pitch = v * 240.0 - 120.0,
        Level::ModX => n.mod_x = v,
        Level::ModY => n.mod_y = v,
        Level::NotePitch => n.key = (v * 127.0).round() as i32,
        Level::Shift => {
            // the note stays in its step: FL's 100 % is the step's last tick (it never reaches the next step)
            let step = n.start - n.start.rem_euclid(TICKS_PER_STEP);
            n.start = step + ((v as f64 * 0.99 * TICKS_PER_STEP as f64).round() as i64).min(TICKS_PER_STEP - 1);
        }
        Level::Repeat => n.repeat = (v * RATE_COUNT as f32).round() as i32,
    }
}

/// The normalised value of a fresh note (the C++ reads it off a default `Note`).
pub fn level_default(level: Level) -> f32 {
    level_value(&Note::default(), level)
}

/// Drawn from the centre line (pan, fine pitch).
pub fn level_is_bipolar(level: Level) -> bool {
    matches!(level, Level::Pan | Level::FinePitch)
}

/// FL's hint-bar value of the graph editor's own lanes: Note pitch "C5", Shift "0.25" (of a step),
/// Repeat "1/32 triplet"; "" for the other lanes (the caller's percent).
pub fn level_text(level: Level, value: f32) -> String {
    let v = value.clamp(0.0, 1.0);
    match level {
        Level::NotePitch => {
            const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
            let key = (v * 127.0).round() as i32;
            format!("{}{}", NAMES[(key % 12) as usize], key / 12)
        }
        Level::Shift => format!("{v:.2}"),
        Level::Repeat => rate_name((v * RATE_COUNT as f32).round() as i32).to_string(),
        _ => String::new(),
    }
}

/// The note's normalised value on graph `lane` (= [`level_value`], except that the Shift lane
/// reads against `step_ticks` when it is not the standard step).
pub fn graph_value(n: &Note, lane: i32, step_ticks: i64) -> f32 {
    if lane == GRAPH_SHIFT && step_ticks != TICKS_PER_STEP && step_ticks > 0 {
        return ((n.start.rem_euclid(step_ticks) as f64 / (0.99 * step_ticks as f64)) as f32).clamp(0.0, 1.0);
    }
    level_value(n, Level::from_lane(lane))
}

pub fn set_graph_value(n: &mut Note, lane: i32, value: f32, step_ticks: i64) {
    if lane == GRAPH_SHIFT && step_ticks != TICKS_PER_STEP && step_ticks > 0 {
        let base = n.start - n.start.rem_euclid(step_ticks);
        n.start = base + (value.clamp(0.0, 1.0) as f64 * 0.99 * step_ticks as f64).round() as i64;
        return;
    }
    set_level_value(n, Level::from_lane(lane), value);
}

pub fn graph_default(lane: i32) -> f32 {
    level_default(Level::from_lane(lane))
}

pub fn graph_is_bipolar(lane: i32) -> bool {
    level_is_bipolar(Level::from_lane(lane))
}

// --- chords, strum, arpeggiate, flip (NoteTools.cpp) --------------------------------------------

/// Groups the notes into chords: same channel and same start. Each group is sorted by key (low
/// first); the groups are in start order (the C++ orders by the (start, channel) tuple).
pub fn chords_of(pattern: &Pattern, indices: &[i32]) -> Vec<Vec<i32>> {
    let mut groups: Vec<((i64, i32), Vec<i32>)> = Vec::new();
    for i in valid_sorted(pattern, indices) {
        let n = &pattern.notes[i];
        match groups.iter_mut().find(|(k, _)| *k == (n.start, n.channel)) {
            Some((_, g)) => g.push(i as i32),
            None => groups.push(((n.start, n.channel), vec![i as i32])),
        }
    }
    groups.sort_by_key(|(k, _)| *k);
    for (_, g) in &mut groups {
        g.sort_by(|&a, &b| pattern.notes[a as usize].key.cmp(&pattern.notes[b as usize].key));
    }
    groups.into_iter().map(|(_, g)| g).collect()
}

#[derive(Clone, Copy, Debug)]
pub struct StrumOptions {
    pub spread: i64,        // ticks from one chord note to the next
    pub curve: f32,         // -1..1: < 0 the strum speeds up, > 0 it slows down
    pub velocity_step: f32, // added to each successive note's velocity (-0.25..0.25)
    pub downward: bool,     // high note first
    pub alternate: bool,    // every other chord strums the other way
    pub keep_ends: bool,    // notes keep their end (they get shorter); otherwise they keep their length
}

impl Default for StrumOptions {
    fn default() -> Self {
        Self { spread: 40, curve: 0.0, velocity_step: 0.0, downward: false, alternate: false, keep_ends: true }
    }
}

pub fn strum(pattern: &mut Pattern, indices: &[i32], o: &StrumOptions) {
    let chords = chords_of(pattern, indices);
    let mut chord_number = 0i32;
    let exponent = 2.0f64.powf(o.curve.clamp(-1.0, 1.0) as f64 * 2.0);
    let notes = pattern.notes.edit();
    for chord in &chords {
        if chord.len() < 2 {
            continue;
        }
        let mut downward = o.downward;
        if o.alternate && chord_number % 2 == 1 {
            downward = !downward;
        }
        chord_number += 1;
        let count = chord.len() as i32;
        let total = o.spread as f64 * (count - 1) as f64;
        for k in 0..count {
            let idx = chord[if downward { count - 1 - k } else { k } as usize] as usize;
            let n = &mut notes[idx];
            let x = k as f64 / (count - 1) as f64;
            let offset = ((total * x.powf(exponent)).round() as i64).max(0);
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

#[derive(Clone, Copy, Debug)]
pub struct ArpeggiateOptions {
    pub step: i64, // time between arpeggio notes
    pub gate: f32, // fraction of the step each note sounds (0.05..1)
    pub direction: ArpDirection,
    pub octaves: i32, // 1..4
}

impl Default for ArpeggiateOptions {
    fn default() -> Self {
        Self { step: TICKS_PER_STEP, gate: 0.8, direction: ArpDirection::Up, octaves: 1 }
    }
}

/// Replaces each chord (and, with more than one octave, each single note) by a run of notes over
/// its length. Returns the indices of the new notes (appended at the pattern's end, not re-sorted).
pub fn arpeggiate(pattern: &mut Pattern, indices: &[i32], o: &ArpeggiateOptions) -> Vec<i32> {
    let step = o.step.max(1);
    let octaves = o.octaves.clamp(1, 4);
    let note_length = ((step as f64 * o.gate.clamp(0.05, 1.0) as f64).round() as i64).max(1);
    let mut doomed: Vec<i32> = Vec::new();
    let mut created: Vec<Note> = Vec::new();
    for chord in chords_of(pattern, indices) {
        if chord.len() < 2 && octaves == 1 {
            continue;
        }
        let mut base: Vec<Note> = Vec::new();
        let mut span = 0i64;
        for &i in &chord {
            let n = pattern.notes[i as usize].clone();
            span = span.max(n.length);
            base.push(n);
            doomed.push(i);
        }
        let mut run: Vec<Note> = Vec::new();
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
        let sequence: Vec<Note> = match o.direction {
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
        let mut t = 0i64;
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
    doomed.sort_unstable();
    let notes = pattern.notes.edit();
    for &i in doomed.iter().rev() {
        notes.remove(i as usize);
    }
    let mut added = Vec::with_capacity(created.len());
    for n in created {
        added.push(notes.len() as i32);
        notes.push(n);
    }
    added
}

/// Horizontal: mirrors the notes in time inside their span. Vertical: mirrors the keys around the
/// middle of their range. With `preserve_starts` the horizontal flip mirrors the start times
/// between the first and the last start instead of each note's whole extent (FL's "Preserve start
/// times"), so the set of start times stays on the same grid whatever the note lengths are.
pub fn flip(pattern: &mut Pattern, indices: &[i32], horizontal: bool, vertical: bool, preserve_starts: bool) {
    let targets = valid_sorted(pattern, indices);
    if targets.is_empty() {
        return;
    }
    let (mut from, mut to, mut last_start) = (i64::MAX, i64::MIN, i64::MIN);
    let (mut low, mut high) = (127, 0);
    for &i in &targets {
        let n = &pattern.notes[i];
        from = from.min(n.start);
        to = to.max(n.start + n.length);
        last_start = last_start.max(n.start);
        low = low.min(n.key);
        high = high.max(n.key);
    }
    let notes = pattern.notes.edit();
    for &i in &targets {
        let n = &mut notes[i];
        if horizontal {
            let mirrored = if preserve_starts { last_start - (n.start - from) } else { from + (to - (n.start + n.length)) };
            n.start = mirrored.max(0);
        }
        if vertical {
            n.key = (low + high - n.key).clamp(0, 127);
        }
    }
}

// --- randomise, scale levels, limit (NoteTools.cpp) -------------------------------------------

#[derive(Clone, Copy, Debug)]
pub struct RandomiseOptions {
    pub velocity: f32,   // amount 0..1: at 1 a level moves at most half its lane (FL, round 190ez)
    pub pan: f32,
    pub fine_pitch: f32, // fraction of ±120 cents
    pub mod_x: f32,
    pub mod_y: f32,
    pub release: f32,
    pub timing: i64, // maximum start shift in ticks (never before 0)
    pub length: f32, // maximum relative length change (0..1)
    pub bipolar: bool, // FL's "Bipolar": off, every level only goes up and timing only later
    pub seed: u32,
}

impl Default for RandomiseOptions {
    fn default() -> Self {
        Self { velocity: 0.25, pan: 0.0, fine_pitch: 0.0, mod_x: 0.0, mod_y: 0.0, release: 0.0, timing: 0, length: 0.0, bipolar: true, seed: 1 }
    }
}

pub fn randomise(pattern: &mut Pattern, indices: &[i32], o: &RandomiseOptions) {
    let mut random = Random::new(o.seed);
    let targets = valid_sorted(pattern, indices);
    let notes = pattern.notes.edit();
    for &i in &targets {
        let n = &mut notes[i];
        // every note draws the same number of values, so changing one amount doesn't reshuffle the others
        let rv = random.bipolar(o.bipolar);
        let rp = random.bipolar(true);
        let rf = random.bipolar(true);
        let rx = random.bipolar(true);
        let ry = random.bipolar(true);
        let rt = random.bipolar(o.bipolar);
        let rl = random.bipolar(true);
        let rr = random.bipolar(true); // drawn last: the older amounts keep their values for a seed
        // FL's Bipolar box covers every level; off, the levels only go up (live FL check 190cq).
        // The draws stay the same, so Bipolar on is unchanged.
        let way = |r: f32| if o.bipolar { r } else { r.abs() };
        // FL's law: at 100 % a level moves at most HALF its lane (round 190ez)
        n.velocity = (n.velocity + 0.5 * o.velocity * way(rv)).clamp(0.0, 1.0);
        n.pan = (n.pan + o.pan * way(rp)).clamp(-1.0, 1.0); // pan's lane is -1..1: half of it = ±1
        n.fine_pitch = (n.fine_pitch + 120.0 * o.fine_pitch * way(rf)).clamp(-120.0, 120.0);
        n.mod_x = (n.mod_x + 0.5 * o.mod_x * way(rx)).clamp(0.0, 1.0);
        n.mod_y = (n.mod_y + 0.5 * o.mod_y * way(ry)).clamp(0.0, 1.0);
        if o.release != 0.0 {
            set_level_value(n, Level::Release, level_value(n, Level::Release) + 0.5 * o.release * way(rr));
        }
        if o.timing > 0 {
            n.start = (n.start + (o.timing as f64 * way(rt) as f64).round() as i64).max(0);
        }
        if o.length > 0.0 {
            n.length = ((n.length as f64 * (1.0 + o.length as f64 * rl as f64)).round() as i64).max(1);
        }
    }
}

fn level_span(pattern: &Pattern, targets: &[usize]) -> (i64, i64) {
    let (mut first, mut last) = (i64::MAX, i64::MIN);
    for &i in targets {
        let s = pattern.notes[i].start;
        first = first.min(s);
        last = last.max(s);
    }
    (first, last)
}

fn level_t(first: i64, last: i64, start: i64) -> f32 {
    if last > first { (start - first) as f32 / (last - first) as f32 } else { 0.0 }
}

/// Each value becomes `centre + (value - centre) * scale + offset`, where `scale` ramps from
/// `scale_start` (first note) to `scale_end` (last note) through time: a fade in or out. The
/// centre is the level's centre line (0.5 for pan / fine pitch, else 0).
pub fn scale_levels(pattern: &mut Pattern, indices: &[i32], level: Level, scale_start: f32, scale_end: f32, offset: f32) {
    let targets = valid_sorted(pattern, indices);
    if targets.is_empty() {
        return;
    }
    let centre = if level_is_bipolar(level) { 0.5 } else { 0.0 };
    let (first, last) = level_span(pattern, &targets);
    let notes = pattern.notes.edit();
    for &i in &targets {
        let n = &mut notes[i];
        let t = level_t(first, last, n.start);
        let scale = scale_start + (scale_end - scale_start) * t;
        let v = centre + (level_value(n, level) - centre) * scale + offset;
        set_level_value(n, level, v);
    }
}

/// FL's "level scaling" law on a normalised value x (0..1) [REA FLEngine, round 190bw]:
/// `d = |x - center| / max(center, 1 - center)`, bent by the tension `t` with `p = 1001^|t| - 1`,
/// then `sign(x - center) * f * multiply * max(center, 1 - center) + offset + center`, limited to
/// 0..1. With tension 0 this is `(x - center) * multiply + center + offset`.
pub fn fl_level_scale(x: f64, center: f64, multiply: f64, offset: f64, tension: f64) -> f64 {
    let center = center.clamp(0.0, 1.0);
    let reach = center.max(1.0 - center);
    let delta = (x - center) as f32; // FL takes the side from the single-precision difference
    let side = if delta > 0.0 { 1.0 } else if delta < 0.0 { -1.0 } else { 0.0 };
    let mut f = (x - center).abs() / reach;
    // the bend: single-precision parameters, as FL keeps them
    let amount = tension.clamp(-1.0, 1.0).abs();
    let p = ((amount * 1001.0f64.ln()).exp() - 1.0) as f32;
    if p != 0.0 {
        let inverse = (1.0 / p as f64) as f32 as f64;
        let log = ((p as f64 + 1.0).ln()) as f32 as f64;
        f = if tension > 0.0 { 1.0 - (((1.0 - f) * log).exp() - 1.0) * inverse } else { ((f * log).exp() - 1.0) * inverse };
    }
    (side * f * (multiply * reach) + (offset + center)).clamp(0.0, 1.0)
}

/// The same tool with FL's Center and Tension; the multiplier still ramps from `scale_start` to
/// `scale_end` through time (LYNX's own extra: FL has one Multiply for all notes).
pub fn scale_levels_with_tension(pattern: &mut Pattern, indices: &[i32], level: Level, scale_start: f32, scale_end: f32, offset: f32, center: f32, tension: f32) {
    let targets = valid_sorted(pattern, indices);
    if targets.is_empty() {
        return;
    }
    let (first, last) = level_span(pattern, &targets);
    let notes = pattern.notes.edit();
    for &i in &targets {
        let n = &mut notes[i];
        let t = level_t(first, last, n.start);
        let scale = scale_start + (scale_end - scale_start) * t;
        let v = fl_level_scale(level_value(n, level) as f64, center as f64, scale as f64, offset as f64, tension as f64) as f32;
        set_level_value(n, level, v);
    }
}

/// Where a note exactly between two allowed keys goes in [`limit`]'s scale restriction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum LimitSnap {
    Above = 0,
    Under = 1,
    Alternate = 2,
}

#[derive(Clone, Copy, Debug)]
pub struct LimitOptions {
    pub low_key: i32,
    pub high_key: i32,
    pub min_velocity: f32, // LYNX's own extra (FL's limiter has no velocity range)
    pub max_velocity: f32,
    pub root: i32,       // base key, 0 = C ... 11 = B
    pub scale: i32,      // index into `limit_restrictions()`; 0 = (none)
    pub snap: LimitSnap, // where a note exactly between two scale keys goes (alternate: up first)
    pub wrap: bool,      // notes above the range go to its lowest octave and vice versa (off: nearest)
    pub transpose: i32,  // semitones, applied after the range; folded by octaves onto the keyboard
}

impl Default for LimitOptions {
    fn default() -> Self {
        Self { low_key: 36, high_key: 84, min_velocity: 0.0, max_velocity: 1.0, root: 0, scale: 0, snap: LimitSnap::Above, wrap: false, transpose: 0 }
    }
}

/// The order is FL's: scale restriction on the note's own key, then the range, then transposition.
pub fn limit(pattern: &mut Pattern, indices: &[i32], o: &LimitOptions) {
    let low = o.low_key.min(o.high_key).clamp(0, 127);
    let high = o.low_key.max(o.high_key).clamp(0, 127);
    let min_v = o.min_velocity.min(o.max_velocity).clamp(0.0, 1.0);
    let max_v = o.min_velocity.max(o.max_velocity).clamp(0.0, 1.0);
    let restricted = o.scale > 0 && (o.scale as usize) < limit_restrictions().len();
    let allowed = limit_allowed_keys(o.root, if restricted { o.scale } else { 0 });
    let inside = |key: i32| key >= 0 && (key as usize) < allowed.len() && allowed[key as usize];
    let mut ties = 0u32;
    let targets = valid_sorted(pattern, indices);
    let notes = pattern.notes.edit();
    for &i in &targets {
        let n = &mut notes[i];
        let mut key = n.key.clamp(0, 127);
        if restricted && !inside(key) {
            // the nearest allowed key; FL's search stops at the ends of the keyboard, whatever key is there
            let mut down = key;
            loop {
                down -= 1;
                if down < 1 || inside(down) {
                    break;
                }
            }
            let mut up = key;
            loop {
                up += 1;
                if up > 126 || inside(up) {
                    break;
                }
            }
            down = down.max(0);
            up = up.min(127);
            let below = key - down;
            let over = up - key;
            if over < below {
                key = up;
            } else if over > below {
                key = down;
            } else if o.snap == LimitSnap::Under {
                key = down;
            } else if o.snap == LimitSnap::Alternate {
                key = if ties & 1 != 0 { down } else { up };
                ties += 1;
            } else {
                key = up;
            }
        }
        if key > high {
            key -= ((if o.wrap { key - low } else { key - high + 11 }) / 12) * 12;
        } else if key < low {
            key += ((if o.wrap { high - key } else { low - key + 11 }) / 12) * 12;
        }
        key = key.clamp(low, high) + o.transpose;
        while key < 0 {
            key += 12;
        }
        while key > 127 {
            key -= 12;
        }
        n.key = key;
        n.velocity = n.velocity.clamp(min_v, max_v);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LimitKind {
    None,
    Chord,
    Scale,
}

/// One entry of FL's chord / scale list of the limiter (and the Stamp tool).
#[derive(Clone, Copy, Debug)]
pub struct LimitRestriction {
    pub name: &'static str,
    pub kind: LimitKind,
    pub group_start: bool, // the first entry of a group (FL draws a separator / heading)
    pub steps: &'static [i32], // the steps between its notes, in semitones, above the base key
}

/// FL's own data file System/Config/Chords.map, in its order: (none), then the 66 chords in six
/// groups (triads, 6, 7, 9, 11, 13), then the 22 scales (round 190ct).
pub fn limit_restrictions() -> &'static [LimitRestriction] {
    const fn r(name: &'static str, kind: LimitKind, group_start: bool, steps: &'static [i32]) -> LimitRestriction {
        LimitRestriction { name, kind, group_start, steps }
    }
    static LIST: &[LimitRestriction] = &[
        r("(none)", LimitKind::None, false, &[]),
        r("Major", LimitKind::Chord, true, &[4, 3]),
        r("sus2", LimitKind::Chord, false, &[2, 5]),
        r("sus4", LimitKind::Chord, false, &[5, 2]),
        r("Majb5", LimitKind::Chord, false, &[4, 2]),
        r("minor", LimitKind::Chord, false, &[3, 4]),
        r("mb5", LimitKind::Chord, false, &[3, 3]),
        r("aug", LimitKind::Chord, false, &[4, 4]),
        r("augsus4", LimitKind::Chord, false, &[5, 3]),
        r("tri", LimitKind::Chord, false, &[3, 3, 3]),
        r("6", LimitKind::Chord, true, &[4, 3, 2]),
        r("6sus4", LimitKind::Chord, false, &[5, 2, 2]),
        r("6add9", LimitKind::Chord, false, &[4, 3, 2, 5]),
        r("m6", LimitKind::Chord, false, &[3, 4, 2]),
        r("m6add9", LimitKind::Chord, false, &[3, 4, 2, 5]),
        r("7", LimitKind::Chord, true, &[4, 3, 3]),
        r("7sus4", LimitKind::Chord, false, &[5, 2, 3]),
        r("7#5", LimitKind::Chord, false, &[4, 4, 2]),
        r("7b5", LimitKind::Chord, false, &[4, 2, 4]),
        r("7#9", LimitKind::Chord, false, &[4, 3, 3, 5]),
        r("7b9", LimitKind::Chord, false, &[4, 3, 3, 3]),
        r("7#5#9", LimitKind::Chord, false, &[4, 4, 2, 5]),
        r("7#5b9", LimitKind::Chord, false, &[4, 4, 2, 3]),
        r("7b5b9", LimitKind::Chord, false, &[4, 2, 4, 3]),
        r("7add11", LimitKind::Chord, false, &[4, 3, 3, 7]),
        r("7add13", LimitKind::Chord, false, &[4, 3, 3, 11]),
        r("7#11", LimitKind::Chord, false, &[4, 3, 3, 8]),
        r("Maj7", LimitKind::Chord, false, &[4, 3, 4]),
        r("Maj7b5", LimitKind::Chord, false, &[4, 2, 5]),
        r("Maj7#5", LimitKind::Chord, false, &[4, 4, 3]),
        r("Maj7#11", LimitKind::Chord, false, &[4, 3, 4, 7]),
        r("Maj7add13", LimitKind::Chord, false, &[4, 3, 4, 10]),
        r("m7", LimitKind::Chord, false, &[3, 4, 3]),
        r("m7b5", LimitKind::Chord, false, &[3, 3, 4]),
        r("m7b9", LimitKind::Chord, false, &[3, 4, 3, 3]),
        r("m7add11", LimitKind::Chord, false, &[3, 4, 3, 7]),
        r("m7add13", LimitKind::Chord, false, &[3, 4, 3, 11]),
        r("m-Maj7", LimitKind::Chord, false, &[3, 4, 4]),
        r("m-Maj7add11", LimitKind::Chord, false, &[3, 4, 4, 6]),
        r("m-Maj7add13", LimitKind::Chord, false, &[3, 4, 4, 10]),
        r("9", LimitKind::Chord, true, &[4, 3, 3, 4]),
        r("9sus4", LimitKind::Chord, false, &[5, 2, 3, 4]),
        r("add9", LimitKind::Chord, false, &[4, 3, 7]),
        r("9#5", LimitKind::Chord, false, &[4, 4, 2, 4]),
        r("9b5", LimitKind::Chord, false, &[4, 2, 4, 4]),
        r("9#11", LimitKind::Chord, false, &[4, 3, 3, 4, 4]),
        r("9b13", LimitKind::Chord, false, &[4, 3, 3, 4, 6]),
        r("Maj9", LimitKind::Chord, false, &[4, 3, 4, 3]),
        r("Maj9sus4", LimitKind::Chord, false, &[5, 2, 4, 3]),
        r("Maj9#5", LimitKind::Chord, false, &[4, 4, 3, 3]),
        r("Maj9#11", LimitKind::Chord, false, &[4, 3, 4, 3, 4]),
        r("m9", LimitKind::Chord, false, &[3, 4, 3, 4]),
        r("madd9", LimitKind::Chord, false, &[3, 4, 7]),
        r("m9b5", LimitKind::Chord, false, &[3, 3, 4, 4]),
        r("m9-Maj7", LimitKind::Chord, false, &[3, 4, 4, 3]),
        r("11", LimitKind::Chord, true, &[4, 3, 3, 4, 3]),
        r("11b9", LimitKind::Chord, false, &[4, 3, 3, 3, 4]),
        r("Maj11", LimitKind::Chord, false, &[4, 3, 4, 3, 3]),
        r("m11", LimitKind::Chord, false, &[3, 4, 3, 4, 3]),
        r("m-Maj11", LimitKind::Chord, false, &[3, 4, 4, 3, 3]),
        r("13", LimitKind::Chord, true, &[4, 3, 3, 4, 7]),
        r("13#9", LimitKind::Chord, false, &[4, 3, 3, 5, 6]),
        r("13b9", LimitKind::Chord, false, &[4, 3, 3, 3, 8]),
        r("13b5b9", LimitKind::Chord, false, &[4, 2, 4, 3, 8]),
        r("Maj13", LimitKind::Chord, false, &[4, 3, 4, 3, 7]),
        r("m13", LimitKind::Chord, false, &[3, 4, 3, 4, 7]),
        r("m-Maj13", LimitKind::Chord, false, &[3, 4, 4, 3, 7]),
        r("Major", LimitKind::Scale, true, &[2, 2, 1, 2, 2, 2]),
        r("Major pentatonic", LimitKind::Scale, false, &[2, 2, 3, 2]),
        r("Major bebop", LimitKind::Scale, false, &[2, 2, 1, 2, 1, 1, 2]),
        r("Minor Harmonic", LimitKind::Scale, false, &[2, 1, 2, 2, 1, 3]),
        r("Minor Melodic", LimitKind::Scale, false, &[2, 1, 2, 2, 2, 2]),
        r("Minor pentatonic", LimitKind::Scale, false, &[3, 2, 2, 3]),
        r("Minor Natural (Aeolian)", LimitKind::Scale, false, &[2, 1, 2, 2, 1, 2]),
        r("Minor Neapolitan", LimitKind::Scale, false, &[1, 2, 2, 2, 1, 3]),
        r("Minor Hungarian", LimitKind::Scale, false, &[2, 1, 3, 1, 1, 3]),
        r("Whole tone", LimitKind::Scale, false, &[2, 2, 2, 2, 2]),
        r("Diminished", LimitKind::Scale, false, &[2, 1, 2, 1, 2, 1, 2]),
        r("Dominant bebop", LimitKind::Scale, false, &[2, 2, 1, 2, 2, 1, 1]),
        r("Jap in sen", LimitKind::Scale, false, &[1, 4, 2, 3]),
        r("Blues", LimitKind::Scale, false, &[3, 2, 1, 1, 3]),
        r("Arabic", LimitKind::Scale, false, &[1, 3, 1, 2, 1, 3]),
        r("Enigmatic", LimitKind::Scale, false, &[1, 3, 2, 2, 2, 1]),
        r("Neapolitan", LimitKind::Scale, false, &[1, 2, 2, 2, 2, 2]),
        r("Dorian", LimitKind::Scale, false, &[2, 1, 2, 2, 2, 1]),
        r("Phrygian", LimitKind::Scale, false, &[1, 2, 2, 2, 1, 2]),
        r("Lydian", LimitKind::Scale, false, &[2, 2, 2, 1, 2, 2]),
        r("Mixolydian", LimitKind::Scale, false, &[2, 2, 1, 2, 2, 1]),
        r("Locrian", LimitKind::Scale, false, &[1, 2, 2, 1, 2, 2]),
    ];
    LIST
}

/// The index of the entry with this name and kind; 0 when there is none.
pub fn limit_restriction_index(name: &str, kind: LimitKind) -> i32 {
    for (i, entry) in limit_restrictions().iter().enumerate().skip(1) {
        if entry.kind == kind && entry.name == name {
            return i as i32;
        }
    }
    0
}

/// The keys the restriction allows, worked out as FL's limiter does [REA FLEngine]: for the
/// octaves -1..=10 the base key and the keys reached by adding the steps one by one, on FL's
/// 132-key range (0..=131). Index 0 (or out of range) allows all.
pub fn limit_allowed_keys(root: i32, restriction: i32) -> [bool; 132] {
    let mut allowed = [false; 132];
    let list = limit_restrictions();
    if restriction <= 0 || restriction as usize >= list.len() {
        allowed.fill(true);
        return allowed;
    }
    let rp = root.rem_euclid(12);
    for octave in -1..=10i32 {
        let mut key = octave * 12 + rp;
        if (0..132).contains(&key) {
            allowed[key as usize] = true;
        }
        for &s in list[restriction as usize].steps {
            key += s;
            if (0..132).contains(&key) {
                allowed[key as usize] = true;
            }
        }
    }
    allowed
}

// --- euclidean writer, humanize, repeat (NoteTools.cpp, REA round 143) ------------------------

#[derive(Clone, Copy, Debug)]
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
    pub gate: f32,  // note length as a fraction of a step
    pub accent: f32, // extra velocity on the first hit of each cycle
}

impl Default for EuclideanOptions {
    fn default() -> Self {
        Self { steps: 16, pulses: 5, rotation: 0, step_ticks: TICKS_PER_STEP, start: 0, length: 4 * 4 * TICKS_PER_STEP, channel: 0, key: 60, velocity: 0.78, gate: 1.0, accent: 0.0 }
    }
}

/// Removes `replace` (note indices) and writes the rhythm; returns the new notes' indices.
pub fn euclidean(pattern: &mut Pattern, replace: &[i32], o: &EuclideanOptions) -> Vec<i32> {
    let doomed = valid_sorted(pattern, replace);
    {
        let notes = pattern.notes.edit();
        for &i in doomed.iter().rev() {
            notes.remove(i);
        }
    }
    let step_ticks = o.step_ticks.max(1);
    let count = (o.length.max(0) / step_ticks) as i32;
    let mut added: Vec<Note> = Vec::new();
    let mut first = true;
    for step in 0..count {
        if step % o.steps.max(1) == 0 {
            first = true;
        }
        if !euclidean_hit(o.steps, o.pulses, o.rotation, step) {
            continue;
        }
        added.push(Note {
            start: o.start + step as i64 * step_ticks,
            length: ((step_ticks as f64 * o.gate.clamp(0.05, 1.0) as f64).round() as i64).max(1),
            channel: o.channel,
            key: o.key.clamp(0, 127),
            velocity: (o.velocity + if first { o.accent } else { 0.0 }).clamp(0.0, 1.0),
            ..Default::default()
        });
        first = false;
    }
    let notes = pattern.notes.edit();
    let base = notes.len() as i32;
    let count = added.len() as i32;
    notes.extend(added);
    (0..count).map(|k| base + k).collect()
}

#[derive(Clone, Copy, Debug)]
pub struct HumanizeOptions {
    pub timing: i64,   // maximum start shift in ticks (never before 0)
    pub velocity: f32, // the off-beat notes a bit softer when `softer_offbeats`
    pub length: f32,   // maximum relative length change (0..1)
    pub softer_offbeats: bool,
    pub seed: u32,
}

impl Default for HumanizeOptions {
    fn default() -> Self {
        Self { timing: 6, velocity: 0.08, length: 0.05, softer_offbeats: true, seed: 1 }
    }
}

/// Small, musical irregularities. Timing moves each start by up to `timing` ticks (both ways,
/// never before 0), with notes of one chord moving together; velocity varies by up to `velocity`;
/// length by up to `length` (relative).
pub fn humanize(pattern: &mut Pattern, indices: &[i32], o: &HumanizeOptions) {
    let mut random = Random::new(o.seed);
    let targets = valid_sorted(pattern, indices);
    let notes = pattern.notes.edit();
    let mut chord_shift: Vec<(i64, i64)> = Vec::new(); // notes starting together move together
    for &i in &targets {
        let n = &mut notes[i];
        // a softer, triangular spread (two draws) instead of a flat one: most notes move a little
        let rt = (random.bipolar(true) + random.bipolar(true)) * 0.5;
        let rv = (random.bipolar(true) + random.bipolar(true)) * 0.5;
        let rl = random.bipolar(true);
        if o.timing > 0 {
            let shift = match chord_shift.iter().find(|(s, _)| *s == n.start) {
                Some((_, shift)) => *shift,
                None => {
                    let shift = (o.timing as f64 * rt as f64).round() as i64;
                    chord_shift.push((n.start, shift));
                    shift
                }
            };
            n.start = (n.start + shift).max(0);
        }
        let mut v = n.velocity + o.velocity * rv;
        if o.softer_offbeats && n.start.rem_euclid(PPQ) != 0 {
            v -= o.velocity * 0.5;
        }
        n.velocity = v.clamp(0.0, 1.0);
        if o.length > 0.0 {
            n.length = ((n.length as f64 * (1.0 + o.length as f64 * rl as f64)).round() as i64).max(1);
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct RepeatOptions {
    pub rate: i64,
    pub gate: f32,
    pub decay: f32,
    pub pitch_step: i32, // semitones added at each repeat (0 = same key)
}

impl Default for RepeatOptions {
    fn default() -> Self {
        Self { rate: TICKS_PER_STEP, gate: 0.5, decay: 0.9, pitch_step: 0 }
    }
}

/// Each note becomes repeats every `rate` ticks over its length (gate = repeat length / rate),
/// the velocity multiplied by `decay` at each repeat. Returns the indices of all the resulting notes.
pub fn repeat_notes(pattern: &mut Pattern, indices: &[i32], o: &RepeatOptions) -> Vec<i32> {
    let rate = o.rate.max(1);
    let targets = valid_sorted(pattern, indices);
    let mut added: Vec<Note> = Vec::new();
    let mut shrinks: Vec<(usize, i64)> = Vec::new();
    for &i in &targets {
        let base_note = pattern.notes[i].clone();
        let end = base_note.start + base_note.length;
        let gate = ((rate as f64 * o.gate.clamp(0.05, 1.0) as f64).round() as i64).max(1);
        let mut velocity = base_note.velocity;
        let mut k = 1i32;
        let mut t = base_note.start + rate;
        while t < end {
            velocity *= o.decay.clamp(0.0, 1.5);
            let mut copy = base_note.clone();
            copy.start = t;
            copy.length = gate.min(end - t);
            copy.velocity = velocity.clamp(0.0, 1.0);
            copy.key = (base_note.key + k * o.pitch_step).clamp(0, 127);
            added.push(copy);
            t += rate;
            k += 1;
        }
        shrinks.push((i, gate.min(base_note.length)));
    }
    let notes = pattern.notes.edit();
    for (i, length) in shrinks {
        notes[i].length = length;
    }
    let base = notes.len() as i32;
    let count = added.len() as i32;
    notes.extend(added);
    let mut out: Vec<i32> = targets.iter().map(|&i| i as i32).collect();
    out.extend((0..count).map(|k| base + k));
    out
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

    fn p2note(start: i64, key: i32, length: i64) -> Note {
        Note { start, key, length, ..Default::default() }
    }

    // WorkflowP2Tests.inc p2_note_levels_roundtrip (NoteTools.cpp levels)
    #[test]
    fn p2_note_levels_roundtrip() {
        let mut n = Note::default();
        for l in 0..LEVEL_COUNT {
            let level = Level::from_lane(l);
            assert!((level_value(&n, level) - level_default(level)).abs() < 1e-6, "level {l}");
            set_level_value(&mut n, level, 0.25);
            assert!((level_value(&n, level) - 0.25).abs() < 1e-5, "level {l}");
        }
        assert!((n.pan + 0.5).abs() < 1e-5 && (n.fine_pitch + 60.0).abs() < 1e-3);
        set_level_value(&mut n, Level::Velocity, 3.0); // clamped
        assert_eq!(n.velocity, 1.0);
        assert!(level_is_bipolar(Level::Pan) && !level_is_bipolar(Level::Velocity));
        assert!(level_is_bipolar(Level::FinePitch) && !level_is_bipolar(Level::Shift));
        // names, tabs and the graph lanes (NoteTools.cpp levelName/stepLevel/graphLaneName)
        assert_eq!(level_name(Level::FinePitch), "Fine pitch");
        assert_eq!(level_name(Level::NotePitch), "Note pitch");
        assert_eq!(step_level(0), Level::NotePitch);
        assert_eq!(step_level(99), Level::Repeat); // clamped to the tabs
        assert_eq!(step_level(-3), Level::NotePitch);
        assert_eq!(step_level_name(2, 2), "Release velocity");
        assert_eq!(step_level_name(2, 1), "Release");
        assert_eq!(step_level_name(2, 0), "Rel");
        assert_eq!(step_level_name(8, 1), "Repeats");
        assert_eq!(step_level_name(8, 0), "Rep");
        assert_eq!(graph_lane_name(6), "Note pitch");
        assert_eq!(graph_lane_name(0), "Velocity");
        assert_eq!(graph_lane_name(99), "");
        assert_eq!(GRAPH_TAB_ORDER, [6, 0, 2, 3, 1, 4, 5, 7, 8]);
        assert_eq!((graph_default(GRAPH_SHIFT), graph_is_bipolar(1)), (0.0, true));
        // Shift stays inside its step (FL's 100 % is 99 % of a step)
        let mut s = Note { start: TICKS_PER_STEP, ..Default::default() };
        set_level_value(&mut s, Level::Shift, 0.5);
        assert_eq!(s.start, TICKS_PER_STEP + 119);
        assert!((level_value(&s, Level::Shift) - 0.5).abs() < 0.01);
        // a custom graph step reads / writes Shift against that step
        let g = Note { start: 100, ..Default::default() };
        assert!((graph_value(&g, GRAPH_SHIFT, 960) - 100.0 / (0.99 * 960.0)).abs() < 1e-6);
        let mut g2 = g.clone();
        set_graph_value(&mut g2, GRAPH_SHIFT, 0.5, 960);
        assert_eq!(g2.start, 475);
        // levelText (NoteTools.cpp): the graph editor's own lanes only
        assert_eq!(level_text(Level::NotePitch, 60.0 / 127.0), "C5");
        assert_eq!(level_text(Level::NotePitch, 0.0), "C0");
        assert_eq!(level_text(Level::Shift, 0.25), "0.25");
        assert_eq!(level_text(Level::Shift, 2.0), "1.00"); // clamped first
        assert_eq!(level_text(Level::Repeat, 0.0), "No repeat");
        assert_eq!(level_text(Level::Repeat, 1.0), "1/64 triplet");
        assert_eq!(level_text(Level::Velocity, 0.5), "");
    }

    // WorkflowP2Tests.inc p2_strum
    #[test]
    fn p2_strum_and_flip_and_chords() {
        let mut p = Pattern::default();
        p.notes = vec![p2note(0, 64, 960), p2note(0, 60, 960), p2note(0, 67, 960), p2note(960, 72, 480)].into();
        // chordsOf: same start + channel, sorted by key inside, groups in start order
        assert_eq!(chords_of(&p, &[3, 2, 0, 1, 99]), vec![vec![1, 0, 2], vec![3]]);
        let mut o = StrumOptions { spread: 30, velocity_step: 0.05, ..Default::default() };
        strum(&mut p, &[0, 1, 2, 3], &o);
        assert_eq!((p.notes[1].start, p.notes[0].start, p.notes[2].start), (0, 30, 60));
        assert_eq!(p.notes[0].start + p.notes[0].length, 960);
        assert_eq!(p.notes[2].length, 900);
        assert!((p.notes[2].velocity - 0.88).abs() < 1e-5);
        assert_eq!(p.notes[3].start, 960); // a single note is not a chord

        let mut q = Pattern::default();
        q.notes = vec![p2note(0, 60, 240), p2note(0, 64, 240), p2note(480, 60, 240), p2note(480, 64, 240)].into();
        o.alternate = true;
        o.velocity_step = 0.0;
        o.keep_ends = false;
        strum(&mut q, &[0, 1, 2, 3], &o);
        assert_eq!((q.notes[0].start, q.notes[1].start), (0, 30)); // first chord: up
        assert_eq!((q.notes[3].start, q.notes[2].start), (480, 510)); // second chord: down
        assert_eq!(q.notes[2].length, TICKS_PER_STEP); // lengths kept

        // WorkflowP2Tests.inc p2_flip: span 0..960, keys 60..67
        let mut f = Pattern::default();
        f.notes = vec![p2note(0, 60, 240), p2note(480, 67, 480)].into();
        flip(&mut f, &[0, 1], true, false, false);
        assert_eq!((f.notes[0].start, f.notes[1].start), (720, 0));
        flip(&mut f, &[0, 1], false, true, false);
        assert_eq!((f.notes[0].key, f.notes[1].key), (67, 60));
        flip(&mut f, &[], true, true, false); // no targets: nothing changes, no panic
        assert_eq!((f.notes[0].key, f.notes[1].key), (67, 60));
    }

    // WorkflowP2Tests.inc p2_arpeggiate
    #[test]
    fn p2_arpeggiate_directions() {
        let mut p = Pattern::default();
        p.notes = vec![p2note(0, 60, 960), p2note(0, 64, 960), p2note(0, 67, 960)].into();
        let mut o = ArpeggiateOptions { step: 240, gate: 0.5, ..Default::default() };
        assert_eq!(arpeggiate(&mut p, &[0, 1, 2], &o), vec![0, 1, 2, 3]);
        assert_eq!(p.notes.iter().map(|n| n.key).collect::<Vec<_>>(), vec![60, 64, 67, 60]);
        assert_eq!((p.notes[3].start, p.notes[0].length), (720, 120));

        let mut q = Pattern::default();
        q.notes = vec![p2note(0, 60, 960), p2note(0, 64, 960)].into();
        o.direction = ArpDirection::UpDown;
        o.octaves = 2;
        o.step = 120;
        arpeggiate(&mut q, &[0, 1], &o);
        assert_eq!(q.notes.iter().map(|n| n.key).collect::<Vec<_>>(), vec![60, 64, 72, 76, 72, 64, 60, 64]);

        let mut single = Pattern::default();
        single.notes = vec![p2note(0, 60, 960)].into();
        o.octaves = 1;
        assert!(arpeggiate(&mut single, &[0], &o).is_empty() && single.notes.size() == 1); // nothing to arpeggiate

        // down over one chord, and an invalid index is ignored
        let mut d = Pattern::default();
        d.notes = vec![p2note(0, 60, 960), p2note(0, 64, 960)].into();
        o.direction = ArpDirection::Down;
        o.octaves = 1;
        o.step = 240;
        arpeggiate(&mut d, &[0, 1, 99, -1], &o);
        assert_eq!(d.notes.iter().map(|n| n.key).collect::<Vec<_>>(), vec![64, 60, 64, 60]);
        assert_eq!(d.notes.iter().map(|n| n.start).collect::<Vec<_>>(), vec![0, 240, 480, 720]);
    }

    fn keys_pattern(keys: &[i32]) -> Pattern {
        let mut p = Pattern::default();
        for &k in keys {
            p.notes.push(Note { key: k, length: 24, ..Default::default() });
        }
        p
    }

    fn limited_keys(keys: &[i32], o: &LimitOptions) -> Vec<i32> {
        let mut p = keys_pattern(keys);
        let all: Vec<i32> = (0..keys.len() as i32).collect();
        limit(&mut p, &all, o);
        p.notes.iter().map(|n| n.key).collect()
    }

    // WorkflowP2Tests.inc p2_randomise_is_deterministic_and_bounded + p2_scale_levels_and_limit
    #[test]
    fn p2_randomise_scale_levels_and_limit() {
        let mut a = Pattern::default();
        for i in 0..32 {
            a.notes.push(p2note(i * 240, 60, 240));
            a.notes[i as usize].velocity = 0.5;
        }
        let mut b = a.clone();
        let mut o = RandomiseOptions { velocity: 0.2, timing: 20, seed: 7, ..Default::default() };
        randomise(&mut a, &(0..32).collect::<Vec<_>>(), &o);
        randomise(&mut b, &(0..32).collect::<Vec<_>>(), &o);
        let (mut same, mut changed, mut bounded) = (true, false, true);
        for (i, n) in a.notes.iter().enumerate() {
            same = same && n.velocity == b.notes[i].velocity && n.start == b.notes[i].start;
            changed = changed || n.velocity != 0.5;
            bounded = bounded && (n.velocity - 0.5).abs() <= 0.2 + 1e-6 && (n.start - i as i64 * 240).abs() <= 20 && n.start >= 0;
        }
        assert!(same && changed && bounded);
        o.seed = 8;
        randomise(&mut b, &(0..32).collect::<Vec<_>>(), &o);
        assert!(b.notes[3].velocity != a.notes[3].velocity || b.notes[5].velocity != a.notes[5].velocity);
        // one-sided (Bipolar off): velocities only go up
        let mut c = Pattern::default();
        for &s in &[0, 240, 480] {
            let mut n = p2note(s, 60, 240);
            n.velocity = 0.5;
            c.notes.push(n);
        }
        o.bipolar = false;
        o.timing = 0;
        randomise(&mut c, &[0, 1, 2], &o);
        assert!(c.notes.iter().all(|n| n.velocity >= 0.5));

        // scaleLevels: a fade out, and pan scales around its centre
        let mut p = Pattern::default();
        for &s in &[0, 480, 960] {
            let mut n = p2note(s, 60, 240);
            n.velocity = 0.8;
            p.notes.push(n);
        }
        scale_levels(&mut p, &[0, 1, 2], Level::Velocity, 1.0, 0.0, 0.0);
        assert!((p.notes[0].velocity - 0.8).abs() < 1e-5 && (p.notes[1].velocity - 0.4).abs() < 1e-5 && p.notes[2].velocity == 0.0);
        p.notes[0].pan = 0.5;
        scale_levels(&mut p, &[0], Level::Pan, 0.5, 0.5, 0.0);
        assert!((p.notes[0].pan - 0.25).abs() < 1e-5);

        // limit (WorkflowP2): octaves into the range, velocities clamped; then a range narrower than an octave clamps
        let mut q = Pattern::default();
        for (k, v) in [(30, 0.1f32), (100, 0.95), (60, 0.5)] {
            let mut n = p2note(0, k, 240);
            n.velocity = v;
            q.notes.push(n);
        }
        let mut lo = LimitOptions { low_key: 48, high_key: 72, min_velocity: 0.2, max_velocity: 0.9, ..Default::default() };
        limit(&mut q, &[0, 1, 2], &lo);
        assert_eq!(q.notes.iter().map(|n| n.key).collect::<Vec<_>>(), vec![54, 64, 60]);
        assert_eq!((q.notes[0].velocity, q.notes[1].velocity, q.notes[2].velocity), (0.2, 0.9, 0.5));
        lo.low_key = 60;
        lo.high_key = 64;
        limit(&mut q, &[0, 1, 2], &lo);
        assert_eq!((q.notes[0].key, q.notes[1].key), (64, 64));
    }

    // Curves190bwTests.inc curves190bw_level_scaling_follows_fls_law + randomise mod/release/bipolar
    #[test]
    fn curves_level_scaling_and_randomise_bipolar() {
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
            assert!((fl_level_scale(x, center, multiply, offset, tension) - expected).abs() < 2e-6, "x={x} c={center} t={tension}");
        }
        // on the notes: velocity with tension, the multiplier ramping through time
        let mut p = Pattern::default();
        for i in 0..3 {
            p.notes.push(Note { start: i * 96, velocity: 0.5, ..Default::default() });
        }
        scale_levels_with_tension(&mut p, &[0, 1, 2], Level::Velocity, 1.0, 0.0, 0.0, 0.0, 0.5);
        assert!((p.notes[0].velocity - 0.8490525).abs() < 1e-5);
        assert!((p.notes[1].velocity - 0.8490525 * 0.5).abs() < 1e-5);
        assert_eq!(p.notes[2].velocity, 0.0);
        // without tension and with the centre on the level's centre line it is the plain tool
        let mk = || {
            let mut q = Pattern::default();
            for i in 0..4 {
                q.notes.push(Note { start: i * 48, pan: -0.6 + 0.4 * i as f32, ..Default::default() });
            }
            q
        };
        let (mut a, mut b) = (mk(), mk());
        scale_levels(&mut a, &[0, 1, 2, 3], Level::Pan, 0.5, 1.5, 0.05);
        scale_levels_with_tension(&mut b, &[0, 1, 2, 3], Level::Pan, 0.5, 1.5, 0.05, 0.5, 0.0);
        for i in 0..4 {
            assert!((a.notes[i].pan - b.notes[i].pan).abs() < 1e-5);
        }
        // randomise reaches Mod X / Y and Release; the release draw is last, older amounts keep their values
        let mut base = Pattern::default();
        for i in 0..8 {
            base.notes.push(Note { start: i * 24, release: 0.5, mod_x: 0.5, mod_y: 0.5, ..Default::default() });
        }
        let all: Vec<i32> = (0..8).collect();
        let mut before = base.clone();
        randomise(&mut before, &all, &RandomiseOptions { velocity: 0.3, seed: 7, ..Default::default() });
        let mut after = base;
        randomise(&mut after, &all, &RandomiseOptions { velocity: 0.3, release: 0.4, mod_x: 0.2, mod_y: 0.1, seed: 7, ..Default::default() });
        let (mut mr, mut mx, mut my) = (0i32, 0, 0);
        for i in 0..8 {
            assert_eq!(after.notes[i].velocity, before.notes[i].velocity);
            assert_eq!((before.notes[i].release, before.notes[i].mod_x), (0.5, 0.5));
            assert!((after.notes[i].release - 0.5).abs() <= 0.4 + 1e-6 && (after.notes[i].mod_x - 0.5).abs() <= 0.2 + 1e-6);
            mr += (after.notes[i].release != 0.5) as i32;
            mx += (after.notes[i].mod_x != 0.5) as i32;
            my += (after.notes[i].mod_y != 0.5) as i32;
        }
        assert!(mr >= 6 && mx >= 6 && my >= 6);
    }

    // Curves190bwTests.inc curves190bw_limit_follows_fls_limiter + curves190ct_limit_list_is_fls_chords_and_scales
    #[test]
    fn curves_limit_and_restrictions() {
        let major = limit_restriction_index("Major", LimitKind::Scale);
        let mut o = LimitOptions { low_key: 0, high_key: 127, scale: major, ..Default::default() };
        assert_eq!(limited_keys(&[61, 63, 64, 66, 70], &o), vec![62, 64, 64, 67, 71]); // Above
        o.snap = LimitSnap::Under;
        assert_eq!(limited_keys(&[61, 63, 64, 66, 70], &o), vec![60, 62, 64, 65, 69]);
        o.snap = LimitSnap::Alternate; // only the tied notes count: up, down, up, down
        assert_eq!(limited_keys(&[61, 63, 64, 66, 70], &o), vec![62, 62, 64, 67, 69]);

        let o = LimitOptions { low_key: 0, high_key: 127, scale: limit_restriction_index("Minor pentatonic", LimitKind::Scale), root: 9, ..Default::default() };
        assert_eq!(limited_keys(&[65, 71, 66], &o), vec![64, 72, 67]);

        let mut o = LimitOptions { low_key: 48, high_key: 72, ..Default::default() };
        assert_eq!(limited_keys(&[30, 100, 60, 73, 47], &o), vec![54, 64, 60, 61, 59]);
        o.wrap = true;
        assert_eq!(limited_keys(&[30, 100, 60, 73, 47, 96], &o), vec![66, 52, 60, 49, 71, 48]);

        let o = LimitOptions { low_key: 60, high_key: 64, ..Default::default() };
        assert_eq!(limited_keys(&[54, 75, 62], &o), vec![64, 63, 62]);

        let mut o = LimitOptions { low_key: 0, high_key: 127, transpose: 7, ..Default::default() };
        assert_eq!(limited_keys(&[60, 125, 0], &o), vec![67, 120, 7]);
        o.transpose = -12;
        assert_eq!(limited_keys(&[60, 5], &o), vec![48, 5]);

        // the order: scale, range, transposition
        let o = LimitOptions { low_key: 60, high_key: 71, scale: major, transpose: 1, ..Default::default() };
        assert_eq!(limited_keys(&[49], &o), vec![63]);

        // the list is FL's Chords.map: (none), 66 chords in six groups, 22 scales
        let list = limit_restrictions();
        assert_eq!(list.len(), 89);
        assert_eq!(list.iter().filter(|e| e.kind == LimitKind::Chord).count(), 66);
        assert_eq!(list.iter().filter(|e| e.kind == LimitKind::Scale).count(), 22);
        assert_eq!(list.iter().filter(|e| e.group_start && e.kind == LimitKind::Chord).count(), 6);
        assert_eq!((list[0].kind, list[0].name), (LimitKind::None, "(none)"));
        assert_eq!((list[1].name, list[1].group_start), ("Major", true));
        assert_eq!((list[9].name, list[10].name, list[10].group_start), ("tri", "6", true));
        assert_eq!((list[66].name, list[67].name, list[67].kind), ("m-Maj13", "Major", LimitKind::Scale));
        assert_eq!(list[88].name, "Locrian");
        assert_eq!(limit_restriction_index("Major", LimitKind::Chord), 1);
        assert_eq!(limit_restriction_index("nope", LimitKind::Chord), 0);
        assert_eq!(limit_restriction_index("(none)", LimitKind::None), 0); // the search starts at 1
        let pcs = |root: i32, index: i32| -> Vec<i32> {
            let allowed = limit_allowed_keys(root, index);
            let mut out: Vec<i32> = (24..120).filter(|&k| allowed[k as usize]).map(|k| k % 12).collect();
            out.sort();
            out.dedup();
            out
        };
        assert_eq!(pcs(0, major), vec![0, 2, 4, 5, 7, 9, 11]);
        assert_eq!(pcs(0, limit_restriction_index("Major", LimitKind::Chord)), vec![0, 4, 7]);
        assert_eq!(pcs(2, limit_restriction_index("9", LimitKind::Chord)), vec![0, 2, 4, 6, 9]);
        assert_eq!(pcs(0, limit_restriction_index("Jap in sen", LimitKind::Scale)), vec![0, 1, 5, 7, 10]);
        // FL's marking at the bottom: m-Maj13 on B reaches G# only through its +21 step
        let mm13 = limit_allowed_keys(11, limit_restriction_index("m-Maj13", LimitKind::Chord));
        assert!(!mm13[8] && mm13[20] && mm13[11] && mm13[128] && !mm13[129]);
        assert!(limit_allowed_keys(0, 0).iter().all(|&v| v));
        assert!(limit_allowed_keys(3, 999).iter().all(|&v| v));
        assert!(limit_allowed_keys(-1, major)[11]); // a negative root wraps to pitch class 11
    }

    // Rea143aTests.inc rea143_euclidean_humanize_repeat_and_select_by_velocity (the tool parts)
    #[test]
    fn rea143_euclidean_humanize_and_repeat() {
        // euclidean writer: E(3,8) over two cycles, accent on each cycle's first hit
        let mut p = Pattern::default();
        p.notes.push(Note { channel: 2, key: 38, ..Default::default() });
        let o = EuclideanOptions { steps: 8, pulses: 3, length: 16 * TICKS_PER_STEP, channel: 2, key: 38, accent: 0.2, ..Default::default() };
        let made = euclidean(&mut p, &[0], &o);
        assert_eq!(made.len(), 6);
        assert_eq!(p.notes.size(), 6); // the replaced note is gone
        assert_eq!(p.notes[0].start, 0);
        assert_eq!(p.notes[1].start, 3 * TICKS_PER_STEP);
        assert_eq!(p.notes[3].start, 8 * TICKS_PER_STEP);
        assert!(p.notes[0].velocity > p.notes[1].velocity && p.notes[3].velocity > p.notes[4].velocity); // accent per cycle
        assert_eq!((p.notes[2].key, p.notes[2].channel, p.notes[2].length), (38, 2, TICKS_PER_STEP));
        assert_eq!(made, vec![0, 1, 2, 3, 4, 5]);
        // nothing to write: no steps, length clamps, an empty pattern
        let mut empty = Pattern::default();
        let none = EuclideanOptions { pulses: 0, ..Default::default() };
        assert!(euclidean(&mut empty, &[], &none).is_empty() && empty.notes.is_empty());
        let short = EuclideanOptions { length: -5, ..Default::default() };
        assert!(euclidean(&mut empty, &[], &short).is_empty());

        // humanize: a chord moves together, never before 0, velocities in range, same seed same result
        let mut h = Pattern::default();
        for k in [60, 64, 67] {
            h.notes.push(Note { start: PPQ, key: k, ..Default::default() });
        }
        let mut h2 = h.clone();
        let ho = HumanizeOptions { timing: 40, velocity: 0.3, ..Default::default() };
        humanize(&mut h, &[0, 1, 2], &ho);
        humanize(&mut h2, &[0, 1, 2], &ho);
        assert_eq!(h.notes[0].start, h.notes[1].start);
        assert_eq!(h.notes[1].start, h.notes[2].start);
        assert!((h.notes[0].start - PPQ).abs() <= 40 && h.notes[0].start == h2.notes[0].start && h.notes[2].velocity == h2.notes[2].velocity);
        // at tick 0 a timing shift never goes negative; a long note keeps length >= 1
        let mut z = Pattern::default();
        z.notes.push(Note { start: 0, length: 240, ..Default::default() });
        humanize(&mut z, &[0], &HumanizeOptions { timing: 9999, velocity: 1.0, length: 1.0, seed: 3, ..Default::default() });
        assert!(z.notes[0].start >= 0 && z.notes[0].length >= 1 && (0.0..=1.0).contains(&z.notes[0].velocity));

        // note repeater: a beat-long note at 1/16 becomes four, each softer (Rea143a)
        let mut r = Pattern::default();
        r.notes.push(Note { length: PPQ, velocity: 1.0, ..Default::default() });
        let ro = RepeatOptions { rate: PPQ / 4, decay: 0.5, pitch_step: 1, ..Default::default() };
        let all = repeat_notes(&mut r, &[0], &ro);
        assert_eq!(all.len(), 4);
        assert_eq!(r.notes.size(), 4);
        assert_eq!(r.notes[0].length, PPQ / 8);
        assert_eq!(r.notes[3].start, 3 * PPQ / 4);
        assert!((r.notes[3].velocity - 0.125).abs() < 1e-6);
        assert_eq!(r.notes[3].key, 63);
        assert_eq!(all, vec![0, 1, 2, 3]);
        // a note shorter than the rate stays one note (its length still gates) and bad indices are ignored
        let mut s = Pattern::default();
        s.notes.push(Note { length: 100, velocity: 0.5, ..Default::default() });
        assert_eq!(repeat_notes(&mut s, &[0, 99, -1], &RepeatOptions { rate: 240, gate: 0.5, decay: 0.9, pitch_step: 0 }), vec![0]);
        assert_eq!(s.notes[0].length, 100); // gate 120 > length: min(gate, length) keeps it
        // pitch steps clamp at the top of the keyboard
        let mut t = Pattern::default();
        t.notes.push(Note { key: 126, length: 720, ..Default::default() });
        repeat_notes(&mut t, &[0], &RepeatOptions { rate: 240, gate: 1.0, decay: 1.0, pitch_step: 5 });
        assert_eq!(t.notes[1].key, 127);
        assert_eq!(t.notes[2].key, 127);
    }
}

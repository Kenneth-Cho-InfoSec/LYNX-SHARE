//! Port of `core/NoteTools.{h,cpp}`: the scale helpers (`scales`, `inScale`, `stepOnScale`)
//! plus the rest of the file (per-note levels and graph lanes, key rows, snap/move on a scale,
//! chords, strum, arpeggiate, flip, randomise, scale levels, limit, euclidean/humanize/repeat,
//! selection helpers, groups, colour and the GM drum names). The Piano Roll part of the same
//! file is also in `lynx-ui-c/src/note_tools.rs`; this crate is its documented home in
//! `lynx-core-h`'s PORTING.md. FL's reference scale table (`flReferenceScales`) is vendored
//! below; the Song store `get`/`set`/retune stays in `lynx-engine-h/src/project_key.rs`.

use lynx_core::song::meter::{PPQ, TICKS_PER_STEP};
use lynx_core::song::note::{Note, NOTE_COLOUR_COUNT};
use lynx_core::song::noterepeat;
use lynx_core::song::pattern::Pattern;
use std::collections::{BTreeMap, HashMap, HashSet};

pub const SCALES: [(&str, &[i32]); 9] = [
    ("No scale", &[]),
    ("Major", &[0, 2, 4, 5, 7, 9, 11]),
    ("Natural minor", &[0, 2, 3, 5, 7, 8, 10]),
    ("Harmonic minor", &[0, 2, 3, 5, 7, 8, 11]),
    ("Major pentatonic", &[0, 2, 4, 7, 9]),
    ("Minor pentatonic", &[0, 3, 5, 7, 10]),
    ("Blues", &[0, 3, 5, 6, 7, 10]),
    ("Dorian", &[0, 2, 3, 5, 7, 9, 10]),
    ("Phrygian", &[0, 1, 3, 5, 7, 8, 10]),
];

pub fn scale_intervals(scale: i32) -> &'static [i32] {
    if scale <= 0 || scale as usize >= SCALES.len() { &[] } else { SCALES[scale as usize].1 }
}

pub fn in_scale(key: i32, root: i32, scale: i32) -> bool {
    if scale <= 0 || scale as usize >= SCALES.len() {
        return true;
    }
    let degree = ((key - root) % 12 + 12) % 12;
    scale_intervals(scale).contains(&degree)
}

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

/// FL Studio's reference scales, in its menu order (what .flp 0xF3 holds): name and degrees above the root.
/// Vendored verbatim from `lynx-engine-h/src/project_key.rs` (`fl_reference_scales`, itself from
/// `core/NoteTools.cpp`) so this crate needs no engine dependency; `live_scales` maps Live's indices onto it.
pub const FL_REFERENCE_SCALES: [(&str, &[i32]); 37] = [
    ("Major (Ionian)", &[0, 2, 4, 5, 7, 9, 11]),
    ("Major Bebop", &[0, 2, 4, 5, 7, 8, 9, 11]),
    ("Major Bulgarian", &[0, 2, 5, 6, 8, 9, 11]),
    ("Major Hexatonic", &[0, 2, 4, 5, 7, 9]),
    ("Major Pentatonic", &[0, 2, 4, 7, 9]),
    ("Major Persian", &[0, 1, 4, 5, 6, 8, 11]),
    ("Major Polymode", &[0, 2, 3, 5, 6, 8, 10, 11]),
    ("Minor Harmonic", &[0, 2, 3, 5, 7, 8, 11]),
    ("Minor Hungarian", &[0, 2, 3, 6, 7, 8, 11]),
    ("Minor Melodic", &[0, 2, 3, 5, 7, 9, 11]),
    ("Minor Natural (Aeolian)", &[0, 2, 3, 5, 7, 8, 10]),
    ("Minor Neapolitan", &[0, 1, 3, 5, 7, 8, 11]),
    ("Minor Pentatonic", &[0, 3, 5, 7, 10]),
    ("Minor Polymode", &[0, 1, 2, 4, 5, 7, 8, 10]),
    ("Minor Romanian", &[0, 2, 3, 6, 7, 9, 10]),
    ("Other Arabic", &[0, 1, 4, 5, 7, 8, 11]),
    ("Other Bebop Dominant", &[0, 2, 4, 5, 7, 9, 10, 11]),
    ("Other Blues Nonatonic", &[0, 2, 3, 4, 5, 6, 7, 9, 10]),
    ("Other Blues", &[0, 3, 5, 6, 7, 10]),
    ("Other Diminished", &[0, 2, 3, 5, 6, 8, 9, 11]),
    ("Other Dorian", &[0, 2, 3, 5, 7, 9, 10]),
    ("Other Eastern", &[0, 2, 3, 5, 7, 8, 10, 11]),
    ("Other Egyptian", &[0, 2, 5, 7, 10]),
    ("Other Enigmatic", &[0, 1, 4, 6, 8, 10, 11]),
    ("Other Hirajoshi", &[0, 2, 3, 7, 8]),
    ("Other Iwato", &[0, 1, 5, 6, 10]),
    ("Other Japanese Insen", &[0, 1, 5, 7, 10]),
    ("Other Locrian Super", &[0, 1, 3, 4, 6, 8, 10]),
    ("Other Locrian", &[0, 1, 3, 5, 6, 8, 10]),
    ("Other Lydian", &[0, 2, 4, 6, 7, 9, 11]),
    ("Other Mixolydian", &[0, 2, 4, 5, 7, 9, 10]),
    ("Other Neapolitan", &[0, 1, 3, 5, 7, 9, 11]),
    ("Other Phrygian Dominant", &[0, 1, 4, 5, 7, 8, 10]),
    ("Other Phrygian", &[0, 1, 3, 5, 7, 8, 10]),
    ("Other Piongio", &[0, 2, 5, 7, 9, 10]),
    ("Other Prometheus", &[0, 2, 4, 6, 9, 10]),
    ("Other Whole Tone", &[0, 2, 4, 6, 8, 10]),
];

pub fn fl_reference_scales() -> &'static [(&'static str, &'static [i32])] {
    &FL_REFERENCE_SCALES
}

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

// --- per-note levels -------------------------------------------------------------------------

/// A per-note value, normalised to 0..1 (`core/NoteTools.h` `Level`).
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

fn level_of(lane: i32) -> Level {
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

/// The Piano roll's lanes (velocity .. Mod Y).
pub const LEVEL_COUNT: i32 = 6;
/// The Channel Rack graph editor's lane count (FL's nine tabs).
pub const STEP_LEVEL_COUNT: i32 = 9;
pub const GRAPH_LANE_COUNT: i32 = STEP_LEVEL_COUNT;
pub const GRAPH_NOTE: i32 = Level::NotePitch as i32;
pub const GRAPH_SHIFT: i32 = Level::Shift as i32;
pub const GRAPH_REPEAT: i32 = Level::Repeat as i32;
/// FL's tab order: Note pitch, Velocity, Release, Fine pitch, Panning, Mod X, Mod Y, Shift, Repeat.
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

pub fn step_level(tab: i32) -> Level {
    const ORDER: [Level; 9] = [Level::NotePitch, Level::Velocity, Level::Release, Level::FinePitch, Level::Pan, Level::ModX, Level::ModY, Level::Shift, Level::Repeat];
    ORDER[tab.clamp(0, STEP_LEVEL_COUNT - 1) as usize]
}

/// FL's tab name: `size` 2 = full, 1 = medium, 0 = short.
pub fn step_level_name(tab: i32, size: i32) -> &'static str {
    const FULL: [&str; 9] = ["Note pitch", "Velocity", "Release velocity", "Fine pitch", "Panning", "Mod X", "Mod Y", "Shift", "Repeat"];
    const MEDIUM: [&str; 9] = ["Note pitch", "Velocity", "Release", "Fine pitch", "Pan", "Mod X", "Mod Y", "Shift", "Repeats"];
    const BRIEF: [&str; 9] = ["Note", "Vel", "Rel", "Fine", "Pan", "X", "Y", "Shift", "Rep"];
    let tab = tab.clamp(0, STEP_LEVEL_COUNT - 1) as usize;
    if size >= 2 { FULL[tab] } else if size == 1 { MEDIUM[tab] } else { BRIEF[tab] }
}

pub fn graph_lane_name(lane: i32) -> &'static str {
    for tab in 0..STEP_LEVEL_COUNT {
        if step_level(tab) as i32 == lane { return step_level_name(tab, 2); }
    }
    ""
}

fn wrapped_in_step(start: i64, step: i64) -> i64 { ((start % step) + step) % step }

pub fn graph_value(n: &Note, lane: i32, step_ticks: i64) -> f32 {
    if lane == GRAPH_SHIFT && step_ticks != TICKS_PER_STEP && step_ticks > 0 {
        return (((wrapped_in_step(n.start, step_ticks) as f64) / (0.99 * step_ticks as f64)) as f32).clamp(0.0, 1.0);
    }
    level_value(n, level_of(lane))
}

pub fn set_graph_value(n: &mut Note, lane: i32, v: f32, step_ticks: i64) {
    if lane == GRAPH_SHIFT && step_ticks != TICKS_PER_STEP && step_ticks > 0 {
        let base = n.start - wrapped_in_step(n.start, step_ticks);
        n.start = base + (v.clamp(0.0, 1.0) as f64 * 0.99 * step_ticks as f64).round() as i64;
        return;
    }
    set_level_value(n, level_of(lane), v);
}

pub fn graph_default(lane: i32) -> f32 { level_default(level_of(lane)) }
pub fn graph_is_bipolar(lane: i32) -> bool { level_is_bipolar(level_of(lane)) }

/// FL's hint-bar value of the graph editor's own lanes; "" for the other lanes.
pub fn level_text(level: Level, v: f32) -> String {
    let v = v.clamp(0.0, 1.0);
    match level {
        Level::NotePitch => {
            const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
            let key = (v * 127.0).round() as i32;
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
            let step = n.start - wrapped_in_step(n.start, TICKS_PER_STEP);
            n.start = step + ((v as f64 * 0.99 * TICKS_PER_STEP as f64).round() as i64).min(TICKS_PER_STEP - 1);
        }
        Level::Repeat => n.repeat = (v * noterepeat::RATE_COUNT as f32).round() as i32,
    }
}

pub fn level_default(level: Level) -> f32 { level_value(&Note::default(), level) }
pub fn level_is_bipolar(level: Level) -> bool { matches!(level, Level::Pan | Level::FinePitch) }

/// The valid indices, sorted and unique (NoteTools.cpp's `validSorted`).
pub fn valid_sorted(pattern: &Pattern, mut indices: Vec<i32>) -> Vec<i32> {
    indices.retain(|&i| i >= 0 && (i as usize) < pattern.notes.size());
    indices.sort();
    indices.dedup();
    indices
}

/// Small deterministic generator (the same seed gives the same result on every compiler):
/// NoteTools.cpp's xorshift, used by randomise and the selection helpers.
pub struct Random { state: u32 }
impl Random {
    pub fn new(seed: u32) -> Self { Self { state: seed.wrapping_mul(2654435761).wrapping_add(0x6d2b79f5) } }
    /// 0..1
    pub fn next(&mut self) -> f32 {
        self.state ^= self.state << 13;
        self.state ^= self.state >> 17;
        self.state ^= self.state << 5;
        (self.state >> 8) as f32 / (1u32 << 24) as f32
    }
    pub fn bipolar(&mut self, both: bool) -> f32 { if both { self.next() * 2.0 - 1.0 } else { -self.next() } }
}

/// The `scales()` index with the same degrees as FL's reference scale `fl_index`; 0 = none
/// (also FL's -1 Default, -2 Black notes, -3 Automatic and scales LYNX does not list).
pub fn scale_for_fl_reference(fl_index: i32) -> i32 {
    if fl_index < 0 || fl_index as usize >= FL_REFERENCE_SCALES.len() { return 0; }
    let intervals = FL_REFERENCE_SCALES[fl_index as usize].1;
    for s in 1..SCALES.len() {
        if SCALES[s].1 == intervals { return s as i32; }
    }
    0
}

/// FL's own index of a reference scale for an index of `fl_reference_scales()`, and back
/// (the same swap both ways; anything else unchanged). FL lists "Other Blues" before
/// "Other Blues Nonatonic" (17, 18), "Other Locrian" before "Other Locrian Super" (27, 28)
/// and "Other Phrygian" before "Other Phrygian Dominant" (32, 33); LYNX's list has each pair
/// the other way, so the .flp import/export convert at the file.
pub fn fl_menu_scale_index(index: i32) -> i32 {
    match index { 17 => 18, 18 => 17, 27 => 28, 28 => 27, 32 => 33, 33 => 32, _ => index }
}

/// Moves every note to the nearest in-scale key.
pub fn snap_notes_to_scale(pattern: &mut Pattern, indices: &[i32], root: i32, scale: i32) {
    for i in valid_sorted(pattern, indices.to_vec()) {
        let n = &mut pattern.notes.edit()[i as usize];
        n.key = snap_to_scale(n.key, root, scale);
    }
}

/// Snap to scale while moving notes (issue #14): every moved note lands on the scale, not only
/// the one under the mouse. `originals` are the notes before the move (same order as `indices`),
/// `delta_keys` the semitones the mouse moved; each note goes to the in-scale key nearest its
/// own key + delta (0 = the pitch is left alone).
pub fn move_keys_on_scale(pattern: &mut Pattern, indices: &[i32], originals: &[Note], delta_keys: i32, root: i32, scale: i32) {
    if delta_keys == 0 { return; }
    for (j, &i) in indices.iter().enumerate() {
        if j >= originals.len() { break; }
        if i < 0 || i as usize >= pattern.notes.size() { continue; }
        let key = snap_to_scale((originals[j].key + delta_keys).clamp(0, 127), root, scale);
        pattern.notes.edit()[i as usize].key = key;
    }
}

/// The Piano Roll's key rows, top to bottom. "Fold to scale" keeps only the in-scale keys.
#[derive(Clone, Debug)]
pub struct KeyRows {
    pub key_of_row: [i32; 128],
    pub row_of_key: [i32; 128],
    pub count: i32,
}
impl Default for KeyRows {
    fn default() -> Self { Self { key_of_row: [0; 128], row_of_key: [-1; 128], count: 128 } }
}
impl KeyRows {
    pub fn shown(&self, key: i32) -> bool { key >= 0 && key < 128 && self.row_of_key[key as usize] >= 0 }
    /// The key `rows` rows above (+) or below (-) `key` (the nearest shown key for a folded
    /// one), clamped to the rows.
    pub fn step(&self, key: i32, rows: i32) -> i32 {
        let key = key.clamp(0, 127);
        if self.count <= 0 { return key; }
        let mut row = self.row_of_key[key as usize];
        let mut rows = rows;
        if row < 0 {
            let mut above = key;
            while above < 127 && self.row_of_key[above as usize] < 0 { above += 1; }
            row = if self.row_of_key[above as usize] >= 0 { self.row_of_key[above as usize] } else { -1 };
            if rows > 0 { rows -= 1; } else if rows == 0 { row = row.max(0); }
        }
        self.key_of_row[(row - rows).clamp(0, self.count - 1) as usize]
    }
}

pub fn key_rows(root: i32, scale: i32, fold: bool) -> KeyRows {
    let mut rows = KeyRows::default();
    rows.count = 0;
    for key in (0..=127).rev() {
        let shown = !fold || scale <= 0 || in_scale(key, root, scale);
        rows.row_of_key[key as usize] = if shown { rows.count } else { -1 };
        if shown { rows.key_of_row[rows.count as usize] = key; rows.count += 1; }
    }
    rows
}

/// Rows of these keys only, highest at the top; every key when `keys` is empty.
pub fn key_rows_of(keys: &[i32]) -> KeyRows {
    if keys.is_empty() { return key_rows(0, 0, false); }
    let mut shown = [false; 128];
    for &k in keys { if (0..128).contains(&k) { shown[k as usize] = true; } }
    let mut rows = KeyRows { count: 0, ..KeyRows::default() };
    for key in (0..=127).rev() {
        rows.row_of_key[key as usize] = if shown[key as usize] { rows.count } else { -1 };
        if shown[key as usize] { rows.key_of_row[rows.count as usize] = key; rows.count += 1; }
    }
    rows
}

/// The General MIDI 1 percussion names (keys 35..81; `None` elsewhere).
pub fn general_midi_drum_name(key: i32) -> Option<&'static str> {
    const NAMES: [&str; 47] = ["Acoustic Bass Drum", "Bass Drum 1", "Side Stick", "Acoustic Snare", "Hand Clap", "Electric Snare", "Low Floor Tom", "Closed Hi-Hat", "High Floor Tom", "Pedal Hi-Hat", "Low Tom", "Open Hi-Hat", "Low-Mid Tom", "Hi-Mid Tom", "Crash Cymbal 1", "High Tom", "Ride Cymbal 1", "Chinese Cymbal", "Ride Bell", "Tambourine", "Splash Cymbal", "Cowbell", "Crash Cymbal 2", "Vibraslap", "Ride Cymbal 2", "Hi Bongo", "Low Bongo", "Mute Hi Conga", "Open Hi Conga", "Low Conga", "High Timbale", "Low Timbale", "High Agogo", "Low Agogo", "Cabasa", "Maracas", "Short Whistle", "Long Whistle", "Short Guiro", "Long Guiro", "Claves", "Hi Wood Block", "Low Wood Block", "Mute Cuica", "Open Cuica", "Mute Triangle", "Open Triangle"];
    if (35..=81).contains(&key) { Some(NAMES[(key - 35) as usize]) } else { None }
}

/// Puts the notes into colour group `colour` (0..15).
pub fn set_colour(pattern: &mut Pattern, indices: &[i32], colour: i32) {
    let c = colour.clamp(0, NOTE_COLOUR_COUNT - 1);
    for i in valid_sorted(pattern, indices.to_vec()) { pattern.notes.edit()[i as usize].colour = c; }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scales_step_and_snap() {
        // C major: C D E F G A B
        assert!(in_scale(60, 0, 1) && !in_scale(61, 0, 1) && in_scale(62, 0, 1));
        assert_eq!(step_on_scale(60, 1, 0, 1), 62);
        assert_eq!(step_on_scale(62, -1, 0, 1), 60);
        assert_eq!(step_on_scale(61, 1, 0, 1), 62);
        assert_eq!(step_on_scale(61, -1, 0, 1), 60);
        assert_eq!(snap_to_scale(61, 0, 1), 60);
        // no scale: unchanged
        assert_eq!(step_on_scale(61, 1, 0, 0), 62);
        assert_eq!(snap_to_scale(61, 0, 0), 61);
        // stays in 0..127
        assert_eq!(step_on_scale(127, 1, 0, 1), 127);
    }
}

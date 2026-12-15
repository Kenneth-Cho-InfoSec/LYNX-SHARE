//! Scale keys, Chord pad and Lock to key (round 190ds, design §3.2 section S12): the on-screen keyboard's three
//! modes and what the typing keyboard plays in them. Everything reads the ONE project key
//! (`crate::projectkey`); nothing here stores a key of its own. Port of `core/ScaleKeys.h`.
//!
//!  - Keys: the usual piano. With "Lock to key" the keys outside the project's scale don't play.
//!  - Scale keys: one key per scale degree (7 per octave for a seven-note scale, 5 for a pentatonic…).
//!  - Chord pad: one pad per degree of the seven-note scale (a pentatonic or blues key uses its major / minor
//!    parent): the diatonic chord, as a triad, seventh, ninth, sus4 or add9, close or spread; or the project's own
//!    chord set (`Song::keyboard_chords`: imported from an .flm file's KEYB chunk, or edited on a pad).

use std::sync::{Mutex, MutexGuard, OnceLock};

use crate::projectkey::{self, Key};
use crate::song::links::KeyboardChord;
use crate::song::song::Song;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(i32)]
pub enum Mode {
    #[default]
    Keys = 0,
    ScaleKeys = 1,
    ChordPad = 2,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(i32)]
pub enum Complexity {
    #[default]
    Triad = 0,
    Seventh = 1,
    Ninth = 2,
    Sus4 = 3,
    Add9 = 4,
}

pub const COMPLEXITY_COUNT: i32 = 5;

pub fn complexity_name(c: Complexity) -> &'static str {
    match c {
        Complexity::Triad => "Triads",
        Complexity::Seventh => "Sevenths",
        Complexity::Ninth => "Ninths",
        Complexity::Sus4 => "Sus4",
        Complexity::Add9 => "Add9",
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(i32)]
pub enum Spread {
    #[default]
    Close = 0,
    Open = 1,
    Wide = 2,
}

pub const SPREAD_COUNT: i32 = 3;

pub fn spread_name(s: Spread) -> &'static str {
    match s {
        Spread::Close => "Close",
        Spread::Open => "Open",
        Spread::Wide => "Wide",
    }
}

/// The keyboard's settings: a UI setting of the app, not of the project, shared by the on-screen keyboard and the
/// typing keyboard.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    pub mode: Mode,
    pub lock_to_key: bool, // Keys mode: out-of-key keys don't play
    pub complexity: Complexity,
    pub spread: Spread,
    pub strum_ms: i32, // 0..120: the chord's notes start this far apart
    pub strum_down: bool, // false: lowest note first
    pub project_chords: bool, // Chord pad plays Song::keyboard_chords (when the project has some)
}

fn current_state() -> &'static Mutex<Settings> {
    static STATE: OnceLock<Mutex<Settings>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(Settings::default()))
}

/// The app-wide keyboard settings (`scalekeys::current()` in the C++).
pub fn current() -> MutexGuard<'static, Settings> {
    current_state().lock().unwrap()
}

pub fn set_current(settings: Settings) {
    *current_state().lock().unwrap() = settings;
}

pub const MAX_STRUM_MS: i32 = 120;

// --- the scale ------------------------------------------------------------------------------------------------------

pub fn wrap12(n: i32) -> i32 {
    n.rem_euclid(12)
}

/// Note `index` of the key's scale counted from `root_note` (index 0 = root_note, which must be the key's root):
/// negative indices go down, indices past the scale's size go up an octave each time round.
pub fn scale_note(key: &Key, index: i32, root_note: i32) -> i32 {
    let d = projectkey::intervals(key);
    if d.is_empty() {
        return root_note + index;
    }
    let n = d.len() as i32;
    let octave = if index >= 0 { index / n } else { -((-index + n - 1) / n) };
    let step = index - octave * n;
    root_note + 12 * octave + d[step as usize]
}

pub fn degree_count(key: &Key) -> i32 {
    projectkey::intervals(key).len() as i32
}

/// The key's root at or above `note` (the first root not below it)
pub fn root_at_or_above(key: &Key, note: i32) -> i32 {
    note + wrap12(key.root - note)
}

// --- chords ---------------------------------------------------------------------------------------------------------

// The seven-note scale chords are built from: the key's own when it has seven notes, else its parent (Major when it
// has a major third, else natural Minor) on the same root.
pub fn chord_scale(key: &Key) -> Vec<i32> {
    let d = projectkey::intervals(key);
    if d.len() == 7 {
        return d.to_vec();
    }
    let major = d.contains(&4) && !d.contains(&3);
    if major { vec![0, 2, 4, 5, 7, 9, 11] } else { vec![0, 2, 3, 5, 7, 8, 10] }
}

pub fn chord_scale_note(seven: &[i32], index: i32, root_note: i32) -> i32 {
    let octave = if index >= 0 { index / 7 } else { -((-index + 6) / 7) };
    root_note + 12 * octave + seven[(index - octave * 7) as usize]
}

pub fn apply_spread(notes: &mut Vec<i32>, spread: Spread) {
    if notes.len() < 3 || spread == Spread::Close {
        return;
    }
    notes[1] += 12; // open: the third goes up an octave
    if spread == Spread::Wide {
        let front = notes[0] - 12;
        notes.insert(0, front); // and the root doubled an octave below
    }
    notes.sort_unstable();
}

pub fn keep_in_midi(notes: &mut Vec<i32>) {
    notes.retain(|n| (0..=127).contains(n));
}

/// The diatonic chord on degree `degree` (0 = the root; may pass 6 to reach the next octave) with its root note at
/// or above `base_note`'s octave: root_note = the key's root in the octave of `base_note` (at or above it).
pub fn diatonic_chord(key: &Key, degree: i32, base_note: i32, complexity: Complexity, spread: Spread) -> Vec<i32> {
    let seven = chord_scale(key);
    let root = root_at_or_above(key, base_note);
    let at = |i: i32| chord_scale_note(&seven, degree + i, root);
    let mut notes = match complexity {
        Complexity::Triad => vec![at(0), at(2), at(4)],
        Complexity::Seventh => vec![at(0), at(2), at(4), at(6)],
        Complexity::Ninth => vec![at(0), at(2), at(4), at(6), at(8)],
        Complexity::Sus4 => vec![at(0), at(3), at(4)],
        Complexity::Add9 => vec![at(0), at(2), at(4), at(8)],
    };
    apply_spread(&mut notes, spread);
    keep_in_midi(&mut notes);
    notes
}

/// A chord of the project's own chord set: quality 0 major, 1 minor, 2 augmented, 3 diminished, 4 sus2, 5 sus4,
/// 6 power (root and fifth) — FL Studio Mobile's KEYB numbering; extensions are semitones above the root.
pub fn quality_intervals(quality: i32) -> Vec<i32> {
    match quality {
        1 => vec![0, 3, 7],
        2 => vec![0, 4, 8],
        3 => vec![0, 3, 6],
        4 => vec![0, 2, 7],
        5 => vec![0, 5, 7],
        6 => vec![0, 7],
        _ => vec![0, 4, 7],
    }
}

pub const QUALITY_COUNT: i32 = 7;

pub fn quality_name(quality: i32) -> &'static str {
    const NAMES: [&str; 7] = ["major", "minor", "augmented", "diminished", "sus2", "sus4", "power chord"];
    NAMES[quality.clamp(0, QUALITY_COUNT - 1) as usize]
}

pub fn lowest_octave(set: &[KeyboardChord]) -> i32 {
    let mut low = 100;
    for c in set {
        low = low.min(c.octave);
    }
    if set.is_empty() { 0 } else { low }
}

pub fn set_chord(set: &[KeyboardChord], index: i32, base_note: i32, spread: Spread) -> Vec<i32> {
    if index < 0 || index as usize >= set.len() {
        return Vec::new();
    }
    let c = &set[index as usize];
    let base = base_note - wrap12(base_note) + 12 * (c.octave - lowest_octave(set));
    let mut notes: Vec<i32> = quality_intervals(c.quality).iter().map(|i| base + wrap12(c.root) + i).collect();
    for e in &c.extensions {
        if *e > 0 && *e < 36 {
            notes.push(base + wrap12(c.root) + e);
        }
    }
    notes.sort_unstable();
    notes.dedup();
    apply_spread(&mut notes, spread);
    keep_in_midi(&mut notes);
    notes
}

/// The chord set the Chord pad shows when it starts one from the diatonic chords ("Edit chord..."): the seven triads
/// of the key (seven-note parent), octave 4.
pub fn diatonic_set(key: &Key) -> Vec<KeyboardChord> {
    let mut out = Vec::new();
    for d in 0..7 {
        let notes = diatonic_chord(key, d, 0, Complexity::Triad, Spread::Close);
        let mut c = KeyboardChord::default();
        c.root = wrap12(notes[0]);
        let third = notes[1] - notes[0];
        let fifth = notes[2] - notes[0];
        c.quality = if third == 4 { if fifth == 8 { 2 } else { 0 } } else if fifth == 6 { 3 } else { 1 };
        c.octave = 4 + if notes[0] >= 12 { 1 } else { 0 };
        out.push(c);
    }
    out
}

/// The pad's numeral against the key: "I", "ii", "vii°", "III+" (from the chord's third and fifth above its root)
pub fn numeral(degree: i32, notes: &[i32]) -> String {
    const UPPER: [&str; 7] = ["I", "II", "III", "IV", "V", "VI", "VII"];
    const LOWER: [&str; 7] = ["i", "ii", "iii", "iv", "v", "vi", "vii"];
    let d = degree.rem_euclid(7) as usize;
    if notes.len() < 3 {
        return UPPER[d].to_string();
    }
    let has = |interval: i32| notes.iter().skip(1).any(|n| wrap12(n - notes[0]) == interval);
    let major = has(4);
    let minor = has(3);
    if minor && has(6) && !has(7) {
        return format!("{}\u{00b0}", LOWER[d]); // °
    }
    if major && has(8) && !has(7) {
        return format!("{}+", UPPER[d]);
    }
    if minor && !major { LOWER[d].to_string() } else { UPPER[d].to_string() }
}

// --- what a key plays -------------------------------------------------------------------------------------------------

/// How many pads the Chord pad shows: the chord set's size, or the seven degrees
pub fn pad_count(song: &Song, s: &Settings) -> i32 {
    if s.project_chords && !song.keyboard_chords.is_empty() {
        song.keyboard_chords.len() as i32
    } else {
        7
    }
}

/// Pad `pad`'s notes with its lowest root at or above `base_note`. Empty with no key (diatonic) or a pad out of range.
pub fn pad_notes(song: &Song, s: &Settings, pad: i32, base_note: i32) -> Vec<i32> {
    if s.project_chords && !song.keyboard_chords.is_empty() {
        return set_chord(&song.keyboard_chords, pad, base_note, s.spread);
    }
    let Some(key) = projectkey::get(song) else { return Vec::new() };
    if pad < 0 {
        return Vec::new();
    }
    diatonic_chord(&key, pad, base_note, s.complexity, s.spread)
}

/// What the typing keyboard plays for one of its notes (`typed`, as FL's layout gives it) in the current mode.
/// `base_c` = the C the layout's Z key plays (the typing octave): the white keys from it are the degrees (Z = the
/// root or the first pad, X the next…), black keys play nothing in Scale keys / Chord pad. Keys mode: the note
/// itself, or nothing when Lock to key is on and the note is out of the key. With no project key every mode plays
/// the note itself.
pub fn typed_notes(song: &Song, s: &Settings, typed: i32, base_c: i32) -> Vec<i32> {
    let Some(key) = projectkey::get(song) else {
        return vec![typed];
    };
    if !(0..=127).contains(&typed) {
        return vec![typed];
    }
    if s.mode == Mode::Keys {
        if s.lock_to_key && !projectkey::contains(&key, typed) {
            return Vec::new();
        }
        return vec![typed];
    }
    const WHITE_OF: [i32; 12] = [0, -1, 1, -1, 2, 3, -1, 4, -1, 5, -1, 6];
    let pc = wrap12(typed);
    if WHITE_OF[pc as usize] < 0 {
        return Vec::new();
    }
    let octave = (typed - pc) / 12 - (base_c - wrap12(base_c)) / 12;
    let index = octave * 7 + WHITE_OF[pc as usize];
    let base = base_c - wrap12(base_c);
    if s.mode == Mode::ScaleKeys {
        let n = scale_note(&key, index, root_at_or_above(&key, base));
        return if (0..=127).contains(&n) { vec![n] } else { Vec::new() };
    }
    let pads = pad_count(song, s);
    if pads <= 0 || index < 0 {
        return Vec::new();
    }
    pad_notes(song, s, index % pads, base + 12 * (index / pads))
}

/// The order a pad's notes start in and each one's delay (ms) for the strum
pub fn strummed(mut notes: Vec<i32>, s: &Settings) -> Vec<(i32, i32)> {
    notes.sort_unstable();
    if s.strum_down {
        notes.reverse();
    }
    let n = notes.len() as i32;
    let span = s.strum_ms.clamp(0, MAX_STRUM_MS);
    (0..n)
        .map(|i| (notes[i as usize], if n > 1 { span * i / (n - 1) } else { 0 }))
        .collect()
}

fn find_subslice(haystack: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() || from > haystack.len() - needle.len() {
        return None;
    }
    haystack[from..].windows(needle.len()).position(|w| w == needle).map(|p| p + from)
}

// std::strtol at `i`: Some((value, end_index)), None when no digits are read there.
fn strtol_at(bytes: &[u8], i: usize) -> Option<(i32, usize)> {
    let mut j = i;
    let mut neg = false;
    if j < bytes.len() && (bytes[j] == b'-' || bytes[j] == b'+') {
        neg = bytes[j] == b'-';
        j += 1;
    }
    let start = j;
    let mut v: i64 = 0;
    while j < bytes.len() && bytes[j].is_ascii_digit() {
        v = v * 10 + (bytes[j] - b'0') as i64;
        j += 1;
    }
    if j == start {
        return None;
    }
    Some((if neg { -(v as i32) } else { v as i32 }, j))
}

/// FL Studio Mobile's keyboard chord set (an .flm file's KEYB chunk: {"chords": [{"baseNote", "extensions",
/// "octave", "quality"}...], "rootNote"}): the same numbering (qualities above, extensions in semitones).
/// Returns the set and how many extension values outside 1…35 were dropped (skipped). A small scanner, not a JSON
/// library: anything it doesn't understand is skipped. At most 24 chords.
pub fn parse_flm_chord_set(json: &str) -> (Vec<KeyboardChord>, i32) {
    let bytes = json.as_bytes();
    let mut out: Vec<KeyboardChord> = Vec::new();
    let mut dropped = 0i32;
    let Some(list) = find_subslice(bytes, b"\"chords\"", 0) else {
        return (out, dropped);
    };
    let mut pos = find_subslice(bytes, b"[", list);
    let number = |obj: &[u8], name: &str, fallback: i32| -> i32 {
        let needle = format!("\"{name}\"");
        let Some(k) = find_subslice(obj, needle.as_bytes(), 0) else { return fallback };
        let Some(colon_rel) = obj[k..].iter().position(|b| *b == b':') else { return fallback };
        let mut i = k + colon_rel + 1;
        while i < obj.len() && matches!(obj[i], b' ' | b'\n' | b'\r' | b'\t') {
            i += 1;
        }
        strtol_at(obj, i).map(|(v, _)| v).unwrap_or(fallback)
    };
    while let Some(start_pos) = pos {
        if out.len() >= 24 {
            break;
        }
        let (Some(open), Some(close)) = (find_subslice(bytes, b"{", start_pos), find_subslice(bytes, b"}", start_pos)) else {
            break;
        };
        if open > close {
            break;
        }
        let obj = &bytes[open..=close];
        let mut c = KeyboardChord::default();
        c.root = wrap12(number(obj, "baseNote", 0));
        c.quality = number(obj, "quality", 0).clamp(0, QUALITY_COUNT - 1);
        c.octave = number(obj, "octave", 4).clamp(0, 9);
        if let Some(e) = find_subslice(obj, b"\"extensions\"", 0) {
            let a = find_subslice(obj, b"[", e);
            let z = find_subslice(obj, b"]", e);
            if let (Some(a), Some(z)) = (a, z) {
                let mut i = a;
                while i < z {
                    let Some(rel) = obj[i..z].iter().position(|b| b.is_ascii_digit() || *b == b'-') else { break };
                    i += rel;
                    if i >= z {
                        break;
                    }
                    let Some((v, end)) = strtol_at(obj, i) else { break };
                    i = end;
                    if (1..=35).contains(&v) {
                        c.extensions.push(v);
                    } else {
                        dropped += 1;
                    }
                }
            }
        }
        out.push(c);
        pos = Some(close + 1);
        // the chords array ends at the first ']' that is not an extensions list
        let next_obj = find_subslice(bytes, b"{", close + 1);
        let next_end = find_subslice(bytes, b"]", close + 1);
        if let Some(next_end) = next_end {
            if next_obj.is_none() || next_end < next_obj.unwrap() {
                break;
            }
        }
    }
    (out, dropped)
}

/// FL Studio Mobile's key locker (an .flm HEAD's root and scale: FLM's list of 33 scales, index → degrees) as a
/// project key: the FL reference scale with the same degrees, on that root. None for Chromatic (0, no lock), an index
/// out of the list, or a scale FL's list doesn't have.
pub fn flm_key_locker(root: u32, scale: u32) -> Option<Key> {
    const FLM: &[&[i32]] = &[
        &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
        &[0, 2, 4, 5, 7, 9, 11],
        &[0, 2, 4, 5, 7, 8, 9, 11],
        &[0, 2, 5, 6, 8, 9, 11],
        &[0, 2, 4, 7, 9],
        &[0, 1, 4, 5, 6, 8, 11],
        &[0, 2, 3, 5, 6, 8, 10, 11],
        &[0, 2, 3, 5, 7, 8, 11],
        &[0, 1, 2, 3, 6, 7, 8, 11],
        &[0, 2, 3, 5, 7, 9, 11],
        &[0, 2, 3, 5, 7, 8, 10],
        &[0, 1, 3, 5, 7, 8, 11],
        &[0, 3, 5, 7, 10],
        &[0, 1, 2, 4, 5, 7, 8, 10],
        &[0, 2, 3, 6, 7, 9, 10],
        &[0, 1, 4, 5, 7, 8, 11],
        &[0, 3, 5, 6, 7, 10],
        &[0, 2, 3, 5, 6, 8, 9, 11],
        &[0, 2, 4, 5, 7, 9, 10, 11],
        &[0, 2, 3, 5, 7, 9, 10],
        &[0, 2, 5, 7, 10],
        &[0, 1, 4, 6, 8, 10, 11],
        &[0, 2, 3, 7, 8],
        &[0, 1, 5, 6, 10],
        &[0, 1, 5, 7, 10],
        &[0, 1, 3, 5, 6, 8, 10],
        &[0, 1, 3, 4, 6, 8, 10],
        &[0, 2, 4, 6, 7, 9, 11],
        &[0, 2, 4, 5, 7, 9, 10],
        &[0, 1, 3, 5, 7, 9, 11],
        &[0, 1, 3, 5, 7, 8, 10],
        &[0, 1, 4, 5, 7, 8, 10],
        &[0, 2, 4, 6, 8, 10],
    ];
    if scale == 0 || scale as usize >= FLM.len() || root > 11 {
        return None;
    }
    let want = FLM[scale as usize];
    // the common scales first (Major before an identical mode's other name), then the rest of FL's list
    for fl in projectkey::common_first() {
        if projectkey::intervals(&Key { root: 0, fl_scale: fl }) == want {
            return Some(Key { root: root as i32, fl_scale: fl });
        }
    }
    None
}

/// The labels of the typing keys over the first degrees / pads (FL's layout: the Z row's white keys, then the Q row's)
pub fn typing_label(index: i32) -> &'static str {
    const LABELS: [&str; 17] = ["Z", "X", "C", "V", "B", "N", "M", "Q", "W", "E", "R", "T", "Y", "U", "I", "O", "P"];
    if (0..LABELS.len() as i32).contains(&index) { LABELS[index as usize] } else { "" }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(name: &str) -> i32 {
        projectkey::fl_reference_scales().iter().position(|s| s.name == name).map(|i| i as i32).unwrap_or(-1)
    }
    fn key(root: i32, scale: &str) -> Key {
        Key { root, fl_scale: named(scale) }
    }
    fn song_in(k: Option<Key>) -> Song {
        let mut s = Song::default();
        projectkey::set(&mut s, k);
        s
    }

    // simple190ds_scale_keys_every_scale (SimpleNext190dsTests.inc)
    #[test]
    fn every_scale() {
        let scales = projectkey::fl_reference_scales();
        for sc in 0..scales.len() as i32 {
            for root in 0..12 {
                let k = Key { root, fl_scale: sc };
                let n = degree_count(&k);
                if n == 0 {
                    continue;
                }
                let base = root_at_or_above(&k, 48);
                assert!(base >= 48 && base < 60 && wrap12(base) == root);
                let mut last = base - 1;
                for i in -n..=2 * n {
                    let note = scale_note(&k, i, base);
                    assert!(projectkey::contains(&k, note), "every scale key is in the key"); // every scale key is in the key
                    if i >= 0 {
                        assert!(note > last, "rising"); // rising
                        last = note;
                    }
                }
                assert_eq!(scale_note(&k, n, base), base + 12); // one octave of degrees
                assert_eq!(scale_note(&k, -n, base), base - 12);
            }
        }
        // an empty scale (invalid index): the note itself counts up
        assert_eq!(scale_note(&Key { root: 0, fl_scale: -1 }, 3, 60), 63);
        assert_eq!(complexity_name(Complexity::Triad), "Triads");
        assert_eq!(spread_name(Spread::Wide), "Wide");
        assert_eq!(quality_name(6), "power chord");
        assert_eq!(quality_name(99), "power chord"); // clamped
    }

    // simple190ds_diatonic_chords_and_numerals (SimpleNext190dsTests.inc; the chordread nameKeys line belongs to
    // ChordReadout, not this header)
    #[test]
    fn diatonic_chords_and_numerals() {
        let c_major = key(0, "Major (Ionian)");
        assert!(c_major.fl_scale >= 0);
        let names = ["I", "ii", "iii", "IV", "V", "vi", "vii\u{00b0}"];
        let triads: Vec<Vec<i32>> = vec![
            vec![48, 52, 55],
            vec![50, 53, 57],
            vec![52, 55, 59],
            vec![53, 57, 60],
            vec![55, 59, 62],
            vec![57, 60, 64],
            vec![59, 62, 65],
        ];
        for d in 0..7 {
            let notes = diatonic_chord(&c_major, d, 48, Complexity::Triad, Spread::Close);
            assert_eq!(notes, triads[d as usize]);
            assert_eq!(numeral(d, &notes), names[d as usize]);
        }
        // richer chords
        assert_eq!(diatonic_chord(&c_major, 4, 48, Complexity::Seventh, Spread::Close), vec![55, 59, 62, 65]); // G7
        assert_eq!(diatonic_chord(&c_major, 0, 48, Complexity::Ninth, Spread::Close), vec![48, 52, 55, 59, 62]);
        assert_eq!(diatonic_chord(&c_major, 1, 48, Complexity::Sus4, Spread::Close), vec![50, 55, 57]);
        assert_eq!(diatonic_chord(&c_major, 0, 48, Complexity::Add9, Spread::Close), vec![48, 52, 55, 62]);
        // spread: open moves the third up an octave; wide also doubles the root below
        assert_eq!(diatonic_chord(&c_major, 0, 48, Complexity::Triad, Spread::Open), vec![48, 55, 64]);
        assert_eq!(diatonic_chord(&c_major, 0, 48, Complexity::Triad, Spread::Wide), vec![36, 48, 55, 64]);
        // A minor: i ii° III iv v vi VII; a pentatonic key uses its parent
        let a_minor = key(9, "Minor Natural (Aeolian)");
        assert_eq!(numeral(1, &diatonic_chord(&a_minor, 1, 48, Complexity::Triad, Spread::Close)), "ii\u{00b0}");
        assert_eq!(numeral(0, &diatonic_chord(&a_minor, 0, 48, Complexity::Triad, Spread::Close)), "i");
        let a_penta = key(9, "Minor Pentatonic");
        assert!(a_penta.fl_scale >= 0);
        assert_eq!(
            diatonic_chord(&a_penta, 0, 48, Complexity::Triad, Spread::Close),
            diatonic_chord(&a_minor, 0, 48, Complexity::Triad, Spread::Close)
        );
        // the key's diatonic set: C Dm Em F G Am B° (qualities as FL Studio Mobile's default set)
        let set = diatonic_set(&c_major);
        assert_eq!(set.len(), 7);
        let qualities = [0, 1, 1, 0, 0, 1, 3];
        for d in 0..7usize {
            assert_eq!((set[d].quality, set[d].root), (qualities[d], triads[d][0] % 12));
        }
        // every chord stays inside MIDI
        for d in 0..14 {
            for n in diatonic_chord(&c_major, d, 120, Complexity::Ninth, Spread::Wide) {
                assert!((0..=127).contains(&n));
            }
        }
    }

    // simple190ds_strum_and_chord_sets (SimpleNext190dsTests.inc)
    #[test]
    fn strum_and_chord_sets() {
        let mut s = Settings::default();
        s.strum_ms = 60;
        let up = strummed(vec![64, 60, 67], &s);
        assert_eq!(up, vec![(60, 0), (64, 30), (67, 60)]);
        s.strum_down = true;
        let down = strummed(vec![64, 60, 67], &s);
        assert_eq!(down[0].0, 67);
        assert_eq!((down[2].0, down[2].1), (60, 60));
        s.strum_ms = 500; // clamped
        assert_eq!(strummed(vec![60, 64], &s).last().unwrap().1, MAX_STRUM_MS);
        assert_eq!(strummed(vec![60], &s), vec![(60, 0)]);

        // FL Studio Mobile's KEYB (the text of a real file's default set) and LYNX's chords from it
        let keyb = "{\n    \"chords\": [\n        {\n            \"baseNote\": 0,\n            \"extensions\": [],\n            \"octave\": 3,\n            \"quality\": 0\n        },\n        {\n            \"baseNote\": 2,\n            \"extensions\": [],\n            \"octave\": 3,\n            \"quality\": 1\n        },\n        {\n            \"baseNote\": 11,\n            \"extensions\": [ 3 ],\n            \"octave\": 3,\n            \"quality\": 3\n        },\n        {\n            \"baseNote\": 0,\n            \"extensions\": [],\n            \"octave\": 4,\n            \"quality\": 0\n        }\n    ],\n    \"rootNote\": 0\n}";
        let (set, dropped) = parse_flm_chord_set(keyb);
        assert_eq!(set.len(), 4);
        assert_eq!(dropped, 0);
        assert_eq!((set[0].root, set[0].quality, set[0].octave), (0, 0, 3));
        assert_eq!((set[1].root, set[1].quality), (2, 1));
        assert_eq!((set[2].root, set[2].quality, set[2].extensions.as_slice()), (11, 3, &[3][..]));
        assert_eq!(set[3].octave, 4);
        assert_eq!(set_chord(&set, 0, 48, Spread::Close), vec![48, 52, 55]);
        assert_eq!(set_chord(&set, 2, 48, Spread::Close), vec![59, 62, 65]); // B°
        assert_eq!(set_chord(&set, 3, 48, Spread::Close), vec![60, 64, 67]); // C, an octave up
        assert!(set_chord(&set, 99, 48, Spread::Close).is_empty());
        assert!(set_chord(&set, -1, 48, Spread::Close).is_empty());

        // KEYB extensions are semitones (REA 190ds: 10 = "7", 14 = "9"); power chords; out-of-range values are counted
        let (rich, dropped) = parse_flm_chord_set(
            "{\"chords\":[{\"baseNote\":7,\"extensions\":[10,14],\"octave\":3,\"quality\":0},{\"baseNote\":4,\"extensions\":[],\"octave\":3,\"quality\":6},{\"baseNote\":0,\"extensions\":[99],\"octave\":3,\"quality\":0}]}",
        );
        assert_eq!((rich.len(), dropped), (3, 1));
        assert_eq!(set_chord(&rich, 0, 48, Spread::Close), vec![55, 59, 62, 65, 69]); // G9
        assert_eq!(set_chord(&rich, 1, 48, Spread::Close), vec![52, 59]); // E5
        assert!(parse_flm_chord_set("not json").0.is_empty());
        assert!(parse_flm_chord_set("{\"chords\": []}").0.is_empty());
        // a project chord set replaces the diatonic pads when chosen
        let mut song = Song::default();
        song.keyboard_chords = set;
        let mut pads = Settings::default();
        pads.project_chords = true;
        assert_eq!(pad_count(&song, &pads), 4);
        pads.project_chords = false;
        assert_eq!(pad_count(&song, &pads), 7);
        assert!(pad_notes(&song, &pads, 0, 48).is_empty()); // (no key: the diatonic pads have nothing to play)
        // extensions are semitones over the root (LYNX's own edits)
        let own = vec![KeyboardChord { root: 7, quality: 0, octave: 4, extensions: vec![10] }];
        assert_eq!(set_chord(&own, 0, 48, Spread::Close), vec![55, 59, 62, 65]); // G7
    }

    // simple190ds_flm_key_locker (SimpleNext190dsTests.inc)
    #[test]
    fn flm_key_locker_cases() {
        let named = |root: u32, scale: u32| -> String {
            flm_key_locker(root, scale).map(|k| projectkey::name(&k)).unwrap_or_else(|| "none".to_string())
        };
        assert_eq!(named(0, 0), "none"); // Chromatic: no lock
        assert_eq!(named(2, 30), "D Other Phrygian"); // "Permich - Arabic"
        assert_eq!(named(7, 10), "G Minor Natural (Aeolian)");
        assert_eq!(named(10, 1), "A# Major (Ionian)");
        assert_eq!(named(2, 4), "D Major Pentatonic");
        assert_eq!(named(9, 12), "A Minor Pentatonic");
        assert_eq!(named(0, 99), "none");
        assert_eq!(named(12, 1), "none");
        // every FLM scale that maps lands on FL's scale with the same degrees
        let mut mapped = 0;
        for sc in 1..33u32 {
            if let Some(k) = flm_key_locker(0, sc) {
                mapped += 1;
                assert!(projectkey::contains(&k, 0));
            }
        }
        assert!(mapped >= 12, "mapped = {mapped}");
    }

    // simple190ds_typing_keys_follow_the_mode (SimpleNext190dsTests.inc, the scalekeys half)
    #[test]
    fn typing_keys_follow_the_mode() {
        let a_minor = song_in(Some(key(9, "Minor Natural (Aeolian)")));
        let mut s = Settings::default();
        // Keys mode: as typed; Lock to key: out of key plays nothing
        assert_eq!(typed_notes(&a_minor, &s, 61, 60), vec![61]);
        s.lock_to_key = true;
        assert!(typed_notes(&a_minor, &s, 61, 60).is_empty());
        assert_eq!(typed_notes(&a_minor, &s, 60, 60), vec![60]);
        // Scale keys: Z X C V B N M (C D E F G A B) = the degrees from the root at or above the typing C; black keys silent
        s = Settings::default();
        s.mode = Mode::ScaleKeys;
        let typed = [60, 62, 64, 65, 67, 69, 71, 72, 74];
        let expect = [69, 71, 72, 74, 76, 77, 79, 81, 83];
        for i in 0..9 {
            assert_eq!(typed_notes(&a_minor, &s, typed[i], 60), vec![expect[i]]);
        }
        assert!(typed_notes(&a_minor, &s, 63, 60).is_empty());
        // an octave lower on the keyboard: an octave lower on the questionnaire
        assert_eq!(typed_notes(&a_minor, &s, 48, 60), vec![57]);
        // Chord pad: the degrees' chords; the 8th white key starts the pads again an octave up
        s.mode = Mode::ChordPad;
        assert_eq!(typed_notes(&a_minor, &s, 60, 60), vec![69, 72, 76]);
        assert_eq!(typed_notes(&a_minor, &s, 65, 60), vec![74, 77, 81]);
        assert_eq!(typed_notes(&a_minor, &s, 72, 60), vec![81, 84, 88]);
        // no project key: every mode plays what is typed
        let none = Song::default();
        for mode in [Mode::Keys, Mode::ScaleKeys, Mode::ChordPad] {
            s.mode = mode;
            s.lock_to_key = true;
            assert_eq!(typed_notes(&none, &s, 61, 60), vec![61]);
        }
        // pentatonic: five degrees per octave on seven white keys
        let penta = song_in(Some(key(9, "Minor Pentatonic")));
        s = Settings::default();
        s.mode = Mode::ScaleKeys;
        assert_eq!(typed_notes(&penta, &s, 69, 60), vec![81]); // A = the 6th white key = the octave's root
        assert_eq!(typing_label(0), "Z");
        assert_eq!(typing_label(7), "Q");
        assert_eq!(typing_label(99), "");
        assert_eq!(typing_label(-1), "");
        // the shared current settings round-trip
        set_current(s);
        assert_eq!(current().mode, Mode::ScaleKeys);
        set_current(Settings::default());
    }
}

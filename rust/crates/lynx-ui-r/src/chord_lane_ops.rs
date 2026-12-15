//! The Chord lane's commands: detecting chords from the clips' notes, the chords of the key regions and
//! their degrees, and the exports (MIDI notes, the Chord pad's set, `.flp` time markers). Port of
//! `src/core/ChordLaneOps.h` (round 190pf, research190oe P13). Header only, no JUCE.
//!
//! The lane model itself (`put` / `clearRange` / the time edits) is `lynx-core`'s `song::chordlane`;
//! the chord shapes (`shapes` / `make` / `name` / `fromSuffix` / `intervals`) are the part of
//! `core/ChordLane.h` that port omitted, kept here with the same table and laws. The key-region helpers
//! the commands read (`songKeyMarkers`, `stateOf`, `degreesOf`, `diatonicChord`, `degreeNumeral`) are
//! `core/KeyRegions.h`'s, likewise kept locally (the same code `lynx-midi`'s `keyregions` carries for
//! its own import/export; this crate sees only its own Song model). `prtools::detectChord` is
//! `lynx-platform`'s `piano_roll_tools::detect_chord`.

use lynx_core::projectkey::{self, Key};
use lynx_core::song::channel::{ChannelDef, InstrumentKind};
use lynx_core::song::chordlane::{clear_range, put, wrap12};
use lynx_core::song::clip::ClipKind;
use lynx_core::song::links::KeyboardChord;
use lynx_core::song::marker::Marker;
use lynx_core::song::markerplan::markers::signature_at;
use lynx_core::song::note::Note;
use lynx_core::song::pattern::Pattern;
use lynx_core::song::playlistops::trackmodes;
use lynx_core::song::project::{PlayMode, SongChord};
use lynx_core::song::song::Song;
use lynx_platform::piano_roll_tools::detect_chord;

// --- the chord shapes (core/ChordLane.h) ----------------------------------------------------------------------------------
// The shapes the lane names and offers (the picker's list, in this order), as the Chord pad's sets store chords: a quality
// (0 major, 1 minor, 2 augmented, 3 diminished, 4 sus2, 5 sus4, 6 power chord) and extensions above the root. `suffix` is
// the name after the root, as `prtools::detectChord` writes it ("m7", "maj7"...).
pub struct Shape {
    pub quality: i32,
    pub extensions: [i32; 3], // 0 = none
    pub suffix: &'static str,
}

pub const SHAPES: &[Shape] = &[
    Shape { quality: 0, extensions: [0, 0, 0], suffix: "" },
    Shape { quality: 1, extensions: [0, 0, 0], suffix: "m" },
    Shape { quality: 0, extensions: [10, 0, 0], suffix: "7" },
    Shape { quality: 0, extensions: [11, 0, 0], suffix: "maj7" },
    Shape { quality: 1, extensions: [10, 0, 0], suffix: "m7" },
    Shape { quality: 3, extensions: [0, 0, 0], suffix: "dim" },
    Shape { quality: 3, extensions: [10, 0, 0], suffix: "m7b5" },
    Shape { quality: 3, extensions: [9, 0, 0], suffix: "dim7" },
    Shape { quality: 2, extensions: [0, 0, 0], suffix: "aug" },
    Shape { quality: 4, extensions: [0, 0, 0], suffix: "sus2" },
    Shape { quality: 5, extensions: [0, 0, 0], suffix: "sus4" },
    Shape { quality: 5, extensions: [10, 0, 0], suffix: "7sus4" },
    Shape { quality: 0, extensions: [9, 0, 0], suffix: "6" },
    Shape { quality: 1, extensions: [9, 0, 0], suffix: "m6" },
    Shape { quality: 0, extensions: [14, 0, 0], suffix: "add9" },
    Shape { quality: 1, extensions: [14, 0, 0], suffix: "madd9" },
    Shape { quality: 0, extensions: [10, 14, 0], suffix: "9" },
    Shape { quality: 0, extensions: [11, 14, 0], suffix: "maj9" },
    Shape { quality: 1, extensions: [10, 14, 0], suffix: "m9" },
    Shape { quality: 1, extensions: [11, 0, 0], suffix: "m(maj7)" },
    Shape { quality: 2, extensions: [10, 0, 0], suffix: "7#5" },
    Shape { quality: 2, extensions: [11, 0, 0], suffix: "maj7#5" },
    Shape { quality: 0, extensions: [10, 13, 0], suffix: "7b9" },
    Shape { quality: 0, extensions: [10, 15, 0], suffix: "7#9" },
    Shape { quality: 0, extensions: [9, 14, 0], suffix: "6/9" },
    Shape { quality: 5, extensions: [10, 14, 0], suffix: "9sus4" },
    Shape { quality: 1, extensions: [10, 14, 17], suffix: "m11" },
    Shape { quality: 0, extensions: [10, 21, 0], suffix: "13" },
    Shape { quality: 6, extensions: [0, 0, 0], suffix: "5" },
];
pub const SHAPE_COUNT: i32 = SHAPES.len() as i32;

// The chord's notes above its root (root position, extensions in place: 0, 4, 7, 10, 14...), sorted, no repeats.
pub fn intervals(c: &SongChord) -> Vec<i32> {
    let mut out: Vec<i32> = (0..12).filter(|i| lynx_core::song::chordlane::quality_mask(c.quality) & (1 << i) != 0).collect();
    for &e in &c.extensions {
        if e > 0 && e < 36 {
            out.push(e);
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

pub fn shape_of(c: &SongChord) -> i32 {
    let mut ext = c.extensions.clone();
    ext.sort_unstable();
    for (i, s) in SHAPES.iter().enumerate() {
        if s.quality != c.quality {
            continue;
        }
        let want: Vec<i32> = s.extensions.iter().copied().filter(|e| *e > 0).collect();
        if want == ext {
            return i as i32;
        }
    }
    -1
}

pub fn make_chord(root: i32, shape: i32, bass: i32) -> SongChord {
    let mut c = SongChord::default();
    c.root = wrap12(root);
    let s = &SHAPES[shape.clamp(0, SHAPE_COUNT - 1) as usize];
    c.quality = s.quality;
    c.extensions = s.extensions.iter().copied().filter(|e| *e > 0).collect();
    c.bass = if bass < 0 || wrap12(bass) == c.root { -1 } else { wrap12(bass) };
    c
}

pub fn root_name(pc: i32, flats: bool) -> &'static str {
    const SHARPS: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    const FLAT: [&str; 12] = ["C", "Db", "D", "Eb", "E", "F", "Gb", "G", "Ab", "A", "Bb", "B"];
    (if flats { FLAT } else { SHARPS })[wrap12(pc) as usize]
}

/// "C", "Am7", "Bbmaj7", "G/B": the lane's name of a chord (a shape outside the list: its triad's name plus "add" numbers).
pub fn chord_name(c: &SongChord, flats: bool) -> String {
    let mut s = root_name(c.root, flats).to_string();
    let i = shape_of(c);
    if i >= 0 {
        s += SHAPES[i as usize].suffix;
    } else {
        s += match c.quality {
            1 => "m",
            2 => "aug",
            3 => "dim",
            4 => "sus2",
            5 => "sus4",
            6 => "5",
            _ => "",
        };
        for &e in &c.extensions {
            if e > 0 {
                s += &format!("({e})");
            }
        }
    }
    if c.bass >= 0 && wrap12(c.bass) != wrap12(c.root) {
        s += "/";
        s += root_name(c.bass, flats);
    }
    s
}

// The chord named by `prtools::detectChord`'s suffix ("", "m7", "maj7"...) on `root`; None when the lane has no such shape.
pub fn from_suffix(root: i32, suffix: &str, bass: i32) -> Option<SongChord> {
    for (i, s) in SHAPES.iter().enumerate() {
        if suffix == s.suffix {
            return Some(make_chord(root, i as i32, bass));
        }
    }
    if suffix == "7b5" {
        // (a rare shape the lane doesn't list: its nearest, the dominant seventh)
        return Some(make_chord(root, 2, bass));
    }
    None
}

// --- detect: the notes the song plays, then a chord per step ------------------------------------------------------------

// A note as the song plays it: song ticks, MIDI key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimedNote {
    pub start: i64,
    pub end: i64,
    pub key: i32,
}

// Channels whose notes name no harmony: drums, the one-shot Sampler, audio clips, controllers, and the channels that
// follow the lane themselves.
pub fn harmonic(c: &ChannelDef) -> bool {
    match c.instrument {
        InstrumentKind::Kick
        | InstrumentKind::Snare
        | InstrumentKind::Hat
        | InstrumentKind::Clap
        | InstrumentKind::Sampler
        | InstrumentKind::AudioClip
        | InstrumentKind::Controller
        | InstrumentKind::Drumpad
        | InstrumentKind::Drumsynth
        | InstrumentKind::Fruitkick
        | InstrumentKind::Bassdrum => false,
        _ => c.follow_chords == lynx_core::song::chordlane::FOLLOW_OFF,
    }
}

// The notes the Playlist's pattern clips play in [from, to) (each clip's passes when it is longer than its pattern), of
// harmonic channels; `only_clips` (Playlist indices) limits them to those clips when not empty.
pub fn song_notes(song: &Song, from: i64, to: i64, only_clips: &[i32]) -> Vec<TimedNote> {
    let mut out = Vec::new();
    for (ci, c) in song.playlist.iter().enumerate() {
        if !only_clips.is_empty() && !only_clips.contains(&(ci as i32)) {
            continue;
        }
        if c.kind != ClipKind::Pattern
            || c.muted
            || c.grid_slot >= 0
            || c.length <= 0
            || c.pattern < 0
            || c.pattern as usize >= song.patterns.len()
            || c.end() <= from
            || c.start >= to
        {
            continue;
        }
        let p = &song.patterns[c.pattern as usize];
        let period = p.effective_length(song.meter()).max(1);
        let passes = if c.offset + c.length > period { (c.offset + c.length - 1) / period } else { 0 };
        for pass in c.offset / period..=passes {
            for n in p.notes.iter() {
                if n.muted || n.channel < 0 || n.channel as usize >= song.channels.size() || !harmonic(&song.channels[n.channel as usize]) {
                    continue;
                }
                if passes > 0 && n.start >= period {
                    continue;
                }
                let at = n.start + pass * period; // (in the clip's content)
                if at < c.offset || at >= c.offset + c.length {
                    continue;
                }
                let start = c.start + (at - c.offset);
                let end = (start + n.length.max(1)).min(c.end());
                if end > from && start < to {
                    out.push(TimedNote { start, end, key: n.key });
                }
            }
        }
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resolution {
    Bar,
    HalfBar,
    Beat,
}

// The chord of a set of sounding keys: `prtools::detectChord` on the pitch classes that sound long enough (a quarter of
// the strongest one), the weakest dropped one by one until a shape fits. None: none.
pub fn chord_of_weights(weight: [f64; 12], lowest: [i32; 12], flats: bool) -> Option<SongChord> {
    let most = weight.iter().copied().fold(0.0f64, f64::max);
    if most <= 0.0 {
        return None;
    }
    let mut pcs: Vec<i32> = (0..12).filter(|&pc| weight[pc as usize] >= 0.25 * most).collect();
    while pcs.len() >= 2 {
        let keys: Vec<i32> = pcs.iter().map(|&pc| lowest[pc as usize]).collect();
        if let Some(d) = detect_chord(keys, flats) {
            // the suffix after the root's name (and before a "/bass")
            let n = d.name.split('/').next().unwrap_or(&d.name);
            let root_len = if n.len() > 1 && (n.as_bytes()[1] == b'#' || n.as_bytes()[1] == b'b') { 2 } else { 1 };
            let bass = if d.bass != d.root { d.bass } else { -1 };
            if let Some(c) = from_suffix(d.root, &n[root_len.min(n.len())..], bass) {
                return Some(c);
            }
        }
        pcs.pop();
    }
    None
}

// The chords of `notes` over [from, to), one per step (a bar, half a bar or a beat of the meter in force), equal
// neighbours joined; a step with no harmony leaves a gap.
pub fn detect(song: &Song, notes: &[TimedNote], from: i64, to: i64, resolution: Resolution) -> Vec<SongChord> {
    let mut out = Vec::new();
    if to <= from {
        return out;
    }
    let mut at = from.max(0);
    let mut guard = 0;
    while at < to && guard < 100000 {
        guard += 1;
        let bar = song.bar_at(at);
        let parts = match resolution {
            Resolution::Bar => 1,
            Resolution::HalfBar => 2,
            Resolution::Beat => signature_at(song, bar.tick).0.max(1),
        };
        let parts = parts as i64;
        let step = (bar.length / parts).max(1);
        let k = ((at - bar.tick) / step).clamp(0, parts - 1);
        let a = bar.tick + k * step;
        let b = if k == parts - 1 { bar.tick + bar.length } else { a + step };
        let (wa, wb) = (a.max(from), b.min(to));
        let mut weight = [0.0f64; 12];
        let mut lowest = [1000i32; 12];
        for n in notes {
            let o = n.end.min(wb) - n.start.max(wa);
            if o <= 0 {
                continue;
            }
            let pc = wrap12(n.key) as usize;
            weight[pc] += o as f64;
            lowest[pc] = lowest[pc].min(n.key);
        }
        if let Some(mut c) = chord_of_weights(weight, lowest, false) {
            c.start = wa;
            c.length = wb - wa;
            let join = !out.is_empty()
                && out.last().unwrap().end() == wa
                && out.last().unwrap().root == c.root
                && out.last().unwrap().quality == c.quality
                && out.last().unwrap().extensions == c.extensions
                && out.last().unwrap().bass == c.bass;
            if join {
                out.last_mut().unwrap().length += c.length;
            } else {
                out.push(c);
            }
        }
        at = b.max(at + 1);
    }
    out
}

// Puts detected chords on the lane over [from, to): the range is cleared first (one undo step around it: the caller's
// editSong). The number of blocks written.
pub fn write_chords(song: &mut Song, from: i64, to: i64, chords: &[SongChord]) -> i32 {
    let list = song.chords();
    clear_range(list, from, to);
    let mut n = 0;
    for c in chords {
        if put(list, c.clone()) >= 0 {
            n += 1;
        }
    }
    n
}

// The chord a list of MIDI keys names (`prtools::detectChord`), or None.
pub fn from_keys(keys: &[i32]) -> Option<SongChord> {
    let mut weight = [0.0f64; 12];
    let mut lowest = [1000i32; 12];
    for &k in keys {
        let pc = wrap12(k) as usize;
        weight[pc] += 1.0;
        lowest[pc] = lowest[pc].min(k);
    }
    chord_of_weights(weight, lowest, false)
}

// --- keys: the song's key regions (core/KeyRegions.h, kept locally: see the module note) --------------------------------

const NO_SCALE: i32 = -2; // FL's "Black notes": no scale from the marker on

fn is_key_marker(m: &Marker) -> bool {
    m.action == Marker::KEY_SCALE
}

fn key_of(m: &Marker) -> Option<Key> {
    if !is_key_marker(m) || !projectkey::valid_fl_scale(m.key_fl_scale) {
        return None;
    }
    Some(Key { root: m.key_root.rem_euclid(12), fl_scale: m.key_fl_scale })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StateKind {
    Editor,
    None,
    Key,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct KeyState {
    kind: StateKind,
    value: Key,
}

impl Default for KeyState {
    fn default() -> Self {
        Self { kind: StateKind::Editor, value: Key::default() }
    }
}

fn state_of(m: &Marker) -> KeyState {
    if let Some(k) = key_of(m) {
        return KeyState { kind: StateKind::Key, value: k };
    }
    KeyState { kind: if m.key_fl_scale == NO_SCALE { StateKind::None } else { StateKind::Editor }, value: Key::default() }
}

fn has_key_markers(p: &Pattern) -> bool {
    p.markers.iter().any(is_key_marker)
}

// The key marker in force at `tick` (the last one at or before it); -1 when none.
fn marker_index_at(p: &Pattern, tick: i64) -> i32 {
    let mut found = -1i32;
    for (i, m) in p.markers.iter().enumerate() {
        if is_key_marker(m) && m.tick <= tick && (found < 0 || m.tick >= p.markers[found as usize].tick) {
            found = i as i32;
        }
    }
    found
}

// The key markers of a song as they play: in Song mode with pattern clips, each clip's key markers where the clip plays
// them (and the key in force where a clip starts inside a region), in time order; otherwise the current pattern's.
fn song_key_markers(song: &Song) -> Vec<Marker> {
    let mut out = Vec::new();
    let pattern_clips = song.mode == PlayMode::Song && song.playlist.iter().any(|c| c.kind == ClipKind::Pattern);
    if !pattern_clips {
        if song.current_pattern >= 0 && (song.current_pattern as usize) < song.patterns.len() {
            for m in &song.patterns[song.current_pattern as usize].markers {
                if is_key_marker(m) {
                    out.push(m.clone());
                }
            }
        }
        return out;
    }
    for c in song.playlist.iter() {
        if c.kind != ClipKind::Pattern || c.muted || c.length <= 0 || c.pattern < 0 || c.pattern as usize >= song.patterns.len() {
            continue;
        }
        let p = &song.patterns[c.pattern as usize];
        if !has_key_markers(p) {
            continue;
        }
        let i = marker_index_at(p, c.offset);
        if i >= 0 && p.markers[i as usize].tick < c.offset {
            let mut m = p.markers[i as usize].clone();
            m.tick = c.start;
            out.push(m);
        }
        for m in &p.markers {
            if is_key_marker(m) && m.tick >= c.offset && m.tick < c.offset + c.length {
                let mut m = m.clone();
                m.tick = c.start + (m.tick - c.offset);
                out.push(m);
            }
        }
    }
    out.sort_by_key(|m| m.tick); // (stable, as the C++ stable_sort)
    out
}

// The key the song is in at `tick`: its key regions as they play, else the project's key; None when neither is set.
pub fn key_at(song: &Song, tick: i64) -> Option<Key> {
    let mut k = projectkey::get(song);
    for m in song_key_markers(song) {
        if m.tick > tick {
            break;
        }
        let s = state_of(&m);
        if s.kind == StateKind::Key {
            k = Some(s.value);
        } else {
            k = projectkey::get(song);
        }
    }
    k
}

// A scale as pitch classes: its root and the degrees above it (empty = none).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Degrees {
    pub root: i32,
    pub steps: Vec<i32>,
}

impl Degrees {
    pub fn valid(&self) -> bool {
        !self.steps.is_empty()
    }
    pub fn contains(&self, midi_key: i32) -> bool {
        self.steps.contains(&((midi_key - self.root).rem_euclid(12)))
    }
}

pub fn degrees_of(k: &Key) -> Degrees {
    Degrees { root: k.root, steps: projectkey::intervals(k).to_vec() }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DegreeSize {
    Triad,
    Sixth,
    Seventh,
    Ninth,
}

// The clicked key's chord in `scale`: the key snapped to the nearest degree (a tie goes down, as the scale snap), then
// every other degree above it, as many as `size` asks; `inversion` 1... moves the lowest notes up an octave (an inversion
// past the chord's notes stays the last one). Keys relative to the snapped root, root position first; the root itself is
// returned beside them. Empty for an empty scale.
pub fn diatonic_chord(scale: &Degrees, key: i32, size: DegreeSize, inversion: i32) -> (Vec<i32>, i32) {
    let mut root_key = key;
    if !scale.valid() {
        return (Vec::new(), root_key);
    }
    let n = scale.steps.len() as i32;
    for d in 0..12 {
        if scale.contains(key - d) {
            root_key = key - d;
            break;
        }
        if scale.contains(key + d) {
            root_key = key + d;
            break;
        }
    }
    let rel = (root_key - scale.root).rem_euclid(12);
    let mut degree = 0;
    for i in 0..n {
        if scale.steps[i as usize] == rel {
            degree = i;
        }
    }
    let above = |k: i32| {
        let d = degree + k;
        scale.steps[(d % n) as usize] + 12 * (d / n) - scale.steps[degree as usize]
    };
    let mut out = vec![0, above(2), above(4)];
    if size == DegreeSize::Sixth {
        out.push(above(5));
    }
    if size == DegreeSize::Seventh || size == DegreeSize::Ninth {
        out.push(above(6));
    }
    if size == DegreeSize::Ninth {
        out.push(above(8));
    }
    out.sort_unstable();
    out.dedup();
    let inversion = inversion.clamp(0, out.len() as i32 - 1);
    for _ in 0..inversion {
        let first = out.remove(0);
        out.push(first + 12);
    }
    (out, root_key)
}

// The roman numeral of the degree chord (I, ii, iii°...: its third and fifth decide the case and the sign; extensions add
// 6 / 7 / 9), for the hint and the ghost's label.
pub fn degree_numeral(scale: &Degrees, root_key: i32, chord_keys: &[i32], size: DegreeSize) -> String {
    const UPPER: [&str; 7] = ["I", "II", "III", "IV", "V", "VI", "VII"];
    if !scale.valid() || chord_keys.is_empty() {
        return String::new();
    }
    let rel = (root_key - scale.root).rem_euclid(12);
    let mut degree = 0;
    for i in 0..scale.steps.len() {
        if scale.steps[i] == rel {
            degree = i as i32;
        }
    }
    let pcs: Vec<i32> = chord_keys.iter().map(|&k| (k - root_key).rem_euclid(12)).collect();
    let has = |v: i32| pcs.contains(&v);
    let minor_third = has(3) && !has(4);
    let dim = minor_third && has(6) && !has(7);
    let aug = has(4) && has(8) && !has(7);
    let mut s = if degree < 7 { UPPER[degree as usize].to_string() } else { (degree + 1).to_string() };
    if minor_third {
        s = s.chars().map(|c| c.to_ascii_lowercase()).collect();
    }
    if dim {
        s.push('\u{00B0}');
    } else if aug {
        s.push('+');
    }
    s += match size {
        DegreeSize::Ninth => "9",
        DegreeSize::Seventh => "7",
        DegreeSize::Sixth => "6",
        DegreeSize::Triad => "",
    };
    s
}

// The seven chords of a key's degrees (the picker's first list: the Scale degree chord stamp's chords): each with its
// numeral ("I", "ii", "vii°").
pub struct DegreeChord {
    pub chord: SongChord,
    pub numeral: String,
}

pub fn degree_chords(key: &Key, size: DegreeSize) -> Vec<DegreeChord> {
    let mut out = Vec::new();
    let scale = degrees_of(key);
    if !scale.valid() {
        return out;
    }
    for step in scale.steps.clone() {
        let (rel, root) = diatonic_chord(&scale, 60 + key.root + step, size, 0);
        let keys: Vec<i32> = rel.iter().map(|&r| root + r).collect();
        if let Some(mut c) = from_keys(&keys) {
            c.bass = -1;
            let numeral = degree_numeral(&scale, root, &keys, size);
            out.push(DegreeChord { chord: c, numeral });
        }
    }
    out
}

// One block per key region over [from, to): the tonic chord of the region's key (without regions: the project's key over
// the whole range). The blocks, starts in song ticks.
pub fn from_key_regions(song: &Song, from: i64, to: i64) -> Vec<SongChord> {
    let mut out = Vec::new();
    if to <= from {
        return out;
    }
    let mut cuts = vec![from];
    for m in song_key_markers(song) {
        if m.tick > from && m.tick < to {
            cuts.push(m.tick);
        }
    }
    cuts.push(to);
    for w in cuts.windows(2) {
        let (a, b) = (w[0], w[1]);
        if b <= a {
            continue;
        }
        let Some(key) = key_at(song, a) else { continue };
        let chords = degree_chords(&key, DegreeSize::Triad);
        if chords.is_empty() {
            continue;
        }
        let mut c = chords[0].chord.clone();
        c.start = a;
        c.length = b - a;
        let join = !out.is_empty()
            && out.last().unwrap().end() == c.start
            && out.last().unwrap().root == c.root
            && out.last().unwrap().quality == c.quality
            && out.last().unwrap().extensions == c.extensions;
        if join {
            out.last_mut().unwrap().length += c.length;
        } else {
            out.push(c);
        }
    }
    out
}

// --- exports ------------------------------------------------------------------------------------------------------------

// The chord's notes as the MIDI export writes them: root position from `root_octave` (C4 = 60 for octave 4), the bass
// (slash bass, else the root) an octave under the root.
pub fn voicing(c: &SongChord, root_octave: i32, bass_note: bool) -> Vec<i32> {
    let mut keys = Vec::new();
    let root = 12 * (root_octave + 1) + c.root;
    for i in intervals(c) {
        keys.push(root + i);
    }
    if bass_note {
        keys.push(12 * root_octave + wrap12(if c.bass >= 0 { c.bass } else { c.root }));
    }
    keys.sort_unstable();
    keys.dedup();
    keys.iter().copied().map(|k| k.clamp(0, 127)).collect()
}

// "Export chords as MIDI": a new pattern with the lane's chords as notes on `channel` (an existing channel that plays
// notes; -1: a new Synth channel named `channel_name`), and a clip of it on the first free Playlist track at the
// song's start. The new pattern's index, or -1 without chords. Call inside the caller's edit (one undo step).
pub fn export_as_pattern(song: &mut Song, channel: i32, pattern_name: &str, channel_name: &str) -> i32 {
    let list = song.chords_ref().to_vec();
    if list.is_empty() {
        return -1;
    }
    let mut channel = channel;
    if channel < 0 || channel as usize >= song.channels.size() {
        let mut def = ChannelDef::default();
        def.name = channel_name.to_string();
        def.instrument = InstrumentKind::Synth;
        def.mixer_track = song.claim_free_insert();
        song.channels.push(def);
        channel = song.channels.size() as i32 - 1;
    }
    let mut p = Pattern { name: pattern_name.to_string(), ..Pattern::default() };
    let mut notes = Vec::new();
    for c in &list {
        for k in voicing(c, 4, true) {
            let mut n = Note::default();
            n.start = c.start;
            n.length = c.length.max(1);
            n.channel = channel;
            n.key = k;
            n.velocity = 100.0 / 128.0;
            notes.push(n);
        }
    }
    p.notes = lynx_core::cowvector::CowVector::from_vec(notes);
    p.sort_notes();
    song.patterns.push(p);
    let index = song.patterns.len() as i32 - 1;
    let mut clip = lynx_core::song::clip::Clip::default();
    clip.kind = ClipKind::Pattern;
    clip.pattern = index;
    clip.track = trackmodes::first_free_track(song).max(0);
    clip.start = 0;
    clip.length = list.last().unwrap().end();
    song.playlist.push(clip);
    index
}

// The Simple layout's Chord pad (core/ScaleKeys.h): the lane's chords, each once in song order (at most 16), as the
// project's chord set (Song::keyboardChords), octave 4; a slash bass is left out (the pad plays the chord).
pub fn pad_set(list: &[SongChord]) -> Vec<KeyboardChord> {
    let mut out = Vec::new();
    for c in list {
        let k = KeyboardChord { root: c.root, quality: c.quality, octave: 4, extensions: c.extensions.clone() };
        if !out.contains(&k) {
            out.push(k);
        }
        if out.len() >= 16 {
            break;
        }
    }
    out
}

// What an export to a format without a chord track writes (.flp time markers): the arrangement's markers with a plain
// marker named after each chord at its start, unless one of that name is there already; sorted. Returns the markers and
// how many were added.
pub fn markers_with_chords(markers: &[Marker], list: &[SongChord]) -> (Vec<Marker>, i32) {
    let mut out = markers.to_vec();
    let mut added = 0;
    for c in list {
        let label = chord_name(c, false);
        let there = markers.iter().any(|m| !m.is_signature() && m.action == Marker::NONE && m.tick == c.start && m.name == label);
        if !there {
            out.push(Marker { tick: c.start, name: label, numerator: 0, denominator: 4, ..Marker::default() });
            added += 1;
        }
    }
    out.sort_by_key(|m| m.tick);
    (out, added)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::cowvector::CowVector;
    use lynx_core::song::clip::Clip;
    use lynx_core::song::project::PlayMode;

    const BAR: i64 = 4 * lynx_core::song::meter::PPQ as i64;

    fn chord_of(root: i32, suffix: &str, start: i64, length: i64) -> SongChord {
        let mut c = from_suffix(root, suffix, -1).unwrap_or_default();
        c.start = start;
        c.length = length;
        c
    }

    fn names(list: &[SongChord]) -> String {
        list.iter().map(|c| chord_name(c, false)).collect::<Vec<_>>().join(" ")
    }

    fn major_scale() -> i32 {
        projectkey::FL_REFERENCE_SCALES.iter().position(|s| s.name == "Major (Ionian)").unwrap() as i32
    }
    fn minor_scale() -> i32 {
        projectkey::FL_REFERENCE_SCALES.iter().position(|s| s.name == "Minor Natural (Aeolian)").unwrap() as i32
    }

    // A song with a piano channel (0), a kick (1) and a pad that follows the lane (2); pattern 0 = a four-chord loop over
    // four bars (C, Am, F, G7 as whole notes, the bass an octave down), kicks on every beat on channel 1; one clip of it at 0.
    fn four_chords() -> Song {
        let mut s = Song::default();
        s.bpm = 120.0;
        s.mode = PlayMode::Song;
        s.mixer = CowVector::from_vec(Song::default_mixer(4));
        s.channels.resize(3, ChannelDef::default());
        s.channels[0].instrument = InstrumentKind::Synth;
        s.channels[1].instrument = InstrumentKind::Kick;
        s.channels[2].instrument = InstrumentKind::Synth;
        s.playlist_tracks.resize(4, Default::default());
        let chords: Vec<Vec<i32>> = vec![vec![48, 60, 64, 67], vec![45, 57, 60, 64], vec![41, 60, 65, 69], vec![43, 59, 62, 65, 67]];
        let mut p = Pattern { name: "Loop".to_string(), ..Pattern::default() };
        let mut notes = Vec::new();
        for b in 0..4 {
            for &k in &chords[b] {
                let mut n = Note::default();
                n.start = b as i64 * BAR;
                n.length = BAR - 24;
                n.key = k;
                n.channel = 0;
                notes.push(n);
            }
            for beat in 0..4 {
                let mut n = Note::default();
                n.start = b as i64 * BAR + beat as i64 * lynx_core::song::meter::PPQ as i64;
                n.length = 48;
                n.key = 61; // (a C# kick on every beat: not harmony)
                n.channel = 1;
                notes.push(n);
            }
        }
        p.notes = CowVector::from_vec(notes);
        p.length_ticks = 4 * BAR;
        p.sort_notes();
        s.patterns.push(p);
        let mut c = Clip::default();
        c.pattern = 0;
        c.track = 0;
        c.start = 0;
        c.length = 4 * BAR;
        s.playlist.push(c);
        s
    }

    fn key_marker(tick: i64, root: i32, fl_scale: i32) -> Marker {
        Marker { tick, action: Marker::KEY_SCALE, key_root: root, key_fl_scale: fl_scale, ..Marker::default() }
    }

    // tests/ChordLane190pfTests.inc: chordlane190pf_names_shapes_and_follow (the name/shape half;
    // follow and pitchClasses are lynx-core song::chordlane's, tested there)
    #[test]
    fn names_shapes_and_intervals() {
        let list = [
            chord_of(0, "", 0, BAR),
            chord_of(9, "m7", 0, BAR),
            chord_of(10, "maj7", 0, BAR),
            chord_of(7, "7", 0, BAR),
            chord_of(11, "m7b5", 0, BAR),
            chord_of(2, "sus4", 0, BAR),
        ];
        assert_eq!(names(&list), "C Am7 A#maj7 G7 Bm7b5 Dsus4");
        assert_eq!(chord_name(&chord_of(10, "maj7", 0, BAR), true), "Bbmaj7");
        let mut slash = chord_of(7, "", 0, BAR);
        slash.bass = 11;
        assert_eq!(chord_name(&slash, false), "G/B");
        for i in 0..SHAPE_COUNT {
            // every listed shape names itself back
            assert_eq!(shape_of(&make_chord(4, i, -1)), i, "shape {i}");
        }
        assert_eq!(intervals(&chord_of(2, "m9", 0, BAR)), vec![0, 3, 7, 10, 14]);
        // a shape outside the list: its triad's name plus "add" numbers
        let mut odd = chord_of(0, "", 0, BAR);
        odd.extensions = vec![13];
        assert_eq!(chord_name(&odd, false), "C(13)");
        assert!(from_suffix(0, "nope", -1).is_none());
        let seven_b5 = from_suffix(0, "7b5", -1).unwrap();
        assert_eq!(seven_b5.quality, 0);
        assert_eq!(seven_b5.extensions, vec![10]);
    }

    // tests/ChordLane190pfTests.inc: chordlane190pf_detect_four_chord_loop
    #[test]
    fn detect_four_chord_loop() {
        let song = four_chords();
        let notes = song_notes(&song, 0, 4 * BAR, &[]);
        assert_eq!(notes.len(), 17); // (the kicks are no harmony)
        let found = detect(&song, &notes, 0, 4 * BAR, Resolution::Bar);
        assert_eq!(names(&found), "C Am F G7");
        assert_eq!(found.len(), 4);
        assert_eq!((found[1].start, found[1].length), (BAR, BAR));
        assert_eq!(found[3].end(), 4 * BAR);
        // half bars and beats find the same four blocks (equal neighbours join)
        assert_eq!(names(&detect(&song, &notes, 0, 4 * BAR, Resolution::HalfBar)), "C Am F G7");
        let beats = detect(&song, &notes, 0, 4 * BAR, Resolution::Beat);
        assert_eq!(names(&beats), "C Am F G7");
        assert_eq!((beats[2].start, beats[2].length), (2 * BAR, BAR));
        // a range, the selected clips only, then onto the lane (the range cleared first)
        assert_eq!(names(&detect(&song, &notes, BAR, 3 * BAR, Resolution::Bar)), "Am F");
        assert!(song_notes(&song, 0, 4 * BAR, &[5]).is_empty());
        let mut s = song.clone();
        *s.chords() = vec![chord_of(2, "", 0, 8 * BAR)];
        assert_eq!(write_chords(&mut s, 0, 4 * BAR, &found), 4);
        assert_eq!(names(s.chords_ref()), "C Am F G7 D");
        assert_eq!(s.chords_ref()[4].start, 4 * BAR);
        // a clip longer than its pattern plays it again: the second pass's chords too
        let mut twice = song.clone();
        twice.playlist[0].length = 8 * BAR;
        assert_eq!(
            names(&detect(&twice, &song_notes(&twice, 0, 8 * BAR, &[]), 0, 8 * BAR, Resolution::Bar)),
            "C Am F G7 C Am F G7"
        );
        // one key list
        let am7 = from_keys(&[57, 60, 64, 67]).unwrap();
        assert_eq!(chord_name(&am7, false), "Am7");
        let c_over_e = from_keys(&[52, 60, 67]).unwrap();
        assert_eq!(chord_name(&c_over_e, false), "C/E");
        assert!(from_keys(&[]).is_none());
        assert!(detect(&song, &notes, BAR, BAR, Resolution::Bar).is_empty());
    }

    // tests/ChordLane190pfTests.inc: chordlane190pf_key_regions_degrees_pad_and_midi
    #[test]
    fn key_regions_degrees_pad_and_midi() {
        // the degree chords of C major and A minor (the picker's list; round 190nu's degree stamp)
        let mut c = String::new();
        for d in degree_chords(&Key { root: 0, fl_scale: major_scale() }, DegreeSize::Triad) {
            c += &format!("{}:{} ", chord_name(&d.chord, false), d.numeral);
        }
        assert_eq!(c, "C:I Dm:ii Em:iii F:IV G:V Am:vi Bdim:vii\u{00B0} ");
        let sevenths = degree_chords(&Key { root: 9, fl_scale: minor_scale() }, DegreeSize::Seventh);
        assert_eq!(sevenths.len(), 7);
        assert_eq!(chord_name(&sevenths[0].chord, false), "Am7");
        assert_eq!(chord_name(&sevenths[4].chord, false), "Em7");
        // chords from key regions: the project's key without regions, else one tonic chord per region
        let mut song = four_chords();
        projectkey::set(&mut song, Some(Key { root: 7, fl_scale: major_scale() }));
        assert_eq!(names(&from_key_regions(&song, 0, 4 * BAR)), "G");
        song.patterns[0].markers.push(key_marker(2 * BAR, 9, minor_scale()));
        let regions = from_key_regions(&song, 0, 4 * BAR);
        assert_eq!(names(&regions), "G Am");
        assert_eq!(regions[1].start, 2 * BAR);
        assert_eq!(regions[1].end(), 4 * BAR);
        assert!(from_key_regions(&song, BAR, BAR).is_empty());
        // key_at: before the region the project key, inside it the region's
        assert_eq!(key_at(&song, 0), Some(Key { root: 7, fl_scale: major_scale() }));
        assert_eq!(key_at(&song, 3 * BAR), Some(Key { root: 9, fl_scale: minor_scale() }));
        // the Chord pad's set: each chord once, in song order
        *song.chords() = vec![
            chord_of(0, "", 0, BAR),
            chord_of(9, "m7", BAR, BAR),
            chord_of(0, "", 2 * BAR, BAR),
        ];
        let pads = pad_set(song.chords_ref());
        assert_eq!(pads.len(), 2);
        assert_eq!((pads[1].root, pads[1].quality), (9, 1));
        assert_eq!(pads[1].extensions, vec![10]);
        assert_eq!(
            lynx_core::scalekeys::set_chord(&pads, 1, 60, lynx_core::scalekeys::Spread::Close),
            vec![69, 72, 76, 79]
        );
        // Export chords as MIDI: a new pattern on a new channel, its clip on a free track
        let (channels, clips) = (song.channels.size(), song.playlist.size());
        let p = export_as_pattern(&mut song, -1, "Chords", "Chords");
        assert_eq!(p, song.patterns.len() as i32 - 1);
        assert_eq!(song.channels.size(), channels + 1);
        assert_eq!(song.playlist.size(), clips + 1);
        let notes = song.patterns[p as usize].notes.vec();
        assert_eq!(notes.len(), 4 + 5 + 4); // C (3 + bass), Am7 (4 + bass), C again
        assert_eq!(notes.iter().filter(|n| n.start == BAR && n.key == 57).count(), 1);
        assert_eq!(notes.iter().filter(|n| n.start == BAR && n.key == 79).count(), 1);
        let clip = song.playlist.vec().last().unwrap();
        assert_eq!((clip.pattern, clip.length), (p, 3 * BAR));
        assert_ne!(clip.track, 0);
        // voicing: root position with the bass an octave under the root; no bass note when not asked
        assert_eq!(voicing(&chord_of(0, "", 0, BAR), 4, true), vec![48, 60, 64, 67]);
        assert_eq!(voicing(&chord_of(0, "", 0, BAR), 4, false), vec![60, 64, 67]);
        // no chords: nothing exported, no channel made
        let mut empty = four_chords();
        let before = empty.channels.size();
        assert_eq!(export_as_pattern(&mut empty, -1, "Chords", "Chords"), -1);
        assert_eq!(empty.channels.size(), before);
    }

    // tests/ChordLane190pfTests.inc: chordlane190pf_flp_markers (the markersWithChords half; the .flp
    // export itself is lynx-formats')
    #[test]
    fn flp_markers() {
        let mut song = four_chords();
        song.add_marker(Marker { tick: 0, name: "Start".to_string(), numerator: 0, denominator: 4, ..Marker::default() });
        let chords = vec![chord_of(0, "", 0, BAR), chord_of(9, "m7", BAR, BAR)];
        let marked = markers_with_chords(song.markers_ref(), &chords);
        assert_eq!(marked.0.len(), 3);
        assert_eq!(marked.1, 2);
        assert_eq!((marked.0[2].name.as_str(), marked.0[2].tick), ("Am7", BAR));
        // a marker already there (same tick, plain, same name) is not doubled
        let again = markers_with_chords(&marked.0, &chords);
        assert_eq!(again.0.len(), 3);
        assert_eq!(again.1, 0);
    }
}

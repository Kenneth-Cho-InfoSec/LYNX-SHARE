//! Key regions, FL's reference scales and the project key. Port of the parts of
//! `core/KeyRegions.h`, `core/ProjectKey.h` and `core/NoteTools`' scale table the MIDI
//! import / export needs (the rest of KeyRegions is editor behaviour).

use lynx_core::song::channel::ChannelDef;
use lynx_core::song::clip::{Clip, ClipKind};
use lynx_core::song::marker::Marker;
use lynx_core::song::meter::PPQ;
use lynx_core::song::pattern::Pattern;
use lynx_core::song::project::PlayMode;
use lynx_core::song::song::{ScaleHighlight, Song};

pub const DEFAULT_SCALE: i32 = -1; // FL's "Default": the editor's own scale applies again
pub const NO_SCALE: i32 = -2; // FL's "Black notes": no scale from the marker on

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    pub root: i32,     // 0 = C … 11 = B
    pub fl_scale: i32, // index into FL_REFERENCE_SCALES
}

// FL's reference scales (NoteTools.cpp's flReferenceScales()): name and degrees above the root.
pub struct FlReferenceScale {
    pub name: &'static str,
    pub intervals: &'static [i32],
}

pub const FL_REFERENCE_SCALES: &[FlReferenceScale] = &[
    FlReferenceScale { name: "Major (Ionian)", intervals: &[0, 2, 4, 5, 7, 9, 11] },
    FlReferenceScale { name: "Major Bebop", intervals: &[0, 2, 4, 5, 7, 8, 9, 11] },
    FlReferenceScale { name: "Major Bulgarian", intervals: &[0, 2, 5, 6, 8, 9, 11] },
    FlReferenceScale { name: "Major Hexatonic", intervals: &[0, 2, 4, 5, 7, 9] },
    FlReferenceScale { name: "Major Pentatonic", intervals: &[0, 2, 4, 7, 9] },
    FlReferenceScale { name: "Major Persian", intervals: &[0, 1, 4, 5, 6, 8, 11] },
    FlReferenceScale { name: "Major Polymode", intervals: &[0, 2, 3, 5, 6, 8, 10, 11] },
    FlReferenceScale { name: "Minor Harmonic", intervals: &[0, 2, 3, 5, 7, 8, 11] },
    FlReferenceScale { name: "Minor Hungarian", intervals: &[0, 2, 3, 6, 7, 8, 11] },
    FlReferenceScale { name: "Minor Melodic", intervals: &[0, 2, 3, 5, 7, 9, 11] },
    FlReferenceScale { name: "Minor Natural (Aeolian)", intervals: &[0, 2, 3, 5, 7, 8, 10] },
    FlReferenceScale { name: "Minor Neapolitan", intervals: &[0, 1, 3, 5, 7, 8, 11] },
    FlReferenceScale { name: "Minor Pentatonic", intervals: &[0, 3, 5, 7, 10] },
    FlReferenceScale { name: "Minor Polymode", intervals: &[0, 1, 2, 4, 5, 7, 8, 10] },
    FlReferenceScale { name: "Minor Romanian", intervals: &[0, 2, 3, 6, 7, 9, 10] },
    FlReferenceScale { name: "Other Arabic", intervals: &[0, 1, 4, 5, 7, 8, 11] },
    FlReferenceScale { name: "Other Bebop Dominant", intervals: &[0, 2, 4, 5, 7, 9, 10, 11] },
    FlReferenceScale { name: "Other Blues Nonatonic", intervals: &[0, 2, 3, 4, 5, 6, 7, 9, 10] },
    FlReferenceScale { name: "Other Blues", intervals: &[0, 3, 5, 6, 7, 10] },
    FlReferenceScale { name: "Other Diminished", intervals: &[0, 2, 3, 5, 6, 8, 9, 11] },
    FlReferenceScale { name: "Other Dorian", intervals: &[0, 2, 3, 5, 7, 9, 10] },
    FlReferenceScale { name: "Other Eastern", intervals: &[0, 2, 3, 5, 7, 8, 10, 11] },
    FlReferenceScale { name: "Other Egyptian", intervals: &[0, 2, 5, 7, 10] },
    FlReferenceScale { name: "Other Enigmatic", intervals: &[0, 1, 4, 6, 8, 10, 11] },
    FlReferenceScale { name: "Other Hirajoshi", intervals: &[0, 2, 3, 7, 8] },
    FlReferenceScale { name: "Other Iwato", intervals: &[0, 1, 5, 6, 10] },
    FlReferenceScale { name: "Other Japanese Insen", intervals: &[0, 1, 5, 7, 10] },
    FlReferenceScale { name: "Other Locrian Super", intervals: &[0, 1, 3, 4, 6, 8, 10] },
    FlReferenceScale { name: "Other Locrian", intervals: &[0, 1, 3, 5, 6, 8, 10] },
    FlReferenceScale { name: "Other Lydian", intervals: &[0, 2, 4, 6, 7, 9, 11] },
    FlReferenceScale { name: "Other Mixolydian", intervals: &[0, 2, 4, 5, 7, 9, 10] },
    FlReferenceScale { name: "Other Neapolitan", intervals: &[0, 1, 3, 5, 7, 9, 11] },
    FlReferenceScale { name: "Other Phrygian Dominant", intervals: &[0, 1, 4, 5, 7, 8, 10] },
    FlReferenceScale { name: "Other Phrygian", intervals: &[0, 1, 3, 5, 7, 8, 10] },
    FlReferenceScale { name: "Other Piongio", intervals: &[0, 2, 5, 7, 9, 10] },
    FlReferenceScale { name: "Other Prometheus", intervals: &[0, 2, 4, 6, 9, 10] },
    FlReferenceScale { name: "Other Whole Tone", intervals: &[0, 2, 4, 6, 8, 10] },
];

// LYNX's own scale list (NoteTools.cpp's scales()), kept here as a documented local view: the
// 9-entry list the Piano roll's scale snap uses. FL's reference-scale side is complete below.
pub struct LynxScale {
    pub name: &'static str,
    pub intervals: &'static [i32],
}

pub const LYNX_SCALES: &[LynxScale] = &[
    LynxScale { name: "No scale", intervals: &[] },
    LynxScale { name: "Major", intervals: &[0, 2, 4, 5, 7, 9, 11] },
    LynxScale { name: "Natural minor", intervals: &[0, 2, 3, 5, 7, 8, 10] },
    LynxScale { name: "Harmonic minor", intervals: &[0, 2, 3, 5, 7, 8, 11] },
    LynxScale { name: "Major pentatonic", intervals: &[0, 2, 4, 7, 9] },
    LynxScale { name: "Minor pentatonic", intervals: &[0, 3, 5, 7, 10] },
    LynxScale { name: "Blues", intervals: &[0, 3, 5, 6, 7, 10] },
    LynxScale { name: "Dorian", intervals: &[0, 2, 3, 5, 7, 9, 10] },
    LynxScale { name: "Phrygian", intervals: &[0, 1, 3, 5, 7, 8, 10] },
];

// The LYNX scale index with the same degrees as FL's reference scale `fl_index`; 0 = none.
pub fn scale_for_fl_reference(fl_index: i32) -> i32 {
    if !valid_fl_scale(fl_index) {
        return 0;
    }
    let wanted = FL_REFERENCE_SCALES[fl_index as usize].intervals;
    for (i, s) in LYNX_SCALES.iter().enumerate().skip(1) {
        if s.intervals == wanted {
            return i as i32;
        }
    }
    0
}

// ProjectKey.h's lynxScale.
pub fn lynx_scale(key: Key) -> i32 {
    scale_for_fl_reference(key.fl_scale)
}

pub fn valid_fl_scale(fl_scale: i32) -> bool {
    fl_scale >= 0 && fl_scale < FL_REFERENCE_SCALES.len() as i32
}

pub fn intervals(key: Key) -> &'static [i32] {
    if valid_fl_scale(key.fl_scale) { FL_REFERENCE_SCALES[key.fl_scale as usize].intervals } else { &[] }
}

pub fn is_minor(key: Key) -> bool {
    let d = intervals(key);
    d.contains(&3) && !d.contains(&4)
}

pub fn contains(key: Key, midi_key: i32) -> bool {
    // (i64: midi_key - root overflows i32 at the extremes; the degree is the same for every in-range key)
    let degree = (midi_key as i64 - key.root as i64).rem_euclid(12) as i32;
    intervals(key).contains(&degree)
}

pub fn root_name(root: i32) -> String {
    const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    NAMES[(((root % 12) + 12) % 12) as usize].to_string()
}

pub fn name(key: Key) -> String {
    if valid_fl_scale(key.fl_scale) {
        format!("{} {}", root_name(key.root), FL_REFERENCE_SCALES[key.fl_scale as usize].name)
    } else {
        String::new()
    }
}

// --- the project key (ProjectKey.h) ---------------------------------------------------------------

pub fn project_key_get(song: &Song) -> Option<Key> {
    let h = song.scale_highlight;
    if !valid_fl_scale(h.scale) {
        return None;
    }
    Some(Key { root: h.root.clamp(0, 11), fl_scale: h.scale })
}

pub fn project_key_set(song: &mut Song, key: Option<Key>) {
    match key {
        Some(k) if valid_fl_scale(k.fl_scale) => {
            song.scale_highlight = ScaleHighlight { scale: k.fl_scale, root: ((k.root % 12) + 12) % 12 }
        }
        _ => song.scale_highlight = ScaleHighlight { scale: NO_SCALE, root: 0 },
    }
    retune_followers(song);
}

// --- key markers (KeyRegions.h) ------------------------------------------------------------------

pub fn is_key_marker(m: &Marker) -> bool {
    m.action == Marker::KEY_SCALE
}

pub fn key_of(m: &Marker) -> Option<Key> {
    if !is_key_marker(m) || !valid_fl_scale(m.key_fl_scale) {
        return None;
    }
    Some(Key { root: ((m.key_root % 12) + 12) % 12, fl_scale: m.key_fl_scale })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StateKind {
    Editor,
    None,
    Key,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct State {
    pub kind: StateKind,
    pub value: Key,
}

impl Default for State {
    fn default() -> Self {
        Self { kind: StateKind::Editor, value: Key { root: 0, fl_scale: 0 } }
    }
}

pub fn state_of(m: &Marker) -> State {
    if let Some(k) = key_of(m) {
        return State { kind: StateKind::Key, value: k };
    }
    State { kind: if m.key_fl_scale == NO_SCALE { StateKind::None } else { StateKind::Editor }, value: Key { root: 0, fl_scale: 0 } }
}

pub fn state_name(s: State) -> String {
    match s.kind {
        StateKind::Key => name(s.value),
        StateKind::None => "Black notes".to_string(),
        StateKind::Editor => "Default".to_string(),
    }
}

pub fn set_state(m: &mut Marker, s: State) {
    let old_name = if is_key_marker(m) { state_name(state_of(m)) } else { String::new() };
    let renamed = m.name.is_empty() || m.name == old_name;
    m.action = Marker::KEY_SCALE;
    m.numerator = 0;
    m.key_root = if s.kind == StateKind::Key { s.value.root } else { 0 };
    m.key_fl_scale = match s.kind {
        StateKind::Key => s.value.fl_scale,
        StateKind::None => NO_SCALE,
        StateKind::Editor => DEFAULT_SCALE,
    };
    if renamed {
        m.name = state_name(s);
    }
}

pub fn key_marker(tick: i64, s: State) -> Marker {
    let mut m = Marker { tick: tick.max(0), ..Default::default() };
    set_state(&mut m, s);
    m
}

pub fn marker_index_at(p: &Pattern, tick: i64) -> Option<usize> {
    let mut found: Option<usize> = None;
    for (i, m) in p.markers.iter().enumerate() {
        if is_key_marker(m) && m.tick <= tick {
            if found.is_none() || m.tick >= p.markers[found.unwrap()].tick {
                found = Some(i);
            }
        }
    }
    found
}

pub fn state_at(p: &Pattern, tick: i64) -> State {
    state_at_markers(&p.markers, tick)
}

// The same for any marker list (KeyRegions.h's vector<Marker> overload).
pub fn state_at_markers(markers: &[Marker], tick: i64) -> State {
    let mut found: Option<usize> = None;
    for (i, m) in markers.iter().enumerate() {
        if is_key_marker(m) && m.tick <= tick {
            if found.is_none() || m.tick >= markers[found.unwrap()].tick {
                found = Some(i);
            }
        }
    }
    found.map_or_else(State::default, |i| state_of(&markers[i]))
}

pub fn sort_markers_by_tick(markers: &mut [Marker]) {
    markers.sort_by_key(|m| m.tick); // stable
}

// Add key marker on a plain marker list (KeyRegions.h's second addKeyMarker).
pub fn add_key_marker_to(markers: &mut Vec<Marker>, tick: i64, s: State) -> i32 {
    let tick = tick.max(0);
    for i in 0..markers.len() {
        if is_key_marker(&markers[i]) && markers[i].tick == tick {
            set_state(&mut markers[i], s);
            return i as i32;
        }
    }
    let m = key_marker(tick, s);
    markers.push(m.clone());
    sort_markers_by_tick(markers);
    for i in (0..markers.len()).rev() {
        if markers[i] == m {
            return i as i32;
        }
    }
    -1
}

pub fn has_key_markers(p: &Pattern) -> bool {
    p.markers.iter().any(is_key_marker)
}

pub fn add_key_marker(p: &mut Pattern, tick: i64, s: State) -> i32 {
    let tick = tick.max(0);
    for i in 0..p.markers.len() {
        if is_key_marker(&p.markers[i]) && p.markers[i].tick == tick {
            set_state(&mut p.markers[i], s);
            return i as i32;
        }
    }
    let m = key_marker(tick, s);
    p.markers.push(m.clone());
    p.markers.sort_by_key(|x| x.tick); // stable
    for i in (0..p.markers.len()).rev() {
        if p.markers[i] == m {
            return i as i32;
        }
    }
    -1
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub from: i64,
    pub to: i64,
    pub state: State,
}

pub fn spans(p: &Pattern, end: i64) -> Vec<Span> {
    let mut cuts: Vec<(i64, State)> = Vec::new();
    for m in &p.markers {
        if is_key_marker(m) && m.tick < end {
            if let Some(last) = cuts.last_mut() {
                if last.0 == m.tick {
                    last.1 = state_of(m);
                    continue;
                }
            }
            cuts.push((m.tick, state_of(m)));
        }
    }
    cuts.sort_by_key(|x| x.0); // stable
    let mut out = Vec::new();
    let mut at = 0i64;
    let mut now = State::default();
    for (tick, state) in cuts {
        if tick > at {
            out.push(Span { from: at, to: tick, state: now });
        }
        at = at.max(tick);
        now = state;
    }
    out.push(Span { from: at, to: at.max(end), state: now });
    out
}

pub fn key_changes(p: &Pattern, base: Option<Key>, end: i64) -> Vec<(i64, Key)> {
    let mut out: Vec<(i64, Key)> = Vec::new();
    for span in spans(p, end.max(1)) {
        let key = match span.state.kind {
            StateKind::Key => Some(span.state.value),
            StateKind::Editor => base,
            StateKind::None => None,
        };
        if let Some(k) = key {
            if out.last().is_none_or(|(_, last)| *last != k) {
                out.push((span.from, k));
            }
        }
    }
    out
}

pub fn song_key_markers(song: &Song) -> Vec<Marker> {
    let mut out = Vec::new();
    let pattern_clips = song.mode == PlayMode::Song && song.playlist.iter().any(|c| c.kind == ClipKind::Pattern);
    if !pattern_clips {
        if song.current_pattern >= 0 && song.current_pattern < song.patterns.len() as i32 {
            for m in &song.patterns[song.current_pattern as usize].markers {
                if is_key_marker(m) {
                    out.push(m.clone());
                }
            }
        }
        return out;
    }
    for c in song.playlist.iter() {
        if c.kind != ClipKind::Pattern || c.muted || c.length <= 0 || c.pattern < 0 || c.pattern >= song.patterns.len() as i32 {
            continue;
        }
        let p = &song.patterns[c.pattern as usize];
        if !has_key_markers(p) {
            continue;
        }
        if let Some(i) = marker_index_at(p, c.offset) {
            if p.markers[i].tick < c.offset {
                let mut m = p.markers[i].clone();
                m.tick = c.start;
                out.push(m);
            }
        }
        for m in &p.markers {
            if is_key_marker(m) && m.tick >= c.offset && m.tick < c.offset + c.length {
                let mut m = m.clone();
                m.tick = c.start + (m.tick - c.offset);
                out.push(m);
            }
        }
    }
    out
}

// --- MIDI key signatures ------------------------------------------------------------------------

pub fn fl_scale_named(name: &str) -> i32 {
    FL_REFERENCE_SCALES.iter().position(|s| s.name == name).map_or(-1, |i| i as i32)
}

pub fn major_scale() -> i32 {
    fl_scale_named("Major (Ionian)")
}

pub fn minor_scale() -> i32 {
    fl_scale_named("Minor Natural (Aeolian)")
}

pub fn fifths_of_major(root: i32) -> i32 {
    let f = (((root % 12) + 12) % 12) * 7 % 12;
    if f > 6 { f - 12 } else { f }
}

pub fn midi_signature(k: Key) -> (i32, i32) {
    let steps = intervals(k);
    let minor = is_minor(k);
    if steps.len() == 7 {
        for parent in 0..12 {
            let major = Key { root: parent, fl_scale: major_scale() };
            if steps.iter().all(|d| contains(major, k.root + d)) {
                return (fifths_of_major(parent), minor as i32);
            }
        }
    }
    (fifths_of_major(if minor { k.root + 3 } else { k.root }), minor as i32)
}

pub fn key_from_midi_signature(sharps: i32, minor: bool) -> Key {
    let sharps = sharps.clamp(-7, 7);
    let major = ((sharps * 7) % 12 + 12) % 12;
    if minor { Key { root: (major + 9) % 12, fl_scale: minor_scale() } } else { Key { root: major, fl_scale: major_scale() } }
}

pub fn midi_key_text(k: Key) -> String {
    format!("Key: {}", name(k))
}

pub fn key_from_midi_text(text: &str) -> Option<Key> {
    let rest = text.strip_prefix("Key: ")?;
    for root in 0..12 {
        let prefix = format!("{} ", root_name(root));
        if let Some(scale_name) = rest.strip_prefix(&prefix) {
            let scale = fl_scale_named(scale_name);
            if scale >= 0 {
                return Some(Key { root, fl_scale: scale });
            }
        }
    }
    None
}

// --- key regions over a selection (LYNX extra) -------------------------------------------------

// The key `s` over [from, to) only. The key markers inside go, a key marker at `from` sets `s`, and at
// `to` one brings back what applied there before (unless a key marker is already at `to`, or `s`
// already applied there).
pub fn add_key_region(p: &mut Pattern, from: i64, to: i64, s: State) {
    let from = from.max(0);
    if to <= from {
        add_key_marker(p, from, s);
        return;
    }
    let after = state_at(p, to);
    let marker_at_end = p.markers.iter().any(|m| is_key_marker(m) && m.tick == to);
    p.markers.retain(|m| !(is_key_marker(m) && m.tick > from && m.tick < to));
    add_key_marker(p, from, s);
    if !marker_at_end && after != s {
        add_key_marker(p, to, after);
    }
}

// --- the scale degrees in force -----------------------------------------------------------------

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
        let d = (midi_key as i64 - self.root as i64).rem_euclid(12) as i32;
        self.steps.contains(&d)
    }
}

pub fn degrees_of(k: Key) -> Degrees {
    Degrees { root: k.root, steps: intervals(k).to_vec() }
}

// --- FL's .flp fields ---------------------------------------------------------------------------

pub fn fl_out_of_scale_mask(k: Key) -> i32 {
    let mut mask = 0;
    for pc in 0..12 {
        if !contains(k, pc) {
            mask |= 1 << (11 - pc);
        }
    }
    mask
}

// The key of an FL key marker: its scale index when the mask agrees (or there is no mask), else the
// first scale of FL's list with that root and mask; None when neither (Default / Black notes /
// unknown).
pub fn key_from_fl(root: i32, fl_scale: i32, mask: i32) -> Option<Key> {
    let root = ((root % 12) + 12) % 12;
    if valid_fl_scale(fl_scale) && (mask <= 0 || fl_out_of_scale_mask(Key { root, fl_scale }) == mask) {
        return Some(Key { root, fl_scale });
    }
    if mask > 0 {
        for s in 0..FL_REFERENCE_SCALES.len() as i32 {
            if fl_out_of_scale_mask(Key { root, fl_scale: s }) == mask {
                return Some(Key { root, fl_scale: s });
            }
        }
    }
    None
}

// --- the Key menu ------------------------------------------------------------------------------

pub fn short_scale_name(fl_scale: i32) -> String {
    if !valid_fl_scale(fl_scale) {
        return String::new();
    }
    const SHORT: [(&str, &str); 10] = [
        ("Major (Ionian)", "major"),
        ("Minor Natural (Aeolian)", "minor"),
        ("Major Pentatonic", "major pentatonic"),
        ("Minor Pentatonic", "minor pentatonic"),
        ("Other Blues", "blues"),
        ("Minor Harmonic", "harmonic minor"),
        ("Other Dorian", "Dorian"),
        ("Other Mixolydian", "Mixolydian"),
        ("Other Phrygian", "Phrygian"),
        ("Other Lydian", "Lydian"),
    ];
    let full = FL_REFERENCE_SCALES[fl_scale as usize].name;
    for (name, short) in SHORT {
        if full == name {
            return short.to_string();
        }
    }
    full.to_string()
}

// The Key menu's order: the common scales first, then the rest of FL's list in its own order.
pub fn common_first() -> Vec<i32> {
    const WANTED: [&str; 10] = [
        "Major (Ionian)",
        "Minor Natural (Aeolian)",
        "Major Pentatonic",
        "Minor Pentatonic",
        "Other Blues",
        "Minor Harmonic",
        "Other Dorian",
        "Other Mixolydian",
        "Other Phrygian",
        "Other Lydian",
    ];
    let mut out = Vec::new();
    for wanted in WANTED {
        if let Some(i) = FL_REFERENCE_SCALES.iter().position(|s| s.name == wanted) {
            out.push(i as i32);
        }
    }
    for i in 0..FL_REFERENCE_SCALES.len() as i32 {
        if !out.contains(&i) {
            out.push(i);
        }
    }
    out
}

// --- "Guess from notes" for the project key (KeyGuess.h) --------------------------------------
// A pitch-class histogram of every pattern note, weighted by length, scored against each common
// scale on each of the 12 roots: the share of the notes in the scale, plus a bonus for the notes
// on the root and its fifth. Percussion is left out: a channel that only ever plays one key is a
// drum sound, not a pitch. Reads the song and changes nothing.

// How many of the common scales are tried (Major, Minor, the pentatonics, Blues, Harmonic minor,
// Dorian, Mixolydian, Phrygian, Lydian: the ten the Key menu lists first).
pub const COMMON_SCALES: i32 = 10;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeyGuessCandidate {
    pub key: Key,
    pub score: f32,
    pub notes_in_scale: i32, // pitched notes whose key is in the scale
    pub notes: i32,          // pitched notes counted
}

// The channels whose notes count: those with at least two different keys over the whole song.
pub fn pitched_channels(song: &Song) -> Vec<bool> {
    let mut keys: Vec<Vec<i32>> = vec![Vec::new(); song.channels.size()];
    for p in &song.patterns {
        for n in p.notes.iter() {
            if n.channel >= 0 && (n.channel as usize) < keys.len() && keys[n.channel as usize].len() < 2 {
                let seen = &mut keys[n.channel as usize];
                if !seen.contains(&n.key) {
                    seen.push(n.key);
                }
            }
        }
    }
    keys.iter().map(|k| k.len() >= 2).collect()
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct KeyHistogram {
    pub weight: [f64; 12], // note length in ticks per pitch class
    pub keys: Vec<i32>,     // every pitched, unmuted note's key
    pub total: f64,
}

impl KeyHistogram {
    // The best `count` keys for the histogram, best first. Empty when there is no pitched note.
    pub fn guess(&self, count: i32) -> Vec<KeyGuessCandidate> {
        let mut all = Vec::new();
        if self.total <= 0.0 {
            return all;
        }
        let order = common_first();
        let scales = COMMON_SCALES.min(order.len() as i32);
        for s in 0..scales {
            let fl_scale = order[s as usize];
            for root in 0..12 {
                let key = Key { root, fl_scale };
                let degrees = intervals(key);
                let mut inside = 0.0;
                for d in degrees {
                    inside += self.weight[((root + d) % 12) as usize];
                }
                let has_fifth = degrees.contains(&7);
                let tonic = self.weight[root as usize] + if has_fifth { 0.5 * self.weight[((root + 7) % 12) as usize] } else { 0.0 };
                // in-scale share first; the tonic decides between scales with the same notes; a hair for the menu's order
                let score = (inside / self.total + 0.3 * tonic / self.total - 0.0001 * s as f64) as f32;
                let mut notes_in_scale = 0;
                for k in &self.keys {
                    if contains(key, *k) {
                        notes_in_scale += 1;
                    }
                }
                all.push(KeyGuessCandidate { key, score, notes_in_scale, notes: self.keys.len() as i32 });
            }
        }
        all.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal));
        all.truncate(count.max(0) as usize);
        all
    }
}

pub fn key_histogram(song: &Song) -> KeyHistogram {
    let mut h = KeyHistogram::default();
    let pitched = pitched_channels(song);
    for p in &song.patterns {
        for n in p.notes.iter() {
            if n.muted || n.channel < 0 || n.channel >= pitched.len() as i32 || !pitched[n.channel as usize] {
                continue;
            }
            let w = n.length.max(1) as f64;
            h.weight[n.key.rem_euclid(12) as usize] += w;
            h.total += w;
            h.keys.push(n.key);
        }
    }
    h
}

pub fn guess_key(song: &Song, count: i32) -> Vec<KeyGuessCandidate> {
    key_histogram(song).guess(count)
}

// --- the grid clip's key -----------------------------------------------------------------------

pub fn clip_scale(slot: &lynx_core::song::project::ClipGridSlot, song: &Song) -> Option<Key> {
    if !slot.own_scale {
        return project_key_get(song);
    }
    if !valid_fl_scale(slot.scale_index as i32) {
        return None;
    }
    Some(Key { root: (slot.scale_root as i32).clamp(0, 11), fl_scale: slot.scale_index as i32 })
}

pub fn clip_key(slot: &lynx_core::song::project::ClipGridSlot, song: &Song) -> Option<Key> {
    if slot.scale_on { clip_scale(slot, song) } else { None }
}

// The semitones (−6 … +5) that move a loop in `loop_root` (major, or minor) to the project's key.
pub fn loop_shift(loop_root: i32, loop_minor: bool, project: Key) -> i32 {
    let from = ((loop_root + if loop_minor { 3 } else { 0 }) % 12 + 12) % 12;
    let to = ((project.root + if is_minor(project) { 3 } else { 0 }) % 12 + 12) % 12;
    let d = ((to - from) % 12 + 12) % 12;
    if d >= 6 { d - 12 } else { d }
}

// Moves one audio clip that follows the key to the project's key (in the clip's pitch, keeping the
// user's own pitch on top).
pub fn retune_clip(c: &mut Clip, channels: &[ChannelDef], project: Option<Key>) {
    if c.kind != ClipKind::Audio {
        return;
    }
    let mut target = 0;
    if c.follow_key && project.is_some() && c.channel >= 0 && c.channel < channels.len() as i32 {
        let s = &channels[c.channel as usize].sampler;
        if s.loop_key_root >= 0 {
            target = loop_shift(s.loop_key_root, s.loop_key_minor, project.unwrap());
        }
    }
    if target == c.key_shift as i32 {
        return;
    }
    let own = c.pitch - c.key_shift as f32;
    c.pitch = (own + target as f32).clamp(-12.0, 12.0);
    c.key_shift = (c.pitch - own).round() as i8;
}

// Every clip list (each arrangement, the clip grid, the stored track versions), as ProjectKey.h does.
pub fn retune_followers(song: &mut Song) {
    let project = project_key_get(song);
    let current = song.current_arrangement;
    let Song { playlist, arrangements, clip_grid, playlist_tracks, channels, .. } = song;
    for c in playlist.edit() {
        retune_clip(c, channels.as_slice(), project);
    }
    for (i, a) in arrangements.iter_mut().enumerate() {
        if i as i32 != current {
            for c in a.clips.edit() {
                retune_clip(c, channels.as_slice(), project);
            }
        }
    }
    if let Some(grid) = clip_grid {
        for c in &mut grid.clips {
            retune_clip(c, channels.as_slice(), project);
        }
    }
    for t in playlist_tracks.iter_mut() {
        let active = t.active_version;
        for (v, version) in t.versions.iter_mut().enumerate() {
            if v as i32 != active {
                for c in &mut version.clips {
                    retune_clip(c, channels.as_slice(), project);
                }
            }
        }
    }
}

// --- .flp key markers (FlpImport / FlpExport) ---------------------------------------------------

// FL's scale index <-> LYNX's (NoteTools.h flMenuScaleIndex): three pairs are listed in another
// order in each.
pub fn fl_menu_scale_index(index: i32) -> i32 {
    match index {
        17 => 18,
        18 => 17,
        27 => 28,
        28 => 27,
        32 => 33,
        33 => 32,
        other => other,
    }
}

// One .flp time marker as the MIDI / key-region Marker (FlpImport's importMarker).
pub fn marker_from_flp(m: &lynx_formats::flp::TimeMarker, file_ppq: i64) -> Marker {
    let file_ppq = if file_ppq > 0 { file_ppq } else { 96 };
    let mut marker = Marker {
        tick: m.position as i64 * PPQ as i64 / file_ppq,
        name: m.name.trim_matches(' ').to_string(),
        ..Default::default()
    };
    if m.marker_type != 8 && m.marker_type > 0 && m.marker_type < 256 {
        marker.action = m.marker_type;
    }
    if m.marker_type == 8 && (1..=32).contains(&m.numerator) && (1..=32).contains(&m.denominator) {
        marker.numerator = m.numerator;
        marker.denominator = m.denominator;
    }
    if m.marker_type == Marker::KEY_SCALE {
        if let Some(key) = key_from_fl(m.key_root, fl_menu_scale_index(m.key_scale), m.key_mask) {
            marker.key_root = key.root;
            marker.key_fl_scale = key.fl_scale;
        } else {
            marker.key_fl_scale = if m.key_scale == -1 { DEFAULT_SCALE } else { NO_SCALE };
        }
    }
    marker
}

pub fn pattern_markers_from_flp(project: &lynx_formats::flp::Project, pattern_index: i32) -> Vec<Marker> {
    let ppq = project.header.ppq as i64;
    project
        .patterns
        .iter()
        .find(|p| p.index == pattern_index)
        .map(|p| p.markers.iter().map(|m| marker_from_flp(m, ppq)).collect())
        .unwrap_or_default()
}

pub fn arrangement_markers_from_flp(project: &lynx_formats::flp::Project, arrangement_index: i32) -> Vec<Marker> {
    let ppq = project.header.ppq as i64;
    project
        .arrangements
        .iter()
        .find(|a| a.index == arrangement_index)
        .map(|a| a.markers.iter().map(|m| marker_from_flp(m, ppq)).collect())
        .unwrap_or_default()
}

// The project's key (.flp 0xF3), as FlpImport reads it.
pub fn project_key_from_flp(project: &lynx_formats::flp::Project) -> Option<Key> {
    if !project.has_scale_highlight {
        return None;
    }
    let scale = if (-3..256).contains(&project.scale_highlight) { fl_menu_scale_index(project.scale_highlight) } else { NO_SCALE };
    if !valid_fl_scale(scale) {
        return None;
    }
    Some(Key { root: project.scale_root.clamp(0, 11), fl_scale: scale })
}

// --- the Chord stamp's "Scale degree chord" ----------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DegreeSize {
    Triad,
    Sixth,
    Seventh,
    Ninth,
}

// The clicked key's chord in `scale`: the key snapped to the nearest degree (a tie goes down), then
// every other degree above it. Keys relative to the snapped root, root position first; the root is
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
    let rel = (root_key as i64 - scale.root as i64).rem_euclid(12) as i32;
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
    out.sort();
    out.dedup();
    let inversion = inversion.clamp(0, out.len() as i32 - 1);
    for _ in 0..inversion {
        let first = out.remove(0);
        out.push(first + 12);
    }
    (out, root_key)
}

// Whether a scale's chords are spelled with flats: its key signature has flats.
pub fn prefers_flats(d: &Degrees) -> bool {
    if !d.valid() {
        return false;
    }
    let has = |v: i32| d.steps.contains(&v);
    let minor = has(3) && !has(4);
    if d.steps.len() == 7 {
        for parent in 0..12 {
            let major = Key { root: parent, fl_scale: major_scale() };
            if d.steps.iter().all(|s| contains(major, d.root + s)) {
                return fifths_of_major(parent) < 0;
            }
        }
    }
    fifths_of_major(if minor { d.root + 3 } else { d.root }) < 0
}

// The roman numeral of the degree chord (I, ii, iii°…), for the hint and the ghost's label.
pub fn degree_numeral(scale: &Degrees, root_key: i32, chord_keys: &[i32], size: DegreeSize) -> String {
    const UPPER: [&str; 7] = ["I", "II", "III", "IV", "V", "VI", "VII"];
    if !scale.valid() || chord_keys.is_empty() {
        return String::new();
    }
    let rel = (root_key as i64 - scale.root as i64).rem_euclid(12) as i32;
    let mut degree = 0;
    for i in 0..scale.steps.len() {
        if scale.steps[i] == rel {
            degree = i;
        }
    }
    let pcs: Vec<i32> = chord_keys.iter().map(|k| (*k as i64 - root_key as i64).rem_euclid(12) as i32).collect();
    let has = |v: i32| pcs.contains(&v);
    let minor_third = has(3) && !has(4);
    let dim = minor_third && has(6) && !has(7);
    let aug = has(4) && has(8) && !has(7);
    let mut s = if degree < 7 { UPPER[degree].to_string() } else { (degree + 1).to_string() };
    if minor_third {
        s = s.chars().map(|c| if c.is_ascii_uppercase() { c.to_ascii_lowercase() } else { c }).collect();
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

// --- the ruler's key menu and the Chord stamp's ghost (state only; the UI draws them) -----------

// One item of FL's key menu (Root note | Scale).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyMenuItem {
    pub label: String,
    pub selected: bool,
    pub state: State,
    pub separator_before: bool,
}

// The state of FL's key menu for a key marker (or for Add key marker): both sections, their
// selection and what picking an item sets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyMenu {
    pub root: i32,
    pub scale: i32,
    pub current: State,
    pub roots: Vec<KeyMenuItem>,
    pub scales: Vec<KeyMenuItem>,
}

pub fn key_choice_menu(current: State, tonic: i32) -> KeyMenu {
    let is_key = current.kind == StateKind::Key;
    let root = if is_key { current.value.root } else { tonic.max(0) };
    let scale = if is_key { current.value.fl_scale } else { major_scale() };
    let mut roots = Vec::new();
    for r in 0..12 {
        roots.push(KeyMenuItem {
            label: lynx_core::notenames::pitch_name_current(r),
            selected: is_key && root == r,
            state: State { kind: StateKind::Key, value: Key { root: r, fl_scale: scale } },
            separator_before: false,
        });
    }
    let mut scales = vec![
        KeyMenuItem { label: "Default".to_string(), selected: current.kind == StateKind::Editor, state: State::default(), separator_before: false },
        KeyMenuItem {
            label: "Black notes".to_string(),
            selected: current.kind == StateKind::None,
            state: State { kind: StateKind::None, value: Key { root: 0, fl_scale: 0 } },
            separator_before: false,
        },
    ];
    for k in 0..FL_REFERENCE_SCALES.len() as i32 {
        let i = fl_menu_scale_index(k);
        scales.push(KeyMenuItem {
            label: FL_REFERENCE_SCALES[i as usize].name.to_string(),
            selected: is_key && scale == i,
            state: State { kind: StateKind::Key, value: Key { root, fl_scale: i } },
            separator_before: k == 0,
        });
    }
    KeyMenu { root, scale, current, roots, scales }
}

// The ghost of the chord a click would write with the Scale degree chord stamp.
#[derive(Clone, Debug, PartialEq)]
pub struct DegreeGhost {
    pub tick: i64,
    pub length: i64,
    pub keys: Vec<i32>,
    pub label: String,
    pub flats: bool,
}

impl Default for DegreeGhost {
    fn default() -> Self {
        Self { tick: -1, length: 0, keys: Vec::new(), label: String::new(), flats: false }
    }
}

pub fn degree_ghost(
    tick: i64,
    length: i64,
    clicked: i32,
    scale: Option<&Degrees>,
    size: DegreeSize,
    inversion: i32,
    detected: Option<&str>,
    current_flats: bool,
) -> DegreeGhost {
    let mut ghost = DegreeGhost { tick: tick.max(0), length, ..Default::default() };
    let mut add = |k: i32| {
        if (0..128).contains(&k) && !ghost.keys.contains(&k) {
            ghost.keys.push(k);
        }
    };
    match scale.filter(|s| s.valid()) {
        None => {
            add(clicked);
            ghost.label = "No key here: add a key marker (Time markers) or choose a scale".to_string();
        }
        Some(scale) => {
            ghost.flats = current_flats || prefers_flats(scale);
            let (chord, root) = diatonic_chord(scale, clicked, size, inversion);
            if chord.is_empty() {
                add(clicked);
            } else {
                let root_at = chord.iter().find(|i| ((**i % 12) + 12) % 12 == 0).copied().unwrap_or(0);
                add(root + root_at);
                for i in chord {
                    add(root + i);
                }
            }
            let numeral = degree_numeral(scale, root, &ghost.keys, size);
            ghost.label = match detected {
                Some(name) => format!("{numeral}  \u{00B7}  {name}"),
                None => numeral,
            };
        }
    }
    ghost
}

// --- the key menu / degree stamp actions --------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyAction {
    SelectRoot(i32),
    SelectScale(State),
    ToggleSnap,
    ApplyToSelection { from: i64, to: i64 },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyActionState {
    pub current: State,
    pub tonic: i32,
    pub snap: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct KeyActionOutcome {
    pub changed: bool,
    pub marker: Option<i32>,
    pub region: Option<(i64, i64)>,
    pub snapped: i32,
}

fn normalized_state(mut s: State) -> State {
    if s.kind == StateKind::Key {
        s.value.root = ((s.value.root % 12) + 12) % 12;
        if !valid_fl_scale(s.value.fl_scale) {
            s.value.fl_scale = major_scale();
        }
    } else {
        s.value = Key { root: 0, fl_scale: 0 };
    }
    s
}

impl KeyActionState {
    pub fn new(current: State, tonic: i32) -> Self {
        Self { current: normalized_state(current), tonic, snap: false }
    }

    pub fn menu(&self) -> KeyMenu {
        key_choice_menu(self.current, self.tonic)
    }

    // Applies one menu / stamp action. ApplyToSelection writes a key region (or one marker when
    // empty) and, with the snap toggle on and a key set, snaps the notes in that range.
    pub fn dispatch(&mut self, action: KeyAction, pattern: &mut Pattern) -> KeyActionOutcome {
        let mut out = KeyActionOutcome::default();
        match action {
            KeyAction::SelectRoot(root) => {
                let root = ((root % 12) + 12) % 12;
                let old = self.current;
                self.current = if old.kind == StateKind::Key {
                    State { kind: StateKind::Key, value: Key { root, fl_scale: old.value.fl_scale } }
                } else {
                    State { kind: StateKind::Key, value: Key { root, fl_scale: major_scale() } }
                };
                self.tonic = root;
                out.changed = self.current != old;
            }
            KeyAction::SelectScale(s) => {
                let s = normalized_state(s);
                out.changed = s != self.current;
                self.current = s;
            }
            KeyAction::ToggleSnap => {
                self.snap = !self.snap;
                out.changed = true;
            }
            KeyAction::ApplyToSelection { from, to } => {
                let from = from.max(0);
                let to = to.max(from);
                if to > from {
                    add_key_region(pattern, from, to, self.current);
                    out.region = Some((from, to));
                } else {
                    out.marker = Some(add_key_marker(pattern, from, self.current));
                }
                out.changed = true;
                if self.snap && self.current.kind == StateKind::Key {
                    let scale = lynx_scale(self.current.value);
                    if scale > 0 {
                        let end = if to > from { to } else { from + 1 };
                        for n in pattern.notes.edit() {
                            if n.start >= from && n.start < end {
                                n.key = crate::notetools::snap_to_scale(n.key, self.current.value.root, scale);
                                out.snapped += 1;
                            }
                        }
                    }
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod ruler_and_ghost_tests {
    use super::*;

    #[test]
    fn key_menu_state() {
        let dorian = State { kind: StateKind::Key, value: Key { root: 2, fl_scale: fl_scale_named("Other Dorian") } };
        let menu = key_choice_menu(dorian, 0);
        assert_eq!((menu.root, menu.scale), (2, fl_scale_named("Other Dorian")));
        assert_eq!(menu.roots.len(), 12);
        assert!(menu.roots[2].selected);
        assert!(!menu.roots[0].selected);
        assert_eq!(menu.roots[5].state.value, Key { root: 5, fl_scale: fl_scale_named("Other Dorian") });
        assert_eq!(menu.scales.len(), 2 + FL_REFERENCE_SCALES.len());
        assert_eq!(menu.scales[0].state.kind, StateKind::Editor);
        assert_eq!(menu.scales[1].state.kind, StateKind::None);
        assert!(menu.scales[2].separator_before);
        assert!(!menu.scales[3].separator_before);
        assert_eq!(menu.scales[2].label, "Major (Ionian)");
        let selected = menu.scales.iter().find(|m| m.selected).unwrap();
        assert_eq!(selected.label, "Other Dorian");

        let none = key_choice_menu(State::default(), -1);
        assert_eq!((none.root, none.scale), (0, major_scale()));
        assert!(none.roots.iter().all(|m| !m.selected));
        assert!(none.scales[0].selected);
        assert_eq!(none.scales[0].state, State::default());
    }

    #[test]
    fn degree_ghost_state() {
        let c = degrees_of(Key { root: 0, fl_scale: major_scale() });
        let g = degree_ghost(100, 240, 60, Some(&c), DegreeSize::Triad, 0, Some("C major"), false);
        assert_eq!((g.tick, g.length), (100, 240));
        assert_eq!(g.keys, vec![60, 64, 67]);
        assert_eq!(g.label, "I  \u{00B7}  C major");
        assert!(!g.flats);

        let minor = degrees_of(Key { root: 0, fl_scale: minor_scale() });
        assert!(degree_ghost(0, 0, 60, Some(&minor), DegreeSize::Triad, 0, None, false).flats);

        let no_key = degree_ghost(0, 0, 61, None, DegreeSize::Triad, 0, None, false);
        assert_eq!(no_key.keys, vec![61]);
        assert_eq!(no_key.label, "No key here: add a key marker (Time markers) or choose a scale");
        assert_eq!(DegreeGhost::default().tick, -1);

        let seventh = degree_ghost(0, 0, 62, Some(&c), DegreeSize::Seventh, 0, None, false);
        assert_eq!(seventh.keys, vec![62, 65, 69, 72]);
        assert_eq!(seventh.label, "ii7");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::meter::PPQ;

    // KeyRegions190nuTests.inc: keys190nu_midi_signatures
    #[test]
    fn midi_signatures() {
        let major = Key { root: 0, fl_scale: major_scale() };
        let minor = Key { root: 9, fl_scale: minor_scale() };
        assert_eq!(midi_signature(major), (0, 0));
        assert_eq!(midi_signature(minor), (0, 1));
        assert_eq!(midi_signature(Key { root: 7, fl_scale: major_scale() }), (1, 0));
        assert_eq!(midi_signature(Key { root: 6, fl_scale: major_scale() }), (6, 0));
        assert_eq!(midi_signature(Key { root: 5, fl_scale: major_scale() }), (-1, 0));
        assert_eq!(midi_signature(Key { root: 2, fl_scale: fl_scale_named("Other Dorian") }), (0, 1));
        assert_eq!(midi_signature(Key { root: 7, fl_scale: fl_scale_named("Other Mixolydian") }), (0, 0));
        assert_eq!(midi_signature(Key { root: 0, fl_scale: fl_scale_named("Minor Harmonic") }), (-3, 1));
        assert_eq!(midi_signature(Key { root: 0, fl_scale: fl_scale_named("Minor Pentatonic") }), (-3, 1));
        assert_eq!(key_from_midi_signature(-3, true), Key { root: 0, fl_scale: minor_scale() });
        assert_eq!(key_from_midi_signature(2, false), Key { root: 2, fl_scale: major_scale() });
        assert_eq!(key_from_midi_signature(-1, false), Key { root: 5, fl_scale: major_scale() });

        let dorian = Key { root: 2, fl_scale: fl_scale_named("Other Dorian") };
        assert_eq!(midi_key_text(dorian), "Key: D Other Dorian");
        assert_eq!(key_from_midi_text("Key: D Other Dorian"), Some(dorian));
        assert_eq!(key_from_midi_text("Key: C# Minor Harmonic"), Some(Key { root: 1, fl_scale: fl_scale_named("Minor Harmonic") }));
        assert_eq!(key_from_midi_text("Chorus"), None);
        assert_eq!(key_from_midi_text("Key: H Major"), None);

        let mut p = Pattern::default();
        add_key_marker(&mut p, 4 * PPQ, State { kind: StateKind::Key, value: Key { root: 0, fl_scale: major_scale() } });
        add_key_marker(&mut p, 8 * PPQ, State { kind: StateKind::Key, value: Key { root: 0, fl_scale: fl_scale_named("Minor Harmonic") } });
        add_key_marker(&mut p, 12 * PPQ, State { kind: StateKind::None, value: Key { root: 0, fl_scale: 0 } });
        add_key_marker(&mut p, 16 * PPQ, State { kind: StateKind::Editor, value: Key { root: 0, fl_scale: 0 } });
        let changes = key_changes(&p, Some(Key { root: 0, fl_scale: major_scale() }), 20 * PPQ);
        assert_eq!(changes.len(), 3);
        assert_eq!(changes[0].0, 0);
        assert_eq!(changes[1].0, 8 * PPQ);
        assert_eq!(changes[2].0, 16 * PPQ);
        assert_eq!(key_changes(&p, None, 20 * PPQ)[0].0, 4 * PPQ);
    }

    #[test]
    fn markers_keep_their_key_name_and_state() {
        let mut p = Pattern::default();
        add_key_marker(&mut p, 0, State { kind: StateKind::Key, value: Key { root: 0, fl_scale: major_scale() } });
        add_key_marker(&mut p, 0, State { kind: StateKind::Key, value: Key { root: 9, fl_scale: minor_scale() } });
        assert_eq!(p.markers.len(), 1);
        assert_eq!(p.markers[0].name, "A Minor Natural (Aeolian)");
        assert_eq!(state_at(&p, 0), State { kind: StateKind::Key, value: Key { root: 9, fl_scale: minor_scale() } });
        assert_eq!(state_at(&p, -1), State::default());
    }
}

#[cfg(test)]
mod region_tests {
    use super::*;
    use lynx_core::song::meter::PPQ;
    use lynx_core::song::project::ClipGridSlot;

    fn key(root: i32, scale: &str) -> Key {
        Key { root, fl_scale: fl_scale_named(scale) }
    }

    fn key_state(k: Key) -> State {
        State { kind: StateKind::Key, value: k }
    }

    #[test]
    fn a_key_region_replaces_inside_and_restores_at_its_end() {
        let mut p = Pattern::default();
        add_key_marker(&mut p, 0, key_state(key(0, "Major (Ionian)")));
        add_key_marker(&mut p, 6 * PPQ, key_state(key(9, "Minor Natural (Aeolian)")));
        add_key_region(&mut p, 4 * PPQ, 8 * PPQ, key_state(key(2, "Other Dorian")));
        assert_eq!(p.markers.iter().map(|m| m.tick).collect::<Vec<_>>(), vec![0, 4 * PPQ, 8 * PPQ]);
        assert_eq!(state_at(&p, 4 * PPQ).value, key(2, "Other Dorian"));
        assert_eq!(state_at(&p, 8 * PPQ).value, key(9, "Minor Natural (Aeolian)"));

        // a marker already at the end stays (no second one)
        let mut q = Pattern::default();
        add_key_marker(&mut q, 0, key_state(key(0, "Major (Ionian)")));
        add_key_marker(&mut q, 12 * PPQ, key_state(key(9, "Minor Natural (Aeolian)")));
        add_key_region(&mut q, 4 * PPQ, 12 * PPQ, key_state(key(2, "Other Dorian")));
        assert_eq!(q.markers.iter().map(|m| m.tick).collect::<Vec<_>>(), vec![0, 4 * PPQ, 12 * PPQ]);

        // an empty region is one marker
        let mut r = Pattern::default();
        add_key_region(&mut r, 5 * PPQ, 5 * PPQ, key_state(key(1, "Major (Ionian)")));
        assert_eq!(r.markers.len(), 1);
    }

    #[test]
    fn spans_take_the_last_marker_at_a_tick() {
        let mut p = Pattern::default();
        p.markers.push(key_marker(0, key_state(key(0, "Major (Ionian)"))));
        p.markers.push(key_marker(0, key_state(key(2, "Other Dorian"))));
        p.markers.push(key_marker(10, key_state(key(9, "Minor Natural (Aeolian)"))));
        let s = spans(&p, 20);
        assert_eq!(s.len(), 2);
        assert_eq!((s[0].from, s[0].to), (0, 10));
        assert_eq!(s[0].state.value, key(2, "Other Dorian"));
        assert_eq!(s[1].state.value, key(9, "Minor Natural (Aeolian)"));
    }

    #[test]
    fn fl_masks_round_trip_a_key() {
        let c_major = key(0, "Major (Ionian)");
        let mask = fl_out_of_scale_mask(c_major);
        assert_eq!(key_from_fl(0, c_major.fl_scale, mask), Some(c_major));
        assert_eq!(key_from_fl(0, -1, mask), Some(c_major)); // the first scale with that mask
        assert_eq!(key_from_fl(0, c_major.fl_scale, 0), Some(c_major));
        assert_eq!(key_from_fl(0, -1, 0), None);
        assert_eq!(key_from_fl(-12, c_major.fl_scale, mask), Some(c_major));

        // KeyRegions190nuTests.inc: keys190nu_fl_fields (the masks FL 2026 wrote)
        assert_eq!(mask, 1322);
        assert_eq!(fl_out_of_scale_mask(key(9, "Minor Natural (Aeolian)")), 1322);
        assert_eq!(fl_out_of_scale_mask(key(0, "Minor Harmonic")), 1190);
        assert_eq!(fl_out_of_scale_mask(key(0, "Major Pentatonic")), 1387);
        // FL's own A minor marker carried scale index 0 with the A minor mask: the mask decides
        let a = key_from_fl(9, 0, 1322).unwrap();
        assert_eq!((a.root, a.fl_scale), (9, minor_scale()));
        assert_eq!(key_from_fl(0, 7, 1190).unwrap().fl_scale, 7);
        assert_eq!(key_from_fl(0, 4, 0).unwrap().fl_scale, 4); // no mask: the index
        assert_eq!(key_from_fl(0, -1, 0), None);
    }

    #[test]
    fn keys190nu_markers_and_spans() {
        use lynx_core::song::marker::Marker;
        let bar = 4 * PPQ;
        let mut p = Pattern::default();
        assert!(!has_key_markers(&p));
        let s = spans(&p, 3840);
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].state.kind, StateKind::Editor);
        add_key_marker(&mut p, 0, State { kind: StateKind::Key, value: key(0, "Major (Ionian)") });
        add_key_marker(&mut p, 2 * bar, State { kind: StateKind::Key, value: key(0, "Minor Natural (Aeolian)") });
        assert_eq!(p.markers.len(), 2);
        assert_eq!(p.markers[0].name, "C Major (Ionian)");
        assert_eq!(p.markers[1].name, "C Minor Natural (Aeolian)");
        assert_eq!(p.markers[1].action, Marker::KEY_SCALE);
        assert_eq!(p.markers[1].numerator, 0);
        assert_eq!(state_at(&p, bar).value, key(0, "Major (Ionian)"));
        assert_eq!(state_at(&p, 2 * bar).value, key(0, "Minor Natural (Aeolian)"));
        let s = spans(&p, 4 * bar);
        assert_eq!(s.len(), 2);
        assert_eq!((s[0].from, s[0].to, s[1].to), (0, 2 * bar, 4 * bar));
        assert!(degrees_of(s[1].state.value).contains(63) && !degrees_of(s[1].state.value).contains(64));
        // a key marker at the same tick takes the new key; FL renames it after the key
        add_key_marker(&mut p, 2 * bar, State { kind: StateKind::Key, value: key(9, "Minor Natural (Aeolian)") });
        assert_eq!(p.markers.len(), 2);
        assert_eq!(p.markers[1].name, "A Minor Natural (Aeolian)");
        // a typed name stays
        p.markers[1].name = "Chorus".to_string();
        set_state(&mut p.markers[1], State { kind: StateKind::Key, value: key(9, "Minor Harmonic") });
        assert_eq!(p.markers[1].name, "Chorus");
        assert_eq!(key_of(&p.markers[1]).unwrap().fl_scale, fl_scale_named("Minor Harmonic"));
        // Default / Black notes
        set_state(&mut p.markers[0], State { kind: StateKind::None, value: Key { root: 0, fl_scale: 0 } });
        assert_eq!(state_at(&p, 0).kind, StateKind::None);
        assert_eq!(p.markers[0].name, "Black notes");
        assert_eq!(key_of(&p.markers[0]), None);
        set_state(&mut p.markers[0], State { kind: StateKind::Editor, value: Key { root: 0, fl_scale: 0 } });
        assert_eq!(state_at(&p, 0).kind, StateKind::Editor);
        assert_eq!(p.markers[0].key_fl_scale, DEFAULT_SCALE);
    }

    #[test]
    fn degree_chords_follow_the_scale() {
        let c = degrees_of(key(0, "Major (Ionian)"));
        assert_eq!(diatonic_chord(&c, 60, DegreeSize::Triad, 0), (vec![0, 4, 7], 60));
        assert_eq!(diatonic_chord(&c, 62, DegreeSize::Triad, 0), (vec![0, 3, 7], 62));
        assert_eq!(diatonic_chord(&c, 62, DegreeSize::Triad, 1), (vec![3, 7, 12], 62));
        assert_eq!(diatonic_chord(&c, 60, DegreeSize::Seventh, 0), (vec![0, 4, 7, 11], 60));
        assert_eq!(diatonic_chord(&c, 60, DegreeSize::Ninth, 0), (vec![0, 4, 7, 11, 14], 60));
        // a key between degrees snaps down on a tie
        assert_eq!(diatonic_chord(&c, 61, DegreeSize::Triad, 0).1, 60);
        assert_eq!(diatonic_chord(&Degrees { root: 0, steps: vec![] }, 60, DegreeSize::Triad, 0), (vec![], 60));
    }

    #[test]
    fn numerals_names_and_flats() {
        let c = degrees_of(key(0, "Major (Ionian)"));
        assert_eq!(degree_numeral(&c, 60, &[60, 64, 67], DegreeSize::Triad), "I");
        assert_eq!(degree_numeral(&c, 62, &[62, 65, 69], DegreeSize::Triad), "ii");
        assert_eq!(degree_numeral(&c, 71, &[71, 74, 77], DegreeSize::Triad), "vii\u{00B0}");
        assert_eq!(degree_numeral(&c, 60, &[60, 64, 67, 71], DegreeSize::Seventh), "I7");
        assert_eq!(degree_numeral(&c, 60, &[60, 64, 67, 71, 74], DegreeSize::Ninth), "I9");

        assert!(prefers_flats(&degrees_of(key(0, "Minor Natural (Aeolian)"))));
        assert!(!prefers_flats(&c));
        assert!(!prefers_flats(&Degrees { root: 0, steps: vec![] }));

        assert_eq!(short_scale_name(0), "major");
        assert_eq!(short_scale_name(-1), "");
        let order = common_first();
        assert_eq!(order.len(), FL_REFERENCE_SCALES.len());
        assert_eq!(order[0], major_scale());
        let mut sorted = order.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), FL_REFERENCE_SCALES.len());
    }

    #[test]
    fn clip_keys_and_loop_shift() {
        let mut song = Song::default();
        let slot = ClipGridSlot::default();
        assert_eq!(clip_scale(&slot, &song), None); // FL's default: Black notes
        project_key_set(&mut song, Some(key(0, "Major (Ionian)")));
        assert_eq!(clip_scale(&slot, &song), Some(key(0, "Major (Ionian)")));

        let own = ClipGridSlot { own_scale: true, scale_root: 2, scale_index: fl_scale_named("Other Dorian") as i16, ..ClipGridSlot::default() };
        assert_eq!(clip_scale(&own, &song), Some(key(2, "Other Dorian")));
        assert_eq!(clip_key(&ClipGridSlot { scale_on: false, ..own }, &song), None);

        assert_eq!(loop_shift(9, true, key(0, "Major (Ionian)")), 0); // A minor and C major: the same notes
        assert_eq!(loop_shift(7, true, key(2, "Minor Natural (Aeolian)")), -5); // G minor → D minor
    }
}

#[cfg(test)]
mod project_key_tests {
    use super::*;
    use lynx_core::song::channel::SamplerSettings;

    #[test]
    fn setting_the_project_key_retunes_following_clips() {
        let mut song = Song::default();
        song.channels.push(ChannelDef {
            sampler: SamplerSettings { loop_key_root: 9, loop_key_minor: true, ..Default::default() },
            ..Default::default()
        });
        song.playlist.push(Clip { kind: ClipKind::Audio, channel: 0, follow_key: true, pitch: 2.0, ..Default::default() });

        project_key_set(&mut song, Some(Key { root: 0, fl_scale: major_scale() })); // A minor → C major: no move
        assert_eq!(song.playlist[0].pitch, 2.0);
        assert_eq!(song.playlist[0].key_shift, 0);

        project_key_set(&mut song, Some(Key { root: 2, fl_scale: minor_scale() })); // A minor → D minor: +5
        assert_eq!(song.playlist[0].pitch, 7.0);
        assert_eq!(song.playlist[0].key_shift, 5);

        project_key_set(&mut song, None);
        assert_eq!(song.playlist[0].pitch, 2.0);
        assert_eq!(song.playlist[0].key_shift, 0);
    }
}

#[cfg(test)]
mod lynx_scale_tests {
    use super::*;

    #[test]
    fn fl_reference_scales_map_onto_lynxs_list() {
        assert_eq!(lynx_scale(Key { root: 0, fl_scale: fl_scale_named("Major (Ionian)") }), 1);
        assert_eq!(lynx_scale(Key { root: 0, fl_scale: fl_scale_named("Minor Natural (Aeolian)") }), 2);
        assert_eq!(lynx_scale(Key { root: 0, fl_scale: fl_scale_named("Minor Harmonic") }), 3);
        assert_eq!(lynx_scale(Key { root: 0, fl_scale: fl_scale_named("Other Blues") }), 6);
        assert_eq!(lynx_scale(Key { root: 0, fl_scale: fl_scale_named("Other Dorian") }), 7);
        assert_eq!(lynx_scale(Key { root: 0, fl_scale: fl_scale_named("Other Whole Tone") }), 0);
        assert_eq!(lynx_scale(Key { root: 0, fl_scale: -2 }), 0);
        assert_eq!(LYNX_SCALES[0].intervals.len(), 0);
    }
}

#[cfg(test)]
mod flp_key_tests {
    use super::*;
    use lynx_formats::flp::{Pattern, Project, TimeMarker};

    #[test]
    fn fl_menu_indices_are_swapped_both_ways() {
        assert_eq!(fl_menu_scale_index(17), 18);
        assert_eq!(fl_menu_scale_index(18), 17);
        assert_eq!(fl_menu_scale_index(27), 28);
        assert_eq!(fl_menu_scale_index(28), 27);
        assert_eq!(fl_menu_scale_index(32), 33);
        assert_eq!(fl_menu_scale_index(33), 32);
        assert_eq!(fl_menu_scale_index(0), 0);
        assert_eq!(fl_menu_scale_index(-1), -1);
        for i in 0..FL_REFERENCE_SCALES.len() as i32 {
            assert_eq!(fl_menu_scale_index(fl_menu_scale_index(i)), i);
        }
    }

    #[test]
    fn flp_key_markers_keep_their_key_and_mask() {
        let dorian = key(2, "Other Dorian");
        let m = TimeMarker {
            position: 192,
            marker_type: 12,
            name: "  Keys  ".to_string(),
            key_root: 2,
            key_scale: dorian.fl_scale,
            key_mask: fl_out_of_scale_mask(dorian),
            ..Default::default()
        };
        let marker = marker_from_flp(&m, 96);
        assert_eq!(marker.tick, 192 * PPQ / 96);
        assert_eq!(marker.name, "Keys");
        assert_eq!(marker.action, Marker::KEY_SCALE);
        assert_eq!((marker.key_root, marker.key_fl_scale), (2, dorian.fl_scale));

        // FL's Default / Black notes when the mask names no scale
        let default = marker_from_flp(&TimeMarker { marker_type: 12, key_scale: -1, key_mask: 0, ..Default::default() }, 96);
        assert_eq!(default.key_fl_scale, DEFAULT_SCALE);
        let black = marker_from_flp(&TimeMarker { marker_type: 12, key_scale: 99, key_mask: 0, ..Default::default() }, 96);
        assert_eq!(black.key_fl_scale, NO_SCALE);

        // a time signature marker
        let sig = marker_from_flp(&TimeMarker { marker_type: 8, numerator: 6, denominator: 8, ..Default::default() }, 96);
        assert_eq!((sig.numerator, sig.denominator), (6, 8));
        assert_eq!(sig.action, Marker::NONE);
    }

    #[test]
    fn flp_project_lookup_and_project_key() {
        let mut project = Project::default();
        project.header.ppq = 96;
        project.patterns.push(Pattern {
            index: 3,
            markers: vec![TimeMarker { position: 96, marker_type: 12, key_scale: 0, ..Default::default() }],
            ..Default::default()
        });
        assert_eq!(pattern_markers_from_flp(&project, 3).len(), 1);
        assert!(pattern_markers_from_flp(&project, 4).is_empty());
        assert!(arrangement_markers_from_flp(&project, 0).is_empty());

        assert_eq!(project_key_from_flp(&project), None);
        project.has_scale_highlight = true;
        project.scale_highlight = 0;
        project.scale_root = 2;
        assert_eq!(project_key_from_flp(&project), Some(key(2, "Major (Ionian)")));
        project.scale_highlight = -2;
        assert_eq!(project_key_from_flp(&project), None);
    }

    fn key(root: i32, scale: &str) -> Key {
        Key { root, fl_scale: fl_scale_named(scale) }
    }

    #[test]
    fn flp_key_markers_round_trip_through_the_reader_and_writer() {
        use lynx_formats::flp::{parse_project, Pattern, Project, TimeMarker};
        use lynx_formats::flp_write::{write_project, WriteOptions};

        let dorian = key(2, "Other Dorian");
        let mut project = Project::default();
        project.header.ppq = 96;
        project.patterns.push(Pattern {
            index: 1,
            name: "Keys".to_string(),
            markers: vec![
                TimeMarker {
                    position: 96,
                    marker_type: 12,
                    name: "D Dorian".to_string(),
                    key_root: dorian.root,
                    key_scale: dorian.fl_scale,
                    key_mask: fl_out_of_scale_mask(dorian),
                    ..Default::default()
                },
                TimeMarker { position: 192, marker_type: 12, name: "Default".to_string(), key_scale: -1, ..Default::default() },
                TimeMarker { position: 384, marker_type: 8, numerator: 3, denominator: 4, ..Default::default() },
            ],
            ..Default::default()
        });
        let expected: Vec<Marker> = project.patterns[0].markers.iter().map(|m| marker_from_flp(m, 96)).collect();
        let bytes = write_project(&project, &WriteOptions::default());
        let read = parse_project(&bytes, false).unwrap();
        assert_eq!(pattern_markers_from_flp(&read, 1), expected);
    }
}

#[cfg(test)]
mod marker_list_tests {
    use super::*;

    #[test]
    fn key_markers_on_a_plain_list() {
        let mut markers = vec![Marker { tick: 10, ..Default::default() }];
        let i = add_key_marker_to(&mut markers, 5, State { kind: StateKind::Key, value: Key { root: 0, fl_scale: major_scale() } });
        assert_eq!(i, 0);
        assert_eq!(markers[0].tick, 5);
        assert_eq!(state_at_markers(&markers, 4), State::default());
        assert_eq!(state_at_markers(&markers, 5).value, Key { root: 0, fl_scale: major_scale() });
        add_key_marker_to(&mut markers, 5, State { kind: StateKind::None, value: Key { root: 0, fl_scale: 0 } });
        assert_eq!(markers.len(), 2);
        assert_eq!(state_at_markers(&markers, 5).kind, StateKind::None);
    }
}

#[cfg(test)]
mod key_action_tests {
    use super::*;
    use lynx_core::song::note::Note;

    fn key(root: i32, scale: &str) -> Key {
        Key { root, fl_scale: fl_scale_named(scale) }
    }

    #[test]
    fn select_root_and_scale() {
        let mut state = KeyActionState::new(State { kind: StateKind::Key, value: key(2, "Other Dorian") }, 0);
        assert_eq!(state.menu().root, 2);
        let out = state.dispatch(KeyAction::SelectRoot(5), &mut Pattern::default());
        assert!(out.changed);
        assert_eq!(state.current.value, key(5, "Other Dorian"));
        assert_eq!(state.tonic, 5);
        let out = state.dispatch(KeyAction::SelectRoot(5), &mut Pattern::default());
        assert!(!out.changed);

        let out = state.dispatch(KeyAction::SelectScale(State { kind: StateKind::Key, value: Key { root: 99, fl_scale: -7 } }), &mut Pattern::default());
        assert!(out.changed);
        assert_eq!(state.current.value, Key { root: 3, fl_scale: major_scale() });

        state.dispatch(KeyAction::SelectScale(State::default()), &mut Pattern::default());
        assert_eq!(state.current.kind, StateKind::Editor);
        state.dispatch(KeyAction::SelectRoot(7), &mut Pattern::default());
        assert_eq!(state.current.value, key(7, "Major (Ionian)"));
    }

    #[test]
    fn snap_toggle_and_apply() {
        let mut state = KeyActionState::new(State { kind: StateKind::Key, value: key(0, "Major (Ionian)") }, 0);
        assert!(!state.snap);
        state.dispatch(KeyAction::ToggleSnap, &mut Pattern::default());
        assert!(state.snap);

        let mut p = Pattern::default();
        p.notes.push(Note { start: 0, key: 61, ..Default::default() });
        p.notes.push(Note { start: 480, key: 63, ..Default::default() });
        p.notes.push(Note { start: 960, key: 64, ..Default::default() });
        let out = state.dispatch(KeyAction::ApplyToSelection { from: 0, to: 960 }, &mut p);
        assert_eq!(out.region, Some((0, 960)));
        assert_eq!(out.snapped, 2);
        assert_eq!(p.notes[0].key, 60);
        assert_eq!(p.notes[1].key, 62);
        assert_eq!(p.notes[2].key, 64); // outside [0, 960)
        assert!(p.markers.iter().any(|m| m.tick == 0 && m.action == Marker::KEY_SCALE));
        assert!(p.markers.iter().any(|m| m.tick == 960));

        let out = state.dispatch(KeyAction::ApplyToSelection { from: 1200, to: 1200 }, &mut p);
        assert!(out.marker.is_some());
        assert!(p.markers.iter().any(|m| m.tick == 1200));
    }
}

#[cfg(test)]
mod song_key_marker_tests {
    use super::*;
    use lynx_core::song::meter::PPQ;
    use lynx_core::song::note::Note;

    fn key(root: i32, scale: &str) -> Key {
        Key { root, fl_scale: fl_scale_named(scale) }
    }

    // KeyRegions190nuTests.inc: keys190nu_song_key_markers_follow_the_clips
    #[test]
    fn song_key_markers_follow_the_clips() {
        let mut song = Song::default();
        song.patterns.resize(1, Pattern::default());
        add_key_marker(&mut song.patterns[0], 0, State { kind: StateKind::Key, value: key(0, "Major (Ionian)") });
        add_key_marker(&mut song.patterns[0], 2 * PPQ, State { kind: StateKind::Key, value: key(9, "Minor Natural (Aeolian)") });
        song.patterns[0].notes.push(Note { key: 60, length: 96, ..Default::default() });
        song.mode = PlayMode::Song;
        song.playlist.clear();
        let a = Clip { kind: ClipKind::Pattern, pattern: 0, start: 16 * PPQ, length: 4 * PPQ, ..Default::default() };
        song.playlist.push(a.clone());
        let b = Clip { start: 32 * PPQ, offset: 3 * PPQ, length: PPQ, ..a };
        song.playlist.push(b);
        let marks = song_key_markers(&song);
        assert_eq!(marks.len(), 3);
        assert_eq!((marks[0].tick, marks[1].tick, marks[2].tick), (16 * PPQ, 18 * PPQ, 32 * PPQ));
        assert_eq!(key_of(&marks[2]).unwrap().root, 9);
        song.mode = PlayMode::Pattern;
        song.current_pattern = 0;
        assert_eq!(song_key_markers(&song).len(), 2);
    }
}

#[cfg(test)]
mod scale_degree_chord_tests {
    use super::*;

    fn chord_on(scale: &Degrees, clicked: i32, size: DegreeSize, inversion: i32) -> Vec<i32> {
        let (shape, root) = diatonic_chord(scale, clicked, size, inversion);
        shape.into_iter().map(|i| i + root).collect()
    }

    // KeyRegions190nuTests.inc: keys190nu_scale_degree_chord
    #[test]
    fn scale_degree_chords_as_live() {
        let c_ionian = Degrees { root: 0, steps: vec![0, 2, 4, 5, 7, 9, 11] };
        assert_eq!(chord_on(&c_ionian, 60, DegreeSize::Triad, 0), vec![60, 64, 67]);
        assert_eq!(chord_on(&c_ionian, 62, DegreeSize::Triad, 0), vec![62, 65, 69]);
        assert_eq!(chord_on(&c_ionian, 64, DegreeSize::Triad, 0), vec![64, 67, 71]);
        assert_eq!(chord_on(&c_ionian, 71, DegreeSize::Triad, 0), vec![71, 74, 77]);
        assert_eq!(chord_on(&c_ionian, 61, DegreeSize::Triad, 0), vec![60, 64, 67]);
        assert_eq!(chord_on(&c_ionian, 62, DegreeSize::Seventh, 0), vec![62, 65, 69, 72]);
        assert_eq!(chord_on(&c_ionian, 60, DegreeSize::Ninth, 0), vec![60, 64, 67, 71, 74]);
        assert_eq!(chord_on(&c_ionian, 60, DegreeSize::Sixth, 0), vec![60, 64, 67, 69]);
        assert_eq!(chord_on(&c_ionian, 60, DegreeSize::Triad, 1), vec![64, 67, 72]);
        assert_eq!(chord_on(&c_ionian, 60, DegreeSize::Triad, 2), vec![67, 72, 76]);
        assert_eq!(chord_on(&c_ionian, 60, DegreeSize::Triad, 3), vec![67, 72, 76]);
        assert_eq!(chord_on(&c_ionian, 62, DegreeSize::Seventh, 3), vec![72, 74, 77, 81]);

        let c_aeolian = Degrees { root: 0, steps: vec![0, 2, 3, 5, 7, 8, 10] };
        assert_eq!(chord_on(&c_aeolian, 60, DegreeSize::Triad, 0), vec![60, 63, 67]);
        assert_eq!(chord_on(&c_aeolian, 68, DegreeSize::Triad, 0), vec![68, 72, 75]);

        let (shape, root) = diatonic_chord(&c_ionian, 67, DegreeSize::Seventh, 1);
        let keys: Vec<i32> = shape.iter().map(|i| root + i).collect();
        assert_eq!(degree_numeral(&c_ionian, root, &keys, DegreeSize::Seventh), "V7");

        let pent = Degrees { root: 0, steps: vec![0, 2, 4, 7, 9] };
        assert_eq!(chord_on(&pent, 60, DegreeSize::Triad, 0), vec![60, 64, 69]);
        assert!(chord_on(&Degrees { root: 0, steps: vec![] }, 60, DegreeSize::Triad, 0).is_empty());
    }

    // ProjectKey184aTests.inc: simple184a_project_key_get_set
    #[test]
    fn project_key_get_set() {
        let mut s = Song::default();
        assert_eq!(project_key_get(&s), None);
        assert_eq!(s.scale_highlight.scale, NO_SCALE);
        let minor = common_first()[1];
        project_key_set(&mut s, Some(Key { root: 9, fl_scale: minor }));
        assert_eq!(s.scale_highlight.scale, minor);
        assert_eq!(s.scale_highlight.root, 9);
        assert_eq!(project_key_get(&s), Some(Key { root: 9, fl_scale: minor }));
        assert_eq!(name(project_key_get(&s).unwrap()), "A Minor Natural (Aeolian)");
        project_key_set(&mut s, Some(Key { root: -3, fl_scale: 0 }));
        assert_eq!(s.scale_highlight.root, 9);
        assert_eq!(s.scale_highlight.scale, 0);
        project_key_set(&mut s, Some(Key { root: 2, fl_scale: 9999 }));
        assert_eq!(project_key_get(&s), None);
        project_key_set(&mut s, Some(Key { root: 2, fl_scale: 0 }));
        project_key_set(&mut s, None);
        assert_eq!(project_key_get(&s), None);
        assert_eq!(s.scale_highlight.scale, NO_SCALE);
        s.scale_highlight = ScaleHighlight { scale: -1, root: 4 };
        assert_eq!(project_key_get(&s), None);
        s.scale_highlight = ScaleHighlight { scale: -3, root: 4 };
        assert_eq!(project_key_get(&s), None);
    }

    // ProjectKey184aTests.inc: simple184a_project_key_scales
    #[test]
    fn project_key_scales() {
        let order = common_first();
        assert_eq!(order.len(), FL_REFERENCE_SCALES.len());
        let mut sorted = order.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), order.len());
        assert_eq!(FL_REFERENCE_SCALES[order[0] as usize].name, "Major (Ionian)");
        assert_eq!(FL_REFERENCE_SCALES[order[1] as usize].name, "Minor Natural (Aeolian)");
        let c_major = Key { root: 0, fl_scale: order[0] };
        assert_eq!(intervals(c_major), &[0, 2, 4, 5, 7, 9, 11]);
        assert!(contains(c_major, 64) && !contains(c_major, 61) && contains(c_major, 0));
        let a_minor = Key { root: 9, fl_scale: order[1] };
        assert!(contains(a_minor, 60) && contains(a_minor, 69) && !contains(a_minor, 68));
        assert!(lynx_scale(c_major) > 0);
        assert!(intervals(Key { root: 0, fl_scale: -1 }).is_empty());
        assert_eq!(root_name(13), "C#");
        assert_eq!(root_name(-1), "B");
    }
}

#[cfg(test)]
mod keyguess_tests {
    use super::*;
    use lynx_core::song::note::Note;

    // KeyGuess184aTests.inc's songOf: `keys` in turn on channel 0; channel 1 plays a kick on one key (61).
    fn song_of(keys: &[i32], len: i64) -> Song {
        let mut s = Song::default();
        s.channels.resize(2, ChannelDef::default());
        s.patterns.resize(1, Pattern::default());
        let mut t = 0;
        for &k in keys {
            s.patterns[0].notes.push(Note { channel: 0, key: k, start: t, length: len, ..Default::default() });
            t += len;
        }
        for i in 0..16 {
            s.patterns[0].notes.push(Note { channel: 1, key: 61, start: i * PPQ, length: PPQ / 4, ..Default::default() });
        }
        s
    }

    fn song_of_keys(keys: &[i32]) -> Song {
        song_of(keys, PPQ)
    }

    // KeyGuess184aTests.inc: simple184a_keyguess_major_minor_modes
    #[test]
    fn keyguess_major_minor_modes() {
        let major = fl_scale_named("Major (Ionian)");
        let minor = fl_scale_named("Minor Natural (Aeolian)");
        let dorian = fl_scale_named("Other Dorian");
        let mixolydian = fl_scale_named("Other Mixolydian");
        let harmonic = fl_scale_named("Minor Harmonic");
        assert!(major >= 0 && minor >= 0 && dorian >= 0 && mixolydian >= 0 && harmonic >= 0);

        // C major: the scale up and down, starting and ending on C, with C and G held longest
        let mut s = song_of_keys(&[60, 62, 64, 65, 67, 69, 71, 72, 67, 64, 60, 60, 67]);
        let mut g = guess_key(&s, 3);
        assert_eq!(g.len(), 3);
        assert_eq!(g[0].key, Key { root: 0, fl_scale: major });
        assert_eq!((g[0].notes, g[0].notes_in_scale), (13, 13)); // the kick is not counted
        assert!(g[0].score > g[1].score);

        // A minor: the same notes, on A and E
        s = song_of_keys(&[57, 59, 60, 62, 64, 65, 67, 69, 64, 60, 57, 57, 64, 45, 45]);
        g = guess_key(&s, 3);
        assert_eq!(g[0].key, Key { root: 9, fl_scale: minor });

        // D Dorian: D minor with a B natural, centred on D
        s = song_of_keys(&[62, 64, 65, 67, 69, 71, 72, 74, 69, 71, 62, 62, 50, 50, 57]);
        g = guess_key(&s, 3);
        assert_eq!(g[0].key, Key { root: 2, fl_scale: dorian });

        // G Mixolydian: G major with F natural, centred on G
        s = song_of_keys(&[55, 57, 59, 60, 62, 64, 65, 67, 65, 62, 55, 55, 43, 43, 62]);
        g = guess_key(&s, 3);
        assert_eq!(g[0].key, Key { root: 7, fl_scale: mixolydian });

        // E harmonic minor: E minor with D#
        s = song_of_keys(&[52, 54, 55, 57, 59, 60, 63, 64, 63, 64, 59, 52, 40, 40, 59]);
        g = guess_key(&s, 3);
        assert_eq!(g[0].key, Key { root: 4, fl_scale: harmonic });
        assert_eq!(g[0].notes_in_scale, g[0].notes);
    }

    // KeyGuess184aTests.inc: simple184a_keyguess_edges
    #[test]
    fn keyguess_edges() {
        // nothing pitched: no guess
        let empty = Song::default();
        assert!(guess_key(&empty, 3).is_empty());
        let drums_only = song_of_keys(&[]);
        assert!(guess_key(&drums_only, 3).is_empty());

        // a wrong note is counted out of the total, not dropped
        let s = song_of_keys(&[60, 62, 64, 65, 67, 69, 71, 72, 60, 61]);
        let g = guess_key(&s, 5);
        assert_eq!(g.len(), 5);
        assert_eq!(g[0].key.root, 0);
        assert_eq!((g[0].notes, g[0].notes_in_scale), (10, 9));

        // muted notes are skipped; longer notes weigh more (a held A over short Cs makes A the centre)
        let mut s = song_of_keys(&[60, 64, 67, 69, 72]);
        for i in 0..s.patterns[0].notes.size() {
            if s.patterns[0].notes[i].channel == 0 && s.patterns[0].notes[i].key == 72 {
                s.patterns[0].notes[i].muted = true;
            }
        }
        assert_eq!(key_histogram(&s).keys.len(), 4);

        let mut s = song_of(&[57, 60, 64, 57, 62, 65, 57, 59, 64], PPQ / 4);
        for i in 0..s.patterns[0].notes.size() {
            if s.patterns[0].notes[i].channel == 0 && s.patterns[0].notes[i].key == 57 {
                s.patterns[0].notes[i].length = 4 * PPQ;
            }
        }
        let g = guess_key(&s, 3);
        assert_eq!(g[0].key.root, 9);
        // the guess never changes the song
        assert_eq!(s.scale_highlight, ScaleHighlight { scale: NO_SCALE, root: 0 });
        // count 0 (and a negative count) guesses nothing
        assert!(guess_key(&s, 0).is_empty());
        assert!(guess_key(&s, -2).is_empty());
    }

    // KeyGuess184aTests.inc: simple184a_key_short_names
    #[test]
    fn keyguess_short_names() {
        let order = common_first();
        assert_eq!(short_scale_name(order[0]), "major");
        assert_eq!(short_scale_name(order[1]), "minor");
        for i in 0..COMMON_SCALES as usize {
            // the menu's common scales all have a short name
            assert_ne!(short_scale_name(order[i]), FL_REFERENCE_SCALES[order[i] as usize].name);
        }
        // the rest: FL's name
        let last = *order.last().unwrap();
        assert_eq!(short_scale_name(last), FL_REFERENCE_SCALES[last as usize].name);
        assert!(short_scale_name(-2).is_empty() && short_scale_name(9999).is_empty());
    }

    // --- property / hardening tests (deterministic xorshift, as in midi_file_io's fuzz tests) ---

    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            let mut x = self.0;
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            self.0 = x;
            x
        }
        fn range(&mut self, n: u64) -> u64 {
            if n == 0 { 0 } else { self.next() % n }
        }
    }

    // (channel, key, start, length, muted) per note in pattern order, plus the parts guess reads.
    type Snapshot = (ScaleHighlight, usize, Vec<(i32, i32, i64, i64, bool)>);

    fn snapshot(s: &Song) -> Snapshot {
        let mut notes = Vec::new();
        for p in &s.patterns {
            for n in p.notes.iter() {
                notes.push((n.channel, n.key, n.start, n.length, n.muted));
            }
        }
        (s.scale_highlight, s.channels.size(), notes)
    }

    fn random_song(rng: &mut Rng) -> Song {
        let channels = rng.range(5) as usize; // 0..5, sometimes none
        let mut s = Song::default();
        s.channels.resize(channels, ChannelDef::default());
        s.patterns.resize(1 + rng.range(3) as usize, Pattern::default());
        for p in s.patterns.iter_mut() {
            for i in 0..rng.range(31) {
                // channels −1 … channels (both out-of-range sides occur)
                let channel = rng.range(channels as u64 + 2) as i32 - 1;
                let key = if rng.range(8) == 0 {
                    [-13, -1, 128, 200][rng.range(4) as usize]
                } else {
                    rng.range(128) as i32
                };
                let length = match rng.range(6) {
                    0 => 0,
                    1 => -PPQ,
                    _ => (1 + rng.range(16) as i64) * (PPQ / 16),
                };
                p.notes.push(Note {
                    channel,
                    key,
                    start: i as i64 * (PPQ / 4),
                    length,
                    muted: rng.range(4) == 0,
                    ..Default::default()
                });
            }
        }
        s
    }

    fn insertion_index(c: &KeyGuessCandidate, order: &[i32]) -> usize {
        let s = order[..COMMON_SCALES as usize].iter().position(|&f| f == c.key.fl_scale).expect("a common scale");
        s * 12 + c.key.root as usize
    }

    #[test]
    fn keyguess_random_invariants() {
        let order = common_first();
        for seed in 1..=160u64 {
            let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9).max(1));
            let s = random_song(&mut rng);
            let before = snapshot(&s);

            // pitched channels, recomputed from the snapshot (muted notes count here, as in the C++)
            let mut pitched = vec![false; before.1];
            for ch in 0..before.1 {
                let mut distinct: Vec<i32> = Vec::new();
                for &(channel, key, _, _, _) in &before.2 {
                    if channel == ch as i32 && !distinct.contains(&key) {
                        distinct.push(key);
                    }
                }
                pitched[ch] = distinct.len() >= 2;
            }
            assert_eq!(pitched_channels(&s), pitched, "seed {seed}");

            // histogram: keys and total recomputed from the snapshot
            let h = key_histogram(&s);
            let expected_keys: Vec<i32> = before
                .2
                .iter()
                .filter(|&&(ch, _, _, _, muted)| !muted && ch >= 0 && (ch as usize) < pitched.len() && pitched[ch as usize])
                .map(|&(_, key, _, _, _)| key)
                .collect();
            assert_eq!(h.keys, expected_keys, "seed {seed}");
            let expected_total: f64 = before
                .2
                .iter()
                .filter(|&&(ch, _, _, _, muted)| !muted && ch >= 0 && (ch as usize) < pitched.len() && pitched[ch as usize])
                .map(|&(_, _, _, length, _)| length.max(1) as f64)
                .sum();
            assert_eq!(h.total, expected_total, "seed {seed}");
            assert!((h.weight.iter().sum::<f64>() - h.total).abs() < 1e-9, "seed {seed}");
            assert!(h.weight.iter().all(|w| *w >= 0.0), "seed {seed}");

            // deterministic: same song, and a cloned histogram, give byte-identical candidates
            let g1 = guess_key(&s, 1000);
            assert_eq!(g1, guess_key(&s, 1000), "seed {seed}");
            assert_eq!(g1, h.clone().guess(1000), "seed {seed}");

            if h.total <= 0.0 {
                assert!(g1.is_empty(), "seed {seed}");
            } else {
                // every common scale on every root, nothing else
                assert_eq!(g1.len(), COMMON_SCALES as usize * 12, "seed {seed}");
                let mut seen: Vec<(i32, i32)> = g1.iter().map(|c| (c.key.fl_scale, c.key.root)).collect();
                seen.sort();
                seen.dedup();
                assert_eq!(seen.len(), g1.len(), "seed {seed}: no duplicate candidates");
                for c in &g1 {
                    assert!(order[..COMMON_SCALES as usize].contains(&c.key.fl_scale), "seed {seed}");
                    assert!((0..12).contains(&c.key.root), "seed {seed}");
                    assert_eq!(c.notes, h.keys.len() as i32, "seed {seed}");
                    let recount = h.keys.iter().filter(|&&k| contains(c.key, k)).count() as i32;
                    assert_eq!(c.notes_in_scale, recount, "seed {seed}");
                    assert!(c.score.is_finite() && (-0.01..=1.6).contains(&c.score), "seed {seed}: score {}", c.score);
                }
                // best first; equal scores keep the C++ insertion order (stable sort)
                for w in g1.windows(2) {
                    assert!(w[0].score >= w[1].score, "seed {seed}");
                    if w[0].score == w[1].score {
                        assert!(
                            insertion_index(&w[0], &order) < insertion_index(&w[1], &order),
                            "seed {seed}: stable tie order"
                        );
                    }
                }
            }

            // the guess never changes the song
            assert_eq!(snapshot(&s), before, "seed {seed}");
        }
    }

    #[test]
    fn keyguess_uniform_ties_are_stable() {
        // every pitch class with the same weight: equal scores within a scale keep root order,
        // and the menu-order hair puts Major (root C first on the tie) on top
        let keys: Vec<i32> = (60..72).collect();
        let s = song_of_keys(&keys);
        let g = guess_key(&s, 120);
        assert_eq!(g.len(), 120);
        assert_eq!(g[0].key, Key { root: 0, fl_scale: major_scale() });
        assert!(g.iter().all(|c| c.notes == 12));
        let order = common_first();
        for w in g.windows(2) {
            assert!(w[0].score >= w[1].score);
            if w[0].score == w[1].score {
                assert!(insertion_index(&w[0], &order) < insertion_index(&w[1], &order));
            }
        }
        // the Major block itself is in root order
        let major_roots: Vec<i32> = g.iter().filter(|c| c.key.fl_scale == major_scale()).map(|c| c.key.root).collect();
        assert_eq!(major_roots, (0..12).collect::<Vec<_>>());
    }

    #[test]
    fn keyguess_extreme_keys_do_not_overflow() {
        // keys outside 0..128 (and at the i32 extremes) still bin by pitch class, never panic
        let s = song_of_keys(&[i32::MIN, i32::MAX, -1, 128, 200, 60]);
        let h = key_histogram(&s);
        assert_eq!(h.keys.len(), 6);
        assert_eq!(h.total, 6.0 * PPQ as f64);
        let g = h.guess(120);
        assert_eq!(g.len(), 120);
        assert!(g.iter().all(|c| c.score.is_finite()));

        let major = Key { root: 11, fl_scale: major_scale() };
        assert!(contains(major, i32::MIN)); // MIN ≡ 4, 4 − 11 ≡ 5: in C major
        assert!(!contains(major, i32::MAX)); // MAX ≡ 7, 7 − 11 ≡ 8: not in C major
        let degrees = degrees_of(Key { root: 0, fl_scale: major_scale() });
        assert!(degrees.contains(i32::MIN) && degrees.contains(60) && !degrees.contains(61));
    }
}

#[cfg(test)]
mod degree_invariants_tests {
    use super::*;

    // The numeral recomputed independently from the chord's shape (KeyRegions.h degreeNumeral's law)
    fn expected_numeral(scale: &Degrees, root_key: i32, shape: &[i32], size: DegreeSize) -> String {
        const UPPER: [&str; 7] = ["I", "II", "III", "IV", "V", "VI", "VII"];
        let rel = (root_key as i64 - scale.root as i64).rem_euclid(12) as i32;
        let mut degree = 0;
        for (i, &step) in scale.steps.iter().enumerate() {
            if step == rel {
                degree = i;
            }
        }
        let has = |v: i32| shape.iter().any(|s| s.rem_euclid(12) == v);
        let minor_third = has(3) && !has(4);
        let dim = minor_third && has(6) && !has(7);
        let aug = has(4) && has(8) && !has(7);
        let mut s = if degree < 7 { UPPER[degree].to_string() } else { (degree + 1).to_string() };
        if minor_third {
            s = s.chars().map(|c| if c.is_ascii_uppercase() { c.to_ascii_lowercase() } else { c }).collect();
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

    #[test]
    fn degree_chords_all_fl_scales_invariants() {
        let sizes = [
            (DegreeSize::Triad, 3),
            (DegreeSize::Sixth, 4),
            (DegreeSize::Seventh, 4),
            (DegreeSize::Ninth, 5),
        ];
        for fl_scale in 0..FL_REFERENCE_SCALES.len() as i32 {
            for root in 0..12 {
                let key = Key { root, fl_scale };
                let scale = degrees_of(key);
                assert!(scale.valid());
                for &off in &[-7, -1, 0, 1, 2, 5, 12, 13] {
                    let midi_key = 60 + root + off;
                    for &(size, want_len) in &sizes {
                        let (base, root_key) = diatonic_chord(&scale, midi_key, size, 0);
                        // the snapped root is the nearest in-scale key, down on a tie
                        assert!(scale.contains(root_key), "scale {fl_scale} root {root} key {midi_key}");
                        let best = (root_key - midi_key).abs();
                        for cand in midi_key - 12..=midi_key + 12 {
                            if scale.contains(cand) {
                                assert!((cand - midi_key).abs() >= best, "scale {fl_scale} key {midi_key}");
                                if (cand - midi_key).abs() == best {
                                    assert!(cand >= root_key, "tie goes down: scale {fl_scale} key {midi_key}");
                                }
                            }
                        }
                        assert_eq!(base.len(), want_len, "scale {fl_scale} root {root} size {size:?}");
                        assert!(base.iter().all(|&x| (0..36).contains(&x)));
                        let mut base_pcs: Vec<i32> = base.iter().map(|x| x.rem_euclid(12)).collect();
                        base_pcs.sort();
                        for &inversion in &[-1, 0, 1, 2, 3, 5, 99] {
                            let (shape, rk) = diatonic_chord(&scale, midi_key, size, inversion);
                            assert_eq!(rk, root_key);
                            assert_eq!(shape.len(), base.len(), "inversion {inversion} preserves the count");
                            let mut pcs: Vec<i32> = shape.iter().map(|x| x.rem_euclid(12)).collect();
                            pcs.sort();
                            assert_eq!(pcs, base_pcs, "inversion {inversion} only moves notes by octaves");
                            assert!(shape.iter().all(|&x| (0..48).contains(&x)), "shape {shape:?}");
                            // the numeral of the inverted chord (at its absolute keys) matches its shape
                            let absolute: Vec<i32> = shape.iter().map(|s| root_key + s).collect();
                            assert_eq!(
                                degree_numeral(&scale, root_key, &absolute, size),
                                expected_numeral(&scale, root_key, &shape, size),
                                "scale {fl_scale} root {root} key {midi_key} size {size:?} inv {inversion}"
                            );
                        }
                    }
                }
            }
        }
        // no scale: no chord, root untouched
        assert_eq!(diatonic_chord(&Degrees { root: 4, steps: vec![] }, 61, DegreeSize::Ninth, 2), (Vec::new(), 61));
        assert_eq!(degree_numeral(&Degrees { root: 4, steps: vec![] }, 61, &[61, 64], DegreeSize::Triad), "");
        assert_eq!(degree_numeral(&degrees_of(Key { root: 0, fl_scale: major_scale() }), 60, &[], DegreeSize::Triad), "");
    }

    #[test]
    fn degrees_contains_agrees_with_key_contains() {
        for fl_scale in 0..FL_REFERENCE_SCALES.len() as i32 {
            for root in 0..12 {
                let key = Key { root, fl_scale };
                let scale = degrees_of(key);
                assert_eq!(scale.root, root);
                assert_eq!(scale.steps, intervals(key));
                for midi_key in 0..128 {
                    let brute = intervals(key).contains(&((midi_key - root).rem_euclid(12) as i32));
                    assert_eq!(scale.contains(midi_key), brute, "scale {fl_scale} root {root} key {midi_key}");
                    assert_eq!(contains(key, midi_key), brute, "scale {fl_scale} root {root} key {midi_key}");
                }
            }
        }
    }

    #[test]
    fn prefers_flats_major_and_minor_roots() {
        for root in 0..12 {
            let major = degrees_of(Key { root, fl_scale: major_scale() });
            assert_eq!(prefers_flats(&major), fifths_of_major(root) < 0, "major root {root}");
            let minor = degrees_of(Key { root, fl_scale: minor_scale() });
            assert_eq!(prefers_flats(&minor), fifths_of_major(root + 3) < 0, "minor root {root}");
            let whole_tone = degrees_of(Key { root, fl_scale: fl_scale_named("Other Whole Tone") });
            assert_eq!(prefers_flats(&whole_tone), fifths_of_major(root) < 0, "whole tone root {root}");
        }
        assert!(!prefers_flats(&Degrees { root: 0, steps: vec![] }));
    }

    #[test]
    fn degree_extreme_keys_do_not_overflow() {
        let scale = degrees_of(Key { root: 0, fl_scale: major_scale() });
        let (shape, root_key) = diatonic_chord(&scale, i32::MIN, DegreeSize::Triad, 0);
        assert_eq!(shape.len(), 3);
        assert!(scale.contains(root_key));
        let (shape, root_key) = diatonic_chord(&scale, i32::MAX, DegreeSize::Ninth, 99);
        assert_eq!(shape.len(), 5);
        assert!(scale.contains(root_key));
        // MIN is pitch class 4 (E in C major, degree III); MAX is 7 (G, degree V)
        assert_eq!(degree_numeral(&scale, i32::MIN, &[i32::MIN, i32::MIN + 4], DegreeSize::Triad), "III");
        assert_eq!(degree_numeral(&scale, i32::MAX, &[i32::MIN], DegreeSize::Seventh), "V7");
    }
}

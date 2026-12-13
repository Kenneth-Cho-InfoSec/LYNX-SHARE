//! Key / scale markers and the scale in force at a point of a pattern. Port of the Piano roll half of
//! `src/core/KeyRegions.h` (and the project-key helpers of `src/core/ProjectKey.h` it uses).

use lynx_core::song::pattern::Pattern;
use lynx_core::song::Marker;

use crate::keys;

/// A key: a root and an index into FL's reference scales.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Key {
    pub root: i32,
    pub fl_scale: i32,
}

pub const DEFAULT_SCALE: i32 = -1; // FL's "Default": the editor's own scale applies again from the marker
pub const NO_SCALE: i32 = -2; // FL's "Black notes": no scale from the marker on

pub fn valid_fl_scale(fl_scale: i32) -> bool {
    fl_scale >= 0 && (fl_scale as usize) < keys::FL_REFERENCE_SCALES.len()
}

pub fn intervals(key: Key) -> &'static [i32] {
    if valid_fl_scale(key.fl_scale) {
        keys::FL_REFERENCE_SCALES[key.fl_scale as usize].intervals
    } else {
        &[]
    }
}

pub fn contains(key: Key, midi_key: i32) -> bool {
    let degree = ((midi_key - key.root) % 12 + 12) % 12;
    intervals(key).contains(&degree)
}

pub fn is_minor(key: Key) -> bool {
    let d = intervals(key);
    d.contains(&3) && !d.contains(&4)
}

pub fn root_name(root: i32) -> &'static str {
    const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    NAMES[(root.rem_euclid(12)) as usize]
}

pub fn name(key: Key) -> String {
    if valid_fl_scale(key.fl_scale) {
        format!("{} {}", root_name(key.root), keys::FL_REFERENCE_SCALES[key.fl_scale as usize].name)
    } else {
        String::new()
    }
}

pub fn major_scale() -> i32 {
    keys::fl_scale_named("Major (Ionian)")
}

pub fn minor_scale() -> i32 {
    keys::fl_scale_named("Minor Natural (Aeolian)")
}

/// What applies at a point: the editor's own scale, no scale, or a key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub kind: StateKind,
    pub value: Key,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StateKind {
    #[default]
    Editor,
    None,
    Key,
}

pub fn is_key_marker(m: &Marker) -> bool {
    m.action == Marker::KEY_SCALE
}

/// The key a key marker sets; None for Default / Black notes.
pub fn key_of(m: &Marker) -> Option<Key> {
    if !is_key_marker(m) || !valid_fl_scale(m.key_fl_scale) {
        return None;
    }
    Some(Key { root: m.key_root.rem_euclid(12), fl_scale: m.key_fl_scale })
}

pub fn state_of(m: &Marker) -> State {
    if let Some(k) = key_of(m) {
        return State { kind: StateKind::Key, value: k };
    }
    State { kind: if m.key_fl_scale == NO_SCALE { StateKind::None } else { StateKind::Editor }, value: Key::default() }
}

pub fn has_key_markers(p: &Pattern) -> bool {
    p.markers.iter().any(is_key_marker)
}

/// The key marker in force at `tick` (the last one at or before it).
pub fn marker_index_at(p: &Pattern, tick: i64) -> Option<usize> {
    let mut found: Option<usize> = None;
    for (i, m) in p.markers.iter().enumerate() {
        if is_key_marker(m) && m.tick <= tick && found.map(|f| m.tick >= p.markers[f].tick).unwrap_or(true) {
            found = Some(i);
        }
    }
    found
}

pub fn state_at(p: &Pattern, tick: i64) -> State {
    marker_index_at(p, tick).map(|i| state_of(&p.markers[i])).unwrap_or_default()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub from: i64,
    pub to: i64,
    pub state: State,
}

/// The pattern from 0 to `end`, each span with what applies in it.
pub fn spans(p: &Pattern, end: i64) -> Vec<Span> {
    let mut cuts: Vec<(i64, State)> = Vec::new();
    for m in &p.markers {
        if is_key_marker(m) && m.tick < end {
            if cuts.last().map(|c| c.0) == Some(m.tick) {
                cuts.last_mut().unwrap().1 = state_of(m);
            } else {
                cuts.push((m.tick, state_of(m)));
            }
        }
    }
    cuts.sort_by_key(|c| c.0);
    let mut out = Vec::new();
    let mut at = 0;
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

pub fn name_of(s: State) -> String {
    match s.kind {
        StateKind::Key => name(s.value),
        StateKind::None => "Black notes".to_string(),
        StateKind::Editor => "Default".to_string(),
    }
}

/// Gives a marker the key `s`; the marker is renamed after it unless the user typed a name.
pub fn set_state(m: &mut Marker, s: State) {
    let old_name = if is_key_marker(m) { name_of(state_of(m)) } else { String::new() };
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
        m.name = name_of(s);
    }
}

pub fn key_marker(tick: i64, s: State) -> Marker {
    let mut m = Marker::default();
    m.tick = tick.max(0);
    set_state(&mut m, s);
    m
}

/// FL's Add key marker: a key marker at `tick` (one already there takes the new key).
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
    p.markers.sort_by_key(|x| x.tick);
    for i in (0..p.markers.len()).rev() {
        if p.markers[i] == m {
            return i as i32;
        }
    }
    -1
}

/// LYNX extra: the key `s` over `[from, to)` only.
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

// --- the scale degrees in force ---------------------------------------------------------------

/// A scale as pitch classes: its root and the degrees above it (empty = none).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Degrees {
    pub root: i32,
    pub steps: Vec<i32>,
}

impl Degrees {
    pub fn valid(&self) -> bool {
        !self.steps.is_empty()
    }

    pub fn contains(&self, midi_key: i32) -> bool {
        let d = (midi_key - self.root).rem_euclid(12);
        self.steps.contains(&d)
    }
}

pub fn degrees_of(k: Key) -> Degrees {
    Degrees { root: k.root, steps: intervals(k).to_vec() }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DegreeSize {
    #[default]
    Triad,
    Sixth,
    Seventh,
    Ninth,
}

/// The clicked key's chord in `scale`; returns the keys relative to the snapped root and the root itself.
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
    for (i, &s) in scale.steps.iter().enumerate() {
        if s == rel {
            degree = i as i32;
        }
    }
    let above = |k: i32| {
        let d = degree + k;
        scale.steps[(d % n) as usize] + 12 * (d / n) - scale.steps[degree as usize]
    };
    let mut out = vec![0, above(2), above(4)];
    match size {
        DegreeSize::Sixth => out.push(above(5)),
        DegreeSize::Seventh | DegreeSize::Ninth => out.push(above(6)),
        DegreeSize::Triad => {}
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

pub fn fifths_of_major(root: i32) -> i32 {
    let f = root.rem_euclid(12) * 7 % 12;
    if f > 6 {
        f - 12
    } else {
        f
    }
}

/// Whether a scale's chords are spelled with flats.
pub fn prefers_flats(d: &Degrees) -> bool {
    if !d.valid() {
        return false;
    }
    let has = |v: i32| d.steps.contains(&v);
    let minor = has(3) && !has(4);
    if d.steps.len() == 7 {
        for parent in 0..12 {
            let key = Key { root: parent, fl_scale: major_scale() };
            if d.steps.iter().all(|&s| contains(key, d.root + s)) {
                return fifths_of_major(parent) < 0;
            }
        }
    }
    fifths_of_major(if minor { d.root + 3 } else { d.root }) < 0
}

/// The roman numeral of the degree chord (I, ii, iii°…).
pub fn degree_numeral(scale: &Degrees, root_key: i32, chord_keys: &[i32], size: DegreeSize) -> String {
    const UPPER: [&str; 7] = ["I", "II", "III", "IV", "V", "VI", "VII"];
    if !scale.valid() || chord_keys.is_empty() {
        return String::new();
    }
    let rel = (root_key - scale.root).rem_euclid(12);
    let mut degree = 0;
    for (i, &s) in scale.steps.iter().enumerate() {
        if s == rel {
            degree = i;
        }
    }
    let pcs: Vec<i32> = chord_keys.iter().map(|&k| (k - root_key).rem_euclid(12)).collect();
    let has = |v: i32| pcs.contains(&v);
    let minor_third = has(3) && !has(4);
    let dim = minor_third && has(6) && !has(7);
    let aug = has(4) && has(8) && !has(7);
    let mut s = if degree < 7 { UPPER[degree].to_string() } else { (degree + 1).to_string() };
    if minor_third {
        s = s.to_lowercase();
    }
    if dim {
        s.push('°');
    } else if aug {
        s.push('+');
    }
    s.push_str(match size {
        DegreeSize::Ninth => "9",
        DegreeSize::Seventh => "7",
        DegreeSize::Sixth => "6",
        DegreeSize::Triad => "",
    });
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_markers_and_regions() {
        let mut list = Vec::new();
        let dorian = State { kind: StateKind::Key, value: Key { root: 0, fl_scale: keys::fl_scale_named("Other Dorian") } };
        let m = key_marker(0, dorian);
        list.push(m);
        assert_eq!(state_at_markers(&list, 8 * lynx_core::song::meter::PPQ), dorian);

        let a_minor = State { kind: StateKind::Key, value: Key { root: 9, fl_scale: minor_scale() } };
        let mut p = Pattern::default();
        assert_eq!(add_key_marker(&mut p, 0, dorian), 0);
        assert_eq!(add_key_marker(&mut p, 0, a_minor), 0);
        assert_eq!(p.markers.len(), 1);
        assert_eq!(p.markers[0].name, "A Minor Natural (Aeolian)");
        assert_eq!(state_at(&p, 0), a_minor);

        add_key_region(&mut p, 100, 200, State { kind: StateKind::None, value: Key::default() });
        assert_eq!(state_at(&p, 99), a_minor);
        assert_eq!(state_at(&p, 150).kind, StateKind::None);
        assert_eq!(state_at(&p, 200), a_minor); // brought back at the end
    }

    fn state_at_markers(markers: &[Marker], tick: i64) -> State {
        let mut found: Option<&Marker> = None;
        for m in markers {
            if is_key_marker(m) && m.tick <= tick && found.map(|f| m.tick >= f.tick).unwrap_or(true) {
                found = Some(m);
            }
        }
        found.map(state_of).unwrap_or_default()
    }

    #[test]
    fn spans_and_names() {
        let mut p = Pattern::default();
        let a = State { kind: StateKind::Key, value: Key { root: 9, fl_scale: minor_scale() } };
        add_key_marker(&mut p, 0, a);
        add_key_marker(&mut p, 100, State { kind: StateKind::Editor, value: Key::default() });
        let s = spans(&p, 200);
        assert_eq!(s.len(), 2);
        assert_eq!(s[0], Span { from: 0, to: 100, state: a });
        assert_eq!(s[1].state.kind, StateKind::Editor);
        assert_eq!(name(a.value), "A Minor Natural (Aeolian)");
    }

    #[test]
    fn degree_chords() {
        let c = Degrees { root: 0, steps: vec![0, 2, 4, 5, 7, 9, 11] };
        let (chord, root) = diatonic_chord(&c, 60, DegreeSize::Triad, 0);
        assert_eq!(root, 60);
        assert_eq!(chord, vec![0, 4, 7]);
        let (chord, root) = diatonic_chord(&c, 62, DegreeSize::Triad, 0);
        assert_eq!(root, 62);
        assert_eq!(chord, vec![0, 3, 7]);
        let (seventh, _) = diatonic_chord(&c, 62, DegreeSize::Seventh, 0);
        assert_eq!(seventh, vec![0, 3, 7, 10]);
        let (inv, _) = diatonic_chord(&c, 60, DegreeSize::Triad, 1);
        assert_eq!(inv, vec![4, 7, 12]);
        assert_eq!(degree_numeral(&c, 62, &[62, 65, 69], DegreeSize::Triad), "ii");
        assert_eq!(degree_numeral(&c, 71, &[71, 74, 77], DegreeSize::Triad), "vii°");
        assert!(!prefers_flats(&c));
        assert!(prefers_flats(&Degrees { root: 10, steps: vec![0, 2, 3, 5, 7, 8, 10] })); // Bb minor
    }
}

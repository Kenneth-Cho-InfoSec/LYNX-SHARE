//! The project's key (round 184a, design D13): ONE accessor over the one store, `Song::scale_highlight` — FL's own
//! project scale (.flp event 0xF3: FL's reference-scale index + root; −1 Default, −2 Black notes = FL's default and
//! "no key" here, −3 Automatic). No other model holds a key. Port of `core/ProjectKey.h`; the FL reference-scale and
//! LYNX scale tables are the ones of `core/NoteTools.cpp` (`flReferenceScales()` / `scales()`), vendored here as the
//! other scales ports in the workspace do, since this crate sees only its own Song model.

use crate::song::clip::{Clip, ClipKind};
use crate::song::project::ClipGridSlot;
use crate::song::song::Song;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Key {
    pub root: i32,     // 0 = C … 11 = B
    pub fl_scale: i32, // index into `fl_reference_scales()` (what .flp 0xF3 stores)
}

pub const NO_KEY: i32 = -2; // FL's "Black notes" highlight, its default: no key chosen

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FlReferenceScale {
    pub name: &'static str,
    pub intervals: &'static [i32],
}

/// FL Studio's Piano Roll reference scales (FL's alphabetical order; the index is what .flp 0xF3 stores).
/// Port of `notetools::flReferenceScales()` in `core/NoteTools.cpp`.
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

pub fn fl_reference_scales() -> &'static [FlReferenceScale] {
    FL_REFERENCE_SCALES
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScaleInfo {
    pub name: &'static str,
    pub intervals: &'static [i32],
}

/// LYNX's own scale list (`notetools::scales()` in `core/NoteTools.cpp`; [0] = no scale), which the Piano roll's
/// snap uses. Only the intervals are needed to map an FL reference scale onto it.
pub const LYNX_SCALES: &[ScaleInfo] = &[
    ScaleInfo { name: "No scale", intervals: &[] },
    ScaleInfo { name: "Major", intervals: &[0, 2, 4, 5, 7, 9, 11] },
    ScaleInfo { name: "Natural minor", intervals: &[0, 2, 3, 5, 7, 8, 10] },
    ScaleInfo { name: "Harmonic minor", intervals: &[0, 2, 3, 5, 7, 8, 11] },
    ScaleInfo { name: "Major pentatonic", intervals: &[0, 2, 4, 7, 9] },
    ScaleInfo { name: "Minor pentatonic", intervals: &[0, 3, 5, 7, 10] },
    ScaleInfo { name: "Blues", intervals: &[0, 3, 5, 6, 7, 10] },
    ScaleInfo { name: "Dorian", intervals: &[0, 2, 3, 5, 7, 9, 10] },
    ScaleInfo { name: "Phrygian", intervals: &[0, 1, 3, 5, 7, 8, 10] },
];

pub fn scales() -> &'static [ScaleInfo] {
    LYNX_SCALES
}

pub fn valid_fl_scale(fl_scale: i32) -> bool {
    fl_scale >= 0 && (fl_scale as usize) < FL_REFERENCE_SCALES.len()
}

/// The project's key; `None` when none is chosen (FL's Default, Black notes, Automatic, or an unknown index).
pub fn get(song: &Song) -> Option<Key> {
    let h = &song.scale_highlight;
    if !valid_fl_scale(h.scale) {
        return None;
    }
    Some(Key { root: h.root.clamp(0, 11), fl_scale: h.scale })
}

// A grid clip's scale — its own (`ClipGridSlot::own_scale`) or the project's key — and the key its tools use: that
// scale while the clip's Scale Mode is on, else none (round 190hr).
pub fn clip_scale(slot: &ClipGridSlot, song: &Song) -> Option<Key> {
    if !slot.own_scale {
        return get(song);
    }
    if !valid_fl_scale(slot.scale_index as i32) {
        return None;
    }
    Some(Key { root: (slot.scale_root as i32).clamp(0, 11), fl_scale: slot.scale_index as i32 })
}

pub fn clip_key(slot: &ClipGridSlot, song: &Song) -> Option<Key> {
    if slot.scale_on { clip_scale(slot, song) } else { None }
}

/// The scale's degrees above the root (FL's table), e.g. { 0, 2, 4, 5, 7, 9, 11 } for Major; empty for an invalid index.
pub fn intervals(key: &Key) -> &'static [i32] {
    if valid_fl_scale(key.fl_scale) {
        FL_REFERENCE_SCALES[key.fl_scale as usize].intervals
    } else {
        &[]
    }
}

/// A key is "minor" when its scale has a minor third and no major third (Minor, Dorian, Phrygian, minor pentatonic…).
pub fn is_minor(key: &Key) -> bool {
    let d = intervals(key);
    d.contains(&3) && !d.contains(&4)
}

/// The semitones (−6 … +5) that move a loop in `loop_root` (major, or minor) to the project's key: the nearest move
/// between the two keys' relative-major roots, so A minor and C major (the same notes) need none, and G minor → D
/// minor is −5.
pub fn loop_shift(loop_root: i32, loop_minor: bool, project: &Key) -> i32 {
    let from = (loop_root + if loop_minor { 3 } else { 0 }).rem_euclid(12);
    let to = (project.root + if is_minor(project) { 3 } else { 0 }).rem_euclid(12);
    let d = (to - from).rem_euclid(12); // 0..11
    if d >= 6 { d - 12 } else { d }
}

pub(crate) fn retune_clip_inner(c: &mut Clip, project: Option<&Key>, loop_key: Option<(i32, bool)>) {
    if c.kind != ClipKind::Audio {
        return;
    }
    let mut target = 0;
    if c.follow_key {
        if let (Some(project), Some((loop_root, loop_minor))) = (project, loop_key) {
            target = loop_shift(loop_root, loop_minor, project);
        }
    }
    if target == c.key_shift as i32 {
        return;
    }
    let own = c.pitch - c.key_shift as f32;
    c.pitch = (own + target as f32).clamp(-12.0, 12.0);
    c.key_shift = (c.pitch - own).round() as i8; // std::lround
}

/// Moves an audio clip that follows the key to the project's key, and a clip that stopped following back to its own
/// key: the move lives in the clip's pitch (`Clip::key_shift`), so the user's own pitch on top stays.
pub fn retune_clip(c: &mut Clip, song: &Song, project: Option<&Key>) {
    let loop_key = if c.follow_key && project.is_some() && c.channel >= 0 && (c.channel as usize) < song.channels.size() {
        let s = &song.channels[c.channel as usize].sampler;
        if s.loop_key_root >= 0 { Some((s.loop_key_root, s.loop_key_minor)) } else { None }
    } else {
        None
    };
    retune_clip_inner(c, project, loop_key);
}

pub fn retune_followers(song: &mut Song) {
    let project = get(song);
    // snapshot the channels' loop keys: the clip lists are borrowed mutably below
    let loop_keys: Vec<Option<(i32, bool)>> = song
        .channels
        .iter()
        .map(|ch| {
            let s = &ch.sampler;
            if s.loop_key_root >= 0 { Some((s.loop_key_root, s.loop_key_minor)) } else { None }
        })
        .collect();
    song.for_each_clip_list(|list| {
        for c in list.iter_mut() {
            let loop_key = if c.follow_key && project.is_some() && c.channel >= 0 {
                loop_keys.get(c.channel as usize).copied().flatten()
            } else {
                None
            };
            retune_clip_inner(c, project.as_ref(), loop_key);
        }
    });
}

/// Sets (or, with `None`, clears) the project's key. An invalid scale clears the key; the root is wrapped into
/// 0…11. Clips that follow the key move with it, in the same edit.
pub fn set(song: &mut Song, key: Option<Key>) {
    match key {
        Some(key) if valid_fl_scale(key.fl_scale) => {
            song.scale_highlight = crate::song::song::ScaleHighlight { scale: key.fl_scale, root: key.root.rem_euclid(12) };
        }
        _ => {
            song.scale_highlight = crate::song::song::ScaleHighlight { scale: NO_KEY, root: 0 };
        }
    }
    retune_followers(song);
}

/// The `scales()` index with the same degrees as FL's reference scale `fl_scale`; 0 = none listed.
pub fn scale_for_fl_reference(fl_index: i32) -> i32 {
    if !valid_fl_scale(fl_index) {
        return 0;
    }
    let intervals = FL_REFERENCE_SCALES[fl_index as usize].intervals;
    for (s, scale) in LYNX_SCALES.iter().enumerate().skip(1) {
        if scale.intervals == intervals {
            return s as i32;
        }
    }
    0
}

/// LYNX's own scale list index with the same degrees; 0 = none listed.
pub fn lynx_scale(key: &Key) -> i32 {
    scale_for_fl_reference(key.fl_scale)
}

/// Whether a MIDI key is in the key's scale.
pub fn contains(key: &Key, midi_key: i32) -> bool {
    let degree = (midi_key - key.root).rem_euclid(12);
    intervals(key).contains(&degree)
}

/// The root (sharps), wrapping any root into 0…11.
pub fn root_name(root: i32) -> &'static str {
    const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    NAMES[root.rem_euclid(12) as usize]
}

/// "A Minor Natural (Aeolian)": the root (sharps) and FL's scale name; empty for an invalid scale.
pub fn name(key: &Key) -> String {
    if valid_fl_scale(key.fl_scale) {
        format!("{} {}", root_name(key.root), FL_REFERENCE_SCALES[key.fl_scale as usize].name)
    } else {
        String::new()
    }
}

/// The Key button's short scale name: "major", "minor", "blues"… for the scales the menu lists first; FL's own name
/// for the rest. Empty for an invalid index.
pub fn short_scale_name(fl_scale: i32) -> &'static str {
    if !valid_fl_scale(fl_scale) {
        return "";
    }
    const SHORT_NAMES: [(&str, &str); 10] = [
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
    for (fl, short) in SHORT_NAMES {
        if full == fl {
            return short;
        }
    }
    full
}

/// The Key menu's order: the common scales first (Major, Minor, the pentatonics, Blues, Harmonic minor, the modes),
/// then the rest of FL's list in its own order. Every FL index appears once.
pub fn common_first() -> Vec<i32> {
    let mut out: Vec<i32> = Vec::new();
    for wanted in [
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
    ] {
        for (i, s) in FL_REFERENCE_SCALES.iter().enumerate() {
            if s.name == wanted {
                out.push(i as i32);
            }
        }
    }
    for i in 0..FL_REFERENCE_SCALES.len() as i32 {
        if !out.contains(&i) {
            out.push(i);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::clip::Clip;
    use crate::song::project::{ClipGrid, ClipGridSlot};

    fn fl_named(name: &str) -> i32 {
        FL_REFERENCE_SCALES.iter().position(|s| s.name == name).map(|i| i as i32).unwrap_or(-1)
    }

    // simple184a_project_key_get_set (ProjectKey184aTests.inc)
    #[test]
    fn project_key_get_set() {
        let mut s = Song::default();
        assert_eq!(get(&s), None); // a new project: FL's "Black notes", no key
        assert_eq!(s.scale_highlight.scale, NO_KEY);
        let minor = common_first()[1];
        set(&mut s, Some(Key { root: 9, fl_scale: minor }));
        assert_eq!((s.scale_highlight.scale, s.scale_highlight.root), (minor, 9));
        assert_eq!(get(&s), Some(Key { root: 9, fl_scale: minor }));
        assert_eq!(name(&get(&s).unwrap()), "A Minor Natural (Aeolian)");
        set(&mut s, Some(Key { root: -3, fl_scale: 0 })); // root wrapped
        assert_eq!((s.scale_highlight.root, s.scale_highlight.scale), (9, 0));
        set(&mut s, Some(Key { root: 2, fl_scale: 9999 })); // invalid scale: cleared
        assert_eq!(get(&s), None);
        set(&mut s, Some(Key { root: 2, fl_scale: 0 }));
        set(&mut s, None);
        assert!(get(&s).is_none() && s.scale_highlight.scale == NO_KEY);
        // FL's Default (-1) and Automatic (-3) are no key here either
        s.scale_highlight = crate::song::song::ScaleHighlight { scale: -1, root: 4 };
        assert_eq!(get(&s), None);
        s.scale_highlight = crate::song::song::ScaleHighlight { scale: -3, root: 4 };
        assert_eq!(get(&s), None);
    }

    // simple184a_project_key_scales (ProjectKey184aTests.inc)
    #[test]
    fn project_key_scales() {
        let list = fl_reference_scales();
        let order = common_first();
        assert_eq!(order.len(), list.len());
        let mut sorted = order.clone();
        sorted.sort_unstable();
        assert!(sorted.windows(2).all(|w| w[0] != w[1])); // each once
        assert_eq!(list[order[0] as usize].name, "Major (Ionian)");
        assert_eq!(list[order[1] as usize].name, "Minor Natural (Aeolian)");
        let c_major = Key { root: 0, fl_scale: order[0] };
        assert_eq!(intervals(&c_major), &[0, 2, 4, 5, 7, 9, 11]);
        assert!(contains(&c_major, 64) && !contains(&c_major, 61) && contains(&c_major, 0));
        let a_minor = Key { root: 9, fl_scale: order[1] };
        assert!(contains(&a_minor, 60) && contains(&a_minor, 69) && !contains(&a_minor, 68));
        assert!(lynx_scale(&c_major) > 0); // LYNX's own list has Major (the Piano roll's snap)
        assert!(intervals(&Key { root: 0, fl_scale: -1 }).is_empty());
        assert_eq!(root_name(13), "C#");
        assert_eq!(root_name(-1), "B");
        // the lynxScale mapping of the other listed scales (NoteTools::scaleForFlReference)
        assert_eq!(lynx_scale(&a_minor), 2); // Natural minor
        assert_eq!(lynx_scale(&Key { root: 0, fl_scale: fl_named("Minor Harmonic") }), 3);
        assert_eq!(lynx_scale(&Key { root: 0, fl_scale: fl_named("Other Blues") }), 6);
        assert_eq!(lynx_scale(&Key { root: 0, fl_scale: fl_named("Major Bulgarian") }), 0); // not in LYNX's list
        assert_eq!(scale_for_fl_reference(-2), 0);
        assert_eq!(scale_for_fl_reference(9999), 0);
    }

    // simple184a_key_short_names (KeyGuess184aTests.inc, the projectkey half)
    #[test]
    fn short_names() {
        let order = common_first();
        assert_eq!(short_scale_name(order[0]), "major");
        assert_eq!(short_scale_name(order[1]), "minor");
        for i in 0..10 {
            // the menu's common scales all have a short name
            assert_ne!(short_scale_name(order[i]), FL_REFERENCE_SCALES[order[i] as usize].name, "{i}");
        }
        assert_eq!(
            short_scale_name(*order.last().unwrap()),
            FL_REFERENCE_SCALES[*order.last().unwrap() as usize].name
        ); // the rest: FL's name
        assert_eq!(short_scale_name(-2), "");
        assert_eq!(short_scale_name(9999), "");
    }

    // simple190ds_loops_follow_the_project_key (the projectkey half: SimpleNext190dsTests.inc)
    #[test]
    fn loop_shift_and_retune_followers() {
        let g_minor = Key { root: 7, fl_scale: fl_named("Minor Natural (Aeolian)") };
        let c_major = Key { root: 0, fl_scale: fl_named("Major (Ionian)") };
        assert_eq!(loop_shift(2, true, &g_minor), 5); // D minor → G minor
        assert_eq!(loop_shift(9, true, &c_major), 0); // A minor in C major: the same notes
        assert_eq!(loop_shift(7, false, &c_major), 5); // G → C: +5 (not −7)
        assert_eq!(loop_shift(6, false, &c_major), -6); // the tritone goes down
        for from in 0..12 {
            for to in 0..12 {
                let s = loop_shift(from, false, &Key { root: to, fl_scale: c_major.fl_scale });
                assert!((-6..=5).contains(&s) && (from + s).rem_euclid(12) == to);
            }
        }
        assert!(is_minor(&g_minor) && !is_minor(&c_major));

        // a song with two loop clips (one following) and the user's own pitch on one: the move lives in the clip pitch
        let mut s = Song::default();
        s.channels.push(Default::default());
        s.channels.push(Default::default());
        s.channels.edit()[0].sampler.loop_key_root = 2; // D minor
        s.channels.edit()[0].sampler.loop_key_minor = true;
        s.channels.edit()[1].sampler.loop_key_root = 7; // G minor
        s.channels.edit()[1].sampler.loop_key_minor = true;
        let mut a = Clip { kind: ClipKind::Audio, channel: 0, ..Default::default() };
        let mut b = Clip { kind: ClipKind::Audio, channel: 1, pitch: 1.0, ..Default::default() };
        let pat = Clip { kind: ClipKind::Pattern, ..Default::default() };
        s.playlist.push(a.clone());
        s.playlist.push(b.clone());
        s.playlist.push(pat);
        set(&mut s, Some(g_minor)); // nothing follows yet: nothing moves
        assert_eq!((s.playlist[0].pitch, s.playlist[1].pitch), (0.0, 1.0));
        a.follow_key = true;
        b.follow_key = true;
        s.playlist.edit()[0] = a;
        s.playlist.edit()[1] = b;
        retune_followers(&mut s);
        assert_eq!((s.playlist[0].key_shift, s.playlist[0].pitch), (5, 5.0));
        assert_eq!((s.playlist[1].key_shift, s.playlist[1].pitch), (0, 1.0));
        // the key moves: every follower moves, the user's pitch stays on top
        set(&mut s, Some(Key { root: 9, fl_scale: fl_named("Minor Natural (Aeolian)") }));
        assert_eq!((s.playlist[0].key_shift, s.playlist[0].pitch), (-5, -5.0));
        assert_eq!((s.playlist[1].key_shift, s.playlist[1].pitch), (2, 3.0));
        // no key: back to their own keys
        set(&mut s, None);
        assert_eq!((s.playlist[0].key_shift, s.playlist[0].pitch), (0, 0.0));
        assert_eq!((s.playlist[1].key_shift, s.playlist[1].pitch), (0, 1.0));
        // the clip pitch's ±12 limit: the user's +10 and a +5 move stop at +12; switching off gives back exactly +10
        s.channels.edit()[0].sampler.loop_key_root = 4; // E minor
        s.channels.edit()[0].sampler.loop_key_minor = true;
        set(&mut s, Some(Key { root: 9, fl_scale: fl_named("Minor Natural (Aeolian)") })); // E minor → A minor: +5
        assert_eq!((s.playlist[0].key_shift, s.playlist[0].pitch), (5, 5.0));
        s.playlist.edit()[0].pitch = 10.0 + s.playlist[0].key_shift as f32;
        set(&mut s, Some(g_minor)); // E minor → G minor: +3
        assert_eq!((s.playlist[0].pitch, s.playlist[0].key_shift), (12.0, 2));
        s.playlist.edit()[0].follow_key = false;
        retune_followers(&mut s);
        assert_eq!(s.playlist[0].pitch, 10.0);
        // the clip grid's clips move too
        let mut g = Song::default();
        g.channels.push(Default::default());
        g.channels.edit()[0].sampler.loop_key_root = 2;
        g.channels.edit()[0].sampler.loop_key_minor = true;
        let mut grid_clip = Clip { kind: ClipKind::Audio, channel: 0, follow_key: true, ..Default::default() };
        g.clip_grid = Some(ClipGrid::default());
        g.clip_grid.as_mut().unwrap().clips.push(std::mem::take(&mut grid_clip));
        set(&mut g, Some(g_minor));
        assert_eq!(g.clip_grid.as_ref().unwrap().clips[0].key_shift, 5);
    }

    // DetailView190hrTests.inc (the clipScale / clipKey half)
    #[test]
    fn clip_scale_and_key() {
        let mut s = Song::default();
        set(&mut s, Some(Key { root: 0, fl_scale: common_first()[0] }));
        let mut slot = ClipGridSlot::default(); // follows the project's key
        assert_eq!(clip_key(&slot, &s), get(&s));
        slot.scale_on = false;
        assert_eq!(clip_key(&slot, &s), None);
        slot.scale_on = true;
        slot.own_scale = true;
        slot.scale_root = -1; // invalid until a scale index is set (clamped root below)
        slot.scale_index = common_first()[0] as i16;
        let own = clip_key(&slot, &s).unwrap();
        assert_eq!(own.root, 0); // clamped into 0…11
        slot.scale_root = 9;
        assert_eq!(clip_key(&slot, &s).unwrap().root, 9);
        slot.scale_index = -2;
        assert_eq!(clip_key(&slot, &s), None);
    }
}

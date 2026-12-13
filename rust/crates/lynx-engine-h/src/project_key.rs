//! The project's key. Port of `src/core/ProjectKey.h` (round 184a, design D13), with FL's reference scale table
//! from `src/core/NoteTools.cpp`.
//!
//! One accessor over the one store, `Song::scale_highlight` (FL's own project scale, .flp event 0xF3). No other model
//! holds a key: the Simple workflow's Key button, Scale keys, the Chord pad and the Clip-launch clip column all read
//! and write it through these functions.

use lynx_core::song::project::ClipGridSlot;
use lynx_core::song::song::Song;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Key {
    pub root: i32,
    pub fl_scale: i32,
}

/// FL's "Black notes" highlight, its default: no key chosen.
pub const NO_KEY: i32 = -2;

pub struct ReferenceScale {
    pub name: &'static str,
    pub intervals: &'static [i32],
}

pub struct ScaleInfo {
    pub name: &'static str,
    pub intervals: &'static [i32],
}

/// FL's reference scales, in its menu order (what .flp 0xF3 holds).
pub fn fl_reference_scales() -> &'static [ReferenceScale] {
    const LIST: &[ReferenceScale] = &[
        ReferenceScale { name: "Major (Ionian)", intervals: &[0, 2, 4, 5, 7, 9, 11] },
        ReferenceScale { name: "Major Bebop", intervals: &[0, 2, 4, 5, 7, 8, 9, 11] },
        ReferenceScale { name: "Major Bulgarian", intervals: &[0, 2, 5, 6, 8, 9, 11] },
        ReferenceScale { name: "Major Hexatonic", intervals: &[0, 2, 4, 5, 7, 9] },
        ReferenceScale { name: "Major Pentatonic", intervals: &[0, 2, 4, 7, 9] },
        ReferenceScale { name: "Major Persian", intervals: &[0, 1, 4, 5, 6, 8, 11] },
        ReferenceScale { name: "Major Polymode", intervals: &[0, 2, 3, 5, 6, 8, 10, 11] },
        ReferenceScale { name: "Minor Harmonic", intervals: &[0, 2, 3, 5, 7, 8, 11] },
        ReferenceScale { name: "Minor Hungarian", intervals: &[0, 2, 3, 6, 7, 8, 11] },
        ReferenceScale { name: "Minor Melodic", intervals: &[0, 2, 3, 5, 7, 9, 11] },
        ReferenceScale { name: "Minor Natural (Aeolian)", intervals: &[0, 2, 3, 5, 7, 8, 10] },
        ReferenceScale { name: "Minor Neapolitan", intervals: &[0, 1, 3, 5, 7, 8, 11] },
        ReferenceScale { name: "Minor Pentatonic", intervals: &[0, 3, 5, 7, 10] },
        ReferenceScale { name: "Minor Polymode", intervals: &[0, 1, 2, 4, 5, 7, 8, 10] },
        ReferenceScale { name: "Minor Romanian", intervals: &[0, 2, 3, 6, 7, 9, 10] },
        ReferenceScale { name: "Other Arabic", intervals: &[0, 1, 4, 5, 7, 8, 11] },
        ReferenceScale { name: "Other Bebop Dominant", intervals: &[0, 2, 4, 5, 7, 9, 10, 11] },
        ReferenceScale { name: "Other Blues Nonatonic", intervals: &[0, 2, 3, 4, 5, 6, 7, 9, 10] },
        ReferenceScale { name: "Other Blues", intervals: &[0, 3, 5, 6, 7, 10] },
        ReferenceScale { name: "Other Diminished", intervals: &[0, 2, 3, 5, 6, 8, 9, 11] },
        ReferenceScale { name: "Other Dorian", intervals: &[0, 2, 3, 5, 7, 9, 10] },
        ReferenceScale { name: "Other Eastern", intervals: &[0, 2, 3, 5, 7, 8, 10, 11] },
        ReferenceScale { name: "Other Egyptian", intervals: &[0, 2, 5, 7, 10] },
        ReferenceScale { name: "Other Enigmatic", intervals: &[0, 1, 4, 6, 8, 10, 11] },
        ReferenceScale { name: "Other Hirajoshi", intervals: &[0, 2, 3, 7, 8] },
        ReferenceScale { name: "Other Iwato", intervals: &[0, 1, 5, 6, 10] },
        ReferenceScale { name: "Other Japanese Insen", intervals: &[0, 1, 5, 7, 10] },
        ReferenceScale { name: "Other Locrian Super", intervals: &[0, 1, 3, 4, 6, 8, 10] },
        ReferenceScale { name: "Other Locrian", intervals: &[0, 1, 3, 5, 6, 8, 10] },
        ReferenceScale { name: "Other Lydian", intervals: &[0, 2, 4, 6, 7, 9, 11] },
        ReferenceScale { name: "Other Mixolydian", intervals: &[0, 2, 4, 5, 7, 9, 10] },
        ReferenceScale { name: "Other Neapolitan", intervals: &[0, 1, 3, 5, 7, 9, 11] },
        ReferenceScale { name: "Other Phrygian Dominant", intervals: &[0, 1, 4, 5, 7, 8, 10] },
        ReferenceScale { name: "Other Phrygian", intervals: &[0, 1, 3, 5, 7, 8, 10] },
        ReferenceScale { name: "Other Piongio", intervals: &[0, 2, 5, 7, 9, 10] },
        ReferenceScale { name: "Other Prometheus", intervals: &[0, 2, 4, 6, 9, 10] },
        ReferenceScale { name: "Other Whole Tone", intervals: &[0, 2, 4, 6, 8, 10] },
    ];
    LIST
}

/// LYNX's own scale list (the Piano roll's snap): [0] = no scale.
pub fn scales() -> &'static [ScaleInfo] {
    const LIST: &[ScaleInfo] = &[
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
    LIST
}

pub fn valid_fl_scale(fl_scale: i32) -> bool {
    fl_scale >= 0 && fl_scale < fl_reference_scales().len() as i32
}

/// The project's key; `None` when none is chosen (FL's Default, Black notes, Automatic, or an unknown index).
pub fn get(song: &Song) -> Option<Key> {
    let h = song.scale_highlight;
    if !valid_fl_scale(h.scale) {
        return None;
    }
    Some(Key { root: h.root.clamp(0, 11), fl_scale: h.scale })
}

/// A grid clip's scale: its own or the project's key.
pub fn clip_scale(slot: &ClipGridSlot, song: &Song) -> Option<Key> {
    if !slot.own_scale {
        return get(song);
    }
    if !valid_fl_scale(slot.scale_index as i32) {
        return None;
    }
    Some(Key { root: (slot.scale_root as i32).clamp(0, 11), fl_scale: slot.scale_index as i32 })
}

/// The key a grid clip's tools use: its scale while Scale Mode is on, else none.
pub fn clip_key(slot: &ClipGridSlot, song: &Song) -> Option<Key> {
    if slot.scale_on { clip_scale(slot, song) } else { None }
}

/// The scale's degrees above the root (FL's table), e.g. { 0, 2, 4, 5, 7, 9, 11 } for Major.
pub fn intervals(key: Key) -> &'static [i32] {
    if valid_fl_scale(key.fl_scale) { fl_reference_scales()[key.fl_scale as usize].intervals } else { &[] }
}

/// A key is "minor" when its scale has a minor third and no major third.
pub fn is_minor(key: Key) -> bool {
    let d = intervals(key);
    d.contains(&3) && !d.contains(&4)
}

/// The semitones (-6..+5) that move a loop in `loop_root` (major or minor) to the project's key.
pub fn loop_shift(loop_root: i32, loop_minor: bool, project: Key) -> i32 {
    let from = ((loop_root + if loop_minor { 3 } else { 0 }) % 12 + 12) % 12;
    let to = ((project.root + if is_minor(project) { 3 } else { 0 }) % 12 + 12) % 12;
    let d = ((to - from) % 12 + 12) % 12;
    if d >= 6 { d - 12 } else { d }
}

fn retune_clip_with(c: &mut lynx_core::song::clip::Clip, channel_keys: &[(i32, bool)], project: Option<Key>) {
    use lynx_core::song::clip::ClipKind;
    if c.kind != ClipKind::Audio {
        return;
    }
    let mut target = 0;
    if c.follow_key && project.is_some() && c.channel >= 0 && c.channel < channel_keys.len() as i32 {
        let (root, minor) = channel_keys[c.channel as usize];
        if root >= 0 {
            target = loop_shift(root, minor, project.unwrap());
        }
    }
    if target == c.key_shift as i32 {
        return;
    }
    let own = c.pitch - c.key_shift as f32;
    c.pitch = (own + target as f32).clamp(-12.0, 12.0);
    c.key_shift = (c.pitch - own).round() as i8;
}

fn channel_keys(song: &Song) -> Vec<(i32, bool)> {
    song.channels.iter().map(|ch| (ch.sampler.loop_key_root, ch.sampler.loop_key_minor)).collect()
}

/// Moves one audio clip that follows the key to the project's key (its pitch keeps the user's own shift).
pub fn retune_clip(c: &mut lynx_core::song::clip::Clip, song: &Song, project: Option<Key>) {
    retune_clip_with(c, &channel_keys(song), project);
}

pub fn retune_followers(song: &mut Song) {
    let project = get(song);
    let keys = channel_keys(song);
    song.for_each_clip_list(|list| {
        for c in list {
            retune_clip_with(c, &keys, project);
        }
    });
}

/// Sets (or, with `None`, clears) the project's key. One undo step in the app. Clips that follow the key move with it.
pub fn set(song: &mut Song, key: Option<Key>) {
    song.scale_highlight = match key {
        Some(k) if valid_fl_scale(k.fl_scale) => {
            lynx_core::song::song::ScaleHighlight { scale: k.fl_scale, root: ((k.root % 12) + 12) % 12 }
        }
        _ => lynx_core::song::song::ScaleHighlight { scale: NO_KEY, root: 0 },
    };
    retune_followers(song);
}

/// LYNX's own scale list index with the same degrees; 0 = none listed.
pub fn lynx_scale(key: Key) -> i32 {
    if !valid_fl_scale(key.fl_scale) {
        return 0;
    }
    let intervals = fl_reference_scales()[key.fl_scale as usize].intervals;
    for (s, info) in scales().iter().enumerate().skip(1) {
        if info.intervals == intervals {
            return s as i32;
        }
    }
    0
}

/// Whether a MIDI key is in the key's scale.
pub fn contains(key: Key, midi_key: i32) -> bool {
    let degree = ((midi_key - key.root) % 12 + 12) % 12;
    intervals(key).contains(&degree)
}

/// "A", "C#", ... for a root (wrapped into 0..11).
pub fn root_name(root: i32) -> &'static str {
    const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    NAMES[(((root % 12) + 12) % 12) as usize]
}

/// "A Minor Natural (Aeolian)".
pub fn name(key: Key) -> String {
    if valid_fl_scale(key.fl_scale) {
        format!("{} {}", root_name(key.root), fl_reference_scales()[key.fl_scale as usize].name)
    } else {
        String::new()
    }
}

/// The Key button's short scale name: "major", "minor", "blues"... for the scales the menu lists first.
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
    let full = fl_reference_scales()[fl_scale as usize].name;
    for (fl, short) in SHORT {
        if full == fl {
            return short.to_owned();
        }
    }
    full.to_owned()
}

/// The Key menu's order: the common scales first, then the rest of FL's list in its own order.
pub fn common_first() -> Vec<i32> {
    let list = fl_reference_scales();
    let mut out = Vec::new();
    for wanted in [
        "Major (Ionian)", "Minor Natural (Aeolian)", "Major Pentatonic", "Minor Pentatonic", "Other Blues",
        "Minor Harmonic", "Other Dorian", "Other Mixolydian", "Other Phrygian", "Other Lydian",
    ] {
        for (i, info) in list.iter().enumerate() {
            if info.name == wanted {
                out.push(i as i32);
            }
        }
    }
    for i in 0..list.len() as i32 {
        if !out.contains(&i) {
            out.push(i);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // simple184a_project_key_get_set
    #[test]
    fn simple184a_project_key_get_set() {
        let mut s = Song::default();
        assert!(get(&s).is_none());
        assert_eq!(s.scale_highlight.scale, NO_KEY);
        let minor = common_first()[1];
        set(&mut s, Some(Key { root: 9, fl_scale: minor }));
        assert_eq!(s.scale_highlight.scale, minor);
        assert_eq!(s.scale_highlight.root, 9);
        assert_eq!(get(&s), Some(Key { root: 9, fl_scale: minor }));
        assert_eq!(name(get(&s).unwrap()), "A Minor Natural (Aeolian)");
        set(&mut s, Some(Key { root: -3, fl_scale: 0 }));
        assert_eq!(s.scale_highlight.root, 9);
        assert_eq!(s.scale_highlight.scale, 0);
        set(&mut s, Some(Key { root: 2, fl_scale: 9999 }));
        assert!(get(&s).is_none());
        set(&mut s, Some(Key { root: 2, fl_scale: 0 }));
        set(&mut s, None);
        assert!(get(&s).is_none());
        assert_eq!(s.scale_highlight.scale, NO_KEY);
        s.scale_highlight = lynx_core::song::song::ScaleHighlight { scale: -1, root: 4 };
        assert!(get(&s).is_none());
        s.scale_highlight = lynx_core::song::song::ScaleHighlight { scale: -3, root: 4 };
        assert!(get(&s).is_none());
    }

    // simple184a_project_key_scales
    #[test]
    fn simple184a_project_key_scales() {
        let list = fl_reference_scales();
        let order = common_first();
        assert_eq!(order.len(), list.len());
        let mut sorted = order.clone();
        sorted.sort();
        assert!(sorted.windows(2).all(|w| w[0] < w[1]));
        assert_eq!(list[order[0] as usize].name, "Major (Ionian)");
        assert_eq!(list[order[1] as usize].name, "Minor Natural (Aeolian)");
        let c_major = Key { root: 0, fl_scale: order[0] };
        assert_eq!(intervals(c_major), [0, 2, 4, 5, 7, 9, 11].as_slice());
        assert!(contains(c_major, 64) && !contains(c_major, 61) && contains(c_major, 0));
        let a_minor = Key { root: 9, fl_scale: order[1] };
        assert!(contains(a_minor, 60) && contains(a_minor, 69) && !contains(a_minor, 68));
        assert!(lynx_scale(c_major) > 0);
        assert!(intervals(Key { root: 0, fl_scale: -1 }).is_empty());
        assert_eq!(root_name(13), "C#");
        assert_eq!(root_name(-1), "B");
    }
}

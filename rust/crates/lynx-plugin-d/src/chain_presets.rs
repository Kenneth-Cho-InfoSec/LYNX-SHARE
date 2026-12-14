//! Port of `src/core/ChainPresets.{h,cpp}` (round 190bu): chain presets, "sounds" for a track. A preset is a
//! short chain of LYNX's own effects — mostly one-knob effects ([`crate::goal_knobs`]), with a few plain effects —
//! and a Blend, the dry/wet of the whole chain. Choosing one replaces the insert's slots. Names, categories and
//! values are LYNX's own.

use std::sync::OnceLock;

use lynx_core::cowvector::CowVector;
use lynx_core::song::{EffectKind, EffectSlot, MixerTrack, Song, MAX_EFFECT_SLOTS};

use crate::goal_knobs::{self, make_effect_slot};

/// One slot of a preset: a one-knob effect (`goal` and its knob), or a plain effect (`kind`) with some of its
/// parameters named and set (0..1 values) and its slot mix.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub goal: i32,
    pub amount: f32,
    pub kind: EffectKind,
    pub mix: f32,
    pub params: Vec<(&'static str, f32)>,
}

fn knob(goal: i32, amount: f32) -> Step {
    Step { goal, amount, kind: EffectKind::Eq, mix: 1.0, params: Vec::new() }
}

fn plain(kind: EffectKind, mix: f32, params: Vec<(&'static str, f32)>) -> Step {
    Step { goal: 0, amount: 0.5, kind, mix, params }
}

/// A factory chain preset.
#[derive(Clone, Debug, PartialEq)]
pub struct Preset {
    pub name: &'static str,        // English; the UI shows it as it is
    pub category: &'static str,    // "Voice", "Guitar", "Bass", "Drums", "Keys", "Lo-fi", "Space"
    pub description: &'static str, // one short line
    pub blend: f32,                // 0..1, the chain's dry/wet
    pub steps: Vec<Step>,
}

pub fn factory() -> &'static [Preset] {
    static LIST: OnceLock<Vec<Preset>> = OnceLock::new();
    LIST.get_or_init(|| {
        use goal_knobs as g;
        use EffectKind as K;
        vec![
            Preset { name: "Clear Voice", category: "Voice", description: "Even, bright and a little room", blend: 1.0,
                steps: vec![knob(g::LEVEL, 0.40), knob(g::BRIGHTER, 0.30), knob(g::ROOM, 0.18)] },
            Preset { name: "Radio Booth", category: "Voice", description: "Close, warm and steady", blend: 1.0,
                steps: vec![knob(g::LEVEL, 0.60), plain(K::HushDeEsser, 1.0, vec![]), knob(g::WARM, 0.30)] },
            Preset { name: "Big Chorus", category: "Voice", description: "Doubled and wide, with space", blend: 1.0,
                steps: vec![knob(g::LEVEL, 0.40), plain(K::GeminiDoubler, 0.35, vec![]), knob(g::ROOM, 0.45), knob(g::ECHO, 0.20)] },
            Preset { name: "Whisper Air", category: "Voice", description: "Airy and soft", blend: 0.85,
                steps: vec![knob(g::BRIGHTER, 0.60), knob(g::LEVEL, 0.30), knob(g::ROOM, 0.30)] },
            Preset { name: "Clean Shimmer", category: "Guitar", description: "Clean, glassy and moving", blend: 1.0,
                steps: vec![knob(g::LEVEL, 0.30), knob(g::BRIGHTER, 0.30), plain(K::Orbit, 0.30, vec![]), knob(g::ROOM, 0.25)] },
            Preset { name: "Crunch Stack", category: "Guitar", description: "Bite with body", blend: 1.0,
                steps: vec![knob(g::DIRTY, 0.45), knob(g::BASS, 0.25), knob(g::ROOM, 0.15)] },
            Preset { name: "Wall of Fuzz", category: "Guitar", description: "Thick, long and loud", blend: 1.0,
                steps: vec![knob(g::DIRTY, 0.85), knob(g::LEVEL, 0.40), knob(g::ECHO, 0.20)] },
            Preset { name: "Round Low", category: "Bass", description: "Full and even", blend: 1.0,
                steps: vec![knob(g::BASS, 0.50), knob(g::LEVEL, 0.45)] },
            Preset { name: "Growl", category: "Bass", description: "Grit on top, clean lows underneath", blend: 0.70,
                steps: vec![knob(g::DIRTY, 0.40), knob(g::LEVEL, 0.50)] },
            Preset { name: "Sub Glue", category: "Bass", description: "Deep and warm", blend: 1.0,
                steps: vec![knob(g::WARM, 0.40), knob(g::BASS, 0.60)] },
            Preset { name: "Tight Kit", category: "Drums", description: "Snappy and controlled", blend: 1.0,
                steps: vec![knob(g::PUNCH, 0.50), knob(g::LEVEL, 0.30)] },
            Preset { name: "Smash Room", category: "Drums", description: "Crushed room under the dry kit", blend: 0.60,
                steps: vec![knob(g::PUNCH, 0.40), knob(g::DIRTY, 0.30), knob(g::ROOM, 0.35)] },
            Preset { name: "Dusty Break", category: "Drums", description: "Old, soft and gritty", blend: 1.0,
                steps: vec![knob(g::WARM, 0.60), plain(K::Lofi, 0.45, vec![("Rate", 0.35), ("Bits", 0.30)]), knob(g::LEVEL, 0.40)] },
            Preset { name: "Soft Felt", category: "Keys", description: "Warm and close", blend: 1.0,
                steps: vec![knob(g::WARM, 0.45), knob(g::ROOM, 0.30)] },
            Preset { name: "Glass Keys", category: "Keys", description: "Bright with a light echo", blend: 1.0,
                steps: vec![knob(g::BRIGHTER, 0.50), knob(g::ECHO, 0.25), knob(g::ROOM, 0.20)] },
            Preset { name: "Wide Stage", category: "Keys", description: "Wide and far", blend: 1.0,
                steps: vec![plain(K::Orbit, 0.35, vec![]), knob(g::ROOM, 0.50)] },
            Preset { name: "Old Tape", category: "Lo-fi", description: "Saturated, dull and a little wobbly", blend: 1.0,
                steps: vec![knob(g::WARM, 0.80), plain(K::Lofi, 0.30, vec![("Rate", 0.25), ("Bits", 0.20)]), knob(g::ECHO, 0.15)] },
            Preset { name: "Pocket Radio", category: "Lo-fi", description: "Small, crunchy speaker", blend: 1.0,
                steps: vec![knob(g::DIRTY, 0.30), plain(K::Lofi, 0.70, vec![("Rate", 0.55), ("Bits", 0.45)]), knob(g::LEVEL, 0.50)] },
            Preset { name: "Worn Cassette", category: "Lo-fi", description: "Soft highs and a short room", blend: 0.90,
                steps: vec![knob(g::WARM, 0.65), knob(g::LEVEL, 0.35), knob(g::ROOM, 0.20)] },
            Preset { name: "Canyon", category: "Space", description: "Long echoes in a big room", blend: 1.0,
                steps: vec![knob(g::ECHO, 0.60), knob(g::ROOM, 0.60)] },
            Preset { name: "Night Hall", category: "Space", description: "A large, bright hall", blend: 1.0,
                steps: vec![knob(g::ROOM, 0.80), knob(g::BRIGHTER, 0.20)] },
            Preset { name: "Slap Back", category: "Space", description: "One short echo, close", blend: 1.0,
                steps: vec![knob(g::ECHO, 0.30), knob(g::ROOM, 0.12)] },
        ]
    })
}

/// The categories, in menu order.
pub fn categories() -> &'static [&'static str] {
    &["Voice", "Guitar", "Bass", "Drums", "Keys", "Lo-fi", "Space"]
}

/// The factory preset of that name (None when no factory preset has it).
pub fn find(name: &str) -> Option<&'static Preset> {
    factory().iter().find(|p| p.name == name)
}

/// The factory preset before (`direction` < 0) or after the current one, in the preset menu's order (category by
/// category), wrapping round. A name that is not a factory preset steps to the first (›) or the last (‹) one.
pub fn stepped(current: &str, direction: i32) -> Option<&'static Preset> {
    let mut order: Vec<&Preset> = Vec::new();
    for category in categories() {
        for p in factory() {
            if p.category == *category {
                order.push(p);
            }
        }
    }
    if order.is_empty() {
        return None;
    }
    let n = order.len() as i32;
    for (i, p) in order.iter().enumerate() {
        if current == p.name {
            let j = ((i as i32 + if direction < 0 { -1 } else { 1 }) % n + n) % n;
            return Some(order[j as usize]);
        }
    }
    Some(if direction < 0 { order.last().unwrap() } else { order.first().unwrap() })
}

/// The preset's slots, in rows 0, 1, 2… (a named parameter the effect doesn't have is skipped).
pub fn slots(preset: &Preset) -> Vec<EffectSlot> {
    let mut out: Vec<EffectSlot> = Vec::new();
    for step in &preset.steps {
        if out.len() >= MAX_EFFECT_SLOTS {
            break;
        }
        let mut slot = if step.goal != 0 {
            goal_knobs::make(step.goal, step.amount)
        } else {
            let mut s = make_effect_slot(step.kind);
            for (name, value) in &step.params {
                for i in 0..lynx_effect_registry::param_count(step.kind).min(s.params.len()) {
                    if lynx_effect_registry::param_name(step.kind, i) == Some(name) {
                        s.params[i] = value.clamp(0.0, 1.0);
                        break;
                    }
                }
            }
            s.mix = step.mix.clamp(0.0, 1.0);
            s
        };
        slot.row = out.len() as i32;
        out.push(slot);
    }
    out
}

/// Puts the preset on insert `track`: its slots replace the insert's, Blend and the preset's name are set. False
/// (and nothing changes) for a track the song doesn't have.
pub fn apply(song: &mut Song, track: i32, preset: &Preset) -> bool {
    apply_chain(song, track, slots(preset), preset.blend, preset.name)
}

/// The same for any chain (a user's preset): the slots as they are (at most max slots), rows kept when valid.
pub fn apply_chain(song: &mut Song, track: i32, mut chain: Vec<EffectSlot>, blend: f32, name: &str) -> bool {
    if track < 0 || track as usize >= song.mixer.size() {
        return false;
    }
    chain.truncate(MAX_EFFECT_SLOTS);
    // rows: kept when they rise and fit the insert's places, else packed from the top
    let mut last = -1;
    let mut valid = true;
    for s in &chain {
        valid = valid && s.row > last && s.row < MAX_EFFECT_SLOTS as i32;
        last = s.row;
    }
    if !valid {
        for (i, s) in chain.iter_mut().enumerate() {
            s.row = i as i32;
        }
    }
    let t = &mut song.mixer.edit()[track as usize];
    t.effects = CowVector::from_vec(chain);
    t.chain_blend = if blend.is_finite() { blend.clamp(0.0, 1.0) } else { 1.0 };
    t.chain_preset = name.to_string();
    true
}

fn same_slot(a: &EffectSlot, b: &EffectSlot) -> bool {
    if a.kind != b.kind || a.enabled != b.enabled || a.goal != b.goal || (a.mix - b.mix).abs() > 1.0e-4 {
        return false;
    }
    if a.goal != 0 && (a.goal_amount - b.goal_amount).abs() > 1.0e-4 {
        return false;
    }
    let used = lynx_effect_registry::param_count(a.kind).min(a.params.len()).min(b.params.len());
    (0..used).all(|i| (a.params[i] - b.params[i]).abs() <= 1.0e-4)
}

/// The insert still holds what its preset put there. False without a preset name; true for a name that is not a
/// factory preset (a user's preset: its file is not read here).
pub fn unchanged(song: &Song, track: i32) -> bool {
    if track < 0 || track as usize >= song.mixer.size() {
        return false;
    }
    let t = &song.mixer.vec()[track as usize];
    if t.chain_preset.is_empty() {
        return false;
    }
    let Some(preset) = find(&t.chain_preset) else { return true };
    let want = slots(preset);
    if want.len() != t.effects.size() || (preset.blend - t.chain_blend).abs() > 1.0e-4 {
        return false;
    }
    want.iter().zip(t.effects.iter()).all(|(a, b)| same_slot(a, b))
}

/// What a user preset file keeps of an insert: its slots, Blend and preset name on an otherwise new track.
pub fn state_of(track: &MixerTrack, name: &str) -> MixerTrack {
    let mut state = MixerTrack::default();
    state.name = name.to_string();
    state.effects = track.effects.clone();
    state.chain_blend = track.chain_blend;
    state.chain_preset = name.to_string();
    state
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn has_param(kind: EffectKind, name: &str) -> bool {
        (0..lynx_effect_registry::param_count(kind)).any(|i| lynx_effect_registry::param_name(kind, i) == Some(name))
    }

    // tests/SimpleFx190buTests.inc: simplefx190bu_chain_presets
    #[test]
    fn factory_presets_apply_and_compare() {
        let list = factory();
        assert!(list.len() >= 20);
        let mut names = BTreeSet::new();
        let cats: BTreeSet<&str> = categories().iter().copied().collect();
        assert_eq!(cats.len(), categories().len());
        let mut used = BTreeSet::new();
        for p in list {
            assert!(names.insert(p.name), "{}", p.name);
            assert!(cats.contains(p.category), "{}", p.category);
            used.insert(p.category);
            assert!(p.description.len() > 4);
            assert!(p.blend > 0.0 && p.blend <= 1.0);
            assert_eq!(find(p.name), Some(p));
            let slots = slots(p);
            assert_eq!(slots.len(), p.steps.len(), "{}", p.name);
            assert!(!slots.is_empty() && slots.len() <= MAX_EFFECT_SLOTS);
            for (i, slot) in slots.iter().enumerate() {
                let step = &p.steps[i];
                assert_eq!(slot.row, i as i32);
                assert!(slot.enabled);
                if step.goal != 0 {
                    assert!(goal_knobs::active(slot) && slot.goal as i32 == step.goal);
                    assert!((slot.goal_amount - step.amount).abs() < 1.0e-6);
                    assert!(step.params.is_empty());
                } else {
                    assert_eq!(slot.kind, step.kind);
                    assert_eq!(slot.goal, 0);
                    assert_eq!(slot.mix, step.mix);
                    assert_ne!(slot.kind, EffectKind::Plugin);
                    for (name, value) in &step.params {
                        assert!(has_param(step.kind, name), "{} on {:?}", name, step.kind);
                        assert!(*value >= 0.0 && *value <= 1.0);
                    }
                }
            }
        }
        assert_eq!(used.len(), cats.len()); // no empty category in the menu
        assert_eq!(find("Nope"), None);
        assert_eq!(find(""), None);

        let mut song = Song::make_default();
        song.mixer.edit()[1].volume = 0.4;
        song.mixer.edit()[1].pan = -0.3;
        song.mixer.edit()[1].name = "Voice".to_string();
        let preset = find("Whisper Air").unwrap();
        assert!(!unchanged(&song, 1));
        assert!(apply(&mut song, 1, preset));
        assert_eq!(song.mixer.vec()[1].effects.vec(), slots(preset).as_slice());
        assert_eq!(song.mixer.vec()[1].chain_blend, preset.blend);
        assert_eq!(song.mixer.vec()[1].chain_preset, "Whisper Air");
        assert_eq!(song.mixer.vec()[1].volume, 0.4); // the strip stays
        assert_eq!(song.mixer.vec()[1].pan, -0.3);
        assert_eq!(song.mixer.vec()[1].name, "Voice");
        assert!(song.mixer.vec()[2].effects.is_empty() && song.mixer.vec()[2].chain_preset.is_empty());
        assert!(unchanged(&song, 1));
        // an edit shows: a knob, the Blend, a removed slot
        let mut edited = song.clone();
        goal_knobs::set_amount(&mut edited.mixer.edit()[1].effects.edit()[0], 0.93);
        assert!(!unchanged(&edited, 1));
        let mut edited = song.clone();
        edited.mixer.edit()[1].chain_blend = 0.5;
        assert!(!unchanged(&edited, 1));
        let mut edited = song.clone();
        edited.mixer.edit()[1].effects.edit().pop();
        assert!(!unchanged(&edited, 1));
        // another preset replaces the chain
        assert!(apply(&mut song, 1, list.first().unwrap()));
        assert_eq!(song.mixer.vec()[1].effects.vec(), slots(list.first().unwrap()).as_slice());
        assert_eq!(song.mixer.vec()[1].chain_preset, list.first().unwrap().name);
        let past_the_end = song.mixer.size() as i32;
        assert!(!apply(&mut song, past_the_end, preset) && !apply(&mut song, -1, preset));

        // a user's preset keeps the slots, Blend and name, nothing of the strip
        song.mixer.edit()[1].chain_blend = 0.65;
        let state = state_of(&song.mixer.vec()[1], "Mine");
        let mut expected = MixerTrack::default();
        expected.name = state.name.clone();
        expected.effects = song.mixer.vec()[1].effects.clone();
        expected.chain_blend = 0.65;
        expected.chain_preset = "Mine".to_string();
        assert_eq!(state, expected);
        assert!(apply_chain(&mut song, 2, state.effects.vec().to_vec(), state.chain_blend, "Mine"));
        assert!(unchanged(&song, 2)); // a user's name counts as unchanged
    }

    // tests/Details190knTests.inc: the stepped checks
    #[test]
    fn stepped_wraps_in_menu_order() {
        let mut order: Vec<&str> = Vec::new();
        for category in categories() {
            for p in factory() {
                if p.category == *category {
                    order.push(p.name);
                }
            }
        }
        assert_eq!(stepped("", 1).unwrap().name, *order.first().unwrap());
        assert_eq!(stepped("", -1).unwrap().name, *order.last().unwrap());
        assert_eq!(stepped("my own", 1).unwrap().name, *order.first().unwrap());
        assert_eq!(stepped(order[0], 1).unwrap().name, order[1]);
        assert_eq!(stepped(order[1], -1).unwrap().name, order[0]);
        assert_eq!(stepped(order.last().unwrap(), 1).unwrap().name, order[0]);
        assert_eq!(stepped(order.first().unwrap(), -1).unwrap().name, *order.last().unwrap());
        let mut at = order[0];
        let mut seen = BTreeSet::new();
        loop {
            seen.insert(at);
            at = stepped(at, 1).unwrap().name;
            if at == order[0] {
                break;
            }
        }
        assert_eq!(seen.len(), order.len());
    }
}

//! FL's Layer channel. Port of `src/core/Layer.{h,cpp}`.
//!
//! A Layer makes no sound: it plays its children channels with every note it gets.
//! Random picks one child per note, Sequential takes them in turn, Crossfade blends
//! neighbours by the Fade knob. A child plays only the notes inside its key region.
//!
//! The C++ `pick` finds the Layer by pointer arithmetic on the channel vector; here the
//! Layer is its index, so the same call is safe.

use lynx_core::song::channel::{ChannelDef, InstrumentKind};
use lynx_core::song::song::Song;

/// A child a note plays and the note's level factor for it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pick {
    pub child: i32,
    pub gain: f32,
}

// Song.cpp `channelGain`: FL's channel volume curve (lynx-core has the fader curve, not this one).
fn channel_gain(volume: f32) -> f32 {
    let v = volume.clamp(0.0, 1.0);
    (11.0f32.powf(v) - 1.0) / 10.0
}

fn is_child(channels: &[ChannelDef], layer: i32, c: i32) -> bool {
    c >= 0
        && (c as usize) < channels.len()
        && c != layer
        && channels[c as usize].instrument != InstrumentKind::Layer
}

/// The children (valid channel indices that are not Layers themselves) of channel `layer`.
pub fn valid_children(song: &Song, layer: i32) -> Vec<i32> {
    let mut out = Vec::new();
    let channels = song.channels.vec();
    if layer < 0 || layer as usize >= channels.len() {
        return out;
    }
    for &c in &channels[layer as usize].layer.children {
        if is_child(channels, layer, c) && !out.contains(&c) {
            out.push(c);
        }
    }
    out
}

/// The level factor of the Layer's VOL knob for its notes: FL multiplies the child
/// voice by the Layer's channel gain.
pub fn level_gain(layer: &ChannelDef) -> f32 {
    channel_gain(layer.volume)
}

/// Crossfade: the gain of child `index` of `count` at Fade `fade` (0..1), FL's triangle
/// `max (0, 1 - |fade*(count-1) - index|)`. One child sounds at the Fade itself.
pub fn crossfade_gain(index: i32, count: i32, fade: f32) -> f32 {
    let f = fade.clamp(0.0, 1.0) as f64;
    if count <= 1 {
        return f as f32;
    }
    (1.0 - (f * (count - 1) as f64 - index as f64).abs()).max(0.0) as f32
}

/// The pitch shift (cents) of the Layer's notes on its children: its PITCH knob minus
/// (root note - C5) x 100.
pub fn pitch_cents(layer: &ChannelDef) -> f32 {
    100.0 * layer.sampler.pitch - 100.0 * (layer.misc.root_note - 60) as f32
}

/// Picks the children a note-on of `key` plays (at most `out.len()`). `random` is a
/// 32-bit LCG state; `turn` the Sequential counter of this Layer (both advanced).
/// Children whose key region excludes `key` are skipped. Returns how many.
pub fn pick(
    channels: &[ChannelDef],
    layer: i32,
    key: i32,
    random: &mut u32,
    turn: &mut i32,
    out: &mut [Pick],
) -> usize {
    if layer < 0 || layer as usize >= channels.len() {
        return 0;
    }
    let l = &channels[layer as usize];
    let kids = &l.layer.children;
    let count = kids.len() as i32;
    let max = out.len() as i32;
    if count == 0 || max <= 0 {
        return 0;
    }
    let takes = |k: i32| {
        let c = kids[k as usize];
        is_child(channels, layer, c) && channels[c as usize].in_key_region(key)
    };
    let gain_of = |k: i32| {
        if l.layer.crossfade {
            crossfade_gain(k, count, l.layer.fade)
        } else {
            1.0
        }
    };

    if l.layer.random || l.layer.sequential {
        let mut candidates = 0;
        for k in 0..count {
            candidates += i32::from(takes(k));
        }
        if candidates == 0 {
            return 0;
        }
        let mut chosen;
        if l.layer.random {
            *random = random.wrapping_mul(1664525).wrapping_add(1013904223);
            chosen = (((*random >> 8) as u64 * candidates as u64) >> 24) as i32;
        } else {
            chosen = ((*turn % candidates) + candidates) % candidates;
            *turn = (chosen + 1) % candidates;
        }
        for k in 0..count {
            if takes(k) {
                if chosen == 0 {
                    out[0] = Pick { child: kids[k as usize], gain: gain_of(k) };
                    return usize::from(out[0].gain > 0.0);
                }
                chosen -= 1;
            }
        }
        return 0;
    }

    let mut n = 0usize;
    for k in 0..count {
        if n as i32 >= max {
            break;
        }
        if takes(k) {
            let g = gain_of(k);
            if g > 0.0 {
                out[n] = Pick { child: kids[k as usize], gain: g };
                n += 1;
            }
        }
    }
    n
}

/// "Set children": the selected channels (sorted; the Layer itself and other Layers
/// left out) become its children.
pub fn set_children(song: &mut Song, layer: i32, selected: Vec<i32>) {
    if layer < 0 || layer as usize >= song.channels.size() {
        return;
    }
    let channels = song.channels.vec();
    let mut selected = selected;
    selected.sort_unstable();
    selected.dedup();
    selected.retain(|&c| is_child(channels, layer, c));
    song.channels[layer as usize].layer.children = selected;
}

/// Moves a channel's root note to `key` the way the Root note keyboard does: a
/// sampler's pitch moves with it (within +/-24 semitones) so the sample keeps its pitch.
pub fn set_root_note(channel: &mut ChannelDef, key: i32) {
    let key = key.clamp(0, 127);
    if channel.instrument == InstrumentKind::Sampler {
        let pitch = (channel.sampler.pitch + (channel.misc.root_note - key) as f32).clamp(-24.0, 24.0);
        let moved = (pitch - channel.sampler.pitch).round() as i32;
        channel.sampler.pitch = pitch;
        channel.misc.root_note = (channel.misc.root_note - moved).clamp(0, 127);
    } else {
        channel.misc.root_note = key;
    }
}

fn split_one(root: i32, k: usize, c: &mut ChannelDef) {
    let key = (root + k as i32).clamp(0, 127);
    c.key_low = key;
    c.key_high = key;
    set_root_note(c, key);
    // instruments that are not samplers sound their own pitch on their key
    if c.instrument != InstrumentKind::Sampler && c.instrument != InstrumentKind::AudioClip {
        c.misc.add_to_key = true;
    }
}

fn reset_one(c: &mut ChannelDef) {
    c.key_low = 0;
    c.key_high = 127;
    set_root_note(c, 60);
    if c.instrument != InstrumentKind::Sampler && c.instrument != InstrumentKind::AudioClip {
        c.misc.add_to_key = false;
    }
}

/// "Split children" on given children: child k plays only key (root + k) and its root
/// note moves there.
pub fn split_children_of(layer: &ChannelDef, children: &mut [&mut ChannelDef]) {
    let root = layer.misc.root_note;
    for (k, child) in children.iter_mut().enumerate() {
        split_one(root, k, child);
    }
}

/// "Reset children": every child back to the whole keyboard and its root on C5.
pub fn reset_children_of(children: &mut [&mut ChannelDef]) {
    for child in children.iter_mut() {
        reset_one(child);
    }
}

/// "Split children" of a Layer channel in the song.
pub fn split_children(song: &mut Song, layer: i32) {
    if layer < 0 || layer as usize >= song.channels.size() {
        return;
    }
    let kids = valid_children(song, layer);
    let root = song.channels[layer as usize].misc.root_note;
    for (k, child) in kids.into_iter().enumerate() {
        split_one(root, k, &mut song.channels[child as usize]);
    }
}

/// "Reset children" of a Layer channel in the song.
pub fn reset_children(song: &mut Song, layer: i32) {
    for child in valid_children(song, layer) {
        reset_one(&mut song.channels[child as usize]);
    }
}

/// The Layers whose children include `channel`.
pub fn parents_of(song: &Song, channel: i32) -> Vec<i32> {
    let mut out = Vec::new();
    let channels = song.channels.vec();
    for (l, c) in channels.iter().enumerate() {
        if c.instrument == InstrumentKind::Layer && c.layer.children.contains(&channel) {
            out.push(l as i32);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::channel::LayerSettings;

    fn layer_channel(children: Vec<i32>) -> ChannelDef {
        ChannelDef {
            instrument: InstrumentKind::Layer,
            layer: LayerSettings { children, ..Default::default() },
            ..Default::default()
        }
    }

    fn song_with(channels: Vec<ChannelDef>) -> Song {
        let mut song = Song::default();
        song.channels = channels.into();
        song
    }

    // tests/Layer164Tests.inc: layer164_crossfade_gains (the pure part)
    #[test]
    fn crossfade_is_fls_triangle() {
        assert_eq!(crossfade_gain(0, 3, 0.0), 1.0);
        assert_eq!(crossfade_gain(1, 3, 0.0), 0.0);
        assert!((crossfade_gain(1, 3, 0.5) - 1.0).abs() < 1.0e-6);
        assert_eq!(crossfade_gain(0, 3, 0.5), 0.0);
        assert_eq!(crossfade_gain(2, 3, 0.5), 0.0);
        assert!((crossfade_gain(0, 3, 0.25) - crossfade_gain(1, 3, 0.25)).abs() < 1.0e-6);
        assert!((crossfade_gain(0, 1, 0.7) - 0.7).abs() < 1.0e-6);
        assert!((crossfade_gain(0, 3, 0.25) - 0.5).abs() < 1.0e-6);
        // clamped Fade
        assert_eq!(crossfade_gain(0, 3, -1.0), 1.0);
        assert_eq!(crossfade_gain(2, 3, 2.0), 1.0);
    }

    // tests/Layer164Tests.inc: layer164_fl_flags_and_pitch (the pitch part)
    #[test]
    fn pitch_is_the_knob_minus_the_root_from_c5() {
        let mut layer = ChannelDef { misc: lynx_core::song::channel::ChannelMisc { root_note: 56, ..Default::default() }, ..Default::default() };
        assert!((pitch_cents(&layer) - 400.0).abs() < 1.0e-3);
        layer.sampler.pitch = -1.0;
        assert!((pitch_cents(&layer) - 300.0).abs() < 1.0e-3);
    }

    #[test]
    fn valid_children_skip_self_layers_and_duplicates() {
        let song = song_with(vec![layer_channel(vec![1, 2, 0, 1, 7]), ChannelDef::default(), layer_channel(vec![])]);
        assert_eq!(valid_children(&song, 0), vec![1]);
        // child index 1 is a plain channel, 2 is a Layer (left out), 0 is itself, 7 is missing, 1 repeats
        assert_eq!(valid_children(&song, -1), Vec::<i32>::new());
        assert_eq!(valid_children(&song, 9), Vec::<i32>::new());
    }

    // tests/Layer164Tests.inc: layer164_key_region_and_split_children
    #[test]
    fn split_gives_each_child_one_key_and_reset_restores_it() {
        let mut song = song_with(vec![layer_channel(vec![1, 2, 3]), ChannelDef::default(), ChannelDef::default(), ChannelDef::default()]);
        song.channels[0].misc.root_note = 36;
        split_children(&mut song, 0);
        assert_eq!((song.channels[1].key_low, song.channels[1].key_high), (36, 36));
        assert_eq!((song.channels[3].key_low, song.channels[3].key_high), (38, 38));
        assert_eq!(song.channels[2].misc.root_note, 37);
        assert!(song.channels[2].misc.add_to_key);
        reset_children(&mut song, 0);
        assert_eq!((song.channels[2].key_low, song.channels[2].key_high), (0, 127));
        assert_eq!(song.channels[2].misc.root_note, 60);
        assert!(!song.channels[2].misc.add_to_key);
    }

    // tests/Layer164Tests.inc: layer164_split_keeps_a_samplers_pitch_on_its_key
    #[test]
    fn split_keeps_a_samplers_pitch_on_its_key() {
        let mut song = song_with(vec![layer_channel(vec![]), ChannelDef::default(), ChannelDef::default()]);
        song.channels[0].misc.root_note = 48;
        song.channels[1].instrument = InstrumentKind::Sampler;
        song.channels[2].instrument = InstrumentKind::Sampler;
        set_children(&mut song, 0, vec![2, 1, 0, 1, 7]);
        assert_eq!(song.channels[0].layer.children, vec![1, 2]);
        split_children(&mut song, 0);
        // key 49 plays the second sampler at its own pitch: root 49 -> +11 semitones over C5
        assert_eq!(song.channels[2].misc.root_note, 49);
        assert!((song.channels[2].sampler.pitch - 11.0).abs() < 1.0e-6);
        reset_children(&mut song, 0);
        assert_eq!(song.channels[2].misc.root_note, 60);
        assert!(song.channels[2].sampler.pitch.abs() < 1.0e-6);
    }

    // tests/Layer164Tests.inc: layer164_children_follow_channel_edits (the Layer part)
    #[test]
    fn parents_follow_the_children_list() {
        let song = song_with(vec![ChannelDef::default(), layer_channel(vec![0, 3]), ChannelDef::default(), ChannelDef::default()]);
        assert_eq!(parents_of(&song, 3), vec![1]);
        assert_eq!(parents_of(&song, 0), vec![1]);
        assert_eq!(parents_of(&song, 2), Vec::<i32>::new());
        // a channel listed by two Layers has both as parents
        let song = song_with(vec![layer_channel(vec![2]), layer_channel(vec![2]), ChannelDef::default()]);
        assert_eq!(parents_of(&song, 2), vec![0, 1]);
    }

    #[test]
    fn a_note_plays_every_child_or_one_picked_child() {
        let mut song = song_with(vec![layer_channel(vec![1, 2, 3]), ChannelDef::default(), ChannelDef::default(), ChannelDef::default()]);
        let mut out = [Pick::default(); 4];
        let (mut rnd, mut turn) = (1u32, 0i32);
        assert_eq!(pick(song.channels.vec(), 0, 60, &mut rnd, &mut turn, &mut out), 3);
        assert_eq!((out[0].child, out[1].child, out[2].child), (1, 2, 3));
        assert_eq!((out[0].gain, out[1].gain, out[2].gain), (1.0, 1.0, 1.0));

        // random: one child per note, the LCG advances
        song.channels[0].layer.random = true;
        let mut out1 = [Pick::default(); 4];
        let mut rnd = 7u32;
        let mut turn = 0;
        assert_eq!(pick(song.channels.vec(), 0, 60, &mut rnd, &mut turn, &mut out1), 1);
        assert!(out1[0].child >= 1 && out1[0].child <= 3);
        assert_eq!(rnd, 7u32.wrapping_mul(1664525).wrapping_add(1013904223));

        // sequential: round robin over the children that take the key
        song.channels[0].layer.random = false;
        song.channels[0].layer.sequential = true;
        song.channels[1].key_low = 60;
        song.channels[1].key_high = 60;
        song.channels[2].key_low = 62;
        song.channels[2].key_high = 62;
        let mut turn = 0;
        let mut rnd = 0;
        let mut order = Vec::new();
        for _ in 0..4 {
            let mut one = [Pick::default(); 1];
            assert_eq!(pick(song.channels.vec(), 0, 60, &mut rnd, &mut turn, &mut one), 1);
            order.push(one[0].child);
        }
        // only child 1 and child 3 take key 60: they alternate
        assert_eq!(order, vec![1, 3, 1, 3]);
    }

    #[test]
    fn crossfade_plays_only_the_children_with_a_level() {
        let mut song = song_with(vec![layer_channel(vec![1, 2, 3]), ChannelDef::default(), ChannelDef::default(), ChannelDef::default()]);
        song.channels[0].layer.crossfade = true;
        song.channels[0].layer.fade = 1.0;
        let mut out = [Pick::default(); 4];
        let (mut rnd, mut turn) = (0u32, 0i32);
        assert_eq!(pick(song.channels.vec(), 0, 60, &mut rnd, &mut turn, &mut out), 1);
        assert_eq!(out[0].child, 3);
        assert_eq!(out[0].gain, 1.0);
    }

    #[test]
    fn level_is_the_channel_gain_curve() {
        let mut c = ChannelDef::default();
        c.volume = 0.78;
        let expected = (11.0f32.powf(0.78) - 1.0) / 10.0;
        assert!((level_gain(&c) - expected).abs() < 1.0e-6);
        c.volume = 2.0; // clamped like channelGain
        assert!((level_gain(&c) - 1.0).abs() < 1.0e-6);
    }

    #[test]
    fn set_children_sorts_dedups_and_drops_non_children() {
        let mut song = song_with(vec![layer_channel(vec![]), ChannelDef::default(), layer_channel(vec![]), ChannelDef::default()]);
        set_children(&mut song, 0, vec![3, 1, 2, 1, 0, 9]);
        assert_eq!(song.channels[0].layer.children, vec![1, 3]);
        set_children(&mut song, -1, vec![1]);
        assert_eq!(song.channels[0].layer.children, vec![1, 3]);
    }

    #[test]
    fn set_root_note_clamps_and_moves_a_sampler_pitch() {
        let mut c = ChannelDef::default();
        set_root_note(&mut c, 200);
        assert_eq!(c.misc.root_note, 127);
        c.instrument = InstrumentKind::Sampler;
        c.sampler.pitch = 0.0;
        c.misc.root_note = 60;
        set_root_note(&mut c, 72);
        assert_eq!(c.sampler.pitch, -12.0);
        assert_eq!(c.misc.root_note, 72);
        c.sampler.pitch = 20.0;
        set_root_note(&mut c, 0);
        assert_eq!(c.sampler.pitch, 24.0); // clamped to +/-24
        assert_eq!(c.misc.root_note, 68); // the root moved back by the 4 semitones the pitch could take
    }
}

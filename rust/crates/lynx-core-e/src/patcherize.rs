//! FL's Patcherize (round 165m): a channel's instrument, or a mixer insert's effect chain, moves into
//! a new Patcher that plays the same sound. Port of `core/Patcherize.{h,cpp}`. The audio rendering
//! stays in the engine / dsp crates; this is the document model.

use lynx_core::song::{
    AutomationTargetKind, EffectKind, EffectSlot, InstrumentKind, PatchNode, PatchParam, PatchWire,
    PatchWireKind, PatcherDoc, Song, fruity_send_target, PATCH_FROM_HOST, PATCH_TO_HOST,
};

fn wire(kind: PatchWireKind, from: i32, from_port: i32, to: i32, to_port: i32) -> PatchWire {
    PatchWire { kind, from, from_port, to, to_port, ..Default::default() }
}

// The Patcher's published parameter for node `node`'s parameter `param` (added when new).
fn publish(doc: &mut PatcherDoc, node: i32, param: i32, name: &str) -> i32 {
    for (k, p) in doc.published.iter().enumerate() {
        if p.node == node && p.param == param {
            return k as i32;
        }
    }
    doc.published.push(PatchParam { node, param, name: name.to_string(), ..Default::default() });
    doc.published.len() as i32 - 1
}

// Whether the channel's instrument can go into a Patcher (not a Patcher, Layer, audio clip,
// controller or MIDI Out...).
pub fn can_patcherize_channel(song: &Song, channel: i32) -> bool {
    if channel < 0 || channel as usize >= song.channels.size() {
        return false;
    }
    !matches!(
        song.channels[channel as usize].instrument,
        InstrumentKind::AudioClip
            | InstrumentKind::Controller
            | InstrumentKind::MidiOut
            | InstrumentKind::Patcher
            | InstrumentKind::Layer
            | InstrumentKind::Dashboard
            | InstrumentKind::Voltage
            | InstrumentKind::Vfx
    )
}

// Turns the channel's instrument into a generator Patcher holding it. False (song untouched) when
// it can't.
pub fn patcherize_channel(song: &mut Song, channel: i32) -> bool {
    if !can_patcherize_channel(song, channel) {
        return false;
    }
    let ch = song.channels.edit()[channel as usize].clone();

    let mut node = PatchNode { generator: true, channel: ch, x: 260.0, y: 150.0, ..Default::default() };
    // what stays on the channel itself plays outside the Patcher: the copy inside has neutral settings
    node.channel.volume = 0.78;
    node.channel.pan = 0.0;
    node.channel.mixer_track = 0;
    node.channel.muted = false;
    node.channel.arp = Default::default();
    node.channel.misc = Default::default();
    node.channel.patcher = Default::default();
    node.channel.layer = Default::default();
    node.channel.key_low = 0;
    node.channel.key_high = 127;
    node.channel.group = -1;

    let mut doc = PatcherDoc::default();
    doc.nodes.push(node);
    doc.wires.push(wire(PatchWireKind::Midi, PATCH_FROM_HOST, 0, 0, 0));
    doc.wires.push(wire(PatchWireKind::Audio, 0, 0, PATCH_TO_HOST, 0));

    // the plugin's automated / linked parameters become the Patcher's published ones
    song.for_each_target(|t| {
        if t.kind == AutomationTargetKind::ChannelParam && t.index == channel {
            t.param = publish(&mut doc, 0, t.param, "");
        }
    });

    let ch = &mut song.channels.edit()[channel as usize];
    ch.instrument = InstrumentKind::Patcher;
    ch.patcher = doc;
    // the instrument now lives in the node (the channel would otherwise load the plugin a second time)
    ch.plugin = Default::default();
    ch.sample_path.clear();
    ch.zones.clear();
    ch.plugin_state.clear();
    ch.model_params.clear();
    ch.controller_state.clear();
    true
}

pub fn can_patcherize_slot(song: &Song, track: i32, slot: i32) -> bool {
    if track < 0 || track as usize >= song.mixer.size() {
        return false;
    }
    let fx = &song.mixer[track as usize].effects;
    if slot < 0 || slot as usize >= fx.size() {
        return false;
    }
    let s = &fx[slot as usize];
    // a Fruity Send is routing (its insert sends mid-chain), a second side input has no Patcher pin
    fruity_send_target(s) < 0 && s.sidechain2 < 0
}

// The slots of insert `track` that "Patcherize all" would take (every slot that can move: not a Fruity
// Send, and at most one side-chain source among them), in order.
pub fn slots_for_all(song: &Song, track: i32) -> Vec<i32> {
    let mut out = Vec::new();
    if track < 0 || track as usize >= song.mixer.size() {
        return out;
    }
    let mut sidechain = -1;
    for s in 0..song.mixer[track as usize].effects.size() as i32 {
        if !can_patcherize_slot(song, track, s) {
            continue;
        }
        let sc = song.mixer[track as usize].effects[s as usize].sidechain;
        if sc >= 0 && sidechain >= 0 && sc != sidechain {
            continue; // one side-chain source per Patcher
        }
        if sc >= 0 {
            sidechain = sc;
        }
        out.push(s);
    }
    out
}

// Moves slot `slot` (or, with `all`, slotsForAll) into a new Patcher at the first moved slot's place.
// Returns the new slot's index, or -1 (song untouched).
pub fn patcherize_slots(song: &mut Song, track: i32, slot: i32, all: bool) -> i32 {
    let moved = if all {
        slots_for_all(song, track)
    } else if can_patcherize_slot(song, track, slot) {
        vec![slot]
    } else {
        Vec::new()
    };
    if moved.is_empty() {
        return -1;
    }
    let fx = &song.mixer[track as usize].effects;

    let mut patch = EffectSlot { kind: EffectKind::Patcher, ..Default::default() };
    let mut sidechain = -1;
    for (k, &old) in moved.iter().enumerate() {
        let mut node = PatchNode { effect: fx[old as usize].clone(), x: 300.0 + 200.0 * k as f32, y: 150.0, ..Default::default() };
        if node.effect.sidechain >= 0 {
            sidechain = node.effect.sidechain;
            node.effect.sidechain = -1; // it comes through the Patcher's side-chain pin now
        }
        patch.patcher.nodes.push(node);
        let n = k as i32;
        patch.patcher.wires.push(wire(PatchWireKind::Audio, if k == 0 { PATCH_FROM_HOST } else { n - 1 }, 0, n, 0));
        if fx[old as usize].sidechain >= 0 {
            // its detector input: the Patcher's side-chain pin
            patch.patcher.wires.push(wire(PatchWireKind::Audio, PATCH_FROM_HOST, 1, n, 1));
        }
    }
    patch.patcher.wires.push(wire(PatchWireKind::Audio, moved.len() as i32 - 1, 0, PATCH_TO_HOST, 0));
    patch.patcher.output_x = 300.0 + 200.0 * moved.len() as f32 + 20.0;
    patch.sidechain = sidechain;

    // the new chain: the Patcher where the first moved slot was, the others in their order
    let first = moved[0];
    let mut chain: Vec<EffectSlot> = Vec::new();
    let mut new_index = vec![0i32; fx.size()]; // old slot -> new slot
    let mut node_of = vec![-1i32; fx.size()]; // old slot -> its node
    let mut first_new = 0;
    for (s, slot_ref) in fx.iter().enumerate() {
        if let Some(pos) = moved.iter().position(|&m| m == s as i32) {
            node_of[s] = pos as i32;
            if s as i32 == first {
                first_new = chain.len() as i32;
                new_index[s] = first_new;
                chain.push(patch.clone());
            } else {
                new_index[s] = first_new;
            }
            continue;
        }
        new_index[s] = chain.len() as i32;
        chain.push(slot_ref.clone());
    }
    let patch_index = new_index[first as usize];

    // automation and links: a moved slot's parameters -> the Patcher's published parameters
    {
        let placed = &mut chain[patch_index as usize].patcher;
        song.for_each_target(|t| {
            if (t.kind != AutomationTargetKind::EffectParam && t.kind != AutomationTargetKind::EffectMix) || t.index != track {
                return;
            }
            let s = t.slot;
            if s < 0 || s as usize >= node_of.len() {
                return;
            }
            if node_of[s as usize] < 0 {
                t.slot = new_index[s as usize];
                return;
            }
            if t.kind == AutomationTargetKind::EffectMix {
                t.kind = AutomationTargetKind::None; // (a node's dry/wet is not a parameter of the Patcher)
                return;
            }
            t.slot = patch_index;
            t.param = publish(placed, node_of[s as usize], t.param, "");
        });
    }
    // live sources (controllers) in moved slots now run inside the Patcher: their automations can't
    // read them
    for a in song.automations.edit() {
        if a.source.track == track && a.source.slot >= 0 {
            let s = a.source.slot as usize;
            if s < node_of.len() && node_of[s] >= 0 {
                a.source.track = -1;
                a.target.kind = AutomationTargetKind::None;
            } else if s < new_index.len() {
                a.source.slot = new_index[s];
            }
        }
    }
    // side-chains that other inserts' slots take from this insert are unchanged (inserts, not slots)
    song.mixer.edit()[track as usize].effects = lynx_core::cowvector::CowVector::from_vec(chain);
    song.remove_dead_midi_links();
    patch_index
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::links::MidiLink;
    use lynx_core::song::ChannelDef;
    use lynx_core::song::{Automation, AutomationTarget};

    fn song_with_inserts() -> Song {
        let mut s = Song::make_default();
        s.channels.resize(1, ChannelDef::default());
        s.channels.edit()[0].name = "Lead".into();
        s.channels.edit()[0].instrument = InstrumentKind::Synth;
        s.channels.edit()[0].mixer_track = 1;
        s.channels.edit()[0].volume = 0.6;
        s.channels.edit()[0].pan = -0.3;
        s.mixer = lynx_core::cowvector::CowVector::from_vec(Song::default_mixer(3));
        let fx = &mut s.mixer.edit()[1].effects;
        fx.clear();
        for kind in [EffectKind::Eq, EffectKind::Compressor, EffectKind::Chorus, EffectKind::Delay, EffectKind::Reverb] {
            fx.push(EffectSlot { kind, ..Default::default() });
        }
        fx[2].mix = 0.5;
        fx[3].enabled = false;
        fx[0].params[0] = 0.7;
        s
    }

    // tests/PerfMode165Tests.inc: perfmode165_patcherize_channel_nulls (the document half; the
    // render comparison is the engine's)
    #[test]
    fn perfmode165_patcherize_channel_nulls() {
        let mut patched = song_with_inserts();
        assert!(can_patcherize_channel(&patched, 0));
        assert!(patcherize_channel(&mut patched, 0));
        let ch = &patched.channels[0];
        assert!(ch.instrument == InstrumentKind::Patcher && ch.patcher.nodes.size() == 1 && ch.patcher.nodes[0].generator);
        assert_eq!(ch.patcher.nodes[0].channel.instrument, InstrumentKind::Synth);
        // the channel settings stay outside
        assert_eq!(ch.volume, 0.6);
        assert_eq!(ch.pan, -0.3);
        assert_eq!(ch.mixer_track, 1);
        assert!(!can_patcherize_channel(&patched, 0)); // (already a Patcher)
    }

    // tests/PerfMode165Tests.inc: perfmode165_patcherize_slots_null_and_follow_automation (the
    // document half)
    #[test]
    fn perfmode165_patcherize_slots_follow_automation() {
        let mut song = song_with_inserts();
        // an automation of the chorus's first parameter and a controller link to the reverb's
        let mut a = Automation::default();
        a.target = AutomationTarget { kind: AutomationTargetKind::EffectParam, index: 1, slot: 2, param: 0 };
        song.automations.push(a);
        let mut link = MidiLink::default();
        link.cc = 20;
        link.target = AutomationTarget { kind: AutomationTargetKind::EffectParam, index: 1, slot: 4, param: 1 };
        song.midi_links.push(link);

        let mut one = song.clone();
        assert_eq!(patcherize_slots(&mut one, 1, 2, false), 2);
        assert_eq!(one.mixer[1].effects.size(), 5);
        assert_eq!(one.mixer[1].effects[2].kind, EffectKind::Patcher);
        assert_eq!(one.mixer[1].effects[2].patcher.nodes.size(), 1);
        assert_eq!(one.mixer[1].effects[2].patcher.nodes[0].effect.mix, 0.5);
        assert_eq!(one.automations[0].target.slot, 2);
        assert_eq!(one.automations[0].target.param, 0);
        assert_eq!(one.mixer[1].effects[2].patcher.published.len(), 1);

        let mut all = song.clone();
        assert_eq!(slots_for_all(&all, 1).len(), 5);
        assert_eq!(patcherize_slots(&mut all, 1, 0, true), 0);
        assert_eq!(all.mixer[1].effects.size(), 1);
        assert_eq!(all.mixer[1].effects[0].kind, EffectKind::Patcher);
        assert_eq!(all.mixer[1].effects[0].patcher.nodes.size(), 5);
        assert!(!all.mixer[1].effects[0].patcher.nodes[3].effect.enabled);
        // the chorus automation -> published 0 (node 2, param 0); the reverb link -> published 1
        assert_eq!(all.automations[0].target.slot, 0);
        assert_eq!(all.midi_links[0].target.slot, 0);
        let p = &all.mixer[1].effects[0].patcher.published;
        assert_eq!(p.len(), 2);
        assert_eq!(p[all.automations[0].target.param as usize].node, 2);
        assert_eq!(p[all.automations[0].target.param as usize].param, 0);
        assert_eq!(p[all.midi_links[0].target.param as usize].node, 4);
        assert_eq!(p[all.midi_links[0].target.param as usize].param, 1);
    }
}

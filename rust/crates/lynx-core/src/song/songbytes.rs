//! About how many bytes of heap a copy of a Song holds: what one undo step costs. Port of
//! `core/SongBytes.h` (an estimate of the containers that make up nearly all of a big project).
//!
//! The history's copies share the containers an edit left alone; `shared` (the buffers of the
//! step before) makes those count nothing, so a step costs what it holds on its own.

use std::collections::HashSet;
use std::mem::size_of;

use crate::cowvector::{CowString, CowVector};

use super::automation::Automation;
use super::channel::{ChannelDef, PluginRef};
use super::mixer::{EffectSlot, PatcherDoc};
use super::pattern::Pattern;
use super::song::Song;

pub type Shared = HashSet<usize>; // (buffers another step holds already: they cost nothing here)

// (a copy: past the small-string buffer)
pub fn str(s: &str) -> usize {
    if s.len() > 15 { s.len() + 1 } else { 0 }
}

fn flat<T>(v: &[T]) -> usize {
    v.len() * size_of::<T>() // (a copy holds no spare capacity)
}

fn is_shared<T: Clone>(v: &CowVector<T>, shared: Option<&Shared>) -> bool {
    let Some(shared) = shared else { return false };
    let Some(id) = v.identity() else { return false };
    shared.contains(&(id as usize))
}

fn is_shared_str(v: &CowString, shared: Option<&Shared>) -> bool {
    let Some(shared) = shared else { return false };
    let Some(id) = v.identity() else { return false };
    shared.contains(&(id as usize))
}

fn flat_cow<T: Clone>(v: &CowVector<T>, shared: Option<&Shared>) -> usize {
    if is_shared(v, shared) { 0 } else { flat(v.vec()) }
}

fn str_cow(v: &CowString, shared: Option<&Shared>) -> usize {
    if is_shared_str(v, shared) { 0 } else { str(v.str()) }
}

pub fn plugin(p: &PluginRef, shared: Option<&Shared>) -> usize {
    str(&p.id)
        + str(&p.name)
        + str_cow(&p.state, shared)
        + str(&p.foreign.clap_id)
        + str(&p.foreign.name)
        + str(&p.foreign.path)
        + flat(&p.foreign.state)
}

pub fn patcher(d: &PatcherDoc, shared: Option<&Shared>) -> usize {
    let mut n = flat(&d.wires)
        + flat(&d.published)
        + flat(&d.output_tracks)
        + flat(&d.from_midi_ports)
        + flat(&d.to_midi_ports);
    if !is_shared(&d.nodes, shared) {
        n += flat(d.nodes.vec());
        for node in d.nodes.iter() {
            n += effect(&node.effect, shared)
                + channel(&node.channel, shared)
                + flat(&node.bus_heads)
                + flat(&node.param_ins)
                + flat(&node.param_outs);
            for head in &node.bus_heads {
                if let Some(h) = &head.head {
                    n += effect(h, shared);
                }
            }
        }
    }
    for p in &d.published {
        n += flat(&p.curve) + str(&p.name);
    }
    n
}

pub fn effect(e: &EffectSlot, shared: Option<&Shared>) -> usize {
    let mut n = plugin(&e.plugin, shared)
        + plugin(&e.substitute_for, shared)
        + flat_cow(&e.state, shared)
        + flat(&e.ab_other)
        + str(&e.sample_path)
        + str(&e.preset_name)
        + flat(&e.branches)
        + flat(&e.links);
    for b in &e.branches {
        n += flat(&b.chain);
        for inner in &b.chain {
            n += effect(inner, shared);
        }
    }
    for l in &e.links {
        n += flat(&l.curve);
    }
    if !e.patcher.nodes.vec().is_empty() {
        n += patcher(&e.patcher, shared);
    }
    n
}

pub fn channel(c: &ChannelDef, shared: Option<&Shared>) -> usize {
    let mut n = str(&c.name)
        + str(&c.sample_path)
        + flat(&c.zones)
        + plugin(&c.plugin, shared)
        + flat(&c.controller_state)
        + flat(&c.model_params)
        + flat_cow(&c.plugin_state, shared)
        + flat(&c.poly_edit)
        + flat(&c.stand_ins)
        + flat(&c.layer.children)
        + c.key_labels.len() * 64;
    for z in &c.zones {
        n += str(&z.path);
    }
    if !c.patcher.nodes.vec().is_empty() {
        n += patcher(&c.patcher, shared);
    }
    n
}

fn notes(list: &CowVector<super::note::Note>, shared: Option<&Shared>) -> usize {
    if is_shared(list, shared) {
        return 0;
    }
    let mut n = flat(list.vec());
    for note in list.iter() {
        if let Some(curves) = note.curves.get() {
            n += size_of::<crate::notecurves::NoteCurves>();
            for lane in &curves.lanes {
                n += flat(lane);
            }
        }
    }
    n
}

pub fn pattern(p: &Pattern, shared: Option<&Shared>) -> usize {
    let mut n =
        str(&p.name) + notes(&p.notes, shared) + notes(&p.auto_notes, shared) + flat(&p.events) + flat(&p.channel_loops) + flat(&p.markers);
    for lane in &p.events {
        n += flat(&lane.events);
    }
    n
}

pub fn song(s: &Song, shared: Option<&Shared>) -> usize {
    let mut n = size_of::<Song>()
        + flat(&s.patterns)
        + flat_cow(&s.playlist, shared)
        + flat(&s.blocks)
        + flat(&s.arrangements)
        + flat(&s.playlist_tracks);
    if !is_shared(&s.channels, shared) {
        n += flat(s.channels.vec());
        for c in s.channels.iter() {
            n += channel(c, shared);
        }
    }
    for p in &s.patterns {
        n += pattern(p, shared);
    }
    for a in &s.arrangements {
        n += str(&a.name) + flat_cow(&a.clips, shared) + flat(&a.markers) + flat(&a.blocks) + flat(&a.sections) + flat(&a.chords);
    }
    if !is_shared(&s.mixer, shared) {
        n += flat(s.mixer.vec());
        for t in s.mixer.iter() {
            n += str(&t.name) + flat(&t.sends) + flat(&t.lost_sends) + flat(&t.stand_ins);
            if !is_shared(&t.effects, shared) {
                n += flat(t.effects.vec());
                for e in t.effects.iter() {
                    n += effect(e, shared);
                }
            }
        }
    }
    if !is_shared(&s.automations, shared) {
        n += flat(s.automations.vec());
        for a in s.automations.iter() {
            n += str(&a.name) + flat_cow(&a.points, shared) + flat(&a.curve) + flat(&a.links);
            for l in &a.links {
                n += flat(&l.scale) + str(&l.formula);
            }
        }
    }
    if let Some(grid) = &s.clip_grid {
        n += flat(&grid.clips);
    }
    for t in &s.playlist_tracks {
        for v in &t.versions {
            n += flat(&v.clips);
        }
    }
    n
}

fn collect_identity<T>(identity: Option<*const T>, out: &mut Shared) {
    if let Some(p) = identity {
        out.insert(p as usize);
    }
}

pub fn collect_shared_plugin(p: &PluginRef, out: &mut Shared) {
    collect_identity(p.state.identity(), out);
}
pub fn collect_shared_channel(c: &ChannelDef, out: &mut Shared) {
    collect_identity(c.plugin_state.identity(), out);
    collect_shared_plugin(&c.plugin, out);
    collect_shared_patcher(&c.patcher, out);
}

pub fn collect_shared_patcher(d: &PatcherDoc, out: &mut Shared) {
    let Some(id) = d.nodes.identity() else { return };
    if !out.insert(id as usize) {
        return;
    }
    for node in d.nodes.iter() {
        collect_shared_effect(&node.effect, out);
        collect_shared_channel(&node.channel, out);
        for head in &node.bus_heads {
            if let Some(h) = &head.head {
                collect_shared_effect(h, out);
            }
        }
    }
}

pub fn collect_shared_effect(e: &EffectSlot, out: &mut Shared) {
    collect_identity(e.state.identity(), out);
    collect_shared_plugin(&e.plugin, out);
    collect_shared_plugin(&e.substitute_for, out);
    collect_shared_patcher(&e.patcher, out);
    for b in &e.branches {
        for inner in &b.chain {
            collect_shared_effect(inner, out);
        }
    }
}

pub fn collect_shared(s: &Song, out: &mut Shared) {
    for p in &s.patterns {
        for list in [&p.notes, &p.auto_notes] {
            collect_identity(list.identity(), out);
        }
    }
    collect_identity(s.playlist.identity(), out);
    collect_identity(s.channels.identity(), out);
    for c in s.channels.iter() {
        collect_shared_channel(c, out);
    }
    collect_identity(s.mixer.identity(), out);
    for t in s.mixer.iter() {
        collect_identity(t.effects.identity(), out);
        for e in t.effects.iter() {
            collect_shared_effect(e, out);
        }
    }
    for a in &s.arrangements {
        collect_identity(a.clips.identity(), out);
    }
    collect_identity(s.automations.identity(), out);
    for a in s.automations.iter() {
        collect_identity(a.points.identity(), out);
    }
}

// What `s` holds that `before` (the step before it, or none) does not.
pub fn song_after(s: &Song, before: Option<&Song>) -> usize {
    match before {
        None => song(s, None),
        Some(before) => {
            let mut shared = Shared::new();
            collect_shared(before, &mut shared);
            song(s, Some(&shared))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::automation::AutomationPoint;

    #[test]
    fn a_copy_costs_what_it_holds_and_shared_buffers_cost_nothing() {
        let mut s = Song::default();
        s.channels.push(ChannelDef { name: "a long channel name".into(), ..Default::default() });
        s.patterns.push(Pattern::default());
        s.patterns[0].notes.push(Default::default());
        s.playlist.push(Default::default());
        s.mixer = CowVector::from_vec(Song::default_mixer(1));
        s.mixer.edit()[0].effects.push(EffectSlot::default());
        s.automations.push(Automation {
            points: CowVector::from_vec(vec![AutomationPoint::default()]),
            ..Default::default()
        });
        let total = song(&s, None);
        assert!(total > size_of::<Song>());
        assert_eq!(str("short"), 0);
        let long = "a string longer than fifteen";
        assert_eq!(str(long), long.len() + 1);

        // the next copy shares the playlist and the channels: they cost nothing
        let mut shared = Shared::new();
        collect_shared(&s, &mut shared);
        assert!(song_after(&s, Some(&s)) < total);
        assert!(!shared.is_empty());

        // an edit that replaces one note makes only that list count (a history copy shares the rest)
        let mut edited = {
            let _share = crate::cowvector::ShareCopies::new();
            s.clone()
        };
        edited.patterns[0].notes.edit()[0].key = 61;
        let step = song_after(&edited, Some(&s));
        assert!(step < total, "step {step} total {total}");
        assert!(step >= size_of::<Song>());
    }
}

//! Port of the Drum Rack part of `src/core/Rack.cpp` / `Rack.h`, on `lynx-core`'s `PatcherDoc` / `RackDoc` data.
//!
//! `lynx-core` has the rack data but not the Drum Rack API yet, so this crate owns it for now: the pad banks, the
//! pad's instrument / sample, note mapping (Receive / Play), choke groups, output routing (Audio To, sends, return
//! chains), chain levels and panning, and saving / loading a kit. The file formats of Live's sets stay in
//! `lynx-formats`; a kit here is the in-memory pad list.

use std::collections::BTreeMap;

use lynx_core::song::channel::{ChannelDef, InstrumentKind};
use lynx_core::song::clip::{Clip, ClipKind};
use lynx_core::song::meter::{Meter, PPQ};
use lynx_core::song::mixer::{EffectKind, EffectSlot, PatchNode, PatcherDoc, RackChain, RackDoc, RackKind, RackSend};
use lynx_core::song::note::Note;
use lynx_core::song::pattern::Pattern;
use lynx_core::song::playlist::PlaylistTrack;
use lynx_core::song::song::Song;
use lynx_core::song::values::{PatchWire, PatchWireKind, PatchZone, RackZone, PATCH_FROM_HOST, PATCH_TO_HOST};

use crate::drum_rack_shot::{Effect, RackHost, Slot, DRUM_DEFAULT_SCROLL, DRUM_FIRST_PAD, DRUM_PAD_COLUMNS, DRUM_PAD_COUNT, DRUM_PAD_ROWS};

pub use crate::drum_rack_shot::{pad_row, row_first_key, PAD_CELL_MAX, PAD_OVERVIEW_WIDTH, PADS_WIDTH};

pub const DRUM_PLAY_NOTE: i32 = 60;
pub const DRUM_CHOKE_GROUPS: i32 = 16;
pub const MAX_SLICE_PADS: i32 = DRUM_PAD_COUNT - DRUM_FIRST_PAD;

/// A Drum Rack: an Instrument Rack whose chains are pads.
#[derive(Clone, Debug, PartialEq)]
pub struct DrumRack {
    pub doc: PatcherDoc,
}

impl Default for DrumRack {
    fn default() -> Self {
        Self::new()
    }
}

impl DrumRack {
    pub fn new() -> Self {
        let mut doc = PatcherDoc::default();
        doc.rack.push(RackDoc {
            kind: RackKind::Instrument,
            drum: true,
            show_macros: false,
            show_chains: false,
            show_variations: false,
            show_devices: true,
            show_pads: true,
            pad_scroll: DRUM_DEFAULT_SCROLL,
            selected_chain: 0,
            ..RackDoc::default()
        });
        Self { doc }
    }

    pub fn rack(&self) -> Option<&RackDoc> {
        self.doc.rack.first()
    }

    pub fn rack_mut(&mut self) -> Option<&mut RackDoc> {
        self.doc.rack.first_mut()
    }

    pub fn is_drum_rack(&self) -> bool {
        self.rack().is_some_and(|r| r.drum)
    }

    fn push_node(&mut self, node: PatchNode) -> i32 {
        self.doc.nodes.push(node);
        self.doc.nodes.size() as i32 - 1
    }

    fn slot_index(&self, slot: Slot) -> Option<usize> {
        let r = self.rack()?;
        let n = r.chains.len();
        let i = match slot {
            Slot::Chain(i) => i,
            Slot::Return(i) => n as i32 + i,
        };
        (i >= 0 && (i as usize) < n + r.returns.len()).then_some(i as usize)
    }

    fn chain_mut(&mut self, slot: i32) -> Option<&mut RackChain> {
        let r = self.rack_mut()?;
        if slot < 0 {
            return None;
        }
        if (slot as usize) < r.chains.len() {
            r.chains.get_mut(slot as usize)
        } else {
            r.returns.get_mut(slot as usize - r.chains.len())
        }
    }

    fn add_chain_nodes(&mut self, chain: &mut RackChain) {
        let mixer = PatchNode { effect: EffectSlot { kind: EffectKind::RackMixer, ..EffectSlot::default() }, ..PatchNode::default() };
        let node = self.push_node(mixer);
        chain.mixer = node;
    }

    /// A pad chain named `name` on `key`, holding `instrument` when given. −1 when this is not a Drum Rack.
    pub fn add_pad(&mut self, key: i32, name: &str, instrument: Option<PatchNode>) -> i32 {
        if !self.is_drum_rack() {
            return -1;
        }
        let returns = self.rack().map_or(0, |r| r.returns.len());
        let mut chain = RackChain { name: name.to_owned(), receive: key.clamp(-1, DRUM_PAD_COUNT - 1), play: DRUM_PLAY_NOTE, ..RackChain::default() };
        chain.sends = vec![RackSend::default(); returns];
        self.add_chain_nodes(&mut chain);
        let index = {
            let r = self.rack_mut().unwrap();
            r.chains.push(chain);
            r.selected_chain = r.chains.len() as i32 - 1;
            r.chains.len() as i32 - 1
        };
        match instrument {
            Some(node) => {
                self.add_device(index, node);
            }
            None => self.compile(),
        }
        index
    }

    /// Adds a device to a chain slot (a pad chain or a return chain); −1 when the slot is invalid.
    pub fn add_device(&mut self, slot: i32, node: PatchNode) -> i32 {
        if self.chain_mut(slot).is_none() {
            return -1;
        }
        let node = self.push_node(node);
        self.chain_mut(slot).unwrap().nodes.push(node);
        self.compile();
        node
    }

    pub fn add_return(&mut self, name: &str) -> i32 {
        if !self.is_drum_rack() {
            return -1;
        }
        let mut chain = RackChain { name: name.to_owned(), receive: -1, ..RackChain::default() };
        self.add_chain_nodes(&mut chain);
        let index = {
            let r = self.rack_mut().unwrap();
            r.returns.push(chain);
            let n = r.returns.len();
            for c in &mut r.chains {
                c.sends.resize(n, RackSend::default());
            }
            n as i32 - 1
        };
        self.compile();
        index
    }

    pub fn remove_return(&mut self, k: i32) -> bool {
        let Some(r) = self.rack_mut() else { return false };
        if k < 0 || k as usize >= r.returns.len() {
            return false;
        }
        let k = k as usize;
        for c in &mut r.chains {
            if c.sends.len() > k {
                c.sends.remove(k);
            }
            c.audio_to = if c.audio_to == k as i32 {
                -1
            } else if c.audio_to > k as i32 {
                c.audio_to - 1
            } else {
                c.audio_to
            };
        }
        let mut nodes = r.returns[k].nodes.clone();
        if r.returns[k].mixer >= 0 {
            nodes.push(r.returns[k].mixer);
        }
        r.returns.remove(k);
        nodes.sort_unstable_by(|a, b| b.cmp(a));
        for n in nodes {
            self.erase_node(n);
        }
        let slots = self.chain_slots();
        if let Some(r) = self.rack_mut() {
            r.selected_chain = r.selected_chain.clamp(0, (slots - 1).max(0));
        }
        self.compile();
        true
    }

    fn erase_node(&mut self, node: i32) {
        if node < 0 || node as usize >= self.doc.nodes.size() {
            return;
        }
        self.doc.nodes.remove(node as usize);
        let shift = |n: &mut i32| {
            if *n == node {
                *n = -1;
            } else if *n > node {
                *n -= 1;
            }
        };
        for r in &mut self.doc.rack {
            for c in r.chains.iter_mut().chain(r.returns.iter_mut()) {
                c.nodes.retain(|n| *n != node);
                for n in &mut c.nodes {
                    shift(n);
                }
                shift(&mut c.mixer);
                shift(&mut c.gate);
            }
        }
        for z in &mut self.doc.zones {
            shift(&mut z.choke_node);
        }
    }

    pub fn chain_slots(&self) -> i32 {
        self.rack().map_or(0, |r| (r.chains.len() + r.returns.len()) as i32)
    }

    pub fn is_return_slot(&self, slot: i32) -> bool {
        self.rack().is_some_and(|r| slot >= r.chains.len() as i32 && slot < self.chain_slots())
    }

    pub fn chain_at(&self, slot: i32) -> Option<&RackChain> {
        let r = self.rack()?;
        if slot < 0 {
            return None;
        }
        match (slot as usize).checked_sub(r.chains.len()) {
            None => r.chains.get(slot as usize),
            Some(k) => r.returns.get(k),
        }
    }

    pub fn pad_chain(&self, key: i32) -> i32 {
        let Some(r) = self.rack() else { return -1 };
        r.chains.iter().position(|c| c.receive == key).map_or(-1, |c| c as i32)
    }

    pub fn pad_name(&self, key: i32) -> String {
        let c = self.pad_chain(key);
        if c < 0 {
            return String::new();
        }
        self.rack().map(|r| r.chains[c as usize].name.clone()).unwrap_or_default()
    }

    pub fn pad_names(&self) -> BTreeMap<i32, String> {
        let mut names = BTreeMap::new();
        let Some(r) = self.rack() else { return names };
        if !r.drum {
            return names;
        }
        for c in &r.chains {
            if (0..DRUM_PAD_COUNT).contains(&c.receive) && !c.name.is_empty() {
                names.entry(c.receive).or_insert_with(|| c.name.clone());
            }
        }
        names
    }

    pub fn filled_pad_keys(&self) -> Vec<i32> {
        (0..DRUM_PAD_COUNT).rev().filter(|k| self.pad_chain(*k) >= 0).collect()
    }

    pub fn swap_pads(&mut self, from_key: i32, to_key: i32) -> bool {
        if !self.is_drum_rack()
            || from_key == to_key
            || !(0..DRUM_PAD_COUNT).contains(&from_key)
            || !(0..DRUM_PAD_COUNT).contains(&to_key)
        {
            return false;
        }
        let mut any = false;
        if let Some(r) = self.rack_mut() {
            for c in &mut r.chains {
                if c.receive == from_key {
                    c.receive = to_key;
                    any = true;
                } else if c.receive == to_key {
                    c.receive = from_key;
                    any = true;
                }
            }
        }
        if any {
            self.compile();
        }
        any
    }

    fn edit_chain(&mut self, chain: i32, f: impl FnOnce(&mut RackChain, usize)) {
        let returns = self.rack().map_or(0, |r| r.returns.len());
        let Some(r) = self.rack_mut() else { return };
        if chain < 0 || chain as usize >= r.chains.len() {
            return;
        }
        f(&mut r.chains[chain as usize], returns);
        self.compile();
    }

    pub fn set_receive(&mut self, chain: i32, key: i32) {
        self.edit_chain(chain, |c, _| c.receive = key.clamp(-1, DRUM_PAD_COUNT - 1));
    }

    pub fn set_play(&mut self, chain: i32, key: i32) {
        self.edit_chain(chain, |c, _| c.play = key.clamp(0, DRUM_PAD_COUNT - 1));
    }

    pub fn set_choke(&mut self, chain: i32, group: i32) {
        self.edit_chain(chain, |c, _| c.choke = group.clamp(0, DRUM_CHOKE_GROUPS));
    }

    pub fn set_audio_to(&mut self, chain: i32, target: i32) {
        self.edit_chain(chain, |c, returns| c.audio_to = if target >= 0 && target < returns as i32 { target } else { -1 });
    }

    pub fn set_send(&mut self, chain: i32, return_chain: i32, level: f32, on: bool) {
        self.edit_chain(chain, |c, returns| {
            if return_chain < 0 || return_chain >= returns as i32 {
                return;
            }
            c.sends.resize(returns, RackSend::default());
            c.sends[return_chain as usize] = RackSend { level: level.clamp(0.0, 1.0), on };
        });
    }

    pub fn set_chain_volume(&mut self, chain: i32, gain: f32) {
        self.edit_chain(chain, |c, _| c.volume = gain.clamp(0.0, 1.0));
    }

    pub fn set_chain_pan(&mut self, chain: i32, pan: f32) {
        self.edit_chain(chain, |c, _| c.pan = pan.clamp(-1.0, 1.0));
    }

    pub fn set_active(&mut self, chain: i32, active: bool) {
        self.edit_chain(chain, |c, _| c.active = active);
    }

    pub fn return_letter(k: i32) -> String {
        char::from(b'a' + k.clamp(0, 25) as u8).to_string()
    }

    pub fn return_label(&self, k: i32) -> String {
        let Some(r) = self.rack() else { return String::new() };
        let Some(c) = r.returns.get(k.max(0) as usize) else { return String::new() };
        if c.name.is_empty() {
            Self::return_letter(k)
        } else {
            format!("{} {}", Self::return_letter(k), c.name)
        }
    }

    /// Applies the Drum Rack demo kit of `DrumRackShot.cpp` through this crate's Rack API.
    pub fn apply_demo_kit(&mut self) {
        crate::drum_rack_shot::apply_demo_kit(self);
    }

    /// The pad a key selects: the first chain receiving it.
    pub fn visible_pad_keys(&self) -> Vec<i32> {
        let scroll = self.rack().map_or(DRUM_DEFAULT_SCROLL, |r| r.pad_scroll);
        let mut keys = Vec::new();
        for row in scroll..scroll + 4 {
            if row >= DRUM_PAD_ROWS {
                break;
            }
            for col in 0..DRUM_PAD_COLUMNS {
                keys.push(row_first_key(row) + col);
            }
        }
        keys
    }

    pub fn set_pad_scroll(&mut self, row: i32) {
        if let Some(r) = self.rack_mut() {
            r.pad_scroll = row.clamp(0, DRUM_PAD_ROWS - 4);
        }
    }

    pub fn scroll_pads(&mut self, delta: i32) {
        if let Some(r) = self.rack_mut() {
            r.pad_scroll = (r.pad_scroll + delta).clamp(0, DRUM_PAD_ROWS - 4);
        }
    }

    /// Assigns a sample to a pad: its instrument becomes a one-shot Sampler (an existing Sampler keeps its settings),
    /// and the pad takes the sample's name.
    pub fn assign_sample(&mut self, key: i32, sample_path: &str) -> bool {
        let stem = sample_stem(sample_path);
        let chain = self.pad_chain(key);
        let chain = if chain < 0 {
            self.add_pad(key, &stem, None)
        } else {
            chain
        };
        if chain < 0 {
            return false;
        }
        let slot = chain as usize;
        let instrument = self.rack().and_then(|r| r.chains.get(slot)).and_then(|c| {
            c.nodes.iter().find(|&&n| self.doc.nodes.get(n as usize).is_some_and(|x| x.generator)).copied()
        });
        match instrument {
            Some(n) => {
                let node = self.doc.nodes.edit().get_mut(n as usize).unwrap();
                node.channel.sample_path = sample_path.to_owned();
                node.channel.name = stem.clone();
                if node.channel.instrument != InstrumentKind::Sampler {
                    node.channel.instrument = InstrumentKind::Sampler;
                }
            }
            None => {
                let mut channel = ChannelDef::default();
                channel.instrument = InstrumentKind::Sampler;
                channel.name = stem.clone();
                channel.sample_path = sample_path.to_owned();
                channel.sampler.release = 0.0;
                let node = PatchNode { generator: true, channel, ..PatchNode::default() };
                self.add_device(chain, node);
            }
        }
        self.rack_mut().unwrap().chains[slot].name = stem;
        self.compile();
        true
    }

    /// Copies pad `chain` of `from` onto `key` of `to`, like Live's "Save as Default Pad" / a sample dropped on a pad.
    pub fn copy_pad(from: &DrumRack, chain: i32, to: &mut DrumRack, key: i32, sample_path: &str) -> i32 {
        let Some(root) = from.rack() else { return -1 };
        let Some(c) = root.chains.get(chain.max(0) as usize) else { return -1 };
        if !to.is_drum_rack() {
            return -1;
        }
        let mut name = c.name.clone();
        let mut instrument: Option<PatchNode> = None;
        let mut others = Vec::new();
        for &n in &c.nodes {
            let Some(node) = from.doc.nodes.get(n as usize) else { continue };
            if instrument.is_none() && node.generator {
                instrument = Some(node.clone());
            } else {
                others.push(node.clone());
            }
        }
        if !sample_path.is_empty() {
            let stem = sample_stem(sample_path);
            match &mut instrument {
                Some(node) if node.channel.instrument == InstrumentKind::Sampler => {}
                _ => {
                    let mut channel = ChannelDef::default();
                    channel.instrument = InstrumentKind::Sampler;
                    channel.sampler.release = 0.0;
                    instrument = Some(PatchNode { generator: true, channel, ..PatchNode::default() });
                }
            }
            if let Some(node) = &mut instrument {
                node.channel.sample_path = sample_path.to_owned();
                node.channel.name = stem.clone();
            }
            name = stem;
        }
        let k = to.add_pad(key, &name, instrument);
        if k < 0 {
            return -1;
        }
        for node in others {
            to.add_device(k, node);
        }
        let dst = &mut to.rack_mut().unwrap().chains[k as usize];
        dst.volume = c.volume;
        dst.pan = c.pan;
        dst.active = c.active;
        dst.play = c.play;
        dst.choke = c.choke;
        to.compile();
        k
    }

    /// Builds the note zones of the pads: Receive → key, Play, choke group and the chain's instrument to cut.
    pub fn compile(&mut self) {
        let zones: Vec<PatchZone> = {
            let Some(root) = self.rack() else { return };
            let nodes = self.doc.nodes.vec();
            root.chains
                .iter()
                .map(|c| {
                    let receive = c.receive.clamp(-1, DRUM_PAD_COUNT - 1);
                    let key = if receive < 0 {
                        RackZone::default()
                    } else {
                        RackZone { lo: receive, hi: receive, fade_lo: receive, fade_hi: receive }
                    };
                    let choke_node = c
                        .nodes
                        .iter()
                        .find(|&&n| n >= 0 && (n as usize) < nodes.len() && nodes[n as usize].generator)
                        .copied()
                        .unwrap_or(-1);
                    PatchZone {
                        key,
                        play_key: if receive < 0 { -1 } else { c.play.clamp(0, 127) },
                        choke: c.choke.clamp(0, DRUM_CHOKE_GROUPS),
                        choke_node,
                        ..PatchZone::default()
                    }
                })
                .collect()
        };
        {
            let root = self.rack_mut().unwrap();
            for (c, z) in root.chains.iter_mut().zip(&zones) {
                c.key = z.key;
            }
        }
        self.doc.zones = zones;

        // The pad graph: Receive -> (zone) -> the instrument -> its effects -> the chain mixer -> rack output /
        // return chain, plus the sends and the return chains. The selector / macro control cables and the surface
        // stay the host's (documented in PORTING.md).
        let chains = self.doc.rack[0].chains.clone();
        let returns = self.doc.rack[0].returns.clone();
        let any_return_solo = returns.iter().any(|r| r.solo);
        let mut wires: Vec<PatchWire> = Vec::new();
        for (i, c) in chains.iter().enumerate() {
            let note_from = PATCH_FROM_HOST;
            let note_pin = 0;
            let mut instrument = -1;
            for &n in &c.nodes {
                let Some(node) = self.doc.nodes.get(n as usize) else { continue };
                if !node.generator {
                    continue;
                }
                wires.push(PatchWire {
                    kind: PatchWireKind::Midi,
                    from: note_from,
                    from_port: note_pin,
                    to: n,
                    enabled: c.active,
                    zone: i as i32,
                    ..PatchWire::default()
                });
                instrument = n;
                break; // no MIDI-effect chain in the Drum Rack graph yet
            }
            let mut previous = instrument;
            for &n in &c.nodes {
                if self.doc.nodes.get(n as usize).is_some_and(|x| !x.generator) {
                    if previous >= 0 {
                        wires.push(PatchWire { kind: PatchWireKind::Audio, from: previous, to: n, ..PatchWire::default() });
                    }
                    previous = n;
                }
            }
            if c.mixer >= 0 {
                if previous >= 0 {
                    wires.push(PatchWire { kind: PatchWireKind::Audio, from: previous, to: c.mixer, ..PatchWire::default() });
                }
                let target = if c.audio_to >= 0 { return_head(&returns, c.audio_to) } else { PATCH_TO_HOST };
                wires.push(PatchWire {
                    kind: PatchWireKind::Audio,
                    from: c.mixer,
                    to: target,
                    enabled: c.active,
                    ..PatchWire::default()
                });
                for (k, send) in c.sends.iter().enumerate() {
                    let head = return_head(&returns, k as i32);
                    if head >= 0 {
                        wires.push(PatchWire {
                            kind: PatchWireKind::Audio,
                            from: c.mixer,
                            to: head,
                            gain: send.level.max(0.0),
                            enabled: c.active && send.on && send.level > 0.0,
                            ..PatchWire::default()
                        });
                    }
                }
            }
        }
        for ret in &returns {
            let mut previous = -1;
            for &n in &ret.nodes {
                if previous >= 0 {
                    wires.push(PatchWire { kind: PatchWireKind::Audio, from: previous, to: n, ..PatchWire::default() });
                }
                previous = n;
            }
            if ret.mixer >= 0 {
                if previous >= 0 {
                    wires.push(PatchWire { kind: PatchWireKind::Audio, from: previous, to: ret.mixer, ..PatchWire::default() });
                }
                wires.push(PatchWire {
                    kind: PatchWireKind::Audio,
                    from: ret.mixer,
                    to: PATCH_TO_HOST,
                    enabled: ret.active && (!any_return_solo || ret.solo),
                    ..PatchWire::default()
                });
            }
        }
        self.doc.wires = wires;

        // the chain mixers' volume and pan (the selector gain is the host's control cable)
        for c in chains.iter().chain(returns.iter()) {
            if c.mixer >= 0 {
                if let Some(node) = self.doc.nodes.edit().get_mut(c.mixer as usize) {
                    node.effect.params[0] = c.volume;
                    node.effect.params[1] = ((c.pan + 1.0) * 0.5).clamp(0.0, 1.0);
                    node.effect.params[2] = 1.0;
                }
            }
        }
    }

    /// A kit: every pad's devices and settings, and the return chains.
    pub fn save_kit(&self) -> DrumKit {
        let Some(r) = self.rack() else { return DrumKit::default() };
        let nodes = |c: &RackChain| c.nodes.iter().filter_map(|&n| self.doc.nodes.get(n as usize).cloned()).collect();
        DrumKit {
            name: r.name.clone(),
            pads: r
                .chains
                .iter()
                .map(|c| KitPad {
                    key: c.receive,
                    name: c.name.clone(),
                    play: c.play,
                    choke: c.choke,
                    volume: c.volume,
                    pan: c.pan,
                    active: c.active,
                    audio_to: c.audio_to,
                    sends: c.sends.clone(),
                    nodes: nodes(c),
                })
                .collect(),
            returns: r.returns.iter().map(|c| KitReturn { name: c.name.clone(), nodes: nodes(c) }).collect(),
            pad_scroll: r.pad_scroll,
            selected_chain: r.selected_chain,
        }
    }

    /// Loads [`DrumKit`] into this rack (replacing it).
    pub fn load_kit(&mut self, kit: &DrumKit) {
        *self = DrumRack::new();
        self.rack_mut().unwrap().name = kit.name.clone();
        for ret in &kit.returns {
            let k = self.add_return(&ret.name);
            self.set_chain_nodes(k, &ret.nodes);
        }
        for pad in &kit.pads {
            let k = self.add_pad(pad.key, &pad.name, None);
            if k < 0 {
                continue;
            }
            self.set_chain_nodes(k, &pad.nodes);
            let c = &mut self.rack_mut().unwrap().chains[k as usize];
            c.play = pad.play;
            c.choke = pad.choke;
            c.volume = pad.volume;
            c.pan = pad.pan;
            c.active = pad.active;
            c.audio_to = pad.audio_to;
            c.sends = pad.sends.clone();
        }
        if let Some(r) = self.rack_mut() {
            r.pad_scroll = kit.pad_scroll;
            r.selected_chain = kit.selected_chain;
        }
        self.compile();
    }

    fn set_chain_nodes(&mut self, slot: i32, nodes: &[PatchNode]) {
        let mut indices = Vec::with_capacity(nodes.len());
        for node in nodes {
            indices.push(self.push_node(node.clone()));
        }
        if let Some(c) = self.chain_mut(slot) {
            c.nodes = indices;
        }
    }

    /// Slice to Drum Rack (Live's Simpler › Slice to Drum Rack): one pad per slice from C1 up.
    pub fn slice_to_drum_rack(
        sample_path: &str,
        slices: &[f32],
        base_name: &str,
        gated: bool,
        end: f32,
        rack_name: &str,
    ) -> ChannelDef {
        let mut channel = ChannelDef::default();
        channel.instrument = InstrumentKind::Patcher;
        channel.name = if rack_name.is_empty() { base_name.to_owned() } else { rack_name.to_owned() };
        let mut drum = DrumRack::new();
        drum.rack_mut().unwrap().name = rack_name.to_owned();
        let mut starts: Vec<f32> = Vec::new();
        for &x in slices {
            if x >= 0.0 && x < end && starts.last().is_none_or(|last| x > *last) {
                starts.push(x);
            }
        }
        if starts.is_empty() {
            starts.push(0.0);
        }
        let count = starts.len().min(MAX_SLICE_PADS as usize);
        for i in 0..count {
            let mut channel_def = ChannelDef::default();
            channel_def.instrument = InstrumentKind::Sampler;
            channel_def.name = format!("{} {}", base_name, i + 1);
            channel_def.sample_path = sample_path.to_owned();
            channel_def.sampler.region_start = starts[i].clamp(0.0, 1.0);
            channel_def.sampler.region_end = if i + 1 < starts.len() { starts[i + 1] } else { end }.clamp(channel_def.sampler.region_start, 1.0);
            channel_def.sampler.release = if gated { 0.05 } else { 0.0 };
            channel_def.sampler.cut = gated;
            let node = PatchNode { generator: true, channel: channel_def, ..PatchNode::default() };
            let name = format!("{} {}", base_name, i + 1);
            let chain = drum.add_pad(DRUM_FIRST_PAD + i as i32, &name, Some(node));
            if gated {
                drum.rack_mut().unwrap().chains[chain as usize].choke = 1;
            }
        }
        drum.rack_mut().unwrap().selected_chain = 0;
        drum.rack_mut().unwrap().pad_scroll = DRUM_DEFAULT_SCROLL;
        drum.compile();
        channel.patcher = drum.doc;
        channel
    }
}

fn return_head(returns: &[RackChain], k: i32) -> i32 {
    let Some(ret) = returns.get(k.max(0) as usize) else { return -1 };
    ret.nodes.first().copied().unwrap_or(ret.mixer)
}

fn sample_stem(path: &str) -> String {
    let file = path.rsplit(['/', '\\']).next().unwrap_or(path);
    match file.rfind('.') {
        Some(dot) if dot > 0 => file[..dot].to_owned(),
        _ => file.to_owned(),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct KitPad {
    pub key: i32,
    pub name: String,
    pub play: i32,
    pub choke: i32,
    pub volume: f32,
    pub pan: f32,
    pub active: bool,
    pub audio_to: i32,
    pub sends: Vec<RackSend>,
    pub nodes: Vec<PatchNode>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct KitReturn {
    pub name: String,
    pub nodes: Vec<PatchNode>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DrumKit {
    pub name: String,
    pub pads: Vec<KitPad>,
    pub returns: Vec<KitReturn>,
    pub pad_scroll: i32,
    pub selected_chain: i32,
}

impl RackHost for DrumRack {
    fn new_drum_rack(&mut self) {
        *self = DrumRack::new();
    }
    fn add_pad(&mut self, key: i32, name: &str) {
        DrumRack::add_pad(self, key, name, None);
    }
    fn add_return(&mut self, name: &str) {
        DrumRack::add_return(self, name);
    }
    fn add_device(&mut self, slot: Slot, effect: Effect) {
        let kind = match effect {
            Effect::Reverb => EffectKind::Reverb,
            Effect::Delay => EffectKind::Delay,
            Effect::Compressor => EffectKind::Compressor,
        };
        if let Some(index) = self.slot_index(slot) {
            let node = PatchNode { effect: EffectSlot { kind, ..EffectSlot::default() }, ..PatchNode::default() };
            DrumRack::add_device(self, index as i32, node);
        }
    }
    fn set_choke(&mut self, chain: i32, group: i32) {
        DrumRack::set_choke(self, chain, group);
    }
    fn set_send(&mut self, chain: i32, return_chain: i32, volume: f32) {
        DrumRack::set_send(self, chain, return_chain, volume, true);
    }
    fn set_audio_to(&mut self, chain: i32, target: i32) {
        DrumRack::set_audio_to(self, chain, target);
    }
    fn select_chain(&mut self, chain: i32) {
        if let Some(r) = self.rack_mut() {
            r.selected_chain = chain;
        }
    }
    fn compile(&mut self) {
        DrumRack::compile(self);
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Slicing helpers (the rest of `Rack.cpp`'s Drum Rack section)

pub fn slices_in_region(starts: &[f32], from: f32, to: f32) -> Vec<f32> {
    let from = from.clamp(0.0, 1.0);
    let to = to.clamp(from, 1.0);
    let mut sorted: Vec<f32> = starts.iter().copied().filter(|x| *x > from && *x < to).collect();
    sorted.sort_by(f32::total_cmp);
    let mut out = vec![from];
    for x in sorted {
        if x - out.last().unwrap() > 1.0e-6 {
            out.push(x);
        }
    }
    out
}

pub fn grid_slices(file_seconds: f64, from: f32, to: f32, seconds_per_slice: f64) -> Vec<f32> {
    let from = from.clamp(0.0, 1.0);
    let to = to.clamp(from, 1.0);
    let mut out = vec![from];
    if !(file_seconds > 0.0) || !(seconds_per_slice > 0.0) {
        return out;
    }
    let step = seconds_per_slice / file_seconds;
    let count = (((to as f64 - from as f64) / step) - 1.0e-6).ceil() as i32;
    for i in 1..count {
        if out.len() >= DRUM_PAD_COUNT as usize {
            break;
        }
        out.push((from as f64 + step * i as f64) as f32);
    }
    out
}

pub fn slice_notes(starts: &[f32], end: f32, tick_of: impl Fn(f32) -> f64, channel: i32) -> Vec<Note> {
    let count = starts.len().min(MAX_SLICE_PADS as usize);
    let mut notes = Vec::new();
    for i in 0..count {
        let a = tick_of(starts[i]);
        let b = tick_of(if i + 1 < starts.len() { starts[i + 1] } else { end });
        if b <= 0.0 || b <= a {
            continue;
        }
        let start = a.max(0.0).round() as i64;
        let mut n = Note::default();
        n.start = start;
        n.length = (b.round() as i64 - start).max(1);
        n.key = DRUM_FIRST_PAD + i as i32;
        n.channel = channel;
        notes.push(n);
    }
    notes
}

/// Slice to New MIDI Track: the new channel, its pattern and the pattern clip under the audio clip.
pub fn add_slice_track(song: &mut Song, clip_index: i32, drum_rack: ChannelDef, mut notes: Vec<Note>, pattern_name: &str) -> i32 {
    if clip_index < 0 || clip_index as usize >= song.playlist.size() || notes.is_empty() {
        return -1;
    }
    let source = song.playlist.vec()[clip_index as usize].clone();
    if source.kind != ClipKind::Audio {
        return -1;
    }
    let mut drum_rack = drum_rack;
    drum_rack.mixer_track = song.claim_free_insert();
    let channel = song.channels.size() as i32;
    song.channels.push(drum_rack);
    let mut pattern = Pattern { name: pattern_name.to_owned(), ..Pattern::default() };
    for n in &mut notes {
        n.channel = channel;
    }
    pattern.notes = lynx_core::cowvector::CowVector::from_vec(notes);
    pattern.sort_notes();
    song.patterns.push(pattern);
    let track = source.track + 1;
    let at = track.max(0) as usize;
    if at > song.playlist_tracks.len() {
        song.playlist_tracks.resize_with(at, PlaylistTrack::default);
    }
    song.playlist_tracks.insert(at, PlaylistTrack::default());
    song.playlist_tracks[at].name = pattern_name.to_owned();
    for c in song.playlist.edit() {
        if c.track >= track {
            c.track += 1;
        }
    }
    let clip = Clip {
        kind: ClipKind::Pattern,
        pattern: song.patterns.len() as i32 - 1,
        track,
        start: source.start,
        length: source.length,
        ..Clip::default()
    };
    song.playlist.push(clip);
    channel
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlicePer {
    WarpMarker,
    Transient,
    Bar,
    Half,
    Quarter,
    Eighth,
    Sixteenth,
    ThirtySecond,
}

pub fn slice_per_name(per: SlicePer) -> &'static str {
    match per {
        SlicePer::WarpMarker => "Warp Marker",
        SlicePer::Transient => "Transient",
        SlicePer::Bar => "Bar",
        SlicePer::Half => "1/2 Note",
        SlicePer::Quarter => "1/4 Note",
        SlicePer::Eighth => "1/8 Note",
        SlicePer::Sixteenth => "1/16 Note",
        SlicePer::ThirtySecond => "1/32 Note",
    }
}

pub fn slice_per_beats(per: SlicePer, meter: Meter) -> f64 {
    match per {
        SlicePer::Bar => meter.bar() as f64 / PPQ as f64,
        SlicePer::Half => 2.0,
        SlicePer::Quarter => 1.0,
        SlicePer::Eighth => 0.5,
        SlicePer::Sixteenth => 0.25,
        SlicePer::ThirtySecond => 0.125,
        SlicePer::WarpMarker | SlicePer::Transient => 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::mixer::MixerTrack;

    fn first_generator(d: &DrumRack, chain: usize) -> Option<&PatchNode> {
        d.rack()?.chains[chain].nodes.iter().find_map(|&n| d.doc.nodes.get(n as usize)).filter(|n| n.generator)
    }

    // tests/DrumRack190ecTests.inc: drumrack190ec_a_new_drum_rack_is_an_instrument_rack_with_pads
    #[test]
    fn a_new_drum_rack_is_an_instrument_rack_with_pads() {
        let d = DrumRack::new();
        let r = d.rack().unwrap();
        assert!(r.drum && r.kind == RackKind::Instrument && r.chains.is_empty() && r.returns.is_empty());
        assert!(r.show_pads && r.pad_scroll == 19 && d.is_drum_rack());
        assert_eq!(pad_row(36), 22);
        assert_eq!(pad_row(51), 19);
        assert_eq!(row_first_key(22), 36);
        assert_eq!(row_first_key(0), 124);
        assert_eq!(pad_row(127), 0);
    }

    #[test]
    fn pads_receive_play_and_swap() {
        let mut d = DrumRack::new();
        let kick = d.add_pad(36, "Kick", None);
        assert_eq!(kick, 0);
        assert_eq!(d.pad_chain(36), 0);
        assert_eq!(d.pad_chain(37), -1);
        assert_eq!(d.pad_name(36), "Kick");
        assert_eq!(d.pad_names()[&36], "Kick");
        let c = &d.rack().unwrap().chains[0];
        assert_eq!((c.receive, c.play, c.choke, c.audio_to), (36, 60, 0, -1));
        assert!(c.mixer >= 0);
        let z = &d.doc.zones[0];
        assert_eq!(z.key, RackZone { lo: 36, hi: 36, fade_lo: 36, fade_hi: 36 });
        assert_eq!(z.play_key, 60);
        assert_eq!(d.rack().unwrap().chains[0].key, z.key);

        d.add_pad(38, "Snare", None);
        assert!(d.swap_pads(36, 38));
        assert_eq!(d.rack().unwrap().chains[0].receive, 38);
        assert_eq!(d.rack().unwrap().chains[1].receive, 36);
        assert!(d.swap_pads(38, 40));
        assert_eq!(d.rack().unwrap().chains[0].receive, 40);
        assert!(!d.swap_pads(50, 51));
    }

    #[test]
    fn all_notes_and_choke_groups() {
        let mut d = DrumRack::new();
        d.add_pad(36, "Kick", None);
        d.set_receive(0, -1);
        d.set_play(0, 72);
        d.set_choke(0, 40);
        let z = &d.doc.zones[0];
        assert_eq!(z.key, RackZone::default());
        assert_eq!(z.play_key, -1);
        assert_eq!(z.choke, 16);
        assert_eq!(d.rack().unwrap().chains[0].choke, 16);
    }

    #[test]
    fn returns_sends_routing_and_pad_levels() {
        let mut d = DrumRack::new();
        let c = d.add_pad(36, "Kick", None);
        assert_eq!(d.add_return("A"), 0);
        assert_eq!(d.add_return("B"), 1);
        assert_eq!(d.chain_slots(), 3);
        assert!(d.is_return_slot(1) && d.is_return_slot(2) && !d.is_return_slot(0));
        assert_eq!(d.rack().unwrap().chains[0].sends.len(), 2);
        assert_eq!(d.return_label(0), "a A");
        assert_eq!(d.return_label(1), "b B");
        assert_eq!(DrumRack::return_letter(1), "b");
        assert_eq!(d.return_label(2), "");

        d.set_send(c, 0, 0.5, true);
        d.set_send(c, 1, 0.25, false);
        assert_eq!(d.rack().unwrap().chains[0].sends[0], RackSend { level: 0.5, on: true });
        assert_eq!(d.rack().unwrap().chains[0].sends[1], RackSend { level: 0.25, on: false });
        d.set_audio_to(c, 1);
        assert_eq!(d.rack().unwrap().chains[0].audio_to, 1);
        d.set_audio_to(c, 9);
        assert_eq!(d.rack().unwrap().chains[0].audio_to, -1);
        d.set_chain_volume(c, 0.5);
        d.set_chain_pan(c, -0.5);
        assert_eq!(d.rack().unwrap().chains[0].volume, 0.5);
        assert_eq!(d.rack().unwrap().chains[0].pan, -0.5);

        d.set_audio_to(c, 1);
        assert!(d.remove_return(0));
        assert_eq!(d.rack().unwrap().returns.len(), 1);
        assert_eq!(d.rack().unwrap().chains[0].sends.len(), 1);
        assert_eq!(d.rack().unwrap().chains[0].audio_to, 0);
        assert_eq!(d.return_label(0), "a B");
        assert!(!d.remove_return(5));
    }

    #[test]
    fn sample_assignment_and_copy_pad() {
        let mut d = DrumRack::new();
        assert!(d.assign_sample(36, "/x/Kick.wav"));
        assert_eq!(d.pad_name(36), "Kick");
        assert_eq!(first_generator(&d, 0).unwrap().channel.sample_path, "/x/Kick.wav");
        assert_eq!(first_generator(&d, 0).unwrap().channel.instrument, InstrumentKind::Sampler);

        let mut saved = DrumRack::new();
        let k = DrumRack::copy_pad(&d, 0, &mut saved, 40, "/y/Big Clap.wav");
        assert_eq!(k, 0);
        assert_eq!(saved.pad_name(40), "Big Clap");
        let node = first_generator(&saved, 0).unwrap();
        assert_eq!(node.channel.sample_path, "/y/Big Clap.wav");
        assert_eq!(node.channel.name, "Big Clap");
        assert_eq!(saved.rack().unwrap().chains[0].receive, 40);

        let mut plain = DrumRack::new();
        assert_eq!(DrumRack::copy_pad(&d, 7, &mut plain, 50, ""), -1);
    }

    #[test]
    fn a_kit_saves_and_loads() {
        let mut d = DrumRack::new();
        d.rack_mut().unwrap().name = "Kit".into();
        d.add_pad(36, "Kick", None);
        d.assign_sample(36, "/x/kick.wav");
        d.add_return("Verb");
        d.set_choke(0, 3);
        d.set_send(0, 0, 0.5, true);
        d.set_chain_volume(0, 0.6);
        d.set_chain_pan(0, 0.25);
        let kit = d.save_kit();
        assert_eq!(kit.name, "Kit");
        assert_eq!(kit.pads.len(), 1);
        assert_eq!(kit.returns.len(), 1);

        let mut back = DrumRack::new();
        back.load_kit(&kit);
        assert_eq!(back.rack().unwrap().name, "Kit");
        assert_eq!(back.pad_name(36), "kick");
        assert_eq!(back.rack().unwrap().chains[0].choke, 3);
        assert_eq!(back.rack().unwrap().chains[0].volume, 0.6);
        assert_eq!(back.rack().unwrap().chains[0].pan, 0.25);
        assert_eq!(back.rack().unwrap().chains[0].sends[0], RackSend { level: 0.5, on: true });
        assert_eq!(back.return_label(0), "a Verb");
        assert_eq!(first_generator(&back, 0).unwrap().channel.sample_path, "/x/kick.wav");
    }

    #[test]
    fn pad_banks_follow_the_scroll() {
        let mut d = DrumRack::new();
        let keys = d.visible_pad_keys();
        assert_eq!(keys.len(), 16);
        assert!(keys.contains(&36) && keys.contains(&48) && keys.contains(&51));
        assert!(!keys.contains(&35));
        d.set_pad_scroll(0);
        let top = d.visible_pad_keys();
        assert!(top.contains(&127) && !top.contains(&36));
        d.scroll_pads(-5);
        assert_eq!(d.rack().unwrap().pad_scroll, 0);
        d.scroll_pads(100);
        assert_eq!(d.rack().unwrap().pad_scroll, 28);
    }

    // tests/DrumRackSlice190ecTests.inc: drumrack190ec_slice_helpers_region_grid_and_notes
    #[test]
    fn slice_helpers_region_grid_and_notes() {
        let region = slices_in_region(&[0.9, 0.3, 0.1, 0.5, 0.5, 0.2], 0.2, 0.8);
        assert_eq!(region, [0.2, 0.3, 0.5]);
        let grid = grid_slices(4.0, 0.0, 1.0, 1.0);
        assert_eq!(grid.len(), 4);
        assert!((grid[1] - 0.25).abs() < 1.0e-5 && (grid[3] - 0.75).abs() < 1.0e-5);
        let half = grid_slices(4.0, 0.5, 1.0, 0.5);
        assert_eq!(half.len(), 4);
        assert!((half[0] - 0.5).abs() < 1.0e-5 && (half[1] - 0.625).abs() < 1.0e-5 && (half[3] - 0.875).abs() < 1.0e-5);
        assert_eq!(grid_slices(4.0, 0.25, 1.0, 0.0), [0.25]);
        assert_eq!(grid_slices(0.0, 0.0, 1.0, 1.0), [0.0]);

        let tick_of = |f: f32| f as f64 * 1000.0 - 100.0;
        let notes = slice_notes(&[0.0, 0.25, 0.5], 0.75, tick_of, 7);
        assert_eq!(notes.len(), 3);
        assert_eq!((notes[0].start, notes[0].length, notes[0].key, notes[0].channel), (0, 150, 36, 7));
        assert_eq!((notes[1].start, notes[1].length, notes[1].key), (150, 250, 37));
        assert_eq!((notes[2].start, notes[2].length, notes[2].key), (400, 250, 38));
        assert_eq!(slice_notes(&[0.0, 0.05, 0.5], 1.0, tick_of, 0).len(), 2);
    }

    // tests/DrumRackSlice190ecTests.inc: drumrack190ec_slice_to_drum_rack_pads_from_c1_with_their_regions
    #[test]
    fn slice_to_drum_rack_pads_from_c1() {
        let gated = DrumRack::slice_to_drum_rack("/x/loop.wav", &[0.0, 0.25, 0.5], "Loop", true, 0.75, "");
        assert_eq!(gated.instrument, InstrumentKind::Patcher);
        assert_eq!(gated.name, "Loop");
        {
            let r = &gated.patcher.rack[0];
            assert!(r.drum && r.chains.len() == 3);
            let starts = [0.0f32, 0.25, 0.5];
            let ends = [0.25f32, 0.5, 0.75];
            for (c, (start, end)) in starts.iter().zip(ends).enumerate() {
                let chain = &r.chains[c];
                assert_eq!((chain.receive, chain.play, chain.choke), (36 + c as i32, 60, 1));
                assert_eq!(chain.name, format!("Loop {}", c + 1));
                let n = chain.nodes.iter().find_map(|&n| gated.patcher.nodes.get(n as usize)).unwrap();
                assert!(n.generator && n.channel.instrument == InstrumentKind::Sampler);
                assert_eq!(n.channel.sample_path, "/x/loop.wav");
                assert!((n.channel.sampler.region_start - start).abs() < 1.0e-5);
                assert!((n.channel.sampler.region_end - end).abs() < 1.0e-5);
                assert!((n.channel.sampler.release - 0.05).abs() < 1.0e-5);
                assert!(n.channel.sampler.cut);
            }
        }
        let shot = DrumRack::slice_to_drum_rack("/x/loop.wav", &[0.0, 0.5], "Loop", false, 1.0, "");
        let q = &shot.patcher.rack[0];
        assert_eq!(q.chains.len(), 2);
        assert_eq!(q.chains[0].choke, 0);
        let n = q.chains[1].nodes.iter().find_map(|&n| shot.patcher.nodes.get(n as usize)).unwrap();
        assert_eq!(n.channel.sampler.release, 0.0);
        assert!(!n.channel.sampler.cut);
        assert!((n.channel.sampler.region_end - 1.0).abs() < 1.0e-5);

        let many: Vec<f32> = (0..100).map(|i| i as f32 / 100.0).collect();
        let capped = DrumRack::slice_to_drum_rack("/x/loop.wav", &many, "Loop", true, 1.0, "");
        assert_eq!(capped.patcher.rack[0].chains.len(), MAX_SLICE_PADS as usize);
        assert_eq!(capped.patcher.rack[0].chains.last().unwrap().receive, 127);
    }

    // tests/DrumRackSlice190ecTests.inc: drumrack190ec_slice_to_new_midi_track_lands_under_the_clip
    #[test]
    fn slice_to_new_midi_track_lands_under_the_clip() {
        let mut song = Song::default();
        song.mixer.edit().resize(8, MixerTrack::default());
        let mut audio = ChannelDef::default();
        audio.name = "loop".into();
        audio.instrument = InstrumentKind::AudioClip;
        audio.sample_path = "/x/loop.wav".into();
        song.channels.push(audio);
        let mut clip = Clip::default();
        clip.kind = ClipKind::Audio;
        clip.channel = 0;
        clip.track = 2;
        clip.start = 4 * PPQ;
        clip.length = 8 * PPQ;
        song.playlist.push(clip);
        let mut other = Clip::default();
        other.track = 3;
        song.playlist.push(other);

        let drum = DrumRack::slice_to_drum_rack("/x/loop.wav", &[0.0, 0.5], "loop", true, 1.0, "");
        let notes = slice_notes(&[0.0, 0.5], 1.0, |f| f as f64 * 8.0 * PPQ as f64, 0);
        let patterns = song.patterns.len();
        let channel = add_slice_track(&mut song, 0, drum, notes, "loop");
        assert_eq!(channel, 1);
        assert_eq!(song.channels.size(), 2);
        assert!(song.channels.vec()[1].patcher.rack[0].drum);
        assert!(song.channels.vec()[1].mixer_track > 0);
        assert_eq!(song.patterns.len(), patterns + 1);
        let p = song.patterns.last().unwrap();
        assert_eq!(p.name, "loop");
        assert_eq!(p.notes.size(), 2);
        assert_eq!(p.notes.vec()[0].channel, 1);
        assert_eq!((p.notes.vec()[1].key, p.notes.vec()[1].start), (37, 4 * PPQ));
        assert_eq!(song.playlist.vec()[1].track, 4);
        let added = song.playlist.vec().last().unwrap();
        assert_eq!((added.kind, added.track, added.start, added.length), (ClipKind::Pattern, 3, 4 * PPQ, 8 * PPQ));
    }

    #[test]
    fn apply_demo_kit_builds_the_real_api() {
        let mut d = DrumRack::new();
        d.apply_demo_kit();
        let r = d.rack().unwrap();
        assert_eq!(r.chains.len(), 10);
        assert_eq!(r.returns.len(), 2);
        assert_eq!(r.selected_chain, 1);
        assert_eq!(d.pad_name(36), "Kick");
        assert_eq!(d.pad_name(45), "Ride");
        assert_eq!(r.chains[3].choke, 1);
        assert_eq!(r.chains[5].choke, 1);
        assert_eq!(r.chains[1].sends[0], RackSend { level: 0.6, on: true });
        assert_eq!(r.chains[2].sends[0], RackSend { level: 0.5, on: true });
        assert_eq!(r.chains[7].sends[1], RackSend { level: 0.55, on: true });
        assert_eq!(r.chains[2].audio_to, 0);
        assert_eq!(d.doc.zones.len(), 10);
        let kinds = |chain: &RackChain| -> Vec<EffectKind> {
            chain.nodes.iter().filter_map(|&n| d.doc.nodes.get(n as usize)).map(|n| n.effect.kind).collect()
        };
        assert!(kinds(&r.chains[1]).contains(&EffectKind::Compressor));
        assert!(kinds(&r.returns[0]).contains(&EffectKind::Reverb));
        assert!(kinds(&r.returns[1]).contains(&EffectKind::Delay));
    }

    #[test]
    fn slice_per_names_and_beats() {
        assert_eq!(slice_per_name(SlicePer::WarpMarker), "Warp Marker");
        assert_eq!(slice_per_name(SlicePer::ThirtySecond), "1/32 Note");
        let meter = Meter::new(4, 4);
        assert_eq!(slice_per_beats(SlicePer::Bar, meter), 4.0);
        assert_eq!(slice_per_beats(SlicePer::Bar, Meter::new(3, 4)), 3.0);
        assert_eq!(slice_per_beats(SlicePer::Half, meter), 2.0);
        assert_eq!(slice_per_beats(SlicePer::ThirtySecond, meter), 0.125);
        assert_eq!(slice_per_beats(SlicePer::Transient, meter), 0.0);
    }
}

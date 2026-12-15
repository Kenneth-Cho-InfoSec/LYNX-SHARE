//! Port of the pure-document half of `src/core/Rack.h` / `Rack.cpp`: the fade/volume/pan laws,
//! macro-mapping decisions, document creation (`makeRack`, chains) and `compile()` — building a
//! rack PatcherDoc's cables, Surface, published parameters and note zones from its RackDoc.
//! The graph/effect behind the cables (`makeChainMixer`, the audio thread) and the editing
//! operations that recompile (add/remove devices, group/ungroup, drum pads) live elsewhere.

use std::collections::BTreeMap;

use lynx_core::song::automation::AutomationTargetKind;
use lynx_core::song::channel::{ChannelDef, InstrumentKind};
use lynx_core::song::clip::{Clip, ClipKind};
use lynx_core::song::meter::{Meter, PPQ};
use lynx_core::song::mixer::{
    EffectKind, EffectSlot, PatchNode, PatcherDoc, RackChain, RackDoc, RackKind, RackMapping, RackSend,
    RackTarget, RackVariation, MAX_EFFECT_PARAMS, MAX_EFFECT_SLOTS, RACK_MACRO_COUNT,
};
use lynx_core::song::mixerops;
use lynx_core::song::note::Note;
use lynx_core::song::noteedit::insert_track;
use lynx_core::song::pattern::Pattern;
use lynx_core::song::song::Song;
use lynx_core::song::values::{
    PatchParam, PatchWire, PatchWireKind, PatchZone, RackZone, SurfaceControl, SurfaceControlKind,
    PATCH_FROM_HOST, PATCH_SURFACE, PATCH_TO_HOST,
};
use lynx_core_e::patcherize;

/// Surface output of the chain selector (`rack::selectorOutput`).
pub const SELECTOR_OUTPUT: i32 = RACK_MACRO_COUNT as i32;
/// Surface output of the morph knob (`rack::morphOutput`).
pub const MORPH_OUTPUT: i32 = RACK_MACRO_COUNT as i32 + 1;
/// Surface outputs of a compiled rack: 16 macros, selector, morph.
pub const SURFACE_OUTPUTS: usize = RACK_MACRO_COUNT + 2;
/// Chain-mixer parameter indices (`rack::mixerVolume/Pan/Select`).
pub const MIXER_VOLUME: usize = 0;
pub const MIXER_PAN: usize = 1;
pub const MIXER_SELECT: usize = 2;
/// 0 dB on Live's chain-volume taper (`rack::unityVolume`).
pub const UNITY_VOLUME: f32 = 0.85;
/// Drum Rack choke groups (`rack::drumChokeGroups`).
pub const DRUM_CHOKE_GROUPS: i32 = 16;
/// Drum Rack pad keys, their grid, and the note a pad plays by default (`Rack.h`).
pub const DRUM_PAD_COUNT: i32 = 128;
pub const DRUM_PAD_COLUMNS: i32 = 4;
pub const DRUM_PAD_ROWS: i32 = 32;
pub const DRUM_FIRST_PAD: i32 = 36;
pub const DRUM_PLAY_NOTE: i32 = 60;
/// The pad view's top row from the top (C1 at the bottom left).
pub const DRUM_DEFAULT_SCROLL: i32 = 19;
/// The most slice pads: C1 … the top key.
pub const MAX_SLICE_PADS: i32 = DRUM_PAD_COUNT - DRUM_FIRST_PAD;

/// LYNX's slicing templates (after Live's Slicing defaults): gated slices choke each other; one-shots overlap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SliceTemplate {
    Gated,
    OneShot,
}

fn clamp(v: f32, lo: f32, hi: f32) -> f32 {
    v.clamp(lo, hi)
}

// ---------------------------------------------------------------------------------------------------
// Laws (Rack.cpp:26-117; Live's, measured — REA §4/§8)

const TAPER_T: [f32; 7] = [0.0, 0.143, 0.22, 0.282, 0.329, 0.36, 0.4];
const TAPER_DB: [f32; 7] = [-70.0, -42.0, -32.0, -25.69, -22.0, -20.0, -18.0];

/// Live's chain-volume taper: 0..1 -> linear gain (0 = silence).
pub fn volume_gain(v: f32) -> f32 {
    let v = clamp(v, 0.0, 1.0);
    if v <= 0.0 {
        return 0.0;
    }
    let db = if v >= 0.4 {
        40.0 * (v - UNITY_VOLUME)
    } else {
        let mut db = 0.0;
        for i in 1..TAPER_T.len() {
            if v <= TAPER_T[i] {
                let f = (v - TAPER_T[i - 1]) / (TAPER_T[i] - TAPER_T[i - 1]);
                db = TAPER_DB[i - 1] + (TAPER_DB[i] - TAPER_DB[i - 1]) * f;
                break;
            }
        }
        db
    };
    10f32.powf(db / 20.0)
}

/// The taper's inverse: linear gain -> 0..1 (Live's −70 dB floor is the bottom).
pub fn volume_value(gain: f32) -> f32 {
    if !(gain > 0.0003163) {
        return 0.0;
    }
    let db = 20.0 * gain.log10();
    if db >= -18.0 {
        return clamp(UNITY_VOLUME + db / 40.0, 0.0, 1.0);
    }
    for i in 1..TAPER_DB.len() {
        if db <= TAPER_DB[i] {
            return TAPER_T[i - 1]
                + (TAPER_T[i] - TAPER_T[i - 1]) * (db - TAPER_DB[i - 1]) / (TAPER_DB[i] - TAPER_DB[i - 1]);
        }
    }
    0.4
}

/// The chain mixer's pan law: −1..1 -> left/right gains (equal power, +3 dB at the ends).
pub fn pan_gains(pan: f32) -> (f32, f32) {
    let theta = (clamp(pan, -1.0, 1.0) + 1.0) * 0.78539816;
    let (mut left, mut right) = (1.41421356 * theta.cos(), 1.41421356 * theta.sin());
    if pan.abs() < 1.0e-6 {
        left = 1.0;
        right = 1.0;
    }
    (left, right)
}

/// x in [lo, hi].
pub fn in_zone(z: &RackZone, x: f32) -> bool {
    x >= z.lo as f32 && x <= z.hi as f32
}

/// A zone's note fade at x (0…127): 1 on [fade_lo, fade_hi], 0 outside [lo, hi], linear in the fades.
pub fn fade_gain(z: &RackZone, x: f32) -> f32 {
    if !in_zone(z, x) {
        return 0.0;
    }
    if x < z.fade_lo as f32 && z.fade_lo > z.lo {
        return clamp((x - z.lo as f32 + 1.0) / (z.fade_lo - z.lo + 1) as f32, 0.0, 1.0);
    }
    if x > z.fade_hi as f32 && z.hi > z.fade_hi {
        return clamp((z.hi as f32 - x + 1.0) / (z.hi - z.fade_hi + 1) as f32, 0.0, 1.0);
    }
    1.0
}

/// Whether the zone fades on the side x is on (outside it).
pub fn fades_towards(z: &RackZone, x: f32) -> bool {
    if x < z.lo as f32 {
        z.fade_lo > z.lo
    } else if x > z.hi as f32 {
        z.hi > z.fade_hi
    } else {
        false
    }
}

/// The chain-select gain of a chain's output at selector value x: sin (π/2 · fade).
pub fn select_output_gain(z: &RackZone, x: f32) -> f32 {
    if in_zone(z, x) {
        (1.57079633 * fade_gain(z, x)).sin()
    } else if fades_towards(z, x) {
        0.0
    } else {
        1.0 // no fade on that side: the output rings on, the input is closed instead
    }
}

/// Whether an Audio Effect Rack chain's input is open at selector value x.
pub fn select_input_open(z: &RackZone, x: f32) -> bool {
    in_zone(z, x)
}

/// The selector value a compiled zone reads, from its Surface value (0..1) through its mapping range.
pub fn zone_selector(zone: &PatchZone, surface_value: f32) -> f32 {
    let v = zone.selector_min + (zone.selector_max - zone.selector_min) * clamp(surface_value, 0.0, 1.0);
    clamp(v, 0.0, 1.0) * 127.0
}

/// A note's velocity through a chain's zones (0 = it doesn't enter). Velocity 0..1.
pub fn zone_velocity(zone: &PatchZone, key: i32, velocity: f32, selector: f32) -> f32 {
    let v127 = clamp(velocity * 127.0, 1.0, 127.0);
    let mut gain = fade_gain(&zone.key, key as f32) * fade_gain(&zone.velocity, v127.round());
    if zone.selector >= 0 {
        if !in_zone(&zone.select, selector) {
            return 0.0;
        }
        if zone.selector_scales_velocity {
            gain *= fade_gain(&zone.select, selector);
        }
    }
    if gain <= 0.0 {
        return 0.0;
    }
    (1.0_f32 / 127.0).max(velocity * gain)
}

// ---------------------------------------------------------------------------------------------------
// Macro-mapping decisions (Rack.cpp:1229-1364)

/// Whether two mappings drive the same target (a target belongs to one macro).
pub fn same_target(a: &RackMapping, b: &RackMapping) -> bool {
    if a.target != b.target {
        return false;
    }
    match a.target {
        RackTarget::Param => a.node == b.node && a.param == b.param,
        RackTarget::ChainVolume | RackTarget::ChainPan => a.chain == b.chain,
        RackTarget::Selector => true,
    }
}

/// The macro mapping `target` and which of its mappings: `(macro, mapping index)`, if any.
pub fn macro_of(rack: &RackDoc, target: &RackMapping) -> Option<(i32, i32)> {
    for (m, macro_) in rack.macros.iter().enumerate() {
        for (i, x) in macro_.mappings.iter().enumerate() {
            if same_target(x, target) {
                return Some((m as i32, i as i32));
            }
        }
    }
    None
}

/// The value a mapping gives its target for a macro at `value` (0…127): linear in [min, max].
pub fn mapped_value(m: &RackMapping, value: f32) -> f32 {
    let t = clamp(value / 127.0, 0.0, 1.0);
    clamp(m.min + (m.max - m.min) * t, 0.0, 1.0)
}

/// A macro's shown name: its own, else the one mapped parameter's (`param_name`), else "Macro N".
pub fn macro_name(rack: &RackDoc, mac: i32, param_name: &str) -> String {
    if mac < 0 || mac as usize >= RACK_MACRO_COUNT {
        return String::new();
    }
    let m = &rack.macros[mac as usize];
    if !m.name.is_empty() {
        return m.name.clone();
    }
    if m.mappings.len() == 1 && !param_name.is_empty() {
        return param_name.to_owned();
    }
    format!("Macro {}", mac + 1)
}

// ---------------------------------------------------------------------------------------------------
// Documents (Rack.cpp:127-261)

/// The rack document of a PatcherDoc, if it is in rack mode.
pub fn rack_of(doc: &PatcherDoc) -> Option<&RackDoc> {
    doc.rack.first()
}

/// Whether an effect slot holds a rack.
pub fn is_rack_slot(slot: &EffectSlot) -> bool {
    slot.kind == EffectKind::Patcher && slot.patcher.is_rack()
}

/// Whether a channel holds a rack.
pub fn is_rack_channel(channel: &ChannelDef) -> bool {
    channel.instrument == InstrumentKind::Patcher && channel.patcher.is_rack()
}

fn chain_mixer_node(label: &str) -> PatchNode {
    PatchNode {
        effect: EffectSlot { kind: EffectKind::RackMixer, ..EffectSlot::default() },
        label: label.to_owned(),
        ..PatchNode::default()
    }
}

/// Adds a chain's mixer (and, for an Audio Effect Rack, its input gate) node; returns (mixer, gate).
fn add_chain_nodes(doc: &mut PatcherDoc, kind: RackKind) -> (i32, i32) {
    if kind == RackKind::MidiEffect {
        return (-1, -1);
    }
    doc.nodes.push(chain_mixer_node("Chain mixer"));
    let mixer = doc.nodes.size() as i32 - 1;
    let mut gate = -1;
    if kind == RackKind::AudioEffect {
        doc.nodes.push(chain_mixer_node("Chain input"));
        gate = doc.nodes.size() as i32 - 1;
    }
    (mixer, gate)
}

/// A new rack: one empty chain, 8 macros shown, the views Live opens a new rack with.
pub fn make_rack(kind: RackKind) -> PatcherDoc {
    let mut doc = PatcherDoc::default();
    let mut r = RackDoc::default();
    r.kind = kind;
    r.show_macros = true;
    doc.rack.push(r);
    add_chain(&mut doc, "");
    doc
}

/// The mixer-slot effect holding a new rack.
pub fn make_rack_slot(kind: RackKind) -> EffectSlot {
    EffectSlot { kind: EffectKind::Patcher, patcher: make_rack(kind), ..EffectSlot::default() }
}

/// Adds a chain (its mixer/gate nodes too) and selects it. Returns its index, or −1 without a rack.
pub fn add_chain(doc: &mut PatcherDoc, name: &str) -> i32 {
    if doc.rack.is_empty() {
        return -1;
    }
    let (kind, count) = {
        let r = &doc.rack[0];
        (r.kind, r.chains.len())
    };
    let (mixer, gate) = add_chain_nodes(doc, kind);
    let r = &mut doc.rack[0];
    let mut c = RackChain::default();
    c.name = if name.is_empty() { format!("Chain {}", count + 1) } else { name.to_owned() };
    c.mixer = mixer;
    c.gate = gate;
    r.chains.push(c);
    r.selected_chain = r.chains.len() as i32 - 1;
    r.selected_chain
}

/// Chain slots: 0…chains−1 are the chains, chains…chains+returns−1 the return chains.
pub fn chain_slots(rack: &RackDoc) -> i32 {
    (rack.chains.len() + rack.returns.len()) as i32
}

/// Whether `slot` is a return chain's slot.
pub fn is_return_slot(rack: &RackDoc, slot: i32) -> bool {
    slot >= rack.chains.len() as i32 && slot < chain_slots(rack)
}

/// The chain at `slot` (null outside).
pub fn chain_at(rack: &RackDoc, slot: i32) -> Option<&RackChain> {
    if slot < 0 {
        None
    } else if (slot as usize) < rack.chains.len() {
        Some(&rack.chains[slot as usize])
    } else {
        rack.returns.get(slot as usize - rack.chains.len())
    }
}

/// The device nodes of a chain, in order (without its mixer and gate).
pub fn devices<'a>(rack: &'a RackDoc, chain: i32) -> &'a [i32] {
    chain_at(rack, chain).map(|c| c.nodes.as_slice()).unwrap_or(&[])
}

/// Every node the rack uses for chain bookkeeping (mixers, gates): not user devices.
pub fn is_chain_node(rack: &RackDoc, node: i32) -> bool {
    rack.chains
        .iter()
        .chain(rack.returns.iter())
        .any(|c| c.mixer == node || c.gate == node)
}

fn is_midi_effect_node(n: &PatchNode) -> bool {
    n.generator && n.channel.instrument == InstrumentKind::Vfx
}

fn sampled_curve(points: usize, f: impl Fn(f32) -> f32) -> Vec<f32> {
    (0..points).map(|i| clamp(f(i as f32 / (points - 1) as f32), 0.0, 1.0)).collect()
}

/// The selector's source on the Surface and its range there: its own control, or the macro mapped onto it.
fn selector_source(r: &RackDoc) -> (i32, f32, f32) {
    for (m, macro_) in r.macros.iter().enumerate() {
        for x in &macro_.mappings {
            if x.target == RackTarget::Selector {
                return (m as i32, x.min, x.max);
            }
        }
    }
    (SELECTOR_OUTPUT, 0.0, 1.0)
}

fn morphing(r: &RackDoc, mac: usize) -> bool {
    if !r.morph_on || r.morph_a < 0 || r.morph_b < 0 {
        return false;
    }
    let (Some(a), Some(b)) = (r.variations.get(r.morph_a as usize), r.variations.get(r.morph_b as usize)) else {
        return false;
    };
    a.has[mac] && b.has[mac] && !r.macros[mac].exclude_from_variations
}

// ---------------------------------------------------------------------------------------------------
// compile (Rack.cpp:263-619)

/// Builds the cables, Surface, published parameters, note zones and node places from the RackDoc
/// (a plain Patcher is left untouched).
pub fn compile(doc: &mut PatcherDoc) {
    if doc.rack.is_empty() {
        return;
    }
    let mut r = std::mem::take(&mut doc.rack[0]);
    doc.wires.clear();
    doc.zones.clear();
    doc.published.clear();
    doc.from_midi_ports.clear();
    doc.to_midi_ports.clear();
    doc.output_tracks.clear();

    // the Surface: 16 macros, the chain selector, the morph
    doc.surface.resize(SURFACE_OUTPUTS, SurfaceControl::default());
    for k in 0..SURFACE_OUTPUTS {
        let (name, value) = if k < RACK_MACRO_COUNT {
            (macro_name(&r, k as i32, ""), clamp(r.macros[k].value / 127.0, 0.0, 1.0))
        } else if k as i32 == SELECTOR_OUTPUT {
            ("Chain Selector".to_owned(), clamp(r.selector / 127.0, 0.0, 1.0))
        } else {
            ("Morph".to_owned(), clamp(r.morph, 0.0, 1.0))
        };
        let s = &mut doc.surface[k];
        s.kind = SurfaceControlKind::Knob;
        s.x = 40.0 + 60.0 * (k % 9) as f32;
        s.y = 30.0 + 60.0 * (k / 9) as f32;
        s.name = name.clone();
        s.value = value;
        doc.published.push(PatchParam { node: PATCH_SURFACE, param: k as i32, name, ..PatchParam::default() });
    }

    let (sel_out, sel_lo, sel_hi) = selector_source(&r);
    let selector_at = |x: f32| clamp(sel_lo + (sel_hi - sel_lo) * x, 0.0, 1.0) * 127.0;

    let count = doc.nodes.size();
    let valid = |n: i32| n >= 0 && (n as usize) < count;
    let any_solo = r.chains.iter().any(|c| c.solo);
    // a Drum Rack's return chains: only effects may play into them
    for ret in &mut r.returns {
        ret.nodes.retain(|&n| valid(n) && !doc.nodes[n as usize].generator);
    }
    let return_head = |returns: &[RackChain], drum: bool, k: i32| -> i32 {
        if !drum || k < 0 || k as usize >= returns.len() {
            return -1;
        }
        let ret = &returns[k as usize];
        if !ret.nodes.is_empty() {
            ret.nodes[0]
        } else if valid(ret.mixer) {
            ret.mixer
        } else {
            -1
        }
    };

    for ci in 0..r.chains.len() {
        let c = &mut r.chains[ci];
        let audible = c.active && (!any_solo || c.solo);
        let chain_nodes: Vec<i32> = c.nodes.iter().copied().filter(|&n| valid(n)).collect();
        c.nodes = chain_nodes.clone();
        let y = 60.0 + 90.0 * ci as f32;
        let mut x = 150.0f32;
        macro_rules! place {
            ($n:expr) => {
                if valid($n) {
                    doc.nodes[$n as usize].x = x;
                    doc.nodes[$n as usize].y = y;
                    x += 130.0;
                }
            };
        }

        let mut skip_mixer_block = false;
        if r.kind == RackKind::AudioEffect {
            let mut previous = PATCH_FROM_HOST;
            macro_rules! link {
                ($n:expr) => {{
                    doc.wires.push(PatchWire { kind: PatchWireKind::Audio, from: previous, to: $n, ..PatchWire::default() });
                    previous = $n;
                }};
            }
            if valid(c.gate) {
                place!(c.gate);
                link!(c.gate);
                let gate = c.gate as usize;
                doc.nodes[gate].effect.params[MIXER_VOLUME] = UNITY_VOLUME;
                doc.nodes[gate].effect.params[MIXER_PAN] = 0.5;
                doc.wires.push(PatchWire {
                    kind: PatchWireKind::Control,
                    from: PATCH_SURFACE,
                    from_port: sel_out,
                    to: c.gate,
                    to_port: MIXER_SELECT as i32,
                    curve: sampled_curve(129, |v| {
                        if select_input_open(&c.select, selector_at(v)) { 1.0 } else { 0.0 }
                    }),
                    ..PatchWire::default()
                });
            }
            for &n in &chain_nodes {
                if !doc.nodes[n as usize].generator {
                    place!(n);
                    link!(n);
                }
            }
            if valid(c.mixer) {
                place!(c.mixer);
                link!(c.mixer);
            }
            doc.wires.push(PatchWire {
                kind: PatchWireKind::Audio,
                from: previous,
                to: PATCH_TO_HOST,
                enabled: audible,
                ..PatchWire::default()
            });
        } else {
            // notes: From LYNX -> (the chain's zones) -> MIDI effects -> the instrument;
            // audio: instrument -> effects -> mixer
            let mut z = PatchZone {
                key: c.key,
                velocity: c.velocity,
                select: c.select,
                selector: sel_out,
                selector_min: sel_lo,
                selector_max: sel_hi,
                selector_scales_velocity: r.kind == RackKind::MidiEffect,
                selector_filters_ctrl: r.selector_filters_ctrl,
                ..PatchZone::default()
            };
            if r.drum {
                let receive = c.receive.clamp(-1, 127);
                z.key = if receive < 0 {
                    RackZone::default()
                } else {
                    RackZone { lo: receive, hi: receive, fade_lo: receive, fade_hi: receive }
                };
                c.key = z.key;
                z.play_key = if receive < 0 { -1 } else { c.play.clamp(0, 127) };
                z.choke = c.choke.clamp(0, DRUM_CHOKE_GROUPS);
            }
            let zone_idx = doc.zones.len() as i32;
            doc.zones.push(z);

            let mut note_from = PATCH_FROM_HOST;
            let mut first = true;
            let mut instrument = -1;
            for &n in &chain_nodes {
                let (generator, midi_fx) = {
                    let node = &doc.nodes[n as usize];
                    (node.generator, is_midi_effect_node(node))
                };
                if !generator {
                    continue;
                }
                place!(n);
                doc.wires.push(PatchWire {
                    kind: PatchWireKind::Midi,
                    from: note_from,
                    to: n,
                    enabled: c.active,
                    zone: if first { zone_idx } else { -1 },
                    ..PatchWire::default()
                });
                first = false;
                if midi_fx {
                    note_from = n;
                } else {
                    instrument = n;
                    break;
                }
            }
            if r.drum {
                doc.zones[zone_idx as usize].choke_node = instrument;
            }
            if r.kind == RackKind::MidiEffect {
                if note_from != PATCH_FROM_HOST {
                    doc.wires.push(PatchWire {
                        kind: PatchWireKind::Midi,
                        from: note_from,
                        to: PATCH_TO_HOST,
                        enabled: audible,
                        ..PatchWire::default()
                    });
                    if !doc.to_midi_ports.contains(&0) {
                        doc.to_midi_ports.push(0);
                    }
                }
                skip_mixer_block = true;
            } else {
                let mut previous = instrument;
                if previous >= 0 {
                    for &n in &chain_nodes {
                        if !doc.nodes[n as usize].generator {
                            place!(n);
                            doc.wires.push(PatchWire {
                                kind: PatchWireKind::Audio,
                                from: previous,
                                to: n,
                                ..PatchWire::default()
                            });
                            previous = n;
                        }
                    }
                }
                if valid(c.mixer) {
                    place!(c.mixer);
                    if previous >= 0 {
                        doc.wires.push(PatchWire {
                            kind: PatchWireKind::Audio,
                            from: previous,
                            to: c.mixer,
                            ..PatchWire::default()
                        });
                    }
                    let head = return_head(&r.returns, r.drum, c.audio_to);
                    doc.wires.push(PatchWire {
                        kind: PatchWireKind::Audio,
                        from: c.mixer,
                        to: if r.drum && head >= 0 { head } else { PATCH_TO_HOST },
                        enabled: audible,
                        ..PatchWire::default()
                    });
                    if r.drum {
                        c.sends.resize(r.returns.len(), Default::default());
                        for k in 0..r.returns.len() {
                            let head = return_head(&r.returns, r.drum, k as i32);
                            if head >= 0 {
                                let send = c.sends[k];
                                doc.wires.push(PatchWire {
                                    kind: PatchWireKind::Audio,
                                    from: c.mixer,
                                    to: head,
                                    gain: send.level.max(0.0),
                                    enabled: audible && send.on && send.level > 0.0,
                                    ..PatchWire::default()
                                });
                            }
                        }
                    }
                }
            }
        }

        // the chain mixer: volume, pan, and the chain-select gain from the selector (or its macro)
        if !skip_mixer_block && valid(c.mixer) {
            let (volume, pan, select) = (c.volume, c.pan, c.select);
            let mixer = c.mixer as usize;
            doc.nodes[mixer].effect.params[MIXER_VOLUME] = volume_value(volume);
            doc.nodes[mixer].effect.params[MIXER_PAN] = clamp((pan + 1.0) * 0.5, 0.0, 1.0);
            doc.nodes[mixer].effect.params[MIXER_SELECT] = 1.0;
            doc.wires.push(PatchWire {
                kind: PatchWireKind::Control,
                from: PATCH_SURFACE,
                from_port: sel_out,
                to: c.mixer,
                to_port: MIXER_SELECT as i32,
                curve: sampled_curve(129, |v| select_output_gain(&select, selector_at(v))),
                ..PatchWire::default()
            });
        }
    }

    // a Drum Rack's return chains: their effects in series, then their mixer, into the rack's output
    if r.drum {
        let any_return_solo = r.returns.iter().any(|ret| ret.solo);
        for k in 0..r.returns.len() {
            if !valid(r.returns[k].mixer) {
                r.returns[k].mixer = -1;
            }
            let y = 60.0 + 90.0 * (r.chains.len() + k) as f32;
            let mut x = 150.0f32;
            let mut previous = -1;
            for &n in &r.returns[k].nodes.clone() {
                doc.nodes[n as usize].x = x;
                doc.nodes[n as usize].y = y;
                x += 130.0;
                if previous >= 0 {
                    doc.wires.push(PatchWire {
                        kind: PatchWireKind::Audio,
                        from: previous,
                        to: n,
                        ..PatchWire::default()
                    });
                }
                previous = n;
            }
            let ret = &r.returns[k];
            if ret.mixer < 0 {
                continue;
            }
            doc.nodes[ret.mixer as usize].x = x;
            doc.nodes[ret.mixer as usize].y = y;
            if previous >= 0 {
                doc.wires.push(PatchWire {
                    kind: PatchWireKind::Audio,
                    from: previous,
                    to: ret.mixer,
                    ..PatchWire::default()
                });
            }
            let mixer = ret.mixer as usize;
            doc.nodes[mixer].effect.params[MIXER_VOLUME] = volume_value(ret.volume);
            doc.nodes[mixer].effect.params[MIXER_PAN] = clamp((ret.pan + 1.0) * 0.5, 0.0, 1.0);
            doc.nodes[mixer].effect.params[MIXER_SELECT] = 1.0;
            doc.wires.push(PatchWire {
                kind: PatchWireKind::Audio,
                from: ret.mixer,
                to: PATCH_TO_HOST,
                enabled: ret.active && (!any_return_solo || ret.solo),
                ..PatchWire::default()
            });
        }
    }

    // macro mappings: a control cable each, the curve {min, max}; with the morph on, a morphing
    // macro's cables come from the Morph knob (A's value -> B's)
    for m in 0..RACK_MACRO_COUNT {
        for x in r.macros[m].mappings.clone() {
            let mut w = PatchWire {
                kind: PatchWireKind::Control,
                from: PATCH_SURFACE,
                from_port: m as i32,
                curve: vec![clamp(x.min, 0.0, 1.0), clamp(x.max, 0.0, 1.0)],
                ..PatchWire::default()
            };
            if morphing(&r, m) {
                let a = r.variations[r.morph_a as usize].values[m];
                let b = r.variations[r.morph_b as usize].values[m];
                w.from_port = MORPH_OUTPUT;
                w.curve = vec![mapped_value(&x, a), mapped_value(&x, b)];
            }
            match x.target {
                RackTarget::Param => {
                    if !valid(x.node) || x.param < 0 {
                        continue;
                    }
                    w.to = x.node;
                    w.to_port = x.param;
                }
                RackTarget::ChainVolume | RackTarget::ChainPan => {
                    if x.chain < 0 || x.chain as usize >= r.chains.len() {
                        continue;
                    }
                    let mixer = r.chains[x.chain as usize].mixer;
                    if !valid(mixer) {
                        continue;
                    }
                    w.to = mixer;
                    w.to_port = if x.target == RackTarget::ChainVolume { MIXER_VOLUME } else { MIXER_PAN } as i32;
                }
                RackTarget::Selector => continue,
            }
            doc.wires.push(w);
        }
    }

    doc.rack[0] = r;
}

// ---------------------------------------------------------------------------------------------------
// Chains and devices (Rack.cpp:624-855)

fn is_instrument_node(n: &PatchNode) -> bool {
    n.generator && n.channel.instrument != InstrumentKind::Vfx
}

fn chain_at_mut(rack: &mut RackDoc, slot: i32) -> Option<&mut RackChain> {
    if slot < 0 {
        None
    } else if (slot as usize) < rack.chains.len() {
        Some(&mut rack.chains[slot as usize])
    } else {
        rack.returns.get_mut(slot as usize - rack.chains.len())
    }
}

/// Shifts every rack index above `node` down by one (the node was erased from the Patcher).
fn forget_node(r: &mut RackDoc, node: i32) {
    for c in r.chains.iter_mut().chain(r.returns.iter_mut()) {
        c.nodes.retain(|&n| n != node);
        for n in &mut c.nodes {
            if *n > node {
                *n -= 1;
            }
        }
        for k in [&mut c.mixer, &mut c.gate] {
            if *k == node {
                *k = -1;
            } else if *k > node {
                *k -= 1;
            }
        }
    }
    for m in &mut r.macros {
        m.mappings.retain(|x| !(x.target == RackTarget::Param && x.node == node));
        for x in &mut m.mappings {
            if x.target == RackTarget::Param && x.node > node {
                x.node -= 1;
            }
        }
    }
}

fn erase_node(doc: &mut PatcherDoc, node: i32) {
    if node < 0 || node as usize >= doc.nodes.size() {
        return;
    }
    doc.nodes.remove(node as usize);
    doc.wires.clear(); // (compile() builds them again)
    if !doc.rack.is_empty() {
        forget_node(&mut doc.rack[0], node);
    }
}

fn new_node(doc: &mut PatcherDoc, node: PatchNode) -> i32 {
    doc.nodes.push(node);
    doc.nodes.size() as i32 - 1
}

/// Removes a chain with its devices, mixer and gate; its macros' mappings go and the later chains'
/// indices move down. Recompiles.
pub fn remove_chain(doc: &mut PatcherDoc, chain: i32) -> bool {
    if doc.rack.is_empty() || chain < 0 || chain as usize >= doc.rack[0].chains.len() {
        return false;
    }
    let r = &mut doc.rack[0];
    let mut nodes = r.chains[chain as usize].nodes.clone();
    let (mixer, gate) = (r.chains[chain as usize].mixer, r.chains[chain as usize].gate);
    if mixer >= 0 {
        nodes.push(mixer);
    }
    if gate >= 0 {
        nodes.push(gate);
    }
    for m in &mut r.macros {
        m.mappings.retain(|x| x.target == RackTarget::Param || x.target == RackTarget::Selector || x.chain != chain);
        for x in &mut m.mappings {
            if x.target != RackTarget::Param && x.target != RackTarget::Selector && x.chain > chain {
                x.chain -= 1;
            }
        }
    }
    r.chains.remove(chain as usize);
    nodes.sort_unstable_by(|a, b| b.cmp(a));
    for n in nodes {
        erase_node(doc, n);
    }
    let r = &mut doc.rack[0];
    r.selected_chain = r.selected_chain.clamp(0, (r.chains.len() as i32 - 1).max(0));
    compile(doc);
    true
}

/// Duplicates a chain: its devices are new nodes and its parameter mappings follow onto them.
pub fn duplicate_chain(doc: &mut PatcherDoc, chain: i32) -> i32 {
    if doc.rack.is_empty() || chain < 0 || chain as usize >= doc.rack[0].chains.len() {
        return -1;
    }
    let kind = doc.rack[0].kind;
    let mut copy = doc.rack[0].chains[chain as usize].clone();
    let mut moved: Vec<(i32, i32)> = Vec::new(); // old node -> new node
    for i in 0..copy.nodes.len() {
        let old = copy.nodes[i];
        let mut node = doc.nodes[old as usize].clone();
        node.effect.instance = Default::default();
        let now = new_node(doc, node);
        moved.push((old, now));
        copy.nodes[i] = now;
    }
    copy.mixer = -1;
    copy.gate = -1;
    copy.solo = false;
    let (mixer, gate) = add_chain_nodes(doc, kind);
    copy.mixer = mixer;
    copy.gate = gate;
    let r = &mut doc.rack[0];
    for m in &mut r.macros {
        let before = m.mappings.len();
        for i in 0..before {
            let x = m.mappings[i].clone();
            if x.target != RackTarget::Param {
                continue;
            }
            for &(from, to) in &moved {
                if x.node == from {
                    let mut y = x.clone();
                    y.node = to;
                    m.mappings.push(y);
                }
            }
        }
    }
    r.chains.insert(chain as usize + 1, copy);
    r.selected_chain = chain + 1;
    compile(doc);
    chain + 1
}

/// Moves a chain and the chain mappings that name it.
pub fn move_chain(doc: &mut PatcherDoc, from: i32, to: i32) -> bool {
    if doc.rack.is_empty() {
        return false;
    }
    let r = &mut doc.rack[0];
    let len = r.chains.len() as i32;
    if from < 0 || from >= len || to < 0 || to >= len || from == to {
        return false;
    }
    let c = r.chains.remove(from as usize);
    r.chains.insert(to as usize, c);
    for m in &mut r.macros {
        for x in &mut m.mappings {
            if x.target == RackTarget::ChainVolume || x.target == RackTarget::ChainPan {
                if x.chain == from {
                    x.chain = to;
                } else if from < to && x.chain > from && x.chain <= to {
                    x.chain -= 1;
                } else if to < from && x.chain >= to && x.chain < from {
                    x.chain += 1;
                }
            }
        }
    }
    r.selected_chain = to;
    compile(doc);
    true
}

/// Adds a device to a chain at `position`, kept in the rack kind's order (MIDI effects, the
/// instrument, audio effects). Returns the node index, or −1 when the rack kind refuses it.
pub fn add_device(doc: &mut PatcherDoc, chain: i32, node: PatchNode, position: i32) -> i32 {
    if doc.rack.is_empty() || chain_at(&doc.rack[0], chain).is_none() {
        return -1;
    }
    let kind = doc.rack[0].kind;
    let is_return = is_return_slot(&doc.rack[0], chain);
    let midi = is_midi_effect_node(&node);
    let instrument = is_instrument_node(&node);
    if (kind == RackKind::AudioEffect && node.generator)
        || (kind == RackKind::MidiEffect && !midi)
        || (is_return && node.generator)
    {
        return -1;
    }
    let list = &chain_at(&doc.rack[0], chain).unwrap().nodes;
    if instrument
        && list.iter().any(|&n| is_instrument_node(&doc.nodes[n as usize]))
    {
        return -1; // (one instrument per chain)
    }
    let rank_of = |n: &PatchNode| if is_midi_effect_node(n) { 0 } else if is_instrument_node(n) { 1 } else { 2 };
    let rank = rank_of(&node);
    let size = list.len() as i32;
    let position = if position < 0 || position > size { size } else { position };
    // the first place that keeps the order: after every lower rank, before every higher rank
    let (mut lo, mut hi) = (0i32, size);
    for (i, &n) in list.iter().enumerate() {
        let k = rank_of(&doc.nodes[n as usize]);
        if k < rank {
            lo = i as i32 + 1;
        }
        if k > rank && hi == size {
            hi = i as i32;
        }
    }
    let position = position.clamp(lo, lo.max(hi));
    let index = new_node(doc, node);
    let chains_len = doc.rack[0].chains.len();
    let r = &mut doc.rack[0];
    let list = if (chain as usize) < chains_len {
        &mut r.chains[chain as usize].nodes
    } else {
        &mut r.returns[chain as usize - chains_len].nodes
    };
    list.insert(position as usize, index);
    compile(doc);
    index
}

/// Removes a device and its mappings; the later node indices move down. Recompiles.
pub fn remove_device(doc: &mut PatcherDoc, chain: i32, position: i32) -> bool {
    if doc.rack.is_empty() {
        return false;
    }
    let Some(c) = chain_at(&doc.rack[0], chain) else { return false };
    if position < 0 || position as usize >= c.nodes.len() {
        return false;
    }
    let node = c.nodes[position as usize];
    erase_node(doc, node);
    compile(doc);
    true
}

/// Moves a device within its chain, only among devices of its own kind.
pub fn move_device(doc: &mut PatcherDoc, chain: i32, from: i32, to: i32) -> bool {
    if doc.rack.is_empty() || chain_at(&doc.rack[0], chain).is_none() {
        return false;
    }
    let list = &chain_at(&doc.rack[0], chain).unwrap().nodes;
    if from < 0 || from as usize >= list.len() || to < 0 || to as usize >= list.len() || from == to {
        return false;
    }
    let n = list[from as usize];
    let node = &doc.nodes[n as usize];
    let lo = list
        .iter()
        .filter(|&&k| {
            let d = &doc.nodes[k as usize];
            if is_midi_effect_node(node) {
                false
            } else if is_instrument_node(node) {
                is_midi_effect_node(d)
            } else {
                d.generator
            }
        })
        .count() as i32;
    let same = list
        .iter()
        .filter(|&&k| {
            let d = &doc.nodes[k as usize];
            is_midi_effect_node(d) == is_midi_effect_node(node) && d.generator == node.generator
        })
        .count() as i32;
    let to = to.clamp(lo, lo + same - 1);
    if to == from {
        return false;
    }
    let chains_len = doc.rack[0].chains.len();
    let r = &mut doc.rack[0];
    let list = if (chain as usize) < chains_len {
        &mut r.chains[chain as usize].nodes
    } else {
        &mut r.returns[chain as usize - chains_len].nodes
    };
    list.remove(from as usize);
    list.insert(to as usize, n);
    compile(doc);
    true
}

pub fn set_solo(doc: &mut PatcherDoc, chain: i32, solo: bool) {
    if let Some(c) = doc.rack.first_mut().and_then(|r| chain_at_mut(r, chain)) {
        c.solo = solo;
        compile(doc);
    }
}

pub fn set_active(doc: &mut PatcherDoc, chain: i32, active: bool) {
    if let Some(c) = doc.rack.first_mut().and_then(|r| chain_at_mut(r, chain)) {
        c.active = active;
        compile(doc);
    }
}

pub fn set_chain_volume(doc: &mut PatcherDoc, chain: i32, gain: f32) {
    if let Some(c) = doc.rack.first_mut().and_then(|r| chain_at_mut(r, chain)) {
        c.volume = clamp(gain, 0.0, volume_gain(1.0));
        compile(doc);
    }
}

pub fn set_chain_pan(doc: &mut PatcherDoc, chain: i32, pan: f32) {
    if let Some(c) = doc.rack.first_mut().and_then(|r| chain_at_mut(r, chain)) {
        c.pan = clamp(pan, -1.0, 1.0);
        compile(doc);
    }
}

pub fn set_selector(doc: &mut PatcherDoc, value: f32) {
    let Some(r) = doc.rack.first_mut() else { return };
    r.selector = clamp(value, 0.0, 127.0);
    if (SELECTOR_OUTPUT as usize) < doc.surface.len() {
        doc.surface[SELECTOR_OUTPUT as usize].value = r.selector / 127.0;
    } else {
        compile(doc);
    }
}

// ---------------------------------------------------------------------------------------------------
// Macro mappings and variations (Rack.cpp:1229-1530)

/// Maps a target to a macro (a target belongs to one macro: an existing mapping moves).
pub fn map(doc: &mut PatcherDoc, mac: i32, mapping: &RackMapping) -> bool {
    if doc.rack.is_empty() || mac < 0 || mac as usize >= RACK_MACRO_COUNT {
        return false;
    }
    {
        let r = &doc.rack[0];
        match mapping.target {
            RackTarget::Param => {
                if mapping.node < 0
                    || mapping.node as usize >= doc.nodes.size()
                    || is_chain_node(r, mapping.node)
                    || mapping.param < 0
                {
                    return false;
                }
            }
            RackTarget::ChainVolume | RackTarget::ChainPan => {
                if mapping.chain < 0
                    || mapping.chain as usize >= r.chains.len()
                    || r.kind == RackKind::MidiEffect
                {
                    return false;
                }
            }
            RackTarget::Selector => {}
        }
    }
    if let Some((owner, at)) = macro_of(&doc.rack[0], mapping) {
        doc.rack[0].macros[owner as usize].mappings.remove(at as usize);
    }
    doc.rack[0].macros[mac as usize].mappings.push(mapping.clone());
    compile(doc);
    true
}

/// Removes a macro's mapping. Recompiles.
pub fn unmap(doc: &mut PatcherDoc, mac: i32, mapping: i32) -> bool {
    if doc.rack.is_empty() || mac < 0 || mac as usize >= RACK_MACRO_COUNT {
        return false;
    }
    let list = &mut doc.rack[0].macros[mac as usize].mappings;
    if mapping < 0 || mapping as usize >= list.len() {
        return false;
    }
    list.remove(mapping as usize);
    compile(doc);
    true
}

/// Swaps a mapping's range ends (an inverted macro). Recompiles.
pub fn invert_range(doc: &mut PatcherDoc, mac: i32, mapping: i32) -> bool {
    if doc.rack.is_empty() || mac < 0 || mac as usize >= RACK_MACRO_COUNT {
        return false;
    }
    let list = &mut doc.rack[0].macros[mac as usize].mappings;
    if mapping < 0 || mapping as usize >= list.len() {
        return false;
    }
    let x = &mut list[mapping as usize];
    std::mem::swap(&mut x.min, &mut x.max);
    compile(doc);
    true
}

/// Sets a macro value and applies it to its targets in the document too (shown values, saving, export).
pub fn set_macro(doc: &mut PatcherDoc, mac: i32, value: f32) {
    if doc.rack.is_empty() || mac < 0 || mac as usize >= RACK_MACRO_COUNT {
        return;
    }
    let mut r = std::mem::take(&mut doc.rack[0]);
    let m = &mut r.macros[mac as usize];
    m.value = clamp(value, 0.0, 127.0);
    let v = m.value;
    let mappings = m.mappings.clone();
    if (mac as usize) < doc.surface.len() {
        doc.surface[mac as usize].value = v / 127.0;
    }
    for x in mappings {
        let mapped = mapped_value(&x, v);
        match x.target {
            RackTarget::Param => {
                if x.node >= 0
                    && (x.node as usize) < doc.nodes.size()
                    && !doc.nodes[x.node as usize].generator
                    && x.param >= 0
                    && (x.param as usize) < MAX_EFFECT_PARAMS
                    && doc.nodes[x.node as usize].effect.kind != EffectKind::Plugin
                {
                    doc.nodes[x.node as usize].effect.params[x.param as usize] = mapped;
                }
            }
            RackTarget::ChainVolume => {
                if x.chain >= 0 && (x.chain as usize) < r.chains.len() {
                    r.chains[x.chain as usize].volume = volume_gain(mapped);
                    let n = r.chains[x.chain as usize].mixer;
                    if n >= 0 && (n as usize) < doc.nodes.size() {
                        doc.nodes[n as usize].effect.params[MIXER_VOLUME] = mapped;
                    }
                }
            }
            RackTarget::ChainPan => {
                if x.chain >= 0 && (x.chain as usize) < r.chains.len() {
                    r.chains[x.chain as usize].pan = mapped * 2.0 - 1.0;
                    let n = r.chains[x.chain as usize].mixer;
                    if n >= 0 && (n as usize) < doc.nodes.size() {
                        doc.nodes[n as usize].effect.params[MIXER_PAN] = mapped;
                    }
                }
            }
            RackTarget::Selector => r.selector = mapped * 127.0,
        }
    }
    doc.rack[0] = r;
}

/// Randomizes the mapped, non-excluded macros from `seed` (xorshift32). Returns how many changed.
pub fn randomize(doc: &mut PatcherDoc, seed: &mut u32) -> i32 {
    if doc.rack.is_empty() {
        return 0;
    }
    let mut changed = 0;
    for m in 0..RACK_MACRO_COUNT {
        let macro_ = &doc.rack[0].macros[m];
        if macro_.mappings.is_empty() || macro_.exclude_from_random {
            continue;
        }
        *seed ^= *seed << 13;
        *seed ^= *seed >> 17;
        *seed ^= *seed << 5;
        set_macro(doc, m as i32, (*seed % 128) as f32);
        changed += 1;
    }
    changed
}

/// The macro knobs shown after "more": 1, 2, 4 … 16.
pub fn more_macros(shown: i32) -> i32 {
    if shown < 2 {
        2
    } else {
        RACK_MACRO_COUNT.min(((shown + 2) / 2 * 2) as usize) as i32
    }
}

/// The macro knobs shown after "fewer": 16 … 2, then 1.
pub fn fewer_macros(shown: i32) -> i32 {
    if shown <= 2 {
        1
    } else {
        (shown - 1) / 2 * 2
    }
}

/// A variation's captured values: a macro with a mapping has its value, the others stay untouched.
fn captured(r: &RackDoc) -> ([f32; RACK_MACRO_COUNT], [bool; RACK_MACRO_COUNT]) {
    let mut values = [0.0; RACK_MACRO_COUNT];
    let mut has = [false; RACK_MACRO_COUNT];
    for m in 0..RACK_MACRO_COUNT {
        let macro_ = &r.macros[m];
        has[m] = !macro_.mappings.is_empty();
        values[m] = if has[m] { macro_.value } else { -1.0 };
    }
    (values, has)
}

/// Stores the mapped macros' values as a new "Variation N". Returns its index.
pub fn store_variation(doc: &mut PatcherDoc) -> i32 {
    if doc.rack.is_empty() {
        return -1;
    }
    let mut n = 1;
    let name = loop {
        let name = format!("Variation {n}");
        if !doc.rack[0].variations.iter().any(|x| x.name == name) {
            break name;
        }
        n += 1;
    };
    let (values, has) = captured(&doc.rack[0]);
    let r = &mut doc.rack[0];
    r.variations.push(RackVariation { name, values, has });
    r.selected_variation = r.variations.len() as i32 - 1;
    r.selected_variation
}

/// Recaptures a variation from the current macro values. Recompiles (a morph between it changes).
pub fn overwrite_variation(doc: &mut PatcherDoc, index: i32) -> bool {
    if doc.rack.is_empty() || index < 0 || index as usize >= doc.rack[0].variations.len() {
        return false;
    }
    let (values, has) = captured(&doc.rack[0]);
    {
        let v = &mut doc.rack[0].variations[index as usize];
        v.values = values;
        v.has = has;
    }
    doc.rack[0].selected_variation = index;
    compile(doc);
    true
}

/// Applies a variation to the macros that hold a value and are not excluded from variations.
pub fn launch_variation(doc: &mut PatcherDoc, index: i32) -> bool {
    if doc.rack.is_empty() || index < 0 || index as usize >= doc.rack[0].variations.len() {
        return false;
    }
    let v = doc.rack[0].variations[index as usize].clone();
    for m in 0..RACK_MACRO_COUNT {
        if v.has[m] && !doc.rack[0].macros[m].exclude_from_variations {
            set_macro(doc, m as i32, v.values[m]);
        }
    }
    doc.rack[0].selected_variation = index;
    true
}

/// Renames a variation (an empty name is refused).
pub fn rename_variation(doc: &mut PatcherDoc, index: i32, name: &str) -> bool {
    if doc.rack.is_empty() || index < 0 || index as usize >= doc.rack[0].variations.len() || name.is_empty() {
        return false;
    }
    doc.rack[0].variations[index as usize].name = name.to_owned();
    true
}

/// Copies a variation after itself; the morph ends move with it. Returns the copy's index.
pub fn duplicate_variation(doc: &mut PatcherDoc, index: i32) -> i32 {
    if doc.rack.is_empty() || index < 0 || index as usize >= doc.rack[0].variations.len() {
        return -1;
    }
    let r = &mut doc.rack[0];
    let copy = r.variations[index as usize].clone();
    r.variations.insert(index as usize + 1, copy);
    for k in [&mut r.morph_a, &mut r.morph_b] {
        if *k > index {
            *k += 1;
        }
    }
    r.selected_variation = index + 1;
    index + 1
}

/// Deletes a variation; the morph ends and the selection that named it move. Recompiles.
pub fn delete_variation(doc: &mut PatcherDoc, index: i32) -> bool {
    if doc.rack.is_empty() || index < 0 || index as usize >= doc.rack[0].variations.len() {
        return false;
    }
    let r = &mut doc.rack[0];
    r.variations.remove(index as usize);
    for k in [&mut r.morph_a, &mut r.morph_b, &mut r.selected_variation] {
        *k = if *k == index { -1 } else if *k > index { *k - 1 } else { *k };
    }
    compile(doc);
    true
}

/// Every macro's value at a morph amount: halfway (and any point) between the A and B variations
/// for the morphing macros.
pub fn morph_values(rack: &RackDoc, amount: f32) -> [f32; RACK_MACRO_COUNT] {
    let amount = clamp(amount, 0.0, 1.0);
    let mut out = [0.0; RACK_MACRO_COUNT];
    for m in 0..RACK_MACRO_COUNT {
        out[m] = rack.macros[m].value;
        if morphing(rack, m) {
            let a = rack.variations[rack.morph_a as usize].values[m];
            let b = rack.variations[rack.morph_b as usize].values[m];
            out[m] = a + (b - a) * amount;
        }
    }
    out
}

/// Sets the Morph knob and, when the morph is on, the morphing macros' values.
pub fn set_morph(doc: &mut PatcherDoc, amount: f32) {
    if doc.rack.is_empty() {
        return;
    }
    let (morph, on) = {
        let r = &mut doc.rack[0];
        r.morph = clamp(amount, 0.0, 1.0);
        (r.morph, r.morph_on)
    };
    if (MORPH_OUTPUT as usize) < doc.surface.len() {
        doc.surface[MORPH_OUTPUT as usize].value = morph;
    }
    if !on {
        return;
    }
    let values = morph_values(&doc.rack[0], morph);
    for m in 0..RACK_MACRO_COUNT {
        if morphing(&doc.rack[0], m) {
            set_macro(doc, m as i32, values[m]);
        }
    }
}

// ---------------------------------------------------------------------------------------------------
// Group / ungroup (Rack.cpp:855-1225)

/// Wraps effect slots in a one-chain Audio Effect Rack.
pub fn group(slots: &[EffectSlot]) -> EffectSlot {
    let mut slot = make_rack_slot(RackKind::AudioEffect);
    for s in slots {
        let mut n = PatchNode::default();
        n.effect = s.clone();
        n.effect.row = -1;
        n.effect.instance = Default::default();
        add_device(&mut slot.patcher, 0, n, -1);
    }
    slot
}

/// Turns a plain series Patcher into an Audio Effect Rack (one chain holding its devices).
/// `plugin_value` gives a plugin parameter's current value, or a negative number when unknown.
pub fn from_patcher(doc: &mut PatcherDoc, plugin_value: impl Fn(i32, i32) -> f32) -> bool {
    if doc.is_rack() || doc.nodes.is_empty() || doc.published.len() > RACK_MACRO_COUNT || !doc.surface.is_empty() {
        return false;
    }
    // a plugin's parameter: its current value, or no grouping (a macro at 0 would move it)
    let mut plugin_values = vec![-1.0; doc.published.len()];
    for k in 0..doc.published.len() {
        let p = &doc.published[k];
        if p.node >= 0 && (p.node as usize) < doc.nodes.size() && doc.nodes[p.node as usize].effect.kind == EffectKind::Plugin {
            plugin_values[k] = plugin_value(p.node, p.param);
            if !(plugin_values[k] >= 0.0) {
                return false;
            }
        }
    }
    for n in doc.nodes.iter() {
        if n.generator || !n.bus_heads.is_empty() {
            return false;
        }
    }
    for p in &doc.published {
        if p.curve.len() > 2 || (p.node >= 0 && (p.node as usize) >= doc.nodes.size()) {
            return false;
        }
    }
    // the series: From LYNX -> a -> b -> ... -> To LYNX, every node once, nothing else
    let mut order = Vec::new();
    let mut at = PATCH_FROM_HOST;
    let mut reached_host = false;
    for _ in 0..=doc.nodes.size() {
        let mut next = None;
        let mut count = 0;
        for w in &doc.wires {
            if w.kind == PatchWireKind::Audio && w.from == at && w.from_port == 0 && w.enabled {
                next = Some(w);
                count += 1;
            }
        }
        let Some(w) = next else { return false };
        if count != 1 || w.to_port != 0 || w.gain != 1.0 {
            return false;
        }
        if w.to == PATCH_TO_HOST {
            reached_host = true;
            break;
        }
        order.push(w.to);
        at = w.to;
    }
    if !reached_host || order.len() != doc.nodes.size() || doc.wires.len() != doc.nodes.size() + 1 {
        return false;
    }
    let published = doc.published.clone();
    let mut r = RackDoc::default();
    r.kind = RackKind::AudioEffect;
    r.show_devices = true;
    doc.rack.push(r);
    let mut chain = RackChain::default();
    chain.name = "Chain 1".to_owned();
    chain.nodes = order;
    chain.select = RackZone { lo: 0, hi: 127, fade_lo: 0, fade_hi: 127 };
    let (mixer, gate) = add_chain_nodes(doc, RackKind::AudioEffect);
    chain.mixer = mixer;
    chain.gate = gate;
    let mut now = Vec::with_capacity(published.len());
    for (k, p) in published.iter().enumerate() {
        if p.node < 0 {
            now.push(0.0);
            continue;
        }
        let node = &doc.nodes[p.node as usize];
        now.push(if node.effect.kind == EffectKind::Plugin {
            plugin_values[k]
        } else if p.param >= 0 && (p.param as usize) < MAX_EFFECT_PARAMS {
            node.effect.params[p.param as usize]
        } else {
            0.0
        });
    }
    let rk = &mut doc.rack[0];
    rk.chains.push(chain);
    for (k, p) in published.iter().enumerate() {
        if p.node < 0 {
            continue;
        }
        let mut m = RackMapping::default();
        m.node = p.node;
        m.param = p.param;
        if p.curve.len() == 2 {
            m.min = p.curve[0];
            m.max = p.curve[1];
        }
        let macro_ = &mut rk.macros[k];
        macro_.name = p.name.clone();
        macro_.mappings.push(m);
        if m.max != m.min {
            macro_.value = clamp((now[k] - m.min) / (m.max - m.min), 0.0, 1.0) * 127.0;
        }
    }
    compile(doc);
    true
}

/// The effect slots inside a one-chain Audio Effect Rack (empty otherwise).
pub fn ungroup(rack_slot: &EffectSlot) -> Vec<EffectSlot> {
    let mut out = Vec::new();
    if !is_rack_slot(rack_slot) {
        return out;
    }
    let Some(r) = rack_of(&rack_slot.patcher) else { return out };
    if r.kind != RackKind::AudioEffect || r.chains.len() != 1 {
        return out;
    }
    for &n in &r.chains[0].nodes {
        if n >= 0 && (n as usize) < rack_slot.patcher.nodes.size() {
            out.push(rack_slot.patcher.nodes[n as usize].effect.clone());
        }
    }
    out
}

/// Puts `fx` into insert `track`'s chain at `position`, keeping FL's slot rows as far as they go
/// (DetailChain.h `insertEffectAt`).
fn insert_effect_at(song: &mut Song, track: i32, fx: EffectSlot, position: i32) -> i32 {
    if track < 0 || (track as usize) >= song.mixer.size() {
        return -1;
    }
    let n = song.mixer[track as usize].effects.size() as i32;
    if n >= MAX_EFFECT_SLOTS as i32 {
        return -1;
    }
    let position = position.clamp(0, n);
    let rows = mixerops::effect_rows(&song.mixer[track as usize].effects);
    let row_at = |i: i32| {
        if i < 0 {
            -1
        } else if i >= n {
            MAX_EFFECT_SLOTS as i32
        } else {
            rows[i as usize]
        }
    };
    if row_at(position) - row_at(position - 1) < 2 {
        let mut want = rows.clone();
        let mut done = false;
        let mut next = row_at(position - 1) + 2;
        for i in position..n {
            want[i as usize] = rows[i as usize].max(next);
            next = want[i as usize] + 1;
        }
        if position < n && want[(n - 1) as usize] < MAX_EFFECT_SLOTS as i32 {
            for i in (position..n).rev() {
                mixerops::move_effect_to_row(song, track, i, want[i as usize]);
            }
            done = true;
        }
        if !done {
            want = rows.clone();
            let mut next = row_at(position) - 2;
            for i in (0..position).rev() {
                want[i as usize] = rows[i as usize].min(next);
                next = want[i as usize] - 1;
            }
            if position > 0 && want[0] >= 0 {
                for i in 0..position {
                    mixerops::move_effect_to_row(song, track, i, want[i as usize]);
                }
                done = true;
            }
        }
        if !done {
            for i in 0..n {
                mixerops::move_effect_to_row(song, track, i, i);
            }
            for i in (position..n).rev() {
                mixerops::move_effect_to_row(song, track, i, i + 1);
            }
        }
    }
    let after = mixerops::effect_rows(&song.mixer[track as usize].effects);
    let row = if position == 0 {
        if n == 0 {
            0
        } else {
            0.max(after[0] - 1)
        }
    } else {
        after[(position - 1) as usize] + 1
    };
    mixerops::insert_effect_at_row(song, track, fx, row)
}

/// Takes a one-chain Audio Effect Rack out of a mixer insert, putting its slots back with their
/// automation. Returns the slot, or -1 when the slot is not such a rack.
pub fn ungroup_slot(song: &mut Song, track: i32, slot: i32) -> i32 {
    if track < 0 || (track as usize) >= song.mixer.size() {
        return -1;
    }
    if slot < 0 || (slot as usize) >= song.mixer[track as usize].effects.size() {
        return -1;
    }
    let rack_slot = song.mixer[track as usize].effects[slot as usize].clone();
    let Some(r) = rack_of(&rack_slot.patcher) else { return -1 };
    if !is_rack_slot(&rack_slot) || r.kind != RackKind::AudioEffect || r.chains.len() != 1 {
        return -1;
    }
    let nodes = r.chains[0].nodes.clone();
    let mut out = ungroup(&rack_slot);
    let node_at: Vec<i32> = nodes
        .iter()
        .copied()
        .filter(|&n| n >= 0 && (n as usize) < rack_slot.patcher.nodes.size())
        .collect();
    let device_pos = |node: i32| node_at.iter().position(|&n| n == node).map(|i| i as i32).unwrap_or(-1);
    // the macros' values onto the native parameters they move; the one-mapping full-range macros' new targets
    let mut move_to = [-1i32; RACK_MACRO_COUNT];
    let mut move_param = [-1i32; RACK_MACRO_COUNT];
    for m in 0..RACK_MACRO_COUNT {
        let macro_ = &r.macros[m];
        let u = clamp(macro_.value / 127.0, 0.0, 1.0);
        for x in &macro_.mappings {
            if x.target != RackTarget::Param {
                continue;
            }
            let k = device_pos(x.node);
            if k < 0 || x.param < 0 {
                continue;
            }
            let dev = &mut out[k as usize];
            if dev.kind != EffectKind::Plugin && (x.param as usize) < MAX_EFFECT_PARAMS {
                dev.params[x.param as usize] = clamp(x.min + (x.max - x.min) * u, 0.0, 1.0);
            }
        }
        if macro_.mappings.len() == 1
            && macro_.mappings[0].target == RackTarget::Param
            && macro_.mappings[0].min == 0.0
            && macro_.mappings[0].max == 1.0
            && device_pos(macro_.mappings[0].node) >= 0
        {
            move_to[m] = slot + device_pos(macro_.mappings[0].node);
            move_param[m] = macro_.mappings[0].param;
        }
    }
    let added = out.len() as i32 - 1; // later slots move by this much
    song.for_each_target(|t| {
        if (t.kind != AutomationTargetKind::EffectParam && t.kind != AutomationTargetKind::EffectMix) || t.index != track {
            return;
        }
        if t.slot > slot {
            t.slot += added;
        } else if t.slot == slot {
            if t.kind == AutomationTargetKind::EffectParam
                && t.param >= 0
                && (t.param as usize) < RACK_MACRO_COUNT
                && move_to[t.param as usize] >= 0
            {
                let m = t.param as usize;
                t.slot = move_to[m];
                t.param = move_param[m];
            } else if t.kind != AutomationTargetKind::EffectMix || out.len() != 1 {
                // (one device keeps the slot's dry/wet)
                t.kind = AutomationTargetKind::None;
            }
        }
    });
    for a in song.automations.iter_mut() {
        if a.source.track == track && a.source.slot >= 0 {
            if a.source.slot > slot {
                a.source.slot += added;
            } else if a.source.slot == slot {
                a.source.track = -1;
                a.target.kind = AutomationTargetKind::None;
            }
        }
    }
    if out.len() == 1 {
        out[0].mix *= rack_slot.mix;
        out[0].enabled = rack_slot.enabled && out[0].enabled;
    } else if !rack_slot.enabled {
        for d in &mut out {
            d.enabled = false;
        }
    }
    let fx = song.mixer.edit()[track as usize].effects.edit();
    fx.remove(slot as usize);
    for (k, d) in out.into_iter().enumerate() {
        fx.insert(slot as usize + k, d);
    }
    song.remove_dead_midi_links();
    slot
}

// ---------------------------------------------------------------------------------------------------
// Group / Ungroup of an instrument (round 190hr)

/// Whether a channel's instrument can go into an Instrument Rack.
pub fn can_group_channel(song: &Song, channel: i32) -> bool {
    if !patcherize::can_patcherize_channel(song, channel) {
        return false;
    }
    let ch = &song.channels[channel as usize];
    !ch.freeze.on() && ch.instrument != InstrumentKind::Vfx
}

/// Turns a channel's instrument into a one-chain Instrument Rack. `plugin_value` gives a plugin
/// parameter's current value, or a negative number when unknown.
pub fn group_channel(song: &mut Song, channel: i32, plugin_value: impl Fn(i32, i32) -> f32) -> bool {
    if !can_group_channel(song, channel) {
        return false;
    }
    let mut scratch = song.clone(); // (a refusal leaves `song` untouched)
    if !patcherize::patcherize_channel(&mut scratch, channel) {
        return false;
    }
    {
        let doc = &mut scratch.channels[channel as usize].patcher;
        if doc.nodes.size() != 1 || !doc.nodes[0].generator || doc.published.len() > RACK_MACRO_COUNT || !doc.surface.is_empty() {
            return false;
        }
        // the published parameters (the plugin's automated / linked ones) become the macros
        let mut now = vec![0.0; doc.published.len()];
        for k in 0..doc.published.len() {
            let p = &doc.published[k];
            if p.node != 0 || p.curve.len() > 2 {
                return false;
            }
            now[k] = plugin_value(0, p.param);
            if !(now[k] >= 0.0) {
                return false;
            }
        }
        let published = doc.published.clone();
        let mut r = RackDoc::default();
        r.kind = RackKind::Instrument;
        r.show_devices = true;
        doc.rack.push(r);
        let mut chain = RackChain::default();
        chain.name = "Chain 1".to_owned();
        chain.nodes = vec![0];
        chain.select = RackZone { lo: 0, hi: 127, fade_lo: 0, fade_hi: 127 };
        let (mixer, gate) = add_chain_nodes(doc, RackKind::Instrument);
        chain.mixer = mixer;
        chain.gate = gate;
        let rk = &mut doc.rack[0];
        rk.chains.push(chain);
        for (k, p) in published.iter().enumerate() {
            let mut m = RackMapping::default();
            m.node = 0;
            m.param = p.param;
            if p.curve.len() == 2 {
                m.min = p.curve[0];
                m.max = p.curve[1];
            }
            let macro_ = &mut rk.macros[k];
            macro_.name = p.name.clone();
            macro_.mappings.push(m);
            if m.max != m.min {
                macro_.value = clamp((now[k] - m.min) / (m.max - m.min), 0.0, 1.0) * 127.0;
            }
        }
        compile(doc);
    }
    if !patcherize::patcherize_channel(song, channel) {
        return false;
    }
    let doc = std::mem::take(&mut scratch.channels[channel as usize].patcher);
    song.channels[channel as usize].patcher = doc;
    true
}

/// The chain's instrument node and its effects after it, for Ungroup.
fn ungroupable(ch: &ChannelDef) -> Option<(i32, Vec<i32>)> {
    let r = rack_of(&ch.patcher)?;
    if !is_rack_channel(ch) || r.kind != RackKind::Instrument || r.drum || r.chains.len() != 1 || ch.freeze.on() {
        return None;
    }
    let mut instrument = -1;
    let mut effects = Vec::new();
    for &n in &r.chains[0].nodes {
        if n < 0 || (n as usize) >= ch.patcher.nodes.size() {
            return None;
        }
        let node = &ch.patcher.nodes[n as usize];
        if node.generator {
            if instrument >= 0 || !effects.is_empty() || node.channel.instrument == InstrumentKind::Vfx {
                return None;
            }
            instrument = n;
        } else if instrument < 0 {
            return None;
        } else {
            effects.push(n);
        }
    }
    (instrument >= 0).then_some((instrument, effects))
}

/// Whether an Instrument Rack channel can go back to a plain instrument channel.
pub fn can_ungroup_channel(song: &Song, channel: i32) -> bool {
    if channel < 0 || (channel as usize) >= song.channels.size() {
        return false;
    }
    let ch = &song.channels[channel as usize];
    let Some((_, effects)) = ungroupable(ch) else { return false };
    if effects.is_empty() {
        return true;
    }
    let t = ch.mixer_track;
    t > 0 && (t as usize) < song.mixer.size() && song.mixer[t as usize].effects.size() + effects.len() <= MAX_EFFECT_SLOTS
}

/// Turns a one-chain Instrument Rack channel back into a plain instrument channel, its effects into
/// the insert and its macro automation onto the native parameters.
pub fn ungroup_channel(song: &mut Song, channel: i32) -> bool {
    if !can_ungroup_channel(song, channel) {
        return false;
    }
    let (instrument, effects) = ungroupable(&song.channels[channel as usize]).unwrap();
    let doc = song.channels[channel as usize].patcher.clone();
    let r = rack_of(&doc).unwrap();
    let mut out: Vec<EffectSlot> = effects.iter().map(|&n| doc.nodes[n as usize].effect.clone()).collect();
    // the macros' values onto the native effect parameters they move; macros with one full-range
    // mapping onto the instrument move their automation onto its parameter
    let mut move_param = [-1i32; RACK_MACRO_COUNT];
    for m in 0..RACK_MACRO_COUNT {
        let macro_ = &r.macros[m];
        let u = clamp(macro_.value / 127.0, 0.0, 1.0);
        for x in &macro_.mappings {
            if x.target != RackTarget::Param || x.param < 0 {
                continue;
            }
            let Some(pos) = effects.iter().position(|&n| n == x.node) else { continue };
            let dev = &mut out[pos];
            if dev.kind != EffectKind::Plugin && (x.param as usize) < MAX_EFFECT_PARAMS {
                dev.params[x.param as usize] = clamp(x.min + (x.max - x.min) * u, 0.0, 1.0);
            }
        }
        if macro_.mappings.len() == 1
            && macro_.mappings[0].target == RackTarget::Param
            && macro_.mappings[0].node == instrument
            && macro_.mappings[0].min == 0.0
            && macro_.mappings[0].max == 1.0
        {
            move_param[m] = macro_.mappings[0].param;
        }
    }
    // the instrument back on the channel: its own settings from the chain's copy, the channel's stay
    let inner = doc.nodes[instrument as usize].channel.clone();
    let mixer_track = {
        let ch = &mut song.channels[channel as usize];
        ch.instrument = inner.instrument;
        ch.sample_path = inner.sample_path;
        ch.zones = inner.zones;
        ch.max_polyphony = inner.max_polyphony;
        ch.plugin = inner.plugin;
        ch.model_params = inner.model_params;
        ch.sampler = inner.sampler;
        ch.synth = inner.synth;
        ch.patcher = inner.patcher;
        ch.layer = inner.layer;
        ch.controller_state = inner.controller_state;
        ch.plugin_state = inner.plugin_state;
        ch.fl_origin = inner.fl_origin;
        ch.fl_wrapper_flags = inner.fl_wrapper_flags;
        ch.smart_disable = inner.smart_disable;
        ch.mixer_track
    };
    song.for_each_target(|t| {
        if t.kind != AutomationTargetKind::ChannelParam || t.index != channel {
            return;
        }
        if t.param >= 0 && (t.param as usize) < RACK_MACRO_COUNT && move_param[t.param as usize] >= 0 {
            t.param = move_param[t.param as usize];
        } else {
            t.kind = AutomationTargetKind::None;
        }
    });
    for (k, mut fx) in out.into_iter().enumerate() {
        fx.instance.renew();
        fx.row = -1;
        insert_effect_at(song, mixer_track, fx, k as i32);
    }
    song.remove_dead_midi_links();
    true
}

// ---------------------------------------------------------------------------------------------------
// Drum Rack pads and returns (Rack.cpp:1618-1850)

/// An empty Drum Rack: an Instrument Rack shown as pads and devices only.
pub fn make_drum_rack() -> PatcherDoc {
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
    compile(&mut doc);
    doc
}

/// Whether a Patcher holds a Drum Rack.
pub fn is_drum_rack(doc: &PatcherDoc) -> bool {
    rack_of(doc).is_some_and(|r| r.drum)
}

/// Whether a channel holds a Drum Rack.
pub fn is_drum_rack_channel(channel: &ChannelDef) -> bool {
    is_rack_channel(channel) && is_drum_rack(&channel.patcher)
}

/// The pad grid row of a key (0 = top).
pub fn pad_row(key: i32) -> i32 {
    DRUM_PAD_ROWS - 1 - key.clamp(0, DRUM_PAD_COUNT - 1) / DRUM_PAD_COLUMNS
}

/// The first key of a pad grid row.
pub fn row_first_key(row: i32) -> i32 {
    (DRUM_PAD_ROWS - 1 - row.clamp(0, DRUM_PAD_ROWS - 1)) * DRUM_PAD_COLUMNS
}

/// The chain whose pad receives `key`, or -1.
pub fn pad_chain(rack: &RackDoc, key: i32) -> i32 {
    rack.chains.iter().position(|c| c.receive == key).map(|c| c as i32).unwrap_or(-1)
}

/// A pad's name (its first chain on `key`), or empty.
pub fn pad_name(rack: &RackDoc, key: i32) -> String {
    let c = pad_chain(rack, key);
    if c >= 0 {
        rack.chains[c as usize].name.clone()
    } else {
        String::new()
    }
}

/// The named pads by key (the first chain on a key names its pad).
pub fn pad_names(rack: &RackDoc) -> BTreeMap<i32, String> {
    let mut names = BTreeMap::new();
    if !rack.drum {
        return names;
    }
    for c in &rack.chains {
        if c.receive >= 0 && c.receive < DRUM_PAD_COUNT && !c.name.is_empty() {
            names.entry(c.receive).or_insert_with(|| c.name.clone());
        }
    }
    names
}

/// The keys with a pad, highest first (the note editor's rows).
pub fn filled_pad_keys(rack: &RackDoc) -> Vec<i32> {
    let mut keys = Vec::new();
    if !rack.drum {
        return keys;
    }
    for key in (0..DRUM_PAD_COUNT).rev() {
        if pad_chain(rack, key) >= 0 {
            keys.push(key);
        }
    }
    keys
}

/// A return chain's letter: a, b, c …
pub fn return_letter(k: i32) -> String {
    ((b'a' + k.clamp(0, 25) as u8) as char).to_string()
}

/// A return chain's shown name: its letter, then its own name when it has one.
pub fn return_label(rack: &RackDoc, k: i32) -> String {
    if k < 0 || (k as usize) >= rack.returns.len() {
        return String::new();
    }
    let name = &rack.returns[k as usize].name;
    if name.is_empty() {
        return_letter(k)
    } else {
        format!("{} {name}", return_letter(k))
    }
}

/// Adds a pad chain on `key`, holding `instrument` when given. Returns its chain index, or -1.
pub fn add_pad(doc: &mut PatcherDoc, key: i32, name: &str, instrument: Option<PatchNode>) -> i32 {
    if doc.rack.is_empty() || !doc.rack[0].drum {
        return -1;
    }
    let returns = doc.rack[0].returns.len();
    let mut c = RackChain::default();
    c.name = name.to_owned();
    c.receive = key.clamp(-1, DRUM_PAD_COUNT - 1);
    c.play = DRUM_PLAY_NOTE;
    c.sends = vec![RackSend::default(); returns];
    let (mixer, gate) = add_chain_nodes(doc, RackKind::Instrument);
    c.mixer = mixer;
    c.gate = gate;
    let index = {
        let r = &mut doc.rack[0];
        r.chains.push(c);
        r.selected_chain = r.chains.len() as i32 - 1;
        r.selected_chain
    };
    match instrument {
        Some(node) => {
            add_device(doc, index, node, -1);
        }
        None => compile(doc),
    }
    index
}

/// Copies pad `chain` of `from` onto `key` of the Drum Rack `to`. A `sample_path` replaces the pad's
/// instrument with a one-shot Sampler on that file, named after it. Returns the new chain, or -1.
pub fn copy_pad(from: &PatcherDoc, chain: i32, to: &mut PatcherDoc, key: i32, sample_path: &str) -> i32 {
    let Some(src) = rack_of(from) else { return -1 };
    if chain < 0 || (chain as usize) >= src.chains.len() || !is_drum_rack(to) {
        return -1;
    }
    let c = &src.chains[chain as usize];
    let mut name = c.name.clone();
    let mut instrument: Option<PatchNode> = None;
    let mut others = Vec::new();
    for &n in &c.nodes {
        if n >= 0 && (n as usize) < from.nodes.size() {
            let node = from.nodes[n as usize].clone();
            if instrument.is_none() && is_instrument_node(&node) {
                instrument = Some(node);
            } else {
                others.push(node);
            }
        }
    }
    if !sample_path.is_empty() {
        let slash = sample_path.rfind(|ch| ch == '/' || ch == '\\');
        let mut stem = sample_path[slash.map(|i| i + 1).unwrap_or(0)..].to_owned();
        if let Some(dot) = stem.rfind('.') {
            if dot > 0 {
                stem.truncate(dot);
            }
        }
        if instrument.as_ref().map_or(true, |n| n.channel.instrument != InstrumentKind::Sampler) {
            let mut n = PatchNode::default();
            n.generator = true;
            n.channel.instrument = InstrumentKind::Sampler;
            n.channel.sampler.release = 0.0; // (Live's pad Simpler: one-shot)
            instrument = Some(n);
        }
        let pad = instrument.as_mut().unwrap();
        pad.channel.sample_path = sample_path.to_owned();
        pad.channel.name = stem.clone();
        name = stem;
    }
    let k = add_pad(to, key, &name, instrument);
    if k < 0 {
        return -1;
    }
    for node in others {
        add_device(to, k, node, -1);
    }
    let dst = &mut to.rack[0].chains[k as usize];
    dst.volume = c.volume;
    dst.pan = c.pan;
    dst.active = c.active;
    dst.play = c.play;
    dst.choke = c.choke;
    compile(to);
    k
}

/// A Patcher channel holding one Sampler pad per slice, from C1 up. Gated slices choke each other.
pub fn slice_to_drum_rack(
    sample_path: &str,
    slices: &[f32],
    base_name: &str,
    preset: SliceTemplate,
    end: f32,
    rack_name: &str,
) -> ChannelDef {
    let mut channel = ChannelDef::default();
    channel.instrument = InstrumentKind::Patcher;
    channel.name = if rack_name.is_empty() { base_name.to_owned() } else { rack_name.to_owned() };
    channel.patcher = make_drum_rack();
    channel.patcher.rack[0].name = rack_name.to_owned();
    let mut starts = Vec::new();
    for &x in slices {
        if x >= 0.0 && x < end && starts.last().map_or(true, |&last| x > last) {
            starts.push(x);
        }
    }
    if starts.is_empty() {
        starts.push(0.0);
    }
    let count = starts.len().min(MAX_SLICE_PADS as usize);
    for i in 0..count {
        let mut n = PatchNode::default();
        n.generator = true;
        let s = &mut n.channel;
        s.instrument = InstrumentKind::Sampler;
        s.name = format!("{base_name} {}", i + 1);
        s.sample_path = sample_path.to_owned();
        s.sampler.region_start = starts[i].clamp(0.0, 1.0);
        let slice_end = if i + 1 < starts.len() { starts[i + 1] } else { end };
        s.sampler.region_end = slice_end.clamp(s.sampler.region_start, 1.0);
        // Live's Default slicing: Classic mode, 50 ms release, one voice, choke group 1; the one-shot
        // template plays each slice to its end
        s.sampler.release = if preset == SliceTemplate::Gated { 0.05 } else { 0.0 };
        s.sampler.cut = preset == SliceTemplate::Gated;
        let name = s.name.clone();
        let chain = add_pad(&mut channel.patcher, DRUM_FIRST_PAD + i as i32, &name, Some(n));
        if preset == SliceTemplate::Gated && chain >= 0 {
            channel.patcher.rack[0].chains[chain as usize].choke = 1;
        }
    }
    let r = &mut channel.patcher.rack[0];
    r.selected_chain = 0;
    r.pad_scroll = DRUM_DEFAULT_SCROLL;
    compile(&mut channel.patcher);
    channel
}

/// The starts that fall in the played part `[from, to)`: sorted, duplicates dropped, `from` first.
pub fn slices_in_region(starts: &[f32], from: f32, to: f32) -> Vec<f32> {
    let from = from.clamp(0.0, 1.0);
    let to = to.clamp(from, 1.0);
    let mut sorted: Vec<f32> = starts.iter().copied().filter(|&x| x > from && x < to).collect();
    sorted.sort_by(f32::total_cmp);
    let mut out = vec![from];
    for x in sorted {
        if x - out[out.len() - 1] > 1.0e-6 {
            out.push(x);
        }
    }
    out
}

/// A start every `seconds_per_slice` from `from` to `to` of a `file_seconds` file; one slice when either is unknown.
pub fn grid_slices(file_seconds: f64, from: f32, to: f32, seconds_per_slice: f64) -> Vec<f32> {
    let from = from.clamp(0.0, 1.0);
    let to = to.clamp(from, 1.0);
    let mut out = vec![from];
    if !(file_seconds > 0.0) || !(seconds_per_slice > 0.0) {
        return out;
    }
    let step = seconds_per_slice / file_seconds;
    let count = ((to as f64 - from as f64) / step - 1.0e-6).ceil() as i32;
    for i in 1..count {
        if out.len() >= DRUM_PAD_COUNT as usize {
            break;
        }
        out.push((from as f64 + step * i as f64) as f32);
    }
    out
}

/// The notes that replay the slices where they were: slice i on C1 + i, from its start to the next one's.
pub fn slice_notes(starts: &[f32], end: f32, tick_of: impl Fn(f32) -> f64, channel: i32) -> Vec<Note> {
    let mut notes = Vec::new();
    let count = starts.len().min(MAX_SLICE_PADS as usize);
    for i in 0..count {
        let a = tick_of(starts[i]);
        let b = tick_of(if i + 1 < starts.len() { starts[i + 1] } else { end });
        if b <= 0.0 || b <= a {
            continue;
        }
        let mut n = Note::default();
        n.start = a.max(0.0).round() as i64;
        n.length = (b.round() as i64 - n.start).max(1);
        n.key = DRUM_FIRST_PAD + i as i32;
        n.channel = channel;
        notes.push(n);
    }
    notes
}

/// Slice to New MIDI Track as LYNX lays it out: a new channel, pattern and clip under the audio clip.
pub fn add_slice_track(
    song: &mut Song,
    clip_index: i32,
    mut drum_rack: ChannelDef,
    notes: Vec<Note>,
    pattern_name: &str,
) -> i32 {
    if clip_index < 0 || clip_index as usize >= song.playlist.size() || notes.is_empty() {
        return -1;
    }
    let source = song.playlist[clip_index as usize].clone();
    if source.kind != ClipKind::Audio {
        return -1;
    }
    let channel = song.channels.size() as i32;
    drum_rack.mixer_track = song.claim_free_insert();
    song.channels.push(drum_rack);
    let mut pattern = Pattern { name: pattern_name.to_owned(), ..Pattern::default() };
    let mut notes = notes;
    for n in &mut notes {
        n.channel = channel;
    }
    pattern.notes = notes.into();
    pattern.sort_notes();
    song.patterns.push(pattern);
    let track = source.track + 1;
    insert_track(song, track);
    if track < song.playlist_tracks.len() as i32 {
        song.playlist_tracks[track as usize].name = pattern_name.to_owned();
    }
    let mut clip = Clip::default();
    clip.kind = ClipKind::Pattern;
    clip.pattern = song.patterns.len() as i32 - 1;
    clip.track = track;
    clip.start = source.start;
    clip.length = source.length;
    song.playlist.push(clip);
    channel
}

/// Live's "Create one slice per" choices, in the dialog's order.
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

/// How many choices `SlicePer` has (`rack::slicePerCount`).
pub const SLICE_PER_COUNT: i32 = 8;

/// The English name of a choice (the UI translates it).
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

/// The quarter notes one slice spans for a bar / note division; 0 for warp markers and transients.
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

/// Trades two pads' Receive notes (also onto an empty pad). Recompiles when one moved.
pub fn swap_pads(doc: &mut PatcherDoc, from_key: i32, to_key: i32) -> bool {
    if doc.rack.is_empty()
        || !doc.rack[0].drum
        || from_key == to_key
        || from_key < 0
        || to_key < 0
        || from_key >= DRUM_PAD_COUNT
        || to_key >= DRUM_PAD_COUNT
    {
        return false;
    }
    let mut any = false;
    for c in &mut doc.rack[0].chains {
        if c.receive == from_key {
            c.receive = to_key;
            any = true;
        } else if c.receive == to_key {
            c.receive = from_key;
            any = true;
        }
    }
    if any {
        compile(doc);
    }
    any
}

fn edit_chain(doc: &mut PatcherDoc, chain: i32, f: impl FnOnce(&mut RackChain)) {
    if doc.rack.is_empty() || chain < 0 || (chain as usize) >= doc.rack[0].chains.len() {
        return;
    }
    f(&mut doc.rack[0].chains[chain as usize]);
    compile(doc);
}

/// The pad's Receive note (-1 = all notes).
pub fn set_receive(doc: &mut PatcherDoc, chain: i32, key: i32) {
    edit_chain(doc, chain, |c| c.receive = key.clamp(-1, DRUM_PAD_COUNT - 1));
}

/// The pad's Play note.
pub fn set_play(doc: &mut PatcherDoc, chain: i32, key: i32) {
    edit_chain(doc, chain, |c| c.play = key.clamp(0, DRUM_PAD_COUNT - 1));
}

/// The pad's choke group (0 = none).
pub fn set_choke(doc: &mut PatcherDoc, chain: i32, group: i32) {
    edit_chain(doc, chain, |c| c.choke = group.clamp(0, DRUM_CHOKE_GROUPS));
}

/// Where the pad's audio goes: a return chain, or -1 for the rack's output.
pub fn set_audio_to(doc: &mut PatcherDoc, chain: i32, target: i32) {
    let returns = doc.rack.first().map_or(0, |r| r.returns.len());
    edit_chain(doc, chain, |c| {
        c.audio_to = if target >= 0 && (target as usize) < returns { target } else { -1 };
    });
}

/// A pad's send to a return chain.
pub fn set_send(doc: &mut PatcherDoc, chain: i32, return_chain: i32, level: f32, on: bool) {
    let returns = doc.rack.first().map_or(0, |r| r.returns.len());
    edit_chain(doc, chain, |c| {
        if return_chain < 0 || (return_chain as usize) >= returns {
            return;
        }
        c.sends.resize(returns, RackSend::default());
        c.sends[return_chain as usize] = RackSend { level: clamp(level, 0.0, 1.0), on };
    });
}

/// Adds a return chain and grows every pad's sends. Returns its index, or -1.
pub fn add_return(doc: &mut PatcherDoc, name: &str) -> i32 {
    if doc.rack.is_empty() || !doc.rack[0].drum {
        return -1;
    }
    let mut ret = RackChain::default();
    ret.name = name.to_owned();
    ret.receive = -1;
    let (mixer, gate) = add_chain_nodes(doc, RackKind::Instrument);
    ret.mixer = mixer;
    ret.gate = gate;
    let index = {
        let r = &mut doc.rack[0];
        r.returns.push(ret);
        let count = r.returns.len();
        for c in &mut r.chains {
            c.sends.resize(count, RackSend::default());
        }
        r.returns.len() as i32 - 1
    };
    compile(doc);
    index
}

/// Removes a return chain, its sends and its audio routings. Recompiles.
pub fn remove_return(doc: &mut PatcherDoc, k: i32) -> bool {
    if doc.rack.is_empty() || k < 0 || (k as usize) >= doc.rack[0].returns.len() {
        return false;
    }
    let mut nodes;
    {
        let r = &mut doc.rack[0];
        for c in &mut r.chains {
            if c.sends.len() > k as usize {
                c.sends.remove(k as usize);
            }
            c.audio_to = if c.audio_to == k {
                -1
            } else if c.audio_to > k {
                c.audio_to - 1
            } else {
                c.audio_to
            };
        }
        nodes = r.returns[k as usize].nodes.clone();
        if r.returns[k as usize].mixer >= 0 {
            nodes.push(r.returns[k as usize].mixer);
        }
        r.returns.remove(k as usize);
    }
    nodes.sort_unstable_by(|a, b| b.cmp(a));
    for n in nodes {
        erase_node(doc, n);
    }
    let r = &mut doc.rack[0];
    r.selected_chain = r.selected_chain.clamp(0, (chain_slots(r) - 1).max(0));
    compile(doc);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::mixer::{EffectKind, MixerTrack, PatchNode, RackVariation};
    use lynx_core::song::values::{PatchZone, RackZone};

    fn approx(a: f32, b: f32, tol: f32) -> bool {
        (a - b).abs() <= tol
    }

    fn rz(lo: i32, hi: i32, fade_lo: i32, fade_hi: i32) -> RackZone {
        RackZone { lo, hi, fade_lo, fade_hi }
    }

    // tests/Rack183cTests.inc: rack183c_note_fades_match_lives_renders
    #[test]
    fn rack183c_note_fades() {
        let mut z = PatchZone::default();
        z.velocity = rz(1, 127, 80, 127);
        for (v, want) in [(10, 1.25), (20, 5.0), (40, 20.0), (60, 45.0), (70, 61.25), (80, 80.0), (127, 127.0)] {
            assert!(approx(zone_velocity(&z, 60, v as f32 / 127.0, 0.0) * 127.0, want, 0.01), "v={v}");
        }
        assert!(approx(zone_velocity(&z, 60, 1.0 / 127.0, 0.0) * 127.0, 1.0, 0.01));
        z.velocity = rz(1, 127, 1, 40);
        assert!(approx(zone_velocity(&z, 60, 50.0 / 127.0, 0.0) * 127.0, 44.32, 0.02));
        assert!(approx(zone_velocity(&z, 60, 100.0 / 127.0, 0.0) * 127.0, 31.82, 0.02));
        assert!(approx(zone_velocity(&z, 60, 1.0, 0.0) * 127.0, 1.443, 0.01));

        let mut k = PatchZone::default();
        k.key = rz(48, 127, 60, 127);
        for (key, want) in [(48, 9.77), (52, 48.85), (56, 87.92), (58, 107.46), (60, 127.0), (72, 127.0)] {
            assert!(approx(zone_velocity(&k, key, 1.0, 0.0) * 127.0, want, 0.05), "key={key}");
        }
        assert_eq!(zone_velocity(&k, 47, 1.0, 0.0), 0.0);

        let mut s = PatchZone::default();
        s.select = rz(20, 127, 60, 127);
        s.selector = SELECTOR_OUTPUT;
        assert_eq!(zone_velocity(&s, 60, 1.0, 19.0), 0.0);
        assert_eq!(zone_velocity(&s, 60, 1.0, 40.0), 1.0);
        s.selector_scales_velocity = true;
        assert!(approx(zone_velocity(&s, 60, 1.0, 40.0), 21.0 / 41.0, 1e-3));
    }

    // tests/Rack183cTests.inc: rack183c_output_fade_pan_and_volume_match_lives_renders
    #[test]
    fn rack183c_output_fade_pan_and_volume() {
        let zone_in = rz(20, 127, 60, 127);
        for (x, want) in [(20.0, 0.0383), (25.0, 0.2279), (30.0, 0.4091), (40.0, 0.7205), (50.0, 0.9275), (55.0, 0.9817), (60.0, 1.0), (90.0, 1.0)] {
            assert!(approx(select_output_gain(&zone_in, x), want, 1e-3), "x={x}");
        }
        let out = rz(0, 100, 0, 40);
        assert!(approx(select_output_gain(&out, 55.0), 0.9263, 1e-3));
        assert!(approx(select_output_gain(&out, 70.0), 0.7162, 1e-3));
        assert!(approx(select_output_gain(&out, 100.0), 0.0257, 1e-3));
        assert_eq!(select_output_gain(&zone_in, 10.0), 0.0);
        let hard = rz(64, 127, 64, 127);
        assert_eq!(select_output_gain(&hard, 10.0), 1.0);
        assert!(!select_input_open(&hard, 10.0) && select_input_open(&hard, 64.0));

        assert_eq!(pan_gains(0.0), (1.0, 1.0));
        let (l, r) = pan_gains(-0.5);
        assert!(approx(l, 1.3066, 1e-3) && approx(r, 0.5412, 1e-3));
        let (l, r) = pan_gains(1.0);
        assert!(approx(l, 0.0, 1e-3) && approx(r, 1.4142, 1e-3));

        assert!(approx(volume_gain(0.85), 1.0, 1e-4));
        assert!(approx(20.0 * volume_gain(0.6).log10(), -10.0, 0.01));
        assert!(approx(20.0 * volume_gain(1.0).log10(), 6.0, 0.01));
        assert!(approx(20.0 * volume_gain(0.4).log10(), -18.0, 0.01));
        assert!(approx(20.0 * volume_gain(0.5).log10(), -14.0, 0.01));
        assert!(20.0 * volume_gain(0.39).log10() < -18.0);
        assert!((20.0 * volume_gain(0.22).log10() + 32.0).abs() < 1.0);
        assert_eq!(volume_gain(0.0), 0.0);
        for v in [0.1, 0.3, 0.4, 0.6, 0.85, 1.0] {
            assert!(approx(volume_value(volume_gain(v)), v, 1e-4), "v={v}");
        }
    }

    fn utility_node() -> PatchNode {
        PatchNode { effect: EffectSlot { kind: EffectKind::Utility, ..EffectSlot::default() }, ..PatchNode::default() }
    }

    fn synth_node() -> PatchNode {
        let mut n = PatchNode::default();
        n.generator = true;
        n.channel.instrument = InstrumentKind::Synth;
        n.channel.name = "Synth".into();
        n
    }

    // src/core/Rack.cpp makeDrumRack: an empty Drum Rack
    fn drum_doc() -> PatcherDoc {
        make_drum_rack()
    }

    // tests/Rack183cTests.inc: rack183c_audio_rack_sums_chains_with_volume_pan_solo_and_selector (document half:
    // the graph rendering itself needs patcher::Graph, which lives outside this crate)
    #[test]
    fn rack183c_audio_rack_compile() {
        let mut doc = make_rack(RackKind::AudioEffect);
        assert!(doc.is_rack());
        assert_eq!(doc.rack[0].chains.len(), 1);
        let (mixer0, gate0) = (doc.rack[0].chains[0].mixer, doc.rack[0].chains[0].gate);
        assert!(mixer0 >= 0 && gate0 >= 0);
        assert_eq!(add_chain(&mut doc, ""), 1);
        for c in &mut doc.rack[0].chains {
            c.select = rz(0, 127, 0, 127);
        }
        compile(&mut doc);

        // the Surface: 16 macros, selector, morph; published parameters mirror it
        assert_eq!(doc.surface.len(), SURFACE_OUTPUTS);
        assert_eq!(doc.surface[0].name, "Macro 1");
        assert_eq!(doc.surface[SELECTOR_OUTPUT as usize].name, "Chain Selector");
        assert_eq!(doc.surface[MORPH_OUTPUT as usize].name, "Morph");
        assert_eq!(doc.published.len(), SURFACE_OUTPUTS);
        assert!(doc.published.iter().all(|p| p.node == PATCH_SURFACE));

        let audio = |doc: &PatcherDoc, from: i32, to: i32| {
            doc.wires.iter().find(|w| w.kind == PatchWireKind::Audio && w.from == from && w.to == to).cloned()
        };
        // chain input: From -> gate -> mixer -> To LYNX, per chain
        assert!(audio(&doc, PATCH_FROM_HOST, gate0).is_some());
        assert!(audio(&doc, gate0, mixer0).is_some());
        let out0 = audio(&doc, mixer0, PATCH_TO_HOST).unwrap();
        assert!(out0.enabled);
        assert_eq!(doc.nodes[gate0 as usize].effect.params[MIXER_VOLUME], UNITY_VOLUME);
        assert_eq!(doc.nodes[gate0 as usize].effect.params[MIXER_PAN], 0.5);
        // chain mixer: unity volume/pan at defaults, select driven from the Surface by a 129-point curve
        let m0 = &doc.nodes[mixer0 as usize].effect;
        assert!(approx(m0.params[MIXER_VOLUME], UNITY_VOLUME, 1e-3) && approx(m0.params[MIXER_PAN], 0.5, 1e-6) && m0.params[MIXER_SELECT] == 1.0);
        let sel = doc.wires.iter().find(|w| w.kind == PatchWireKind::Control && w.to == mixer0).unwrap();
        assert_eq!(sel.from, PATCH_SURFACE);
        assert_eq!(sel.from_port, SELECTOR_OUTPUT);
        assert_eq!(sel.curve.len(), 129);
        assert!(approx(sel.curve[0], 1.0, 1e-3) && approx(sel.curve[128], 1.0, 1e-3)); // select zone is full-range

        // solo: only the soloed chain's output cable is enabled
        doc.rack[0].chains[1].solo = true;
        compile(&mut doc);
        assert!(!audio(&doc, mixer0, PATCH_TO_HOST).unwrap().enabled);
        let mixer1 = doc.rack[0].chains[1].mixer;
        assert!(audio(&doc, mixer1, PATCH_TO_HOST).unwrap().enabled);
        // activator off disables its output even when soloed off
        doc.rack[0].chains[1].solo = false;
        doc.rack[0].chains[0].active = false;
        compile(&mut doc);
        assert!(!audio(&doc, mixer0, PATCH_TO_HOST).unwrap().enabled);
    }

    // tests/Rack183cTests.inc: rack183c_instrument_rack_keeps_the_device_order_and_filters_notes (document half)
    #[test]
    fn rack183c_instrument_rack_compile() {
        let mut doc = make_rack(RackKind::Instrument);
        assert!(doc.rack[0].chains[0].gate < 0 && doc.rack[0].chains[0].mixer >= 0);
        doc.nodes.push(synth_node());
        let synth = doc.nodes.size() as i32 - 1;
        doc.nodes.push(utility_node());
        let util = doc.nodes.size() as i32 - 1;
        doc.rack[0].chains[0].nodes = vec![synth, util];
        compile(&mut doc);

        assert_eq!(doc.zones.len(), 1);
        let z = &doc.zones[0];
        assert_eq!(z.selector, SELECTOR_OUTPUT);
        assert!(!z.selector_scales_velocity); // an Instrument Rack's select fade is on its output
        let midi = doc.wires.iter().find(|w| w.kind == PatchWireKind::Midi && w.to == synth).unwrap();
        assert_eq!(midi.from, PATCH_FROM_HOST);
        assert_eq!(midi.zone, 0); // the zone rides the first generator's cable
        assert!(midi.enabled);
        let audio = |from: i32, to: i32| doc.wires.iter().any(|w| w.kind == PatchWireKind::Audio && w.from == from && w.to == to);
        assert!(audio(synth, util) && audio(util, doc.rack[0].chains[0].mixer));
        // places on the Map: x = 150, 280, 410 on the chain's row
        assert_eq!((doc.nodes[synth as usize].x, doc.nodes[synth as usize].y), (150.0, 60.0));
        assert_eq!((doc.nodes[util as usize].x, doc.nodes[util as usize].y), (280.0, 60.0));
    }

    // Macro-mapping decisions + their compile cables (Rack183cTests macros test, document half),
    // including the morph rerouting and a macro driving the selector.
    #[test]
    fn rack183c_macro_mappings_compile() {
        let mut doc = make_rack(RackKind::AudioEffect);
        doc.nodes.push(utility_node());
        let u = doc.nodes.size() as i32 - 1;
        doc.rack[0].chains[0].nodes = vec![u];
        let m = RackMapping { target: RackTarget::Param, node: u, param: 0, min: 0.5, max: 0.25, ..RackMapping::default() };
        doc.rack[0].macros[1].mappings.push(m.clone());
        assert_eq!(macro_of(&doc.rack[0], &m), Some((1, 0)));
        assert!(same_target(&m, &m));
        assert!(!same_target(&m, &RackMapping { param: 1, ..m.clone() }));
        assert_eq!(macro_name(&doc.rack[0], 1, "Gain"), "Gain");
        assert_eq!(macro_name(&doc.rack[0], 0, ""), "Macro 1");
        assert!(approx(mapped_value(&m, 63.5), 0.375, 1e-6));

        // a macro mapped onto the selector becomes its source (Surface output 2, range 0..0.5)
        doc.rack[0].macros[2].mappings.push(RackMapping { target: RackTarget::Selector, min: 0.0, max: 0.5, ..RackMapping::default() });
        // morph: variation A/B both hold macro 1, so its cable comes from the Morph knob
        let mut va = RackVariation::default();
        va.has[1] = true;
        va.values[1] = 0.0;
        let mut vb = RackVariation::default();
        vb.has[1] = true;
        vb.values[1] = 127.0;
        doc.rack[0].variations = vec![va, vb];
        doc.rack[0].morph_on = true;
        doc.rack[0].morph_a = 0;
        doc.rack[0].morph_b = 1;
        compile(&mut doc);

        let w = doc.wires.iter().find(|w| w.kind == PatchWireKind::Control && w.to == u).unwrap();
        assert_eq!(w.from_port, MORPH_OUTPUT);
        assert!(approx(w.curve[0], 0.5, 1e-6) && approx(w.curve[1], 0.25, 1e-6));
        // the selector cables now come from macro 2 (index 2)
        let sel = doc.wires.iter().find(|w| w.kind == PatchWireKind::Control && w.to == doc.rack[0].chains[0].mixer).unwrap();
        assert_eq!(sel.from_port, 2);
        assert_eq!(sel.curve.len(), 129);
        assert!(approx(zone_selector(&PatchZone { selector_min: 0.0, selector_max: 0.5, ..PatchZone::default() }, 1.0), 63.5, 1e-6));

        // morph off: the same mapping is a plain macro cable with the {min, max} curve
        doc.rack[0].morph_on = false;
        compile(&mut doc);
        let w = doc.wires.iter().find(|w| w.kind == PatchWireKind::Control && w.to == u).unwrap();
        assert_eq!(w.from_port, 1);
        assert!(approx(w.curve[0], 0.5, 1e-6) && approx(w.curve[1], 0.25, 1e-6));
    }

    // A plain Patcher is untouched by compile; chain bookkeeping helpers agree with the doc.
    #[test]
    fn plain_patcher_untouched_and_bookkeeping() {
        let mut doc = PatcherDoc::default();
        doc.nodes.push(utility_node());
        doc.wires.push(PatchWire { from: PATCH_FROM_HOST, to: 0, ..PatchWire::default() });
        let before = doc.clone();
        compile(&mut doc);
        assert_eq!(doc, before);

        let mut doc = make_rack(RackKind::Instrument);
        let mixer = doc.rack[0].chains[0].mixer;
        assert!(is_chain_node(&doc.rack[0], mixer));
        assert!(!is_chain_node(&doc.rack[0], 999));
        doc.nodes.push(synth_node());
        let synth = doc.nodes.size() as i32 - 1;
        doc.rack[0].chains[0].nodes = vec![synth];
        assert_eq!(devices(&doc.rack[0], 0), &[synth]);
        assert_eq!(chain_slots(&doc.rack[0]), 1);
        assert!(!is_return_slot(&doc.rack[0], 0));
        let slot = make_rack_slot(RackKind::AudioEffect);
        assert!(is_rack_slot(&slot));
        let mut ch = ChannelDef { instrument: InstrumentKind::Patcher, ..ChannelDef::default() };
        ch.patcher = make_rack(RackKind::MidiEffect);
        assert!(is_rack_channel(&ch));
        assert!(doc.rack[0].chains[0].gate < 0); // an Instrument Rack has no input gate
    }

    fn vfx_node() -> PatchNode {
        let mut n = PatchNode::default();
        n.generator = true;
        n.channel.instrument = InstrumentKind::Vfx;
        n.channel.name = "Mapper".into();
        n
    }

    // tests/Rack183cTests.inc: rack183c_macros_map_one_owner_per_target_and_drive_the_graph (the
    // device-removal half: its mappings go and the later node indices move down)
    #[test]
    fn rack183c_remove_device_moves_mappings_and_indices() {
        let mut doc = make_rack(RackKind::AudioEffect);
        let u = add_device(&mut doc, 0, utility_node(), -1);
        assert!(u >= 0 && devices(&doc.rack[0], 0) == [u]);
        let m = RackMapping { target: RackTarget::Param, node: u, param: 0, min: 0.5, max: 0.25, ..RackMapping::default() };
        doc.rack[0].macros[1].mappings.push(m.clone());
        let u2 = add_device(&mut doc, 0, utility_node(), -1);
        doc.rack[0].macros[3].mappings.push(RackMapping { node: u2, ..m });
        assert!(remove_device(&mut doc, 0, 0));
        assert!(doc.rack[0].macros[1].mappings.is_empty());
        assert_eq!(doc.rack[0].macros[3].mappings.len(), 1);
        assert_eq!(doc.rack[0].macros[3].mappings[0].node, u2 - 1);
        assert_eq!(devices(&doc.rack[0], 0), [u2 - 1]);
    }

    // tests/Rack183cTests.inc: rack183c_chains_group_ungroup_and_plain_patchers_untouched (the
    // duplicate / move / remove half)
    #[test]
    fn rack183c_chain_editing_duplicates_moves_and_removes() {
        let mut doc = make_rack(RackKind::AudioEffect);
        let a = add_device(&mut doc, 0, utility_node(), -1);
        doc.rack[0].macros[0].mappings.push(RackMapping { target: RackTarget::Param, node: a, param: 1, ..RackMapping::default() });
        doc.rack[0].macros[1].mappings.push(RackMapping { target: RackTarget::ChainVolume, chain: 0, ..RackMapping::default() });
        // duplicate: the copy's devices are new nodes, and the mappings follow onto them
        assert_eq!(duplicate_chain(&mut doc, 0), 1);
        assert_eq!(doc.rack[0].chains.len(), 2);
        assert_eq!(doc.rack[0].chains[1].nodes.len(), 1);
        assert_ne!(doc.rack[0].chains[1].nodes[0], a);
        assert_eq!(doc.rack[0].macros[0].mappings.len(), 2);
        // move: chain mappings follow
        assert!(move_chain(&mut doc, 0, 1));
        assert_eq!(doc.rack[0].macros[1].mappings[0].chain, 1);
        // remove: its nodes, mixer and gate go; the rest stay consistent
        let nodes_before = doc.nodes.size();
        assert!(remove_chain(&mut doc, 1));
        assert_eq!(doc.nodes.size(), nodes_before - 3);
        assert_eq!(doc.rack[0].chains.len(), 1);
        assert!(doc.rack[0].macros[1].mappings.is_empty());
        for &n in &doc.rack[0].chains[0].nodes {
            assert!(n >= 0 && (n as usize) < doc.nodes.size());
            assert_eq!(doc.nodes[n as usize].effect.kind, EffectKind::Utility);
        }
    }

    // tests/Rack183cTests.inc: rack183c_instrument_rack_keeps_the_device_order_and_filters_notes
    // (the device-order half)
    #[test]
    fn rack183c_instrument_rack_device_order() {
        let mut doc = make_rack(RackKind::Instrument);
        assert!(doc.rack[0].chains[0].gate < 0 && doc.rack[0].chains[0].mixer >= 0);
        let fx = add_device(&mut doc, 0, utility_node(), -1);
        let synth = add_device(&mut doc, 0, synth_node(), -1);
        let midi = add_device(&mut doc, 0, vfx_node(), -1);
        // MIDI effects first, then the instrument, then audio effects, whatever the drop place
        assert_eq!(devices(&doc.rack[0], 0), [midi, synth, fx]);
        assert_eq!(add_device(&mut doc, 0, synth_node(), -1), -1); // (one instrument per chain)
        let mut audio = make_rack(RackKind::AudioEffect);
        assert_eq!(add_device(&mut audio, 0, synth_node(), -1), -1);
        let mut midi_rack = make_rack(RackKind::MidiEffect);
        assert_eq!(add_device(&mut midi_rack, 0, utility_node(), -1), -1);
        assert!(add_device(&mut midi_rack, 0, vfx_node(), -1) >= 0);
        assert!(midi_rack.rack[0].chains[0].mixer < 0);
    }

    // tests/Rack183cTests.inc: rack183c_audio_rack_sums_chains_with_volume_pan_solo_and_selector
    // (the chain settings the document shows)
    #[test]
    fn rack183c_chain_settings_and_selector() {
        let mut doc = make_rack(RackKind::AudioEffect);
        add_chain(&mut doc, "");
        set_solo(&mut doc, 1, true);
        set_chain_volume(&mut doc, 1, 0.5);
        let mixer0 = doc.rack[0].chains[0].mixer;
        let mixer1 = doc.rack[0].chains[1].mixer;
        let out = |doc: &PatcherDoc, from: i32| {
            doc.wires.iter().find(|w| w.kind == PatchWireKind::Audio && w.from == from && w.to == PATCH_TO_HOST).unwrap().enabled
        };
        assert!(!out(&doc, mixer0) && out(&doc, mixer1));
        set_solo(&mut doc, 1, false);
        set_active(&mut doc, 0, false);
        set_chain_volume(&mut doc, 1, 1.0);
        set_chain_pan(&mut doc, 1, -0.5);
        assert_eq!(doc.rack[0].chains[1].pan, -0.5);
        assert!(!out(&doc, mixer0));
        set_selector(&mut doc, 40.0);
        assert_eq!(doc.rack[0].selector, 40.0);
        assert!((doc.surface[SELECTOR_OUTPUT as usize].value - 40.0 / 127.0).abs() < 1e-6);
    }

    // tests/Rack183cTests.inc: rack183c_macros_map_one_owner_per_target_and_drive_the_graph (document half)
    #[test]
    fn rack183c_macro_mapping_ownership_and_set_macro() {
        let mut doc = make_rack(RackKind::AudioEffect);
        let u = add_device(&mut doc, 0, utility_node(), -1);
        let mut m = RackMapping::default();
        m.node = u;
        m.param = 0;
        m.min = 0.5;
        m.max = 0.25;
        assert!(map(&mut doc, 0, &m));
        assert_eq!(macro_of(&doc.rack[0], &m), Some((0, 0)));
        // the same target onto macro 2: macro 1 loses it
        assert!(map(&mut doc, 1, &m));
        assert_eq!(macro_of(&doc.rack[0], &m), Some((1, 0)));
        assert!(doc.rack[0].macros[0].mappings.is_empty());
        // a chain's own mixer is not a device to map
        let bad = RackMapping { node: doc.rack[0].chains[0].mixer, ..RackMapping::default() };
        assert!(!map(&mut doc, 0, &bad));
        // the macro at 127: the utility's gain at -12 dB, in the document
        set_macro(&mut doc, 1, 127.0);
        assert!(approx(doc.nodes[u as usize].effect.params[0], 0.25, 1e-6));
        assert!(approx(mapped_value(&m, 63.5), 0.375, 1e-6));
        // a macro on a chain's volume
        let v = RackMapping { target: RackTarget::ChainVolume, chain: 0, min: 0.0, max: UNITY_VOLUME, ..RackMapping::default() };
        assert!(map(&mut doc, 2, &v));
        set_macro(&mut doc, 2, 127.0);
        assert!(approx(doc.rack[0].chains[0].volume, 1.0, 1e-4));
        // invert / unmap
        assert!(invert_range(&mut doc, 1, 0));
        assert_eq!(doc.rack[0].macros[1].mappings[0].min, 0.25);
        assert!(unmap(&mut doc, 1, 0));
        assert!(doc.rack[0].macros[1].mappings.is_empty());
    }

    // tests/Rack183cTests.inc: rack183c_variations_randomize_and_the_morph (document half)
    #[test]
    fn rack183c_variations_randomize_and_morph() {
        let mut doc = make_rack(RackKind::AudioEffect);
        let u = add_device(&mut doc, 0, utility_node(), -1);
        for k in 0..3 {
            let m = RackMapping { node: u, param: k, ..RackMapping::default() };
            assert!(map(&mut doc, k, &m));
        }
        set_macro(&mut doc, 0, 10.0);
        set_macro(&mut doc, 1, 20.0);
        set_macro(&mut doc, 2, 30.0);
        set_macro(&mut doc, 5, 77.0); // (unmapped: variations hold no value for it)
        assert_eq!(store_variation(&mut doc), 0);
        assert_eq!(doc.rack[0].variations[0].name, "Variation 1");
        {
            let v0 = &doc.rack[0].variations[0];
            assert!(v0.has[0] && v0.has[2] && !v0.has[5] && v0.values[1] == 20.0);
        }
        set_macro(&mut doc, 0, 110.0);
        set_macro(&mut doc, 1, 120.0);
        set_macro(&mut doc, 2, 127.0);
        assert_eq!(store_variation(&mut doc), 1);
        assert_eq!(doc.rack[0].variations[1].name, "Variation 2");
        // launch: excluded macros and those without a value stay
        doc.rack[0].macros[2].exclude_from_variations = true;
        set_macro(&mut doc, 5, 3.0);
        assert!(launch_variation(&mut doc, 0));
        assert_eq!(doc.rack[0].macros[0].value, 10.0);
        assert_eq!(doc.rack[0].macros[1].value, 20.0);
        assert_eq!(doc.rack[0].macros[2].value, 127.0);
        assert_eq!(doc.rack[0].macros[5].value, 3.0);
        assert!(approx(doc.nodes[u as usize].effect.params[0], 10.0 / 127.0, 1e-6));
        // rename, duplicate, delete, overwrite
        assert!(rename_variation(&mut doc, 0, "Verse") && doc.rack[0].variations[0].name == "Verse");
        assert_eq!(duplicate_variation(&mut doc, 0), 1);
        assert_eq!(doc.rack[0].variations.len(), 3);
        assert_eq!(doc.rack[0].variations[1].name, "Verse");
        assert!(delete_variation(&mut doc, 1));
        assert_eq!(doc.rack[0].variations.len(), 2);
        set_macro(&mut doc, 0, 64.0);
        assert!(overwrite_variation(&mut doc, 0));
        assert_eq!(doc.rack[0].variations[0].values[0], 64.0);
        // Randomize: mapped and not excluded only
        doc.rack[0].macros[1].exclude_from_random = true;
        let (before1, before5) = (doc.rack[0].macros[1].value, doc.rack[0].macros[5].value);
        let mut seed = 0x183c_u32;
        assert_eq!(randomize(&mut doc, &mut seed), 2);
        assert_eq!(doc.rack[0].macros[1].value, before1);
        assert_eq!(doc.rack[0].macros[5].value, before5);
        // the morph: halfway between A and B for the macros both hold and not excluded
        doc.rack[0].morph_on = true;
        doc.rack[0].morph_a = 0;
        doc.rack[0].morph_b = 1;
        compile(&mut doc);
        let mv = morph_values(&doc.rack[0], 0.5);
        assert!(approx(mv[0], (64.0 + 110.0) / 2.0, 1e-5));
        assert!(approx(mv[1], (20.0 + 120.0) / 2.0, 1e-5));
        assert_eq!(mv[2], doc.rack[0].macros[2].value);
        set_morph(&mut doc, 0.5);
        assert!(approx(doc.rack[0].macros[0].value, 87.0, 1e-5));
        // shown macros: Live's 1, 2, 4 … 16
        assert_eq!((more_macros(1), more_macros(2), more_macros(8), more_macros(16)), (2, 4, 10, 16));
        assert_eq!((fewer_macros(16), fewer_macros(2), fewer_macros(1)), (14, 1, 1));
    }

    // tests/Rack183cTests.inc: rack183c_chains_group_ungroup_and_plain_patchers_untouched (group half)
    #[test]
    fn rack183c_group_and_ungroup() {
        let slots = vec![
            EffectSlot { kind: EffectKind::Utility, ..EffectSlot::default() },
            EffectSlot { kind: EffectKind::Limiter, row: 4, ..EffectSlot::default() },
        ];
        let grouped = group(&slots);
        assert!(is_rack_slot(&grouped));
        let r = rack_of(&grouped.patcher).unwrap();
        assert_eq!(r.kind, RackKind::AudioEffect);
        assert_eq!(r.chains.len(), 1);
        assert_eq!(r.chains[0].nodes.len(), 2);
        let back = ungroup(&grouped);
        assert_eq!(back.len(), 2);
        assert_eq!(back[0].kind, EffectKind::Utility);
        assert_eq!(back[1].kind, EffectKind::Limiter);
        assert_eq!(back[1].row, -1); // (grouped slaves take a fresh row)
        assert!(ungroup(&EffectSlot::default()).is_empty());
    }

    // tests/Rack183cTests.inc: rack183c_group_into_a_rack_keeps_the_sound_and_the_automation
    // (the document half: fromPatcher, ungroupSlot)
    #[test]
    fn rack183c_from_patcher_and_ungroup_slot_keep_automation() {
        use lynx_core::song::automation::{Automation, AutomationTarget};

        let mut song = Song::make_default();
        song.mixer.edit()[1].effects.assign(vec![
            EffectSlot { kind: EffectKind::Utility, ..EffectSlot::default() },
            EffectSlot { kind: EffectKind::Utility, params: { let mut p = [0.0; MAX_EFFECT_PARAMS]; p[0] = 0.25; p }, ..EffectSlot::default() },
        ]);
        song.automations.push(Automation {
            target: AutomationTarget { kind: AutomationTargetKind::EffectParam, index: 1, slot: 1, param: 0 },
            ..Automation::default()
        });
        assert_eq!(patcherize::patcherize_slots(&mut song, 1, 0, true), 0);
        assert_eq!(song.mixer[1].effects.size(), 1);
        let target = song.automations[0].target;
        {
            let doc = &mut song.mixer.edit()[1].effects.edit()[0].patcher;
            assert!(from_patcher(doc, |_, _| -1.0));
            let r = rack_of(doc).unwrap();
            assert_eq!(r.chains.len(), 1);
            assert_eq!(r.chains[0].nodes, vec![0, 1]);
            // the automation now drives macro 0, mapped on the same parameter over its full range
            assert_eq!(target.slot, 0);
            assert!(target.param >= 0 && (target.param as usize) < RACK_MACRO_COUNT);
            let m = &doc.rack[0].macros[target.param as usize];
            assert_eq!(m.mappings.len(), 1);
            assert_eq!((m.mappings[0].node, m.mappings[0].param), (1, 0));
            assert!(approx(m.value, 0.25 * 127.0, 1e-3));
        }
        assert!(is_rack_slot(&song.mixer[1].effects[0]));

        // what can't go into a rack: a branch
        let mut branch = PatcherDoc::default();
        branch.nodes.push(utility_node());
        branch.nodes.push(utility_node());
        branch.wires.push(PatchWire { to: 0, ..PatchWire::default() });
        branch.wires.push(PatchWire { to: 1, ..PatchWire::default() });
        branch.wires.push(PatchWire { from: 0, ..PatchWire::default() });
        branch.wires.push(PatchWire { from: 1, ..PatchWire::default() });
        assert!(!from_patcher(&mut branch, |_, _| -1.0) && !branch.is_rack());

        // a plugin parameter needs its current value (else its macro would move it)
        let mut plugin = PatcherDoc::default();
        plugin.nodes.push(PatchNode { effect: EffectSlot { kind: EffectKind::Plugin, ..EffectSlot::default() }, ..PatchNode::default() });
        plugin.wires.push(PatchWire { to: 0, ..PatchWire::default() });
        plugin.wires.push(PatchWire { from: 0, ..PatchWire::default() });
        plugin.published.push(PatchParam { node: 0, param: 3, ..PatchParam::default() });
        assert!(!from_patcher(&mut plugin, |_, _| -1.0));
        assert!(from_patcher(&mut plugin, |node, param| if node == 0 && param == 3 { 0.4 } else { -1.0 }));
        assert!(approx(plugin.rack[0].macros[0].value, 0.4 * 127.0, 1e-3));

        // Ungroup gives the slots back: same parameters, the automation on the parameter again,
        // a slot after it shifted
        song.mixer.edit()[1].effects.push(EffectSlot { kind: EffectKind::Limiter, ..EffectSlot::default() });
        song.automations.push(Automation {
            target: AutomationTarget { kind: AutomationTargetKind::EffectParam, index: 1, slot: 1, param: 2 },
            ..Automation::default()
        });
        assert_eq!(ungroup_slot(&mut song, 1, 0), 0);
        let fx = &song.mixer[1].effects;
        assert_eq!(fx.size(), 3);
        assert_eq!(fx[0].kind, EffectKind::Utility);
        assert_eq!(fx[1].kind, EffectKind::Utility);
        assert_eq!(fx[2].kind, EffectKind::Limiter);
        assert!(approx(fx[1].params[0], 0.25, 1e-3));
        assert_eq!(song.automations[0].target, AutomationTarget { kind: AutomationTargetKind::EffectParam, index: 1, slot: 1, param: 0 });
        assert_eq!(song.automations[1].target, AutomationTarget { kind: AutomationTargetKind::EffectParam, index: 1, slot: 2, param: 2 });
        // not a one-chain Audio Effect Rack: untouched
        let before = song.mixer[1].effects.size();
        assert_eq!(ungroup_slot(&mut song, 1, 0), -1);
        assert_eq!(song.mixer[1].effects.size(), before);
        let mut two = make_rack_slot(RackKind::AudioEffect);
        add_chain(&mut two.patcher, "");
        song.mixer.edit()[1].effects.push(two);
        assert_eq!(ungroup_slot(&mut song, 1, before as i32), -1);
    }

    // tests/LiveRack190hrTests.inc: rack190hr_group_an_instrument_into_an_instrument_rack_and_back
    // (the document half: the rendering needs the graph, which lives outside this crate)
    #[test]
    fn rack190hr_group_and_ungroup_a_channel() {
        let mut song = Song::make_default();
        let channel: i32 = 4; // Synth on insert 5
        let before = song.channels[channel as usize].clone();
        assert!(can_group_channel(&song, channel));
        assert!(group_channel(&mut song, channel, |_, _| -1.0));
        let r = rack_of(&song.channels[channel as usize].patcher).unwrap();
        assert_eq!(r.kind, RackKind::Instrument);
        assert_eq!(r.chains.len(), 1);
        assert!(r.show_devices);
        assert_eq!(song.channels[channel as usize].name, "Synth");
        assert!(approx(song.channels[channel as usize].volume, before.volume, 0.0));
        assert!(approx(song.channels[channel as usize].pan, before.pan, 0.0));
        assert_eq!(song.channels[channel as usize].mixer_track, 5);
        let devices = r.chains[0].nodes.clone();
        assert_eq!(devices.len(), 1);
        let inner = &song.channels[channel as usize].patcher.nodes[devices[0] as usize];
        assert!(inner.generator);
        assert_eq!(inner.channel.instrument, InstrumentKind::Synth);
        assert_eq!(inner.channel.pan, 0.0);
        assert!(!can_group_channel(&song, channel)); // (a rack already)
        assert!(can_ungroup_channel(&song, channel));
        assert!(ungroup_channel(&mut song, channel));
        assert_eq!(song.channels[channel as usize].instrument, InstrumentKind::Synth);
        assert!(!is_rack_channel(&song.channels[channel as usize]));
        assert_eq!(song.channels[channel as usize].synth, before.synth);
        assert!(approx(song.channels[channel as usize].volume, before.volume, 0.0));
        assert_eq!(song.channels[channel as usize].mixer_track, 5);

        // an effect after the instrument goes to the front of the insert on Ungroup
        assert!(group_channel(&mut song, channel, |_, _| -1.0));
        let utility = PatchNode { effect: EffectSlot { kind: EffectKind::Utility, ..EffectSlot::default() }, ..PatchNode::default() };
        assert!(add_device(&mut song.channels[channel as usize].patcher, 0, utility, -1) >= 0);
        assert!(ungroup_channel(&mut song, channel));
        assert_eq!(song.mixer[5].effects.size(), 1);
        assert_eq!(song.mixer[5].effects[0].kind, EffectKind::Utility);

        // refused: Master as the insert with effects to place, two chains, a Drum Rack, an audio clip
        let mut to_master = song.clone();
        assert!(group_channel(&mut to_master, channel, |_, _| -1.0));
        to_master.channels.edit()[channel as usize].mixer_track = 0;
        let utility = PatchNode { effect: EffectSlot { kind: EffectKind::Utility, ..EffectSlot::default() }, ..PatchNode::default() };
        assert!(add_device(&mut to_master.channels[channel as usize].patcher, 0, utility, -1) >= 0);
        assert!(!can_ungroup_channel(&to_master, channel));
        let mut two = song.clone();
        assert!(group_channel(&mut two, channel, |_, _| -1.0));
        add_chain(&mut two.channels[channel as usize].patcher, "");
        assert!(!can_ungroup_channel(&two, channel));
        let mut drums = song.clone();
        drums.channels.edit()[channel as usize].instrument = InstrumentKind::Patcher;
        drums.channels.edit()[channel as usize].patcher = make_rack(RackKind::Instrument);
        drums.channels.edit()[channel as usize].patcher.rack[0].drum = true;
        assert!(!can_ungroup_channel(&drums, channel) && !can_group_channel(&drums, channel));
        let mut clip = song.clone();
        clip.channels.edit()[channel as usize].instrument = InstrumentKind::AudioClip;
        assert!(!can_group_channel(&clip, channel));

        // a plugin channel is grouped at its parameter's value, else refused
        let mut plugin = song.clone();
        plugin.channels.edit()[channel as usize].instrument = InstrumentKind::Plugin;
        plugin.channels.edit()[channel as usize].plugin.name = "Keys".into();
        plugin.automations.push(lynx_core::song::automation::Automation {
            target: lynx_core::song::automation::AutomationTarget { kind: AutomationTargetKind::ChannelParam, index: channel, slot: 0, param: 7 },
            ..Default::default()
        });
        let mut refused = plugin.clone();
        assert!(!group_channel(&mut refused, channel, |_, _| -1.0));
        assert_eq!(refused.channels[channel as usize].instrument, InstrumentKind::Plugin);
        assert!(group_channel(&mut plugin, channel, |node, param| if node == 0 && param == 7 { 0.25 } else { -1.0 }));
        let r = rack_of(&plugin.channels[channel as usize].patcher).unwrap();
        assert_eq!(r.macros[0].mappings.len(), 1);
        assert_eq!(r.macros[0].mappings[0].param, 7);
        assert!(approx(r.macros[0].value, 31.75, 1e-3));
        assert_eq!(plugin.automations[0].target.param, 0); // (macro 1)
        assert!(ungroup_channel(&mut plugin, channel));
        assert_eq!(plugin.channels[channel as usize].instrument, InstrumentKind::Plugin);
        assert_eq!(plugin.channels[channel as usize].plugin.name, "Keys");
        assert_eq!(plugin.automations[0].target.param, 7);
    }

    // tests/DrumRack190ecTests.inc: drumrack190ec_a_new_drum_rack_is_an_instrument_rack_with_pads
    #[test]
    fn drumrack190ec_pads_and_swapping() {
        let mut doc = drum_doc();
        let kick = add_pad(&mut doc, 36, "Kick", Some(synth_node()));
        assert_eq!(kick, 0);
        assert_eq!(pad_chain(&doc.rack[0], 36), 0);
        assert_eq!(pad_chain(&doc.rack[0], 37), -1);
        assert_eq!(pad_name(&doc.rack[0], 36), "Kick");
        assert_eq!(pad_names(&doc.rack[0]).get(&36).map(String::as_str), Some("Kick"));
        // its chain: the synth then a mixer; Receive C1, Play C3, no choke, to the rack's output
        let c = &doc.rack[0].chains[0];
        assert_eq!((c.receive, c.play, c.choke, c.audio_to), (36, 60, 0, -1));
        assert_eq!(c.nodes.len(), 1);
        assert!(c.mixer >= 0);
        // the compiled zone: key 36 only, playing 60, the chain's instrument as its choke node
        assert_eq!(doc.zones.len(), 1);
        assert_eq!(doc.zones[0].key, rz(36, 36, 36, 36));
        assert_eq!(doc.zones[0].play_key, 60);
        assert_eq!(doc.zones[0].choke_node, c.nodes[0]);
        assert_eq!(doc.rack[0].chains[0].key, rz(36, 36, 36, 36));
        // swapping pads trades the Receive notes (also onto an empty pad)
        add_pad(&mut doc, 38, "Snare", Some(synth_node()));
        assert!(swap_pads(&mut doc, 36, 38));
        assert_eq!(doc.rack[0].chains[0].receive, 38);
        assert_eq!(doc.rack[0].chains[1].receive, 36);
        assert!(swap_pads(&mut doc, 38, 40));
        assert_eq!(doc.rack[0].chains[0].receive, 40);
        assert!(!swap_pads(&mut doc, 50, 51));
        // an Instrument Rack is no Drum Rack: addPad refuses
        let mut ir = make_rack(RackKind::Instrument);
        assert_eq!(add_pad(&mut ir, 36, "x", None), -1);
    }

    // tests/DrumRack190elTests.inc: drumrack190el_return_chains_show_their_letter_and_filled_pads_list
    #[test]
    fn drumrack190el_return_labels_and_filled_pads() {
        let mut doc = drum_doc();
        add_pad(&mut doc, 36, "Bass Drum", None);
        add_pad(&mut doc, 42, "Closed Hi Hat", None);
        add_pad(&mut doc, 38, "Snare Drum", None);
        assert_eq!(add_return(&mut doc, "Mix Bus"), 0);
        assert_eq!(add_return(&mut doc, "Reverb"), 1);
        assert_eq!(add_return(&mut doc, ""), 2);
        let r = &doc.rack[0];
        assert_eq!(r.returns[0].name, "Mix Bus");
        assert_eq!(return_label(r, 0), "a Mix Bus");
        assert_eq!(return_label(r, 1), "b Reverb");
        assert_eq!(return_label(r, 2), "c");
        assert_eq!(return_letter(1), "b");
        assert_eq!(return_label(r, 3), "");
        // the note editor's rows: the filled pads, highest first
        assert_eq!(filled_pad_keys(r), vec![42, 38, 36]);
        assert!(filled_pad_keys(&make_rack(RackKind::Instrument).rack[0]).is_empty());
    }

    // tests/DrumRack190ecTests.inc: drumrack190ec_chain_order_returns_sends_and_audio_to
    // (the document half) and drumrack190ec_choke_groups_cut_the_other_pads
    #[test]
    fn drumrack190ec_sends_audio_to_and_choke() {
        let mut doc = drum_doc();
        let pad = add_pad(&mut doc, 36, "Kick", Some(synth_node()));
        assert_eq!(add_return(&mut doc, "Verb"), 0);
        assert_eq!(doc.rack[0].chains[0].sends.len(), 1);
        set_send(&mut doc, pad, 0, 0.5, true);
        assert_eq!(doc.rack[0].chains[0].sends[0], RackSend { level: 0.5, on: true });
        set_send(&mut doc, pad, 0, 0.5, false);
        assert!(!doc.rack[0].chains[0].sends[0].on);
        set_audio_to(&mut doc, pad, 0);
        assert_eq!(doc.rack[0].chains[0].audio_to, 0);
        set_audio_to(&mut doc, pad, 9);
        assert_eq!(doc.rack[0].chains[0].audio_to, -1);
        assert_eq!(add_return(&mut doc, "Delay"), 1);
        assert_eq!(doc.rack[0].chains[0].sends.len(), 2);
        set_audio_to(&mut doc, pad, 1);
        assert!(remove_return(&mut doc, 0));
        assert_eq!(doc.rack[0].returns.len(), 1);
        assert_eq!(doc.rack[0].chains[0].sends.len(), 1);
        assert_eq!(doc.rack[0].chains[0].audio_to, 0); // (its target moved down)
        set_choke(&mut doc, pad, 40);
        assert_eq!(doc.rack[0].chains[0].choke, DRUM_CHOKE_GROUPS);
        set_play(&mut doc, pad, 200);
        assert_eq!(doc.rack[0].chains[0].play, DRUM_PAD_COUNT - 1);
        set_receive(&mut doc, pad, -5);
        assert_eq!(doc.rack[0].chains[0].receive, -1);
    }

    // tests/DrumRack190ecTests.inc: drumrack190ec_a_new_drum_rack_is_an_instrument_rack_with_pads
    // (the pad grid half)
    #[test]
    fn drumrack190ec_new_drum_rack_and_pad_grid() {
        let doc = make_drum_rack();
        let r = rack_of(&doc).unwrap();
        assert!(r.drum && r.kind == RackKind::Instrument && r.chains.is_empty() && r.returns.is_empty());
        assert!(r.show_pads && r.pad_scroll == DRUM_DEFAULT_SCROLL && is_drum_rack(&doc));
        // 32 rows of 4 from the top; row 19's top shows 48…51, row 22 (the bottom) C1 = 36
        assert_eq!(pad_row(36), 22);
        assert_eq!(pad_row(51), 19);
        assert_eq!(row_first_key(22), 36);
        assert_eq!(row_first_key(0), 124);
        assert_eq!(pad_row(127), 0);
    }

    // tests/DrumRack190elTests.inc: drumrack190el_copy_pad_saves_and_applies_a_default_pad
    #[test]
    fn drumrack190el_copy_pad() {
        let mut from = drum_doc();
        let c = add_pad(&mut from, 40, "Snare", Some(synth_node()));
        let comp = PatchNode { effect: EffectSlot { kind: EffectKind::Compressor, ..EffectSlot::default() }, ..PatchNode::default() };
        assert!(add_device(&mut from, c, comp, -1) >= 0);
        set_chain_volume(&mut from, c, volume_gain(0.6));
        set_chain_pan(&mut from, c, 0.25);
        set_choke(&mut from, c, 3);
        set_play(&mut from, c, 64);
        // the pad copied as is
        let mut saved = drum_doc();
        assert_eq!(copy_pad(&from, c, &mut saved, 36, ""), 0);
        let s = &saved.rack[0].chains[0];
        assert_eq!(s.name, "Snare");
        assert_eq!((s.receive, s.play, s.choke), (36, 64, 3));
        assert!(approx(s.pan, 0.25, 1e-6));
        assert_eq!(s.nodes.len(), 2);
        assert_eq!(saved.nodes[s.nodes[0] as usize].channel.instrument, InstrumentKind::Synth);
        assert!(!saved.nodes[s.nodes[1] as usize].generator);
        // a sample dropped on an empty pad with that default: its devices and settings, playing the
        // new file, named after it
        let mut target = drum_doc();
        assert_eq!(copy_pad(&saved, 0, &mut target, 45, "/y/Big Clap.wav"), 0);
        let t = &target.rack[0].chains[0];
        let tn = &target.nodes[t.nodes[0] as usize].channel;
        assert_eq!(t.name, "Big Clap");
        assert_eq!((t.receive, t.choke), (45, 3));
        assert_eq!(tn.instrument, InstrumentKind::Sampler);
        assert_eq!(tn.sample_path, "/y/Big Clap.wav");
        assert_eq!(tn.name, "Big Clap");
        // a default pad holding a synth: the sample gets a Sampler in its place, the effects stay
        let mut synth_pad = drum_doc();
        add_pad(&mut synth_pad, 36, "Synth", Some(synth_node()));
        let comp = PatchNode { effect: EffectSlot { kind: EffectKind::Compressor, ..EffectSlot::default() }, ..PatchNode::default() };
        add_device(&mut synth_pad, 0, comp, -1);
        let mut target2 = drum_doc();
        assert_eq!(copy_pad(&synth_pad, 0, &mut target2, 36, "C:\\samples\\kick.wav"), 0);
        let u = &target2.rack[0].chains[0];
        assert_eq!(u.name, "kick");
        assert_eq!(u.nodes.len(), 2);
        assert_eq!(target2.nodes[u.nodes[0] as usize].channel.instrument, InstrumentKind::Sampler);
        // not into an Instrument Rack, not from a missing chain
        let mut ir = make_rack(RackKind::Instrument);
        assert_eq!(copy_pad(&from, c, &mut ir, 36, ""), -1);
        assert_eq!(copy_pad(&from, 7, &mut target, 50, ""), -1);
    }

    // tests/DrumRackSlice190ecTests.inc: drumrack190ec_slice_to_drum_rack_pads_from_c1_with_their_regions
    #[test]
    fn drumrack190ec_slice_to_drum_rack() {
        let gated = slice_to_drum_rack("/x/loop.wav", &[0.0, 0.25, 0.5], "Loop", SliceTemplate::Gated, 0.75, "");
        assert_eq!(gated.instrument, InstrumentKind::Patcher);
        assert!(is_drum_rack_channel(&gated));
        assert_eq!(gated.name, "Loop");
        let r = rack_of(&gated.patcher).unwrap();
        assert_eq!(r.chains.len(), 3);
        let starts = [0.0, 0.25, 0.5];
        let ends = [0.25, 0.5, 0.75];
        for c in 0..3 {
            let chain = &r.chains[c];
            assert_eq!(chain.receive, DRUM_FIRST_PAD + c as i32);
            assert_eq!(chain.play, DRUM_PLAY_NOTE);
            assert_eq!(chain.choke, 1);
            assert_eq!(chain.name, format!("Loop {}", c + 1));
            let s = &gated.patcher.nodes[chain.nodes[0] as usize].channel;
            assert_eq!(s.sample_path, "/x/loop.wav");
            assert!(approx(s.sampler.region_start, starts[c], 1e-6));
            assert!(approx(s.sampler.region_end, ends[c], 1e-6));
            assert!(approx(s.sampler.release, 0.05, 1e-6) && s.sampler.cut);
        }
        assert_eq!(pad_names(r).get(&37).map(String::as_str), Some("Loop 2"));
        // the one-shot template: no choke group, each slice plays to its end
        let shot = slice_to_drum_rack("/x/loop.wav", &[0.0, 0.5], "Loop", SliceTemplate::OneShot, 1.0, "");
        let q = rack_of(&shot.patcher).unwrap();
        assert_eq!(q.chains.len(), 2);
        assert_eq!((q.chains[0].choke, q.chains[1].choke), (0, 0));
        let s = &shot.patcher.nodes[q.chains[1].nodes[0] as usize].channel;
        assert_eq!(s.sampler.release, 0.0);
        assert!(!s.sampler.cut);
        assert!(approx(s.sampler.region_end, 1.0, 1e-6));
        // at most 92 pads (C1 … the top key)
        let many: Vec<f32> = (0..100).map(|i| i as f32 / 100.0).collect();
        let capped = slice_to_drum_rack("/x/loop.wav", &many, "Loop", SliceTemplate::Gated, 1.0, "");
        let r = rack_of(&capped.patcher).unwrap();
        assert_eq!(r.chains.len() as i32, MAX_SLICE_PADS);
        assert_eq!(MAX_SLICE_PADS, 92);
        assert_eq!(r.chains.last().unwrap().receive, 127);
    }

    // tests/DrumRackSlice190ecTests.inc: drumrack190ec_slice_helpers_region_grid_and_notes
    #[test]
    fn drumrack190ec_slice_helpers_region_grid_and_notes() {
        // the starts inside the played part, sorted, the part's own start first, duplicates dropped
        let inside = slices_in_region(&[0.9, 0.3, 0.1, 0.5, 0.5, 0.2], 0.2, 0.8);
        assert_eq!(inside.len(), 3);
        assert!(approx(inside[0], 0.2, 1e-5));
        assert!(approx(inside[1], 0.3, 1e-5));
        assert!(approx(inside[2], 0.5, 1e-5));
        // a slice every second of a 4 s file, and every half second of its second half; unknown division: one slice
        let grid = grid_slices(4.0, 0.0, 1.0, 1.0);
        assert_eq!(grid.len(), 4);
        assert!(approx(grid[1], 0.25, 1e-5) && approx(grid[3], 0.75, 1e-5));
        let half = grid_slices(4.0, 0.5, 1.0, 0.5);
        assert_eq!(half.len(), 4);
        assert!(approx(half[0], 0.5, 1e-5));
        assert!(approx(half[1], 0.625, 1e-5));
        assert!(approx(half[3], 0.875, 1e-5));
        assert_eq!(grid_slices(4.0, 0.25, 1.0, 0.0).len(), 1);
        assert_eq!(grid_slices(0.0, 0.0, 1.0, 1.0).len(), 1);
        // the notes: slice i on C1 + i from its start to the next one's (a file of 1000 ticks, the clip
        // starting 100 ticks in: what plays before the clip is cut at 0)
        let tick_of = |f: f32| f as f64 * 1000.0 - 100.0;
        let notes = slice_notes(&[0.0, 0.25, 0.5], 0.75, tick_of, 7);
        assert_eq!(notes.len(), 3);
        assert_eq!((notes[0].start, notes[0].length, notes[0].key, notes[0].channel), (0, 150, 36, 7));
        assert_eq!((notes[1].start, notes[1].length, notes[1].key), (150, 250, 37));
        assert_eq!((notes[2].start, notes[2].length, notes[2].key), (400, 250, 38));
        // a slice that ends before the clip starts plays nothing
        assert_eq!(slice_notes(&[0.0, 0.05, 0.5], 1.0, tick_of, 0).len(), 2);
        // the dialog's choices: 8, Live's names, a bar of 4/4 = 4 quarter notes
        assert_eq!(SLICE_PER_COUNT, 8);
        assert_eq!(slice_per_name(SlicePer::WarpMarker), "Warp Marker");
        assert_eq!(slice_per_name(SlicePer::Transient), "Transient");
        assert_eq!(slice_per_name(SlicePer::ThirtySecond), "1/32 Note");
        assert_eq!(slice_per_beats(SlicePer::Bar, Meter::new(4, 4)), 4.0);
        assert_eq!(slice_per_beats(SlicePer::Bar, Meter::new(3, 4)), 3.0);
        assert_eq!(slice_per_beats(SlicePer::Half, Meter::default()), 2.0);
        assert_eq!(slice_per_beats(SlicePer::Quarter, Meter::default()), 1.0);
        assert_eq!(slice_per_beats(SlicePer::Eighth, Meter::default()), 0.5);
        assert_eq!(slice_per_beats(SlicePer::Sixteenth, Meter::default()), 0.25);
        assert_eq!(slice_per_beats(SlicePer::ThirtySecond, Meter::default()), 0.125);
        assert_eq!(slice_per_beats(SlicePer::Transient, Meter::default()), 0.0);
    }

    // tests/DrumRackSlice190ecTests.inc: drumrack190ec_slice_to_new_midi_track_lands_under_the_clip
    #[test]
    fn drumrack190ec_slice_to_new_midi_track_lands_under_the_clip() {
        let mut song = Song::default();
        song.mixer.resize(8, MixerTrack::default());
        let mut audio = ChannelDef::default();
        audio.name = "loop".to_owned();
        audio.instrument = InstrumentKind::AudioClip;
        audio.sample_path = "/x/loop.wav".to_owned();
        song.channels.push(audio);
        let mut clip = Clip::default();
        clip.kind = ClipKind::Audio;
        clip.channel = 0;
        clip.track = 2;
        clip.start = 4 * PPQ;
        clip.length = 8 * PPQ;
        song.playlist.push(clip.clone());
        let mut other = Clip::default();
        other.track = 3;
        song.playlist.push(other);

        let drum = slice_to_drum_rack("/x/loop.wav", &[0.0, 0.5], "loop", SliceTemplate::Gated, 1.0, "");
        let notes = slice_notes(&[0.0, 0.5], 1.0, |f| f as f64 * 8.0 * PPQ as f64, 0);
        // not an audio clip, or no notes: nothing changes
        let mut copy = song.clone();
        assert_eq!(add_slice_track(&mut copy, 1, drum.clone(), notes.clone(), "loop"), -1);
        assert_eq!(copy.channels.size(), 1);
        assert_eq!(copy.playlist.size(), 2);
        assert_eq!(add_slice_track(&mut copy, 0, drum.clone(), Vec::new(), "loop"), -1);
        assert_eq!(copy.patterns.len(), song.patterns.len());

        let patterns = song.patterns.len();
        let channel = add_slice_track(&mut song, 0, drum, notes, "loop");
        assert_eq!(channel, 1);
        assert_eq!(song.channels.size(), 2);
        assert!(is_drum_rack_channel(&song.channels[1]));
        assert!(song.channels[1].mixer_track > 0); // (its own insert)
        assert_eq!(song.patterns.len(), patterns + 1);
        let p = song.patterns.last().unwrap();
        assert_eq!(p.name, "loop");
        assert_eq!(p.notes.size(), 2);
        assert_eq!(p.notes[0].channel, 1);
        assert_eq!(p.notes[1].key, 37);
        assert_eq!(p.notes[1].start, 4 * PPQ);
        // the pattern clip: under the audio clip, as long; the track that was below moves down
        assert_eq!(song.playlist[1].track, 4);
        let added = song.playlist[song.playlist.size() - 1].clone();
        assert_eq!(added.kind, ClipKind::Pattern);
        assert_eq!(added.pattern, song.patterns.len() as i32 - 1);
        assert_eq!(added.track, 3);
        assert_eq!(added.start, clip.start);
        assert_eq!(added.length, clip.length);
    }
}

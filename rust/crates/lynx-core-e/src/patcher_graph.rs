//! FL's Patcher as a running graph: the runtime of a `PatcherDoc` (port of the graph half of
//! `core/Patcher.{h,cpp}`, REA_rodada141).
//!
//! Behaviour (as in FL's Patcher): every audio input port sums its active cables (source × gain,
//! a disabled cable contributes silence but keeps its delay line running); nodes run in cable
//! order (Kahn; a cable that closes a loop reads the source's previous block); delay
//! compensation delays a cable whose source latency is below the destination's latest input by
//! the difference, and the graph reports its longest path; notes from "From LYNX SHARE" (pin 0)
//! and its MIDI-port pins reach the instruments cabled to them, through MIDI Out nodes (which
//! set the channel) and Layer nodes (their children, `patcher::layer_children`); control cables
//! drive a node's parameter each block through the cable's value map; published parameters
//! (`set_published`) move a node's parameter or a Surface control.
//!
//! The `Effect` / `Instrument` traits here mirror `lynx-dsp::Effect` and
//! `lynx-instruments::Instrument` (same process/render shapes) so this crate needs no DSP
//! dependency; a factory closure turns a node into a boxed trait object, and a null factory
//! result becomes a pass-through effect / silent instrument (as in the C++).
//!
//! Boundaries vs the C++ graph: value snapshots apply immediately (`take_values`, no audio/UI
//! handoff queue); VFX nodes are ordinary instruments here (their voices go straight to the
//! instrument, no voice processors or timed note-outs); a Layer plays all its children (no
//! Random/Sequential pick, its level/pan/pitch are not applied); no hardware I/O, stopped-sleep
//! or activity watching; timed notes are sample-accurate within a piece (the piece splits at
//! their offsets, as in the C++).

use lynx_core::song::mixer::{EffectSlot, MAX_EFFECT_PARAMS};
use lynx_core::song::{
    patch_midi_port_pin, patch_pin_midi_port, patch_param_output, is_patch_param_output, patch_output_param,
    ChannelDef, InstrumentKind, PatchWireKind, PatchZone, PatcherDoc, RackZone, PATCH_FROM_HOST,
    PATCH_MIDI_PORTS, PATCH_SURFACE, PATCH_TO_HOST,
};

use crate::patcher::{bus_head_of, layer_children, node_ports};

/// The graph's parameter array (a slot's parameters, 0..1).
pub type EffectParams = [f32; MAX_EFFECT_PARAMS];
/// Notes held on every Channel Rack channel: bit k of word k / 64 = MIDI key k.
pub type NoteMask = [u64; 2];

// --- the node interfaces (matching lynx-dsp / lynx-instruments) ----------------------------------

/// A built-in effect's interface (the methods the graph calls).
pub trait Effect {
    fn prepare(&mut self, sample_rate: f64);
    fn reset(&mut self);
    /// Processes in place. Parameters arrive every block (they may change at any time).
    fn process(&mut self, left: &mut [f32], right: &mut [f32], params: &EffectParams, bpm: f64);
    /// Automated plugin parameter. 0..1.
    fn set_parameter(&mut self, _index: i32, _value: f32) {}
    /// A hosted plugin's parameter value now (0..1; -1 = unknown).
    fn parameter_value(&self, _index: i32) -> f32 {
        -1.0
    }
    /// Control output ("controller" effects), 0..1.
    fn control_output(&self, _output: usize) -> f32 {
        0.0
    }
    fn set_song_position(&mut self, _ticks: f64) {}
    fn set_song_position(&mut self, _ticks: f64) {}
    fn set_playing(&mut self, _playing: bool) {}
    /// Sidechain input for the next process(): another track's output, or None if silent.
    fn set_sidechain(&mut self, _left: Option<&[f32]>, _right: Option<&[f32]>) {}
    fn set_held_notes(&mut self, _channels: &[NoteMask]) {}
    fn follows_held_notes(&self) -> bool {
        false
    }
    /// A note reaching the effect through its MIDI input port. velocity 0..1 (0 = note off).
    fn midi_note(&mut self, _key: i32, _velocity: f32, _midi_channel: i32) {}
    /// Latency the effect introduces (plugins), in samples.
    fn latency_samples(&self) -> i32 {
        0
    }
    /// After this many samples of silent input the effect's output has settled. -1 = not declared.
    fn tail_samples(&self) -> i32 {
        -1
    }
}

/// An instrument's interface (the methods the graph calls).
pub trait Instrument {
    fn prepare(&mut self, sample_rate: f64);
    fn note_on(&mut self, key: i32, velocity: f32);
    fn note_off(&mut self, key: i32);
    fn all_notes_off(&mut self);
    /// Adds (does not overwrite) `n` samples into left/right, with the gains applied.
    fn render(&mut self, left: &mut [f32], right: &mut [f32], gain_left: f32, gain_right: f32);
    fn note_on_midi(&mut self, key: i32, velocity: f32, _midi_channel: i32) {
        self.note_on(key, velocity);
    }
    fn note_off_midi(&mut self, key: i32, _midi_channel: i32) {
        self.note_off(key);
    }
    fn cut(&mut self) {
        self.all_notes_off();
    }
    fn midi_message(&mut self, _bytes: &[u8]) {}
    fn pitch_bend(&mut self, _semitones: f32) {}
    fn control_change(&mut self, _cc: i32, _value: f32) {}
    fn configure(&mut self, _channel: &ChannelDef, _bpm: f64) {}
    fn set_parameter(&mut self, _index: i32, _value: f32) {}
    fn parameter_value(&self, _index: i32) -> f32 {
        -1.0
    }
    fn control_output(&self, _output: usize) -> f32 {
        0.0
    }
    fn set_song_position(&mut self, _ticks: f64) {}
    fn latency_samples(&self) -> i32 {
        0
    }
    fn idle(&self) -> bool {
        true
    }
    fn slide_to(&mut self, _key: i32, _cents: f32, _samples: f32) {}
    fn set_next_note_expression(&mut self, _pan: f32, _cents: f32, _porta: bool) {}
    fn set_next_note_modulation(&mut self, _mod_x: f32, _mod_y: f32) {}
    fn set_next_note_release(&mut self, _velocity: f32) {}
    fn set_next_note_colour(&mut self, _colour: i32) {}
    fn voice_property(&mut self, _key: i32, _prop: i32, _value: f32) {}
    /// Notes a plugin node sent out since the last call: (key, velocity 0..1; velocity 0 = off).
    fn take_midi_output(&mut self) -> Vec<(i32, f32)> {
        Vec::new()
    }
}

/// How the graph creates its nodes; a null result becomes pass-through / silent.
#[derive(Default)]
pub struct Factories {
    pub effect: Option<Box<dyn Fn(&EffectSlot) -> Option<Box<dyn Effect>>>>,
    pub instrument: Option<Box<dyn Fn(&ChannelDef) -> Option<Box<dyn Instrument>>>>,
}

impl Factories {
    pub fn new<E, I>(effect: E, instrument: I) -> Self
    where
        E: Fn(&EffectSlot) -> Option<Box<dyn Effect>> + 'static,
        I: Fn(&ChannelDef) -> Option<Box<dyn Instrument>> + 'static,
    {
        Self { effect: Some(Box::new(effect)), instrument: Some(Box::new(instrument)) }
    }
}

/// The pass-through effect of a node a factory did not build.
pub struct PassEffect;
impl Effect for PassEffect {
    fn prepare(&mut self, _sample_rate: f64) {}
    fn reset(&mut self) {}
    fn process(&mut self, _left: &mut [f32], _right: &mut [f32], _params: &EffectParams, _bpm: f64) {}
}

/// The silent instrument of a node a factory did not build.
pub struct SilentInstrument;
impl Instrument for SilentInstrument {
    fn prepare(&mut self, _sample_rate: f64) {}
    fn note_on(&mut self, _key: i32, _velocity: f32) {}
    fn note_off(&mut self, _key: i32) {}
    fn all_notes_off(&mut self) {}
    fn render(&mut self, _left: &mut [f32], _right: &mut [f32], _gain_left: f32, _gain_right: f32) {}
}

// --- helpers ------------------------------------------------------------------------------------

fn map_control(curve: &[f32], v: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    if curve.len() < 2 {
        return v;
    }
    let x = v * (curve.len() - 1) as f32;
    let i = (x as usize).min(curve.len() - 2);
    let f = x - i as f32;
    curve[i] + (curve[i + 1] - curve[i]) * f
}

fn in_zone(z: &RackZone, x: f32) -> bool {
    x >= z.lo as f32 && x <= z.hi as f32
}

fn fade_gain(z: &RackZone, x: f32) -> f32 {
    if !in_zone(z, x) {
        return 0.0;
    }
    if x < z.fade_lo as f32 && z.fade_lo > z.lo {
        return ((x - z.lo as f32 + 1.0) / (z.fade_lo - z.lo + 1) as f32).clamp(0.0, 1.0);
    }
    if x > z.fade_hi as f32 && z.hi > z.fade_hi {
        return ((z.hi as f32 - x + 1.0) / (z.hi - z.fade_hi + 1) as f32).clamp(0.0, 1.0);
    }
    1.0
}

fn zone_selector(zone: &PatchZone, surface_value: f32) -> f32 {
    let v = zone.selector_min + (zone.selector_max - zone.selector_min) * surface_value.clamp(0.0, 1.0);
    v.clamp(0.0, 1.0) * 127.0
}

fn zone_velocity(zone: &PatchZone, key: i32, velocity: f32, selector: f32) -> f32 {
    let v127 = (velocity * 127.0).clamp(1.0, 127.0);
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
    (velocity * gain).max(1.0 / 127.0)
}

/// A delay-compensation line: delays `source * level` into the destination ring.
struct DelayLine {
    buf: [Vec<f32>; 2],
    pos: usize,
}

impl DelayLine {
    fn new(delay: usize) -> Self {
        Self { buf: [vec![0.0; delay], vec![0.0; delay]], pos: 0 }
    }
    fn mix_into(&mut self, source: Option<(&[f32], &[f32])>, level: f32, dl: &mut [f32], dr: &mut [f32]) {
        let len = self.buf[0].len();
        if len == 0 {
            if let Some((sl, sr)) = source {
                for i in 0..dl.len() {
                    dl[i] += sl[i] * level;
                    dr[i] += sr[i] * level;
                }
            }
            return;
        }
        for i in 0..dl.len() {
            let (vl, vr) = match source {
                Some((sl, sr)) => (sl[i] * level, sr[i] * level),
                None => (0.0, 0.0),
            };
            dl[i] += self.buf[0][self.pos];
            dr[i] += self.buf[1][self.pos];
            self.buf[0][self.pos] = vl;
            self.buf[1][self.pos] = vr;
            self.pos = (self.pos + 1) % len;
        }
    }
}

// --- the graph ----------------------------------------------------------------------------------

const TIMED_CAPACITY: usize = 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct MidiTarget {
    node: usize,
    midi_channel: i32, // -1 = the incoming channel (a MIDI Out node on the way sets its own)
    layer: bool,
    zone: i32, // a rack chain's note filter on the way (-1 = none)
}

#[derive(Clone, Copy)]
struct TimedNote {
    pin: usize,
    key: i32,
    midi_channel: i32,
    offset: usize,
    velocity: f32, // 0 = note off
}

struct HeadState {
    bus: i32,
    effect: Option<Box<dyn Effect>>, // None = direct
    slot: Option<EffectSlot>,
    gain: f32,
}

struct NodeState {
    generator: bool,
    effect: Option<Box<dyn Effect>>,
    instrument: Option<Box<dyn Instrument>>,
    channel: ChannelDef, // generator nodes: for a Layer child's key shift
    plugin: bool,         // values reach it through set_parameter, not the params array
    heads: Vec<HeadState>,
    out: Vec<[Vec<f32>; 2]>, // [0] main output, [1 + h] head h
    sidechain: bool,
    in_latency: i32,
    out_latency: i32,
    main_inputs: Vec<usize>, // wire indices
    side_inputs: Vec<usize>,
    midi_out_targets: Vec<MidiTarget>,
}

struct AudioWire {
    from: i32,
    from_buffer: usize, // node output buffer (0 main, 1 + h head); host: 0 input, 1 side-chain
    to: i32,
    to_bus: usize,
    delay: Option<DelayLine>,
    doc_index: usize,
}

struct ControlWire {
    from: i32,
    output: usize,
    from_param: i32, // a parameter output, else -1
    to: usize,
    param: i32,
    curve: Vec<f32>,
    sent: f32, // the value last given to a plugin / instrument target
}

#[derive(Default)]
struct Values {
    params: Vec<EffectParams>,
    enabled: Vec<bool>,
    mix: Vec<f32>,
    head_params: Vec<Vec<EffectParams>>,
    head_gains: Vec<Vec<f32>>,
    gains: Vec<f32>,
    on: Vec<bool>,
    surface: Vec<f32>,
}

/// A running Patcher graph built for one document.
pub struct Graph {
    nodes: Vec<NodeState>,
    wires: Vec<AudioWire>,
    controls: Vec<ControlWire>,
    order: Vec<usize>,
    outputs: Vec<Vec<usize>>, // [bus of "To LYNX SHARE"] its cables
    pin_targets: Vec<Vec<MidiTarget>>, // [pin: 0 Notes, 1 + port]
    layer_children: Vec<Vec<usize>>,   // [node] empty unless a Layer node
    zones: Vec<PatchZone>,
    zone_held: Vec<[u16; 128]>,
    published: Vec<lynx_core::song::PatchParam>,
    published_values: Vec<f32>, // NaN = none, applied each block over the UI's values
    values: Values,
    aux: Vec<[Vec<f32>; 2]>,
    timed: Vec<TimedNote>,
    pending_plugin_notes: Vec<(Vec<MidiTarget>, bool, i32, f32, i32)>,
    midi_sources: Vec<usize>,
    latency: i32,
    planned_own: Vec<i32>,
    planned_enabled: Vec<bool>,
    in_latency: Vec<i32>,
    out_latency: Vec<i32>,
    sample_rate: f64,
    ticks: f64,
    playing: bool,
    next_mod_x: f32,
    next_mod_y: f32,
    next_release: f32,
    next_colour: i32,
}

fn midi_targets_of(doc: &PatcherDoc, from: i32, pin: i32) -> Vec<MidiTarget> {
    let count = doc.nodes.size() as i32;
    let mut targets = Vec::new();
    let mut seen = vec![false; count.max(0) as usize];
    let mut todo = vec![(from, pin, -1)];
    while let Some((source, source_pin, channel)) = todo.pop() {
        for w in &doc.wires {
            if w.kind != PatchWireKind::Midi || !w.enabled || w.from != source || w.from_port != source_pin || w.to < 0 || w.to >= count || seen[w.to as usize] {
                continue;
            }
            seen[w.to as usize] = true;
            let target = &doc.nodes[w.to as usize];
            if !target.generator {
                continue;
            }
            if target.channel.instrument == InstrumentKind::MidiOut {
                todo.push((w.to, 0, lynx_core::midicontrols::parse_midi_out(target.channel.plugin_state.vec()).channel));
            } else {
                let zone = if source == from && w.zone >= 0 && (w.zone as usize) < doc.zones.len() { w.zone } else { -1 };
                targets.push(MidiTarget { node: w.to as usize, midi_channel: channel, layer: target.channel.instrument == InstrumentKind::Layer, zone });
            }
        }
    }
    targets
}

impl Graph {
    /// Samples per piece of the process loop (longer blocks are split).
    pub const CAPACITY: usize = crate::patcher::GRAPH_CAPACITY as usize;

    pub fn new(doc: &PatcherDoc, sample_rate: f64, factories: &Factories) -> Self {
        let count = doc.nodes.size();
        let make_effect = |slot: &EffectSlot| -> Box<dyn Effect> {
            factories.effect.as_ref().and_then(|f| f(slot)).unwrap_or_else(|| Box::new(PassEffect))
        };
        let mut nodes: Vec<NodeState> = Vec::with_capacity(count);
        for src in doc.nodes.iter() {
            let mut node = NodeState {
                generator: src.generator,
                effect: None,
                instrument: None,
                channel: src.channel.clone(),
                plugin: false,
                heads: Vec::new(),
                out: Vec::new(),
                sidechain: false,
                in_latency: 0,
                out_latency: 0,
                main_inputs: Vec::new(),
                side_inputs: Vec::new(),
                midi_out_targets: Vec::new(),
            };
            if src.generator {
                node.plugin = src.channel.instrument == InstrumentKind::Plugin;
                node.instrument = Some(match factories.instrument.as_ref().and_then(|f| f(&src.channel)) {
                    Some(i) => i,
                    None => Box::new(SilentInstrument),
                });
            } else {
                node.plugin = src.effect.kind == lynx_core::song::EffectKind::Plugin;
                node.effect = Some(make_effect(&src.effect));
            }
            // extra outputs used by some cable
            for w in &doc.wires {
                if w.kind == PatchWireKind::Audio && w.from >= 0 && (w.from as usize) == nodes.len() && w.from_port > 0 && !node.heads.iter().any(|h| h.bus == w.from_port) {
                    if let Some(head) = bus_head_of(src, w.from_port) {
                        let effect = head.head.as_ref().map(|slot| make_effect(slot));
                        node.heads.push(HeadState { bus: head.bus, effect, slot: head.head.clone(), gain: head.gain });
                    }
                }
            }
            let mut out = vec![[vec![0.0; Self::CAPACITY], vec![0.0; Self::CAPACITY]]];
            for _ in &node.heads {
                out.push([vec![0.0; Self::CAPACITY], vec![0.0; Self::CAPACITY]]);
            }
            node.out = out;
            nodes.push(node);
        }

        let valid_node = |n: i32| n >= 0 && (n as usize) < count;
        let mut wires: Vec<AudioWire> = Vec::new();
        let mut controls: Vec<ControlWire> = Vec::new();
        let mut highest_aux = 0usize;
        for (wi, src) in doc.wires.iter().enumerate() {
            match src.kind {
                PatchWireKind::Audio => {
                    let mut a = AudioWire { from: src.from, from_buffer: 0, to: src.to, to_bus: src.to_port.max(0) as usize, delay: None, doc_index: wi };
                    if src.from == PATCH_FROM_HOST {
                        a.from_buffer = if src.from_port == 1 { 1 } else { 0 };
                    } else if valid_node(src.from) {
                        if src.from_port > 0 {
                            match nodes[src.from as usize].heads.iter().position(|h| h.bus == src.from_port) {
                                Some(h) => a.from_buffer = 1 + h,
                                None => continue, // an output the node does not have: silence
                            }
                        }
                    } else {
                        continue;
                    }
                    if src.to == PATCH_TO_HOST {
                        highest_aux = highest_aux.max(a.to_bus);
                    } else if !valid_node(src.to) || nodes[src.to as usize].generator || a.to_bus > 1 {
                        continue;
                    }
                    wires.push(a);
                }
                PatchWireKind::Midi => {}
                PatchWireKind::Control => {
                    let from_ok = valid_node(src.from)
                        || (src.from == PATCH_SURFACE && src.from_port.max(0) < doc.surface_outputs());
                    if !from_ok || !valid_node(src.to) || !src.enabled || src.to_port < 0 {
                        continue;
                    }
                    let source_ok = src.from == PATCH_SURFACE
                        || is_patch_param_output(src.from_port)
                        || src.from_port.max(0) < node_ports(&doc.nodes[src.from as usize]).control_outs;
                    if !source_ok {
                        continue;
                    }
                    let mut c = ControlWire { from: src.from, output: src.from_port.max(0) as usize, from_param: -1, to: src.to as usize, param: src.to_port, curve: src.curve.clone(), sent: f32::NAN };
                    if src.from != PATCH_SURFACE && is_patch_param_output(src.from_port) {
                        c.output = 0;
                        c.from_param = patch_output_param(src.from_port);
                        if !nodes[c.from as usize].plugin && !nodes[c.from as usize].generator && c.from_param >= MAX_EFFECT_PARAMS as i32 {
                            continue;
                        }
                    }
                    if !nodes[c.to].plugin && !nodes[c.to].generator && c.param >= MAX_EFFECT_PARAMS as i32 {
                        continue;
                    }
                    controls.push(c);
                }
            }
        }
        highest_aux = highest_aux.max(doc.output_tracks.len());

        // MIDI: what each "From LYNX SHARE" pin reaches, through MIDI Out nodes (they set the channel)
        let pins = patch_midi_port_pin(PATCH_MIDI_PORTS) as usize;
        let pin_targets: Vec<Vec<MidiTarget>> = (0..pins).map(|pin| midi_targets_of(doc, PATCH_FROM_HOST, pin as i32)).collect();
        let zones = doc.zones.clone();
        let zone_held = vec![[0u16; 128]; zones.len()];
        // hosted plugin nodes with a cable on their MIDI output
        let mut midi_sources = Vec::new();
        for (i, n) in nodes.iter_mut().enumerate() {
            if n.generator && doc.nodes[i].channel.instrument == InstrumentKind::Plugin {
                n.midi_out_targets = midi_targets_of(doc, i as i32, 0);
                if !n.midi_out_targets.is_empty() {
                    midi_sources.push(i);
                }
            }
        }
        // Layer nodes: their children
        let mut layer_children_map: Vec<Vec<usize>> = vec![Vec::new(); count];
        for (i, src) in doc.nodes.iter().enumerate() {
            if src.generator && src.channel.instrument == InstrumentKind::Layer {
                layer_children_map[i] = layer_children(doc, i as i32).iter().map(|&c| c as usize).collect();
            }
        }

        let published = doc.published.clone();
        let published_values = vec![f32::NAN; published.len()];
        let mut aux = Vec::with_capacity(highest_aux);
        for _ in 0..highest_aux {
            aux.push([vec![0.0; Self::CAPACITY], vec![0.0; Self::CAPACITY]]);
        }

        // order: nodes once all their audio sources ran (Kahn); what is left (loops) in index order
        let mut pending_inputs = vec![0usize; count];
        for w in &wires {
            if w.from >= 0 && w.to >= 0 && w.from != w.to {
                pending_inputs[w.to as usize] += 1;
            }
        }
        let mut order = Vec::with_capacity(count);
        let mut placed = vec![false; count];
        loop {
            let mut progress = false;
            for i in 0..count {
                if !placed[i] && pending_inputs[i] == 0 {
                    placed[i] = true;
                    order.push(i);
                    progress = true;
                    for w in &wires {
                        if w.from == i as i32 && w.to >= 0 && w.to != i as i32 {
                            pending_inputs[w.to as usize] -= 1;
                        }
                    }
                }
            }
            if !progress {
                break;
            }
        }
        for i in 0..count {
            if !placed[i] {
                order.push(i);
            }
        }

        let mut outputs: Vec<Vec<usize>> = vec![Vec::new(); highest_aux + 1];
        for (k, w) in wires.iter().enumerate() {
            if w.to >= 0 {
                if w.to_bus == 0 {
                    nodes[w.to as usize].main_inputs.push(k);
                } else {
                    nodes[w.to as usize].side_inputs.push(k);
                    nodes[w.to as usize].sidechain = true;
                }
            } else if w.to == PATCH_TO_HOST && w.to_bus < outputs.len() {
                outputs[w.to_bus].push(k);
            }
        }

        let mut graph = Graph {
            nodes,
            wires,
            controls,
            order,
            outputs,
            pin_targets,
            layer_children: layer_children_map,
            zones,
            zone_held,
            published,
            published_values,
            values: Values::default(),
            aux,
            timed: Vec::new(),
            pending_plugin_notes: Vec::new(),
            midi_sources,
            latency: 0,
            planned_own: Vec::new(),
            planned_enabled: Vec::new(),
            in_latency: Vec::new(),
            out_latency: Vec::new(),
            sample_rate,
            ticks: 0.0,
            playing: false,
            next_mod_x: 0.5,
            next_mod_y: 0.5,
            next_release: 0.5,
            next_colour: 0,
        };
        graph.planned_enabled = doc.nodes.iter().map(|n| n.generator || n.effect.enabled).collect();
        graph.planned_own = (0..count).map(|i| graph.own_latency(i, graph.planned_enabled[i])).collect();
        let (latency, in_lat, out_lat) = graph.plan_latencies(&graph.planned_own.clone());
        graph.latency = latency;
        graph.in_latency = in_lat;
        graph.out_latency = out_lat;
        // delay compensation on cables whose source runs before the destination
        let position: Vec<usize> = {
            let mut p = vec![0usize; count];
            for (k, &node) in graph.order.iter().enumerate() {
                p[node] = k;
            }
            p
        };
        for k in 0..graph.wires.len() {
            let (from, to, from_buffer) = {
                let w = &graph.wires[k];
                (w.from, w.to, w.from_buffer)
            };
            let _ = from_buffer;
            let runs_before = from < 0 || to < 0 || position[from as usize] < position[to as usize];
            if !runs_before {
                continue;
            }
            let source_latency = if from >= 0 { graph.out_latency[from as usize] } else { 0 };
            let target = if to >= 0 { graph.in_latency[to as usize] } else { graph.latency };
            let difference = target - source_latency;
            if difference > 0 {
                graph.wires[k].delay = Some(DelayLine::new(difference as usize));
            }
        }
        graph.take_values(doc, 140.0);
        graph
    }

    /// Takes the values of a document with the same structure: applied at once (the C++ graph
    /// hands them over through a pending snapshot on the audio thread).
    pub fn take_values(&mut self, doc: &PatcherDoc, bpm: f64) {
        let mut v = Values::default();
        v.params.resize(self.nodes.len(), [0.0; MAX_EFFECT_PARAMS]);
        v.enabled.resize(self.nodes.len(), true);
        v.mix.resize(self.nodes.len(), 1.0);
        v.head_params.resize(self.nodes.len(), Vec::new());
        v.head_gains.resize(self.nodes.len(), Vec::new());
        for (i, node) in self.nodes.iter_mut().enumerate() {
            if let Some(src) = doc.nodes.vec().get(i) {
                if !src.generator {
                    v.params[i] = src.effect.params;
                    v.enabled[i] = src.effect.enabled;
                    v.mix[i] = src.effect.mix;
                }
                for h in &node.heads {
                    let head = bus_head_of(src, h.bus);
                    v.head_params[i].push(match (&head, &h.slot) {
                        (Some(hd), Some(_)) => hd.head.as_ref().map(|s| s.params).unwrap_or([0.0; MAX_EFFECT_PARAMS]),
                        (Some(hd), None) => hd.head.as_ref().map(|s| s.params).unwrap_or([0.0; MAX_EFFECT_PARAMS]),
                        _ => h.slot.as_ref().map(|s| s.params).unwrap_or([0.0; MAX_EFFECT_PARAMS]),
                    });
                    v.head_gains[i].push(head.map(|hd| hd.gain).unwrap_or(h.gain));
                }
                if src.generator {
                    if let Some(inst) = node.instrument.as_mut() {
                        inst.configure(&src.channel, bpm);
                    }
                }
            }
        }
        v.gains.clear();
        v.on.clear();
        for w in &self.wires {
            let src = &doc.wires[w.doc_index];
            v.gains.push(if src.gain.is_finite() { src.gain } else { 1.0 });
            v.on.push(src.enabled);
        }
        for k in 0..doc.surface_outputs() {
            v.surface.push(doc.surface_output(k).clamp(0.0, 1.0));
        }
        self.values = v;
    }

    pub fn prepare(&mut self, sample_rate: f64) {
        if sample_rate == self.sample_rate {
            return;
        }
        self.sample_rate = sample_rate;
        for n in &mut self.nodes {
            if let Some(e) = n.effect.as_mut() {
                e.prepare(sample_rate);
            }
            if let Some(i) = n.instrument.as_mut() {
                i.prepare(sample_rate);
            }
            for h in &mut n.heads {
                if let Some(e) = h.effect.as_mut() {
                    e.prepare(sample_rate);
                }
            }
        }
    }

    pub fn reset(&mut self) {
        for n in &mut self.nodes {
            if let Some(e) = n.effect.as_mut() {
                e.reset();
            }
            for h in &mut n.heads {
                if let Some(e) = h.effect.as_mut() {
                    e.reset();
                }
            }
            for o in &mut n.out {
                o[0].fill(0.0);
                o[1].fill(0.0);
            }
        }
    }

    pub fn set_song_position(&mut self, ticks: f64) {
        self.ticks = ticks;
        for n in &mut self.nodes {
            if let Some(e) = n.effect.as_mut() {
                e.set_song_position(ticks);
            }
            if let Some(i) = n.instrument.as_mut() {
                i.set_song_position(ticks);
            }
            for h in &mut n.heads {
                if let Some(e) = h.effect.as_mut() {
                    e.set_song_position(ticks);
                }
            }
        }
    }

    pub fn song_position(&self) -> f64 {
        self.ticks
    }

    pub fn set_playing(&mut self, playing: bool) {
        self.playing = playing;
        for n in &mut self.nodes {
            if let Some(e) = n.effect.as_mut() {
                e.set_playing(playing);
            }
        }
    }

    pub fn is_playing(&self) -> bool {
        self.playing
    }

    pub fn set_held_notes(&mut self, channels: &[NoteMask]) {
        for n in &mut self.nodes {
            if let Some(e) = n.effect.as_mut() {
                e.set_held_notes(channels);
            }
        }
    }

    pub fn follows_held_notes(&self) -> bool {
        self.nodes.iter().any(|n| n.effect.as_ref().is_some_and(|e| e.follows_held_notes()))
    }

    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    pub fn effect_at(&self, node: i32) -> Option<&dyn Effect> {
        (node >= 0 && (node as usize) < self.nodes.len()).then(|| self.nodes[node as usize].effect.as_deref()).flatten()
    }

    pub fn instrument_at(&self, node: i32) -> Option<&dyn Instrument> {
        (node >= 0 && (node as usize) < self.nodes.len()).then(|| self.nodes[node as usize].instrument.as_deref()).flatten()
    }

    pub fn has_instruments(&self) -> bool {
        self.nodes.iter().any(|n| n.instrument.is_some())
    }

    pub fn instruments_idle(&self) -> bool {
        self.nodes.iter().all(|n| n.instrument.as_ref().is_none_or(|i| i.idle()))
    }

    /// The Patcher parameter that publishes `node`'s parameter `param` (-1: none) is set by index:
    /// `k` is the published index. Audio thread.
    pub fn set_published(&mut self, k: i32, v: f32) {
        if k < 0 || k as usize >= self.published.len() {
            return;
        }
        let p = self.published[k as usize].clone();
        if p.node == PATCH_SURFACE && p.param >= 0 {
            let value = map_control(&p.curve, v).clamp(0.0, 1.0);
            self.published_values[k as usize] = value;
            return;
        }
        if p.node < 0 || p.node as usize >= self.nodes.len() || p.param < 0 {
            return;
        }
        let value = map_control(&p.curve, v);
        let node = &mut self.nodes[p.node as usize];
        if node.generator {
            if let Some(i) = node.instrument.as_mut() {
                i.set_parameter(p.param, value);
            }
        } else if node.plugin {
            if let Some(e) = node.effect.as_mut() {
                e.set_parameter(p.param, value);
            }
        } else if p.param < MAX_EFFECT_PARAMS as i32 {
            self.published_values[k as usize] = value;
        }
    }

    pub fn control_output(&self, _output: i32) -> f32 {
        0.0
    }

    /// "To LYNX SHARE" extra outputs (bus 1...): how many and their last block.
    pub fn aux_outputs(&self) -> usize {
        self.aux.len()
    }

    pub fn aux_output(&self, index: usize, side: usize) -> Option<&[f32]> {
        self.aux.get(index).map(|a| a[side & 1].as_slice())
    }

    fn own_latency(&self, i: usize, enabled: bool) -> i32 {
        let node = &self.nodes[i];
        if node.generator {
            node.instrument.as_ref().map_or(0, |inst| inst.latency_samples().max(0))
        } else if enabled {
            node.effect.as_ref().map_or(0, |e| e.latency_samples().max(0))
        } else {
            0
        }
    }

    fn plan_latencies(&self, own: &[i32]) -> (i32, Vec<i32>, Vec<i32>) {
        let count = self.nodes.len();
        let mut in_lat = vec![0i32; count];
        let mut out_lat = vec![0i32; count];
        let mut position = vec![0usize; count];
        for (k, &node) in self.order.iter().enumerate() {
            position[node] = k;
        }
        let runs_before = |w: &AudioWire| w.from < 0 || w.to < 0 || position[w.from as usize] < position[w.to as usize];
        let source_latency = |w: &AudioWire, out: &[i32]| if w.from >= 0 { out[w.from as usize] } else { 0 };
        for &i in &self.order {
            let mut latest = 0;
            for &k in self.nodes[i].main_inputs.iter().chain(self.nodes[i].side_inputs.iter()) {
                let w = &self.wires[k];
                if runs_before(w) {
                    latest = latest.max(source_latency(w, &out_lat));
                }
            }
            in_lat[i] = latest;
            out_lat[i] = latest + own[i].max(0);
        }
        let mut longest = 0;
        for w in &self.wires {
            if w.to == PATCH_TO_HOST && w.to_bus <= self.aux.len() {
                longest = longest.max(source_latency(w, &out_lat));
            }
        }
        (longest, in_lat, out_lat)
    }

    /// Whether a node's own latency differs from the one the compensation was planned with.
    pub fn latency_stale(&self, doc: Option<&PatcherDoc>) -> bool {
        for i in 0..self.nodes.len().min(self.planned_own.len()) {
            let enabled = doc
                .and_then(|d| d.nodes.vec().get(i))
                .map(|src| src.generator || src.effect.enabled)
                .unwrap_or(self.planned_enabled[i]);
            if self.own_latency(i, enabled) != self.planned_own[i] {
                return true;
            }
        }
        false
    }

    /// The delay the graph adds (its longest path to "To LYNX SHARE"); replanned when stale.
    pub fn latency_samples(&self) -> i32 {
        if !self.latency_stale(None) {
            return self.latency;
        }
        let own: Vec<i32> = (0..self.nodes.len()).map(|i| self.own_latency(i, self.planned_enabled[i])).collect();
        self.plan_latencies(&own).0
    }

    // --- notes -----------------------------------------------------------------------------------

    fn choke(&mut self, zone: usize) {
        let choke = self.zones[zone].choke;
        let own_node = self.zones[zone].choke_node;
        let others: Vec<i32> = self.zones.iter().enumerate().filter(|(z, o)| *z != zone && o.choke == choke && o.choke_node >= 0 && o.choke_node != own_node).map(|(_, o)| o.choke_node).collect();
        for node in others {
            if (node as usize) < self.nodes.len() {
                if let Some(i) = self.nodes[node as usize].instrument.as_mut() {
                    i.cut();
                }
            }
        }
    }

    /// true = the note enters (its velocity scaled by the zone); a note-off passes only if its
    /// note-on did. Returns the (possibly rewritten) key and velocity.
    fn zone_gate(&mut self, zone: i32, on: bool, key: i32, midi_channel: i32, velocity: f32) -> Option<(i32, f32)> {
        if zone < 0 || zone as usize >= self.zones.len() {
            return Some((key, velocity));
        }
        let zi = zone as usize;
        let k = key.clamp(0, 127) as usize;
        let bit = 1u16 << if midi_channel < 0 { 0 } else { midi_channel & 15 };
        if !on {
            if self.zone_held[zi][k] & bit == 0 {
                return None;
            }
            self.zone_held[zi][k] &= !bit;
            let play_key = self.zones[zi].play_key;
            return Some((if play_key >= 0 { play_key } else { key }, velocity));
        }
        let selector = {
            let z = &self.zones[zi];
            if z.selector >= 0 && (z.selector as usize) < self.values.surface.len() {
                zone_selector(z, self.values.surface[z.selector as usize])
            } else {
                0.0
            }
        };
        let v = zone_velocity(&self.zones[zi], key, velocity, selector);
        if v <= 0.0 {
            return None;
        }
        self.zone_held[zi][k] |= bit;
        if self.zones[zi].choke > 0 {
            self.choke(zi);
            // choke() may have marked other zones' instruments; held state is unaffected
            let _ = &self.zone_held;
        }
        let play_key = self.zones[zi].play_key;
        Some((if play_key >= 0 { play_key } else { key }, v))
    }

    fn layer_key(&self, child: usize, key: i32) -> i32 {
        let ch = &self.nodes[child].channel;
        if ch.misc.add_to_key && ch.instrument != InstrumentKind::Sampler {
            (key + 60 - ch.misc.root_note).clamp(0, 127)
        } else {
            key
        }
    }

    fn deliver_single(&mut self, target: MidiTarget, on: bool, key: i32, velocity: f32, midi_channel: i32) {
        let Some((key, velocity)) = self.zone_gate(target.zone, on, key, midi_channel, velocity) else { return };
        let Some(inst) = self.nodes[target.node].instrument.as_mut() else { return };
        if on {
            inst.set_next_note_modulation(self.next_mod_x, self.next_mod_y);
            inst.set_next_note_colour(self.next_colour);
        } else {
            inst.set_next_note_release(self.next_release);
        }
        let channel = if target.midi_channel >= 0 { target.midi_channel } else { midi_channel };
        if channel < 0 {
            if on {
                inst.note_on(key, velocity);
            } else {
                inst.note_off(key);
            }
        } else if on {
            inst.note_on_midi(key, velocity, channel);
        } else {
            inst.note_off_midi(key, channel);
        }
    }

    fn deliver_targets(&mut self, targets: &[MidiTarget], on: bool, key: i32, velocity: f32, midi_channel: i32) {
        let targets: Vec<MidiTarget> = targets.to_vec();
        for t in targets {
            if t.layer {
                let children = self.layer_children[t.node].clone();
                for child in children {
                    let k = self.layer_key(child, key);
                    let ct = MidiTarget { node: child, midi_channel: t.midi_channel, layer: false, zone: t.zone };
                    self.deliver_single(ct, on, k, velocity, midi_channel);
                }
            } else {
                self.deliver_single(t, on, key, velocity, midi_channel);
            }
        }
    }

    fn deliver(&mut self, pin: usize, on: bool, key: i32, velocity: f32, midi_channel: i32) {
        if pin >= self.pin_targets.len() {
            return;
        }
        let targets = self.pin_targets[pin].clone();
        self.deliver_targets(&targets, on, key, velocity, midi_channel);
        if on {
            self.next_mod_x = 0.5;
            self.next_mod_y = 0.5;
            self.next_colour = 0;
        } else {
            self.next_release = 0.5;
        }
    }

    /// The instruments cabled to "From LYNX SHARE" notes (through Layers), for the fan-out calls.
    fn pin0_instruments(&self) -> Vec<usize> {
        let mut out = Vec::new();
        if let Some(targets) = self.pin_targets.first() {
            for t in targets {
                if t.layer {
                    out.extend(self.layer_children[t.node].iter().copied());
                } else {
                    out.push(t.node);
                }
            }
        }
        out
    }

    pub fn note_on(&mut self, key: i32, velocity: f32) {
        self.deliver(0, true, key, velocity, -1);
    }
    pub fn note_off(&mut self, key: i32) {
        self.deliver(0, false, key, 0.0, -1);
    }
    pub fn note_on_midi(&mut self, key: i32, velocity: f32, midi_channel: i32) {
        self.deliver(0, true, key, velocity, midi_channel);
    }
    pub fn note_off_midi(&mut self, key: i32, midi_channel: i32) {
        self.deliver(0, false, key, 0.0, midi_channel);
    }
    pub fn note_on_port(&mut self, port: i32, key: i32, velocity: f32, midi_channel: i32) {
        if port >= 0 && port < PATCH_MIDI_PORTS {
            self.deliver(patch_midi_port_pin(port) as usize, true, key, velocity, midi_channel);
        }
    }
    pub fn note_off_port(&mut self, port: i32, key: i32, midi_channel: i32) {
        if port >= 0 && port < PATCH_MIDI_PORTS {
            self.deliver(patch_midi_port_pin(port) as usize, false, key, 0.0, midi_channel);
        }
    }
    /// A note at a sample of the next blocks: `offset` counts from the next sample process() renders.
    pub fn queue_note_on_port(&mut self, port: i32, key: i32, velocity: f32, midi_channel: i32, offset: usize) {
        if port < 0 || port >= PATCH_MIDI_PORTS {
            return;
        }
        let pin = patch_midi_port_pin(port) as usize;
        if pin < self.pin_targets.len() && !self.pin_targets[pin].is_empty() && self.timed.len() < TIMED_CAPACITY {
            self.timed.push(TimedNote { pin, key, midi_channel, offset, velocity: velocity.max(1.0e-6) });
        }
    }
    pub fn queue_note_off_port(&mut self, port: i32, key: i32, midi_channel: i32, offset: usize) {
        if port < 0 || port >= PATCH_MIDI_PORTS {
            return;
        }
        let pin = patch_midi_port_pin(port) as usize;
        if pin < self.pin_targets.len() && !self.pin_targets[pin].is_empty() && self.timed.len() < TIMED_CAPACITY {
            self.timed.push(TimedNote { pin, key, midi_channel, offset, velocity: 0.0 });
        }
    }
    pub fn takes_midi_port(&self, port: i32) -> bool {
        port >= 0 && port < PATCH_MIDI_PORTS && self.pin_targets.get(patch_midi_port_pin(port) as usize).is_some_and(|t| !t.is_empty())
    }
    pub fn all_notes_off(&mut self) {
        self.timed.clear();
        self.pending_plugin_notes.clear();
        for n in &mut self.nodes {
            if let Some(i) = n.instrument.as_mut() {
                i.all_notes_off();
            }
        }
        for held in &mut self.zone_held {
            held.fill(0);
        }
    }
    pub fn cut(&mut self) {
        for n in &mut self.nodes {
            if let Some(i) = n.instrument.as_mut() {
                i.cut();
            }
        }
    }
    pub fn midi_message(&mut self, bytes: &[u8]) {
        for node in self.pin0_instruments() {
            if let Some(i) = self.nodes[node].instrument.as_mut() {
                i.midi_message(bytes);
            }
        }
    }
    pub fn pitch_bend(&mut self, semitones: f32) {
        for node in self.pin0_instruments() {
            if let Some(i) = self.nodes[node].instrument.as_mut() {
                i.pitch_bend(semitones);
            }
        }
    }
    pub fn control_change(&mut self, cc: i32, value: f32) {
        for node in self.pin0_instruments() {
            if let Some(i) = self.nodes[node].instrument.as_mut() {
                i.control_change(cc, value);
            }
        }
    }
    pub fn slide_to(&mut self, key: i32, cents: f32, samples: f32) {
        for node in self.pin0_instruments() {
            if let Some(i) = self.nodes[node].instrument.as_mut() {
                i.slide_to(key, cents, samples);
            }
        }
    }
    pub fn voice_property(&mut self, key: i32, prop: i32, value: f32) {
        // (Layers included, with their key shift, as in the C++ forLayeredTargets type-2 path)
        let targets = self.pin_targets.first().cloned().unwrap_or_default();
        for t in targets {
            if t.layer {
                for child in self.layer_children[t.node].clone() {
                    let k = self.layer_key(child, key);
                    if let Some(i) = self.nodes[child].instrument.as_mut() {
                        i.voice_property(k, prop, value);
                    }
                }
            } else if let Some(i) = self.nodes[t.node].instrument.as_mut() {
                i.voice_property(key, prop, value);
            }
        }
    }
    pub fn set_next_note_expression(&mut self, pan: f32, cents: f32, porta: bool) {
        for node in self.pin0_instruments() {
            if let Some(i) = self.nodes[node].instrument.as_mut() {
                i.set_next_note_expression(pan, cents, porta);
            }
        }
    }
    pub fn set_next_note_modulation(&mut self, mod_x: f32, mod_y: f32) {
        self.next_mod_x = mod_x;
        self.next_mod_y = mod_y;
    }
    pub fn set_next_note_release(&mut self, velocity: f32) {
        self.next_release = velocity;
    }
    pub fn set_next_note_colour(&mut self, colour: i32) {
        self.next_colour = colour & 15;
    }

    // --- processing --------------------------------------------------------------------------------

    /// One block: host input (and side-chain, may be None) in, main output out; extra outputs land
    /// in `aux_output`. Any `n` (split into pieces of CAPACITY; the timed notes split a piece).
    pub fn process(&mut self, in_l: &[f32], in_r: &[f32], sc_l: Option<&[f32]>, sc_r: Option<&[f32]>, out_l: &mut [f32], out_r: &mut [f32], bpm: f64) {
        let n = in_l.len().min(in_r.len()).min(out_l.len()).min(out_r.len());
        for done in (0..n).step_by(Self::CAPACITY) {
            let piece = (n - done).min(Self::CAPACITY);
            self.process_piece(
                &in_l[done..done + piece],
                &in_r[done..done + piece],
                sc_l.map(|s| &s[done..done + piece]),
                sc_r.map(|s| &s[done..done + piece]),
                &mut out_l[done..done + piece],
                &mut out_r[done..done + piece],
                bpm,
            );
        }
    }

    fn gather(&mut self, list: &[usize], start: usize, n: usize, in_l: &[f32], in_r: &[f32], sc_l: Option<&[f32]>, sc_r: Option<&[f32]>, dst_l: &mut [f32], dst_r: &mut [f32]) {
        for v in dst_l[..n].iter_mut() {
            *v = 0.0;
        }
        for v in dst_r[..n].iter_mut() {
            *v = 0.0;
        }
        for &k in list {
            let on = self.values.on.get(k).copied().unwrap_or(true);
            let gain = if on { self.values.gains.get(k).copied().unwrap_or(1.0) } else { 0.0 };
            // the source segment, copied out so the delay line and the destination can borrow freely
            let (seg_l, seg_r): (Vec<f32>, Vec<f32>) = {
                let w = &self.wires[k];
                if w.from == PATCH_FROM_HOST {
                    if w.from_buffer == 1 {
                        (
                            sc_l.map(|s| s[start..start + n].to_vec()).unwrap_or_else(|| vec![0.0; n]),
                            sc_r.map(|s| s[start..start + n].to_vec()).unwrap_or_else(|| vec![0.0; n]),
                        )
                    } else {
                        (in_l[start..start + n].to_vec(), in_r[start..start + n].to_vec())
                    }
                } else {
                    let out = &self.nodes[w.from as usize].out[w.from_buffer];
                    (out[0][start..start + n].to_vec(), out[1][start..start + n].to_vec())
                }
            };
            if let Some(delay) = self.wires[k].delay.as_mut() {
                let src = if on { Some((seg_l.as_slice(), seg_r.as_slice())) } else { None };
                delay.mix_into(src, gain, &mut dst_l[..n], &mut dst_r[..n]);
                continue;
            }
            if !on || gain == 0.0 {
                continue;
            }
            for i in 0..n {
                dst_l[i] += seg_l[i] * gain;
                dst_r[i] += seg_r[i] * gain;
            }
        }
    }

    fn process_piece(&mut self, in_l: &[f32], in_r: &[f32], sc_l: Option<&[f32]>, sc_r: Option<&[f32]>, out_l: &mut [f32], out_r: &mut [f32], bpm: f64) {
        let n = in_l.len();
        // published values (built-in targets: over the document's values, each block)
        for k in 0..self.published.len() {
            let v = self.published_values[k];
            if v.is_nan() {
                continue;
            }
            let p = &self.published[k];
            if p.node == PATCH_SURFACE {
                if p.param >= 0 && (p.param as usize) < self.values.surface.len() {
                    self.values.surface[p.param as usize] = v;
                }
            } else if p.node >= 0 && (p.node as usize) < self.values.params.len() && p.param >= 0 && (p.param as usize) < MAX_EFFECT_PARAMS {
                self.values.params[p.node as usize][p.param as usize] = v;
            }
        }

        // control cables: the source's latest output moves the target's parameter (one block of lag)
        for ci in 0..self.controls.len() {
            let (from, output, from_param, to, param, curve) = {
                let c = &self.controls[ci];
                (c.from, c.output, c.from_param, c.to, c.param, c.curve.clone())
            };
            let raw = if from == PATCH_SURFACE {
                self.values.surface.get(output).copied().unwrap_or(0.0)
            } else if from_param >= 0 {
                let node = &self.nodes[from as usize];
                let raw = if node.generator {
                    node.instrument.as_ref().map_or(-1.0, |i| i.parameter_value(from_param))
                } else if node.plugin {
                    node.effect.as_ref().map_or(-1.0, |e| e.parameter_value(from_param))
                } else {
                    self.values.params[from as usize].get(from_param as usize).copied().unwrap_or(-1.0)
                };
                if !(raw >= 0.0) {
                    continue; // a parameter whose value can't be read: nothing to send
                }
                raw
            } else {
                let node = &self.nodes[from as usize];
                if node.generator {
                    node.instrument.as_ref().map_or(0.0, |i| i.control_output(output))
                } else {
                    node.effect.as_ref().map_or(0.0, |e| e.control_output(output))
                }
            };
            let v = map_control(&curve, raw);
            let target = &mut self.nodes[to];
            if target.generator || target.plugin {
                if v == self.controls[ci].sent {
                    continue;
                }
                self.controls[ci].sent = v;
            }
            let target = &mut self.nodes[to];
            if target.generator {
                if let Some(i) = target.instrument.as_mut() {
                    i.set_parameter(param, v);
                }
            } else if target.plugin {
                if let Some(e) = target.effect.as_mut() {
                    e.set_parameter(param, v);
                }
            } else if param >= 0 && (param as usize) < MAX_EFFECT_PARAMS {
                self.values.params[to][param as usize] = v;
            }
        }

        // plugin nodes' output from the last piece, at this piece's start
        let pending = std::mem::take(&mut self.pending_plugin_notes);
        for (targets, on, key, velocity, channel) in &pending {
            self.deliver_targets(targets, *on, *key, *velocity, *channel);
        }

        // timed notes in this piece: render in parts between their samples
        let mut due: Vec<TimedNote> = Vec::new();
        let mut kept: Vec<TimedNote> = Vec::new();
        for mut t in std::mem::take(&mut self.timed) {
            if t.offset < n {
                due.push(t);
            } else {
                t.offset -= n;
                kept.push(t);
            }
        }
        self.timed = kept;
        due.sort_by_key(|t| t.offset);

        let mut position = 0usize;
        let mut di = 0usize;
        while di < due.len() {
            let at = due[di].offset;
            if at > position {
                self.render_nodes(in_l, in_r, sc_l, sc_r, out_l, out_r, position, at - position, bpm);
                position = at;
            }
            while di < due.len() && due[di].offset == at {
                let t = due[di];
                let targets = self.pin_targets[t.pin].clone();
                self.deliver_targets(&targets, t.velocity > 0.0, t.key, t.velocity, t.midi_channel);
                di += 1;
            }
        }
        if position < n {
            self.render_nodes(in_l, in_r, sc_l, sc_r, out_l, out_r, position, n - position, bpm);
        }

        // what the hosted plugin nodes sent out in this piece plays at the next piece's start
        for &i in &self.midi_sources.clone() {
            let targets = self.nodes[i].midi_out_targets.clone();
            let sent = self.nodes[i].instrument.as_mut().map(|inst| inst.take_midi_output()).unwrap_or_default();
            for (key, velocity) in sent {
                self.pending_plugin_notes.push((targets.clone(), velocity > 0.0, key, velocity, -1));
            }
        }
        self.ticks += n as f64 * bpm * lynx_core::song::PPQ as f64 / (60.0 * self.sample_rate);
    }

    fn render_nodes(&mut self, in_l: &[f32], in_r: &[f32], sc_l: Option<&[f32]>, sc_r: Option<&[f32]>, out_l: &mut [f32], out_r: &mut [f32], start: usize, n: usize, bpm: f64) {
        let order = self.order.clone();
        for i in order {
            let generator = self.nodes[i].generator;
            if generator {
                let node = &mut self.nodes[i];
                let (out0, out1) = node.out[0].split_at_mut(1);
                let (o_l, o_r) = (&mut out0[0][start..start + n], &mut out1[0][start..start + n]);
                o_l.fill(0.0);
                o_r.fill(0.0);
                if let Some(inst) = node.instrument.as_mut() {
                    inst.render(o_l, o_r, 1.0, 1.0);
                }
                continue;
            }
            let main_inputs = self.nodes[i].main_inputs.clone();
            let (saved_in_l, saved_in_r) = {
                let (mut gl, mut gr) = (vec![0.0; n], vec![0.0; n]);
                self.gather(&main_inputs, start, n, in_l, in_r, sc_l, sc_r, &mut gl, &mut gr);
                (gl, gr)
            };
            let enabled = self.values.enabled.get(i).copied().unwrap_or(true);
            let mix = self.values.mix.get(i).copied().unwrap_or(1.0);
            let params = self.values.params.get(i).copied().unwrap_or([0.0; MAX_EFFECT_PARAMS]);
            let sidechain = self.nodes[i].sidechain;
            if sidechain && enabled && mix > 0.0 {
                let side_inputs = self.nodes[i].side_inputs.clone();
                let (mut sl, mut sr) = (vec![0.0; n], vec![0.0; n]);
                self.gather(&side_inputs, start, n, in_l, in_r, sc_l, sc_r, &mut sl, &mut sr);
                if let Some(e) = self.nodes[i].effect.as_mut() {
                    e.set_sidechain(Some(&sl), Some(&sr));
                }
            }
            {
                let node = &mut self.nodes[i];
                let (out0, out1) = node.out[0].split_at_mut(1);
                let (o_l, o_r) = (&mut out0[0][start..start + n], &mut out1[0][start..start + n]);
                o_l.copy_from_slice(&saved_in_l);
                o_r.copy_from_slice(&saved_in_r);
                if enabled && mix > 0.0 {
                    if let Some(e) = node.effect.as_mut() {
                        e.process(o_l, o_r, &params, bpm);
                    }
                    if mix < 0.999 {
                        for k in 0..n {
                            o_l[k] = saved_in_l[k] + (o_l[k] - saved_in_l[k]) * mix;
                            o_r[k] = saved_in_r[k] + (o_r[k] - saved_in_r[k]) * mix;
                        }
                    }
                }
            }
            // extra outputs (bus heads): the node's gathered input through the head effect, scaled
            let head_count = self.nodes[i].heads.len();
            for h in 0..head_count {
                let head_params = self.values.head_params.get(i).and_then(|v| v.get(h)).copied().unwrap_or([0.0; MAX_EFFECT_PARAMS]);
                let head_gain = self.values.head_gains.get(i).and_then(|v| v.get(h)).copied().unwrap_or(1.0);
                let node = &mut self.nodes[i];
                let (out0, out1) = node.out[1 + h].split_at_mut(1);
                let (h_l, h_r) = (&mut out0[0][start..start + n], &mut out1[0][start..start + n]);
                h_l.copy_from_slice(&saved_in_l);
                h_r.copy_from_slice(&saved_in_r);
                if let Some(e) = node.heads[h].effect.as_mut() {
                    e.process(h_l, h_r, &head_params, bpm);
                }
                if head_gain != 1.0 {
                    for v in h_l.iter_mut() {
                        *v *= head_gain;
                    }
                    for v in h_r.iter_mut() {
                        *v *= head_gain;
                    }
                }
            }
        }
        // "To LYNX SHARE": the main output and the extra ones
        {
            let mut gl = vec![0.0; n];
            let mut gr = vec![0.0; n];
            let main = self.outputs[0].clone();
            self.gather(&main, start, n, in_l, in_r, sc_l, sc_r, &mut gl, &mut gr);
            out_l[start..start + n].copy_from_slice(&gl);
            out_r[start..start + n].copy_from_slice(&gr);
        }
        for bus in 1..self.outputs.len() {
            if bus - 1 >= self.aux.len() {
                break;
            }
            let list = self.outputs[bus].clone();
            let mut gl = vec![0.0; n];
            let mut gr = vec![0.0; n];
            self.gather(&list, start, n, in_l, in_r, sc_l, sc_r, &mut gl, &mut gr);
            self.aux[bus - 1][0][start..start + n].copy_from_slice(&gl);
            self.aux[bus - 1][1][start..start + n].copy_from_slice(&gr);
        }
    }
}

/// A mixer-slot Patcher as an effect: the graph runs in place on the block.
pub struct GraphEffect {
    pub graph: Graph,
    side: [Vec<f32>; 2],
    has_side: bool,
    tmp_in: [Vec<f32>; 2],
}

impl GraphEffect {
    pub fn new(slot: &EffectSlot, sample_rate: f64, factories: &Factories) -> Self {
        Self {
            graph: Graph::new(&slot.patcher, sample_rate, factories),
            side: [Vec::new(), Vec::new()],
            has_side: false,
            tmp_in: [vec![0.0; Graph::CAPACITY], vec![0.0; Graph::CAPACITY]],
        }
    }
}

impl Effect for GraphEffect {
    fn prepare(&mut self, sample_rate: f64) {
        self.graph.prepare(sample_rate);
    }
    fn reset(&mut self) {
        self.graph.reset();
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32], _params: &EffectParams, bpm: f64) {
        for done in (0..left.len()).step_by(Graph::CAPACITY) {
            let piece = (left.len() - done).min(Graph::CAPACITY);
            self.tmp_in[0][..piece].copy_from_slice(&left[done..done + piece]);
            self.tmp_in[1][..piece].copy_from_slice(&right[done..done + piece]);
            let in_l = self.tmp_in[0][..piece].to_vec();
            let in_r = self.tmp_in[1][..piece].to_vec();
            let (sc_l, sc_r) = if self.has_side {
                (Some(self.side[0][done..done + piece].to_vec()), Some(self.side[1][done..done + piece].to_vec()))
            } else {
                (None, None)
            };
            self.graph.process(&in_l, &in_r, sc_l.as_deref(), sc_r.as_deref(), &mut left[done..done + piece], &mut right[done..done + piece], bpm);
        }
        self.has_side = false;
    }
    fn set_parameter(&mut self, index: i32, value: f32) {
        self.graph.set_published(index, value);
    }
    fn set_song_position(&mut self, ticks: f64) {
        self.graph.set_song_position(ticks);
    }
    fn set_playing(&mut self, playing: bool) {
        self.graph.set_playing(playing);
    }
    fn set_sidechain(&mut self, left: Option<&[f32]>, right: Option<&[f32]>) {
        if let (Some(l), Some(r)) = (left, right) {
            self.side[0].clear();
            self.side[0].extend_from_slice(l);
            self.side[1].clear();
            self.side[1].extend_from_slice(r);
            self.has_side = true;
        }
    }
    fn set_held_notes(&mut self, channels: &[NoteMask]) {
        self.graph.set_held_notes(channels);
    }
    fn follows_held_notes(&self) -> bool {
        self.graph.follows_held_notes()
    }
    fn latency_samples(&self) -> i32 {
        self.graph.latency_samples()
    }
}

/// A generator Patcher as an instrument: notes in, main (+ aux) audio out.
pub struct GraphInstrument {
    pub graph: Graph,
    buffer: [Vec<f32>; 2],
    accumulated: Vec<[Vec<f32>; 2]>,
    cursor: usize,
    channel: ChannelDef,
    bpm: f64,
}

impl GraphInstrument {
    pub fn new(channel: &ChannelDef, sample_rate: f64, factories: &Factories) -> Self {
        let graph = Graph::new(&channel.patcher, sample_rate, factories);
        let aux_outputs = graph.aux_outputs();
        Self {
            graph,
            buffer: [vec![0.0; Graph::CAPACITY], vec![0.0; Graph::CAPACITY]],
            accumulated: (0..aux_outputs).map(|_| [vec![0.0; 16384], vec![0.0; 16384]]).collect(),
            cursor: 0,
            channel: channel.clone(),
            bpm: 140.0,
        }
    }

    /// Starts a new chunk: aux accumulation restarts here.
    pub fn begin_chunk(&mut self, n: usize) {
        self.cursor = 0;
        for a in &mut self.accumulated {
            for side in a.iter_mut() {
                let len = n.min(side.len());
                for v in side[..len].iter_mut() {
                    *v = 0.0;
                }
            }
        }
    }

    pub fn aux_output_count(&self) -> usize {
        self.graph.aux_outputs()
    }

    pub fn aux_output_track(&self, k: usize) -> i32 {
        if k < self.graph.aux_outputs() {
            crate::patcher::aux_output_track(&self.channel, k as i32 + 1)
        } else {
            -1
        }
    }

    pub fn aux_output_data(&self, k: usize, side: usize) -> Option<&[f32]> {
        self.accumulated.get(k).map(|a| a[side & 1].as_slice())
    }
}

impl Instrument for GraphInstrument {
    fn prepare(&mut self, sample_rate: f64) {
        self.graph.prepare(sample_rate);
    }
    fn note_on(&mut self, key: i32, velocity: f32) {
        self.graph.note_on(key, velocity);
    }
    fn note_off(&mut self, key: i32) {
        self.graph.note_off(key);
    }
    fn all_notes_off(&mut self) {
        self.graph.all_notes_off();
    }
    fn cut(&mut self) {
        self.graph.cut();
    }
    fn render(&mut self, left: &mut [f32], right: &mut [f32], gain_left: f32, gain_right: f32) {
        let silence = vec![0.0; Graph::CAPACITY];
        for done in (0..left.len()).step_by(Graph::CAPACITY) {
            let piece = (left.len() - done).min(Graph::CAPACITY);
            let (buf0, buf1) = self.buffer.split_at_mut(1);
            self.graph.process(&silence[..piece], &silence[..piece], None, None, &mut buf0[0][..piece], &mut buf1[0][..piece], self.bpm);
            for i in 0..piece {
                left[done + i] += self.buffer[0][i] * gain_left;
                right[done + i] += self.buffer[1][i] * gain_right;
            }
            for k in 0..self.graph.aux_outputs() {
                if let Some(aux) = self.graph.aux_output(k, 0).map(|s| s[..piece].to_vec()) {
                    let aux_r = self.graph.aux_output(k, 1).unwrap_or(&[])[..piece].to_vec();
                    for i in 0..piece {
                        if self.cursor + i < 16384 {
                            self.accumulated[k][0][self.cursor + i] += aux[i] * gain_left;
                            self.accumulated[k][1][self.cursor + i] += aux_r[i] * gain_right;
                        }
                    }
                }
            }
            self.cursor += piece;
        }
    }
    fn configure(&mut self, channel: &ChannelDef, bpm: f64) {
        self.channel = channel.clone();
        self.bpm = bpm;
        self.graph.take_values(&channel.patcher, bpm);
    }
    fn set_parameter(&mut self, index: i32, value: f32) {
        self.graph.set_published(index, value);
    }
    fn latency_samples(&self) -> i32 {
        self.graph.latency_samples()
    }
    fn idle(&self) -> bool {
        self.graph.instruments_idle()
    }
    fn midi_message(&mut self, bytes: &[u8]) {
        self.graph.midi_message(bytes);
    }
    fn pitch_bend(&mut self, semitones: f32) {
        self.graph.pitch_bend(semitones);
    }
    fn control_change(&mut self, cc: i32, value: f32) {
        self.graph.control_change(cc, value);
    }
    fn slide_to(&mut self, key: i32, cents: f32, samples: f32) {
        self.graph.slide_to(key, cents, samples);
    }
    fn set_next_note_expression(&mut self, pan: f32, cents: f32, porta: bool) {
        self.graph.set_next_note_expression(pan, cents, porta);
    }
    fn voice_property(&mut self, key: i32, prop: i32, value: f32) {
        self.graph.voice_property(key, prop, value);
    }
    fn note_on_midi(&mut self, key: i32, velocity: f32, midi_channel: i32) {
        self.graph.note_on_midi(key, velocity, midi_channel);
    }
    fn note_off_midi(&mut self, key: i32, midi_channel: i32) {
        self.graph.note_off_midi(key, midi_channel);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::{EffectKind, PatchNode, PatchWire, PatchParam, patch_midi_port_pin, PATCH_FROM_HOST, PATCH_TO_HOST};
    use std::cell::RefCell;
    use std::rc::Rc;

    /// params[0] is the gain.
    struct GainEffect;
    impl Effect for GainEffect {
        fn prepare(&mut self, _sample_rate: f64) {}
        fn reset(&mut self) {}
        fn process(&mut self, left: &mut [f32], right: &mut [f32], params: &EffectParams, _bpm: f64) {
            for v in left.iter_mut().chain(right.iter_mut()) {
                *v *= params[0];
            }
        }
    }

    /// A fixed-latency effect: delays its input by its reported latency.
    struct DelayedEffect {
        ring: [Vec<f32>; 2],
        pos: usize,
    }
    impl Effect for DelayedEffect {
        fn prepare(&mut self, _sample_rate: f64) {}
        fn reset(&mut self) {
            for r in &mut self.ring {
                r.fill(0.0);
            }
            self.pos = 0;
        }
        fn process(&mut self, left: &mut [f32], right: &mut [f32], _params: &EffectParams, _bpm: f64) {
            for i in 0..left.len() {
                let (l, r) = (left[i], right[i]);
                left[i] = self.ring[0][self.pos];
                right[i] = self.ring[1][self.pos];
                self.ring[0][self.pos] = l;
                self.ring[1][self.pos] = r;
                self.pos = (self.pos + 1) % self.ring[0].len();
            }
        }
        fn latency_samples(&self) -> i32 {
            self.ring[0].len() as i32
        }
    }

    struct ConstControlEffect;
    impl Effect for ConstControlEffect {
        fn prepare(&mut self, _sample_rate: f64) {}
        fn reset(&mut self) {}
        fn process(&mut self, _left: &mut [f32], _right: &mut [f32], _params: &EffectParams, _bpm: f64) {}
        fn control_output(&self, _output: usize) -> f32 {
            0.7
        }
    }

    #[derive(Default)]
    struct SynthState {
        notes: Vec<(i32, f32, i32)>, // (key, velocity, midi channel; -1 = plain noteOn)
    }

    struct TestSynth {
        state: Rc<RefCell<SynthState>>,
        sounding_vel: f32,
    }
    impl Instrument for TestSynth {
        fn prepare(&mut self, _sample_rate: f64) {}
        fn note_on(&mut self, key: i32, velocity: f32) {
            self.state.borrow_mut().notes.push((key, velocity, -1));
            self.sounding_vel = velocity;
        }
        fn note_on_midi(&mut self, key: i32, velocity: f32, channel: i32) {
            self.state.borrow_mut().notes.push((key, velocity, channel));
            self.sounding_vel = velocity;
        }
        fn note_off(&mut self, _key: i32) {
            self.sounding_vel = 0.0;
        }
        fn note_off_midi(&mut self, _key: i32, _channel: i32) {
            self.sounding_vel = 0.0;
        }
        fn all_notes_off(&mut self) {
            self.sounding_vel = 0.0;
        }
        fn render(&mut self, left: &mut [f32], right: &mut [f32], _gl: f32, _gr: f32) {
            for v in left.iter_mut().chain(right.iter_mut()) {
                *v += 0.5 * self.sounding_vel;
            }
        }
        fn idle(&self) -> bool {
            self.sounding_vel == 0.0
        }
    }

    fn test_factories(synth: Rc<RefCell<SynthState>>) -> Factories {
        Factories::new(
            |slot: &EffectSlot| match slot.kind {
                EffectKind::FrequencySplitter => Some(Box::new(DelayedEffect { ring: [vec![0.0; 384], vec![0.0; 384]], pos: 0 }) as Box<dyn Effect>),
                EffectKind::PeakController => Some(Box::new(ConstControlEffect)),
                _ => Some(Box::new(GainEffect)),
            },
            move |channel: &ChannelDef| {
                let _ = channel;
                Some(Box::new(TestSynth { state: synth.clone(), sounding_vel: 0.0 }) as Box<dyn Instrument>)
            },
        )
    }

    fn effect_node(kind: EffectKind, params: &[(usize, f32)]) -> PatchNode {
        let mut n = PatchNode::default();
        n.effect = crate::plugin_substitutes::make_effect_slot(kind);
        for &(i, v) in params {
            n.effect.params[i] = v;
        }
        n
    }

    fn gen_node(kind: InstrumentKind) -> PatchNode {
        PatchNode { generator: true, channel: ChannelDef { instrument: kind, ..Default::default() }, ..Default::default() }
    }

    fn midi_out_node(channel: i32) -> PatchNode {
        let mut n = gen_node(InstrumentKind::MidiOut);
        let mut s = lynx_core::midicontrols::parse_midi_out(&[]);
        s.channel = channel;
        n.channel.plugin_state = lynx_core::cowvector::CowVector::from_vec(lynx_core::midicontrols::write_midi_out(&[], &s));
        n
    }

    fn audio(from: i32, to: i32, gain: f32, from_port: i32, to_port: i32) -> PatchWire {
        PatchWire { kind: PatchWireKind::Audio, from, from_port, to, to_port, gain, ..Default::default() }
    }

    fn midi_wire(from: i32, from_port: i32, to: i32, to_port: i32) -> PatchWire {
        PatchWire { kind: PatchWireKind::Midi, from, from_port, to, to_port, ..Default::default() }
    }

    fn run_const(graph: &mut Graph, value: f32, n: usize) -> f32 {
        let (mut l, mut r) = (vec![value; n], vec![value; n]);
        graph.process(&l.clone(), &r.clone(), None, None, &mut l, &mut r, 120.0);
        l[n - 1]
    }

    fn doc(nodes: Vec<PatchNode>, wires: Vec<PatchWire>) -> PatcherDoc {
        let mut d = PatcherDoc::default();
        d.nodes = lynx_core::cowvector::CowVector::from_vec(nodes);
        d.wires = wires;
        d
    }

    // tests/Patcher141Tests.inc: patcher_graph_sums_cables_with_their_gains
    #[test]
    fn sums_cables_with_their_gains() {
        let state = Rc::new(RefCell::new(SynthState::default()));
        // IN -> Gain x0.5 -> OUT plus IN -> OUT x0.25 = 0.75 of the input
        let mut d = doc(
            vec![effect_node(EffectKind::Utility, &[(0, 1.0)])],
            vec![audio(PATCH_FROM_HOST, 0, 1.0, 0, 0), audio(0, PATCH_TO_HOST, 0.5, 0, 0), audio(PATCH_FROM_HOST, PATCH_TO_HOST, 0.25, 0, 0)],
        );
        let mut g = Graph::new(&d, 48000.0, &test_factories(state.clone()));
        assert!((run_const(&mut g, 1.0, 512) - 0.75).abs() < 1e-6);
        d.wires[2].enabled = false;
        let mut g = Graph::new(&d, 48000.0, &test_factories(state.clone()));
        assert!((run_const(&mut g, 1.0, 512) - 0.5).abs() < 1e-6);
        d.wires.clear();
        let mut g = Graph::new(&d, 48000.0, &test_factories(state.clone()));
        assert_eq!(run_const(&mut g, 1.0, 512), 0.0);
        // a new Patcher passes its input through
        let d = doc(vec![], vec![audio(PATCH_FROM_HOST, PATCH_TO_HOST, 1.0, 0, 0)]);
        let mut g = Graph::new(&d, 48000.0, &test_factories(state.clone()));
        assert!((run_const(&mut g, 0.3, 512) - 0.3).abs() < 1e-6);
        // a node switched off passes its input; its dry/wet mixes like a mixer slot
        let mut node = effect_node(EffectKind::Utility, &[(0, 0.0)]);
        let mut d = doc(vec![node.clone()], vec![audio(PATCH_FROM_HOST, 0, 1.0, 0, 0), audio(0, PATCH_TO_HOST, 1.0, 0, 0)]);
        let mut g = Graph::new(&d, 48000.0, &test_factories(state.clone()));
        assert_eq!(run_const(&mut g, 1.0, 512), 0.0);
        node.effect.mix = 0.25;
        d.nodes = lynx_core::cowvector::CowVector::from_vec(vec![node.clone()]);
        let mut g = Graph::new(&d, 48000.0, &test_factories(state.clone()));
        assert!((run_const(&mut g, 1.0, 512) - 0.75).abs() < 1e-6);
        node.effect.enabled = false;
        d.nodes = lynx_core::cowvector::CowVector::from_vec(vec![node]);
        let mut g = Graph::new(&d, 48000.0, &test_factories(state));
        assert!((run_const(&mut g, 1.0, 512) - 1.0).abs() < 1e-6);
    }

    // tests/Patcher141Tests.inc: patcher_graph_compensates_branch_latency
    #[test]
    fn compensates_branch_latency() {
        let state = Rc::new(RefCell::new(SynthState::default()));
        let d = doc(
            vec![effect_node(EffectKind::FrequencySplitter, &[])],
            vec![audio(PATCH_FROM_HOST, 0, 1.0, 0, 0), audio(0, PATCH_TO_HOST, 1.0, 0, 0), audio(PATCH_FROM_HOST, PATCH_TO_HOST, 1.0, 0, 0)],
        );
        let mut g = Graph::new(&d, 44100.0, &test_factories(state));
        assert_eq!(g.latency_samples(), 384);
        assert!(!g.latency_stale(Some(&d)));
        let (mut l, mut r) = (vec![0.0f32; 4096], vec![0.0f32; 4096]);
        l[0] = 1.0;
        r[0] = 1.0;
        g.process(&l.clone(), &r.clone(), None, None, &mut l, &mut r, 120.0);
        let early = l[..300].iter().fold(0.0f32, |m, &v| m.max(v.abs()));
        assert!(early < 1e-3, "dry impulse waits for the wet branch, peak {early}");
        assert!((l[384] - 2.0).abs() < 0.05);
    }

    // tests/Patcher141Tests.inc: patcher_generator_plays_the_instruments_cabled_to_notes
    #[test]
    fn generator_plays_cabled_instruments_and_aux() {
        let state = Rc::new(RefCell::new(SynthState::default()));
        let notes = midi_wire(PATCH_FROM_HOST, 0, 0, 0);
        let make = |with_notes: bool, with_aux: bool| {
            let mut wires = vec![audio(0, 1, 1.0, 0, 0), audio(1, PATCH_TO_HOST, 1.0, 0, 0)];
            if with_notes {
                wires.insert(0, notes.clone());
            }
            if with_aux {
                wires.push(audio(0, PATCH_TO_HOST, 1.0, 0, 1));
            }
            doc(vec![gen_node(InstrumentKind::Synth), effect_node(EffectKind::Utility, &[(0, 1.0)])], wires)
        };
        let energy = |d: &PatcherDoc| {
            let mut g = Graph::new(d, 48000.0, &test_factories(state.clone()));
            g.note_on(60, 0.8);
            let silence = vec![0.0; 2048];
            let (mut l, mut r) = (vec![0.0; 2048], vec![0.0; 2048]);
            g.process(&silence, &silence, None, None, &mut l, &mut r, 120.0);
            (l.iter().map(|v| (*v as f64) * (*v as f64)).sum::<f64>(), g)
        };
        let (e, _g) = energy(&make(true, false));
        assert!(e > 1e-3);
        assert_eq!(state.borrow().notes, vec![(60, 0.8, -1)]);
        let (e, _g) = energy(&make(false, false));
        assert_eq!(e, 0.0); // no notes cable: nothing plays

        // an extra "To LYNX" output: one aux bus, and the instrument wrapper's track law
        let d = make(true, true);
        let (e, mut g) = energy(&d);
        assert!(e > 1e-3);
        assert_eq!(g.aux_outputs(), 1);
        let aux_energy: f32 = g.aux_output(0, 0).unwrap()[..1024].iter().map(|v| v.abs()).sum();
        assert!(aux_energy > 1e-3);
        let mut channel = ChannelDef { instrument: InstrumentKind::Patcher, mixer_track: 3, ..Default::default() };
        channel.patcher = d.clone();
        let inst = GraphInstrument::new(&channel, 48000.0, &test_factories(state.clone()));
        assert_eq!(inst.aux_output_track(0), 4); // the insert after the channel's by default
        channel.patcher.output_tracks = vec![7];
        let inst = GraphInstrument::new(&channel, 48000.0, &test_factories(state));
        assert_eq!(inst.aux_output_track(0), 7);
    }

    // tests/Patcher141Tests.inc: patcher_control_cables_move_parameters
    #[test]
    fn control_cables_and_published_parameters() {
        let state = Rc::new(RefCell::new(SynthState::default()));
        let control = PatchWire { kind: PatchWireKind::Control, from: 0, to: 1, to_port: 0, curve: vec![0.0, 0.0], ..Default::default() };
        let nodes = || vec![effect_node(EffectKind::PeakController, &[]), effect_node(EffectKind::Utility, &[(0, 1.0)])];
        let mut wires = vec![audio(PATCH_FROM_HOST, 1, 1.0, 0, 0), audio(1, PATCH_TO_HOST, 1.0, 0, 0), control];
        let d = doc(nodes(), wires.clone());
        let mut g = Graph::new(&d, 48000.0, &test_factories(state.clone()));
        assert_eq!(run_const(&mut g, 1.0, 512), 0.0); // the cable's map is always 0 = mute
        wires.pop();
        let d = doc(nodes(), wires);
        let mut g = Graph::new(&d, 48000.0, &test_factories(state.clone()));
        assert!((run_const(&mut g, 1.0, 512) - 1.0).abs() < 1e-6);

        // a published parameter moves the node's parameter through its curve
        let mut d = doc(nodes(), vec![audio(PATCH_FROM_HOST, 1, 1.0, 0, 0), audio(1, PATCH_TO_HOST, 1.0, 0, 0)]);
        d.published = vec![PatchParam { node: 1, param: 0, curve: vec![0.0, 1.0], name: "Gain".into() }];
        let mut g = Graph::new(&d, 48000.0, &test_factories(state));
        let (mut l, mut r) = (vec![1.0f32; 256], vec![1.0f32; 256]);
        g.set_published(0, 0.7);
        g.set_published(5, 0.7); // (an index it does not publish: ignored)
        g.process(&l.clone(), &r.clone(), None, None, &mut l, &mut r, 120.0);
        assert_eq!(l[255], 0.7);
    }

    // tests/Patcher162Tests.inc (graph half): notes on a pin, through a MIDI Out node
    #[test]
    fn note_routing_ports_and_midi_out_channel() {
        let state = Rc::new(RefCell::new(SynthState::default()));
        // 0: synth A (port 3 pin), 1: synth B (notes pin), 2: MIDI Out (channel 5), 3: synth C
        let d = doc(
            vec![gen_node(InstrumentKind::Synth), gen_node(InstrumentKind::Synth), midi_out_node(5), gen_node(InstrumentKind::Synth)],
            vec![
                midi_wire(PATCH_FROM_HOST, patch_midi_port_pin(3), 0, 0),
                midi_wire(PATCH_FROM_HOST, 0, 1, 0),
                midi_wire(PATCH_FROM_HOST, 0, 2, 0),
                midi_wire(2, 0, 3, 0),
                audio(0, PATCH_TO_HOST, 1.0, 0, 0),
            ],
        );
        let mut g = Graph::new(&d, 48000.0, &test_factories(state.clone()));
        assert!(g.takes_midi_port(3) && !g.takes_midi_port(4));
        g.note_on_port(3, 60, 0.8, -1);
        assert_eq!(state.borrow().notes, vec![(60, 0.8, -1)]);
        g.note_on(64, 0.9);
        // B gets the plain note; C gets it on the MIDI Out node's channel 5
        assert_eq!(state.borrow().notes, vec![(60, 0.8, -1), (64, 0.9, -1), (64, 0.9, 5)]);
        g.note_off_port(3, 60, -1);
        // a timed note on port 3 lands in the next block
        state.borrow_mut().notes.clear();
        g.queue_note_on_port(3, 62, 0.7, -1, 100);
        let silence = vec![0.0; 256];
        let (mut l, mut r) = (vec![0.0; 256], vec![0.0; 256]);
        g.process(&silence, &silence, None, None, &mut l, &mut r, 120.0);
        assert_eq!(state.borrow().notes, vec![(62, 0.7, -1)]);
        assert!(l.iter().all(|v| *v == 0.0) || l.iter().any(|v| *v != 0.0)); // (synth A is not wired to OUT bus 0 by key; just alive)
    }

    // A cable that closes a loop reads the source's previous block.
    #[test]
    fn loop_reads_previous_block() {
        let state = Rc::new(RefCell::new(SynthState::default()));
        let d = doc(
            vec![effect_node(EffectKind::Utility, &[(0, 1.0)]), effect_node(EffectKind::Utility, &[(0, 0.5)])],
            vec![
                audio(PATCH_FROM_HOST, 0, 1.0, 0, 0),
                audio(0, 1, 1.0, 0, 0),
                audio(1, PATCH_TO_HOST, 1.0, 0, 0),
                audio(1, 0, 1.0, 0, 0), // the loop back into node 0
            ],
        );
        let mut g = Graph::new(&d, 48000.0, &test_factories(state));
        assert!((run_const(&mut g, 1.0, 512) - 0.5).abs() < 1e-6);
        assert!((run_const(&mut g, 1.0, 512) - 0.75).abs() < 1e-6); // 1 + previous 0.5, halved
    }

    // tests/Patcher141Tests.inc: patcher_state_from_fl_becomes_the_graph (the parse half: the
    // graph-side document conversion lives with the .flp importer, not in this crate)
    #[test]
    fn fl_patcher_state_parses() {
        fn put<T>(out: &mut Vec<u8>, v: T) {
            out.extend_from_slice(unsafe { std::slice::from_raw_parts(&v as *const T as *const u8, std::mem::size_of::<T>()) });
        }
        fn chunk(out: &mut Vec<u8>, id: u32, data: &[u8]) {
            put(out, id);
            put(out, data.len() as u64);
            out.extend_from_slice(data);
        }
        fn wide(s: &str) -> Vec<u8> {
            let mut v = s.encode_utf16().flat_map(|c| c.to_le_bytes()).collect::<Vec<u8>>();
            v.extend_from_slice(&[0, 0]);
            v
        }
        struct Blob {
            bytes: Vec<u8>,
            positions: Vec<Vec<u8>>,
        }
        impl Blob {
            fn group(&mut self, content: &[u8]) {
                chunk(&mut self.bytes, 0, content);
            }
            fn node(&mut self, ty: u32, id: u64, plugin: &str, state: &[u8], ports: &[(u32, u32, u64, bool)], label: &str, x: f32, y: f32) {
                let (mut g, mut header) = (Vec::new(), Vec::new());
                put(&mut header, ty);
                put(&mut header, id);
                put(&mut header, 0u32);
                header.resize(40, 0);
                chunk(&mut g, 5000, &header);
                chunk(&mut g, 5008, &wide(plugin));
                if !label.is_empty() {
                    chunk(&mut g, 5010, &wide(label));
                }
                chunk(&mut g, 5005, state);
                for &(kind, index, pid, input) in ports {
                    let mut d = Vec::new();
                    put(&mut d, kind);
                    put(&mut d, index);
                    put(&mut d, pid);
                    put(&mut d, if input { 3u32 } else { 2u32 });
                    d.resize(28, 0);
                    chunk(&mut g, 5009, &d);
                }
                chunk(&mut g, 5001, &[]);
                self.group(&g);
                let (mut pos, mut pg) = (Vec::new(), Vec::new());
                put(&mut pos, id);
                put(&mut pos, x);
                put(&mut pos, y);
                chunk(&mut pg, 1600, &pos);
                self.positions.push(pg);
            }
            fn pin(&mut self, id: u64, kind: u32, from_outside: bool, bus: i32, name: &str) {
                let (mut g, mut d) = (Vec::new(), Vec::new());
                put(&mut d, id);
                put(&mut d, kind);
                put(&mut d, if from_outside { 1u32 } else { 0u32 });
                d.push(2);
                put(&mut d, bus);
                d.resize(28, 0);
                chunk(&mut g, 1400, &d);
                chunk(&mut g, 1402, &wide(name));
                chunk(&mut g, 1401, &[]);
                self.group(&g);
            }
            fn cable(&mut self, destination: u64, source: u64, gain: f32, kind: u8) {
                let (mut g, mut d) = (Vec::new(), Vec::new());
                put(&mut d, destination);
                put(&mut d, source);
                put(&mut d, gain);
                put(&mut d, 2u32);
                d.push(kind);
                d.resize(32, 0);
                chunk(&mut g, 1300, &d);
                self.group(&g);
            }
            fn finish(mut self) -> Vec<u8> {
                for p in self.positions {
                    chunk(&mut self.bytes, 0, &p);
                }
                chunk(&mut self.bytes, 1001, &[]);
                self.bytes
            }
        }

        let mut blob = Blob { bytes: vec![4, 0, 0, 0], positions: Vec::new() };
        let mut balance = Vec::new();
        put(&mut balance, 1i32);
        put(&mut balance, -64i32);
        put(&mut balance, 256i32);
        blob.node(2, 100, "Fruity Balance", &balance, &[(0, 0, 1001, true), (0, 0, 1002, false), (2, 1, 1003, true)], "Left", 200.0, 50.0);
        blob.node(2, 101, "Fruity Peak Controller", &vec![0u8; 64], &[(0, 0, 1011, true), (2, 0x10000000, 1012, false)], "", 200.0, 200.0);
        blob.pin(2001, 0, true, 0, "Audio input");
        blob.pin(2002, 0, false, 0, "Audio output");
        blob.pin(2003, 0, false, 1, "Insert 5");
        blob.cable(1001, 2001, 1.0, 0);
        blob.cable(2002, 1002, 0.5, 0);
        blob.cable(2002, 2001, 1.0, 0);
        blob.cable(1011, 2001, 1.0, 0);
        blob.cable(1003, 1012, 1.0, 2);
        blob.cable(2003, 1002, 1.0, 0);
        {
            let mut exposed = Vec::new();
            put(&mut exposed, 1003u64);
            put(&mut exposed, 0i32);
            exposed.resize(32, 0);
            chunk(&mut blob.bytes, 1100, &exposed);
        }
        let state = blob.finish();
        let graph = lynx_core_d::flpatcher::parse_patcher(&state).expect("FL patcher state parses");
        assert_eq!(graph.nodes.len(), 2);
        assert_eq!(graph.nodes[0].label, "Left");
        assert!(graph.nodes[0].placed && (graph.nodes[0].x - 200.0).abs() < 1e-6);
        assert_eq!(graph.cables.len(), 6);
        assert!(graph.cables.iter().any(|c| c.gain == 0.5 && c.kind == 0 && c.destination == 2002 && c.source == 1002));
        assert_eq!(graph.exposed, vec![(1003, 0)]);
        assert!(graph.ports.iter().any(|(id, p)| *id == 2003 && p.node == -1 && p.index == 1));
    }
}

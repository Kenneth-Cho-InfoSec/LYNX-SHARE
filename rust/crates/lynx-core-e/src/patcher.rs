//! FL's Patcher as a document: node ports, MIDI / parameter pins, cables and the editing helpers.
//! Port of the model half of `core/Patcher.{h,cpp}`; the graph's DSP stays in the dsp crates.
//!
//! Documented boundaries (the C++ helper is not in lynx-core / this crate):
//! - `script::describe` (VfxScript) runs the script's `createDialog` on the Python thread, so a
//!   Script node's control outputs are not counted here (0); every other VFX port rule is ported.
//! - `effectInfo(kind).name` (the effect registry) is not in lynx-core: a built-in node without a
//!   label is named by its `EffectKind` variant.

use lynx_core::song::{
    BusHead, ChannelDef, EffectKind, InstrumentKind, PatchNode, PatchParam, PatchWire, PatchWireKind, PatcherDoc,
    SurfaceControl, PATCH_FROM_HOST, PATCH_MIDI_PORTS, PATCH_SURFACE, PATCH_TO_HOST, is_patch_param_output,
    patch_midi_port_pin, patch_output_param, patch_param_output, patch_pin_midi_port,
};

// The audio inputs / outputs and control outputs a node shows in the editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NodePorts {
    pub audio_ins: i32,
    pub audio_outs: i32,
    pub control_outs: i32,
    pub midi_in: bool,
    pub midi_out: bool, // a MIDI Out node: its notes leave on its MIDI output pin
    pub midi_outs: i32,  // MIDI output pins
}

impl Default for NodePorts {
    fn default() -> Self {
        Self { audio_ins: 1, audio_outs: 1, control_outs: 0, midi_in: false, midi_out: false, midi_outs: 0 }
    }
}

// FrequencySplitter.h: outputLow = 26, outputMid = 27, outputHigh = 28.
const FS_OUTPUT_LOW: usize = 26;
const FS_OUTPUT_MID: usize = 27;
const FS_OUTPUT_HIGH: usize = 28;

// --- VFX (core/Vfx.h/Vfx.cpp, the pure header/count half) -------------------------------------
// The kind/state the header half needs; the processors themselves live in the dsp crates.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VfxKind {
    KeyMapper,
    ColorMapper,
    Envelope,
    KeyboardSplitter,
    LevelScaler,
    Sequencer,
    Script,
}

pub const VFX_KIND_COUNT: usize = 7;
pub const VFX_ALL_KINDS: [VfxKind; VFX_KIND_COUNT] = [
    VfxKind::ColorMapper,
    VfxKind::Envelope,
    VfxKind::KeyMapper,
    VfxKind::KeyboardSplitter,
    VfxKind::LevelScaler,
    VfxKind::Script,
    VfxKind::Sequencer,
];

impl VfxKind {
    pub fn from_index(index: u32) -> Option<Self> {
        match index {
            0 => Some(VfxKind::KeyMapper),
            1 => Some(VfxKind::ColorMapper),
            2 => Some(VfxKind::Envelope),
            3 => Some(VfxKind::KeyboardSplitter),
            4 => Some(VfxKind::LevelScaler),
            5 => Some(VfxKind::Sequencer),
            6 => Some(VfxKind::Script),
            _ => None,
        }
    }
    pub fn index(self) -> u32 {
        self as u32
    }
    // FL's plugin name ("VFX Key Mapper"), which LYNX shows too (Vfx.cpp flName)
    pub fn fl_name(self) -> &'static str {
        match self {
            VfxKind::KeyMapper => "VFX Key Mapper",
            VfxKind::ColorMapper => "VFX Color Mapper",
            VfxKind::Envelope => "VFX Envelope",
            VfxKind::KeyboardSplitter => "VFX Keyboard Splitter",
            VfxKind::LevelScaler => "VFX Level Scaler",
            VfxKind::Sequencer => "VFX Sequencer",
            VfxKind::Script => "VFX Script",
        }
    }
    // How many voice outputs it has, and how many FL shows by default (Vfx.cpp)
    pub fn output_count(self) -> i32 {
        match self {
            VfxKind::ColorMapper | VfxKind::KeyboardSplitter | VfxKind::Script => 16,
            _ => 1,
        }
    }
    pub fn outputs_shown(self) -> i32 {
        match self {
            VfxKind::ColorMapper | VfxKind::KeyboardSplitter => 4,
            _ => 1,
        }
    }
    pub fn output_name(self, output: i32) -> String {
        match self {
            VfxKind::ColorMapper => format!("Voice {}", output + 1),
            VfxKind::KeyboardSplitter => format!("Zone {}", output + 1),
            VfxKind::Script => format!("Voice output {}", output + 1), // (FL's pin names)
            _ => "Voice output".to_string(),
        }
    }
}

pub fn vfx_kind_of_fl_name(name: &str) -> Option<VfxKind> {
    VFX_ALL_KINDS.into_iter().find(|&k| k.fl_name().eq_ignore_ascii_case(name))
}

// LYNX's channel state: "LVFX", the kind, the output MIDI port, the editor tag, then FL's state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VfxState {
    pub kind: VfxKind,
    pub port: i32,
    pub tag: u32,
    pub fl: Vec<u8>,
}

const VFX_LYNX_MAGIC: u32 = 0x5846_564c; // "LVFX" (Vfx.cpp)

pub fn vfx_read_state(plugin_state: &[u8]) -> Option<VfxState> {
    if plugin_state.len() < 16 {
        return None;
    }
    let u32_at = |i: usize| u32::from_le_bytes(plugin_state[i..i + 4].try_into().unwrap());
    if u32_at(0) != VFX_LYNX_MAGIC {
        return None;
    }
    let kind = VfxKind::from_index(u32_at(4))?;
    let port = (u32_at(8) as i32).clamp(0, 255);
    Some(VfxState { kind, port, tag: u32_at(12), fl: plugin_state[16..].to_vec() })
}

pub fn vfx_write_state(state: &VfxState) -> Vec<u8> {
    let mut out = Vec::with_capacity(16 + state.fl.len());
    out.extend_from_slice(&VFX_LYNX_MAGIC.to_le_bytes());
    out.extend_from_slice(&state.kind.index().to_le_bytes());
    out.extend_from_slice(&state.port.to_le_bytes());
    out.extend_from_slice(&state.tag.to_le_bytes());
    out.extend_from_slice(&state.fl);
    out
}

pub fn vfx_kind_of(channel: &ChannelDef) -> Option<VfxKind> {
    if channel.instrument != InstrumentKind::Vfx {
        return None;
    }
    vfx_read_state(channel.plugin_state.as_slice()).map(|s| s.kind)
}

// XyController.h: X-Y has 2 axes, X-Y-Z 3.
fn xy_axes(kind: EffectKind) -> i32 {
    match kind {
        EffectKind::XyController => 2,
        EffectKind::XyzController => 3,
        _ => 0,
    }
}

// A node's audio output bus `bus` >= 1 that FL's splitting plugins provide.
pub fn bus_head_of(node: &PatchNode, bus: i32) -> Option<BusHead> {
    if bus <= 0 || node.generator {
        return None;
    }
    if let Some(h) = node.bus_heads.iter().find(|h| h.bus == bus) {
        return Some(h.clone());
    }
    if node.effect.kind == EffectKind::FrequencySplitter && bus <= 3 {
        // LYNX's own: band sends 1 low, 2 mid, 3 high
        let mut slot = node.effect.clone();
        slot.params[FS_OUTPUT_LOW] = if bus == 1 { 1.0 } else { 0.0 };
        slot.params[FS_OUTPUT_MID] = if bus == 2 { 1.0 } else { 0.0 };
        slot.params[FS_OUTPUT_HIGH] = if bus == 3 { 1.0 } else { 0.0 };
        return Some(BusHead { bus, head: Some(slot), gain: 1.0 });
    }
    None
}

pub fn node_ports(node: &PatchNode) -> NodePorts {
    let mut p = NodePorts::default();
    if node.generator {
        p.audio_ins = 0;
        p.midi_in = true;
        if node.channel.instrument == InstrumentKind::Controller {
            // Envelope Controller: 8 outputs; Keyboard Controller: 1 (Patcher.cpp nodePorts)
            p.control_outs = if lynx_core_d::flsytrus::parse_keyboard_controller(&node.channel.controller_state).is_some() { 1 } else { 8 };
        }
        if node.channel.instrument == InstrumentKind::Dashboard {
            // one per control (an XY pad: two)
            p.control_outs = lynx_core::song::controlsurface::first_output(
                &node.channel.patcher.surface,
                node.channel.patcher.surface.len() as i32,
            );
        }
        if matches!(
            node.channel.instrument,
            InstrumentKind::Controller | InstrumentKind::MidiOut | InstrumentKind::Dashboard | InstrumentKind::Layer
        ) {
            p.audio_outs = 0; // (no sound of their own)
        }
        p.midi_out = matches!(
            node.channel.instrument,
            InstrumentKind::MidiOut | InstrumentKind::Plugin | InstrumentKind::Layer
        );
        p.midi_outs = if p.midi_out { 1 } else { 0 };
        if let Some(kind) = vfx_kind_of(&node.channel) {
            // a VFX node: voices in, voices out (Patcher.cpp nodePorts, round 164b);
            // a Script node's control outputs need script::describe (Python thread): left 0
            p.audio_outs = 0;
            p.midi_out = true;
            p.midi_outs = kind.output_count();
        }
        if node.channel.instrument == InstrumentKind::Patcher {
            p.audio_outs = 1 + node.channel.patcher.output_tracks.len() as i32;
        }
        return p;
    }
    p.audio_ins = 2; // main + side-chain
    p.midi_in = node.effect.kind == EffectKind::Plugin;
    let mut highest = 0;
    for h in &node.bus_heads {
        highest = highest.max(h.bus);
    }
    if node.effect.kind == EffectKind::FrequencySplitter {
        highest = highest.max(3);
    }
    p.audio_outs = 1 + highest;
    p.control_outs = match node.effect.kind {
        EffectKind::PeakController => 3,
        EffectKind::FormulaController => 1,
        EffectKind::ControlSurface => lynx_core::song::controlsurface::first_output(
            &node.effect.patcher.surface,
            node.effect.patcher.surface.len() as i32,
        ),
        kind => xy_axes(kind),
    };
    p
}

fn same_effect_setup(a: &lynx_core::song::EffectSlot, b: &lynx_core::song::EffectSlot) -> bool {
    if a.kind != b.kind || a.plugin.id != b.plugin.id || a.state != b.state || a.sample_path != b.sample_path || a.plugin != b.plugin {
        return false;
    }
    if a.kind == EffectKind::Parallel {
        return a == b; // its children are built in
    }
    if a.kind == EffectKind::Patcher {
        return same_structure(&a.patcher, &b.patcher);
    }
    // HardwareInsert.h: roundTrip = 8; its round trip is its latency (Patcher.cpp sameEffectSetup)
    if a.kind == EffectKind::HardwareInsert {
        return a.params[8] == b.params[8];
    }
    // LynxVerbs.h atrium::reaLaw = paramCount(23) + 1 = 24; atriumDense = params[reaLaw] >= 0.5
    if a.kind == EffectKind::Atrium {
        return (a.params[24] >= 0.5) == (b.params[24] >= 0.5);
    }
    true
}

fn same_instrument_setup(a: &ChannelDef, b: &ChannelDef) -> bool {
    if a.instrument == InstrumentKind::Vfx || b.instrument == InstrumentKind::Vfx {
        // a VFX node takes new settings while it runs: only its kind is structure (Patcher.cpp)
        return a.instrument == b.instrument && vfx_kind_of(a) == vfx_kind_of(b);
    }
    if a.instrument != b.instrument {
        return false;
    }
    if a.key_low != b.key_low || a.key_high != b.key_high {
        return false;
    }
    match a.instrument {
        InstrumentKind::Plugin => a.plugin.id == b.plugin.id && a.plugin == b.plugin && a.plugin_state == b.plugin_state,
        InstrumentKind::Patcher => same_structure(&a.patcher, &b.patcher),
        InstrumentKind::MidiOut => a.plugin_state == b.plugin_state,
        InstrumentKind::Layer => {
            a.layer == b.layer
                && a.volume == b.volume
                && a.pan == b.pan
                && a.sampler.pitch == b.sampler.pitch
                && a.misc.root_note == b.misc.root_note
        }
        // a Keyboard Controller has 1 output, an Envelope Controller 8 (Patcher.cpp sameInstrumentSetup)
        InstrumentKind::Controller => {
            lynx_core_d::flsytrus::parse_keyboard_controller(&a.controller_state).is_some()
                == lynx_core_d::flsytrus::parse_keyboard_controller(&b.controller_state).is_some()
        }
        InstrumentKind::Sampler | InstrumentKind::AudioClip | InstrumentKind::Flkeys => {
            a.sample_path == b.sample_path
                && a.zones == b.zones
                && a.model_params == b.model_params
                && a.sampler.keep_pitch == b.sampler.keep_pitch
                && (!a.sampler.keep_pitch
                    || (a.sampler.stretch_beats == b.sampler.stretch_beats
                        && a.sampler.stretch_method == b.sampler.stretch_method
                        && a.sampler.stretch_pitch == b.sampler.stretch_pitch
                        && a.sampler.warp == b.sampler.warp
                        && a.sampler.warp_modes == b.sampler.warp_modes))
        }
        InstrumentKind::Granulizer | InstrumentKind::Wavetraveller | InstrumentKind::Soundfont => {
            a.sample_path == b.sample_path
        }
        InstrumentKind::Fruityslicer => a.sample_path == b.sample_path && a.plugin_state == b.plugin_state,
        InstrumentKind::Slicex => a.sample_path == b.sample_path && a.zones == b.zones,
        InstrumentKind::Directwave => a.zones == b.zones && a.model_params == b.model_params && a.plugin_state == b.plugin_state,
        InstrumentKind::Fpc => a.zones == b.zones && a.plugin_state == b.plugin_state,
        InstrumentKind::Dashboard => {
            a.patcher.surface.len() == b.patcher.surface.len()
                && a.patcher.surface.iter().zip(&b.patcher.surface).all(|(x, y)| x.kind == y.kind)
        }
        _ => true,
    }
}

// Whether two documents have the same structure (nodes, their plugins / states and the cables): a
// running graph built for `a` can take `b`'s values without being built again.
pub fn same_structure(a: &PatcherDoc, b: &PatcherDoc) -> bool {
    if a.nodes.size() != b.nodes.size()
        || a.wires.len() != b.wires.len()
        || a.output_tracks != b.output_tracks
        || a.published != b.published
    {
        return false;
    }
    // the Surface's controls: their outputs are structure, their values are not
    if a.surface.len() != b.surface.len() {
        return false;
    }
    for i in 0..a.surface.len() {
        if a.surface[i].kind != b.surface[i].kind {
            return false;
        }
    }
    for i in 0..a.nodes.size() {
        let x = &a.nodes[i];
        let y = &b.nodes[i];
        if x.generator != y.generator || x.bus_heads.len() != y.bus_heads.len() {
            return false;
        }
        if if x.generator { !same_instrument_setup(&x.channel, &y.channel) } else { !same_effect_setup(&x.effect, &y.effect) } {
            return false;
        }
        for h in 0..x.bus_heads.len() {
            let (xh, yh) = (&x.bus_heads[h], &y.bus_heads[h]);
            if xh.bus != yh.bus
                || xh.head.is_some() != yh.head.is_some()
                || (xh.head.is_some() && !same_effect_setup(xh.head.as_ref().unwrap(), yh.head.as_ref().unwrap()))
            {
                return false;
            }
        }
    }
    for i in 0..a.wires.len() {
        let (x, y) = (&a.wires[i], &b.wires[i]);
        if x.kind != y.kind
            || x.from != y.from
            || x.from_port != y.from_port
            || x.to != y.to
            || x.to_port != y.to_port
            || x.curve != y.curve
            || (x.kind != PatchWireKind::Audio && x.enabled != y.enabled)
            || x.zone != y.zone
        {
            return false;
        }
    }
    a.zones == b.zones // (rack chains' note filters)
}

// A Layer node's children: the generator nodes its Children pin reaches (through MIDI Out nodes),
// Layers left out, in node order.
pub fn layer_children(doc: &PatcherDoc, node: i32) -> Vec<i32> {
    let mut out = Vec::new();
    let count = doc.nodes.size() as i32;
    if node < 0 || node >= count {
        return out;
    }
    let mut seen = vec![false; count as usize];
    seen[node as usize] = true;
    let mut todo = vec![node];
    while let Some(source) = todo.pop() {
        for w in &doc.wires {
            if w.kind != PatchWireKind::Midi
                || !w.enabled
                || w.from != source
                || w.from_port != 0
                || w.to < 0
                || w.to >= count
                || seen[w.to as usize]
            {
                continue;
            }
            seen[w.to as usize] = true;
            let target = &doc.nodes[w.to as usize];
            if !target.generator || target.channel.instrument == InstrumentKind::Layer {
                continue;
            }
            if target.channel.instrument == InstrumentKind::MidiOut {
                todo.push(w.to);
            } else {
                out.push(w.to);
            }
        }
    }
    out.sort_unstable();
    out
}

// The samples per piece of the graph's process loop (longer blocks are split).
pub const GRAPH_CAPACITY: i32 = 2048;

// Whether a Patcher holds a Hardware Insert, also inside nested Patchers: its insert / channel then runs
// on the audio thread.
pub fn uses_hardware_io(doc: &PatcherDoc) -> bool {
    doc.nodes.iter().any(|n| {
        !n.generator
            && (n.effect.kind == EffectKind::HardwareInsert
                || (n.effect.kind == EffectKind::Patcher && uses_hardware_io(&n.effect.patcher)))
    })
}

// The mixer insert that extra output k (1...) of a generator Patcher feeds.
pub fn aux_output_track(channel: &ChannelDef, k: i32) -> i32 {
    if k <= 0 {
        return channel.mixer_track;
    }
    if k as usize <= channel.patcher.output_tracks.len() {
        let t = channel.patcher.output_tracks[k as usize - 1];
        if t >= 0 {
            return t;
        }
    }
    (channel.mixer_track + k).min(lynx_core::song::MAX_MIXER_TRACKS - 1)
}

// --- Editing helpers ---------------------------------------------------------------------

pub fn add_node(doc: &mut PatcherDoc, node: PatchNode) -> i32 {
    doc.nodes.push(node);
    doc.nodes.size() as i32 - 1
}

// Removing a node: its cables go, later indices shift down, and its published parameters are
// freed (their indices stay).
pub fn remove_node(doc: &mut PatcherDoc, node: i32) {
    if node < 0 || node >= doc.nodes.size() as i32 {
        return;
    }
    doc.nodes.remove(node as usize);
    doc.wires.retain(|w| w.from != node && w.to != node);
    for w in &mut doc.wires {
        if w.from > node {
            w.from -= 1;
        }
        if w.to > node {
            w.to -= 1;
        }
    }
    for p in &mut doc.published {
        if p.node == node {
            *p = PatchParam::default();
        } else if p.node > node {
            p.node -= 1;
        }
    }
}

fn insert_sorted(v: &mut Vec<i32>, x: i32) {
    if !v.contains(&x) {
        let at = v.partition_point(|&e| e < x);
        v.insert(at, x);
    }
}

pub fn shown_param_inputs(doc: &PatcherDoc, node: i32) -> Vec<i32> {
    if node < 0 || node >= doc.nodes.size() as i32 {
        return Vec::new();
    }
    let mut shown = doc.nodes[node as usize].param_ins.clone();
    for w in &doc.wires {
        if w.kind == PatchWireKind::Control && w.to == node && w.to_port >= 0 {
            insert_sorted(&mut shown, w.to_port);
        }
    }
    shown
}

pub fn shown_param_outputs(doc: &PatcherDoc, node: i32) -> Vec<i32> {
    if node < 0 || node >= doc.nodes.size() as i32 {
        return Vec::new();
    }
    let mut shown = doc.nodes[node as usize].param_outs.clone();
    for w in &doc.wires {
        if w.kind == PatchWireKind::Control && w.from == node && is_patch_param_output(w.from_port) {
            insert_sorted(&mut shown, patch_output_param(w.from_port));
        }
    }
    shown
}

// The Patcher parameter that publishes `node`'s parameter `param` (-1: none).
pub fn published_index(doc: &PatcherDoc, node: i32, param: i32) -> i32 {
    for (k, p) in doc.published.iter().enumerate() {
        if p.node == node && p.param == param {
            return k as i32;
        }
    }
    -1
}

pub fn node_name(node: &PatchNode) -> String {
    let blank = |t: &str| t.chars().all(char::is_whitespace);
    if !blank(&node.label) {
        return node.label.clone();
    }
    if node.generator {
        if !blank(&node.channel.plugin.name) {
            return node.channel.plugin.name.clone();
        }
        if !blank(&node.channel.name) {
            return node.channel.name.clone();
        }
        return "Instrument".to_string();
    }
    if node.effect.kind == EffectKind::Plugin {
        if !blank(&node.effect.plugin.name) {
            return node.effect.plugin.name.clone();
        }
        return "Plugin".to_string();
    }
    // effectInfo(kind).name lives in the effect registry (not in lynx-core): the variant name is
    // the closest stable label.
    format!("{:?}", node.effect.kind)
}

// Activates / deactivates parameter input `param` of `node`. Activating also publishes it as a
// Patcher parameter; deactivating removes its cables and frees its Patcher parameter.
pub fn set_param_input(doc: &mut PatcherDoc, node: i32, param: i32, on: bool, name: &str) {
    if node < 0 || node >= doc.nodes.size() as i32 || param < 0 {
        return;
    }
    if on {
        insert_sorted(&mut doc.nodes.edit()[node as usize].param_ins, param);
        if published_index(doc, node, param) < 0 {
            let default = format!("{} {}", node_name(&doc.nodes[node as usize]), param + 1);
            doc.published.push(PatchParam {
                node,
                param,
                name: if name.is_empty() { default } else { name.to_string() },
                ..Default::default()
            });
        }
        return;
    }
    doc.nodes.edit()[node as usize].param_ins.retain(|&p| p != param);
    doc.wires.retain(|w| !(w.kind == PatchWireKind::Control && w.to == node && w.to_port == param));
    let k = published_index(doc, node, param);
    if k >= 0 {
        doc.published[k as usize] = PatchParam::default();
        while doc.published.last().is_some_and(|p| p.node < 0) {
            doc.published.pop(); // (trailing free indices are dropped)
        }
    }
}

pub fn set_param_output(doc: &mut PatcherDoc, node: i32, param: i32, on: bool) {
    if node < 0 || node >= doc.nodes.size() as i32 || param < 0 {
        return;
    }
    if on {
        insert_sorted(&mut doc.nodes.edit()[node as usize].param_outs, param);
        return;
    }
    doc.nodes.edit()[node as usize].param_outs.retain(|&p| p != param);
    doc.wires.retain(|w| !(w.kind == PatchWireKind::Control && w.from == node && w.from_port == patch_param_output(param)));
}

// "Deactivate unused": keeps only the parameter ports of that side with a cable.
pub fn deactivate_unused_params(doc: &mut PatcherDoc, node: i32, inputs: bool) {
    if node < 0 || node >= doc.nodes.size() as i32 {
        return;
    }
    let shown = if inputs { shown_param_inputs(doc, node) } else { shown_param_outputs(doc, node) };
    for p in shown {
        let used = doc.wires.iter().any(|w| {
            w.kind == PatchWireKind::Control
                && if inputs {
                    w.to == node && w.to_port == p
                } else {
                    w.from == node && w.from_port == patch_param_output(p)
                }
        });
        if !used {
            if inputs {
                set_param_input(doc, node, p, false, "");
            } else {
                set_param_output(doc, node, p, false);
            }
        }
    }
}

pub fn node_has_cables(doc: &PatcherDoc, node: i32) -> bool {
    doc.wires.iter().any(|w| w.from == node || w.to == node)
}

// FL's node menu > Disconnect: every cable of the node goes (its ports stay active).
pub fn disconnect_node(doc: &mut PatcherDoc, node: i32) {
    doc.wires.retain(|w| w.from != node && w.to != node);
}

pub fn add_surface_control(doc: &mut PatcherDoc, control: SurfaceControl) -> i32 {
    doc.surface.push(control);
    doc.surface.len() as i32 - 1
}

pub fn remove_surface_control(doc: &mut PatcherDoc, index: i32) {
    if index < 0 || index >= doc.surface.len() as i32 {
        return;
    }
    let mut first = 0;
    for i in 0..index {
        first += doc.surface[i as usize].outputs();
    }
    let count = doc.surface[index as usize].outputs();
    doc.surface.remove(index as usize);
    // its cables go; the later controls' outputs move down
    doc.wires
        .retain(|w| !(w.from == PATCH_SURFACE && w.from_port >= first && w.from_port < first + count));
    for w in &mut doc.wires {
        if w.from == PATCH_SURFACE && w.from_port >= first + count {
            w.from_port -= count;
        }
    }
}

pub fn connect(doc: &mut PatcherDoc, wire: &PatchWire) -> bool {
    let count = doc.nodes.size() as i32;
    let valid_from = wire.from == PATCH_FROM_HOST
        || (wire.from >= 0 && wire.from < count)
        || (wire.from == PATCH_SURFACE
            && wire.kind == PatchWireKind::Control
            && wire.from_port >= 0
            && wire.from_port < doc.surface_outputs());
    let valid_to = wire.to == PATCH_TO_HOST || (wire.to >= 0 && wire.to < count);
    if !valid_from || !valid_to || (wire.from == wire.to && wire.from >= 0 && wire.kind != PatchWireKind::Control) {
        return false;
    }
    if wire.kind == PatchWireKind::Control && ((wire.from < 0 && wire.from != PATCH_SURFACE) || wire.to < 0) {
        return false;
    }
    if wire.to >= 0 && doc.nodes[wire.to as usize].generator && wire.kind == PatchWireKind::Audio {
        return false;
    }
    if doc.wires.iter().any(|w| {
        w.kind == wire.kind && w.from == wire.from && w.from_port == wire.from_port && w.to == wire.to && w.to_port == wire.to_port
    }) {
        return false;
    }
    doc.wires.push(wire.clone());
    true
}

// --- MIDI through the I/O nodes ----------------------------------------------------------

fn add_sorted(v: &mut Vec<i32>, x: i32) {
    if !v.contains(&x) {
        let at = v.partition_point(|&e| e < x);
        v.insert(at, x);
    }
}

// The MIDI ports the "From LYNX SHARE" node shows: the activated ones and those with a cable.
pub fn shown_from_midi_ports(doc: &PatcherDoc) -> Vec<i32> {
    let mut ports = Vec::new();
    for &p in &doc.from_midi_ports {
        if p >= 0 && p < PATCH_MIDI_PORTS {
            add_sorted(&mut ports, p);
        }
    }
    for w in &doc.wires {
        if w.kind == PatchWireKind::Midi && w.from == PATCH_FROM_HOST && w.from_port > 0 && patch_pin_midi_port(w.from_port) < PATCH_MIDI_PORTS {
            add_sorted(&mut ports, patch_pin_midi_port(w.from_port));
        }
    }
    ports
}

pub fn shown_to_midi_ports(doc: &PatcherDoc) -> Vec<i32> {
    let mut ports = Vec::new();
    for &p in &doc.to_midi_ports {
        if p >= 0 && p < PATCH_MIDI_PORTS {
            add_sorted(&mut ports, p);
        }
    }
    for w in &doc.wires {
        if w.kind == PatchWireKind::Midi && w.to == PATCH_TO_HOST && w.to_port >= 0 && w.to_port < PATCH_MIDI_PORTS {
            add_sorted(&mut ports, w.to_port);
        }
    }
    ports
}

// The voice outputs a node shows (Patcher.cpp shownMidiOutputs: a VFX node's shown count
// grows to cover its highest cabled output, clamped to its output count).
pub fn shown_midi_outputs(doc: &PatcherDoc, node: i32) -> i32 {
    if node < 0 || node >= doc.nodes.size() as i32 {
        return 0;
    }
    let ports = node_ports(&doc.nodes[node as usize]);
    let Some(kind) = vfx_kind_of(&doc.nodes[node as usize].channel) else {
        return ports.midi_outs;
    };
    let highest = doc
        .wires
        .iter()
        .filter(|w| w.kind == PatchWireKind::Midi && w.from == node)
        .map(|w| w.from_port)
        .max()
        .unwrap_or(-1);
    kind.outputs_shown().max(highest + 2).clamp(1, ports.midi_outs)
}

// The "To LYNX SHARE" MIDI ports a VFX node is cabled to (Patcher.cpp vfxHostPorts).
pub fn vfx_host_ports(doc: &PatcherDoc) -> Vec<i32> {
    let mut ports = Vec::new();
    for w in &doc.wires {
        if w.kind == PatchWireKind::Midi
            && w.enabled
            && w.to == PATCH_TO_HOST
            && w.to_port >= 0
            && w.to_port < PATCH_MIDI_PORTS
            && w.from >= 0
            && w.from < doc.nodes.size() as i32
            && doc.nodes[w.from as usize].generator
            && vfx_kind_of(&doc.nodes[w.from as usize].channel).is_some()
        {
            add_sorted(&mut ports, w.to_port);
        }
    }
    ports
}

pub fn from_notes_shown(doc: &PatcherDoc, generator: bool) -> bool {
    if doc
        .wires
        .iter()
        .any(|w| w.kind == PatchWireKind::Midi && w.from == PATCH_FROM_HOST && w.from_port == 0)
    {
        return true;
    }
    generator && !doc.from_notes_hidden // (a mixer slot has no notes of its own)
}

// The MIDI ports whose "From LYNX SHARE" pin has an active cable.
pub fn midi_input_ports(doc: &PatcherDoc) -> Vec<i32> {
    let mut ports = Vec::new();
    for w in &doc.wires {
        if w.kind == PatchWireKind::Midi
            && w.enabled
            && w.from == PATCH_FROM_HOST
            && w.from_port > 0
            && patch_pin_midi_port(w.from_port) < PATCH_MIDI_PORTS
        {
            add_sorted(&mut ports, patch_pin_midi_port(w.from_port));
        }
    }
    ports
}

// Where what enters on "From LYNX SHARE" pin `from_pin` leaves on "To LYNX SHARE" MIDI ports,
// directly or through MIDI Out nodes (which set the MIDI channel; -1 = unchanged).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MidiPortRoute {
    pub port: i32,
    pub midi_channel: i32,
}

pub fn midi_outputs_of(doc: &PatcherDoc, from_pin: i32) -> Vec<MidiPortRoute> {
    let mut out = Vec::new();
    let count = doc.nodes.size() as i32;
    let mut seen = vec![false; count as usize];
    let mut todo = vec![(PATCH_FROM_HOST, from_pin, -1)];
    while let Some((from, pin, channel)) = todo.pop() {
        for w in &doc.wires {
            if w.kind != PatchWireKind::Midi || !w.enabled || w.from != from || w.from_port != pin {
                continue;
            }
            if w.to == PATCH_TO_HOST {
                let r = MidiPortRoute { port: w.to_port, midi_channel: channel };
                if w.to_port >= 0 && w.to_port < PATCH_MIDI_PORTS && !out.contains(&r) {
                    out.push(r);
                }
            } else if w.to >= 0 && w.to < count && !seen[w.to as usize] {
                let node = &doc.nodes[w.to as usize];
                if node.generator && node.channel.instrument == InstrumentKind::MidiOut {
                    seen[w.to as usize] = true;
                    todo.push((w.to, 0, lynx_core::midicontrols::parse_midi_out(node.channel.plugin_state.vec()).channel));
                }
            }
        }
    }
    out
}

// Pin menu helpers (FL's Events submenu): "Deactivate unused" keeps only the pins with a cable.
pub fn deactivate_unused_midi_pins(doc: &mut PatcherDoc, from_node: bool) {
    let used = |doc: &PatcherDoc, pin: i32| {
        doc.wires.iter().any(|w| {
            w.kind == PatchWireKind::Midi
                && if from_node {
                    w.from == PATCH_FROM_HOST && w.from_port == pin
                } else {
                    w.to == PATCH_TO_HOST && w.to_port == pin
                }
        })
    };
    if from_node {
        let kept: Vec<i32> = doc.from_midi_ports.iter().copied().filter(|&p| used(doc, patch_midi_port_pin(p))).collect();
        doc.from_midi_ports = kept;
        doc.from_notes_hidden = !used(doc, 0);
    } else {
        let kept: Vec<i32> = doc.to_midi_ports.iter().copied().filter(|&p| used(doc, p)).collect();
        doc.to_midi_ports = kept;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::{EffectSlot, patch_param_output};

    fn midi(from: i32, from_port: i32, to: i32, to_port: i32) -> PatchWire {
        PatchWire { kind: PatchWireKind::Midi, from, from_port, to, to_port, ..Default::default() }
    }

    fn generator_node(kind: InstrumentKind) -> PatchNode {
        PatchNode { generator: true, channel: ChannelDef { instrument: kind, ..Default::default() }, ..Default::default() }
    }

    fn midi_out_node(midi_channel: i32, port: i32) -> PatchNode {
        let mut n = generator_node(InstrumentKind::MidiOut);
        let mut s = lynx_core::midicontrols::parse_midi_out(&[]);
        s.channel = midi_channel;
        s.port = port;
        let bytes = lynx_core::midicontrols::write_midi_out(&[], &s);
        n.channel.plugin_state = lynx_core::cowvector::CowVector::from_vec(bytes);
        n
    }

    // tests/Patcher162Tests.inc: patcher_from_lynx_midi_port_pins_take_only_their_port (the pin mapping half)
    #[test]
    fn patcher_from_lynx_midi_port_pins_take_only_their_port() {
        let mut doc = PatcherDoc::default();
        doc.nodes.push(generator_node(InstrumentKind::Synth));
        doc.wires = vec![
            midi(PATCH_FROM_HOST, patch_midi_port_pin(3), 0, 0),
            PatchWire { kind: PatchWireKind::Audio, from: 0, to: PATCH_TO_HOST, ..Default::default() },
        ];
        assert_eq!(midi_input_ports(&doc), vec![3]);
    }

    // tests/Patcher162Tests.inc: patcher_midi_out_node_routes_notes_to_ports_with_its_channel
    #[test]
    fn patcher_midi_out_node_routes_notes_to_ports_with_its_channel() {
        let mut doc = PatcherDoc::default();
        doc.nodes.push(midi_out_node(5, 0));
        doc.wires = vec![
            midi(PATCH_FROM_HOST, 0, 0, 0),
            midi(0, 0, PATCH_TO_HOST, 7),
            midi(PATCH_FROM_HOST, 0, PATCH_TO_HOST, 2),
        ];
        let routes = midi_outputs_of(&doc, 0);
        assert_eq!(routes.len(), 2);
        assert!(routes.contains(&MidiPortRoute { port: 7, midi_channel: 5 }));
        assert!(routes.contains(&MidiPortRoute { port: 2, midi_channel: -1 }));
        // a MIDI Out node has a notes input and a MIDI output, no audio
        let ports = node_ports(&doc.nodes[0]);
        assert!(ports.midi_in && ports.midi_out && ports.audio_outs == 0 && ports.control_outs == 0);
        // a disabled cable passes nothing
        doc.wires[1].enabled = false;
        assert_eq!(midi_outputs_of(&doc, 0).len(), 1);
        // MIDI cables can't loop on a node
        assert!(!connect(&mut doc, &midi(0, 0, 0, 0)));
    }

    // tests/Patcher162Tests.inc: patcher_io_midi_pins_show_and_deactivate
    #[test]
    fn patcher_io_midi_pins_show_and_deactivate() {
        let mut doc = PatcherDoc::default();
        doc.from_midi_ports = vec![4, 9];
        doc.to_midi_ports = vec![1];
        doc.nodes.push(generator_node(InstrumentKind::Synth));
        doc.wires = vec![
            midi(PATCH_FROM_HOST, patch_midi_port_pin(9), 0, 0),
            midi(PATCH_FROM_HOST, patch_midi_port_pin(12), 0, 0),
            midi(PATCH_FROM_HOST, 0, PATCH_TO_HOST, 3),
        ];
        assert_eq!(shown_from_midi_ports(&doc), vec![4, 9, 12]);
        assert_eq!(shown_to_midi_ports(&doc), vec![1, 3]);
        assert!(from_notes_shown(&doc, false)); // (cabled, even in a mixer slot)
        deactivate_unused_midi_pins(&mut doc, true);
        assert_eq!(doc.from_midi_ports, vec![9]);
        assert!(!doc.from_notes_hidden);
        deactivate_unused_midi_pins(&mut doc, false);
        assert!(doc.to_midi_ports.is_empty());
        let mut empty = PatcherDoc::default();
        assert!(from_notes_shown(&empty, true) && !from_notes_shown(&empty, false));
        empty.from_notes_hidden = true;
        assert!(!from_notes_shown(&empty, true));
    }

    fn plugin_node(name: &str) -> PatchNode {
        let mut n = PatchNode::default();
        n.effect = EffectSlot { kind: EffectKind::Plugin, ..Default::default() };
        n.effect.plugin.name = name.to_string();
        n
    }

    fn control(from: i32, from_port: i32, to: i32, to_port: i32) -> PatchWire {
        PatchWire { kind: PatchWireKind::Control, from, from_port, to, to_port, ..Default::default() }
    }

    // tests/Patcher171bTests.inc: patcher171b_port_editing
    #[test]
    fn patcher171b_port_editing() {
        let mut doc = PatcherDoc::default();
        doc.nodes = lynx_core::cowvector::CowVector::from_vec(vec![plugin_node("A"), plugin_node("B"), plugin_node("C")]);
        set_param_input(&mut doc, 1, 4, true, "B - 5");
        set_param_input(&mut doc, 1, 1, true, "B - 2");
        set_param_input(&mut doc, 2, 0, true, "C - 1");
        set_param_input(&mut doc, 1, 4, true, "again"); // (already active: unchanged)
        assert_eq!(doc.nodes[1].param_ins, vec![1, 4]);
        assert_eq!(doc.published.len(), 3);
        assert_eq!(doc.published[0].name, "B - 5");
        assert!(!connect(&mut doc, &control(PATCH_SURFACE, 0, 1, 4))); // (no Surface control yet)
        doc.surface.push(SurfaceControl::default());
        assert!(connect(&mut doc, &control(PATCH_SURFACE, 0, 1, 4)));
        assert!(connect(&mut doc, &control(0, patch_param_output(7), 2, 0)));
        assert_eq!(shown_param_outputs(&doc, 0), vec![7]); // (shown because cabled)
        assert_eq!(published_index(&doc, 2, 0), 2);

        // Deactivate unused: B's input 1 has no cable (goes), 4 stays
        deactivate_unused_params(&mut doc, 1, true);
        assert_eq!(doc.nodes[1].param_ins, vec![4]);
        assert!(published_index(&doc, 1, 1) < 0);
        assert_eq!(doc.published.len(), 3);
        assert_eq!(doc.published[1].node, -1);
        // deactivating a cabled input removes its cables and frees its Patcher parameter
        set_param_input(&mut doc, 1, 4, false, "");
        assert!(doc.nodes[1].param_ins.is_empty() && shown_param_inputs(&doc, 1).is_empty());
        assert_eq!(doc.published.len(), 3);
        assert_eq!(doc.published[0].node, -1);
        assert_eq!(doc.published[2].node, 2);
        // FL's Disconnect: the node's cables go, its ports stay
        assert!(node_has_cables(&doc, 2));
        disconnect_node(&mut doc, 2);
        assert!(!node_has_cables(&doc, 2));
        assert_eq!(doc.nodes[2].param_ins, vec![0]);
        // removing a node frees its Patcher parameters and shifts the later nodes' down
        remove_node(&mut doc, 0);
        assert_eq!(doc.published.len(), 3);
        assert_eq!(doc.published[2].node, 1);
        assert_eq!(doc.published[2].param, 0);
        remove_node(&mut doc, 1);
        assert!(doc.published.is_empty() || doc.published.iter().all(|p| p.node < 0));
        // the last free index of a deactivated port is dropped
        let mut small = PatcherDoc::default();
        small.nodes.push(plugin_node("A"));
        set_param_input(&mut small, 0, 2, true, "");
        set_param_input(&mut small, 0, 2, false, "");
        assert!(small.published.is_empty() && small.nodes[0].param_ins.is_empty());
        // the ports are part of the document (an undo restores them) but not of the running structure
        let mut with_port = small.clone();
        set_param_output(&mut with_port, 0, 3, true);
        assert!(with_port != small);
        assert_eq!(with_port.nodes[0].param_outs, vec![3]);
        assert!(same_structure(&with_port, &small));
    }

    fn effect_node(kind: EffectKind) -> PatchNode {
        PatchNode { effect: EffectSlot { kind, ..Default::default() }, ..Default::default() }
    }

    // tests/Patcher162Tests.inc: patcher_controller_nodes_have_their_outputs
    // (an Envelope Controller state is not a Keyboard Controller state, so it keeps 8 outputs)
    #[test]
    fn patcher_controller_nodes_have_their_outputs() {
        let mut ec = generator_node(InstrumentKind::Controller);
        ec.channel.controller_state = b"LYEC\x02".to_vec();
        let ports = node_ports(&ec);
        assert_eq!(ports.control_outs, 8);
        assert!(ports.midi_in && ports.audio_outs == 0);
        ec.channel.controller_state = lynx_core_d::flsytrus::default_keyboard_controller();
        assert_eq!(node_ports(&ec).control_outs, 1);
    }

    // tests/Patch165Tests.inc: patch165_round_trip_is_structure_inside_a_patcher (model half:
    // the graph rebuild / latency half needs the DSP factories)
    #[test]
    fn patch165_round_trip_is_structure_inside_a_patcher() {
        let mut a = PatcherDoc::default();
        a.nodes.push(effect_node(EffectKind::HardwareInsert));
        a.nodes[0].effect.params[8] = 300.0 / 65536.0; // hwinsert::roundTripValue(300)
        let mut b = a.clone();
        b.nodes[0].effect.params[9] = 1.0; // ping: a momentary button, taken live
        b.nodes[0].effect.params[0] = 0.3; // send gain: taken live
        assert!(same_structure(&a, &b));
        b.nodes[0].effect.params[8] = 301.0 / 65536.0;
        assert!(!same_structure(&a, &b));
    }

    // tests/Patcher164fTests.inc: patcher164f_engine_edits_keep_the_running_node
    // (an Envelope Controller turned into a Keyboard Controller is built again; values are not)
    #[test]
    fn patcher164f_controller_kind_is_structure() {
        let mut a = PatcherDoc::default();
        let mut ec = generator_node(InstrumentKind::Controller);
        ec.channel.controller_state = b"LYEC\x02".to_vec();
        a.nodes.push(ec);
        let mut b = a.clone();
        b.nodes[0].channel.controller_state = lynx_core_d::flsytrus::default_keyboard_controller();
        assert!(!same_structure(&a, &b));
        let mut c = b.clone();
        c.nodes[0].channel.controller_state[12] = 77; // another key value: same kind, same structure
        assert!(same_structure(&b, &c));
    }

    // tests/Leftovers190nrTests.inc (atriumDense): only the dense switch is structure
    #[test]
    fn atrium_dense_switch_is_structure() {
        let mut a = PatcherDoc::default();
        a.nodes.push(effect_node(EffectKind::Atrium));
        a.nodes[0].effect.params[24] = 0.4; // atrium::reaLaw below the dense threshold
        let mut b = a.clone();
        b.nodes[0].effect.params[24] = 0.6;
        assert!(!same_structure(&a, &b));
        b.nodes[0].effect.params[24] = 1.0;
        b.nodes[0].effect.params[0] = 0.25; // any other parameter is taken live
        assert!(!same_structure(&a, &b)); // (a is light, b is dense)
        a.nodes[0].effect.params[24] = 0.9;
        assert!(same_structure(&a, &b));
    }

    fn vfx_node(kind: VfxKind, fl: &[u8]) -> PatchNode {
        let mut n = generator_node(InstrumentKind::Vfx);
        let s = VfxState { kind, port: 0, tag: 0, fl: fl.to_vec() };
        n.channel.plugin_state = lynx_core::cowvector::CowVector::from_vec(vfx_write_state(&s));
        n
    }

    // tests/Vfx164Tests.inc: vfx_names_and_state_round_trip
    #[test]
    fn vfx_names_and_state_round_trip() {
        for &k in &VFX_ALL_KINDS {
            assert_eq!(vfx_kind_of_fl_name(k.fl_name()), Some(k));
            let s = VfxState { kind: k, port: 7, tag: 0, fl: vec![1, 2, 3] };
            assert_eq!(vfx_read_state(&vfx_write_state(&s)), Some(s));
        }
        assert_eq!(vfx_kind_of_fl_name("vfx key mapper"), Some(VfxKind::KeyMapper));
        assert_eq!(vfx_kind_of_fl_name("Fruity Delay 3"), None);
        assert_eq!(vfx_read_state(&[1, 2, 3, 4, 5]), None);
        // output counts / shown counts / pin names (Vfx.cpp)
        assert_eq!(VfxKind::ColorMapper.output_count(), 16);
        assert_eq!(VfxKind::KeyMapper.output_count(), 1);
        assert_eq!(VfxKind::KeyboardSplitter.outputs_shown(), 4);
        assert_eq!(VfxKind::Script.outputs_shown(), 1);
        assert_eq!(VfxKind::ColorMapper.output_name(1), "Voice 2");
        assert_eq!(VfxKind::KeyboardSplitter.output_name(1), "Zone 2");
        assert_eq!(VfxKind::Script.output_name(1), "Voice output 2");
        assert_eq!(VfxKind::Envelope.output_name(0), "Voice output");
    }

    // tests/Vfx164Tests.inc: vfx_color_mapper_node_splits_colours_over_its_outputs (ports half)
    #[test]
    fn vfx_node_ports_and_shown_outputs() {
        let mut doc = PatcherDoc::default();
        doc.nodes.push(vfx_node(VfxKind::ColorMapper, &[]));
        let ports = node_ports(&doc.nodes[0]);
        assert!(ports.midi_in && ports.midi_out && ports.midi_outs == 16 && ports.audio_outs == 0);
        assert_eq!(shown_midi_outputs(&doc, 0), 4);
        // a cable from output 5 shows at least 7, still clamped to the kind's count
        doc.wires.push(midi(0, 5, PATCH_TO_HOST, 3));
        assert_eq!(shown_midi_outputs(&doc, 0), 7);
        doc.wires[0].from_port = 99;
        assert_eq!(shown_midi_outputs(&doc, 0), 16);
        // a non-VFX channel has no VFX kind, and a VFX-state-less node is an ordinary node
        assert_eq!(vfx_kind_of(&generator_node(InstrumentKind::Vfx).channel), None);
        assert_eq!(vfx_kind_of(&generator_node(InstrumentKind::Synth).channel), None);
        assert_eq!(shown_midi_outputs(&doc, 9), 0);
    }

    // Patcher.cpp vfxHostPorts: enabled cables from a VFX node to "To LYNX SHARE" ports
    #[test]
    fn vfx_host_ports_of() {
        let mut doc = PatcherDoc::default();
        doc.nodes.push(vfx_node(VfxKind::KeyMapper, &[]));
        doc.nodes.push(generator_node(InstrumentKind::Synth));
        let on = |from, to_port| PatchWire { kind: PatchWireKind::Midi, enabled: true, from, to: PATCH_TO_HOST, to_port, ..Default::default() };
        doc.wires = vec![on(0, 3), on(0, 3)];
        doc.wires.push(PatchWire { enabled: false, ..on(0, 5) }); // disabled: out
        doc.wires.push(on(1, 7)); // not a VFX node: out
        doc.wires.push(on(0, PATCH_MIDI_PORTS)); // out of range: out
        assert_eq!(vfx_host_ports(&doc), vec![3]);
    }

    // tests/Vfx164Tests.inc: vfx_node_in_a_patcher_plays_its_instruments (structure half:
    // its kind is structure, its settings are not)
    #[test]
    fn vfx_kind_is_structure_settings_are_not() {
        let mut a = PatcherDoc::default();
        a.nodes.push(vfx_node(VfxKind::KeyMapper, &[1, 2, 3]));
        let mut b = a.clone();
        b.nodes[0] = vfx_node(VfxKind::KeyMapper, &[9, 9]);
        assert!(same_structure(&a, &b));
        b.nodes[0] = vfx_node(VfxKind::Envelope, &[1, 2, 3]);
        assert!(!same_structure(&a, &b));
    }
}

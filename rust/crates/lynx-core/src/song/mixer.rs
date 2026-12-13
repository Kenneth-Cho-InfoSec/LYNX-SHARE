//! Mixer-side value types of the Song model. Port of the mixer / effect / Patcher / rack part of
//! `Song.h`.

use crate::cowvector::CowVector;

use super::channel::ChannelDef;
use super::meter::MAX_MIXER_TRACKS;
use super::project::{OutputMode, OUTPUT_DEFAULT};
use super::values::{FlOrigin, InstanceTag, LostSend, SurfaceControl, TrackEq};
pub use super::values::MixerSend;

// The built-in and hosted effects a mixer slot can hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum EffectKind {
    #[default]
    Eq,
    Compressor,
    Delay,
    Reverb,
    Plugin,
    Limiter,
    Filter,
    Distortion,
    Chorus,
    ParametricEq,
    Utility,
    VolumeGate,
    PeakController,
    PitchShift,
    FreqShift,
    Parallel,
    Lofi,
    Effector,
    Crossover,
    RhythmGain,
    AutoPan,
    Vocoder,
    PitchCorrect,
    Squeeze,
    VintagePhaser,
    Vocodex,
    Maximus,
    FruityLimiter,
    FruityCompressor,
    FruityWaveShaper,
    FruitySoftClipper,
    Reeverb2,
    Reeverb1,
    FruityDelay2,
    FruityDelay3,
    StereoShaper,
    StereoEnhancer,
    TransientProcessor,
    Spreader,
    FruityChorus,
    HyperChorus,
    VintageChorus,
    FruityPanOMatic,
    FruityBalance,
    FruityBloodOverdrive,
    GrossBeat,
    FruityDelayBank,
    FruityMultiband,
    FruityFastDist,
    FruityFlangus,
    FruityFlanger,
    LuxeVerb,
    Convolver,
    Equo,
    FlPitchShifter,
    FrequencySplitter,
    FruityFastLP,
    FruityFreeFilter,
    FruityFilter,
    Hardcore,
    Distructor,
    MultibandDelay,
    LovePhilter,
    Newtone,
    Newtime,
    FacetEq,
    ApexLimiter,
    RidgeStrip,
    GlowLeveler,
    HushDeEsser,
    Aether,
    Ember,
    LynxTune,
    FruityPhaser,
    EpochVerb,
    Atrium,
    FoilPlate,
    Nebula,
    Halo,
    Horizon,
    Echoform,
    SpiralEcho,
    Orbit,
    LatticeMod,
    FruitySend,
    CrestCompressor,
    PrismMultiband,
    SentryGate,
    QuellDenoiser,
    GeminiDoubler,
    FormulaController,
    Patcher,
    VoiceShift,
    Emphasizer,
    FlFrequencyShifter,
    FlLowLifter,
    FlPhaseInverter,
    FlCenter,
    FlBassBoost,
    Fl7BandEq,
    FlDelay1,
    WaveCandy,
    Visualizer,
    XyController,
    XyzController,
    ControlSurface,
    HardwareInsert,
    FruityMute2,
    BigClock,
    Tuner,
    HtmlNotebook,
    Scratcher,
    Transmitter,
    FlEmphasis,
    FlTransporter,
    KilnChannel,
    FretChannel,
    ShellChannel,
    PocketDistortion,
    PocketLimiterClassic,
    PocketLimiter,
    PocketLeveller,
    PocketGate,
    PocketTranceDelay,
    PocketTapeDelay,
    PocketMultiFx,
    StrikeShaper,
    PocketAutoduck,
    PocketChorus,
    PocketSpacer,
    PocketStereoizer,
    PocketWowFlutter,
    PocketPhaser,
    PocketFlanger,
    PocketTremolo,
    PocketWaveshaper,
    PocketCompressor,
    PocketSpreader,
    PocketComb,
    PocketMultiband,
    PocketTapeStop,
    PocketEq,
    PocketGraphicEq,
    PocketFilter,
    PocketReverbClassic,
    PocketReverb2,
    PocketReverb,
    RackMixer,
    Edison,
    AnvilBus,
    Corrode,
    Soundboard,
    Platter,
    Timeprism,
    Harmonia,
    Diptych,
}

pub const LAST_EFFECT_KIND: EffectKind = EffectKind::Diptych;
pub const MAX_EFFECT_PARAMS: usize = 192;
pub const MAX_EFFECT_SLOTS: usize = 25;
pub const FL_EFFECT_SLOTS: usize = 10;

// A branch of a `parallel` container (empty chain = the dry signal, entering the sum at unity).
#[derive(Clone, Debug, PartialEq)]
pub struct EffectBranch {
    pub chain: Vec<EffectSlot>,
    pub gain: f32,
}

impl Default for EffectBranch {
    fn default() -> Self {
        Self { chain: Vec::new(), gain: 1.0 }
    }
}

// Live modulation inside a `parallel` container.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EffectLink {
    pub branch: i32,
    pub source: i32,
    pub target: i32,
    pub param: i32,
    pub curve: Vec<f32>,
}

// One effect slot of a mixer insert.
#[derive(Clone, Debug)]
pub struct EffectSlot {
    pub kind: EffectKind,
    pub enabled: bool,
    pub params: [f32; MAX_EFFECT_PARAMS],
    pub mix: f32,
    pub smart_disable: bool,
    pub plugin: super::channel::PluginRef,
    pub title: String,
    pub sidechain: i32,
    pub sidechain2: i32,
    pub send_tracks: [i32; 2],
    pub branches: Vec<EffectBranch>,
    pub links: Vec<EffectLink>,
    pub state: CowVector<u8>,
    pub engine_rev: i32,
    pub sample_path: String,
    pub substitute_for: super::channel::PluginRef,
    pub preset_name: String,
    pub ab_other: Vec<f32>,
    pub ab_showing_b: bool,
    pub patcher: PatcherDoc,
    pub row: i32,
    pub look: u8,
    pub goal: u8,
    pub goal_amount: f32,
    pub display_view: u8,
    pub lock_state: bool,
    pub ara: bool,
    pub fl_origin: FlOrigin,
    pub instance: InstanceTag,
}

impl Default for EffectSlot {
    fn default() -> Self {
        Self {
            kind: EffectKind::Eq,
            enabled: true,
            params: [0.0; MAX_EFFECT_PARAMS],
            mix: 1.0,
            smart_disable: true,
            plugin: Default::default(),
            title: String::new(),
            sidechain: -1,
            sidechain2: -1,
            send_tracks: [0, 0],
            branches: Vec::new(),
            links: Vec::new(),
            state: CowVector::new(),
            engine_rev: 3,
            sample_path: String::new(),
            substitute_for: Default::default(),
            preset_name: String::new(),
            ab_other: Vec::new(),
            ab_showing_b: false,
            patcher: PatcherDoc::default(),
            row: -1,
            look: 0,
            goal: 0,
            goal_amount: 0.5,
            display_view: 0,
            lock_state: false,
            ara: false,
            fl_origin: FlOrigin::default(),
            instance: InstanceTag::default(),
        }
    }
}

impl EffectSlot {
    pub fn is_substitute(&self) -> bool {
        !self.substitute_for.id.is_empty()
            || self.substitute_for.foreign.format != super::channel::ForeignPluginFormat::None
    }
}

// The C++ comparison skips smartDisable, title and the runtime instance (Song.cpp).
impl PartialEq for EffectSlot {
    fn eq(&self, o: &Self) -> bool {
        if self.kind != o.kind
            || self.enabled != o.enabled
            || self.params != o.params
            || self.mix != o.mix
            || self.plugin != o.plugin
            || self.sidechain != o.sidechain
            || self.sidechain2 != o.sidechain2
            || self.send_tracks != o.send_tracks
            || self.state != o.state
            || self.sample_path != o.sample_path
            || self.substitute_for != o.substitute_for
            || self.preset_name != o.preset_name
            || self.ab_other != o.ab_other
            || self.ab_showing_b != o.ab_showing_b
            || self.branches.len() != o.branches.len()
            || self.links.len() != o.links.len()
            || self.patcher != o.patcher
            || self.row != o.row
            || self.look != o.look
            || self.goal != o.goal
            || self.goal_amount != o.goal_amount
            || self.display_view != o.display_view
            || self.lock_state != o.lock_state
            || self.ara != o.ara
            || self.fl_origin != o.fl_origin
            || self.engine_rev != o.engine_rev
        {
            return false;
        }
        for (a, b) in self.branches.iter().zip(&o.branches) {
            if a.gain != b.gain || a.chain != b.chain {
                return false;
            }
        }
        for (a, b) in self.links.iter().zip(&o.links) {
            if a.branch != b.branch || a.source != b.source || a.target != b.target || a.param != b.param || a.curve != b.curve {
                return false;
            }
        }
        true
    }
}

// A Patcher node: an effect or an instrument, with its place in the editor.
#[derive(Clone, Debug)]
pub struct PatchNode {
    pub generator: bool,
    pub effect: EffectSlot,
    pub channel: ChannelDef,
    pub label: String,
    pub x: f32,
    pub y: f32,
    pub bus_heads: Vec<BusHead>,
    pub param_ins: Vec<i32>,
    pub param_outs: Vec<i32>,
}

impl Default for PatchNode {
    fn default() -> Self {
        Self {
            generator: false,
            effect: EffectSlot::default(),
            channel: ChannelDef::default(),
            label: String::new(),
            x: 0.0,
            y: 0.0,
            bus_heads: Vec::new(),
            param_ins: Vec::new(),
            param_outs: Vec::new(),
        }
    }
}

// Extra audio outputs of a splitting node.
#[derive(Clone, Debug, Default)]
pub struct BusHead {
    pub bus: i32,
    pub head: Option<EffectSlot>,
    pub gain: f32,
}

impl PartialEq for BusHead {
    fn eq(&self, o: &Self) -> bool {
        self.bus == o.bus && self.head == o.head && self.gain == o.gain
    }
}

impl PartialEq for PatchNode {
    fn eq(&self, o: &Self) -> bool {
        self.generator == o.generator
            && self.label == o.label
            && self.x == o.x
            && self.y == o.y
            && self.bus_heads == o.bus_heads
            && self.param_ins == o.param_ins
            && self.param_outs == o.param_outs
            && (if self.generator { self.channel == o.channel } else { self.effect == o.effect })
    }
}

// A Patcher graph (host nodes, wires, the Surface tab).
#[derive(Clone, Debug)]
pub struct PatcherDoc {
    pub nodes: CowVector<PatchNode>,
    pub wires: Vec<super::values::PatchWire>,
    pub published: Vec<super::values::PatchParam>,
    pub input_x: f32,
    pub input_y: f32,
    pub output_x: f32,
    pub output_y: f32,
    pub output_tracks: Vec<i32>,
    pub from_midi_ports: Vec<i32>,
    pub to_midi_ports: Vec<i32>,
    pub from_notes_hidden: bool,
    pub surface: Vec<SurfaceControl>,
    pub surface_x: f32,
    pub surface_y: f32,
    pub rack: Vec<RackDoc>,
    pub zones: Vec<super::values::PatchZone>,
}

impl PatcherDoc {
    pub fn surface_output(&self, mut k: i32) -> f32 {
        for c in &self.surface {
            if k < c.outputs() {
                return if k == 0 { c.value } else { c.value_y };
            }
            k -= c.outputs();
        }
        0.0
    }
    pub fn surface_outputs(&self) -> i32 {
        self.surface.iter().map(|c| c.outputs()).sum()
    }
    pub fn is_rack(&self) -> bool {
        !self.rack.is_empty()
    }
    pub fn empty(&self) -> bool {
        self.nodes.vec().is_empty() && self.wires.is_empty() && self.rack.is_empty()
    }
}

// Defaults of the Patcher's host-node positions.
pub const PATCHER_INPUT_X: f32 = 30.0;
pub const PATCHER_INPUT_Y: f32 = 150.0;
pub const PATCHER_OUTPUT_X: f32 = 560.0;
pub const PATCHER_OUTPUT_Y: f32 = 150.0;

impl Default for PatcherDoc {
    fn default() -> Self {
        Self {
            nodes: CowVector::new(),
            wires: Vec::new(),
            published: Vec::new(),
            input_x: PATCHER_INPUT_X,
            input_y: PATCHER_INPUT_Y,
            output_x: PATCHER_OUTPUT_X,
            output_y: PATCHER_OUTPUT_Y,
            output_tracks: Vec::new(),
            from_midi_ports: Vec::new(),
            to_midi_ports: Vec::new(),
            from_notes_hidden: false,
            surface: Vec::new(),
            surface_x: 30.0,
            surface_y: 30.0,
            rack: Vec::new(),
            zones: Vec::new(),
        }
    }
}

impl PartialEq for PatcherDoc {
    fn eq(&self, o: &Self) -> bool {
        self.nodes == o.nodes
            && self.wires == o.wires
            && self.published == o.published
            && self.input_x == o.input_x
            && self.input_y == o.input_y
            && self.output_x == o.output_x
            && self.output_y == o.output_y
            && self.output_tracks == o.output_tracks
            && self.surface == o.surface
            && self.surface_x == o.surface_x
            && self.surface_y == o.surface_y
            && self.from_midi_ports == o.from_midi_ports
            && self.to_midi_ports == o.to_midi_ports
            && self.from_notes_hidden == o.from_notes_hidden
            && self.rack == o.rack
            && self.zones == o.zones
    }
}

pub const RACK_MACRO_COUNT: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum RackTarget {
    #[default]
    Param,
    ChainVolume,
    ChainPan,
    Selector,
}

// What a rack macro moves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RackMapping {
    pub target: RackTarget,
    pub node: i32,
    pub chain: i32,
    pub param: i32,
    pub min: f32,
    pub max: f32,
}

impl Default for RackMapping {
    fn default() -> Self {
        Self { target: RackTarget::Param, node: -1, chain: -1, param: 0, min: 0.0, max: 1.0 }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RackMacro {
    pub name: String,
    pub colour: i32,
    pub value: f32,
    pub default_value: f32,
    pub exclude_from_random: bool,
    pub exclude_from_variations: bool,
    pub mappings: Vec<RackMapping>,
}

impl Default for RackMacro {
    fn default() -> Self {
        Self {
            name: String::new(),
            colour: -1,
            value: 0.0,
            default_value: -1.0,
            exclude_from_random: false,
            exclude_from_variations: false,
            mappings: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RackVariation {
    pub name: String,
    pub values: [f32; RACK_MACRO_COUNT],
    pub has: [bool; RACK_MACRO_COUNT],
}

impl Default for RackVariation {
    fn default() -> Self {
        Self { name: String::new(), values: [0.0; RACK_MACRO_COUNT], has: [false; RACK_MACRO_COUNT] }
    }
}

// A Drum Rack chain's send to a return chain.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RackSend {
    pub level: f32,
    pub on: bool,
}

impl Default for RackSend {
    fn default() -> Self {
        Self { level: 0.0, on: true }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RackChain {
    pub name: String,
    pub colour: i32,
    pub active: bool,
    pub solo: bool,
    pub volume: f32,
    pub pan: f32,
    pub key: super::values::RackZone,
    pub velocity: super::values::RackZone,
    pub select: super::values::RackZone,
    pub nodes: Vec<i32>,
    pub mixer: i32,
    pub gate: i32,
    pub receive: i32,
    pub play: i32,
    pub choke: i32,
    pub audio_to: i32,
    pub sends: Vec<RackSend>,
}

impl Default for RackChain {
    fn default() -> Self {
        Self {
            name: String::new(),
            colour: -1,
            active: true,
            solo: false,
            volume: 1.0,
            pan: 0.0,
            key: Default::default(),
            velocity: super::values::RackZone { lo: 1, hi: 127, fade_lo: 1, fade_hi: 127 },
            select: super::values::RackZone { lo: 0, hi: 0, fade_lo: 0, fade_hi: 0 },
            nodes: Vec::new(),
            mixer: -1,
            gate: -1,
            receive: 36,
            play: 60,
            choke: 0,
            audio_to: -1,
            sends: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum RackKind {
    #[default]
    AudioEffect,
    Instrument,
    MidiEffect,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RackDoc {
    pub kind: RackKind,
    pub name: String,
    pub chains: Vec<RackChain>,
    pub macros: [RackMacro; RACK_MACRO_COUNT],
    pub shown_macros: i32,
    pub selector: f32,
    pub selector_filters_ctrl: bool,
    pub variations: Vec<RackVariation>,
    pub selected_variation: i32,
    pub morph_on: bool,
    pub morph_a: i32,
    pub morph_b: i32,
    pub morph: f32,
    pub glide_ms: f32,
    pub children: Vec<i32>,
    pub show_macros: bool,
    pub show_chains: bool,
    pub show_devices: bool,
    pub show_variations: bool,
    pub zone_editor: i32,
    pub selected_chain: i32,
    pub auto_select: bool,
    pub drum: bool,
    pub returns: Vec<RackChain>,
    pub show_pads: bool,
    pub show_io: bool,
    pub show_sends: bool,
    pub show_returns: bool,
    pub pad_scroll: i32,
}

impl Default for RackDoc {
    fn default() -> Self {
        Self {
            kind: RackKind::AudioEffect,
            name: String::new(),
            chains: Vec::new(),
            macros: std::array::from_fn(|_| RackMacro::default()),
            shown_macros: 8,
            selector: 0.0,
            selector_filters_ctrl: false,
            variations: Vec::new(),
            selected_variation: -1,
            morph_on: false,
            morph_a: -1,
            morph_b: -1,
            morph: 0.0,
            glide_ms: 0.0,
            children: Vec::new(),
            show_macros: true,
            show_chains: false,
            show_devices: false,
            show_variations: false,
            zone_editor: -1,
            selected_chain: 0,
            auto_select: false,
            drum: false,
            returns: Vec::new(),
            show_pads: true,
            show_io: false,
            show_sends: false,
            show_returns: false,
            pad_scroll: 19,
        }
    }
}

// When an insert's external audio input is heard through it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum InputMonitor {
    Off,
    #[default]
    WhenArmed,
    Automatic,
    On,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum MixerDock {
    Left,
    #[default]
    Middle,
    Right,
}

// What an armed insert records.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum RecordSource {
    ExternalInput,
    ExternalAndMixer,
    PostEffects,
    #[default]
    PostEq,
    PostLevel,
    PostTrack,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum LatencyBypass {
    #[default]
    Never,
    Always,
    WhenRecordingOrStopped,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CrossfadeAssign {
    A,
    #[default]
    None,
    B,
}

pub const MAX_TRACK_LATENCY_MS: f32 = 5000.0;

// One mixer insert (FL's mixer track).
#[derive(Clone, Debug, PartialEq)]
pub struct MixerTrack {
    pub name: String,
    pub volume: f32,
    pub pan: f32,
    pub muted: bool,
    pub solo: bool,
    pub cue: bool,
    pub solo_sources: bool,
    pub lock_state: bool,
    pub effects: CowVector<EffectSlot>,
    pub effects_on: bool,
    pub slot_rows: i32,
    pub to_master: bool,
    pub master_level: f32,
    pub stereo: f32,
    pub colour: u32,
    pub invert_phase: bool,
    pub swap_channels: bool,
    pub sends: Vec<MixerSend>,
    pub lost_sends: Vec<LostSend>,
    pub eq: TrackEq,
    pub input_channel: i32,
    pub input_stereo: bool,
    pub monitor: InputMonitor,
    pub record_safe: bool,
    pub record_to: String,
    pub record_source: RecordSource,
    pub record_dry_too: bool,
    pub fl_input: i32,
    pub output_channel: i32,
    pub output_mode: OutputMode,
    pub threaded: bool,
    pub separator: bool,
    pub folded: bool,
    pub dock: MixerDock,
    pub latency_ms: f32,
    pub latency_bypass: LatencyBypass,
    pub compensate_master_latency: bool,
    pub stand_ins: Vec<super::values::StandIn>,
    pub icon: i32,
    pub chain_blend: f32,
    pub chain_preset: String,
    pub smart_controls: String,
    pub live_return: bool,
    pub current: bool,
    pub deactivated: bool,
    pub return_pre: bool,
    pub return_sends_on: Vec<i32>,
    pub crossfade: CrossfadeAssign,
    pub notes: String,
}

impl Default for MixerTrack {
    fn default() -> Self {
        Self {
            name: String::new(),
            volume: super::meter::UNITY_FADER,
            pan: 0.0,
            muted: false,
            solo: false,
            cue: false,
            solo_sources: true,
            lock_state: false,
            effects: CowVector::new(),
            effects_on: true,
            slot_rows: 0,
            to_master: true,
            master_level: 1.0,
            stereo: 0.0,
            colour: 0,
            invert_phase: false,
            swap_channels: false,
            sends: Vec::new(),
            lost_sends: Vec::new(),
            eq: TrackEq::default(),
            input_channel: -1,
            input_stereo: true,
            monitor: InputMonitor::WhenArmed,
            record_safe: false,
            record_to: String::new(),
            record_source: RecordSource::PostEq,
            record_dry_too: false,
            fl_input: -1,
            output_channel: OUTPUT_DEFAULT,
            output_mode: super::project::OutputMode::Stereo,
            threaded: true,
            separator: false,
            folded: false,
            dock: MixerDock::Middle,
            latency_ms: 0.0,
            latency_bypass: LatencyBypass::Never,
            compensate_master_latency: true,
            stand_ins: Vec::new(),
            icon: 0,
            chain_blend: 1.0,
            chain_preset: String::new(),
            smart_controls: String::new(),
            live_return: false,
            current: false,
            deactivated: false,
            return_pre: false,
            return_sends_on: Vec::new(),
            crossfade: CrossfadeAssign::None,
            notes: String::new(),
        }
    }
}

// A VCA fader: its level multiplies the fader gain of each member insert.
#[derive(Clone, Debug, PartialEq)]
pub struct Vca {
    pub name: String,
    pub colour: u32,
    pub level: f32,
    pub muted: bool,
    pub members: Vec<i32>,
    pub parent: i32,
}

impl Default for Vca {
    fn default() -> Self {
        Self {
            name: String::new(),
            colour: 0,
            level: super::meter::UNITY_FADER,
            muted: false,
            members: Vec::new(),
            parent: -1,
        }
    }
}

// One insert's state in a mix snapshot.
#[derive(Clone, Debug, PartialEq)]
pub struct MixSnapshotInsert {
    pub track: i32,
    pub volume: f32,
    pub pan: f32,
    pub stereo: f32,
    pub muted: bool,
    pub to_master: bool,
    pub master_level: f32,
    pub sends: Vec<MixerSend>,
}

impl Default for MixSnapshotInsert {
    fn default() -> Self {
        Self {
            track: 0,
            volume: super::meter::UNITY_FADER,
            pan: 0.0,
            stereo: 0.0,
            muted: false,
            to_master: true,
            master_level: 1.0,
            sends: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MixSnapshot {
    pub name: String,
    pub inserts: Vec<MixSnapshotInsert>,
}

pub const MAX_MIX_SNAPSHOTS: usize = 16;

// The insert a Fruity Send slot sends its mid-chain signal to, or −1.
pub fn fruity_send_target(slot: &EffectSlot) -> i32 {
    if slot.kind == EffectKind::Patcher {
        return match slot.patcher.output_tracks.first() {
            Some(&t) if t > 0 => t,
            _ => -1,
        };
    }
    if slot.kind == EffectKind::FlTransporter {
        let t = ((slot.params[24].clamp(0.0, 1.0) as f64) * (MAX_MIXER_TRACKS - 1) as f64).round() as i32;
        return if t > 0 { t } else { -1 };
    }
    if slot.kind != EffectKind::FruitySend {
        return -1;
    }
    let track = ((slot.params[3].clamp(0.0, 1.0) as f64) * (MAX_MIXER_TRACKS - 1) as f64).round() as i32;
    if track > 0 {
        track
    } else {
        -1
    }
}

// Every insert a slot sends to: output 0…maxSlotSends−1 → the destination insert, or −1.
pub fn slot_send_target(slot: &EffectSlot, output: i32) -> i32 {
    if slot.kind == EffectKind::Transmitter || (slot.kind == EffectKind::Equo && output == 0) {
        return if output >= 0 && (output as usize) < slot.send_tracks.len() && slot.send_tracks[output as usize] > 0 {
            slot.send_tracks[output as usize]
        } else {
            -1
        };
    }
    if output == 0 {
        fruity_send_target(slot)
    } else {
        -1
    }
}

// (the slot-send output count lives in values.rs: MAX_SLOT_SENDS)

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::meter;
    use crate::song::values::SurfaceControlKind;

    #[test]
    fn effect_slot_defaults() {
        let s = EffectSlot::default();
        assert_eq!(s.kind, EffectKind::Eq);
        assert!(s.enabled);
        assert_eq!(s.mix, 1.0);
        assert!(s.smart_disable);
        assert_eq!(s.sidechain, -1);
        assert_eq!(s.engine_rev, 3);
        assert_eq!(s.row, -1);
        assert!(!s.is_substitute());
        assert_eq!(s.params.len(), MAX_EFFECT_PARAMS);
    }

    #[test]
    fn mixer_track_defaults() {
        let t = MixerTrack::default();
        assert_eq!(t.volume, meter::UNITY_FADER);
        assert!(t.to_master);
        assert_eq!(t.input_channel, -1);
        assert_eq!(t.output_channel, OUTPUT_DEFAULT);
        assert!(t.threaded);
        assert_eq!(t.dock, MixerDock::Middle);
        assert_eq!(t.monitor, InputMonitor::WhenArmed);
        assert_eq!(t.record_source, RecordSource::PostEq);
    }

    #[test]
    fn rack_defaults() {
        let r = RackDoc::default();
        assert_eq!(r.macros.len(), RACK_MACRO_COUNT);
        assert_eq!(r.shown_macros, 8);
        assert_eq!(r.pad_scroll, 19);
        let c = RackChain::default();
        assert_eq!(c.receive, 36);
        assert_eq!(c.play, 60);
        assert_eq!(c.audio_to, -1);
    }

    #[test]
    fn patcher_surface_and_emptiness() {
        let mut p = PatcherDoc::default();
        assert!(p.empty());
        assert!(!p.is_rack());
        assert_eq!(p.surface_outputs(), 0);
        assert_eq!(p.surface_output(0), 0.0);
        p.surface.push(SurfaceControl { value: 0.25, value_y: 0.75, ..Default::default() });
        p.surface.push(SurfaceControl { kind: SurfaceControlKind::Xy, value: 0.5, value_y: 0.6, ..Default::default() });
        assert_eq!(p.surface_outputs(), 3);
        assert_eq!(p.surface_output(0), 0.25);
        assert_eq!(p.surface_output(1), 0.5);
        assert_eq!(p.surface_output(2), 0.6);
        assert_eq!(p.surface_output(3), 0.0);
    }

    #[test]
    fn send_targets() {
        let mut s = EffectSlot { kind: EffectKind::FruitySend, ..Default::default() };
        s.params[3] = 1.0;
        assert_eq!(fruity_send_target(&s), MAX_MIXER_TRACKS - 1);
        s.params[3] = 0.0;
        assert_eq!(fruity_send_target(&s), -1);
        let t = EffectSlot { kind: EffectKind::Transmitter, send_tracks: [5, 7], ..Default::default() };
        assert_eq!(slot_send_target(&t, 0), 5);
        assert_eq!(slot_send_target(&t, 1), 7);
        assert_eq!(slot_send_target(&t, 2), -1);
        assert_eq!(slot_send_target(&EffectSlot::default(), 1), -1);
        let mut p = EffectSlot { kind: EffectKind::Patcher, ..Default::default() };
        p.patcher.output_tracks = vec![9];
        assert_eq!(fruity_send_target(&p), 9);
        p.patcher.output_tracks = vec![0];
        assert_eq!(fruity_send_target(&p), -1);
    }
}

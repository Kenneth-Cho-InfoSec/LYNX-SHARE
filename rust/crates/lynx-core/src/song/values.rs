//! Foundational value types of the Song model. Port of the value structs of `Song.h`.

use std::sync::atomic::{AtomicU64, Ordering};

use crate::cowvector::CowVector;

// Which running instance a channel or mixer effect slot is (never makes two compare different).
#[derive(Clone, Debug)]
pub struct InstanceTag {
    pub id: u64,
}

static INSTANCE_COUNTER: AtomicU64 = AtomicU64::new(1);

impl InstanceTag {
    pub fn next() -> u64 {
        INSTANCE_COUNTER.fetch_add(1, Ordering::Relaxed)
    }
    pub fn renew(&mut self) {
        self.id = Self::next();
    }
}

impl Default for InstanceTag {
    fn default() -> Self {
        Self { id: Self::next() }
    }
}

impl PartialEq for InstanceTag {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

// One output of a hosted generator in FL's wrapper Processing › Connections.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PluginOutputRoute {
    pub offset: i32,  // −999…999
    pub active: i8,   // 1 on, 0 off, −1 as the plugin declares the output
}

impl Default for PluginOutputRoute {
    fn default() -> Self {
        Self { offset: 0, active: -1 }
    }
}

impl PluginOutputRoute {
    pub fn is_active(&self, plugin_default: bool) -> bool {
        if self.active < 0 {
            plugin_default
        } else {
            self.active != 0
        }
    }
}

// FL's Sampler › "Precomputed effects": computed once on the sample, in FL's order, before it plays.
#[derive(Clone, Debug, PartialEq)]
pub struct SamplePrecompute {
    pub remove_dc: bool,
    pub normalize: bool,
    pub reverse_polarity: bool,
    pub fade_stereo: bool,
    pub swap_stereo: bool,
    pub fade_in: i32,
    pub fade_out: i32,
    pub crossfade: i32,
    pub trim: i32,
    pub ping_pong: bool,
    pub boost: i32,
    pub eq: i32,
    pub ring_mix: i32,
    pub ring_freq: i32,
    pub stereo_delay: i32,
    pub cutoff: i32,
    pub resonance: i32,
    pub reverb: i32,
    pub reverb_type: i32,
    pub pogo: i32,
    pub clip: bool,
}

impl Default for SamplePrecompute {
    fn default() -> Self {
        Self {
            remove_dc: false,
            normalize: false,
            reverse_polarity: false,
            fade_stereo: false,
            swap_stereo: false,
            fade_in: 0,
            fade_out: 0,
            crossfade: 0,
            trim: 0,
            ping_pong: false,
            boost: 0,
            eq: 128,
            ring_mix: 0,
            ring_freq: 128,
            stereo_delay: 2048,
            cutoff: 1024,
            resonance: 0,
            reverb: 0,
            reverb_type: 1,
            pogo: 256,
            clip: false,
        }
    }
}

impl SamplePrecompute {
    pub fn legacy(&self) -> bool {
        self.boost > 0
            || self.eq != 128
            || self.ring_mix != 0
            || self.stereo_delay != 2048
            || self.cutoff < 1024
            || self.resonance > 0
            || self.reverb != 0
            || self.pogo != 256
            || self.clip
    }
    pub fn any(&self) -> bool {
        self.remove_dc
            || self.normalize
            || self.reverse_polarity
            || self.fade_stereo
            || self.swap_stereo
            || self.fade_in > 0
            || self.fade_out > 0
            || self.crossfade > 0
            || self.trim > 0
            || self.ping_pong
            || self.legacy()
    }
}

// A warp marker: a time in the sample file and the content beat it plays on.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WarpPoint {
    pub seconds: f64,
    pub beats: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum StretchMethod {
    #[default]
    General = 0,
    Transients = 1,
    Mono = 2,
    Beats = 3,
    Tones = 4,
    Texture = 5,
    Complex = 6,
}
pub const STRETCH_METHOD_COUNT: i32 = 7;

// A warp mode's own settings (Live's per-clip warp settings).
#[derive(Clone, Debug, PartialEq)]
pub struct WarpModeSettings {
    pub beats_preserve: u8,
    pub beats_loop: u8,
    pub beats_envelope: f32,
    pub tones_grain: f32,
    pub texture_grain: f32,
    pub texture_flux: f32,
    pub pro_formants: f32,
    pub pro_envelope: f32,
    pub complex_pro: bool,
    pub beats_law: u8,
    pub warp_law: u8,
}

impl WarpModeSettings {
    pub const PRESERVE_TRANSIENTS: i32 = 6;
    pub const DEFAULT_TONES_GRAIN: f32 = 30.0;
    pub const DEFAULT_TEXTURE_GRAIN: f32 = 65.0;
    pub const TONES_GRAIN_MIN: f64 = 12.0;
    pub const TONES_GRAIN_MAX: f64 = 100.0;
    pub const TEXTURE_GRAIN_MIN: f64 = 2.0;
    pub const TEXTURE_GRAIN_MAX: f64 = 263.0;
    pub const BEATS_LAW_CLASSIC: u8 = 0;
    pub const BEATS_LAW_MEASURED: u8 = 1;
    pub const BEATS_LAW_PITCH_AWARE: u8 = 2;
    pub const WARP_LAW_CLASSIC: u8 = 0;
    pub const WARP_LAW_MEASURED: u8 = 1;
}

impl Default for WarpModeSettings {
    fn default() -> Self {
        Self {
            beats_preserve: 6,
            beats_loop: 2,
            beats_envelope: 100.0,
            tones_grain: 30.0,
            texture_grain: 65.0,
            texture_flux: 25.0,
            pro_formants: 100.0,
            pro_envelope: 128.0,
            complex_pro: false,
            beats_law: 2,
            warp_law: 1,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ModEnvelope {
    pub amount: f32,
    pub attack: f32,
    pub hold: f32,
    pub decay: f32,
    pub sustain: f32,
    pub release: f32,
    pub shape: i32,
}

impl Default for ModEnvelope {
    fn default() -> Self {
        Self { amount: 0.0, attack: 0.0, hold: 0.0, decay: 0.3, sustain: 0.0, release: 0.2, shape: 0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LfoTarget {
    Pan = 0,
    Volume = 1,
    Cutoff = 2,
    Pitch = 3,
}
pub const LFO_TARGETS: usize = 4;

#[derive(Clone, Debug, PartialEq)]
pub struct ChannelLfo {
    pub amount: f32,
    pub period: f32,
    pub sync: bool,
    pub shape: i32,
    pub delay: f32,
    pub attack: f32,
    pub global: bool,
    pub seconds_timing: bool,
}

impl Default for ChannelLfo {
    fn default() -> Self {
        Self { amount: 0.0, period: 0.5, sync: false, shape: 0, delay: 0.0, attack: 0.0, global: false, seconds_timing: false }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ArpSettings {
    pub direction: i32,
    pub range: i32,
    pub step_beats: f32,
    pub gate: f32,
    pub repeat: i32,
    pub octave_repeat: i32,
    pub chord: Vec<i32>,
    pub chord_sustain: bool,
    pub slide: bool,
}

impl Default for ArpSettings {
    fn default() -> Self {
        Self {
            direction: 0,
            range: 1,
            step_beats: 0.25,
            gate: 0.5,
            repeat: 1,
            octave_repeat: 1,
            chord: Vec::new(),
            chord_sustain: true,
            slide: false,
        }
    }
}

impl ArpSettings {
    pub fn enabled(&self) -> bool {
        self.direction > 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Waveform {
    Sine,
    Triangle,
    #[default]
    Saw,
    Square,
    Noise,
    Spectral,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SynthOscillator {
    pub wave: Waveform,
    pub octave: i32,
    pub detune: f32,
    pub level: f32,
    pub semitones: i32,
    pub pan: f32,
}

impl Default for SynthOscillator {
    fn default() -> Self {
        Self { wave: Waveform::Saw, octave: 0, detune: 0.0, level: 0.0, semitones: 0, pan: 0.0 }
    }
}

// A control on the Patcher's Surface tab.
#[derive(Clone, Debug, PartialEq)]
pub struct SurfaceControl {
    pub kind: SurfaceControlKind,
    pub name: String,
    pub value: f32,
    pub value_y: f32,
    pub x: f32,
    pub y: f32,
    pub size: f32,
    pub midi: SurfaceMidi,
    pub midi_number: i32,
    pub midi_low: i32,
    pub midi_high: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SurfaceControlKind {
    #[default]
    Knob,
    Slider,
    Button,
    CheckBox,
    Xy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[repr(i8)]
pub enum SurfaceMidi {
    #[default]
    None = -1,
    Cc = 0,
    Rpn = 1,
    Nrpn = 2,
    Pressure = 3,
    Note = 5,
}

impl Default for SurfaceControl {
    fn default() -> Self {
        Self {
            kind: SurfaceControlKind::Knob,
            name: String::new(),
            value: 0.0,
            value_y: 0.0,
            x: 40.0,
            y: 40.0,
            size: 1.0,
            midi: SurfaceMidi::None,
            midi_number: 0,
            midi_low: 0,
            midi_high: 127,
        }
    }
}

impl SurfaceControl {
    pub fn outputs(&self) -> i32 {
        if self.kind == SurfaceControlKind::Xy {
            2
        } else {
            1
        }
    }
}

// A rack zone: the chain is open on [lo, hi], at full level on [fade_lo, fade_hi].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RackZone {
    pub lo: i32,
    pub hi: i32,
    pub fade_lo: i32,
    pub fade_hi: i32,
}

impl Default for RackZone {
    fn default() -> Self {
        Self { lo: 0, hi: 127, fade_lo: 0, fade_hi: 127 }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PatchZone {
    pub key: RackZone,
    pub velocity: RackZone,
    pub select: RackZone,
    pub selector: i32,
    pub selector_min: f32,
    pub selector_max: f32,
    pub selector_scales_velocity: bool,
    pub selector_filters_ctrl: bool,
    pub play_key: i32,
    pub choke: i32,
    pub choke_node: i32,
}

impl Default for PatchZone {
    fn default() -> Self {
        Self {
            key: RackZone::default(),
            velocity: RackZone { lo: 1, hi: 127, fade_lo: 1, fade_hi: 127 },
            select: RackZone { lo: 0, hi: 0, fade_lo: 0, fade_hi: 0 },
            selector: -1,
            selector_min: 0.0,
            selector_max: 1.0,
            selector_scales_velocity: false,
            selector_filters_ctrl: false,
            play_key: -1,
            choke: 0,
            choke_node: -1,
        }
    }
}

pub const PATCH_FROM_HOST: i32 = -1;
pub const PATCH_TO_HOST: i32 = -2;
pub const PATCH_SURFACE: i32 = -3;

#[derive(Clone, Debug, PartialEq)]
pub struct PatchWire {
    pub kind: PatchWireKind,
    pub from: i32,
    pub from_port: i32,
    pub to: i32,
    pub to_port: i32,
    pub gain: f32,
    pub enabled: bool,
    pub curve: Vec<f32>,
    pub zone: i32,
    pub pan: f32,
    pub gain_source: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum PatchWireKind {
    #[default]
    Audio,
    Midi,
    Control,
}

impl Default for PatchWire {
    fn default() -> Self {
        Self {
            kind: PatchWireKind::Audio,
            from: PATCH_FROM_HOST,
            from_port: 0,
            to: PATCH_TO_HOST,
            to_port: 0,
            gain: 1.0,
            enabled: true,
            curve: Vec::new(),
            zone: -1,
            pan: 0.0,
            gain_source: -1,
        }
    }
}

// The "From LYNX" pin of MIDI port N, and back.
pub fn patch_midi_port_pin(port: i32) -> i32 {
    1 + port
}
pub fn patch_pin_midi_port(pin: i32) -> i32 {
    pin - 1
}
pub const PATCH_MIDI_PORTS: i32 = 256;
pub const PATCH_PARAM_OUTPUT_BASE: i32 = 0x100000;
pub fn patch_param_output(param: i32) -> i32 {
    PATCH_PARAM_OUTPUT_BASE + param
}
pub fn is_patch_param_output(port: i32) -> bool {
    port >= PATCH_PARAM_OUTPUT_BASE
}
pub fn patch_output_param(port: i32) -> i32 {
    port - PATCH_PARAM_OUTPUT_BASE
}

// A parameter the Patcher publishes.
#[derive(Clone, Debug, PartialEq)]
pub struct PatchParam {
    pub node: i32,
    pub param: i32,
    pub curve: Vec<f32>,
    pub name: String,
}

impl Default for PatchParam {
    fn default() -> Self {
        Self { node: -1, param: 0, curve: Vec::new(), name: String::new() }
    }
}

// FL's "Echo delay / fat mode".
#[derive(Clone, Debug, PartialEq)]
pub struct EchoSettings {
    pub feedback: f32,
    pub pan: f32,
    pub pitch: f32,
    pub mod_x: f32,
    pub mod_y: f32,
    pub echoes: i32,
    pub time_beats: f32,
    pub ping_pong: bool,
    pub fat: bool,
}

impl Default for EchoSettings {
    fn default() -> Self {
        Self {
            feedback: 0.0,
            pan: 0.0,
            pitch: 0.0,
            mod_x: 0.0,
            mod_y: 0.0,
            echoes: 4,
            time_beats: 0.75,
            ping_pong: false,
            fat: false,
        }
    }
}

impl EchoSettings {
    pub fn enabled(&self) -> bool {
        self.feedback > 0.0 && self.echoes > 0
    }
}

// FL's Vol / Key tracking.
#[derive(Clone, Debug, PartialEq)]
pub struct NoteTracking {
    pub mid: i32,
    pub pan: f32,
    pub mod_x: f32,
    pub mod_y: f32,
}

impl Default for NoteTracking {
    fn default() -> Self {
        Self { mid: 0, pan: 0.0, mod_x: 0.0, mod_y: 0.0 }
    }
}

// FL's Misc › "Levels adjustment".
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LevelAdjust {
    pub pan: f32,
    pub volume: f32,
    pub mod_x: f32,
    pub mod_y: f32,
}

impl Default for LevelAdjust {
    fn default() -> Self {
        Self { pan: 0.0, volume: 1.0, mod_x: 0.0, mod_y: 0.0 }
    }
}

// FL's Levels-adjustment gain: 1 = unity, below and above it a curve (0…2).
pub fn level_adjust_gain(multiplier: f32) -> f32 {
    let x = multiplier.clamp(0.0, 2.0);
    if x == 1.0 { 1.0 } else { (11.0f32.powf(x) - 1.0) / 10.0 }
}

impl LevelAdjust {
    pub fn neutral(&self) -> bool {
        self.pan == 0.0 && self.volume == 1.0 && self.mod_x == 0.0 && self.mod_y == 0.0
    }
}

// The FL plugin an imported channel generator or mixer effect came from.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FlOrigin {
    pub plugin: String,
    pub state: Vec<u8>,
    pub fingerprint: u64,
    pub trial_saved: bool,
}

impl FlOrigin {
    pub fn empty(&self) -> bool {
        self.plugin.is_empty()
    }
}

// A render of a third-party plugin part, made by the computer that has the plugin.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StandIn {
    pub pattern: u64,
    pub r#loop: bool,
    pub path: String,
    pub source_hash: String,
    pub length_ticks: i64,
    pub plugin: String,
    pub by: String,
}

// Freeze: the channel's own output rendered to audio that plays in its place.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FreezeState {
    pub stems: Vec<StandIn>,
    pub source: String,
    pub insert: i32,
    pub levels: bool,
}

impl FreezeState {
    pub fn on(&self) -> bool {
        !self.stems.is_empty()
    }
}

// A Fruity Send slot's destination insert, or −1.
pub const MAX_SLOT_SENDS: i32 = 8;

// A send from one mixer track to another.
#[derive(Clone, Debug, PartialEq)]
pub struct MixerSend {
    pub target: i32,
    pub level: f32,
    pub pre: bool,
}

impl Default for MixerSend {
    fn default() -> Self {
        Self { target: 0, level: 1.0, pre: false }
    }
}

// A send whose destination insert was deleted, kept greyed.
#[derive(Clone, Debug, PartialEq)]
pub struct LostSend {
    pub to: String,
    pub level: f32,
}

impl Default for LostSend {
    fn default() -> Self {
        Self { to: String::new(), level: 1.0 }
    }
}

// Built-in 3-band EQ of each mixer track.
#[derive(Clone, Debug, PartialEq)]
pub struct TrackEq {
    pub gain_db: [f32; 3],
    pub hz: [f32; 3],
    pub width: [f32; 3],
    pub bypassed: bool,
}

impl Default for TrackEq {
    fn default() -> Self {
        Self { gain_db: [0.0; 3], hz: [90.0, 1500.0, 8000.0], width: [0.267; 3], bypassed: false }
    }
}

impl TrackEq {
    pub fn has_boost_or_cut(&self) -> bool {
        self.gain_db.iter().any(|&g| g != 0.0)
    }
    pub fn active(&self) -> bool {
        !self.bypassed && self.has_boost_or_cut()
    }
    // FL conversions: peak Q = 0.0999·(1001^w − 1) + 0.1; shelves S = 1.9·w + 0.1
    pub fn peak_q(w: f32) -> f64 {
        0.0999 * (1001.0f64.powf((w as f64).clamp(0.0, 1.0)) - 1.0) + 0.1
    }
    pub fn shelf_slope(w: f32) -> f64 {
        1.9 * (w as f64).clamp(0.0, 1.0) + 0.1
    }
}

// (A CowVector of a first value type that the mixer uses; the full MixerTrack stays for a later slice.)
pub type EffectSlotList = CowVector<u8>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instance_tags_never_make_things_differ() {
        let a = InstanceTag::default();
        let b = InstanceTag::default();
        assert_ne!(a.id, b.id);
        assert_eq!(a, b);
        let mut c = a.clone();
        c.renew();
        assert_ne!(c.id, a.id);
        assert_eq!(c, a);
    }

    #[test]
    fn output_route_uses_the_plugin_default_when_undeclared() {
        assert!(PluginOutputRoute::default().is_active(true));
        assert!(!PluginOutputRoute::default().is_active(false));
        assert!(PluginOutputRoute { offset: 0, active: 1 }.is_active(false));
        assert!(!PluginOutputRoute { offset: 0, active: 0 }.is_active(true));
    }

    #[test]
    fn sample_precompute_flags() {
        let d = SamplePrecompute::default();
        assert!(!d.any() && !d.legacy());
        assert!(SamplePrecompute { fade_in: 1, ..Default::default() }.any());
        assert!(!SamplePrecompute { fade_in: 1, ..Default::default() }.legacy());
        assert!(SamplePrecompute { eq: 0, ..Default::default() }.legacy());
        assert!(SamplePrecompute { ping_pong: true, ..Default::default() }.any());
        assert!(!SamplePrecompute { ping_pong: true, ..Default::default() }.legacy());
    }

    #[test]
    fn patch_pins_and_surface_outputs() {
        assert_eq!(patch_pin_midi_port(patch_midi_port_pin(7)), 7);
        assert_eq!(patch_midi_port_pin(0), 1);
        assert_eq!(patch_pin_midi_port(0), -1); // (the Notes pin)
        assert!(is_patch_param_output(patch_param_output(12)));
        assert_eq!(patch_output_param(patch_param_output(12)), 12);
        assert!(!is_patch_param_output(12));
        let mut c = SurfaceControl::default();
        assert_eq!(c.outputs(), 1);
        c.kind = SurfaceControlKind::Xy;
        assert_eq!(c.outputs(), 2);
    }

    #[test]
    fn small_value_invariants() {
        assert!(!ArpSettings::default().enabled());
        assert!(ArpSettings { direction: 1, ..Default::default() }.enabled());
        assert!(!EchoSettings::default().enabled());
        assert!(EchoSettings { feedback: 0.5, echoes: 2, ..Default::default() }.enabled());
        assert!(LevelAdjust::default().neutral());
        assert!(!LevelAdjust { pan: 0.1, ..Default::default() }.neutral());
        assert!(!FreezeState::default().on());
        assert!(FreezeState { stems: vec![StandIn::default()], ..Default::default() }.on());
        assert!(TrackEq::default().active() == false);
        assert!(TrackEq { gain_db: [1.0, 0.0, 0.0], ..Default::default() }.active());
        assert!(!TrackEq { gain_db: [1.0, 0.0, 0.0], bypassed: true, ..Default::default() }.active());
        assert!((TrackEq::peak_q(0.0) - 0.1).abs() < 1e-12);
        assert!((TrackEq::shelf_slope(0.0) - 0.1).abs() < 1e-6);
        assert!(TrackEq::peak_q(1.0) > TrackEq::peak_q(0.5));
        assert!(TrackEq::shelf_slope(1.0) > TrackEq::shelf_slope(0.5));
        assert_eq!(TrackEq::peak_q(2.0), TrackEq::peak_q(1.0)); // (clamped)
    }
}

//! Channel-side value types of the Song model. Port of the channel part of `Song.h`
//! (`InstrumentKind`, `PluginRef`, the sampler / synth settings, `ChannelMisc`, `ChannelDef`).

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::cowvector::{CowString, CowVector};

use super::mixer::PatcherDoc;
use super::values::{
    ArpSettings, ChannelLfo, FlOrigin, FreezeState, InstanceTag, LevelAdjust, ModEnvelope, NoteTracking,
    SamplePrecompute, StretchMethod, StandIn, WarpModeSettings, WarpPoint,
};
use super::LFO_TARGETS;

// An instrument kind a channel can hold (FL's generator list).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum InstrumentKind {
    Kick,
    Snare,
    Hat,
    Clap,
    #[default]
    Synth,
    Sampler,
    AudioClip,
    Plugin,
    Controller,
    Sakura,
    Drumpad,
    Boobass,
    Drumsynth,
    Harmless,
    Sytrus,
    Harmor,
    Gms,
    Morphine,
    Ogun,
    Minisynth,
    Dx10,
    Kepler,
    Poizone,
    Fruitkick,
    Bassdrum,
    Toxic,
    Threeosc,
    Autogun,
    Transistorbass,
    Simsynth,
    Wasp,
    Plucked,
    Beepmap,
    Sawer,
    Flkeys,
    Granulizer,
    Drumaxx,
    Slayer,
    Fruitydance,
    Directwave,
    MidiOut,
    Patcher,
    Soundfont,
    Layer,
    Dashboard,
    Voltage,
    Vfx,
    Videoplayer,
    KeplerExo,
    Wavetraveller,
    Fruityslicer,
    Slicex,
    Fpc,
    PocketSuperSaw,
    Tetra,
    Helix,
    Braid,
    LynxModel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ForeignPluginFormat {
    #[default]
    None,
    Vst2,
    Vst3,
    Clap,
    Other,
}

// A third-party plugin coming from an FL project, before it is resolved.
#[derive(Clone, Debug, PartialEq)]
pub struct ForeignPlugin {
    pub format: ForeignPluginFormat,
    pub vst2_id: u32,
    pub class_id: [u8; 16],
    pub has_class_id: bool,
    pub clap_id: String,
    pub name: String,
    pub path: String,
    pub state: Vec<u8>,
    pub midi_in_port: i32,
    pub midi_out_port: i32,
    pub wrapper_version: u32,
    pub wrapper_flags: u32,
    pub fixed_options: u32,
    pub has_wrapper_options: bool,
    pub wrapper_flags2: u32,
    pub has_wrapper_flags2: bool,
    pub bend_range: i32,
    pub input_routes: Vec<super::values::PluginOutputRoute>,
    pub output_routes: Vec<super::values::PluginOutputRoute>,
    pub has_routes: bool,
}

impl Default for ForeignPlugin {
    fn default() -> Self {
        Self {
            format: ForeignPluginFormat::None,
            vst2_id: 0,
            class_id: [0; 16],
            has_class_id: false,
            clap_id: String::new(),
            name: String::new(),
            path: String::new(),
            state: Vec::new(),
            midi_in_port: -1,
            midi_out_port: -1,
            wrapper_version: 0,
            wrapper_flags: 0,
            fixed_options: 0,
            has_wrapper_options: false,
            wrapper_flags2: 0,
            has_wrapper_flags2: false,
            bend_range: -1,
            input_routes: Vec::new(),
            output_routes: Vec::new(),
            has_routes: false,
        }
    }
}

// FL's Settings › General › "Disable typing keyboard priority by default".
static NEW_PLUGINS_HOST_FIRST: AtomicBool = AtomicBool::new(false);

pub fn new_plugins_host_first() -> bool {
    NEW_PLUGINS_HOST_FIRST.load(Ordering::Relaxed)
}
pub fn set_new_plugins_host_first(on: bool) {
    NEW_PLUGINS_HOST_FIRST.store(on, Ordering::Relaxed);
}

// An external plugin reference (the app hosts it).
#[derive(Clone, Debug)]
pub struct PluginRef {
    pub id: String,
    pub name: String,
    pub state: CowString,
    pub foreign: ForeignPlugin,
    pub fixed_buffers: bool,
    pub separate_process: bool,
    pub max_size_buffers: bool,
    pub threaded: bool,
    pub allow_smart_disable: bool,
    pub host_max_buffer: bool,
    pub midi_in_port: i32,
    pub midi_out_port: i32,
    pub notify_render: bool,
    pub latency_override_ms: f32,
    pub release_velocity: bool,
    pub send_bend_range: bool,
    pub bend_range: i32,
    pub mod_x_aftertouch: bool,
    pub all_notes_off_on_stop: bool,
    pub mpe: bool,
    pub reset_on_flush: bool,
    pub allow_host_keys: bool,
    pub host_keys_first: bool,
    pub send_loop_position: bool,
    pub bit_size: i32,
    pub outputs: Vec<super::values::PluginOutputRoute>,
    pub process_inactive: bool,
    pub inputs: Vec<super::values::PluginOutputRoute>,
    pub detached: bool,
    pub played_by: u32,
    pub values: Vec<(i32, f32)>,
    pub pinned: bool,
    pub velocity_mode: i32,
    pub fixed_velocity: i32,
    pub record_own_notes: bool,
    pub dpi_aware: bool,
    pub scale_editor_dimensions: bool,
}

impl Default for PluginRef {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            state: CowString::new(),
            foreign: ForeignPlugin::default(),
            fixed_buffers: false,
            separate_process: false,
            max_size_buffers: false,
            threaded: true,
            allow_smart_disable: true,
            host_max_buffer: false,
            midi_in_port: -1,
            midi_out_port: -1,
            notify_render: true,
            latency_override_ms: -1.0,
            release_velocity: true,
            send_bend_range: false,
            bend_range: 12,
            mod_x_aftertouch: false,
            all_notes_off_on_stop: true,
            mpe: false,
            reset_on_flush: true,
            allow_host_keys: false,
            host_keys_first: new_plugins_host_first(),
            send_loop_position: true,
            bit_size: 0,
            outputs: Vec::new(),
            process_inactive: true,
            inputs: Vec::new(),
            detached: false,
            played_by: 0,
            values: Vec::new(),
            pinned: false,
            velocity_mode: 0,
            fixed_velocity: 100,
            record_own_notes: true,
            dpi_aware: true,
            scale_editor_dimensions: false,
        }
    }
}

impl ForeignPlugin {
    pub fn is_some(&self) -> bool {
        self.format != ForeignPluginFormat::None
            || self.vst2_id != 0
            || self.has_class_id
            || !self.clap_id.is_empty()
            || !self.name.is_empty()
            || !self.path.is_empty()
            || !self.state.is_empty()
    }
}

impl PluginRef {
    pub fn output_route(&self, index: i32) -> super::values::PluginOutputRoute {
        if index >= 0 && index < self.outputs.len() as i32 {
            self.outputs[index as usize]
        } else {
            super::values::PluginOutputRoute::default()
        }
    }
    pub fn has_state(&self) -> bool {
        !self.state.is_empty()
    }
    pub fn is_foreign(&self) -> bool {
        self.foreign.is_some()
    }
}

// The C++ comparison ignores name and the fields it does not list (Song.h).
impl PartialEq for PluginRef {
    fn eq(&self, o: &Self) -> bool {
        self.id == o.id
            && self.state == o.state
            && self.foreign == o.foreign
            && self.fixed_buffers == o.fixed_buffers
            && self.separate_process == o.separate_process
            && self.threaded == o.threaded
            && self.max_size_buffers == o.max_size_buffers
            && self.allow_smart_disable == o.allow_smart_disable
            && self.host_max_buffer == o.host_max_buffer
            && self.midi_in_port == o.midi_in_port
            && self.midi_out_port == o.midi_out_port
            && self.notify_render == o.notify_render
            && self.latency_override_ms == o.latency_override_ms
            && self.release_velocity == o.release_velocity
            && self.send_bend_range == o.send_bend_range
            && self.bend_range == o.bend_range
            && self.mod_x_aftertouch == o.mod_x_aftertouch
            && self.all_notes_off_on_stop == o.all_notes_off_on_stop
            && self.mpe == o.mpe
            && self.reset_on_flush == o.reset_on_flush
            && self.send_loop_position == o.send_loop_position
            && self.bit_size == o.bit_size
            && self.outputs == o.outputs
            && self.process_inactive == o.process_inactive
            && self.inputs == o.inputs
            && self.allow_host_keys == o.allow_host_keys
            && self.host_keys_first == o.host_keys_first
            && self.detached == o.detached
            && self.played_by == o.played_by
            && self.values == o.values
            && self.pinned == o.pinned
            && self.velocity_mode == o.velocity_mode
            && self.fixed_velocity == o.fixed_velocity
            && self.record_own_notes == o.record_own_notes
            && self.dpi_aware == o.dpi_aware
            && self.scale_editor_dimensions == o.scale_editor_dimensions
    }
}

// FL's audio clip channel template declick mode.
pub const AUDIO_CLIP_DECLICK_MODE: i32 = 1;

// The volume of a rendered audio clip channel (FL's AudioTrack.fst): the render plays at the level of what it replaces.
pub const AUDIO_CLIP_UNITY_VOLUME: f32 = 10000.0 / 12800.0;

// Channel sampler settings (FL's "Channel settings" window).
#[derive(Clone, Debug, PartialEq)]
pub struct SamplerSettings {
    pub pitch: f32,
    pub attack: f32,
    pub decay: f32,
    pub sustain: f32,
    pub release: f32,
    pub reverse: bool,
    pub cut: bool,
    pub stretch_beats: f32,
    pub keep_pitch: bool,
    pub stretch_method: StretchMethod,
    pub fl_stretch_mode: i32,
    pub fl_stretch_pitch: i32,
    pub stretch_pitch: f32,
    pub loop_key_root: i32,
    pub loop_key_minor: bool,
    pub loop_key_source: u8,
    pub warp: Vec<WarpPoint>,
    pub warp_modes: WarpModeSettings,
    pub region_start: f32,
    pub region_end: f32,
    pub start_offset: f32,
    pub slices: Vec<f32>,
    pub slice_first_key: i32,
    pub slice_keys: Vec<i32>,
    pub slices_to_end: bool,
    pub slices_cut_at_end: bool,
    pub porta: bool,
    pub porta_beats: f32,
    pub cutoff: f32,
    pub resonance: f32,
    pub filter_type: i32,
    pub gain_db: f32,
    pub filter_env: ModEnvelope,
    pub pitch_env: ModEnvelope,
    pub lfo: [ChannelLfo; LFO_TARGETS],
    pub fl_volume_envelope: Vec<i32>,
    pub fl_channel: Vec<i32>,
    pub flm_pad: Vec<f32>,
    pub precompute: SamplePrecompute,
    pub use_loop_points: bool,
    pub fl_velocity_law: bool,
    pub declick_mode: i32,
    pub stretch_mul: i32,
    pub loop_start: i64,
    pub loop_end: i64,
    pub keep_on_disk: bool,
    pub resample_on_load: bool,
    pub load_regions: bool,
    pub load_slice_markers: bool,
    pub clip_note_legacy: bool,
}

impl Default for SamplerSettings {
    fn default() -> Self {
        Self {
            pitch: 0.0,
            attack: 0.0,
            decay: 0.0,
            sustain: 1.0,
            release: 0.0,
            reverse: false,
            cut: false,
            stretch_beats: 0.0,
            keep_pitch: false,
            stretch_method: StretchMethod::General,
            fl_stretch_mode: 0,
            fl_stretch_pitch: 0,
            stretch_pitch: 0.0,
            loop_key_root: -1,
            loop_key_minor: false,
            loop_key_source: 0,
            warp: Vec::new(),
            warp_modes: WarpModeSettings::default(),
            region_start: 0.0,
            region_end: 1.0,
            start_offset: 0.0,
            slices: Vec::new(),
            slice_first_key: 60,
            slice_keys: Vec::new(),
            slices_to_end: false,
            slices_cut_at_end: false,
            porta: false,
            porta_beats: 0.125,
            cutoff: 20000.0,
            resonance: 0.0,
            filter_type: 0,
            gain_db: 0.0,
            filter_env: ModEnvelope::default(),
            pitch_env: ModEnvelope::default(),
            lfo: Default::default(),
            fl_volume_envelope: Vec::new(),
            fl_channel: Vec::new(),
            flm_pad: Vec::new(),
            precompute: SamplePrecompute::default(),
            use_loop_points: true,
            fl_velocity_law: false,
            declick_mode: 0,
            stretch_mul: 0,
            loop_start: -1,
            loop_end: -1,
            keep_on_disk: false,
            resample_on_load: false,
            load_regions: true,
            load_slice_markers: false,
            clip_note_legacy: false,
        }
    }
}

impl SamplerSettings {
    pub fn bakes_pitch(&self) -> bool {
        let measured = self.warp_modes.warp_law >= WarpModeSettings::WARP_LAW_MEASURED;
        self.stretch_method == StretchMethod::Beats
            || (self.stretch_method == StretchMethod::Texture && measured)
            || (self.stretch_method == StretchMethod::Complex && self.warp_modes.complex_pro && measured)
    }

    pub fn move_baked_pitch_to_knob(&mut self) -> bool {
        if self.stretch_pitch == 0.0 || (self.keep_pitch && self.bakes_pitch()) {
            return false;
        }
        self.pitch = (self.pitch + self.stretch_pitch).clamp(-24.0, 24.0);
        self.stretch_pitch = 0.0;
        true
    }

    pub fn has_loop_override(&self) -> bool {
        self.loop_start >= 0 && self.loop_end >= self.loop_start
    }
}

// Built-in 3-oscillator synth settings.
#[derive(Clone, Debug, PartialEq)]
pub struct SynthSettings {
    pub osc: [super::values::SynthOscillator; 3],
    pub attack: f32,
    pub decay: f32,
    pub sustain: f32,
    pub release: f32,
    pub cutoff: f32,
    pub resonance: f32,
    pub filter_type: i32,
    pub ladder: bool,
    pub chorus: i32,
    pub stereo_tremolo: f32,
    pub vibrato_cents: f32,
    pub key_track: f32,
    pub sweep: f32,
    pub sweep_time: f32,
    pub band_gain: [f32; 3],
    pub spectrum: [f32; 256],
    pub spectrum_phase: [f32; 256],
    pub spectrum_decay: [f32; 256],
    pub spectrum_target: [f32; 256],
    pub filter_env: ModEnvelope,
    pub pitch_env: ModEnvelope,
    pub lfo: [ChannelLfo; LFO_TARGETS],
    pub mono: bool,
    pub porta: bool,
    pub porta_beats: f32,
    pub am: bool,
    pub ring: bool,
    pub fm: f32,
    pub fm_decay: f32,
    pub fm_sustain: f32,
}

impl Default for SynthSettings {
    fn default() -> Self {
        let mut osc: [super::values::SynthOscillator; 3] = std::array::from_fn(|_| super::values::SynthOscillator::default());
        osc[0].level = 1.0;
        Self {
            osc,
            attack: 0.005,
            decay: 0.3,
            sustain: 1.0,
            release: 0.25,
            cutoff: 2500.0,
            resonance: 0.0,
            filter_type: 0,
            ladder: false,
            chorus: 0,
            stereo_tremolo: 0.0,
            vibrato_cents: 0.0,
            key_track: 0.0,
            sweep: 0.0,
            sweep_time: 0.1,
            band_gain: [1.0, 1.0, 1.0],
            spectrum: [0.0; 256],
            spectrum_phase: [0.0; 256],
            spectrum_decay: [0.0; 256],
            spectrum_target: [0.0; 256],
            filter_env: ModEnvelope::default(),
            pitch_env: ModEnvelope::default(),
            lfo: Default::default(),
            mono: false,
            porta: false,
            porta_beats: 0.125,
            am: false,
            ring: false,
            fm: 0.0,
            fm_decay: 0.0,
            fm_sustain: 1.0,
        }
    }
}

// A zone of a multi-sample sampler.
#[derive(Clone, Debug, PartialEq)]
pub struct SampleZone {
    pub path: String,
    pub root_key: i32,
    pub low_key: i32,
    pub high_key: i32,
    pub low_velocity: i32,
    pub high_velocity: i32,
    pub tune: f32,
    pub gain: f32,
    pub loop_start: i64,
    pub loop_end: i64,
    pub loop_mode: i32,
}

impl Default for SampleZone {
    fn default() -> Self {
        Self {
            path: String::new(),
            root_key: 60,
            low_key: 0,
            high_key: 127,
            low_velocity: 0,
            high_velocity: 127,
            tune: 0.0,
            gain: 1.0,
            loop_start: 0,
            loop_end: 0,
            loop_mode: 0,
        }
    }
}

// FL's Vol / Key tracking lives in values.rs (NoteTracking); the Misc tab keeps two of them.

// The rest of FL's Misc tab.
#[derive(Clone, Debug, PartialEq)]
pub struct ChannelMisc {
    pub shift_beats: f32,
    pub gate_beats: f32,
    pub full_porta: bool,
    pub mono: bool,
    pub porta: bool,
    pub porta_beats: f32,
    pub echo: super::values::EchoSettings,
    pub velocity: NoteTracking,
    pub key: NoteTracking,
    pub pitch_range: i32,
    pub main_pitch: bool,
    pub root_note: i32,
    pub add_to_key: bool,
    pub fine_tune: f32,
    pub levels: LevelAdjust,
}

impl Default for ChannelMisc {
    fn default() -> Self {
        Self {
            shift_beats: 0.0,
            gate_beats: 0.0,
            full_porta: true,
            mono: false,
            porta: false,
            porta_beats: 0.125,
            echo: Default::default(),
            velocity: NoteTracking { mid: 100, ..Default::default() },
            key: NoteTracking { mid: 60, ..Default::default() },
            pitch_range: 2,
            main_pitch: true,
            root_note: 60,
            add_to_key: false,
            fine_tune: 0.0,
            levels: LevelAdjust::default(),
        }
    }
}

// FL's Layer channel settings.
#[derive(Clone, Debug, PartialEq)]
pub struct LayerSettings {
    pub children: Vec<i32>,
    pub random: bool,
    pub crossfade: bool,
    pub sequential: bool,
    pub fade: f32,
}

impl Default for LayerSettings {
    fn default() -> Self {
        Self { children: Vec::new(), random: false, crossfade: false, sequential: false, fade: 0.0 }
    }
}

// A pad of a Simple Sampler track.
#[derive(Clone, Debug, PartialEq)]
pub struct SimplePad {
    pub index: i32,
    pub mode: u8,
    pub tone: f32,
    pub release: f32,
    pub group: i32,
    pub colour: i32,
}

impl Default for SimplePad {
    fn default() -> Self {
        Self { index: -1, mode: 0, tone: 0.0, release: 0.0, group: 0, colour: 0 }
    }
}

// An audio clip channel edited in an ARA 2 plugin. Port of `core/AraLink.h`'s `AraLink`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AraLink {
    pub plugin_id: String,
    pub plugin_name: String,
}

impl AraLink {
    pub fn active(&self) -> bool {
        !self.plugin_id.is_empty()
    }
}

// One ARA document of the song, archived by its plugin at the last save. Port of `core/AraLink.h`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AraDocumentArchive {
    pub plugin_id: String,
    pub archive: String,
    pub archive_id: String,
}

// A channel of the Channel Rack (an instrument and its settings).
#[derive(Clone, Debug, PartialEq)]
pub struct ChannelDef {
    pub name: String,
    pub instrument: InstrumentKind,
    pub volume: f32,
    pub pan: f32,
    pub muted: bool,
    pub sample_path: String,
    pub zones: Vec<SampleZone>,
    pub mixer_track: i32,
    pub max_polyphony: i32,
    pub plugin: PluginRef,
    pub controller_state: Vec<u8>,
    pub model_params: Vec<f32>,
    pub plugin_state: CowVector<u8>,
    pub engine_rev: i32,
    pub sampler: SamplerSettings,
    pub synth: SynthSettings,
    pub swing_mix: f32,
    pub arp: ArpSettings,
    pub cut_group: i32,
    pub cut_by: i32,
    pub cut_others_only: bool,
    pub cut_at_note_end: bool,
    pub colour: u32,
    pub group: i32,
    pub patcher: PatcherDoc,
    pub misc: ChannelMisc,
    pub key_labels: BTreeMap<i32, String>,
    pub ghost_hidden: bool,
    pub solo_lock: bool,
    pub zipped: bool,
    pub key_low: i32,
    pub key_high: i32,
    pub layer: LayerSettings,
    pub receive_from: String,
    pub receive_midi_channel: i32,
    pub uid: u64,
    pub stand_ins: Vec<StandIn>,
    pub freeze: FreezeState,
    pub deactivated: bool,
    pub icon: i32,
    pub fl_wrapper_flags: i32,
    pub smart_disable: bool,
    pub editor_scale: i32,
    pub loop_starter_pattern: i32,
    pub loop_starter_slot: String,
    pub loop_starter_category: String,
    pub loop_starter_locked: bool,
    pub fl_origin: FlOrigin,
    pub simple_pad: SimplePad,
    pub ara: AraLink,
    pub poly_edit: Vec<u8>,
    pub follow_chords: u8,
    pub instance: InstanceTag,
}

impl Default for ChannelDef {
    fn default() -> Self {
        Self {
            name: String::new(),
            instrument: InstrumentKind::Synth,
            volume: 0.78,
            pan: 0.0,
            muted: false,
            sample_path: String::new(),
            zones: Vec::new(),
            mixer_track: 0,
            max_polyphony: 0,
            plugin: PluginRef::default(),
            controller_state: Vec::new(),
            model_params: Vec::new(),
            plugin_state: CowVector::new(),
            engine_rev: 6,
            sampler: SamplerSettings::default(),
            synth: SynthSettings::default(),
            swing_mix: 1.0,
            arp: ArpSettings::default(),
            cut_group: 0,
            cut_by: 0,
            cut_others_only: false,
            cut_at_note_end: false,
            colour: 0,
            group: -1,
            patcher: PatcherDoc::default(),
            misc: ChannelMisc::default(),
            key_labels: BTreeMap::new(),
            ghost_hidden: false,
            solo_lock: false,
            zipped: false,
            key_low: 0,
            key_high: 127,
            layer: LayerSettings::default(),
            receive_from: String::new(),
            receive_midi_channel: 0,
            uid: 0,
            stand_ins: Vec::new(),
            freeze: FreezeState::default(),
            deactivated: false,
            icon: 0,
            fl_wrapper_flags: -1,
            smart_disable: false,
            editor_scale: 0,
            loop_starter_pattern: -1,
            loop_starter_slot: String::new(),
            loop_starter_category: String::new(),
            loop_starter_locked: false,
            fl_origin: FlOrigin::default(),
            simple_pad: SimplePad::default(),
            ara: AraLink::default(),
            poly_edit: Vec::new(),
            follow_chords: 0,
            instance: InstanceTag::default(),
        }
    }
}

impl ChannelDef {
    pub fn has_key_region(&self) -> bool {
        self.key_low > 0 || self.key_high < 127
    }
    pub fn in_key_region(&self, key: i32) -> bool {
        key >= self.key_low && key <= self.key_high
    }
    pub fn set_smart_disable(&mut self, on: bool) {
        self.smart_disable = on;
        if self.fl_wrapper_flags >= 0 {
            self.fl_wrapper_flags = if on { self.fl_wrapper_flags | 0x20 } else { self.fl_wrapper_flags & !0x20 };
        }
    }
    pub fn has_plugin_state(&self) -> bool {
        !self.plugin_state.is_empty()
    }
    pub fn plugin_state_bytes(&self) -> &[u8] {
        self.plugin_state.as_slice()
    }
    pub fn set_plugin_state_bytes(&mut self, bytes: &[u8]) {
        *self.plugin_state.edit() = bytes.to_vec();
    }
    pub fn clear_plugin_state(&mut self) {
        if !self.plugin_state.is_empty() {
            *self.plugin_state.edit() = Vec::new();
        }
    }
    pub fn is_sampler(&self) -> bool {
        self.instrument == InstrumentKind::Sampler || self.instrument == InstrumentKind::AudioClip
    }
    pub fn is_layer(&self) -> bool {
        self.instrument == InstrumentKind::Layer
    }
    pub fn uses_plugin(&self) -> bool {
        matches!(self.instrument, InstrumentKind::Plugin | InstrumentKind::Vfx | InstrumentKind::Patcher)
            || !self.plugin.id.is_empty()
            || self.plugin.foreign.format != ForeignPluginFormat::None
    }
}

// FL's channel PITCH knob as an automation target.
pub const CHANNEL_PITCH_PARAM: i32 = 0x10A0;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channel_defaults() {
        let c = ChannelDef::default();
        assert_eq!(c.instrument, InstrumentKind::Synth);
        assert_eq!(c.volume, 0.78);
        assert_eq!(c.engine_rev, 6);
        assert_eq!(c.key_low, 0);
        assert_eq!(c.key_high, 127);
        assert!(!c.has_key_region());
        assert!(c.in_key_region(60));
        assert_eq!(c.fl_wrapper_flags, -1);
    }

    #[test]
    fn key_region_and_smart_disable() {
        let mut c = ChannelDef { key_low: 36, key_high: 96, fl_wrapper_flags: 0, ..Default::default() };
        assert!(c.has_key_region());
        assert!(c.in_key_region(36));
        assert!(!c.in_key_region(35));
        assert!(!c.in_key_region(97));
        c.set_smart_disable(true);
        assert!(c.smart_disable);
        assert_eq!(c.fl_wrapper_flags & 0x20, 0x20);
        c.set_smart_disable(false);
        assert_eq!(c.fl_wrapper_flags & 0x20, 0);
    }

    #[test]
    fn sampler_defaults_and_pitch_move() {
        let mut s = SamplerSettings::default();
        assert_eq!(s.region_end, 1.0);
        assert_eq!(s.cutoff, 20000.0);
        assert!(s.use_loop_points);
        assert!(!s.has_loop_override());
        assert!(!s.bakes_pitch());
        s.stretch_pitch = 3.0;
        assert!(s.move_baked_pitch_to_knob());
        assert_eq!(s.pitch, 3.0);
        assert_eq!(s.stretch_pitch, 0.0);
        assert!(!s.move_baked_pitch_to_knob());
    }

    #[test]
    fn plugin_defaults() {
        let p = PluginRef::default();
        assert_eq!(p.midi_in_port, -1);
        assert!(p.threaded);
        assert!(p.allow_smart_disable);
        assert_eq!(p.bend_range, 12);
        assert!(p.release_velocity);
        assert!(p.output_route(0).is_active(true));
        assert_eq!(p.output_route(-1), super::super::values::PluginOutputRoute::default());
    }

    #[test]
    fn synth_first_osc() {
        let s = SynthSettings::default();
        assert_eq!(s.osc[0].level, 1.0);
        assert_eq!(s.osc[1].level, 0.0);
        assert_eq!(s.attack, 0.005);
        assert_eq!(s.band_gain, [1.0, 1.0, 1.0]);
    }

    #[test]
    fn channel_plugin_state_and_kind_helpers() {
        let mut c = ChannelDef::default();
        assert!(!c.has_plugin_state());
        assert_eq!(c.plugin_state_bytes(), &[] as &[u8]);
        c.set_plugin_state_bytes(&[1, 2, 3]);
        assert!(c.has_plugin_state());
        assert_eq!(c.plugin_state_bytes(), &[1, 2, 3]);
        c.clear_plugin_state();
        assert!(!c.has_plugin_state());

        assert!(!c.is_sampler());
        assert!(!c.is_layer());
        assert!(!c.uses_plugin());
        c.instrument = InstrumentKind::Sampler;
        assert!(c.is_sampler());
        c.instrument = InstrumentKind::AudioClip;
        assert!(c.is_sampler());
        c.instrument = InstrumentKind::Layer;
        assert!(c.is_layer());
        c.instrument = InstrumentKind::Patcher;
        assert!(c.uses_plugin());

        let mut p = PluginRef::default();
        assert!(!p.has_state());
        assert!(!p.is_foreign());
        p.state = "blob".into();
        assert!(p.has_state());
        let mut f = ForeignPlugin::default();
        assert!(!f.is_some());
        f.name = "X".into();
        assert!(f.is_some());
        let mut p2 = PluginRef::default();
        p2.foreign.vst2_id = 123;
        assert!(p2.is_foreign());
    }
}

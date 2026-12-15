//! Port of `src/core/Instruments.h`: the Instrument interface, the note-ownership
//! helpers and the host-facing value types.
//!
//! `lynx-core` already has the channel types (`ChannelDef`, `EngineParam`,
//! `ModEnvelope`, `ChannelLfo`, `ClipEnvelope`); they are reused, not duplicated.
//! `lynx-dsp` has `LiveInput` / `HardwareOutput`, also reused here.

use std::sync::Arc;

use lynx_core::song::links::ClipEnvelope;
use lynx_core::song::ChannelDef;
use lynx_dsp::effects::{HardwareOutput, LiveInput};

/// A MIDI channel is 0…15.
pub const MIDI_CHANNELS: usize = 16;
pub const KEYS: usize = 128;

/// Gains a sampler's voices take from outside, per sample.
pub trait VoiceShaper {
    /// A note started in the slot (a stolen slot starts again).
    fn voice_started(&mut self, voice: usize);
    /// Its note ended.
    fn voice_released(&mut self, voice: usize);
    /// The left / right gain of the voice's next sample; None: the voice is over.
    fn voice_gains(&mut self, voice: usize) -> Option<(f32, f32)>;
}

/// A VFX note processor (the interface of `vfx::Processor`; the processors live
/// in the VFX crate).
pub trait NoteProcessor {
    fn prepare(&mut self, sample_rate: f64);
    fn set_parameter(&mut self, index: i32, value: f32);
    fn program_change(&mut self, program: i32);
    fn control_output(&self, output: i32) -> f32;
}

/// The pitch-shifter pool of `core/TimeStretch.h`: the rack's stock of
/// fresh pitch shifters a keep-pitch sampler fills its pool slots from.
/// (Rust's keep-pitch shifter is per-voice, so `take` only accounts the
/// slot; the defaults keep other crates' stocks working unchanged.)
pub trait ShifterStock: Send + Sync {
    fn sample_rate(&self) -> f64 {
        0.0
    }
    fn take(&self, _kind: i32) -> Option<Box<crate::keep_pitch::KeepPitchShifter>> {
        None
    }
    fn max_prime_length(&self, _kind: i32) -> i32 {
        0
    }
    fn max_clip_prime_length(&self, _kind: i32) -> i32 {
        0
    }
}

/// `ShifterStock::kindOf`: transients/beats take the kind-1 shifters.
pub fn shifter_kind_of(method: lynx_core::song::values::StretchMethod) -> i32 {
    use lynx_core::song::values::StretchMethod;
    match method {
        StretchMethod::Transients | StretchMethod::Beats => 1,
        _ => 0,
    }
}

/// A voice property (`vfx::Prop`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum Prop {
    Velocity = 0,
    Pitch = 1,
    Pan = 2,
    ModX = 3,
    ModY = 4,
}

/// The C++ Instrument's private note-identity fields.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoteIdentity {
    pub wheel: f32,
    pub on_note_id: u32,
    pub off_note_id: u32,
}

/// The FL generators that keep one sounding note per key: a second note of a
/// held key takes the key over, and only the last note's end ends the sound.
#[derive(Clone, Copy, Debug)]
pub struct KeyOwners {
    owner: [u32; KEYS],
}

impl Default for KeyOwners {
    fn default() -> Self {
        Self { owner: [0; KEYS] }
    }
}

impl KeyOwners {
    pub fn start(&mut self, key: i32, id: u32) {
        if (0..KEYS as i32).contains(&key) {
            self.owner[key as usize] = id;
        }
    }

    /// A note off of `key` with note id `id` (0 = none) ends the key's sound.
    pub fn ends(&self, key: i32, id: u32) -> bool {
        id == 0
            || key < 0
            || key >= KEYS as i32
            || self.owner[key as usize] == 0
            || self.owner[key as usize] == id
    }
}

/// One note a hosted plugin sent out (`Instrument::MidiOutNote`).
#[derive(Clone, Copy, Debug)]
pub struct MidiOutNote {
    pub key: i32,
    pub velocity: f32, // 0 = note off
}

impl Default for MidiOutNote {
    fn default() -> Self {
        Self { key: 60, velocity: 0.0 }
    }
}

/// One short MIDI message with its sample in the chunk (`Instrument::HardwareMidi`).
#[derive(Clone, Copy, Debug)]
pub struct HardwareMidi {
    pub sample: i32,
    pub size: u8,
    pub source: u8,
    pub bytes: [u8; 3],
}

impl Default for HardwareMidi {
    fn default() -> Self {
        Self { sample: 0, size: 0, source: 0, bytes: [0; 3] }
    }
}

/// A note a hosted plugin played itself (`Instrument::OwnNote`).
#[derive(Clone, Copy, Debug)]
pub struct OwnNote {
    pub sample: i32,
    pub key: u8,
    pub midi_channel: u8,
    pub velocity: f32, // 0 = note off
}

impl Default for OwnNote {
    fn default() -> Self {
        Self { sample: 0, key: 60, midi_channel: 0, velocity: 0.0 }
    }
}

/// One event a generator Patcher's VFX nodes send to its MIDI ports.
#[derive(Clone, Copy, Debug)]
pub struct PortEvent {
    pub port: i32,
    pub key: i32,
    pub channel: i32,
    pub prop: i32, // >= 0: a voice property with value; -1: a note on/off
    pub value: f32,
    pub pan: f32,
    pub cents: f32,
    pub mod_x: f32,
    pub mod_y: f32,
    pub release: f32,
}

impl Default for PortEvent {
    fn default() -> Self {
        Self {
            port: 0,
            key: 60,
            channel: 0,
            prop: -1,
            value: 0.0,
            pan: 0.0,
            cents: 0.0,
            mod_x: 0.5,
            mod_y: 0.5,
            release: 0.5,
        }
    }
}

/// The instrument interface (`lynx::Instrument`).
///
/// Only the five methods the C++ makes pure virtual are required; every other
/// method has the C++ default body. Implementations keep a [`NoteIdentity`] for
/// the note-id / pitch-wheel state the C++ keeps in private fields.
pub trait Instrument {
    fn prepare(&mut self, sample_rate: f64);
    fn note_on(&mut self, key: i32, velocity: f32);
    fn note_off(&mut self, key: i32);
    fn all_notes_off(&mut self);
    fn render(&mut self, left: &mut [f32], right: &mut [f32], n: usize, gain_left: f32, gain_right: f32);

    /// The note-id / pitch-wheel state (the C++ private fields).
    fn note_identity(&self) -> &NoteIdentity;
    fn note_identity_mut(&mut self) -> &mut NoteIdentity;

    fn note_on_at(&mut self, key: i32, velocity: f32, _start_seconds: f64) {
        self.note_on(key, velocity);
    }
    fn cut(&mut self) {
        self.all_notes_off();
    }
    fn set_fast_declick(&mut self, _fast: bool) {}
    fn set_pan_triangular(&mut self, _triangular: bool) {}
    fn set_fl_wrapper_velocity(&mut self, _on: bool) {}
    fn note_on_midi(&mut self, key: i32, velocity: f32, _midi_channel: i32) {
        self.note_on(key, velocity);
    }
    fn note_off_midi(&mut self, key: i32, _midi_channel: i32) {
        self.note_off(key);
    }
    fn note_on_port(&mut self, _port: i32, key: i32, velocity: f32, midi_channel: i32) {
        self.note_on_midi(key, velocity, midi_channel);
    }
    fn note_off_port(&mut self, _port: i32, key: i32, midi_channel: i32) {
        self.note_off_midi(key, midi_channel);
    }
    fn midi_message(&mut self, _bytes: &[u8]) {}
    fn pitch_bend(&mut self, semitones: f32) {
        self.note_identity_mut().wheel = if semitones.is_finite() { semitones * 100.0 } else { 0.0 };
    }
    /// The wheel the rack adds to this channel's pitch (cents).
    fn wheel_cents(&self) -> f32 {
        self.note_identity().wheel
    }
    fn set_live_pitch(&mut self, _cents: f32) {}
    fn set_channel_pitch_now(&mut self, knob: f32, rest: f32) {
        self.set_live_pitch(knob + rest);
    }
    fn control_change(&mut self, _cc: i32, _value: f32) {}
    fn prepare_key_shift(&mut self, _sample_rate: f64) {}
    fn use_shifter_stock(&mut self, _stock: Option<Arc<dyn ShifterStock>>, _make_now: i32) {}
    fn longest_voice_seconds(&self) -> f64 {
        f64::INFINITY
    }
    fn pitch_shifters_held(&self) -> i32 {
        0
    }
    fn set_channel_levels(&mut self, _pan: f32, _volume: f32) {}
    fn set_voice_shaper(&mut self, _shaper: Option<&mut dyn VoiceShaper>) {}
    fn set_parameter(&mut self, _index: i32, _value: f32) {}
    fn takes_timed_parameters(&self) -> bool {
        false
    }
    fn set_parameter_at(&mut self, _index: i32, _value: f32, _offset: i32) {}
    fn parameter_value(&self, _index: i32) -> f32 {
        -1.0
    }
    fn latency_samples(&self) -> i32 {
        0
    }
    fn slide_to(&mut self, _key: i32, _cents: f32, _samples: f32) {}
    fn follows_channel_porta(&self) -> bool {
        false
    }
    fn follows_slides(&self) -> bool {
        self.follows_channel_porta()
    }
    fn play_position(&self) -> f32 {
        -1.0
    }
    fn set_next_clip_pitch(&mut self, _semitones: f32) {}
    fn set_next_clip_stretch(&mut self, _stretch: f32) {}
    fn set_clip_shift(&mut self, _on: bool) {}
    fn set_next_clip_fades(
        &mut self,
        _elapsed: f32,
        _remaining: f32,
        _fade_in: f32,
        _fade_out: f32,
        _shape: u16,
        _in_tension: f32,
        _out_tension: f32,
    ) {
    }
    fn set_next_clip_envelope(&mut self, _index: i32, _tick: f64) {}
    fn set_clip_envelopes(&mut self, _table: &[ClipEnvelope], _ticks_per_sample: f64) {}
    fn set_next_note_expression(&mut self, _pan: f32, _cents: f32, _porta: bool) {}
    fn set_next_note_gain(&mut self, _gain: f32) -> bool {
        false
    }
    fn set_next_note_modulation(&mut self, _mod_x: f32, _mod_y: f32) {}
    fn set_next_note_release(&mut self, _velocity: f32) {}
    fn set_next_note_fine_pitch(&mut self, _cents: f32) {}
    fn transport_stopped(&mut self) {
        self.all_notes_off();
    }
    fn transport_started(&mut self) {}
    fn panic(&mut self) {
        self.all_notes_off();
    }
    fn transport_reset(&mut self) {
        self.panic();
    }
    fn configure(&mut self, _channel: &ChannelDef, _bpm: f64) {}
    fn settle_new(&mut self) {}
    fn control_output(&self, _output: i32) -> f32 {
        0.0
    }
    fn control_sent(&self, _output: i32) -> bool {
        true
    }
    fn selected_program(&self) -> i32 {
        -1
    }
    fn set_song_position(&mut self, _ticks: f64) {}
    fn set_song_tempo(&mut self, _bpm: f64) {}
    fn set_tempo_ratio(&mut self, _ratio: f64, _moves: bool) {}
    fn idle(&self) -> bool {
        false
    }
    fn set_stopped_sleep(&mut self, _on: bool) {}
    fn take_midi_output(&mut self, _out: &mut [MidiOutNote], _max: usize) -> usize {
        0
    }
    fn take_midi_messages(&mut self, _out: &mut [u32], _max: usize) -> usize {
        0
    }
    fn set_hardware_midi(&mut self, _on: bool) {}
    fn take_hardware_midi(&mut self, _out: &mut [HardwareMidi], _max: usize) -> usize {
        0
    }
    fn set_record_own_notes(&mut self, _on: bool) {}
    fn take_own_notes(&mut self, _out: &mut [OwnNote], _max: usize) -> usize {
        0
    }
    fn set_note_source(&mut self, _source: i32) {}
    fn begin_chunk(&mut self, _n: usize) {}
    fn set_hardware_io(&mut self, _input: Option<&LiveInput<'_>>, _output: Option<&mut HardwareOutput>, _offset: i32) {}
    fn aux_output_count(&self) -> i32 {
        0
    }
    fn aux_output_track(&self, _k: i32) -> i32 {
        -1
    }
    fn aux_output_data(&self, _k: i32, _side: i32) -> Option<&[f32]> {
        None
    }
    fn note_processor(&mut self) -> Option<&mut dyn NoteProcessor> {
        None
    }
    fn set_next_note_colour(&mut self, _colour: i32) {}
    fn voice_property(&mut self, _key: i32, _prop: Prop, _value: f32) {}
    fn note_expression(&mut self, key: i32, prop: Prop, value: f32, base_cents: f32) {
        self.voice_property(key, prop, if prop == Prop::Pitch { value + base_cents } else { value });
    }
    fn voice_property_port(&mut self, _port: i32, _key: i32, _prop: Prop, _value: f32, _midi_channel: i32) {}
    fn take_port_events(&mut self, _out: &mut [PortEvent], _max: usize) -> usize {
        0
    }

    // Note identity (the C++ public setters and protected readers).
    fn set_next_note_id(&mut self, id: u32) {
        self.note_identity_mut().on_note_id = id;
    }
    fn set_next_note_off_id(&mut self, id: u32) {
        self.note_identity_mut().off_note_id = id;
    }
    fn starting_note_id(&self) -> u32 {
        self.note_identity().on_note_id
    }
    fn ending_note_id(&self) -> u32 {
        self.note_identity().off_note_id
    }
    fn ends_voice(&self, voice_key: i32, voice_note_id: u32, key: i32) -> bool {
        voice_key == key && (self.ending_note_id() == 0 || voice_note_id == self.ending_note_id())
    }
}

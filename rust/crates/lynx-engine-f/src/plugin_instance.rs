//! Port of the `PluginInstrument` / `PluginEffect` wrappers of `src/engine/PluginHost.cpp`: the MIDI and note
//! state machine around a hosted plugin, and the helpers it uses from `src/core/HostNotePitch.h` and
//! `src/core/Mpe.h`.
//!
//! The JUCE `AudioPluginInstance` (processing, parameters, editors, callback locks) is the SDK boundary:
//! [`HostedInstance`] is what the wrappers need from it. Everything the wrappers decide is here: the note
//! bookkeeping (which key a note went out on, its tuning and tag), velocity laws, pitch bend / slides, MPE
//! member channels and expressions, the bounded MIDI queue with its recovery, and the plugin's MIDI / note
//! output buffers.

use crate::plugin_host::FixedBlock;
use lynx_core::{gensmart, midicontrols};

// ---------------------------------------------------------------------------------------------------------------
// Host note pitch (core/HostNotePitch.h)
// ---------------------------------------------------------------------------------------------------------------

/// The formats a hosted plugin takes notes in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NoteFormat {
    /// VST2, AU, anything that takes MIDI notes.
    #[default]
    Midi,
    Vst3,
    Clap,
}

/// A note's key and fine pitch as it goes out.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sent {
    /// The MIDI key the note goes out on (0..127).
    pub key: i32,
    /// Cents on top of it (VST3 note tuning; MIDI-only formats drop it).
    pub tuning: f32,
}

/// `hostpitch::of`: FL's wrapper law, `(Final.Pitch + 6000) * 0.01`, in single precision. VST2 / MIDI rounds to the
/// key (ties to even), VST3 keeps the rest as tuning, CLAP truncates towards zero.
pub fn sent_of(key: i32, cents: f32, format: NoteFormat) -> Sent {
    let cents = if cents.is_finite() { cents } else { 0.0 };
    let pitch = ((key - 60) as f32 * 100.0 + cents + 6000.0) * 0.01;
    let whole = match format {
        NoteFormat::Clap => pitch.trunc(),
        _ => pitch.round_ties_even(),
    };
    Sent {
        key: whole.clamp(0.0, 127.0) as i32,
        tuning: if format == NoteFormat::Vst3 { (pitch - whole) * 100.0 } else { 0.0 },
    }
}

/// `hostpitch::flWrapperVelocity`: a project with FL's levels sends `Round(velocity * 128)`, clamped to 1..127.
pub fn fl_wrapper_velocity(velocity: f32) -> u8 {
    if !(velocity > 0.0) {
        return 1;
    }
    let v = (velocity.min(1.0) * 128.0).round_ties_even() as i32;
    v.clamp(1, 127) as u8
}

/// JUCE's `MidiMessage::floatValueToMidiByte`: `round (127 v)`, clamped.
pub fn midi_byte(velocity: f32) -> u8 {
    (velocity.clamp(0.0, 1.0) * 127.0).round_ties_even().clamp(0.0, 127.0) as u8
}

/// The key each sounding note went out on (so its note off goes to the same one), and the tunings waiting for the
/// VST3 host to pick up with their note ons.
#[derive(Clone, Debug)]
pub struct SentKeys {
    played_keys: [Vec<i32>; 128],
    tuning: [Vec<f32>; 128],
    on_tags: [Vec<u32>; 128],
    off_tags: [Vec<u32>; 128],
}

impl Default for SentKeys {
    fn default() -> Self {
        Self {
            played_keys: std::array::from_fn(|_| Vec::new()),
            tuning: std::array::from_fn(|_| Vec::new()),
            on_tags: std::array::from_fn(|_| Vec::new()),
            off_tags: std::array::from_fn(|_| Vec::new()),
        }
    }
}

impl SentKeys {
    const SLOTS: usize = 4;

    pub fn on(&mut self, key: i32, sent: Sent) {
        let p = &mut self.played_keys[(key & 127) as usize];
        if p.len() == Self::SLOTS {
            p.remove(0);
        }
        p.push(sent.key);
        let t = &mut self.tuning[(sent.key & 127) as usize];
        if t.len() == Self::SLOTS {
            t.remove(0);
        }
        t.push(sent.tuning);
    }

    /// The key the oldest sounding note of `key` went out on (`key` itself if none).
    pub fn off(&mut self, key: i32) -> i32 {
        let p = &mut self.played_keys[(key & 127) as usize];
        if p.is_empty() {
            return key;
        }
        p.remove(0)
    }

    /// The key the newest sounding note of `key` went out on.
    pub fn sent_for(&self, key: i32) -> i32 {
        self.played_keys[(key & 127) as usize].last().copied().unwrap_or(key)
    }

    /// The VST3 host's note on for `sent_key`: its tuning (0 when none waits).
    pub fn take_tuning(&mut self, sent_key: i32) -> f32 {
        let t = &mut self.tuning[(sent_key & 127) as usize];
        if t.is_empty() { 0.0 } else { t.remove(0) }
    }

    pub fn clear_tunings(&mut self) {
        for t in &mut self.tuning {
            t.clear();
        }
    }

    /// Queues the LYNX note id an outgoing note on / off belongs to.
    pub fn tag(&mut self, note_on: bool, sent_key: i32, id: u32) {
        let tags = if note_on { &mut self.on_tags } else { &mut self.off_tags };
        let t = &mut tags[(sent_key & 127) as usize];
        if t.len() == 8 {
            t.remove(0);
        }
        t.push(id);
    }

    pub fn take_tag(&mut self, note_on: bool, sent_key: i32) -> u32 {
        let tags = if note_on { &mut self.on_tags } else { &mut self.off_tags };
        let t = &mut tags[(sent_key & 127) as usize];
        if t.is_empty() { 0 } else { t.remove(0) }
    }

    pub fn clear_tags(&mut self) {
        for t in &mut self.on_tags {
            t.clear();
        }
        for t in &mut self.off_tags {
            t.clear();
        }
    }

    pub fn clear(&mut self) {
        self.played_keys = std::array::from_fn(|_| Vec::new());
        self.tuning = std::array::from_fn(|_| Vec::new());
        self.clear_tags();
    }
}

// ---------------------------------------------------------------------------------------------------------------
// MPE (core/Mpe.h)
// ---------------------------------------------------------------------------------------------------------------

pub const MPE_MAX_MEMBERS: i32 = 15;
pub const MPE_DEFAULT_BEND_RANGE: f32 = 48.0;
/// One channel slot per member: a key struck again keeps every sounding note.
const MPE_SLOTS: usize = MPE_MAX_MEMBERS as usize;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Expr {
    Pitch,
    Timbre,
    Pressure,
}

/// `mpe::bendValue`: cents over the range, as a 14-bit pitch wheel value.
pub fn bend_value(cents: f32, range_semitones: f32) -> i32 {
    if !cents.is_finite() || range_semitones <= 0.0 {
        return 8192;
    }
    let x = (cents / (range_semitones * 100.0)).clamp(-1.0, 1.0);
    8192 + (if x >= 0.0 { x * 8191.0 } else { x * 8192.0 }).round() as i32
}

/// `mpe::timbreOfModX`.
pub fn timbre_of_mod_x(mod_x: f32) -> i32 {
    let x = if mod_x.is_finite() { mod_x.clamp(0.0, 1.0) } else { 0.5 };
    let v = if x >= 0.5 { 64.0 + (x - 0.5) * 126.0 } else { x * 128.0 };
    (v.round() as i32).clamp(0, 127)
}

/// `mpe::pressureOfModY`: pressure 0..1 is Mod Y 0.5..1.
pub fn pressure_of_mod_y(mod_y: f32) -> f32 {
    if mod_y.is_finite() { ((mod_y - 0.5) * 2.0).clamp(0.0, 1.0) } else { 0.0 }
}

/// The member channels of an MPE zone: a note on takes a free one, its note off frees it.
/// A key can sound more than once (struck again without its off): each note keeps its channel,
/// and the note offs free them oldest first.
#[derive(Clone, Debug)]
pub struct MpeNotes {
    members: i32,
    channels_of_key: [[i32; MPE_SLOTS]; 128],
    count: [u8; 128],
    used: [bool; 16],
}

impl Default for MpeNotes {
    fn default() -> Self {
        Self { members: MPE_MAX_MEMBERS, channels_of_key: [[0; MPE_SLOTS]; 128], count: [0; 128], used: [false; 16] }
    }
}

impl MpeNotes {
    pub fn set_members(&mut self, n: i32) {
        self.members = n.clamp(1, MPE_MAX_MEMBERS);
    }

    pub fn reset(&mut self) {
        self.channels_of_key = [[0; MPE_SLOTS]; 128];
        self.count = [0; 128];
        self.used = [false; 16];
    }

    /// A free member channel (1..=members), 0 when all are taken.
    pub fn note_on(&mut self, key: i32) -> i32 {
        let k = (key & 127) as usize;
        if self.count[k] as usize == MPE_SLOTS {
            return 0; // (every member channel is already this key's)
        }
        for channel in 1..=self.members {
            if !self.used[channel as usize] {
                self.used[channel as usize] = true;
                self.channels_of_key[k][self.count[k] as usize] = channel;
                self.count[k] += 1;
                return channel;
            }
        }
        0
    }

    /// The channel the key's oldest sounding note took, -1 when none.
    pub fn note_off(&mut self, key: i32) -> i32 {
        let k = (key & 127) as usize;
        if self.count[k] == 0 {
            return -1;
        }
        let channel = self.channels_of_key[k][0];
        for i in 1..self.count[k] as usize {
            self.channels_of_key[k][i - 1] = self.channels_of_key[k][i];
        }
        self.count[k] -= 1;
        self.used[channel as usize] = false;
        channel
    }

    /// The channel of the key's newest sounding note (-1 when none).
    pub fn channel_of(&self, key: i32) -> i32 {
        let k = (key & 127) as usize;
        if self.count[k] == 0 {
            -1
        } else {
            self.channels_of_key[k][self.count[k] as usize - 1]
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// MIDI buffers and note bookkeeping
// ---------------------------------------------------------------------------------------------------------------

/// One MIDI event and its sample offset in the block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MidiEvent {
    pub offset: i32,
    pub bytes: Vec<u8>,
}

/// A bounded MIDI queue (JUCE's `MidiBuffer` with LYNX's budget).
#[derive(Clone, Debug, Default)]
pub struct MidiBuffer {
    events: Vec<MidiEvent>,
}

impl MidiBuffer {
    pub fn add(&mut self, bytes: &[u8], offset: i32) {
        self.events.push(MidiEvent { offset, bytes: bytes.to_vec() });
    }

    pub fn clear(&mut self) {
        self.events.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    pub fn len(&self) -> usize {
        self.events.len()
    }

    pub fn events(&self) -> &[MidiEvent] {
        &self.events
    }

    /// The bytes the queue holds, with room for an event header each (the C++ `MidiBuffer::data.size`).
    pub fn bytes(&self) -> usize {
        self.events.iter().map(|e| e.bytes.len() + 16).sum()
    }

    pub fn drain(&mut self) -> Vec<MidiEvent> {
        std::mem::take(&mut self.events)
    }
}

/// A 16 x 128 key mask.
#[derive(Clone, Debug)]
pub struct KeyMask {
    held: [[bool; 128]; 16],
}

impl Default for KeyMask {
    fn default() -> Self {
        Self { held: std::array::from_fn(|_| [false; 128]) }
    }
}

impl KeyMask {
    pub fn set(&mut self, channel: i32, key: i32, on: bool) {
        self.held[(channel & 15) as usize][(key & 127) as usize] = on;
    }

    pub fn held(&self, channel: i32, key: i32) -> bool {
        self.held[(channel & 15) as usize][(key & 127) as usize]
    }

    pub fn clear(&mut self) {
        self.held = [[false; 128]; 16];
    }
}

/// Notes the plugin actually received, for the recovery after a MIDI overflow.
#[derive(Clone, Debug, Default)]
pub struct HeldKeys {
    keys: KeyMask,
}

impl HeldKeys {
    pub fn hold(&mut self, channel: i32, key: i32, on: bool) {
        self.keys.set(channel, key, on);
    }

    /// A note off for every held key, in channel then key order.
    pub fn release_all(&mut self, mut send: impl FnMut(i32, i32) -> bool) {
        for channel in 0..16 {
            for key in 0..128 {
                if self.keys.held(channel, key) {
                    send(channel, key);
                }
            }
        }
        self.keys.clear();
    }
}

/// Echo guard of the plugin's own notes: a note on of a key it was sent within the window is its echo (a "MIDI
/// thru" plugin), and so is the note off of a key whose note on was not its own.
#[derive(Clone, Debug)]
pub struct EchoGuard {
    last_in: [Option<i64>; 128],
    own_on: [bool; 128],
}

impl Default for EchoGuard {
    fn default() -> Self {
        Self { last_in: [None; 128], own_on: [false; 128] }
    }
}

impl EchoGuard {
    pub fn note_in(&mut self, key: i32, samples_seen: i64) {
        self.last_in[(key & 127) as usize] = Some(samples_seen);
    }

    pub fn note_out(&mut self, key: i32, note_on: bool, samples_seen: i64, window: i64) -> bool {
        let k = (key & 127) as usize;
        if note_on {
            let own = self.last_in[k].is_none_or(|sent| samples_seen - sent > window);
            self.own_on[k] = own;
            own
        } else {
            let own = self.own_on[k];
            self.own_on[k] = false;
            own
        }
    }
}

/// Seconds of echo window (`ownnotes::echoSeconds`).
pub const ECHO_SECONDS: f64 = 0.05;

/// A note of the plugin's own, for a take.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct OwnNote {
    pub sample: i64,
    pub key: u8,
    pub midi_channel: u8,
    pub velocity: f32,
}

/// The plugin's MIDI out, as LYNX's generator MIDI Out port takes it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MidiOutNote {
    pub key: i32,
    pub velocity: f32,
}

/// A channel message to the hardware outputs on the wrapper's output port.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HardwareMidi {
    pub sample: i64,
    pub size: u8,
    pub source: u8,
    pub bytes: [u8; 3],
}

// ---------------------------------------------------------------------------------------------------------------
// The SDK boundary
// ---------------------------------------------------------------------------------------------------------------

/// A prepared hosted plugin instance: the calls the wrappers make into JUCE.
pub trait HostedInstance {
    fn sample_rate(&self) -> f64;
    fn block_size(&self) -> i32;
    fn produces_midi(&self) -> bool;
    /// Runs one block; the MIDI buffer holds the input, then the plugin's output.
    fn process_block(&mut self, midi: &mut MidiBuffer);
    fn parameter_value(&mut self, index: i32) -> f32;
    fn set_parameter(&mut self, index: i32, value: f32);
    /// A CLAP note expression (channel 0-based); false when the plugin takes no such expression.
    fn send_note_expression(&mut self, _channel: i32, _expression: Expr, _value: f32) -> bool {
        false
    }
    fn reset(&mut self);
    fn tail_seconds(&self) -> f64;
    /// The plugin's reported PDC latency.
    fn latency_samples(&self) -> i32 {
        0
    }
}

/// FL's wrapper options a hosted plugin follows while it runs.
#[derive(Clone, Copy, Debug)]
pub struct HostedOptions {
    pub mpe: bool,
    pub bend_range: i32,
    pub release_velocity: bool,
    pub mod_x_aftertouch: bool,
    pub all_notes_off_on_stop: bool,
    pub reset_on_flush: bool,
    pub send_loop_position: bool,
    pub send_bend_range: bool,
}

impl Default for HostedOptions {
    fn default() -> Self {
        Self {
            mpe: false,
            bend_range: 2,
            release_velocity: true,
            mod_x_aftertouch: false,
            all_notes_off_on_stop: true,
            reset_on_flush: true,
            send_loop_position: true,
            send_bend_range: true,
        }
    }
}

/// A hosted plugin as an instrument: the MIDI and note state machine.
pub struct PluginInstrument<P: HostedInstance> {
    pub plugin: P,
    pub options: HostedOptions,
    pub note_format: NoteFormat,
    pub produces_midi: bool,
    pub midi_controls: midicontrols::State,
    pub sent_keys: SentKeys,
    pub held_keys: HeldKeys,
    pub delivered_keys: KeyMask,
    pub echo_guard: EchoGuard,
    pub mpe_notes: MpeNotes,
    pub midi: MidiBuffer,
    pub midi_out: Vec<MidiOutNote>,
    pub own_notes: Vec<OwnNote>,
    pub hardware_midi: Vec<HardwareMidi>,
    pub samples_seen: i64,
    pub hardware_block_at: i64,
    pub record_own: bool,
    pub hardware_out: bool,
    pub fl_velocity: bool,
    pub notes_over: bool,
    /// The plugin crashed in a guarded call: it is never called again.
    pub crashed: bool,
    /// FL's "Reset plugin when FL Studio resets": cleared before the next block.
    pub reset_pending: bool,
    /// The play head reports positions inside the block (false for fixed blocks).
    pub bend_positions: bool,
    /// The render graph, made by `set_render_state` once the plugin's outputs are known.
    pub render: Option<RenderState>,
    /// FL's generator smart disable: the channel's switch and the wrapper's "Allow smart disable" (both on).
    pub smart_on: bool,
    /// The 4 s hold in samples at the plugin's rate.
    pub smart_hold: i64,
    /// The silence counter (the audio thread owns it).
    pub smart: gensmart::State,
    recovery_midi: bool,
    midi_overflow: bool,
    next_fine: f32,
    next_mod_x: f32,
    next_mod_y: f32,
    next_release: f32,
    last_key: i32,
    slide_now: f32,
    slide_target: f32,
    slide_left: f32,
    live_pitch: f32,
    sent_bend: i32,
    starting_note_id: fn() -> u32,
    ending_note_id: fn() -> u32,
    next_note_id: u32,
}

impl<P: HostedInstance> PluginInstrument<P> {
    /// `PluginInstrument (instance, maxBlockSize, ...)`: the MIDI queue starts with the MPE zone setup.
    pub fn new(plugin: P, options: HostedOptions) -> Self {
        let produces_midi = plugin.produces_midi();
        let mut this = Self {
            plugin,
            options,
            note_format: NoteFormat::Midi,
            produces_midi,
            midi_controls: midicontrols::State::new(),
            sent_keys: SentKeys::default(),
            held_keys: HeldKeys::default(),
            delivered_keys: KeyMask::default(),
            echo_guard: EchoGuard::default(),
            mpe_notes: MpeNotes::default(),
            midi: MidiBuffer::default(),
            midi_out: Vec::new(),
            own_notes: Vec::new(),
            hardware_midi: Vec::new(),
            samples_seen: 0,
            hardware_block_at: 0,
            record_own: false,
            hardware_out: false,
            fl_velocity: false,
            notes_over: false,
            crashed: false,
            reset_pending: false,
            bend_positions: false,
            render: None,
            smart_on: false,
            smart_hold: gensmart::hold_samples(44100.0),
            smart: gensmart::State::default(),
            recovery_midi: false,
            midi_overflow: false,
            next_fine: 0.0,
            next_mod_x: 0.5,
            next_mod_y: 0.5,
            next_release: 0.5,
            last_key: -1,
            slide_now: 0.0,
            slide_target: 0.0,
            slide_left: 0.0,
            live_pitch: 0.0,
            sent_bend: i32::MIN,
            starting_note_id: || 0,
            ending_note_id: || 0,
            next_note_id: 0,
        };
        if options.mpe {
            // The MPE zone (15 member channels, bend range 48) goes out with the first block, before any note.
            this.queue_zone_setup();
        }
        this
    }

    fn queue_zone_setup(&mut self) {
        let members = MPE_MAX_MEMBERS;
        for bytes in [[0xb0u8, 101, 0], [0xb0, 100, 6], [0xb0, 6, members as u8]] {
            self.midi.add(&bytes, 0);
        }
        for ch in 1..=members {
            for bytes in [[0xb0 | ch as u8, 101, 0], [0xb0 | ch as u8, 100, 0], [0xb0 | ch as u8, 6, 48]] {
                self.midi.add(&bytes, 0);
            }
        }
    }

    /// A note id provider (the song's note ids): the wrapper pairs a note off with its own note on.
    pub fn set_note_ids(&mut self, starting: fn() -> u32, ending: fn() -> u32) {
        self.starting_note_id = starting;
        self.ending_note_id = ending;
    }

    fn starting_note_id(&mut self) -> u32 {
        self.next_note_id = self.next_note_id.wrapping_add(1);
        (self.starting_note_id)()
    }

    fn ending_note_id(&mut self) -> u32 {
        (self.ending_note_id)()
    }

    pub fn midi_velocity(&self, velocity: f32) -> u8 {
        if self.fl_velocity { fl_wrapper_velocity(velocity) } else { midi_byte(velocity) }
    }

    /// `setParameterFromUi` for a MIDI control: true when it was one (sent with the next block).
    pub fn set_parameter_from_ui(&mut self, index: i32, value: f32) -> bool {
        if self.midi_controls.set(index, value) {
            return true;
        }
        self.plugin.set_parameter(index, value);
        false
    }

    /// The plugin's parameter value, or the last queued one while the audio thread holds it.
    pub fn parameter_value(&mut self, index: i32) -> f32 {
        if index < 0 {
            return -1.0;
        }
        self.plugin.parameter_value(index)
    }

    /// `midiControlValue`: a MIDI control's last value (delegates to the controls' state).
    pub fn midi_control_value(&self, index: i32) -> f32 {
        self.midi_controls.value(index)
    }

    /// `followsChannelPorta`.
    pub fn follows_channel_porta(&self) -> bool {
        true
    }

    pub fn flush_midi_controls(&mut self) {
        let mut events = Vec::new();
        self.midi_controls.flush(0, |bytes| events.push(bytes.to_vec()));
        for bytes in events {
            self.queue_midi(&bytes, 0);
        }
    }

    /// The bounded queue: an event that does not fit drops the block's optional events; the mandatory recovery
    /// note-offs always fit their own preallocation.
    pub fn queue_midi(&mut self, bytes: &[u8], offset: i32) -> bool {
        const HEADER_ALLOWANCE: usize = 16;
        let budget = if self.recovery_midi { 32768 } else { 8192 };
        if self.midi_overflow || bytes.is_empty() {
            return false;
        }
        if bytes.len() > budget - HEADER_ALLOWANCE || self.midi.bytes() > budget - bytes.len() - HEADER_ALLOWANCE {
            if self.recovery_midi {
                return false;
            }
            self.midi_overflow = true;
            self.midi.clear();
            self.sent_keys.clear_tags();
            return false;
        }
        self.midi.add(bytes, offset);
        true
    }

    /// The block is over: the recovery window closes.
    pub fn end_block(&mut self) {
        self.recovery_midi = false;
        self.midi_overflow = false;
    }

    pub fn note_on_midi(&mut self, key: i32, velocity: f32, midi_channel: i32) {
        let channel = midi_channel.clamp(0, 15);
        let key = key.clamp(0, 127);
        let byte = self.midi_velocity(velocity);
        if self.queue_midi(&[0x90 | channel as u8, key as u8, byte], 0) {
            self.tag_sent(byte > 0, channel, key, 0);
        }
        self.held_keys.hold(channel, key, true);
    }

    pub fn note_off_midi(&mut self, key: i32, midi_channel: i32) {
        let channel = midi_channel.clamp(0, 15);
        let key = key.clamp(0, 127);
        if self.queue_midi(&[0x80 | channel as u8, key as u8, 0], 0) {
            self.tag_sent(false, channel, key, 0);
        }
        self.held_keys.hold(channel, key, false);
    }

    /// `tagSent`: a note on / off just written on MIDI channel 1 queues the LYNX note it belongs to (0 = none).
    pub fn tag_sent(&mut self, note_on: bool, channel: i32, key: i32, note: u32) {
        if self.note_format == NoteFormat::Vst3 && channel == 0 {
            self.sent_keys.tag(note_on, key, note);
        }
    }

    pub fn add_bend(&mut self, offset: i32) {
        let range = self.options.bend_range.clamp(1, 48) as f32;
        let semitones = self.live_pitch / 100.0 + self.slide_now;
        let value = (8192.0 + (semitones / range).clamp(-1.0, 1.0) * 8191.0).round().clamp(0.0, 16383.0) as i32;
        if value == self.sent_bend {
            return;
        }
        self.sent_bend = value;
        let bytes = [0xe0, (value & 0x7f) as u8, ((value >> 7) & 0x7f) as u8];
        self.queue_midi(&bytes, offset);
    }

    /// A slide's bend over one block, in steps of 64 samples.
    pub fn bend_block(&mut self, count: i32, base: i32) {
        if self.slide_left <= 0.0 {
            self.add_bend(base);
            return;
        }
        let mut o = 0;
        while o < count {
            let step = 64.min(count - o) as f32;
            if self.slide_left > 0.0 {
                let t = (step / self.slide_left).min(1.0);
                self.slide_now += (self.slide_target - self.slide_now) * t;
                self.slide_left = (self.slide_left - step).max(0.0);
            }
            self.add_bend(base + o);
            o += 64;
        }
    }

    pub fn slide_to(&mut self, key: i32, samples: f32) {
        if self.last_key < 0 {
            return; // nothing sounds that could slide
        }
        self.slide_target = (key - self.last_key) as f32;
        self.slide_left = samples.max(1.0);
    }

    /// A per-note expression of an MPE member channel.
    pub fn send_expression(&mut self, channel: i32, expression: Expr, value: f32) {
        let ch = channel.clamp(1, 15) as u8 + 1;
        match expression {
            Expr::Pitch => {
                let v = bend_value(value, MPE_DEFAULT_BEND_RANGE);
                self.queue_midi(&[0xe0 | (ch - 1), (v & 0x7f) as u8, ((v >> 7) & 0x7f) as u8], 0);
            }
            Expr::Timbre => {
                let v = timbre_of_mod_x(value) as u8;
                self.queue_midi(&[0xb0 | (ch - 1), 74, v], 0);
            }
            Expr::Pressure => {
                let v = (value.clamp(0.0, 1.0) * 127.0).round() as u8;
                self.queue_midi(&[0xd0 | (ch - 1), v], 0);
            }
        }
    }

    /// A note's Mod X / Mod Y / pitch expression (MPE only).
    pub fn note_expression(&mut self, key: i32, prop: NoteProp, value: f32) {
        if !self.options.mpe || !value.is_finite() {
            return;
        }
        let played = key.clamp(0, 127);
        let k = self.sent_keys.sent_for(played);
        let channel = self.mpe_notes.channel_of(k);
        if channel < 0 {
            return;
        }
        match prop {
            NoteProp::Pitch => self.send_expression(channel, Expr::Pitch, value - (k - played) as f32 * 100.0),
            NoteProp::ModX => self.send_expression(channel, Expr::Timbre, value),
            NoteProp::ModY => self.send_expression(channel, Expr::Pressure, pressure_of_mod_y(value)),
        }
    }

    pub fn note_on(&mut self, key: i32, velocity: f32) {
        let played = key.clamp(0, 127);
        let fine = std::mem::take(&mut self.next_fine);
        if self.options.mpe {
            let sent = sent_of(played, fine, NoteFormat::Midi);
            self.sent_keys.on(played, sent);
            self.sent_keys.clear_tunings();
            let k = sent.key;
            self.last_key = k;
            self.slide_now = 0.0;
            self.slide_target = 0.0;
            self.slide_left = 0.0;
            self.add_bend(0);
            let ch = self.mpe_notes.note_on(k);
            self.send_expression(ch, Expr::Pitch, (if fine.is_finite() { fine } else { 0.0 }) - (k - played) as f32 * 100.0);
            self.send_expression(ch, Expr::Timbre, self.next_mod_x);
            self.send_expression(ch, Expr::Pressure, pressure_of_mod_y(self.next_mod_y));
            let byte = self.midi_velocity(velocity);
            let id = self.starting_note_id();
            if self.queue_midi(&[0x90 | ch as u8, k as u8, byte], 0) {
                self.tag_sent(true, ch, k, id);
            }
            self.held_keys.hold(ch, k, true);
            self.next_mod_x = 0.5;
            self.next_mod_y = 0.5;
            return;
        }
        let sent = sent_of(played, fine, self.note_format);
        self.sent_keys.on(played, sent);
        let k = sent.key;
        self.last_key = k;
        self.slide_now = 0.0;
        self.slide_target = 0.0;
        self.slide_left = 0.0;
        self.add_bend(0);
        let byte = self.midi_velocity(velocity);
        if self.queue_midi(&[0x90, k as u8, byte], 0) {
            let id = if byte > 0 { self.starting_note_id() } else { 0 };
            self.tag_sent(byte > 0, 0, k, id);
        }
        self.held_keys.hold(0, k, true);
        if self.options.mod_x_aftertouch {
            let v = (self.next_mod_x * 127.0).round().clamp(0.0, 127.0) as u8;
            self.queue_midi(&[0xa0, k as u8, v], 0);
        }
        self.next_mod_x = 0.5;
        self.next_mod_y = 0.5;
    }

    pub fn note_off(&mut self, key: i32) {
        let k = self.sent_keys.off(key.clamp(0, 127));
        let ch = if self.options.mpe { self.mpe_notes.note_off(k).max(0) } else { 0 };
        let queued = if self.options.release_velocity {
            let v = (self.next_release.clamp(0.0, 1.0) * 127.0).round() as u8;
            self.queue_midi(&[0x80 | ch as u8, k as u8, v], 0)
        } else {
            self.queue_midi(&[0x80 | ch as u8, k as u8, 0], 0)
        };
        let id = self.ending_note_id();
        if queued {
            self.tag_sent(false, ch, k, id);
        }
        self.next_release = 0.5;
        self.held_keys.hold(ch, k, false);
    }

    pub fn all_notes_off(&mut self) {
        self.release_held_keys();
        self.queue_midi(&[0xb0, 123, 0], 0);
        self.queue_midi(&[0xb0, 120, 0], 0);
    }

    pub fn release_held_keys(&mut self) {
        let mut offs = Vec::new();
        self.held_keys.release_all(|channel, key| {
            offs.push((channel, key));
            true
        });
        for (channel, key) in offs {
            if self.queue_midi(&[0x80 | channel as u8, key as u8, 0], 0) {
                self.tag_sent(false, channel, key, 0);
            }
        }
        self.mpe_notes.reset();
        self.sent_keys.played_keys = std::array::from_fn(|_| Vec::new());
    }

    pub fn transport_stopped(&mut self) {
        if self.options.all_notes_off_on_stop {
            self.all_notes_off();
        } else {
            self.release_held_keys();
        }
    }

    pub fn panic(&mut self) {
        self.all_notes_off();
        if self.options.reset_on_flush {
            self.plugin.reset();
        }
    }

    /// The plugin's output MIDI: its notes for the MIDI Out port and a take, and the hardware messages.
    pub fn remember_midi(&mut self, events: &[MidiEvent]) {
        for event in events {
            if event.bytes.len() < 3 {
                continue;
            }
            let status = event.bytes[0] & 0xf0;
            let channel = event.bytes[0] & 0x0f;
            if status == 0x90 || status == 0x80 {
                self.delivered_keys.set(channel as i32, event.bytes[1] as i32, status == 0x90 && event.bytes[2] != 0);
            }
            if status == 0x90 && event.bytes[2] != 0 {
                self.echo_guard.note_in(event.bytes[1] as i32 & 0x7f, self.samples_seen);
            }
        }
    }

    /// The recovery after an overflow: only notes actually delivered before the gap are released, never a burst of
    /// missed note ons.
    pub fn recover_midi(&mut self) {
        if !self.midi_overflow {
            return;
        }
        self.midi.clear();
        self.sent_keys.clear_tags();
        let mut offs = Vec::new();
        for ch in 0..16 {
            for key in 0..128 {
                if self.delivered_keys.held(ch, key) {
                    offs.push([0x80 | ch as u8, key as u8, 0]);
                }
            }
        }
        self.midi_overflow = false;
        self.recovery_midi = true;
        for bytes in offs {
            self.queue_midi(&bytes, 0);
        }
        self.sent_bend = -1;
        self.midi_controls.resend();
        self.flush_midi_controls();
    }

    /// The plugin's MIDI buffer after a block: its notes to the MIDI Out port and to a take.
    pub fn collect_midi_output(&mut self, buffer: &[MidiEvent]) {
        if !self.produces_midi {
            return;
        }
        let window = (ECHO_SECONDS * self.plugin.sample_rate().max(1.0)) as i64;
        for event in buffer {
            if event.bytes.len() < 3 {
                continue;
            }
            let status = event.bytes[0] & 0xf0;
            let note_on = status == 0x90 && event.bytes[2] != 0;
            let note_off = status == 0x80 || (status == 0x90 && event.bytes[2] == 0);
            if note_on || note_off {
                let key = event.bytes[1].min(127) as i32;
                self.midi_out.push(MidiOutNote {
                    key,
                    velocity: if note_on { event.bytes[2] as f32 / 127.0 } else { 0.0 },
                });
                if self.record_own {
                    let own = self.echo_guard.note_out(key, note_on, self.samples_seen, window);
                    if own {
                        self.own_notes.push(OwnNote {
                            sample: self.hardware_block_at + event.offset.max(0) as i64,
                            key: key as u8,
                            midi_channel: (event.bytes[0] & 0x0f).min(15),
                            velocity: if note_on { event.bytes[2] as f32 / 127.0 } else { 0.0 },
                        });
                    }
                }
            }
            if self.hardware_out && (2..=3).contains(&event.bytes.len()) && (0x80..0xf0).contains(&event.bytes[0]) {
                let mut bytes = [0u8; 3];
                bytes[..event.bytes.len()].copy_from_slice(&event.bytes);
                self.hardware_midi.push(HardwareMidi {
                    sample: self.hardware_block_at + event.offset.max(0) as i64,
                    size: event.bytes.len() as u8,
                    source: 0,
                    bytes,
                });
            }
        }
    }

    pub fn take_midi_output(&mut self, max: usize) -> Vec<MidiOutNote> {
        let count = max.min(self.midi_out.len());
        self.midi_out.drain(..count).collect()
    }

    pub fn take_own_notes(&mut self, max: usize) -> Vec<OwnNote> {
        let count = max.min(self.own_notes.len());
        self.own_notes.drain(..count).collect()
    }

    pub fn take_hardware_midi(&mut self, max: usize) -> Vec<HardwareMidi> {
        let count = max.min(self.hardware_midi.len());
        self.hardware_midi.drain(..count).collect()
    }

    /// One block: MIDI controls, bend, the plugin's process, then its output MIDI.
    pub fn run_block(&mut self) {
        self.flush_midi_controls();
        self.remember_midi(&self.midi.events().to_vec());
        let mut midi = std::mem::take(&mut self.midi);
        self.plugin.process_block(&mut midi);
        let output = midi.drain();
        self.collect_midi_output(&output);
        self.samples_seen += self.plugin.block_size() as i64;
    }

    /// `configure`'s smart-disable part: the channel's "Smart disable", the wrapper's "Allow smart disable", and
    /// the hold at the plugin's rate.
    pub fn configure_smart(&mut self, smart_disable: bool, allow_smart_disable: bool) {
        self.smart_hold = gensmart::hold_samples(self.plugin.sample_rate());
        self.smart_on = smart_disable && allow_smart_disable;
    }

    /// `idle`: the rack may skip this channel. Both switches on, 4 s of silent output with nothing sent to it,
    /// and nothing queued (a note, a MIDI message, a reset). `global_smart_disable` is Settings › Audio › CPU.
    pub fn idle(&self, global_smart_disable: bool) -> bool {
        self.smart_on
            && global_smart_disable
            && self.smart.asleep(self.smart_hold)
            && self.midi.is_empty()
            && self.render.as_ref().map_or(true, |r| r.pending.is_empty())
            && !self.reset_pending
            && !self.crashed
    }

    /// `noteSmartBlock`: a rendered block, for the silence counter. With smart disable off it stays awake; with it
    /// on, a block with no events whose output is silent counts towards the hold, and events or sound reset it.
    pub fn note_smart_block(&mut self, n: i32, events: bool, channels: &[Vec<f32>]) {
        if !self.smart_on {
            self.smart.wake();
            return;
        }
        let views: Vec<Option<&[f32]>> = channels.iter().map(|c| Some(c.as_slice())).collect();
        let quiet = !events && gensmart::silent(&views, n.max(0) as usize);
        self.smart.rendered(n, events, quiet);
    }
}

/// The note properties a note expression carries (`vfx::Prop`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteProp {
    Pitch,
    ModX,
    ModY,
}

/// A hosted plugin as an effect: its tail and parameters.
pub struct PluginEffect<P: HostedInstance> {
    pub plugin: P,
    pub declares_tail: bool,
    pub crashed: bool,
    pub options: HostedOptions,
    pub midi_controls: midicontrols::State,
    pub midi: MidiBuffer,
    /// The effect render graph, made by `set_effect_render` once the plugin's buses are known.
    pub render: Option<EffectRenderState>,
    /// FL's "Reset plugin when FL Studio resets": cleared before the next block.
    pub reset_pending: bool,
}

impl<P: HostedInstance> PluginEffect<P> {
    pub fn new(plugin: P, declares_tail: bool) -> Self {
        Self {
            plugin,
            declares_tail,
            crashed: false,
            options: HostedOptions::default(),
            midi_controls: midicontrols::State::new(),
            midi: MidiBuffer::default(),
            render: None,
            reset_pending: false,
        }
    }

    pub fn set_effect_render(&mut self, state: EffectRenderState) {
        self.render = Some(state);
    }

    /// `transportReset`: with "Reset plugin when FL Studio resets", reset before the next block.
    pub fn transport_reset(&mut self) {
        if self.options.reset_on_flush {
            self.reset_pending = true;
        }
    }

    fn flush_midi_controls(&mut self) {
        let mut events = Vec::new();
        self.midi_controls.flush(0, |bytes| events.push(bytes.to_vec()));
        for bytes in events {
            self.midi.add(&bytes, 0);
        }
    }

    /// `process` (PluginHost.cpp): the effect render graph. Dry bypass while crashed, locked out, or when the
    /// parameter flush fails; the sidechain and the replacement main input are this call's only (a later call
    /// without them hears the slot's own input and silence on the side bus again).
    pub fn process_render(&mut self, left: &mut [f32], right: &mut [f32], n: usize, inputs: EffectInputs<'_>, timed: &[(i32, i32, f32)])
    where
        P: RenderHost,
    {
        if self.render.is_none() || self.crashed || self.render.as_ref().is_some_and(|s| s.crashed) {
            return;
        }
        if !self.plugin.try_lock() {
            if let Some(fixed) = &mut self.render.as_mut().unwrap().fixed {
                fixed.clear();
            }
            return;
        }
        if std::mem::take(&mut self.reset_pending) {
            self.plugin.reset();
        }
        if !self.plugin.flush_parameters() {
            return;
        }
        self.flush_midi_controls();
        let state = self.render.as_mut().unwrap();
        state.process(&mut self.plugin, &mut self.midi, left, right, n, inputs, timed);
        if state.crashed {
            self.crashed = true;
        }
    }

    /// `setSideInputActive` (issue #109): the side bus is laid out again only when the plugin has one, the
    /// state actually changes, and it has not crashed. The block that meets the change plays dry in the C++
    /// (the layout lock); here the re-layout is the host's `set_side_bus_active`.
    pub fn set_side_input_active(&mut self, on: bool) -> bool
    where
        P: RenderHost,
    {
        let Some(state) = self.render.as_mut() else { return false };
        if !state.side_bus || state.crashed || self.crashed || on == (state.side_channel >= 0) {
            return false;
        }
        self.plugin.set_side_bus_active(on);
        let buses = self.plugin.input_buses();
        let first = self.plugin.side_input_first_channel();
        let total = state.channels;
        state.apply_side_profile(&buses, first, total);
        on == (state.side_channel >= 0)
    }

    /// `latencySamples`: 0 after a crash, else the plugin's latency and the fixed block's.
    pub fn latency_samples(&self) -> i32 {
        if self.crashed {
            return 0;
        }
        self.plugin.latency_samples() + self.render.as_ref().map_or(0, |r| r.fixed_latency() as i32)
    }

    /// -1: no tail announced (or an infinite / absurd one, over an hour).
    pub fn tail_samples(&self) -> i32 {
        if !self.declares_tail || self.crashed {
            return -1;
        }
        let seconds = self.plugin.tail_seconds();
        if !seconds.is_finite() || seconds < 0.0 || seconds > 3600.0 {
            return -1;
        }
        let rate = self.plugin.sample_rate();
        let rate = if rate > 0.0 { rate } else { 44100.0 };
        (seconds * rate).ceil() as i32 + self.latency_samples()
    }

    pub fn parameter_value(&mut self, index: i32) -> f32 {
        if self.crashed || index < 0 {
            return -1.0;
        }
        self.plugin.parameter_value(index)
    }

    pub fn set_parameter(&mut self, index: i32, value: f32) {
        if self.crashed || self.midi_controls.set(index, value) {
            return;
        }
        self.plugin.set_parameter(index, value);
    }

    /// `midiControlValue`: a MIDI control's last value (delegates to the controls' state).
    pub fn midi_control_value(&self, index: i32) -> f32 {
        self.midi_controls.value(index)
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The effect render graph (PluginHost.cpp PluginEffect::process / routeOutputs / findSideChannel)
// ---------------------------------------------------------------------------------------------------------------

/// One input bus of a hosted plugin, as the side-input laws need it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InputBusProfile {
    pub channels: i32,
    pub enabled: bool,
}

/// `hasSideBus`: the plugin has a second input bus, on or off.
pub fn has_side_bus(buses: &[InputBusProfile]) -> bool {
    buses.len() >= 2
}

/// `sideInputChannels`: bus 1's channels when it is enabled, else 0.
pub fn side_input_channels(buses: &[InputBusProfile]) -> i32 {
    if buses.len() >= 2 && buses[1].enabled { buses[1].channels.max(0) } else { 0 }
}

/// `findSideChannel`: (first channel, channel count) of the side bus in a process buffer of `total`
/// channels; (-1, 0) when there is none that fits. At most a stereo pair is fed.
pub fn find_side_channel(first: i32, side_channels: i32, total: usize) -> (i32, i32) {
    if side_channels > 0 && first >= 2 && (first + side_channels) as usize <= total {
        (first, side_channels.min(2))
    } else {
        (-1, 0)
    }
}

/// `maxPluginConnections`: the output pairs that may be routed elsewhere.
pub const MAX_PLUGIN_CONNECTIONS: usize = 16;
/// A Connections output mode: into the insert.
pub const MODE_INSERT: i32 = -1;
/// A Connections output mode: silent.
pub const MODE_SILENT: i32 = -2;

/// This block's main input 1 from another insert (round 189j): silence, or the replacement audio
/// (a missing right channel falls back to the left, as the C++'s null right does).
#[derive(Clone, Copy, Debug)]
pub enum EffectMainInput<'a> {
    Silence,
    Data(&'a [f32], Option<&'a [f32]>),
}

/// One `process` call's side inputs: `side` is this block's sidechain (cleared after the call, so a slot
/// whose side input is removed hears silence again); `main` replaces input 1 when set.
#[derive(Clone, Copy, Debug, Default)]
pub struct EffectInputs<'a> {
    pub side: Option<(&'a [f32], Option<&'a [f32]>)>,
    pub main: Option<EffectMainInput<'a>>,
}

/// Routes routed outputs (`routeOutputs`): pairs at mode -1 summed into `left`/`right` (zeroed over the
/// segment first), mode -2 silent, mode >= 0 into that output's extra buffer when `extra` is given
/// (the taps) and dropped when not.
#[allow(clippy::too_many_arguments)]
fn route_effect_outputs(
    outs: &[OutputInfo],
    modes: &[i32],
    ch: &[&[f32]],
    at: usize,
    count: usize,
    left: &mut [f32],
    right: &mut [f32],
    extra: Option<&mut Vec<[Vec<f32>; 2]>>,
) {
    let upto = count.min(left.len().saturating_sub(at)).min(right.len().saturating_sub(at));
    left[at..at + upto].fill(0.0);
    right[at..at + upto].fill(0.0);
    let mut extra = extra;
    for (k, o) in outs.iter().enumerate() {
        if o.channel >= ch.len() {
            continue;
        }
        let mode = modes.get(k).copied().unwrap_or(MODE_INSERT);
        if mode == MODE_SILENT {
            continue;
        }
        let l = ch[o.channel];
        let r = if o.channels > 1 && o.channel + 1 < ch.len() { ch[o.channel + 1] } else { l };
        let n = upto.min(l.len()).min(r.len());
        if mode >= 0 {
            let Some(extra) = extra.as_deref_mut() else { continue };
            let Some(a) = extra.get_mut(k) else { continue };
            for i in 0..n {
                if at + i < a[0].len() {
                    a[0][at + i] += l[i];
                }
                if at + i < a[1].len() {
                    a[1][at + i] += r[i];
                }
            }
        } else {
            for i in 0..n {
                left[at + i] += l[i];
                right[at + i] += r[i];
            }
        }
    }
}

/// The buffers and routing of one hosted effect: its output connections, the side bus, and the fixed block
/// (which then always carries four channels: main pair, side pair, pair 2 riding back).
pub struct EffectRenderState {
    pub block_size: usize,
    pub channels: usize,
    pub outs: Vec<OutputInfo>,
    pub routed: bool,
    /// Per output pair: [`MODE_INSERT`], [`MODE_SILENT`], or the track index it plays on.
    pub output_mode: Vec<i32>,
    /// The routed outputs' tap buffers (the renderer's per-track taps), grown on use.
    pub extra: Vec<[Vec<f32>; 2]>,
    pub fixed: Option<FixedBlock>,
    pub fixed_channels: usize,
    pub side_bus: bool,
    pub side_channel: i32,
    pub side_count: i32,
    pub crashed: bool,
}

impl EffectRenderState {
    #[allow(clippy::too_many_arguments)]
    pub fn new(block_size: usize, channels: usize, outs: Vec<OutputInfo>, side_bus: bool, side_channel: i32, side_count: i32, fixed_block: Option<i32>) -> Self {
        let block_size = block_size.max(1);
        let channels = channels.max(1);
        let four = side_bus || side_channel >= 0 || outs.len() > 1;
        Self {
            block_size,
            channels,
            output_mode: vec![MODE_INSERT; outs.len().min(MAX_PLUGIN_CONNECTIONS)],
            outs,
            routed: false,
            extra: Vec::new(),
            fixed: fixed_block.map(|b| FixedBlock::new(b.min(block_size as i32), if four { 4 } else { 2 })),
            fixed_channels: if four { 4 } else { 2 },
            side_bus,
            side_channel,
            side_count,
            crashed: false,
        }
    }

    /// From the plugin's input buses: the side bus is on only while its second bus is enabled and fits.
    pub fn from_buses(block_size: usize, channels: usize, outs: Vec<OutputInfo>, buses: &[InputBusProfile], side_first: i32, fixed_block: Option<i32>) -> Self {
        let bus = has_side_bus(buses);
        let (channel, count) = find_side_channel(side_first, side_input_channels(buses), channels.max(1));
        Self::new(block_size, channels, outs, bus, channel, count, fixed_block)
    }

    /// Recomputes the side bus from a new layout (`findSideChannel` after a re-prepare).
    pub fn apply_side_profile(&mut self, buses: &[InputBusProfile], side_first: i32, total_channels: usize) {
        self.side_bus = has_side_bus(buses);
        let (channel, count) = find_side_channel(side_first, side_input_channels(buses), total_channels);
        self.side_channel = channel;
        self.side_count = count;
    }

    pub fn can_take_side_input(&self) -> bool {
        self.side_bus
    }

    pub fn has_side_input(&self) -> bool {
        self.side_channel >= 0
    }

    pub fn uses_fixed_blocks(&self) -> bool {
        self.fixed.is_some()
    }

    /// Sample-accurate parameters need the non-fixed path (as the C++'s `takesTimedParameters`).
    pub fn takes_timed_parameters(&self) -> bool {
        !self.crashed && self.fixed.is_none()
    }

    pub fn fixed_latency(&self) -> usize {
        self.fixed.as_ref().map_or(0, FixedBlock::latency)
    }

    /// `setConnections`: the modes when routed (otherwise every pair is the insert; missing entries stay the
    /// insert, extra ones are dropped).
    pub fn set_connections(&mut self, routed: bool, modes: &[i32]) {
        self.routed = routed;
        for a in &mut self.output_mode {
            *a = MODE_INSERT;
        }
        if routed {
            for (k, m) in modes.iter().take(self.output_mode.len()).enumerate() {
                self.output_mode[k] = *m;
            }
        }
    }

    pub fn mode_of(&self, k: usize) -> i32 {
        self.output_mode.get(k).copied().unwrap_or(MODE_INSERT)
    }

    /// The track a routed output plays on (the tap the renderer mixes there), None when it does not.
    pub fn extra_output_track(&self, k: usize) -> Option<usize> {
        if self.routed && self.mode_of(k) >= 0 { Some(self.mode_of(k) as usize) } else { None }
    }

    fn ensure_extra(&mut self, capacity: usize) {
        if self.extra.is_empty() && !self.outs.is_empty() {
            self.extra = (0..self.outs.len()).map(|_| [vec![0.0; capacity], vec![0.0; capacity]]).collect();
            return;
        }
        for a in &mut self.extra {
            for side in a {
                if side.len() < capacity {
                    side.resize(capacity, 0.0);
                }
            }
        }
    }

    /// The taps start empty for a new chunk (the renderer calls this where the C++ zeroes its tap buffers).
    pub fn clear_extra_outputs(&mut self) {
        for a in &mut self.extra {
            for side in a {
                side.fill(0.0);
            }
        }
    }

    pub fn extra_output_data(&self, k: usize, side: usize) -> Option<&[f32]> {
        self.extra.get(k).map(|a| a[side & 1].as_slice())
    }

    /// `process`: one call. The caller has taken the lock, flushed parameters and MIDI controls.
    #[allow(clippy::too_many_arguments)]
    pub fn process<P: RenderHost>(
        &mut self,
        plugin: &mut P,
        midi: &mut MidiBuffer,
        left: &mut [f32],
        right: &mut [f32],
        n: usize,
        inputs: EffectInputs<'_>,
        timed: &[(i32, i32, f32)],
    ) {
        if self.crashed || n == 0 {
            return;
        }
        if self.fixed.is_some() {
            self.process_fixed(plugin, midi, left, right, n, inputs);
        } else {
            self.process_plain(plugin, midi, left, right, n, inputs, timed);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn process_plain<P: RenderHost>(
        &mut self,
        plugin: &mut P,
        midi: &mut MidiBuffer,
        left: &mut [f32],
        right: &mut [f32],
        n: usize,
        inputs: EffectInputs<'_>,
        timed: &[(i32, i32, f32)],
    ) {
        let sc_l = inputs.side.map(|(l, _)| l);
        let sc_r = inputs.side.map(|(l, r)| r.unwrap_or(l));
        let channels = self.channels;
        let mut done = 0;
        while done < n {
            let count = self.block_size.min(n - done);
            let mut view = vec![vec![0.0f32; count]; channels];
            match inputs.main {
                None => {
                    view[0].copy_from_slice(&left[done..done + count.min(left.len() - done)]);
                    if channels > 1 {
                        view[1].copy_from_slice(&right[done..done + count.min(right.len() - done)]);
                    }
                }
                Some(EffectMainInput::Data(l, r)) => {
                    let r = r.unwrap_or(l);
                    view[0].copy_from_slice(&l[done..done + count.min(l.len().saturating_sub(done))]);
                    if channels > 1 {
                        view[1].copy_from_slice(&r[done..done + count.min(r.len().saturating_sub(done))]);
                    }
                }
                Some(EffectMainInput::Silence) => {}
            }
            if self.side_channel >= 0 {
                if let Some(sc) = sc_l {
                    let from = done.min(sc.len());
                    let upto = count.min(sc.len() - from);
                    view[self.side_channel as usize][..upto].copy_from_slice(&sc[from..from + upto]);
                }
                if self.side_count > 1 {
                    if let Some(sc) = sc_r {
                        let from = done.min(sc.len());
                        let upto = count.min(sc.len() - from);
                        view[(self.side_channel + 1) as usize][..upto].copy_from_slice(&sc[from..from + upto]);
                    }
                }
            }
            for &(index, offset, value) in timed {
                if offset >= done as i32 && (offset as usize) < done + count {
                    plugin.set_parameter(index, value);
                }
            }
            if !plugin.render_block(&mut view, midi) {
                midi.clear();
                self.crashed = true;
                return; // this block keeps its dry input (left/right were not written for it)
            }
            midi.clear();
            if self.routed {
                self.ensure_extra(done + count);
                let refs: Vec<&[f32]> = view.iter().map(|c| c.as_slice()).collect();
                let outs = &self.outs;
                let modes = &self.output_mode;
                let extra = &mut self.extra;
                route_effect_outputs(outs, modes, &refs, done, count, left, right, Some(extra));
            } else {
                left[done..done + count].copy_from_slice(&view[0][..count]);
                let src = if channels > 1 { &view[1] } else { &view[0] };
                right[done..done + count].copy_from_slice(&src[..count]);
            }
            done += count;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn process_fixed<P: RenderHost>(
        &mut self,
        plugin: &mut P,
        midi: &mut MidiBuffer,
        left: &mut [f32],
        right: &mut [f32],
        n: usize,
        inputs: EffectInputs<'_>,
    ) {
        let fch = self.fixed_channels;
        let mut fixed = self.fixed.take().unwrap();
        let mut io = vec![vec![0.0f32; n]; fch];
        match inputs.main {
            None => {
                io[0][..n.min(left.len())].copy_from_slice(&left[..n.min(left.len())]);
                io[1][..n.min(right.len())].copy_from_slice(&right[..n.min(right.len())]);
            }
            Some(EffectMainInput::Data(l, r)) => {
                let r = r.unwrap_or(l);
                io[0][..n.min(l.len())].copy_from_slice(&l[..n.min(l.len())]);
                io[1][..n.min(r.len())].copy_from_slice(&r[..n.min(r.len())]);
            }
            Some(EffectMainInput::Silence) => {}
        }
        // The sidechain rides along as channels 2 and 3 of the fixed blocks (copies: the fixed block
        // writes its io in place).
        let side_run = self.side_channel >= 0 && n <= self.block_size && fch >= 4;
        if side_run {
            if let Some((l, r)) = inputs.side {
                let r = r.unwrap_or(l);
                io[2][..n.min(l.len())].copy_from_slice(&l[..n.min(l.len())]);
                io[3][..n.min(r.len())].copy_from_slice(&r[..n.min(r.len())]);
            }
        }
        let channels = self.channels;
        let side_channel = self.side_channel;
        let side_count = self.side_count;
        let routed = self.routed;
        let outs = &self.outs;
        let modes = &self.output_mode;
        let crashed = &mut self.crashed;
        {
            let mut refs: Vec<&mut [f32]> = io.iter_mut().map(|c| c.as_mut_slice()).collect();
            fixed.run(&mut refs, true, |block, _end| {
                if *crashed {
                    return; // an earlier block of this call crashed the plugin: the dry input passes through
                }
                let frames = block.len() / fch.max(1);
                let mut view = vec![vec![0.0f32; frames]; channels];
                for c in 0..channels.min(2) {
                    view[c].copy_from_slice(&block[c * frames..(c + 1) * frames]);
                }
                if side_channel >= 0 && fch >= 4 {
                    view[side_channel as usize].copy_from_slice(&block[2 * frames..3 * frames]);
                    if side_count > 1 {
                        view[(side_channel + 1) as usize].copy_from_slice(&block[3 * frames..4 * frames]);
                    }
                }
                if !plugin.render_block(&mut view, midi) {
                    midi.clear();
                    *crashed = true;
                    return; // keep the dry input in the block
                }
                midi.clear();
                if routed {
                    let vrefs: Vec<&[f32]> = view.iter().map(|c| c.as_slice()).collect();
                    let (head, tail) = block.split_at_mut(2 * frames);
                    let (lseg, rseg) = head.split_at_mut(frames);
                    route_effect_outputs(outs, modes, &vrefs, 0, frames, lseg, rseg, None);
                    if fch >= 4 {
                        let pair2 = outs.len() > 1 && modes.get(1).copied().unwrap_or(MODE_INSERT) >= 0;
                        let (ch2, ch3) = tail.split_at_mut(frames);
                        if pair2 && outs[1].channel < view.len() {
                            let o = outs[1];
                            ch2.copy_from_slice(&view[o.channel][..frames]);
                            let other = if o.channels > 1 && o.channel + 1 < view.len() { &view[o.channel + 1] } else { &view[o.channel] };
                            ch3.copy_from_slice(&other[..frames]);
                        } else {
                            ch2.fill(0.0);
                            ch3.fill(0.0);
                        }
                    }
                } else {
                    block[..frames].copy_from_slice(&view[0][..frames]);
                    let src = if channels > 1 { &view[1] } else { &view[0] };
                    block[frames..2 * frames].copy_from_slice(&src[..frames]);
                }
            });
        }
        self.fixed = Some(fixed);
        let pair2_elsewhere = outs.len() > 1 && modes.get(1).copied().unwrap_or(MODE_INSERT) >= 0;
        if routed && pair2_elsewhere && fch >= 4 && n <= self.block_size {
            self.ensure_extra(n);
            if let Some(a) = self.extra.get_mut(1) {
                for i in 0..n {
                    if i < a[0].len() && i < io[2].len() {
                        a[0][i] += io[2][i];
                    }
                    if i < a[1].len() && i < io[3].len() {
                        a[1][i] += io[3][i];
                    }
                }
            }
        }
        let m = n.min(left.len());
        left[..m].copy_from_slice(&io[0][..m]);
        let m = n.min(right.len());
        right[..m].copy_from_slice(&io[1][..m]);
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The render graph (PluginHost.cpp PluginInstrument::render / mixOutputs / configure)
// ---------------------------------------------------------------------------------------------------------------

/// One output bus as FL's wrapper lists it (Processing › Connections).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OutputInfo {
    /// Its first channel in the plugin's buffer (bus 0 = the main output).
    pub channel: usize,
    pub channels: i32,
    pub active_by_default: bool,
}

/// FL's route of one output: an insert offset and the row's LED (None: as the plugin declares it).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OutputRoute {
    pub offset: i32,
    pub active: Option<bool>,
}

impl OutputRoute {
    pub fn is_active(&self, plugin_default: bool) -> bool {
        self.active.unwrap_or(plugin_default)
    }
}

/// Where an output's audio goes: the channel's own insert (0) or another one (`offset` tracks after it).
pub fn output_target_track(channel_track: i32, route: OutputRoute) -> i32 {
    if route.offset == 0 {
        return channel_track;
    }
    let mut track = channel_track + route.offset;
    if track < 0 {
        track = 0;
    }
    track
}

/// `auxCapacity`: the extra outputs' buffers hold a whole chunk.
pub const AUX_CAPACITY: usize = 16384;

/// The buffers and routing of one hosted instrument: the extra outputs' buffers, the fixed block, and the
/// scratch buffer the plugin renders into.
pub struct RenderState {
    pub block_size: usize,
    pub channels: usize,
    pub outs: Vec<OutputInfo>,
    pub route_offset: Vec<i32>,
    pub route_active: Vec<bool>,
    /// The extra outputs' stereo buffers, whole chunk each (made on first use).
    pub aux: Vec<[Vec<f32>; 2]>,
    pub aux_capacity: usize,
    pub aux_cursor: usize,
    pub chunk_base: usize,
    pub any_aux: bool,
    pub channel_track: i32,
    pub fixed: Option<FixedBlock>,
    pub pending: MidiBuffer,
    /// FL's "Send pitch bend range" went out once, before the first notes.
    pub bend_range_sent: bool,
}

impl RenderState {
    pub fn new(block_size: usize, channels: usize, outs: Vec<OutputInfo>, fixed_block: Option<i32>) -> Self {
        let block_size = block_size.max(1);
        let channels = channels.max(1);
        Self {
            block_size,
            channels,
            route_offset: vec![0; outs.len() + 1],
            route_active: {
                let mut active: Vec<bool> = outs.iter().map(|o| o.active_by_default).collect();
                active.push(true);
                active
            },
            outs,
            aux: Vec::new(),
            aux_capacity: AUX_CAPACITY,
            aux_cursor: 0,
            chunk_base: 0,
            any_aux: false,
            channel_track: 0,
            fixed: fixed_block.map(|b| FixedBlock::new(b.min(block_size as i32), channels as i32)),
            pending: MidiBuffer::default(),
            bend_range_sent: false,
        }
    }

    /// `configure`: FL's routes for the channel, the "process inactive outputs" option, and the channel's insert.
    pub fn configure(&mut self, routes: &[OutputRoute], process_inactive: bool, channel_track: i32) {
        self.channel_track = channel_track;
        let mut elsewhere = false;
        for k in 0..self.outs.len() {
            let route = routes.get(k).copied().unwrap_or_default();
            self.route_offset[k] = route.offset;
            // An inactive output plays too with "Process inactive inputs and outputs".
            let on = route.is_active(self.outs[k].active_by_default) || process_inactive;
            self.route_active[k] = on;
            elsewhere = elsewhere || (on && route.offset != 0);
        }
        // The outputs' buffers on first use; never on the audio thread.
        if elsewhere && self.aux.is_empty() && !self.outs.is_empty() {
            self.aux = (0..self.outs.len()).map(|_| [vec![0.0; self.aux_capacity], vec![0.0; self.aux_capacity]]).collect();
        }
        self.any_aux = elsewhere && !self.aux.is_empty();
    }

    /// `beginChunk`: the aux buffers start at zero.
    pub fn begin_chunk(&mut self, n: usize) {
        self.aux_cursor = 0;
        if !self.any_aux {
            return;
        }
        let upto = n.min(self.aux_capacity);
        for a in &mut self.aux {
            for side in a {
                side[..upto].fill(0.0);
            }
        }
    }

    /// `auxOutputCount`: every extra output while any of them plays elsewhere, else none.
    pub fn aux_output_count(&self) -> i32 {
        if self.any_aux { self.outs.len() as i32 } else { 0 }
    }

    /// The track an extra output plays on, -1 when it plays on the channel's own insert or is off.
    pub fn aux_output_track(&self, k: usize) -> i32 {
        if k >= self.outs.len() || !self.route_active[k] {
            return -1;
        }
        let route = OutputRoute { offset: self.route_offset[k], active: None };
        if route.offset == 0 {
            return -1;
        }
        output_target_track(self.channel_track, route)
    }

    pub fn aux_output_data(&self, k: usize, side: usize) -> Option<&[f32]> {
        self.aux.get(k).map(|a| a[side & 1].as_slice())
    }

    /// `mixOutputs`: the plugin's channels into the main left / right, and the routed extra outputs into their
    /// aux buffers.
    #[allow(clippy::too_many_arguments)]
    pub fn mix_outputs(&mut self, ch: &[Vec<f32>], at: usize, count: usize, gl: f32, gr: f32, left: &mut [f32], right: &mut [f32]) {
        let num_channels = ch.len();
        if num_channels == 0 {
            return;
        }
        fn add(left: &mut [f32], right: &mut [f32], at: usize, count: usize, l: &[f32], r: &[f32], gl: f32, gr: f32) {
            for i in 0..count {
                left[at + i] += l[i] * gl;
                right[at + i] += r[i] * gr;
            }
        }
        if self.outs.is_empty() {
            let l = ch[0].as_slice();
            let r = if num_channels > 1 { ch[1].as_slice() } else { l };
            add(left, right, at, count, l, r, gl, gr);
            return;
        }
        let via_aux = self.any_aux && !self.aux.is_empty();
        for k in 0..self.outs.len() {
            let o = self.outs[k];
            if o.channel >= num_channels || !self.route_active[k] {
                continue; // FL: an inactive output is silent
            }
            let l = ch[o.channel].as_slice();
            let r = if o.channels > 1 && o.channel + 1 < num_channels { ch[o.channel + 1].as_slice() } else { l };
            let offset = self.route_offset[k];
            if offset == 0 || !via_aux {
                if offset != 0 {
                    continue; // routed elsewhere while the aux buffers are not in use: dropped for this chunk
                }
                add(left, right, at, count, l, r, gl, gr);
                continue;
            }
            let from = self.chunk_base + at;
            let n = count.min(self.aux_capacity.saturating_sub(from));
            let a = &mut self.aux[k];
            for i in 0..n {
                a[0][from + i] += l[i] * gl;
                a[1][from + i] += r[i] * gr;
            }
        }
    }

    /// Mixes an extra output's aux buffer into its target track's left / right (called by the rack).
    pub fn mix_aux(&self, k: usize, from: usize, count: usize, gl: f32, gr: f32, left: &mut [f32], right: &mut [f32]) {
        let Some(a) = self.aux.get(k) else { return };
        let n = count.min(a[0].len().saturating_sub(from)).min(left.len()).min(right.len());
        for i in 0..n {
            left[i] += a[0][from + i] * gl;
            right[i] += a[1][from + i] * gr;
        }
    }
}

/// The audio side of a hosted plugin for the render graph: the callback try-lock, a block call, smart disable and
/// the parameter flush. A host implements it over JUCE; tests with a stand-in.
pub trait RenderHost: HostedInstance {
    /// Tries the instance's callback lock; false when state access owns it.
    fn try_lock(&mut self) -> bool;
    /// Runs one block. False: the guarded call failed (the plugin crashed).
    fn render_block(&mut self, buffer: &mut [Vec<f32>], midi: &mut MidiBuffer) -> bool;
    /// Applies the parameter changes queued for the audio thread; false on a crash.
    fn flush_parameters(&mut self) -> bool {
        true
    }
    /// The plugin's input buses (for the side-input laws); empty when it declares none.
    fn input_buses(&self) -> Vec<InputBusProfile> {
        Vec::new()
    }
    /// `getChannelIndexInProcessBlockBuffer (true, 1, 0)`: the side bus's first channel, -1 when none.
    fn side_input_first_channel(&self) -> i32 {
        -1
    }
    /// Re-lays-out the buses with the side bus on/off (`releaseResources` + prepare with the side bus).
    fn set_side_bus_active(&mut self, _on: bool) {}
}

impl<P: HostedInstance> PluginInstrument<P> {
    /// The render state is made once, after construction (its outputs come from the plugin).
    pub fn set_render_state(&mut self, state: RenderState) {
        self.render = Some(state);
    }

    fn render_state(&mut self) -> &mut RenderState {
        self.render.as_mut().expect("set_render_state before rendering")
    }

    /// `configure`: the channel's routes and insert.
    pub fn configure_render(&mut self, routes: &[OutputRoute], process_inactive: bool, channel_track: i32) {
        self.render_state().configure(routes, process_inactive, channel_track);
    }

    pub fn begin_chunk(&mut self, n: usize) {
        self.render_state().begin_chunk(n);
    }

    /// `render`: the plugin's blocks for `n` frames, mixed into `left` / `right`. The fixed-block path collects
    /// whole blocks first (its output is delayed by exactly one block).
    pub fn render(&mut self, left: &mut [f32], right: &mut [f32], n: usize, gl: f32, gr: f32)
    where
        P: RenderHost,
    {
        let block_size = self.render_state().block_size;
        let chunk_base = self.render_state().aux_cursor;
        self.render_state().chunk_base = chunk_base;
        self.render_state().aux_cursor += n;
        if self.crashed {
            self.midi.clear();
            return;
        }
        if !self.plugin.try_lock() {
            if let Some(fixed) = &mut self.render_state().fixed {
                fixed.clear();
            }
            return; // state access owns this instance: silence
        }
        self.recover_midi();
        if std::mem::take(&mut self.reset_pending) {
            self.plugin.reset();
            self.delivered_keys.clear();
        }
        if !self.plugin.flush_parameters() {
            self.midi.clear();
            return;
        }
        // FL's "Send pitch bend range": the pitch-bend-sensitivity RPN once, before the first notes.
        if self.options.send_bend_range && !self.render_state().bend_range_sent {
            self.render_state().bend_range_sent = true;
            let range = self.options.bend_range.clamp(1, 48) as u8;
            for bytes in [[0xb0u8, 101, 0], [0xb0, 100, 0], [0xb0, 6, range], [0xb0, 38, 0], [0xb0, 101, 127], [0xb0, 100, 127]] {
                self.queue_midi(&bytes, 0);
            }
        }
        self.flush_midi_controls();

        if self.render_state().fixed.is_some() {
            self.render_fixed(left, right, n, gl, gr);
            return;
        }

        let mut done = 0;
        while done < n {
            let count = block_size.min(n - done);
            let channels = self.render_state().channels;
            let mut view = vec![vec![0.0f32; count]; channels];
            self.bend_block(count as i32, 0);
            self.hardware_block_at = done as i64;
            self.bend_positions = true;
            let input = self.midi.events().to_vec();
            self.remember_midi(&input);
            let had_events = !self.midi.is_empty();
            let mut midi = std::mem::take(&mut self.midi);
            let ok = self.plugin.render_block(&mut view, &mut midi);
            self.midi = midi;
            if !ok {
                self.midi.clear();
                self.crashed = true;
                return;
            }
            self.note_smart_block(count as i32, had_events, &view);
            let output = self.midi.drain();
            self.collect_midi_output(&output);
            self.recovery_midi = false;
            {
                let state = self.render.as_mut().unwrap();
                state.mix_outputs(&view, done, count, gl, gr, left, right);
            }
            done += count;
            self.samples_seen += count as i64;
        }
    }

    fn render_fixed(&mut self, left: &mut [f32], right: &mut [f32], n: usize, gl: f32, gr: f32)
    where
        P: RenderHost,
    {
        let block_size = self.render_state().block_size;
        let mut fixed = self.render_state().fixed.take().unwrap();
        // This chunk's MIDI starts where the block being collected stands now.
        self.bend_block(n as i32, 0);
        if self.render_state().pending.bytes() + self.midi.bytes() > 32768 {
            // A series of tiny renders cannot grow the fixed block's pending MIDI either.
            self.midi_overflow = true;
            self.recover_midi();
        }
        let at = fixed.position() as i32;
        let chunk_midi = std::mem::take(&mut self.midi);
        for event in chunk_midi.events() {
            self.render_state().pending.add(&event.bytes, at + event.offset);
        }
        self.recovery_midi = false;

        let channels = self.render_state().channels;
        let mut io_storage = vec![vec![0.0f32; block_size]; channels];
        let mut done = 0;
        while done < n {
            let count = block_size.min(n - done);
            self.hardware_block_at = done as i64;
            self.bend_positions = false;
            {
                let mut io: Vec<&mut [f32]> = io_storage.iter_mut().map(|c| c.as_mut_slice()).collect();
                fixed.run(&mut io, false, |block, _end| {
                    self.process_fixed_block(block);
                });
            }
            {
                let state = self.render.as_mut().unwrap();
                state.mix_outputs(&io_storage, done, count, gl, gr, left, right);
            }
            done += count;
            self.samples_seen += count as i64;
        }
        self.render_state().fixed = Some(fixed);
    }

    fn process_fixed_block(&mut self, block: &mut [f32])
    where
        P: RenderHost,
    {
        let channels = self.render_state().channels;
        let frames = block.len() / channels;
        let mut view: Vec<Vec<f32>> = (0..channels)
            .map(|c| block[c * frames..(c + 1) * frames].to_vec())
            .collect();
        for v in &mut view {
            v.fill(0.0);
        }
        let pending_input = self.render_state().pending.events().to_vec();
        self.remember_midi(&pending_input);
        let had_events = !self.render_state().pending.is_empty();
        let mut pending = std::mem::take(&mut self.render_state().pending);
        let ok = self.plugin.render_block(&mut view, &mut pending);
        if ok {
            self.note_smart_block(frames as i32, had_events, &view);
            let output = pending.drain();
            self.collect_midi_output(&output);
        } else {
            self.crashed = true;
            for v in &mut view {
                v.fill(0.0);
            }
        }
        self.render_state().pending = pending;
        for c in 0..channels {
            let source = &view[c.min(view.len() - 1)];
            block[c * frames..(c + 1) * frames].copy_from_slice(source);
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake {
        rate: f64,
        block: i32,
        params: Vec<f32>,
        processed: Vec<Vec<MidiEvent>>,
        output: Vec<MidiEvent>,
        resets: usize,
        tail: f64,
        latency: i32,
        render_value: f32,
        render_numbered: bool,
    }
    impl Fake {
        fn new() -> Self {
            Self { rate: 48000.0, block: 64, params: vec![0.0, 0.5], processed: Vec::new(), output: Vec::new(), resets: 0, tail: 2.0, latency: 0, render_value: 0.0, render_numbered: false }
        }
    }
    impl HostedInstance for Fake {
        fn sample_rate(&self) -> f64 {
            self.rate
        }
        fn block_size(&self) -> i32 {
            self.block
        }
        fn produces_midi(&self) -> bool {
            true
        }
        fn process_block(&mut self, midi: &mut MidiBuffer) {
            self.processed.push(midi.drain());
            for event in &self.output {
                midi.add(&event.bytes, event.offset);
            }
        }
        fn parameter_value(&mut self, index: i32) -> f32 {
            self.params.get(index as usize).copied().unwrap_or(-1.0)
        }
        fn set_parameter(&mut self, index: i32, value: f32) {
            if let Some(p) = self.params.get_mut(index as usize) {
                *p = value;
            }
        }
        fn send_note_expression(&mut self, _channel: i32, _expression: Expr, _value: f32) -> bool {
            true
        }
        fn reset(&mut self) {
            self.resets += 1;
        }
        fn tail_seconds(&self) -> f64 {
            self.tail
        }
        fn latency_samples(&self) -> i32 {
            self.latency
        }
    }

    impl RenderHost for Fake {
        fn try_lock(&mut self) -> bool {
            true
        }
        fn render_block(&mut self, buffer: &mut [Vec<f32>], midi: &mut MidiBuffer) -> bool {
            self.processed.push(midi.drain());
            for (c, channel) in buffer.iter_mut().enumerate() {
                channel.fill(if self.render_numbered { c as f32 + 1.0 } else { self.render_value });
            }
            true
        }
        fn flush_parameters(&mut self) -> bool {
            true
        }
    }

    fn instrument(options: HostedOptions) -> PluginInstrument<Fake> {
        PluginInstrument::new(Fake::new(), options)
    }

    #[test]
    fn midi_control_values_porta_and_aux_count_follow_the_wrappers() {
        // PluginHost.h: midiControlValue delegates to the MIDI controls' state on both wrappers,
        // followsChannelPorta is true, and auxOutputCount is outs.size() only while anyAux.
        let mut inst = instrument(HostedOptions::default());
        assert!(inst.follows_channel_porta());
        // A non-MIDI parameter reads 0; a CC set through the controls reads back quantised.
        assert_eq!(inst.midi_control_value(3), 0.0);
        assert!(inst.set_parameter_from_ui(0x1000 + 7, 1.0)); // CC 7
        assert_eq!(inst.midi_control_value(0x1000 + 7), 1.0);

        let mut fx = PluginEffect::new(Fake::new(), true);
        assert_eq!(fx.midi_control_value(0x1000 + 7), fx.midi_controls.value(0x1000 + 7));
        fx.set_parameter(0x1000 + 7, 0.0);
        assert_eq!(fx.midi_control_value(0x1000 + 7), 0.0);

        let outs = vec![
            OutputInfo { channel: 0, channels: 2, active_by_default: true },
            OutputInfo { channel: 2, channels: 2, active_by_default: true },
        ];
        let mut state = RenderState::new(4, 4, outs, None);
        assert_eq!(state.aux_output_count(), 0); // no aux yet: anyAux false
        state.configure(&[OutputRoute::default(), OutputRoute { offset: 2, active: None }], false, 5);
        assert!(state.any_aux);
        assert_eq!(state.aux_output_count(), 2);
        state.configure(&[OutputRoute::default(), OutputRoute::default()], false, 5);
        assert_eq!(state.aux_output_count(), 0);
    }

    #[test]
    fn the_pitch_laws_are_fl_wrappers() {
        // 60 + 0 cents: key 60, no tuning.
        assert_eq!(sent_of(60, 0.0, NoteFormat::Vst3), Sent { key: 60, tuning: 0.0 });
        // +70 cents: one key up, 30 cents flat.
        let s = sent_of(60, 70.0, NoteFormat::Vst3);
        assert_eq!(s.key, 61);
        assert!((s.tuning - -30.0).abs() < 1e-3);
        // CLAP truncates: +70 cents stays on 60.
        assert_eq!(sent_of(60, 70.0, NoteFormat::Clap).key, 60);
        assert_eq!(sent_of(60, 70.0, NoteFormat::Midi).tuning, 0.0);
        // A tie rounds to even: 60.5 -> 60, 61.5 -> 62.
        assert_eq!(sent_of(60, 50.0, NoteFormat::Midi).key, 60);
        assert_eq!(sent_of(61, 50.0, NoteFormat::Midi).key, 62);
        assert_eq!(sent_of(60, f32::NAN, NoteFormat::Vst3), Sent { key: 60, tuning: 0.0 });

        // notes188g's table: (key, cents) -> VST3 key / tuning (MIDI: the key, no tuning), CLAP key.
        for (key, cents, vst3_key, tuning, clap_key) in [
            (60, 0.0, 60, 0.0, 60),
            (60, 25.0, 60, 25.0, 60),
            (60, -40.0, 60, -40.0, 59),
            (60, 70.0, 61, -30.0, 60),
            (64, 50.0, 64, 50.0, 64),
            (65, 50.0, 66, -50.0, 65), // (ties to even)
            (64, 150.0, 66, -50.0, 65),
            (67, -1200.0, 55, 0.0, 55),
            (72, 1350.0, 86, -50.0, 85),
            (127, 90.0, 127, 0.0, 127),
            (0, -80.0, 0, 0.0, 0),
        ] {
            let v = sent_of(key, cents, NoteFormat::Vst3);
            let m = sent_of(key, cents, NoteFormat::Midi);
            let k = sent_of(key, cents, NoteFormat::Clap);
            assert_eq!((v.key, m.key, k.key), (vst3_key, vst3_key, clap_key), "key {key}, cents {cents}");
            assert_eq!((m.tuning, k.tuning), (0.0, 0.0));
            if key != 0 && key != 127 {
                assert!((v.tuning - tuning).abs() < 1e-3);
                // Nothing lost: the sent key and tuning add back up to the cents.
                assert!(((v.key - key) as f32 * 100.0 + v.tuning - cents).abs() < 1e-3);
            }
        }

        assert_eq!(fl_wrapper_velocity(100.0 / 128.0), 100);
        assert_eq!(fl_wrapper_velocity(0.5), 64);
        assert_eq!(fl_wrapper_velocity(0.0), 1);
        assert_eq!(fl_wrapper_velocity(2.0), 127);
        assert_eq!(midi_byte(0.5), 64); // 63.5 ties to even
        assert_eq!(midi_byte(1.0), 127);
        assert_eq!(midi_byte(-1.0), 0);
    }

    #[test]
    fn sent_keys_pair_note_offs_with_their_note_ons() {
        let mut keys = SentKeys::default();
        keys.on(60, Sent { key: 61, tuning: 10.0 });
        keys.on(60, Sent { key: 62, tuning: 20.0 });
        assert_eq!(keys.sent_for(60), 62);
        assert_eq!(keys.off(60), 61);
        assert_eq!(keys.off(60), 62);
        assert_eq!(keys.off(60), 60); // none left: the key itself
        assert_eq!(keys.take_tuning(61), 10.0);
        assert_eq!(keys.take_tuning(61), 0.0);
        assert_eq!(keys.take_tuning(62), 20.0);

        keys.on(60, Sent { key: 60, tuning: 0.0 });
        keys.tag(true, 60, 7);
        keys.tag(true, 60, 8);
        assert_eq!(keys.take_tag(true, 60), 7);
        assert_eq!(keys.take_tag(true, 60), 8);
        assert_eq!(keys.take_tag(true, 60), 0);
        keys.on(60, Sent { key: 60, tuning: 0.0 });
        keys.tag(false, 60, 9);
        keys.clear_tags();
        assert_eq!(keys.take_tag(false, 60), 0);

        // A tag queue nobody reads keeps the newest 8; on and off tags are separate queues.
        for i in 1..=12 {
            keys.tag(true, 70, i);
        }
        assert_eq!(keys.take_tag(true, 70), 5);
        assert_eq!((0..7).map(|_| keys.take_tag(true, 70)).collect::<Vec<_>>(), vec![6, 7, 8, 9, 10, 11, 12]);
        assert_eq!(keys.take_tag(true, 70), 0);
        keys.tag(true, 70, 1);
        keys.tag(false, 70, 2);
        assert_eq!(keys.take_tag(true, 70), 1);
        assert_eq!(keys.take_tag(false, 70), 2);
        keys.tag(true, 70, 3);
        keys.clear();
        assert_eq!(keys.take_tag(true, 70), 0);
    }

    #[test]
    fn the_slots_are_bounded_and_drop_the_oldest() {
        let mut keys = SentKeys::default();
        for i in 0..6 {
            keys.on(60, Sent { key: 60 + i, tuning: i as f32 });
        }
        // 4 kept: the oldest two dropped.
        assert_eq!(keys.off(60), 62);
        assert_eq!(keys.take_tuning(62), 2.0);
    }

    #[test]
    fn mpe_channels_are_allocated_and_freed() {
        let mut mpe = MpeNotes::default();
        mpe.set_members(2);
        let a = mpe.note_on(60);
        let b = mpe.note_on(61);
        assert_eq!((a, b), (1, 2));
        assert_eq!(mpe.note_on(62), 0); // full
        assert_eq!(mpe.channel_of(60), 1);
        assert_eq!(mpe.note_off(60), 1);
        assert_eq!(mpe.channel_of(60), -1);
        assert_eq!(mpe.note_on(62), 1);
        mpe.reset();
        assert_eq!(mpe.channel_of(62), -1);

        // The master channel (0) is never given out, and a full zone has 15 members at most.
        let mut full = MpeNotes::default();
        let mut used = std::collections::BTreeSet::new();
        for k in 0..15 {
            used.insert(full.note_on(40 + k));
        }
        assert_eq!(used.iter().copied().collect::<Vec<_>>(), (1..=15).collect::<Vec<_>>());
        assert_eq!(full.note_on(70), 0);
        // The settings clamp.
        full.set_members(40);
        assert_eq!(full.note_on(71), 0); // still full
        full.set_members(0);
        let mut one = MpeNotes::default();
        one.set_members(0);
        assert_eq!(one.note_on(60), 1);
        assert_eq!(one.note_on(61), 0);
        // A key that never sounded has no channel.
        assert_eq!(one.note_off(62), -1);
        // A freed channel is taken again, the lowest first.
        assert_eq!(one.note_off(60), 1);
        assert_eq!(one.note_on(62), 1);
        assert_eq!(one.channel_of(62), 1);
    }

    #[test]
    fn sent_key_tags_behave_as_bounded_fifos() {
        use crate::test_support::Rng;
        use std::collections::{BTreeMap, VecDeque};

        for seed in 0..32u64 {
            let mut rng = Rng::new(seed);
            let mut keys = SentKeys::default();
            let mut model: BTreeMap<(bool, i32), VecDeque<u32>> = BTreeMap::new();
            for _ in 0..500 {
                match rng.below(7) {
                    0 | 1 => {
                        let note_on = rng.below(2) == 0;
                        let key = rng.range(0, 127);
                        let id = rng.below(1000) + 1;
                        keys.tag(note_on, key, id);
                        let queue = model.entry((note_on, key)).or_default();
                        if queue.len() == 8 {
                            queue.pop_front();
                        }
                        queue.push_back(id);
                    }
                    2 | 3 => {
                        let note_on = rng.below(2) == 0;
                        let key = rng.range(0, 127);
                        let got = keys.take_tag(note_on, key);
                        let want = model.entry((note_on, key)).or_default().pop_front().unwrap_or(0);
                        assert_eq!(got, want, "seed {seed}: tag queue is not FIFO");
                    }
                    4 => {
                        keys.clear_tags();
                        model.clear();
                    }
                    5 => {
                        keys.clear();
                        model.clear();
                    }
                    _ => {
                        // The same key on different keys of the map: on and off queues are separate.
                        let key = rng.range(0, 127);
                        assert_eq!(keys.take_tag(true, key), model.entry((true, key)).or_default().pop_front().unwrap_or(0));
                        assert_eq!(keys.take_tag(false, key), model.entry((false, key)).or_default().pop_front().unwrap_or(0));
                    }
                }
                for queue in model.values() {
                    assert!(queue.len() <= 8, "seed {seed}: tag queue grew past its budget");
                }
            }
        }
    }

    #[test]
    fn mpe_channels_stay_balanced_over_random_streams() {
        use crate::test_support::Rng;
        use std::collections::BTreeMap;

        for seed in 0..32u64 {
            let mut rng = Rng::new(seed ^ 0x5151);
            let mut mpe = MpeNotes::default();
            let mut members = MPE_MAX_MEMBERS;
            // key -> its sounding notes' channels, oldest first; and every channel currently in use.
            let mut sounding: BTreeMap<i32, Vec<i32>> = BTreeMap::new();
            let mut allocated: Vec<i32> = Vec::new();
            for _ in 0..1000 {
                match rng.below(12) {
                    0..=5 => {
                        let key = rng.range(0, 127);
                        let channel = mpe.note_on(key);
                        if channel == 0 {
                            assert!((1..=members).all(|c| allocated.contains(&c)), "seed {seed}: 0 with a free channel");
                        } else {
                            assert!((1..=members).contains(&channel), "seed {seed}: {channel} outside the zone");
                            assert!(!allocated.contains(&channel), "seed {seed}: channel {channel} given twice");
                            allocated.push(channel);
                            sounding.entry(key).or_default().push(channel);
                        }
                    }
                    6..=8 => {
                        let key = rng.range(0, 127);
                        let expected = sounding.get_mut(&key).and_then(|queue| {
                            if queue.is_empty() {
                                None
                            } else {
                                Some(queue.remove(0))
                            }
                        });
                        let channel = mpe.note_off(key);
                        match expected {
                            Some(want) => {
                                assert_eq!(channel, want, "seed {seed}: note off did not free the oldest note");
                                let before = allocated.len();
                                allocated.retain(|&c| c != channel);
                                assert_eq!(allocated.len(), before - 1, "seed {seed}: channel {channel} freed twice");
                            }
                            None => assert_eq!(channel, -1, "seed {seed}: a note off for nothing"),
                        }
                        if sounding.get(&key).is_some_and(Vec::is_empty) {
                            sounding.remove(&key);
                        }
                    }
                    9 | 10 => {
                        members = rng.range(1, MPE_MAX_MEMBERS);
                        mpe.set_members(members);
                    }
                    _ => {
                        mpe.reset();
                        sounding.clear();
                        allocated.clear();
                    }
                }
                assert_eq!(allocated.len(), sounding.values().map(Vec::len).sum::<usize>(), "seed {seed}: leaked channel");
                for key in 0..128 {
                    let want = sounding.get(&key).and_then(|queue| queue.last().copied()).unwrap_or(-1);
                    assert_eq!(mpe.channel_of(key), want, "seed {seed}: key {key}");
                }
            }
        }
    }

    #[test]
    fn the_expression_laws() {
        assert_eq!(bend_value(0.0, 48.0), 8192);
        assert_eq!(bend_value(4800.0, 48.0), 16383);
        assert_eq!(bend_value(-4800.0, 48.0), 0);
        assert_eq!(bend_value(f32::NAN, 48.0), 8192);
        assert_eq!(timbre_of_mod_x(0.5), 64);
        assert_eq!(timbre_of_mod_x(0.0), 0);
        assert_eq!(timbre_of_mod_x(1.0), 127);
        assert_eq!(timbre_of_mod_x(0.25), 32);
        assert_eq!(timbre_of_mod_x(0.75), 96);
        assert_eq!(timbre_of_mod_x(-1.0), 0);
        assert_eq!(timbre_of_mod_x(2.0), 127);
        assert_eq!(timbre_of_mod_x(f32::NAN), 64);
        // Pressure: none is Mod Y 0.5 (the default), full is 1; under 0.5 sends none.
        assert_eq!(pressure_of_mod_y(0.5), 0.0);
        assert_eq!(pressure_of_mod_y(1.0), 1.0);
        assert!((pressure_of_mod_y(0.75) - 0.5).abs() < 1e-6);
        assert_eq!(pressure_of_mod_y(0.2), 0.0);
        assert_eq!(pressure_of_mod_y(0.1), 0.0);
        assert_eq!(pressure_of_mod_y(1.5), 1.0);
        assert_eq!(pressure_of_mod_y(f32::NAN), 0.0);
        // The round trip keeps a pressure the zone can send.
        for p in [0.0f32, 0.37, 0.5, 1.0] {
            assert!((pressure_of_mod_y((0.5 + p * 0.5).clamp(0.0, 1.0)) - p).abs() < 1e-6);
        }
    }

    #[test]
    fn a_note_goes_out_and_its_off_matches_it() {
        let mut inst = instrument(HostedOptions::default());
        inst.note_on(60, 0.5);
        let events = inst.midi.events().to_vec();
        assert!(events.iter().any(|e| e.bytes == [0x90, 60, 64]));
        assert!(inst.held_keys.keys.held(0, 60));
        inst.note_off(60);
        let events = inst.midi.events().to_vec();
        assert_eq!(events.last().unwrap().bytes, vec![0x80, 60, 64]); // release velocity 0.5
        assert!(!inst.held_keys.keys.held(0, 60));

        // The velocity laws of a project with FL's levels.
        inst.fl_velocity = true;
        inst.note_on(61, 100.0 / 128.0);
        assert_eq!(inst.midi.events().last().unwrap().bytes[2], 100);
    }

    #[test]
    fn an_mpe_note_takes_a_member_channel_and_sends_its_expressions_first() {
        let mut inst = instrument(HostedOptions { mpe: true, ..HostedOptions::default() });
        inst.note_on(60, 0.5);
        let events = inst.midi.events().to_vec();
        // zone setup first, then bend / timbre / pressure, then the note on
        assert!(events.iter().any(|e| e.bytes == [0xb0, 101, 0]));
        let note_on = events.iter().position(|e| e.bytes[0] & 0xf0 == 0x90).unwrap();
        let first_expr = events
            .iter()
            .position(|e| e.bytes[0] == 0xe0 || (e.bytes[0] == 0xb0 && e.bytes[1] == 74) || e.bytes[0] == 0xd0)
            .unwrap();
        assert!(first_expr < note_on);
        assert_eq!(inst.mpe_notes.channel_of(60), 1);
        assert_eq!(inst.midi.events()[note_on].bytes[0], 0x91); // member channel 2 (0-based 1)
        inst.note_off(60);
        assert_eq!(inst.midi.events().last().unwrap().bytes[0], 0x81);
    }

    #[test]
    fn an_overflow_drops_the_block_and_recovers_delivered_notes() {
        let mut inst = instrument(HostedOptions::default());
        inst.delivered_keys.set(0, 60, true);
        // Fill the 8 KiB budget.
        let big = vec![0u8; 1024];
        for _ in 0..7 {
            assert!(inst.queue_midi(&big, 0));
        }
        assert!(!inst.queue_midi(&big, 0));
        assert!(inst.midi.is_empty());
        inst.recover_midi();
        let events = inst.midi.events().to_vec();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].bytes, vec![0x80, 60, 0]);
        assert!(!inst.midi_overflow);
        inst.end_block();
        assert!(inst.queue_midi(&big, 0));
    }

    #[test]
    fn generator_smart_disable_sleeps_after_4_s_of_silence_and_wakes() {
        // From PluginHost.cpp's generatorSmartDisableSelfTest: the rack's loop skips a channel while idle().
        const BLOCK: usize = 256;
        let silence = vec![vec![0.0f32; BLOCK]];
        let sound = vec![vec![0.25f32; BLOCK]];
        let mut inst = instrument(HostedOptions::default());
        let mut render = |inst: &mut PluginInstrument<Fake>, channels: &[Vec<f32>]| {
            let events = !inst.midi.is_empty();
            inst.run_block();
            inst.note_smart_block(BLOCK as i32, events, channels);
        };

        // off (FL's default, every old project): called all the time, the counter kept at zero
        inst.configure_smart(false, true);
        for _ in 0..(6.0 * 48000.0 / BLOCK as f64) as i32 {
            render(&mut inst, &silence);
        }
        assert!(!inst.idle(true));
        assert_eq!(inst.smart.silent_samples, 0);

        // on: 3.9 s of silence is not asleep, 4 s is
        inst.configure_smart(true, true);
        for _ in 0..(3.9 * 48000.0 / BLOCK as f64) as i32 {
            render(&mut inst, &silence);
        }
        assert!(!inst.idle(true));
        for _ in 0..20 {
            render(&mut inst, &silence);
        }
        assert!(inst.idle(true));
        // the global switch (Settings › Audio › CPU) wakes it without touching the counter
        assert!(!inst.idle(false));

        // a note wakes it at once, and a held note (audible output) keeps it awake
        inst.note_on(60, 0.8);
        assert!(!inst.idle(true));
        for _ in 0..(6.0 * 48000.0 / BLOCK as f64) as i32 {
            render(&mut inst, &sound);
        }
        assert!(!inst.idle(true));
        assert_eq!(inst.smart.silent_samples, 0);

        // released: asleep again 4 s later
        inst.note_off(60);
        for _ in 0..(4.2 * 48000.0 / BLOCK as f64) as i32 {
            render(&mut inst, &silence);
        }
        assert!(inst.idle(true));

        // "Allow smart disable" off wakes it too
        inst.configure_smart(true, false);
        assert!(!inst.idle(true));
    }

    #[test]
    fn idle_is_blocked_by_queued_work_a_reset_and_a_crash() {
        let mut inst = instrument(HostedOptions::default());
        inst.configure_smart(true, true);
        inst.smart.silent_samples = inst.smart_hold;
        assert!(inst.idle(true));

        // a queued MIDI message
        assert!(inst.queue_midi(&[0x90, 60, 100], 0));
        assert!(!inst.idle(true));
        inst.midi.clear();
        assert!(inst.idle(true));

        // the fixed block's pending MIDI
        inst.set_render_state(RenderState::new(64, 2, vec![OutputInfo { channel: 0, channels: 2, active_by_default: true }], None));
        inst.render.as_mut().unwrap().pending.add(&[0x90, 60, 100], 0);
        assert!(!inst.idle(true));
        inst.render.as_mut().unwrap().pending.clear();
        assert!(inst.idle(true));

        // a reset before the next block, and a crashed plugin
        inst.reset_pending = true;
        assert!(!inst.idle(true));
        inst.reset_pending = false;
        inst.crashed = true;
        assert!(!inst.idle(true));
    }

    #[test]
    fn the_smart_hold_follows_the_plugin_rate_and_a_silent_render_counts() {
        let mut inst = instrument(HostedOptions { send_bend_range: false, ..HostedOptions::default() });
        inst.configure_smart(true, true);
        assert_eq!(inst.smart_hold, 192000); // 4 s at 48 kHz
        inst.plugin.rate = 44100.0;
        inst.configure_smart(true, true);
        assert_eq!(inst.smart_hold, 176400);

        // The render graph feeds the counter: a silent block counts, an audible one resets it.
        inst.set_render_state(RenderState::new(64, 2, vec![OutputInfo { channel: 0, channels: 2, active_by_default: true }], None));
        inst.sent_bend = 8192; // centre already sent: the block carries no bend event
        let (mut l, mut r) = ([0.0f32; 64], [0.0f32; 64]);
        inst.render(&mut l, &mut r, 64, 1.0, 1.0);
        assert_eq!(inst.smart.silent_samples, 64);
        inst.plugin.render_value = 0.25;
        inst.render(&mut l, &mut r, 64, 1.0, 1.0);
        assert_eq!(inst.smart.silent_samples, 0);
    }

    #[test]
    fn the_plugins_own_notes_are_told_from_echoes() {
        let mut guard = EchoGuard::default();
        guard.note_in(60, 1000);
        // Its note on 10 ms later is the echo of the sent note.
        assert!(!guard.note_out(60, true, 1480, 2400));
        assert!(!guard.note_out(60, false, 2000, 2400));
        // A key it was not sent plays its own note.
        assert!(guard.note_out(64, true, 3000, 2400));
        assert!(guard.note_out(64, false, 4000, 2400));
        // After the window the same key is its own again.
        guard.note_in(60, 10000);
        assert!(guard.note_out(60, true, 13000, 2400));
    }

    #[test]
    fn the_plugin_output_fills_the_midi_out_and_a_take() {
        let mut inst = instrument(HostedOptions::default());
        inst.record_own = true;
        inst.hardware_out = true;
        let output = vec![
            MidiEvent { offset: 3, bytes: vec![0x90, 64, 100] },
            MidiEvent { offset: 10, bytes: vec![0x80, 64, 0] },
            MidiEvent { offset: 12, bytes: vec![0xb0, 7, 90] },
        ];
        inst.collect_midi_output(&output);
        let notes = inst.take_midi_output(10);
        assert_eq!(notes.len(), 2);
        assert_eq!(notes[0], MidiOutNote { key: 64, velocity: 100.0 / 127.0 });
        assert_eq!(notes[1], MidiOutNote { key: 64, velocity: 0.0 });
        assert!(inst.take_midi_output(10).is_empty());
        assert_eq!(inst.take_own_notes(10).len(), 2);
        assert_eq!(inst.take_hardware_midi(10).len(), 3); // note on, note off, CC
        assert_eq!(inst.take_hardware_midi(10).len(), 0);
    }

    #[test]
    fn held_keys_are_all_released_before_the_panic() {
        let mut inst = instrument(HostedOptions::default());
        inst.note_on(60, 0.5);
        inst.note_on(64, 0.5);
        inst.panic();
        let events = inst.midi.events().to_vec();
        let offs: Vec<_> = events.iter().filter(|e| e.bytes[0] == 0x80).collect();
        assert_eq!(offs.len(), 2);
        assert!(events.iter().any(|e| e.bytes == [0xb0, 123, 0]));
        assert!(events.iter().any(|e| e.bytes == [0xb0, 120, 0]));
        assert_eq!(inst.plugin.resets, 1);
    }

    #[test]
    fn a_slide_bends_in_steps_of_64_samples() {
        let mut inst = instrument(HostedOptions { bend_range: 2, ..HostedOptions::default() });
        inst.note_on(60, 0.5);
        inst.slide_to(62, 128.0);
        let before = inst.midi.len();
        inst.bend_block(128, 0);
        let bends: Vec<_> = inst.midi.events()[before..].iter().filter(|e| e.bytes[0] == 0xe0).collect();
        assert_eq!(bends.len(), 2); // 128 samples = two 64-sample steps
        assert_eq!(inst.slide_left, 0.0);
    }

    #[test]
    fn a_block_runs_the_controls_bend_and_the_plugin() {
        let mut inst = instrument(HostedOptions::default());
        inst.note_on(60, 0.5);
        inst.plugin.output = vec![MidiEvent { offset: 1, bytes: vec![0x90, 72, 100] }];
        inst.run_block();
        assert_eq!(inst.plugin.processed.len(), 1);
        assert!(inst.plugin.processed[0].iter().any(|e| e.bytes == [0x90, 60, 64]));
        assert_eq!(inst.take_midi_output(4)[0].key, 72);
        assert_eq!(inst.samples_seen, 64);
        assert!(inst.delivered_keys.held(0, 60)); // the note the plugin received
    }

    #[test]
    fn the_render_graph_mixes_the_main_output_and_routes_the_others() {
        let outs = vec![
            OutputInfo { channel: 0, channels: 2, active_by_default: true },
            OutputInfo { channel: 2, channels: 2, active_by_default: true },
        ];
        let mut inst = instrument(HostedOptions::default());
        inst.set_render_state(RenderState::new(4, 4, outs, None));
        inst.configure_render(&[OutputRoute::default(), OutputRoute::default()], false, 5);
        assert_eq!(output_target_track(5, OutputRoute { offset: 2, active: None }), 7);
        assert_eq!(output_target_track(1, OutputRoute { offset: -9, active: None }), 0);
        assert_eq!(output_target_track(5, OutputRoute::default()), 5);

        // The plugin's four channels carry 1, 2, 3, 4.
        struct Channels;
        let mut host = Fake::new();
        host.block = 4;
        host.render_value = 1.0;
        let mut left = [0.0f32; 4];
        let mut right = [0.0f32; 4];
        let _ = host;
        // The plugin's own render host numbers its channels: 1, 2, 3, 4.
        inst.plugin.render_numbered = true;
        inst.begin_chunk(4);
        inst.render(&mut left, &mut right, 4, 1.0, 1.0);
        assert_eq!(left, [4.0; 4]); // (1 + 3)
        assert_eq!(right, [6.0; 4]); // (2 + 4)

        // Output 2 routed two tracks further: it goes to its aux buffer, not the main mix.
        inst.configure_render(&[OutputRoute::default(), OutputRoute { offset: 2, active: None }], false, 5);
        assert_eq!(inst.render.as_ref().unwrap().aux_output_track(1), 7);
        assert_eq!(inst.render.as_ref().unwrap().aux_output_track(0), -1);
        let mut left = [0.0f32; 4];
        let mut right = [0.0f32; 4];
        inst.begin_chunk(4);
        inst.render(&mut left, &mut right, 4, 1.0, 1.0);
        assert_eq!(left, [1.0; 4]);
        assert_eq!(right, [2.0; 4]);
        assert_eq!(inst.render.as_ref().unwrap().aux_output_data(1, 0).unwrap()[..4], [3.0; 4]);
        assert_eq!(inst.render.as_ref().unwrap().aux_output_data(1, 1).unwrap()[..4], [4.0; 4]);
        let mut aux_left = [0.0f32; 4];
        let mut aux_right = [0.0f32; 4];
        inst.render.as_ref().unwrap().mix_aux(1, 0, 4, 1.0, 1.0, &mut aux_left, &mut aux_right);
        assert_eq!(aux_left, [3.0; 4]);
        assert_eq!(aux_right, [4.0; 4]);
        let _ = Channels;
    }

    #[test]
    fn a_fixed_block_delays_the_output_by_one_block() {
        let outs = vec![OutputInfo { channel: 0, channels: 1, active_by_default: true }];
        let mut inst = instrument(HostedOptions::default());
        inst.set_render_state(RenderState::new(4, 1, outs, Some(2)));
        inst.configure_render(&[], false, 0);
        inst.plugin.render_value = 1.0;

        // One render = one fixed block (2 frames).
        let mut left = [0.0f32; 2];
        let mut right = [0.0f32; 2];
        inst.begin_chunk(2);
        inst.render(&mut left, &mut right, 2, 1.0, 1.0);
        // The first block was only collected: nothing comes out yet.
        assert_eq!(left, [0.0; 2]);
        let mut left = [0.0f32; 2];
        let mut right = [0.0f32; 2];
        inst.begin_chunk(2);
        inst.render(&mut left, &mut right, 2, 1.0, 1.0);
        // The processed block of the first render comes back now.
        assert_eq!(left, [1.0; 2]);
        assert_eq!(right, [1.0; 2]);
    }

    /// A side-echo plugin (the C++ self-test's): with its side bus on it plays its side input and drops
    /// its main input; off, the main input passes.
    #[derive(Default)]
    struct SideEcho {
        side_active: bool,
        side_calls: usize,
        blocks: usize,
    }
    impl HostedInstance for SideEcho {
        fn sample_rate(&self) -> f64 {
            48000.0
        }
        fn block_size(&self) -> i32 {
            64
        }
        fn produces_midi(&self) -> bool {
            false
        }
        fn process_block(&mut self, midi: &mut MidiBuffer) {
            midi.clear();
        }
        fn parameter_value(&mut self, _index: i32) -> f32 {
            -1.0
        }
        fn set_parameter(&mut self, _index: i32, _value: f32) {}
        fn reset(&mut self) {}
        fn tail_seconds(&self) -> f64 {
            0.0
        }
    }
    impl RenderHost for SideEcho {
        fn try_lock(&mut self) -> bool {
            true
        }
        fn render_block(&mut self, buffer: &mut [Vec<f32>], midi: &mut MidiBuffer) -> bool {
            self.blocks += 1;
            midi.clear();
            if self.side_active && buffer.len() >= 4 {
                for c in 0..2 {
                    let side = buffer[2 + c].clone();
                    buffer[c].copy_from_slice(&side);
                }
            }
            true
        }
        fn input_buses(&self) -> Vec<InputBusProfile> {
            vec![
                InputBusProfile { channels: 2, enabled: true },
                InputBusProfile { channels: 2, enabled: self.side_active },
            ]
        }
        fn side_input_first_channel(&self) -> i32 {
            2
        }
        fn set_side_bus_active(&mut self, on: bool) {
            self.side_active = on;
            self.side_calls += 1;
        }
    }

    fn side_effect(fixed: Option<i32>) -> PluginEffect<SideEcho> {
        let outs = vec![OutputInfo { channel: 0, channels: 2, active_by_default: true }];
        let buses = [
            InputBusProfile { channels: 2, enabled: true },
            InputBusProfile { channels: 2, enabled: false },
        ];
        let mut fx = PluginEffect::new(SideEcho::default(), false);
        fx.set_effect_render(EffectRenderState::from_buses(4, 4, outs, &buses, 2, fixed));
        fx
    }

    #[test]
    fn the_side_input_reaches_the_bus_and_silence_when_it_is_removed() {
        let mut fx = side_effect(None);
        assert!(fx.render.as_ref().unwrap().can_take_side_input());
        assert!(!fx.render.as_ref().unwrap().has_side_input());
        assert!(!fx.set_side_input_active(false)); // already off
        assert!(fx.set_side_input_active(true));
        assert_eq!(fx.plugin.side_calls, 1);
        assert!(fx.render.as_ref().unwrap().has_side_input());
        assert_eq!(fx.render.as_ref().unwrap().side_channel, 2);

        let sl = [0.5f32; 4];
        let sr = [-0.5f32; 4];
        let mut left = [0.25f32; 4];
        let mut right = [0.25f32; 4];
        fx.process_render(&mut left, &mut right, 4, EffectInputs { side: Some((&sl, Some(&sr))), ..Default::default() }, &[]);
        assert_eq!(left, [0.5; 4]);
        assert_eq!(right, [-0.5; 4]);

        // No sidechain this call: silence on the bus, not the last call's audio.
        let mut left = [0.25f32; 4];
        let mut right = [0.25f32; 4];
        fx.process_render(&mut left, &mut right, 4, EffectInputs::default(), &[]);
        assert_eq!(left, [0.0; 4]);

        assert!(fx.set_side_input_active(false));
        assert!(!fx.render.as_ref().unwrap().has_side_input());
        let mut left = [0.25f32; 4];
        let mut right = [0.25f32; 4];
        fx.process_render(&mut left, &mut right, 4, EffectInputs::default(), &[]);
        assert_eq!(left, [0.25; 4]); // the main input plays again
    }

    #[test]
    fn a_fixed_block_carries_the_sidechain_delayed_by_one_block() {
        let mut fx = side_effect(Some(2));
        assert!(fx.set_side_input_active(true));
        let sl = [0.5f32; 2];
        let sr = [-0.5f32; 2];
        let inputs = EffectInputs { side: Some((&sl, Some(&sr))), ..Default::default() };
        let mut left = [0.25f32; 2];
        let mut right = [0.25f32; 2];
        fx.process_render(&mut left, &mut right, 2, inputs, &[]);
        assert_eq!(left, [0.0; 2]); // the first fixed block was only collected
        let mut left = [0.25f32; 2];
        let mut right = [0.25f32; 2];
        fx.process_render(&mut left, &mut right, 2, inputs, &[]);
        assert_eq!(left, [0.5; 2]); // the first block's sidechain comes back
        assert_eq!(right, [-0.5; 2]);
    }

    #[test]
    fn connections_route_the_pairs_and_silence_the_inactive_ones() {
        let outs = vec![
            OutputInfo { channel: 0, channels: 2, active_by_default: true },
            OutputInfo { channel: 2, channels: 2, active_by_default: true },
        ];
        let mut fx = PluginEffect::new(Fake::new(), false);
        fx.plugin.render_numbered = true;
        fx.set_effect_render(EffectRenderState::new(4, 4, outs, false, -1, 0, None));
        fx.render.as_mut().unwrap().set_connections(true, &[MODE_INSERT, 3]);
        assert_eq!(fx.render.as_ref().unwrap().extra_output_track(1), Some(3));
        assert_eq!(fx.render.as_ref().unwrap().mode_of(0), MODE_INSERT);

        let mut left = [0.0f32; 4];
        let mut right = [0.0f32; 4];
        fx.process_render(&mut left, &mut right, 4, EffectInputs::default(), &[]);
        assert_eq!(left, [1.0; 4]); // pair 0 into the insert
        assert_eq!(right, [2.0; 4]);
        assert_eq!(fx.render.as_ref().unwrap().extra_output_data(1, 0).unwrap()[..4], [3.0; 4]);
        assert_eq!(fx.render.as_ref().unwrap().extra_output_data(1, 1).unwrap()[..4], [4.0; 4]);

        // Pair 0 silent, pair 1 into the insert.
        fx.render.as_mut().unwrap().clear_extra_outputs();
        fx.render.as_mut().unwrap().set_connections(true, &[MODE_SILENT, MODE_INSERT]);
        let mut left = [9.0f32; 4];
        let mut right = [9.0f32; 4];
        fx.process_render(&mut left, &mut right, 4, EffectInputs::default(), &[]);
        assert_eq!(left, [3.0; 4]);
        assert_eq!(right, [4.0; 4]);
        assert_eq!(fx.render.as_ref().unwrap().extra_output_data(0, 0).unwrap()[..4], [0.0; 4]);

        // Not routed: the first pair only, as before Connections (the modes are not kept).
        fx.render.as_mut().unwrap().set_connections(false, &[MODE_INSERT, 3]);
        assert_eq!(fx.render.as_ref().unwrap().mode_of(1), MODE_INSERT);
        let mut left = [0.0f32; 4];
        let mut right = [0.0f32; 4];
        fx.process_render(&mut left, &mut right, 4, EffectInputs::default(), &[]);
        assert_eq!(left, [1.0; 4]);
        assert_eq!(right, [2.0; 4]);
    }

    #[test]
    fn a_replacement_main_input_and_timed_parameters_reach_the_block() {
        let mut fx = side_effect(None); // side bus off: the main input passes through the echo plugin
        let other = [9.0f32; 4];
        let mut left = [0.25f32; 4];
        let mut right = [0.25f32; 4];
        let inputs = EffectInputs { main: Some(EffectMainInput::Data(&other, None)), ..Default::default() };
        fx.process_render(&mut left, &mut right, 4, inputs, &[]);
        assert_eq!(left, [9.0; 4]); // input 1 from another insert, right falling back to left
        assert_eq!(right, [9.0; 4]);

        let inputs = EffectInputs { main: Some(EffectMainInput::Silence), ..Default::default() };
        fx.process_render(&mut left, &mut right, 4, inputs, &[]);
        assert_eq!(left, [0.0; 4]);
        assert!(fx.render.as_ref().unwrap().takes_timed_parameters());
    }

    #[test]
    fn a_crashed_effect_block_keeps_its_dry_input_and_is_never_called_again() {
        struct Crashy {
            blocks: usize,
        }
        impl HostedInstance for Crashy {
            fn sample_rate(&self) -> f64 {
                48000.0
            }
            fn block_size(&self) -> i32 {
                64
            }
            fn produces_midi(&self) -> bool {
                false
            }
            fn process_block(&mut self, midi: &mut MidiBuffer) {
                midi.clear();
            }
            fn parameter_value(&mut self, _index: i32) -> f32 {
                -1.0
            }
            fn set_parameter(&mut self, _index: i32, _value: f32) {}
            fn reset(&mut self) {}
            fn tail_seconds(&self) -> f64 {
                0.0
            }
        }
        impl RenderHost for Crashy {
            fn try_lock(&mut self) -> bool {
                true
            }
            fn render_block(&mut self, _buffer: &mut [Vec<f32>], _midi: &mut MidiBuffer) -> bool {
                self.blocks += 1;
                false
            }
        }
        let mut fx = PluginEffect::new(Crashy { blocks: 0 }, false);
        fx.set_effect_render(EffectRenderState::new(4, 2, vec![OutputInfo { channel: 0, channels: 2, active_by_default: true }], false, -1, 0, None));
        let mut left = [0.25f32; 4];
        let mut right = [0.5f32; 4];
        fx.process_render(&mut left, &mut right, 4, EffectInputs::default(), &[]);
        assert_eq!(left, [0.25; 4]); // dry
        assert!(fx.crashed);
        fx.process_render(&mut left, &mut right, 4, EffectInputs::default(), &[]);
        assert_eq!(fx.plugin.blocks, 1);
    }

    #[test]
    fn an_effect_reports_its_tail_and_parameters() {
        let mut effect = PluginEffect::new(Fake::new(), true);
        assert_eq!(effect.tail_samples(), 96000);
        assert_eq!(effect.parameter_value(1), 0.5);
        effect.set_parameter(1, 0.25);
        assert_eq!(effect.parameter_value(1), 0.25);
        effect.crashed = true;
        assert_eq!(effect.tail_samples(), -1);
        assert_eq!(effect.parameter_value(1), -1.0);
        effect.set_parameter(1, 1.0);
        assert_eq!(effect.plugin.params[1], 0.25);

        let mut no_tail = PluginEffect::new(Fake::new(), false);
        assert_eq!(no_tail.tail_samples(), -1);
        no_tail.plugin.tail = 0.0;
        assert_eq!(no_tail.tail_samples(), -1);
    }

    #[test]
    fn a_declared_tail_is_finite_capped_ceiled_and_latency_compensated() {
        let mut tailed = PluginEffect::new(Fake::new(), true);
        tailed.plugin.tail = 0.0;
        assert_eq!(tailed.tail_samples(), 0);
        tailed.plugin.latency = 100;
        assert_eq!(tailed.latency_samples(), 100);
        tailed.set_effect_render(EffectRenderState::new(
            64,
            2,
            vec![OutputInfo { channel: 0, channels: 2, active_by_default: true }],
            false,
            -1,
            0,
            Some(64),
        ));
        assert_eq!(tailed.latency_samples(), 164);
        tailed.plugin.tail = 2.0;
        assert_eq!(tailed.tail_samples(), 96_164); // ceil (2.0 * 48000) + 164
        tailed.plugin.rate = 0.0;
        assert_eq!(tailed.tail_samples(), 88_364); // 44100 when the rate is unknown
        tailed.plugin.rate = 48000.0;
        for bad in [-1.0, f64::NAN, f64::INFINITY, 3601.0] {
            tailed.plugin.tail = bad;
            assert_eq!(tailed.tail_samples(), -1, "tail {bad}");
        }
        tailed.plugin.tail = 3600.0;
        assert_eq!(tailed.tail_samples(), 3600 * 48000 + 164);
        tailed.crashed = true;
        assert_eq!((tailed.tail_samples(), tailed.latency_samples()), (-1, 0));
    }
}

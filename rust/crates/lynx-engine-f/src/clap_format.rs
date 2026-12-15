//! Port of `src/engine/ClapFormat.cpp`: CLAP plugin hosting. The CLAP ABI (`clap_plugin_t`, the host callbacks,
//! the extension structs) and the JUCE `AudioPluginFormat` / `AudioPluginInstance` are the SDK boundary. This
//! module ports the logic LYNX adds around it:
//!
//! - descriptor identity: the JUCE-style id hash and the plugin description ([`id_hash`], [`describe`]);
//! - the state-context scope (`clap.state-context`), thread-local as in the C++ ([`ScopedStateContext`]);
//! - the remote-control pages and voice info the UI reads ([`remote_pages`], [`voice_info`]), the
//!   `--clapext` description text ([`describe_clap_plugin`]) and the format's scan-path decisions
//!   ([`file_might_contain_clap`], [`find_all_types`], [`search_paths_for_clap`],
//!   [`default_locations_clap`]);
//! - the deferred teardown queue (CLAP's threading rules, issue #46): instances deleted off the message thread
//!   are torn down there, and the deleting thread waits a bounded time ([`PendingTeardowns`]);
//! - preset discovery's file filter and limits.

use std::cell::Cell;

/// `hasFeature`
pub fn has_feature<'a>(features: impl IntoIterator<Item = &'a str>, feature: &str) -> bool {
    features.into_iter().any(|f| f == feature)
}

/// `juce::String::hashCode` over UTF-16 code units: `h = 31 * h + unit`.
pub fn juce_string_hash_code(s: &str) -> i32 {
    let mut h: i32 = 0;
    for unit in s.encode_utf16() {
        h = h.wrapping_mul(31).wrapping_add(unit as i32);
    }
    h
}

/// `idHash`: the CLAP plugin id's JUCE hash.
pub fn id_hash(plugin_id: &str) -> i32 {
    juce_string_hash_code(plugin_id)
}

/// What a CLAP descriptor says (the `clap_plugin_descriptor_t` fields LYNX reads).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClapDescriptor {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub vendor: Option<String>,
    pub version: Option<String>,
    pub features: Vec<String>,
}

/// LYNX's plugin description fields (JUCE's `PluginDescription` without the JUCE type).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DescribedPlugin {
    pub name: String,
    pub descriptive_name: String,
    pub plugin_format_name: String,
    pub manufacturer_name: String,
    pub version: String,
    pub file_or_identifier: String,
    pub unique_id: i32,
    pub deprecated_uid: i32,
    pub is_instrument: bool,
    pub num_input_channels: i32,
    pub num_output_channels: i32,
    pub has_shared_container: bool,
    pub category: String,
}

pub const FORMAT_NAME: &str = "CLAP";
pub const FEATURE_INSTRUMENT: &str = "instrument";

/// `describe`: one scanned CLAP plugin.
pub fn describe(d: &ClapDescriptor, file: &str, plugins_in_file: usize) -> DescribedPlugin {
    let is_instrument = has_feature(d.features.iter().map(String::as_str), FEATURE_INSTRUMENT);
    DescribedPlugin {
        name: d.name.clone(),
        descriptive_name: d.description.clone().unwrap_or_else(|| d.name.clone()),
        plugin_format_name: FORMAT_NAME.to_string(),
        manufacturer_name: d.vendor.clone().unwrap_or_default(),
        version: d.version.clone().unwrap_or_default(),
        file_or_identifier: file.to_string(),
        unique_id: id_hash(&d.id),
        deprecated_uid: id_hash(&d.id),
        is_instrument,
        num_input_channels: if is_instrument { 0 } else { 2 },
        num_output_channels: 2,
        has_shared_container: plugins_in_file > 1,
        category: d.features.join("|"),
    }
}

// ---------------------------------------------------------------------------------------------------------------
// ClapParameter (the hosted parameter wrapper)
// ---------------------------------------------------------------------------------------------------------------

/// `CLAP_PARAM_IS_STEPPED` (`clap/ext/params.h`).
pub const PARAM_IS_STEPPED: u32 = 1 << 0;
/// `CLAP_PARAM_IS_AUTOMATABLE`.
pub const PARAM_IS_AUTOMATABLE: u32 = 1 << 5;
/// JUCE `AudioProcessorParameter::getNumSteps` for a continuous parameter.
pub const DEFAULT_NUM_STEPS: i32 = 2147483647;

/// `ClapParameter`: one parameter of a CLAP plugin, with LYNX's plain <-> normalised conversions.
/// The `cookie` is the plugin's opaque `void*` from `clap_param_info_t`, kept as an integer.
#[derive(Clone, Debug, PartialEq)]
pub struct ClapParameter {
    pub id: u32,
    pub cookie: usize,
    pub minimum: f64,
    pub maximum: f64,
    pub default_value: f64,
    pub flags: u32,
    pub name: String,
    normalised: f32,
}

impl ClapParameter {
    /// `ClapParameter (owner, info, current)`: the stored normalised value starts at `toNormalised (current)`.
    pub fn new(id: u32, cookie: usize, minimum: f64, maximum: f64, default_value: f64, flags: u32, name: &str, current: f64) -> Self {
        let mut p = Self {
            id,
            cookie,
            minimum,
            maximum,
            default_value,
            flags,
            name: name.to_string(),
            normalised: 0.0,
        };
        p.normalised = p.to_normalised(current);
        p
    }

    /// `getParameterID`: the id as a decimal string.
    pub fn parameter_id(&self) -> String {
        format!("{}", self.id as i64)
    }
    /// `getValue`.
    pub fn value(&self) -> f32 {
        self.normalised
    }
    /// `setValue`: stores the normalised value and returns the plain value `queueParam` is handed
    /// (with this parameter's id and cookie).
    pub fn set_value(&mut self, v: f32) -> f64 {
        self.normalised = v;
        self.to_plain(v)
    }
    /// `getDefaultValue`.
    pub fn default_normalised(&self) -> f32 {
        self.to_normalised(self.default_value)
    }
    /// `getName (maximumLength)`.
    pub fn truncated_name(&self, maximum_length: i32) -> String {
        crate::prefix_chars(&self.name, maximum_length)
    }
    /// `getLabel`: a CLAP parameter has no label.
    pub fn label(&self) -> String {
        String::new()
    }
    /// `getValueForText`: the text's numeric prefix, normalised.
    pub fn value_for_text(&self, text: &str) -> f32 {
        self.to_normalised(crate::juce_double_value(text))
    }
    /// `isAutomatable`.
    pub fn is_automatable(&self) -> bool {
        self.flags & PARAM_IS_AUTOMATABLE != 0
    }
    /// `isDiscrete`.
    pub fn is_discrete(&self) -> bool {
        self.flags & PARAM_IS_STEPPED != 0
    }
    /// `getNumSteps`: a stepped parameter has `(maximum - minimum) + 1` steps (at least 2, the cast
    /// truncating); a continuous one keeps JUCE's default.
    pub fn num_steps(&self) -> i32 {
        if self.is_discrete() {
            (((self.maximum - self.minimum) as i32) + 1).max(2)
        } else {
            DEFAULT_NUM_STEPS
        }
    }
    /// `toPlain`.
    pub fn to_plain(&self, v: f32) -> f64 {
        self.minimum + (self.maximum - self.minimum) * v as f64
    }
    /// `toNormalised`: clamped to 0..1, and 0 when the range is empty or reversed.
    pub fn to_normalised(&self, plain: f64) -> f32 {
        if self.maximum > self.minimum {
            ((plain - self.minimum) / (self.maximum - self.minimum)).clamp(0.0, 1.0) as f32
        } else {
            0.0
        }
    }
    /// `setFromPlugin`.
    pub fn set_from_plugin(&mut self, plain: f64) {
        self.normalised = self.to_normalised(plain);
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The input event list (no allocation on the audio thread)
// ---------------------------------------------------------------------------------------------------------------

/// `CLAP_CORE_EVENT_SPACE_ID`.
pub const CORE_EVENT_SPACE_ID: u16 = 0;
/// `CLAP_EVENT_NOTE_ON`.
pub const EVENT_NOTE_ON: u16 = 0;
/// `CLAP_EVENT_NOTE_OFF`.
pub const EVENT_NOTE_OFF: u16 = 1;
/// `CLAP_EVENT_NOTE_CHOKE`.
pub const EVENT_NOTE_CHOKE: u16 = 2;
/// `CLAP_EVENT_NOTE_END`.
pub const EVENT_NOTE_END: u16 = 3;
/// `CLAP_EVENT_NOTE_EXPRESSION`.
pub const EVENT_NOTE_EXPRESSION: u16 = 4;
/// `CLAP_EVENT_PARAM_VALUE`.
pub const EVENT_PARAM_VALUE: u16 = 5;
/// `CLAP_EVENT_PARAM_MOD`.
pub const EVENT_PARAM_MOD: u16 = 6;
/// `CLAP_EVENT_MIDI`.
pub const EVENT_MIDI: u16 = 10;

/// A `clap_event_header_t` as `makeEvent` fills it in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EventHeader {
    pub size: u32,
    pub time: u32,
    pub space_id: u16,
    pub type_: u16,
    pub flags: u32,
}

/// `makeEvent <Event> (type, time)`: a zeroed event whose header carries its size, time, the core
/// space id and no flags. `event_size` is `sizeof (Event)` in the C++.
pub fn make_event_header(event_size: u32, type_: u16, time: u32) -> EventHeader {
    EventHeader { size: event_size, time, space_id: CORE_EVENT_SPACE_ID, type_, flags: 0 }
}

/// EventList's byte pool: `pool.resize (64 * 1024)`.
pub const EVENT_POOL_BYTES: usize = 64 * 1024;
/// EventList's offset capacity: `offsets.reserve (4096)`.
pub const EVENT_MAX_OFFSETS: usize = 4096;

/// The size an event occupies in the pool: `(sizeof (Event) + 7) & ~7`.
pub fn event_aligned_size(size: usize) -> usize {
    (size + 7) & !7
}

/// `EventList`: events are copied into one fixed byte pool (8-aligned slots, never allocating); a
/// full pool or a full offset table drops the event. `get` reads an event back by its list index
/// (`nullptr` past the end in the C++), and `sortByTime` is the same stable insertion sort.
#[derive(Clone, Debug)]
pub struct EventList {
    pool: Vec<u8>,
    offsets: Vec<u32>,
    sizes: Vec<u32>,
    times: Vec<u32>,
    used: usize,
}

impl Default for EventList {
    fn default() -> Self {
        Self::new()
    }
}

impl EventList {
    pub fn new() -> Self {
        Self {
            pool: vec![0; EVENT_POOL_BYTES],
            offsets: Vec::with_capacity(EVENT_MAX_OFFSETS),
            sizes: Vec::with_capacity(EVENT_MAX_OFFSETS),
            times: Vec::with_capacity(EVENT_MAX_OFFSETS),
            used: 0,
        }
    }

    /// `clear`.
    pub fn clear(&mut self) {
        self.offsets.clear();
        self.sizes.clear();
        self.times.clear();
        self.used = 0;
    }

    pub fn len(&self) -> usize {
        self.offsets.len()
    }
    pub fn is_empty(&self) -> bool {
        self.offsets.is_empty()
    }
    pub fn used(&self) -> usize {
        self.used
    }

    /// `add (e)`: copies `event` (its `sizeof`, not the padding) into the pool at `time`; false when
    /// the event was dropped because the pool or the offset table is full.
    pub fn add(&mut self, event: &[u8], time: u32) -> bool {
        let size = event_aligned_size(event.len());
        if self.used + size > self.pool.len() || self.offsets.len() == EVENT_MAX_OFFSETS {
            return false;
        }
        self.pool[self.used..self.used + event.len()].copy_from_slice(event);
        self.offsets.push(self.used as u32);
        self.sizes.push(event.len() as u32);
        self.times.push(time);
        self.used += size;
        true
    }

    /// `list.get (i)`: the stored event bytes, or `None` past the end.
    pub fn get(&self, i: usize) -> Option<&[u8]> {
        let offset = *self.offsets.get(i)? as usize;
        let size = self.sizes[i] as usize;
        Some(&self.pool[offset..offset + size])
    }

    /// The `time` of the event at list index `i` (what `sortByTime` reads out of its header).
    pub fn time_of(&self, i: usize) -> Option<u32> {
        self.times.get(i).copied()
    }

    /// `sortByTime`: an insertion sort in the order the events were added, stable at equal times.
    pub fn sort_by_time(&mut self) {
        for i in 1..self.offsets.len() {
            let (item, size, t) = (self.offsets[i], self.sizes[i], self.times[i]);
            let mut j = i;
            while j > 0 && self.times[j - 1] > t {
                self.offsets[j] = self.offsets[j - 1];
                self.sizes[j] = self.sizes[j - 1];
                self.times[j] = self.times[j - 1];
                j -= 1;
            }
            self.offsets[j] = item;
            self.sizes[j] = size;
            self.times[j] = t;
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// MIDI in (`ClapInstance::addMidi`), note expressions (`mpe::toNoteExpression`), MIDI out
// (`outEvents.try_push`), timed parameters and the transport (`fillTransport`)
// ---------------------------------------------------------------------------------------------------------------

/// `CLAP_EVENT_TRANSPORT` (`clap/events.h`).
pub const EVENT_TRANSPORT: u16 = 9;
/// `CLAP_NOTE_EXPRESSION_TUNING`.
pub const NOTE_EXPRESSION_TUNING: u32 = 2;
/// `CLAP_NOTE_EXPRESSION_BRIGHTNESS`.
pub const NOTE_EXPRESSION_BRIGHTNESS: u32 = 5;
/// `CLAP_NOTE_EXPRESSION_PRESSURE`.
pub const NOTE_EXPRESSION_PRESSURE: u32 = 6;
/// `CLAP_BEATTIME_FACTOR` (`clap/fixedpoint.h`): beats are stored scaled by 2^31.
pub const BEATTIME_FACTOR: i64 = 1 << 31;
/// `CLAP_SECTIME_FACTOR`: seconds are stored scaled by 2^31.
pub const SECTIME_FACTOR: i64 = 1 << 31;
/// `sizeof (clap_event_transport_t)`.
pub const TRANSPORT_EVENT_SIZE: u32 = 112;
/// `CLAP_TRANSPORT_HAS_TEMPO`.
pub const TRANSPORT_HAS_TEMPO: u32 = 1 << 0;
/// `CLAP_TRANSPORT_HAS_BEATS_TIMELINE`.
pub const TRANSPORT_HAS_BEATS_TIMELINE: u32 = 1 << 1;
/// `CLAP_TRANSPORT_HAS_SECONDS_TIMELINE`.
pub const TRANSPORT_HAS_SECONDS_TIMELINE: u32 = 1 << 2;
/// `CLAP_TRANSPORT_HAS_TIME_SIGNATURE`.
pub const TRANSPORT_HAS_TIME_SIGNATURE: u32 = 1 << 3;
/// `CLAP_TRANSPORT_IS_PLAYING`.
pub const TRANSPORT_IS_PLAYING: u32 = 1 << 4;
/// `CLAP_TRANSPORT_IS_RECORDING`.
pub const TRANSPORT_IS_RECORDING: u32 = 1 << 5;
/// `CLAP_TRANSPORT_IS_LOOP_ACTIVE`.
pub const TRANSPORT_IS_LOOP_ACTIVE: u32 = 1 << 6;

/// `mpe::bendCents (core/Mpe.h)`: a 14-bit pitch wheel over the range, in cents. The top of the
/// wheel is 8191 (it reaches the full range, as the bottom does).
pub fn mpe_bend_cents(bend14: i32, range_semitones: f32) -> f32 {
    let v = bend14.clamp(0, 16383) - 8192;
    (if v >= 0 { v as f32 / 8191.0 } else { v as f32 / 8192.0 }) * range_semitones * 100.0
}

/// Which per-note expression a member channel's message carries (`mpe::Expr`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MpeExpr {
    Pitch,
    Timbre,
    Pressure,
}

/// `mpe::toNoteExpression`: a member channel's pitch bend / CC 74 / channel pressure as a note
/// expression (pitch: semitones; timbre / pressure: 0..1). False = not one (the master channel,
/// a short bend, a non-74 CC, or any other message).
pub fn mpe_note_expression(bytes: &[u8], bend_range: f32) -> Option<(MpeExpr, i32, f64)> {
    if bytes.len() < 2 || bytes[0] & 0x0f == 0 {
        return None;
    }
    let channel = (bytes[0] & 0x0f) as i32;
    match bytes[0] & 0xf0 {
        0xe0 => {
            if bytes.len() < 3 {
                return None;
            }
            let bend = (bytes[1] & 0x7f) as i32 | ((bytes[2] & 0x7f) as i32) << 7;
            Some((MpeExpr::Pitch, channel, mpe_bend_cents(bend, bend_range) as f64 / 100.0))
        }
        0xd0 => Some((MpeExpr::Pressure, channel, (bytes[1] & 0x7f) as f64 / 127.0)),
        0xb0 => {
            if bytes.len() < 3 || bytes[1] & 0x7f != 74 {
                return None;
            }
            Some((MpeExpr::Timbre, channel, (bytes[2] & 0x7f) as f64 / 127.0))
        }
        _ => None,
    }
}

/// One event `addMidi` puts in the input list: a CLAP note, a note expression, or a raw MIDI
/// event. The header (size aside, which depends on the ABI struct) is `makeEvent`'s: core space,
/// the given time, no flags. Note ids are the C++'s -1, ports 0.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ClapInputEvent {
    Note { type_: u16, time: u32, channel: i16, key: i16, velocity: f64 },
    NoteExpression { time: u32, expression_id: u32, channel: i32, value: f64 },
    Midi { time: u32, data: [u8; 3] },
}

/// `ClapInstance::addMidi` without the JUCE message: the raw bytes in, the CLAP events out.
/// `bytes` is a JUCE `MidiMessage`'s raw data, so a note-on is a velocity-bearing 0x90 (JUCE's
/// `isNoteOn`), a note-off an 0x80 or a velocity-0 0x90, all-notes-off CC 123 and all-sound-off
/// CC 120. In the CLAP dialect notes go out as raw MIDI; in the MIDI dialect they become note
/// events (and all-notes-off releases each held note, choke for all-sound-off), and a member
/// channel's bend / CC 74 / pressure becomes a note expression while a range is set.
#[derive(Clone, Debug)]
pub struct MidiTranslator {
    pub state: NoteExpressionState,
    held_notes: [bool; 16 * 128],
}

impl MidiTranslator {
    pub fn new(state: NoteExpressionState) -> Self {
        Self { state, held_notes: [false; 16 * 128] }
    }

    /// The `heldNotes` mask: did a note on (channel 0-based, key) start and not yet end?
    pub fn held(&self, channel: i32, key: i32) -> bool {
        self.held_notes.get((channel.clamp(0, 15) * 128 + key.clamp(0, 127)) as usize).copied().unwrap_or(false)
    }

    /// `addMidi (m, time)`: the events it adds, in order.
    pub fn add_midi(&mut self, bytes: &[u8], time: u32) -> Vec<ClapInputEvent> {
        if bytes.is_empty() {
            return Vec::new();
        }
        let status = bytes[0];
        let channel = (status & 0x0f) as i32; // JUCE getChannel () - 1
        let key = if bytes.len() > 1 { (bytes[1] & 0x7f) as i32 } else { 0 };
        let note_on = status & 0xf0 == 0x90 && bytes.len() > 2 && bytes[2] > 0;
        let note_off = status & 0xf0 == 0x80 || (status & 0xf0 == 0x90 && bytes.len() > 2 && bytes[2] == 0);
        let midi_dialect = self.state.midi_dialect;
        if !midi_dialect && (note_on || note_off) && bytes.len() > 2 {
            let velocity = if note_on { bytes[2] as f64 / 127.0 } else { 0.0 };
            self.held_notes[(channel * 128 + key) as usize] = note_on;
            return vec![ClapInputEvent::Note {
                type_: if note_on { EVENT_NOTE_ON } else { EVENT_NOTE_OFF },
                time,
                channel: channel.clamp(0, 15) as i16,
                key: key as i16,
                velocity,
            }];
        }
        let all_notes_off = status & 0xf0 == 0xb0 && bytes.len() > 2 && bytes[1] & 0x7f == 123;
        let all_sound_off = status & 0xf0 == 0xb0 && bytes.len() > 2 && bytes[1] & 0x7f == 120;
        if !midi_dialect && (all_notes_off || all_sound_off) {
            // CLAP has no "all notes off": release each held note.
            let mut events = Vec::new();
            for (i, held) in self.held_notes.iter_mut().enumerate() {
                if *held {
                    events.push(ClapInputEvent::Note {
                        type_: if all_sound_off { EVENT_NOTE_CHOKE } else { EVENT_NOTE_OFF },
                        time,
                        channel: (i / 128) as i16,
                        key: (i % 128) as i16,
                        velocity: 0.0,
                    });
                    *held = false;
                }
            }
            return events;
        }
        let range = self.state.expression_range();
        if !midi_dialect && range > 0.0 {
            if let Some((expr, channel, value)) = mpe_note_expression(bytes, range) {
                let expression_id = match expr {
                    MpeExpr::Pitch => NOTE_EXPRESSION_TUNING,
                    MpeExpr::Timbre => NOTE_EXPRESSION_BRIGHTNESS,
                    MpeExpr::Pressure => NOTE_EXPRESSION_PRESSURE,
                };
                return vec![ClapInputEvent::NoteExpression { time, expression_id, channel, value }];
            }
        }
        if bytes.len() <= 3 {
            let mut data = [0u8; 3];
            data[..bytes.len()].copy_from_slice(bytes);
            return vec![ClapInputEvent::Midi { time, data }];
        }
        Vec::new()
    }
}

/// The JUCE length of the channel-voice message starting with `status`
/// (`MidiMessage::getMessageLengthFromFirstByte`, for status < 0xf0).
pub fn midi_message_length(status: u8) -> usize {
    match status & 0xf0 {
        0xc0 | 0xd0 => 2,
        0x80..=0xe0 => 3,
        _ => 1,
    }
}

/// JUCE `MidiMessage::floatValueToMidiByte`: round (127 * v), clamped (the C++ casts the float
/// velocity, so this is done in f32 as there).
fn float_velocity_byte(velocity: f32) -> u8 {
    (velocity.clamp(0.0, 1.0) * 127.0).round().clamp(0.0, 127.0) as u8
}

/// One event the plugin sends out, as `outEvents.try_push` sees it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ClapOutputEvent {
    ParamValue { space_id: u16, type_: u16, param_id: u32, value: f64 },
    Note { space_id: u16, type_: u16, time: u32, channel: i16, key: i16, velocity: f64 },
    Midi { space_id: u16, type_: u16, time: u32, data: [u8; 3] },
    Other { space_id: u16, type_: u16 },
}

/// What `try_push` does with one event: a parameter's new plain value (when its id is one of
/// ours) and/or a MIDI message for the block's output buffer at its sample.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OutputTranslation {
    pub param_update: Option<(u32, f64)>,
    pub midi: Option<(Vec<u8>, i32)>,
}

/// `outEvents.try_push`: core-space parameter values update our parameter; with a note output
/// port (`has_note_output`: outMidi is set for the block), its note on/off and raw MIDI events
/// come back as MIDI at their sample. A note-on at velocity 0 is a note-off; a channel outside
/// 0..16 reads as channel 1 (JUCE's), a key outside 0..128 sends nothing, and a raw MIDI event
/// is kept only when its first byte is a channel voice status (0x80..0xf0).
pub fn translate_output_event(event: &ClapOutputEvent, has_note_output: bool, param_known: impl Fn(u32) -> bool) -> OutputTranslation {
    let mut out = OutputTranslation::default();
    let (space_id, type_) = match *event {
        ClapOutputEvent::ParamValue { space_id, type_, param_id, value } => {
            if space_id == CORE_EVENT_SPACE_ID && type_ == EVENT_PARAM_VALUE && param_known(param_id) {
                out.param_update = Some((param_id, value));
            }
            return out;
        }
        ClapOutputEvent::Note { space_id, type_, .. } => (space_id, type_),
        ClapOutputEvent::Midi { space_id, type_, .. } => (space_id, type_),
        ClapOutputEvent::Other { space_id, type_ } => (space_id, type_),
    };
    if !has_note_output || space_id != CORE_EVENT_SPACE_ID {
        return out;
    }
    match *event {
        ClapOutputEvent::Note { time, channel, key, velocity, .. } if type_ == EVENT_NOTE_ON || type_ == EVENT_NOTE_OFF => {
            if (0..128).contains(&key) {
                let ch = if (0..16).contains(&channel) { channel + 1 } else { 1 };
                let v = (velocity as f32).clamp(0.0, 1.0);
                let byte = float_velocity_byte(v);
                let bytes = if type_ == EVENT_NOTE_ON && v > 0.0 {
                    vec![0x90 | (ch as u8 - 1), key as u8, byte]
                } else {
                    vec![0x80 | (ch as u8 - 1), key as u8, byte]
                };
                out.midi = Some((bytes, time as i32));
            }
        }
        ClapOutputEvent::Midi { time, data, .. } if type_ == EVENT_MIDI => {
            if data[0] >= 0x80 && data[0] < 0xf0 {
                out.midi = Some((data[..midi_message_length(data[0])].to_vec(), time as i32));
            }
        }
        _ => {}
    }
    out
}

/// One sample-accurate automation change (`engine/TimedParameters.h`, round 190jg): a
/// `CLAP_EVENT_PARAM_VALUE` at `time` for the parameter at `param_id` / `cookie`, plain `value`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimedParamEvent {
    pub time: u32,
    pub param_id: u32,
    pub cookie: usize,
    pub value: f64,
}

/// The block's timed-parameter loop: each `(index, offset, value)` whose index is one of
/// `params` (byIndex order) becomes an event at the offset clamped into the block, its value
/// clamped to 0..1 and converted plain; the parameter's own value follows, as `setFromPlugin`.
pub fn timed_parameter_events(params: &mut [ClapParameter], timed: &[(i32, i32, f32)], frames: i32) -> Vec<TimedParamEvent> {
    let mut events = Vec::new();
    let last = (frames - 1).max(0);
    for &(index, offset, value) in timed {
        if index < 0 || index as usize >= params.len() {
            continue;
        }
        let parameter = &mut params[index as usize];
        let plain = parameter.to_plain(value.clamp(0.0, 1.0));
        parameter.set_from_plugin(plain);
        events.push(TimedParamEvent {
            time: offset.clamp(0, last) as u32,
            param_id: parameter.id,
            cookie: parameter.cookie,
            value: plain,
        });
    }
    events
}

/// What JUCE's play head reports for `fillTransport` (all optional, as the `Optional`s there).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PlayHeadPosition {
    pub bpm: Option<f64>,
    pub time_signature: Option<(i32, i32)>,
    pub ppq: Option<f64>,
    pub ppq_of_last_bar_start: Option<f64>,
    pub bar_count: Option<i32>,
    pub time_in_seconds: Option<f64>,
    pub is_playing: bool,
    pub is_recording: bool,
    pub is_looping: bool,
    pub loop_points: Option<(f64, f64)>,
}

/// A `clap_event_transport_t` filled by `fillTransport` (header: size 112, time 0, core space,
/// type transport, no flags).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TransportEvent {
    pub flags: u32,
    pub song_pos_beats: i64,
    pub song_pos_seconds: i64,
    pub tempo: f64,
    pub loop_start_beats: i64,
    pub loop_end_beats: i64,
    pub loop_start_seconds: i64,
    pub loop_end_seconds: i64,
    pub bar_start: i64,
    pub bar_number: i32,
    pub tsig_num: u16,
    pub tsig_denom: u16,
}

/// `fillTransport (n)`: tempo 120 and 4/4 until a position says otherwise; the signature clamped
/// to 1..64; beats / seconds scaled by 2^31 (`llround`); the bar start and number only inside the
/// beats timeline; loop seconds from the loop's beats at the (possibly overridden) tempo, when
/// it is positive.
pub fn fill_transport(position: Option<&PlayHeadPosition>) -> TransportEvent {
    let beats = |b: f64| (b * BEATTIME_FACTOR as f64).round() as i64;
    let secs = |t: f64| (t * SECTIME_FACTOR as f64).round() as i64;
    let mut t = TransportEvent { tempo: 120.0, tsig_num: 4, tsig_denom: 4, ..TransportEvent::default() };
    let Some(pos) = position else { return t };
    if let Some(bpm) = pos.bpm {
        t.flags |= TRANSPORT_HAS_TEMPO;
        t.tempo = bpm;
    }
    if let Some((numerator, denominator)) = pos.time_signature {
        t.flags |= TRANSPORT_HAS_TIME_SIGNATURE;
        t.tsig_num = numerator.clamp(1, 64) as u16;
        t.tsig_denom = denominator.clamp(1, 64) as u16;
    }
    if let Some(ppq) = pos.ppq {
        t.flags |= TRANSPORT_HAS_BEATS_TIMELINE;
        t.song_pos_beats = beats(ppq);
        if let Some(bar) = pos.ppq_of_last_bar_start {
            t.bar_start = beats(bar);
        }
        if let Some(count) = pos.bar_count {
            t.bar_number = count;
        }
    }
    if let Some(seconds) = pos.time_in_seconds {
        t.flags |= TRANSPORT_HAS_SECONDS_TIMELINE;
        t.song_pos_seconds = secs(seconds);
    }
    if pos.is_playing {
        t.flags |= TRANSPORT_IS_PLAYING;
    }
    if pos.is_recording {
        t.flags |= TRANSPORT_IS_RECORDING;
    }
    if pos.is_looping {
        t.flags |= TRANSPORT_IS_LOOP_ACTIVE;
        if let Some((start, end)) = pos.loop_points {
            t.loop_start_beats = beats(start);
            t.loop_end_beats = beats(end);
            if t.tempo > 0.0 {
                t.loop_start_seconds = secs(start * 60.0 / t.tempo);
                t.loop_end_seconds = secs(end * 60.0 / t.tempo);
            }
        }
    }
    t
}

// ---------------------------------------------------------------------------------------------------------------
// Audio port channel counts (`mainPortChannels` / `furtherPortChannels`)
// ---------------------------------------------------------------------------------------------------------------

/// `mainPortChannels (input, fallback)`: no audio-ports extension -> `fallback`; a port count of 0 ->
/// 0; otherwise port 0's channels capped at 16, or `fallback` when that `get` fails. `port_count` is
/// the extension's `count` (`None` without it); `first_channels` is the successful `get`'s
/// `channel_count`.
pub fn main_port_channels(port_count: Option<u32>, first_channels: Option<u32>, fallback: i32) -> i32 {
    let Some(count) = port_count else { return fallback };
    if count == 0 {
        return 0;
    }
    match first_channels {
        Some(channels) => (channels as i32).min(16),
        None => fallback,
    }
}

/// `furtherPortChannels (input)`: the channel counts of ports 1..16, each clamped to 0..16; a failed
/// `get` contributes 0, and without the extension the list is empty.
pub fn further_port_channels(port_count: Option<u32>, mut channels: impl FnMut(u32) -> Option<u32>) -> Vec<i32> {
    let Some(count) = port_count else { return Vec::new() };
    let mut result = Vec::new();
    for i in 1..count.min(16) {
        result.push(match channels(i) {
            Some(c) => (c as i32).clamp(0, 16),
            None => 0,
        });
    }
    result
}

// ---------------------------------------------------------------------------------------------------------------
// The format's own flags, added formats, and the instance-side extension state
// ---------------------------------------------------------------------------------------------------------------

/// `ClapPluginFormat::canScanForPlugins`.
pub fn can_scan_for_plugins() -> bool {
    true
}

/// `ClapPluginFormat::isTrivialToScan`: scanning a CLAP needs the module loaded, so never trivial.
pub fn is_trivial_to_scan() -> bool {
    false
}

/// `ClapPluginFormat::requiresUnblockedMessageThreadDuringCreation`.
pub fn requires_unblocked_message_thread_during_creation() -> bool {
    false
}

/// `addPluginFormats`: after JUCE's own default formats, LYNX adds its CLAP, VST2 and JSFX formats,
/// in that order.
pub fn lynx_added_formats() -> [&'static str; 3] {
    [FORMAT_NAME, crate::vst2_format::FORMAT_NAME, crate::jsfx::FORMAT_NAME]
}

/// `CLAP_NOTE_DIALECT_CLAP` (`clap/ext/note-ports.h`).
pub const NOTE_DIALECT_CLAP: u32 = 1 << 0;

/// `ClapInstance`'s note dialect from the input note port's `supported_dialects` (port 0):
/// MIDI dialect when the CLAP dialect is not among them. With no readable input note port the
/// instance keeps its default, CLAP notes (`midi_dialect == false`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NoteExpressionState {
    pub midi_dialect: bool,
    expression_range: f32,
}

impl NoteExpressionState {
    pub fn new(midi_dialect: bool) -> Self {
        Self { midi_dialect, expression_range: 0.0 }
    }

    /// The dialect off an input note port's supported dialects (`None`: no such port was read).
    pub fn from_input_port(supported_dialects: Option<u32>) -> Self {
        match supported_dialects {
            Some(dialects) => Self::new(dialects & NOTE_DIALECT_CLAP == 0),
            None => Self::new(false),
        }
    }

    /// `setNoteExpressions (bendRange)`: in the MIDI dialect the range is forced to 0 and the call
    /// reports the plugin takes MIDI notes; in the CLAP dialect the range is `max (0, bendRange)`
    /// (0 = as before, raw MIDI events).
    pub fn set_note_expressions(&mut self, bend_range: f32) -> bool {
        self.expression_range = if self.midi_dialect { 0.0 } else { bend_range.max(0.0) };
        !self.midi_dialect
    }

    /// The stored bend range in semitones (0: no note expressions).
    pub fn expression_range(&self) -> f32 {
        self.expression_range
    }
}

/// `setClapNoteExpressions`: false for a plugin that is not one of LYNX's CLAP instances (no state),
/// else the instance's own answer.
pub fn set_clap_note_expressions(state: Option<&mut NoteExpressionState>, bend_range: f32) -> bool {
    match state {
        Some(state) => state.set_note_expressions(bend_range),
        None => false,
    }
}

/// `clapDeclaresTail`: false for another plugin; for ours, whether its `clap.tail` extension is
/// present (`declaresTail`).
pub fn clap_declares_tail(has_tail_extension: Option<bool>) -> bool {
    has_tail_extension.unwrap_or(false)
}

/// The thread-pool diagnostics `clapThreadPoolUse` reports: how many `exec` calls the plugin made
/// and how many tasks they carried.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ThreadPoolCounters {
    pub requests: i32,
    pub tasks: i32,
}

impl ThreadPoolCounters {
    /// The host's `clap.thread-pool.exec`: counts (and runs) only when the plugin is ours, has the
    /// extension, and calls from its audio thread (`eligible`); otherwise false and nothing counted.
    pub fn exec(&mut self, eligible: bool, tasks: u32) -> bool {
        if !eligible {
            return false;
        }
        self.requests += 1;
        self.tasks += tasks as i32;
        true
    }
}

/// `clapThreadPoolUse`: `(0, 0)` for another plugin.
pub fn clap_thread_pool_use(counters: Option<&ThreadPoolCounters>) -> (i32, i32) {
    match counters {
        Some(c) => (c.requests, c.tasks),
        None => (0, 0),
    }
}

/// The pool `runClapTasks` keeps: `jlimit (1, 7, (int) hardware_concurrency - 1)` workers.
pub fn thread_pool_workers(hardware_concurrency: u32) -> i32 {
    (hardware_concurrency as i32 - 1).clamp(1, 7)
}

/// `runClapTasks`'s split: a multi-task call runs on the pool only while no other call holds it
/// (`busy.exchange`); everything else runs here, one task after another.
pub fn tasks_run_on_pool(tasks: u32, pool_busy: bool) -> bool {
    tasks > 1 && !pool_busy
}

// ---------------------------------------------------------------------------------------------------------------
// clap.state-context
// ---------------------------------------------------------------------------------------------------------------

/// What a state saved or loaded on this thread is for (`clap.state-context`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ClapStateContext {
    Preset = 1,
    Duplicate = 2,
    #[default]
    Project = 3,
}

impl ClapStateContext {
    /// The CLAP context type (`CLAP_STATE_CONTEXT_FOR_...`).
    pub fn clap_value(self) -> u32 {
        self as u32
    }
}

thread_local! {
    static STATE_CONTEXT: Cell<ClapStateContext> = const { Cell::new(ClapStateContext::Project) };
}

/// `clapStateContext` now.
pub fn state_context() -> ClapStateContext {
    STATE_CONTEXT.with(Cell::get)
}

/// `ScopedClapStateContext`: sets the context for this thread while it lives.
pub struct ScopedStateContext {
    previous: ClapStateContext,
}

impl ScopedStateContext {
    pub fn new(context: ClapStateContext) -> Self {
        let previous = STATE_CONTEXT.with(|c| c.replace(context));
        Self { previous }
    }
}

impl Drop for ScopedStateContext {
    fn drop(&mut self) {
        STATE_CONTEXT.with(|c| c.set(self.previous));
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Remote controls and voice info
// ---------------------------------------------------------------------------------------------------------------

/// `clap.remote-controls`: one page of 8 knobs, each the index of a parameter (-1: none).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClapRemotePage {
    pub section: String,
    pub name: String,
    pub params: [i32; 8],
    pub for_preset: bool,
}

/// `clap.voice-info`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClapVoiceInfo {
    pub valid: bool,
    pub count: i32,
    pub capacity: i32,
    pub overlapping_notes: bool,
}

/// `CLAP_INVALID_ID`: a remote page's empty knob.
pub const INVALID_ID: u32 = u32::MAX;
/// `CLAP_REMOTE_CONTROLS_COUNT`: knobs on one page.
pub const REMOTE_CONTROLS_PER_PAGE: usize = 8;
/// `readRemoteControls` reads at most this many pages (`jmin (64u, count)`).
pub const MAX_REMOTE_PAGES: usize = 64;
/// `CLAP_VOICE_INFO_SUPPORTS_OVERLAPPING_NOTES`.
pub const VOICE_INFO_SUPPORTS_OVERLAPPING_NOTES: u32 = 1 << 0;

/// One page as the `clap.remote-controls` extension reports it (the `get` call's output).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RawRemotePage {
    pub section: String,
    pub name: String,
    pub param_ids: [u32; REMOTE_CONTROLS_PER_PAGE],
    pub for_preset: bool,
}

/// `readRemoteControls`: at most [`MAX_REMOTE_PAGES`] pages, a page whose `get` failed (`None`) skipped;
/// each knob is the index of its parameter id in `param_ids_by_index` (`-1` for `CLAP_INVALID_ID` or an
/// id the plugin does not have). A duplicated parameter id indexes its last occurrence (the C++ builds a
/// `std::map` in parameter order). No extension: `raw_pages` is empty, so the result is empty.
pub fn remote_pages(param_ids_by_index: &[u32], raw_pages: &[Option<RawRemotePage>]) -> Vec<ClapRemotePage> {
    let mut index_of: std::collections::BTreeMap<u32, i32> = std::collections::BTreeMap::new();
    for (i, id) in param_ids_by_index.iter().enumerate() {
        index_of.insert(*id, i as i32);
    }
    let mut out = Vec::new();
    for raw in raw_pages.iter().take(MAX_REMOTE_PAGES) {
        let Some(raw) = raw else { continue };
        let mut params = [-1; REMOTE_CONTROLS_PER_PAGE];
        for (slot, id) in params.iter_mut().zip(raw.param_ids.iter()) {
            if *id != INVALID_ID {
                if let Some(index) = index_of.get(id) {
                    *slot = *index;
                }
            }
        }
        out.push(ClapRemotePage {
            section: raw.section.clone(),
            name: raw.name.clone(),
            params,
            for_preset: raw.for_preset,
        });
    }
    out
}

/// What `clap.voice-info` reports when its `get` succeeds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RawVoiceInfo {
    pub voice_count: u32,
    pub voice_capacity: u32,
    pub flags: u32,
}

/// `readVoiceInfo`: valid only with the extension present, on the message thread, and a successful `get`;
/// anything else is the default (invalid) info `clapVoiceInfo` returns for another plugin too.
pub fn voice_info(has_extension: bool, is_message_thread: bool, raw: Option<RawVoiceInfo>) -> ClapVoiceInfo {
    if !has_extension || !is_message_thread {
        return ClapVoiceInfo::default();
    }
    match raw {
        Some(raw) => ClapVoiceInfo {
            valid: true,
            count: raw.voice_count as i32,
            capacity: raw.voice_capacity as i32,
            overlapping_notes: raw.flags & VOICE_INFO_SUPPORTS_OVERLAPPING_NOTES != 0,
        },
        None => ClapVoiceInfo::default(),
    }
}

/// The extension ids `extensionsOffered` probes, in the C++ order (the CLAP 1.2 header values).
pub const EXTENSIONS_PROBED: &[&str] = &[
    "clap.params",
    "clap.state",
    "clap.state-context/2",
    "clap.gui",
    "clap.latency",
    "clap.tail",
    "clap.render",
    "clap.audio-ports",
    "clap.audio-ports-config",
    "clap.note-ports",
    "clap.note-name",
    "clap.voice-info",
    "clap.thread-pool",
    "clap.timer-support",
    "clap.posix-fd-support",
    "clap.remote-controls/2",
    "clap.remote-controls.draft/2",
    "clap.preset-load/2",
    "clap.preset-load.draft/2",
    "clap.param-indication/4",
    "clap.context-menu/1",
    "clap.track-info/1",
    "clap.ambisonic/3",
    "clap.surround/4",
    "clap.configurable-audio-ports/1",
    "clap.audio-ports-activation/2",
];

/// `extensionsOffered`: the probed ids the plugin offers, in probe order.
pub fn extensions_offered(mut offered: impl FnMut(&str) -> bool) -> Vec<String> {
    EXTENSIONS_PROBED.iter().filter(|id| offered(id)).map(|id| id.to_string()).collect()
}

/// What `describeClapPlugin` reads off a hosted plugin (the JUCE / preset-crawl parts are the caller's).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ClapExtDescription {
    /// False: not one of LYNX's CLAP plugins.
    pub is_clap: bool,
    pub name: String,
    /// The descriptor id; `None` is a plugin with no descriptor (`"?"` in the text).
    pub plugin_id: Option<String>,
    pub extensions: Vec<String>,
    pub num_parameters: usize,
    pub latency_samples: i32,
    pub tail_seconds: f64,
    pub voices: ClapVoiceInfo,
    pub pages: Vec<ClapRemotePage>,
    /// How long the preset crawl took when the description ran.
    pub preset_crawl_ms: f64,
    pub preset_names: Vec<String>,
}

fn bracketed_names<'a>(items: impl Iterator<Item = &'a str>, shown: usize) -> String {
    let mut out = String::new();
    for (i, name) in items.take(shown).enumerate() {
        out.push_str(if i == 0 { " [" } else { ", " });
        out.push_str(name);
    }
    out
}

/// `describeClapPlugin` (round 190jg, `--clapext`): "not a CLAP plugin" for another plugin, else the
/// plugin / extensions / parameters / latency / tail / voice-info / remote-pages / preset lines, remote
/// pages showing the first four (`section/name`) and presets the first five. shortcut: `tail_seconds` is
/// formatted with Rust's shortest-round-trip spelling; JUCE's `%g`-style spelling differs only outside
/// ordinary tail lengths.
pub fn describe_clap_plugin(d: &ClapExtDescription) -> String {
    if !d.is_clap {
        return "not a CLAP plugin\n".to_string();
    }
    let mut out = format!(
        "plugin={} id={}\n",
        d.name,
        d.plugin_id.as_deref().unwrap_or("?")
    );
    out.push_str(&format!("extensions={}\n", d.extensions.join(" ")));
    out.push_str(&format!("parameters={}\n", d.num_parameters));
    out.push_str(&format!("latency={} tail_seconds={}\n", d.latency_samples, d.tail_seconds));
    let voices = &d.voices;
    if voices.valid {
        out.push_str(&format!(
            "voice_info={}/{}{}\n",
            voices.count,
            voices.capacity,
            if voices.overlapping_notes { " overlapping" } else { "" }
        ));
    } else {
        out.push_str("voice_info=none\n");
    }
    out.push_str(&format!("remote_pages={}", d.pages.len()));
    let page_names: Vec<String> = d.pages.iter().map(|p| format!("{}/{}", p.section, p.name)).collect();
    out.push_str(&bracketed_names(page_names.iter().map(String::as_str), 4));
    if !d.pages.is_empty() {
        out.push(']');
    }
    out.push('\n');
    out.push_str(&format!("preset_crawl_ms={:.0} (background thread)\n", d.preset_crawl_ms));
    out.push_str(&format!("presets={}", d.preset_names.len()));
    out.push_str(&bracketed_names(d.preset_names.iter().map(String::as_str), 5));
    if !d.preset_names.is_empty() {
        out.push(']');
    }
    out.push('\n');
    out
}

// ---------------------------------------------------------------------------------------------------------------
// The teardown queue
// ---------------------------------------------------------------------------------------------------------------

/// One CLAP instance waiting to be torn down: deactivate and destroy on the message thread.
pub trait Teardown {
    /// Stops processing, deactivates and destroys the plugin (the message thread).
    fn tear_down(&mut self);
    /// Waits up to `ms` for the teardown to finish; false on timeout.
    fn wait(&self, ms: i32) -> bool;
}

/// The teardowns that wait for the message thread (`ClapLife::Pending`). `deferred` counts the ones the deleting
/// thread went on without (diagnostics, tests).
#[derive(Default)]
pub struct PendingTeardowns {
    list: Vec<Box<dyn Teardown>>,
    wait_ms: i32,
    deferred: i32,
}

impl PendingTeardowns {
    pub fn new() -> Self {
        Self { wait_ms: 10_000, ..Self::default() }
    }

    /// How long the deleting thread waits for the message thread.
    pub fn set_wait_ms(&mut self, ms: i32) {
        self.wait_ms = ms.max(0);
    }

    pub fn wait_ms(&self) -> i32 {
        self.wait_ms
    }

    /// How many wait for the message thread now.
    pub fn pending(&self) -> usize {
        self.list.len()
    }

    /// How many the deleting thread ever went on without.
    pub fn deferred(&self) -> i32 {
        self.deferred
    }

    fn queue(&mut self, teardown: Box<dyn Teardown>) {
        self.list.push(teardown);
    }

    /// Runs every queued teardown; on the message thread only (anywhere else it does nothing). Returns how many
    /// ran.
    pub fn drain(&mut self, is_message_thread: bool) -> usize {
        if !is_message_thread {
            return 0;
        }
        let mut total = 0;
        loop {
            let now = std::mem::take(&mut self.list);
            if now.is_empty() {
                return total;
            }
            for mut teardown in now {
                teardown.tear_down();
                total += 1;
            }
        }
    }

    /// The end of an instance, on whatever thread deletes it. `can_post` says whether a message could be
    /// posted to run [`drain`] (false once the message loop has ended).
    pub fn finish(&mut self, mut teardown: Box<dyn Teardown>, is_message_thread: bool, can_post: bool) {
        if is_message_thread {
            teardown.tear_down();
            return;
        }
        self.queue(teardown);
        // Not posted: the message loop has ended and `drain` runs at close. The deleting thread waits a moment.
        let posted = can_post;
        if !posted || !self.list.last().is_some_and(|t| t.wait(self.wait_ms)) {
            self.deferred += 1;
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Preset discovery
// ---------------------------------------------------------------------------------------------------------------

pub const MAX_PRESETS: usize = 8192;
pub const MAX_FILES: usize = 20000;

/// Whether a file of this extension is one the discovery provider declared ("" = any).
pub fn preset_file_wanted(extensions: &[String], file_extension: &str) -> bool {
    if extensions.is_empty() {
        return true;
    }
    let ext = file_extension.trim_start_matches('.');
    extensions.iter().any(|e| {
        let e = e.trim_start_matches('.');
        e.is_empty() || e.eq_ignore_ascii_case(ext)
    })
}

/// `CLAP_PRESET_DISCOVERY_LOCATION_FILE`.
pub const PRESET_LOCATION_FILE: u32 = 0;
/// `CLAP_PRESET_DISCOVERY_LOCATION_PLUGIN`: bundled in the plugin, location is null.
pub const PRESET_LOCATION_PLUGIN: u32 = 1;

/// `ClapInstance::Preset`: one program the preset crawl found for this plugin.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClapProgram {
    pub name: String,
    pub location: String,
    pub load_key: String,
    pub kind: u32,
}

/// `FoundPreset`: a preset with the plugin ids it is for (empty: the provider named none).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FoundPreset {
    pub preset: ClapProgram,
    pub plugin_ids: Vec<String>,
}

/// The file name without its extension (JUCE `File::getFileNameWithoutExtension`): the last dot
/// that is not the name's first character starts the extension.
fn file_name_without_extension(path: &str) -> String {
    let name = file_name(path);
    match name.rfind('.') {
        Some(dot) if dot > 0 => name[..dot].to_string(),
        _ => name.to_string(),
    }
}

/// The metadata receiver's crawl state (`discoverPresets`' `Crawl`): the location being read
/// (`kind` / `path`) and what it found so far.
#[derive(Clone, Debug)]
pub struct PresetCrawl {
    pub found: Vec<FoundPreset>,
    pub kind: u32,
    pub path: String,
}

impl Default for PresetCrawl {
    fn default() -> Self {
        Self { found: Vec::new(), kind: PRESET_LOCATION_FILE, path: String::new() }
    }
}

impl PresetCrawl {
    pub fn new() -> Self {
        Self::default()
    }

    /// The location now being read: a plugin-bundled one has no path, a file one the file's.
    pub fn begin_location(&mut self, kind: u32, path: &str) {
        self.kind = kind;
        self.path = path.to_string();
    }

    /// `begin_preset (name, key)`: false once [`MAX_PRESETS`] are found (the provider stops); an
    /// empty or missing name falls back to the file's name without its extension.
    pub fn begin_preset(&mut self, name: Option<&str>, load_key: Option<&str>) -> bool {
        if self.found.len() >= MAX_PRESETS {
            return false;
        }
        let mut preset = ClapProgram {
            name: name.unwrap_or_default().to_string(),
            load_key: load_key.unwrap_or_default().to_string(),
            location: self.path.clone(),
            kind: self.kind,
        };
        if preset.name.is_empty() {
            preset.name = file_name_without_extension(&self.path);
        }
        self.found.push(FoundPreset { preset, plugin_ids: Vec::new() });
        true
    }

    /// `add_plugin_id (id)`: recorded on the last begun preset when the id is named and its ABI
    /// is null or "clap".
    pub fn add_plugin_id(&mut self, abi: Option<&str>, id: Option<&str>) {
        if let (Some(id), Some(last)) = (id, self.found.last_mut()) {
            if abi.is_none() || abi == Some("clap") {
                last.plugin_ids.push(id.to_string());
            }
        }
    }
}

/// `ClapInstance::presets ()`'s own list: the found presets meant for this plugin (none named,
/// or its own id among them), in discovery order.
pub fn own_presets(found: &[FoundPreset], own_id: &str) -> Vec<ClapProgram> {
    found.iter().filter(|p| p.plugin_ids.is_empty() || p.plugin_ids.iter().any(|id| id == own_id)).map(|p| p.preset.clone()).collect()
}

/// `getTailLengthSeconds` (round 190jg): `clap.tail`'s samples over the rate; `u32::MAX` samples
/// is an infinite tail; without the extension, or at a non-positive rate, 0.
pub fn tail_length_seconds(has_tail_extension: bool, samples: u32, rate: f64) -> f64 {
    if !has_tail_extension {
        return 0.0;
    }
    if samples == u32::MAX {
        return f64::INFINITY;
    }
    if rate > 0.0 {
        samples as f64 / rate
    } else {
        0.0
    }
}

/// `getNumPrograms`: one (none) until presets are found, and without the preset-load extension;
/// otherwise the found count.
pub fn num_programs(presets: &[ClapProgram]) -> i32 {
    if presets.is_empty() { 1 } else { presets.len() as i32 }
}

/// `getCurrentProgram`: the stored preset index, floored at 0.
pub fn current_program(current_preset: i32) -> i32 {
    current_preset.max(0)
}

/// `getProgramName`: the found preset's name, nothing outside the list.
pub fn program_name(presets: &[ClapProgram], index: i32) -> String {
    if index >= 0 && (index as usize) < presets.len() {
        presets[index as usize].name.clone()
    } else {
        String::new()
    }
}

/// `setCurrentProgram`'s guard: a preset-load extension, an in-range index, and the message
/// thread; otherwise nothing is loaded.
pub fn can_set_program(has_preset_load: bool, index: i32, presets: &[ClapProgram], is_message_thread: bool) -> bool {
    has_preset_load && index >= 0 && (index as usize) < presets.len() && is_message_thread
}

/// `setCurrentProgram`'s `from_location` arguments: the location is null for a plugin-bundled
/// preset, and an empty load key is null.
pub fn preset_load_location(program: &ClapProgram) -> Option<&str> {
    if program.kind == PRESET_LOCATION_PLUGIN {
        None
    } else {
        Some(&program.location)
    }
}

/// The load key argument (`None` when empty, as the C++ passes null).
pub fn preset_load_key(program: &ClapProgram) -> Option<&str> {
    if program.load_key.is_empty() {
        None
    } else {
        Some(&program.load_key)
    }
}

/// One bus of `buses_for` / the sidechain bus: name, direction, channels and default-active.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClapBus {
    pub name: String,
    pub is_input: bool,
    pub channels: i32,
    pub active_by_default: bool,
}

/// `ClapInstance::busesFor (d)`: an "Input" stereo bus unless the plugin is an instrument, and
/// always an "Output" stereo bus; both on by default.
pub fn buses_for(is_instrument: bool) -> Vec<ClapBus> {
    let mut buses = Vec::new();
    if !is_instrument {
        buses.push(ClapBus { name: "Input".into(), is_input: true, channels: 2, active_by_default: true });
    }
    buses.push(ClapBus { name: "Output".into(), is_input: false, channels: 2, active_by_default: true });
    buses
}

/// The sidechain bus's channel count: its port's, clamped to 1..2, or 2 with no extra ports.
fn sidechain_channels(extra_input_ports: &[i32]) -> i32 {
    extra_input_ports.first().map_or(2, |c| (*c).clamp(1, 2))
}

/// `canAddBus (isInput)`: only the sidechain input bus may be added (while adding it).
pub fn can_add_bus(is_input: bool, adding_side_bus: bool) -> bool {
    is_input && adding_side_bus
}

/// `canApplyBusCountChange (isInput, isAdding, out)`: adding the sidechain bus gives a
/// "Sidechain" bus of its port's channels (mono at 1, else stereo), inactive by default.
pub fn sidechain_bus(is_input: bool, is_adding: bool, adding_side_bus: bool, extra_input_ports: &[i32]) -> Option<ClapBus> {
    if !is_adding || !can_add_bus(is_input, adding_side_bus) {
        return None;
    }
    Some(ClapBus {
        name: "Sidechain".into(),
        is_input: true,
        channels: sidechain_channels(extra_input_ports),
        active_by_default: false,
    })
}

/// `isBusesLayoutSupported`: the main buses as they are; the sidechain bus off (disabled)
/// or with exactly its port's channel count. `input_channels` is each input bus's channel
/// count, `None` for a disabled bus.
pub fn is_buses_layout_supported(input_channels: &[Option<i32>], extra_input_ports: &[i32]) -> bool {
    if input_channels.len() > 1 {
        if let Some(channels) = input_channels[1] {
            if channels != sidechain_channels(extra_input_ports) {
                return false;
            }
        }
    }
    true
}

// ---------------------------------------------------------------------------------------------------------------
// The format (`ClapPluginFormat`): which files are CLAP, and where a scan looks
// ---------------------------------------------------------------------------------------------------------------

fn file_name(path: &str) -> &str {
    let trimmed = path.trim_end_matches(['/', '\\']);
    trimmed.rsplit(['/', '\\']).next().unwrap_or(trimmed)
}

/// `fileMightContainThisPluginType`: a `.clap` extension (JUCE's `hasFileExtension`, case-insensitive)
/// on something that exists (a file or a bundle directory: the C++ uses `exists()`, not `existsAsFile()`).
pub fn file_might_contain_clap(path: &str, exists: bool) -> bool {
    exists && file_name(path).to_ascii_lowercase().ends_with(".clap")
}

/// `getNameOfPluginFromIdentifier`: the file name without its extension (JUCE: from the last `.`
/// that is not the name's first character).
/// `clapPluginId`: the descriptor id whose hash is the description's unique id, for a CLAP description.
/// Descriptors are in the module's factory order; the first match wins.
pub fn plugin_id_for_unique_id(format_name: &str, unique_id: i32, descriptor_ids: &[String]) -> Option<String> {
    if format_name != FORMAT_NAME {
        return None;
    }
    descriptor_ids.iter().find(|id| id_hash(id) == unique_id).cloned()
}

pub fn name_of_plugin_from_identifier(path: &str) -> String {
    let name = file_name(path);
    match name.rfind('.') {
        Some(dot) if dot > 0 => name[..dot].to_string(),
        _ => name.to_string(),
    }
}

/// `pluginNeedsRescanning`: the file's modification time differs from the description's.
pub fn plugin_needs_rescanning(file_stamp_ms: i64, described_stamp_ms: i64) -> bool {
    file_stamp_ms != described_stamp_ms
}

/// `findAllTypesForFile`: nothing for a file that might not be CLAP; else one description per
/// descriptor the factory returns (`None` in `descriptors` is a null descriptor, skipped).
pub fn find_all_types(path: &str, exists: bool, descriptors: &[Option<ClapDescriptor>]) -> Vec<DescribedPlugin> {
    if !file_might_contain_clap(path, exists) {
        return Vec::new();
    }
    let count = descriptors.len();
    descriptors.iter().filter_map(|d| d.as_ref().map(|d| describe(d, path, count))).collect()
}

/// `searchPathsForPlugins`: the `*.clap` files and directories under the search folders
/// (`entries` is what the directory walk found), each listed once.
pub fn search_paths_for_clap(entries: &[String]) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for entry in entries {
        if file_name(entry).to_ascii_lowercase().ends_with(".clap") && !found.contains(entry) {
            found.push(entry.clone());
        }
    }
    found
}

/// `getDefaultLocationsToSearch`: the CLAP folders among the standard plugin folders — a folder
/// whose name is "CLAP" ignoring case, ".clap" or "clap".
pub fn default_locations_clap(standard_folders: &[String]) -> Vec<String> {
    standard_folders
        .iter()
        .filter(|folder| {
            let name = file_name(folder);
            name.eq_ignore_ascii_case("CLAP") || name == ".clap" || name == "clap"
        })
        .cloned()
        .collect()
}

// ---------------------------------------------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Arc;

    #[test]
    fn a_descriptor_becomes_juce_style_identity() {
        let d = ClapDescriptor {
            id: "com.acme.synth".into(),
            name: "Super Synth".into(),
            description: Some("A synth".into()),
            vendor: Some("Acme".into()),
            version: Some("1.2".into()),
            features: vec!["instrument".into(), "synth".into()],
        };
        let p = describe(&d, "/plugins/synth.clap", 2);
        assert_eq!(p.name, "Super Synth");
        assert_eq!(p.descriptive_name, "A synth");
        assert_eq!(p.plugin_format_name, "CLAP");
        assert_eq!(p.manufacturer_name, "Acme");
        assert_eq!(p.unique_id, p.deprecated_uid);
        assert_eq!(p.unique_id, id_hash("com.acme.synth"));
        assert!(p.is_instrument);
        assert_eq!(p.num_input_channels, 0);
        assert_eq!(p.num_output_channels, 2);
        assert!(p.has_shared_container);
        assert_eq!(p.category, "instrument|synth");

        let empty = describe(&ClapDescriptor { id: "x".into(), name: "X".into(), ..ClapDescriptor::default() }, "/x", 1);
        assert_eq!(empty.descriptive_name, "X");
        assert_eq!(empty.manufacturer_name, "");
        assert!(!empty.is_instrument);
        assert_eq!(empty.num_input_channels, 2);
        assert!(!empty.has_shared_container);

        assert!(has_feature(["a", "b"], "b"));
        assert!(!has_feature(["a", "b"], "c"));
    }

    #[test]
    fn the_string_hash_is_juce_hash_code() {
        assert_eq!(juce_string_hash_code(""), 0);
        assert_eq!(juce_string_hash_code("a"), 97);
        assert_eq!(juce_string_hash_code("ab"), 97 * 31 + 98);
        // Over UTF-16 units, not code points.
        assert_eq!(juce_string_hash_code("é"), 0xe9);
        assert_eq!(juce_string_hash_code("😀"), juce_string_hash_code("😀"));
        assert_ne!(juce_string_hash_code("😀"), juce_string_hash_code("\u{fffd}"));
    }

    #[test]
    fn the_state_context_is_scoped_per_thread() {
        assert_eq!(state_context(), ClapStateContext::Project);
        assert_eq!(ClapStateContext::Preset.clap_value(), 1);
        {
            let _scope = ScopedStateContext::new(ClapStateContext::Preset);
            assert_eq!(state_context(), ClapStateContext::Preset);
            {
                let _inner = ScopedStateContext::new(ClapStateContext::Duplicate);
                assert_eq!(state_context(), ClapStateContext::Duplicate);
            }
            assert_eq!(state_context(), ClapStateContext::Preset);
        }
        assert_eq!(state_context(), ClapStateContext::Project);

        let seen = std::thread::spawn(|| state_context()).join().unwrap();
        assert_eq!(seen, ClapStateContext::Project);
    }

    #[test]
    fn remote_pages_and_voice_info_are_plain_data() {
        let page = ClapRemotePage {
            section: "Filter".into(),
            name: "Cutoff".into(),
            params: [1, -1, -1, -1, -1, -1, -1, -1],
            for_preset: true,
        };
        assert_eq!(page.params[0], 1);
        assert_eq!(page.params[1], -1);
        let info = ClapVoiceInfo { valid: true, count: 2, capacity: 16, overlapping_notes: false };
        assert!(info.valid && info.count == 2 && info.capacity == 16);
    }

    struct FakeTeardown {
        torn: Arc<AtomicBool>,
        runs: Arc<AtomicUsize>,
        wait_result: bool,
        waited: Arc<AtomicUsize>,
    }
    impl Teardown for FakeTeardown {
        fn tear_down(&mut self) {
            self.torn.store(true, Ordering::SeqCst);
            self.runs.fetch_add(1, Ordering::SeqCst);
        }
        fn wait(&self, _ms: i32) -> bool {
            self.waited.fetch_add(1, Ordering::SeqCst);
            self.wait_result
        }
    }

    fn fake(wait_result: bool) -> (Box<dyn Teardown>, Arc<AtomicBool>, Arc<AtomicUsize>, Arc<AtomicUsize>) {
        let torn = Arc::new(AtomicBool::new(false));
        let runs = Arc::new(AtomicUsize::new(0));
        let waited = Arc::new(AtomicUsize::new(0));
        (
            Box::new(FakeTeardown {
                torn: torn.clone(),
                runs: runs.clone(),
                wait_result,
                waited: waited.clone(),
            }),
            torn,
            runs,
            waited,
        )
    }

    #[test]
    fn a_teardown_on_the_message_thread_runs_at_once() {
        let mut pending = PendingTeardowns::new();
        let (teardown, torn, runs, waited) = fake(true);
        pending.finish(teardown, true, true);
        assert!(torn.load(Ordering::SeqCst));
        assert_eq!(runs.load(Ordering::SeqCst), 1);
        assert_eq!(waited.load(Ordering::SeqCst), 0); // no wait needed
        assert_eq!(pending.pending(), 0);
        assert_eq!(pending.deferred(), 0);
    }

    #[test]
    fn a_teardown_off_the_message_thread_waits_in_the_queue() {
        let mut pending = PendingTeardowns::new();
        let (teardown, torn, _, waited) = fake(true);
        pending.finish(teardown, false, true);
        assert!(!torn.load(Ordering::SeqCst));
        assert_eq!(waited.load(Ordering::SeqCst), 1);
        assert_eq!(pending.pending(), 1);
        assert_eq!(pending.deferred(), 0);
        // Drain anywhere but the message thread does nothing.
        assert_eq!(pending.drain(false), 0);
        assert_eq!(pending.pending(), 1);
        assert_eq!(pending.drain(true), 1);
        assert!(torn.load(Ordering::SeqCst));
        assert_eq!(pending.pending(), 0);
    }

    #[test]
    fn a_teardown_nobody_ran_is_counted_as_deferred() {
        let mut pending = PendingTeardowns::new();
        pending.set_wait_ms(0);
        // A wait that times out.
        let (teardown, _, _, _) = fake(false);
        pending.finish(teardown, false, true);
        assert_eq!(pending.deferred(), 1);
        // No message could be posted: no wait at all.
        let (teardown, _, _, waited) = fake(true);
        pending.finish(teardown, false, false);
        assert_eq!(waited.load(Ordering::SeqCst), 0);
        assert_eq!(pending.deferred(), 2);
    }

    fn raw_page(section: &str, name: &str, param_ids: [u32; 8]) -> RawRemotePage {
        RawRemotePage { section: section.into(), name: name.into(), param_ids, for_preset: false }
    }

    #[test]
    fn remote_pages_map_ids_to_parameter_indexes() {
        // HostingTests.cpp (LYNX Test Ext): page "Main" knobs are indexes 1, 0, then empty.
        let by_index = [20, 10, 30]; // parameter ids in getParameters() order
        let pages = remote_pages(
            &by_index,
            &[
                Some(raw_page(
                    "Test",
                    "Main",
                    [10, 20, INVALID_ID, 999, INVALID_ID, INVALID_ID, INVALID_ID, INVALID_ID],
                )),
                None, // a get() that failed: skipped
            ],
        );
        assert_eq!(pages.len(), 1);
        assert_eq!(pages[0].section, "Test");
        assert_eq!(pages[0].name, "Main");
        assert_eq!(pages[0].params, [1, 0, -1, -1, -1, -1, -1, -1]);
        assert!(!pages[0].for_preset);

        // A duplicated parameter id indexes its last occurrence (the C++ std::map build order).
        let dup = remote_pages(&[7, 7], &[Some(raw_page("", "", [7, INVALID_ID, 0, 0, 0, 0, 0, 0]))]);
        assert_eq!(dup[0].params[0], 1);
        // INVALID_ID is -1 even when a parameter carries that id.
        let invalid = remote_pages(&[INVALID_ID], &[Some(raw_page("", "", [INVALID_ID, 0, 0, 0, 0, 0, 0, 0]))]);
        assert_eq!(invalid[0].params[0], -1);
        // No extension: no pages. Past 64 pages: capped (None entries still use a slot).
        assert!(remote_pages(&by_index, &[]).is_empty());
        let many: Vec<Option<RawRemotePage>> = (0..70).map(|_| Some(raw_page("s", "n", [INVALID_ID; 8]))).collect();
        assert_eq!(remote_pages(&by_index, &many).len(), MAX_REMOTE_PAGES);
    }

    #[test]
    fn voice_info_needs_ext_message_thread_and_a_successful_get() {
        // HostingTests.cpp: the test plugin reports 3 of 16, overlapping notes.
        let raw = RawVoiceInfo { voice_count: 3, voice_capacity: 16, flags: VOICE_INFO_SUPPORTS_OVERLAPPING_NOTES };
        assert_eq!(
            voice_info(true, true, Some(raw)),
            ClapVoiceInfo { valid: true, count: 3, capacity: 16, overlapping_notes: true }
        );
        let flat = RawVoiceInfo { voice_count: 1, voice_capacity: 4, flags: 0 };
        assert!(!voice_info(true, true, Some(flat)).overlapping_notes);
        assert_eq!(voice_info(false, true, Some(raw)), ClapVoiceInfo::default());
        assert_eq!(voice_info(true, false, Some(raw)), ClapVoiceInfo::default());
        assert_eq!(voice_info(true, true, None), ClapVoiceInfo::default());
    }

    #[test]
    fn extensions_offered_keeps_probe_order() {
        assert_eq!(EXTENSIONS_PROBED.len(), 26);
        let offered = extensions_offered(|id| id == "clap.tail" || id == "clap.params" || id == "clap.remote-controls/2");
        assert_eq!(offered, vec!["clap.params", "clap.tail", "clap.remote-controls/2"]);
        assert!(extensions_offered(|_| false).is_empty());
    }

    #[test]
    fn describing_a_clap_plugin_matches_the_clapext_text() {
        // HostingTests.cpp (--clapext): the description contains every extension the test plugin
        // offers, the voice line, the one remote page and its three presets.
        let d = ClapExtDescription {
            is_clap: true,
            name: "LYNX Test Ext".into(),
            plugin_id: Some("com.lynx.test-ext".into()),
            extensions: extensions_offered(|id| {
                ["clap.thread-pool", "clap.tail", "clap.render", "clap.voice-info", "clap.state-context/2", "clap.remote-controls/2", "clap.preset-load/2"]
                    .contains(&id)
            }),
            num_parameters: 2,
            latency_samples: 0,
            tail_seconds: 0.1,
            voices: ClapVoiceInfo { valid: true, count: 3, capacity: 16, overlapping_notes: true },
            pages: vec![ClapRemotePage {
                section: "Test".into(),
                name: "Main".into(),
                params: [1, 0, -1, -1, -1, -1, -1, -1],
                for_preset: false,
            }],
            preset_crawl_ms: 12.4,
            preset_names: vec!["Low".into(), "Mid".into(), "High".into()],
        };
        let text = describe_clap_plugin(&d);
        for ext in ["clap.thread-pool", "clap.tail", "clap.render", "clap.voice-info", "clap.state-context/2", "clap.remote-controls/2", "clap.preset-load/2"] {
            assert!(text.contains(ext), "missing {ext}:\n{text}");
        }
        assert_eq!(
            text,
            "plugin=LYNX Test Ext id=com.lynx.test-ext\n\
             extensions=clap.state-context/2 clap.tail clap.render clap.voice-info clap.thread-pool clap.remote-controls/2 clap.preset-load/2\n\
             parameters=2\n\
             latency=0 tail_seconds=0.1\n\
             voice_info=3/16 overlapping\n\
             remote_pages=1 [Test/Main]\n\
             preset_crawl_ms=12 (background thread)\n\
             presets=3 [Low, Mid, High]\n"
        );

        // Another plugin, a plugin with no descriptor, and truncation past 4 pages / 5 presets.
        assert_eq!(describe_clap_plugin(&ClapExtDescription::default()), "not a CLAP plugin\n");
        let mut many = d.clone();
        many.plugin_id = None;
        many.voices = ClapVoiceInfo::default();
        many.pages = (0..6).map(|i| ClapRemotePage { section: format!("S{i}"), name: format!("P{i}"), ..ClapRemotePage::default() }).collect();
        many.preset_names = (0..7).map(|i| format!("preset{i}")).collect();
        let text = describe_clap_plugin(&many);
        assert!(text.contains("id=?\n"));
        assert!(text.contains("voice_info=none\n"));
        assert!(text.contains("remote_pages=6 [S0/P0, S1/P1, S2/P2, S3/P3]\n"), "{text}");
        assert!(text.contains("presets=7 [preset0, preset1, preset2, preset3, preset4]\n"), "{text}");
        assert!(!text.contains("S4/P4"));
    }

    #[test]
    fn clap_files_folders_and_stems_follow_the_format() {
        assert!(file_might_contain_clap("/p/synth.clap", true));
        assert!(file_might_contain_clap("/p/synth.CLAP", true));
        assert!(file_might_contain_clap("/p/bundle.clap", true)); // a bundle directory exists()
        assert!(!file_might_contain_clap("/p/synth.clap", false));
        assert!(!file_might_contain_clap("/p/synth.clapx", true));
        assert!(!file_might_contain_clap("/p/synth.vst3", true));

        assert_eq!(name_of_plugin_from_identifier("/p/My.Synth.clap"), "My.Synth");
        assert_eq!(name_of_plugin_from_identifier("C:\\p\\synth.clap"), "synth");
        assert_eq!(name_of_plugin_from_identifier("/p/noext"), "noext");

        assert!(!plugin_needs_rescanning(100, 100));
        assert!(plugin_needs_rescanning(101, 100));

        let desc = |id: &str| {
            Some(ClapDescriptor { id: id.into(), name: id.into(), ..ClapDescriptor::default() })
        };
        let found = find_all_types("/p/a.clap", true, &[desc("com.a.one"), None, desc("com.a.two")]);
        assert_eq!(found.len(), 2);
        assert!(found.iter().all(|p| p.has_shared_container));
        assert!(find_all_types("/p/a.vst3", true, &[desc("com.a.one")]).is_empty());
        assert!(find_all_types("/p/a.clap", false, &[desc("com.a.one")]).is_empty());

        let entries: Vec<String> = ["/p/a.clap", "/p/b.txt", "/p/c.CLAP", "/p/a.clap", "/p/d.clapx"]
            .iter().map(|s| s.to_string()).collect();
        assert_eq!(search_paths_for_clap(&entries), vec!["/p/a.clap", "/p/c.CLAP"]);

        let folders: Vec<String> = ["/usr/lib/clap", "/usr/lib/CLAP", "/home/me/.clap", "/usr/lib/vst3", "/opt/Clap/"]
            .iter().map(|s| s.to_string()).collect();
        assert_eq!(
            default_locations_clap(&folders),
            vec!["/usr/lib/clap", "/usr/lib/CLAP", "/home/me/.clap", "/opt/Clap/"]
        );
    }

    #[test]
    fn a_clap_description_finds_its_descriptor_id_by_hash() {
        let ids = vec!["com.a.one".to_string(), "com.a.two".to_string(), "com.a.two".to_string()];
        assert_eq!(plugin_id_for_unique_id("CLAP", id_hash("com.a.two"), &ids).as_deref(), Some("com.a.two"));
        assert_eq!(plugin_id_for_unique_id("CLAP", id_hash("com.a.three"), &ids), None);
        assert_eq!(plugin_id_for_unique_id("VST3", id_hash("com.a.one"), &ids), None);
        assert_eq!(plugin_id_for_unique_id("CLAP", id_hash("com.a.one"), &[]), None);
    }

    #[test]
    fn clap_parameter_conversions_follow_the_cxx() {
        // ClapParameter: min -10, max 30, default 10, automatable + stepped.
        let mut p = ClapParameter::new(42, 7, -10.0, 30.0, 10.0, PARAM_IS_AUTOMATABLE | PARAM_IS_STEPPED, "Cutoff frequency", 10.0);
        assert_eq!(p.parameter_id(), "42");
        assert_eq!(p.value(), 0.5); // toNormalised (current 10)
        assert_eq!(p.default_normalised(), 0.5);
        assert!(p.is_automatable() && p.is_discrete());
        assert_eq!(p.num_steps(), 41); // jmax (2, (int) (30 - -10) + 1)
        assert_eq!(p.to_plain(0.0), -10.0);
        assert_eq!(p.to_plain(1.0), 30.0);
        assert_eq!(p.to_plain(0.25), 0.0);
        assert_eq!(p.to_normalised(-99.0), 0.0); // jlimit 0..1
        assert_eq!(p.to_normalised(99.0), 1.0);
        assert_eq!(p.truncated_name(6), "Cutoff");
        assert_eq!(p.truncated_name(0), "");
        assert_eq!(p.truncated_name(-3), "");
        assert_eq!(p.truncated_name(999), "Cutoff frequency");
        assert_eq!(p.label(), "");
        // setValue stores and hands queueParam the plain value.
        assert_eq!(p.set_value(0.25), 0.0);
        assert_eq!(p.value(), 0.25);
        // setFromPlugin stores the normalised plugin value.
        p.set_from_plugin(20.0);
        assert_eq!(p.value(), 0.75);
        // getValueForText: JUCE's getDoubleValue parses the numeric prefix.
        assert_eq!(p.value_for_text("20"), 0.75);
        assert_eq!(p.value_for_text("  -10 dB"), 0.0);
        assert_eq!(p.value_for_text("1e1"), 0.5);
        assert_eq!(p.value_for_text(".5x"), (-10.0f64 + 0.0) as f32 * 0.0 + p.to_normalised(0.5));
        assert_eq!(p.value_for_text("loud"), 0.25); // no number: 0.0 plain, normalised
        assert_eq!(p.value_for_text(""), 0.25);
    }

    #[test]
    fn clap_parameter_continuous_and_degenerate_ranges() {
        let cont = ClapParameter::new(1, 0, 0.0, 1.0, 0.0, PARAM_IS_AUTOMATABLE, "Gain", 0.0);
        assert!(!cont.is_discrete());
        assert_eq!(cont.num_steps(), DEFAULT_NUM_STEPS); // AudioProcessorParameter::getNumSteps
        // A stepped range narrower than one step still has 2 steps (jmax).
        let narrow = ClapParameter::new(2, 0, 0.0, 0.5, 0.0, PARAM_IS_STEPPED, "N", 0.0);
        assert_eq!(narrow.num_steps(), 2);
        let frac = ClapParameter::new(3, 0, 0.0, 2.9, 0.0, PARAM_IS_STEPPED, "F", 0.0);
        assert_eq!(frac.num_steps(), 3); // (int) 2.9 + 1 truncates
        // Empty and reversed ranges normalise to 0 (maximum > minimum guard).
        for (lo, hi) in [(1.0, 1.0), (2.0, 1.0)] {
            let p = ClapParameter::new(4, 0, lo, hi, lo, 0, "Z", lo);
            assert_eq!(p.to_normalised(lo), 0.0);
            assert_eq!(p.value(), 0.0);
            assert!(!p.is_automatable());
        }
    }

    #[test]
    fn make_event_header_zeroes_everything_but_size_time_and_type() {
        let h = make_event_header(32, EVENT_NOTE_ON, 7);
        assert_eq!(h, EventHeader { size: 32, time: 7, space_id: CORE_EVENT_SPACE_ID, type_: EVENT_NOTE_ON, flags: 0 });
        assert_eq!((EVENT_NOTE_ON, EVENT_NOTE_OFF, EVENT_PARAM_VALUE, EVENT_MIDI), (0, 1, 5, 10));
    }

    #[test]
    fn event_list_alignment_drops_and_stable_sort() {
        assert_eq!(event_aligned_size(0), 0);
        assert_eq!(event_aligned_size(1), 8);
        assert_eq!(event_aligned_size(8), 8);
        assert_eq!(event_aligned_size(9), 16);
        assert_eq!(event_aligned_size(32), 32);

        let mut events = EventList::new();
        assert!(events.is_empty());
        assert_eq!(events.get(0), None);
        assert!(events.add(&[1, 2, 3], 30)); // 3 bytes in an 8-byte slot
        assert!(events.add(&[9], 10));
        assert!(events.add(&[7, 7], 10)); // same time as the previous: order kept
        assert!(events.add(&[4, 4, 4, 4], 20));
        assert_eq!(events.len(), 4);
        assert_eq!(events.used(), 32);
        assert_eq!(events.get(0), Some(&[1u8, 2, 3][..]));
        assert_eq!(events.get(4), None);
        assert_eq!(events.time_of(2), Some(10));

        events.sort_by_time();
        let times: Vec<u32> = (0..events.len()).map(|i| events.time_of(i).unwrap()).collect();
        assert_eq!(times, vec![10, 10, 20, 30]);
        assert_eq!(events.get(0), Some(&[9u8][..])); // stable: the first 10 stays first
        assert_eq!(events.get(1), Some(&[7u8, 7][..]));
        assert_eq!(events.get(3), Some(&[1u8, 2, 3][..]));

        events.clear();
        assert!(events.is_empty() && events.used() == 0);
        assert!(events.add(&[5], 0)); // reusable after clear
        assert_eq!(events.get(0), Some(&[5u8][..]));
    }

    #[test]
    fn event_list_drops_what_does_not_fit() {
        let mut events = EventList::new();
        // An event bigger than the whole pool is dropped, never allocated.
        assert!(!events.add(&vec![0u8; EVENT_POOL_BYTES + 1], 0));
        assert!(events.is_empty());
        // Exactly pool-sized fits once; the next byte does not.
        assert!(events.add(&vec![0u8; EVENT_POOL_BYTES], 0));
        assert!(!events.add(&[1], 0));
        assert_eq!(events.len(), 1);
        // The 4096-offset cap drops further events though the pool has room.
        let mut small = EventList::new();
        for i in 0..EVENT_MAX_OFFSETS {
            assert!(small.add(&[i as u8], i as u32));
        }
        assert!(!small.add(&[1], 9999));
        assert_eq!(small.len(), EVENT_MAX_OFFSETS);
    }

    #[test]
    fn audio_port_channel_counts_follow_the_extension_rules() {
        // mainPortChannels: no extension -> fallback; count 0 -> 0 even with a get result.
        assert_eq!(main_port_channels(None, Some(4), 2), 2);
        assert_eq!(main_port_channels(None, None, 0), 0);
        assert_eq!(main_port_channels(Some(0), Some(4), 2), 0);
        assert_eq!(main_port_channels(Some(0), None, 2), 0);
        // Port 0's channels, capped at 16 (jmin, no floor).
        assert_eq!(main_port_channels(Some(1), Some(2), 9), 2);
        assert_eq!(main_port_channels(Some(3), Some(64), 9), 16);
        assert_eq!(main_port_channels(Some(3), Some(0), 9), 0);
        // A failed get -> fallback.
        assert_eq!(main_port_channels(Some(2), None, 2), 2);

        // furtherPortChannels: ports 1..min (count, 16), clamped 0..16, failed get -> 0.
        assert!(further_port_channels(None, |_| Some(2)).is_empty());
        assert!(further_port_channels(Some(0), |_| Some(2)).is_empty());
        assert!(further_port_channels(Some(1), |_| Some(2)).is_empty());
        let got = further_port_channels(Some(4), |i| match i { 1 => Some(2), 2 => Some(99), _ => None });
        assert_eq!(got, vec![2, 16, 0]);
        let many = further_port_channels(Some(40), |_| Some(1));
        assert_eq!(many.len(), 15); // ports 1..16 only
    }

    #[test]
    fn the_clap_format_flags_and_added_formats_match_the_cxx() {
        // ClapFormat.h: can scan, not trivial, no unblocked message thread needed.
        assert!(can_scan_for_plugins());
        assert!(!is_trivial_to_scan());
        assert!(!requires_unblocked_message_thread_during_creation());
        // addPluginFormats: JUCE defaults first, then CLAP, VST2, JSFX.
        assert_eq!(lynx_added_formats(), ["CLAP", "VST", "JSFX"]);
    }

    #[test]
    fn note_expressions_follow_the_instances_dialect() {
        // CLAP notes (dialect offered): range kept (floored at 0), call reports note expressions.
        let mut clap_notes = NoteExpressionState::from_input_port(Some(NOTE_DIALECT_CLAP | 2));
        assert!(!clap_notes.midi_dialect);
        assert!(clap_notes.set_note_expressions(48.0));
        assert_eq!(clap_notes.expression_range(), 48.0);
        assert!(clap_notes.set_note_expressions(-3.0));
        assert_eq!(clap_notes.expression_range(), 0.0); // jmax (0, bendRange)
        // MIDI dialect: range forced to 0, call reports raw MIDI notes.
        let mut midi = NoteExpressionState::from_input_port(Some(2)); // MIDI only
        assert!(midi.midi_dialect);
        assert!(!midi.set_note_expressions(48.0));
        assert_eq!(midi.expression_range(), 0.0);
        // No readable input note port: the CLAP-notes default stands.
        let none = NoteExpressionState::from_input_port(None);
        assert!(!none.midi_dialect);
        assert_eq!(none.expression_range(), 0.0);
        // setClapNoteExpressions on another plugin: false, nothing stored.
        assert!(!set_clap_note_expressions(None, 48.0));
        let mut ours = NoteExpressionState::new(false);
        assert!(set_clap_note_expressions(Some(&mut ours), 12.0));
        assert_eq!(ours.expression_range(), 12.0);
    }

    #[test]
    fn tail_and_thread_pool_read_the_instances_state() {
        assert!(!clap_declares_tail(None)); // another plugin
        assert!(!clap_declares_tail(Some(false)));
        assert!(clap_declares_tail(Some(true)));

        // HostingTests.cpp (--clapext): the test plugin's 8 tasks ran in one pool request.
        let mut counters = ThreadPoolCounters::default();
        assert_eq!(clap_thread_pool_use(None), (0, 0));
        assert_eq!(clap_thread_pool_use(Some(&counters)), (0, 0));
        assert!(counters.exec(true, 8));
        assert!(counters.exec(true, 0));
        assert_eq!(clap_thread_pool_use(Some(&counters)), (2, 8));
        // Ineligible calls (no owner / no extension / off the audio thread) count nothing.
        assert!(!counters.exec(false, 5));
        assert_eq!(clap_thread_pool_use(Some(&counters)), (2, 8));

        // The pool: jlimit (1, 7, concurrency - 1); multi-task calls take it only while free.
        assert_eq!(thread_pool_workers(0), 1);
        assert_eq!(thread_pool_workers(1), 1);
        assert_eq!(thread_pool_workers(2), 1);
        assert_eq!(thread_pool_workers(5), 4);
        assert_eq!(thread_pool_workers(8), 7);
        assert_eq!(thread_pool_workers(64), 7);
        assert!(tasks_run_on_pool(8, false));
        assert!(!tasks_run_on_pool(8, true));
        assert!(!tasks_run_on_pool(1, false));
        assert!(!tasks_run_on_pool(0, false));
    }

    #[test]
    fn midi_in_becomes_clap_notes_expressions_and_raw_events() {
        // CLAP dialect, no expression range: notes become note events, held tracked.
        let mut t = MidiTranslator::new(NoteExpressionState::new(false));
        assert_eq!(
            t.add_midi(&[0x91, 60, 127], 5),
            vec![ClapInputEvent::Note { type_: EVENT_NOTE_ON, time: 5, channel: 1, key: 60, velocity: 1.0 }]
        );
        assert!(t.held(1, 60));
        // A velocity-0 note-on is a note-off (velocity dropped, as the C++ writes 0.0).
        assert_eq!(
            t.add_midi(&[0x91, 60, 0], 9),
            vec![ClapInputEvent::Note { type_: EVENT_NOTE_OFF, time: 9, channel: 1, key: 60, velocity: 0.0 }]
        );
        assert!(!t.held(1, 60));
        // All-notes-off releases each held note; all-sound-off chokes them.
        t.add_midi(&[0x90, 60, 64], 0);
        t.add_midi(&[0x92, 61, 64], 0);
        let off = t.add_midi(&[0xb3, 123, 0], 7);
        assert_eq!(off.len(), 2);
        assert!(off.iter().all(|e| matches!(e, ClapInputEvent::Note { type_: EVENT_NOTE_OFF, time: 7, .. })));
        t.add_midi(&[0x90, 60, 64], 0);
        let choke = t.add_midi(&[0xb0, 120, 0], 3);
        assert_eq!(choke, vec![ClapInputEvent::Note { type_: EVENT_NOTE_CHOKE, time: 3, channel: 0, key: 60, velocity: 0.0 }]);
        // MIDI dialect: notes stay raw, and no held-note release happens.
        let mut midi = MidiTranslator::new(NoteExpressionState::new(true));
        assert_eq!(midi.add_midi(&[0x90, 60, 64], 1), vec![ClapInputEvent::Midi { time: 1, data: [0x90, 60, 64] }]);
        assert_eq!(midi.add_midi(&[0xb0, 123, 0], 2), vec![ClapInputEvent::Midi { time: 2, data: [0xb0, 123, 0] }]);
        // Over-long non-note messages are dropped (the raw fallback's `size <= 3`).
        assert!(t.add_midi(&[0xb0, 1, 2, 3], 0).is_empty());
    }

    #[test]
    fn midi_in_member_channels_become_note_expressions() {
        // mpe::toNoteExpression (core/Mpe.h): master channel never, pitch in semitones.
        assert_eq!(mpe_note_expression(&[0xe1, 0, 64], 48.0), Some((MpeExpr::Pitch, 1, 0.0)));
        assert_eq!(mpe_note_expression(&[0xe0, 0, 64], 48.0), None);
        assert_eq!(mpe_note_expression(&[0xe1, 0], 48.0), None);
        let top = mpe_note_expression(&[0xe2, 127, 127], 48.0).unwrap();
        assert_eq!(top.0, MpeExpr::Pitch);
        assert!((top.2 - 48.0).abs() < 1e-9, "{}", top.2);
        let bottom = mpe_note_expression(&[0xe2, 0, 0], 48.0).unwrap();
        assert!((bottom.2 + 48.0).abs() < 1e-9, "{}", bottom.2);
        assert_eq!(mpe_note_expression(&[0xd3, 127], 48.0), Some((MpeExpr::Pressure, 3, 1.0)));
        assert_eq!(mpe_note_expression(&[0xb2, 74, 127], 48.0), Some((MpeExpr::Timbre, 2, 1.0)));
        assert_eq!(mpe_note_expression(&[0xb2, 75, 127], 48.0), None);
        assert_eq!(mpe_note_expression(&[0x92, 60, 1], 48.0), None);
        // Through addMidi: only in the CLAP dialect with a range set.
        let mut state = NoteExpressionState::new(false);
        state.set_note_expressions(48.0);
        let mut t = MidiTranslator::new(state);
        assert_eq!(
            t.add_midi(&[0xd1, 64], 4),
            vec![ClapInputEvent::NoteExpression { time: 4, expression_id: NOTE_EXPRESSION_PRESSURE, channel: 1, value: 64.0 / 127.0 }]
        );
        assert_eq!(t.add_midi(&[0xe1, 0, 64], 5)[0], ClapInputEvent::NoteExpression { time: 5, expression_id: NOTE_EXPRESSION_TUNING, channel: 1, value: 0.0 });
        let mut no_range = MidiTranslator::new(NoteExpressionState::new(false));
        assert_eq!(no_range.add_midi(&[0xd1, 64], 4), vec![ClapInputEvent::Midi { time: 4, data: [0xd1, 64, 0] }]);
    }

    #[test]
    fn plugin_output_events_become_parameters_and_midi() {
        let known = |id: u32| id == 7;
        // Parameter values update only known ids, whatever the note port.
        let pv = ClapOutputEvent::ParamValue { space_id: CORE_EVENT_SPACE_ID, type_: EVENT_PARAM_VALUE, param_id: 7, value: 0.25 };
        assert_eq!(translate_output_event(&pv, false, known).param_update, Some((7, 0.25)));
        let pv_unknown = ClapOutputEvent::ParamValue { space_id: CORE_EVENT_SPACE_ID, type_: EVENT_PARAM_VALUE, param_id: 8, value: 0.25 };
        assert_eq!(translate_output_event(&pv_unknown, true, known), OutputTranslation::default());
        let pv_wrong_space = ClapOutputEvent::Other { space_id: 1, type_: EVENT_PARAM_VALUE };
        assert_eq!(translate_output_event(&pv_wrong_space, true, known), OutputTranslation::default());
        // Notes: on at velocity > 0, off otherwise; channel -1 / 16 reads as channel 1.
        let on = ClapOutputEvent::Note { space_id: 0, type_: EVENT_NOTE_ON, time: 12, channel: 2, key: 60, velocity: 0.5 };
        assert_eq!(translate_output_event(&on, true, known).midi, Some((vec![0x92, 60, 64], 12)));
        assert_eq!(translate_output_event(&on, false, known), OutputTranslation::default());
        let silent_on = ClapOutputEvent::Note { space_id: 0, type_: EVENT_NOTE_ON, time: 12, channel: 2, key: 60, velocity: 0.0 };
        assert_eq!(translate_output_event(&silent_on, true, known).midi, Some((vec![0x82, 60, 0], 12)));
        let wild_channel = ClapOutputEvent::Note { space_id: 0, type_: EVENT_NOTE_ON, time: 12, channel: -1, key: 61, velocity: 2.0 };
        assert_eq!(translate_output_event(&wild_channel, true, known).midi, Some((vec![0x90, 61, 127], 12)));
        let wild_key = ClapOutputEvent::Note { space_id: 0, type_: EVENT_NOTE_ON, time: 12, channel: 2, key: 128, velocity: 0.5 };
        assert_eq!(translate_output_event(&wild_key, true, known).midi, None);
        let choke = ClapOutputEvent::Note { space_id: 0, type_: EVENT_NOTE_CHOKE, time: 12, channel: 2, key: 60, velocity: 0.5 };
        assert_eq!(translate_output_event(&choke, true, known).midi, None);
        // Raw MIDI: channel-voice statuses only, trimmed to the message length.
        let prog = ClapOutputEvent::Midi { space_id: 0, type_: EVENT_MIDI, time: 3, data: [0xc1, 9, 0] };
        assert_eq!(translate_output_event(&prog, true, known).midi, Some((vec![0xc1, 9], 3)));
        let sysex = ClapOutputEvent::Midi { space_id: 0, type_: EVENT_MIDI, time: 3, data: [0xf0, 1, 2] };
        assert_eq!(translate_output_event(&sysex, true, known).midi, None);
    }

    #[test]
    fn timed_parameters_clamp_into_the_block_and_set_the_parameter() {
        let mut params = vec![
            ClapParameter::new(10, 100, 0.0, 100.0, 0.0, 0, "a", 0.0),
            ClapParameter::new(11, 101, -1.0, 1.0, 0.0, 0, "b", 0.0),
        ];
        let events = timed_parameter_events(&mut params, &[(0, -5, 0.25), (1, 999, 2.0), (2, 0, 0.5), (-1, 0, 0.5)], 64);
        assert_eq!(events.len(), 2);
        assert_eq!(events[0], TimedParamEvent { time: 0, param_id: 10, cookie: 100, value: 25.0 });
        assert_eq!(events[1], TimedParamEvent { time: 63, param_id: 11, cookie: 101, value: 1.0 });
        assert_eq!(params[0].value(), 0.25);
        assert_eq!(params[1].value(), 1.0);
    }

    #[test]
    fn the_transport_defaults_and_follows_the_play_head() {
        // No position: tempo 120, 4/4, nothing flagged.
        let t = fill_transport(None);
        assert_eq!((t.tempo, t.tsig_num, t.tsig_denom, t.flags), (120.0, 4, 4, 0));
        let pos = PlayHeadPosition {
            bpm: Some(140.0),
            time_signature: Some((0, 65)),
            ppq: Some(2.0),
            ppq_of_last_bar_start: Some(1.0),
            bar_count: Some(3),
            time_in_seconds: Some(1.5),
            is_playing: true,
            is_recording: false,
            is_looping: true,
            loop_points: Some((1.0, 3.0)),
        };
        let t = fill_transport(Some(&pos));
        assert_eq!(t.tsig_num, 1); // clamped to 1..64
        assert_eq!(t.tsig_denom, 64);
        assert_eq!(t.song_pos_beats, 2 * BEATTIME_FACTOR);
        assert_eq!(t.bar_start, BEATTIME_FACTOR);
        assert_eq!(t.bar_number, 3);
        assert_eq!(t.song_pos_seconds, (3 * SECTIME_FACTOR) / 2);
        assert_eq!(t.loop_start_beats, BEATTIME_FACTOR);
        assert_eq!(t.loop_end_beats, 3 * BEATTIME_FACTOR);
        // Loop seconds at 140 bpm: 1 beat = 60/140 s.
        assert_eq!(t.loop_start_seconds, (60.0 / 140.0 * SECTIME_FACTOR as f64).round() as i64);
        assert!(t.flags & TRANSPORT_HAS_TEMPO != 0 && t.flags & TRANSPORT_IS_PLAYING != 0 && t.flags & TRANSPORT_IS_LOOP_ACTIVE != 0);
        assert!(t.flags & TRANSPORT_IS_RECORDING == 0);
        // Bar details ride inside the beats timeline only, and loop seconds need a positive tempo.
        let no_ppq = PlayHeadPosition { ppq_of_last_bar_start: Some(1.0), bar_count: Some(9), is_looping: true, loop_points: Some((0.0, 1.0)), ..PlayHeadPosition::default() };
        let t = fill_transport(Some(&no_ppq));
        assert_eq!((t.bar_start, t.bar_number), (0, 0));
        assert_eq!(t.tempo, 120.0);
        assert_eq!(t.loop_end_seconds, (0.5 * SECTIME_FACTOR as f64).round() as i64);
        let frozen = PlayHeadPosition { bpm: Some(0.0), is_looping: true, loop_points: Some((1.0, 2.0)), ..PlayHeadPosition::default() };
        let t = fill_transport(Some(&frozen));
        assert_eq!((t.loop_start_seconds, t.loop_end_seconds), (0, 0));
    }

    #[test]
    fn preset_crawl_records_presets_and_their_plugin_ids() {
        // discoverPresets' receiver: name/key/path/kind per preset, ids on the last one.
        let mut crawl = PresetCrawl::default();
        crawl.add_plugin_id(None, Some("too-early")); // nothing begun: dropped
        assert!(crawl.begin_preset(Some("Warm Pad"), Some("key-1")));
        crawl.add_plugin_id(None, Some("org.surge.FX"));
        crawl.add_plugin_id(Some("clap"), Some("org.surge.FX"));
        crawl.add_plugin_id(Some("vst3"), Some("org.wrong")); // other ABI: dropped
        crawl.add_plugin_id(Some("clap"), None);
        // A nameless preset takes its file's stem; plugin-bundled ones carry no path.
        crawl.begin_location(PRESET_LOCATION_FILE, "/presets/Bass - Deep.fxp");
        assert!(crawl.begin_preset(None, None));
        crawl.begin_location(PRESET_LOCATION_PLUGIN, "");
        assert!(crawl.begin_preset(Some("Internal"), Some("")));
        assert_eq!(crawl.found[0].plugin_ids, vec!["org.surge.FX".to_string(), "org.surge.FX".to_string()]);
        assert_eq!(crawl.found[1].preset.name, "Bass - Deep");
        assert_eq!(crawl.found[1].preset.kind, PRESET_LOCATION_FILE);
        assert_eq!(crawl.found[2].preset.location, "");
        // presets(): ours are the unnamed-for-anyone and the ones naming this plugin.
        let own = own_presets(&crawl.found, "org.surge.FX");
        assert_eq!(own.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), vec!["Warm Pad", "Bass - Deep", "Internal"]);
        let other = own_presets(&crawl.found, "org.other");
        assert_eq!(other.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), vec!["Bass - Deep", "Internal"]);
        // The 8192 cap: begin_preset refuses past it.
        let mut full = PresetCrawl::default();
        full.found = (0..MAX_PRESETS).map(|_| FoundPreset::default()).collect();
        assert!(!full.begin_preset(Some("one too many"), None));
        assert_eq!(full.found.len(), MAX_PRESETS);
    }

    #[test]
    fn clap_programs_and_tail_follow_the_preset_list() {
        let programs = vec![
            ClapProgram { name: "Warm Pad".into(), location: "/p/warm.fxp".into(), load_key: "k".into(), kind: PRESET_LOCATION_FILE },
            ClapProgram { name: "Internal".into(), location: String::new(), load_key: String::new(), kind: PRESET_LOCATION_PLUGIN },
        ];
        assert_eq!(num_programs(&[]), 1);
        assert_eq!(num_programs(&programs), 2);
        assert_eq!(current_program(-4), 0);
        assert_eq!(current_program(3), 3);
        assert_eq!(program_name(&programs, 1), "Internal");
        assert_eq!(program_name(&programs, 2), "");
        assert_eq!(program_name(&programs, -1), "");
        assert!(can_set_program(true, 1, &programs, true));
        assert!(!can_set_program(false, 1, &programs, true));
        assert!(!can_set_program(true, 2, &programs, true));
        assert!(!can_set_program(true, 1, &programs, false));
        assert_eq!(preset_load_location(&programs[0]), Some("/p/warm.fxp"));
        assert_eq!(preset_load_location(&programs[1]), None);
        assert_eq!(preset_load_key(&programs[0]), Some("k"));
        assert_eq!(preset_load_key(&programs[1]), None);
        // clap.tail: extension-gated, u32::MAX is infinite, rate must be positive.
        assert_eq!(tail_length_seconds(false, u32::MAX, 48000.0), 0.0);
        assert_eq!(tail_length_seconds(true, u32::MAX, 48000.0), f64::INFINITY);
        assert_eq!(tail_length_seconds(true, 4800, 48000.0), 0.1);
        assert_eq!(tail_length_seconds(true, 4800, 0.0), 0.0);
        assert_eq!(tail_length_seconds(true, 0, 48000.0), 0.0);
    }

    #[test]
    fn clap_buses_and_the_sidechain_bus_follow_the_cxx() {
        // busesFor: an effect gets Input + Output stereo buses, an instrument only Output.
        let effect = buses_for(false);
        assert_eq!(effect.len(), 2);
        assert!(effect[0].is_input && effect[0].name == "Input" && effect[0].channels == 2 && effect[0].active_by_default);
        assert!(!effect[1].is_input && effect[1].name == "Output");
        let instrument = buses_for(true);
        assert_eq!(instrument.len(), 1);
        assert_eq!(instrument[0].name, "Output");
        // The sidechain bus: added only as an input while adding it, off by default.
        assert!(can_add_bus(true, true));
        assert!(!can_add_bus(false, true));
        assert!(!can_add_bus(true, false));
        let side = sidechain_bus(true, true, true, &[2]).unwrap();
        assert_eq!((side.name.as_str(), side.channels, side.active_by_default), ("Sidechain", 2, false));
        assert_eq!(sidechain_bus(true, true, true, &[]).unwrap().channels, 2);
        assert_eq!(sidechain_bus(true, true, true, &[1]).unwrap().channels, 1);
        assert_eq!(sidechain_bus(true, true, true, &[9]).unwrap().channels, 2); // clamped to 2
        assert_eq!(sidechain_bus(true, false, true, &[2]), None);
        assert_eq!(sidechain_bus(false, true, true, &[2]), None);
        // Layout support: the sidechain bus off or at its port's channels; the main bus free.
        assert!(is_buses_layout_supported(&[], &[2]));
        assert!(is_buses_layout_supported(&[Some(2)], &[2]));
        assert!(is_buses_layout_supported(&[Some(2), None], &[2]));
        assert!(is_buses_layout_supported(&[Some(2), Some(2)], &[2]));
        assert!(!is_buses_layout_supported(&[Some(2), Some(4)], &[2]));
        assert!(is_buses_layout_supported(&[Some(2), Some(1)], &[1]));
        assert!(!is_buses_layout_supported(&[Some(2), Some(2)], &[1]));
    }

    #[test]
    fn preset_files_follow_the_declared_extensions() {
        assert!(preset_file_wanted(&[], "fxp"));
        assert!(preset_file_wanted(&["fxp".into(), "fxb".into()], "FXP"));
        assert!(preset_file_wanted(&["fxp".into(), ".fxb".into()], ".fxb"));
        assert!(!preset_file_wanted(&["fxp".into()], "wav"));
        assert!(preset_file_wanted(&["".into()], "anything"));
    }
}

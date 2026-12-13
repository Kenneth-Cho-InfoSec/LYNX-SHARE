//! Port of `src/engine/MidiSyncIo.{h,cpp}`: MIDI sync devices.
//!
//! Master sync (MIDI clock + Song Position Pointer, or MTC) to the outputs that have "Send master sync",
//! "Send all notes off" and the MIDI Out ports; external clock sync from one input; the time-stamped
//! sender queue; and the port routing with its echo guard and note tracking.
//!
//! Threading is the C++'s data flow, not its lock-free plumbing: [`MidiSyncIo::run_step`] is the
//! sender thread's loop body (the caller owns the thread), the queues are [`Queue`]s, and the audio
//! thread's methods take `&mut self`. Opening a device is behind [`MidiDeviceHost`]; the clock and the
//! transport are [`TransportControl`]. The C++'s SPSC queues and atomics are concurrency glue.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use lynx_core::controllerprofile::paired_output;
use lynx_core::preferences::{MidiOutputPrefs, MidiPrefs};
use lynx_platform::midi_sync::{self, Block, BlockMessages, Command, Generator, Message, Receiver};

pub const MAX_OUTPUTS: usize = 8;
const QUEUE_CAPACITY: usize = 2048;

/// One message the sender will send at `due_ms` (the message's `sample` is its sample in the device's
/// stream for the test sink; the sender reads no sample).
#[derive(Clone, Copy, Debug, Default)]
pub struct Timed {
    pub due_ms: f64,
    pub message: Message,
}

/// The C++'s SPSC queue: bounded, pushing to a full queue fails (the message is dropped and counted).
#[derive(Debug)]
pub struct Queue<T> {
    inner: Mutex<VecDeque<T>>,
    capacity: usize,
}

impl<T> Queue<T> {
    pub fn with_capacity(capacity: usize) -> Self {
        Self { inner: Mutex::new(VecDeque::with_capacity(capacity)), capacity }
    }
    pub fn push(&self, value: T) -> bool {
        let mut q = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if q.len() >= self.capacity {
            return false;
        }
        q.push_back(value);
        true
    }
    pub fn pop(&self) -> Option<T> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).pop_front()
    }
    pub fn is_empty(&self) -> bool {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).is_empty()
    }
}

impl<T> Default for Queue<T> {
    fn default() -> Self {
        Self::with_capacity(QUEUE_CAPACITY)
    }
}

/// A MIDI output device (JUCE's `MidiOutput`).
pub trait MidiOutputDevice: Send + Sync {
    fn send_message_now(&self, bytes: &[u8]);
}

/// Opens and lists MIDI output devices (JUCE's `MidiOutput` device list).
pub trait MidiDeviceHost {
    fn available_outputs(&self) -> Vec<String>;
    fn open_output(&self, name: &str) -> Option<Arc<dyn MidiOutputDevice>>;
}

/// The transport the external clock moves (`Transport.h`'s atomics).
pub trait TransportControl {
    fn playing(&self) -> bool;
    fn set_playing(&mut self, playing: bool);
    fn position_ticks(&self) -> f64;
    fn set_position_ticks(&mut self, ticks: f64);
    fn external_bpm(&self) -> f64;
    fn set_external_bpm(&mut self, bpm: f64);
}

/// `Transport` as a plain value (the tests and a snapshot-based engine).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TransportState {
    pub playing: bool,
    pub position_ticks: f64,
    pub external_bpm: f64,
}

impl TransportControl for TransportState {
    fn playing(&self) -> bool {
        self.playing
    }
    fn set_playing(&mut self, playing: bool) {
        self.playing = playing;
    }
    fn position_ticks(&self) -> f64 {
        self.position_ticks
    }
    fn set_position_ticks(&mut self, ticks: f64) {
        self.position_ticks = ticks;
    }
    fn external_bpm(&self) -> f64 {
        self.external_bpm
    }
    fn set_external_bpm(&mut self, bpm: f64) {
        self.external_bpm = bpm;
    }
}

/// The test sink: device name, bytes, due and send times (ms) and the port message's device sample (-1:
/// not a port message).
pub type TestSink = Box<dyn FnMut(&str, &[u8], f64, f64, i64)>;

/// One MIDI output.
pub struct Slot {
    pub active: bool,
    pub r#type: i32,
    pub offset_ms: i32,
    pub generation: u32,
    seen_generation: u32,
    generator: Generator,
    queue: Queue<Timed>,
    pub name: String,
    pub id: String,
    pub notes_off: bool,
    pub sync: bool,
    pub device: Option<Arc<dyn MidiOutputDevice>>,
    pub port: i32,
    pub echo_mask: u64,
    port_queue: Queue<Timed>,
    held: [u16; 128],
    pub opened: u32,
    seen_opened: u32,
}

impl Default for Slot {
    fn default() -> Self {
        Self {
            active: false,
            r#type: 0,
            offset_ms: 0,
            generation: 0,
            seen_generation: 0,
            generator: Generator::default(),
            queue: Queue::default(),
            name: String::new(),
            id: String::new(),
            notes_off: false,
            sync: false,
            device: None,
            port: -1,
            echo_mask: 0,
            port_queue: Queue::default(),
            held: [0; 128],
            opened: 0,
            seen_opened: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stats {
    pub sent: u64,
    pub dropped: u64,
    pub mean_late_ms: f64,
    pub max_late_ms: f64,
    pub mean_block_us: f64,
    pub max_block_us: f64,
}

/// `MidiSyncIo`.
pub struct MidiSyncIo {
    pub slots: [Slot; MAX_OUTPUTS],
    dry: bool,
    any_sync: bool,
    any_notes_off: bool,
    any_ports: bool,
    port_notes_off_requests: u32,
    port_notes_off_seen: u32,
    port_bits: [u64; 4],
    port_release_slots: u32,
    notes_off_requests: u32,
    notes_off_handled: u32,
    transport_notes_off_count: u64,
    /// timing: the device block clock mapped to milliseconds
    sample_rate: f64,
    latency_ms: f64,
    rack_latency_ms: f64,
    block_start_ms: f64,
    predicted_ms: f64,
    block_sample: i64,
    next_block_sample: i64,
    scratch: BlockMessages,
    clock_in: Receiver,
    clock_name: String,
    following: bool,
    reset_receiver: bool,
    clock_offset_ms: i32,
    waiting_first_pulse: bool,
    was_following: bool,
    applied_bpm: f64,
    sent_count: u64,
    dropped_count: u64,
    late_sum: f64,
    late_max: f64,
    block_sum: f64,
    block_max: f64,
    late_n: u64,
    block_n: u64,
    last_stats: Stats,
    last_stats_ms: f64,
    pending: [VecDeque<Timed>; MAX_OUTPUTS],
    pending_port: [VecDeque<Timed>; MAX_OUTPUTS],
    /// the sender's sink for every message it sends (or, in a dry run, would send)
    pub test_sink: Option<TestSink>,
}

impl Default for MidiSyncIo {
    fn default() -> Self {
        Self::new()
    }
}

impl MidiSyncIo {
    pub fn new() -> Self {
        Self {
            slots: std::array::from_fn(|_| Slot::default()),
            dry: false,
            any_sync: false,
            any_notes_off: false,
            any_ports: false,
            port_notes_off_requests: 0,
            port_notes_off_seen: 0,
            port_bits: [0; 4],
            port_release_slots: 0,
            notes_off_requests: 0,
            notes_off_handled: 0,
            transport_notes_off_count: 0,
            sample_rate: 44100.0,
            latency_ms: 0.0,
            rack_latency_ms: 0.0,
            block_start_ms: 0.0,
            predicted_ms: -1.0,
            block_sample: 0,
            next_block_sample: 0,
            scratch: BlockMessages::default(),
            clock_in: Receiver::new(),
            clock_name: String::new(),
            following: false,
            reset_receiver: false,
            clock_offset_ms: 0,
            waiting_first_pulse: false,
            was_following: false,
            applied_bpm: 0.0,
            sent_count: 0,
            dropped_count: 0,
            late_sum: 0.0,
            late_max: 0.0,
            block_sum: 0.0,
            block_max: 0.0,
            late_n: 0,
            block_n: 0,
            last_stats: Stats::default(),
            last_stats_ms: 0.0,
            pending: std::array::from_fn(|_| VecDeque::new()),
            pending_port: std::array::from_fn(|_| VecDeque::new()),
            test_sink: None,
        }
    }

    /// Message thread: opens the outputs that send sync or notes off, or have a port; closes the
    /// others and sets the clock input. `devices` false opens nothing (tests, --snapshot);
    /// `dry_run` times messages without a device; `inputs` are the MIDI input names by source number.
    pub fn configure(&mut self, prefs: &MidiPrefs, host: Option<&dyn MidiDeviceHost>, dry_run: bool, inputs: &[String]) {
        self.dry = dry_run;
        self.clock_name = prefs.clock_input.clone();
        self.clock_offset_ms = prefs.clock_offset_ms.clamp(-1000, 1000);
        if self.following != !prefs.clock_input.is_empty() {
            self.reset_receiver = true;
        }
        self.following = !prefs.clock_input.is_empty();
        let devices = host.is_some();

        let mut wanted: Vec<MidiOutputPrefs> = Vec::new();
        for o in &prefs.outputs {
            if o.master_sync || o.all_notes_off || prefs.output_port(&o.name) >= 0 {
                let mut o = o.clone();
                o.port = prefs.output_port(&o.name);
                wanted.push(o);
            }
        }
        let available = host.map(|h| h.available_outputs()).unwrap_or_default();
        let mut output_names = available.clone();
        for o in &prefs.outputs {
            output_names.push(o.name.clone());
        }
        for i in &prefs.inputs {
            if i.port >= 0 {
                let name = paired_output(&i.name, &output_names);
                if !name.is_empty() && !wanted.iter().any(|w| w.name == name) && prefs.output_port(&name) >= 0 {
                    let mut o = prefs.output(&name);
                    o.port = prefs.output_port(&name);
                    wanted.push(o);
                }
            }
        }
        wanted.truncate(MAX_OUTPUTS);

        let mut assigned: [Option<usize>; MAX_OUTPUTS] = [None; MAX_OUTPUTS];
        let mut placed = vec![false; wanted.len()];
        for i in 0..MAX_OUTPUTS {
            for (k, w) in wanted.iter().enumerate() {
                if !placed[k] && !self.slots[i].name.is_empty() && self.slots[i].name == w.name {
                    assigned[i] = Some(k);
                    placed[k] = true;
                    break;
                }
            }
        }
        for (k, _) in wanted.iter().enumerate() {
            for i in 0..MAX_OUTPUTS {
                if placed[k] {
                    break;
                }
                if assigned[i].is_none()
                    && !wanted.iter().any(|w| !self.slots[i].name.is_empty() && w.name == self.slots[i].name)
                {
                    assigned[i] = Some(k);
                    placed[k] = true;
                }
            }
        }

        let mut any = false;
        let mut notes_off = false;
        let mut ports = false;
        self.port_bits = [0; 4];
        let mut release = 0u32;
        for i in 0..MAX_OUTPUTS {
            let want = assigned[i].map(|k| wanted[k].clone());
            let still_listed = !devices || self.slots[i].name.is_empty() || available.iter().any(|d| d == &self.slots[i].name);
            let same_device = want.is_some()
                && self.slots[i].name == want.as_ref().unwrap().name
                && (self.slots[i].device.is_some() || !devices)
                && still_listed;
            if !same_device {
                self.slots[i].active = false;
                let mut opened = None;
                let mut opened_id = String::new();
                if let (Some(host), Some(w)) = (host, &want) {
                    opened = host.open_output(&w.name);
                    if opened.is_some() {
                        opened_id = w.name.clone();
                    }
                }
                self.slots[i].device = opened;
                self.slots[i].name = want.as_ref().map(|w| w.name.clone()).unwrap_or_default();
                self.slots[i].id = opened_id;
                self.slots[i].opened = self.slots[i].opened.wrapping_add(1);
            }
            let want = want.as_ref();
            self.slots[i].sync = want.map(|w| w.master_sync).unwrap_or(false);
            self.slots[i].notes_off = want.map(|w| w.all_notes_off).unwrap_or(false);
            let t = midi_sync::sync_type_from_key(want.map(|w| w.sync_type.as_str()).unwrap_or("")) as i32;
            if self.slots[i].r#type != t || !same_device {
                self.slots[i].generation = self.slots[i].generation.wrapping_add(1);
            }
            self.slots[i].r#type = t;
            self.slots[i].offset_ms = want.map(|w| w.offset_ms.clamp(-1000, 1000)).unwrap_or(0);
            self.slots[i].active = self.slots[i].sync && (self.slots[i].device.is_some() || !devices);
            any |= self.slots[i].active;
            notes_off |= self.slots[i].notes_off && (self.slots[i].device.is_some() || dry_run);

            let port = want
                .filter(|w| w.port >= 0 && (self.slots[i].device.is_some() || !devices))
                .map(|w| w.port.min(255))
                .unwrap_or(-1);
            let before = self.slots[i].port;
            self.slots[i].port = port;
            if before >= 0 && before != port && same_device {
                release |= 1u32 << i;
            }
            let mut echo = 0u64;
            if port >= 0 {
                for (k, input) in inputs.iter().enumerate().take(63) {
                    if *input == self.slots[i].name || paired_output(input, std::slice::from_ref(&self.slots[i].name)) == self.slots[i].name {
                        echo |= 1u64 << (k + 1);
                    }
                }
            }
            self.slots[i].echo_mask = echo;
            if port >= 0 {
                ports = true;
                self.port_bits[(port as usize) >> 6] |= 1u64 << (port & 63);
            }
        }
        self.any_sync = any;
        self.any_notes_off = notes_off;
        self.any_ports = ports;
        self.port_release_slots |= release;
    }

    pub fn hardware_ports(&self) -> [u64; 4] {
        self.port_bits
    }

    pub fn dry_run(&self) -> bool {
        self.dry
    }

    pub fn sending(&self) -> bool {
        self.any_sync
    }

    pub fn has_ports(&self) -> bool {
        self.any_ports
    }

    pub fn heard_latency_ms(&self) -> f64 {
        self.latency_ms + self.rack_latency_ms
    }

    /// The rack's own delay before the Master output (its plugin delay compensation, ms).
    pub fn set_rack_latency_ms(&mut self, ms: f64) {
        self.rack_latency_ms = ms.max(0.0);
    }

    // --- audio thread -------------------------------------------------------------------------------------------

    /// A short message a MIDI Out channel (or a plugin) sent on `port`, at `sample` of the device block,
    /// from MIDI input `source` (0 = none).
    pub fn channel_message(&mut self, port: i32, sample: i32, bytes: &[u8], source: i32) {
        if !self.any_ports || port < 0 || bytes.is_empty() || bytes.len() > 3 {
            return;
        }
        let base = self.block_start_ms + self.heard_latency_ms();
        let block_sample = self.block_sample;
        let sample_rate = self.sample_rate;
        for slot in &mut self.slots {
            if slot.port != port {
                continue;
            }
            if source > 0 && (slot.echo_mask >> (source & 63)) & 1 != 0 {
                continue; // the device's own input: it played it already
            }
            let mut t = Timed::default();
            t.due_ms = base + 1000.0 * sample as f64 / sample_rate;
            t.message.sample = ((block_sample + sample as i64) & 0x7fff_ffff) as i32;
            t.message.size = bytes.len() as u8;
            t.message.bytes[..bytes.len()].copy_from_slice(bytes);
            if !slot.port_queue.push(t) {
                self.dropped_count += 1;
            }
        }
    }

    /// Every note a port device was sent and that still sounds ends (a note off for each), in the
    /// device's queue after what was already played.
    pub fn request_port_notes_off(&mut self) {
        if self.any_ports {
            self.port_notes_off_requests = self.port_notes_off_requests.wrapping_add(1);
        }
    }

    fn send_now(&mut self, slot_index: usize, bytes: &[u8], due_ms: f64, device_sample: i64, now_ms: f64) {
        if self.slots[slot_index].device.is_none() && !self.dry {
            return;
        }
        if let Some(device) = &self.slots[slot_index].device {
            device.send_message_now(bytes);
        }
        let name = self.slots[slot_index].name.clone();
        if let Some(sink) = self.test_sink.as_mut() {
            sink(&name, bytes, due_ms, now_ms, device_sample);
        }
        if bytes.len() >= 2 && (bytes[0] & 0xe0) == 0x80 {
            let ch = bytes[0] & 15;
            let key = (bytes[1] & 127) as usize;
            if (bytes[0] & 0xf0) == 0x90 && bytes.len() > 2 && bytes[2] > 0 {
                self.slots[slot_index].held[key] |= 1u16 << ch;
            } else {
                self.slots[slot_index].held[key] &= !(1u16 << ch);
            }
        }
        let late = (now_ms - due_ms).max(0.0);
        self.late_sum += late;
        self.late_max = self.late_max.max(late);
        self.late_n += 1;
        self.sent_count += 1;
    }

    fn release_port_notes(&mut self, slot_index: usize, now_ms: f64) {
        for key in 0..128usize {
            for ch in 0..16u8 {
                if self.slots[slot_index].held[key] == 0 {
                    break;
                }
                if (self.slots[slot_index].held[key] >> ch) & 1 != 0 {
                    let off = [0x80 | ch, key as u8, 0];
                    self.send_now(slot_index, &off, now_ms, -1, now_ms);
                }
            }
        }
    }

    pub fn send_all_notes_off(&mut self) {
        for slot in &self.slots {
            if slot.notes_off {
                if let Some(device) = &slot.device {
                    for ch in 1..=16u8 {
                        device.send_message_now(&[0xb0 | (ch - 1), 64, 0]);
                        device.send_message_now(&[0xb0 | (ch - 1), 123, 0]);
                    }
                }
            }
        }
    }

    /// The transport was set to a new position with "Reset plugins on transport": FL sends CC 123 on
    /// every output with "Send all notes off".
    pub fn request_transport_notes_off(&mut self) {
        if self.any_notes_off {
            self.notes_off_requests = self.notes_off_requests.wrapping_add(1);
        }
    }

    pub fn transport_notes_off_sent(&self) -> u64 {
        self.transport_notes_off_count
    }

    fn send_transport_notes_off(&mut self) {
        let requested = self.notes_off_requests;
        if requested == self.notes_off_handled {
            return;
        }
        self.notes_off_handled = requested;
        let mut bytes = [0u8; 48];
        midi_sync::transport_notes_off(&mut bytes);
        for i in 0..MAX_OUTPUTS {
            if self.slots[i].notes_off && (self.slots[i].device.is_some() || self.dry) {
                if let Some(device) = &self.slots[i].device {
                    for ch in 0..16 {
                        device.send_message_now(&bytes[ch * 3..ch * 3 + 3]);
                    }
                }
                self.transport_notes_off_count += 1;
            }
        }
    }

    pub fn device_started(&mut self, rate: f64, buffer_size: i32, output_latency_samples: i32) {
        self.sample_rate = if rate > 0.0 { rate } else { 44100.0 };
        self.latency_ms = 1000.0 * (buffer_size + output_latency_samples.max(0)) as f64 / self.sample_rate;
        self.predicted_ms = -1.0;
        self.block_sample = 0;
        self.next_block_sample = 0;
        for slot in &mut self.slots {
            slot.generator.reset();
        }
    }

    /// Before the block: an external clock's commands and tempo move the transport.
    pub fn begin_block<T: TransportControl>(&mut self, transport: &mut T, callback_ms: f64, num_samples: i32) {
        if self.predicted_ms < 0.0 || (callback_ms - self.predicted_ms).abs() > 50.0 {
            self.block_start_ms = callback_ms;
        } else {
            self.block_start_ms = self.predicted_ms + 0.02 * (callback_ms - self.predicted_ms);
        }
        self.predicted_ms = self.block_start_ms + 1000.0 * num_samples as f64 / self.sample_rate;
        self.block_sample = self.next_block_sample;
        self.next_block_sample += num_samples.max(0) as i64;

        if self.port_notes_off_requests != self.port_notes_off_seen {
            self.port_notes_off_seen = self.port_notes_off_requests;
            for slot in &self.slots {
                if slot.port >= 0 {
                    let mut t = Timed::default();
                    t.due_ms = self.block_start_ms + self.heard_latency_ms();
                    t.message.size = 0; // the marker
                    if !slot.port_queue.push(t) {
                        self.dropped_count += 1;
                    }
                }
            }
        }

        if !self.following {
            while self.clock_in.pop_command().is_some() {}
            if self.was_following {
                transport.set_external_bpm(0.0);
            }
            self.was_following = false;
            self.waiting_first_pulse = false;
            self.applied_bpm = 0.0;
            return;
        }
        self.was_following = true;

        while let Some((command, ticks)) = self.clock_in.pop_command() {
            match command {
                Command::Start | Command::Resume => {
                    transport.set_playing(false);
                    transport.set_position_ticks(ticks);
                    self.waiting_first_pulse = true;
                }
                Command::Stop => {
                    transport.set_playing(false);
                    self.waiting_first_pulse = false;
                }
                Command::Locate => {
                    if !transport.playing() {
                        transport.set_position_ticks(ticks);
                    }
                }
                Command::None => {}
            }
        }

        if self.waiting_first_pulse && self.clock_in.running() {
            self.waiting_first_pulse = false;
            transport.set_playing(true);
        }

        let now_seconds = self.block_start_ms * 0.001;
        let bpm = if self.clock_in.receiving(now_seconds) { self.clock_in.bpm() } else { 0.0 };
        let mut applied = bpm;
        if bpm > 0.0 && self.clock_in.running() && transport.playing() {
            let target = self
                .clock_in
                .ticks_at(now_seconds + (self.heard_latency_ms() - self.clock_offset_ms as f64) * 0.001);
            let position = transport.position_ticks();
            let error = target - position;
            if error.abs() > 480.0 {
                transport.set_position_ticks(target);
            } else {
                applied = bpm * (1.0 + error / (bpm * 16.0 * 0.5)).clamp(0.95, 1.05);
            }
        }
        transport.set_external_bpm(applied);
        self.applied_bpm = bpm;
    }

    /// Each part of the block (split at loop ends): the master sync messages for it.
    pub fn sub_block(&mut self, start_ticks: f64, ticks_per_sample: f64, num_samples: i32, offset: i32, playing: bool) {
        if !self.any_sync {
            return;
        }
        let t0 = Instant::now();
        for i in 0..MAX_OUTPUTS {
            if !self.slots[i].active {
                continue;
            }
            let g = self.slots[i].generation;
            if g != self.slots[i].seen_generation {
                self.slots[i].seen_generation = g;
                self.slots[i].generator.reset();
                self.slots[i].generator.set_type(sync_type_from_index(self.slots[i].r#type));
            }
            let block = Block {
                start_ticks,
                ticks_per_sample,
                sample_rate: self.sample_rate,
                num_samples,
                playing,
                jumped: false,
            };
            let song_seconds = if ticks_per_sample > 0.0 { start_ticks / (ticks_per_sample * self.sample_rate) } else { 0.0 };
            self.scratch.clear();
            self.slots[i].generator.process(&block, song_seconds, &mut self.scratch);
            let base = self.block_start_ms + self.heard_latency_ms() + self.slots[i].offset_ms as f64;
            for k in 0..self.scratch.count {
                let m = self.scratch.items[k];
                let due = base + 1000.0 * (offset + m.sample) as f64 / self.sample_rate;
                if !self.slots[i].queue.push(Timed { due_ms: due, message: m }) {
                    self.dropped_count += 1;
                }
            }
        }
        let us = t0.elapsed().as_secs_f64() * 1.0e6;
        self.block_sum += us;
        self.block_max = self.block_max.max(us);
        self.block_n += 1;
    }

    // --- sender thread -------------------------------------------------------------------------------------------

    /// The sender's loop body at `now_ms`: drains the queues, sends what is due, releases notes on stop
    /// markers and returns how long to sleep (ms) before the next look.
    pub fn run_step(&mut self, now_ms: f64) -> f64 {
        self.send_transport_notes_off();
        let release = self.port_release_slots;
        self.port_release_slots = 0;
        if release != 0 {
            for i in 0..MAX_OUTPUTS {
                if (release >> i) & 1 != 0 {
                    self.release_port_notes(i, now_ms);
                }
            }
        }

        let mut any = false;
        for i in 0..MAX_OUTPUTS {
            let opened = self.slots[i].opened;
            if opened != self.slots[i].seen_opened {
                self.slots[i].seen_opened = opened;
                self.slots[i].held = [0; 128];
            }
            while let Some(t) = self.slots[i].queue.pop() {
                self.pending[i].push_back(t);
            }
            while let Some(t) = self.slots[i].port_queue.pop() {
                self.pending_port[i].push_back(t);
            }
            any = any || !self.pending[i].is_empty() || !self.pending_port[i].is_empty();
        }
        if !any {
            return if self.any_sync {
                0.5
            } else if self.any_ports {
                1.0
            } else {
                20.0
            };
        }

        let mut now = now_ms;
        let mut next = now + 1000.0;
        for i in 0..MAX_OUTPUTS {
            for which_port in [false, true] {
                loop {
                    let front = if which_port { self.pending_port[i].front().copied() } else { self.pending[i].front().copied() };
                    let Some(t) = front else { break };
                    if t.due_ms > now + 0.05 {
                        break;
                    }
                    if t.message.size == 0 {
                        self.release_port_notes(i, now);
                    } else {
                        let size = t.message.size as usize;
                        let bytes = t.message.bytes[..size].to_vec();
                        let sample = if which_port { t.message.sample as i64 } else { -1 };
                        self.send_now(i, &bytes, t.due_ms, sample, now);
                    }
                    if which_port {
                        self.pending_port[i].pop_front();
                    } else {
                        self.pending[i].pop_front();
                    }
                    now = now_ms;
                }
                let front = if which_port { self.pending_port[i].front().copied() } else { self.pending[i].front().copied() };
                if let Some(front) = front {
                    next = next.min(front.due_ms);
                }
            }
        }
        let until_next = next - now_ms;
        if until_next > 0.3 {
            ((until_next - 0.25).min(1.0) * 1000.0).max(0.0) / 1000.0
        } else if until_next > 0.02 {
            0.05
        } else {
            0.0
        }
    }

    // --- MIDI thread --------------------------------------------------------------------------------------------

    /// Feeds one incoming message; true if it was the followed clock's (consumed).
    pub fn handle_input(&mut self, device: &str, bytes: &[u8], timestamp_seconds: f64) -> bool {
        if !self.following {
            return false;
        }
        if device != self.clock_name {
            return false;
        }
        if self.reset_receiver {
            self.reset_receiver = false;
            self.clock_in.reset();
        }
        self.clock_in.feed(bytes, timestamp_seconds)
    }

    // --- UI -----------------------------------------------------------------------------------------------------

    /// "No clock" / "Receiving clock 120.0 BPM" (English; the UI translates).
    pub fn clock_status(&self, now_ms: f64) -> String {
        midi_sync::status_text(&self.clock_in, now_ms * 0.001)
    }

    /// The external tempo LYNX plays at now (0 = not following).
    pub fn followed_bpm(&self) -> f64 {
        self.applied_bpm
    }

    /// The last second's numbers (read and reset at most once a second).
    pub fn stats(&mut self, now_ms: f64) -> Stats {
        if now_ms - self.last_stats_ms < 1000.0 {
            return self.last_stats;
        }
        self.last_stats_ms = now_ms;
        let mut s = Stats { sent: self.sent_count, dropped: self.dropped_count, ..Default::default() };
        let ln = std::mem::take(&mut self.late_n);
        s.mean_late_ms = if ln > 0 { std::mem::take(&mut self.late_sum) / ln as f64 } else { 0.0 };
        s.max_late_ms = std::mem::take(&mut self.late_max);
        let bn = std::mem::take(&mut self.block_n);
        s.mean_block_us = if bn > 0 { std::mem::take(&mut self.block_sum) / bn as f64 } else { 0.0 };
        s.max_block_us = std::mem::take(&mut self.block_max);
        self.last_stats = s;
        s
    }

    /// The receiver, for tests and the sync self-test.
    pub fn receiver(&mut self) -> &mut Receiver {
        &mut self.clock_in
    }
}

fn sync_type_from_index(v: i32) -> midi_sync::SyncType {
    midi_sync::sync_type_from_key(match v {
        1 => "mtc24",
        2 => "mtc25",
        3 => "mtc30drop",
        4 => "mtc30",
        5 => "mtc2997drop",
        6 => "mtc2997",
        _ => "clock",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Recorder {
        sent: Mutex<Vec<Vec<u8>>>,
    }

    impl MidiOutputDevice for Recorder {
        fn send_message_now(&self, bytes: &[u8]) {
            self.sent.lock().unwrap().push(bytes.to_vec());
        }
    }

    struct Host {
        available: Vec<String>,
        device: Arc<Recorder>,
    }

    impl MidiDeviceHost for Host {
        fn available_outputs(&self) -> Vec<String> {
            self.available.clone()
        }
        fn open_output(&self, _name: &str) -> Option<Arc<dyn MidiOutputDevice>> {
            Some(self.device.clone())
        }
    }

    fn prefs_with(output: MidiOutputPrefs) -> MidiPrefs {
        MidiPrefs { outputs: vec![output], ..Default::default() }
    }

    #[test]
    fn configure_opens_only_what_is_needed() {
        let host = Host { available: vec!["Port A".into(), "Port B".into()], device: Arc::new(Recorder::default()) };
        let mut io = MidiSyncIo::new();
        let prefs = prefs_with(MidiOutputPrefs { name: "Port A".into(), master_sync: true, port: 2, ..Default::default() });
        io.configure(&prefs, Some(&host), false, &[]);
        assert!(io.sending());
        assert!(io.has_ports());
        assert_eq!(io.hardware_ports()[0] & 4, 4);
        assert_eq!(io.slots[0].name, "Port A");
        assert!(io.slots[0].device.is_some());
        // an output with no settings is closed
        let mut io2 = MidiSyncIo::new();
        io2.configure(&prefs_with(MidiOutputPrefs { name: "Port B".into(), ..Default::default() }), Some(&host), false, &[]);
        assert!(!io2.sending());
        assert!(!io2.has_ports());
        assert!(io2.slots[0].device.is_none());
    }

    #[test]
    fn dry_run_times_without_devices() {
        let mut io = MidiSyncIo::new();
        let prefs = prefs_with(MidiOutputPrefs { name: "Port A".into(), master_sync: true, ..Default::default() });
        io.configure(&prefs, None, true, &[]);
        assert!(io.sending());
        let sent = Arc::new(Mutex::new(Vec::new()));
        let s = sent.clone();
        io.test_sink = Some(Box::new(move |_dev, bytes, due, at, _| s.lock().unwrap().push((bytes.to_vec(), due, at))));
        io.device_started(48000.0, 256, 0);
        io.begin_block(&mut TransportState::default(), 1000.0, 256);
        io.sub_block(0.0, 960.0 * 120.0 / (60.0 * 48000.0), 256, 0, true);
        io.run_step(2000.0);
        assert!(!sent.lock().unwrap().is_empty());
    }

    #[test]
    fn port_messages_keep_their_echo_guard_and_notes() {
        let recorder = Arc::new(Recorder::default());
        let host = Host { available: vec!["Port A".into()], device: recorder.clone() };
        let mut io = MidiSyncIo::new();
        let prefs = prefs_with(MidiOutputPrefs { name: "Port A".into(), port: 1, ..Default::default() });
        io.configure(&prefs, Some(&host), false, &["Input A".into()]);
        io.slots[0].echo_mask = 1 << 1; // the device's own input
        io.device_started(48000.0, 256, 0);
        io.begin_block(&mut TransportState::default(), 0.0, 256);
        io.channel_message(1, 10, &[0x90, 60, 100], 1); // from its own input: not sent back
        io.channel_message(1, 10, &[0x90, 60, 100], 2);
        io.channel_message(2, 10, &[0x90, 61, 100], 0); // another port
        io.run_step(10.0);
        let sent = recorder.sent.lock().unwrap();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0], vec![0x90, 60, 100]);
    }

    #[test]
    fn stop_releases_the_notes_a_device_sounds() {
        let recorder = Arc::new(Recorder::default());
        let host = Host { available: vec!["Port A".into()], device: recorder.clone() };
        let mut io = MidiSyncIo::new();
        let prefs = prefs_with(MidiOutputPrefs { name: "Port A".into(), port: 1, ..Default::default() });
        io.configure(&prefs, Some(&host), false, &[]);
        io.device_started(48000.0, 256, 0);
        io.begin_block(&mut TransportState::default(), 0.0, 256);
        io.channel_message(1, 0, &[0x90, 60, 100], 0);
        io.run_step(10.0);
        assert!(io.slots[0].held[60] != 0);
        io.request_port_notes_off();
        io.begin_block(&mut TransportState::default(), 0.0, 256);
        io.run_step(20.0);
        let sent = recorder.sent.lock().unwrap();
        assert!(sent.iter().any(|m| m == &[0x80, 60, 0]));
    }

    #[test]
    fn transport_notes_off_counts_outputs() {
        let recorder = Arc::new(Recorder::default());
        let host = Host { available: vec!["Port A".into()], device: recorder.clone() };
        let mut io = MidiSyncIo::new();
        let prefs = prefs_with(MidiOutputPrefs { name: "Port A".into(), all_notes_off: true, ..Default::default() });
        io.configure(&prefs, Some(&host), false, &[]);
        io.request_transport_notes_off();
        io.run_step(0.0);
        assert_eq!(io.transport_notes_off_sent(), 1);
        assert_eq!(recorder.sent.lock().unwrap().len(), 16);
    }

    #[test]
    fn device_latency_is_one_buffer() {
        let mut io = MidiSyncIo::new();
        io.device_started(48000.0, 256, 256);
        assert!((io.heard_latency_ms() - 1000.0 * 512.0 / 48000.0).abs() < 1e-9);
        io.set_rack_latency_ms(20.0);
        assert!((io.heard_latency_ms() - (1000.0 * 512.0 / 48000.0 + 20.0)).abs() < 1e-9);
    }

    #[test]
    fn an_external_clock_moves_the_transport() {
        let mut io = MidiSyncIo::new();
        let prefs = MidiPrefs { clock_input: "Clock In".into(), ..Default::default() };
        io.configure(&prefs, None, true, &[]);
        assert!(io.handle_input("Other", &[0xfa], 0.0) == false);
        let mut transport = TransportState::default();
        // start and a few clock pulses
        assert!(io.handle_input("Clock In", &[0xfa], 0.0));
        for i in 0..12 {
            io.handle_input("Clock In", &[0xf8], 0.1 + i as f64 * 0.02);
        }
        io.begin_block(&mut transport, 300.0, 256);
        assert!(transport.playing);
        assert!(io.followed_bpm() > 0.0);
        assert!(transport.external_bpm > 0.0);
        // stop
        io.handle_input("Clock In", &[0xfc], 0.5);
        io.begin_block(&mut transport, 400.0, 256);
        assert!(!transport.playing);
    }

    #[test]
    fn status_text_and_stats() {
        let mut io = MidiSyncIo::new();
        assert_eq!(io.clock_status(0.0), "No clock");
        let prefs = prefs_with(MidiOutputPrefs { name: "Port A".into(), master_sync: true, ..Default::default() });
        io.configure(&prefs, None, true, &[]);
        io.device_started(48000.0, 256, 0);
        io.begin_block(&mut TransportState::default(), 0.0, 256);
        io.sub_block(0.0, 960.0 * 120.0 / (60.0 * 48000.0), 256, 0, true);
        let stats = io.stats(2000.0);
        assert!(stats.mean_block_us >= 0.0);
        assert_eq!(stats.max_block_us >= stats.mean_block_us, true);
    }
}

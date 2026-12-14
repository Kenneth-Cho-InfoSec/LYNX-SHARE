//! LYNX's stand-in for a sandboxed plugin (`RemotePlugin`, `RemoteParameter`, `RemoteEditor` in
//! `engine/PluginSandbox.cpp`): the parameters, state and audio-block marshalling of the proxy in the
//! parent process.
//!
//! The proxy owns a session ([`crate::parent::SandboxSession`]): it writes LYNX's audio, MIDI, parameters
//! and transport into the shared block, asks the child to process, then reads the plugin's output back.
//! The JUCE `AudioPluginInstance` base class and the editor widget are adapters; what is here is portable
//! and tested. `set_state` / `get_state` take the request function (the session's `ask`).

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::audio::{AudioBuffer, TimedParam};
use crate::message::Message;
use crate::parent::SandboxSession;
use crate::shared::{MAX_CHANNELS, MAX_FRAMES, MAX_MIDI, MAX_PARAMS, MAX_TIMED, Midi, Param, ParamQueue, PositionInfo, SharedBlock, write_transport};

/// One parameter of the remote plugin.
#[derive(Debug)]
pub struct RemoteParameter {
    id: String,
    name: String,
    label: String,
    default: f64,
    steps: i32,
    discrete: bool,
    value: AtomicU32,
}

impl RemoteParameter {
    pub fn from_message(info: &Message) -> Self {
        Self {
            id: info.get_str("id").unwrap_or("").to_owned(),
            name: info.get_str("name").unwrap_or("").to_owned(),
            label: info.get_str("label").unwrap_or("").to_owned(),
            default: info.get_f64("default").unwrap_or(0.0),
            steps: info.get_int("steps").unwrap_or(0) as i32,
            discrete: info.get_bool("discrete").unwrap_or(false),
            value: AtomicU32::new((info.get_f64("value").unwrap_or(0.0) as f32).to_bits()),
        }
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn default_value(&self) -> f64 {
        self.default
    }

    pub fn value(&self) -> f32 {
        f32::from_bits(self.value.load(Ordering::Acquire))
    }

    pub fn set_value(&self, value: f32) {
        self.value.store(value.to_bits(), Ordering::Release);
    }

    /// An answer from the child's audio thread (the UI's listener is the adapter's).
    pub fn set_from_worker(&self, value: f32) {
        self.set_value(value);
    }

    /// A sample-accurate change sent with the block.
    pub fn set_locally(&self, value: f32) {
        self.set_value(value);
    }

    pub fn num_steps(&self) -> i32 {
        // JUCE's default getNumSteps() for a parameter that does not say
        if self.steps > 0 { self.steps } else { 100 }
    }

    pub fn is_discrete(&self) -> bool {
        self.discrete
    }

    pub fn value_for_text(&self, text: &str) -> f32 {
        text.trim().parse::<f32>().unwrap_or(0.0).clamp(0.0, 1.0)
    }

    pub fn text(&self, value: f32) -> String {
        format!("{value:.3}")
    }
}

/// One bus of the proxy's layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bus {
    pub name: String,
    pub channels: ChannelSet,
    pub active: bool,
}

/// A JUCE `AudioChannelSet` as the proxy needs it: a channel count and whether it is discrete.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChannelSet {
    pub channels: usize,
    pub discrete: bool,
}

impl ChannelSet {
    /// `AudioChannelSet::canonicalChannelSet(n)` for the counts the proxy meets.
    pub fn canonical(n: usize) -> Self {
        Self { channels: n, discrete: n > 8 }
    }

    /// `AudioChannelSet::discreteChannels(n)`.
    pub fn discrete(n: usize) -> Self {
        Self { channels: n, discrete: true }
    }

    pub fn name(&self) -> &'static str {
        match (self.channels, self.discrete) {
            (0, _) => "disabled",
            (1, false) => "mono",
            (2, false) => "stereo",
            (3, false) => "LCR",
            (4, false) => "quad",
            (5, false) => "5.0",
            (6, false) => "5.1",
            (7, false) => "7.0",
            (8, false) => "7.1",
            _ => "discrete",
        }
    }

    /// The set a bus of `n` channels gets: canonical when JUCE has one, else discrete.
    pub fn for_count(n: usize) -> Self {
        if n <= 8 { Self::canonical(n) } else { Self::discrete(n) }
    }
}

/// `AudioProcessor::BusesProperties`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BusesProperties {
    pub inputs: Vec<Bus>,
    pub outputs: Vec<Bus>,
}

impl BusesProperties {
    pub fn with_input(mut self, name: impl Into<String>, channels: ChannelSet, active: bool) -> Self {
        self.inputs.push(Bus { name: name.into(), channels, active });
        self
    }

    pub fn with_output(mut self, name: impl Into<String>, channels: ChannelSet, active: bool) -> Self {
        self.outputs.push(Bus { name: name.into(), channels, active });
        self
    }
}

/// The layout of the proxy for the child's channel counts (`RemotePlugin::busesFor`).
pub fn buses_for(ins: i32, outs: i32) -> BusesProperties {
    let mut buses = BusesProperties::default();
    if ins > 0 {
        buses = buses.with_input("Input", ChannelSet::for_count(ins as usize), true);
    }
    if outs > 0 {
        buses = buses.with_output("Output", ChannelSet::for_count(outs as usize), true);
    }
    buses
}

/// LYNX's stand-in editor's show / hide state (`RemoteEditor::follow`).
#[derive(Clone, Copy, Debug, Default)]
pub struct RemoteEditorState {
    shown: bool,
}

/// What the stand-in tells the child's window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditorCommand {
    Show { owner: i64 },
    Hide,
}

impl RemoteEditorState {
    /// `showing`: the stand-in is on screen with a peer; a LYNX dialog open hides the plugin window.
    pub fn follow(&mut self, showing: bool, dialog_open: bool, owner: i64) -> Option<EditorCommand> {
        let showing = showing && !dialog_open;
        if showing == self.shown {
            return None;
        }
        self.shown = showing;
        Some(if showing { EditorCommand::Show { owner } } else { EditorCommand::Hide })
    }

    pub fn shown(&self) -> bool {
        self.shown
    }
}

pub fn show_editor_message(owner: i64, dpi_aware: bool, scale_dims: bool) -> Message {
    Message::new("showEditor").with("owner", owner).with("dpiAware", dpi_aware).with("scaleDims", scale_dims)
}

pub fn hide_editor_message() -> Message {
    Message::new("hideEditor")
}

/// The parent's proxy of one plugin in a sandbox process.
pub struct RemotePlugin {
    pub bits32: bool,
    pub pid: i32,
    pub group: String,
    pub midi_in: bool,
    pub midi_out: bool,
    pub editor: bool,
    pub tail: f64,
    params: Vec<RemoteParameter>,
    latency: AtomicI32,
    last_state: Mutex<String>,
    pending: ParamQueue,
    pending_mode: AtomicI32,
    pending_reset: AtomicI32,
    pub dpi_aware: AtomicBool,
    pub scale_editor_dimensions: AtomicBool,
    session: Option<Arc<SandboxSession>>,
}

impl std::fmt::Debug for RemotePlugin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RemotePlugin")
            .field("bits32", &self.bits32)
            .field("pid", &self.pid)
            .field("group", &self.group)
            .field("midi_in", &self.midi_in)
            .field("midi_out", &self.midi_out)
            .field("editor", &self.editor)
            .field("tail", &self.tail)
            .field("latency", &self.latency())
            .field("has_session", &self.session.is_some())
            .finish()
    }
}

impl RemotePlugin {
    /// From the child's `opened` reply.
    pub fn new(info: &Message, bits32: bool, group: impl Into<String>) -> Self {
        let params = info
            .child_with_name("params")
            .map(|list| list.children().iter().map(RemoteParameter::from_message).collect())
            .unwrap_or_default();
        Self {
            bits32,
            pid: info.get_int("pid").unwrap_or(0) as i32,
            group: group.into(),
            midi_in: info.get_bool("midiIn").unwrap_or(false),
            midi_out: info.get_bool("midiOut").unwrap_or(false),
            editor: info.get_bool("editor").unwrap_or(false),
            tail: info.get_f64("tail").unwrap_or(0.0),
            params,
            latency: AtomicI32::new(info.get_int("latency").unwrap_or(0) as i32),
            last_state: Mutex::new(info.get_str("state").unwrap_or("").to_owned()),
            pending: ParamQueue::default(),
            pending_mode: AtomicI32::new(0),
            pending_reset: AtomicI32::new(0),
            dpi_aware: AtomicBool::new(true),
            scale_editor_dimensions: AtomicBool::new(false),
            session: None,
        }
    }

    /// From the child's `opened` reply and the session it opened in: the proxy owns the session (the
    /// C++ `RemotePlugin` holds its `SandboxSession`), so its death also ends the proxy, and dropping
    /// the proxy drops the session (telling the child to close the slot). The group and the 32-bit
    /// flag are the process's, as in the C++.
    pub fn with_session(session: Arc<SandboxSession>, info: &Message) -> Self {
        let mut plugin = Self::new(info, session.owner().is_bits32(), session.owner().group().to_owned());
        plugin.session = Some(session);
        plugin
    }

    /// The session this proxy runs in; `None` when built from an `opened` reply alone (tests).
    pub fn session(&self) -> Option<&Arc<SandboxSession>> {
        self.session.as_ref()
    }

    /// `RemotePlugin::dead`: its process died (hung, exited or stopped responding).
    pub fn is_dead(&self) -> bool {
        self.session.as_ref().is_some_and(|session| session.is_dead())
    }

    /// Test hook (`hangForTest` in the C++): the child hangs on its next audio block.
    pub fn hang_for_test(&self) {
        if let Some(session) = &self.session {
            session.tell(Message::new("hang"));
        }
    }

    /// Test hook (`crashForTest` in the C++): the child process crashes.
    pub fn crash_for_test(&self) {
        if let Some(session) = &self.session {
            session.tell(Message::new("crash"));
        }
    }

    /// `setSandboxedEditorScaling` on this proxy (FL's wrapper Settings › GUI, round 190oh).
    pub fn set_editor_scaling(&self, dpi_aware: bool, scale_editor_dimensions: bool) {
        self.dpi_aware.store(dpi_aware, Ordering::Release);
        self.scale_editor_dimensions.store(scale_editor_dimensions, Ordering::Release);
    }

    /// `isBridged32` on this proxy: it runs in the 32-bit bridge.
    pub fn is_bridged32(&self) -> bool {
        self.bits32
    }

    /// `sandboxedPluginProcessId` on this proxy (0 when the child did not report one).
    pub fn process_id(&self) -> i32 {
        self.pid
    }

    pub fn params(&self) -> &[RemoteParameter] {
        &self.params
    }

    pub fn parameter(&self, index: usize) -> Option<&RemoteParameter> {
        self.params.get(index)
    }

    pub fn latency(&self) -> i32 {
        self.latency.load(Ordering::Acquire)
    }

    pub fn queue_parameter(&self, index: i32, value: f32) {
        self.pending.push(index, value);
    }

    /// A parameter set by the UI: kept locally and sent with the next block.
    pub fn set_parameter(&self, index: usize, value: f32) {
        if let Some(parameter) = self.params.get(index) {
            parameter.set_value(value);
            self.queue_parameter(index as i32, value);
        }
    }

    /// An export renders: the child takes the mode with its next block.
    pub fn set_non_realtime(&self, offline: bool) {
        self.pending_mode.store(if offline { 2 } else { 1 }, Ordering::Release);
    }

    pub fn reset(&self) {
        self.pending_reset.store(1, Ordering::Release);
    }

    /// `getStateInformation`: ask the child (10 s), keep the last state on a timeout, and decode it.
    pub fn get_state(&self, ask: impl FnOnce(Message, Duration) -> Option<Message>) -> Vec<u8> {
        if let Some(reply) = ask(Message::new("getState"), Duration::from_millis(10_000)) {
            if let Some(state) = reply.get_str("state") {
                *self.last_state.lock().unwrap_or_else(|e| e.into_inner()) = state.to_owned();
            }
        }
        let text = self.last_state.lock().unwrap_or_else(|e| e.into_inner()).clone();
        crate::base64::decode(&text).unwrap_or_default()
    }

    /// `setStateInformation`: encode, keep it, and send it to the child.
    pub fn set_state(&self, data: &[u8], ask: impl FnOnce(Message, Duration) -> Option<Message>) {
        let text = crate::base64::encode(data);
        *self.last_state.lock().unwrap_or_else(|e| e.into_inner()) = text.clone();
        ask(Message::new("setState").with("state", text), Duration::from_millis(10_000));
    }

    /// One block of `RemotePlugin::processBlock`: marshals both ways and runs the child. `run_block`
    /// is the session's handshake (its timeout is 0.5 s, or 30 s for an export); it is given the shared
    /// block because the child's side writes it (another process in the real bridge, a test's closure here).
    #[allow(clippy::too_many_arguments)]
    pub fn process_block(
        &self,
        shared: &mut SharedBlock,
        buffer: &mut AudioBuffer<'_>,
        midi: &mut Vec<Midi>,
        timed: &[TimedParam],
        transport: Option<&PositionInfo>,
        is_non_realtime: bool,
        run_block: impl FnOnce(&mut SharedBlock, i32) -> bool,
    ) -> bool {
        let frames = buffer.frames().min(MAX_FRAMES);
        let channels = buffer.channels().min(MAX_CHANNELS);
        if frames == 0 {
            buffer.clear();
            midi.clear();
            return false;
        }
        shared.frames = frames as i32;
        shared.channels = channels as i32;
        for c in 0..channels {
            shared.audio[c][..frames].copy_from_slice(buffer.channel(c));
        }
        let mut count = 0;
        for event in midi.iter() {
            if (1..=3).contains(&event.size) && count < MAX_MIDI {
                shared.midi[count] = Midi {
                    offset: event.offset.clamp(0, frames as i32 - 1),
                    size: event.size,
                    bytes: event.bytes,
                };
                count += 1;
            }
        }
        shared.midi_count = count as i32;
        shared.param_count = self.pending.drain(&mut shared.params) as i32;
        shared.param_out_count = 0;
        let mut timed_count = 0;
        for change in timed {
            if timed_count < MAX_TIMED && change.offset >= 0 && change.offset < frames as i32 {
                shared.timed[timed_count] = Param { index: change.index, value: change.value };
                shared.timed_offsets[timed_count] = change.offset;
                timed_count += 1;
                if let Some(parameter) = self.params.get(change.index.max(0) as usize) {
                    parameter.set_locally(change.value);
                }
            }
        }
        shared.timed_count = timed_count as i32;
        write_transport(&mut shared.transport, transport);
        shared.mode = self.pending_mode.swap(0, Ordering::AcqRel);
        shared.reset_first = self.pending_reset.swap(0, Ordering::AcqRel);

        if !run_block(shared, if is_non_realtime { 30_000 } else { 500 }) {
            buffer.clear();
            midi.clear();
            return false;
        }

        for c in 0..channels {
            buffer.channel_mut(c).copy_from_slice(&shared.audio[c][..frames]);
        }
        for c in channels..buffer.channels() {
            buffer.channel_mut(c).fill(0.0);
        }
        midi.clear();
        for i in 0..shared.midi_out_count.clamp(0, MAX_MIDI as i32) as usize {
            let event = shared.midi_out[i];
            if (1..=3).contains(&event.size) {
                midi.push(Midi {
                    offset: event.offset.clamp(0, frames as i32 - 1),
                    size: event.size,
                    bytes: event.bytes,
                });
            }
        }
        for i in 0..shared.param_out_count.clamp(0, MAX_PARAMS as i32) as usize {
            let change = shared.params_out[i];
            if let Some(parameter) = self.params.get(change.index.max(0) as usize) {
                parameter.set_from_worker(change.value);
            }
        }
        if shared.latency != self.latency() {
            self.latency.store(shared.latency, Ordering::Release);
        }
        true
    }
}

// The `PluginSandbox.cpp` queries on a plugin instance (`dynamic_cast<const RemotePlugin*>` there):
// here the instance is `Some` only when it is a sandbox proxy, so `None` takes the C++ not-a-proxy
// answers (false / empty / 0 / no-op).

/// `isSandboxedPlugin`.
pub fn is_sandboxed_plugin(plugin: Option<&RemotePlugin>) -> bool {
    plugin.is_some()
}

/// `sandboxGroupOf`: the proxy's group ("" for a process of its own, "32|" prefixed for the bridge).
pub fn sandbox_group_of(plugin: Option<&RemotePlugin>) -> String {
    plugin.map_or_else(String::new, |plugin| plugin.group.clone())
}

/// `isSandboxedPluginDead`.
pub fn is_sandboxed_plugin_dead(plugin: Option<&RemotePlugin>) -> bool {
    plugin.is_some_and(RemotePlugin::is_dead)
}

/// `isBridged32`.
pub fn is_bridged32(plugin: Option<&RemotePlugin>) -> bool {
    plugin.is_some_and(RemotePlugin::is_bridged32)
}

/// `sandboxedPluginProcessId`.
pub fn sandboxed_plugin_process_id(plugin: Option<&RemotePlugin>) -> i32 {
    plugin.map_or(0, RemotePlugin::process_id)
}

/// `setSandboxedEditorScaling`.
pub fn set_sandboxed_editor_scaling(plugin: Option<&RemotePlugin>, dpi_aware: bool, scale_editor_dimensions: bool) {
    if let Some(plugin) = plugin {
        plugin.set_editor_scaling(dpi_aware, scale_editor_dimensions);
    }
}

/// `hangSandboxedPluginForTest`.
pub fn hang_sandboxed_plugin_for_test(plugin: Option<&RemotePlugin>) {
    if let Some(plugin) = plugin {
        plugin.hang_for_test();
    }
}

/// `crashSandboxedPluginForTest`.
pub fn crash_sandboxed_plugin_for_test(plugin: Option<&RemotePlugin>) {
    if let Some(plugin) = plugin {
        plugin.crash_for_test();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opened() -> Message {
        let mut params = Message::new("params");
        params.append_child(
            Message::new("p")
                .with("name", "Gain")
                .with("label", "dB")
                .with("default", 0.5)
                .with("value", 0.75)
                .with("steps", 0)
                .with("discrete", false)
                .with("id", "gain"),
        );
        params.append_child(Message::new("p").with("name", "Mode").with("steps", 2).with("discrete", true).with("id", "mode"));
        Message::new("opened")
            .with("ok", true)
            .with("ins", 2)
            .with("outs", 2)
            .with("midiIn", true)
            .with("midiOut", true)
            .with("editor", true)
            .with("tail", 1.5)
            .with("latency", 64)
            .with("pid", 123)
            .with("state", crate::base64::encode(b"saved"))
            .with_child(params)
    }

    fn plugin() -> RemotePlugin {
        RemotePlugin::new(&opened(), true, "32|group")
    }

    fn rows(data: &mut [Vec<f32>]) -> Vec<&mut [f32]> {
        data.iter_mut().map(|row| row.as_mut_slice()).collect()
    }

    fn stereo(frames: usize) -> Vec<Vec<f32>> {
        let mut data = vec![vec![0.0f32; frames]; 2];
        for (c, row) in data.iter_mut().enumerate() {
            for (i, sample) in row.iter_mut().enumerate() {
                *sample = (c * 10 + i) as f32;
            }
        }
        data
    }

    #[test]
    fn the_opened_reply_becomes_the_proxy() {
        let plugin = plugin();
        assert!(plugin.bits32);
        assert_eq!(plugin.pid, 123);
        assert_eq!(plugin.group, "32|group");
        assert!(plugin.midi_in && plugin.midi_out && plugin.editor);
        assert_eq!(plugin.tail, 1.5);
        assert_eq!(plugin.latency(), 64);
        assert_eq!(plugin.params().len(), 2);
        assert_eq!(plugin.parameter(0).unwrap().name(), "Gain");
        assert_eq!(plugin.parameter(0).unwrap().default_value(), 0.5);
        assert_eq!(plugin.parameter(0).unwrap().value(), 0.75);
        assert_eq!(plugin.parameter(0).unwrap().num_steps(), 100); // JUCE's default
        assert_eq!(plugin.parameter(1).unwrap().num_steps(), 2);
        assert!(plugin.parameter(1).unwrap().is_discrete());
    }

    #[test]
    fn parameter_values_and_text() {
        let plugin = plugin();
        let gain = plugin.parameter(0).unwrap();
        gain.set_value(0.25);
        assert_eq!(gain.value(), 0.25);
        assert_eq!(gain.value_for_text("0.5"), 0.5);
        assert_eq!(gain.value_for_text(" 2 "), 1.0); // clamped
        assert_eq!(gain.value_for_text("zz"), 0.0);
        assert_eq!(gain.text(0.25), "0.250");
        plugin.set_parameter(0, 0.125);
        assert_eq!(gain.value(), 0.125);
    }

    #[test]
    fn state_asks_the_child_and_keeps_the_last_answer() {
        let plugin = plugin();
        let asked = Mutex::new(Vec::new());
        let state = plugin.get_state(|message, timeout| {
            asked.lock().unwrap().push((message.kind.clone(), timeout));
            Some(Message::new("state").with("state", crate::base64::encode(b"new")))
        });
        assert_eq!(state, b"new");
        assert_eq!(asked.lock().unwrap()[0].0, "getState");
        // a timeout: the last state is kept
        let state = plugin.get_state(|_, _| None);
        assert_eq!(state, b"new");
    }

    #[test]
    fn set_state_sends_the_encoded_state() {
        let plugin = plugin();
        let sent = Mutex::new(None);
        plugin.set_state(b"\x01\x02", |message, _| {
            *sent.lock().unwrap() = Some(message);
            None
        });
        let message = sent.lock().unwrap().take().unwrap();
        assert_eq!(message.kind, "setState");
        assert_eq!(message.get_str("state"), Some(crate::base64::encode(b"\x01\x02").as_str()));
        assert_eq!(plugin.get_state(|_, _| None), b"\x01\x02");
    }

    #[test]
    fn a_block_marshals_audio_midi_parameters_and_transport_both_ways() {
        let plugin = plugin();
        let mut shared = SharedBlock::new();
        let mut data = stereo(4);
        let mut audio = AudioBuffer::from_rows(rows(&mut data), 4);
        let mut midi = vec![Midi { offset: 1, size: 3, bytes: [0x90, 60, 100] }, Midi { offset: 0, size: 0, bytes: [0; 3] }];
        plugin.set_non_realtime(true);
        plugin.reset();
        plugin.queue_parameter(0, 0.5);
        let transport = PositionInfo { is_playing: true, bpm: Some(137.0), ..Default::default() };
        let timed = [TimedParam { index: 1, value: 0.125, offset: 2 }, TimedParam { index: 0, value: 1.0, offset: 99 }];
        let ran = plugin.process_block(&mut shared, &mut audio, &mut midi, &timed, Some(&transport), true, |shared, timeout| {
            assert_eq!(timeout, 30_000);
            // the child processes: write output audio, MIDI and a parameter
            shared.audio[0][..4].copy_from_slice(&[9.0, 8.0, 7.0, 6.0]);
            shared.midi_out_count = 1;
            shared.midi_out[0] = Midi { offset: 3, size: 2, bytes: [0x80, 60, 0] };
            shared.param_out_count = 1;
            shared.params_out[0] = Param { index: 0, value: 0.3 };
            shared.latency = 128;
            true
        });
        assert!(ran);
        assert_eq!(shared.frames, 4);
        assert_eq!(shared.channels, 2);
        assert_eq!(shared.midi_count, 1);
        assert_eq!(shared.param_count, 1);
        assert_eq!(shared.mode, 2);
        assert_eq!(shared.reset_first, 1);
        assert_eq!(shared.timed_count, 1);
        assert_eq!(shared.timed_offsets[0], 2);
        assert_eq!(shared.transport.flags & crate::shared::Transport::HAS_BPM, crate::shared::Transport::HAS_BPM);
        assert_eq!(audio.channel(0), &[9.0, 8.0, 7.0, 6.0]);
        assert_eq!(midi, vec![Midi { offset: 3, size: 2, bytes: [0x80, 60, 0] }]);
        assert_eq!(plugin.parameter(0).unwrap().value(), 0.3);
        assert_eq!(plugin.latency(), 128);
        // the second timed change was past the block: not sent
        assert_eq!(plugin.parameter(1).unwrap().value(), 0.125); // the first was applied locally
        assert_eq!(plugin.parameter(0).unwrap().value(), 0.3); // the child's output
    }

    #[test]
    fn a_block_the_child_misses_is_cleared() {
        let plugin = plugin();
        let mut shared = SharedBlock::new();
        let mut data = stereo(4);
        let mut audio = AudioBuffer::from_rows(rows(&mut data), 4);
        let mut midi = vec![Midi { offset: 0, size: 3, bytes: [0x90, 60, 100] }];
        assert!(!plugin.process_block(&mut shared, &mut audio, &mut midi, &[], None, false, |_, timeout| {
            assert_eq!(timeout, 500);
            false
        }));
        assert!(midi.is_empty());
        assert_eq!(audio.channel(0), &[0.0; 4]);
    }

    #[test]
    fn the_bus_layout_follows_the_childs_channel_counts() {
        let stereo = buses_for(2, 2);
        assert_eq!(stereo.inputs[0].channels.name(), "stereo");
        assert_eq!(stereo.outputs[0].channels.name(), "stereo");
        assert_eq!(buses_for(0, 2).inputs.len(), 0);
        assert_eq!(buses_for(16, 16).outputs[0].channels, ChannelSet::discrete(16));
        assert!(buses_for(16, 16).outputs[0].channels.name() == "discrete");
    }

    #[test]
    fn the_standin_editor_follows_visibility_and_dialogs() {
        let mut editor = RemoteEditorState::default();
        assert_eq!(editor.follow(true, false, 77), Some(EditorCommand::Show { owner: 77 }));
        assert_eq!(editor.follow(true, false, 77), None); // no change
        assert_eq!(editor.follow(true, true, 77), Some(EditorCommand::Hide)); // a dialog covers it
        assert_eq!(editor.follow(true, false, 77), Some(EditorCommand::Show { owner: 77 }));
        assert_eq!(editor.follow(false, false, 77), Some(EditorCommand::Hide));
        assert!(editor.shown() == false);
        assert_eq!(show_editor_message(1, false, true).get_bool("dpiAware"), Some(false));
        assert_eq!(hide_editor_message().kind, "hideEditor");
    }

    #[derive(Clone, Default)]
    struct RecordingLink {
        sent: Arc<Mutex<Vec<Vec<u8>>>>,
    }

    impl crate::parent::MessageLink for RecordingLink {
        fn send(&self, data: Vec<u8>) -> bool {
            self.sent.lock().unwrap().push(data);
            true
        }
    }

    #[test]
    fn a_proxy_with_a_session_answers_the_cpp_queries() {
        let link = RecordingLink::default();
        let process = Arc::new(crate::parent::SandboxProcess::new("vendor:acme", true, Box::new(link.clone())));
        let session = Arc::new(crate::parent::SandboxSession::new(
            Arc::clone(&process),
            Box::new(crate::channel::FakeDoorbells::default()),
            "LYNX-sandbox-1-1",
        ));
        let plugin = RemotePlugin::with_session(session, &opened());
        // group and the 32-bit flag are the process's (the C++ RemotePlugin constructor)
        assert_eq!(plugin.group, "vendor:acme");
        assert!(plugin.is_bridged32());
        assert_eq!(plugin.session().unwrap().slot(), 0);

        plugin.hang_for_test();
        plugin.crash_for_test();
        let sent: Vec<Message> = link.sent.lock().unwrap().iter().map(|data| Message::decode(data).unwrap()).collect();
        assert_eq!(sent.iter().filter(|m| m.kind == "hang").count(), 1);
        assert_eq!(sent.iter().find(|m| m.kind == "hang").unwrap().get_int("slot"), Some(0));
        assert_eq!(sent.iter().find(|m| m.kind == "crash").unwrap().get_int("slot"), Some(0));

        plugin.set_editor_scaling(false, true);
        assert!(!plugin.dpi_aware.load(Ordering::Acquire));
        assert!(plugin.scale_editor_dimensions.load(Ordering::Acquire));

        assert!(!plugin.is_dead());
        process.mark_dead(true);
        assert!(plugin.is_dead());

        // the free queries on the proxy, and their not-a-proxy answers on None
        assert!(is_sandboxed_plugin(Some(&plugin)));
        assert_eq!(sandbox_group_of(Some(&plugin)), "vendor:acme");
        assert!(is_sandboxed_plugin_dead(Some(&plugin)));
        assert!(is_bridged32(Some(&plugin)));
        assert_eq!(sandboxed_plugin_process_id(Some(&plugin)), 123);
        assert!(!is_sandboxed_plugin(None));
        assert_eq!(sandbox_group_of(None), "");
        assert!(!is_sandboxed_plugin_dead(None));
        assert!(!is_bridged32(None));
        assert_eq!(sandboxed_plugin_process_id(None), 0);
        set_sandboxed_editor_scaling(None, true, true); // no-op, no panic
        hang_sandboxed_plugin_for_test(None);
        crash_sandboxed_plugin_for_test(None);
    }

    #[test]
    fn a_proxy_without_a_session_is_never_dead_and_tells_nothing() {
        let plugin = plugin();
        assert!(plugin.session().is_none());
        assert!(!plugin.is_dead());
        plugin.hang_for_test(); // no session: nothing to tell, no panic
        plugin.crash_for_test();
        assert!(plugin.is_bridged32());
        assert_eq!(plugin.process_id(), 123);
    }
}

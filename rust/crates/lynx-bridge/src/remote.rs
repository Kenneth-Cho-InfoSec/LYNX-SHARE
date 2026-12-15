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

    /// `getName (maximumLength)`: the name cut to at most `maximumLength` characters (JUCE's
    /// `substring (0, maximumLength)`; the child asks with 128 when it describes the plugin).
    pub fn name_limited(&self, maximum_length: usize) -> String {
        self.name.chars().take(maximum_length).collect()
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
        // AudioProcessorParameter::getNumSteps(): AudioProcessor::getDefaultNumParameterSteps()
        // (0x7fffffff) for a parameter that does not say
        if self.steps > 0 { self.steps } else { 0x7fffffff }
    }

    pub fn is_discrete(&self) -> bool {
        self.discrete
    }

    pub fn value_for_text(&self, text: &str) -> f32 {
        // JUCE's getFloatValue(): the leading number only, 0 when there is none, then jlimit.
        juce_float_value(text).clamp(0.0, 1.0)
    }

    pub fn text(&self, value: f32) -> String {
        format!("{value:.3}")
    }
}

/// JUCE's `String::getFloatValue`: `(float) CharacterFunctions::readDoubleValue`.
fn juce_float_value(text: &str) -> f32 {
    juce_double_value(text) as f32
}

/// `CharacterFunctions::readDoubleValue` (juce_CharacterFunctions.h): leading whitespace, a sign,
/// `nan` / `inf`, then digits with at most 18 significant ones (the rest move the exponent), a
/// decimal point and an exponent; the kept text is parsed as C's `strtod` would (Rust's parser is
/// also correctly rounded). The text pointer the C++ advances is not needed by the callers here.
fn juce_double_value(text: &str) -> f64 {
    let chars: Vec<char> = text.chars().collect();
    let at = |i: usize| chars.get(i).copied().unwrap_or('\0');
    let is_space = |c: char| matches!(c, ' ' | '\t' | '\n' | '\x0b' | '\x0c' | '\r');

    let mut start = 0;
    while start < chars.len() && is_space(chars[start]) {
        start += 1;
    }
    let mut i = start;

    let mut is_negative = false;
    let mut buffer = String::new();
    let mut c = at(i);
    match c {
        '-' => {
            is_negative = true;
            buffer.push('-');
            i += 1;
            c = at(i);
        }
        '+' => {
            i += 1;
            c = at(i);
        }
        _ => {}
    }

    match c {
        'n' | 'N' => {
            if matches!(at(i + 1), 'a' | 'A') && matches!(at(i + 2), 'n' | 'N') {
                return f64::NAN;
            }
            return 0.0;
        }
        'i' | 'I' => {
            if matches!(at(i + 1), 'n' | 'N') && matches!(at(i + 2), 'f' | 'F') {
                return if is_negative { f64::NEG_INFINITY } else { f64::INFINITY };
            }
            return 0.0;
        }
        _ => {}
    }

    const MAX_SIGNIFICANT_DIGITS: usize = 17 + 1; // an additional digit for rounding
    let mut num_sig_figs = 0usize;
    let mut extra_exponent = 0i32;
    let mut decimal_point_found = false;
    let mut leading_zeros = false;

    loop {
        if at(i).is_ascii_digit() {
            let digit = at(i) as i32 - '0' as i32;
            i += 1;
            if decimal_point_found {
                if num_sig_figs >= MAX_SIGNIFICANT_DIGITS {
                    continue;
                }
            } else {
                if num_sig_figs >= MAX_SIGNIFICANT_DIGITS {
                    extra_exponent += 1;
                    continue;
                }
                if num_sig_figs == 0 && digit == 0 {
                    leading_zeros = true;
                    continue;
                }
            }
            buffer.push((b'0' + digit as u8) as char);
            num_sig_figs += 1;
        } else if !decimal_point_found && at(i) == '.' {
            i += 1;
            buffer.push('.');
            decimal_point_found = true;
        } else {
            break;
        }
    }

    if !leading_zeros && num_sig_figs == 0 {
        return 0.0;
    }

    let write_exponent_digits = |exponent: i32, out: &mut String| {
        let mut exponent = exponent;
        let mut divisor = 100;
        while divisor > 1 {
            let digit = exponent / divisor;
            out.push((b'0' + digit as u8) as char);
            exponent -= digit * divisor;
            divisor /= 10;
        }
        out.push((b'0' + exponent as u8) as char);
    };

    c = at(i);
    if c == 'e' || c == 'E' {
        buffer.push('e');
        i += 1;
        let mut parsed_exponent_is_positive = true;
        match at(i) {
            '-' => {
                parsed_exponent_is_positive = false;
                i += 1;
            }
            '+' => i += 1,
            _ => {}
        }
        let mut exponent = 0i32;
        let start_of_exponent_digits = i;
        while at(i).is_ascii_digit() {
            let digit = at(i) as i32 - '0' as i32;
            i += 1;
            if digit != 0 || exponent != 0 {
                exponent = exponent * 10 + digit;
            }
        }
        // the C++ moves its text pointer back when there were no exponent digits; the
        // buffer keeps its 'e' and gets the exponent 0, as here
        let _no_digits = i == start_of_exponent_digits;
        exponent = extra_exponent + if parsed_exponent_is_positive { exponent } else { -exponent };
        if exponent < 0 {
            if exponent < f64::MIN_10_EXP - 1 {
                return if is_negative { -0.0 } else { 0.0 };
            }
            buffer.push('-');
            exponent = -exponent;
        } else if exponent > f64::MAX_10_EXP + 1 {
            return if is_negative { f64::NEG_INFINITY } else { f64::INFINITY };
        }
        write_exponent_digits(exponent, &mut buffer);
    } else if extra_exponent > 0 {
        buffer.push('e');
        write_exponent_digits(extra_exponent, &mut buffer);
    }

    buffer.parse::<f64>().unwrap_or(0.0)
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

    /// `~RemoteEditor`: a stand-in that is showing hides the plugin's window on the way out.
    pub fn close(&mut self) -> Option<EditorCommand> {
        if self.shown {
            self.shown = false;
            Some(EditorCommand::Hide)
        } else {
            None
        }
    }
}

/// `RemoteEditor::dialogOpen`: a LYNX dialog is open when any currently modal component is a
/// top-level window (popup menus are modal too, but are not top-level: they do not hide the
/// plugin's window). The C++ scans the modal components and answers for the first top-level one.
pub fn remote_editor_dialog_open(modal_components_are_top_level: &[bool]) -> bool {
    modal_components_are_top_level.iter().any(|is_top_level| *is_top_level)
}

/// The stand-in's text (`RemoteEditor`'s label, in the default locale).
pub const REMOTE_EDITOR_TEXT: &str = "This plugin runs in a separate process: its interface opens in its own window.";
/// The stand-in's button (`RemoteEditor`'s "Show the plugin window").
pub const REMOTE_EDITOR_BUTTON_TEXT: &str = "Show the plugin window";

/// `RemoteEditor`'s size (`setSize (380, 96)`).
pub const REMOTE_EDITOR_WIDTH: i32 = 380;
pub const REMOTE_EDITOR_HEIGHT: i32 = 96;
/// `resized`: the bounds reduced by this margin on every side.
pub const REMOTE_EDITOR_MARGIN: i32 = 8;
/// `resized`: the button's strip height at the bottom, and the button's size within it.
pub const REMOTE_EDITOR_BUTTON_HEIGHT: i32 = 28;
pub const REMOTE_EDITOR_BUTTON_WIDTH: i32 = 220;

/// A rectangle in the stand-in editor (`juce::Rectangle<int>`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EditorRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// Where the stand-in's text and button go (`RemoteEditor::resized`): the bounds reduced by the
/// margin, the button in a strip at the bottom of what remains, sized `220x28` keeping the strip's
/// centre (so it overflows a narrower editor equally on both sides, as JUCE does).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RemoteEditorLayout {
    pub text: EditorRect,
    pub button: EditorRect,
}

pub fn remote_editor_layout(width: i32, height: i32) -> RemoteEditorLayout {
    let mut r = EditorRect {
        x: REMOTE_EDITOR_MARGIN,
        y: REMOTE_EDITOR_MARGIN,
        width: width - 2 * REMOTE_EDITOR_MARGIN,
        height: height - 2 * REMOTE_EDITOR_MARGIN,
    };
    // `r.removeFromBottom (28)`: the strip is the bottom 28 of `r`, and `r` keeps the rest
    let strip = EditorRect { x: r.x, y: r.y + r.height - REMOTE_EDITOR_BUTTON_HEIGHT, width: r.width, height: REMOTE_EDITOR_BUTTON_HEIGHT };
    r.height -= REMOTE_EDITOR_BUTTON_HEIGHT;
    // `withSizeKeepingCentre (220, 28)`: JUCE's centre is `x + width / 2` (truncating division)
    let button = EditorRect {
        x: strip.x + strip.width / 2 - REMOTE_EDITOR_BUTTON_WIDTH / 2,
        y: strip.y + strip.height / 2 - REMOTE_EDITOR_BUTTON_HEIGHT / 2,
        width: REMOTE_EDITOR_BUTTON_WIDTH,
        height: REMOTE_EDITOR_BUTTON_HEIGHT,
    };
    RemoteEditorLayout { text: r, button }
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
        // the C++: a dead session, no shared block or no frames clears the block and touches nothing
        if self.is_dead() || frames == 0 {
            buffer.clear();
            midi.clear();
            return false;
        }
        shared.frames = frames as i32;
        shared.channels = channels as i32;
        for c in 0..channels {
            shared.audio[c][..frames].copy_from_slice(&buffer.channel(c)[..frames]);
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
                if change.index >= 0 {
                    if let Some(parameter) = self.params.get(change.index as usize) {
                        parameter.set_locally(change.value);
                    }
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
            buffer.channel_mut(c)[..frames].copy_from_slice(&shared.audio[c][..frames]);
        }
        for c in channels..buffer.channels() {
            buffer.channel_mut(c)[..frames].fill(0.0); // buffer.clear (c, 0, frames)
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
            if change.index >= 0 {
                if let Some(parameter) = self.params.get(change.index as usize) {
                    parameter.set_from_worker(change.value);
                }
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
        assert_eq!(plugin.parameter(0).unwrap().num_steps(), 0x7fffffff); // JUCE's default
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
        // JUCE getFloatValue reads the leading number and stops: trailing text is ignored
        assert_eq!(gain.value_for_text("0.25 dB"), 0.25);
        assert_eq!(gain.value_for_text(".5"), 0.5);
        assert_eq!(gain.value_for_text("5."), 1.0); // 5, clamped
        assert_eq!(gain.value_for_text("1e-1"), 0.1);
        assert_eq!(gain.value_for_text("1e"), 1.0); // a bare exponent is not part of the number
        assert_eq!(gain.value_for_text("-0.5"), 0.0); // clamped below
        assert_eq!(gain.value_for_text("."), 0.0);
        assert_eq!(gain.value_for_text("+"), 0.0);
        // getName (maximumLength): cut in characters, as the child's 128 cap and JUCE's substring do
        let long = RemoteParameter::from_message(&Message::new("p").with("name", "é".repeat(200)));
        assert_eq!(long.name_limited(128).chars().count(), 128);
        assert_eq!(long.name_limited(0), "");
        assert_eq!(gain.name_limited(128), "Gain");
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
    fn the_standin_editor_layout_is_the_cpp_resized_geometry() {
        // RemoteEditor::resized: bounds reduced by 8, the button centred in the bottom 28 strip
        // at 220x28, the text in what is left.
        let rect = |x, y, width, height| EditorRect { x, y, width, height };
        // the editor's own size (setSize (380, 96))
        let layout = remote_editor_layout(REMOTE_EDITOR_WIDTH, REMOTE_EDITOR_HEIGHT);
        assert_eq!(layout.text, rect(8, 8, 364, 52));
        assert_eq!(layout.button, rect(80, 60, 220, 28));
        // a larger editor: the strip follows the bottom, the button stays centred in it
        let layout = remote_editor_layout(800, 300);
        assert_eq!(layout.text, rect(8, 8, 784, 256));
        assert_eq!(layout.button, rect(290, 264, 220, 28));
        // odd sizes: JUCE's centre truncates (364+1 wide reduced bounds centre at +182)
        let layout = remote_editor_layout(381, 97);
        assert_eq!(layout.text, rect(8, 8, 365, 53));
        assert_eq!(layout.button, rect(80, 61, 220, 28));
        // narrower than the button: keeping the centre overflows both sides equally
        let layout = remote_editor_layout(200, 96);
        assert_eq!(layout.text, rect(8, 8, 184, 52));
        assert_eq!(layout.button, rect(-10, 60, 220, 28));
    }

    #[test]
    fn the_standin_editor_close_hides_the_plugin_window_only_when_shown() {
        // ~RemoteEditor: `if (shown) hideWindow()`
        let mut state = RemoteEditorState::default();
        assert_eq!(state.close(), None);
        assert_eq!(state.follow(true, false, 42), Some(EditorCommand::Show { owner: 42 }));
        assert_eq!(state.close(), Some(EditorCommand::Hide));
        assert!(!state.shown());
        // already closed out: a second close hides nothing, and showing again works
        assert_eq!(state.close(), None);
        assert_eq!(state.follow(true, false, 43), Some(EditorCommand::Show { owner: 43 }));
        // dialogOpen: any modal top-level window counts, none (or only popups) does not
        assert!(!remote_editor_dialog_open(&[]));
        assert!(!remote_editor_dialog_open(&[false, false]));
        assert!(remote_editor_dialog_open(&[false, true, false]));
        assert_eq!(REMOTE_EDITOR_TEXT, "This plugin runs in a separate process: its interface opens in its own window.");
        assert_eq!(REMOTE_EDITOR_BUTTON_TEXT, "Show the plugin window");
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
    fn a_dead_session_refuses_the_block_before_it_is_written() {
        // RemotePlugin::processBlock: session->isDead() clears the buffer and the MIDI, and the child is
        // never asked
        let link = RecordingLink::default();
        let process = Arc::new(crate::parent::SandboxProcess::new("group", false, Box::new(link)));
        let session = Arc::new(crate::parent::SandboxSession::new(
            Arc::clone(&process),
            Box::new(crate::channel::FakeDoorbells::default()),
            "LYNX-sandbox-1-2",
        ));
        let plugin = RemotePlugin::with_session(session, &opened());
        process.mark_dead(true);

        let mut shared = SharedBlock::new();
        let mut data = stereo(4);
        for row in &mut data {
            row.fill(1.0);
        }
        let mut audio = AudioBuffer::from_rows(rows(&mut data), 4);
        let mut midi = vec![Midi { offset: 0, size: 3, bytes: [0x90, 60, 1] }];
        let ran = std::cell::Cell::new(false);
        assert!(!plugin.process_block(&mut shared, &mut audio, &mut midi, &[], None, false, |_, _| {
            ran.set(true);
            true
        }));
        assert!(!ran.get());
        assert!(midi.is_empty());
        assert!(data.iter().all(|row| row.iter().all(|sample| *sample == 0.0)));
        assert_eq!(shared.frames, 0); // nothing was written into the block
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

    #[test]
    fn an_empty_block_is_refused_before_the_child_runs() {
        // processBlock: frames <= 0 clears the buffer and the MIDI and returns; nothing is marshalled.
        let plugin = plugin();
        let mut shared = SharedBlock::new();
        let mut data = vec![vec![1.0f32; 0]; 2];
        let mut audio = AudioBuffer::from_rows(rows(&mut data), 0);
        let mut midi = vec![Midi { offset: 0, size: 3, bytes: [0x90, 60, 100] }];
        let mut ran = false;
        assert!(!plugin.process_block(&mut shared, &mut audio, &mut midi, &[], None, false, |_, _| {
            ran = true;
            true
        }));
        assert!(!ran);
        assert!(midi.is_empty());
        assert_eq!(shared.frames, 0);
    }

    #[test]
    fn a_block_is_clamped_to_the_shared_buffers() {
        // processBlock: min (buffer size, maxFrames / maxChannels); the channels beyond the parent's are
        // cleared afterwards.
        let plugin = plugin();
        let mut shared = SharedBlock::new();
        let frames = MAX_FRAMES + 5;
        let mut data = vec![vec![1.0f32; frames]; MAX_CHANNELS + 1];
        let mut audio = AudioBuffer::from_rows(rows(&mut data), frames);
        let mut midi = Vec::new();
        assert!(plugin.process_block(&mut shared, &mut audio, &mut midi, &[], None, false, |shared, timeout| {
            assert_eq!(timeout, 500);
            assert_eq!(shared.frames, MAX_FRAMES as i32);
            assert_eq!(shared.channels, MAX_CHANNELS as i32);
            shared.audio[0][0] = 42.0;
            true
        }));
        assert_eq!(audio.channel(0)[0], 42.0);
        assert_eq!(audio.channel(0)[MAX_FRAMES], 1.0); // past the block: not written back
        assert!(audio.channel(MAX_CHANNELS)[..MAX_FRAMES].iter().all(|sample| *sample == 0.0)); // the extra channel is cleared
        assert_eq!(audio.channel(MAX_CHANNELS)[MAX_FRAMES], 1.0); // only the block's frames (buffer.clear (c, 0, frames))
    }

    #[test]
    fn midi_and_output_indices_out_of_range_are_dropped() {
        let plugin = plugin();
        let mut shared = SharedBlock::new();
        let mut data = stereo(4);
        let mut audio = AudioBuffer::from_rows(rows(&mut data), 4);
        let mut midi = vec![
            Midi { offset: -5, size: 3, bytes: [0x90, 60, 100] }, // kept, offset clamped
            Midi { offset: 999, size: 0, bytes: [0; 3] },        // no bytes: dropped
            Midi { offset: 999, size: 4, bytes: [0; 3] },        // too long: dropped
        ];
        for _ in 0..MAX_MIDI + 2 {
            midi.push(Midi { offset: 0, size: 1, bytes: [1, 0, 0] });
        }
        assert!(plugin.process_block(&mut shared, &mut audio, &mut midi, &[], None, false, |shared, _| {
            assert_eq!(shared.midi_count, MAX_MIDI as i32);
            assert_eq!(shared.midi[0].offset, 0);
            // the child's output: bad sizes dropped, a past-the-end offset clamped, bad indices ignored
            shared.midi_out_count = 3;
            shared.midi_out[0] = Midi { offset: 1, size: 0, bytes: [0; 3] };
            shared.midi_out[1] = Midi { offset: 1, size: 4, bytes: [0; 3] };
            shared.midi_out[2] = Midi { offset: 999, size: 2, bytes: [0x80, 60, 0] };
            shared.param_out_count = 3;
            shared.params_out[0] = Param { index: -1, value: 0.9 };
            shared.params_out[1] = Param { index: 99, value: 0.8 };
            shared.params_out[2] = Param { index: 1, value: 0.4 };
            true
        }));
        assert_eq!(midi.len(), 1);
        assert_eq!(midi[0].offset, 3); // frames - 1
        assert_eq!(plugin.parameter(0).unwrap().value(), 0.75); // -1 is not parameter 0
        assert_eq!(plugin.parameter(1).unwrap().value(), 0.4);
    }

    #[test]
    fn a_timed_change_needs_a_valid_offset_and_index_for_the_local_value() {
        // processBlock: the offset must be inside the block to be sent; the local set needs a valid index
        // (the C++ copies the index to the shared block as it is).
        let plugin = plugin();
        let mut shared = SharedBlock::new();
        let mut data = stereo(4);
        let mut audio = AudioBuffer::from_rows(rows(&mut data), 4);
        let mut midi = Vec::new();
        let timed = [
            TimedParam { index: -1, value: 0.9, offset: 1 },
            TimedParam { index: 0, value: 0.4, offset: -1 },
            TimedParam { index: 0, value: 0.3, offset: 4 },
            TimedParam { index: 1, value: 0.125, offset: 3 },
        ];
        assert!(plugin.process_block(&mut shared, &mut audio, &mut midi, &timed, None, false, |_, _| true));
        assert_eq!(shared.timed_count, 2);
        assert_eq!(shared.timed[0].index, -1);
        assert_eq!(shared.timed_offsets[1], 3);
        assert_eq!(plugin.parameter(0).unwrap().value(), 0.75); // the invalid index never touched it
        assert_eq!(plugin.parameter(1).unwrap().value(), 0.125);
    }

    #[test]
    fn the_pending_mode_reset_and_parameters_apply_to_one_block_only() {
        let plugin = plugin();
        let mut shared = SharedBlock::new();
        let mut data = stereo(2);
        let mut audio = AudioBuffer::from_rows(rows(&mut data), 2);
        let mut midi = Vec::new();
        plugin.set_non_realtime(true);
        plugin.reset();
        plugin.queue_parameter(0, 0.5);
        assert!(plugin.process_block(&mut shared, &mut audio, &mut midi, &[], None, false, |shared, _| {
            assert_eq!(shared.mode, 2);
            assert_eq!(shared.reset_first, 1);
            assert_eq!(shared.param_count, 1);
            true
        }));
        // the second block takes nothing: the C++ exchanges them with 0
        assert!(plugin.process_block(&mut shared, &mut audio, &mut midi, &[], None, false, |shared, _| {
            assert_eq!(shared.mode, 0);
            assert_eq!(shared.reset_first, 0);
            assert_eq!(shared.param_count, 0);
            true
        }));
    }

    #[test]
    fn an_empty_state_is_sent_and_read_back_as_no_bytes() {
        // setStateInformation: an empty block encodes to "" and stays the last state; a timeout reads it back.
        let plugin = plugin();
        plugin.set_state(&[], |message, _| {
            assert_eq!(message.kind, "setState");
            assert_eq!(message.get_str("state"), Some(""));
            None
        });
        assert_eq!(plugin.get_state(|_, _| None), Vec::<u8>::new());
        // an answer that is not base64 decodes to no bytes
        assert_eq!(plugin.get_state(|_, _| Some(Message::new("state").with("state", "!!!!"))), Vec::<u8>::new());
    }

    #[test]
    fn text_values_follow_juce_read_double_value() {
        // CharacterFunctions::readDoubleValue: nan / inf, leading zeros, a second point, exponents
        assert_eq!(juce_float_value("0.5 dB"), 0.5);
        assert_eq!(juce_float_value("  -12x"), -12.0);
        assert_eq!(juce_float_value("00012"), 12.0);
        assert_eq!(juce_float_value(".5"), 0.5);
        assert_eq!(juce_float_value("5."), 5.0);
        assert_eq!(juce_float_value("12.34.56"), 12.34);
        assert_eq!(juce_float_value("1e+5"), 100000.0);
        assert_eq!(juce_float_value("1e"), 1.0); // the C++ keeps 'e' + 000 in its buffer
        assert_eq!(juce_float_value("1e+"), 1.0);
        assert_eq!(juce_float_value("0x10"), 0.0);
        assert_eq!(juce_float_value("x12"), 0.0);
        assert!(juce_float_value("nan").is_nan());
        assert!(juce_float_value("-NaN").is_nan());
        assert_eq!(juce_float_value("inf"), f32::INFINITY);
        assert_eq!(juce_float_value("-inf"), f32::NEG_INFINITY);
        assert_eq!(juce_float_value("+Infinity"), f32::INFINITY);
        assert_eq!(juce_float_value("1e999"), f32::INFINITY);
        assert_eq!(juce_float_value("1e-999"), 0.0);
        assert!(juce_float_value("-1e-999").is_sign_negative()); // -0.0
    }

    #[test]
    fn parameter_and_channel_set_edges_match_juce() {
        let plugin = plugin();
        let gain = plugin.parameter(0).unwrap();
        assert_eq!(gain.value_for_text("1.2.3"), 1.0); // 1.2, clamped
        assert_eq!(gain.value_for_text("0x10"), 0.0); // the number stops at x
        assert_eq!(gain.value_for_text("  +.5"), 0.5);
        assert_eq!(gain.value_for_text("1e+"), 1.0); // a bare exponent sign is not part of it
        assert_eq!(gain.value_for_text("--5"), 0.0);

        // a parameter that does not say its steps gets JUCE's default
        assert_eq!(RemoteParameter::from_message(&Message::new("p").with("steps", -5)).num_steps(), 0x7fffffff);
        assert_eq!(RemoteParameter::from_message(&Message::new("p")).id(), "");

        // setParameter on an index that does not exist: nothing kept, nothing queued
        plugin.set_parameter(99, 0.5);
        let mut shared = SharedBlock::new();
        let mut data = stereo(2);
        let mut audio = AudioBuffer::from_rows(rows(&mut data), 2);
        let mut midi = Vec::new();
        assert!(plugin.process_block(&mut shared, &mut audio, &mut midi, &[], None, false, |shared, _| {
            assert_eq!(shared.param_count, 0);
            true
        }));

        // the channel sets the proxy meets
        assert_eq!(ChannelSet::for_count(0), ChannelSet::canonical(0));
        assert_eq!(ChannelSet::for_count(0).name(), "disabled");
        assert_eq!(ChannelSet::canonical(3).name(), "LCR");
        assert_eq!(ChannelSet::for_count(8).name(), "7.1");
        assert_eq!(ChannelSet::for_count(9), ChannelSet::discrete(9));
        assert_eq!(ChannelSet::for_count(9).name(), "discrete");
        assert_eq!(ChannelSet::discrete(2).name(), "discrete");
        assert_eq!(buses_for(0, 0), BusesProperties::default());
    }
}

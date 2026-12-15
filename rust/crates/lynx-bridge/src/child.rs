//! The child side of the plugin sandbox: the message loop of `engine/SandboxWorker.cpp`.
//!
//! LYNX starts a copy of itself (or the 32-bit bridge) as `--lynx-plugin-host:<pipe>`; the child hosts one or
//! more plugins in "slots" and answers messages over the pipe: `open`, `close`, `getState`, `setState`, `hang`,
//! `showEditor`, `hideEditor`, `crash` and the editor's unused `key`s. Audio, MIDI and parameters go through
//! the shared block ([`crate::shared`]), not through these messages.
//!
//! The plugin itself is behind [`SandboxHost`]: the C++'s `sandboxhost` hooks (`open`, `prepare`,
//! `captureState`, the editor window) are implemented by LYNX with its `PluginHost` and by the 32-bit bridge
//! with its own small format set. The pipe, the message thread and the window are OS/JUCE glue.

use std::collections::BTreeMap;

use crate::message::Message;

/// JUCE's worker id of the plugin sandboxes (`engine/PluginSandbox.h` `pluginSandboxId`): the child's command
/// line is `--<id>:<pipe name>`.
pub const PLUGIN_SANDBOX_ID: &str = "lynx-plugin-host";
pub const MIN_BLOCK_SIZE: i32 = 16;
pub const MAX_BLOCK_SIZE: i32 = crate::shared::MAX_FRAMES as i32;

/// `SandboxSlot::open`'s channel count: `jmin (maxChannels, jmax (2, ins, outs))` (at least stereo,
/// at most the shared block's 32).
pub fn slot_channels(ins: i32, outs: i32) -> usize {
    (ins.max(outs).max(2) as usize).min(crate::shared::MAX_CHANNELS)
}

/// One parameter as the parent's proxy describes it (`RemoteParameter`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParamInfo {
    pub name: String,
    pub label: String,
    pub default: f64,
    pub value: f64,
    pub steps: i32,
    pub discrete: bool,
    pub id: String,
}

/// The `open` message's fields.
#[derive(Clone, Copy, Debug)]
pub struct OpenRequest<'a> {
    pub shm: &'a str,
    pub description: &'a str,
    pub sample_rate: f64,
    pub block_size: i32,
    pub state: &'a str,
}

/// The `opened` reply's fields (before the parameter list).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Opened {
    pub ins: i32,
    pub outs: i32,
    pub midi_in: bool,
    pub midi_out: bool,
    pub editor: bool,
    pub tail: f64,
    pub latency: i32,
    pub pid: i32,
    pub state: String,
    pub params: Vec<ParamInfo>,
}

/// What the child needs from the program it runs in (`engine/SandboxWorker.h` `sandboxhost`).
pub trait SandboxHost {
    type Plugin;

    /// Creates and prepares the plugin (stereo layout, rate, block size, state). `Err` is the `error`
    /// property of the failed `opened` reply.
    fn open(&mut self, request: OpenRequest<'_>) -> Result<(Self::Plugin, Opened), String>;
    /// The plugin's state as base64 (`getState`).
    fn capture_state(&mut self, plugin: &Self::Plugin) -> String;
    /// Applies a base64 state (`setState`).
    fn set_state(&mut self, plugin: &mut Self::Plugin, state: &str);
    fn has_editor(&self, plugin: &Self::Plugin) -> bool;
    /// Shows the plugin's window above `owner` (a window handle of the parent process).
    fn show_editor(&mut self, plugin: &mut Self::Plugin, owner: i64, dpi_aware: bool, scale_dims: bool);
    fn hide_editor(&mut self, plugin: &mut Self::Plugin);
}

/// What the message loop asks the program to do next.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Control {
    #[default]
    None,
    /// `crash` (a test): the caller aborts, as the C++ `std::abort()`.
    Crash,
    /// The parent's pipe is gone: the caller quits.
    Quit,
}

/// One hosted plugin.
pub struct Slot<P> {
    pub plugin: P,
    /// `hang`: sleep on the next audio block (the timeout test).
    pub hang: bool,
    pub editor_shown: bool,
    /// The audio buffer's channel count, from the opened plugin's in / out counts.
    pub channels: usize,
}

/// The child's message loop.
pub struct Worker<H: SandboxHost> {
    host: H,
    slots: BTreeMap<i32, Slot<H::Plugin>>,
    outgoing: Vec<Message>,
}

impl<H: SandboxHost> Worker<H> {
    pub fn new(host: H) -> Self {
        Self { host, slots: BTreeMap::new(), outgoing: Vec::new() }
    }

    pub fn host(&self) -> &H {
        &self.host
    }

    pub fn host_mut(&mut self) -> &mut H {
        &mut self.host
    }

    pub fn slot(&self, index: i32) -> Option<&Slot<H::Plugin>> {
        self.slots.get(&index)
    }

    /// Messages the loop sent (replies and keys), oldest first; the pipe takes them.
    pub fn take_outgoing(&mut self) -> Vec<Message> {
        std::mem::take(&mut self.outgoing)
    }

    pub fn send(&mut self, message: Message) {
        self.outgoing.push(message);
    }

    /// A reply carries its request's `seq` (and `slot`, already set by the request's fields the C++ copies
    /// through the tree) so a late answer is never taken for another request.
    pub fn reply(&mut self, request: &Message, mut answer: Message) {
        if let Some(seq) = request.get("seq") {
            answer.set("seq", seq.clone());
        }
        self.outgoing.push(answer);
    }

    /// The C++ `handleMessageFromCoordinator` + `handle`: one message from the parent.
    pub fn handle(&mut self, message: Message) -> Control {
        crate::shared::trace(&format!(
            "child: message {} slot {}",
            message.kind,
            message.get_int("slot").map_or(String::new(), |slot| slot.to_string())
        ));
        crate::entry::apply_float_mode(); // `handle` does, before any plugin call (32-bit x86 x87 word)
        let slot = message.get_int("slot").unwrap_or(0) as i32;
        match message.kind.as_str() {
            "open" => {
                let answer = self.open(&message);
                self.reply(&message, answer);
            }
            "close" => {
                self.slots.remove(&slot);
            }
            "crash" => return Control::Crash,
            _ => self.handle_slot(slot, &message),
        }
        Control::None
    }

    /// `handleConnectionLost`.
    pub fn connection_lost(&self) -> Control {
        crate::shared::trace("child: connection lost");
        Control::Quit
    }

    fn open(&mut self, message: &Message) -> Message {
        let slot = message.get_int("slot").unwrap_or(0) as i32;
        let block_size = (message.get_int("blockSize").unwrap_or(0) as i32).clamp(MIN_BLOCK_SIZE, MAX_BLOCK_SIZE);
        let request = OpenRequest {
            shm: message.get_str("shm").unwrap_or(""),
            description: message.get_str("description").unwrap_or(""),
            sample_rate: message.get_f64("sampleRate").unwrap_or(0.0),
            block_size,
            state: message.get_str("state").unwrap_or(""),
        };
        match self.host.open(request) {
            Ok((plugin, opened)) => {
                let channels = slot_channels(opened.ins, opened.outs);
                let mut answer = Message::new("opened");
                answer.set("ins", opened.ins);
                answer.set("outs", opened.outs);
                answer.set("midiIn", opened.midi_in);
                answer.set("midiOut", opened.midi_out);
                answer.set("editor", opened.editor);
                answer.set("tail", opened.tail);
                answer.set("latency", opened.latency);
                answer.set("pid", opened.pid);
                answer.set("state", opened.state);
                let mut params = Message::new("params");
                for param in opened.params {
                    params.append_child(
                        Message::new("p")
                            .with("name", param.name)
                            .with("label", param.label)
                            .with("default", param.default)
                            .with("value", param.value)
                            .with("steps", param.steps)
                            .with("discrete", param.discrete)
                            .with("id", param.id),
                    );
                }
                answer.append_child(params);
                answer.set("ok", true);
                self.slots.insert(slot, Slot { plugin, hang: false, editor_shown: false, channels });
                answer
            }
            Err(error) => Message::new("opened").with("error", error),
        }
    }

    fn handle_slot(&mut self, slot: i32, message: &Message) {
        match message.kind.as_str() {
            "getState" => {
                let state = match self.slots.get(&slot) {
                    Some(s) => Some(self.host.capture_state(&s.plugin)),
                    None => None,
                };
                let mut answer = Message::new("state");
                if let Some(state) = state {
                    answer.set("state", state);
                }
                self.reply(message, answer);
            }
            "setState" => {
                if let Some(s) = self.slots.get_mut(&slot) {
                    let state = message.get_str("state").unwrap_or("").to_owned();
                    self.host.set_state(&mut s.plugin, &state);
                }
                self.reply(message, Message::new("ok"));
            }
            "hang" => {
                if let Some(s) = self.slots.get_mut(&slot) {
                    s.hang = true;
                }
            }
            "showEditor" => {
                let owner = message.get_int("owner").unwrap_or(0);
                let dpi_aware = message.get_bool("dpiAware").unwrap_or(true);
                let scale_dims = message.get_bool("scaleDims").unwrap_or(false);
                if let Some(s) = self.slots.get_mut(&slot) {
                    if self.host.has_editor(&s.plugin) {
                        self.host.show_editor(&mut s.plugin, owner, dpi_aware, scale_dims);
                        s.editor_shown = true;
                    }
                }
            }
            "hideEditor" => {
                if let Some(s) = self.slots.get_mut(&slot) {
                    if s.editor_shown {
                        self.host.hide_editor(&mut s.plugin);
                        s.editor_shown = false;
                    }
                }
            }
            _ => {}
        }
    }
}

/// `runPluginSandboxWorker`'s first check: does this command line belong to a sandbox child?
pub fn is_worker_command_line(command_line: &str) -> bool {
    command_line.contains(PLUGIN_SANDBOX_ID)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct FakePlugin {
        state: String,
        editor: bool,
        shown: bool,
    }

    #[derive(Default)]
    struct FakeHost {
        opened: usize,
        last_show: Option<(i64, bool, bool)>,
        last_block_size: Option<i32>,
        show_count: usize,
    }

    impl SandboxHost for FakeHost {
        type Plugin = FakePlugin;

        fn open(&mut self, request: OpenRequest<'_>) -> Result<(Self::Plugin, Opened), String> {
            if request.description == "bad" {
                return Err("invalid plugin description".to_owned());
            }
            self.opened += 1;
            self.last_block_size = Some(request.block_size);
            let editor = request.description != "no-editor";
            let plugin = FakePlugin { state: request.state.to_owned(), editor, shown: false };
            Ok((
                plugin,
                Opened {
                    ins: 2,
                    outs: 2,
                    midi_in: true,
                    midi_out: false,
                    editor,
                    tail: 0.5,
                    latency: 64,
                    pid: 4242,
                    state: "initial".to_owned(),
                    params: vec![
                        ParamInfo { name: "Gain".into(), label: "dB".into(), default: 0.5, value: 0.75, steps: 0, discrete: false, id: "gain".into() },
                        ParamInfo { name: "Mode".into(), label: "".into(), default: 0.0, value: 1.0, steps: 2, discrete: true, id: "mode".into() },
                    ],
                },
            ))
        }

        fn capture_state(&mut self, plugin: &Self::Plugin) -> String {
            plugin.state.clone()
        }

        fn set_state(&mut self, plugin: &mut Self::Plugin, state: &str) {
            plugin.state = state.to_owned();
        }

        fn has_editor(&self, plugin: &Self::Plugin) -> bool {
            plugin.editor
        }

        fn show_editor(&mut self, plugin: &mut Self::Plugin, owner: i64, dpi_aware: bool, scale_dims: bool) {
            plugin.shown = true;
            self.last_show = Some((owner, dpi_aware, scale_dims));
            self.show_count += 1;
        }

        fn hide_editor(&mut self, plugin: &mut Self::Plugin) {
            plugin.shown = false;
        }
    }

    fn open_message(slot: i32, seq: i32) -> Message {
        Message::new("open")
            .with("slot", slot)
            .with("seq", seq)
            .with("shm", "LYNX-sandbox-1-1")
            .with("description", "<PLUGIN/>")
            .with("sampleRate", 48000.0)
            .with("blockSize", 100_000) // clamped to maxFrames
            .with("state", "saved")
    }

    #[test]
    fn open_replies_with_the_plugin_and_its_parameters() {
        let mut worker = Worker::new(FakeHost::default());
        assert_eq!(worker.handle(open_message(0, 7)), Control::None);
        let sent = worker.take_outgoing();
        assert_eq!(sent.len(), 1);
        let answer = &sent[0];
        assert_eq!(answer.kind, "opened");
        assert_eq!(answer.get_int("seq"), Some(7));
        assert_eq!(answer.get_bool("ok"), Some(true));
        assert_eq!(answer.get_int("ins"), Some(2));
        assert_eq!(answer.get_int("latency"), Some(64));
        assert_eq!(answer.get_int("pid"), Some(4242));
        assert_eq!(answer.get_str("state"), Some("initial"));
        let params = answer.child_with_name("params").unwrap();
        assert_eq!(params.children().len(), 2);
        assert_eq!(params.children()[0].get_str("name"), Some("Gain"));
        assert_eq!(params.children()[1].get_bool("discrete"), Some(true));
        // the block size was clamped and the saved state handed to the host
        assert_eq!(worker.host().opened, 1);
        assert_eq!(worker.slot(0).unwrap().plugin.state, "saved");
        assert_eq!(worker.slot(0).unwrap().channels, 2); // jmin (32, jmax (2, ins, outs))
    }

    #[test]
    fn the_slot_channels_are_at_least_stereo_and_at_most_the_block() {
        // SandboxSlot::open: jmin (SharedBlock::maxChannels, jmax (2, ins, outs))
        assert_eq!(slot_channels(0, 0), 2);
        assert_eq!(slot_channels(1, 1), 2);
        assert_eq!(slot_channels(16, 2), 16);
        assert_eq!(slot_channels(1, 32), 32);
        assert_eq!(slot_channels(64, 64), 32); // clamped to the shared block
        assert_eq!(slot_channels(-4, 0), 2);
    }

    #[test]
    fn a_failed_open_replies_with_the_error_and_keeps_no_slot() {
        let mut worker = Worker::new(FakeHost::default());
        let mut message = open_message(3, 1);
        message.set("description", "bad");
        worker.handle(message);
        let sent = worker.take_outgoing();
        assert_eq!(sent[0].kind, "opened");
        assert_eq!(sent[0].get_str("error"), Some("invalid plugin description"));
        assert_eq!(sent[0].get_bool("ok"), None);
        assert!(worker.slot(3).is_none());
    }

    #[test]
    fn state_get_and_set_go_through_the_host() {
        let mut worker = Worker::new(FakeHost::default());
        worker.handle(open_message(0, 1));
        worker.take_outgoing();
        worker.handle(Message::new("getState").with("slot", 0).with("seq", 2));
        let answer = worker.take_outgoing().remove(0);
        assert_eq!(answer.kind, "state");
        assert_eq!(answer.get_str("state"), Some("saved"));
        assert_eq!(answer.get_int("seq"), Some(2));
        worker.handle(Message::new("setState").with("slot", 0).with("seq", 3).with("state", "new"));
        let answer = worker.take_outgoing().remove(0);
        assert_eq!(answer.kind, "ok");
        assert_eq!(worker.slot(0).unwrap().plugin.state, "new");
    }

    #[test]
    fn a_slot_that_never_opened_still_answers_state() {
        let mut worker = Worker::new(FakeHost::default());
        worker.handle(Message::new("getState").with("slot", 9).with("seq", 1));
        worker.handle(Message::new("setState").with("slot", 9).with("seq", 2));
        let sent = worker.take_outgoing();
        assert_eq!(sent[0].kind, "state");
        assert_eq!(sent[0].get("state"), None);
        assert_eq!(sent[1].kind, "ok");
    }

    #[test]
    fn close_removes_only_its_slot() {
        let mut worker = Worker::new(FakeHost::default());
        worker.handle(open_message(0, 1));
        worker.handle(open_message(1, 2));
        worker.take_outgoing();
        worker.handle(Message::new("close").with("slot", 0));
        assert!(worker.slot(0).is_none());
        assert!(worker.slot(1).is_some());
    }

    #[test]
    fn hang_and_the_editor_reach_the_slot_and_the_host() {
        let mut worker = Worker::new(FakeHost::default());
        worker.handle(open_message(0, 1));
        worker.take_outgoing();
        worker.handle(Message::new("hang").with("slot", 0));
        assert!(worker.slot(0).unwrap().hang);
        worker.handle(
            Message::new("showEditor").with("slot", 0).with("owner", 99).with("dpiAware", false).with("scaleDims", true),
        );
        assert!(worker.slot(0).unwrap().editor_shown);
        assert_eq!(worker.host().last_show, Some((99, false, true)));
        worker.handle(Message::new("hideEditor").with("slot", 0));
        assert!(!worker.slot(0).unwrap().editor_shown);
        // hide without a shown editor does nothing (as the C++ window check)
        worker.handle(Message::new("hideEditor").with("slot", 0));
        assert!(worker.take_outgoing().is_empty());
    }

    #[test]
    fn crash_and_lost_connection_ask_the_caller_to_act() {
        let mut worker = Worker::new(FakeHost::default());
        assert_eq!(worker.handle(Message::new("crash")), Control::Crash);
        assert_eq!(worker.connection_lost(), Control::Quit);
    }

    #[test]
    fn only_the_sandbox_command_line_is_a_worker() {
        assert!(is_worker_command_line("LYNX-bridge32.exe --lynx-plugin-host:lynx_0a1b"));
        assert!(!is_worker_command_line("LYNX-bridge32.exe --scan-one VST a b"));
        assert!(!is_worker_command_line("LYNX.exe"));
        // the C++ checks `commandLine.contains (pluginSandboxId)`, not a token or a prefix
        assert!(is_worker_command_line("x --lynx-plugin-host:pipe y"));
        assert!(!is_worker_command_line("--lynx-plugin-ho:pipe"));
        assert!(!is_worker_command_line(""));
    }

    fn open_with_block(slot: i32, block_size: Option<i32>) -> Message {
        let mut message = Message::new("open").with("slot", slot).with("seq", 1).with("description", "<PLUGIN/>");
        if let Some(size) = block_size {
            message.set("blockSize", size);
        }
        message
    }

    #[test]
    fn the_block_size_is_clamped_to_the_cpp_range() {
        // SandboxSlot::open: juce::jlimit (16, SharedBlock::maxFrames, (int) message["blockSize"]).
        let mut worker = Worker::new(FakeHost::default());
        for (slot, size, expected) in [
            (0, Some(0), MIN_BLOCK_SIZE),
            (1, Some(-100), MIN_BLOCK_SIZE),
            (2, Some(MIN_BLOCK_SIZE), MIN_BLOCK_SIZE),
            (3, Some(17), 17),
            (4, Some(MAX_BLOCK_SIZE), MAX_BLOCK_SIZE),
            (5, None, MIN_BLOCK_SIZE), // a missing property reads as 0
        ] {
            worker.handle(open_with_block(slot, size));
            assert_eq!(worker.host().last_block_size, Some(expected), "block size {size:?}");
        }
    }

    #[test]
    fn a_reopen_replaces_the_slot_and_a_failed_one_keeps_it() {
        // handle(): slots[slot] = move (created) only when answer["ok"].
        let mut worker = Worker::new(FakeHost::default());
        worker.handle(open_message(0, 1));
        worker.take_outgoing();
        let mut second = open_message(0, 2);
        second.set("state", "second");
        worker.handle(second);
        assert_eq!(worker.slot(0).unwrap().plugin.state, "second");
        assert_eq!(worker.host().opened, 2);
        worker.take_outgoing();

        let mut bad = open_message(0, 3);
        bad.set("description", "bad");
        worker.handle(bad);
        assert_eq!(worker.slot(0).unwrap().plugin.state, "second"); // the failed one is destroyed
        assert_eq!(worker.host().opened, 2);
        assert_eq!(worker.take_outgoing().len(), 1); // the failed opened reply
    }

    #[test]
    fn a_missing_slot_property_is_slot_zero() {
        // handle(): (int) message.getProperty ("slot", 0).
        let mut worker = Worker::new(FakeHost::default());
        worker.handle(Message::new("open").with("seq", 1));
        assert!(worker.slot(0).is_some());
        worker.take_outgoing();
        worker.handle(Message::new("getState").with("seq", 2));
        assert_eq!(worker.take_outgoing().remove(0).kind, "state");
        worker.handle(Message::new("close"));
        assert!(worker.slot(0).is_none());
    }

    #[test]
    fn an_unknown_message_is_never_answered() {
        // handle(): an unknown type with no slot is dropped; with a slot it reaches SandboxSlot::handle,
        // which has no branch for it.
        let mut worker = Worker::new(FakeHost::default());
        worker.handle(Message::new("mystery"));
        worker.handle(Message::new("hang").with("slot", 5));
        assert!(worker.take_outgoing().is_empty());
        worker.handle(open_message(0, 1));
        worker.take_outgoing();
        worker.handle(Message::new("mystery").with("slot", 0));
        assert!(worker.take_outgoing().is_empty());
        assert!(!worker.slot(0).unwrap().hang);
    }

    #[test]
    fn the_editor_needs_one_and_uses_the_cpp_defaults() {
        // SandboxSlot::handle: showEditor only when plugin->hasEditor(); getProperty defaults are
        // owner 0, dpiAware true, scaleDims false. Flags are per slot.
        let mut worker = Worker::new(FakeHost::default());
        let mut no_editor = open_message(0, 1);
        no_editor.set("description", "no-editor");
        worker.handle(no_editor);
        worker.handle(Message::new("showEditor").with("slot", 0).with("owner", 5));
        assert!(!worker.slot(0).unwrap().editor_shown);
        assert_eq!(worker.host().last_show, None);
        assert_eq!(worker.host().show_count, 0);

        worker.handle(open_message(1, 2));
        worker.handle(Message::new("showEditor").with("slot", 1));
        assert_eq!(worker.host().last_show, Some((0, true, false)));
        assert_eq!(worker.host().show_count, 1);
        // hidden, then shown again: the host is asked again (the window is reused, the editor re-shown)
        worker.handle(Message::new("hideEditor").with("slot", 1));
        worker.handle(Message::new("showEditor").with("slot", 1).with("owner", 7));
        assert_eq!(worker.host().last_show, Some((7, true, false)));
        assert_eq!(worker.host().show_count, 2);

        worker.handle(Message::new("hang").with("slot", 0));
        assert!(worker.slot(0).unwrap().hang);
        assert!(!worker.slot(1).unwrap().hang);
        assert!(!worker.slot(0).unwrap().editor_shown);
        assert!(worker.slot(1).unwrap().editor_shown);
    }

    #[test]
    fn every_reply_carries_its_own_requests_sequence() {
        // reply(): message.setProperty ("seq", request["seq"]); a request without one gets no seq back.
        let mut worker = Worker::new(FakeHost::default());
        worker.handle(open_message(0, 10));
        worker.handle(open_message(1, 20));
        worker.handle(Message::new("getState").with("slot", 0).with("seq", 11));
        worker.handle(Message::new("getState").with("slot", 0));
        let seqs: Vec<_> = worker.take_outgoing().iter().map(|message| message.get_int("seq")).collect();
        assert_eq!(seqs, vec![Some(10), Some(20), Some(11), None]);
    }

    #[test]
    fn a_random_message_stream_keeps_the_slot_model() {
        // A model of handle(): a successful open sets the slot (replacing it), a failed open leaves it,
        // close erases it, everything else changes the map not at all.
        let mut worker = Worker::new(FakeHost::default());
        let mut model: BTreeMap<i32, String> = BTreeMap::new();
        let mut seed: u64 = 0x5eed;
        let kinds = ["open", "open", "close", "getState", "setState", "hang", "showEditor", "hideEditor", "mystery"];
        for step in 0..300 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let slot = ((seed >> 33) % 4) as i32;
            let kind = kinds[((seed >> 20) % kinds.len() as u64) as usize];
            let mut message = Message::new(kind).with("slot", slot).with("seq", step);
            if kind == "open" {
                if (seed >> 8) % 5 == 0 {
                    message.set("description", "bad");
                } else {
                    let state = format!("state-{step}");
                    message.set("state", state.clone());
                    model.insert(slot, state);
                }
            } else if kind == "setState" {
                let state = format!("set-{step}");
                message.set("state", state.clone());
                if let Some(current) = model.get_mut(&slot) {
                    *current = state; // the host applies it to the open slot only
                }
            } else if kind == "close" {
                model.remove(&slot);
            }
            worker.handle(message);
            let slots: Vec<_> = worker.slots.keys().copied().collect();
            assert_eq!(slots, model.keys().copied().collect::<Vec<_>>(), "step {step}");
            for (index, state) in &model {
                assert_eq!(&worker.slot(*index).unwrap().plugin.state, state, "step {step}");
            }
        }
    }
}

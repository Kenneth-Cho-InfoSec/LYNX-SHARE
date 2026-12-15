//! The worker process's lifecycle (`engine/SandboxWorker.cpp` `runPluginSandboxWorker` /
//! `shutdownPluginSandboxWorker`, and the bridge's `initialise` / `shutdown`): the loop that reads
//! messages from the parent, dispatches them, writes the replies, and ends when the pipe is gone.
//!
//! The C++ worker is a `juce::ChildProcessWorker`: the pipe, the message thread and the application are
//! JUCE. This module keeps what is portable: the `--<worker id>:<pipe>` command line, the receive /
//! dispatch / send loop, and what ends it (the connection lost, a `crash` request, a `quit`). A real
//! process plugs its pipe in through [`WorkerChannel`] and its message tree through [`MessageCodec`]
//! (`wire::Tree` is the C++-compatible one); [`run_worker`] is then the whole lifecycle.

use crate::wire;

/// The pipe to the parent: whole messages in and out (JUCE's child-process pipe).
pub trait WorkerChannel {
    /// The next message's bytes; `None` when the connection is lost (the parent went away).
    fn receive(&mut self) -> Option<Vec<u8>>;
    /// Writes one message; false when the pipe is gone.
    fn send(&mut self, data: Vec<u8>) -> bool;
}

/// The parent's message type and how it crosses the pipe.
pub trait MessageCodec {
    type Message;

    fn decode(&self, data: &[u8]) -> Option<Self::Message>;
    fn encode(&self, message: &Self::Message) -> Vec<u8>;
}

impl MessageCodec for () {
    type Message = wire::Tree;

    fn decode(&self, data: &[u8]) -> Option<Self::Message> {
        wire::Tree::decode(data)
    }

    fn encode(&self, message: &Self::Message) -> Vec<u8> {
        message.encode()
    }
}

/// What the worker's dispatch asks the loop to do next (the C++ `handle`'s side effects).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Control {
    #[default]
    Continue,
    /// `crash`: the caller aborts, as the C++ `std::abort()`.
    Crash,
    /// The parent's connection is gone: the caller quits.
    Quit,
}

/// Why the loop ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkerExit {
    /// The pipe closed (`handleConnectionLost`: the child quits).
    ConnectionLost,
    /// A `crash` message (the caller aborts).
    Crash,
    /// A dispatch asked to quit.
    Shutdown,
}

impl WorkerExit {
    /// Whether the process should end normally (the C++ quits; a crash aborts).
    pub fn ok(self) -> bool {
        self != WorkerExit::Crash
    }
}

/// The worker's whole message loop: receive, decode, dispatch, send the replies, until it ends.
///
/// `dispatch` gets one message and the outgoing list to fill; it returns the loop's next step. A
/// message that does not decode is dropped (the C++ `readFromData` gives an invalid tree whose type no
/// handler matches).
pub fn run_worker<C, D, F>(channel: &mut C, codec: &D, mut dispatch: F) -> WorkerExit
where
    C: WorkerChannel,
    D: MessageCodec,
    F: FnMut(D::Message, &mut Vec<D::Message>) -> Control,
{
    loop {
        let Some(data) = channel.receive() else {
            return WorkerExit::ConnectionLost;
        };
        let Some(message) = codec.decode(&data) else {
            continue;
        };
        let mut outgoing = Vec::new();
        let control = dispatch(message, &mut outgoing);
        for reply in outgoing {
            if !channel.send(codec.encode(&reply)) {
                return WorkerExit::ConnectionLost;
            }
        }
        match control {
            Control::Continue => {}
            Control::Crash => return WorkerExit::Crash,
            Control::Quit => return WorkerExit::Shutdown,
        }
    }
}

/// `SharedBlock::maxChannels` (`engine/SandboxShared.h`): the widest block a slot processes.
pub const MAX_SLOT_CHANNELS: i32 = 32;

/// `SandboxSlot::open`'s channel count (`engine/SandboxWorker.cpp`):
/// `jmin(maxChannels, jmax(2, ins, outs))` - at least stereo, at most the block's width.
pub fn slot_channels(ins: i32, outs: i32) -> i32 {
    ins.max(outs).max(2).min(MAX_SLOT_CHANNELS)
}

/// `pluginSandboxId` (`engine/PluginSandbox.h`): the sandbox child's command-line id.
pub const PLUGIN_SANDBOX_ID: &str = "lynx-plugin-host";

/// `juce::String::trim`: space and the characters from tab to carriage return (9..=13).
fn juce_trim(text: &str) -> &str {
    text.trim_matches(|c: char| c == ' ' || ('\t'..='\r').contains(&c))
}

/// The pipe of `--<id>:<pipe>`, JUCE's `ChildProcessWorker::initialiseFromCommandLine` parse:
/// the trimmed command line must start with the prefix (`getCommandLinePrefix`), and the pipe is
/// what follows it up to the first space, trimmed - a tab does not end it, and the program name
/// is not part of the string (the coordinator launches the child with this as its only argument).
/// `None` when it does not start with the prefix or the pipe is empty (JUCE then connects nothing).
pub fn worker_pipe_from_command_line(command_line: &str, worker_id: &str) -> Option<String> {
    let prefix = format!("--{worker_id}:");
    let rest = juce_trim(command_line).strip_prefix(&prefix)?;
    // fromFirstOccurrenceOf(prefix, false).upToFirstOccurrenceOf(" ").trim()
    let pipe = juce_trim(rest.split(' ').next().unwrap_or(""));
    (!pipe.is_empty()).then(|| pipe.to_owned())
}

/// `runPluginSandboxWorker`'s decision (`engine/SandboxWorker.cpp`), before any connection is made:
/// a command line without the id substring is not a worker at all; one with it makes the worker,
/// and JUCE's parse (above) failing - or the pipe refusing the connection, which is not portable
/// logic - resets it and answers false; a parsed pipe is the one to connect to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorkerEntry {
    /// No trace of the id: `commandLine.contains (pluginSandboxId)` is false.
    NotWorker,
    /// The id is there but JUCE's parse finds no pipe: the worker is made, fails to initialise,
    /// and is reset, so `runPluginSandboxWorker` still answers false.
    Malformed,
    /// Connect to this pipe (`initialiseFromCommandLine` with a 10000 ms ping timeout, LYNX's call).
    Connect(String),
}

pub fn worker_entry(command_line: &str, worker_id: &str) -> WorkerEntry {
    if !command_line.contains(worker_id) {
        return WorkerEntry::NotWorker;
    }
    match worker_pipe_from_command_line(command_line, worker_id) {
        Some(pipe) => WorkerEntry::Connect(pipe),
        None => WorkerEntry::Malformed,
    }
}

/// `launchWorkerProcess`'s pipe name (JUCE `ChildProcessCoordinator`): `"p"` plus the random
/// 64-bit id in hex (`String::toHexString` - lowercase, no padding, 0 is "0"), so the name is a
/// plain token the pipe accepts.
pub fn coordinator_pipe_name(random_id: i64) -> String {
    format!("p{:x}", random_id as u64)
}

/// The coordinator's one launch argument (`getCommandLinePrefix + pipeName`): what
/// [`worker_pipe_from_command_line`] reads back on the other side.
pub fn worker_launch_argument(worker_id: &str, pipe_name: &str) -> String {
    format!("--{worker_id}:{pipe_name}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    /// A codec of UTF-8 lines, to test the loop without the wire format.
    struct LineCodec;

    impl MessageCodec for LineCodec {
        type Message = String;

        fn decode(&self, data: &[u8]) -> Option<Self::Message> {
            String::from_utf8(data.to_vec()).ok()
        }

        fn encode(&self, message: &Self::Message) -> Vec<u8> {
            message.as_bytes().to_vec()
        }
    }

    #[derive(Default)]
    struct FakeChannel {
        incoming: VecDeque<Vec<u8>>,
        outgoing: Vec<Vec<u8>>,
        fail_send: bool,
    }

    impl WorkerChannel for FakeChannel {
        fn receive(&mut self) -> Option<Vec<u8>> {
            self.incoming.pop_front()
        }

        fn send(&mut self, data: Vec<u8>) -> bool {
            if self.fail_send {
                return false;
            }
            self.outgoing.push(data);
            true
        }
    }

    fn dispatch(message: String, outgoing: &mut Vec<String>) -> Control {
        match message.as_str() {
            "crash" => Control::Crash,
            "quit" => Control::Quit,
            other => {
                outgoing.push(format!("re: {other}"));
                Control::Continue
            }
        }
    }

    #[test]
    fn messages_are_dispatched_and_answered_until_the_pipe_closes() {
        let mut channel = FakeChannel {
            incoming: VecDeque::from(vec![b"a".to_vec(), b"b".to_vec()]),
            ..Default::default()
        };
        assert_eq!(run_worker(&mut channel, &LineCodec, dispatch), WorkerExit::ConnectionLost);
        assert_eq!(channel.outgoing, [b"re: a".to_vec(), b"re: b".to_vec()]);
        assert!(WorkerExit::ConnectionLost.ok());
    }

    #[test]
    fn a_crash_or_a_quit_ends_the_loop() {
        let mut channel = FakeChannel { incoming: VecDeque::from(vec![b"crash".to_vec(), b"a".to_vec()]), ..Default::default() };
        assert_eq!(run_worker(&mut channel, &LineCodec, dispatch), WorkerExit::Crash);
        assert!(!WorkerExit::Crash.ok());
        assert!(channel.outgoing.is_empty());
        assert_eq!(channel.incoming.len(), 1); // "a" was never read

        let mut channel = FakeChannel { incoming: VecDeque::from(vec![b"quit".to_vec()]), ..Default::default() };
        assert_eq!(run_worker(&mut channel, &LineCodec, dispatch), WorkerExit::Shutdown);
        assert!(WorkerExit::Shutdown.ok());
    }

    #[test]
    fn an_undecodable_message_is_dropped() {
        let mut channel = FakeChannel { incoming: VecDeque::from(vec![vec![0xff, 0xfe], b"x".to_vec()]), ..Default::default() };
        assert_eq!(run_worker(&mut channel, &LineCodec, dispatch), WorkerExit::ConnectionLost);
        assert_eq!(channel.outgoing, [b"re: x".to_vec()]);
    }

    #[test]
    fn a_failed_send_ends_the_loop() {
        let mut channel = FakeChannel { incoming: VecDeque::from(vec![b"a".to_vec()]), fail_send: true, ..Default::default() };
        assert_eq!(run_worker(&mut channel, &LineCodec, dispatch), WorkerExit::ConnectionLost);
    }

    #[test]
    fn a_slot_processes_at_least_stereo_and_at_most_the_block_width() {
        // SandboxSlot::open: channels = jmin(32, jmax(2, ins, outs))
        assert_eq!(slot_channels(2, 2), 2);
        assert_eq!(slot_channels(0, 0), 2);
        assert_eq!(slot_channels(1, 0), 2);
        assert_eq!(slot_channels(-3, -1), 2);
        assert_eq!(slot_channels(16, 2), 16);
        assert_eq!(slot_channels(2, 64), MAX_SLOT_CHANNELS);
        assert_eq!(slot_channels(64, 64), MAX_SLOT_CHANNELS);
    }

    #[test]
    fn several_replies_to_one_message_keep_their_order() {
        fn two(message: String, outgoing: &mut Vec<String>) -> Control {
            outgoing.push(format!("{message}-1"));
            outgoing.push(format!("{message}-2"));
            Control::Continue
        }
        let mut channel = FakeChannel { incoming: VecDeque::from(vec![b"a".to_vec(), b"b".to_vec()]), ..Default::default() };
        assert_eq!(run_worker(&mut channel, &LineCodec, two), WorkerExit::ConnectionLost);
        assert_eq!(channel.outgoing, [b"a-1".to_vec(), b"a-2".to_vec(), b"b-1".to_vec(), b"b-2".to_vec()]);
    }

    #[test]
    fn the_worker_command_line_is_juces_parse_not_a_token_search() {
        // ChildProcessWorker::initialiseFromCommandLine: the trimmed line must start with the
        // prefix; the pipe runs to the first space (a tab does not end it), then is trimmed.
        let id = "lynx-plugin-host";
        assert_eq!(worker_pipe_from_command_line("--lynx-plugin-host:first --lynx-plugin-host:second", id).as_deref(), Some("first"));
        assert_eq!(worker_pipe_from_command_line("  --lynx-plugin-host:p\t", id).as_deref(), Some("p"));
        assert_eq!(worker_pipe_from_command_line("--lynx-plugin-host:\tpipe", id).as_deref(), Some("pipe"));
        assert_eq!(worker_pipe_from_command_line("--lynx-plugin-host:a\tb", id).as_deref(), Some("a\tb"));
        // the program name is not part of the string JUCE passes: prefixed by anything, no parse
        assert_eq!(worker_pipe_from_command_line("LYNX --lynx-plugin-host:p", id), None);
        assert_eq!(worker_pipe_from_command_line("x--lynx-plugin-host:p", id), None);
        // a longer id does not start with this prefix
        assert_eq!(worker_pipe_from_command_line("--lynx-plugin-host-extra:p", id), None);
        // a space right after the colon: the pipe up to it is empty
        assert_eq!(worker_pipe_from_command_line("--lynx-plugin-host: pipe", id), None);
    }

    #[test]
    fn the_worker_entry_follows_run_plugin_sandbox_worker() {
        // SandboxWorker.cpp: contains(id) gates everything; then initialiseFromCommandLine decides
        let id = PLUGIN_SANDBOX_ID;
        assert_eq!(id, "lynx-plugin-host");
        assert_eq!(worker_entry("", id), WorkerEntry::NotWorker);
        assert_eq!(worker_entry("LYNX --scan-one VST a b", id), WorkerEntry::NotWorker);
        assert_eq!(worker_entry("--lynx-plugin-host:p0a1b", id), WorkerEntry::Connect("p0a1b".to_owned()));
        assert_eq!(worker_entry("  --lynx-plugin-host:p0a1b extra", id), WorkerEntry::Connect("p0a1b".to_owned()));
        // the id is in there, so a worker is made - but JUCE's parse finds no pipe in these
        for line in [
            "--lynx-plugin-host",
            "--lynx-plugin-host:",
            "--lynx-plugin-host: ",
            "LYNX.exe --lynx-plugin-host:p0a1b",
            "--lynx-plugin-host-extra:p0a1b",
            "\"--lynx-plugin-host:pipe name\"",
        ] {
            assert_eq!(worker_entry(line, id), WorkerEntry::Malformed, "{line}");
        }
    }

    #[test]
    fn a_slot_channel_count_saturates_at_both_ends() {
        assert_eq!(slot_channels(i32::MIN, i32::MIN), 2);
        assert_eq!(slot_channels(i32::MIN, 0), 2);
        assert_eq!(slot_channels(0, i32::MAX), MAX_SLOT_CHANNELS);
        assert_eq!(slot_channels(-100, i32::MAX), MAX_SLOT_CHANNELS);
    }

    #[test]
    fn the_coordinator_pipe_name_and_launch_argument_round_trip() {
        // launchWorkerProcess: "p" + toHexString(random.nextInt64()), launched as "--<id>:<pipe>"
        assert_eq!(coordinator_pipe_name(0), "p0");
        assert_eq!(coordinator_pipe_name(0xff), "pff");
        assert_eq!(coordinator_pipe_name(0x0a1b), "pa1b");
        assert_eq!(coordinator_pipe_name(-1), "pffffffffffffffff");
        for id in [0i64, 1, 0x0a1b, i64::MAX, -1, -0x1234_5678] {
            let pipe = coordinator_pipe_name(id);
            let argument = worker_launch_argument(PLUGIN_SANDBOX_ID, &pipe);
            assert_eq!(argument, format!("--lynx-plugin-host:{pipe}"));
            assert_eq!(worker_pipe_from_command_line(&argument, PLUGIN_SANDBOX_ID).as_deref(), Some(pipe.as_str()));
            assert_eq!(worker_entry(&argument, PLUGIN_SANDBOX_ID), WorkerEntry::Connect(pipe));
        }
    }

    #[test]
    fn the_worker_command_line_carries_the_pipe_name() {
        // the coordinator's own launch: the one argument `--<id>:p<hex>` (launchWorkerProcess)
        assert_eq!(worker_pipe_from_command_line("--lynx-plugin-host:p0a1b", "lynx-plugin-host").as_deref(), Some("p0a1b"));
        assert_eq!(worker_pipe_from_command_line("--lynx-plugin-host", "lynx-plugin-host"), None);
        assert_eq!(worker_pipe_from_command_line("--lynx-plugin-host:", "lynx-plugin-host"), None);
        assert_eq!(worker_pipe_from_command_line("--scan-one VST a b", "lynx-plugin-host"), None);
    }
}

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

/// The pipe name of `--<worker id>:<pipe>` (JUCE's `ChildProcessWorker::initialiseFromCommandLine`);
/// `None` for any other command line (a `--<id>` without ":<pipe>" is not a worker).
pub fn worker_pipe_from_command_line(command_line: &str, worker_id: &str) -> Option<String> {
    let prefix = format!("--{worker_id}:");
    for token in lynx_platform::bridge::tokenize_command_line(command_line) {
        if let Some(pipe) = token.strip_prefix(&prefix) {
            if !pipe.is_empty() {
                return Some(pipe.to_owned());
            }
        }
    }
    None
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
    fn the_worker_command_line_matches_the_exact_id_token() {
        let id = "lynx-plugin-host";
        // a longer id is not this worker, even as a prefix
        assert_eq!(worker_pipe_from_command_line("LYNX --lynx-plugin-host-extra:x --lynx-plugin-host:y", id).as_deref(), Some("y"));
        // the first matching token wins, and whitespace / tabs around the line do not matter
        assert_eq!(worker_pipe_from_command_line("--lynx-plugin-host:first --lynx-plugin-host:second", id).as_deref(), Some("first"));
        assert_eq!(worker_pipe_from_command_line("  LYNX\t--lynx-plugin-host:p\t", id).as_deref(), Some("p"));
    }

    #[test]
    fn a_slot_channel_count_saturates_at_both_ends() {
        assert_eq!(slot_channels(i32::MIN, i32::MIN), 2);
        assert_eq!(slot_channels(i32::MIN, 0), 2);
        assert_eq!(slot_channels(0, i32::MAX), MAX_SLOT_CHANNELS);
        assert_eq!(slot_channels(-100, i32::MAX), MAX_SLOT_CHANNELS);
    }

    #[test]
    fn the_worker_command_line_carries_the_pipe_name() {
        assert_eq!(worker_pipe_from_command_line("LYNX --lynx-plugin-host:lynx_0a1b", "lynx-plugin-host").as_deref(), Some("lynx_0a1b"));
        assert_eq!(worker_pipe_from_command_line("LYNX.exe \"--lynx-plugin-host:pipe name\"", "lynx-plugin-host").as_deref(), Some("pipe name"));
        assert_eq!(worker_pipe_from_command_line("LYNX --lynx-plugin-host", "lynx-plugin-host"), None);
        assert_eq!(worker_pipe_from_command_line("LYNX --lynx-plugin-host:", "lynx-plugin-host"), None);
        assert_eq!(worker_pipe_from_command_line("LYNX --scan-one VST a b", "lynx-plugin-host"), None);
    }
}

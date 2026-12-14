//! The cross-window inbox / outbox state machine of `src/ui/LynxWindows.cpp`, as pure logic over a [`Pipe`].
//!
//! The C++ runs one inbox thread per window: it waits in `poll` / `ReadFile`, appends what it reads, and hands every
//! whole line to the message thread; a stop wakes it and closes the FIFO. Sending is a non-blocking write of one line
//! (the pipe fails at once when nobody reads). The real FIFO / named pipe is the host's; [`fake::FakePipe`] drives the
//! tests.

use std::collections::VecDeque;
use std::io;

/// One garbage guard: pending bytes without a line break beyond this are not one of ours and are dropped.
pub const MAX_PENDING: usize = 4096;

/// The host side of the inbox / outbox.
pub trait Pipe {
    /// Reads into `buf`; `WouldBlock` means nothing is there now, `Ok(0)` a writer that went away.
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize>;
    /// Writes from `data`, returning how many bytes went (a short write is the pipe's buffer being full).
    fn write(&mut self, data: &[u8]) -> io::Result<usize>;
    /// Wakes a blocked read (the teardown).
    fn wake(&mut self);
}

/// Where the inbox thread is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThreadState {
    #[default]
    Running,
    /// A stop was asked for: the read was woken and no more lines are framed.
    Stopping,
    Stopped,
}

/// The inbox: frames whole lines out of what the pipe gives.
#[derive(Debug)]
pub struct Inbox {
    pending: Vec<u8>,
    state: ThreadState,
    max_pending: usize,
}

/// What one read turn gave.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InboxTurn {
    /// The whole lines, without their newline.
    pub lines: Vec<String>,
    /// Nothing more to read now (or the pipe is gone).
    pub blocked: bool,
    /// The thread has ended.
    pub stopped: bool,
}

impl Inbox {
    pub fn new() -> Self {
        Self { pending: Vec::new(), state: ThreadState::Running, max_pending: MAX_PENDING }
    }

    pub fn with_max_pending(max_pending: usize) -> Self {
        Self { max_pending, ..Self::new() }
    }

    pub fn state(&self) -> ThreadState {
        self.state
    }

    pub fn pending(&self) -> &[u8] {
        &self.pending
    }

    /// Reads what is there now and frames the lines. `buf` is the host's read buffer.
    pub fn poll(&mut self, pipe: &mut dyn Pipe, buf: &mut [u8]) -> InboxTurn {
        let mut turn = InboxTurn::default();
        if self.state != ThreadState::Running {
            turn.stopped = self.state == ThreadState::Stopped;
            turn.blocked = true;
            return turn;
        }
        loop {
            match pipe.read(buf) {
                Ok(0) => {
                    // no writer now: the FIFO stays open; wait for the next one
                    turn.blocked = true;
                    break;
                }
                Ok(n) => {
                    self.pending.extend_from_slice(&buf[..n]);
                    while let Some(end) = self.pending.iter().position(|&b| b == b'\n') {
                        let line = String::from_utf8_lossy(&self.pending[..end]).into_owned();
                        self.pending.drain(..=end);
                        turn.lines.push(line);
                    }
                    if self.pending.len() > self.max_pending {
                        self.pending.clear(); // garbage: not one of ours
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    turn.blocked = true;
                    break;
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => {
                    turn.blocked = true;
                    break;
                }
            }
        }
        turn
    }

    /// Asks the thread to stop: the pending partial line is dropped and the next read is woken.
    pub fn request_stop(&mut self, pipe: &mut dyn Pipe) {
        if self.state == ThreadState::Running {
            self.state = ThreadState::Stopping;
            self.pending.clear();
            pipe.wake();
        }
    }

    /// The thread ended (its teardown ran): the partial line goes with it.
    pub fn finish(&mut self) {
        self.state = ThreadState::Stopped;
        self.pending.clear();
    }
}

impl Default for Inbox {
    fn default() -> Self {
        Self::new()
    }
}

/// What one drain of the outbox gave.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Drain {
    pub written: usize,
    /// The pipe's buffer is full: the rest stays queued.
    pub blocked: bool,
    /// The pipe failed: the message is kept (or dropped by the caller's policy).
    pub failed: bool,
}

/// The outbox: the messages waiting to be written, in order, with room for a few under backpressure.
#[derive(Debug)]
pub struct Outbox {
    queue: VecDeque<Vec<u8>>,
    current: Vec<u8>,
    current_at: usize,
    capacity: usize,
}

impl Outbox {
    pub fn new(capacity: usize) -> Self {
        Self { queue: VecDeque::new(), current: Vec::new(), current_at: 0, capacity: capacity.max(1) }
    }

    pub fn len(&self) -> usize {
        self.queue.len() + usize::from(!self.current.is_empty())
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn is_full(&self) -> bool {
        self.len() >= self.capacity
    }

    /// Queues one message; false when the queue is full (the sender must wait or drop it).
    pub fn enqueue(&mut self, message: impl Into<Vec<u8>>) -> bool {
        if self.is_full() {
            return false;
        }
        self.queue.push_back(message.into());
        true
    }

    /// Writes as much as the pipe takes now.
    pub fn drain(&mut self, pipe: &mut dyn Pipe) -> Drain {
        let mut out = Drain::default();
        loop {
            if self.current.is_empty() {
                match self.queue.pop_front() {
                    // an empty message is already sent: never let it look like backpressure
                    Some(next) if next.is_empty() => continue,
                    Some(next) => {
                        self.current = next;
                        self.current_at = 0;
                    }
                    None => break,
                }
            }
            let rest = &self.current[self.current_at..];
            match pipe.write(rest) {
                Ok(0) => {
                    out.blocked = true;
                    break;
                }
                Ok(n) => {
                    self.current_at += n.min(rest.len());
                    out.written += n;
                    if self.current_at >= self.current.len() {
                        self.current.clear();
                        self.current_at = 0;
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    out.blocked = true;
                    break;
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => {
                    out.failed = true;
                    break;
                }
            }
        }
        out
    }
}

#[cfg(test)]
pub(crate) mod fake {
    use super::*;

    #[derive(Clone, Debug)]
    pub enum Read {
        Data(Vec<u8>),
        WouldBlock,
        Error(io::ErrorKind),
        Eof,
    }

    #[derive(Clone, Debug)]
    pub enum Write {
        All,
        Partial(usize),
        WouldBlock,
        Error,
        Kind(io::ErrorKind),
    }

    /// A pipe whose reads and writes are scripted; what it has left is `WouldBlock`.
    #[derive(Debug, Default)]
    pub struct FakePipe {
        pub reads: VecDeque<Read>,
        pub writes: VecDeque<Write>,
        pub written: Vec<u8>,
        pub wakes: usize,
    }

    impl FakePipe {
        pub fn new(reads: impl IntoIterator<Item = Read>, writes: impl IntoIterator<Item = Write>) -> Self {
            Self { reads: reads.into_iter().collect(), writes: writes.into_iter().collect(), ..Default::default() }
        }
    }

    impl Pipe for FakePipe {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            match self.reads.pop_front().unwrap_or(Read::WouldBlock) {
                Read::Data(data) => {
                    let n = data.len().min(buf.len());
                    buf[..n].copy_from_slice(&data[..n]);
                    if n < data.len() {
                        self.reads.push_front(Read::Data(data[n..].to_vec()));
                    }
                    Ok(n)
                }
                Read::WouldBlock => Err(io::Error::from(io::ErrorKind::WouldBlock)),
                Read::Error(kind) => Err(io::Error::from(kind)),
                Read::Eof => Ok(0),
            }
        }
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            match self.writes.pop_front().unwrap_or(Write::All) {
                Write::All => {
                    self.written.extend_from_slice(data);
                    Ok(data.len())
                }
                Write::Partial(n) => {
                    let n = n.min(data.len());
                    self.written.extend_from_slice(&data[..n]);
                    Ok(n)
                }
                Write::WouldBlock => Err(io::Error::from(io::ErrorKind::WouldBlock)),
                Write::Error => Err(io::Error::other("broken pipe")),
                Write::Kind(kind) => Err(io::Error::from(kind)),
            }
        }
        fn wake(&mut self) {
            self.wakes += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::{FakePipe, Read, Write};
    use super::*;

    #[test]
    fn lines_are_framed_across_reads() {
        let mut pipe = FakePipe::new(
            [Read::Data(b"activate 4 he".to_vec()), Read::Data(b"llo\nbye 4\npart".to_vec()), Read::WouldBlock],
            [],
        );
        let mut inbox = Inbox::new();
        let mut buf = [0u8; 64];
        let turn = inbox.poll(&mut pipe, &mut buf);
        assert_eq!(turn.lines, ["activate 4 hello", "bye 4"]);
        assert!(turn.blocked && !turn.stopped);
        assert_eq!(inbox.pending(), b"part");
    }

    #[test]
    fn garbage_without_a_line_break_is_dropped() {
        let mut pipe = FakePipe::new([Read::Data(vec![b'x'; MAX_PENDING + 10]), Read::WouldBlock], []);
        let mut inbox = Inbox::new();
        let mut buf = vec![0u8; MAX_PENDING + 10];
        inbox.poll(&mut pipe, &mut buf);
        assert!(inbox.pending().is_empty());
    }

    #[test]
    fn stop_wakes_and_drops_the_partial_line() {
        let mut pipe = FakePipe::new([Read::Data(b"half".to_vec()), Read::WouldBlock], []);
        let mut inbox = Inbox::new();
        let mut buf = [0u8; 16];
        inbox.poll(&mut pipe, &mut buf);
        assert_eq!(inbox.pending(), b"half");
        inbox.request_stop(&mut pipe);
        assert_eq!(pipe.wakes, 1);
        assert_eq!(inbox.state(), ThreadState::Stopping);
        assert!(inbox.pending().is_empty());
        // a woken read gives nothing more
        let turn = inbox.poll(&mut pipe, &mut buf);
        assert!(turn.blocked);
        inbox.finish();
        assert_eq!(inbox.state(), ThreadState::Stopped);
        assert!(inbox.poll(&mut pipe, &mut buf).stopped);
    }

    #[test]
    fn read_errors_and_eof_just_wait() {
        let mut pipe = FakePipe::new([Read::Eof, Read::Error(io::ErrorKind::Other)], []);
        let mut inbox = Inbox::new();
        let mut buf = [0u8; 8];
        let turn = inbox.poll(&mut pipe, &mut buf);
        assert!(turn.blocked && !turn.stopped && turn.lines.is_empty());
    }

    #[test]
    fn outbox_backpressure_and_partial_writes() {
        let mut out = Outbox::new(2);
        assert!(out.enqueue(b"one\n".to_vec()));
        assert!(out.enqueue(b"two\n".to_vec()));
        assert!(!out.enqueue(b"three\n".to_vec())); // full
        assert!(out.is_full());

        let mut pipe = FakePipe::new([], [Write::Partial(2), Write::All, Write::WouldBlock]);
        let d = out.drain(&mut pipe);
        assert_eq!(d.written, 2 + 2);
        assert!(d.blocked && !d.failed);
        assert_eq!(pipe.written, b"one\n");
        assert_eq!(out.len(), 1); // "two\n" is still queued

        let mut pipe = FakePipe::new([], [Write::All]);
        let d = out.drain(&mut pipe);
        assert_eq!(d.written, 4);
        assert_eq!(pipe.written, b"two\n");
        assert!(out.is_empty());
    }

    #[test]
    fn empty_lines_and_crlf_are_kept_as_the_cpp_keeps_them() {
        // the C++ splits at '\n' only: the '\r' stays and an empty line is still delivered
        let mut pipe = FakePipe::new([Read::Data(b"a\r\n\nb\n".to_vec()), Read::WouldBlock], []);
        let mut inbox = Inbox::new();
        let mut buf = [0u8; 16];
        assert_eq!(inbox.poll(&mut pipe, &mut buf).lines, ["a\r", "", "b"]);
    }

    #[test]
    fn invalid_utf8_is_replaced_not_dropped() {
        // juce::String::fromUTF8 hands on a replacement character, like from_utf8_lossy
        let mut pipe = FakePipe::new([Read::Data(vec![b'a', 0xff, b'\n']), Read::WouldBlock], []);
        let mut inbox = Inbox::new();
        let mut buf = [0u8; 16];
        assert_eq!(inbox.poll(&mut pipe, &mut buf).lines, ["a\u{fffd}"]);
    }

    #[test]
    fn the_pending_guard_drops_only_past_its_limit() {
        let mut pipe = FakePipe::new([Read::Data(b"abcd".to_vec()), Read::WouldBlock], []);
        let mut inbox = Inbox::with_max_pending(4);
        let mut buf = [0u8; 8];
        inbox.poll(&mut pipe, &mut buf);
        assert_eq!(inbox.pending(), b"abcd"); // exactly the limit is kept
        let mut pipe = FakePipe::new([Read::Data(b"e".to_vec()), Read::WouldBlock], []);
        inbox.poll(&mut pipe, &mut buf);
        assert!(inbox.pending().is_empty()); // one more is garbage
    }

    #[test]
    fn a_long_line_is_delivered_before_the_guard() {
        // the C++ frames every whole line first, then checks what is left
        let mut pipe = FakePipe::new([Read::Data(b"abcdef\n".to_vec()), Read::WouldBlock], []);
        let mut inbox = Inbox::with_max_pending(4);
        let mut buf = [0u8; 16];
        assert_eq!(inbox.poll(&mut pipe, &mut buf).lines, ["abcdef"]);
        assert!(inbox.pending().is_empty());
    }

    #[test]
    fn an_interrupted_read_is_retried() {
        let mut pipe = FakePipe::new(
            [Read::Error(io::ErrorKind::Interrupted), Read::Data(b"x\n".to_vec()), Read::WouldBlock],
            [],
        );
        let mut inbox = Inbox::new();
        let mut buf = [0u8; 8];
        assert_eq!(inbox.poll(&mut pipe, &mut buf).lines, ["x"]);
    }

    #[test]
    fn stop_wakes_once_and_finish_drops_the_partial_line() {
        let mut pipe = FakePipe::new([Read::Data(b"half".to_vec()), Read::WouldBlock], []);
        let mut inbox = Inbox::new();
        let mut buf = [0u8; 8];
        inbox.poll(&mut pipe, &mut buf);
        inbox.request_stop(&mut pipe);
        inbox.request_stop(&mut pipe); // already asked: no second wake
        assert_eq!(pipe.wakes, 1);
        inbox.finish();
        assert_eq!(inbox.state(), ThreadState::Stopped);
        assert!(inbox.pending().is_empty());
        inbox.request_stop(&mut pipe); // ended: nothing to wake
        assert_eq!(pipe.wakes, 1);
        assert!(inbox.poll(&mut pipe, &mut buf).stopped);
    }

    #[test]
    fn outbox_capacity_is_at_least_one() {
        let mut out = Outbox::new(0);
        assert!(out.enqueue(b"one\n".to_vec()));
        assert!(!out.enqueue(b"two\n".to_vec()));
    }

    #[test]
    fn an_empty_message_does_not_block_the_rest() {
        let mut out = Outbox::new(4);
        out.enqueue(Vec::new());
        out.enqueue(b"x\n".to_vec());
        let mut pipe = FakePipe::new([], [Write::All, Write::All]);
        let d = out.drain(&mut pipe);
        assert_eq!(d.written, 2);
        assert!(!d.blocked && !d.failed);
        assert_eq!(pipe.written, b"x\n");
        assert!(out.is_empty());
    }

    #[test]
    fn a_zero_length_write_is_backpressure() {
        let mut out = Outbox::new(2);
        out.enqueue(b"hi\n".to_vec());
        let mut pipe = FakePipe::new([], [Write::Partial(0)]);
        let d = out.drain(&mut pipe);
        assert!(d.blocked && !d.failed);
        assert_eq!(out.len(), 1);
        let mut pipe = FakePipe::new([], [Write::All]);
        assert_eq!(out.drain(&mut pipe).written, 3);
        assert!(out.is_empty());
    }

    #[test]
    fn interrupted_writes_are_retried() {
        let mut out = Outbox::new(2);
        out.enqueue(b"hi\n".to_vec());
        let mut pipe = FakePipe::new([], [Write::Kind(io::ErrorKind::Interrupted), Write::All]);
        let d = out.drain(&mut pipe);
        assert_eq!(d.written, 3);
        assert!(!d.blocked && !d.failed);
        assert_eq!(pipe.written, b"hi\n");
        assert!(out.is_empty());
    }

    #[test]
    fn short_writes_drain_the_messages_in_order() {
        let mut out = Outbox::new(4);
        out.enqueue(b"ab".to_vec());
        out.enqueue(b"cd".to_vec());
        let mut pipe =
            FakePipe::new([], [Write::Partial(1), Write::Partial(1), Write::Partial(1), Write::All]);
        let d = out.drain(&mut pipe);
        assert_eq!(d.written, 4);
        assert!(!d.blocked && !d.failed);
        assert_eq!(pipe.written, b"abcd");
        assert!(out.is_empty());
    }

    #[test]
    fn outbox_reports_a_broken_pipe_and_keeps_the_message() {
        let mut out = Outbox::new(4);
        out.enqueue(b"hello\n".to_vec());
        let mut pipe = FakePipe::new([], [Write::Error]);
        let d = out.drain(&mut pipe);
        assert!(d.failed && !d.blocked);
        assert_eq!(out.len(), 1);
        // a later drain can still send it
        let mut pipe = FakePipe::new([], [Write::All]);
        assert_eq!(out.drain(&mut pipe).written, 6);
        assert!(out.is_empty());
    }
}

//! The child-process pipe and its message thread (`juce::InterprocessConnection` /
//! `juce::ChildProcessCoordinator` in the C++).
//!
//! JUCE frames every message with an 8-byte header: a magic number and the payload size, both 32-bit
//! little-endian (`InterprocessConnection::sendMessage` / `readNextMessage`). The sandbox pipe is a
//! `ChildProcessCoordinator` / `ChildProcessWorker` connection, whose header magic is
//! `magicCoordWorkerConnectionHeader` (`0x712baf04`, `juce_ConnectedChildProcess.cpp`), not the
//! `InterprocessConnection` default. A Rust bridge that talks to a C++ LYNX writes exactly that;
//! [`PipeChannel`] does, over a real OS transport:
//! a `pipe(2)` pair on Unix (non-blocking, waited on with `poll`) and a named pipe on Windows
//! (`CreateNamedPipe` / `CreateFile`, as JUCE's Windows `NamedPipe`). The framing is portable and the
//! same tests run on every platform; only the transport differs.
//!
//! Every `unsafe` call is an OS call on an owned descriptor / handle, documented at the site. The Rust
//! runtime ignores `SIGPIPE` on Unix, so a write to a pipe whose reader is gone returns `EPIPE`
//! (`send_message` false) instead of ending the process; a host that restores the default disposition
//! must ignore it itself.

use std::io;
use std::time::{Duration, Instant};

use crate::worker::WorkerChannel;

/// `magicCoordWorkerConnectionHeader` (`juce_ConnectedChildProcess.cpp`): the header magic of a
/// `ChildProcessCoordinator` / `ChildProcessWorker` connection, which is what the sandbox pipe is
/// (`SandboxProcess` derives from the coordinator, `SandboxWorker` from the worker).
pub const MESSAGE_MAGIC: u32 = 0x712b_af04;
/// `InterprocessConnection`'s default message header magic: a plain pipe connection's, not the
/// coordinator/worker's above, so the sandbox pipe never writes it.
pub const DEFAULT_MESSAGE_MAGIC: u32 = 0xf2b4_9e2c;

/// `specialMessageSize` (`juce_ConnectedChildProcess.cpp`): the start / kill / ping control messages
/// are exactly this many bytes.
pub const SPECIAL_MESSAGE_SIZE: usize = 8;
/// `startMessage`: the coordinator sends it once the worker is connected (`handleConnectionMade`).
pub const START_MESSAGE: [u8; SPECIAL_MESSAGE_SIZE] = *b"__ipc_st";
/// `killMessage`: the coordinator sends it to end the worker (`handleConnectionLost`, the child quits).
pub const KILL_MESSAGE: [u8; SPECIAL_MESSAGE_SIZE] = *b"__ipc_k_";
/// `pingMessage`: each side sends it every second while the connection lives.
pub const PING_MESSAGE: [u8; SPECIAL_MESSAGE_SIZE] = *b"__ipc_p_";
/// `defaultTimeoutMs`: a ping timeout of 0 or less means this many milliseconds.
pub const DEFAULT_PING_TIMEOUT_MS: i32 = 8000;

/// The special message a payload is, by `MemoryBlock::matches` (an exact size and bytes match).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpecialMessage {
    Start,
    Kill,
    Ping,
}

/// `isMessageType`: `data` is exactly one of the special messages (size included).
pub fn special_message(data: &[u8]) -> Option<SpecialMessage> {
    if data == START_MESSAGE {
        Some(SpecialMessage::Start)
    } else if data == KILL_MESSAGE {
        Some(SpecialMessage::Kill)
    } else if data == PING_MESSAGE {
        Some(SpecialMessage::Ping)
    } else {
        None
    }
}

/// The ping timeout both `Connection` constructors use: `timeoutMs <= 0 ? defaultTimeoutMs : timeoutMs`.
/// LYNX passes 10000 on both sides.
pub fn effective_ping_timeout_ms(timeout_ms: i32) -> i32 {
    if timeout_ms <= 0 { DEFAULT_PING_TIMEOUT_MS } else { timeout_ms }
}

/// `ChildProcessPingThread`'s countdown, without the thread: it starts at `timeout/1000 + 1`, every
/// message from the peer resets it ([`Self::ping_received`], the first thing both `messageReceived`
/// overrides do), and each one-second tick decrements it first - reaching 0 declares the peer dead
/// before that tick's ping is sent, as `run()` does. A tick that should send but whose send fails is
/// dead too, in the caller, exactly as the `|| !sendPingMessage(...)` in `run()`.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct PingCountdown {
    timeout_ms: i32,
    countdown: i32,
}

impl PingCountdown {
    /// The constructor's `pingReceived()`: a fresh countdown for `timeout_ms` (defaulted above).
    pub fn new(timeout_ms: i32) -> Self {
        let mut ping = Self { timeout_ms: effective_ping_timeout_ms(timeout_ms), countdown: 0 };
        ping.ping_received();
        ping
    }

    /// The effective timeout in milliseconds.
    pub fn timeout_ms(&self) -> i32 {
        self.timeout_ms
    }

    /// Seconds left before the peer is declared dead.
    pub fn countdown(&self) -> i32 {
        self.countdown
    }

    pub fn ping_received(&mut self) {
        self.countdown = self.timeout_ms / 1000 + 1;
    }

    /// One tick of `run()`: true when this tick's ping should be sent, false when the countdown ran
    /// out and the connection is lost (no ping goes out on that tick).
    pub fn tick(&mut self) -> bool {
        self.countdown -= 1;
        self.countdown > 0
    }
}
/// The magic and the size, little-endian.
pub const HEADER_BYTES: usize = 8;
/// The largest payload accepted (a hostile or corrupt length is refused).
pub const MAX_MESSAGE: usize = 64 * 1024 * 1024;

/// Frames one message the JUCE way: [`MESSAGE_MAGIC`], the payload size, the payload (both
/// little-endian); `None` when the payload is over [`MAX_MESSAGE`].
pub fn encode_frame(data: &[u8]) -> Option<Vec<u8>> {
    if data.len() > MAX_MESSAGE {
        return None;
    }
    let mut frame = Vec::with_capacity(HEADER_BYTES + data.len());
    frame.extend_from_slice(&MESSAGE_MAGIC.to_le_bytes());
    frame.extend_from_slice(&(data.len() as u32).to_le_bytes());
    frame.extend_from_slice(data);
    Some(frame)
}

/// A corrupt frame header: JUCE's `readNextMessage` gives up on the connection the same way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameError {
    BadMagic(u32),
    Oversized(u32),
}

/// The portable half of the pipe: bytes in, whole messages out. [`PipeChannel`] feeds it from the OS
/// transport; the tests feed it directly, so the framing is exercised on every platform (the macOS
/// and Windows transports included) without needing that platform's pipe.
#[derive(Default)]
pub struct FrameDecoder {
    buffer: Vec<u8>,
}

impl FrameDecoder {
    pub fn push(&mut self, data: &[u8]) {
        self.buffer.extend_from_slice(data);
    }

    /// The next whole message; `Ok(None)` while a header or payload is still incomplete. Empty
    /// messages are skipped, as JUCE only delivers non-empty ones.
    pub fn next_message(&mut self) -> Result<Option<Vec<u8>>, FrameError> {
        loop {
            if self.buffer.len() < HEADER_BYTES {
                return Ok(None);
            }
            let magic = u32::from_le_bytes(self.buffer[0..4].try_into().unwrap());
            let size = u32::from_le_bytes(self.buffer[4..8].try_into().unwrap());
            if magic != MESSAGE_MAGIC {
                return Err(FrameError::BadMagic(magic));
            }
            if size as usize > MAX_MESSAGE {
                return Err(FrameError::Oversized(size));
            }
            let total = HEADER_BYTES + size as usize;
            if self.buffer.len() < total {
                return Ok(None);
            }
            let message: Vec<u8> = self.buffer.drain(..total).skip(HEADER_BYTES).collect();
            if !message.is_empty() {
                return Ok(Some(message));
            }
        }
    }

    /// Bytes buffered towards the next message.
    pub fn buffered(&self) -> usize {
        self.buffer.len()
    }
}

/// One message from the coordinator to the worker, classified as JUCE's worker `Connection` does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorkerInbound {
    Message(Vec<u8>),
    Ping,
    Start,
    Kill,
    End,
}

/// One message from the worker to the coordinator, classified as JUCE's coordinator `Connection` does:
/// only the ping is held back from the owner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CoordinatorInbound {
    Message(Vec<u8>),
    Ping,
    End,
}

/// One end of a message pipe.
pub struct PipeChannel {
    imp: imp::Transport,
    decoder: FrameDecoder,
}

/// What one transport read returned.
enum Read {
    Data(usize),
    Nothing,
    End,
}

/// What one transport write returned.
enum Write {
    Written(usize),
    Nothing,
    End,
}

impl PipeChannel {
    /// The two ends of a pipe pair.
    pub fn pair() -> io::Result<(Self, Self)> {
        let (a, b) = imp::Transport::pair()?;
        Ok((Self { imp: a, decoder: FrameDecoder::default() }, Self { imp: b, decoder: FrameDecoder::default() }))
    }

    /// The parent end of a named pipe: creates the pipe under `name` (`--<id>:<pipe>`'s pipe, JUCE's
    /// `ChildProcessCoordinator` side). Unix: the two FIFOs in the temp folder; Windows:
    /// `\\.\pipe\<name>`. Call it before launching the child; a leftover of a crashed parent is
    /// replaced. The name must be a plain token (no path separators).
    pub fn create_named(name: &str) -> io::Result<Self> {
        check_pipe_name(name)?;
        Ok(Self { imp: imp::Transport::create_named(name)?, decoder: FrameDecoder::default() })
    }

    /// The child end of the named pipe the parent created ([`PipeChannel::create_named`]): waits
    /// briefly for the parent's pipe to appear, as JUCE's worker does.
    pub fn open_named(name: &str) -> io::Result<Self> {
        check_pipe_name(name)?;
        Ok(Self { imp: imp::Transport::open_named(name)?, decoder: FrameDecoder::default() })
    }

    /// `InterprocessConnection::sendMessage`: the magic, the size, the payload; false when the pipe is
    /// gone.
    pub fn send_message(&mut self, data: &[u8]) -> bool {
        match encode_frame(data) {
            Some(frame) => self.write_all(&frame),
            None => false,
        }
    }

    /// The next message, waiting up to `timeout_ms` (-1: forever); `None` on a timeout, the end of the
    /// pipe, or a corrupt header.
    pub fn receive_timeout(&mut self, timeout_ms: i32) -> Option<Vec<u8>> {
        let deadline = (timeout_ms >= 0).then(|| Instant::now() + Duration::from_millis(timeout_ms as u64));
        loop {
            match self.decoder.next_message() {
                Ok(Some(message)) => return Some(message),
                Ok(None) => {}
                Err(_) => return None,
            }
            if !self.fill_more(deadline) {
                return None;
            }
        }
    }

    /// The next message, blocking.
    pub fn receive(&mut self) -> Option<Vec<u8>> {
        self.receive_timeout(-1)
    }

    /// The worker side of a coordinator connection (`ChildProcessWorker::Connection::messageReceived`):
    /// a ping only resets the peer-liveness countdown, a kill ends the worker (`handleConnectionLost`:
    /// the child quits), the coordinator's one start message is `handleConnectionMade`, and anything
    /// else is a message for the worker. `End` is a timeout or the peer going away. The caller resets
    /// its [`PingCountdown`] on every event but `End`, as JUCE does on every message.
    pub fn receive_worker(&mut self, timeout_ms: i32) -> WorkerInbound {
        match self.receive_timeout(timeout_ms) {
            None => WorkerInbound::End,
            Some(data) => match special_message(&data) {
                Some(SpecialMessage::Ping) => WorkerInbound::Ping,
                Some(SpecialMessage::Kill) => WorkerInbound::Kill,
                Some(SpecialMessage::Start) => WorkerInbound::Start,
                None => WorkerInbound::Message(data),
            },
        }
    }

    /// The coordinator side (`ChildProcessCoordinator::Connection::messageReceived`): a ping only
    /// resets the countdown and is never delivered; everything else - the kill and start bytes too,
    /// should a worker ever send them - is a message for the coordinator.
    pub fn receive_coordinator(&mut self, timeout_ms: i32) -> CoordinatorInbound {
        match self.receive_timeout(timeout_ms) {
            None => CoordinatorInbound::End,
            Some(data) if special_message(&data) == Some(SpecialMessage::Ping) => CoordinatorInbound::Ping,
            Some(data) => CoordinatorInbound::Message(data),
        }
    }

    /// Closes the transport.
    pub fn close(&mut self) {
        self.imp.close();
    }

    /// Reads one chunk more into the decoder; false on a timeout or the end of the pipe.
    fn fill_more(&mut self, deadline: Option<Instant>) -> bool {
        if !self.imp.wait_readable(deadline) {
            return false;
        }
        let mut chunk = [0u8; 8192];
        match self.imp.read(&mut chunk) {
            Read::Data(n) => {
                self.decoder.push(&chunk[..n]);
                true
            }
            Read::Nothing => true,
            Read::End => false,
        }
    }


    fn write_all(&mut self, mut data: &[u8]) -> bool {
        while !data.is_empty() {
            if !self.imp.wait_writable(None) {
                return false;
            }
            match self.imp.write(data) {
                Write::Written(n) => data = &data[n..],
                Write::Nothing => continue,
                Write::End => return false, // the reader is gone
            }
        }
        true
    }
}

/// A pipe name is a plain token: the Unix FIFOs live under it in the temp folder, the Windows pipe
/// under `\\.\pipe\`, so no separators (or a NUL) may slip a path in.
fn check_pipe_name(name: &str) -> io::Result<()> {
    if !name.is_empty() && !name.bytes().any(|b| matches!(b, b'/' | b'\\' | 0)) {
        Ok(())
    } else {
        Err(io::Error::new(io::ErrorKind::InvalidInput, "a pipe name is a plain token"))
    }
}

impl WorkerChannel for PipeChannel {
    fn receive(&mut self) -> Option<Vec<u8>> {
        self.receive()
    }

    fn send(&mut self, data: Vec<u8>) -> bool {
        self.send_message(&data)
    }
}

impl Drop for PipeChannel {
    fn drop(&mut self) {
        self.close();
    }
}

// ---------------------------------------------------------------------------------------------------
// Unix: a pipe(2) pair, poll for the timeout.

#[cfg(unix)]
mod imp {
    use super::{Read, Write};
    use std::io;
    use std::os::fd::RawFd;
    use std::time::Instant;

    pub struct Transport {
        read: RawFd,
        /// The write end, opened on the first write for a named pipe: a FIFO's write end can only
        /// open once the other side reads, and keeping it `O_RDWR` would hide the peer's close.
        write: Option<RawFd>,
        write_path: Option<std::path::PathBuf>,
        /// The FIFOs a `create_named` made: removed when this end closes (the parent's job, as with
        /// the shared-memory names).
        cleanup: Vec<std::path::PathBuf>,
    }

    impl Transport {
        pub fn pair() -> io::Result<(Self, Self)> {
            let (a_read, b_write) = make_pipe()?;
            let (b_read, a_write) = match make_pipe() {
                Ok(ends) => ends,
                Err(error) => {
                    // SAFETY: both descriptors are ours and open
                    unsafe {
                        libc::close(a_read);
                        libc::close(b_write);
                    }
                    return Err(error);
                }
            };
            let bare = |read, write| Self { read, write: Some(write), write_path: None, cleanup: Vec::new() };
            Ok((bare(a_read, a_write), bare(b_read, b_write)))
        }

        /// The two FIFOs of a named pipe: one per direction, in the temp folder (JUCE leaves the
        /// naming to the OS on Windows; on Unix a pipe is a FIFO, and one FIFO cannot carry both
        /// directions reliably).
        fn fifo_paths(name: &str) -> (std::path::PathBuf, std::path::PathBuf) {
            let dir = std::env::temp_dir();
            (dir.join(format!("{name}-to-worker")), dir.join(format!("{name}-from-worker")))
        }

        fn open_fifo(path: &std::path::Path, write: bool) -> io::Result<RawFd> {
            let name = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
            // SAFETY: our path. One direction per end (O_RDONLY / O_WRONLY): the read end then sees
            // the peer's close as EOF, which O_RDWR would hide. O_NONBLOCK so opening waits for
            // nothing, O_CLOEXEC so a child cannot inherit it.
            let access = if write { libc::O_WRONLY } else { libc::O_RDONLY };
            let fd = unsafe { libc::open(name.as_ptr(), access | libc::O_NONBLOCK | libc::O_CLOEXEC) };
            if fd < 0 { Err(io::Error::last_os_error()) } else { Ok(fd) }
        }

        pub fn create_named(name: &str) -> io::Result<Self> {
            let (to_worker, from_worker) = Self::fifo_paths(name);
            for fifo in [&to_worker, &from_worker] {
                let _ = std::fs::remove_file(fifo); // a crashed parent's leftover
                let path = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
                // SAFETY: mkfifo of our path
                if unsafe { libc::mkfifo(path.as_ptr(), 0o600) } != 0 {
                    return Err(io::Error::last_os_error());
                }
            }
            let built = (|| {
                // the parent reads the child's replies and writes its requests; the write end opens
                // when the child does (a FIFO's write end needs a reader)
                Ok(Self {
                    read: Self::open_fifo(&from_worker, false)?,
                    write: None,
                    write_path: Some(to_worker.clone()),
                    cleanup: vec![to_worker.clone(), from_worker.clone()],
                })
            })();
            match built {
                Ok(transport) => Ok(transport),
                Err(error) => {
                    let _ = std::fs::remove_file(&to_worker);
                    let _ = std::fs::remove_file(&from_worker);
                    Err(error)
                }
            }
        }

        pub fn open_named(name: &str) -> io::Result<Self> {
            let (to_worker, from_worker) = Self::fifo_paths(name);
            // the parent creates the FIFOs as it launches this process; wait briefly for them
            let deadline = Instant::now() + std::time::Duration::from_secs(5);
            loop {
                match (Self::open_fifo(&to_worker, false), Self::open_fifo(&from_worker, true)) {
                    (Ok(read), Ok(write)) => {
                        return Ok(Self { read, write: Some(write), write_path: None, cleanup: Vec::new() })
                    }
                    (read, write) => {
                        // SAFETY: whichever descriptor opened is ours
                        unsafe {
                            if let Ok(fd) = read {
                                libc::close(fd);
                            }
                            if let Ok(fd) = write {
                                libc::close(fd);
                            }
                        }
                        if Instant::now() >= deadline {
                            return Err(io::Error::last_os_error());
                        }
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                }
            }
        }

        /// Opens the write end of a named pipe once its reader exists (5 s, as the child's wait).
        fn ensure_write(&mut self) -> Option<RawFd> {
            if let Some(fd) = self.write {
                return Some(fd);
            }
            let path = self.write_path.as_ref()?;
            let deadline = Instant::now() + std::time::Duration::from_secs(5);
            loop {
                match Self::open_fifo(path, true) {
                    Ok(fd) => {
                        self.write = Some(fd);
                        return Some(fd);
                    }
                    Err(_) if Instant::now() < deadline => std::thread::sleep(std::time::Duration::from_millis(5)),
                    Err(_) => return None,
                }
            }
        }

        pub fn wait_readable(&self, deadline: Option<Instant>) -> bool {
            wait(self.read, libc::POLLIN, deadline)
        }

        pub fn wait_writable(&mut self, deadline: Option<Instant>) -> bool {
            match self.ensure_write() {
                Some(fd) => wait(fd, libc::POLLOUT, deadline),
                None => false,
            }
        }

        pub fn read(&mut self, out: &mut [u8]) -> Read {
            // SAFETY: a read into our buffer from our descriptor
            let n = unsafe { libc::read(self.read, out.as_mut_ptr() as *mut libc::c_void, out.len()) };
            if n > 0 {
                return Read::Data(n as usize);
            }
            if n == 0 {
                return Read::End;
            }
            match io::Error::last_os_error().raw_os_error() {
                Some(libc::EINTR) | Some(libc::EAGAIN) => Read::Nothing,
                _ => Read::End,
            }
        }

        pub fn write(&mut self, data: &[u8]) -> Write {
            let Some(write) = self.ensure_write() else {
                return Write::Nothing;
            };
            // SAFETY: a write of our bytes to our descriptor
            let n = unsafe { libc::write(write, data.as_ptr() as *const libc::c_void, data.len()) };
            if n > 0 {
                return Write::Written(n as usize);
            }
            match io::Error::last_os_error().raw_os_error() {
                Some(libc::EINTR) | Some(libc::EAGAIN) => Write::Nothing,
                _ => Write::End, // EPIPE: the reader is gone
            }
        }

        pub fn close(&mut self) {
            if self.read >= 0 {
                // SAFETY: the descriptor is ours and open
                unsafe { libc::close(self.read) };
                self.read = -1;
            }
            if let Some(fd) = self.write.take() {
                if fd >= 0 {
                    // SAFETY: the descriptor is ours and open
                    unsafe { libc::close(fd) };
                }
            }
            for fifo in std::mem::take(&mut self.cleanup) {
                let _ = std::fs::remove_file(fifo);
            }
        }
    }

    fn make_pipe() -> io::Result<(RawFd, RawFd)> {
        let mut fds = [0; 2];
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        {
            // SAFETY: pipe2 fills two descriptors of ours
            if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC | libc::O_NONBLOCK) } != 0 {
                return Err(io::Error::last_os_error());
            }
        }
        #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
        {
            // SAFETY: pipe fills two descriptors of ours
            if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
                return Err(io::Error::last_os_error());
            }
            for fd in fds {
                // SAFETY: our descriptors; the flags are the ones pipe2 would set
                unsafe {
                    let flags = libc::fcntl(fd, libc::F_GETFL);
                    libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK);
                    libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
                }
            }
        }
        Ok((fds[0], fds[1]))
    }

    /// Waits for `events` on `fd` until `deadline` (`None`: forever); false on a timeout or an error.
    fn wait(fd: RawFd, events: i16, deadline: Option<Instant>) -> bool {
        loop {
            let timeout = match deadline {
                Some(deadline) => {
                    let left = deadline.saturating_duration_since(Instant::now());
                    left.as_millis().min(i32::MAX as u128) as i32
                }
                None => -1,
            };
            let mut pollfd = libc::pollfd { fd, events, revents: 0 };
            // SAFETY: one pollfd of ours
            let n = unsafe { libc::poll(&mut pollfd, 1, timeout) };
            if n > 0 {
                return true;
            }
            if n == 0 {
                return false;
            }
            if io::Error::last_os_error().raw_os_error() != Some(libc::EINTR) {
                return false;
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------------
// Windows: a named pipe, as JUCE's Windows NamedPipe (CreateNamedPipe / CreateFile).

#[cfg(windows)]
mod imp {
    use super::{Read, Write};
    use std::ffi::c_void;
    use std::io;
    use std::ptr;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::Instant;

    pub type Handle = *mut c_void;
    const INVALID_HANDLE_VALUE: Handle = -1isize as Handle;
    const PIPE_ACCESS_DUPLEX: u32 = 0x0000_0003;
    const FILE_FLAG_FIRST_PIPE_INSTANCE: u32 = 0x0008_0000;
    const PIPE_TYPE_BYTE: u32 = 0x0000_0000;
    const PIPE_READMODE_BYTE: u32 = 0x0000_0000;
    const PIPE_WAIT: u32 = 0x0000_0000;
    const GENERIC_READ: u32 = 0x8000_0000;
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const OPEN_EXISTING: u32 = 3;
    const PIPE_BUFFER: u32 = 64 * 1024;

    // kernel32, as juce_win32_NamedPipe.cpp calls them
    unsafe extern "system" {
        fn CreateNamedPipeW(
            name: *const u16,
            open_mode: u32,
            pipe_mode: u32,
            max_instances: u32,
            out_buffer: u32,
            in_buffer: u32,
            timeout: u32,
            security: *mut c_void,
        ) -> Handle;
        fn ConnectNamedPipe(pipe: Handle, overlapped: *mut c_void) -> i32;
        fn CreateFileW(
            name: *const u16,
            access: u32,
            share: u32,
            security: *mut c_void,
            disposition: u32,
            flags: u32,
            template: Handle,
        ) -> Handle;
        fn ReadFile(file: Handle, buffer: *mut c_void, bytes: u32, read: *mut u32, overlapped: *mut c_void) -> i32;
        fn WriteFile(file: Handle, buffer: *const c_void, bytes: u32, written: *mut u32, overlapped: *mut c_void) -> i32;
        fn PeekNamedPipe(
            pipe: Handle,
            buffer: *mut c_void,
            size: u32,
            read: *mut u32,
            available: *mut u32,
            left: *mut u32,
        ) -> i32;
        fn WaitNamedPipeW(name: *const u16, milliseconds: u32) -> i32;
        fn CloseHandle(handle: Handle) -> i32;
        fn Sleep(ms: u32);
    }

    pub struct Transport {
        handle: Handle,
        /// `create_named` only creates the pipe; the blocking `ConnectNamedPipe` runs here and is
        /// joined on first use, so the parent can launch the child before anyone connects (shortcut:
        /// a thread per connection, upgrade to an overlapped event wait if connections multiply).
        connect: Option<std::thread::JoinHandle<()>>,
    }

    // SAFETY: a named-pipe handle is a kernel object, usable from any thread; this end is moved to
    // one thread at a time (the raw pointer alone is not `Send`).
    unsafe impl Send for Transport {}

    fn wide_pipe_name(name: &str) -> Vec<u16> {
        // `name` was checked to be a plain token by PipeChannel::create_named / open_named
        format!(r"\\.\pipe\{name}").encode_utf16().chain(std::iter::once(0)).collect()
    }

    impl Transport {
        fn server(name: &str) -> io::Result<Self> {
            let wide = wide_pipe_name(name);
            // SAFETY: a pipe of our name, our buffers
            let server = unsafe {
                CreateNamedPipeW(
                    wide.as_ptr(),
                    PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
                    PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
                    1,
                    PIPE_BUFFER,
                    PIPE_BUFFER,
                    0,
                    ptr::null_mut(),
                )
            };
            if server == INVALID_HANDLE_VALUE {
                return Err(io::Error::last_os_error());
            }
            // the handle as a plain integer for the thread (exactly one thread at a time owns it,
            // and it is joined before any other use)
            let raw = server as usize;
            let connect = std::thread::spawn(move || {
                // SAFETY: our handle; ERROR_PIPE_CONNECTED (already connected) is also success
                unsafe { ConnectNamedPipe(raw as Handle, ptr::null_mut()) };
            });
            Ok(Self { handle: server, connect: Some(connect) })
        }

        fn client(name: &str) -> io::Result<Self> {
            let wide = wide_pipe_name(name);
            // the pipe appears as the parent launches us: wait for it, as JUCE's worker does
            let deadline = Instant::now() + std::time::Duration::from_secs(10);
            loop {
                // SAFETY: opening our pipe by name
                let client = unsafe {
                    CreateFileW(
                        wide.as_ptr(),
                        GENERIC_READ | GENERIC_WRITE,
                        0,
                        ptr::null_mut(),
                        OPEN_EXISTING,
                        0,
                        ptr::null_mut(),
                    )
                };
                if client != INVALID_HANDLE_VALUE {
                    return Ok(Self { handle: client, connect: None });
                }
                let error = io::Error::last_os_error();
                let retryable = matches!(error.raw_os_error(), Some(2) | Some(231)); // FILE_NOT_FOUND, PIPE_BUSY
                if !retryable || Instant::now() >= deadline {
                    return Err(error);
                }
                // SAFETY: our pipe name
                unsafe { WaitNamedPipeW(wide.as_ptr(), 100) };
            }
        }

        fn ensure_connected(&mut self) {
            if let Some(connect) = self.connect.take() {
                let _ = connect.join();
            }
        }

        pub fn pair() -> io::Result<(Self, Self)> {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let name = format!("lynx-bridge-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
            let mut server = Self::server(&name)?;
            let client = match Self::client(&name) {
                Ok(client) => client,
                Err(error) => {
                    server.close();
                    return Err(error);
                }
            };
            server.ensure_connected();
            Ok((server, client))
        }

        pub fn create_named(name: &str) -> io::Result<Self> {
            Self::server(name)
        }

        pub fn open_named(name: &str) -> io::Result<Self> {
            Self::client(name)
        }

        pub fn wait_readable(&mut self, deadline: Option<Instant>) -> bool {
            self.ensure_connected();
            loop {
                let mut available = 0u32;
                // SAFETY: a peek on our handle
                let ok = unsafe { PeekNamedPipe(self.handle, ptr::null_mut(), 0, ptr::null_mut(), &mut available, ptr::null_mut()) };
                if ok == 0 {
                    // broken or closed: let read() report the end
                    return true;
                }
                if available > 0 {
                    return true;
                }
                if let Some(deadline) = deadline {
                    if Instant::now() >= deadline {
                        return false;
                    }
                }
                // shortcut: a 1 ms poll of the pipe, upgrade to an overlapped event wait if it costs CPU
                // SAFETY: Sleep takes no handle
                unsafe { Sleep(1) };
            }
        }

        pub fn wait_writable(&mut self, _deadline: Option<Instant>) -> bool {
            self.ensure_connected();
            true // a blocking named pipe: WriteFile waits for room
        }

        pub fn read(&mut self, out: &mut [u8]) -> Read {
            self.ensure_connected();
            let mut available = 0u32;
            // SAFETY: a peek on our handle
            if unsafe { PeekNamedPipe(self.handle, ptr::null_mut(), 0, ptr::null_mut(), &mut available, ptr::null_mut()) } == 0 {
                return Read::End;
            }
            if available == 0 {
                return Read::Nothing;
            }
            let want = out.len().min(available as usize) as u32;
            let mut got = 0u32;
            // SAFETY: reading at most what is there into our buffer
            if unsafe { ReadFile(self.handle, out.as_mut_ptr() as *mut c_void, want, &mut got, ptr::null_mut()) } == 0 {
                return Read::End;
            }
            if got == 0 { Read::End } else { Read::Data(got as usize) }
        }

        pub fn write(&mut self, data: &[u8]) -> Write {
            self.ensure_connected();
            let mut written = 0u32;
            let bytes = data.len().min(u32::MAX as usize) as u32;
            // SAFETY: writing our bytes to our handle
            if unsafe { WriteFile(self.handle, data.as_ptr() as *const c_void, bytes, &mut written, ptr::null_mut()) } == 0 {
                return Write::End;
            }
            if written == 0 { Write::Nothing } else { Write::Written(written as usize) }
        }

        pub fn close(&mut self) {
            if !self.handle.is_null() && self.handle != INVALID_HANDLE_VALUE {
                if self.connect.is_some() {
                    // nobody connected and the connect thread still waits on this handle: closing
                    // it under the thread is not safe, so leak both (this end is being dropped
                    // because the process is going away anyway; the OS reclaims them)
                    self.handle = ptr::null_mut();
                    return;
                }
                // SAFETY: our handle
                unsafe { CloseHandle(self.handle) };
                self.handle = ptr::null_mut();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn deadline(timeout_ms: i32) -> Option<Instant> {
        (timeout_ms >= 0).then(|| Instant::now() + Duration::from_millis(timeout_ms as u64))
    }

    impl PipeChannel {
        /// Writes bytes without the JUCE frame (to test the framing's reader).
        fn raw_write(&mut self, data: &[u8]) -> bool {
            self.write_all(data)
        }

        /// Reads bytes without the JUCE frame (to test the framing's writer).
        fn raw_read(&mut self, out: &mut [u8], timeout_ms: i32) -> usize {
            let deadline = deadline(timeout_ms);
            let mut got = 0;
            while got < out.len() {
                if !self.imp.wait_readable(deadline) {
                    break;
                }
                match self.imp.read(&mut out[got..]) {
                    Read::Data(n) => got += n,
                    Read::Nothing => continue,
                    Read::End => break,
                }
            }
            got
        }
    }

    #[test]
    fn a_message_crosses_the_pipe() {
        let (mut a, mut b) = PipeChannel::pair().unwrap();
        assert!(a.send_message(b"hello"));
        assert_eq!(b.receive_timeout(1000), Some(b"hello".to_vec()));
        assert_eq!(b.receive_timeout(5), None);
    }

    #[test]
    fn messages_are_framed_apart() {
        let (mut a, mut b) = PipeChannel::pair().unwrap();
        assert!(a.send_message(b"one"));
        assert!(a.send_message(b"two"));
        assert_eq!(b.receive_timeout(1000), Some(b"one".to_vec()));
        assert_eq!(b.receive_timeout(1000), Some(b"two".to_vec()));
    }

    #[test]
    fn the_header_is_juce_s() {
        let (mut a, mut b) = PipeChannel::pair().unwrap();
        assert!(a.send_message(b"ab"));
        let mut header = [0u8; 8];
        assert_eq!(b.raw_read(&mut header, 1000), 8);
        assert_eq!(u32::from_le_bytes(header[0..4].try_into().unwrap()), MESSAGE_MAGIC);
        assert_eq!(u32::from_le_bytes(header[4..8].try_into().unwrap()), 2);
        let mut payload = [0u8; 2];
        assert_eq!(b.raw_read(&mut payload, 1000), 2);
        assert_eq!(&payload, b"ab");
    }

    #[test]
    fn a_partial_message_waits_for_the_rest() {
        let (mut a, mut b) = PipeChannel::pair().unwrap();
        assert!(a.raw_write(&MESSAGE_MAGIC.to_le_bytes()));
        assert!(a.raw_write(&4u32.to_le_bytes()));
        assert!(a.raw_write(b"ab"));
        assert_eq!(b.receive_timeout(10), None); // two bytes still missing
        assert!(a.raw_write(b"cd"));
        assert_eq!(b.receive_timeout(1000), Some(b"abcd".to_vec()));
    }

    #[test]
    fn a_closed_peer_is_the_end() {
        let (a, mut b) = PipeChannel::pair().unwrap();
        drop(a);
        assert_eq!(b.receive_timeout(1000), None);
    }

    #[test]
    fn a_bad_header_is_refused() {
        let (mut a, mut b) = PipeChannel::pair().unwrap();
        assert!(a.raw_write(&0x1234_5678u32.to_le_bytes()));
        assert!(a.raw_write(&1u32.to_le_bytes()));
        assert!(a.raw_write(b"x"));
        assert_eq!(b.receive_timeout(1000), None);
    }

    #[test]
    fn an_oversized_length_is_refused() {
        let (mut a, mut b) = PipeChannel::pair().unwrap();
        assert!(a.raw_write(&MESSAGE_MAGIC.to_le_bytes()));
        assert!(a.raw_write(&((MAX_MESSAGE + 1) as u32).to_le_bytes()));
        assert_eq!(b.receive_timeout(1000), None);
    }

    #[test]
    fn a_send_to_a_closed_peer_fails() {
        let (mut a, b) = PipeChannel::pair().unwrap();
        drop(b);
        // the Rust runtime ignores SIGPIPE, so this is EPIPE, not a signal
        assert!(!a.send_message(b"gone"));
    }

    /// The framing alone, no OS pipe: these run on every platform, macOS and Windows included,
    /// where the transport underneath differs but the JUCE frame does not.
    #[test]
    fn the_frame_decoder_is_portable() {
        let mut decoder = FrameDecoder::default();
        let frame = encode_frame(b"hello").unwrap();
        for (at, byte) in frame.iter().enumerate() {
            decoder.push(std::slice::from_ref(byte));
            let expected = (at + 1 == frame.len()).then_some(b"hello".to_vec());
            assert_eq!(decoder.next_message(), Ok(expected), "after {} bytes", at + 1);
        }
        // two frames in one chunk come apart; an empty frame between them is skipped (JUCE)
        decoder.push(&encode_frame(b"one").unwrap());
        decoder.push(&encode_frame(b"").unwrap());
        decoder.push(&encode_frame(b"two").unwrap());
        assert_eq!(decoder.next_message(), Ok(Some(b"one".to_vec())));
        assert_eq!(decoder.next_message(), Ok(Some(b"two".to_vec())));
        assert_eq!(decoder.next_message(), Ok(None));
        assert_eq!(decoder.buffered(), 0);
        // a bad magic and an oversized length are refused at the header, before any payload
        let mut bad = FrameDecoder::default();
        bad.push(&0x1234_5678u32.to_le_bytes());
        bad.push(&1u32.to_le_bytes());
        assert_eq!(bad.next_message(), Err(FrameError::BadMagic(0x1234_5678)));
        let mut big = FrameDecoder::default();
        big.push(&MESSAGE_MAGIC.to_le_bytes());
        big.push(&((MAX_MESSAGE + 1) as u32).to_le_bytes());
        assert_eq!(big.next_message(), Err(FrameError::Oversized((MAX_MESSAGE + 1) as u32)));
        assert_eq!(encode_frame(&vec![0u8; MAX_MESSAGE + 1]), None);
    }

    #[test]
    fn an_empty_message_is_skipped_like_juce() {
        let (mut a, mut b) = PipeChannel::pair().unwrap();
        assert!(a.send_message(b"")); // the header goes, with size 0
        assert!(a.send_message(b"x"));
        assert_eq!(b.receive_timeout(1000), Some(b"x".to_vec())); // the empty one was not delivered
        assert_eq!(b.receive_timeout(5), None);
    }

    #[test]
    fn a_half_header_waits_and_a_bad_frame_stops_after_the_good_one() {
        let mut decoder = FrameDecoder::default();
        decoder.push(&MESSAGE_MAGIC.to_le_bytes());
        assert_eq!(decoder.next_message(), Ok(None)); // the size is still missing
        assert_eq!(decoder.buffered(), 4);
        decoder.push(&1u32.to_le_bytes());
        decoder.push(b"a");
        decoder.push(&0x1234_5678u32.to_le_bytes());
        decoder.push(&1u32.to_le_bytes());
        assert_eq!(decoder.next_message(), Ok(Some(b"a".to_vec())));
        assert_eq!(decoder.next_message(), Err(FrameError::BadMagic(0x1234_5678)));
    }

    #[test]
    fn an_empty_frame_alone_is_consumed_and_the_decoder_waits() {
        // JUCE's readNextMessage loops until it has a non-empty message: an empty frame is eaten
        // and the decoder waits for more, instead of reporting it or stalling on it.
        let mut decoder = FrameDecoder::default();
        decoder.push(&encode_frame(b"").unwrap());
        assert_eq!(decoder.next_message(), Ok(None));
        assert_eq!(decoder.buffered(), 0);
        decoder.push(&encode_frame(b"").unwrap());
        decoder.push(&encode_frame(b"x").unwrap());
        assert_eq!(decoder.next_message(), Ok(Some(b"x".to_vec())));
    }

    #[test]
    fn a_payload_is_delivered_verbatim_without_marker_scanning() {
        // the payload may contain the magic, a NUL, or bytes that look like a header: the size in
        // the header alone delimits it, as JUCE never scans the payload.
        let payload: Vec<u8> = [
            MESSAGE_MAGIC.to_le_bytes().to_vec(),
            vec![0, 0, 0],
            2u32.to_le_bytes().to_vec(),
            b"tail".to_vec(),
        ]
        .concat();
        let mut decoder = FrameDecoder::default();
        decoder.push(&encode_frame(&payload).unwrap());
        decoder.push(&encode_frame(b"next").unwrap());
        assert_eq!(decoder.next_message(), Ok(Some(payload)));
        assert_eq!(decoder.next_message(), Ok(Some(b"next".to_vec())));
    }

    #[test]
    fn the_size_boundary_and_the_error_order() {
        // exactly MAX_MESSAGE is a legal frame: the decoder waits for its payload, not refuses
        let mut decoder = FrameDecoder::default();
        decoder.push(&MESSAGE_MAGIC.to_le_bytes());
        decoder.push(&(MAX_MESSAGE as u32).to_le_bytes());
        assert_eq!(decoder.next_message(), Ok(None));
        assert_eq!(decoder.buffered(), HEADER_BYTES);
        // the magic is checked before the size (JUCE reads the magic first)
        let mut bad = FrameDecoder::default();
        bad.push(&0xdead_beefu32.to_le_bytes());
        bad.push(&u32::MAX.to_le_bytes());
        assert_eq!(bad.next_message(), Err(FrameError::BadMagic(0xdead_beef)));
        // seven bytes are not a header
        let mut short = FrameDecoder::default();
        short.push(&[0u8; 7]);
        assert_eq!(short.next_message(), Ok(None));
        // and the top u32 is oversized
        let mut huge = FrameDecoder::default();
        huge.push(&MESSAGE_MAGIC.to_le_bytes());
        huge.push(&u32::MAX.to_le_bytes());
        assert_eq!(huge.next_message(), Err(FrameError::Oversized(u32::MAX)));
    }

    #[test]
    fn a_blocking_receive_waits_for_a_late_message() {
        let (mut a, mut b) = PipeChannel::pair().unwrap();
        let writer = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            assert!(a.send_message(b"late"));
        });
        assert_eq!(b.receive(), Some(b"late".to_vec()));
        writer.join().unwrap();
    }

    #[test]
    fn the_sandbox_pipe_writes_the_coordinator_magic() {
        // juce_ConnectedChildProcess.cpp: both Connection classes pass magicCoordWorkerConnectionHeader
        // (0x712baf04) to InterprocessConnection, not its default (0xf2b49e2c)
        assert_eq!(MESSAGE_MAGIC, 0x712b_af04);
        assert_eq!(DEFAULT_MESSAGE_MAGIC, 0xf2b4_9e2c);
        let (mut a, mut b) = PipeChannel::pair().unwrap();
        assert!(a.send_message(b"x"));
        let mut frame = [0u8; 9];
        assert_eq!(b.raw_read(&mut frame, 1000), 9);
        assert_eq!(&frame, &[0x04, 0xaf, 0x2b, 0x71, 1, 0, 0, 0, b'x']);
        // and the old default magic is not accepted on this pipe
        assert!(a.raw_write(&DEFAULT_MESSAGE_MAGIC.to_le_bytes()));
        assert!(a.raw_write(&1u32.to_le_bytes()));
        assert!(a.raw_write(b"y"));
        assert_eq!(b.receive_timeout(1000), None);
    }

    #[test]
    fn the_special_messages_are_exactly_eight_bytes() {
        // isMessageType / MemoryBlock::matches: the size must match as well as the bytes
        assert_eq!(START_MESSAGE, *b"__ipc_st");
        assert_eq!(KILL_MESSAGE, *b"__ipc_k_");
        assert_eq!(PING_MESSAGE, *b"__ipc_p_");
        assert_eq!(special_message(&START_MESSAGE), Some(SpecialMessage::Start));
        assert_eq!(special_message(&KILL_MESSAGE), Some(SpecialMessage::Kill));
        assert_eq!(special_message(&PING_MESSAGE), Some(SpecialMessage::Ping));
        assert_eq!(special_message(&PING_MESSAGE[..7]), None);
        assert_eq!(special_message(b"__ipc_p_x"), None);
        assert_eq!(special_message(b"12345678"), None);
        assert_eq!(special_message(b""), None);
    }

    #[test]
    fn the_ping_countdown_follows_the_ping_thread() {
        // ChildProcessPingThread: countdown = timeout/1000 + 1, decrement first on each tick
        assert_eq!(effective_ping_timeout_ms(0), 8000);
        assert_eq!(effective_ping_timeout_ms(-1), 8000);
        assert_eq!(effective_ping_timeout_ms(1), 1);
        assert_eq!(effective_ping_timeout_ms(10000), 10000); // LYNX's timeout on both sides
        let mut ping = PingCountdown::new(10000);
        assert_eq!(ping.timeout_ms(), 10000);
        assert_eq!(ping.countdown(), 11);
        for left in (1..=10).rev() {
            assert!(ping.tick(), "a ping goes out with {left} left");
            assert_eq!(ping.countdown(), left);
        }
        assert!(!ping.tick()); // the eleventh tick: dead, and no ping is sent on it
        assert_eq!(ping.countdown(), 0);
        // any message from the peer resets it (messageReceived calls pingReceived first)
        ping.ping_received();
        assert_eq!(ping.countdown(), 11);
        // the default timeout, and a sub-second one whose first tick already fails (1000 ms division)
        assert_eq!(PingCountdown::new(0).countdown(), 9);
        assert_eq!(PingCountdown::new(1999).countdown(), 2);
        let mut impatient = PingCountdown::new(500);
        assert_eq!(impatient.countdown(), 1);
        assert!(!impatient.tick());
    }

    #[test]
    fn the_worker_side_filters_the_control_messages() {
        // ChildProcessWorker::Connection::messageReceived: ping held back, kill ends the worker,
        // start is the connection-made, the rest is delivered
        let (mut coordinator, mut worker) = PipeChannel::pair().unwrap();
        assert!(coordinator.send_message(&START_MESSAGE));
        assert_eq!(worker.receive_worker(1000), WorkerInbound::Start);
        assert!(coordinator.send_message(&PING_MESSAGE));
        assert_eq!(worker.receive_worker(1000), WorkerInbound::Ping);
        assert!(coordinator.send_message(b"12345678")); // eight ordinary bytes are a message
        assert_eq!(worker.receive_worker(1000), WorkerInbound::Message(b"12345678".to_vec()));
        assert!(coordinator.send_message(b"hello"));
        assert_eq!(worker.receive_worker(1000), WorkerInbound::Message(b"hello".to_vec()));
        assert!(coordinator.send_message(&KILL_MESSAGE));
        assert_eq!(worker.receive_worker(1000), WorkerInbound::Kill);
        drop(coordinator);
        assert_eq!(worker.receive_worker(1000), WorkerInbound::End);
    }

    #[test]
    fn the_coordinator_side_holds_back_only_the_ping() {
        // ChildProcessCoordinator::Connection::messageReceived: pingReceived, then deliver unless ping
        let (mut coordinator, mut worker) = PipeChannel::pair().unwrap();
        assert!(worker.send_message(&PING_MESSAGE));
        assert_eq!(coordinator.receive_coordinator(1000), CoordinatorInbound::Ping);
        // the kill and start bytes are ordinary messages this way round
        assert!(worker.send_message(&KILL_MESSAGE));
        assert_eq!(coordinator.receive_coordinator(1000), CoordinatorInbound::Message(KILL_MESSAGE.to_vec()));
        assert!(worker.send_message(&START_MESSAGE));
        assert_eq!(coordinator.receive_coordinator(1000), CoordinatorInbound::Message(START_MESSAGE.to_vec()));
        assert!(worker.send_message(b"reply"));
        assert_eq!(coordinator.receive_coordinator(1000), CoordinatorInbound::Message(b"reply".to_vec()));
        drop(worker);
        assert_eq!(coordinator.receive_coordinator(1000), CoordinatorInbound::End);
    }

    fn unique_pipe_name() -> String {
        use std::sync::atomic::{AtomicU32, Ordering};
        static NEXT: AtomicU32 = AtomicU32::new(0);
        format!("lynx-bridge-test-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed))
    }

    /// The named ends a real parent/child pair uses (the name comes from `--<id>:<pipe>`): the same
    /// calls on Unix FIFOs, macOS FIFOs and Windows named pipes.
    #[test]
    fn named_ends_exchange_messages() {
        let name = unique_pipe_name();
        let mut parent = PipeChannel::create_named(&name).unwrap();
        let mut child = PipeChannel::open_named(&name).unwrap();
        assert!(parent.send_message(b"down"));
        assert_eq!(child.receive_timeout(1000), Some(b"down".to_vec()));
        assert!(child.send_message(b"up"));
        assert_eq!(parent.receive_timeout(1000), Some(b"up".to_vec()));
        drop(child);
        assert_eq!(parent.receive_timeout(1000), None); // the child end is gone
    }

    #[test]
    fn a_pipe_name_is_a_plain_token() {
        for bad in ["", "a/b", "a\\b", "../pipe", "a\0b"] {
            assert!(matches!(PipeChannel::create_named(bad), Err(e) if e.kind() == io::ErrorKind::InvalidInput), "{bad:?}");
            assert!(matches!(PipeChannel::open_named(bad), Err(e) if e.kind() == io::ErrorKind::InvalidInput), "{bad:?}");
        }
    }
}

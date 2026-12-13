//! The parent side of the plugin sandbox (`engine/PluginSandbox.cpp`): the process pipe, the request / reply
//! protocol, the per-plugin session and its audio-block handshake.
//!
//! One [`SandboxProcess`] is one child process (it may host a group of plugins); each plugin in it is a
//! [`SandboxSession`] with its own shared block and doorbells. Requests are matched to replies by a sequence
//! number, so a late reply is never taken for the next request; a process that stops answering, crashes or
//! loses its connection marks all its sessions dead.
//!
//! Creating the child process and its pipe is the only OS part: it is behind [`ProcessLauncher`]. The
//! message framing, the sequence numbers, the timeouts and the death marking are portable and are ported here.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use crate::channel::Doorbells;
use crate::message::Message;

/// The pipe to the child process: writes one encoded message; false when it is gone.
pub trait MessageLink: Send + Sync {
    fn send(&self, data: Vec<u8>) -> bool;
}

/// Watching the child process: its id, whether it ended, and ending it.
pub trait ExitWatch: Send + Sync {
    fn pid(&self) -> u32;
    fn try_wait(&self) -> std::io::Result<Option<i32>>;
    fn wait(&self) -> std::io::Result<i32>;
    fn kill(&self) -> std::io::Result<()>;
}

/// What to start: the program and its arguments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaunchSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
}

impl LaunchSpec {
    /// The child's command line: `--<worker_id>:stdio` (`is_worker_command_line` in `child` matches the id;
    /// the pipe is this process's stdin / stdout).
    pub fn worker(executable: impl Into<PathBuf>, worker_id: &str) -> Self {
        Self { program: executable.into(), args: vec![format!("--{worker_id}:stdio")] }
    }
}

/// A started child: its pipe, its process and, when the transport has one, its incoming side.
pub struct Launched {
    pub link: Box<dyn MessageLink>,
    pub exit: Arc<dyn ExitWatch>,
    pub incoming: Option<std::sync::mpsc::Receiver<Message>>,
}

/// The real operating system: creating the child process and its pipe (JUCE's
/// `ChildProcessCoordinator::launchWorkerProcess` in the C++), and watching the process.
/// Everything the protocol needs is [`MessageLink`] and [`ExitWatch`]; `process::StdioProcess` is the
/// implementation over stdin / stdout of a `std::process::Child`.
pub trait ProcessLauncher {
    fn launch(&self, spec: &LaunchSpec) -> std::io::Result<Launched>;
}

/// A key the plugin's editor window left unused (`key` message, issue #99).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyPress {
    pub code: i32,
    pub mods: i32,
    pub character: u32,
}

impl KeyPress {
    pub fn from_message(message: &Message) -> Option<Self> {
        (message.kind == "key").then(|| Self {
            code: message.get_int("code").unwrap_or(0) as i32,
            mods: message.get_int("mods").unwrap_or(0) as i32,
            character: message.get_int("char").unwrap_or(0) as u32,
        })
    }
}

#[derive(Default)]
struct AskState {
    sequence: i32,
    awaited: i32,
    sender: Option<Sender<Message>>,
}

struct SessionState {
    dead: AtomicBool,
    doorbells: Box<dyn Doorbells>,
}

impl SessionState {
    fn is_dead(&self) -> bool {
        self.dead.load(Ordering::Acquire)
    }

    fn mark_dead(&self) {
        if self.dead.swap(true, Ordering::AcqRel) {
            return;
        }
        // an audio thread waiting for a block that will never come returns now
        self.doorbells.signal_response();
    }
}

/// One child process and its pipe.
pub struct SandboxProcess {
    group: String,
    bits32: bool,
    pid: AtomicI32,
    dead: AtomicBool,
    closing: AtomicBool,
    slots: AtomicI32,
    sessions: Mutex<Vec<Weak<SessionState>>>,
    ask_lock: Mutex<()>,
    ask: Mutex<AskState>,
    link: Box<dyn MessageLink>,
    exit: Option<Arc<dyn ExitWatch>>,
    incoming: Mutex<Option<std::sync::mpsc::Receiver<Message>>>,
}

impl SandboxProcess {
    pub fn new(group: impl Into<String>, bits32: bool, link: Box<dyn MessageLink>) -> Self {
        Self {
            group: group.into(),
            bits32,
            pid: AtomicI32::new(0),
            dead: AtomicBool::new(false),
            closing: AtomicBool::new(false),
            slots: AtomicI32::new(0),
            sessions: Mutex::new(Vec::new()),
            ask_lock: Mutex::new(()),
            ask: Mutex::new(AskState::default()),
            link,
            exit: None,
            incoming: Mutex::new(None),
        }
    }

    /// A process started through a [`ProcessLauncher`]: its pipe, its exit watch and its incoming side.
    pub fn from_launched(group: impl Into<String>, bits32: bool, launched: Launched) -> Self {
        let mut process = Self::new(group, bits32, launched.link);
        process.exit = Some(launched.exit);
        process.incoming = Mutex::new(launched.incoming);
        process
    }

    pub fn group(&self) -> &str {
        &self.group
    }

    pub fn is_bits32(&self) -> bool {
        self.bits32
    }

    pub fn pid(&self) -> i32 {
        match &self.exit {
            Some(exit) => exit.pid() as i32,
            None => self.pid.load(Ordering::Acquire),
        }
    }

    pub fn set_pid(&self, pid: i32) {
        self.pid.store(pid, Ordering::Release);
    }

    /// The child's exit code when it has ended.
    pub fn try_wait(&self) -> Option<i32> {
        self.exit.as_ref().and_then(|exit| exit.try_wait().ok().flatten())
    }

    /// Ends the child process.
    pub fn kill(&self) -> std::io::Result<()> {
        match &self.exit {
            Some(exit) => exit.kill(),
            None => Ok(()),
        }
    }

    /// Watches the child on a thread of its own (Linux's pidfd / macOS's kqueue / Windows's process wait in the
    /// C++): when it ends, the process and its sessions are marked dead. Needs a process started by a
    /// [`ProcessLauncher`].
    pub fn watch_exit(self: &Arc<Self>) -> Option<std::thread::JoinHandle<()>> {
        let exit = Arc::clone(self.exit.as_ref()?);
        let process = Arc::downgrade(self);
        Some(std::thread::spawn(move || {
            let _ = exit.wait();
            if let Some(process) = process.upgrade() {
                process.mark_dead(true);
            }
        }))
    }

    /// Takes the child's incoming messages (a real pipe) on a thread: each reply completes its request, each
    /// `key` goes to `on_key` (the UI). Ends when the pipe closes.
    pub fn read_messages<F>(self: &Arc<Self>, mut on_key: F) -> Option<std::thread::JoinHandle<()>>
    where
        F: FnMut(KeyPress) + Send + 'static,
    {
        let incoming = self.incoming.lock().unwrap_or_else(|e| e.into_inner()).take()?;
        let process = Arc::downgrade(self);
        Some(std::thread::spawn(move || {
            while let Ok(message) = incoming.recv() {
                let Some(process) = process.upgrade() else { break };
                process.handle_message(message, &mut on_key);
            }
        }))
    }

    pub fn is_dead(&self) -> bool {
        self.dead.load(Ordering::Acquire)
    }

    pub fn next_slot(&self) -> i32 {
        self.slots.fetch_add(1, Ordering::AcqRel)
    }

    pub fn plugin_count(&self) -> usize {
        self.sessions.lock().unwrap_or_else(|e| e.into_inner()).iter().filter(|s| s.upgrade().is_some()).count()
    }

    fn add_session(&self, state: &Arc<SessionState>) {
        self.sessions.lock().unwrap_or_else(|e| e.into_inner()).push(Arc::downgrade(state));
    }

    fn remove_session(&self, state: &Arc<SessionState>) {
        self.sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|weak| weak.upgrade().is_some_and(|s| !Arc::ptr_eq(&s, state)));
    }

    /// Request with reply, one at a time per process, matched by sequence number.
    pub fn ask(&self, mut message: Message, timeout: Duration) -> Option<Message> {
        let _serialized = self.ask_lock.lock().unwrap_or_else(|e| e.into_inner());
        if self.is_dead() {
            return None;
        }
        let (sender, receiver) = mpsc::channel();
        let sequence = {
            let mut ask = self.ask.lock().unwrap_or_else(|e| e.into_inner());
            ask.sequence = ask.sequence.wrapping_add(1);
            ask.awaited = ask.sequence;
            ask.sender = Some(sender);
            ask.sequence
        };
        message.set("seq", sequence);
        if !self.link.send(message.encode()) {
            return None;
        }
        match receiver.recv_timeout(timeout) {
            Ok(reply) => Some(reply),
            // no answer in time: its message thread is stuck, so the whole process is marked dead
            Err(_) => {
                self.mark_dead(false);
                None
            }
        }
    }

    /// A message without a reply (the child's `handle` decides what to do).
    pub fn tell(&self, message: Message) {
        if !self.is_dead() {
            self.link.send(message.encode());
        }
    }

    /// The child's answer (`handleMessageFromWorker`): a `key` goes to the UI, anything else completes the
    /// request it carries the sequence number of.
    pub fn handle_message(&self, message: Message, on_key: &mut dyn FnMut(KeyPress)) {
        if message.kind == "key" {
            if let Some(key) = KeyPress::from_message(&message) {
                on_key(key);
            }
            return;
        }
        let sequence = message.get_int("seq").unwrap_or(0) as i32;
        let mut ask = self.ask.lock().unwrap_or_else(|e| e.into_inner());
        if sequence != ask.awaited {
            return; // the reply to a request that already timed out
        }
        if let Some(sender) = ask.sender.take() {
            let _ = sender.send(message);
        }
    }

    /// `handleConnectionLost`: the pipe is gone.
    pub fn handle_connection_lost(&self) {
        self.mark_dead(true);
    }

    /// The process ended (`crashed`) or stopped answering: every plugin in it goes silent. `crashed` is the
    /// death record's flag (UI), not part of this protocol.
    pub fn mark_dead(&self, crashed: bool) {
        let _ = crashed;
        if self.dead.swap(true, Ordering::AcqRel) {
            return;
        }
        // wakes a waiting ask with a disconnect
        self.ask.lock().unwrap_or_else(|e| e.into_inner()).sender = None;
        if self.closing.load(Ordering::Acquire) {
            return;
        }
        let sessions: Vec<_> = self
            .sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter_map(Weak::upgrade)
            .collect();
        for session in sessions {
            session.mark_dead();
        }
    }

    /// The destructor's `closing`: a death noticed while closing is not reported.
    pub fn set_closing(&self) {
        self.closing.store(true, Ordering::Release);
    }
}

/// One plugin in a sandbox process: its slot, its shared block's doorbells and its death state.
pub struct SandboxSession {
    process: Arc<SandboxProcess>,
    slot: i32,
    name: String,
    state: Arc<SessionState>,
}

impl SandboxSession {
    pub fn new(process: Arc<SandboxProcess>, doorbells: Box<dyn Doorbells>, name: impl Into<String>) -> Self {
        let slot = process.next_slot();
        let state = Arc::new(SessionState { dead: AtomicBool::new(false), doorbells });
        process.add_session(&state);
        Self { process, slot, name: name.into(), state }
    }

    pub fn slot(&self) -> i32 {
        self.slot
    }

    /// The shared-memory object's base name (`LYNX-sandbox-<pid>-<n>`).
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn owner(&self) -> &Arc<SandboxProcess> {
        &self.process
    }

    pub fn is_dead(&self) -> bool {
        self.state.is_dead() || self.process.is_dead()
    }

    /// Any thread: an audio block timed out, or the process died.
    pub fn mark_dead(&self) {
        self.state.mark_dead();
    }

    pub fn ask(&self, mut message: Message, timeout: Duration) -> Option<Message> {
        if self.is_dead() {
            return None;
        }
        message.set("slot", self.slot);
        self.process.ask(message, timeout)
    }

    pub fn tell(&self, mut message: Message) {
        if !self.is_dead() {
            message.set("slot", self.slot);
            self.process.tell(message);
        }
    }

    /// One audio block (audio thread): false when the child didn't respond or is gone.
    pub fn run_block(&self, timeout_ms: i32) -> bool {
        if self.is_dead() {
            return false;
        }
        self.state.doorbells.signal_request();
        if !self.state.doorbells.wait_response(timeout_ms) {
            self.mark_dead();
            return false;
        }
        !self.is_dead() // woken by mark_dead (the child crashed or the connection was lost)
    }
}

impl Drop for SandboxSession {
    fn drop(&mut self) {
        if !self.process.is_dead() {
            self.process.tell(Message::new("close").with("slot", self.slot));
        }
        self.process.remove_session(&self.state);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::channel::FakeDoorbells;
    use std::sync::Condvar;
    use std::thread;

    /// An in-memory pipe: sends are kept, the test reads them and injects the child's answers.
    #[derive(Clone, Default)]
    struct FakeLink {
        sent: Arc<(Mutex<Vec<Vec<u8>>>, Condvar)>,
    }

    impl FakeLink {
        fn wait_sent(&self) -> Vec<u8> {
            let (lock, cv) = &*self.sent;
            let mut queue = lock.lock().unwrap();
            while queue.is_empty() {
                queue = cv.wait(queue).unwrap();
            }
            queue.remove(0)
        }

        fn sent(&self) -> Vec<Vec<u8>> {
            self.sent.0.lock().unwrap().clone()
        }
    }

    impl MessageLink for FakeLink {
        fn send(&self, data: Vec<u8>) -> bool {
            let (lock, cv) = &*self.sent;
            lock.lock().unwrap().push(data);
            cv.notify_all();
            true
        }
    }

    fn process(link: &FakeLink) -> Arc<SandboxProcess> {
        Arc::new(SandboxProcess::new("group", false, Box::new(link.clone())))
    }

    #[test]
    fn ask_matches_the_reply_by_sequence() {
        let link = FakeLink::default();
        let process = process(&link);
        let responder = {
            let process = Arc::clone(&process);
            let link = link.clone();
            thread::spawn(move || {
                let request = Message::decode(&link.wait_sent()).unwrap();
                assert_eq!(request.kind, "open");
                let seq = request.get_int("seq").unwrap();
                // a wrong sequence first: it is not taken for the request
                process.handle_message(Message::new("stale").with("seq", seq + 1), &mut |_| {});
                process.handle_message(Message::new("opened").with("seq", seq).with("ok", true), &mut |_| {});
            })
        };
        let reply = process.ask(Message::new("open"), Duration::from_secs(1)).unwrap();
        assert_eq!(reply.kind, "opened");
        assert_eq!(reply.get_bool("ok"), Some(true));
        responder.join().unwrap();
    }

    #[test]
    fn a_request_that_times_out_marks_the_process_dead() {
        let link = FakeLink::default();
        let process = process(&link);
        assert_eq!(process.ask(Message::new("open"), Duration::from_millis(5)), None);
        assert!(process.is_dead());
        // a late reply changes nothing
        process.handle_message(Message::new("opened").with("seq", 1), &mut |_| {});
        assert_eq!(process.ask(Message::new("open"), Duration::from_millis(5)), None);
    }

    #[test]
    fn a_lost_connection_wakes_a_waiting_request() {
        let link = FakeLink::default();
        let process = process(&link);
        let waiter = {
            let process = Arc::clone(&process);
            thread::spawn(move || process.ask(Message::new("open"), Duration::from_secs(30)))
        };
        thread::sleep(Duration::from_millis(5));
        process.handle_connection_lost();
        assert_eq!(waiter.join().unwrap(), None);
        assert!(process.is_dead());
    }

    #[test]
    fn a_key_message_goes_to_the_ui_and_not_to_the_request() {
        let link = FakeLink::default();
        let process = process(&link);
        let mut keys = Vec::new();
        process.handle_message(
            Message::new("key").with("code", 32).with("mods", 1).with("char", 65),
            &mut |key| keys.push(key),
        );
        assert_eq!(keys, vec![KeyPress { code: 32, mods: 1, character: 65 }]);
    }

    #[test]
    fn a_responding_child_completes_an_audio_block() {
        let link = FakeLink::default();
        let process = process(&link);
        let doorbells = Arc::new(FakeDoorbells::default());
        let session = SandboxSession::new(Arc::clone(&process), Box::new(Arc::clone(&doorbells)), "LYNX-sandbox-1-1");
        doorbells.signal_response(); // the child processed the block
        assert!(session.run_block(5));
        assert!(!session.is_dead());
        assert_eq!(session.slot(), 0);
        assert_eq!(process.plugin_count(), 1);
    }

    #[test]
    fn an_unanswered_block_marks_only_its_session_dead() {
        let link = FakeLink::default();
        let process = process(&link);
        let session = SandboxSession::new(Arc::clone(&process), Box::new(FakeDoorbells::default()), "n");
        assert!(!session.run_block(1));
        assert!(session.is_dead());
        assert!(!process.is_dead());
    }

    #[test]
    fn a_dead_process_marks_all_its_sessions_dead() {
        let link = FakeLink::default();
        let process = process(&link);
        let session = SandboxSession::new(Arc::clone(&process), Box::new(FakeDoorbells::default()), "n");
        process.mark_dead(true);
        assert!(session.is_dead());
        assert!(!session.run_block(1));
        // a second death is ignored
        process.mark_dead(true);
        assert!(session.is_dead());
    }

    #[test]
    fn dropping_a_session_tells_the_child_to_close_its_slot() {
        let link = FakeLink::default();
        let process = process(&link);
        let session = SandboxSession::new(Arc::clone(&process), Box::new(FakeDoorbells::default()), "n");
        drop(session);
        let close = link.sent().iter().map(|data| Message::decode(data).unwrap()).find(|m| m.kind == "close").unwrap();
        assert_eq!(close.get_int("slot"), Some(0));
        assert_eq!(process.plugin_count(), 0);
    }

    #[test]
    fn session_requests_carry_their_slot() {
        let link = FakeLink::default();
        let process = process(&link);
        let session = SandboxSession::new(Arc::clone(&process), Box::new(FakeDoorbells::default()), "n");
        let responder = {
            let process = Arc::clone(&process);
            let link = link.clone();
            thread::spawn(move || {
                let request = Message::decode(&link.wait_sent()).unwrap();
                assert_eq!(request.get_int("slot"), Some(0));
                process.handle_message(Message::new("ok").with("seq", request.get_int("seq").unwrap()), &mut |_| {});
            })
        };
        assert_eq!(session.ask(Message::new("getState"), Duration::from_secs(1)).unwrap().kind, "ok");
        responder.join().unwrap();
    }

    #[test]
    fn the_launcher_boundary_returns_a_link_and_an_exit_watch() {
        struct FakeExit;
        impl ExitWatch for FakeExit {
            fn pid(&self) -> u32 {
                4242
            }
            fn try_wait(&self) -> std::io::Result<Option<i32>> {
                Ok(None)
            }
            fn wait(&self) -> std::io::Result<i32> {
                Ok(0)
            }
            fn kill(&self) -> std::io::Result<()> {
                Ok(())
            }
        }

        struct FakeLauncher(FakeLink);
        impl ProcessLauncher for FakeLauncher {
            fn launch(&self, spec: &LaunchSpec) -> std::io::Result<Launched> {
                assert_eq!(spec.program, PathBuf::from("LYNX-bridge32"));
                assert_eq!(spec.args, vec!["--lynx-plugin-host:stdio".to_owned()]);
                Ok(Launched { link: Box::new(self.0.clone()), exit: Arc::new(FakeExit), incoming: None })
            }
        }
        let link = FakeLink::default();
        let spec = LaunchSpec::worker("LYNX-bridge32", "lynx-plugin-host");
        let launched = FakeLauncher(link.clone()).launch(&spec).unwrap();
        assert!(launched.link.send(b"hello".to_vec()));
        assert_eq!(link.sent(), vec![b"hello".to_vec()]);
        assert_eq!(launched.exit.pid(), 4242);
    }

    #[test]
    fn watching_the_child_marks_the_process_dead_when_it_ends() {
        struct SignalledExit(std::sync::Mutex<std::sync::mpsc::Receiver<i32>>);
        impl ExitWatch for SignalledExit {
            fn pid(&self) -> u32 {
                1
            }
            fn try_wait(&self) -> std::io::Result<Option<i32>> {
                Ok(None)
            }
            fn wait(&self) -> std::io::Result<i32> {
                Ok(self.0.lock().unwrap().recv().unwrap_or(0))
            }
            fn kill(&self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let (sender, receiver) = std::sync::mpsc::channel();
        let link = FakeLink::default();
        let mut process = SandboxProcess::new("g", false, Box::new(link));
        process.exit = Some(Arc::new(SignalledExit(std::sync::Mutex::new(receiver))));
        let process = Arc::new(process);
        let watcher = process.watch_exit().unwrap();
        sender.send(0).unwrap();
        watcher.join().unwrap();
        assert!(process.is_dead());
    }
}

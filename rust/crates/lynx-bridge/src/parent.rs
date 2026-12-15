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

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Condvar, Mutex, OnceLock, Weak};
use std::time::Duration;

use crate::channel::Doorbells;
use crate::message::Message;
use crate::plugin::PluginDescription;
use crate::remote::RemotePlugin;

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
    /// The plugin's name for the death record (`nameCopy` in the C++), set when it opens.
    plugin_name: Mutex<String>,
}

impl SessionState {
    fn is_dead(&self) -> bool {
        self.dead.load(Ordering::Acquire)
    }

    /// Marks dead; true when this call did it (the first death). An audio thread waiting for a block
    /// that will never come returns now.
    fn mark_dead(&self) -> bool {
        if self.dead.swap(true, Ordering::AcqRel) {
            return false;
        }
        self.doorbells.signal_response();
        true
    }
}

/// Records a session's death (`SandboxSession::markDead`'s `recordDeath`, when alerts are on: the
/// death log itself drops it then). `alone`: the only plugin in its process when it died.
fn record_session_death(state: &SessionState, process: &SandboxProcess, crashed: bool, alone: bool) {
    let plugin = state.plugin_name.lock().unwrap_or_else(|e| e.into_inner()).clone();
    crate::sandbox::record_plugin_sandbox_death(&plugin, process.group(), crashed, process.is_bits32(), alone);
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
        crate::shared::trace(&format!("parent: reply received {}", message.kind));
        if let Some(sender) = ask.sender.take() {
            let _ = sender.send(message);
        }
    }

    /// `handleConnectionLost`: the pipe is gone.
    pub fn handle_connection_lost(&self) {
        crate::shared::trace("parent: connection lost");
        self.mark_dead(true);
    }

    /// The process ended (`crashed`) or stopped answering: every plugin in it goes silent, and each
    /// death is recorded (alone only when it was the process's only plugin).
    pub fn mark_dead(&self, crashed: bool) {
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
        let alone = sessions.len() == 1;
        for session in sessions {
            if session.mark_dead() {
                record_session_death(&session, self, crashed, alone);
            }
        }
    }

    /// The destructor's `closing`: a death noticed while closing is not reported.
    pub fn set_closing(&self) {
        self.closing.store(true, Ordering::Release);
    }
}

/// The running group processes by group key (round 190jg): a plugin of a group joins its process while it
/// lives. The C++ keeps one global map (`groups()`); the entries are weak, so an ended process drops out.
#[derive(Default)]
pub struct ProcessGroups {
    groups: Mutex<BTreeMap<String, Weak<SandboxProcess>>>,
}

impl ProcessGroups {
    pub fn new() -> Self {
        Self::default()
    }

    /// `createSandboxedPlugin`'s key: empty for no group; a 32-bit plugin's group is a group of its own.
    pub fn key(group: &str, bits32: bool) -> String {
        if group.is_empty() {
            String::new()
        } else if bits32 {
            format!("32|{group}")
        } else {
            group.to_owned()
        }
    }

    /// Joins the group's live process, or creates one with `create` (called under the lock, as the C++).
    /// The bool is `fresh`: a new process was started. An empty key is never registered: its plugin gets
    /// a process of its own.
    pub fn join_or_create(&self, key: &str, create: impl FnOnce() -> Arc<SandboxProcess>) -> (Arc<SandboxProcess>, bool) {
        match self.join_or_start(key, || Ok(create())) {
            Ok(joined) => joined,
            Err(_) => unreachable!("an infallible create cannot fail to start"),
        }
    }

    /// [`ProcessGroups::join_or_create`] with a start that can fail (the C++ `process->start`): the
    /// error is the caller's, and a failed start registers nothing, as there.
    pub fn join_or_start(
        &self,
        key: &str,
        start: impl FnOnce() -> Result<Arc<SandboxProcess>, String>,
    ) -> Result<(Arc<SandboxProcess>, bool), String> {
        let mut groups = self.groups.lock().unwrap_or_else(|e| e.into_inner());
        if !key.is_empty() {
            if let Some(alive) = groups.get(key).and_then(Weak::upgrade) {
                if !alive.is_dead() {
                    return Ok((alive, false));
                }
            }
        }
        let process = start()?;
        if !key.is_empty() {
            groups.insert(key.to_owned(), Arc::downgrade(&process));
        }
        groups.retain(|_, weak| weak.strong_count() > 0); // (the ended ones)
        Ok((process, true))
    }

    /// The live process of a key, if any.
    pub fn get(&self, key: &str) -> Option<Arc<SandboxProcess>> {
        self.groups.lock().unwrap_or_else(|e| e.into_inner()).get(key).and_then(Weak::upgrade)
    }

    /// `sandboxProcessCount`: the group processes still alive and not dead.
    pub fn process_count(&self) -> usize {
        self.groups
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .filter_map(Weak::upgrade)
            .filter(|process| !process.is_dead())
            .count()
    }
}

/// The global group registry (`groups()` in the C++).
pub fn process_groups() -> &'static ProcessGroups {
    static GLOBAL: OnceLock<ProcessGroups> = OnceLock::new();
    GLOBAL.get_or_init(ProcessGroups::new)
}

/// `sandboxProcessCount`.
pub fn sandbox_process_count() -> usize {
    process_groups().process_count()
}

#[derive(Default)]
struct RetireState {
    running: Mutex<usize>,
    done: Condvar,
}

/// Sessions ending on threads of their own (issue #159): ending a session sends the child JUCE's "kill"
/// message, and the pipe can wait up to its connection timeout for a child that is gone. Nothing waits
/// for a retirement but the app's exit (`finish`), and only briefly.
#[derive(Clone, Default)]
pub struct Retirements {
    state: Arc<RetireState>,
}

impl Retirements {
    pub fn new() -> Self {
        Self::default()
    }

    /// `retireSession`: drop `session` on a named thread; with no thread to be had, here, as before.
    pub fn retire<T: Send + 'static>(&self, session: Option<T>) {
        let Some(session) = session else { return };
        *self.state.running.lock().unwrap_or_else(|e| e.into_inner()) += 1;
        let state = Arc::clone(&self.state);
        let spawned = std::thread::Builder::new()
            .name("LYNX sandbox teardown".to_owned())
            .spawn(move || {
                drop(session);
                let mut running = state.running.lock().unwrap_or_else(|e| e.into_inner());
                *running -= 1;
                state.done.notify_all();
            });
        if spawned.is_err() {
            // (spawn dropped the closure and its session on this thread)
            let mut running = self.state.running.lock().unwrap_or_else(|e| e.into_inner());
            *running -= 1;
            self.state.done.notify_all();
        }
    }

    /// `finishSandboxTeardowns`: waits up to `timeout`; true when none runs.
    pub fn finish(&self, timeout: Duration) -> bool {
        let running = self.state.running.lock().unwrap_or_else(|e| e.into_inner());
        let (running, _) = self
            .state
            .done
            .wait_timeout_while(running, timeout, |running| *running > 0)
            .unwrap_or_else(|e| e.into_inner());
        *running == 0
    }

    /// `sandboxTeardownsRunning`.
    pub fn running(&self) -> usize {
        *self.state.running.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// The global retirements (`retirements()` in the C++).
pub fn retirements() -> &'static Retirements {
    static GLOBAL: OnceLock<Retirements> = OnceLock::new();
    GLOBAL.get_or_init(Retirements::new)
}

/// `finishSandboxTeardowns`.
pub fn finish_sandbox_teardowns(timeout_ms: i32) -> bool {
    retirements().finish(Duration::from_millis(timeout_ms.max(0) as u64))
}

/// `sandboxTeardownsRunning`.
pub fn sandbox_teardowns_running() -> usize {
    retirements().running()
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
        let state = Arc::new(SessionState { dead: AtomicBool::new(false), doorbells, plugin_name: Mutex::new(String::new()) });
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
        self.mark_dead_reported(false, true);
    }

    /// `SandboxSession::markDead(crashed, alone)`: only the first death counts, wakes an audio thread
    /// waiting for a block that will never come, and records the death for the alert UI.
    pub fn mark_dead_reported(&self, crashed: bool, alone: bool) {
        if self.state.mark_dead() {
            record_session_death(&self.state, &self.process, crashed, alone);
        }
    }

    /// The plugin's name, for its death record (`setPluginName` in the C++).
    pub fn set_plugin_name(&self, name: &str) {
        *self.state.plugin_name.lock().unwrap_or_else(|e| e.into_inner()) = name.to_owned();
    }

    /// The child has mapped the block: the name is no longer needed (`childAttached`).
    pub fn child_attached(&self) {
        self.state.doorbells.child_attached();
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

/// A session's shared-memory base name (`LYNX-sandbox-<pid>-<n>`, `SandboxSession` in the C++).
pub fn sandbox_base_name(pid: u32, counter: u64) -> String {
    format!("LYNX-sandbox-{pid}-{counter}")
}

/// The next session name in this process (the C++ static counter, starting at 1).
pub fn next_sandbox_base_name() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    sandbox_base_name(std::process::id(), COUNTER.fetch_add(1, Ordering::Relaxed) + 1)
}

/// What [`create_sandboxed_plugin`] is asked for (`createSandboxedPlugin`'s arguments).
pub struct CreateSandboxedPlugin<'a> {
    pub description: &'a PluginDescription,
    pub sample_rate: f64,
    pub block_size: i32,
    pub state_base64: &'a str,
    /// The plugin's group (`sandboxGroupFor`); empty is a process of its own.
    pub group: &'a str,
    /// `isPlugin32Bit(description)`: runs in the 32-bit bridge.
    pub bridged32: bool,
    /// The 32-bit bridge executable (used only when `bridged32`).
    pub bridge_executable: &'a Path,
    /// This executable (the sandbox child is a copy of LYNX; used when not `bridged32`).
    pub current_executable: &'a Path,
}

/// `createSandboxedPlugin`: opens `description` in a sandbox process and returns its proxy, or the
/// C++'s error string. A plugin of a group joins its group's running process (the 32-bit bridge is a
/// group of its own); the child's side of the channel is `make_session` (shared memory unavailable
/// is `None`); `on_key` is the UI's handler for the editor's unused keys, used by the reader thread
/// of a freshly started process (a joined process already has its reader).
pub fn create_sandboxed_plugin<K>(
    request: &CreateSandboxedPlugin<'_>,
    groups: &ProcessGroups,
    launcher: &dyn ProcessLauncher,
    make_session: impl FnOnce(Arc<SandboxProcess>) -> Option<Arc<SandboxSession>>,
    on_key: K,
) -> Result<RemotePlugin, String>
where
    K: FnMut(KeyPress) + Send + 'static,
{
    crate::shared::trace("parent: session");
    // a 32-bit plugin: the 32-bit bridge; every other plugin: LYNX.exe itself in child mode
    if request.bridged32 && !request.bridge_executable.is_file() {
        return Err("a 32-bit plugin, and the 32-bit bridge (LYNX-bridge32.exe) is missing".to_owned());
    }
    let executable = if request.bridged32 { request.bridge_executable } else { request.current_executable };
    let key = ProcessGroups::key(request.group, request.bridged32);
    let start_error = if request.bridged32 {
        "could not start the 32-bit bridge (LYNX-bridge32.exe)"
    } else {
        "could not start the plugin process"
    };
    let (process, fresh) = groups.join_or_start(&key, || {
        crate::shared::trace(&format!(
            "parent: starting child {}",
            executable.file_name().map(|name| name.to_string_lossy()).unwrap_or_default()
        ));
        let spec = LaunchSpec::worker(executable, crate::sandbox::PLUGIN_SANDBOX_ID);
        let launched = launcher.launch(&spec);
        crate::shared::trace(&format!("parent: child launched {} group {key}", launched.is_ok() as i32));
        launched
            .map(|launched| Arc::new(SandboxProcess::from_launched(key.clone(), request.bridged32, launched)))
            .map_err(|_| start_error.to_owned())
    })?;
    if fresh {
        let _ = process.read_messages(on_key); // the child's answers (and its unused keys) from here on
    }
    let Some(session) = make_session(Arc::clone(&process)) else {
        return Err("shared memory unavailable".to_owned());
    };
    session.set_plugin_name(&request.description.name);
    let open = Message::new("open")
        .with("shm", session.name())
        .with("description", request.description.to_xml_string())
        .with("sampleRate", request.sample_rate)
        .with("blockSize", request.block_size)
        .with("state", request.state_base64);
    crate::shared::trace("parent: open");
    let info = session.ask(open, Duration::from_secs(30));
    crate::shared::trace(&format!("parent: reply {}", info.is_some() as i32));
    session.child_attached();
    if let Some(info) = &info {
        if fresh || process.pid() == 0 {
            process.set_pid(info.get_int("pid").unwrap_or(0) as i32);
            let _ = process.watch_exit();
        }
    }
    let Some(info) = info else {
        return Err("the plugin process did not respond".to_owned());
    };
    if info.get_bool("ok") != Some(true) {
        return Err(info.get_str("error").unwrap_or("").to_owned());
    }
    crate::shared::trace("parent: proxy ready");
    Ok(RemotePlugin::with_session(session, &info))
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

    #[test]
    fn the_group_key_prefixes_32bit_groups_only() {
        assert_eq!(ProcessGroups::key("", true), "");
        assert_eq!(ProcessGroups::key("", false), "");
        assert_eq!(ProcessGroups::key("vendor:acme", false), "vendor:acme");
        assert_eq!(ProcessGroups::key("vendor:acme", true), "32|vendor:acme");
        assert_eq!(ProcessGroups::key("all", true), "32|all");
    }

    #[test]
    fn a_group_joins_its_live_process_and_replaces_a_dead_one() {
        let groups = ProcessGroups::new();
        let make = || Arc::new(SandboxProcess::new("g", false, Box::new(FakeLink::default())));
        let (first, fresh) = groups.join_or_create("g", make);
        assert!(fresh);
        let (second, fresh) = groups.join_or_create("g", make);
        assert!(!fresh);
        assert!(Arc::ptr_eq(&first, &second));
        assert_eq!(groups.process_count(), 1);
        // a dead process is not joined: a new one takes its place
        first.mark_dead(true);
        let (third, fresh) = groups.join_or_create("g", make);
        assert!(fresh);
        assert!(!Arc::ptr_eq(&first, &third));
        assert_eq!(groups.process_count(), 1);
        assert!(Arc::ptr_eq(&groups.get("g").unwrap(), &third));
    }

    #[test]
    fn an_empty_key_is_never_registered() {
        let groups = ProcessGroups::new();
        let make = || Arc::new(SandboxProcess::new("", false, Box::new(FakeLink::default())));
        let (a, fresh_a) = groups.join_or_create("", make);
        let (b, fresh_b) = groups.join_or_create("", make);
        assert!(fresh_a && fresh_b);
        assert!(!Arc::ptr_eq(&a, &b));
        assert_eq!(groups.process_count(), 0);
        assert_eq!(groups.groups.lock().unwrap().len(), 0);
    }

    #[test]
    fn ended_groups_are_pruned_when_a_process_starts() {
        let groups = ProcessGroups::new();
        {
            let (process, _) =
                groups.join_or_create("old", || Arc::new(SandboxProcess::new("old", false, Box::new(FakeLink::default()))));
            drop(process);
        }
        assert_eq!(groups.groups.lock().unwrap().len(), 1); // the weak entry stays until the next start
        let _ = groups.join_or_create("new", || Arc::new(SandboxProcess::new("new", false, Box::new(FakeLink::default()))));
        let map = groups.groups.lock().unwrap();
        assert_eq!(map.len(), 1);
        assert!(map.contains_key("new"));
    }

    /// A link whose sends can be switched to failing; records every attempt's sequence number.
    #[derive(Clone, Default)]
    struct FailingLink {
        attempts: Arc<(Mutex<Vec<i32>>, Condvar)>,
        fail: Arc<std::sync::atomic::AtomicBool>,
        sent: Arc<(Mutex<Vec<Vec<u8>>>, Condvar)>,
    }

    impl FailingLink {
        fn attempt_seqs(&self) -> Vec<i32> {
            self.attempts.0.lock().unwrap().clone()
        }

        fn wait_sent(&self) -> Vec<u8> {
            let (lock, cv) = &*self.sent;
            let mut queue = lock.lock().unwrap();
            while queue.is_empty() {
                queue = cv.wait(queue).unwrap();
            }
            queue.remove(0)
        }
    }

    impl MessageLink for FailingLink {
        fn send(&self, data: Vec<u8>) -> bool {
            let seq = Message::decode(&data).unwrap().get_int("seq").unwrap_or(0) as i32;
            self.attempts.0.lock().unwrap().push(seq);
            if self.fail.load(Ordering::Acquire) {
                return false;
            }
            let (lock, cv) = &*self.sent;
            lock.lock().unwrap().push(data);
            cv.notify_all();
            true
        }
    }

    struct SlowDrop {
        started: std::sync::mpsc::Sender<()>,
        done: Arc<AtomicBool>,
    }

    impl Drop for SlowDrop {
        fn drop(&mut self) {
            let _ = self.started.send(());
            thread::sleep(Duration::from_millis(80));
            self.done.store(true, Ordering::Release);
        }
    }

    #[test]
    fn a_retired_session_ends_off_thread_and_finish_waits_for_it() {
        let retirements = Retirements::new();
        let (started, wait) = std::sync::mpsc::channel();
        let done = Arc::new(AtomicBool::new(false));
        retirements.retire(Some(SlowDrop { started, done: Arc::clone(&done) }));
        wait.recv_timeout(Duration::from_secs(2)).unwrap(); // the teardown thread is dropping it
        assert_eq!(retirements.running(), 1);
        assert!(!retirements.finish(Duration::from_millis(1))); // still running
        assert!(retirements.finish(Duration::from_secs(2)));
        assert!(done.load(Ordering::Acquire));
        assert_eq!(retirements.running(), 0);
        retirements.retire::<SlowDrop>(None); // nothing to retire
        assert!(retirements.finish(Duration::from_millis(0)));
    }

    #[test]
    fn every_retirement_is_counted_and_finished() {
        struct Counted(Arc<std::sync::atomic::AtomicUsize>);
        impl Drop for Counted {
            fn drop(&mut self) {
                self.0.fetch_add(1, Ordering::AcqRel);
            }
        }
        let retirements = Retirements::new();
        let count = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        for _ in 0..4 {
            retirements.retire(Some(Counted(Arc::clone(&count))));
        }
        assert!(retirements.finish(Duration::from_secs(5)));
        assert_eq!(count.load(Ordering::Acquire), 4);
        assert_eq!(retirements.running(), 0);
    }

    // --- createSandboxedPlugin -------------------------------------------------------------

    struct BlockingExit(std::sync::Mutex<std::sync::mpsc::Receiver<i32>>);
    impl ExitWatch for BlockingExit {
        fn pid(&self) -> u32 {
            4242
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

    struct CreateLauncher {
        link: FakeLink,
        replies: Arc<Mutex<Option<std::sync::mpsc::Receiver<Message>>>>,
        launches: Arc<std::sync::atomic::AtomicUsize>,
        programs: Arc<Mutex<Vec<PathBuf>>>,
        /// Kept alive for the test's scope, so the exit watch blocks (the child has not ended).
        exit_senders: Arc<Mutex<Vec<mpsc::Sender<i32>>>>,
        fail: bool,
    }

    impl ProcessLauncher for CreateLauncher {
        fn launch(&self, spec: &LaunchSpec) -> std::io::Result<Launched> {
            self.launches.fetch_add(1, Ordering::AcqRel);
            self.programs.lock().unwrap().push(spec.program.clone());
            assert_eq!(spec.args, vec!["--lynx-plugin-host:stdio".to_owned()]);
            if self.fail {
                return Err(std::io::Error::new(std::io::ErrorKind::Other, "no child"));
            }
            let (exit_tx, exit_rx) = mpsc::channel::<i32>();
            self.exit_senders.lock().unwrap().push(exit_tx);
            let incoming = self.replies.lock().unwrap().take();
            Ok(Launched {
                link: Box::new(self.link.clone()),
                exit: Arc::new(BlockingExit(std::sync::Mutex::new(exit_rx))),
                incoming,
            })
        }
    }

    fn opened_template(ok: bool) -> Message {
        let mut params = Message::new("params");
        params.append_child(Message::new("p").with("name", "Gain").with("id", "gain"));
        Message::new("opened")
            .with("ok", ok)
            .with("pid", 777)
            .with("ins", 2)
            .with("outs", 2)
            .with_child(params)
    }

    /// The child side of the fake pipe: answers each `open` (checking what the parent sent) with
    /// `template` carrying the request's sequence number.
    fn responder(link: FakeLink, tx: Sender<Message>, template: Message, times: usize) -> thread::JoinHandle<()> {
        thread::spawn(move || {
            for _ in 0..times {
                let request = Message::decode(&link.wait_sent()).unwrap();
                assert_eq!(request.kind, "open");
                assert!(request.get_str("shm").unwrap().starts_with("LYNX-sandbox-"));
                assert!(request.get_str("description").unwrap().contains("Test Synth"));
                assert_eq!(request.get_f64("sampleRate"), Some(48000.0));
                assert_eq!(request.get_int("blockSize"), Some(512));
                let mut reply = template.clone();
                reply.set("seq", request.get_int("seq").unwrap());
                tx.send(reply).unwrap();
            }
        })
    }

    fn create_launcher(
        replies: std::sync::mpsc::Receiver<Message>,
    ) -> (CreateLauncher, FakeLink, Arc<std::sync::atomic::AtomicUsize>, Arc<Mutex<Vec<PathBuf>>>) {
        let link = FakeLink::default();
        let launches = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let programs = Arc::new(Mutex::new(Vec::new()));
        (
            CreateLauncher {
                link: link.clone(),
                replies: Arc::new(Mutex::new(Some(replies))),
                launches: Arc::clone(&launches),
                programs: Arc::clone(&programs),
                exit_senders: Arc::new(Mutex::new(Vec::new())),
                fail: false,
            },
            link,
            launches,
            programs,
        )
    }

    fn test_description(name: &str) -> PluginDescription {
        PluginDescription {
            name: name.to_owned(),
            plugin_format_name: "VST3".to_owned(),
            file_or_identifier: "/plugins/Test Synth.vst3".to_owned(),
            ..Default::default()
        }
    }

    fn make_session(process: Arc<SandboxProcess>) -> Option<Arc<SandboxSession>> {
        Some(Arc::new(SandboxSession::new(process, Box::new(FakeDoorbells::default()), next_sandbox_base_name())))
    }

    fn request<'a>(description: &'a PluginDescription, group: &'a str, bridged32: bool, bridge: &'a Path, current: &'a Path) -> CreateSandboxedPlugin<'a> {
        CreateSandboxedPlugin {
            description,
            sample_rate: 48000.0,
            block_size: 512,
            state_base64: "",
            group,
            bridged32,
            bridge_executable: bridge,
            current_executable: current,
        }
    }

    #[test]
    fn create_joins_the_group_process_and_the_proxy_owns_its_session() {
        let (tx, rx) = mpsc::channel();
        let (launcher, link, launches, _) = create_launcher(rx);
        let child = responder(link.clone(), tx, opened_template(true), 2);
        let groups = ProcessGroups::new();
        let description = test_description("CreateJoin Test Synth");
        let current = Path::new("/bin/lynx");
        let bridge = Path::new("/bin/lynx-bridge32.exe");

        let first = create_sandboxed_plugin(&request(&description, "vendor:acme", false, bridge, current), &groups, &launcher, make_session, |_| {})
            .unwrap();
        assert_eq!(first.group, "vendor:acme");
        assert_eq!(first.process_id(), 777);
        assert_eq!(first.session().unwrap().slot(), 0);
        assert_eq!(launches.load(Ordering::Acquire), 1);

        let second = create_sandboxed_plugin(&request(&description, "vendor:acme", false, bridge, current), &groups, &launcher, make_session, |_| {})
            .unwrap();
        assert_eq!(second.session().unwrap().slot(), 1); // joined the running process: no second child
        assert_eq!(launches.load(Ordering::Acquire), 1);
        assert_eq!(groups.process_count(), 1);

        first.hang_for_test();
        second.crash_for_test();
        let sent: Vec<Message> = link.sent().iter().map(|data| Message::decode(data).unwrap()).collect();
        let hang = sent.iter().find(|m| m.kind == "hang").unwrap();
        assert_eq!(hang.get_int("slot"), Some(0));
        let crash = sent.iter().find(|m| m.kind == "crash").unwrap();
        assert_eq!(crash.get_int("slot"), Some(1));
        assert!(!first.is_dead() && !second.is_dead());

        // the process dies: both proxies are dead, and both deaths are recorded (not alone: two in it)
        first.session().unwrap().owner().mark_dead(true);
        assert!(first.is_dead() && second.is_dead());
        let deaths: Vec<_> = crate::sandbox::plugin_sandbox_deaths()
            .into_iter()
            .filter(|d| d.plugin == "CreateJoin Test Synth")
            .collect();
        assert_eq!(deaths.len(), 2);
        assert!(deaths.iter().all(|d| d.crashed && !d.alone && !d.bits32 && d.group == "vendor:acme"));
        child.join().unwrap();
    }

    #[test]
    fn a_32bit_plugin_runs_in_the_bridge_as_its_own_group() {
        let (tx, rx) = mpsc::channel();
        let (launcher, link, launches, programs) = create_launcher(rx);
        let child = responder(link, tx, opened_template(true), 1);
        let groups = ProcessGroups::new();
        let description = test_description("Bridge32 Test Synth");
        let bridge = std::env::current_exe().unwrap(); // a file that exists
        let current = Path::new("/bin/lynx");

        let plugin =
            create_sandboxed_plugin(&request(&description, "vendor:acme", true, &bridge, current), &groups, &launcher, make_session, |_| {})
                .unwrap();
        assert!(plugin.is_bridged32());
        assert_eq!(plugin.group, "32|vendor:acme");
        assert_eq!(launches.load(Ordering::Acquire), 1);
        assert_eq!(programs.lock().unwrap().as_slice(), &[bridge]);
        child.join().unwrap();
    }

    #[test]
    fn create_failures_carry_the_cpp_error_strings() {
        let description = test_description("Errors Test Synth");
        let current = Path::new("/bin/lynx");

        // a 32-bit plugin without the bridge executable: never launched
        let (launcher, link, launches, _) = create_launcher(mpsc::channel().1);
        let missing = Path::new("/nonexistent-lynx-dir/LYNX-bridge32.exe");
        let error = create_sandboxed_plugin(&request(&description, "", true, missing, current), &ProcessGroups::new(), &launcher, make_session, |_| {})
            .unwrap_err();
        assert_eq!(error, "a 32-bit plugin, and the 32-bit bridge (LYNX-bridge32.exe) is missing");
        assert_eq!(launches.load(Ordering::Acquire), 0);
        drop(link);

        // the child does not start
        let (mut launcher, _, _, _) = create_launcher(mpsc::channel().1);
        launcher.fail = true;
        let groups = ProcessGroups::new();
        let error = create_sandboxed_plugin(&request(&description, "g", false, current, current), &groups, &launcher, make_session, |_| {})
            .unwrap_err();
        assert_eq!(error, "could not start the plugin process");
        assert_eq!(groups.process_count(), 0);

        // shared memory unavailable: the session factory says no
        let (launcher, _, _, _) = create_launcher(mpsc::channel().1);
        let error = create_sandboxed_plugin(&request(&description, "", false, current, current), &ProcessGroups::new(), &launcher, |_| None, |_| {})
            .unwrap_err();
        assert_eq!(error, "shared memory unavailable");

        // the child answers but the plugin does not open: its error comes back
        let (tx, rx) = mpsc::channel();
        let (launcher, link, _, _) = create_launcher(rx);
        let child = responder(link, tx, Message::new("opened").with("ok", false).with("error", "no such plugin"), 1);
        let error = create_sandboxed_plugin(&request(&description, "", false, current, current), &ProcessGroups::new(), &launcher, make_session, |_| {})
            .unwrap_err();
        assert_eq!(error, "no such plugin");
        child.join().unwrap();
    }

    #[test]
    fn session_names_are_the_cpp_shape_and_never_repeat() {
        assert_eq!(sandbox_base_name(4242, 3), "LYNX-sandbox-4242-3");
        let first = next_sandbox_base_name();
        let second = next_sandbox_base_name();
        assert!(first.starts_with(&format!("LYNX-sandbox-{}-", std::process::id())));
        let suffix = |name: &str| name.rsplit('-').next().unwrap().parse::<u64>().unwrap();
        assert!(suffix(&second) > suffix(&first));
    }

    #[test]
    fn a_timed_out_block_records_a_hang_death_for_this_session_alone() {
        let link = FakeLink::default();
        let process = Arc::new(SandboxProcess::new("vendor:timeout", true, Box::new(link)));
        let session = SandboxSession::new(Arc::clone(&process), Box::new(FakeDoorbells::default()), "n");
        session.set_plugin_name("TimeoutDeath Test Synth");
        assert!(!session.run_block(1)); // no answer: it stopped responding, it did not crash
        assert!(session.is_dead());
        assert!(!process.is_dead());
        let deaths: Vec<_> = crate::sandbox::plugin_sandbox_deaths()
            .into_iter()
            .filter(|d| d.plugin == "TimeoutDeath Test Synth")
            .collect();
        assert_eq!(deaths.len(), 1);
        assert!(!deaths[0].crashed && deaths[0].alone && deaths[0].bits32 && deaths[0].group == "vendor:timeout");
        // a second death of the same session is not recorded again
        session.mark_dead();
        assert_eq!(crate::sandbox::plugin_sandbox_deaths().iter().filter(|d| d.plugin == "TimeoutDeath Test Synth").count(), 1);
    }

    #[test]
    fn slots_are_never_reused_and_the_live_count_tracks_sessions() {
        // SandboxProcess::nextSlot is a plain counter: a dropped session's slot stays dropped.
        let link = FakeLink::default();
        let process = process(&link);
        let first = SandboxSession::new(Arc::clone(&process), Box::new(FakeDoorbells::default()), "a");
        let second = SandboxSession::new(Arc::clone(&process), Box::new(FakeDoorbells::default()), "b");
        let third = SandboxSession::new(Arc::clone(&process), Box::new(FakeDoorbells::default()), "c");
        assert_eq!((first.slot(), second.slot(), third.slot()), (0, 1, 2));
        assert_eq!(process.plugin_count(), 3);

        drop(second);
        assert_eq!(process.plugin_count(), 2);
        let closes: Vec<_> = link.sent().iter().map(|d| Message::decode(d).unwrap()).filter(|m| m.kind == "close").collect();
        assert_eq!(closes.len(), 1);
        assert_eq!(closes[0].get_int("slot"), Some(1));

        let fourth = SandboxSession::new(Arc::clone(&process), Box::new(FakeDoorbells::default()), "d");
        assert_eq!(fourth.slot(), 3); // not 1: slots are never recycled
        assert_eq!(process.plugin_count(), 3);

        // a dead process's sessions neither ask nor tell
        process.mark_dead(true);
        let sent_before = link.sent().len();
        assert!(first.is_dead() && fourth.is_dead());
        assert_eq!(first.ask(Message::new("getState"), Duration::from_secs(1)), None);
        first.tell(Message::new("hang"));
        assert_eq!(link.sent().len(), sent_before);
    }

    #[test]
    fn a_failed_send_consumes_a_sequence_but_kills_nothing() {
        // SandboxProcess::ask: ++sequence happens before the send; a failed send returns {} and
        // marks nothing dead (only a timeout does).
        let link = FailingLink::default();
        link.fail.store(true, Ordering::Release);
        let process = Arc::new(SandboxProcess::new("g", false, Box::new(link.clone())));
        assert_eq!(process.ask(Message::new("open"), Duration::from_secs(5)), None);
        assert!(!process.is_dead());
        assert_eq!(link.attempt_seqs(), vec![1]);

        link.fail.store(false, Ordering::Release);
        let responder = {
            let process = Arc::clone(&process);
            let link = link.clone();
            thread::spawn(move || {
                let request = Message::decode(&link.wait_sent()).unwrap();
                let seq = request.get_int("seq").unwrap();
                process.handle_message(Message::new("opened").with("seq", seq).with("ok", true), &mut |_| {});
            })
        };
        let reply = process.ask(Message::new("open"), Duration::from_secs(5)).unwrap();
        assert_eq!(reply.get_bool("ok"), Some(true));
        responder.join().unwrap();
        assert_eq!(link.attempt_seqs(), vec![1, 2]); // the failed attempt kept its sequence
        assert!(!process.is_dead());

        // a dead process asks nothing at all: no send, no sequence spent
        process.mark_dead(true);
        assert_eq!(process.ask(Message::new("open"), Duration::from_secs(5)), None);
        assert_eq!(link.attempt_seqs(), vec![1, 2]);
    }

    #[test]
    fn a_reply_without_a_sequence_is_never_taken_for_the_waiting_request() {
        let link = FakeLink::default();
        let process = process(&link);
        let responder = {
            let process = Arc::clone(&process);
            let link = link.clone();
            thread::spawn(move || {
                let request = Message::decode(&link.wait_sent()).unwrap();
                let seq = request.get_int("seq").unwrap();
                process.handle_message(Message::new("opened"), &mut |_| {}); // no seq at all
                process.handle_message(Message::new("opened").with("seq", seq).with("ok", true), &mut |_| {});
            })
        };
        let reply = process.ask(Message::new("open"), Duration::from_secs(5)).unwrap();
        assert_eq!(reply.get_bool("ok"), Some(true));
        responder.join().unwrap();
    }

    #[test]
    fn closing_suppresses_the_death_record_but_not_the_death() {
        // SandboxProcess::markDead while closing: the reply waiters wake, the sessions are not
        // marked or recorded (the destructor is already ending them).
        let link = FakeLink::default();
        let process = process(&link);
        let session = SandboxSession::new(Arc::clone(&process), Box::new(FakeDoorbells::default()), "n");
        session.set_plugin_name("ClosingDeath Test Synth");
        process.set_closing();
        process.mark_dead(true);
        assert!(process.is_dead());
        assert!(session.is_dead()); // through its process
        assert_eq!(
            crate::sandbox::plugin_sandbox_deaths().iter().filter(|d| d.plugin == "ClosingDeath Test Synth").count(),
            0
        );
    }

    #[test]
    fn a_failed_group_start_registers_nothing_and_keeps_the_old_entry() {
        // createSandboxedPlugin: a failed start returns the error before the group is registered
        // or the ended entries pruned; a held dead process still answers get() but counts nowhere.
        let groups = ProcessGroups::new();
        let failed = groups.join_or_start("g", || Err("could not start the plugin process".to_owned()));
        assert_eq!(failed.err().unwrap(), "could not start the plugin process");
        assert!(groups.get("g").is_none());
        assert_eq!(groups.process_count(), 0);
        assert_eq!(groups.groups.lock().unwrap().len(), 0);

        let make = || Arc::new(SandboxProcess::new("g", false, Box::new(FakeLink::default())));
        let (old, _) = groups.join_or_create("g", make);
        old.mark_dead(true);
        assert!(Arc::ptr_eq(&groups.get("g").unwrap(), &old)); // held, though dead
        assert_eq!(groups.process_count(), 0);

        let failed = groups.join_or_start("g", || Err("could not start the plugin process".to_owned()));
        assert!(failed.is_err());
        assert!(Arc::ptr_eq(&groups.get("g").unwrap(), &old)); // the old entry survives a failed start

        let (new, fresh) = groups.join_or_create("g", make);
        assert!(fresh);
        assert!(!Arc::ptr_eq(&new, &old));
        assert_eq!(groups.process_count(), 1);
    }

    #[test]
    fn the_message_reader_delivers_replies_and_keys_and_takes_the_pipe_once() {
        // SandboxProcess::readMessages: the worker's messages on a thread of its own; a key goes to the
        // UI, a reply completes its request, and the incoming side is taken (one reader only).
        let link = FakeLink::default();
        let process = process(&link);
        let (incoming_tx, incoming_rx) = mpsc::channel();
        *process.incoming.lock().unwrap() = Some(incoming_rx);
        let keys = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&keys);
        let reader = process.read_messages(move |key| seen.lock().unwrap().push(key)).unwrap();

        let responder = {
            let link = link.clone();
            let incoming_tx = incoming_tx.clone();
            thread::spawn(move || {
                let request = Message::decode(&link.wait_sent()).unwrap();
                let seq = request.get_int("seq").unwrap();
                incoming_tx.send(Message::new("key").with("code", 32).with("mods", 0).with("char", 65)).unwrap();
                incoming_tx.send(Message::new("opened").with("seq", seq).with("ok", true)).unwrap();
            })
        };
        let reply = process.ask(Message::new("open"), Duration::from_secs(5)).unwrap();
        assert_eq!(reply.get_bool("ok"), Some(true));
        responder.join().unwrap();
        assert_eq!(*keys.lock().unwrap(), vec![KeyPress { code: 32, mods: 0, character: 65 }]);

        // the pipe is taken: no second reader; the first ends when the child's side closes
        assert!(process.read_messages(|_| {}).is_none());
        drop(incoming_tx);
        reader.join().unwrap();
    }

    #[test]
    fn alone_counts_only_the_sessions_still_in_the_process() {
        // SandboxProcess::markDead passes `sessions.size() == 1`; a session that already ended is
        // removed by its destructor, so the last one left is recorded as alone.
        let link = FakeLink::default();
        let process = process(&link);
        let kept = SandboxSession::new(Arc::clone(&process), Box::new(FakeDoorbells::default()), "n");
        kept.set_plugin_name("AloneAfterDrop Test Synth");
        let dropped = SandboxSession::new(Arc::clone(&process), Box::new(FakeDoorbells::default()), "n");
        dropped.set_plugin_name("AloneAfterDrop Other Synth");
        assert_eq!(process.plugin_count(), 2);
        drop(dropped);
        assert_eq!(process.plugin_count(), 1);

        process.mark_dead(true);
        let deaths: Vec<_> = crate::sandbox::plugin_sandbox_deaths()
            .into_iter()
            .filter(|d| d.plugin == "AloneAfterDrop Test Synth")
            .collect();
        assert_eq!(deaths.len(), 1);
        assert!(deaths[0].alone && deaths[0].crashed);
        assert!(crate::sandbox::plugin_sandbox_deaths().iter().all(|d| d.plugin != "AloneAfterDrop Other Synth"));
    }

    #[test]
    fn a_session_of_a_dead_process_never_signals_a_block() {
        // SandboxSession::runBlock: a dead session returns before channel.signalRequest().
        let link = FakeLink::default();
        let process = process(&link);
        let doorbells = Arc::new(FakeDoorbells::default());
        let session = SandboxSession::new(Arc::clone(&process), Box::new(Arc::clone(&doorbells)), "n");
        process.mark_dead(true);
        assert!(!session.run_block(1));
        assert!(!doorbells.wait_request(1));
    }

    #[test]
    fn a_closing_death_still_wakes_a_waiting_request() {
        // SandboxProcess::markDead signals the reply wait before it checks `closing` (the destructor
        // suppresses the death record, not the wake-up).
        let link = FakeLink::default();
        let process = process(&link);
        process.set_closing();
        let waiter = {
            let process = Arc::clone(&process);
            thread::spawn(move || process.ask(Message::new("open"), Duration::from_secs(30)))
        };
        let _request = link.wait_sent();
        let start = std::time::Instant::now();
        process.mark_dead(true);
        assert_eq!(waiter.join().unwrap(), None);
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn the_sequence_wraps_like_the_cpp_int_counter() {
        // `++sequence` on the C++ int: the wrapped value is still matched exactly, never confused with
        // the previous request.
        let link = FakeLink::default();
        let process = process(&link);
        process.ask.lock().unwrap().sequence = i32::MAX;
        let responder = {
            let process = Arc::clone(&process);
            let link = link.clone();
            thread::spawn(move || {
                let request = Message::decode(&link.wait_sent()).unwrap();
                assert_eq!(request.get_int("seq"), Some(i32::MIN as i64));
                let seq = request.get_int("seq").unwrap();
                process.handle_message(Message::new("opened").with("seq", seq), &mut |_| {});
            })
        };
        assert_eq!(process.ask(Message::new("open"), Duration::from_secs(5)).unwrap().kind, "opened");
        responder.join().unwrap();
    }

    #[test]
    fn a_joined_process_without_a_pid_adopts_the_reply_pid() {
        // createSandboxedPlugin: `info.isValid() && (fresh || process->pid == 0)` starts the watch;
        // a joined process that never had a pid gets the child's.
        let link = FakeLink::default();
        let groups = ProcessGroups::new();
        let (process, fresh) =
            groups.join_or_create("join:pid", || Arc::new(SandboxProcess::new("join:pid", false, Box::new(link.clone()))));
        assert!(fresh);
        assert_eq!(process.pid(), 0);
        let (incoming_tx, incoming_rx) = mpsc::channel();
        *process.incoming.lock().unwrap() = Some(incoming_rx);
        let reader = process.read_messages(|_| {}).unwrap();
        let responder = {
            let link = link.clone();
            thread::spawn(move || {
                let request = Message::decode(&link.wait_sent()).unwrap();
                let seq = request.get_int("seq").unwrap();
                incoming_tx.send(opened_template(true).with("seq", seq)).unwrap(); // pid 777
            })
        };
        let (launcher, _, launches, _) = create_launcher(mpsc::channel().1);
        let description = test_description("JoinedPid Test Synth");
        let current = Path::new("/bin/lynx");
        let plugin =
            create_sandboxed_plugin(&request(&description, "join:pid", false, current, current), &groups, &launcher, make_session, |_| {})
                .unwrap();
        responder.join().unwrap();
        assert_eq!(launches.load(Ordering::Acquire), 0); // joined: no second child
        assert_eq!(process.pid(), 777);
        assert_eq!(plugin.process_id(), 777);
        assert_eq!(plugin.session().unwrap().slot(), 0);
        process.mark_dead(true);
        reader.join().unwrap();
    }

    #[test]
    fn a_group_started_by_many_threads_is_created_once() {
        // groupsLock in the C++: exactly one start per key, and every caller gets that process.
        let groups = Arc::new(ProcessGroups::new());
        let starts = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let groups = Arc::clone(&groups);
                let starts = Arc::clone(&starts);
                thread::spawn(move || {
                    groups.join_or_create("shared", || {
                        starts.fetch_add(1, Ordering::AcqRel);
                        Arc::new(SandboxProcess::new("shared", false, Box::new(FakeLink::default())))
                    })
                })
            })
            .collect();
        let results: Vec<_> = handles.into_iter().map(|handle| handle.join().unwrap()).collect();
        assert_eq!(starts.load(Ordering::Acquire), 1);
        assert_eq!(results.iter().filter(|(_, fresh)| *fresh).count(), 1);
        let first = &results[0].0;
        assert!(results.iter().all(|(process, _)| Arc::ptr_eq(process, first)));
        assert_eq!(groups.process_count(), 1);
    }

    #[test]
    fn without_an_exit_watch_the_process_controls_are_no_ops() {
        // The portable side of SandboxProcess's process handle: no watch means no pid from it, no wait
        // and nothing to kill; the pid it was told stays.
        let link = FakeLink::default();
        let process = Arc::new(SandboxProcess::new("g", false, Box::new(link)));
        process.set_pid(55);
        assert_eq!(process.pid(), 55);
        assert_eq!(process.try_wait(), None);
        assert!(process.kill().is_ok());
        assert!(process.watch_exit().is_none());
    }
}

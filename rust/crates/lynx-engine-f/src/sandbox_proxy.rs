//! The sandbox proxy / child-process state machines of `src/engine/PluginSandbox.cpp`, over the protocol
//! already ported in `lynx-bridge` (pipe, sessions, shared block, the proxy) and `lynx-bridge-b` (the
//! worker loop, the death ring, the teardown retirements): opening a plugin in a group child process,
//! running its blocks, noticing its death once, and retiring its session on its own thread.
//!
//! The OS launch (the pipe and the exit watch) stays behind `lynx_bridge::parent::ProcessLauncher`;
//! tests drive it with a fake launcher and a fake answering child. The child side is
//! [`ChildSide`] over `lynx_bridge::child::Worker` and the `lynx-bridge-b` worker loop.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use lynx_bridge::audio::{AudioBuffer, TimedParam};
use lynx_bridge::channel::Doorbells;
use lynx_bridge::child::{Control as ChildControl, SandboxHost, Worker};
use lynx_bridge::message::Message;
use lynx_bridge::parent::{ProcessLauncher, SandboxProcess, SandboxSession};
use lynx_bridge::plugin::PluginDescription;
use lynx_bridge::plugin_host::open_message;
use lynx_bridge::remote::RemotePlugin;
use lynx_bridge::shared::{Midi, PositionInfo, SharedBlock};
use lynx_bridge_b::supervise;
use lynx_bridge_b::wire::Tree;
use lynx_bridge_b::worker::{run_worker, MessageCodec, WorkerChannel, WorkerExit};

use crate::plugin_sandbox::{DeathLog, GroupRegistry, Retirements, SandboxDeath, TeardownSpawner};

/// The group key a plugin joins (`sandboxGroupFor` + the 32-bit bridge's own group).
pub fn process_group_key(group: &str, bits32: bool) -> String {
    lynx_bridge_b::lifecycle::process_group_key(group, bits32)
}

/// The running group processes: a plugin of a group joins its process while it lives and is not dead.
#[derive(Default)]
pub struct SandboxPool {
    groups: GroupRegistry<SandboxProcess>,
}

impl SandboxPool {
    pub fn new() -> Self {
        Self::default()
    }

    /// The group's running process, or a new child launched through `launcher` (fresh = just launched).
    /// A dead group's entry is pruned first, so a crashed process is never joined again.
    pub fn join_or_launch(
        &mut self,
        group_key: &str,
        bits32: bool,
        launcher: &impl ProcessLauncher,
        executable: &Path,
    ) -> Result<(Arc<SandboxProcess>, bool), String> {
        if let Some(alive) = self.groups.get(group_key) {
            if !alive.is_dead() {
                return Ok((alive, false));
            }
        }
        let spec = lynx_bridge::parent::LaunchSpec::worker(executable, lynx_bridge::child::PLUGIN_SANDBOX_ID);
        let launched = launcher
            .launch(&spec)
            .map_err(|e| if bits32 { format!("could not start the 32-bit bridge: {e}") } else { format!("could not start the plugin process: {e}") })?;
        let process = Arc::new(SandboxProcess::from_launched(group_key.to_string(), bits32, launched));
        self.groups.insert(group_key, Arc::clone(&process));
        Ok((process, true))
    }

    /// Drops the groups whose process ended.
    pub fn prune_dead(&mut self) {
        self.groups.retain_alive(|p| !p.is_dead());
    }

    pub fn live_count(&self) -> usize {
        self.groups.live_count()
    }
}

/// Where one sandboxed plugin's proxy stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ProxyState {
    /// The `open` request is out (transient inside `open`).
    #[default]
    Opening,
    /// The child answered `ok`: blocks, parameters and state go through.
    Ready,
    /// The child died, hung, or stopped answering: blocks are silence, recorded once.
    Dead,
    /// The session is being ended on a teardown thread.
    Closing,
    /// Ended.
    Closed,
}

/// The parent's proxy of one plugin in a sandbox child (`RemotePlugin` + its session).
pub struct SandboxProxy {
    session: Option<SandboxSession>,
    remote: RemotePlugin,
    shared: Box<SharedBlock>,
    state: ProxyState,
    plugin_name: String,
    dead: Option<SandboxDeath>,
}

impl SandboxProxy {
    /// `createSandboxedPlugin`'s session half: ask the child to open the plugin (30 s), take the
    /// `opened` reply as the proxy. `Err` is the child's error, or that it did not respond.
    pub fn open(
        process: Arc<SandboxProcess>,
        doorbells: Box<dyn Doorbells>,
        shm_name: impl Into<String>,
        description: &PluginDescription,
        sample_rate: f64,
        block_size: i32,
        state_b64: &str,
        bits32: bool,
        group: impl Into<String>,
    ) -> Result<Self, String> {
        let group = group.into();
        let session = SandboxSession::new(process, doorbells, shm_name.into());
        let message = open_message(description, session.name(), sample_rate, block_size, state_b64);
        let reply = session.ask(message, Duration::from_secs(30));
        match reply {
            Some(reply) if reply.get_bool("ok") == Some(true) => {
                let remote = RemotePlugin::new(&reply, bits32, group);
                Ok(Self {
                    session: Some(session),
                    remote,
                    shared: Box::new(SharedBlock::new()),
                    state: ProxyState::Ready,
                    plugin_name: description.name.clone(),
                    dead: None,
                })
            }
            Some(reply) => Err(reply.get_str("error").unwrap_or("the plugin process refused the plugin").to_string()),
            None => Err("the plugin process did not respond".to_string()),
        }
    }

    pub fn state(&self) -> ProxyState {
        self.state
    }

    pub fn is_dead(&self) -> bool {
        self.state == ProxyState::Dead || self.session.as_ref().is_some_and(|s| s.is_dead())
    }

    /// The death recorded when this proxy died (once), for the UI's death log.
    pub fn death(&self) -> Option<&SandboxDeath> {
        self.dead.as_ref()
    }

    /// Marks the proxy dead (the process ended or stopped answering): recorded once, `crashed` is the
    /// child's end rather than a hang. A closing proxy records nothing.
    pub fn note_dead(&mut self, crashed: bool) {
        if self.state != ProxyState::Ready {
            return;
        }
        self.state = ProxyState::Dead;
        let alone = self.session.as_ref().is_some_and(|s| s.owner().plugin_count() <= 1);
        let death = SandboxDeath {
            plugin: self.plugin_name.clone(),
            crashed,
            bits32: self.remote.bits32,
            group: self.remote.group.clone(),
            alone,
        };
        supervise::record_death(&death.plugin, &death.group, death.crashed, death.bits32, death.alone);
        self.dead = Some(death);
    }

    /// Polls the session: a dead session noticed here is a crashed child (its process ended or its
    /// connection broke), unless a block timeout already recorded the hang.
    pub fn poll_dead(&mut self) -> bool {
        if self.state == ProxyState::Ready && self.session.as_ref().is_some_and(|s| s.is_dead()) {
            self.note_dead(true);
        }
        self.state == ProxyState::Dead
    }

    pub fn remote(&self) -> &RemotePlugin {
        &self.remote
    }

    pub fn latency(&self) -> i32 {
        self.remote.latency()
    }

    /// The plugin group this proxy's process hosts (`sandboxGroupOf`).
    pub fn group(&self) -> &str {
        &self.remote.group
    }

    /// Whether the proxy runs through the 32-bit bridge (`isBridged32`).
    pub fn is_bridged32(&self) -> bool {
        self.remote.bits32
    }

    /// The child process's id (`sandboxedPluginProcessId`; 0 when the plugin did not report one).
    pub fn process_id(&self) -> i32 {
        self.remote.pid
    }

    /// FL's wrapper Settings › GUI: whether the editor is DPI-aware and whether it is sized in logical
    /// pixels (`setSandboxedEditorScaling`).
    pub fn set_editor_scaling(&self, dpi_aware: bool, scale_editor_dimensions: bool) {
        self.remote.dpi_aware.store(dpi_aware, std::sync::atomic::Ordering::Release);
        self.remote.scale_editor_dimensions.store(scale_editor_dimensions, std::sync::atomic::Ordering::Release);
    }

    /// The editor scaling now (`dpi_aware`, `scale_editor_dimensions`).
    pub fn editor_scaling(&self) -> (bool, bool) {
        (
            self.remote.dpi_aware.load(std::sync::atomic::Ordering::Acquire),
            self.remote.scale_editor_dimensions.load(std::sync::atomic::Ordering::Acquire),
        )
    }

    /// Asks the child to hang forever (`hangSandboxedPluginForTest`).
    pub fn hang_for_test(&self) {
        self.tell_test("hang");
    }

    /// Asks the child to crash (`crashSandboxedPluginForTest`).
    pub fn crash_for_test(&self) {
        self.tell_test("crash");
    }

    /// The plugin's state (`getStateInformation`): ask the child, keep the last answer on a timeout.
    pub fn get_state(&mut self) -> Vec<u8> {
        let Some(session) = self.session.as_ref() else { return Vec::new() };
        if self.is_dead() {
            return self.remote.get_state(|_, _| None);
        }
        self.remote.get_state(|message, timeout| session.ask(message, timeout))
    }

    /// `setStateInformation`: encode, keep, and send to the child.
    pub fn set_state(&mut self, data: &[u8]) {
        let Some(session) = self.session.as_ref() else { return };
        if !self.is_dead() {
            self.remote.set_state(data, |message, timeout| session.ask(message, timeout));
        }
    }

    pub fn queue_parameter(&self, index: i32, value: f32) {
        self.remote.queue_parameter(index, value);
    }

    pub fn set_non_realtime(&self, offline: bool) {
        self.remote.set_non_realtime(offline);
    }

    pub fn reset(&self) {
        self.remote.reset();
    }

    /// Tells the child to hang / crash (the test hooks `hangSandboxedPluginForTest`).
    pub fn tell_test(&self, kind: &str) {
        if let Some(session) = self.session.as_ref() {
            if !self.is_dead() {
                session.tell(Message::new(kind));
            }
        }
    }

    fn session_dead(&self) -> bool {
        self.session.as_ref().is_some_and(|s| s.is_dead())
    }

    /// One audio block through the real shared block: the session's doorbell handshake runs the child
    /// (in another process it writes the mapped block; here [`process_block_with_child`](Self::process_block_with_child)
    /// is how a test stands in for that write).
    #[allow(clippy::too_many_arguments)]
    pub fn process_block(
        &mut self,
        buffer: &mut [Vec<f32>],
        midi: &mut Vec<Midi>,
        timed: &[TimedParam],
        transport: Option<&PositionInfo>,
        offline: bool,
    ) -> bool {
        self.process_block_with_child(buffer, midi, timed, transport, offline, |_| {})
    }

    /// One audio block, with `child` standing in for the child process's write into the shared block
    /// (run after the doorbell answers, before the proxy reads the block back).
    #[allow(clippy::too_many_arguments)]
    pub fn process_block_with_child(
        &mut self,
        buffer: &mut [Vec<f32>],
        midi: &mut Vec<Midi>,
        timed: &[TimedParam],
        transport: Option<&PositionInfo>,
        offline: bool,
        mut child: impl FnMut(&mut SharedBlock),
    ) -> bool {
        if self.poll_dead() || self.state != ProxyState::Ready {
            for ch in buffer.iter_mut() {
                ch.fill(0.0);
            }
            midi.clear();
            return false;
        }
        let mut rows: Vec<&mut [f32]> = buffer.iter_mut().map(|c| c.as_mut_slice()).collect();
        let frames = rows.first().map_or(0, |c| c.len());
        let mut audio = AudioBuffer::from_rows(rows, frames);
        let session = self.session.as_ref().expect("ready proxy has a session");
        let ok = self.remote.process_block(&mut self.shared, &mut audio, midi, timed, transport, offline, |shared, timeout| {
            let responded = session.run_block(timeout);
            if responded {
                child(shared);
            }
            responded
        });
        drop(audio);
        if !ok && self.session_dead() {
            self.note_dead(false); // the block timed out: a hang, not a crash
        }
        ok
    }

    /// Ends the session on a teardown thread (`retireSession`): closing records no death, and dropping
    /// the session tells the child to close its slot. False when already closing/closed.
    pub fn retire(&mut self, retirements: &Retirements, spawner: &impl TeardownSpawner) -> bool {
        if self.state == ProxyState::Closing || self.state == ProxyState::Closed {
            return false;
        }
        self.state = ProxyState::Closing;
        if let Some(session) = self.session.take() {
            retirements.retire(spawner, move || drop(session));
        }
        self.state = ProxyState::Closed;
        true
    }

    /// Records this proxy's death into a shared log (the UI's ring is `lynx-bridge-b`'s; this is the
    /// per-log view `plugin_sandbox::DeathLog` keeps for owners that want their own).
    pub fn record_into(&self, log: &mut DeathLog) {
        if let Some(death) = &self.dead {
            log.record(death.clone());
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The child side
// ---------------------------------------------------------------------------------------------------------------

/// Converts a bridge `Message` to the `lynx-bridge-b` wire tree: both are the JUCE ValueTree stream,
/// so the conversion is the encode/decode round-trip.
pub fn message_to_tree(message: &Message) -> Tree {
    Tree::decode(&message.encode()).unwrap_or_else(|| Tree::new(message.kind.clone()))
}

/// Converts a wire tree back to a bridge `Message` (the same stream, read the other way).
pub fn tree_to_message(tree: &Tree) -> Message {
    Message::decode(&tree.encode()).unwrap_or_else(|| Message::new(tree.kind.clone()))
}

/// The bridge message codec over the bridge-b wire loop.
pub struct BridgeMessageCodec;

impl MessageCodec for BridgeMessageCodec {
    type Message = Message;

    fn decode(&self, data: &[u8]) -> Option<Message> {
        Tree::decode(data).map(|tree| tree_to_message(&tree))
    }

    fn encode(&self, message: &Message) -> Vec<u8> {
        message_to_tree(message).encode()
    }
}

/// Where the child stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChildState {
    /// No plugin opened yet.
    #[default]
    Starting,
    /// At least one slot is open.
    Running,
    /// Every slot was closed; the child idles until the pipe closes.
    Drained,
    /// A crash was asked for, or the connection was lost: the loop ends.
    Done,
}

/// The child process's message loop over `lynx_bridge::child::Worker`: the slots it opened, and when
/// it ends (a `crash` request aborts, a lost connection quits).
pub struct ChildSide<H: SandboxHost> {
    worker: Worker<H>,
    slots: BTreeSet<i32>,
    state: ChildState,
}

impl<H: SandboxHost> ChildSide<H> {
    pub fn new(host: H) -> Self {
        Self { worker: Worker::new(host), slots: BTreeSet::new(), state: ChildState::Starting }
    }

    pub fn state(&self) -> ChildState {
        self.state
    }

    pub fn slot_count(&self) -> usize {
        self.slots.len()
    }

    pub fn worker(&self) -> &Worker<H> {
        &self.worker
    }

    pub fn worker_mut(&mut self) -> &mut Worker<H> {
        &mut self.worker
    }

    /// One message from the parent; returns the child's next control (the bridge's).
    pub fn handle(&mut self, message: Message) -> ChildControl {
        if self.state == ChildState::Done {
            return ChildControl::Quit;
        }
        let slot = message.get_int("slot").unwrap_or(0) as i32;
        let kind = message.kind.clone();
        let control = self.worker.handle(message);
        match control {
            ChildControl::Crash => self.state = ChildState::Done,
            ChildControl::Quit => self.state = ChildState::Done,
            ChildControl::None => match kind.as_str() {
                "open" => {
                    let outgoing = self.worker.take_outgoing();
                    let opened_ok = outgoing.iter().rev().find(|m| m.kind == "opened").is_some_and(|m| m.get_bool("ok") == Some(true));
                    for reply in outgoing {
                        self.worker.send(reply);
                    }
                    if opened_ok {
                        self.slots.insert(slot);
                        self.state = ChildState::Running;
                    }
                }
                "close" => {
                    self.slots.remove(&slot);
                    if self.slots.is_empty() && self.state == ChildState::Running {
                        self.state = ChildState::Drained;
                    }
                }
                _ => {}
            },
        }
        control
    }

    /// `handleConnectionLost`: the parent's pipe is gone, the child quits.
    pub fn connection_lost(&mut self) -> ChildControl {
        self.state = ChildState::Done;
        self.worker.connection_lost()
    }

    /// The whole lifecycle over a bridge-b channel: receive, dispatch to the worker, send the replies,
    /// until the pipe closes, a crash is asked for, or the connection is lost.
    pub fn run_loop<C: WorkerChannel>(&mut self, channel: &mut C) -> WorkerExit {
        run_worker(channel, &BridgeMessageCodec, |message, outgoing| {
            let control = self.handle(message);
            outgoing.extend(self.worker.take_outgoing());
            match control {
                ChildControl::Crash => lynx_bridge_b::worker::Control::Crash,
                ChildControl::Quit => lynx_bridge_b::worker::Control::Quit,
                ChildControl::None => lynx_bridge_b::worker::Control::Continue,
            }
        })
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Tests (fake launcher, fake answering child, fake doorbells)
// ---------------------------------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_bridge::channel::FakeDoorbells;
    use lynx_bridge::parent::{ExitWatch, Launched, LaunchSpec, MessageLink};
    use lynx_bridge::plugin::PluginDescription as BridgeDescriptionCheck;
    use std::collections::VecDeque;
    use std::path::PathBuf;
    use std::sync::{Condvar, Mutex};

    #[derive(Clone, Default)]
    struct FakeLink {
        sent: Arc<(Mutex<Vec<Vec<u8>>>, Condvar)>,
    }
    impl FakeLink {
        fn wait_sent(&self) -> Vec<u8> {
            let (lock, cv) = &*self.sent;
            let mut q = lock.lock().unwrap();
            while q.is_empty() {
                q = cv.wait(q).unwrap();
            }
            q.remove(0)
        }
        fn sent_messages(&self) -> Vec<Message> {
            self.sent.0.lock().unwrap().iter().map(|d| Message::decode(d).unwrap()).collect()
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

    struct FakeExit(u32);
    impl ExitWatch for FakeExit {
        fn pid(&self) -> u32 {
            self.0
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
    struct FakeLauncher {
        link: FakeLink,
        launched: std::sync::Mutex<Vec<LaunchSpec>>,
        fail: bool,
    }
    impl ProcessLauncher for FakeLauncher {
        fn launch(&self, spec: &LaunchSpec) -> std::io::Result<Launched> {
            self.launched.lock().unwrap().push(spec.clone());
            if self.fail {
                return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "nope"));
            }
            Ok(Launched { link: Box::new(self.link.clone()), exit: Arc::new(FakeExit(777)), incoming: None })
        }
    }

    fn description() -> PluginDescription {
        let mut d = BridgeDescriptionCheck::default();
        d.name = "Synth".into();
        d.plugin_format_name = "VST3".into();
        d.file_or_identifier = "/p/synth.vst3".into();
        d.unique_id = 7;
        d.num_output_channels = 2;
        let p = PluginDescription {
            name: d.name.clone(),
            descriptive_name: d.name.clone(),
            plugin_format_name: d.plugin_format_name.clone(),
            manufacturer_name: "Acme".into(),
            file_or_identifier: d.file_or_identifier.clone(),
            unique_id: 7,
            num_input_channels: 2,
            num_output_channels: 2,
            ..PluginDescription::default()
        };
        p
    }

    fn opened_reply(seq: i64) -> Message {
        let mut params = Message::new("params");
        params.append_child(Message::new("p").with("name", "Gain").with("id", "gain").with("value", 0.5));
        Message::new("opened")
            .with("seq", seq)
            .with("ok", true)
            .with("ins", 2)
            .with("outs", 2)
            .with("midiIn", true)
            .with("midiOut", false)
            .with("editor", false)
            .with("tail", 1.0)
            .with("latency", 32)
            .with("pid", 777)
            .with("state", "")
            .with_child(params)
    }

    /// A process + answering child thread: replies to the first request (the open) with `answer`.
    fn process_with_child<F>(answer: F) -> (Arc<SandboxProcess>, FakeLink, std::thread::JoinHandle<()>)
    where
        F: FnOnce(&Message) -> Message + Send + 'static,
    {
        let link = FakeLink::default();
        let process = Arc::new(SandboxProcess::new("vendor:acme", false, Box::new(link.clone())));
        let responder = {
            let process = Arc::clone(&process);
            let link = link.clone();
            std::thread::spawn(move || {
                let request = Message::decode(&link.wait_sent()).unwrap();
                let reply = answer(&request);
                process.handle_message(reply, &mut |_| {});
            })
        };
        (process, link, responder)
    }

    fn open_proxy(process: Arc<SandboxProcess>, doorbells: Arc<FakeDoorbells>) -> SandboxProxy {
        let desc = description();
        let p = SandboxProxy::open(process, Box::new(doorbells), "LYNX-sandbox-1-0", &desc, 48000.0, 512, "", false, "vendor:acme");
        p.unwrap()
    }

    #[test]
    fn the_pool_launches_once_per_group_and_never_joins_a_dead_process() {
        let link = FakeLink::default();
        let launcher = FakeLauncher { link, launched: Mutex::new(Vec::new()), fail: false };
        let mut pool = SandboxPool::new();
        let (a, fresh) = pool.join_or_launch("vendor:acme", false, &launcher, Path::new("/exe/lynx")).unwrap();
        assert!(fresh);
        let (b, fresh) = pool.join_or_launch("vendor:acme", false, &launcher, Path::new("/exe/lynx")).unwrap();
        assert!(!fresh && Arc::ptr_eq(&a, &b));
        assert_eq!(launcher.launched.lock().unwrap().len(), 1);
        assert_eq!(launcher.launched.lock().unwrap()[0].args, vec!["--lynx-plugin-host:stdio"]);
        // a dead process is not joined again
        a.mark_dead(true);
        let (c, fresh) = pool.join_or_launch("vendor:acme", false, &launcher, Path::new("/exe/lynx")).unwrap();
        assert!(fresh && !Arc::ptr_eq(&a, &c));
        assert_eq!(pool.live_count(), 1);
        pool.prune_dead();
        assert_eq!(pool.live_count(), 1);
        drop(c);
        pool.prune_dead();
        assert_eq!(pool.live_count(), 0);
        // a failed launch is an error, by bitness
        let bad = FakeLauncher { link: FakeLink::default(), launched: Mutex::new(Vec::new()), fail: true };
        let mut pool2 = SandboxPool::new();
        assert!(pool2.join_or_launch("g", false, &bad, Path::new("/x")).err().unwrap().contains("could not start the plugin process"));
        assert!(pool2.join_or_launch("32|g", true, &bad, Path::new("/x")).err().unwrap().contains("32-bit bridge"));
        assert_eq!(process_group_key("vendor:acme", true), "32|vendor:acme");
        assert_eq!(process_group_key("vendor:acme", false), "vendor:acme");
        assert_eq!(process_group_key("", true), "");
    }

    #[test]
    fn opening_asks_the_child_and_a_refusal_is_an_error() {
        let (process, link, responder) = process_with_child(|req| {
            assert_eq!(req.kind, "open");
            assert_eq!(req.get_str("shm"), Some("LYNX-sandbox-1-0"));
            opened_reply(req.get_int("seq").unwrap())
        });
        let mut proxy = open_proxy(process, Arc::new(FakeDoorbells::default()));
        responder.join().unwrap();
        assert_eq!(proxy.state(), ProxyState::Ready);
        assert_eq!(proxy.latency(), 32);
        assert_eq!(proxy.remote().parameter(0).unwrap().name(), "Gain");
        assert_eq!(proxy.group(), "vendor:acme");
        assert!(!proxy.is_bridged32());
        assert_eq!(proxy.process_id(), 777);
        assert_eq!(proxy.editor_scaling(), (true, false));
        proxy.set_editor_scaling(false, true);
        assert_eq!(proxy.editor_scaling(), (false, true));
        proxy.hang_for_test();
        proxy.crash_for_test();
        let kinds: Vec<String> = link.sent_messages().iter().map(|m| m.kind.clone()).collect();
        assert!(kinds.contains(&"hang".to_string()) && kinds.contains(&"crash".to_string()));

        let (process, _link, responder) = process_with_child(|req| {
            Message::new("opened").with("seq", req.get_int("seq").unwrap()).with("ok", false).with("error", "no such plugin")
        });
        let err = SandboxProxy::open(process, Box::new(FakeDoorbells::default()), "shm", &description(), 48000.0, 512, "", false, "g").err().unwrap();
        assert_eq!(err, "no such plugin");
        responder.join().unwrap();
    }

    #[test]
    fn a_block_runs_through_the_doorbells_and_a_timeout_is_a_hang() {
        let (process, _link, responder) = process_with_child(|req| opened_reply(req.get_int("seq").unwrap()));
        let doorbells = Arc::new(FakeDoorbells::default());
        let mut proxy = open_proxy(process, Arc::clone(&doorbells));
        responder.join().unwrap();

        doorbells.signal_response(); // the child answers the block
        let mut buffer = vec![vec![1.0, 2.0], vec![3.0, 4.0]];
        let mut midi = vec![Midi { offset: 0, size: 3, bytes: [0x90, 60, 100] }];
        let ok = proxy.process_block_with_child(&mut buffer, &mut midi, &[], None, false, |shared| {
            shared.audio[0][..2].copy_from_slice(&[9.0, 8.0]);
            shared.midi_out_count = 1;
            shared.midi_out[0] = Midi { offset: 1, size: 3, bytes: [0x80, 60, 0] };
            shared.latency = 64;
        });
        assert!(ok);
        assert_eq!(buffer[0], vec![9.0, 8.0]);
        assert_eq!(proxy.latency(), 64);
        assert_eq!(midi.len(), 1);

        // no answer: a hang, recorded once, later blocks are silence without asking again
        let mut buffer = vec![vec![1.0, 2.0], vec![3.0, 4.0]];
        let mut midi: Vec<Midi> = Vec::new();
        assert!(!proxy.process_block(&mut buffer, &mut midi, &[], None, false));
        assert_eq!(proxy.death().unwrap().crashed, false);
        assert_eq!(proxy.death().unwrap().plugin, "Synth");
        assert!(proxy.death().unwrap().alone);
        assert_eq!(buffer[0], vec![0.0, 0.0]);
        proxy.note_dead(true);
        assert_eq!(proxy.death().unwrap().crashed, false); // recorded once
    }

    #[test]
    fn a_process_death_marks_the_proxy_crashed_and_retiring_closes_the_slot() {
        let (process, link, responder) = process_with_child(|req| opened_reply(req.get_int("seq").unwrap()));
        let mut proxy = open_proxy(process, Arc::new(FakeDoorbells::default()));
        responder.join().unwrap();
        proxy.session.as_ref().unwrap().mark_dead();
        assert!(proxy.poll_dead());
        assert_eq!(proxy.death().unwrap().crashed, true);
        let mut log = DeathLog::default();
        proxy.record_into(&mut log);
        assert_eq!(log.count(), 1);

        // retiring ends the session on its thread: the close is told only when the job runs
        #[derive(Default)]
        struct KeptJobs {
            jobs: Mutex<Vec<Box<dyn FnOnce() + Send>>>,
        }
        impl TeardownSpawner for KeptJobs {
            fn spawn(&self, job: Box<dyn FnOnce() + Send>) -> bool {
                self.jobs.lock().unwrap().push(job);
                true
            }
        }
        let kept = KeptJobs::default();
        let retirements = Retirements::new();
        assert!(proxy.retire(&retirements, &kept));
        assert_eq!(proxy.state(), ProxyState::Closed);
        assert!(!proxy.retire(&retirements, &kept)); // already closed
        assert!(!link.sent_messages().iter().any(|m| m.kind == "close"));
        let jobs: Vec<_> = kept.jobs.lock().unwrap().drain(..).collect();
        for job in jobs {
            job();
        }
        assert!(link.sent_messages().iter().any(|m| m.kind == "close"));
        assert!(retirements.finish(Duration::from_millis(200)));
    }

    struct FakeChildHost {
        state: String,
    }
    impl SandboxHost for FakeChildHost {
        type Plugin = u32;
        fn open(&mut self, request: lynx_bridge::child::OpenRequest<'_>) -> Result<(u32, lynx_bridge::child::Opened), String> {
            if request.description.is_empty() {
                return Err("no description".into());
            }
            Ok((
                3,
                lynx_bridge::child::Opened {
                    ins: 2,
                    outs: 2,
                    midi_in: true,
                    midi_out: false,
                    editor: false,
                    tail: 0.5,
                    latency: 16,
                    pid: 99,
                    state: "saved".into(),
                    params: Vec::new(),
                },
            ))
        }
        fn capture_state(&mut self, _plugin: &u32) -> String {
            self.state.clone()
        }
        fn set_state(&mut self, _plugin: &mut u32, state: &str) {
            self.state = state.to_string();
        }
        fn has_editor(&self, _plugin: &u32) -> bool {
            false
        }
        fn show_editor(&mut self, _plugin: &mut u32, _owner: i64, _dpi: bool, _scale: bool) {}
        fn hide_editor(&mut self, _plugin: &mut u32) {}
    }

    #[test]
    fn the_child_side_tracks_its_slots_until_the_pipe_closes() {
        let mut child = ChildSide::new(FakeChildHost { state: "saved".into() });
        assert_eq!(child.state(), ChildState::Starting);
        let open = Message::new("open").with("slot", 0).with("shm", "s").with("description", "<x/>").with("sampleRate", 48000.0).with("blockSize", 512.0);
        assert_eq!(child.handle(open), ChildControl::None);
        assert_eq!(child.state(), ChildState::Running);
        assert_eq!(child.slot_count(), 1);
        let replies = child.worker_mut().take_outgoing();
        assert_eq!(replies[0].get_bool("ok"), Some(true));

        child.handle(Message::new("getState").with("slot", 0).with("seq", 5));
        let replies = child.worker_mut().take_outgoing();
        assert_eq!(replies[0].get_str("state"), Some("saved"));
        assert_eq!(replies[0].get_int("seq"), Some(5));

        child.handle(Message::new("close").with("slot", 0));
        assert_eq!(child.state(), ChildState::Drained);
        assert_eq!(child.connection_lost(), ChildControl::Quit);
        assert_eq!(child.state(), ChildState::Done);
        assert_eq!(child.handle(Message::new("open")), ChildControl::Quit);
    }

    #[test]
    fn the_child_loop_runs_over_the_wire_until_the_pipe_closes() {
        struct FakeChannel {
            incoming: VecDeque<Vec<u8>>,
            outgoing: Vec<Vec<u8>>,
        }
        impl WorkerChannel for FakeChannel {
            fn receive(&mut self) -> Option<Vec<u8>> {
                self.incoming.pop_front()
            }
            fn send(&mut self, data: Vec<u8>) -> bool {
                self.outgoing.push(data);
                true
            }
        }
        let open = Message::new("open").with("slot", 0).with("shm", "s").with("description", "<x/>").with("sampleRate", 48000.0).with("blockSize", 512);
        let mut channel = FakeChannel { incoming: VecDeque::from(vec![BridgeMessageCodec.encode(&open)]), outgoing: Vec::new() };
        let mut child = ChildSide::new(FakeChildHost { state: "s".into() });
        assert_eq!(child.run_loop(&mut channel), WorkerExit::ConnectionLost);
        assert_eq!(child.state(), ChildState::Running);
        let reply = BridgeMessageCodec.decode(&channel.outgoing[0]).unwrap();
        assert_eq!(reply.kind, "opened");
        assert_eq!(reply.get_bool("ok"), Some(true));
        // the codec round-trips the tree the parent's Message encodes to
        assert_eq!(message_to_tree(&open).kind, "open");
        assert_eq!(tree_to_message(&message_to_tree(&open)).get_str("shm"), Some("s"));
    }

    #[test]
    fn the_child_slot_lifecycle_matches_a_set_model() {
        use crate::test_support::Rng;
        for seed in 0..32u64 {
            let mut rng = Rng::new(seed ^ 0x5b);
            let mut child = ChildSide::new(FakeChildHost { state: "saved".into() });
            let mut slots = std::collections::BTreeSet::new();
            let mut state = ChildState::Starting;
            for step in 0..80 {
                let kind = match rng.below(10) {
                    0..=2 => "open",
                    3..=5 => "close",
                    6 => "getState",
                    7 => "setState",
                    8 => "hang",
                    _ => "crash",
                };
                let slot = rng.range(-2, 3);
                let mut message = Message::new(kind).with("slot", slot);
                let described = if kind == "open" {
                    let ok = rng.below(4) != 0;
                    message = message
                        .with("shm", "s")
                        .with("description", if ok { "<x/>" } else { "" })
                        .with("sampleRate", 48000.0)
                        .with("blockSize", 512);
                    ok
                } else {
                    true
                };
                let want = if state == ChildState::Done {
                    ChildControl::Quit
                } else {
                    match kind {
                        "open" => {
                            if described {
                                slots.insert(slot);
                                state = ChildState::Running;
                            }
                        }
                        "close" => {
                            slots.remove(&slot);
                            if slots.is_empty() && state == ChildState::Running {
                                state = ChildState::Drained;
                            }
                        }
                        "crash" => state = ChildState::Done,
                        _ => {}
                    }
                    if kind == "crash" {
                        ChildControl::Crash
                    } else {
                        ChildControl::None
                    }
                };
                let got = child.handle(message);
                assert_eq!(got, want, "seed {seed} step {step} kind {kind}");
                assert_eq!(child.state(), state, "seed {seed} step {step} kind {kind}");
                assert_eq!(child.slot_count(), slots.len(), "seed {seed} step {step} kind {kind}");
                child.worker_mut().take_outgoing();
            }
        }
    }

    struct RunNow;
    impl TeardownSpawner for RunNow {
        fn spawn(&self, job: Box<dyn FnOnce() + Send>) -> bool {
            job();
            true
        }
    }

    #[test]
    fn a_proxy_records_its_death_once_and_retires_once() {
        use crate::test_support::Rng;
        for seed in 0..8u64 {
            let (process, _link, responder) = process_with_child(|req| opened_reply(req.get_int("seq").unwrap()));
            let mut proxy = open_proxy(process, Arc::new(FakeDoorbells::default()));
            responder.join().unwrap();
            let mut rng = Rng::new(seed ^ 0x2d);
            let mut first = None;
            for _ in 0..12 {
                let crashed = rng.below(2) == 1;
                proxy.note_dead(crashed);
                if first.is_none() {
                    first = Some(crashed);
                }
                assert_eq!(proxy.state(), ProxyState::Dead);
                assert_eq!(proxy.death().unwrap().crashed, first.unwrap());
            }
            assert!(proxy.poll_dead());
            assert_eq!(proxy.death().unwrap().crashed, first.unwrap());
            let retirements = Retirements::new();
            assert!(proxy.retire(&retirements, &RunNow));
            assert_eq!(proxy.state(), ProxyState::Closed);
            assert!(!proxy.retire(&retirements, &RunNow));
            assert!(retirements.finish(Duration::from_millis(200)));
        }
    }
}

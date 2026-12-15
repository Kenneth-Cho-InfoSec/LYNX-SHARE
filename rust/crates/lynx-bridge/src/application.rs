//! The bridge application entry (`Bridge32Main.cpp`'s `Bridge32Application`): the `JUCEApplication`
//! lifecycle, and the plugin scan / sandbox worker behind `BridgeServices`.
//!
//! [`BridgeApplication`] owns the command-line state machine (`bridge::BridgeMachine`) and the services;
//! [`ScanServices`] implements the services with [`PluginHost`] (scanning to an XML result file) and a
//! [`SandboxRunner`] (the child's message loop over a process pipe, [`WorkerRunner`]).

use std::sync::mpsc::Receiver;

use crate::bridge::{BridgeAction, BridgeMachine};
use crate::child::{Control, SandboxHost, Worker, is_worker_command_line};
use crate::entry::{BridgeServices, execute};
use crate::parent::{MessageLink, ProcessLauncher};
use crate::plugin::PluginDescription;
use crate::plugin_host::PluginHost;

pub const APPLICATION_NAME: &str = "LYNX bridge (32-bit)";
pub const APPLICATION_VERSION: &str = env!("CARGO_PKG_VERSION");
/// The bridge has no settings or document of its own: several may run.
pub fn more_than_one_instance_allowed() -> bool {
    true
}

/// The sandbox worker's run loop.
pub trait SandboxRunner {
    fn run(&mut self, command_line: &str) -> bool;
    fn shutdown(&mut self);
}

/// The child's message loop over a process pipe: messages in, `Worker` handling, outgoing messages back
/// on the pipe.
pub struct WorkerRunner<H: SandboxHost> {
    pub worker: Worker<H>,
    pipe: Box<dyn MessageLink>,
    incoming: Receiver<crate::message::Message>,
    pub running: bool,
}

impl<H: SandboxHost> WorkerRunner<H> {
    pub fn new(worker: Worker<H>, pipe: Box<dyn MessageLink>, incoming: Receiver<crate::message::Message>) -> Self {
        Self { worker, pipe, incoming, running: false }
    }

    /// One message (blocking): `None` when the pipe closed.
    pub fn pump_one(&mut self) -> Option<Control> {
        let message = self.incoming.recv().ok()?;
        let control = self.worker.handle(message);
        for outgoing in self.worker.take_outgoing() {
            self.pipe.send(outgoing.encode());
        }
        Some(control)
    }
}

impl<H: SandboxHost> SandboxRunner for WorkerRunner<H> {
    fn run(&mut self, command_line: &str) -> bool {
        if !is_worker_command_line(command_line) {
            return false;
        }
        crate::shared::trace(&format!("child: {command_line}")); // `runPluginSandboxWorker`
        self.running = true;
        loop {
            match self.pump_one() {
                // the parent's pipe closed, the parent asked to quit, or a `crash` (the entry aborts)
                None | Some(Control::Quit) | Some(Control::Crash) => break,
                Some(Control::None) => {}
            }
        }
        self.running = false;
        true
    }

    fn shutdown(&mut self) {
        self.running = false;
    }
}

/// Starts the child side of the sandbox: connects a process through the launcher and returns its runner.
pub fn start_worker<H: SandboxHost>(
    launcher: &dyn ProcessLauncher,
    spec: &crate::parent::LaunchSpec,
    host: H,
) -> std::io::Result<Option<WorkerRunner<H>>> {
    let launched = launcher.launch(spec)?;
    let Some(incoming) = launched.incoming else { return Ok(None) };
    Ok(Some(WorkerRunner::new(Worker::new(host), launched.link, incoming)))
}

/// `BridgeServices` with the real scan and sandbox runner.
pub struct ScanServices {
    pub host: PluginHost,
    pub runner: Box<dyn SandboxRunner>,
}

impl BridgeServices for ScanServices {
    fn scan(&mut self, format: &str, file: &str, result: &str) -> bool {
        let xml = self.host.scan_one_xml(format, file);
        std::fs::write(result, xml).is_ok()
    }

    fn run_sandbox(&mut self, command_line: &str) -> bool {
        if !is_worker_command_line(command_line) {
            return false;
        }
        self.runner.run(command_line)
    }

    fn shutdown(&mut self) {
        self.runner.shutdown();
    }
}

/// The application: `initialise` runs the mode's work, `shutdown` ends the sandbox.
pub struct BridgeApplication {
    pub machine: BridgeMachine,
    pub services: Box<dyn BridgeServices>,
    pub initialised: bool,
    pub exit_code: Option<i32>,
}

impl BridgeApplication {
    pub fn new(command_line: &str, services: Box<dyn BridgeServices>) -> Self {
        Self { machine: BridgeMachine::from_command_line(command_line), services, initialised: false, exit_code: None }
    }

    /// `initialise`: once; a second call keeps the first answer.
    pub fn initialise(&mut self) -> i32 {
        if let Some(code) = self.exit_code {
            return code;
        }
        let code = execute(&mut self.machine, &mut *self.services);
        self.exit_code = Some(code);
        self.initialised = true;
        code
    }

    /// `shutdown`: the sandbox worker is released and the bridge's final code returned.
    pub fn shutdown(&mut self) -> i32 {
        self.services.shutdown();
        match self.machine.shutdown() {
            BridgeAction::Terminate(code) => code,
            _ => self.exit_code.unwrap_or(0),
        }
    }

    /// `systemRequestedQuit`: the machine's code, if it has one.
    pub fn system_requested_quit(&self) -> Option<i32> {
        self.machine.exit_code()
    }

    /// `anotherInstanceStarted`: several bridges may run at once, so there is nothing to do.
    pub fn another_instance_started(&self) {}

    /// `suspended` / `resumed`: the bridge has no window or device to suspend.
    pub fn suspended(&self) {}
    pub fn resumed(&self) {}

    /// `unhandledException`: the plugin's crash takes the process, not a dialog (LYNX reports it).
    pub fn unhandled_exception(&self) {}
}

/// `START_JUCE_APPLICATION (Bridge32Application)`: create the application over `services`, run its
/// lifecycle (`initialise` then `shutdown`) and return the process exit code.
pub fn run(command_line: &str, services: Box<dyn BridgeServices>) -> i32 {
    let mut app = BridgeApplication::new(command_line, services);
    app.initialise();
    app.shutdown()
}

/// The scan result of a list of descriptions (for callers that already have them).
pub fn scan_result(descriptions: &[PluginDescription]) -> String {
    crate::plugin::scan_result_xml(descriptions)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::message::Message;
    use crate::plugin_host::{PluginHostAdapter, PluginHost};

    #[derive(Default)]
    struct FakeRunner {
        runs: Vec<String>,
        shutdowns: usize,
        result: bool,
    }

    impl SandboxRunner for FakeRunner {
        fn run(&mut self, command_line: &str) -> bool {
            self.runs.push(command_line.to_owned());
            self.result
        }
        fn shutdown(&mut self) {
            self.shutdowns += 1;
        }
    }

    #[derive(Default)]
    struct FakeServices {
        scans: Vec<(String, String, String)>,
        sandboxes: Vec<String>,
        shutdowns: usize,
        sandbox_ok: bool,
    }

    impl BridgeServices for FakeServices {
        fn scan(&mut self, format: &str, file: &str, result: &str) -> bool {
            self.scans.push((format.to_owned(), file.to_owned(), result.to_owned()));
            true
        }
        fn run_sandbox(&mut self, command_line: &str) -> bool {
            self.sandboxes.push(command_line.to_owned());
            self.sandbox_ok
        }
        fn shutdown(&mut self) {
            self.shutdowns += 1;
        }
    }

    /// A host with no editor and no plugin: enough for the worker's message loop.
    struct NoHost;

    impl SandboxHost for NoHost {
        type Plugin = ();
        fn open(&mut self, _request: crate::child::OpenRequest<'_>) -> Result<(Self::Plugin, crate::child::Opened), String> {
            Err("unused".to_owned())
        }
        fn capture_state(&mut self, _plugin: &Self::Plugin) -> String {
            String::new()
        }
        fn set_state(&mut self, _plugin: &mut Self::Plugin, _state: &str) {}
        fn has_editor(&self, _plugin: &Self::Plugin) -> bool {
            false
        }
        fn show_editor(&mut self, _plugin: &mut Self::Plugin, _owner: i64, _dpi_aware: bool, _scale_dims: bool) {}
        fn hide_editor(&mut self, _plugin: &mut Self::Plugin) {}
    }

    struct RecordingLink(std::sync::Arc<std::sync::Mutex<Vec<Vec<u8>>>>);

    impl MessageLink for RecordingLink {
        fn send(&self, data: Vec<u8>) -> bool {
            self.0.lock().unwrap().push(data);
            true
        }
    }

    struct NullExit;

    impl crate::parent::ExitWatch for NullExit {
        fn pid(&self) -> u32 {
            1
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

    /// A launcher whose child has (or has not) an incoming message side, or cannot start.
    struct IncomingLauncher {
        incoming: std::sync::Mutex<Option<std::sync::mpsc::Receiver<Message>>>,
        fail: bool,
    }

    impl ProcessLauncher for IncomingLauncher {
        fn launch(&self, _spec: &crate::parent::LaunchSpec) -> std::io::Result<crate::parent::Launched> {
            if self.fail {
                return Err(std::io::Error::new(std::io::ErrorKind::Other, "no child"));
            }
            Ok(crate::parent::Launched {
                link: Box::new(RecordingLink(std::sync::Arc::new(std::sync::Mutex::new(Vec::new())))),
                exit: std::sync::Arc::new(NullExit),
                incoming: self.incoming.lock().unwrap().take(),
            })
        }
    }

    #[test]
    fn start_worker_connects_only_when_the_launch_has_an_incoming_side() {
        // startSandboxWorker: a launched child without an incoming side has no runner, and a failed
        // launch is the caller's error.
        let spec = crate::parent::LaunchSpec::worker("LYNX-bridge32.exe", crate::sandbox::PLUGIN_SANDBOX_ID);
        let (sender, receiver) = std::sync::mpsc::channel();
        let launcher = IncomingLauncher { incoming: std::sync::Mutex::new(Some(receiver)), fail: false };
        let mut runner = start_worker(&launcher, &spec, NoHost).unwrap().unwrap();
        sender.send(Message::new("crash")).unwrap();
        assert_eq!(runner.pump_one(), Some(Control::Crash));
        drop(sender);
        assert_eq!(runner.pump_one(), None);

        let launcher = IncomingLauncher { incoming: std::sync::Mutex::new(None), fail: false };
        assert!(start_worker(&launcher, &spec, NoHost).unwrap().is_none());

        let launcher = IncomingLauncher { incoming: std::sync::Mutex::new(None), fail: true };
        assert!(start_worker(&launcher, &spec, NoHost).is_err());
    }

    #[test]
    fn the_worker_runs_only_its_command_line_and_stops_on_crash_or_the_closed_pipe() {
        let (sender, receiver) = std::sync::mpsc::channel();
        let sent = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let mut runner =
            WorkerRunner::new(Worker::new(NoHost), Box::new(RecordingLink(std::sync::Arc::clone(&sent))), receiver);
        // not a sandbox command line: nothing is pumped
        assert!(!runner.run("LYNX-bridge32.exe --scan-one VST a b"));
        assert!(!runner.running);
        assert!(sent.lock().unwrap().is_empty());

        sender.send(Message::new("getState").with("slot", 0).with("seq", 1)).unwrap();
        sender.send(Message::new("crash")).unwrap();
        assert!(runner.run("LYNX-bridge32.exe --lynx-plugin-host:pipe"));
        assert!(!runner.running);
        let replies: Vec<_> = sent.lock().unwrap().iter().map(|data| Message::decode(data).unwrap()).collect();
        assert_eq!(replies.len(), 1);
        assert_eq!(replies[0].kind, "state");

        // the pipe closed: the loop ends too; shutdown clears a running flag
        drop(sender);
        assert!(runner.run("LYNX-bridge32.exe --lynx-plugin-host:pipe"));
        runner.running = true;
        runner.shutdown();
        assert!(!runner.running);
    }

    #[test]
    fn scan_services_run_the_worker_only_for_its_command_line_and_report_a_failed_write() {
        #[derive(Clone, Default)]
        struct SharedRuns(std::sync::Arc<std::sync::Mutex<Vec<String>>>);
        impl SandboxRunner for SharedRuns {
            fn run(&mut self, command_line: &str) -> bool {
                self.0.lock().unwrap().push(command_line.to_owned());
                true
            }
            fn shutdown(&mut self) {}
        }

        let runs = SharedRuns::default();
        let mut services = ScanServices { host: PluginHost::new(), runner: Box::new(runs.clone()) };
        assert!(!services.run_sandbox("LYNX-bridge32.exe --scan-one VST a b"));
        assert!(runs.0.lock().unwrap().is_empty()); // the runner never saw it
        assert!(services.run_sandbox("LYNX-bridge32.exe --lynx-plugin-host:pipe"));
        assert_eq!(runs.0.lock().unwrap().len(), 1);
        // the scan's answer cannot be written: the C++ scanOneFile's output file fails
        assert!(!services.scan("VST", "C:\\x.dll", "/nonexistent-lynx-dir/out.xml"));
    }

    #[test]
    fn shutdown_without_initialise_still_ends_the_services() {
        // Bridge32Application::shutdown runs shutdownPluginSandboxWorker whatever initialise did, and
        // the machine's Terminate(0) gives the bridge's code.
        #[derive(Default)]
        struct CountingServices(std::sync::Arc<std::sync::atomic::AtomicUsize>);
        impl BridgeServices for CountingServices {
            fn scan(&mut self, _format: &str, _file: &str, _result: &str) -> bool {
                false
            }
            fn run_sandbox(&mut self, _command_line: &str) -> bool {
                false
            }
            fn shutdown(&mut self) {
                self.0.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
            }
        }

        let count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mut app = BridgeApplication::new("LYNX-bridge32.exe", Box::new(CountingServices(std::sync::Arc::clone(&count))));
        assert_eq!(app.exit_code, None);
        assert_eq!(app.system_requested_quit(), None);
        assert_eq!(app.shutdown(), 0);
        assert_eq!(count.load(std::sync::atomic::Ordering::Acquire), 1);
        assert!(more_than_one_instance_allowed()); // several bridges may run
    }

    #[test]
    fn initialise_runs_once_and_shutdown_ends_the_worker() {
        let services = FakeServices { sandbox_ok: true, ..Default::default() };
        let mut app = BridgeApplication::new("LYNX-bridge32.exe --lynx-plugin-host:pipe", Box::new(services));
        assert_eq!(app.initialise(), 0);
        assert_eq!(app.initialise(), 0); // no second run
        assert_eq!(app.shutdown(), 0);
        assert!(app.initialised);
    }

    #[test]
    fn a_scan_command_runs_the_scan_and_not_the_sandbox() {
        let services = FakeServices::default();
        let mut app = BridgeApplication::new("LYNX-bridge32.exe --scan-one VST3 C:\\x.dll out.xml", Box::new(services));
        assert_eq!(app.initialise(), 0);
        assert_eq!(app.machine.exit_code(), Some(0));
        assert_eq!(app.system_requested_quit(), Some(0));
    }

    #[test]
    fn a_failed_sandbox_gives_the_cpp_code() {
        let services = FakeServices { sandbox_ok: false, ..Default::default() };
        let mut app = BridgeApplication::new("LYNX-bridge32.exe --lynx-plugin-host:pipe", Box::new(services));
        assert_eq!(app.initialise(), 2);
        assert_eq!(app.shutdown(), 2); // the machine's code stays
    }

    #[test]
    fn run_drives_the_whole_application_lifecycle() {
        // a scan command: initialise scans, shutdown ends it, exit code 0
        assert_eq!(run("LYNX-bridge32.exe --scan-one VST C:\\x.dll out.xml", Box::new(FakeServices::default())), 0);
        // a sandbox that never ran: the C++'s exit code 2, kept through shutdown
        assert_eq!(run("LYNX-bridge32.exe --lynx-plugin-host:pipe", Box::new(FakeServices { sandbox_ok: false, ..Default::default() })), 2);
        let mut app = BridgeApplication::new("LYNX-bridge32.exe --lynx-plugin-host:pipe", Box::new(FakeServices { sandbox_ok: true, ..Default::default() }));
        app.another_instance_started();
        app.suspended();
        app.resumed();
        app.unhandled_exception();
        assert_eq!(app.initialise(), 0);
        assert_eq!(app.shutdown(), 0);
    }

    #[test]
    fn scan_services_write_the_scan_result_and_run_the_worker() {
        let dir = std::env::temp_dir();
        let result = dir.join(format!("lynx-bridge-scan-{}.xml", std::process::id()));
        let mut services = ScanServices { host: PluginHost::new(), runner: Box::new(FakeRunner { result: true, ..Default::default() }) };
        assert!(services.scan("VST", "C:\\x.dll", result.to_str().unwrap()));
        let text = std::fs::read_to_string(&result).unwrap();
        assert_eq!(crate::plugin::parse_scan_result(&text).unwrap(), vec![]);
        assert!(!services.run_sandbox("LYNX-bridge32.exe --scan-one VST a b"));
        assert!(services.run_sandbox("LYNX-bridge32.exe --lynx-plugin-host:pipe"));
        services.shutdown();
        let _ = std::fs::remove_file(result);
    }

    #[test]
    fn a_worker_runner_pumps_the_child_loop() {
        // the worker gets one `getState` for a slot that never opened
        let (sender, receiver) = std::sync::mpsc::channel();
        let sent = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let mut runner = WorkerRunner::new(Worker::new(NoHost), Box::new(RecordingLink(std::sync::Arc::clone(&sent))), receiver);
        sender.send(Message::new("getState").with("slot", 0).with("seq", 3)).unwrap();
        assert_eq!(runner.pump_one(), Some(Control::None));
        let outgoing = crate::message::Message::decode(&sent.lock().unwrap()[0]).unwrap();
        assert_eq!(outgoing.kind, "state");
        assert_eq!(outgoing.get_int("seq"), Some(3));
        drop(sender);
        assert_eq!(runner.pump_one(), None);
        let _ = PluginHostAdapter::new(PluginHost::new());
    }
}

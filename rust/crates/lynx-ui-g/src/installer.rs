//! The Windows installer call sequence, as a state machine behind `InstallerOs`. Port of the
//! `#if JUCE_WINDOWS` part of `runApplyHelper` in `src/ui/Updater.cpp`: launch the NSIS setup
//! silently into the folder, wait, take its exit code, close the handles, remove newer leftovers
//! and start LYNX again.
//!
//! The OS calls are the host's (only on Windows): `ShellExecuteExW` / `CreateProcessW`,
//! `WaitForSingleObject`, `GetExitCodeProcess`, `CloseHandle` and `CreateProcessW` for the restart.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Process(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaitOutcome {
    Exited,
    TimedOut,
    NoHandle,
}

/// The OS calls of the installer path. The Windows host implements them; everywhere else the
/// helper is not available.
pub trait InstallerOs {
    /// Runs `setup` silently into `folder` (NSIS: `/S`, `/D=<folder>` last and unquoted).
    fn launch(&mut self, setup: &str, folder: &str) -> Result<Process, String>;
    fn wait(&mut self, process: Process, timeout_ms: u64) -> WaitOutcome;
    fn exit_code(&mut self, process: Process) -> i32;
    fn close(&mut self, process: Process);
    /// Starts LYNX again, with the project when it is a path.
    fn start_lynx(&mut self, exe: &str, project: Option<&str>) -> bool;
}

/// How long the installer may run before it is given up (10 minutes).
pub const INSTALLER_WAIT_MS: u64 = 600_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstallerOutcome {
    /// The installer said 0; whether LYNX started again.
    Installed { restarted: bool },
    /// The installer's own error code.
    ExitCode(i32),
    TimedOut,
    /// The OS refused to start it.
    LaunchFailed(String),
    /// Not Windows.
    Unsupported,
}

/// The sequence, usable on every platform with a fake `InstallerOs`.
pub fn run_installer_sequence(
    os: &mut impl InstallerOs,
    setup: &str,
    folder: &str,
    exe: Option<&str>,
    project: Option<&str>,
) -> InstallerOutcome {
    let process = match os.launch(setup, folder) {
        Ok(p) => p,
        Err(e) => return InstallerOutcome::LaunchFailed(e),
    };
    if os.wait(process, INSTALLER_WAIT_MS) == WaitOutcome::TimedOut {
        os.close(process);
        return InstallerOutcome::TimedOut;
    }
    let code = os.exit_code(process);
    os.close(process);
    if code != 0 {
        return InstallerOutcome::ExitCode(code);
    }
    let restarted = exe.map(|exe| os.start_lynx(exe, project)).unwrap_or(false);
    InstallerOutcome::Installed { restarted }
}

/// The real Windows calls behind [`InstallerOs`]: `CreateProcessW` for the silent NSIS run
/// (`"setup" /S /D=<folder>`, the folder last and unquoted) and for the restart,
/// `WaitForSingleObject` / `GetExitCodeProcess` / `CloseHandle` for the wait. Only compiled on
/// Windows; elsewhere [`run_installer`] says `Unsupported` without touching the OS.
#[cfg(windows)]
pub struct WindowsInstallerOs;

#[cfg(windows)]
mod windows_ffi {
    use std::ffi::c_void;
    pub type Handle = *mut c_void;
    #[link(name = "kernel32")]
    extern "system" {
        pub fn CreateProcessW(app: *const u16, cmd: *mut u16, sec: *mut c_void, thr_sec: *mut c_void, inherit: i32, flags: u32, env: *mut c_void, dir: *const u16, si: *mut StartupInfoW, pi: *mut ProcessInfo) -> i32;
        pub fn WaitForSingleObject(handle: Handle, ms: u32) -> u32;
        pub fn GetExitCodeProcess(handle: Handle, code: *mut u32) -> i32;
        pub fn CloseHandle(handle: Handle) -> i32;
        pub fn GetLastError() -> u32;
    }
    #[repr(C)]
    pub struct StartupInfoW {
        pub cb: u32,
        pub reserved: *const u16,
        pub desktop: *mut u16,
        pub title: *mut u16,
        pub x: u32,
        pub y: u32,
        pub x_size: u32,
        pub y_size: u32,
        pub x_count_chars: u32,
        pub y_count_chars: u32,
        pub fill_attribute: u32,
        pub flags: u32,
        pub show_window: u16,
        pub reserved2: u16,
        pub reserved_bytes: *mut u8,
        pub std_input: Handle,
        pub std_output: Handle,
        pub std_error: Handle,
    }
    #[repr(C)]
    pub struct ProcessInfo {
        pub process: Handle,
        pub thread: Handle,
        pub process_id: u32,
        pub thread_id: u32,
    }
    pub fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }
    pub fn zeroed_startup() -> StartupInfoW {
        StartupInfoW {
            cb: std::mem::size_of::<StartupInfoW>() as u32,
            reserved: std::ptr::null(),
            desktop: std::ptr::null_mut(),
            title: std::ptr::null_mut(),
            x: 0,
            y: 0,
            x_size: 0,
            y_size: 0,
            x_count_chars: 0,
            y_count_chars: 0,
            fill_attribute: 0,
            flags: 0,
            show_window: 0,
            reserved2: 0,
            reserved_bytes: std::ptr::null_mut(),
            std_input: std::ptr::null_mut(),
            std_output: std::ptr::null_mut(),
            std_error: std::ptr::null_mut(),
        }
    }
}

#[cfg(windows)]
impl WindowsInstallerOs {
    fn create(cmdline: &str) -> Result<Process, String> {
        use windows_ffi::*;
        let mut wide = wide(cmdline);
        let mut si = zeroed_startup();
        let mut pi = ProcessInfo { process: std::ptr::null_mut(), thread: std::ptr::null_mut(), process_id: 0, thread_id: 0 };
        let ok = unsafe { CreateProcessW(std::ptr::null(), wide.as_mut_ptr(), std::ptr::null_mut(), std::ptr::null_mut(), 0, 0, std::ptr::null_mut(), std::ptr::null(), &mut si, &mut pi) };
        if ok == 0 {
            return Err(format!("error {}", unsafe { GetLastError() }));
        }
        unsafe {
            CloseHandle(pi.thread);
        }
        Ok(Process(pi.process as usize as u64))
    }
}

#[cfg(windows)]
impl InstallerOs for WindowsInstallerOs {
    fn launch(&mut self, setup: &str, folder: &str) -> Result<Process, String> {
        Self::create(&installer_command_line(setup, folder))
    }
    fn wait(&mut self, process: Process, timeout_ms: u64) -> WaitOutcome {
        use windows_ffi::*;
        let r = unsafe { WaitForSingleObject(process.0 as usize as Handle, timeout_ms.min(u32::MAX as u64) as u32) };
        if r == 0x0000_0102 {
            WaitOutcome::TimedOut
        } else {
            WaitOutcome::Exited
        }
    }
    fn exit_code(&mut self, process: Process) -> i32 {
        use windows_ffi::*;
        let mut code: u32 = 1;
        unsafe {
            GetExitCodeProcess(process.0 as usize as Handle, &mut code);
        }
        code as i32
    }
    fn close(&mut self, process: Process) {
        use windows_ffi::*;
        unsafe {
            CloseHandle(process.0 as usize as Handle);
        }
    }
    fn start_lynx(&mut self, exe: &str, project: Option<&str>) -> bool {
        Self::create(&restart_command_line(exe, project)).is_ok()
    }
}

/// The installer helper runs only on Windows; the sequence above is the same state machine the
/// host drives there.
#[cfg(windows)]
pub fn installer_available() -> bool {
    true
}

#[cfg(not(windows))]
pub fn installer_available() -> bool {
    false
}

/// The real call: Windows runs the sequence; elsewhere it says so.
/// The NSIS command line of the silent install: the setup quoted, `/S`, `/D=<folder>` last and unquoted.
pub fn installer_command_line(setup: &str, folder: &str) -> String {
    format!("\"{setup}\" /S /D={folder}")
}

/// The restart command line: the exe quoted, the project quoted when it is an absolute path.
pub fn restart_command_line(exe: &str, project: Option<&str>) -> String {
    match project {
        Some(p) if crate::updater::is_absolute(p) => format!("\"{exe}\" \"{p}\""),
        _ => format!("\"{exe}\""),
    }
}

#[cfg(windows)]
pub fn run_installer(
    os: &mut impl InstallerOs,
    setup: &str,
    folder: &str,
    exe: Option<&str>,
    project: Option<&str>,
) -> InstallerOutcome {
    run_installer_sequence(os, setup, folder, exe, project)
}

#[cfg(not(windows))]
pub fn run_installer(
    _os: &mut impl InstallerOs,
    _setup: &str,
    _folder: &str,
    _exe: Option<&str>,
    _project: Option<&str>,
) -> InstallerOutcome {
    InstallerOutcome::Unsupported
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Fake {
        calls: Vec<String>,
        launch_error: Option<String>,
        wait: Option<WaitOutcome>,
        code: i32,
        lynx_ok: bool,
    }

    impl InstallerOs for Fake {
        fn launch(&mut self, setup: &str, folder: &str) -> Result<Process, String> {
            self.calls.push(format!("launch({setup},{folder})"));
            match &self.launch_error {
                Some(e) => Err(e.clone()),
                None => Ok(Process(7)),
            }
        }
        fn wait(&mut self, process: Process, timeout_ms: u64) -> WaitOutcome {
            self.calls.push(format!("wait({},{timeout_ms})", process.0));
            self.wait.unwrap_or(WaitOutcome::Exited)
        }
        fn exit_code(&mut self, process: Process) -> i32 {
            self.calls.push(format!("exit({})", process.0));
            self.code
        }
        fn close(&mut self, process: Process) {
            self.calls.push(format!("close({})", process.0));
        }
        fn start_lynx(&mut self, exe: &str, project: Option<&str>) -> bool {
            self.calls.push(format!("start({exe},{})", project.unwrap_or("")));
            self.lynx_ok
        }
    }

    #[test]
    fn the_installer_runs_waits_and_restarts() {
        let mut os = Fake { lynx_ok: true, ..Default::default() };
        let out = run_installer_sequence(&mut os, "/u/setup.exe", "/u", Some("/u/LYNX.exe"), Some("/p/song.flp"));
        assert_eq!(out, InstallerOutcome::Installed { restarted: true });
        assert_eq!(
            os.calls,
            [
                "launch(/u/setup.exe,/u)",
                "wait(7,600000)",
                "exit(7)",
                "close(7)",
                "start(/u/LYNX.exe,/p/song.flp)"
            ]
        );
        // no exe to restart: installed all the same
        let mut os = Fake::default();
        assert_eq!(run_installer_sequence(&mut os, "s", "f", None, None), InstallerOutcome::Installed { restarted: false });
    }

    #[test]
    fn every_failure_is_named() {
        // the OS refuses to start it
        let mut os = Fake { launch_error: Some("access denied".into()), ..Default::default() };
        assert_eq!(run_installer_sequence(&mut os, "s", "f", None, None), InstallerOutcome::LaunchFailed("access denied".into()));
        assert_eq!(os.calls, ["launch(s,f)"]);
        // a timeout: the handle is closed and nothing restarts
        let mut os = Fake { wait: Some(WaitOutcome::TimedOut), ..Default::default() };
        assert_eq!(run_installer_sequence(&mut os, "s", "f", Some("LYNX.exe"), None), InstallerOutcome::TimedOut);
        assert_eq!(os.calls, ["launch(s,f)", "wait(7,600000)", "close(7)"]);
        // a nonzero exit code
        let mut os = Fake { code: 3, lynx_ok: true, ..Default::default() };
        assert_eq!(run_installer_sequence(&mut os, "s", "f", Some("LYNX.exe"), None), InstallerOutcome::ExitCode(3));
        assert!(!os.calls.iter().any(|c| c.starts_with("start")));
        // a missing process handle still takes its code (the C++ treats it as exited)
        let mut os = Fake { wait: Some(WaitOutcome::NoHandle), lynx_ok: false, ..Default::default() };
        assert_eq!(run_installer_sequence(&mut os, "s", "f", Some("LYNX.exe"), None), InstallerOutcome::Installed { restarted: false });
    }

    #[test]
    fn the_command_lines_are_the_nsys_and_restart_ones() {
        assert_eq!(installer_command_line("C:\\u\\setup.exe", "C:\\Program Files\\LYNX"), "\"C:\\u\\setup.exe\" /S /D=C:\\Program Files\\LYNX");
        assert_eq!(restart_command_line("C:\\LYNX.exe", Some("C:\\songs\\a.flp")), "\"C:\\LYNX.exe\" \"C:\\songs\\a.flp\"");
        assert_eq!(restart_command_line("C:\\LYNX.exe", Some("song.flp")), "\"C:\\LYNX.exe\"");
        assert_eq!(restart_command_line("C:\\LYNX.exe", None), "\"C:\\LYNX.exe\"");
    }

    #[test]
    fn the_platform_gate() {
        assert_eq!(installer_available(), cfg!(windows));
        let mut os = Fake { lynx_ok: true, ..Default::default() };
        let out = run_installer(&mut os, "s", "f", Some("LYNX.exe"), None);
        if cfg!(windows) {
            assert_eq!(out, InstallerOutcome::Installed { restarted: true });
        } else {
            assert_eq!(out, InstallerOutcome::Unsupported);
            assert!(os.calls.is_empty());
        }
    }
}

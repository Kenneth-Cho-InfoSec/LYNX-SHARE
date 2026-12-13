//! The bridge application entry's OS calls and dispatch (`Bridge32Main.cpp`'s `initialise` /
//! `shutdown`).
//!
//! The portable command line and state machine are in [`crate::bridge`] (ported in `lynx-platform`). Here
//! are the steps around them: the x87 control word applied before plugin calls (32-bit x86), the Windows
//! error-mode switch and process termination, and [`execute`], which drives the state machine against
//! [`BridgeServices`] (the plugin scan and the sandbox worker, which need the plugin host).

use crate::bridge::{BridgeAction, BridgeMachine, BridgeMode};

/// FL's bridge runs plugins with x87 control word 0x033F; `LYNX_BRIDGE32_X87` overrides it. Only 32-bit
/// x86 has x87 maths in the plugin; elsewhere this does nothing.
pub fn apply_float_mode() {
    #[cfg(target_arch = "x86")]
    {
        let env = std::env::var("LYNX_BRIDGE32_X87").ok();
        let word = crate::bridge::x87_control_word(env.as_deref());
        if let Ok(word) = u16::try_from(word) {
            if word != 0 && current_control_word() != word {
                set_control_word(word);
            }
        }
    }
}

#[cfg(target_arch = "x86")]
fn current_control_word() -> u16 {
    let mut word: u16 = 0;
    // SAFETY: fnstcw stores the x87 control word into a valid u16; it touches no memory this compiler owns.
    unsafe { core::arch::asm!("fnstcw [{0}]", in(reg) &mut word, options(nostack, preserves_flags)) };
    word
}

#[cfg(target_arch = "x86")]
fn set_control_word(word: u16) {
    // SAFETY: fldcw loads the control word from a valid u16.
    unsafe { core::arch::asm!("fldcw [{0}]", in(reg) &word, options(nostack, preserves_flags)) };
}

/// `SetErrorMode`: no Windows error boxes for a crashing plugin or a missing DLL (LYNX reports it).
#[cfg(windows)]
pub fn suppress_error_boxes() {
    const SEM_FAILCRITICALERRORS: u32 = 0x0001;
    const SEM_NOGPFAULTERRORBOX: u32 = 0x0002;
    const SEM_NOOPENFILEERRORBOX: u32 = 0x8000;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetErrorMode(mode: u32) -> u32;
    }
    // SAFETY: a documented process-wide setting.
    unsafe {
        SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX | SEM_NOOPENFILEERRORBOX);
    }
}

#[cfg(not(windows))]
pub fn suppress_error_boxes() {}

/// `TerminateProcess (GetCurrentProcess(), code)`: the C++ ends without unloading the plugins (their
/// teardown may hang or crash). On Windows that is the real call; elsewhere it is a normal exit.
pub fn terminate_process(code: i32) -> ! {
    #[cfg(windows)]
    {
        use std::ffi::c_void;
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetCurrentProcess() -> *mut c_void;
            fn TerminateProcess(handle: *mut c_void, code: u32) -> i32;
        }
        // SAFETY: the current process's pseudo-handle and a documented call; it does not return.
        unsafe {
            TerminateProcess(GetCurrentProcess(), code as u32);
        }
    }
    std::process::exit(code)
}

/// What the entry does for the bridge's work: the plugin scan and the sandbox worker.
pub trait BridgeServices {
    /// `scanOneFile`: describe the plugin into the result file; false when it could not be written.
    fn scan(&mut self, format: &str, file: &str, result: &str) -> bool;
    /// `runPluginSandboxWorker`: true while the child ran (false is `setApplicationReturnValue (2)`).
    fn run_sandbox(&mut self, command_line: &str) -> bool;
    /// `shutdownPluginSandboxWorker`: releases the child when the application ends.
    fn shutdown(&mut self) {}
}

/// `initialise`: starts the mode's work and returns the process's exit code.
pub fn execute(machine: &mut BridgeMachine, services: &mut dyn BridgeServices) -> i32 {
    // `initialise`'s first step: no Windows error boxes for a crashing plugin or a missing DLL
    suppress_error_boxes();
    match machine.start() {
        BridgeAction::Scan { format, file, result } => {
            services.scan(&format, &file, &result);
            // the answer is written: end without unloading the plugin (its teardown may hang)
            if let BridgeAction::Terminate(code) = machine.scan_finished() { code } else { 0 }
        }
        BridgeAction::RunSandbox(command_line) => {
            let ok = services.run_sandbox(&command_line);
            if let BridgeAction::Terminate(code) = machine.sandbox_finished(ok) { code } else { 0 }
        }
        BridgeAction::Terminate(code) => code,
        BridgeAction::None => match machine.mode {
            // a bad --scan-one: the C++ falls through to the sandbox worker, which refuses the line
            BridgeMode::Usage => 2,
            _ => 0,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct FakeServices {
        scans: Vec<(String, String, String)>,
        sandboxes: Vec<String>,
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
    }

    #[test]
    fn scan_one_scans_and_exits() {
        let mut machine = BridgeMachine::from_command_line("LYNX-bridge32.exe --scan-one VST3 C:\\x.dll out.xml");
        let mut services = FakeServices::default();
        assert_eq!(execute(&mut machine, &mut services), 0);
        assert_eq!(services.scans, vec![("VST3".into(), "C:\\x.dll".into(), "out.xml".into())]);
        assert!(services.sandboxes.is_empty());
    }

    #[test]
    fn the_plugin_host_runs_the_sandbox_and_reports_its_failure() {
        let mut machine = BridgeMachine::from_command_line("LYNX-bridge32.exe --lynx-plugin-host:pipe");
        let mut services = FakeServices { sandbox_ok: false, ..Default::default() };
        assert_eq!(execute(&mut machine, &mut services), 2);
        assert_eq!(services.sandboxes, vec!["LYNX-bridge32.exe --lynx-plugin-host:pipe".to_owned()]);
        let mut machine = BridgeMachine::from_command_line("LYNX-bridge32.exe --lynx-plugin-host:pipe");
        let mut services = FakeServices { sandbox_ok: true, ..Default::default() };
        assert_eq!(execute(&mut machine, &mut services), 0);
    }

    #[test]
    fn an_incomplete_scan_one_exits_with_the_cpp_code() {
        let mut machine = BridgeMachine::from_command_line("LYNX-bridge32.exe --scan-one VST");
        let mut services = FakeServices::default();
        assert_eq!(execute(&mut machine, &mut services), 2);
        assert!(services.scans.is_empty());
    }

    #[test]
    fn the_float_mode_call_is_safe_everywhere() {
        apply_float_mode(); // a no-op off 32-bit x86
    }
}

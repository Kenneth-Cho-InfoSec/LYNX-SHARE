//! The exception-dispatch decisions of `src/platform/CrashGuard.cpp` (`stackWordsInModules`,
//! `insideExceptionDispatch`, `faultIsTheApps`), moved out of the Windows-only block so they are testable
//! everywhere. The SEH frame, `NtCurrentTeb` and the unwind adapter stay OS glue; these functions take the
//! stack words and the module lookup as inputs.

use crate::crash_handlers::{ModuleId, ModuleTable};
use crate::crash_os::{frame_text, on_own_stack};

/// A resolved address: the module's base, its file path and the nearest symbol.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AddressInfo {
    pub base: usize,
    pub file: String,
    pub symbol: Option<String>,
}

/// The words of the calling thread's stack above `rsp` that point into loaded modules, as
/// `rsp+0x… module+0x…` lines (`CrashGuard.cpp` `stackWordsInModules`): at most 96 lines, the nearest
/// 32 KiB, skipping words below 0x10000 and words no module holds.
pub fn stack_words_in_modules(
    rsp: u64,
    stack_low: u64,
    stack_high: u64,
    mut read_word: impl FnMut(u64) -> u64,
    mut resolve: impl FnMut(usize) -> Option<AddressInfo>,
) -> String {
    if !on_own_stack(rsp, stack_low, stack_high) {
        return String::new();
    }
    let end = stack_high.min(rsp.saturating_add(32768));
    let mut text = String::new();
    let mut lines = 0;
    let mut at = rsp;
    while at.saturating_add(8) <= end && lines < 96 {
        let word = read_word(at);
        if word >= 0x10000 {
            if let Some(info) = resolve(word as usize) {
                text.push_str(&format!(
                    "rsp+0x{:04x}  {}\n",
                    at - rsp,
                    frame_text(Some(&info.file), info.base, info.symbol.as_deref(), word as usize)
                ));
                lines += 1;
            }
        }
        at += 8;
    }
    text
}

/// Whether `frames` (an unwind of the faulting thread, innermost first) shows Windows' own exception dispatch
/// under the fault: the fault is in `ntdll` and one of the nearest frames is `KiUserExceptionDispatcher`
/// (the dispatch of an earlier exception of this thread is under it). `dispatcher` is that function's
/// address, `ntdll` its module.
pub fn inside_exception_dispatch(
    faulting_instruction: usize,
    frames: &[usize],
    ntdll: ModuleId,
    dispatcher: usize,
    modules: &dyn ModuleTable,
) -> bool {
    if dispatcher == 0 || modules.module_of(faulting_instruction) != Some(ntdll) {
        return false;
    }
    frames
        .iter()
        .take(8)
        .skip(1)
        .any(|&frame| frame >= dispatcher && frame < dispatcher.saturating_add(0x100))
}

/// Whether a fault on a stack that does not walk is the app's own: the first of the fault address and the
/// nearest stack words that is in a module outside Windows' folder is in the app's executable
/// (`CrashGuard.cpp` `faultIsTheApps`). A fault in a plugin's module, or in code no module holds, is not.
///
/// `stack_words` are the words at `rsp`, `rsp + 8`, ...; `stack_high` is the thread's stack base.
pub fn fault_is_the_apps(
    faulting_instruction: usize,
    rsp: u64,
    stack_high: u64,
    stack_words: &[usize],
    modules: &dyn ModuleTable,
) -> bool {
    let mut address = faulting_instruction;
    let mut at = rsp;
    let mut next_word = 0;
    let mut candidates = 0;
    while candidates < 5 {
        match modules.module_of(address).filter(|_| address >= 0x10000) {
            Some(module) => {
                candidates += 1;
                if modules.is_lynx_executable(module) {
                    return true;
                }
                if !modules.is_system(module) {
                    return false;
                }
            }
            None if candidates == 0 => return false,
            None => {}
        }
        if at.saturating_add(8) > stack_high || at > rsp.saturating_add(512) {
            return false;
        }
        let Some(&word) = stack_words.get(next_word) else { return false };
        address = word;
        at += 8;
        next_word += 1;
    }
    false
}

/// Windows' `watchedModuleOf`: the watched module that holds `path`, comparing case-insensitively with both
/// separators equal, and only at a path boundary (the exact file or a file inside its folder).
pub fn watched_module_of_windows(watched: &[&str], path: &str) -> Option<usize> {
    fn same(a: char, b: char) -> bool {
        let normal = |c: char| if c == '/' { '\\' } else { c };
        let (a, b) = (normal(a), normal(b));
        a == b || a.eq_ignore_ascii_case(&b)
    }
    watched.iter().position(|watched| {
        let mut w = watched.chars();
        let mut p = path.chars();
        loop {
            match (w.next(), p.next()) {
                (Some(a), Some(b)) if same(a, b) => {}
                (Some(_), _) => return false,
                (None, None) => return true,
                (None, Some(b)) => return b == '\\' || b == '/',
            }
        }
    })
}

/// A parked Windows plugin-thread fault: the watched module, the blamed frame and its module.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowsPark {
    pub watched: usize,
    pub blamed_frame: usize,
    pub blamed_module: ModuleId,
}

/// The blame walk of `parkWindowsPluginThread`: from the faulting frame outwards, the first module that is not
/// a system module is blamed; it must be a watched module, and no LYNX frame may appear anywhere. A frame in no
/// module before anything is blamed ends the walk (nobody to blame); after it, such frames are skipped.
/// `walks_to_thread_start` and `window_fault_catchable` are checked before this.
pub fn windows_park_decision(frames: &[usize], modules: &dyn ModuleTable, watched: &[&str]) -> Option<WindowsPark> {
    let mut watched_index = None;
    let mut blamed = None;
    for (i, &address) in frames.iter().enumerate() {
        let Some(module) = modules.module_of(address) else {
            if blamed.is_none() {
                break;
            }
            continue;
        };
        if modules.is_lynx_executable(module) {
            watched_index = None; // a LYNX frame anywhere: LYNX's own thread (or a LYNX call), a crash
            blamed = Some(frames.len());
            break;
        }
        let Some(path) = modules.name(module) else { continue };
        if blamed.is_none() && !modules.is_system(module) {
            blamed = Some(i);
            watched_index = watched_module_of_windows(watched, path);
            if watched_index.is_none() {
                break; // a module nobody watches: the crash handler
            }
        }
    }
    let blamed_frame = blamed?;
    if blamed_frame >= frames.len() {
        return None;
    }
    Some(WindowsPark {
        watched: watched_index?,
        blamed_frame,
        blamed_module: modules.module_of(frames[blamed_frame])?,
    })
}

/// `formatFrames`: each described frame on its own numbered line, `?` when the description is empty.
pub fn format_frame_lines(frames: &[usize], mut describe: impl FnMut(usize) -> String) -> String {
    let mut text = String::new();
    for (index, &address) in frames.iter().enumerate() {
        let line = describe(address);
        text.push_str(&format!("{index}: {}\n", if line.is_empty() { "?" } else { line.as_str() }));
    }
    text
}

/// The most frames `moduleBacktrace` captures (`CrashGuard.cpp`: `void* raw[96]`).
pub const MAX_MODULE_BACKTRACE: usize = 96;

/// The frames `moduleBacktrace(skip)` reports from a raw capture of at most 96: the capture itself and the
/// `skip` frames above it (the C++ drops `skip + 1` — `exceptionBacktrace` itself and `moduleBacktrace`).
pub fn module_backtrace_frames(raw: &[usize], skip: i32) -> &[usize] {
    let captured = &raw[..raw.len().min(MAX_MODULE_BACKTRACE)];
    let drop = (skip.max(-1) + 1) as usize;
    captured.get(drop..).unwrap_or(&[])
}

/// The signal names of `exceptionBacktrace`'s Unix header (`CrashGuard.cpp`'s ternary).
pub fn signal_name(signal: i32) -> &'static str {
    #[cfg(unix)]
    {
        match signal {
            x if x == libc::SIGSEGV => "segmentation fault",
            x if x == libc::SIGBUS => "bus error",
            x if x == libc::SIGILL => "illegal instruction",
            x if x == libc::SIGFPE => "floating-point exception",
            x if x == libc::SIGABRT => "abort",
            _ => "signal",
        }
    }
    #[cfg(not(unix))]
    {
        match signal {
            11 => "segmentation fault",
            7 => "bus error",
            4 => "illegal instruction",
            8 => "floating-point exception",
            6 => "abort",
            _ => "signal",
        }
    }
}

/// The Unix `exceptionBacktrace` header line: `signal <n> (<name>)`.
pub fn signal_header(signal: i32) -> String {
    format!("signal {signal} ({})\n", signal_name(signal))
}

/// The Windows `exceptionBacktrace` header: `exception 0x<08x> (<describe>) at <faulting instruction>`.
pub fn exception_header(code: u32, faulting_instruction: &str) -> String {
    format!("exception 0x{code:08x} ({}) at {faulting_instruction}\n", crate::crash_handlers::describe(code))
}

/// Where an unwalkable stack's frames end (`exceptionBacktrace`): the first frame from the second on that is in
/// no module keeps itself and stops the list there (the walk stopped reading code addresses). `in_module`
/// answers the C++ `RtlPcToFileHeader` test.
pub fn unwalkable_frame_count(frames: &[usize], mut in_module: impl FnMut(usize) -> bool) -> usize {
    for i in 1..frames.len() {
        if !in_module(frames[i]) {
            return i + 1;
        }
    }
    frames.len()
}

/// The Windows `exceptionBacktrace` text: the header (when there is an exception record), the numbered frames
/// (truncated where the walk stops when the stack could not be walked), and then the stack-word lines under
/// their heading. The unwind (`unwind`), `describeAddress` and the stack words (`stack_words_in_modules`)
/// are the caller's, as `formatFrames`' symbol lookup is.
#[allow(clippy::too_many_arguments)]
pub fn exception_backtrace_text(
    header: Option<&str>,
    frames: &[usize],
    unwalkable: bool,
    stack_words: &str,
    mut describe: impl FnMut(usize) -> String,
    mut in_module: impl FnMut(usize) -> bool,
) -> String {
    let mut text = header.unwrap_or_default().to_owned();
    let shown = if unwalkable { &frames[..unwalkable_frame_count(frames, &mut in_module)] } else { frames };
    text.push_str(&format_frame_lines(shown, &mut describe));
    if unwalkable && !stack_words.is_empty() {
        text.push_str("--- the stack could not be walked to the thread's first frame; the words on it that point into modules (the callers are among them)\n");
        text.push_str(stack_words);
    }
    text
}

/// What `firstChance` decided for one fault.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnwalkableAction {
    /// Continue the search: not a fault to report.
    Ignore,
    /// Report this fault and terminate with its code.
    ReportCurrent,
    /// Windows' dispatch of an earlier fault faulted: report the remembered fault and terminate.
    ReportPending,
    /// Remember this fault (a plugin may handle it); report it if the dispatch faults later.
    Remember,
}

/// The state `firstChance` keeps between faults.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UnwalkableFaults {
    reported: bool,
    busy_thread: Option<u32>,
    pending_thread: Option<u32>,
}

impl UnwalkableFaults {
    pub fn reported(&self) -> bool {
        self.reported
    }

    pub fn pending_thread(&self) -> Option<u32> {
        self.pending_thread
    }

    /// The first-chance decision for a processor fault on `thread`: a fault on a stack that does not walk is
    /// either the app's crash or remembered; a fault inside Windows' own dispatch reports the earlier fault.
    /// The Win32 filter's SEH frame, the handler call and `TerminateProcess` are the caller's.
    #[allow(clippy::too_many_arguments)]
    pub fn first_chance(
        &mut self,
        thread: u32,
        handler_installed: bool,
        processor_fault: bool,
        inside_dispatch: bool,
        on_own_stack: bool,
        walks_to_thread_start: bool,
        fault_is_apps: bool,
    ) -> UnwalkableAction {
        if !handler_installed || !processor_fault || self.reported {
            return UnwalkableAction::Ignore;
        }
        if self.busy_thread.is_some() {
            // the hook's own fault, or another thread's fault while one is looked at
            return UnwalkableAction::Ignore;
        }
        self.busy_thread = Some(thread);
        let action = if inside_dispatch {
            // no handler will ever run: the dispatch of this fault walks the same stack and faults again
            self.reported = true;
            if self.pending_thread == Some(thread) {
                UnwalkableAction::ReportPending
            } else {
                UnwalkableAction::ReportCurrent
            }
        } else if on_own_stack && !walks_to_thread_start {
            if fault_is_apps {
                self.reported = true;
                UnwalkableAction::ReportCurrent
            } else {
                // somebody else's (a plugin's module, generated code): remembered only
                self.pending_thread = Some(thread);
                UnwalkableAction::Remember
            }
        } else {
            UnwalkableAction::Ignore
        };
        self.busy_thread = None;
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    const APP: usize = 0x1_0000;
    const SYSTEM: usize = 0x2_0000;
    const PLUGIN: usize = 0x3_0000;
    const NTDLL: usize = 0x4_0000;

    struct Modules(Vec<ModuleId>);

    impl ModuleTable for Modules {
        fn module_of(&self, address: usize) -> Option<ModuleId> {
            self.0.iter().copied().find(|m| address >= m.0 && address < m.0 + 0x1000)
        }
        fn is_system(&self, module: ModuleId) -> bool {
            module.0 == SYSTEM || module.0 == NTDLL
        }
        fn is_lynx_executable(&self, module: ModuleId) -> bool {
            module.0 == APP
        }
        fn name(&self, _module: ModuleId) -> Option<&str> {
            None
        }
    }

    fn modules() -> Modules {
        Modules(vec![ModuleId(APP), ModuleId(SYSTEM), ModuleId(PLUGIN), ModuleId(NTDLL)])
    }

    #[test]
    fn stack_words_show_only_module_words_with_four_hex_offset_digits() {
        let memory: HashMap<u64, u64> = [
            (0x100, 0x1234),          // (below 0x10000: skipped)
            (0x108, 0x3_0010),        // the plugin at +0x10
            (0x110, 0x9999),          // (no module)
            (0x118, 0x2_0020),        // the system module at +0x20
        ]
        .into_iter()
        .collect();
        let info = |address: usize| match modules().module_of(address) {
            Some(m) => Some(AddressInfo { base: m.0, file: format!("/lib/mod{}.dll", m.0), symbol: (m.0 == PLUGIN).then(|| "thing".to_string()) }),
            None => None,
        };
        let text = stack_words_in_modules(0x100, 0x0, 0x1000, |at| memory.get(&at).copied().unwrap_or(0), info);
        assert_eq!(text, "rsp+0x0008  mod196608.dll+0x10  (thing)\nrsp+0x0018  mod131072.dll+0x20\n");
    }

    #[test]
    fn stack_words_need_the_threads_own_stack_and_stop_at_the_caps() {
        assert!(on_own_stack(0x100, 0, 0x1000));
        let read = |_: u64| 0x3_0010u64;
        let info = |_address: usize| Some(AddressInfo { base: PLUGIN, file: "p.dll".into(), symbol: None });
        assert_eq!(stack_words_in_modules(0x100, 0x108, 0x1000, read, info), ""); // (rsp below stack low)
        assert_eq!(stack_words_in_modules(0x102, 0x0, 0x1000, read, info), ""); // (not 8-aligned)
        // 100 module words: only the nearest 96 make a line
        let text = stack_words_in_modules(0x100, 0x0, 0x1000, read, info);
        assert_eq!(text.lines().count(), 96);
        // the 32 KiB bound: only a word at rsp + 32768 would resolve, and that one is past the end
        let far = |at: u64| if at == 0x100 + 32768 { 0x3_0010 } else { 0 };
        assert_eq!(stack_words_in_modules(0x100, 0x0, 0x100000, far, info), "");
        let near = |at: u64| if at == 0x100 + 32760 { 0x3_0010 } else { 0 };
        assert_eq!(stack_words_in_modules(0x100, 0x0, 0x100000, near, info).lines().count(), 1);
    }

    #[test]
    fn dispatch_is_recognised_only_in_ntdll_and_under_the_dispatcher() {
        let m = modules();
        let d = NTDLL + 0x100;
        assert!(inside_exception_dispatch(NTDLL + 0x10, &[NTDLL + 0x10, NTDLL + 0x110, APP], ModuleId(NTDLL), d, &m));
        assert!(!inside_exception_dispatch(NTDLL + 0x10, &[NTDLL + 0x10, NTDLL + 0x200], ModuleId(NTDLL), d, &m));
        assert!(!inside_exception_dispatch(NTDLL + 0x10, &[NTDLL + 0x10, d + 0x100], ModuleId(NTDLL), d, &m)); // (exclusive)
        assert!(!inside_exception_dispatch(NTDLL + 0x10, &[d + 0x10], ModuleId(NTDLL), d, &m)); // (frame 0 is the fault)
        assert!(!inside_exception_dispatch(APP + 0x10, &[APP + 0x10, d + 0x10], ModuleId(NTDLL), d, &m));
        assert!(!inside_exception_dispatch(NTDLL + 0x10, &[NTDLL + 0x10, d + 0x10], ModuleId(NTDLL), 0, &m));
    }

    #[test]
    fn a_fault_belongs_to_the_app_only_when_the_first_module_is_lynx() {
        let m = modules();
        let high = 0x1000;
        assert!(fault_is_the_apps(APP + 0x10, 0x100, high, &[], &m));
        assert!(!fault_is_the_apps(PLUGIN + 0x10, 0x100, high, &[], &m));
        assert!(!fault_is_the_apps(0x10, 0x100, high, &[], &m)); // (no module at all)
        // a system frame is skipped: the app under it wins
        assert!(fault_is_the_apps(SYSTEM + 0x10, 0x100, high, &[APP + 0x20], &m));
        // a plugin under it does not
        assert!(!fault_is_the_apps(SYSTEM + 0x10, 0x100, high, &[PLUGIN + 0x20], &m));
        // a word no module holds keeps looking
        assert!(fault_is_the_apps(SYSTEM + 0x10, 0x100, high, &[0x9999, APP + 0x20], &m));
        // five system candidates and no app: not the app's
        let system_words = [SYSTEM, SYSTEM + 0x10, SYSTEM + 0x20, SYSTEM + 0x30, SYSTEM + 0x40];
        assert!(!fault_is_the_apps(SYSTEM, 0x100, high, &system_words, &m));
    }

    #[test]
    fn frames_are_numbered_and_an_empty_description_is_a_question_mark() {
        let text = format_frame_lines(&[0x100, 0x200, 0x300], |address| match address {
            0x100 => "LYNX.exe+0x10".to_owned(),
            0x300 => String::new(),
            _ => "?".to_owned(),
        });
        assert_eq!(text, "0: LYNX.exe+0x10\n1: ?\n2: ?\n");
        assert_eq!(format_frame_lines(&[], |_| String::new()), "");
    }

    #[test]
    fn module_backtrace_skips_its_own_frames_and_caps_at_96() {
        let raw: Vec<usize> = (0..120).collect();
        assert_eq!(module_backtrace_frames(&raw, 0), &(1..96).collect::<Vec<_>>()[..]);
        assert_eq!(module_backtrace_frames(&raw, 1), &(2..96).collect::<Vec<_>>()[..]);
        assert_eq!(module_backtrace_frames(&[10, 20, 30], 0), &[20, 30][..]);
        assert!(module_backtrace_frames(&[10, 20], 5).is_empty());
        assert_eq!(module_backtrace_frames(&[10, 20], -1), &[10, 20][..]);
    }

    #[test]
    fn exception_backtrace_headers_and_the_unwalkable_tail() {
        #[cfg(unix)]
        {
            assert_eq!(signal_header(libc::SIGSEGV), "signal 11 (segmentation fault)\n");
            assert_eq!(signal_header(libc::SIGABRT), "signal 6 (abort)\n");
            assert_eq!(signal_name(999), "signal");
        }
        assert_eq!(
            exception_header(0xC000_0005, "LYNX.exe+0x1234"),
            "exception 0xc0000005 (access violation) at LYNX.exe+0x1234\n"
        );
        // an unwalkable stack stops at the first frame in no module (frame 0 is never tested)
        let frames = [0x10usize, APP + 1, 0x9999, APP + 2];
        let in_module = |a: usize| modules().module_of(a).is_some();
        assert_eq!(unwalkable_frame_count(&frames, in_module), 3);
        assert_eq!(unwalkable_frame_count(&frames[..2], in_module), 2);
        assert_eq!(unwalkable_frame_count(&[], in_module), 0);
        let describe = |a: usize| format!("mod+0x{a:x}");
        let text = exception_backtrace_text(None, &frames, true, "rsp+0x0000  mod+0x1\n", describe, in_module);
        assert_eq!(
            text,
            "0: mod+0x10\n1: mod+0x10001\n2: mod+0x9999\n--- the stack could not be walked to the thread's first frame; the words on it that point into modules (the callers are among them)\nrsp+0x0000  mod+0x1\n"
        );
        // a walkable stack: every frame, no stack words, whatever was passed
        let text = exception_backtrace_text(Some("exception 0xc0000005 (access violation) at mod+0x10\n"), &frames, false, "rsp+0x0000  mod+0x1\n", describe, in_module);
        assert_eq!(text.lines().count(), 5);
        assert!(!text.contains("could not be walked"));
        // unwalkable but no module words on the stack: no heading
        let text = exception_backtrace_text(None, &frames, true, "", describe, in_module);
        assert!(!text.contains("could not be walked"));
    }

    #[test]
    fn an_unwalkable_fault_is_reported_or_remembered_once() {
        let mut s = UnwalkableFaults::default();
        // not a processor fault, no handler, or not the app's stack: nothing
        assert_eq!(s.first_chance(1, false, true, false, true, false, true), UnwalkableAction::Ignore);
        assert_eq!(s.first_chance(1, true, false, false, true, false, true), UnwalkableAction::Ignore);
        assert_eq!(s.first_chance(1, true, true, false, false, false, true), UnwalkableAction::Ignore);
        assert_eq!(s.first_chance(1, true, true, false, true, true, true), UnwalkableAction::Ignore);
        // a plugin's unwalkable fault is remembered, then reported when the dispatch faults
        assert_eq!(s.first_chance(7, true, true, false, true, false, false), UnwalkableAction::Remember);
        assert_eq!(s.pending_thread(), Some(7));
        assert!(!s.reported());
        assert_eq!(s.first_chance(7, true, true, true, false, false, false), UnwalkableAction::ReportPending);
        assert!(s.reported());
        // once reported, every later fault is ignored
        assert_eq!(s.first_chance(8, true, true, false, true, false, true), UnwalkableAction::Ignore);
    }

    #[test]
    fn the_apps_unwalkable_fault_is_reported_and_a_busy_hook_ignores_the_fault() {
        let mut s = UnwalkableFaults::default();
        assert_eq!(s.first_chance(1, true, true, false, true, false, true), UnwalkableAction::ReportCurrent);
        assert!(s.reported());
        // the dispatch of another thread's earlier fault reports it, not the current one
        let mut s = UnwalkableFaults::default();
        assert_eq!(s.first_chance(1, true, true, false, true, false, false), UnwalkableAction::Remember);
        assert_eq!(s.first_chance(2, true, true, true, false, false, false), UnwalkableAction::ReportCurrent);
        // a hook's own fault (its thread is busy) is not looked at, and the busy mark stays
        let mut s = UnwalkableFaults::default();
        s.busy_thread = Some(3);
        assert_eq!(s.first_chance(3, true, true, false, true, false, true), UnwalkableAction::Ignore);
        assert_eq!(s.busy_thread, Some(3));
        assert_eq!(s.first_chance(4, true, true, false, true, false, true), UnwalkableAction::Ignore);
        assert_eq!(s.busy_thread, Some(3));
    }

    #[test]
    fn windows_watched_paths_match_case_and_separator_insensitively_at_a_boundary() {
        let watched = ["C:\\Program Files\\VST\\Plug.dll", "/opt/plug.vst3"];
        assert_eq!(watched_module_of_windows(&watched, "C:\\Program Files\\VST\\Plug.dll"), Some(0));
        assert_eq!(watched_module_of_windows(&watched, "c:/program files/vst/PLUG.DLL"), Some(0));
        assert_eq!(watched_module_of_windows(&watched, "C:\\Program Files\\VST\\Plug.dll\\inner.dll"), Some(0));
        assert_eq!(watched_module_of_windows(&watched, "C:\\Program Files\\VST\\Plug.dllx"), None);
        assert_eq!(watched_module_of_windows(&watched, "C:\\Program Files\\VST"), None);
        assert_eq!(watched_module_of_windows(&watched, "/opt/plug.vst3"), Some(1));
        assert_eq!(watched_module_of_windows(&watched, "/opt/plug.vst3/"), Some(1)); // (a separator is a boundary)
        assert_eq!(watched_module_of_windows(&watched, "/opt/plug.vst3x"), None);
        assert_eq!(watched_module_of_windows(&[], "/opt/plug.vst3"), None);
    }

    #[test]
    fn a_windows_plugin_thread_is_parked_only_when_the_blamed_module_is_watched() {
        const LYNX: usize = 0x1_0000;
        const SYS: usize = 0x2_0000;
        const PLUG: usize = 0x3_0000;
        const OTHER: usize = 0x4_0000;
        const UNNAMED: usize = 0x5_0000;
        struct Named;
        impl ModuleTable for Named {
            fn module_of(&self, address: usize) -> Option<ModuleId> {
                [LYNX, SYS, PLUG, OTHER, UNNAMED].into_iter().find(|m| address >= *m && address < m + 0x1000).map(ModuleId)
            }
            fn is_system(&self, module: ModuleId) -> bool {
                module.0 == SYS
            }
            fn is_lynx_executable(&self, module: ModuleId) -> bool {
                module.0 == LYNX
            }
            fn name(&self, module: ModuleId) -> Option<&str> {
                match module.0 {
                    LYNX => Some("C:\\LYNX\\LYNX.exe"),
                    SYS => Some("C:\\Windows\\System32\\ntdll.dll"),
                    PLUG => Some("C:\\Plugins\\a.vst3"),
                    OTHER => Some("C:\\Other\\b.dll"),
                    _ => None,
                }
            }
        }
        let m = Named;
        let watched = ["C:\\Plugins\\a.vst3"];
        let park = windows_park_decision(&[PLUG + 0x10], &m, &watched).expect("watched plugin");
        assert_eq!(park, WindowsPark { watched: 0, blamed_frame: 0, blamed_module: ModuleId(PLUG) });
        // a system frame is skipped: the plugin under it is blamed
        assert_eq!(windows_park_decision(&[SYS, PLUG + 0x10], &m, &watched).unwrap().blamed_frame, 1);
        // LYNX anywhere means the thread is not the plugin's
        assert_eq!(windows_park_decision(&[LYNX], &m, &watched), None);
        assert_eq!(windows_park_decision(&[PLUG, LYNX], &m, &watched), None);
        // the first non-system module must be watched
        assert_eq!(windows_park_decision(&[OTHER], &m, &watched), None);
        // a module-less frame before anything is blamed ends the walk; after it, it is skipped
        assert_eq!(windows_park_decision(&[0x9999, PLUG], &m, &watched), None);
        assert!(windows_park_decision(&[PLUG, 0x9999], &m, &watched).is_some());
        // nothing blamed at all
        assert_eq!(windows_park_decision(&[SYS, SYS], &m, &watched), None);
        assert_eq!(windows_park_decision(&[], &m, &watched), None);
        // an unnamed module is skipped, the next non-system one is blamed
        assert_eq!(windows_park_decision(&[UNNAMED, PLUG], &m, &watched).unwrap().blamed_frame, 1);
        // the watched path comparison is Windows'
        assert!(windows_park_decision(&[PLUG], &m, &["c:/plugins/A.VST3"]).is_some());
    }

    #[test]
    fn the_stack_scan_stops_at_its_bounds() {
        let m = modules();
        assert!(!fault_is_the_apps(SYSTEM, 0x100, 0x104, &[APP], &m)); // (at + 8 > stack base)
        assert!(!fault_is_the_apps(SYSTEM, 0x100, 0x1000, &[0; 65], &m)); // (past rsp + 512)
        assert!(fault_is_the_apps(SYSTEM, 0x100, 0x1000, &[0; 63].iter().copied().chain([APP]).collect::<Vec<_>>(), &m));
    }
}

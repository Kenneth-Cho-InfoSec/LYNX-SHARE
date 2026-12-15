//! Port of the portable state machines of `src/platform/CrashGuard.cpp`: the exception-code names, the rule for
//! faults an editor window may catch, the heap-corruption classification, the watchdog time, and the session
//! breadcrumb file.
//!
//! The signal handlers, the fault guard, the backtrace walkers, the watchdog thread and the hang watch are OS code
//! and stay in the C++/JUCE glue (the text helpers are in `lynx-platform::crash_guard`).

use std::collections::VecDeque;
use std::path::{Path, PathBuf};

/// `0x4C590000 | signal`: a signal caught by the plugin-call guard on Linux / macOS (round 190dt).
pub const SIGNAL_CODE_BASE: u32 = 0x4C59_0000;
pub const CPP_EXCEPTION_CODE: u32 = 0xE06D_7363;
pub const GCC_EXCEPTION_CODE: u32 = 0x2047_4343;
pub const HEAP_CORRUPTION_CODE: u32 = 0xC000_0374;
/// `abort()` reaching the Windows crash handler as an exception (round 190rp).
pub const ABORT_EXCEPTION_CODE: u32 = 0xE0AB_0001;

/// SIGABRT's number (the C library's abort; 6 on every Unix, unused on Windows where the exception code decides).
const SIGABRT: i32 = 6;

/// Short English description of an exception code ("access violation", ...), or "exception".
/// Signal numbers used by the crash text (the same on Linux and macOS except SIGBUS; Windows has no such codes).
const SIGNAL_SEGV: i32 = 11;
const SIGNAL_ILL: i32 = 4;
const SIGNAL_FPE: i32 = 8;

/// SIGBUS is 7 on Linux and 10 on macOS.
fn signal_bus() -> i32 {
    if cfg!(target_os = "macos") {
        10
    } else {
        7
    }
}

pub fn describe(code: u32) -> &'static str {
    if code & 0xFFFF_0000 == SIGNAL_CODE_BASE {
        let sig = (code & 0xFF) as i32;
        return match sig {
            SIGNAL_SEGV => "segmentation fault",
            x if x == signal_bus() => "bus error",
            SIGNAL_ILL => "illegal instruction",
            SIGNAL_FPE => "floating-point exception",
            _ => "signal",
        };
    }
    match code {
        0xC000_0005 => "access violation",
        0xC000_001D => "illegal instruction",
        0xC000_0094 => "integer division by zero",
        0xC000_00FD => "stack overflow",
        0xC000_008E | 0xC000_0090 | 0xC000_0091 | 0xC000_0093 => "floating-point exception",
        0xC000_0409 => "buffer overrun",
        HEAP_CORRUPTION_CODE => "heap corruption",
        CPP_EXCEPTION_CODE | GCC_EXCEPTION_CODE => "C++ exception",
        _ => "exception",
    }
}

/// The Windows vectored exception filter's answer (`filter`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExceptionFilter {
    /// `EXCEPTION_CONTINUE_SEARCH`: not ours.
    ContinueSearch,
    /// `EXCEPTION_EXECUTE_HANDLER`: the plugin-call guard handles it.
    ExecuteHandler,
}

/// `filter`: a breakpoint or a single step belongs to the debugger; every other exception is the plugin's crash.
pub fn exception_filter(code: u32) -> ExceptionFilter {
    match code {
        0x8000_0003 // EXCEPTION_BREAKPOINT
        | 0x8000_0004 // EXCEPTION_SINGLE_STEP
        => ExceptionFilter::ContinueSearch,
        _ => ExceptionFilter::ExecuteHandler,
    }
}

/// Whether a fault with this code may be caught in a plugin editor's window (the C++ `windowFaultCatchable`, the
/// rule from `core/CrashReport.cpp`): not a debugger event, a heap corruption, a stack overflow, a fail-fast or a
/// console control event; errors and C++ / software exceptions are.
pub fn window_fault_catchable(code: u32) -> bool {
    match code {
        0x8000_0003 // breakpoint
        | 0x8000_0004 // single step
        | HEAP_CORRUPTION_CODE
        | 0xC000_00FD // stack overflow
        | 0xC000_0409 // fail-fast / buffer overrun
        | 0xC000_0602 // fail-fast exception
        | 0x406D_1388 // a thread name for a debugger
        | 0x4001_0006 | 0x4001_000A // OutputDebugString
        | 0x4001_0005 | 0x4001_0008 // Ctrl+C / Ctrl+Break
        => false,
        _ => code & 0xC000_0000 == 0xC000_0000 || code == CPP_EXCEPTION_CODE || code == GCC_EXCEPTION_CODE,
    }
}

/// Whether this exception code (NTSTATUS) is a processor fault (access violation, illegal instruction, division by
/// zero...). These are the ones the crash handler reports straight from the first-chance hook when the faulting stack
/// cannot be walked. Never C++ exceptions, debugger events, stack overflows or fail-fasts.
pub fn processor_fault(code: u32) -> bool {
    matches!(
        code,
        0xC000_0005 // access violation
            | 0xC000_0006 // in-page error
            | 0xC000_001D // illegal instruction
            | 0xC000_0096 // privileged instruction
            | 0xC000_0094 // integer division by zero
            | 0xC000_0095 // integer overflow
            | 0xC000_008C // array bounds exceeded
            | 0x8000_0002 // datatype misalignment
            | 0xC000_008D
            | 0xC000_008E
            | 0xC000_008F
            | 0xC000_0090 // floating point
            | 0xC000_0091
            | 0xC000_0092
            | 0xC000_0093
    )
}

/// The allocator's own words in glibc's abort message (`malloc_printerr`'s texts).
pub fn allocator_message(message: &str) -> bool {
    if message.is_empty() {
        return false;
    }
    const WORDS: [&str; 17] = [
        "malloc", "free(", "free ", "realloc", "memalign", "corrupted", "chunk", "tcache", "unsorted", "top size", "invalid pointer",
        "invalid size", "double free", "arena", "corrupted size", "munmap_chunk", "malloc_consolidate",
    ];
    WORDS.iter().any(|word| message.contains(word))
}

/// The fault a crash handler sees.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeapFault<'a> {
    /// Windows' exception code
    WindowsCode(u32),
    /// a signal, with the C library's abort message ("" when it said nothing)
    Signal { signal: i32, abort_message: &'a str },
}

/// The heap is known to be broken: Windows' heap exception, or (glibc) SIGABRT with the allocator's own message.
/// The unwind-based answer for a bare abort is [`library_abort`].
pub fn heap_corruption_crash(fault: HeapFault<'_>) -> bool {
    match fault {
        HeapFault::WindowsCode(code) => code == HEAP_CORRUPTION_CODE,
        HeapFault::Signal { signal, abort_message } => signal == SIGABRT && allocator_message(abort_message),
    }
}

/// The C library aborted on its own (`CrashGuard.cpp` `libraryAbort`): on macOS any frame in `libsystem_malloc`; on
/// Linux glibc's `abort` called from a libc frame. `frames` are `(module path, symbol)` from the unwind, innermost
/// first. A C++ terminate, or LYNX's or a plugin's own `abort()`, does not count.
pub fn library_abort(frames: &[(&str, Option<&str>)], is_macos: bool) -> bool {
    fn base(path: &str) -> &str {
        path.rsplit('/').next().unwrap_or(path)
    }
    for (i, &(module, symbol)) in frames.iter().enumerate() {
        let name = base(module);
        if is_macos {
            if name.starts_with("libsystem_malloc") {
                return true;
            }
        } else if name.starts_with("libc.so") && symbol == Some("abort") {
            return i + 1 < frames.len() && base(frames[i + 1].0).starts_with("libc.so");
        }
    }
    false
}

/// The crash watchdog's time limit: `LYNX_CRASH_WATCHDOG_S` from 1 to 600, else 60 s (`std::atoi`'s leading number,
/// so "12abc" is 12 and "abc" is 0).
pub fn crash_watchdog_seconds_from(value: Option<&str>) -> i32 {
    const DEFAULT: i32 = 60;
    let Some(value) = value else { return DEFAULT };
    let text = value.trim_start();
    let (negative, digits) = match text.as_bytes().first() {
        Some(b'-') => (true, &text[1..]),
        Some(b'+') => (false, &text[1..]),
        _ => (false, text),
    };
    let n: String = digits.chars().take_while(|c| c.is_ascii_digit()).collect();
    if n.is_empty() {
        return DEFAULT;
    }
    let parsed: i64 = n.parse().unwrap_or(i64::MAX);
    let parsed = if negative { -parsed } else { parsed };
    let s = parsed.clamp(i32::MIN as i64, i32::MAX as i64) as i32;
    if (1..=600).contains(&s) {
        s
    } else {
        DEFAULT
    }
}

/// A step's line: the time stamp and the step, newlines and carriage returns turned into spaces.
pub fn step_line(stamp: &str, step: &str) -> String {
    let text: String = step.chars().map(|c| if c == '\n' || c == '\r' { ' ' } else { c }).collect();
    format!("{stamp}{text}")
}

/// A value on one line.
pub fn one_line(text: &str) -> String {
    text.chars().map(|c| if c == '\n' || c == '\r' { ' ' } else { c }).collect()
}

/// The session breadcrumb file (round 111): a header, then `info.<key>=value`, `plugin=` and `step=` lines. Kept in
/// memory and rewritten synchronously, so it survives the process dying right after.
#[derive(Clone, Debug, Default)]
pub struct Session {
    file: Option<PathBuf>,
    header: String,
    steps: VecDeque<String>,
    info: Vec<(String, String)>,
    plugins: Vec<String>,
}

/// The last steps kept (the crash report sends them).
pub const MAX_STEPS: usize = 60;
/// The most plugin lines kept.
pub const MAX_PLUGINS: usize = 300;

impl Session {
    pub fn begin(file: impl Into<PathBuf>, header: &str) -> Self {
        let session = Session { file: Some(file.into()), header: header.to_owned(), ..Session::default() };
        session.write();
        session
    }

    pub fn is_active(&self) -> bool {
        self.file.is_some()
    }

    pub fn file(&self) -> Option<&Path> {
        self.file.as_deref()
    }

    /// The file's whole text (what `writeSession` writes).
    pub fn text(&self) -> String {
        let mut text = self.header.clone();
        for (key, value) in &self.info {
            text.push_str(&format!("info.{key}={value}\n"));
        }
        for plugin in &self.plugins {
            text.push_str(&format!("plugin={plugin}\n"));
        }
        for step in &self.steps {
            text.push_str(&format!("step={step}\n"));
        }
        text
    }

    fn write(&self) {
        if let Some(file) = &self.file {
            if let Some(parent) = file.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::write(file, self.text());
        }
    }

    /// A step with an explicit time stamp (the tests' entry).
    pub fn note_at(&mut self, stamp: &str, step: &str) {
        if self.file.is_none() {
            return;
        }
        self.steps.push_back(step_line(stamp, step));
        while self.steps.len() > MAX_STEPS {
            self.steps.pop_front();
        }
        self.write();
    }

    /// A step stamped with the local time (`HH:MM:SS `).
    pub fn note(&mut self, step: &str) {
        let stamp = format!("{} ", local_time_hms());
        self.note_at(&stamp, step);
    }

    pub fn set_info(&mut self, key: &str, value: &str) {
        if self.file.is_none() {
            return;
        }
        let line = one_line(value);
        for (k, v) in &mut self.info {
            if k == key {
                if *v != line {
                    *v = line;
                    self.write();
                }
                return;
            }
        }
        self.info.push((one_line(key), line));
        self.write();
    }

    pub fn note_plugin(&mut self, description: &str) {
        let line = one_line(description);
        if self.file.is_none() || self.plugins.len() >= MAX_PLUGINS || self.plugins.contains(&line) {
            return;
        }
        self.plugins.push(line);
        self.write();
    }

    /// Removes the file: a clean exit leaves nothing for the next start to report.
    pub fn end(&mut self) {
        if let Some(file) = self.file.take() {
            let _ = std::fs::remove_file(file);
        }
    }
}

/// `HH:MM:SS` from hour / minute / second (the C++ `strftime ("%H:%M:%S")` text). Portable, so the format is tested
/// on every OS.
pub fn hms_text(h: i64, m: i64, s: i64) -> String {
    format!("{h:02}:{m:02}:{s:02}")
}

/// The local time as `HH:MM:SS` (the C++ `strftime ("%H:%M:%S")`).
pub fn local_time_hms() -> String {
    let seconds = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) as i64;
    #[cfg(windows)]
    let (h, m, s) = local_seconds_windows(seconds);
    #[cfg(not(windows))]
    let (h, m, s) = local_seconds_unix(seconds);
    hms_text(h, m, s)
}

#[cfg(unix)]
fn local_seconds_unix(seconds: i64) -> (i64, i64, i64) {
    // SAFETY: localtime_r fills the tm passed in; the time_t is a plain value.
    unsafe {
        let time = seconds as libc::time_t;
        let mut parts: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&time, &mut parts).is_null() {
            return ((seconds / 3600) % 24, (seconds / 60) % 60, seconds % 60);
        }
        (parts.tm_hour as i64, parts.tm_min as i64, parts.tm_sec as i64)
    }
}

#[cfg(windows)]
fn local_seconds_windows(_seconds: i64) -> (i64, i64, i64) {    #[repr(C)]
    struct SystemTime {
        year: u16,
        month: u16,
        day_of_week: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        milliseconds: u16,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetLocalTime(time: *mut SystemTime);
    }
    let mut time = SystemTime { year: 0, month: 0, day_of_week: 0, day: 0, hour: 0, minute: 0, second: 0, milliseconds: 0 };
    // SAFETY: GetLocalTime fills the struct passed to it.
    unsafe { GetLocalTime(&mut time) };
    (time.hour as i64, time.minute as i64, time.second as i64)
}

/// SIGPIPE answered by a handler that does nothing instead of SIG_IGN, so a child process does not inherit an
/// ignored SIGPIPE across exec (issue #359). Unix only; nothing happens on Windows.
pub fn quiet_broken_pipes() {
    #[cfg(unix)]
    {
        extern "C" fn ignore(_: libc::c_int) {}
        // SAFETY: installing a plain C function as the signal handler; it does nothing.
        unsafe {
            libc::signal(libc::SIGPIPE, ignore as *const () as libc::sighandler_t);
        }
    }
}

/// `storeFolder`'s fixed buffer: the folder is kept only when it and its NUL fit in `capacity` bytes, else the
/// buffer holds the empty string. Byte length, not characters. (The Windows branch stores UTF-16 the same way.)
pub fn store_folder(folder: &str, capacity: usize) -> Option<&str> {
    if folder.len() < capacity {
        Some(folder)
    } else {
        None
    }
}

/// `putNumber`: unsigned decimal into `out` without allocation; returns the digit count (the C++ returns the end
/// pointer). 24 bytes are enough for every `u64` (20 digits), as in the C++ buffer.
pub fn put_number(out: &mut [u8; 24], mut v: u64) -> usize {
    let mut digits = [0u8; 24];
    let mut n = 0;
    loop {
        digits[n] = b'0' + (v % 10) as u8;
        n += 1;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    for i in 0..n {
        out[i] = digits[n - 1 - i];
    }
    n
}

/// Arms the crash watchdog: SIGALRM back at its default action, unblocked, after `seconds` (the C++
/// `armCrashWatchdog`, Linux / macOS).
#[cfg(unix)]
pub fn arm_crash_watchdog(seconds: i32) {
    // SAFETY: SIGALRM's default action ends the process; alarm is the documented timer. Called only from a crash
    // handler, as the C++ does.
    unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = libc::SIG_DFL;
        libc::sigemptyset(&mut action.sa_mask);
        libc::sigaction(libc::SIGALRM, &action, std::ptr::null_mut());
        let mut alarm_only: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut alarm_only);
        libc::sigaddset(&mut alarm_only, libc::SIGALRM);
        libc::pthread_sigmask(libc::SIG_UNBLOCK, &alarm_only, std::ptr::null_mut());
        libc::alarm(seconds.max(0) as libc::c_uint);
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The plugin-call guard: whose fault is it?
/// A module loaded in the process (LYNX's executable, a plugin, a system library).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ModuleId(pub usize);

/// One frame of a walk, with the module it belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    pub address: usize,
    pub module: ModuleId,
}

/// What the frame walk and the module list know (the C++ `dladdr` walk on Linux / macOS, the module list on
/// Windows).
pub trait ModuleTable {
    fn module_of(&self, address: usize) -> Option<ModuleId>;
    /// The C / C++ runtime and the system's own libraries (libc, libstdc++, libgcc_s, ld.so, libsystem_*, libobjc...).
    fn is_system(&self, module: ModuleId) -> bool;
    /// LYNX's own executable (and JUCE's code in it).
    fn is_lynx_executable(&self, module: ModuleId) -> bool;
    fn name(&self, module: ModuleId) -> Option<&str>;
}

/// The faulting frame's index in a walk: the exact instruction pointer, or one byte back, because a return address
/// points after its call (`CrashGuard.cpp`'s `walk.frames[i] == pc || walk.frames[i] == pc - 1`).
fn faulting_frame_index(faulting_instruction: usize, frames: &[usize]) -> Option<usize> {
    frames.iter().position(|&frame| frame == faulting_instruction || frame == faulting_instruction.wrapping_sub(1))
}

/// Whether a fault inside a guarded call may be caught: the thread is inside an armed call, the kernel raised it for
/// an instruction (not `kill` / `raise`), and the first frame from the faulting instruction outwards that is not the
/// C/C++ runtime or a system library belongs to a module that is not LYNX's executable. A fault in LYNX's or JUCE's
/// code is never caught, nor one whose frames cannot tell.
pub fn should_catch_fault(armed: bool, kernel_raised: bool, faulting_instruction: usize, frames: &[usize], modules: &dyn ModuleTable) -> bool {
    if !armed || !kernel_raised {
        return false;
    }
    let (leading, rest): (Option<usize>, &[usize]) = match faulting_frame_index(faulting_instruction, frames) {
        Some(index) => (None, &frames[index..]),
        None => (Some(faulting_instruction), frames),
    };
    for address in leading.into_iter().chain(rest.iter().copied()) {
        let Some(module) = modules.module_of(address) else { return false };
        if modules.is_system(module) {
            continue;
        }
        return !modules.is_lynx_executable(module);
    }
    false
}

// ---------------------------------------------------------------------------------------------------------------
// Faults on a plugin's own threads (round 190gg)
/// A parked plugin thread's fault.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginThreadFault {
    /// the watched path
    pub module: String,
    pub code: u32,
    /// "file+0xoffset" of the plugin's faulting frame
    pub where_: String,
}

/// `pluginThreadFaults`' `where`: the blamed module's file name and the faulting frame's offset in it
/// (`"file+0xoffset"`). The Unix list cuts at `/`; the Windows one at either separator.
pub fn plugin_thread_fault_where(module: &str, offset: u64, windows: bool) -> String {
    let name = if windows {
        module.rsplit(['/', '\\']).next().unwrap_or(module)
    } else {
        module.rsplit('/').next().unwrap_or(module)
    };
    format!("{name}+0x{offset:x}")
}

impl PluginThreadFault {
    /// A noted fault: `where` from the watched module path and the frame offset (`parkPluginThread`).
    pub fn new(module: String, code: u32, offset: u64, windows: bool) -> Self {
        let where_ = plugin_thread_fault_where(&module, offset, windows);
        Self { module, code, where_ }
    }
}

/// The watched plugin modules and the faults noted so far (the C++ statics).
#[derive(Clone, Debug, Default)]
pub struct PluginThreadWatch {
    watched: Vec<String>,
    faults: VecDeque<PluginThreadFault>,
    count: usize,
}

/// The most faults kept.
pub const MAX_PLUGIN_THREAD_FAULTS: usize = 16;
/// The most watched modules.
pub const MAX_WATCHED_MODULES: usize = 128;

/// The most bytes of a watched path (the C++ `WatchedModule::path` / `WinWatched::utf8`).
pub const WATCHED_PATH_MAX: usize = 1024;

/// The path `watchPluginModule` stores, or None when the module is not watched: Unix needs an absolute path
/// starting with `/`, Windows a drive letter or a UNC path (`\\`); trailing separators are trimmed (never past
/// the root), and the path must be shorter than [`WATCHED_PATH_MAX`].
pub fn watchable_path(file: &str, windows: bool) -> Option<String> {
    let mut path = file.to_owned();
    if windows {
        let bytes = path.as_bytes();
        if path.len() < 3 || path.len() >= WATCHED_PATH_MAX || !(bytes[1] == b':' || (bytes[0] == b'\\' && bytes[1] == b'\\')) {
            return None;
        }
        while path.len() > 3 && (path.ends_with('/') || path.ends_with('\\')) {
            path.pop();
        }
    } else {
        if !path.starts_with('/') || path.len() >= WATCHED_PATH_MAX {
            return None;
        }
        while path.len() > 1 && path.ends_with('/') {
            path.pop();
        }
    }
    Some(path)
}

impl PluginThreadWatch {
    /// Watches an absolute module path for this OS; false when it already is, is not a watchable path, or the
    /// list is full.
    pub fn watch(&mut self, file: &str) -> bool {
        self.watch_at(file, cfg!(windows))
    }

    /// [`watch`](Self::watch) with the path rules of `windows` or Unix chosen explicitly.
    pub fn watch_at(&mut self, file: &str, windows: bool) -> bool {
        let Some(path) = watchable_path(file, windows) else { return false };
        if self.watched.len() >= MAX_WATCHED_MODULES || self.watched.iter().any(|w| w == &path) {
            return false;
        }
        self.watched.push(path);
        true
    }

    /// The index of the watched module that holds `path` (`CrashGuard.cpp` `watchedModuleOf`): the same file, or a
    /// file inside the watched module's bundle folder.
    pub fn watched_module_of(&self, path: &str) -> Option<usize> {
        self.watched.iter().position(|w| {
            path.starts_with(w.as_str())
                && {
                    let rest = &path[w.len()..];
                    rest.is_empty() || rest.starts_with('/') || w.ends_with('/')
                }
        })
    }

    pub fn is_watched(&self, file: &str) -> bool {
        self.watched_module_of(file).is_some()
    }

    /// The park decision for a fault: walking from the faulting instruction to the thread's first frame, no frame
    /// may be LYNX's executable, and the first frame that is not the system's runtime must belong to a watched
    /// module. Returns that module's path. `frames` must reach the thread's first frame; anything else is not parked.
    pub fn should_park(&self, faulting_instruction: usize, frames: &[usize], modules: &dyn ModuleTable) -> Option<String> {
        let mut first = None;
        let (leading, rest): (Option<usize>, &[usize]) = match faulting_frame_index(faulting_instruction, frames) {
            Some(index) => (None, &frames[index..]),
            None => (Some(faulting_instruction), frames),
        };
        for address in leading.into_iter().chain(rest.iter().copied()) {
            let Some(module) = modules.module_of(address) else { return None };
            if modules.is_lynx_executable(module) {
                return None;
            }
            if modules.is_system(module) {
                continue;
            }
            first = Some(module);
            break;
        }
        // the walk must end at the thread's start (the runtime's), or it cannot tell what started the thread
        let last = rest.last().copied().or(leading)?;
        if !modules.module_of(last).is_some_and(|module| modules.is_system(module)) {
            return None;
        }
        let name = modules.name(first?)?;
        self.is_watched(name).then(|| name.to_owned())
    }

    /// Notes a parked fault. The count only grows; the last 16 are kept.
    pub fn note(&mut self, fault: PluginThreadFault) {
        self.count += 1;
        self.faults.push_back(fault);
        while self.faults.len() > MAX_PLUGIN_THREAD_FAULTS {
            self.faults.pop_front();
        }
    }

    pub fn count(&self) -> usize {
        self.count
    }

    pub fn faults(&self) -> Vec<PluginThreadFault> {
        self.faults.iter().cloned().collect()
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The UI hang watch (round 157a)
/// What one watch tick decided.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HangTick {
    Nothing,
    /// the UI answered again after a stall of `seconds`
    Responded { seconds: i64 },
    /// write a sample to `file`
    Sample { file: String, stalled_ms: i64, sample: i32, first: bool },
}

/// The watch loop's decision state: one sample at the start of a stall, another once it lasts 4x the limit, at most
/// two; "responded again" when a heartbeat comes back.
#[derive(Clone, Debug)]
pub struct HangState {
    stall_ms: i64,
    reported_start: Option<i64>,
    samples: i32,
    file: Option<String>,
}

impl HangState {
    pub fn new(stall_ms: i64) -> Self {
        Self { stall_ms, reported_start: None, samples: 0, file: None }
    }

    /// One tick: `now_ms` is the clock, `last_beat_ms` the last heartbeat, `stamp` names the file.
    pub fn tick(&mut self, now_ms: i64, last_beat_ms: i64, stamp: &str, folder: &Path) -> HangTick {
        let stalled = now_ms - last_beat_ms;
        if stalled < self.stall_ms {
            if let Some(start) = self.reported_start.take() {
                self.samples = 0;
                return HangTick::Responded { seconds: (now_ms - start) / 1000 };
            }
            return HangTick::Nothing;
        }
        let first = self.reported_start.is_none();
        if !first && (self.samples >= 2 || stalled < 4 * self.stall_ms) {
            return HangTick::Nothing;
        }
        if first {
            self.reported_start = Some(last_beat_ms);
            self.file = Some(folder.join(format!("hang {stamp}.txt")).to_string_lossy().into_owned());
        }
        self.samples += 1;
        HangTick::Sample { file: self.file.clone().unwrap_or_default(), stalled_ms: stalled, sample: self.samples, first }
    }

    pub fn file(&self) -> Option<&str> {
        self.file.as_deref()
    }
}

/// A hang file's text: the header, the stack (or the C++ fallback when there is none), a blank line.
pub fn hang_file_text(stalled_ms: i64, sample: i32, stack: &str) -> String {
    let header = format!("LYNX UI thread not responding for {stalled_ms} ms (sample {sample})\n");
    let body = if stack.is_empty() { "(no stack on this system)\n" } else { stack };
    format!("{header}{body}\n")
}

/// The session step for the signal that ended LYNX (`CrashGuard.cpp` `endSignalStep`). SIGTERM and SIGHUP are 15
/// and 1 on every Unix LYNX runs on.
pub fn end_signal_step(signal: i32) -> String {
    const SIGTERM: i32 = 15;
    const SIGHUP: i32 = 1;
    match signal {
        SIGTERM => "ended by SIGTERM (the system or another program asked LYNX to close)".to_owned(),
        SIGHUP => "ended by SIGHUP (the terminal or session that started LYNX closed)".to_owned(),
        other => format!("ended by signal {other}"),
    }
}

/// UTC date-time `YYYY-MM-DD HH-MM-SS` of seconds since 1970 (the hang file's name; the C++ uses local time).
pub fn timestamp_text(seconds: i64) -> String {
    let days = seconds.div_euclid(86_400);
    let rem = seconds.rem_euclid(86_400);
    // civil-from-days (Howard Hinnant's algorithm)
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02} {:02}-{:02}-{:02}", rem / 3600, (rem / 60) % 60, rem % 60)
}

/// Where a hang sample's stack comes from (the C++ samples the message thread with a signal / by suspending it).
pub trait StackSampler: Send + Sync {
    fn sample(&self) -> String;
}

/// A sampler for systems without one: the hang file says so, as the C++ does.
pub struct NoStackSampler;

impl StackSampler for NoStackSampler {
    fn sample(&self) -> String {
        String::new()
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The crash watchdog (rollup 0.1.30 step 12)
/// The watchdog's folder and time limit.
#[derive(Clone, Debug)]
pub struct Watchdog {
    folder: Option<PathBuf>,
    seconds: i32,
}

impl Watchdog {
    pub fn new(folder: Option<PathBuf>, seconds: i32) -> Self {
        Self { folder, seconds: if (1..=600).contains(&seconds) { seconds } else { 60 } }
    }

    /// LYNX_CRASH_WATCHDOG_S (1..600), else 60.
    pub fn from_env() -> Self {
        Self::new(None, crash_watchdog_seconds_from(std::env::var("LYNX_CRASH_WATCHDOG_S").ok().as_deref()))
    }

    pub fn set_folder(&mut self, folder: impl Into<PathBuf>) {
        self.folder = Some(folder.into());
    }

    pub fn seconds(&self) -> i32 {
        self.seconds
    }

    /// Arms the timer (the C++ `armCrashWatchdog`'s non-Windows branch).
    #[cfg(unix)]
    pub fn arm(&self) {
        arm_crash_watchdog(self.seconds);
    }

    /// The heap-corruption crash file's name: the fixed one on Windows, `crash heap-corruption <time>.txt` elsewhere.
    pub fn heap_crash_file_name(&self, windows: bool, epoch_seconds: i64) -> String {
        if windows {
            "crash heap-corruption.txt".to_owned()
        } else {
            format!("crash heap-corruption {epoch_seconds}.txt")
        }
    }

    /// Writes the heap-corruption file (no allocation of the project's data: the heap is broken) and returns its path.
    /// `abort_message` and `frames_text` are the Unix file's `C library: …` line and frame lines (the C++ writes
    /// `backtrace_symbols_fd` output there); the Windows file is the one exception line.
    pub fn write_heap_crash_file(&self, windows: bool, epoch_seconds: i64, code: u32, abort_message: &str, frames_text: &str) -> Option<PathBuf> {
        let folder = self.folder.as_ref()?;
        std::fs::create_dir_all(folder).ok()?;
        let path = folder.join(self.heap_crash_file_name(windows, epoch_seconds));
        std::fs::write(&path, heap_crash_file_text(windows, code, abort_message, frames_text)).ok()?;
        Some(path)
    }
}

/// The heap-corruption crash file's text (`CrashGuard.cpp` `writeHeapCrashFile`). Windows: the one exception
/// line. Elsewhere: the abort line, the C library's own message when it said something (its line ends with a
/// newline either way), then `--- frames` and the frames the caller sampled.
pub fn heap_crash_file_text(windows: bool, code: u32, abort_message: &str, frames_text: &str) -> String {
    if windows {
        return format!("LYNX crashed: heap corruption (exception 0x{code:08x}). The emergency save was skipped: the heap is broken.\r\n");
    }
    let mut text = format!("LYNX crashed: the C library's heap-corruption abort (signal {code}, abort). The emergency save was skipped: the heap is broken.\n");
    if !abort_message.is_empty() {
        text.push_str("C library: ");
        text.push_str(abort_message);
        if !abort_message.ends_with('\n') {
            text.push('\n');
        }
    }
    text.push_str("--- frames\n");
    text.push_str(frames_text);
    text
}

// ---------------------------------------------------------------------------------------------------------------
// The fault probe (a real signal handler that only records; the C++ jumps back into the guarded call)
#[cfg(unix)]
mod probe {
    use std::sync::atomic::{AtomicI32, AtomicUsize, Ordering};

    static LAST_SIGNAL: AtomicI32 = AtomicI32::new(0);
    static LAST_ADDRESS: AtomicUsize = AtomicUsize::new(0);

    extern "C" fn on_fault(sig: libc::c_int, info: *mut libc::siginfo_t, _context: *mut libc::c_void) {
        // async-signal-safe: two plain atomic stores, no allocation
        LAST_SIGNAL.store(sig, Ordering::Release);
        // SAFETY: for a kernel-raised fault the siginfo carries the faulting address.
        let address = if info.is_null() { 0 } else { unsafe { (*info).si_addr() as usize } };
        LAST_ADDRESS.store(address, Ordering::Release);
    }

    /// Installs the recording handler for `signals` (SA_SIGINFO, SA_RESTART). Returns false if any could not be set.
    pub fn install(signals: &[i32]) -> bool {
        let mut ok = true;
        for &sig in signals {
            // SAFETY: a plain extern "C" handler with the sigaction signature; the action struct is fully set.
            unsafe {
                let mut action: libc::sigaction = std::mem::zeroed();
                action.sa_sigaction = on_fault as *const () as usize;
                action.sa_flags = libc::SA_SIGINFO | libc::SA_RESTART;
                libc::sigemptyset(&mut action.sa_mask);
                ok &= libc::sigaction(sig, &action, std::ptr::null_mut()) == 0;
            }
        }
        ok
    }

    /// The last recorded fault (signal, address), if any.
    pub fn last() -> Option<(i32, usize)> {
        let sig = LAST_SIGNAL.load(Ordering::Acquire);
        (sig != 0).then(|| (sig, LAST_ADDRESS.load(Ordering::Acquire)))
    }

    pub fn clear() {
        LAST_SIGNAL.store(0, Ordering::Release);
    }
}

#[cfg(unix)]
pub use probe::{clear as clear_fault_probe, install as install_fault_probe, last as last_fault_probe};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exception_codes_have_names() {
        assert_eq!(describe(0xC000_0005), "access violation");
        assert_eq!(describe(0xC000_001D), "illegal instruction");
        assert_eq!(describe(0xC000_0094), "integer division by zero");
        assert_eq!(describe(0xC000_00FD), "stack overflow");
        for code in [0xC000_008E, 0xC000_0090, 0xC000_0091, 0xC000_0093] {
            assert_eq!(describe(code), "floating-point exception");
        }
        assert_eq!(describe(0xC000_0409), "buffer overrun");
        assert_eq!(describe(HEAP_CORRUPTION_CODE), "heap corruption");
        assert_eq!(describe(CPP_EXCEPTION_CODE), "C++ exception");
        assert_eq!(describe(GCC_EXCEPTION_CODE), "C++ exception");
        assert_eq!(describe(0x1234_5678), "exception");
        #[cfg(not(windows))]
        {
            assert_eq!(describe(SIGNAL_CODE_BASE | libc::SIGSEGV as u32), "segmentation fault");
            assert_eq!(describe(SIGNAL_CODE_BASE | libc::SIGBUS as u32), "bus error");
            assert_eq!(describe(SIGNAL_CODE_BASE | libc::SIGILL as u32), "illegal instruction");
            assert_eq!(describe(SIGNAL_CODE_BASE | libc::SIGFPE as u32), "floating-point exception");
            assert_eq!(describe(SIGNAL_CODE_BASE | libc::SIGTERM as u32), "signal");
            // describe() names no abort; the report text does (CrashGuard.cpp has two different namers)
            assert_eq!(describe(SIGNAL_CODE_BASE | libc::SIGABRT as u32), "signal");
            assert_eq!(describe(SIGNAL_CODE_BASE), "signal");
            // only the top half is the signal base
            assert_eq!(describe(0x4C59_1234), "signal");
        }
    }

    #[test]
    fn editor_faults_are_caught_only_when_they_may_be() {
        assert!(window_fault_catchable(0xC000_0005)); // access violation in a plugin editor
        assert!(window_fault_catchable(CPP_EXCEPTION_CODE));
        assert!(window_fault_catchable(GCC_EXCEPTION_CODE));
        assert!(!window_fault_catchable(HEAP_CORRUPTION_CODE));
        assert!(!window_fault_catchable(0xC000_00FD)); // stack overflow
        assert!(!window_fault_catchable(0xC000_0409)); // fail-fast
        assert!(!window_fault_catchable(0x8000_0003)); // breakpoint
        assert!(!window_fault_catchable(0x406D_1388)); // thread name
        assert!(!window_fault_catchable(0x4001_0005)); // Ctrl+C
        assert!(!window_fault_catchable(0x8123_4567)); // not an error code
    }

    #[test]
    fn the_vectored_filter_leaves_debugger_events_alone() {
        assert_eq!(exception_filter(0x8000_0003), ExceptionFilter::ContinueSearch); // breakpoint
        assert_eq!(exception_filter(0x8000_0004), ExceptionFilter::ContinueSearch); // single step
        assert_eq!(exception_filter(0xC000_0005), ExceptionFilter::ExecuteHandler); // access violation
        assert_eq!(exception_filter(CPP_EXCEPTION_CODE), ExceptionFilter::ExecuteHandler);
        assert_eq!(exception_filter(0), ExceptionFilter::ExecuteHandler);
    }

    #[test]
    fn heap_corruption_is_recognised_by_the_allocator() {
        assert!(allocator_message("free(): invalid pointer"));
        assert!(allocator_message("malloc(): corrupted top size"));
        assert!(allocator_message("double free or corruption (!prev)"));
        assert!(allocator_message("corrupted size vs. prev_size"));
        assert!(!allocator_message(""));
        assert!(!allocator_message("FATAL: exception not rethrown"));
        assert!(heap_corruption_crash(HeapFault::WindowsCode(HEAP_CORRUPTION_CODE)));
        assert!(!heap_corruption_crash(HeapFault::WindowsCode(0xC000_0005)));
        assert!(heap_corruption_crash(HeapFault::Signal { signal: SIGABRT, abort_message: "free(): invalid pointer" }));
        assert!(!heap_corruption_crash(HeapFault::Signal { signal: SIGABRT, abort_message: "FATAL: exception not rethrown" }));
        assert!(!heap_corruption_crash(HeapFault::Signal { signal: libc::SIGSEGV, abort_message: "free(): invalid pointer" }));
    }

    #[test]
    fn an_unwound_abort_counts_only_from_the_c_library() {
        // glibc: abort in libc, called from libc (the allocator's entry points are static functions)
        assert!(library_abort(&[("/lib/x86_64-linux-gnu/libc.so.6", Some("abort")), ("/lib/libc.so.6", Some("free"))], false));
        // abort's caller is not libc: a C++ terminate or an application abort
        assert!(!library_abort(&[("/lib/libc.so.6", Some("abort")), ("/opt/LYNX", Some("std::terminate"))], false));
        // no frame after it: cannot tell
        assert!(!library_abort(&[("/lib/libc.so.6", Some("abort"))], false));
        // macOS: any libsystem_malloc frame
        assert!(library_abort(&[("/usr/lib/system/libsystem_malloc.dylib", Some("malloc"))], true));
        assert!(!library_abort(&[("/usr/lib/system/libsystem_malloc.dylib", Some("malloc"))], false));
        assert!(!library_abort(&[("/usr/lib/system/libsystem_kernel.dylib", None)], true));
        // no frames at all
        assert!(!library_abort(&[], false));
        assert!(!library_abort(&[], true));
    }

    #[test]
    fn the_end_signal_is_named() {
        assert_eq!(end_signal_step(15), "ended by SIGTERM (the system or another program asked LYNX to close)");
        assert_eq!(end_signal_step(1), "ended by SIGHUP (the terminal or session that started LYNX closed)");
        assert_eq!(end_signal_step(9), "ended by signal 9");
    }

    #[test]
    fn the_folder_is_kept_only_when_it_and_its_nul_fit() {
        // the C++ copies size + 1 bytes when size < capacity
        assert_eq!(store_folder("", 1), Some(""));
        assert_eq!(store_folder("abc", 4), Some("abc"));
        assert_eq!(store_folder("abc", 3), None);
        // no room for even the NUL
        assert_eq!(store_folder("", 0), None);
        assert_eq!(store_folder("/home/u/.cache/lynx/crashes", 2048), Some("/home/u/.cache/lynx/crashes"));
        // bytes, not characters: "é" is 2 bytes
        assert_eq!(store_folder("é", 3), Some("é"));
        assert_eq!(store_folder("é", 2), None);
        let longest = "x".repeat(2047);
        assert_eq!(store_folder(&longest, 2048), Some(longest.as_str()));
        let too_long = "x".repeat(2048);
        assert_eq!(store_folder(&too_long, 2048), None);
    }

    #[test]
    fn numbers_are_written_as_plain_decimal() {
        fn text(v: u64) -> String {
            let mut out = [b'#'; 24];
            let n = put_number(&mut out, v);
            // only the digits are written, the rest of the buffer is untouched
            assert!(out[n..].iter().all(|&b| b == b'#'), "{v}");
            String::from_utf8(out[..n].to_vec()).unwrap()
        }
        assert_eq!(text(0), "0");
        assert_eq!(text(1), "1");
        assert_eq!(text(9), "9");
        assert_eq!(text(10), "10");
        assert_eq!(text(123), "123");
        assert_eq!(text(1_000_000_000), "1000000000");
        assert_eq!(text(u64::MAX), "18446744073709551615"); // 20 digits
    }

    #[test]
    fn the_watchdog_takes_one_to_six_hundred_seconds() {
        assert_eq!(crash_watchdog_seconds_from(None), 60);
        assert_eq!(crash_watchdog_seconds_from(Some("1")), 1);
        assert_eq!(crash_watchdog_seconds_from(Some("600")), 600);
        assert_eq!(crash_watchdog_seconds_from(Some("0")), 60);
        assert_eq!(crash_watchdog_seconds_from(Some("601")), 60);
        assert_eq!(crash_watchdog_seconds_from(Some("abc")), 60);
        // std::atoi's leading number
        assert_eq!(crash_watchdog_seconds_from(Some("12abc")), 12);
        assert_eq!(crash_watchdog_seconds_from(Some(" 30 ")), 30);
        assert_eq!(crash_watchdog_seconds_from(Some("-5")), 60);
    }

    #[test]
    fn the_session_file_is_rewritten_and_ends_cleanly() {
        let dir = std::env::temp_dir().join(format!("lynx-session-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("sessions/session-1.txt");
        let mut s = Session::begin(&file, "LYNX 0.1.34 startup\n");
        assert!(s.is_active());
        s.note_at("10:00:00 ", "loading plugin\nwith newline");
        s.note_at("10:00:01 ", "opening editor");
        s.set_info("device", "ASIO\nFireface");
        s.set_info("device", "ASIO Fireface"); // updated in place
        s.set_info("song", "x.flp");
        s.note_plugin("Serum|Xfer|VST3|1.0");
        s.note_plugin("Serum|Xfer|VST3|1.0"); // once
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.starts_with("LYNX 0.1.34 startup\n"));
        assert!(text.contains("info.device=ASIO Fireface\n"));
        assert_eq!(text.matches("info.device=").count(), 1);
        assert!(text.contains("info.song=x.flp\n"));
        assert_eq!(text.matches("plugin=Serum|Xfer|VST3|1.0\n").count(), 1);
        assert!(text.contains("step=10:00:00 loading plugin with newline\n"));
        assert!(text.contains("step=10:00:01 opening editor\n"));
        assert_eq!(s.text(), text);
        s.end();
        assert!(!file.exists());
        assert!(!s.is_active());
        // a step after the end does nothing
        s.note_at("10:00:02 ", "late");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_the_last_steps_and_plugins_are_kept() {
        let dir = std::env::temp_dir().join(format!("lynx-session-caps-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut s = Session::begin(dir.join("s.txt"), "h\n");
        for i in 0..(MAX_STEPS + 5) {
            s.note_at("00:00:00 ", &format!("step {i}"));
        }
        for i in 0..(MAX_PLUGINS + 5) {
            s.note_plugin(&format!("p{i}"));
        }
        assert_eq!(s.steps.len(), MAX_STEPS);
        assert_eq!(s.steps.front().unwrap(), "00:00:00 step 5");
        assert_eq!(s.steps.back().unwrap(), &format!("00:00:00 step {}", MAX_STEPS + 4));
        assert_eq!(s.plugins.len(), MAX_PLUGINS);
        s.end();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_step_is_one_line() {
        assert_eq!(step_line("12:00:00 ", "a\nb\rc"), "12:00:00 a b c");
        assert_eq!(one_line("x\r\ny"), "x  y");
    }

    #[test]
    fn the_time_text_is_zero_padded() {
        assert_eq!(hms_text(0, 0, 0), "00:00:00");
        assert_eq!(hms_text(9, 5, 3), "09:05:03");
        assert_eq!(hms_text(23, 59, 59), "23:59:59");
        // the live local time has the same shape
        let now = local_time_hms();
        assert_eq!(now.len(), 8);
        assert_eq!(now.as_bytes()[2], b':' as u8);
        assert_eq!(now.as_bytes()[5], b':' as u8);
    }

    struct Modules {
        ranges: Vec<(usize, usize, usize)>, // start, end, module
        system: Vec<usize>,
        lynx: usize,
        names: Vec<&'static str>,
    }

    impl Modules {
        fn sample() -> Self {
            // 0x1000..0x2000 system, 0x2000..0x3000 plugin, 0x3000..0x4000 LYNX
            Self { ranges: vec![(0x1000, 0x2000, 0), (0x2000, 0x3000, 1), (0x3000, 0x4000, 2)], system: vec![0], lynx: 2, names: vec!["libc.so", "/plugins/foo.vst3", "LYNX"] }
        }
    }

    impl ModuleTable for Modules {
        fn module_of(&self, address: usize) -> Option<ModuleId> {
            self.ranges.iter().find(|(start, end, _)| (*start..*end).contains(&address)).map(|(_, _, m)| ModuleId(*m))
        }
        fn is_system(&self, module: ModuleId) -> bool {
            self.system.contains(&module.0)
        }
        fn is_lynx_executable(&self, module: ModuleId) -> bool {
            module.0 == self.lynx
        }
        fn name(&self, module: ModuleId) -> Option<&str> {
            self.names.get(module.0).copied()
        }
    }

    #[test]
    fn a_fault_is_caught_only_for_a_plugin_outside_lynx() {
        let m = Modules::sample();
        // armed, kernel raised, the faulting instruction is libc's but the next non-system frame is the plugin
        assert!(should_catch_fault(true, true, 0x1100, &[0x1200, 0x2100], &m));
        // the plugin faults first
        assert!(should_catch_fault(true, true, 0x2100, &[], &m));
        // LYNX's own frame decides against it
        assert!(!should_catch_fault(true, true, 0x1100, &[0x3100], &m));
        // not armed, or not kernel raised (kill / raise)
        assert!(!should_catch_fault(false, true, 0x2100, &[], &m));
        assert!(!should_catch_fault(true, false, 0x2100, &[], &m));
        // code outside every module: cannot tell
        assert!(!should_catch_fault(true, true, 0x9999, &[], &m));
        // only system frames: cannot tell
        assert!(!should_catch_fault(true, true, 0x1100, &[0x1200], &m));
        // a return address one byte after the call matches its frame, which is then walked from there
        assert!(should_catch_fault(true, true, 0x2000, &[0x1fff, 0x2100], &m));
        // ...even when the pc itself looks like the plugin's: LYNX's later frame still decides against
        assert!(!should_catch_fault(true, true, 0x2000, &[0x1fff, 0x3100], &m));
        // an exact pc match wins the same way
        assert!(should_catch_fault(true, true, 0x2100, &[0x2100], &m));
        assert!(!should_catch_fault(true, true, 0x3100, &[0x3100, 0x2100], &m));
    }

    #[test]
    fn a_watched_module_covers_its_bundle_and_no_shared_prefix() {
        let mut watch = PluginThreadWatch::default();
        assert!(watch.watch("/plugins/foo.vst3"));
        assert_eq!(watch.watched_module_of("/plugins/foo.vst3"), Some(0));
        assert_eq!(watch.watched_module_of("/plugins/foo.vst3/Contents/MacOS/foo"), Some(0));
        // the next character must be a separator (or the end): a name that only starts the same is not the module
        assert_eq!(watch.watched_module_of("/plugins/foo.vst3x"), None);
        assert_eq!(watch.watched_module_of("/plugins/foo.vst3.bak/x"), None);
        assert_eq!(watch.watched_module_of("/plugins/foo.vst"), None);
        assert_eq!(watch.watched_module_of("/plugins/other"), None);
        // a watched path that ended in a slash is stored without it, and covers everything below it
        assert!(watch.watch("/opt/bridge/"));
        assert_eq!(watch.watched_module_of("/opt/bridge/whatever"), Some(1));
        assert_eq!(watch.watched_module_of("/opt/bridge"), Some(1));
        // watchPluginModule rejects what is not an absolute path
        assert!(!watch.watch(""));
        assert!(!watch.watch("relative/path"));
    }

    #[test]
    fn watched_paths_are_absolute_trimmed_and_bounded() {
        // Unix: '/', trailing slashes trimmed to the root, under 1024 bytes
        assert_eq!(watchable_path("/a/b//", false).as_deref(), Some("/a/b"));
        assert_eq!(watchable_path("/", false).as_deref(), Some("/"));
        assert_eq!(watchable_path("//", false).as_deref(), Some("/"));
        assert_eq!(watchable_path("", false), None);
        assert_eq!(watchable_path("a/b", false), None);
        assert_eq!(watchable_path(&format!("/{}", "x".repeat(WATCHED_PATH_MAX - 2)), false).map(|p| p.len()), Some(WATCHED_PATH_MAX - 1));
        assert_eq!(watchable_path(&format!("/{}", "x".repeat(WATCHED_PATH_MAX - 1)), false), None);
        // Windows: a drive letter or UNC, trailing separators trimmed, the slashes kept as given
        assert_eq!(watchable_path("C:\\a\\\\", true).as_deref(), Some("C:\\a"));
        assert_eq!(watchable_path("C:\\", true).as_deref(), Some("C:\\"));
        assert_eq!(watchable_path("D:/x/", true).as_deref(), Some("D:/x"));
        assert_eq!(watchable_path("\\\\server\\share\\", true).as_deref(), Some("\\\\server\\share"));
        assert_eq!(watchable_path("C:", true), None);
        assert_eq!(watchable_path("\\single", true), None);
        assert_eq!(watchable_path(&format!("C:{}", "x".repeat(WATCHED_PATH_MAX - 3)), true).map(|p| p.len()), Some(WATCHED_PATH_MAX - 1));
        assert_eq!(watchable_path(&format!("C:{}", "x".repeat(WATCHED_PATH_MAX - 2)), true), None);
    }

    #[test]
    fn a_plugin_thread_is_parked_only_for_a_watched_module() {
        let m = Modules::sample();
        let mut watch = PluginThreadWatch::default();
        assert!(watch.watch("/plugins/foo.vst3"));
        assert!(!watch.watch("/plugins/foo.vst3")); // once
        assert!(watch.is_watched("/plugins/foo.vst3"));
        // a file inside the bundle folder is the watched module too, a name that only starts the same is not
        assert!(watch.is_watched("/plugins/foo.vst3/Contents/MacOS/foo"));
        assert!(!watch.is_watched("/plugins/foo.vst3x"));
        // system frames then the watched plugin, then the thread's start
        assert_eq!(watch.should_park(0x1100, &[0x1200, 0x2100, 0x1300], &m).as_deref(), Some("/plugins/foo.vst3"));
        // a LYNX frame on the way: not parked
        assert_eq!(watch.should_park(0x3100, &[0x2100], &m), None);
        // the plugin is not watched
        let empty = PluginThreadWatch::default();
        assert_eq!(empty.should_park(0x2100, &[], &m), None);
        // cannot walk / cannot tell
        assert_eq!(watch.should_park(0x9999, &[], &m), None);
        assert_eq!(watch.should_park(0x1100, &[0x1200], &m), None);
        // a return address one byte after the call matches its frame, which is then walked from there
        assert_eq!(watch.should_park(0x2101, &[0x2100, 0x1300], &m).as_deref(), Some("/plugins/foo.vst3"));
        // ...so a system frame before the plugin is skipped, and a LYNX frame after it decides against
        assert_eq!(watch.should_park(0x2000, &[0x1fff, 0x2100, 0x1300], &m).as_deref(), Some("/plugins/foo.vst3"));
        assert_eq!(watch.should_park(0x2000, &[0x1fff, 0x3100], &m), None);
    }

    #[test]
    fn a_plugin_thread_is_not_parked_when_the_walk_does_not_reach_the_thread_start() {
        let m = Modules::sample();
        let mut watch = PluginThreadWatch::default();
        assert!(watch.watch("/plugins/foo.vst3"));
        // the plugin frame is there, but the walk ends inside it: no thread start, cannot tell
        assert_eq!(watch.should_park(0x1100, &[0x1200, 0x2100], &m), None);
        // a last frame outside every module is no thread start either
        assert_eq!(watch.should_park(0x1100, &[0x1200, 0x2100, 0x9999], &m), None);
        // the same walk reaching the runtime's thread start parks
        assert_eq!(watch.should_park(0x1100, &[0x1200, 0x2100, 0x1300], &m).as_deref(), Some("/plugins/foo.vst3"));
    }

    #[test]
    fn plugin_thread_faults_count_grow_and_keep_the_last() {
        let mut watch = PluginThreadWatch::default();
        for i in 0..(MAX_PLUGIN_THREAD_FAULTS + 3) {
            watch.note(PluginThreadFault { module: "m".into(), code: 5, where_: format!("m+0x{i}") });
        }
        assert_eq!(watch.count(), MAX_PLUGIN_THREAD_FAULTS + 3);
        let faults = watch.faults();
        assert_eq!(faults.len(), MAX_PLUGIN_THREAD_FAULTS);
        assert_eq!(faults.first().unwrap().where_, "m+0x3");
        assert_eq!(faults.last().unwrap().where_, format!("m+0x{}", MAX_PLUGIN_THREAD_FAULTS + 2));
    }

    #[test]
    fn the_hang_watch_samples_twice_then_reports_recovery() {
        let folder = Path::new("/tmp/hangs");
        let mut h = HangState::new(2000);
        // not stalled yet
        assert_eq!(h.tick(100, 0, "t", folder), HangTick::Nothing);
        // first stall: one sample at the start
        let first = h.tick(2100, 0, "t", folder);
        assert!(matches!(first, HangTick::Sample { sample: 1, first: true, .. }));
        if let HangTick::Sample { file, stalled_ms, .. } = &first {
            assert_eq!(file, "/tmp/hangs/hang t.txt");
            assert_eq!(*stalled_ms, 2100);
        }
        assert_eq!(h.file(), Some("/tmp/hangs/hang t.txt"));
        // still under 4x: no second sample yet
        assert_eq!(h.tick(2500, 0, "t", folder), HangTick::Nothing);
        // 4x: the second sample, then no more
        assert!(matches!(h.tick(8100, 0, "t", folder), HangTick::Sample { sample: 2, first: false, .. }));
        assert_eq!(h.tick(9000, 0, "t", folder), HangTick::Nothing);
        // a heartbeat comes back: responded after (now - the first beat)
        assert_eq!(h.tick(9200, 9100, "t", folder), HangTick::Responded { seconds: 9 });
        // and the next stall starts over
        assert!(matches!(h.tick(12000, 9100, "u", folder), HangTick::Sample { sample: 1, first: true, .. }));
    }

    #[test]
    fn the_hang_file_text_has_the_header_and_a_stack_or_the_fallback() {
        let with_stack = hang_file_text(2100, 1, "LYNX+0x1\nlibc+0x2\n");
        assert!(with_stack.starts_with("LYNX UI thread not responding for 2100 ms (sample 1)\n"));
        assert!(with_stack.contains("LYNX+0x1"));
        let without = hang_file_text(50, 2, "");
        assert!(without.contains("(no stack on this system)"));
        assert!(without.ends_with('\n'));
    }

    #[test]
    fn the_file_stamp_is_the_utc_date_and_time() {
        assert_eq!(timestamp_text(0), "1970-01-01 00-00-00");
        assert_eq!(timestamp_text(1_700_000_000), "2023-11-14 22-13-20");
        // a leap day
        assert_eq!(timestamp_text(1_709_164_800), "2024-02-29 00-00-00");
    }

    #[test]
    fn the_watchdog_writes_its_heap_file() {
        let dir = std::env::temp_dir().join(format!("lynx-watchdog-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let w = Watchdog::new(Some(dir.clone()), 30);
        assert_eq!(w.seconds(), 30);
        assert_eq!(w.heap_crash_file_name(true, 0), "crash heap-corruption.txt");
        assert_eq!(w.heap_crash_file_name(false, 123), "crash heap-corruption 123.txt");
        let path = w.write_heap_crash_file(false, 123, 6, "free(): invalid pointer", "frame0\nframe1\n").unwrap();
        assert_eq!(path, dir.join("crash heap-corruption 123.txt"));
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(
            text,
            "LYNX crashed: the C library's heap-corruption abort (signal 6, abort). The emergency save was skipped: the heap is broken.\nC library: free(): invalid pointer\n--- frames\nframe0\nframe1\n"
        );
        // no message from the C library: no such line, but the frames heading stays
        let path = w.write_heap_crash_file(false, 124, 6, "", "").unwrap();
        let text = std::fs::read_to_string(path).unwrap();
        assert!(!text.contains("C library:"));
        assert!(text.contains("--- frames\n"));
        // a message already ending in a newline does not gain a blank line
        assert!(heap_crash_file_text(false, 6, "malloc(): corrupted top size\n", "").contains("top size\n--- frames"));
        let path = w.write_heap_crash_file(true, 0, 0xC000_0374, "ignored", "ignored").unwrap();
        assert_eq!(
            std::fs::read_to_string(path).unwrap(),
            "LYNX crashed: heap corruption (exception 0xc0000374). The emergency save was skipped: the heap is broken.\r\n"
        );
        // no folder: nothing written
        assert!(Watchdog::new(None, 60).write_heap_crash_file(false, 0, 0, "", "").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_plugin_thread_faults_where_names_the_file_and_offset() {
        assert_eq!(plugin_thread_fault_where("/opt/VST3/Synth.vst3/Synth", 0x1234, false), "Synth+0x1234");
        assert_eq!(plugin_thread_fault_where("Synth", 0, false), "Synth+0x0");
        assert_eq!(plugin_thread_fault_where(r"C:\Program Files\VST\Synth.dll", 0xabc, true), "Synth.dll+0xabc");
        assert_eq!(plugin_thread_fault_where("C:/VST/Synth.dll", 0x10, true), "Synth.dll+0x10");
        // the Unix list cuts only at '/', a backslash stays part of the name
        assert_eq!(plugin_thread_fault_where(r"C:\VST\Synth.dll", 0x10, false), r"C:\VST\Synth.dll+0x10");
        let fault = PluginThreadFault::new("/lib/plug.so".into(), 0x4c59_000b, 0x40, false);
        assert_eq!(fault.module, "/lib/plug.so");
        assert_eq!(fault.where_, "plug.so+0x40");
    }

    #[cfg(unix)]
    #[test]
    fn the_fault_probe_installs_and_reads_back() {
        // a signal nothing else uses in the test process, with a handler that only records
        assert!(install_fault_probe(&[libc::SIGUSR2]));
        clear_fault_probe();
        assert_eq!(last_fault_probe(), None);
        // raising it runs the handler in this thread
        // SAFETY: SIGUSR2 has the recording handler installed above.
        unsafe { libc::raise(libc::SIGUSR2) };
        let (signal, _address) = last_fault_probe().unwrap();
        assert_eq!(signal, libc::SIGUSR2);
        clear_fault_probe();
        assert_eq!(last_fault_probe(), None);
    }
}

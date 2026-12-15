//! The OS machinery of `src/platform/CrashGuard.cpp` behind traits: whose fault it is (the module walk and its
//! fallbacks), the fault guard itself (signal handlers + `sigsetjmp` on Unix), the crash watchdog thread, and the UI
//! hang watch thread sampling another thread's stack.
//!
//! The portable decisions are pure functions ([`is_runtime_library_name`], [`synchronous_fault`],
//! [`fault_is_plugins`], [`pass_decision`], [`frame_text`]) tested on every OS; the Unix implementations are
//! `cfg(unix)` `unsafe` with their contracts documented, and the Windows watchdog exit is `cfg(windows)`.

use std::path::PathBuf;

use crate::crash_handlers::{ModuleId, ModuleTable, SIGNAL_CODE_BASE};

// ---------------------------------------------------------------------------------------------------------------
// Whose fault is it? (CrashGuard.cpp: runtimeLibrary, synchronousFault, faultIsAPlugins)

/// The C / C++ runtime and the system's own libraries: a fault inside them belongs to whoever called them.
/// Basename prefix list ported from `runtimeLibrary`.
pub fn is_runtime_library_name(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    const PREFIXES: [&str; 20] = [
        "libc.so", "libc-", "libm.so", "libm-", "libmvec", "libstdc++", "libgcc_s", "ld-linux", "ld64.so", "libpthread",
        "libdl.so", "libdl-", "librt.so", "librt-", "libc++", "libunwind", "libsystem_", "libdyld", "libobjc", "libSystem",
    ];
    PREFIXES.iter().any(|prefix| name.starts_with(prefix))
}

/// A fault the kernel raised for an instruction of this thread (not a signal sent by `kill` / `raise` / `sigqueue`):
/// Linux `si_code > 0`; macOS also requires `< 0x10000` (SI_USER and friends are 0x1000x there).
pub fn synchronous_fault(si_code: i32, is_macos: bool) -> bool {
    si_code > 0 && (!is_macos || si_code < 0x1_0000)
}

/// Whether this process is a forked copy that never exec'd (issue #359): the handlers belong to the owner pid.
pub fn in_forked_copy(owner_pid: i32, pid: i32) -> bool {
    owner_pid != 0 && owner_pid != pid
}

/// Who a frame's module belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    Unknown,
    Lynx,
    Runtime,
    Other,
}

pub fn owner_of(address: usize, modules: &dyn ModuleTable) -> Owner {
    let Some(module) = modules.module_of(address) else { return Owner::Unknown };
    if modules.is_lynx_executable(module) {
        Owner::Lynx
    } else if modules.is_system(module) {
        Owner::Runtime
    } else {
        Owner::Other
    }
}

/// `faultIsAPlugins`: from the faulting instruction outwards, the first frame that is neither the system's runtime
/// nor code outside every module decides. When the unwinder did not find the faulting frame (a call through a null
/// pointer) and `pc` is unknown or runtime code, the caller from the registers is the second chance.
pub fn fault_is_plugins(pc: usize, caller: usize, walk: &[usize], modules: &dyn ModuleTable) -> bool {
    let start = walk.iter().position(|&frame| frame == pc || (pc != 0 && frame == pc - 1));
    let fallback_owner = || owner_of(pc, modules);
    let frames: &[usize];
    let owned_two;
    let owned_one;
    match start {
        Some(start) => frames = &walk[start..],
        None if pc != 0 && matches!(fallback_owner(), Owner::Unknown | Owner::Runtime) => {
            owned_two = [pc, caller];
            frames = &owned_two;
        }
        None => {
            owned_one = [pc];
            frames = &owned_one;
        }
    }
    for &frame in frames {
        match owner_of(frame, modules) {
            Owner::Lynx => return false,
            Owner::Other => return true,
            Owner::Unknown | Owner::Runtime => {}
        }
    }
    false
}

// ---------------------------------------------------------------------------------------------------------------
// The faulting thread's stack and the process behind it (CrashGuard.cpp `onOwnStack`, `walksToThreadStart`,
// `processStartTime`, `processRunning`)

/// `onOwnStack`: the stack pointer is inside this thread's stack and 8-byte aligned.
pub fn on_own_stack(rsp: u64, stack_low: u64, stack_high: u64) -> bool {
    rsp >= stack_low && rsp.saturating_add(8) <= stack_high && rsp & 7 == 0
}

/// The most stack bytes one sample copies (`sampleByCopy`'s `maxCopy`).
pub const MAX_STACK_COPY: usize = 256 * 1024;

/// `sampleByCopy`: how much of the suspended thread's stack is copied, from `rsp` up to `stack_base`. None when
/// there is nothing to copy (no stack pointer, or not below the stack base).
pub fn stack_copy_length(rsp: usize, stack_base: usize) -> Option<usize> {
    if rsp == 0 || rsp >= stack_base {
        return None;
    }
    Some((stack_base - rsp).min(MAX_STACK_COPY))
}

/// `sampleByCopy`'s `rebase`: a register pointing into the copied range is moved onto the copy by `delta`; any
/// other register is left alone.
pub fn rebased_onto_copy(register: u64, low: u64, high: u64, delta: i64) -> u64 {
    if register >= low && register < high {
        (register as i64).wrapping_add(delta) as u64
    } else {
        register
    }
}

/// Whether the copy holds the 8-byte word at `rsp` (`sampleByCopy`: `context.Rsp < copyLow || context.Rsp + 8 > copyHigh`
/// stops the walk; the C++ addition wraps).
pub fn stack_word_in_copy(rsp: u64, copy_low: u64, copy_high: u64) -> bool {
    rsp >= copy_low && rsp.wrapping_add(8) <= copy_high
}

/// What `walksToThreadStart` asks of a thread's context: its registers, the stack it reads, the unwind tables
/// and the modules. `RtlVirtualUnwind` / `RtlLookupFunctionEntry` / `RtlPcToFileHeader` are behind this trait so
/// the decision itself is portable and testable.
pub trait ThreadWalk {
    fn rip(&self) -> u64;
    fn rsp(&self) -> u64;
    fn set_rip(&mut self, rip: u64);
    fn set_rsp(&mut self, rsp: u64);
    /// The 8-byte word at `address` (on the thread's stack), if it can be read.
    fn stack_word(&self, address: u64) -> Option<u64>;
    /// `RtlLookupFunctionEntry`: `rip` has unwind info.
    fn has_unwind_info(&self, rip: u64) -> bool;
    /// `RtlVirtualUnwind`: move the context to the caller.
    fn unwind(&mut self);
    /// `RtlPcToFileHeader`: the base of the module that holds `address`, if any.
    fn module_of(&self, address: u64) -> Option<u64>;
}

/// Whether a walk from `walk` reaches the thread's first frame the way Windows' exception dispatch has to
/// before it can call the top-level filter: every frame inside the thread's stack, every caller's address
/// inside a module (or code with unwind tables of its own), and the last frame one of ntdll's thread / fiber
/// start functions. No C++ objects here (SEH frame in the original).
pub fn walks_to_thread_start(walk: &mut dyn ThreadWalk, stack_low: u64, stack_high: u64, ntdll: u64) -> bool {
    let mut last = 0u64;
    for frame in 0..4096 {
        let rip = walk.rip();
        if rip == 0 {
            return last != 0 && walk.module_of(last) == Some(ntdll);
        }
        if !on_own_stack(walk.rsp(), stack_low, stack_high) {
            return false;
        }
        last = rip;
        if !walk.has_unwind_info(rip) {
            // A leaf function: the return address is on top of the stack. (A caller that is in no module and
            // has no unwind table is not code: the walk is reading something else than return addresses.)
            if frame > 0 && walk.module_of(rip).is_none() {
                return false;
            }
            let Some(return_address) = walk.stack_word(walk.rsp()) else { return false };
            walk.set_rip(return_address);
            walk.set_rsp(walk.rsp() + 8);
            continue;
        }
        walk.unwind();
    }
    false
}

/// `processRunning`'s decision once the OS has answered: a pid, the start time recorded for it, whether the
/// process is still active, and the start time the OS reports now (0 = not asked / not known).
pub fn process_running_decision(pid: u32, start_time: u64, still_active: bool, queried_start_time: u64) -> bool {
    pid != 0 && still_active && (start_time == 0 || queried_start_time == start_time)
}

/// The process's start time (`processStartTime`): the Windows creation time, 0 elsewhere.
pub fn process_start_time() -> u64 {
    #[cfg(windows)]
    {
        // SAFETY: GetCurrentProcess returns a pseudo-handle that must not be closed; GetProcessTimes only fills
        // the four output structs.
        unsafe { creation_time(win_process::GetCurrentProcess()) }
    }
    #[cfg(not(windows))]
    {
        0
    }
}

/// Whether `pid` is still running (`processRunning`): on Unix any process with that pid; on Windows one that
/// has not exited and whose creation time matches `start_time` (a reused pid is not the same process).
pub fn process_running(pid: u32, start_time: u64) -> bool {
    if pid == 0 {
        return false;
    }
    #[cfg(unix)]
    {
        let _ = start_time; // not recorded on Unix: the pid is the identity
        // SAFETY: signal 0 only checks that the process exists; it sends nothing.
        unsafe { libc::kill(pid as libc::pid_t, 0) == 0 }
    }
    #[cfg(windows)]
    {
        // SAFETY: OpenProcess either fails (null) or returns a handle this function closes; the outputs are
        // valid locals.
        unsafe {
            let process = win_process::OpenProcess(win_process::PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if process.is_null() {
                return false;
            }
            let mut exit_code = 0u32;
            let running = win_process::GetExitCodeProcess(process, &mut exit_code) != 0
                && exit_code == win_process::STILL_ACTIVE
                && (start_time == 0 || creation_time(process) == start_time);
            win_process::CloseHandle(process);
            running
        }
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = start_time;
        false
    }
}

#[cfg(windows)]
mod win_process {
    use std::ffi::c_void;

    #[repr(C)]
    pub struct FileTime {
        pub low: u32,
        pub high: u32,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        pub fn GetCurrentProcess() -> *mut c_void;
        pub fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
        pub fn GetExitCodeProcess(process: *mut c_void, code: *mut u32) -> i32;
        pub fn GetProcessTimes(process: *mut c_void, creation: *mut FileTime, exit: *mut FileTime, kernel: *mut FileTime, user: *mut FileTime) -> i32;
        pub fn CloseHandle(handle: *mut c_void) -> i32;
    }

    pub const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    pub const STILL_ACTIVE: u32 = 259;
}

/// The creation time of a process handle as the `FILETIME` value (0 on failure), as `creationTime` does.
#[cfg(windows)]
fn creation_time(process: *mut std::ffi::c_void) -> u64 {
    let mut created = win_process::FileTime { low: 0, high: 0 };
    let mut exited = win_process::FileTime { low: 0, high: 0 };
    let mut kernel = win_process::FileTime { low: 0, high: 0 };
    let mut user = win_process::FileTime { low: 0, high: 0 };
    // SAFETY: the handle is a process handle and the four pointers are valid FILE_TIME outputs.
    let ok = unsafe { win_process::GetProcessTimes(process, &mut created, &mut exited, &mut kernel, &mut user) };
    if ok == 0 {
        0
    } else {
        ((created.high as u64) << 32) | created.low as u64
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Module frames on Unix (dladdr walk, backtrace)

// shortcut: macOS unwind details beyond the cfg below are added when that target is exercised in CI; the
// aarch64 vDSO register fallback's pure walk is ported below (`aarch64_vdso_frames`), its ucontext handler stays glue.
#[cfg(unix)]
pub struct DlInfo {
    pub base: usize,
    pub file: String,
    pub symbol: Option<String>,
    pub symbol_address: usize,
}

/// `dladdr` for an address: the module it is in, or None (no module / no base).
#[cfg(unix)]
pub fn dladdr_info(address: usize) -> Option<DlInfo> {
    // SAFETY: dladdr fills the Dl_info passed in; the name pointers it returns stay valid for the process' life.
    unsafe {
        let mut info: libc::Dl_info = std::mem::zeroed();
        if libc::dladdr(address as *const std::ffi::c_void, &mut info) == 0 || info.dli_fbase.is_null() {
            return None;
        }
        let text = |p: *const std::ffi::c_char| (!p.is_null()).then(|| std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned());
        Some(DlInfo {
            base: info.dli_fbase as usize,
            file: text(info.dli_fname)?,
            symbol: text(info.dli_sname),
            symbol_address: info.dli_saddr as usize,
        })
    }
}

fn anchor() {}

/// [`ModuleTable`] from `dladdr`: a module is its load base, the LYNX module the one this code was loaded from.
#[cfg(unix)]
pub struct DladdrModuleTable {
    own_base: Option<usize>,
    // dladdr's file names are process-life strings; cached (leaked once per distinct module) for ModuleTable::name.
    names: std::sync::Mutex<std::collections::HashMap<usize, &'static str>>,
}

#[cfg(unix)]
impl DladdrModuleTable {
    pub fn new() -> Self {
        Self { own_base: dladdr_info(anchor as *const () as usize).map(|info| info.base), names: Default::default() }
    }

    /// No module is LYNX's own (an exported plugin runtime watching its host's calls).
    pub fn without_own_image() -> Self {
        Self { own_base: None, names: Default::default() }
    }
}

#[cfg(unix)]
impl Default for DladdrModuleTable {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(unix)]
impl ModuleTable for DladdrModuleTable {
    fn module_of(&self, address: usize) -> Option<ModuleId> {
        dladdr_info(address).map(|info| ModuleId(info.base))
    }
    fn is_system(&self, module: ModuleId) -> bool {
        self.name(module).map(is_runtime_library_name).unwrap_or(false)
    }
    fn is_lynx_executable(&self, module: ModuleId) -> bool {
        self.own_base == Some(module.0)
    }
    fn name(&self, module: ModuleId) -> Option<&str> {
        // SAFETY: dladdr's file name for a load base stays valid for the process' life (it lives in the module);
        // cached so each distinct module leaks its name once.
        let mut names = self.names.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(&text) = names.get(&module.0) {
            return Some(text);
        }
        let info = dladdr_info(module.0)?;
        let text = Box::leak(info.file.into_boxed_str()) as &str;
        names.insert(module.0, text);
        Some(text)
    }
}

/// A frame walk (the C++ `_Unwind_Backtrace` / `backtrace`).
pub trait FrameWalker {
    fn walk(&self, max: usize) -> Vec<usize>;
}

/// `backtrace()` frames, first (backtrace's own) dropped, return addresses one byte back into their call.
#[cfg(unix)]
pub struct BacktraceFrames;

#[cfg(unix)]
impl FrameWalker for BacktraceFrames {
    fn walk(&self, max: usize) -> Vec<usize> {
        let mut buffer = [std::ptr::null_mut::<std::ffi::c_void>(); 96];
        let want = max.min(buffer.len()).max(1) as libc::c_int;
        // SAFETY: backtrace fills the buffer with at most `want` frames.
        let n = unsafe { libc::backtrace(buffer.as_mut_ptr(), want) };
        if n <= 1 {
            return Vec::new();
        }
        buffer[1..n as usize].iter().map(|&p| (p as usize).saturating_sub(1)).collect()
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Installing signal handlers behind a trait (the guard's own installer, and fakes in tests)

/// The handler that was there before (the crash handler the guard passes LYNX's own faults on to).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PreviousAction {
    pub flags: i32,
    /// SIG_DFL = 0, SIG_IGN = 1, else the plain-handler address.
    pub handler: usize,
    /// The SA_SIGINFO handler address (0 when the previous one had none).
    pub sigaction: usize,
}

pub type SiginfoHandler = extern "C" fn(i32, *mut std::ffi::c_void, *mut std::ffi::c_void);

/// Installs one SA_SIGINFO handler and reports what it replaced.
pub trait SignalInstaller {
    fn install_siginfo(&self, signal: i32, handler: SiginfoHandler) -> PreviousAction;
}

/// The signals the plugin-call guard watches (CrashGuard.cpp `guardedSignals`).
#[cfg(unix)]
pub fn guarded_signals() -> [i32; 4] {
    [libc::SIGSEGV, libc::SIGBUS, libc::SIGILL, libc::SIGFPE]
}

/// Installs `handler` for every signal and keeps the previous actions, in order.
pub fn install_guard_signals(installer: &dyn SignalInstaller, signals: &[i32], handler: SiginfoHandler) -> Vec<PreviousAction> {
    signals.iter().map(|&sig| installer.install_siginfo(sig, handler)).collect()
}

/// What a fault the guard does not catch does next (`passOn`): the previous handler, or the default action
/// (re-raising what was sent, or letting a synchronous fault happen again on return).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PassOn {
    CallPreviousSiginfo,
    CallPreviousHandler,
    Ignore,
    /// Default action and raise again (the fault was sent, not raised by an instruction).
    DefaultAndRaise,
    /// Default action and return (the faulting instruction faults again into it).
    DefaultAndReturn,
}

pub const SIG_DFL: usize = 0;
pub const SIG_IGN: usize = 1;

pub fn pass_decision(previous: &PreviousAction, synchronous: bool, sa_siginfo_flag: i32) -> PassOn {
    if previous.flags & sa_siginfo_flag != 0 && previous.sigaction != 0 {
        return PassOn::CallPreviousSiginfo;
    }
    if previous.handler == SIG_IGN && !synchronous {
        return PassOn::Ignore;
    }
    if previous.handler != SIG_DFL && previous.handler != SIG_IGN {
        return PassOn::CallPreviousHandler;
    }
    if synchronous {
        PassOn::DefaultAndReturn
    } else {
        PassOn::DefaultAndRaise
    }
}

/// What a signal's handler is now (`sigaction`'s `sa_handler`): the default action, ignored, or LYNX's own handler.
/// `resetHandlersInForkedChild` reads it in a forked child (issue #359).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandlerDisposition {
    Default,
    Ignore,
    Caught,
}

/// Whether a forked child puts a signal's handler back to the default action (`resetHandlersInForkedChild`): a
/// plugin's child that does not exec at once must not keep LYNX's crash, guard, end-signal or SIGPIPE handlers.
/// The default action stays, and an inherited SIG_IGN stays too, except for SIGPIPE (an ignored SIGPIPE would
/// stay ignored through the child's exec, so it is reset even when ignored).
pub fn forked_child_resets(disposition: HandlerDisposition, is_sigpipe: bool) -> bool {
    match disposition {
        HandlerDisposition::Default => false,
        HandlerDisposition::Ignore => is_sigpipe,
        HandlerDisposition::Caught => true,
    }
}

/// `hardenSignals`: whether a fault signal's existing action gets `SA_ONSTACK`. Only a handler that is already
/// installed (LYNX's or a library's) runs on the alternate stack; `SIG_DFL` and `SIG_IGN` are left as they are.
pub fn harden_on_stack(disposition: HandlerDisposition) -> bool {
    matches!(disposition, HandlerDisposition::Caught)
}

/// `hardenSignals`: whether LYNX installs its SIGTERM / SIGHUP handler. An inherited `SIG_IGN` stays ignored
/// (started with it ignored, e.g. `nohup`), any other action is replaced.
pub fn end_signal_installed(disposition: HandlerDisposition) -> bool {
    !matches!(disposition, HandlerDisposition::Ignore)
}

/// `quietBrokenPipes`: whether SIGPIPE's action is replaced by the quiet handler. The default action and an
/// inherited ignore are both replaced (an ignored SIGPIPE would stay ignored through exec); another handler stays.
pub fn replaces_broken_pipe(disposition: HandlerDisposition) -> bool {
    matches!(disposition, HandlerDisposition::Default | HandlerDisposition::Ignore)
}

/// What `onEndSignal` does: a forked copy takes the default action (it ends as it would have without LYNX); LYNX
/// itself writes the signal to its end-signal pipe, where a thread notes it (only `write()` in the handler).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndSignalAction {
    DefaultAction,
    WriteToPipe,
    Nothing,
}

pub fn end_signal_action(in_forked_copy: bool, pipe_open: bool) -> EndSignalAction {
    if in_forked_copy {
        EndSignalAction::DefaultAction
    } else if pipe_open {
        EndSignalAction::WriteToPipe
    } else {
        EndSignalAction::Nothing
    }
}

#[cfg(unix)]
pub struct UnixSignalInstaller;

#[cfg(unix)]
impl SignalInstaller for UnixSignalInstaller {
    fn install_siginfo(&self, signal: i32, handler: SiginfoHandler) -> PreviousAction {
        // SAFETY: a plain extern "C" handler with the sigaction signature; the action and the previous are fully set.
        unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = handler as *const () as usize;
            action.sa_flags = libc::SA_SIGINFO | libc::SA_NODEFER | libc::SA_ONSTACK;
            libc::sigemptyset(&mut action.sa_mask);
            let mut previous: libc::sigaction = std::mem::zeroed();
            if libc::sigaction(signal, &action, &mut previous) != 0 {
                return PreviousAction::default();
            }
            PreviousAction {
                flags: previous.sa_flags as i32,
                handler: previous.sa_sigaction,
                sigaction: previous.sa_sigaction,
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The fault guard (CrashGuard.cpp `call`, on Unix): sigsetjmp, and the handler that longjmps back for a plugin's
// fault. On other systems `run_guarded` catches a panic the way the C++ catches a C++ exception, but no fault.

#[cfg(unix)]
mod guard {
    use super::*;
    use crate::crash_handlers::CPP_EXCEPTION_CODE;
    use std::cell::Cell;
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicI32, Ordering};
    use std::sync::OnceLock;

    #[repr(C, align(16))]
    struct SigJmpBuf([u64; 32]);

    unsafe extern "C" {
        #[cfg_attr(not(target_os = "macos"), link_name = "__sigsetjmp")]
        fn sigsetjmp(env: *mut SigJmpBuf, savemask: libc::c_int) -> libc::c_int;
        fn siglongjmp(env: *mut SigJmpBuf, val: libc::c_int) -> !;
    }

    pub struct GuardFrame {
        env: SigJmpBuf,
        prev: *mut GuardFrame,
        code: u32,
        handling: bool,
    }

    thread_local! {
        static CURRENT: Cell<*mut GuardFrame> = const { Cell::new(std::ptr::null_mut()) };
    }

    static STATE: AtomicI32 = AtomicI32::new(0); // 0 not installed, 1 installing, 2 installed (as in the C++)
    static OWNER_PID: AtomicI32 = AtomicI32::new(0);
    static MODULES: OnceLock<&'static DladdrModuleTable> = OnceLock::new();
    static PREVIOUS: OnceLock<Vec<PreviousAction>> = OnceLock::new();

    pub fn is_macos() -> bool {
        cfg!(target_os = "macos")
    }

    fn current() -> *mut GuardFrame {
        CURRENT.with(|frame| frame.get())
    }

    fn set_current(frame: *mut GuardFrame) {
        CURRENT.with(|current| current.set(frame));
    }

    /// The faulting instruction from the interrupted context; 0 where the registers are not read (nothing is caught).
    pub fn program_counter(context: *mut c_void) -> usize {
        program_counter_impl(context)
    }

    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    fn program_counter_impl(context: *mut c_void) -> usize {
        if context.is_null() {
            return 0;
        }
        // SAFETY: the context is the ucontext_t the kernel hands a SA_SIGINFO handler.
        unsafe { (*((context as *const libc::ucontext_t))).uc_mcontext.gregs[libc::REG_RIP as usize] as usize }
    }

    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
    fn program_counter_impl(context: *mut c_void) -> usize {
        if context.is_null() {
            return 0;
        }
        // SAFETY: the context is the ucontext_t the kernel hands a SA_SIGINFO handler.
        unsafe { (*((context as *const libc::ucontext_t))).uc_mcontext.pc as usize }
    }

    #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
    fn program_counter_impl(context: *mut c_void) -> usize {
        if context.is_null() {
            return 0;
        }
        // SAFETY: the context is the ucontext_t the kernel hands a SA_SIGINFO handler.
        unsafe { (*(*((context as *const libc::ucontext_t))).uc_mcontext).__ss.__rip as usize }
    }

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    fn program_counter_impl(context: *mut c_void) -> usize {
        if context.is_null() {
            return 0;
        }
        // SAFETY: the context is the ucontext_t the kernel hands a SA_SIGINFO handler.
        unsafe { (*(*((context as *const libc::ucontext_t))).uc_mcontext).__ss.__pc as usize }
    }

    #[cfg(not(any(
        all(target_os = "linux", target_arch = "x86_64"),
        all(target_os = "linux", target_arch = "aarch64"),
        all(target_os = "macos", target_arch = "x86_64"),
        all(target_os = "macos", target_arch = "aarch64"),
    )))]
    fn program_counter_impl(_context: *mut c_void) -> usize {
        0 // (unknown architecture: nothing is caught, as in the C++)
    }

    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    fn caller_of_unknown(context: *mut c_void) -> usize {
        if context.is_null() {
            return 0;
        }
        // SAFETY: x86-64 has just pushed the return address where a call through a null pointer faults.
        unsafe {
            let rsp = (*((context as *const libc::ucontext_t))).uc_mcontext.gregs[libc::REG_RSP as usize] as usize;
            if rsp == 0 { 0 } else { *(rsp as *const usize) }
        }
    }

    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
    fn caller_of_unknown(context: *mut c_void) -> usize {
        if context.is_null() {
            return 0;
        }
        // SAFETY: the context is the ucontext_t the kernel hands a SA_SIGINFO handler.
        unsafe { (*((context as *const libc::ucontext_t))).uc_mcontext.regs[30] as usize }
    }

    #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
    fn caller_of_unknown(context: *mut c_void) -> usize {
        if context.is_null() {
            return 0;
        }
        // SAFETY: the stack pointer in the context points at the pushed return address.
        unsafe {
            let rsp = (*(*((context as *const libc::ucontext_t))).uc_mcontext).__ss.__rsp as usize;
            if rsp == 0 { 0 } else { *(rsp as *const usize) }
        }
    }

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    fn caller_of_unknown(context: *mut c_void) -> usize {
        if context.is_null() {
            return 0;
        }
        // SAFETY: the context is the ucontext_t the kernel hands a SA_SIGINFO handler.
        unsafe { (*(*((context as *const libc::ucontext_t))).uc_mcontext).__ss.__lr as usize }
    }

    #[cfg(not(any(
        all(target_os = "linux", target_arch = "x86_64"),
        all(target_os = "linux", target_arch = "aarch64"),
        all(target_os = "macos", target_arch = "x86_64"),
        all(target_os = "macos", target_arch = "aarch64"),
    )))]
    fn caller_of_unknown(_context: *mut c_void) -> usize {
        0
    }

    fn synchronous(info: *mut c_void) -> bool {
        if info.is_null() {
            return false;
        }
        // SAFETY: for a SA_SIGINFO handler the siginfo carries the fault identity.
        let code = unsafe { (*(info as *const libc::siginfo_t)).si_code };
        synchronous_fault(code, is_macos())
    }

    fn restore_mask(context: *mut c_void) {
        if context.is_null() {
            return;
        }
        // SAFETY: sigsetjmp above saved no mask; the interrupted context carries the thread's own.
        unsafe {
            let mask = &(*(context as *const libc::ucontext_t)).uc_sigmask;
            libc::pthread_sigmask(libc::SIG_SETMASK, mask, std::ptr::null_mut());
        }
    }

    fn default_action(signal: i32, raise_again: bool) {
        // SAFETY: restoring SIG_DFL and raising the signal are the documented calls; this runs in the handler.
        unsafe {
            let mut fallback: libc::sigaction = std::mem::zeroed();
            fallback.sa_sigaction = libc::SIG_DFL;
            libc::sigemptyset(&mut fallback.sa_mask);
            libc::sigaction(signal, &fallback, std::ptr::null_mut());
            if raise_again {
                libc::raise(signal);
            }
        }
    }

    fn pass_on(signal: i32, info: *mut c_void, context: *mut c_void) {
        let synchronous = synchronous(info);
        let previous = PREVIOUS.get().and_then(|all| {
            guarded_signals().iter().position(|&sig| sig == signal).map(|index| all[index])
        });
        let decision = previous.map(|prev| pass_decision(&prev, synchronous, libc::SA_SIGINFO as i32));
        // SAFETY: the previous action's addresses are the handler function pointers sigaction reported.
        unsafe {
            match decision {
                Some(PassOn::CallPreviousSiginfo) => {
                    let prev = previous.unwrap();
                    let handler: SiginfoHandler = std::mem::transmute(prev.sigaction as *const ());
                    handler(signal, info, context);
                }
                Some(PassOn::CallPreviousHandler) => {
                    let prev = previous.unwrap();
                    let handler: extern "C" fn(i32) = std::mem::transmute(prev.handler as *const ());
                    handler(signal);
                }
                Some(PassOn::Ignore) => return,
                Some(PassOn::DefaultAndRaise) | Some(PassOn::DefaultAndReturn) | None => {}
            }
        }
        default_action(signal, !synchronous);
    }

    extern "C" fn on_fault(signal: libc::c_int, info: *mut c_void, context: *mut c_void) {
        if in_forked_copy(OWNER_PID.load(Ordering::Relaxed), unsafe { libc::getpid() }) {
            default_action(signal, !synchronous(info));
            return;
        }
        // SAFETY: CURRENT is this thread's own guard frame (the handler runs on the faulting thread).
        let frame = current();
        if !frame.is_null() {
            // SAFETY: the frame belongs to the guarded call on this thread's stack; the handler runs on that thread.
            let frame_ref = unsafe { &mut *frame };
            if !frame_ref.handling && synchronous(info) {
                frame_ref.handling = true;
                if let Some(modules) = MODULES.get() {
                    // (the unwinder walks through the signal frame into the interrupted code, as in the C++)
                    let pc = program_counter(context);
                    let walk = BacktraceFrames.walk(64);
                    if fault_is_plugins(pc, caller_of_unknown(context), &walk, *modules) {
                        frame_ref.code = SIGNAL_CODE_BASE | signal as u32;
                        restore_mask(context);
                        // SAFETY: the environment was saved by sigsetjmp in run_guarded on this thread.
                        unsafe { siglongjmp(&mut frame_ref.env, 1) };
                    }
                }
            }
        }
        pass_on(signal, info, context);
    }

    /// Installs the guard's handlers once (spinning while another thread installs, as in the C++).
    pub fn install(modules: &'static DladdrModuleTable) -> bool {
        let _ = MODULES.set(modules);
        let mut expected = 0;
        if !STATE.compare_exchange(expected, 1, Ordering::AcqRel, Ordering::Acquire).is_ok() {
            while STATE.load(Ordering::Acquire) == 1 {
                std::hint::spin_loop();
            }
            return false;
        }
        OWNER_PID.store(unsafe { libc::getpid() }, Ordering::Relaxed);
        let _ = CURRENT.with(|_| {}); // (prime the TLS cell here, not inside a signal handler)
        let _ = BacktraceFrames.walk(4); // (loads the unwinder now, not inside the handler)
        let previous = install_guard_signals(&UnixSignalInstaller, &guarded_signals(), on_fault);
        let _ = PREVIOUS.set(previous);
        STATE.store(2, Ordering::Release);
        true
    }

    pub fn installed() -> bool {
        STATE.load(Ordering::Acquire) == 2
    }

    pub fn run_guarded<F: FnOnce()>(f: F) -> u32 {
        if !installed() {
            return run_catching(f);
        }
        let mut frame = GuardFrame { env: unsafe { std::mem::zeroed() }, prev: std::ptr::null_mut(), code: 0, handling: false };
        // SAFETY: sigsetjmp saves this stack frame's environment; on_fault longjmps back here for a caught fault.
        if unsafe { sigsetjmp(&mut frame.env, 0) } != 0 {
            set_current(frame.prev);
            return if frame.code != 0 { frame.code } else { 1 };
        }
        frame.prev = current();
        set_current(&mut frame);
        let code = run_catching(f);
        set_current(frame.prev);
        code
    }

    fn run_catching<F: FnOnce()>(f: F) -> u32 {
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
            Ok(()) => 0,
            Err(_) => CPP_EXCEPTION_CODE,
        }
    }
}

/// Installs the fault guard's signal handlers (Unix; `modules` classifies every frame the handler walks).
/// True when this call installed them (later calls spin until the install is done, then return false).
#[cfg(unix)]
pub fn install_fault_guard(modules: &'static DladdrModuleTable) -> bool {
    guard::install(modules)
}

/// Calls `f` behind the fault guard: 0 when it returned, [`crate::crash_handlers::CPP_EXCEPTION_CODE`] when it
/// panicked (the C++ `catch (...)`), or `SIGNAL_CODE_BASE | signal` when a caught fault jumped back. Without an
/// installed guard (always on non-Unix: the Windows vectored handler stays glue) only the panic is caught.
pub fn run_guarded<F: FnOnce()>(f: F) -> u32 {
    #[cfg(unix)]
    {
        guard::run_guarded(f)
    }
    #[cfg(not(unix))]
    {
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
            Ok(()) => 0,
            Err(_) => crate::crash_handlers::CPP_EXCEPTION_CODE,
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The crash watchdog thread (CrashGuard.cpp `watchdogThread` on Windows; the same shape anywhere): armed by a
// crash handler, it ends the process after the limit if the handler is still stuck.

/// What ends the process when the watchdog fires.
pub trait WatchdogSink: Send + Sync {
    fn terminate(&self, code: u32);
}

/// `TerminateProcess` on Windows, `_exit` elsewhere.
pub struct ExitSink;

impl WatchdogSink for ExitSink {
    fn terminate(&self, code: u32) {
        #[cfg(windows)]
        {
            #[link(name = "kernel32")]
            unsafe extern "system" {
                fn GetCurrentProcess() -> *mut std::ffi::c_void;
                fn TerminateProcess(process: *mut std::ffi::c_void, exit_code: u32) -> i32;
            }
            // SAFETY: the current-process pseudo-handle is the documented argument.
            unsafe { TerminateProcess(GetCurrentProcess(), code) };
        }
        #[cfg(unix)]
        {
            // SAFETY: _exit ends the process with the watchdog's code.
            unsafe { libc::_exit(code as libc::c_int) };
        }
        #[cfg(not(any(windows, unix)))]
        {
            std::process::exit(code as i32);
        }
    }
}

struct WatchdogState {
    armed_code: Option<u32>,
    quit: bool,
}

pub struct WatchdogThread {
    state: std::sync::Arc<(std::sync::Mutex<WatchdogState>, std::sync::Condvar)>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl WatchdogThread {
    /// Starts the watchdog thread for `seconds` (1..600, else 60, as `crashWatchdogSeconds`).
    pub fn spawn(seconds: i32, sink: std::sync::Arc<dyn WatchdogSink>) -> Self {
        let seconds = if (1..=600).contains(&seconds) { seconds } else { 60 };
        let state = std::sync::Arc::new((std::sync::Mutex::new(WatchdogState { armed_code: None, quit: false }), std::sync::Condvar::new()));
        let thread_state = state.clone();
        let handle = std::thread::spawn(move || {
            let (lock, wake) = &*thread_state;
            let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                while state.armed_code.is_none() && !state.quit {
                    state = wake.wait(state).unwrap_or_else(|e| e.into_inner());
                }
                let Some(code) = state.armed_code else { return };
                let (state_after, timeout) = wake
                    .wait_timeout(state, std::time::Duration::from_secs(seconds as u64))
                    .unwrap_or_else(|e| e.into_inner());
                state = state_after;
                if state.quit || state.armed_code != Some(code) {
                    if state.quit {
                        return;
                    }
                    continue;
                }
                if timeout.timed_out() {
                    drop(state);
                    sink.terminate(code);
                    return;
                }
            }
        });
        Self { state, handle: Some(handle) }
    }

    /// The crash handler's first move: start the countdown to `code`.
    pub fn arm(&self, code: u32) {
        let (lock, wake) = &*self.state;
        let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
        state.armed_code = Some(code);
        wake.notify_all();
    }

    /// Cancels a countdown that has not fired (the handler finished).
    pub fn disarm(&self) {
        let (lock, wake) = &*self.state;
        let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
        state.armed_code = None;
        wake.notify_all();
    }

    pub fn stop(mut self) {
        let (lock, wake) = &*self.state;
        let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
        state.quit = true;
        wake.notify_all();
        drop(state);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for WatchdogThread {
    fn drop(&mut self) {
        // (the thread is process-life machinery, like the C++ static; a dropped handle just detaches it)
        let (lock, wake) = &*self.state;
        if let Some(mut state) = lock.try_lock().ok() {
            state.quit = true;
            wake.notify_all();
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The UI hang watch (CrashGuard.cpp `watchLoop`): a thread, the heartbeat, and a sampler of the UI thread.

/// One sampled frame's text: `module+0xoffset (symbol)`, or the bare address when no module tells.
pub fn frame_text(module_file: Option<&str>, base: usize, symbol: Option<&str>, address: usize) -> String {
    match module_file {
        None => format!("0x{address:x}"),
        Some(file) => {
            // both separators: a Windows module path is "C:\...\foo.dll" (the C++ narrows its last component)
            let short = file.rsplit(['/', '\\']).next().unwrap_or(file);
            let offset = address.wrapping_sub(base);
            match symbol {
                Some(symbol) => format!("{short}+0x{offset:x}  ({symbol})"),
                None => format!("{short}+0x{offset:x}"),
            }
        }
    }
}

/// `narrow`: a NUL-terminated wide string (Windows `wchar_t`, UTF-16) to UTF-8. The NUL and everything after it are
/// dropped, and a lone surrogate becomes U+FFFD, as `WideCharToMultiByte` does without `WC_ERR_INVALID_CHARS`.
pub fn narrow(wide: &[u16]) -> String {
    let end = wide.iter().position(|&c| c == 0).unwrap_or(wide.len());
    String::from_utf16_lossy(&wide[..end])
}

/// The module's symbol kind (`IMAGEHLP_MODULEW64.SymType`), as far as `symbolOf` cares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModuleSymbolType {
    /// Only the module's exports are known.
    Export,
    /// No symbols at all.
    NoSymbols,
    /// A PDB symbol (public or private).
    Other,
}

/// Whether a symbol found for a frame is kept (`symbolOf`): LYNX.exe's own frames without its PDB only have the
/// nearest export (pocketpy's `py_*`), which is not the function, so the offset alone says more. Other modules keep
/// their symbols.
pub fn keep_symbol(is_own_module: bool, symbol_type: Option<ModuleSymbolType>) -> bool {
    if !is_own_module {
        return true;
    }
    matches!(symbol_type, Some(ModuleSymbolType::Other))
}

/// One symbol's text: `name + 0xoffset` (`symbolOf`).
pub fn symbol_text(name: &str, displacement: u64) -> String {
    format!("{name} + 0x{displacement:x}")
}

/// Which symbol lookup the platform has (`describeAddress`'s `#if` branches).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddressLookup {
    /// Windows: dbghelp names the module; the symbol is added separately by `formatFrames`.
    DbgHelp,
    /// macOS / Linux: `dladdr` gives the module and the nearest symbol.
    Dladdr,
    /// No backtrace library: the C++ returns an empty string.
    NoLookup,
}

/// `describeAddress`: `module+0xoffset` for a frame whose module is known, the bare hex address otherwise, and the
/// nearest symbol in parentheses only where `dladdr` already provides it (not on Windows, where `symbolOf` adds it).
pub fn describe_address(module: Option<(&str, usize)>, symbol: Option<&str>, address: usize, lookup: AddressLookup) -> String {
    match lookup {
        AddressLookup::NoLookup => String::new(),
        AddressLookup::DbgHelp => match module {
            Some((file, base)) => frame_text(Some(file), base, None, address),
            None => frame_text(None, 0, None, address),
        },
        AddressLookup::Dladdr => match module {
            Some((file, base)) => frame_text(Some(file), base, symbol, address),
            None => frame_text(None, 0, None, address),
        },
    }
}

/// Every frame as a numbered `module+0xoffset` line (the C++ `formatFrames` on Unix).
#[cfg(unix)]
pub fn format_frames(frames: &[usize]) -> String {
    crate::crash_dispatch::format_frame_lines(frames, |address| match dladdr_info(address) {
        Some(info) => frame_text(Some(&info.file), info.base, info.symbol.as_deref(), address),
        None => frame_text(None, 0, None, address),
    })
}

fn steady_now_ms() -> i64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_millis() as i64
}

/// The hang watch thread: ticks the [`crate::crash_handlers::HangState`] decision every few ms, writes the sample
/// files it asks for (truncated on the first sample of a stall, appended on the second), until stopped.
pub struct HangWatchThread {
    beat: std::sync::Arc<std::sync::atomic::AtomicI64>,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl HangWatchThread {
    pub fn start(folder: PathBuf, stall_ms: i64, sampler: std::sync::Arc<dyn crate::crash_handlers::StackSampler>) -> Self {
        let beat = std::sync::Arc::new(std::sync::atomic::AtomicI64::new(steady_now_ms()));
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let thread_beat = beat.clone();
        let thread_stop = stop.clone();
        let handle = std::thread::spawn(move || {
            use crate::crash_handlers::HangTick;
            let mut state = crate::crash_handlers::HangState::new(stall_ms);
            while !thread_stop.load(std::sync::atomic::Ordering::Relaxed) {
                std::thread::sleep(std::time::Duration::from_millis(10));
                let last_beat = thread_beat.load(std::sync::atomic::Ordering::Relaxed);
                let now = steady_now_ms();
                let seconds = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs() as i64)
                    .unwrap_or(0);
                match state.tick(now, last_beat, &crate::crash_handlers::timestamp_text(seconds), &folder) {
                    HangTick::Sample { file, stalled_ms, sample, first } => {
                        let text = crate::crash_handlers::hang_file_text(stalled_ms, sample, &sampler.sample());
                        let written = if first {
                            std::fs::write(&file, text)
                        } else {
                            use std::io::Write;
                            std::fs::OpenOptions::new().create(true).append(true).open(&file).and_then(|mut f| f.write_all(text.as_bytes()))
                        };
                        let _ = written;
                    }
                    HangTick::Responded { .. } | HangTick::Nothing => {}
                }
            }
        });
        Self { beat, stop, handle: Some(handle) }
    }

    /// The message thread's heartbeat.
    pub fn heartbeat(&self) {
        self.beat.store(steady_now_ms(), std::sync::atomic::Ordering::Relaxed);
    }

    pub fn stop(mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The aarch64 vDSO stack fallback (CrashGuard.cpp round 190oy, `onSampleSignal`'s Linux/aarch64 branch): a
// thread spinning in the vDSO (e.g. `clock_gettime`) unwinding stops at one frame, so a short sample is
// completed from the interrupted registers — pc, the link register (the vDSO function is a leaf), then the
// AArch64 frame-record chain (`x29 -> {caller's x29, return address}`). Return addresses can carry a PAC
// signature in their top bits; user addresses on Linux arm64 have 48 bits, so they are stripped to 48 bits.
// The pure walk is here, portable and tested; reading the registers needs the SA_SIGINFO handler's
// `ucontext_t`, which stays host glue (the `SignalStackSampler` below installs the plain handler).

/// Aarch64 user addresses are 48 bits; a PAC signature rides above them.
pub const AARCH64_USER_ADDRESS_MASK: u64 = (1u64 << 48) - 1;

/// Strips a PAC signature from an aarch64 return address.
pub fn strip_pac(address: u64) -> u64 {
    address & AARCH64_USER_ADDRESS_MASK
}

/// Whether a backtrace sample is completed from the registers instead: fewer than 5 frames (fewer than 3
/// beyond the handler and the trampoline) with a signal context available (the C++ `n < 5 && context`).
pub fn aarch64_fallback_applies(backtrace_count: i32, has_context: bool) -> bool {
    backtrace_count < 5 && has_context
}

/// The frames the aarch64 fallback completes, without the two header slots `sampleThread` drops: pc (not
/// stripped, as in the C++), the stripped link register when nonzero, then each frame record's stripped
/// return address. A record must lie above the last one (the first at or above the interrupted stack
/// pointer — the interrupted function's own record can sit at sp), 16-byte aligned, and inside the thread's
/// stack: `stack_top` 0 means unknown, falling back to `sp + 1 MiB` as in the C++. `read_record(fp)` reads
/// `{fp, ret}` at `fp`, or None when unreadable. At most 62 frames: the C++ holds 64 slots including the
/// two header slots.
pub fn aarch64_vdso_frames(
    pc: u64,
    link_register: u64,
    stack_pointer: u64,
    frame_pointer: u64,
    stack_top: u64,
    mut read_record: impl FnMut(u64) -> Option<(u64, u64)>,
) -> Vec<u64> {
    const CAPACITY: usize = 62;
    let mut frames = vec![pc];
    if link_register != 0 {
        frames.push(strip_pac(link_register));
    }
    let top = if stack_top != 0 { stack_top } else { stack_pointer.wrapping_add(1 << 20) };
    let mut fp = frame_pointer;
    let mut last = stack_pointer.wrapping_sub(1);
    while frames.len() < CAPACITY && fp > last && fp.wrapping_add(16) <= top && fp & 15 == 0 {
        let Some((next_fp, ret)) = read_record(fp) else { break };
        if ret == 0 {
            break;
        }
        // (the first caller is kept even when there was no link register, as the C++ `n == 3` case)
        if frames.len() == 1 || strip_pac(ret) != *frames.last().unwrap() {
            frames.push(strip_pac(ret));
        }
        last = fp;
        fp = next_fp;
    }
    frames
}

// ---------------------------------------------------------------------------------------------------------------
// Sampling another thread on Unix: SIGPROF, the handler backtraces it (CrashGuard.cpp `sampleThread` without the
// aarch64 register fallback wired into the handler; the pure walk above is `aarch64_vdso_frames`).

#[cfg(unix)]
mod sampler {
    use super::format_frames;
    use std::sync::atomic::{AtomicI32, AtomicUsize, Ordering};

    static SAMPLED_COUNT: AtomicI32 = AtomicI32::new(-1);
    static SAMPLED_FRAMES: [AtomicUsize; 64] = [const { AtomicUsize::new(0) }; 64];

    #[cfg(not(target_os = "macos"))]
    fn errno_ptr() -> *mut libc::c_int {
        unsafe { libc::__errno_location() }
    }

    #[cfg(target_os = "macos")]
    fn errno_ptr() -> *mut libc::c_int {
        unsafe { libc::__error() }
    }

    extern "C" fn on_sample_signal(_signal: libc::c_int) {
        let kept = unsafe { *errno_ptr() };
        let mut buffer = [std::ptr::null_mut::<std::ffi::c_void>(); 64];
        // SAFETY: backtrace fills the buffer; the stores are plain atomics. (warmed up before this is installed)
        let n = unsafe { libc::backtrace(buffer.as_mut_ptr(), buffer.len() as libc::c_int) };
        for (index, frame) in buffer.iter().take(n.max(0) as usize).enumerate() {
            SAMPLED_FRAMES[index].store(*frame as usize, Ordering::Relaxed);
        }
        SAMPLED_COUNT.store(n, Ordering::Release);
        unsafe { *errno_ptr() = kept };
    }

    fn install_handler() {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            let mut warm = [std::ptr::null_mut::<std::ffi::c_void>(); 4];
            // SAFETY: loads the unwinder now, not inside the signal handler.
            unsafe { libc::backtrace(warm.as_mut_ptr(), 4) };
            // SAFETY: a plain handler installed for SIGPROF; the action is fully set.
            unsafe {
                let mut action: libc::sigaction = std::mem::zeroed();
                action.sa_sigaction = on_sample_signal as *const () as usize;
                action.sa_flags = libc::SA_RESTART;
                libc::sigemptyset(&mut action.sa_mask);
                libc::sigaction(libc::SIGPROF, &action, std::ptr::null_mut());
            }
        });
    }

    fn sample_once(thread: libc::pthread_t) -> Vec<usize> {
        SAMPLED_COUNT.store(-1, Ordering::Relaxed);
        // SAFETY: SIGPROF to a live thread runs the recording handler there.
        if unsafe { libc::pthread_kill(thread, libc::SIGPROF) } != 0 {
            return Vec::new();
        }
        for _ in 0..100 {
            if SAMPLED_COUNT.load(Ordering::Acquire) >= 0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let n = SAMPLED_COUNT.load(Ordering::Acquire);
        if n <= 2 {
            return Vec::new();
        }
        // (the handler and the signal trampoline first, as in the C++)
        (2..n as usize).map(|index| SAMPLED_FRAMES[index].load(Ordering::Relaxed)).collect()
    }

    /// Samples `thread` (a `pthread_t`, captured on that thread) with SIGPROF + backtrace.
    pub struct SignalStackSampler {
        thread: libc::pthread_t,
    }

    impl SignalStackSampler {
        pub fn for_thread(thread: libc::pthread_t) -> Self {
            install_handler();
            Self { thread }
        }

        /// This thread (call it on the UI thread, sample it from the watch thread).
        pub fn for_current_thread() -> Self {
            Self::for_thread(unsafe { libc::pthread_self() })
        }
    }

    impl crate::crash_handlers::StackSampler for SignalStackSampler {
        fn sample(&self) -> String {
            // Round 190oy's retry: a sample shorter than 3 frames is taken again, keeping the longest.
            let mut frames = sample_once(self.thread);
            for _ in 0..5 {
                if frames.len() >= 3 {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
                let again = sample_once(self.thread);
                if again.len() > frames.len() {
                    frames = again;
                }
            }
            format_frames(&frames)
        }
    }
}

#[cfg(unix)]
pub use sampler::SignalStackSampler;

#[cfg(test)]
pub(crate) fn temp_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("lynx-crash-os-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crash_handlers::{HangState, HangTick, NoStackSampler, StackSampler};
    use std::collections::HashMap;
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

    #[test]
    fn runtime_library_names_are_the_system_ones() {
        for path in ["/lib/libc.so.6", "libc.so", "/usr/lib/libstdc++.so.6", "ld-linux-x86-64.so.2", "/System/Library/libsystem_kernel.dylib", "libobjc.A.dylib", "/x/libmvec.so.1"] {
            assert!(is_runtime_library_name(path), "{path}");
        }
        for path in ["/plugins/foo.vst3", "mylibc.so", "libcfoo", "/opt/LYNX", "libSystemx"] {
            // libSystemx: the C++ prefix "libSystem" matches, so this one is runtime too
            if path == "libSystemx" {
                assert!(is_runtime_library_name(path));
            } else {
                assert!(!is_runtime_library_name(path), "{path}");
            }
        }
        assert!(!is_runtime_library_name(""));
    }

    #[test]
    fn only_kernel_raised_faults_are_synchronous() {
        assert!(synchronous_fault(1, false));
        assert!(synchronous_fault(0x80, false)); // SI_KERNEL on Linux
        assert!(!synchronous_fault(0, false)); // SI_USER
        assert!(!synchronous_fault(-6, false)); // SI_TKILL (raise)
        assert!(!synchronous_fault(-3, false)); // SI_QUEUE
        assert!(synchronous_fault(0xFFFF, true));
        assert!(!synchronous_fault(0x1_0000, true)); // macOS SI_USER range starts here
        assert!(!synchronous_fault(0x10001, true));
        assert!(synchronous_fault(0x10001, false));
        assert!(in_forked_copy(100, 101));
        assert!(!in_forked_copy(100, 100));
        assert!(!in_forked_copy(0, 101));
    }

    struct Modules {
        ranges: Vec<(usize, usize, usize)>,
        system: Vec<usize>,
        lynx: usize,
        names: Vec<&'static str>,
    }

    impl Modules {
        fn sample() -> Self {
            Self { ranges: vec![(0x1000, 0x2000, 0), (0x2000, 0x3000, 1), (0x3000, 0x4000, 2)], system: vec![0], lynx: 2, names: vec!["libc.so", "/p/foo.vst3", "LYNX"] }
        }
    }

    impl ModuleTable for Modules {
        fn module_of(&self, address: usize) -> Option<ModuleId> {
            self.ranges.iter().find(|(s, e, _)| (*s..*e).contains(&address)).map(|(_, _, m)| ModuleId(*m))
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
    fn fault_ownership_follows_the_first_telling_frame() {
        let m = Modules::sample();
        assert_eq!(owner_of(0x1100, &m), Owner::Runtime);
        assert_eq!(owner_of(0x2100, &m), Owner::Other);
        assert_eq!(owner_of(0x3100, &m), Owner::Lynx);
        assert_eq!(owner_of(0x9999, &m), Owner::Unknown);
        // pc in the walk: libc frames are skipped to the plugin
        assert!(fault_is_plugins(0x1100, 0, &[0x1100, 0x2100, 0x3100], &m));
        // pc-1 matches a return address in the walk
        assert!(fault_is_plugins(0x2101, 0, &[0x2100, 0x3100], &m));
        // pc-1 in the runtime: the walk goes on to the plugin
        assert!(fault_is_plugins(0x1101, 0, &[0x1100, 0x2100], &m));
        // pc-1 in LYNX's module decides against before the plugin is reached
        assert!(!fault_is_plugins(0x3101, 0, &[0x3100, 0x2100], &m));
        // an exact pc match at a later index starts there too
        assert!(fault_is_plugins(0x2100, 0, &[0x1100, 0x2100], &m));
        // LYNX's frame decides against before the plugin is reached
        assert!(!fault_is_plugins(0x1100, 0, &[0x1100, 0x3100, 0x2100], &m));
        // pc not in the walk, unknown module: the caller from the registers decides
        assert!(fault_is_plugins(0x9999, 0x2100, &[0x1100], &m));
        assert!(!fault_is_plugins(0x9999, 0x3100, &[0x1100], &m));
        // pc not in the walk, runtime module: caller decides the same way
        assert!(fault_is_plugins(0x1100, 0x2100, &[0x1200], &m));
        // pc in a plugin module but not in the walk: the plugin's fault at once
        assert!(fault_is_plugins(0x2100, 0x3100, &[0x1200], &m));
        // pc in LYNX's module: never a plugin's, whatever the caller is
        assert!(!fault_is_plugins(0x3100, 0x2100, &[0x1200], &m));
        // only runtime frames and a zero caller: cannot tell
        assert!(!fault_is_plugins(0x1100, 0, &[0x1100, 0x1200], &m));
        assert!(!fault_is_plugins(0, 0, &[0x2100], &m));
    }

    #[test]
    fn pass_on_decisions_match_the_previous_handler() {
        let siginfo = PreviousAction { flags: 0x4, handler: 0x1000, sigaction: 0x2000 };
        assert_eq!(pass_decision(&siginfo, true, 0x4), PassOn::CallPreviousSiginfo);
        // SA_SIGINFO set but no handler address: falls through to the plain handler
        let plain = PreviousAction { flags: 0x4, handler: 0x1000, sigaction: 0 };
        assert_eq!(pass_decision(&plain, true, 0x4), PassOn::CallPreviousHandler);
        let ignored = PreviousAction { handler: SIG_IGN, ..Default::default() };
        assert_eq!(pass_decision(&ignored, false, 0x4), PassOn::Ignore);
        assert_eq!(pass_decision(&ignored, true, 0x4), PassOn::DefaultAndReturn);
        let default = PreviousAction::default();
        assert_eq!(pass_decision(&default, true, 0x4), PassOn::DefaultAndReturn);
        assert_eq!(pass_decision(&default, false, 0x4), PassOn::DefaultAndRaise);
    }

    #[test]
    fn forked_child_resets_lynx_handlers_but_keeps_defaults_and_ignores() {
        // the default action stays the default action
        assert!(!forked_child_resets(HandlerDisposition::Default, false));
        assert!(!forked_child_resets(HandlerDisposition::Default, true));
        // an inherited SIG_IGN stays, except SIGPIPE (it would stay ignored through the child's exec)
        assert!(!forked_child_resets(HandlerDisposition::Ignore, false));
        assert!(forked_child_resets(HandlerDisposition::Ignore, true));
        // LYNX's own handlers always go back (SIGSEGV, SIGBUS, SIGILL, SIGFPE, SIGABRT, SIGSYS, SIGTERM, SIGHUP, SIGPIPE)
        for is_sigpipe in [false, true] {
            assert!(forked_child_resets(HandlerDisposition::Caught, is_sigpipe));
        }
    }

    #[test]
    fn installed_handlers_get_the_alternate_stack_and_inherited_ignores_stay() {
        // SA_ONSTACK only where a handler already runs
        assert!(harden_on_stack(HandlerDisposition::Caught));
        assert!(!harden_on_stack(HandlerDisposition::Default));
        assert!(!harden_on_stack(HandlerDisposition::Ignore));
        // SIGTERM / SIGHUP: an inherited SIG_IGN is kept, everything else is replaced
        assert!(end_signal_installed(HandlerDisposition::Default));
        assert!(end_signal_installed(HandlerDisposition::Caught));
        assert!(!end_signal_installed(HandlerDisposition::Ignore));
        // SIGPIPE: default and ignored are replaced, another handler is not
        assert!(replaces_broken_pipe(HandlerDisposition::Default));
        assert!(replaces_broken_pipe(HandlerDisposition::Ignore));
        assert!(!replaces_broken_pipe(HandlerDisposition::Caught));
    }

    #[test]
    fn end_signal_writes_to_the_pipe_only_in_the_owner_process() {
        assert_eq!(end_signal_action(false, true), EndSignalAction::WriteToPipe);
        assert_eq!(end_signal_action(false, false), EndSignalAction::Nothing);
        // a plugin's forked copy ends as it would have without LYNX, pipe or not
        assert_eq!(end_signal_action(true, true), EndSignalAction::DefaultAction);
        assert_eq!(end_signal_action(true, false), EndSignalAction::DefaultAction);
    }

    #[test]
    fn narrow_converts_utf16_up_to_the_nul() {
        // WideCharToMultiByte (-1) counts the NUL: nothing before it, nothing out
        assert_eq!(narrow(&[]), "");
        assert_eq!(narrow(&[0]), "");
        assert_eq!(narrow(&[0x61, 0x62, 0x63, 0]), "abc");
        // everything after the NUL is not part of the string
        assert_eq!(narrow(&[0x61, 0, 0x62]), "a");
        // 2-byte UTF-8 and a surrogate pair (4-byte)
        assert_eq!(narrow(&[0xE9, 0]), "\u{e9}");
        assert_eq!(narrow(&[0xD83D, 0xDE00, 0]), "\u{1F600}");
        // a lone surrogate is replaced, as without WC_ERR_INVALID_CHARS
        assert_eq!(narrow(&[0xD83D, 0x61, 0]), "\u{FFFD}a");
        assert_eq!(narrow(&[0xDE00, 0]), "\u{FFFD}");
    }

    #[test]
    fn own_module_exports_are_not_named_but_other_modules_symbols_are() {
        // LYNX.exe without its PDB: the nearest export is not the function
        assert!(!keep_symbol(true, Some(ModuleSymbolType::Export)));
        assert!(!keep_symbol(true, Some(ModuleSymbolType::NoSymbols)));
        // SymGetModuleInfoW64 failed: as unknown as no symbols
        assert!(!keep_symbol(true, None));
        // a PDB symbol of LYNX's own
        assert!(keep_symbol(true, Some(ModuleSymbolType::Other)));
        // every other module keeps whatever it found
        for symbol_type in [None, Some(ModuleSymbolType::Export), Some(ModuleSymbolType::NoSymbols), Some(ModuleSymbolType::Other)] {
            assert!(keep_symbol(false, symbol_type), "{symbol_type:?}");
        }
    }

    #[test]
    fn symbol_text_is_the_name_and_the_hex_offset() {
        assert_eq!(symbol_text("main", 0), "main + 0x0");
        assert_eq!(symbol_text("py_tpbase", 0x18a9), "py_tpbase + 0x18a9");
        assert_eq!(symbol_text("run", 0xffff_ffff), "run + 0xffffffff");
    }

    #[test]
    fn describe_address_names_the_module_and_only_unix_adds_the_symbol() {
        // no backtrace library at all
        assert_eq!(describe_address(Some(("foo", 0x1000)), Some("run"), 0x1010, AddressLookup::NoLookup), "");
        // no module: the bare address
        assert_eq!(describe_address(None, Some("run"), 0x1234, AddressLookup::DbgHelp), "0x1234");
        assert_eq!(describe_address(None, None, 0x1234, AddressLookup::Dladdr), "0x1234");
        // Windows: module + offset, the symbol is left to formatFrames
        assert_eq!(describe_address(Some((r"C:\LYNX\lynx.exe", 0x1000)), Some("run"), 0x1010, AddressLookup::DbgHelp), "lynx.exe+0x10");
        // Unix: the same, plus the symbol dladdr gave
        assert_eq!(describe_address(Some(("/lib/libc.so.6", 0x7000)), None, 0x7105, AddressLookup::Dladdr), "libc.so.6+0x105");
        assert_eq!(
            describe_address(Some(("/lib/libc.so.6", 0x7000)), Some("memcpy"), 0x7105, AddressLookup::Dladdr),
            "libc.so.6+0x105  (memcpy)"
        );
    }

    struct RecordingInstaller {
        installed: std::sync::Mutex<Vec<i32>>,
        by_signal: HashMap<i32, PreviousAction>,
    }

    impl SignalInstaller for RecordingInstaller {
        fn install_siginfo(&self, signal: i32, _handler: SiginfoHandler) -> PreviousAction {
            self.installed.lock().unwrap().push(signal);
            self.by_signal.get(&signal).copied().unwrap_or_default()
        }
    }

    extern "C" fn dummy_handler(_: i32, _: *mut std::ffi::c_void, _: *mut std::ffi::c_void) {}

    #[cfg(unix)]
    #[test]
    fn installing_the_guard_requests_the_four_fault_signals_in_order() {
        let fake = RecordingInstaller { installed: Default::default(), by_signal: HashMap::new() };
        let previous = install_guard_signals(&fake, &guarded_signals(), dummy_handler);
        assert_eq!(*fake.installed.lock().unwrap(), guarded_signals().to_vec());
        assert_eq!(previous.len(), 4);
    }

    #[test]
    fn frame_text_names_module_offset_and_symbol() {
        assert_eq!(frame_text(None, 0, None, 0x1234), "0x1234");
        assert_eq!(frame_text(Some("/lib/libc.so.6"), 0x7000, Some("memcpy"), 0x7105), "libc.so.6+0x105  (memcpy)");
        assert_eq!(frame_text(Some("foo.vst3"), 0x2000, None, 0x2000), "foo.vst3+0x0");
        assert_eq!(frame_text(Some("/a/b.so"), 0x9000, None, 0x8000), "b.so+0xfffffffffffff000");
        // a Windows module path: only the file name (either separator)
        assert_eq!(frame_text(Some(r"C:\Program Files\LYNX\lynx.exe"), 0x1000, None, 0x1010), "lynx.exe+0x10");
        assert_eq!(frame_text(Some(r"C:/LYNX/plug/foo.vst3"), 0x2000, Some("run"), 0x2004), "foo.vst3+0x4  (run)");
    }

    struct FakeWalk {
        rip: u64,
        rsp: u64,
        stack: HashMap<u64, u64>,
        unwind_info: Vec<u64>,
        unwound: Vec<(u64, u64)>,
        modules: Vec<(u64, u64, u64)>,
    }

    impl FakeWalk {
        fn new() -> Self {
            Self { rip: 0, rsp: 0x1800, stack: HashMap::new(), unwind_info: Vec::new(), unwound: Vec::new(), modules: Vec::new() }
        }
    }

    impl ThreadWalk for FakeWalk {
        fn rip(&self) -> u64 {
            self.rip
        }
        fn rsp(&self) -> u64 {
            self.rsp
        }
        fn set_rip(&mut self, rip: u64) {
            self.rip = rip;
        }
        fn set_rsp(&mut self, rsp: u64) {
            self.rsp = rsp;
        }
        fn stack_word(&self, address: u64) -> Option<u64> {
            self.stack.get(&address).copied()
        }
        fn has_unwind_info(&self, rip: u64) -> bool {
            self.unwind_info.contains(&rip)
        }
        fn unwind(&mut self) {
            if let Some((rip, rsp)) = self.unwound.first().copied() {
                self.unwound.remove(0);
                self.rip = rip;
                self.rsp = rsp;
            }
        }
        fn module_of(&self, address: u64) -> Option<u64> {
            self.modules.iter().find(|(start, end, _)| (*start..*end).contains(&address)).map(|(_, _, base)| *base)
        }
    }

    const STACK_LOW: u64 = 0x1000;
    const STACK_HIGH: u64 = 0x2000;
    const NTDLL: u64 = 0x4000;

    #[test]
    fn the_stack_pointer_must_be_inside_the_thread_stack_and_aligned() {
        assert!(on_own_stack(0x1800, STACK_LOW, STACK_HIGH));
        assert!(on_own_stack(STACK_LOW, STACK_LOW, STACK_HIGH));
        assert!(on_own_stack(STACK_HIGH - 8, STACK_LOW, STACK_HIGH));
        assert!(!on_own_stack(STACK_HIGH - 7, STACK_LOW, STACK_HIGH));
        assert!(!on_own_stack(STACK_HIGH, STACK_LOW, STACK_HIGH));
        assert!(!on_own_stack(STACK_LOW - 8, STACK_LOW, STACK_HIGH));
        assert!(!on_own_stack(0x1804, STACK_LOW, STACK_HIGH));
    }

    #[test]
    fn a_thread_walk_reaches_ntdlls_thread_start_through_leaf_frames() {
        let mut walk = FakeWalk::new();
        walk.rip = 0x3000; // frame 0: no module needed
        walk.stack.insert(0x1800, 0x4000);
        walk.stack.insert(0x1808, 0);
        walk.modules.push((NTDLL, NTDLL + 0x1000, NTDLL));
        // 0x3000 (leaf) -> 0x4000 (leaf) -> 0 (last was ntdll)
        assert!(walks_to_thread_start(&mut walk, STACK_LOW, STACK_HIGH, NTDLL));
    }

    #[test]
    fn a_stack_copy_takes_the_used_part_up_to_the_cap() {
        assert_eq!(stack_copy_length(0, 0x1000), None); // no stack pointer
        assert_eq!(stack_copy_length(0x1000, 0x1000), None); // nothing used
        assert_eq!(stack_copy_length(0x1080, 0x1000), None); // above the base
        assert_eq!(stack_copy_length(0xFF0, 0x1000), Some(0x10));
        let base = MAX_STACK_COPY + 0x1000;
        assert_eq!(stack_copy_length(0x1000, base), Some(MAX_STACK_COPY));
        assert_eq!(stack_copy_length(0xFFF, base), Some(MAX_STACK_COPY));
        assert_eq!(stack_copy_length(0x100, 0x100000), Some(MAX_STACK_COPY));
    }

    #[test]
    fn registers_inside_the_copy_are_moved_onto_it() {
        let (low, high, delta) = (0x1000u64, 0x2000u64, 0x5000i64);
        assert_eq!(rebased_onto_copy(0x1800, low, high, delta), 0x6800);
        assert_eq!(rebased_onto_copy(0x1000, low, high, delta), 0x6000); // low included
        assert_eq!(rebased_onto_copy(0x2000, low, high, delta), 0x2000); // high excluded
        assert_eq!(rebased_onto_copy(0x800, low, high, delta), 0x800);
        assert_eq!(rebased_onto_copy(0x1800, low, high, -0x1000), 0x800);
    }

    #[test]
    fn the_walk_reads_a_word_only_when_the_copy_holds_all_eight_bytes() {
        let (low, high) = (0x1000u64, 0x2000u64);
        assert!(stack_word_in_copy(0x1000, low, high));
        assert!(stack_word_in_copy(0x1FF8, low, high));
        assert!(!stack_word_in_copy(0x1FF9, low, high));
        assert!(!stack_word_in_copy(0xFF8, low, high));
        assert!(!stack_word_in_copy(0x2000, low, high));
    }

    #[test]
    fn a_thread_walk_that_ends_elsewhere_does_not_reach_the_start() {
        let mut walk = FakeWalk::new();
        walk.rip = 0x3000;
        walk.stack.insert(0x1800, 0x9000);
        walk.stack.insert(0x1808, 0);
        walk.modules.push((0x9000, 0xA000, 0x9000)); // not ntdll
        assert!(!walks_to_thread_start(&mut walk, STACK_LOW, STACK_HIGH, NTDLL));
        // a zero return address as the very first frame: nothing walked yet
        let mut first = FakeWalk::new();
        first.rip = 0;
        assert!(!walks_to_thread_start(&mut first, STACK_LOW, STACK_HIGH, NTDLL));
    }

    #[test]
    fn a_thread_walk_stops_on_a_stack_pointer_off_the_stack() {
        let mut low = FakeWalk::new();
        low.rip = 0x3000;
        low.rsp = STACK_LOW - 8;
        assert!(!walks_to_thread_start(&mut low, STACK_LOW, STACK_HIGH, NTDLL));
        let mut high = FakeWalk::new();
        high.rip = 0x3000;
        high.rsp = STACK_HIGH;
        assert!(!walks_to_thread_start(&mut high, STACK_LOW, STACK_HIGH, NTDLL));
        let mut odd = FakeWalk::new();
        odd.rip = 0x3000;
        odd.rsp = 0x1801;
        assert!(!walks_to_thread_start(&mut odd, STACK_LOW, STACK_HIGH, NTDLL));
    }

    #[test]
    fn a_caller_outside_every_module_is_not_code() {
        // frame > 0 with no unwind table and no module: the walk is reading something else than return addresses
        let mut walk = FakeWalk::new();
        walk.rip = 0x3000;
        walk.stack.insert(0x1800, 0x5000); // 0x5000 is in no module
        walk.stack.insert(0x1808, 0);
        assert!(!walks_to_thread_start(&mut walk, STACK_LOW, STACK_HIGH, NTDLL));
    }

    #[test]
    fn a_thread_walk_follows_unwind_info_to_the_start_frame() {
        let mut walk = FakeWalk::new();
        walk.rip = 0x3000;
        walk.unwind_info.push(0x3000);
        walk.unwound.push((0, 0x1800)); // the unwinder ends the walk at rip 0
        walk.modules.push((0x3000, 0x3100, NTDLL)); // the last frame was ntdll's start
        assert!(walks_to_thread_start(&mut walk, STACK_LOW, STACK_HIGH, NTDLL));
        // the same walk, but the last frame is not ntdll's
        let mut other = FakeWalk::new();
        other.rip = 0x3000;
        other.unwind_info.push(0x3000);
        other.unwound.push((0, 0x1800));
        other.modules.push((0x3000, 0x3100, 0x9000));
        assert!(!walks_to_thread_start(&mut other, STACK_LOW, STACK_HIGH, NTDLL));
    }

    #[test]
    fn process_identity_needs_a_live_matching_pid() {
        assert!(!process_running_decision(0, 0, true, 0));
        // no start time recorded: any live process with the pid
        assert!(process_running_decision(42, 0, true, 999));
        assert!(!process_running_decision(42, 0, false, 0));
        // a recorded start time must match (a reused pid is a different process)
        assert!(process_running_decision(42, 7, true, 7));
        assert!(!process_running_decision(42, 7, true, 8));
        assert!(!process_running_decision(42, 7, false, 7));
        #[cfg(unix)]
        {
            assert_eq!(process_start_time(), 0);
            assert!(process_running(std::process::id(), 0));
            let mut child = std::process::Command::new("true").spawn().unwrap();
            let pid = child.id();
            child.wait().unwrap();
            assert!(!process_running(pid, 0));
        }
    }


    struct RecordingSink {
        fired: AtomicU32,
    }

    impl WatchdogSink for RecordingSink {
        fn terminate(&self, code: u32) {
            self.fired.store(code, Ordering::SeqCst);
        }
    }

    #[test]
    fn the_watchdog_thread_fires_after_its_limit() {
        let sink = std::sync::Arc::new(RecordingSink { fired: AtomicU32::new(0) });
        let watchdog = WatchdogThread::spawn(1, sink.clone());
        // (1 s is the clamp's minimum; disarm quickly and re-arm is not the C++ shape, so just wait it out)
        watchdog.arm(0xC000_0005);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while sink.fired.load(Ordering::SeqCst) == 0 && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(sink.fired.load(Ordering::SeqCst), 0xC000_0005);
        watchdog.stop();
    }

    #[test]
    fn the_hang_watch_thread_writes_a_sample_file() {
        let dir = temp_dir("hang-thread");
        let watch = HangWatchThread::start(dir.clone(), 40, std::sync::Arc::new(NoStackSampler));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let mut file = None;
        while std::time::Instant::now() < deadline {
            if let Ok(entries) = std::fs::read_dir(&dir) {
                file = entries.flatten().map(|e| e.path()).find(|p| p.extension().map(|x| x == "txt").unwrap_or(false));
                if file.is_some() {
                    break;
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        watch.heartbeat();
        watch.stop();
        let file = file.expect("a hang sample file");
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("LYNX UI thread not responding for"), "{text}");
        assert!(text.contains("(no stack on this system)"), "{text}");
        let _ = std::fs::remove_dir_all(&dir);
        // the pure state machine behind it still decides as before
        let mut state = HangState::new(2000);
        assert_eq!(state.tick(100, 0, "t", Path::new("/tmp/h")), HangTick::Nothing);
    }

    #[cfg(unix)]
    #[test]
    fn dladdr_names_own_and_system_modules() {
        let modules = DladdrModuleTable::new();
        let own = anchor as *const () as usize;
        let module = modules.module_of(own).expect("a module for this code");
        assert!(modules.is_lynx_executable(module));
        let name = modules.name(module).unwrap_or_default();
        assert!(!name.is_empty());
        let info = dladdr_info(anchor as *const () as usize).unwrap();
        assert_eq!(info.base, module.0);
        assert!(info.file.contains("lynx_platform_b") || info.file.contains("lynx-platform-b") || modules.is_lynx_executable(module));
        // the C library's modules read as system modules
        let frames = BacktraceFrames.walk(8);
        assert!(frames.len() >= 2);
        assert!(frames.iter().any(|&frame| modules.module_of(frame).map(|m| modules.is_lynx_executable(m)).unwrap_or(false)));
    }

    #[cfg(unix)]
    #[test]
    fn the_fault_guard_catches_a_plugin_fault_and_a_panic() {
        use crate::crash_handlers::CPP_EXCEPTION_CODE;
        // no LYNX image of our own: every non-system module is "the plugin's"
        let modules: &'static DladdrModuleTable = Box::leak(Box::new(DladdrModuleTable::without_own_image()));
        let _ = install_fault_guard(modules);
        // a faulting call in a non-system module jumps back with the signal code
        let code = run_guarded(|| {
            let target = std::hint::black_box(0x1000usize) as *mut u8;
            // SAFETY: deliberately faulting, inside the guard, to prove it jumps back.
            unsafe { std::ptr::write_volatile(target, 1) };
        });
        assert_eq!(code, SIGNAL_CODE_BASE | libc::SIGSEGV as u32);
        // a panic becomes the C++ exception code, as catch(...) does
        assert_eq!(run_guarded(|| panic!("plugin threw")), CPP_EXCEPTION_CODE);
        // and the guard is reusable afterwards
        assert_eq!(run_guarded(|| {}), 0);
    }

    #[cfg(unix)]
    #[test]
    fn the_signal_sampler_reads_a_sleeping_thread() {
        let (tx, rx) = std::sync::mpsc::channel::<usize>();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let thread = std::thread::spawn(move || {
            tx.send(unsafe { libc::pthread_self() } as usize).unwrap();
            let _ = release_rx.recv();
            std::thread::sleep(std::time::Duration::from_millis(400));
        });
        let target = rx.recv().unwrap();
        let _alive = AtomicBool::new(true);
        let sampler = SignalStackSampler::for_thread(target as libc::pthread_t);
        let text = sampler.sample();
        let _ = release_tx.send(());
        let _ = thread.join();
        assert!(!text.is_empty(), "expected sampled frames");
        assert!(text.contains('+'), "frames name a module: {text}");
    }

    #[test]
    fn stack_sampler_trait_is_object_safe() {
        let sampler: std::sync::Arc<dyn StackSampler> = std::sync::Arc::new(NoStackSampler);
        assert_eq!(sampler.sample(), "");
    }

    #[test]
    fn aarch64_fallback_trigger_and_pac_strip_match_round_190oy() {
        // `n < 5 && context != nullptr`: fewer than 3 frames beyond handler + trampoline
        assert!(aarch64_fallback_applies(4, true));
        assert!(aarch64_fallback_applies(-1, true));
        assert!(!aarch64_fallback_applies(5, true));
        assert!(!aarch64_fallback_applies(4, false));
        assert_eq!(strip_pac(0xAAAA_0000_1234_5678), 0x1234_5678);
        assert_eq!(strip_pac(0x0000_FFFF_FFFF_FFFF), 0xFFFF_FFFF_FFFF);
        assert_eq!(strip_pac(0), 0);
    }

    #[test]
    fn aarch64_vdso_walk_completes_the_chain_from_the_registers() {
        // stack grows down: sp=0x9000, records at 0x9100 -> 0x9200 -> 0x9100 (a cycle stop),
        // top unknown (0), so the default sp + 1 MiB bounds the walk
        let records = |fp: u64| match fp {
            0x9100 => Some((0x9200, 0xAAAA_0000_0000_4000)), // PAC-signed return, stripped
            0x9200 => Some((0x9300, 0x5000)),
            0x9300 => Some((0x9100, 0x6000)), // next fp is not above the last: walk stops after this
            _ => None,
        };
        let frames = aarch64_vdso_frames(0x8000, 0xBBBB_0000_0000_4100, 0x9000, 0x9100, 0, records);
        assert_eq!(frames, vec![0x8000, 0x4100, 0x4000, 0x5000, 0x6000]);
        // no link register: the first record's return is kept unconditionally (the `n == 3` case),
        // even when it equals pc
        let frames = aarch64_vdso_frames(0x4000, 0, 0x9000, 0x9100, 0, |fp| match fp {
            0x9100 => Some((0x9200, 0x4000)),
            _ => None,
        });
        assert_eq!(frames, vec![0x4000, 0x4000]);
        // a return equal to the link register is not duplicated
        let frames = aarch64_vdso_frames(0x8000, 0x4100, 0x9000, 0x9100, 0, |fp| match fp {
            0x9100 => Some((0x9200, 0x4100)),
            0x9200 => Some((0x9300, 0x7000)),
            _ => None,
        });
        assert_eq!(frames, vec![0x8000, 0x4100, 0x7000]);
    }

    #[test]
    fn aarch64_vdso_walk_stops_at_stack_bounds_and_bad_records() {
        // fp below sp (not above the last): only pc and lr survive
        let frames = aarch64_vdso_frames(0x8000, 0x4100, 0x9000, 0x8FF0, 0x10000, |_| Some((0x9999, 0x5000)));
        assert_eq!(frames, vec![0x8000, 0x4100]);
        // fp at sp - 1's successor is accepted (the interrupted function's record can sit at sp)
        let frames = aarch64_vdso_frames(0x8000, 0, 0x9000, 0x9000, 0x10000, |_| Some((0x9100, 0x5000)));
        assert_eq!(frames, vec![0x8000, 0x5000]);
        // unaligned fp: no record is read
        let frames = aarch64_vdso_frames(0x8000, 0, 0x9000, 0x9104, 0x10000, |_| panic!("must not read"));
        assert_eq!(frames, vec![0x8000]);
        // fp + 16 past the stack top: no record is read
        let frames = aarch64_vdso_frames(0x8000, 0, 0x9000, 0xFFF0, 0xFFFF, |_| panic!("must not read"));
        assert_eq!(frames, vec![0x8000]);
        // fp + 16 exactly at the top: the record is read
        let frames = aarch64_vdso_frames(0x8000, 0, 0x9000, 0xFFF0, 0x10000, |fp| {
            assert_eq!(fp, 0xFFF0);
            Some((0, 0x5000))
        });
        assert_eq!(frames, vec![0x8000, 0x5000]);
        // a zero return address ends the walk, an unreadable record ends it too
        let frames = aarch64_vdso_frames(0x8000, 0, 0x9000, 0x9100, 0x10000, |_| Some((0x9200, 0)));
        assert_eq!(frames, vec![0x8000]);
        let frames = aarch64_vdso_frames(0x8000, 0, 0x9000, 0x9100, 0x10000, |_| None);
        assert_eq!(frames, vec![0x8000]);
    }
}

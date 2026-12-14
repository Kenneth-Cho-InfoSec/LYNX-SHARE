//! Port of `src/engine/PowerHints.h` (implemented in `AudioEngine.cpp`): what LYNX tells the OS around long jobs
//! (rollup 0.1.28, REA round 190hb actions 3 and 4, FL Studio's own rules):
//!
//! - an export or a recording keeps the PC awake (`SetThreadExecutionState (ES_CONTINUOUS |
//!   ES_SYSTEM_REQUIRED)`, released afterwards; the state is the calling thread's, so a [`KeepAwake`] ends on
//!   the thread that made it);
//! - an offline render runs below normal priority (FL's export threads: `BELOW_NORMAL`), so the desktop stays
//!   usable;
//! - at start, the desktop compositor gets MMCSS scheduling (`DwmEnableMMCSS (TRUE)`, FL's "Init DWM";
//!   `LYNX_DWM_MMCSS=0` leaves it off).
//!
//! Everything does nothing outside Windows, as in the C++. The OS calls are behind [`PowerBackend`]
//! ([`SystemPower`] is the real one; the tests use a fake). The free functions mirror the C++ calls the
//! engine and the exporter make; the `*_with` forms take the backend explicitly.

/// `ES_CONTINUOUS`: the state is kept until the state is changed again.
pub const ES_CONTINUOUS: u32 = 0x8000_0000;
/// `ES_SYSTEM_REQUIRED`: the system is not allowed to sleep.
pub const ES_SYSTEM_REQUIRED: u32 = 0x0000_0001;
/// `THREAD_PRIORITY_ERROR_RETURN`: `GetThreadPriority`'s failure value.
pub const THREAD_PRIORITY_ERROR_RETURN: i32 = i32::MAX;
/// `THREAD_PRIORITY_BELOW_NORMAL`.
pub const THREAD_PRIORITY_BELOW_NORMAL: i32 = -1;
/// `THREAD_PRIORITY_NORMAL`.
pub const THREAD_PRIORITY_NORMAL: i32 = 0;

/// The OS calls, behind a trait so the laws below are testable off Windows.
pub trait PowerBackend: Send {
    /// `SetThreadExecutionState`: applies `state`, returns the thread's previous state.
    fn set_thread_execution_state(&self, state: u32) -> u32;
    /// `GetThreadPriority (GetCurrentThread())`.
    fn get_thread_priority(&self) -> i32;
    /// `SetThreadPriority (GetCurrentThread(), priority)`.
    fn set_thread_priority(&self, priority: i32);
    /// `DwmEnableMMCSS (TRUE)` from `dwmapi.dll` when it (and the export) is found.
    fn enable_compositor_mmcss(&self);
}

/// Keeps the PC awake; returns the thread's previous state.
pub fn keep_awake_begin_with(backend: &dyn PowerBackend) -> u32 {
    backend.set_thread_execution_state(ES_CONTINUOUS | ES_SYSTEM_REQUIRED)
}

/// Restores the state before [`keep_awake_begin_with`], or plain `ES_CONTINUOUS` when there was none
/// (the system may sleep again).
pub fn keep_awake_end_with(backend: &dyn PowerBackend, previous: u32) {
    backend.set_thread_execution_state(if previous != 0 { previous } else { ES_CONTINUOUS });
}

/// Drops the calling thread to below normal priority; returns the previous priority
/// (`THREAD_PRIORITY_NORMAL` when reading it failed).
pub fn lower_current_thread_with(backend: &dyn PowerBackend) -> i32 {
    let before = backend.get_thread_priority();
    backend.set_thread_priority(THREAD_PRIORITY_BELOW_NORMAL);
    if before == THREAD_PRIORITY_ERROR_RETURN { THREAD_PRIORITY_NORMAL } else { before }
}

/// Restores the priority [`lower_current_thread_with`] returned.
pub fn restore_current_thread_with(backend: &dyn PowerBackend, previous: i32) {
    backend.set_thread_priority(previous);
}

/// A worker of an offline engine (`WorkerPool`'s thread start): lower, previous discarded.
pub fn lower_worker_thread_with(backend: &dyn PowerBackend) {
    let _ = lower_current_thread_with(backend);
}

/// `LYNX_DWM_MMCSS=0` leaves the compositor MMCSS hint off; anything else (unset, empty) leaves it on.
pub fn compositor_mmcss_enabled(env_value: Option<&str>) -> bool {
    env_value != Some("0")
}

/// Enables the compositor MMCSS scheduling unless `env_value` is `"0"`.
pub fn enable_compositor_mmcss_with(backend: &dyn PowerBackend, env_value: Option<&str>) {
    if compositor_mmcss_enabled(env_value) {
        backend.enable_compositor_mmcss();
    }
}

/// RAII keep-awake (the C++ `powerhints::KeepAwake`): on drop the previous execution state is restored.
pub struct KeepAwake<'a> {
    backend: &'a dyn PowerBackend,
    /// The thread's state before [`KeepAwake::new`] (what the drop restores).
    pub previous: u32,
}

impl<'a> KeepAwake<'a> {
    pub fn new(backend: &'a dyn PowerBackend) -> Self {
        Self { backend, previous: keep_awake_begin_with(backend) }
    }
}

impl Drop for KeepAwake<'_> {
    fn drop(&mut self) {
        keep_awake_end_with(self.backend, self.previous);
    }
}

/// RAII below-normal priority (the C++ `powerhints::BelowNormalPriority`).
pub struct BelowNormalPriority<'a> {
    backend: &'a dyn PowerBackend,
    /// The thread's priority before [`BelowNormalPriority::new`] (what the drop restores).
    pub previous: i32,
}

impl<'a> BelowNormalPriority<'a> {
    pub fn new(backend: &'a dyn PowerBackend) -> Self {
        Self { backend, previous: lower_current_thread_with(backend) }
    }
}

impl Drop for BelowNormalPriority<'_> {
    fn drop(&mut self) {
        restore_current_thread_with(self.backend, self.previous);
    }
}

/// The real backend: the Win32 calls on Windows, nothing (the C++ `#else` branches) elsewhere.
pub struct SystemPower;

impl PowerBackend for SystemPower {
    fn set_thread_execution_state(&self, state: u32) -> u32 {
        #[cfg(windows)]
        {
            sys::set_thread_execution_state(state)
        }
        #[cfg(not(windows))]
        {
            let _ = state;
            0
        }
    }

    fn get_thread_priority(&self) -> i32 {
        #[cfg(windows)]
        {
            sys::get_thread_priority()
        }
        #[cfg(not(windows))]
        {
            THREAD_PRIORITY_NORMAL
        }
    }

    fn set_thread_priority(&self, priority: i32) {
        #[cfg(windows)]
        {
            sys::set_thread_priority(priority);
        }
        #[cfg(not(windows))]
        {
            let _ = priority;
        }
    }

    fn enable_compositor_mmcss(&self) {
        #[cfg(windows)]
        {
            sys::enable_compositor_mmcss();
        }
    }
}

/// The process-wide system backend the free functions use, as the C++ calls do.
pub static SYSTEM_POWER: SystemPower = SystemPower;

/// `powerhints::keepAwakeBegin()` on [`SYSTEM_POWER`].
pub fn keep_awake_begin() -> u32 {
    keep_awake_begin_with(&SYSTEM_POWER)
}

/// `powerhints::keepAwakeEnd(previous)` on [`SYSTEM_POWER`].
pub fn keep_awake_end(previous: u32) {
    keep_awake_end_with(&SYSTEM_POWER, previous);
}

/// `powerhints::lowerCurrentThread()` on [`SYSTEM_POWER`].
pub fn lower_current_thread() -> i32 {
    lower_current_thread_with(&SYSTEM_POWER)
}

/// `powerhints::restoreCurrentThread(previous)` on [`SYSTEM_POWER`].
pub fn restore_current_thread(previous: i32) {
    restore_current_thread_with(&SYSTEM_POWER, previous);
}

/// `powerhints::lowerWorkerThread()` on [`SYSTEM_POWER`]: a worker of an offline engine.
pub fn lower_worker_thread() {
    lower_worker_thread_with(&SYSTEM_POWER);
}

/// `powerhints::enableCompositorMmcss()` on [`SYSTEM_POWER`], honouring `LYNX_DWM_MMCSS=0`.
pub fn enable_compositor_mmcss() {
    enable_compositor_mmcss_with(&SYSTEM_POWER, std::env::var("LYNX_DWM_MMCSS").ok().as_deref());
}

// Windows calls only: the C++ does them through kernel32 / dwmapi with no library to link against
// (LoadLibraryW + GetProcAddress, and the dwmapi handle is deliberately not freed, as in the C++).
#[cfg(windows)]
mod sys {
    use std::ffi::c_void;

    unsafe extern "system" {
        fn SetThreadExecutionState(state: u32) -> u32;
        fn GetCurrentThread() -> *mut c_void;
        fn GetThreadPriority(thread: *mut c_void) -> i32;
        fn SetThreadPriority(thread: *mut c_void, priority: i32) -> i32;
        fn LoadLibraryW(name: *const u16) -> *mut c_void;
        fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
    }

    pub fn set_thread_execution_state(state: u32) -> u32 {
        // SAFETY: SetThreadExecutionState only reads/writes the calling thread's execution state.
        unsafe { SetThreadExecutionState(state) }
    }

    pub fn get_thread_priority() -> i32 {
        // SAFETY: the pseudo-handle of the current thread needs no closing.
        unsafe { GetThreadPriority(GetCurrentThread()) }
    }

    pub fn set_thread_priority(priority: i32) {
        // SAFETY: same pseudo-handle; the result (success) is not needed, as for the C++ call.
        unsafe {
            let _ = SetThreadPriority(GetCurrentThread(), priority);
        }
    }

    pub fn enable_compositor_mmcss() {
        let dll: Vec<u16> = "dwmapi.dll\0".encode_utf16().collect();
        const PROC: &[u8] = b"DwmEnableMMCSS\0";
        // SAFETY: the names are NUL-terminated and live for the call; the export is
        // `HRESULT WINAPI DwmEnableMMCSS(BOOL)`, called once with TRUE as in the C++.
        unsafe {
            let dwm = LoadLibraryW(dll.as_ptr());
            if !dwm.is_null() {
                let addr = GetProcAddress(dwm, PROC.as_ptr());
                if !addr.is_null() {
                    let enable: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(addr);
                    let _ = enable(1);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    /// A fake thread: the execution state and priority [`SystemPower`] would hold, plus the call log.
    struct Fake {
        state: Cell<u32>,
        priority: Cell<i32>,
        set_states: RefCell<Vec<u32>>,
        set_priorities: RefCell<Vec<i32>>,
        mmcss_calls: Cell<usize>,
    }

    impl Fake {
        fn new(state: u32, priority: i32) -> Self {
            Self {
                state: Cell::new(state),
                priority: Cell::new(priority),
                set_states: RefCell::new(Vec::new()),
                set_priorities: RefCell::new(Vec::new()),
                mmcss_calls: Cell::new(0),
            }
        }
    }

    impl PowerBackend for Fake {
        fn set_thread_execution_state(&self, state: u32) -> u32 {
            self.set_states.borrow_mut().push(state);
            let previous = self.state.get();
            self.state.set(state);
            previous
        }

        fn get_thread_priority(&self) -> i32 {
            self.priority.get()
        }

        fn set_thread_priority(&self, priority: i32) {
            self.set_priorities.borrow_mut().push(priority);
            self.priority.set(priority);
        }

        fn enable_compositor_mmcss(&self) {
            self.mmcss_calls.set(self.mmcss_calls.get() + 1);
        }
    }

    #[test]
    fn keep_awake_begin_sets_continuous_and_system_required_and_returns_previous() {
        let fake = Fake::new(0x8000_0001, THREAD_PRIORITY_NORMAL);
        assert_eq!(keep_awake_begin_with(&fake), 0x8000_0001);
        assert_eq!(*fake.set_states.borrow(), [ES_CONTINUOUS | ES_SYSTEM_REQUIRED]);
    }

    #[test]
    fn keep_awake_end_restores_previous_or_plain_continuous_when_there_was_none() {
        let fake = Fake::new(ES_CONTINUOUS | ES_SYSTEM_REQUIRED, THREAD_PRIORITY_NORMAL);
        keep_awake_end_with(&fake, 0x8000_0003);
        keep_awake_end_with(&fake, 0);
        assert_eq!(*fake.set_states.borrow(), [0x8000_0003, ES_CONTINUOUS]);
    }

    #[test]
    fn lower_current_thread_reports_previous_and_maps_read_failure_to_normal() {
        let fake = Fake::new(0, 2);
        assert_eq!(lower_current_thread_with(&fake), 2);
        assert_eq!(fake.priority.get(), THREAD_PRIORITY_BELOW_NORMAL);

        let broken = Fake::new(0, THREAD_PRIORITY_ERROR_RETURN);
        assert_eq!(lower_current_thread_with(&broken), THREAD_PRIORITY_NORMAL);
        assert_eq!(broken.priority.get(), THREAD_PRIORITY_BELOW_NORMAL);
        assert_eq!(*broken.set_priorities.borrow(), [THREAD_PRIORITY_BELOW_NORMAL]);
    }

    #[test]
    fn restore_and_worker_thread_use_the_given_priority() {
        let fake = Fake::new(0, THREAD_PRIORITY_BELOW_NORMAL);
        restore_current_thread_with(&fake, 1);
        assert_eq!(fake.priority.get(), 1);
        lower_worker_thread_with(&fake);
        assert_eq!(fake.priority.get(), THREAD_PRIORITY_BELOW_NORMAL);
        assert_eq!(*fake.set_priorities.borrow(), [1, THREAD_PRIORITY_BELOW_NORMAL]);
    }

    #[test]
    fn nested_keep_awake_guards_unwind_to_plain_continuous() {
        let fake = Fake::new(0, THREAD_PRIORITY_NORMAL);
        {
            let outer = KeepAwake::new(&fake);
            assert_eq!(outer.previous, 0);
            {
                let inner = KeepAwake::new(&fake);
                assert_eq!(inner.previous, ES_CONTINUOUS | ES_SYSTEM_REQUIRED);
            }
            assert_eq!(fake.state.get(), ES_CONTINUOUS | ES_SYSTEM_REQUIRED);
        }
        assert_eq!(fake.state.get(), ES_CONTINUOUS);
        assert_eq!(
            *fake.set_states.borrow(),
            [ES_CONTINUOUS | ES_SYSTEM_REQUIRED, ES_CONTINUOUS | ES_SYSTEM_REQUIRED,
             ES_CONTINUOUS | ES_SYSTEM_REQUIRED, ES_CONTINUOUS]
        );
    }

    #[test]
    fn below_normal_guard_restores_the_priority_it_found() {
        let fake = Fake::new(0, 1);
        let guard = BelowNormalPriority::new(&fake);
        assert_eq!(guard.previous, 1);
        assert_eq!(fake.priority.get(), THREAD_PRIORITY_BELOW_NORMAL);
        drop(guard);
        assert_eq!(fake.priority.get(), 1);
        assert_eq!(*fake.set_priorities.borrow(), [THREAD_PRIORITY_BELOW_NORMAL, 1]);
    }

    #[test]
    fn mmcss_env_gate_only_zero_disables() {
        assert!(!compositor_mmcss_enabled(Some("0")));
        assert!(compositor_mmcss_enabled(Some("1")));
        assert!(compositor_mmcss_enabled(Some("")));
        assert!(compositor_mmcss_enabled(None));

        let fake = Fake::new(0, THREAD_PRIORITY_NORMAL);
        enable_compositor_mmcss_with(&fake, Some("0"));
        assert_eq!(fake.mmcss_calls.get(), 0);
        enable_compositor_mmcss_with(&fake, None);
        enable_compositor_mmcss_with(&fake, Some("1"));
        assert_eq!(fake.mmcss_calls.get(), 2);
    }

    #[cfg(not(windows))]
    #[test]
    fn system_power_is_a_noop_off_windows() {
        assert_eq!(keep_awake_begin(), 0);
        keep_awake_end(0);
        assert_eq!(lower_current_thread(), THREAD_PRIORITY_NORMAL);
        restore_current_thread(0);
        lower_worker_thread();
        enable_compositor_mmcss();
    }
}

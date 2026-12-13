//! Port of `src/platform/PowerThrottling.h` (round toolchain190gt): Windows power throttling (EcoQoS) and LYNX's
//! audio threads.
//!
//! Windows 11 gives a background process Low QoS / EcoQoS (efficiency cores, lowered clocks, ignored timer
//! resolution) when it considers it silent. Audio threads opt out one call at a time, and while a device is open
//! the whole process opts out. Elsewhere (macOS, Linux) every function does nothing, as in the C++.

/// The process-wide holders of "full speed". Each `true` is matched by one `false`; the process changes state only
/// on the transition between none and some.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Holders(i32);

impl Holders {
    /// Applies one hold (`on`) and returns whether the "any holder" state changed (the C++ `(before > 0) != (now > 0)`).
    pub fn step(&mut self, on: bool) -> bool {
        let before = self.0;
        self.0 = if on { before + 1 } else { (before - 1).max(0) };
        (before > 0) != (self.0 > 0)
    }

    pub fn count(self) -> i32 {
        self.0
    }
}

/// The calling thread runs at full speed whatever Windows decides about the process. False when the system has no
/// such setting (before Windows 10 1709) or off Windows.
pub fn opt_out_of_power_throttling() -> bool {
    platform::opt_out_of_power_throttling()
}

/// The calling thread joins MMCSS "Pro Audio" at critical priority and opts out of power throttling (audio threads
/// outside the engine: the plugin sandbox, the 32-bit bridge).
pub fn become_pro_audio_thread() {
    platform::become_pro_audio_thread();
}

/// The whole process at full speed (`on`) or back to the system's choice. Counted. Message thread (device start / stop).
pub fn hold_process_full_speed(on: bool) -> bool {
    if !cfg!(windows) {
        return false; // (the C++ does not count off Windows)
    }
    static HOLDERS: std::sync::Mutex<Holders> = std::sync::Mutex::new(Holders(0));
    let mut holders = HOLDERS.lock().unwrap_or_else(|e| e.into_inner());
    if !holders.step(on) {
        return true;
    }
    platform::set_process_throttling(holders.count() > 0)
}

/// The calling thread's setting: 1 = opted out (never throttled), 0 = the system decides, -1 = unknown.
pub fn power_throttling_opt_out() -> i32 {
    platform::power_throttling_opt_out()
}

/// The thread state `opt_out_of_power_throttling` sets: version 1, control EXECUTION_SPEED (bit 0), state 0 (never
/// throttled).
pub const THREAD_OPT_OUT: (u32, u32) = (1, 0);

/// The process state's control / state masks: EXECUTION_SPEED (1) | IGNORE_TIMER_RESOLUTION (4) while full speed,
/// else 0 (the system decides); state 0 = never throttled.
pub fn process_throttling_masks(full_speed: bool) -> (u32, u32) {
    (if full_speed { 1 | 4 } else { 0 }, 0)
}

/// Reads a thread state back: 1 = opted out (control set, state clear), 0 = the system decides.
pub fn power_throttling_opt_out_from(control_mask: u32, state_mask: u32) -> i32 {
    if control_mask & 1 != 0 && state_mask & 1 == 0 { 1 } else { 0 }
}

#[cfg(windows)]
mod win {
    use std::ffi::c_void;

    #[repr(C)]
    struct ThreadThrottlingState {
        version: u32,
        control_mask: u32,
        state_mask: u32,
    }

    #[repr(C)]
    struct ProcessThrottlingState {
        version: u32,
        control_mask: u32,
        state_mask: u32,
    }

    type GetSetThreadInformation = unsafe extern "system" fn(*mut c_void, i32, *mut c_void, u32) -> i32;
    type GetSetProcessInformation = unsafe extern "system" fn(*mut c_void, i32, *mut c_void, u32) -> i32;
    type AvSet = unsafe extern "system" fn(*const u16, *mut u32) -> *mut c_void;
    type AvPriority = unsafe extern "system" fn(*mut c_void, i32) -> i32;

    const THREAD_POWER_THROTTLING: i32 = 3;
    const PROCESS_POWER_THROTTLING: i32 = 4;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetModuleHandleW(name: *const u16) -> *mut c_void;
        fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
        fn GetCurrentThread() -> *mut c_void;
        fn GetCurrentProcess() -> *mut c_void;
        fn LoadLibraryW(name: *const u16) -> *mut c_void;
        fn SetThreadPriority(thread: *mut c_void, priority: i32) -> i32;
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn load(name: &[u8]) -> *mut c_void {
        // SAFETY: kernel32 is always loaded; the name is a NUL-terminated ASCII string.
        unsafe {
            let kernel = GetModuleHandleW(wide("kernel32.dll").as_ptr());
            if kernel.is_null() {
                return std::ptr::null_mut();
            }
            GetProcAddress(kernel, name.as_ptr())
        }
    }

    fn load_thread() -> Option<GetSetThreadInformation> {
        let p = load(b"SetThreadInformation\0");
        // SAFETY: the symbol, when present, is the documented SetThreadInformation.
        (!p.is_null()).then(|| unsafe { std::mem::transmute::<*mut c_void, GetSetThreadInformation>(p) })
    }

    fn load_get_thread() -> Option<GetSetThreadInformation> {
        let p = load(b"GetThreadInformation\0");
        (!p.is_null()).then(|| unsafe { std::mem::transmute::<*mut c_void, GetSetThreadInformation>(p) })
    }

    pub fn opt_out_of_power_throttling() -> bool {
        static SET: std::sync::OnceLock<Option<GetSetThreadInformation>> = std::sync::OnceLock::new();
        let Some(set) = *SET.get_or_init(load_thread) else { return false };
        let (version, control_mask, state_mask) = (super::THREAD_OPT_OUT.0, super::THREAD_OPT_OUT.1, 0);
        let mut state = ThreadThrottlingState { version, control_mask, state_mask };
        // SAFETY: the state has the documented THREAD_POWER_THROTTLING_STATE layout and lives through the call.
        unsafe { set(GetCurrentThread(), THREAD_POWER_THROTTLING, (&mut state as *mut ThreadThrottlingState).cast(), std::mem::size_of::<ThreadThrottlingState>() as u32) != 0 }
    }

    pub fn become_pro_audio_thread() {
        // SAFETY: avrt.dll's functions are looked up at run time and only called with valid arguments.
        unsafe {
            let avrt = LoadLibraryW(wide("avrt.dll").as_ptr());
            let av_set = if avrt.is_null() { std::ptr::null_mut() } else { GetProcAddress(avrt, b"AvSetMmThreadCharacteristicsW\0".as_ptr()) };
            let av_priority = if avrt.is_null() { std::ptr::null_mut() } else { GetProcAddress(avrt, b"AvSetMmThreadPriority\0".as_ptr()) };
            let av_set: Option<AvSet> = (!av_set.is_null()).then(|| std::mem::transmute::<*mut c_void, AvSet>(av_set));
            let av_priority: Option<AvPriority> = (!av_priority.is_null()).then(|| std::mem::transmute::<*mut c_void, AvPriority>(av_priority));
            let mut task = 0u32;
            let handle = av_set.map(|f| f(wide("Pro Audio").as_ptr(), &mut task)).unwrap_or(std::ptr::null_mut());
            if !handle.is_null() {
                if let Some(priority) = av_priority {
                    if priority(handle, 2 /* AVRT_PRIORITY_CRITICAL, as LYNX's own audio threads */) == 0 {
                        priority(handle, 1 /* AVRT_PRIORITY_HIGH */);
                    }
                }
            } else {
                SetThreadPriority(GetCurrentThread(), 15 /* THREAD_PRIORITY_TIME_CRITICAL */);
            }
        }
        opt_out_of_power_throttling();
    }

    pub fn set_process_throttling(full_speed: bool) -> bool {
        static SET: std::sync::OnceLock<Option<GetSetProcessInformation>> = std::sync::OnceLock::new();
        let set = *SET.get_or_init(|| {
            let p = load(b"SetProcessInformation\0");
            // SAFETY: the symbol, when present, is the documented SetProcessInformation.
            (!p.is_null()).then(|| unsafe { std::mem::transmute::<*mut c_void, GetSetProcessInformation>(p) })
        });
        let Some(set) = set else { return false };
        // EXECUTION_SPEED (1) | IGNORE_TIMER_RESOLUTION (4); state 0 = never throttled. Control 0 = the system decides.
        let (control_mask, state_mask) = super::process_throttling_masks(full_speed);
        let mut state = ProcessThrottlingState { version: 1, control_mask, state_mask };
        // SAFETY: the state has the documented PROCESS_POWER_THROTTLING_STATE layout and lives through the call.
        unsafe { set(GetCurrentProcess(), PROCESS_POWER_THROTTLING, (&mut state as *mut ProcessThrottlingState).cast(), std::mem::size_of::<ProcessThrottlingState>() as u32) != 0 }
    }

    pub fn power_throttling_opt_out() -> i32 {
        static GET: std::sync::OnceLock<Option<GetSetThreadInformation>> = std::sync::OnceLock::new();
        let Some(get) = *GET.get_or_init(load_get_thread) else { return -1 };
        let mut state = ThreadThrottlingState { version: 1, control_mask: 0, state_mask: 0 };
        // SAFETY: the state has the documented layout and lives through the call.
        let ok = unsafe { get(GetCurrentThread(), THREAD_POWER_THROTTLING, (&mut state as *mut ThreadThrottlingState).cast(), std::mem::size_of::<ThreadThrottlingState>() as u32) } != 0;
        if !ok {
            return -1;
        }
        super::power_throttling_opt_out_from(state.control_mask, state.state_mask)
    }
}

#[cfg(windows)]
mod platform {
    pub use super::win::{become_pro_audio_thread, opt_out_of_power_throttling, power_throttling_opt_out, set_process_throttling};
}

/// The C++ no-ops off Windows.
#[cfg(not(windows))]
mod platform {
    pub fn opt_out_of_power_throttling() -> bool {
        false
    }
    pub fn become_pro_audio_thread() {}
    pub fn set_process_throttling(_full_speed: bool) -> bool {
        false
    }
    pub fn power_throttling_opt_out() -> i32 {
        -1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn holders_count_and_report_transitions() {
        let mut h = Holders::default();
        assert!(h.step(true)); // none -> some
        assert!(!h.step(true)); // still some
        assert_eq!(h.count(), 2);
        assert!(!h.step(false));
        assert!(h.step(false)); // some -> none
        assert_eq!(h.count(), 0);
        // a stray release never goes below zero
        assert!(!h.step(false));
        assert_eq!(h.count(), 0);
    }

    #[test]
    fn the_state_masks_are_the_documented_ones() {
        assert_eq!(THREAD_OPT_OUT, (1, 0));
        assert_eq!(process_throttling_masks(true), (1 | 4, 0));
        assert_eq!(process_throttling_masks(false), (0, 0));
        assert_eq!(power_throttling_opt_out_from(1, 0), 1);
        assert_eq!(power_throttling_opt_out_from(0, 0), 0);
        assert_eq!(power_throttling_opt_out_from(1, 1), 0);
        assert_eq!(power_throttling_opt_out_from(5, 0), 1);
    }

    #[test]
    fn the_platform_answer_matches_the_os() {
        if cfg!(windows) {
            assert!(opt_out_of_power_throttling());
            assert_eq!(power_throttling_opt_out(), 1);
        } else {
            assert!(!opt_out_of_power_throttling());
            become_pro_audio_thread();
            assert!(!hold_process_full_speed(true));
            assert!(!hold_process_full_speed(false));
            assert_eq!(power_throttling_opt_out(), -1);
        }
    }
}

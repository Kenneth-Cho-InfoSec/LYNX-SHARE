//! Port of `src/platform/HelperDockMac.mm` (issue #385, round 190ur): the AppKit side of [`crate::helper_dock`].
//!
//! This module is only built on macOS (`lib.rs`). The activation policy is set on `NSApp` and read from
//! `NSRunningApplication` through the Objective-C runtime; every call is `unsafe` with the selector's contract
//! documented.

use std::ffi::{c_char, c_void};

unsafe extern "C" {
    fn objc_getClass(name: *const c_char) -> *mut c_void;
    fn sel_registerName(name: *const c_char) -> *mut c_void;
    fn objc_msgSend();
}

/// `objc_msgSend` as the signature of the selector being sent (the C++ casts it; a function item is
/// zero-sized, its address is not).
macro_rules! send {
    ($signature:ty) => {
        std::mem::transmute::<*const (), $signature>(objc_msgSend as *const ())
    };
}

type MsgPtr = *mut c_void;
type Shared = unsafe extern "C" fn(MsgPtr, MsgPtr) -> MsgPtr;
type SetPolicy = unsafe extern "C" fn(MsgPtr, MsgPtr, i64) -> i8;
type GetPolicy = unsafe extern "C" fn(MsgPtr, MsgPtr) -> i64;
type Running = unsafe extern "C" fn(MsgPtr, MsgPtr, i32) -> MsgPtr;

fn class(name: &str) -> MsgPtr {
    let c = std::ffi::CString::new(name).unwrap();
    // SAFETY: the runtime class name is a valid NUL-terminated string.
    unsafe { objc_getClass(c.as_ptr()) }
}

fn sel(name: &str) -> MsgPtr {
    let c = std::ffi::CString::new(name).unwrap();
    // SAFETY: the selector name is a valid NUL-terminated string.
    unsafe { sel_registerName(c.as_ptr()) }
}

/// `[NSApp setActivationPolicy:]`: 0 regular, 1 accessory, 2 prohibited.
///
/// # Safety
/// Called on the main thread after `NSApplication` exists (JUCE makes it before `initialise()`).
pub unsafe fn set_activation_policy(policy: i64) {
    // SAFETY: NSApplication responds to sharedApplication and setActivationPolicy:; the signatures match ObjC's.
    let app = (send!(Shared))(class("NSApplication"), sel("sharedApplication"));
    if !app.is_null() {
        (send!(SetPolicy))(app, sel("setActivationPolicy:"), policy);
    }
}

/// `[[NSRunningApplication runningApplicationWithProcessIdentifier: pid] activationPolicy]`, or -1 when `pid` is no
/// running application.
///
/// # Safety
/// Any `pid` is accepted; AppKit is called from any thread (it answers -1 for a missing application).
pub unsafe fn activation_policy_of(pid: i32) -> i32 {
    // SAFETY: NSRunningApplication responds to runningApplicationWithProcessIdentifier:; a nil result is checked.
    let running_application_with_pid = send!(Running);
    let app = running_application_with_pid(class("NSRunningApplication"), sel("runningApplicationWithProcessIdentifier:"), pid);
    if app.is_null() {
        return -1;
    }
    // SAFETY: an NSRunningApplication responds to activationPolicy.
    let policy = (send!(GetPolicy))(app, sel("activationPolicy"));
    match policy {
        0 => 0,
        1 => 1,
        2 => 2,
        _ => -1,
    }
}

/// `[NSApp activationPolicy]`.
///
/// # Safety
/// Called on the main thread after `NSApplication` exists.
pub unsafe fn current_activation_policy() -> i64 {
    let app = (send!(Shared))(class("NSApplication"), sel("sharedApplication"));
    if app.is_null() {
        return 0;
    }
    (send!(GetPolicy))(app, sel("activationPolicy"))
}

/// Sets the policy again on the main queue's next turn: `finishLaunching`, run by the event loop, could put the
/// bundle's regular policy back (the C++ `MessageManager::callAsync`). Uses libdispatch's `dispatch_async_f` (a
/// function pointer and a context, no block).
///
/// # Safety
/// Called from any thread after `NSApplication` exists; the context is freed by the queued work.
pub unsafe fn reapply_activation_policy(policy: i64) {
    #[repr(C)]
    struct Context {
        policy: i64,
    }

    extern "C" fn work(context: *mut c_void) {
        // SAFETY: the context is the Box leaked by reapply_activation_policy, freed once here.
        let context = unsafe { Box::from_raw(context as *mut Context) };
        // SAFETY: the main queue runs on the main thread with NSApplication alive.
        unsafe {
            if crate::helper_dock::needs_reapply(current_activation_policy(), context.policy) {
                set_activation_policy(context.policy);
            }
        }
    }

    unsafe extern "C" {
        fn dispatch_get_main_queue() -> *mut c_void;
        fn dispatch_async_f(queue: *mut c_void, context: *mut c_void, work: extern "C" fn(*mut c_void));
    }

    let context = Box::into_raw(Box::new(Context { policy }));
    // SAFETY: the main queue is a valid dispatch object; the context is owned by the queued work.
    unsafe { dispatch_async_f(dispatch_get_main_queue(), context as *mut c_void, work) };
}

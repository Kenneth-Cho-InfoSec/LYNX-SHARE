//! Port of `src/platform/OsKeysMac.mm` (issue #378, round 190uk): macOS's reserved keys reach the system.
//!
//! The portable part is the translation of a key event into [`Raw`]: a virtual key code for the keys without a
//! character, otherwise the (upper-case) character, the shifted US-layout key put back, and Fn only kept for letters.
//! The AppKit monitor and the menu actions are `cfg(target_os = "macos")` glue with documented `unsafe`.

use lynx_platform::keys::key;

/// The key event as the chord code sees it (the C++ `oskeys::Raw`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Raw {
    pub shift: bool,
    pub control: bool,
    pub alt: bool,
    pub command: bool,
    pub function: bool,
    pub key: i32,
}

/// NSEventModifierFlag values.
pub const MODIFIER_SHIFT: u64 = 1 << 17;
pub const MODIFIER_CONTROL: u64 = 1 << 18;
pub const MODIFIER_OPTION: u64 = 1 << 19;
pub const MODIFIER_COMMAND: u64 = 1 << 20;
pub const MODIFIER_FUNCTION: u64 = 1 << 23;

/// macOS's virtual key codes (Carbon's `kVK_*`) of the keys that have no character of their own.
pub fn key_of_code(code: u16) -> i32 {
    match code {
        0x30 => key::TAB,
        0x35 => key::ESCAPE,
        0x31 => key::SPACE,
        0x24 => key::ENTER,
        0x33 => key::BACKSPACE,
        0x75 => key::DEL,
        0x7e => key::UP,
        0x7d => key::DOWN,
        0x7b => key::LEFT,
        0x7c => key::RIGHT,
        0x73 => key::HOME,
        0x77 => key::END,
        0x74 => key::PAGE_UP,
        0x79 => key::PAGE_DOWN,
        0x7a => key::F1,
        0x78 => key::F2,
        0x63 => key::F3,
        0x76 => key::F4,
        0x60 => key::F5,
        0x61 => key::F6,
        0x62 => key::F7,
        0x64 => key::F8,
        0x65 => key::F9,
        0x6d => key::F10,
        0x67 => key::F11,
        0x6f => key::F12,
        _ => 0,
    }
}

/// `rawFrom`: `chars` is `[event charactersIgnoringModifiers]` (empty when nil).
pub fn raw_from(chars: &str, flags: u64, code: u16) -> Raw {
    let mut r = Raw {
        shift: flags & MODIFIER_SHIFT != 0,
        control: flags & MODIFIER_CONTROL != 0,
        alt: flags & MODIFIER_OPTION != 0,
        command: flags & MODIFIER_COMMAND != 0,
        function: flags & MODIFIER_FUNCTION != 0,
        key: key_of_code(code),
    };
    if r.key == 0 {
        if let Some(c) = chars.chars().next() {
            let c = c as i32;
            if c > ' ' as i32 && c < 0x7f {
                r.key = (c as u8).to_ascii_uppercase() as i32;
                // charactersIgnoringModifiers keeps Shift: Shift-Cmd-3 gives '#', Shift-Cmd-` gives '~'
                // (the US layout's key again, as chordFromKeyPress does)
                const SHIFTED: &str = ")!@#$%^&*(?_+{}|:\"<>~";
                const PLAIN: &str = "0123456789/-=[]\\;',.`";
                if r.shift {
                    if let Some(at) = SHIFTED.chars().position(|x| x == char::from_u32(r.key as u32).unwrap_or('\0')) {
                        r.key = PLAIN.chars().nth(at).unwrap_or('\0') as i32;
                    }
                }
            }
        }
    }
    if !(b'A' as i32..=b'Z' as i32).contains(&r.key) {
        r.function = false; // (macOS sets Fn with the arrows and the F-keys)
    }
    r
}

/// The menu / window jobs (`oskeys::Job`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Job {
    Hide,
    HideOthers,
    Minimise,
    MinimiseAll,
    FullScreen,
    CycleWindows,
}

/// `macDo`: does the job on the key (or main) window. macOS only.
#[cfg(target_os = "macos")]
pub fn mac_do(job: Job) {
    // SAFETY: documented AppKit selectors on objects the runtime returns; the window arrays are used while valid.
    unsafe { mac::do_job(job) }
}

/// `macRawForCheck`: the raw event of a character string, flags and key code (the tests' entry).
#[cfg(target_os = "macos")]
pub fn mac_raw_for_check(chars: Option<&str>, flags: u64, code: u16) -> Raw {
    raw_from(chars.unwrap_or(""), flags, code)
}

/// The local monitor's decision (`macInstallMonitor`'s handler): a key with no chord name is never taken, and a
/// taken key is dropped (no window gets it). Portable, so the decision is tested on every OS.
pub fn monitor_should_drop(raw: Raw, filter: impl Fn(Raw) -> bool) -> bool {
    raw.key != 0 && filter(raw)
}

/// `macInstallMonitor`: installs the key-down monitor once; `filter` decides which keys are dropped (true = no window
/// gets it).
#[cfg(target_os = "macos")]
pub fn mac_install_monitor(filter: fn(Raw) -> bool) -> bool {
    mac::install_monitor(filter)
}

#[cfg(target_os = "macos")]
mod mac {
    use super::Job;
    use std::ffi::{c_char, c_void};
    use std::sync::atomic::{AtomicPtr, Ordering};
    use std::sync::{Mutex, OnceLock};

    /// An Objective-C global with a raw-pointer value: `Sync` because the runtime owns it and it is only read.
    #[repr(transparent)]
    struct SyncPtr(*mut c_void);
    // SAFETY: the class object is immutable for the process' life.
    unsafe impl Sync for SyncPtr {}

    unsafe extern "C" {
        fn objc_getClass(name: *const c_char) -> *mut c_void;
        fn sel_registerName(name: *const c_char) -> *mut c_void;
        fn objc_msgSend();
        /// The class of a global (capture-free) Objective-C block.
        static _NSConcreteGlobalBlock: SyncPtr;
    }

    /// `objc_msgSend` as the signature of the selector being sent (a function item is zero-sized, its address is not).
    macro_rules! send {
        ($signature:ty) => {
            std::mem::transmute::<*const (), $signature>(objc_msgSend as *const ())
        };
    }

    type Ptr = *mut c_void;

    fn class(name: &str) -> Ptr {
        let c = std::ffi::CString::new(name).unwrap();
        // SAFETY: a valid NUL-terminated class name.
        unsafe { objc_getClass(c.as_ptr()) }
    }

    fn sel(name: &str) -> Ptr {
        let c = std::ffi::CString::new(name).unwrap();
        // SAFETY: a valid NUL-terminated selector name.
        unsafe { sel_registerName(c.as_ptr()) }
    }

    unsafe fn msg0(obj: Ptr, name: &str) -> Ptr {
        let f: unsafe extern "C" fn(Ptr, Ptr) -> Ptr = send!(_);
        f(obj, sel(name))
    }

    unsafe fn msg_ptr(obj: Ptr, name: &str, arg: Ptr) -> Ptr {
        let f: unsafe extern "C" fn(Ptr, Ptr, Ptr) -> Ptr = send!(_);
        f(obj, sel(name), arg)
    }

    unsafe fn msg_bool(obj: Ptr, name: &str) -> bool {
        let f: unsafe extern "C" fn(Ptr, Ptr) -> i8 = send!(_);
        f(obj, sel(name)) != 0
    }

    unsafe fn msg_usize(obj: Ptr, name: &str) -> usize {
        let f: unsafe extern "C" fn(Ptr, Ptr) -> usize = send!(_);
        f(obj, sel(name))
    }

    unsafe fn msg_u16(obj: Ptr, name: &str) -> u16 {
        let f: unsafe extern "C" fn(Ptr, Ptr) -> u16 = send!(_);
        f(obj, sel(name))
    }

    unsafe fn ns_array_object(array: Ptr, index: usize) -> Ptr {
        let f: unsafe extern "C" fn(Ptr, Ptr, usize) -> Ptr = send!(_);
        f(array, sel("objectAtIndex:"), index)
    }

    unsafe fn ns_app() -> Ptr {
        msg0(class("NSApplication"), "sharedApplication")
    }

    unsafe fn key_window() -> Ptr {
        let app = ns_app();
        let key = msg0(app, "keyWindow");
        if key.is_null() {
            msg0(app, "mainWindow")
        } else {
            key
        }
    }

    /// The visible, not minimised windows that can become key.
    unsafe fn cyclable_windows() -> Vec<Ptr> {
        let windows = msg0(ns_app(), "orderedWindows");
        let count = msg_usize(windows, "count");
        let mut out = Vec::new();
        for i in 0..count {
            let w = ns_array_object(windows, i);
            if msg_bool(w, "isVisible") && !msg_bool(w, "isMiniaturized") && msg_bool(w, "canBecomeKeyWindow") {
                out.push(w);
            }
        }
        out
    }

    pub unsafe fn do_job(job: Job) {
        let app = ns_app();
        let key = key_window();
        match job {
            Job::Hide => {
                msg_ptr(app, "hide:", std::ptr::null_mut());
            }
            Job::HideOthers => {
                msg_ptr(app, "hideOtherApplications:", std::ptr::null_mut());
            }
            Job::Minimise => {
                if !key.is_null() {
                    msg_ptr(key, "miniaturize:", std::ptr::null_mut());
                }
            }
            Job::MinimiseAll => {
                for w in cyclable_windows() {
                    msg_ptr(w, "miniaturize:", std::ptr::null_mut());
                }
            }
            Job::FullScreen => {
                if !key.is_null() {
                    const FULL_SCREEN_PRIMARY: usize = 1 << 7;
                    const FULL_SCREEN_AUXILIARY: usize = 1 << 8;
                    let f: unsafe extern "C" fn(Ptr, Ptr) -> usize = send!(_);
                    let behavior = f(key, sel("collectionBehavior"));
                    let wanted = (behavior | FULL_SCREEN_PRIMARY) & !FULL_SCREEN_AUXILIARY;
                    let set: unsafe extern "C" fn(Ptr, Ptr, usize) = send!(_);
                    set(key, sel("setCollectionBehavior:"), wanted);
                    msg_ptr(key, "toggleFullScreen:", std::ptr::null_mut());
                }
            }
            Job::CycleWindows => {
                let windows = cyclable_windows();
                if windows.len() > 1 {
                    msg_ptr(*windows.last().unwrap(), "makeKeyAndOrderFront:", std::ptr::null_mut());
                }
            }
        }
    }

    // ---- the local key monitor (an Objective-C block made by hand) --------------------------------------------------
    /// What the monitor does with a key: true drops it (no window gets it).
    pub type KeyFilter = fn(super::Raw) -> bool;

    static FILTER: Mutex<Option<KeyFilter>> = Mutex::new(None);
    static MONITOR: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

    #[repr(C)]
    struct BlockDescriptor {
        reserved: usize,
        size: usize,
    }

    /// The ABI of a block: its class, flags, the invoke pointer and the descriptor.
    #[repr(C)]
    struct Block {
        isa: *mut c_void,
        flags: i32,
        reserved: i32,
        invoke: *const c_void,
        descriptor: *const BlockDescriptor,
    }

    struct GlobalBlock(Block);
    // SAFETY: the block is immutable after OnceLock builds it and only holds code / static pointers.
    unsafe impl Sync for GlobalBlock {}
    // SAFETY: the same static pointers may be read from any thread, as above.
    unsafe impl Send for GlobalBlock {}

    const BLOCK_IS_GLOBAL: i32 = 1 << 28;

    static DESCRIPTOR: BlockDescriptor = BlockDescriptor { reserved: 0, size: std::mem::size_of::<Block>() };

    /// `NSEvent* (^) (NSEvent*)`: nil drops the event, else it returns the event.
    extern "C" fn monitor_invoke(_block: *mut Block, event: Ptr) -> Ptr {
        if event.is_null() {
            return event;
        }
        // SAFETY: the event is an NSEvent; its methods return the documented objects / values.
        unsafe {
            let chars = msg0(event, "charactersIgnoringModifiers");
            let utf8 = if chars.is_null() { std::ptr::null() } else { msg0(chars, "UTF8String") as *const c_char };
            let text = if utf8.is_null() { String::new() } else { std::ffi::CStr::from_ptr(utf8).to_string_lossy().into_owned() };
            let flags = msg_usize(event, "modifierFlags") as u64;
            let code = msg_u16(event, "keyCode");
            let raw = super::raw_from(&text, flags, code);
            let filter = FILTER.lock().unwrap_or_else(|e| e.into_inner());
            let drop = super::monitor_should_drop(raw, |r| filter.map(|f| f(r)).unwrap_or(false));
            if drop {
                std::ptr::null_mut()
            } else {
                event
            }
        }
    }

    fn global_block() -> Ptr {
        static BLOCK: OnceLock<GlobalBlock> = OnceLock::new();
        let block = BLOCK.get_or_init(|| {
            // SAFETY: the runtime symbol is the global-block class; reading it once is enough.
            let isa = unsafe { _NSConcreteGlobalBlock.0 };
            GlobalBlock(Block {
                isa,
                flags: BLOCK_IS_GLOBAL,
                reserved: 0,
                invoke: monitor_invoke as *const () as *const c_void,
                descriptor: &DESCRIPTOR,
            })
        });
        &block.0 as *const Block as Ptr
    }

    /// Installs the key-down monitor once and keeps `filter`; true when it is installed. The monitor stays for the
    /// process's life, as in the C++.
    pub fn install_monitor(filter: KeyFilter) -> bool {
        *FILTER.lock().unwrap_or_else(|e| e.into_inner()) = Some(filter);
        if !MONITOR.load(Ordering::Acquire).is_null() {
            return true;
        }
        // SAFETY: NSEvent responds to addLocalMonitorForEventsMatchingMask:handler:; the handler is a global block
        // with the documented NSEvent* (^)(NSEvent*) ABI.
        unsafe {
            const NSEVENT_MASK_KEY_DOWN: usize = 1 << 10;
            let f: unsafe extern "C" fn(Ptr, Ptr, usize, Ptr) -> Ptr = send!(_);
            let monitor = f(class("NSEvent"), sel("addLocalMonitorForEventsMatchingMask:handler:"), NSEVENT_MASK_KEY_DOWN, global_block());
            if monitor.is_null() {
                return false;
            }
            msg0(monitor, "retain"); // (kept for the process's life: never removed)
            MONITOR.store(monitor, Ordering::Release);
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_codes_map_to_the_shared_key_table() {
        assert_eq!(key_of_code(0x30), key::TAB);
        assert_eq!(key_of_code(0x35), key::ESCAPE);
        assert_eq!(key_of_code(0x7e), key::UP);
        assert_eq!(key_of_code(0x7a), key::F1);
        assert_eq!(key_of_code(0x6f), key::F12);
        assert_eq!(key_of_code(0x00), 0); // 'a' has a character, not a code
    }

    #[test]
    fn characters_and_modifiers_become_a_raw_key() {
        let r = raw_from("a", 0, 0);
        assert_eq!(r.key, 'A' as i32);
        assert!(!r.shift && !r.function);
        // shift keeps the character it gives: '#' is '3' with Shift
        let r = raw_from("#", MODIFIER_SHIFT, 0x14);
        assert_eq!(r.key, '3' as i32);
        assert!(r.shift);
        // a shifted letter stays the letter
        assert_eq!(raw_from("A", MODIFIER_SHIFT, 0).key, 'A' as i32);
        // command and control come through
        let r = raw_from("z", MODIFIER_COMMAND | MODIFIER_CONTROL, 0x06);
        assert!(r.command && r.control && !r.alt);
        // Fn is only kept for letters (macOS sets it with the arrows and F-keys)
        assert!(!raw_from("", MODIFIER_FUNCTION, 0x7e).function);
        assert!(raw_from("q", MODIFIER_FUNCTION, 0x0c).function);
        // a code without a character wins over the characters
        assert_eq!(raw_from("x", 0, 0x30).key, key::TAB);
        // non-ASCII characters have no chord key
        assert_eq!(raw_from("ü", 0, 0).key, 0);
        // a space is not a printable chord key (the code path gives it a name)
        assert_eq!(raw_from(" ", 0, 0).key, 0);
        assert_eq!(raw_from("", 0, 0x31).key, key::SPACE);
    }

    #[test]
    fn the_local_monitor_drops_only_taken_named_keys() {
        let cmd_tab = raw_from("", MODIFIER_COMMAND, 0x30); // Cmd-Tab: key TAB with Command
        assert!(monitor_should_drop(cmd_tab, |_| true));
        assert!(!monitor_should_drop(cmd_tab, |_| false));
        // a key with no chord name is never taken, whatever the filter says
        let unnamed = raw_from("ü", 0, 0);
        assert_eq!(unnamed.key, 0);
        assert!(!monitor_should_drop(unnamed, |_| true));
        // the filter sees the raw key it is deciding on
        assert!(monitor_should_drop(raw_from("q", MODIFIER_COMMAND, 0), |r| r.command && r.key == 'Q' as i32));
    }
}

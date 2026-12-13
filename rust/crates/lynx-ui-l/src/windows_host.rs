//! The Windows side of the key test (`PluginKeysTest.cpp`): post keys to the plugin's own focused
//! native view, whose window procedure is subclassed to count what really reaches it, and make a
//! native text field. Only built on Windows.
//!
//! The JUCE-side key handlers (the shortcut hook, the plain-key callbacks) are host glue, so
//! [`WindowsKeyTestHost`] stores the option and the host's answer for them; the counts they make
//! are noted with [`WindowsKeyTestHost::note_plain`] and friends.

use std::ffi::c_void;
use std::sync::atomic::{AtomicI32, AtomicIsize, Ordering};

use crate::keys_test::{Counts, KeyTestHost};

type Hwnd = *mut c_void;
type WndProc = unsafe extern "system" fn(Hwnd, u32, usize, isize) -> isize;

const WM_KEYDOWN: u32 = 0x0100;
const WM_KEYUP: u32 = 0x0101;
const GW_CHILD: u32 = 5;
const GW_HWNDNEXT: u32 = 2;
const GWLP_WNDPROC: i32 = -4;
const MAPVK_VK_TO_VSC: u32 = 0;
const WS_CHILD: u32 = 0x4000_0000;
const WS_VISIBLE: u32 = 0x1000_0000;
const WS_BORDER: u32 = 0x0080_0000;

static DOWN: AtomicI32 = AtomicI32::new(0);
static UP: AtomicI32 = AtomicI32::new(0);
static OLD_PROC: AtomicIsize = AtomicIsize::new(0);

unsafe extern "system" fn count_keys(h: Hwnd, m: u32, w: usize, l: isize) -> isize {
    if m == WM_KEYDOWN {
        DOWN.fetch_add(1, Ordering::Relaxed);
    }
    if m == WM_KEYUP {
        UP.fetch_add(1, Ordering::Relaxed);
    }
    let old = OLD_PROC.load(Ordering::Relaxed);
    if old == 0 {
        unsafe extern "system" {
            fn DefWindowProcW(h: Hwnd, m: u32, w: usize, l: isize) -> isize;
        }
        return unsafe { DefWindowProcW(h, m, w, l) };
    }
    // CallWindowProcW, as the C++ countKeys does (not a direct call through the pointer)
    let proc: WndProc = std::mem::transmute(old);
    unsafe extern "system" {
        fn CallWindowProcW(proc: WndProc, h: Hwnd, m: u32, w: usize, l: isize) -> isize;
    }
    unsafe { CallWindowProcW(proc, h, m, w, l) }
}

unsafe extern "system" {
    fn PostMessageW(h: Hwnd, msg: u32, w: usize, l: isize) -> i32;
    fn MapVirtualKeyW(code: u32, map: u32) -> u32;
    fn GetWindow(h: Hwnd, cmd: u32) -> Hwnd;
    fn IsWindowVisible(h: Hwnd) -> i32;
    fn SetWindowLongPtrW(h: Hwnd, index: i32, value: isize) -> isize;
    fn SetFocus(h: Hwnd) -> Hwnd;
    fn GetFocus() -> Hwnd;
    fn GetClassNameW(h: Hwnd, name: *mut u16, max: i32) -> i32;
    fn CreateWindowExW(
        ex: u32,
        class: *const u16,
        window: *const u16,
        style: u32,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        parent: Hwnd,
        menu: Hwnd,
        instance: Hwnd,
        param: *mut c_void,
    ) -> Hwnd;
    fn DestroyWindow(h: Hwnd) -> i32;
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn deepest_child(parent: Hwnd) -> Hwnd {
    unsafe {
        let mut c = GetWindow(parent, GW_CHILD);
        while !c.is_null() {
            if IsWindowVisible(c) != 0 {
                return deepest_child(c);
            }
            c = GetWindow(c, GW_HWNDNEXT);
        }
    }
    parent
}

/// The real harness: the editor's top-level window passed in (JUCE's `getWindowHandle`).
pub struct WindowsKeyTestHost {
    root: Hwnd,
    view: Hwnd,
    option: bool,
    plain_answer: bool,
    plain: i32,
    left: i32,
    shortcuts: i32,
}

impl WindowsKeyTestHost {
    /// # Safety
    /// `root` must be a live top-level window handle.
    pub unsafe fn new(root: *mut c_void) -> Self {
        Self { root, view: root, option: false, plain_answer: true, plain: 0, left: 0, shortcuts: 0 }
    }

    pub fn note_plain(&mut self) {
        self.plain += 1;
    }
    pub fn note_left(&mut self) {
        self.left += 1;
    }
    pub fn note_shortcut(&mut self) {
        self.shortcuts += 1;
    }

    /// The JUCE-side plain-key handler's decision for one key-down reaching the plugin view
    /// (the C++ `setPluginViewPlainKeyHandler` lambdas): with the option on, the host is asked
    /// (`plain` counts it, on the press and its repeat alike) and takes the key iff
    /// `plain_answer`; a declined key reaches the view, and what the view passes back unused
    /// is counted by [`Self::note_left`]. With the option off the view simply gets the key.
    /// Returns whether the key is consumed here and never reaches the view.
    pub fn plain_key_taken(&mut self) -> bool {
        if !self.option {
            return false;
        }
        self.plain += 1;
        self.plain_answer
    }

    /// The secondary-window (shortcut) handler: a shortcut key runs LYNX's shortcut and is
    /// consumed (the press and its repeat both count, the plugin sees none).
    pub fn shortcut_key_taken(&mut self) -> bool {
        self.shortcuts += 1;
        true
    }
}

impl KeyTestHost for WindowsKeyTestHost {
    fn root(&mut self) -> u64 {
        self.root as usize as u64
    }
    fn deepest_child(&mut self, parent: u64) -> u64 {
        let child = deepest_child(parent as usize as Hwnd);
        self.view = child;
        child as usize as u64
    }
    fn attach(&mut self, view: u64) -> bool {
        self.view = view as usize as Hwnd;
        DOWN.store(0, Ordering::Relaxed);
        UP.store(0, Ordering::Relaxed);
        unsafe {
            let old = SetWindowLongPtrW(self.view, GWLP_WNDPROC, count_keys as usize as isize);
            OLD_PROC.store(old, Ordering::Relaxed);
            SetFocus(self.view);
            old != 0
        }
    }
    fn detach(&mut self, view: u64) {
        let view = view as usize as Hwnd;
        unsafe {
            let old = OLD_PROC.swap(0, Ordering::Relaxed);
            if old != 0 {
                SetWindowLongPtrW(view, GWLP_WNDPROC, old);
            }
        }
    }
    fn post_press(&mut self, view: u64, key: u32) {
        let to = view as usize as Hwnd;
        for (down, repeat) in [(true, false), (true, true), (false, false)] {
            let scan = unsafe { MapVirtualKeyW(key, MAPVK_VK_TO_VSC) } as isize;
            let l = 1isize
                | (scan << 16)
                | if repeat || !down { 1 << 30 } else { 0 }
                | if down { 0 } else { 1 << 31 };
            unsafe {
                PostMessageW(to, if down { WM_KEYDOWN } else { WM_KEYUP }, key as usize, l);
            }
        }
    }
    fn counts(&self) -> Counts {
        Counts {
            down: DOWN.load(Ordering::Relaxed),
            up: UP.load(Ordering::Relaxed),
            plain: self.plain,
            left: self.left,
            shortcuts: self.shortcuts,
        }
    }
    fn reset_counts(&mut self) {
        DOWN.store(0, Ordering::Relaxed);
        UP.store(0, Ordering::Relaxed);
        self.plain = 0;
        self.left = 0;
        self.shortcuts = 0;
    }
    fn has_focus(&self) -> bool {
        unsafe { !GetFocus().is_null() }
    }
    fn focus(&mut self, view: u64) {
        unsafe {
            SetFocus(view as usize as Hwnd);
        }
    }
    fn focus_class(&self) -> String {
        let mut name = [0u16; 64];
        let target = unsafe { GetFocus() };
        let target = if target.is_null() { self.view } else { target };
        if target.is_null() {
            return String::new();
        }
        let n = unsafe { GetClassNameW(target, name.as_mut_ptr(), 63) };
        String::from_utf16_lossy(&name[..n.max(0) as usize])
    }
    fn set_option(&mut self, on: bool) {
        self.option = on;
    }
    fn set_plain_answer(&mut self, takes: bool) {
        self.plain_answer = takes;
    }
    fn create_text_field(&mut self, parent: u64) -> u64 {
        let class = wide("EDIT");
        let style = WS_CHILD | WS_VISIBLE | WS_BORDER;
        let field = unsafe {
            CreateWindowExW(
                0,
                class.as_ptr(),
                std::ptr::null(),
                style,
                0,
                0,
                60,
                20,
                parent as usize as Hwnd,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        field as usize as u64
    }
    fn destroy_text_field(&mut self, field: u64) {
        unsafe {
            DestroyWindow(field as usize as Hwnd);
        }
    }
}

// (the option and answer are read by the JUCE key handlers, which are host glue)
impl WindowsKeyTestHost {
    pub fn option(&self) -> bool {
        self.option
    }
    pub fn plain_answer(&self) -> bool {
        self.plain_answer
    }
}


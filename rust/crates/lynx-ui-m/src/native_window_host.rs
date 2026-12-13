//! The native [`WindowHost`] for this crate: Linux / BSD X11 through libX11 loaded at run time (the same shim
//! pattern as `lynx-platform::native_embed`), a Win32 window on Windows, an `NSWindow` on macOS.
//!
//! All OS calls are `unsafe`: the caller creates and drives windows on the UI thread, inside the toolkit's window
//! lock (X11), and while the display / window lives. The host owns what it creates and destroys it on `Drop`.

use crate::window_host::WindowHost;

#[cfg(target_os = "linux")]
pub use x11::X11WindowHost as NativeWindowHost;
#[cfg(windows)]
pub use win32::Win32WindowHost as NativeWindowHost;
#[cfg(target_os = "macos")]
pub use cocoa::CocoaWindowHost as NativeWindowHost;

// --- Linux / BSD: Xlib loaded at run time ------------------------------------------------------------------------

#[cfg(target_os = "linux")]
mod x11 {
    use super::WindowHost;
    use crate::window_host::{Rect, WindowSpec};
    use std::collections::BTreeSet;
    use std::ffi::{c_char, c_int, c_uint, c_ulong, c_void, CString};
    use std::sync::OnceLock;

    pub type Display = c_void;
    pub type Window = c_ulong;
    type Time = c_ulong;

    const RTLD_NOW: c_int = 2;
    const RTLD_LOCAL: c_int = 0;
    const REVERT_TO_PARENT: c_int = 2;
    const CURRENT_TIME: Time = 0;

    #[link(name = "dl")]
    unsafe extern "C" {
        fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    }

    struct Xlib {
        open_display: unsafe extern "C" fn(*const c_char) -> *mut Display,
        close_display: unsafe extern "C" fn(*mut Display) -> c_int,
        default_screen: unsafe extern "C" fn(*mut Display) -> c_int,
        root_window: unsafe extern "C" fn(*mut Display, c_int) -> Window,
        create_simple_window:
            unsafe extern "C" fn(*mut Display, Window, c_int, c_int, c_uint, c_uint, c_uint, c_ulong, c_ulong) -> Window,
        destroy_window: unsafe extern "C" fn(*mut Display, Window) -> c_int,
        map_window: unsafe extern "C" fn(*mut Display, Window) -> c_int,
        unmap_window: unsafe extern "C" fn(*mut Display, Window) -> c_int,
        move_resize_window: unsafe extern "C" fn(*mut Display, Window, c_int, c_int, c_uint, c_uint) -> c_int,
        store_name: unsafe extern "C" fn(*mut Display, Window, *const c_char) -> c_int,
        set_input_focus: unsafe extern "C" fn(*mut Display, Window, c_int, Time) -> c_int,
        raise_window: unsafe extern "C" fn(*mut Display, Window) -> c_int,
        flush: unsafe extern "C" fn(*mut Display) -> c_int,
        sync: unsafe extern "C" fn(*mut Display, c_int) -> c_int,
        display_width: unsafe extern "C" fn(*mut Display, c_int) -> c_int,
        display_width_mm: unsafe extern "C" fn(*mut Display, c_int) -> c_int,
    }

    // The table holds immutable function pointers; the Xlib calls still need the toolkit lock, held by the caller.
    unsafe impl Send for Xlib {}
    unsafe impl Sync for Xlib {}

    fn symbol(handle: *mut c_void, name: &[u8]) -> *mut c_void {
        debug_assert_eq!(name.last(), Some(&0));
        // SAFETY: handle from dlopen, name a NUL-terminated string.
        unsafe { dlsym(handle, name.as_ptr() as *const c_char) }
    }

    fn load() -> Option<Xlib> {
        // SAFETY: RTLD_NOW | RTLD_LOCAL on the system Xlib; it stays loaded for the process.
        unsafe {
            let handle = dlopen(b"libX11.so.6\0".as_ptr() as *const c_char, RTLD_NOW | RTLD_LOCAL);
            if handle.is_null() {
                return None;
            }
            macro_rules! get {
                ($name:literal, $ty:ty) => {{
                    let p = symbol(handle, $name);
                    if p.is_null() {
                        return None;
                    }
                    std::mem::transmute::<*mut c_void, $ty>(p)
                }};
            }
            Some(Xlib {
                open_display: get!(b"XOpenDisplay\0", unsafe extern "C" fn(*const c_char) -> *mut Display),
                close_display: get!(b"XCloseDisplay\0", unsafe extern "C" fn(*mut Display) -> c_int),
                default_screen: get!(b"XDefaultScreen\0", unsafe extern "C" fn(*mut Display) -> c_int),
                root_window: get!(b"XRootWindow\0", unsafe extern "C" fn(*mut Display, c_int) -> Window),
                create_simple_window: get!(
                    b"XCreateSimpleWindow\0",
                    unsafe extern "C" fn(*mut Display, Window, c_int, c_int, c_uint, c_uint, c_uint, c_ulong, c_ulong) -> Window
                ),
                destroy_window: get!(b"XDestroyWindow\0", unsafe extern "C" fn(*mut Display, Window) -> c_int),
                map_window: get!(b"XMapWindow\0", unsafe extern "C" fn(*mut Display, Window) -> c_int),
                unmap_window: get!(b"XUnmapWindow\0", unsafe extern "C" fn(*mut Display, Window) -> c_int),
                move_resize_window: get!(
                    b"XMoveResizeWindow\0",
                    unsafe extern "C" fn(*mut Display, Window, c_int, c_int, c_uint, c_uint) -> c_int
                ),
                store_name: get!(b"XStoreName\0", unsafe extern "C" fn(*mut Display, Window, *const c_char) -> c_int),
                set_input_focus: get!(
                    b"XSetInputFocus\0",
                    unsafe extern "C" fn(*mut Display, Window, c_int, Time) -> c_int
                ),
                raise_window: get!(b"XRaiseWindow\0", unsafe extern "C" fn(*mut Display, Window) -> c_int),
                flush: get!(b"XFlush\0", unsafe extern "C" fn(*mut Display) -> c_int),
                sync: get!(b"XSync\0", unsafe extern "C" fn(*mut Display, c_int) -> c_int),
                display_width: get!(b"XDisplayWidth\0", unsafe extern "C" fn(*mut Display, c_int) -> c_int),
                display_width_mm: get!(b"XDisplayWidthMM\0", unsafe extern "C" fn(*mut Display, c_int) -> c_int),
            })
        }
    }

    fn xlib() -> Option<&'static Xlib> {
        static XLIB: OnceLock<Option<Xlib>> = OnceLock::new();
        XLIB.get_or_init(load).as_ref()
    }

    /// An X11 window id (0: the display could not be opened).
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
    pub struct X11Window(pub u64);

    /// A real X11 window host: one `Display` for the host, one top-level window per handle.
    pub struct X11WindowHost {
        x: Option<&'static Xlib>,
        display: *mut Display,
        screen: c_int,
        dpi_scale: f64,
        windows: BTreeSet<u64>,
    }

    impl Default for X11WindowHost {
        fn default() -> Self {
            Self::new()
        }
    }

    impl X11WindowHost {
        pub fn new() -> Self {
            let Some(x) = xlib() else {
                return Self { x: None, display: std::ptr::null_mut(), screen: 0, dpi_scale: 1.0, windows: BTreeSet::new() };
            };
            // SAFETY: Xlib loaded; the caller uses the host on the UI thread inside the toolkit's X11 lock.
            unsafe {
                let display = (x.open_display)(std::ptr::null());
                if display.is_null() {
                    return Self { x: Some(x), display, screen: 0, dpi_scale: 1.0, windows: BTreeSet::new() };
                }
                let screen = (x.default_screen)(display);
                let width = (x.display_width)(display, screen).max(1);
                let width_mm = (x.display_width_mm)(display, screen).max(1);
                let dpi = width as f64 * 25.4 / width_mm as f64;
                Self { x: Some(x), display, screen, dpi_scale: (dpi / 96.0).clamp(0.5, 8.0), windows: BTreeSet::new() }
            }
        }

        pub fn is_available(&self) -> bool {
            !self.display.is_null()
        }

        fn alive(&self, window: X11Window) -> bool {
            window.0 != 0 && self.windows.contains(&window.0)
        }
    }

    impl WindowHost for X11WindowHost {
        type Handle = X11Window;

        fn create(&mut self, spec: WindowSpec) -> Self::Handle {
            let Some(x) = self.x else { return X11Window(0) };
            if self.display.is_null() {
                return X11Window(0);
            }
            let place = spec.place.unwrap_or(Rect::new(0, 0, spec.size.0, spec.size.1));
            // SAFETY: display alive; the caller is on the UI thread inside the toolkit's X11 lock.
            unsafe {
                let root = (x.root_window)(self.display, self.screen);
                let window = (x.create_simple_window)(
                    self.display,
                    root,
                    place.x,
                    place.y,
                    place.w.max(1) as c_uint,
                    place.h.max(1) as c_uint,
                    0,
                    0,
                    0,
                );
                if window == 0 {
                    return X11Window(0);
                }
                if !spec.title.is_empty() {
                    let title = CString::new(spec.title.replace('\0', " ")).unwrap_or_default();
                    (x.store_name)(self.display, window, title.as_ptr());
                }
                (x.flush)(self.display);
                self.windows.insert(window as u64);
                X11Window(window as u64)
            }
        }

        fn show(&mut self, window: Self::Handle) {
            if let (Some(x), true) = (self.x, self.alive(window)) {
                // SAFETY: the window is ours and alive.
                unsafe {
                    (x.map_window)(self.display, window.0 as Window);
                    (x.raise_window)(self.display, window.0 as Window);
                    (x.flush)(self.display);
                }
            }
        }

        fn hide(&mut self, window: Self::Handle) {
            if let (Some(x), true) = (self.x, self.alive(window)) {
                // SAFETY: the window is ours and alive.
                unsafe {
                    (x.unmap_window)(self.display, window.0 as Window);
                    (x.flush)(self.display);
                }
            }
        }

        fn close(&mut self, window: Self::Handle) {
            if let (Some(x), true) = (self.x, self.alive(window)) {
                // SAFETY: the window is ours, destroyed once and forgotten.
                unsafe {
                    (x.destroy_window)(self.display, window.0 as Window);
                    (x.flush)(self.display);
                }
                self.windows.remove(&window.0);
            }
        }

        fn resize(&mut self, window: Self::Handle, bounds: Rect) {
            if let (Some(x), true) = (self.x, self.alive(window)) {
                // SAFETY: the window is ours and alive.
                unsafe {
                    (x.move_resize_window)(
                        self.display,
                        window.0 as Window,
                        bounds.x,
                        bounds.y,
                        bounds.w.max(1) as c_uint,
                        bounds.h.max(1) as c_uint,
                    );
                    (x.flush)(self.display);
                }
            }
        }

        fn focus(&mut self, window: Self::Handle) {
            if let (Some(x), true) = (self.x, self.alive(window)) {
                // SAFETY: the window is ours and alive.
                unsafe {
                    (x.set_input_focus)(self.display, window.0 as Window, REVERT_TO_PARENT, CURRENT_TIME);
                    (x.flush)(self.display);
                }
            }
        }

        fn dpi_scale(&mut self, _window: Self::Handle) -> f64 {
            self.dpi_scale
        }
    }

    impl Drop for X11WindowHost {
        fn drop(&mut self) {
            if let Some(x) = self.x {
                for w in std::mem::take(&mut self.windows) {
                    // SAFETY: every window is ours and destroyed once.
                    unsafe {
                        (x.destroy_window)(self.display, w as Window);
                    }
                }
                if !self.display.is_null() {
                    // SAFETY: the display was opened by new() and is closed once.
                    unsafe {
                        (x.sync)(self.display, 0);
                        (x.close_display)(self.display);
                    }
                }
            }
        }
    }
}

// --- Windows: a Win32 top-level window ----------------------------------------------------------------------------

#[cfg(windows)]
mod win32 {
    use super::WindowHost;
    use crate::window_host::{Rect, WindowSpec};
    use std::collections::BTreeSet;
    use std::ffi::c_void;

    type Hwnd = *mut c_void;
    type Hinstance = *mut c_void;
    type Lpcwstr = *const u16;
    type Bool = i32;
    type Dword = u32;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn CreateWindowExW(
            ex_style: Dword,
            class_name: Lpcwstr,
            window_name: Lpcwstr,
            style: Dword,
            x: i32,
            y: i32,
            w: i32,
            h: i32,
            parent: Hwnd,
            menu: *mut c_void,
            instance: Hinstance,
            param: *mut c_void,
        ) -> Hwnd;
        fn DestroyWindow(hwnd: Hwnd) -> Bool;
        fn ShowWindow(hwnd: Hwnd, command: i32) -> Bool;
        fn MoveWindow(hwnd: Hwnd, x: i32, y: i32, w: i32, h: i32, repaint: Bool) -> Bool;
        fn SetForegroundWindow(hwnd: Hwnd) -> Bool;
        fn SetFocus(hwnd: Hwnd) -> Hwnd;
        fn GetDpiForWindow(hwnd: Hwnd) -> Dword;
    }

    const WS_OVERLAPPEDWINDOW: Dword = 0x00CF_0000;
    const SW_HIDE: i32 = 0;
    const SW_SHOW: i32 = 5;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// A Win32 window (the handle is the HWND).
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
    pub struct Win32Window(pub usize);

    pub struct Win32WindowHost {
        windows: BTreeSet<usize>,
    }

    impl Default for Win32WindowHost {
        fn default() -> Self {
            Self::new()
        }
    }

    impl Win32WindowHost {
        pub fn new() -> Self {
            Self { windows: BTreeSet::new() }
        }
    }

    impl WindowHost for Win32WindowHost {
        type Handle = Win32Window;

        fn create(&mut self, spec: WindowSpec) -> Self::Handle {
            let place = spec.place.unwrap_or(Rect::new(0, 0, spec.size.0, spec.size.1));
            let class = wide("STATIC");
            let title = wide(&spec.title);
            // SAFETY: user32 calls; the window lives until close() or Drop.
            unsafe {
                let hwnd = CreateWindowExW(
                    0,
                    class.as_ptr(),
                    title.as_ptr(),
                    WS_OVERLAPPEDWINDOW,
                    place.x,
                    place.y,
                    place.w.max(1),
                    place.h.max(1),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                );
                if hwnd.is_null() {
                    return Win32Window(0);
                }
                self.windows.insert(hwnd as usize);
                Win32Window(hwnd as usize)
            }
        }

        fn show(&mut self, window: Self::Handle) {
            if self.windows.contains(&window.0) {
                // SAFETY: the HWND is ours and alive.
                unsafe {
                    ShowWindow(window.0 as Hwnd, SW_SHOW);
                }
            }
        }
        fn hide(&mut self, window: Self::Handle) {
            if self.windows.contains(&window.0) {
                // SAFETY: the HWND is ours and alive.
                unsafe {
                    ShowWindow(window.0 as Hwnd, SW_HIDE);
                }
            }
        }
        fn close(&mut self, window: Self::Handle) {
            if self.windows.remove(&window.0) {
                // SAFETY: the HWND is ours, destroyed once.
                unsafe {
                    DestroyWindow(window.0 as Hwnd);
                }
            }
        }
        fn resize(&mut self, window: Self::Handle, bounds: Rect) {
            if self.windows.contains(&window.0) {
                // SAFETY: the HWND is ours and alive.
                unsafe {
                    MoveWindow(window.0 as Hwnd, bounds.x, bounds.y, bounds.w.max(1), bounds.h.max(1), 1);
                }
            }
        }
        fn focus(&mut self, window: Self::Handle) {
            if self.windows.contains(&window.0) {
                // SAFETY: the HWND is ours and alive.
                unsafe {
                    SetForegroundWindow(window.0 as Hwnd);
                    SetFocus(window.0 as Hwnd);
                }
            }
        }
        fn dpi_scale(&mut self, window: Self::Handle) -> f64 {
            // SAFETY: the HWND is ours or 0 (GetDpiForWindow answers the system DPI for 0).
            let dpi = unsafe { GetDpiForWindow(window.0 as Hwnd) };
            if dpi == 0 { 1.0 } else { dpi as f64 / 96.0 }
        }
    }

    impl Drop for Win32WindowHost {
        fn drop(&mut self) {
            for w in std::mem::take(&mut self.windows) {
                // SAFETY: every HWND is ours and destroyed once.
                unsafe {
                    DestroyWindow(w as Hwnd);
                }
            }
        }
    }
}

// --- macOS: an NSWindow through the Objective-C runtime -----------------------------------------------------------

#[cfg(target_os = "macos")]
mod cocoa {
    use super::WindowHost;
    use crate::window_host::{Rect, WindowSpec};
    use std::collections::BTreeSet;
    use std::ffi::{c_char, c_void};

    type Id = *mut c_void;
    type Sel = *mut c_void;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct CgPoint {
        x: f64,
        y: f64,
    }
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct CgSize {
        width: f64,
        height: f64,
    }
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct CgRect {
        origin: CgPoint,
        size: CgSize,
    }

    unsafe extern "C" {
        fn objc_getClass(name: *const c_char) -> Id;
        fn sel_registerName(name: *const c_char) -> Sel;
        fn objc_msgSend() -> Id; // cast per call
    }

    fn sel(name: &str) -> Sel {
        let text = std::ffi::CString::new(name).unwrap_or_default();
        // SAFETY: NUL-terminated selector name.
        unsafe { sel_registerName(text.as_ptr()) }
    }

    fn class(name: &str) -> Id {
        let text = std::ffi::CString::new(name).unwrap_or_default();
        // SAFETY: NUL-terminated class name.
        unsafe { objc_getClass(text.as_ptr()) }
    }

    fn send0(obj: Id, selector: Sel) -> Id {
        // SAFETY: the selector returns an object and takes no argument.
        unsafe { std::mem::transmute::<unsafe extern "C" fn() -> Id, unsafe extern "C" fn(Id, Sel) -> Id>(objc_msgSend)(obj, selector) }
    }

    fn send_obj_arg(obj: Id, selector: Sel, arg: Id) -> Id {
        // SAFETY: the selector takes one object argument and returns an object (or void, whose result is ignored).
        unsafe { std::mem::transmute::<unsafe extern "C" fn() -> Id, unsafe extern "C" fn(Id, Sel, Id) -> Id>(objc_msgSend)(obj, selector, arg) }
    }

    fn send_rect(obj: Id, selector: Sel, r: CgRect) {
        // SAFETY: the selector takes one CGRect by value and returns void.
        unsafe { std::mem::transmute::<unsafe extern "C" fn() -> Id, unsafe extern "C" fn(Id, Sel, CgRect)>(objc_msgSend)(obj, selector, r) };
    }

    fn send_f64(obj: Id, selector: Sel) -> f64 {
        // SAFETY: the selector returns a CGFloat and takes no argument.
        unsafe { std::mem::transmute::<unsafe extern "C" fn() -> Id, unsafe extern "C" fn(Id, Sel) -> f64>(objc_msgSend)(obj, selector) }
    }

    /// An `NSWindow*`.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
    pub struct CocoaWindow(pub usize);

    pub struct CocoaWindowHost {
        windows: BTreeSet<usize>,
    }

    impl Default for CocoaWindowHost {
        fn default() -> Self {
            Self::new()
        }
    }

    impl CocoaWindowHost {
        pub fn new() -> Self {
            Self { windows: BTreeSet::new() }
        }
    }

    impl WindowHost for CocoaWindowHost {
        type Handle = CocoaWindow;

        fn create(&mut self, spec: WindowSpec) -> Self::Handle {
            let place = spec.place.unwrap_or(Rect::new(0, 0, spec.size.0, spec.size.1));
            // SAFETY: the Objective-C runtime; the caller is on the main thread.
            unsafe {
                let window_class = class("NSWindow");
                if window_class.is_null() {
                    return CocoaWindow(0);
                }
                let allocated = send0(window_class, sel("alloc"));
                let frame = CgRect {
                    origin: CgPoint { x: place.x as f64, y: place.y as f64 },
                    size: CgSize { width: place.w.max(1) as f64, height: place.h.max(1) as f64 },
                };
                // titled | closable | miniaturizable | resizable, buffered backing, not deferred
                let init: unsafe extern "C" fn(Id, Sel, CgRect, u64, u64, bool) -> Id = std::mem::transmute(objc_msgSend);
                let window = init(allocated, sel("initWithContentRect:styleMask:backing:defer:"), frame, 15, 2, false);
                if window.is_null() {
                    return CocoaWindow(0);
                }
                let title = std::ffi::CString::new(spec.title.replace('\0', " ")).unwrap_or_default();
                let make_title: unsafe extern "C" fn(Id, Sel, *const c_char) -> Id = std::mem::transmute(objc_msgSend);
                let ns_title = make_title(send0(class("NSString"), sel("alloc")), sel("initWithUTF8String:"), title.as_ptr());
                if !ns_title.is_null() {
                    let _ = send_obj_arg(window, sel("setTitle:"), ns_title);
                }
                self.windows.insert(window as usize);
                CocoaWindow(window as usize)
            }
        }

        fn show(&mut self, window: Self::Handle) {
            if self.windows.contains(&window.0) {
                // SAFETY: the NSWindow is ours and alive; main thread.
                unsafe {
                    let _ = send_obj_arg(window.0 as Id, sel("makeKeyAndOrderFront:"), std::ptr::null_mut());
                }
            }
        }
        fn hide(&mut self, window: Self::Handle) {
            if self.windows.contains(&window.0) {
                // SAFETY: the NSWindow is ours and alive.
                unsafe {
                    let _ = send_obj_arg(window.0 as Id, sel("orderOut:"), std::ptr::null_mut());
                }
            }
        }
        fn close(&mut self, window: Self::Handle) {
            if self.windows.remove(&window.0) {
                // SAFETY: the NSWindow is ours, closed once.
                unsafe {
                    let _ = send0(window.0 as Id, sel("close"));
                }
            }
        }
        fn resize(&mut self, window: Self::Handle, bounds: Rect) {
            if self.windows.contains(&window.0) {
                let frame = CgRect {
                    origin: CgPoint { x: bounds.x as f64, y: bounds.y as f64 },
                    size: CgSize { width: bounds.w.max(1) as f64, height: bounds.h.max(1) as f64 },
                };
                // SAFETY: the NSWindow is ours and alive.
                unsafe {
                    let set_frame: unsafe extern "C" fn(Id, Sel, CgRect, bool) = std::mem::transmute(objc_msgSend);
                    set_frame(window.0 as Id, sel("setFrame:display:"), frame, true);
                }
            }
        }
        fn focus(&mut self, window: Self::Handle) {
            if self.windows.contains(&window.0) {
                // SAFETY: the NSWindow is ours and alive.
                unsafe {
                    let _ = send0(window.0 as Id, sel("makeKeyWindow"));
                }
            }
        }
        fn dpi_scale(&mut self, _window: Self::Handle) -> f64 {
            // SAFETY: +[NSScreen mainScreen] and its backingScaleFactor; main thread.
            unsafe {
                let screen = send0(class("NSScreen"), sel("mainScreen"));
                if screen.is_null() { 1.0 } else { send_f64(screen, sel("backingScaleFactor")) }
            }
        }
    }

    impl Drop for CocoaWindowHost {
        fn drop(&mut self) {
            for w in std::mem::take(&mut self.windows) {
                // SAFETY: every NSWindow is ours and closed once.
                unsafe {
                    let _ = send0(w as Id, sel("close"));
                }
            }
        }
    }
}

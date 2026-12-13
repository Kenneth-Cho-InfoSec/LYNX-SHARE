//! Port of `src/platform/NativeEmbed.{h,cpp}`: a native child view for a plugin's own editor, and the editor-scaling
//! marks.
//!
//! The C++ wraps JUCE components (HWNDComponent, NSViewComponent, XEmbedComponent). Here [`NativeEmbed`] creates the
//! native child itself behind [`NativeWindowHost`]:
//!   Windows  a child STATIC HWND inside the host's window (user32, `cfg(windows)`)
//!   macOS    a plain NSView (the Objective-C runtime, `cfg(target_os = "macos")`)
//!   Linux    an X11 window inside the host's window (libX11 loaded at run time; XEmbed lets the plugin reparent its
//!            own window into it). A Wayland session runs LYNX through XWayland, so this is the X11 path there too.
//!
//! The OS calls are `unsafe`: the caller creates the embed on the UI thread, inside the toolkit's X11 / window lock,
//! while the host window lives.

use std::ffi::c_void;

/// The rectangle the embed covers, in the host component's coordinates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WindowBounds {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// What [`NativeEmbed`] needs from the JUCE component that owns it (the C++ `getPeer()->getNativeHandle()` and
/// `getLocalBounds()`).
pub trait NativeWindowHost {
    /// X11 Window id (Linux/BSD), 0 when there is no peer yet.
    fn x11_parent_window(&self) -> u64 {
        0
    }
    /// HWND (Windows), null when there is no peer yet.
    fn hwnd(&self) -> *mut c_void {
        std::ptr::null_mut()
    }
    /// NSView* (macOS), null when there is no peer yet.
    fn ns_view(&self) -> *mut c_void {
        std::ptr::null_mut()
    }
    fn bounds(&self) -> WindowBounds;
}

/// The CLAP window API this platform uses (matches `CLAP_WINDOW_API_*`).
pub fn clap_window_api() -> &'static str {
    if cfg!(windows) {
        "win32"
    } else if cfg!(target_os = "macos") {
        "cocoa"
    } else {
        "x11"
    }
}

/// The marks `setEditorScaling` puts on an editor: DPI-unaware, and whether its reported size is in logical pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EditorScaling {
    pub dpi_unaware: bool,
    /// the C++ `lynxScaleEditorDimensions` property: set by either option
    pub scale_editor_dimensions: bool,
}

/// The marks for an editor (`setEditorScaling`), before it is told scale 1 so that it sizes itself again.
pub fn editor_scaling(dpi_unaware: bool, scale_dims: bool) -> EditorScaling {
    EditorScaling { dpi_unaware, scale_editor_dimensions: dpi_unaware || scale_dims }
}

impl EditorScaling {
    /// The scale a reported editor size is divided by (1 for a marked editor).
    pub fn size_scale(&self, primary_scale: f64) -> f64 {
        if self.scale_editor_dimensions { 1.0 } else { primary_scale }
    }

    /// The scale the plugin is told (1 for a DPI-unaware editor).
    pub fn content_scale(&self, primary_scale: f64) -> f64 {
        if self.dpi_unaware { 1.0 } else { primary_scale }
    }
}

/// The native child view. Created once the host has a peer window; safe to call again after it succeeded.
pub struct NativeEmbed {
    handle: usize,
    created: bool,
    #[cfg(all(unix, not(target_os = "macos")))]
    x11: Option<X11Embed>,
}

impl Default for NativeEmbed {
    fn default() -> Self {
        Self::new()
    }
}

impl NativeEmbed {
    pub fn new() -> Self {
        Self {
            handle: 0,
            created: false,
            #[cfg(all(unix, not(target_os = "macos")))]
            x11: None,
        }
    }

    /// Creates the native view once the host is inside a window on screen; false until then.
    pub fn create(&mut self, host: &dyn NativeWindowHost) -> bool {
        if self.created {
            return true;
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            let parent = host.x11_parent_window();
            if parent == 0 {
                return false;
            }
            let b = host.bounds();
            if let Some(x) = X11Embed::create(parent, b.width, b.height) {
                self.handle = x.window() as usize;
                self.x11 = Some(x);
                self.created = true;
                return true;
            }
            false
        }
        #[cfg(windows)]
        {
            let parent = host.hwnd();
            if parent.is_null() {
                return false;
            }
            let b = host.bounds();
            match windows_embed::create(parent, b.width, b.height) {
                Some(hwnd) => {
                    self.handle = hwnd as usize;
                    self.created = true;
                    true
                }
                None => false,
            }
        }
        #[cfg(target_os = "macos")]
        {
            if host.ns_view().is_null() {
                return false;
            }
            match macos_embed::create(host.bounds()) {
                Some(view) => {
                    self.handle = view as usize;
                    self.created = true;
                    true
                }
                None => false,
            }
        }
    }

    pub fn is_created(&self) -> bool {
        self.created && self.handle != 0
    }

    /// The native parent for the plugin: HWND (Windows), NSView* (macOS), X11 Window id (Linux).
    pub fn native_handle(&self) -> *mut c_void {
        self.handle as *mut c_void
    }

    pub fn x11_window(&self) -> u64 {
        if cfg!(all(unix, not(target_os = "macos"))) { self.handle as u64 } else { 0 }
    }

    /// The embed follows the component's bounds.
    pub fn resized(&mut self, host: &dyn NativeWindowHost) {
        if !self.created {
            return;
        }
        let b = host.bounds();
        #[cfg(all(unix, not(target_os = "macos")))]
        if let Some(x) = &self.x11 {
            x.resize(b.width, b.height);
        }
        #[cfg(windows)]
        {
            let _ = b;
            windows_embed::resize(self.handle as *mut c_void, b.width, b.height);
        }
        #[cfg(target_os = "macos")]
        {
            let _ = b;
            macos_embed::resize(self.handle as *mut c_void, b.width, b.height);
        }
    }
}

impl Drop for NativeEmbed {
    fn drop(&mut self) {
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            self.x11 = None;
        }
        #[cfg(windows)]
        {
            if self.created {
                windows_embed::destroy(self.handle as *mut c_void);
            }
        }
        #[cfg(target_os = "macos")]
        {
            if self.created {
                macos_embed::destroy(self.handle as *mut c_void);
            }
        }
    }
}

// --- Linux / BSD: Xlib loaded at run time -------------------------------------------------------------------------

#[cfg(all(unix, not(target_os = "macos")))]
mod xlib {
    use super::WindowBounds;
    use std::ffi::{c_char, c_int, c_uint, c_ulong, c_void};
    use std::sync::OnceLock;

    pub type Display = c_void;
    pub type Window = c_ulong;

    pub struct Xlib {
        open_display: unsafe extern "C" fn(*const c_char) -> *mut Display,
        close_display: unsafe extern "C" fn(*mut Display) -> c_int,
        create_simple_window:
            unsafe extern "C" fn(*mut Display, Window, c_int, c_int, c_uint, c_uint, c_uint, c_ulong, c_ulong) -> Window,
        destroy_window: unsafe extern "C" fn(*mut Display, Window) -> c_int,
        map_window: unsafe extern "C" fn(*mut Display, Window) -> c_int,
        resize_window: unsafe extern "C" fn(*mut Display, Window, c_uint, c_uint) -> c_int,
        flush: unsafe extern "C" fn(*mut Display) -> c_int,
    }

    // The table holds immutable function pointers; Xlib calls themselves still need the toolkit's lock, which the
    // caller holds (documented on NativeEmbed).
    unsafe impl Send for Xlib {}
    unsafe impl Sync for Xlib {}

    fn symbol(handle: *mut c_void, name: &[u8]) -> *mut c_void {
        debug_assert_eq!(name.last(), Some(&0));
        // SAFETY: handle from dlopen, name a NUL-terminated string.
        unsafe { libc::dlsym(handle, name.as_ptr() as *const c_char) }
    }

    fn load() -> Option<Xlib> {
        // SAFETY: RTLD_NOW | RTLD_LOCAL on the system Xlib; the library stays loaded for the process (the handle is
        // intentionally not dlclose'd, as JUCE also keeps it).
        unsafe {
            let handle = libc::dlopen(b"libX11.so.6\0".as_ptr() as *const c_char, libc::RTLD_NOW | libc::RTLD_LOCAL);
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
                create_simple_window: get!(
                    b"XCreateSimpleWindow\0",
                    unsafe extern "C" fn(*mut Display, Window, c_int, c_int, c_uint, c_uint, c_uint, c_ulong, c_ulong) -> Window
                ),
                destroy_window: get!(b"XDestroyWindow\0", unsafe extern "C" fn(*mut Display, Window) -> c_int),
                map_window: get!(b"XMapWindow\0", unsafe extern "C" fn(*mut Display, Window) -> c_int),
                resize_window: get!(b"XResizeWindow\0", unsafe extern "C" fn(*mut Display, Window, c_uint, c_uint) -> c_int),
                flush: get!(b"XFlush\0", unsafe extern "C" fn(*mut Display) -> c_int),
            })
        }
    }

    pub fn get() -> Option<&'static Xlib> {
        static XLIB: OnceLock<Option<Xlib>> = OnceLock::new();
        XLIB.get_or_init(load).as_ref()
    }

    pub struct Owned {
        pub x: &'static Xlib,
        pub display: *mut Display,
        pub window: Window,
    }

    impl Owned {
        pub fn create(parent: Window, bounds: WindowBounds) -> Option<Self> {
            let x = get()?;
            let w = bounds.width.max(1) as c_uint;
            let h = bounds.height.max(1) as c_uint;
            // SAFETY: Xlib loaded; the caller is on the UI thread inside the toolkit's X11 lock (documented).
            unsafe {
                let display = (x.open_display)(std::ptr::null());
                if display.is_null() {
                    return None;
                }
                // black background (0) and a 0-pixel border
                let window = (x.create_simple_window)(display, parent, 0, 0, w, h, 0, 0, 0);
                if window == 0 {
                    (x.close_display)(display);
                    return None;
                }
                (x.map_window)(display, window);
                (x.flush)(display);
                Some(Self { x, display, window })
            }
        }

        pub fn resize(&self, width: i32, height: i32) {
            // SAFETY: the display and window are alive for self's lifetime.
            unsafe {
                (self.x.resize_window)(self.display, self.window, width.max(1) as c_uint, height.max(1) as c_uint);
                (self.x.flush)(self.display);
            }
        }
    }

    impl Drop for Owned {
        fn drop(&mut self) {
            // SAFETY: destroy the window we made and close the display we opened, once.
            unsafe {
                (self.x.destroy_window)(self.display, self.window);
                (self.x.flush)(self.display);
                (self.x.close_display)(self.display);
            }
        }
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
struct X11Embed {
    owned: xlib::Owned,
}

#[cfg(all(unix, not(target_os = "macos")))]
impl X11Embed {
    fn create(parent: u64, width: i32, height: i32) -> Option<Self> {
        xlib::Owned::create(parent, WindowBounds { width, height, ..WindowBounds::default() }).map(|owned| Self { owned })
    }

    fn resize(&self, width: i32, height: i32) {
        self.owned.resize(width, height);
    }

    #[allow(dead_code)]
    fn window(&self) -> u64 {
        self.owned.window as u64
    }
}

// --- Windows: a child STATIC window -------------------------------------------------------------------------------

#[cfg(windows)]
mod windows_embed {
    use std::ffi::c_void;

    type Hwnd = *mut c_void;
    type Hinstance = *mut c_void;
    type Hbrush = *mut c_void;
    type Hicon = *mut c_void;
    type Hcursor = *mut c_void;
    type Lpcwstr = *const u16;
    type Bool = i32;
    type Dword = u32;

    #[repr(C)]
    struct WndClassW {
        style: u32,
        lpfn_wnd_proc: Option<unsafe extern "system" fn(Hwnd, u32, usize, isize) -> isize>,
        cb_cls_extra: i32,
        cb_wnd_extra: i32,
        h_instance: Hinstance,
        h_icon: Hicon,
        h_cursor: Hcursor,
        hbr_background: Hbrush,
        lpsz_menu_name: Lpcwstr,
        lpsz_class_name: Lpcwstr,
    }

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
        fn MoveWindow(hwnd: Hwnd, x: i32, y: i32, w: i32, h: i32, repaint: Bool) -> Bool;
    }

    const WS_CHILD: Dword = 0x4000_0000;
    const WS_VISIBLE: Dword = 0x1000_0000;
    const WS_CLIPCHILDREN: Dword = 0x0200_0000;
    const WS_CLIPSIBLINGS: Dword = 0x0400_0000;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn create(parent: Hwnd, width: i32, height: i32) -> Option<Hwnd> {
        let class = wide("STATIC");
        // SAFETY: user32 calls with a live parent HWND from the host; the child lives until destroy().
        unsafe {
            let hwnd = CreateWindowExW(
                0,
                class.as_ptr(),
                wide("").as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
                0,
                0,
                width.max(1),
                height.max(1),
                parent,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            );
            (!hwnd.is_null()).then_some(hwnd)
        }
    }

    pub fn resize(hwnd: Hwnd, width: i32, height: i32) {
        // SAFETY: hwnd from create(), still alive.
        unsafe {
            MoveWindow(hwnd, 0, 0, width.max(1), height.max(1), 1);
        }
    }

    pub fn destroy(hwnd: Hwnd) {
        // SAFETY: hwnd from create(), destroyed once.
        unsafe {
            DestroyWindow(hwnd);
        }
    }
}

// --- macOS: a plain NSView ----------------------------------------------------------------------------------------

#[cfg(target_os = "macos")]
mod macos_embed {
    use std::ffi::{c_char, c_void};

    type Id = *mut c_void;
    type Sel = *mut c_void;

    #[repr(C)]
    struct CgPoint {
        x: f64,
        y: f64,
    }
    #[repr(C)]
    struct CgSize {
        width: f64,
        height: f64,
    }
    #[repr(C)]
    struct CgRect {
        origin: CgPoint,
        size: CgSize,
    }

    unsafe extern "C" {
        fn objc_getClass(name: *const c_char) -> Id;
        fn sel_registerName(name: *const c_char) -> Sel;
        fn objc_msgSend() -> Id; // cast per call, as the C++ does
    }

    fn send0(obj: Id, sel: Sel) -> Id {
        // SAFETY: the selector returns an object and takes no argument.
        unsafe { std::mem::transmute::<unsafe extern "C" fn() -> Id, unsafe extern "C" fn(Id, Sel) -> Id>(objc_msgSend)(obj, sel) }
    }
    fn send_rect(obj: Id, sel: Sel, r: CgRect) {
        // SAFETY: the selector takes one CGRect by value and returns void.
        unsafe {
            std::mem::transmute::<unsafe extern "C" fn() -> Id, unsafe extern "C" fn(Id, Sel, CgRect)>(objc_msgSend)(obj, sel, r)
        };
    }

    pub fn create(bounds: super::WindowBounds) -> Option<Id> {
        // SAFETY: Objective-C runtime calls with NUL-terminated names; the view is retained by the host.
        unsafe {
            let cls = objc_getClass(b"NSView\0".as_ptr() as *const c_char);
            if cls.is_null() {
                return None;
            }
            let view = send0(send0(cls, sel_registerName(b"alloc\0".as_ptr() as *const c_char)), sel_registerName(b"init\0".as_ptr() as *const c_char));
            if view.is_null() {
                return None;
            }
            let frame = CgRect {
                origin: CgPoint { x: bounds.x as f64, y: bounds.y as f64 },
                size: CgSize { width: bounds.width.max(1) as f64, height: bounds.height.max(1) as f64 },
            };
            let set_frame = sel_registerName(b"setFrame:\0".as_ptr() as *const c_char);
            send_rect(view, set_frame, frame);
            Some(view)
        }
    }

    pub fn resize(view: Id, width: i32, height: i32) {
        // SAFETY: view from create(), alive.
        unsafe {
            let frame = CgRect { origin: CgPoint { x: 0.0, y: 0.0 }, size: CgSize { width: width.max(1) as f64, height: height.max(1) as f64 } };
            send_rect(view, sel_registerName(b"setFrame:\0".as_ptr() as *const c_char), frame);
        }
    }

    pub fn destroy(view: Id) {
        // SAFETY: release the alloc/init reference once.
        unsafe {
            std::mem::transmute::<unsafe extern "C" fn() -> Id, unsafe extern "C" fn(Id, Sel)>(objc_msgSend)(view, sel_registerName(b"release\0".as_ptr() as *const c_char));
        }
    }
}

/// How many of the window `native_window` and the windows inside it are DPI-unaware, and how many there are.
/// `-1` where there is no such thing (not Windows, or no window).
pub fn dpi_unaware_window_count(native_window: *mut c_void) -> (i32, i32) {
    #[cfg(windows)]
    {
        return windows_dpi::count(native_window);
    }
    #[cfg(not(windows))]
    {
        let _ = native_window;
        (-1, 0)
    }
}

#[cfg(windows)]
mod windows_dpi {
    use std::ffi::c_void;

    type Hwnd = *mut c_void;
    type Lparam = isize;
    type Bool = i32;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn EnumChildWindows(parent: Hwnd, callback: Option<unsafe extern "system" fn(Hwnd, Lparam) -> Bool>, lparam: Lparam) -> Bool;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetModuleHandleW(name: *const u16) -> *mut c_void;
        fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
    }

    #[derive(Default)]
    struct Walk {
        get_context: Option<unsafe extern "system" fn(Hwnd) -> *mut c_void>,
        awareness: Option<unsafe extern "system" fn(*mut c_void) -> i32>,
        windows: i32,
        unaware: i32,
    }

    unsafe extern "system" fn count(hwnd: Hwnd, lparam: Lparam) -> Bool {
        let walk = unsafe { &mut *(lparam as *mut Walk) };
        walk.windows += 1;
        if let (Some(get), Some(aware)) = (walk.get_context, walk.awareness) {
            if unsafe { aware(get(hwnd)) } == 0 {
                walk.unaware += 1;
            }
        }
        1
    }

    pub fn count(native_window: *mut c_void) -> (i32, i32) {
        if native_window.is_null() {
            return (-1, 0);
        }
        // SAFETY: user32/kernel32 are loaded; the window handle is the host's live HWND.
        unsafe {
            let user32 = GetModuleHandleW(b"user32.dll\0".as_ptr() as *const u16);
            if user32.is_null() {
                return (-1, 0);
            }
            let get = GetProcAddress(user32, b"GetWindowDpiAwarenessContext\0".as_ptr());
            let aware = GetProcAddress(user32, b"GetAwarenessFromDpiAwarenessContext\0".as_ptr());
            if get.is_null() || aware.is_null() {
                return (-1, 0);
            }
            let mut walk = Walk {
                get_context: Some(std::mem::transmute(get)),
                awareness: Some(std::mem::transmute(aware)),
                ..Walk::default()
            };
            count(native_window, &mut walk as *mut Walk as Lparam);
            EnumChildWindows(native_window, Some(count), &mut walk as *mut Walk as Lparam);
            (walk.unaware, walk.windows)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_api_per_platform() {
        let expected = if cfg!(windows) { "win32" } else if cfg!(target_os = "macos") { "cocoa" } else { "x11" };
        assert_eq!(clap_window_api(), expected);
    }

    #[test]
    fn editor_scaling_marks_and_scales() {
        // an unmarked editor is sized as before: everything by the display's scale
        let plain = EditorScaling::default();
        assert_eq!(plain.size_scale(1.5), 1.5);
        assert_eq!(plain.content_scale(1.5), 1.5);
        // DPI-unaware: the plugin is told 1, its size is in the window's pixels
        let unaware = editor_scaling(true, false);
        assert!(unaware.scale_editor_dimensions);
        assert_eq!(unaware.size_scale(1.5), 1.0);
        assert_eq!(unaware.content_scale(1.5), 1.0);
        // "Scale editor dimensions": size taken as logical pixels, content scale still the display's
        let dims = editor_scaling(false, true);
        assert_eq!(dims.size_scale(1.5), 1.0);
        assert_eq!(dims.content_scale(1.5), 1.5);
        // either option marks the dimensions
        assert!(editor_scaling(false, true).scale_editor_dimensions);
        assert!(!editor_scaling(false, false).scale_editor_dimensions);
    }

    struct NoPeer;
    impl NativeWindowHost for NoPeer {
        fn bounds(&self) -> WindowBounds {
            WindowBounds { width: 100, height: 50, ..WindowBounds::default() }
        }
    }

    #[test]
    fn no_peer_means_no_native_view() {
        let mut embed = NativeEmbed::new();
        assert!(!embed.create(&NoPeer));
        assert!(!embed.is_created());
        assert_eq!(embed.x11_window(), 0);
        embed.resized(&NoPeer); // nothing to resize
        assert_eq!(dpi_unaware_window_count(std::ptr::null_mut()), (-1, 0));
    }
}

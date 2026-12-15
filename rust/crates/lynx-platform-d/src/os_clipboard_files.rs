//! Port of `src/platform/OsClipboardFiles.{h,cpp}` (issue #366, round 190tp): the files on the system clipboard
//! (a file manager's Copy), for Ctrl+V. `core/OsPaste.h` holds the rules (`lynx_platform::os_paste`); this module
//! reads each system and decides which clipboard a paste takes.
//!
//! - Windows: `CF_HDROP` (Explorer's Copy); the token is `GetClipboardSequenceNumber`.
//! - macOS: NSPasteboard's file URLs (Finder's Copy); the token is the pasteboard's `changeCount`.
//! - Linux/BSD: X11 `CLIPBOARD` as `text/uri-list`, then `x-special/gnome-copied-files` (a Wayland session runs
//!   LYNX through XWayland); the token is the owner and the list itself.
//! - everywhere: the clipboard's text when it is only file:// URIs or absolute paths (the fallback).
//!
//! Only files that exist are returned. The C++ is message-thread only because it shares JUCE's display and
//! message window; here each X11 read opens its own connection and the state is a `Mutex`, so these are
//! callable from any thread (providers must not call back into this module: they run under the state lock,
//! as in the sibling `lynx_platform::clipboard`).
//!
//! `lynx-platform` already has a `clipboard` module covering most of this with command-line tools
//! (`wl-paste`/`xclip`/`xsel`/`pbpaste`); this port keeps the C++'s own readers instead: direct X11
//! selection requests (loaded the way JUCE's `X11Symbols` loads libX11: `dlopen` at run time, no link-time
//! `-lX11`), `OpenClipboard`/`CF_HDROP` on Windows and NSPasteboard on macOS. All are `cfg`-gated `unsafe`
//! with documented safety; the selection, parsing and state logic is portable and tested on Linux.

use lynx_platform::os_paste::{self, Source};
#[cfg(any(target_os = "linux", target_os = "dragonfly", target_os = "freebsd", target_os = "netbsd", target_os = "openbsd"))]
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
#[cfg(any(target_os = "linux", target_os = "dragonfly", target_os = "freebsd", target_os = "netbsd", target_os = "openbsd", test))]
use std::sync::Arc;
use std::sync::{Mutex, OnceLock};

/// DROPFILES: `pFiles` (u32), a POINT (two i32), `fNC` (i32), `fWide` (i32) = 20 bytes.
pub const DROPFILES_SIZE: usize = 20;
/// The text fallback gives up beyond this many characters (the C++ `1 << 20` on the JUCE string's
/// length, a character count — `lynx_platform::os_paste::files_of_text` counts chars the same way).
pub const MAX_TEXT_CHARS: usize = 1 << 20;
/// The X11 targets asked for, in order (the C++ `readX11` loop).
pub const X11_TARGETS: [&str; 2] = ["text/uri-list", "x-special/gnome-copied-files"];
#[cfg(any(target_os = "linux", target_os = "dragonfly", target_os = "freebsd", target_os = "netbsd", target_os = "openbsd"))]
const PROP_NAME: &str = "LYNX_FILES_SEL";

// ---------------------------------------------------------------- state

struct State {
    allow_in_test_run: bool,
    provider: Option<Box<dyn Fn() -> Vec<String> + Send>>,
    token: Option<Box<dyn Fn() -> String + Send>>,
    token_at_own_copy: String,
    own_copy_noted: bool,
}

fn state() -> &'static Mutex<State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE.get_or_init(|| {
        Mutex::new(State { allow_in_test_run: false, provider: None, token: None, token_at_own_copy: String::new(), own_copy_noted: false })
    })
}

/// Locks the state, recovering the inner state if a holder panicked (a provider is user code).
fn lock_state() -> std::sync::MutexGuard<'static, State> {
    state().lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether the real clipboard may be read: not in a test run, unless `LYNX_SYSTEM_CLIPBOARD=1` or a check
/// allowed it (`allowInTestRun`). The C++ caches the env read in a function-local `static`; reading it each
/// call is the same answer in a running app and lets checks toggle it.
pub fn may_read_from(test_mode: bool, env_allows: bool, allow_in_test_run: bool) -> bool {
    !test_mode || env_allows || allow_in_test_run
}

fn may_read() -> bool {
    let allow = lock_state().allow_in_test_run;
    may_read_from(lynx_platform::paths::test_mode(), std::env::var("LYNX_SYSTEM_CLIPBOARD").ok().as_deref() == Some("1"), allow)
}

/// A file list without empty, relative, missing or repeated entries (the C++ `existingOnly`).
pub fn existing_only(files: &[String], exists: impl Fn(&str) -> bool) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for f in files {
        if !f.is_empty() && os_paste::is_absolute_path(f) && exists(f) && !out.contains(f) {
            out.push(f.clone());
        }
    }
    out
}

fn exists_fs(p: &str) -> bool {
    std::path::Path::new(p).exists()
}

/// The files a clipboard text names, existing only: the C++ (`filesOfText`) returns the parsed list only
/// when *every* parsed path is an existing file (`existingOnly(out).size() == out.size()`), so copied text
/// never turns into files. Note the faithful quirk: a duplicated path de-duplicates in `existingOnly`, the
/// sizes differ, and the result is empty.
pub fn files_of_text_with(text: &str, exists: impl Fn(&str) -> bool) -> Vec<String> {
    if text.chars().count() > MAX_TEXT_CHARS {
        return Vec::new();
    }
    let out = os_paste::paths_of_text(text);
    if existing_only(&out, &exists).len() == out.len() { out } else { Vec::new() }
}

/// [`files_of_text_with`] against the real filesystem.
pub fn files_of_text(text: &str) -> Vec<String> {
    files_of_text_with(text, exists_fs)
}

/// `files()`'s fallback order: the system readers first; only when they name nothing does the clipboard's
/// text count (and then only as [`files_of_text_with`], all-or-nothing).
pub fn files_or_text_fallback(system: &[String], text: &str, exists: impl Fn(&str) -> bool) -> Vec<String> {
    let found = existing_only(system, &exists);
    if !found.is_empty() {
        return found;
    }
    existing_only(&files_of_text_with(text, &exists), &exists)
}

/// FNV-1a 64 of `bytes`, hex. Only ever compared for equality within this process (the C++ uses JUCE's
/// `hashCode64` for the X11 text fallback of the token), so the exact hash need not match JUCE's.
pub fn text_hash_hex(bytes: &[u8]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x100_0000_01b3);
    }
    format!("{h:x}")
}

// ---------------------------------------------------------------- CF_HDROP (portable decode)

/// The file names of a `CF_HDROP` block: a DROPFILES header (`pFiles` >= 20 and < size) and a list of
/// names ending with an empty one; wide names are UTF-16, ANSI ones are read as UTF-8 lossy (ASCII kept),
/// as the C++ does. Pure: the Windows reader copies the locked global's bytes and lands here.
pub fn files_of_hdrop(block: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    if block.len() < DROPFILES_SIZE {
        return out;
    }
    let p_files = u32::from_le_bytes([block[0], block[1], block[2], block[3]]) as usize;
    let wide = i32::from_le_bytes([block[16], block[17], block[18], block[19]]) != 0;
    if p_files < DROPFILES_SIZE || p_files >= block.len() {
        return out;
    }
    let list = &block[p_files..];
    if wide {
        // the C++ walk: `while (p < end && *p != 0) { q = p; while (q < end && *q != 0) ++q; add(p, q - p); p = q + 1; }`
        // — a name that runs to the block end unterminated still decodes, one wchar at a time
        let mut at = 0;
        while at + 1 < list.len() {
            if list[at] == 0 && list[at + 1] == 0 {
                break; // the empty name ends the list
            }
            let mut end = at;
            while end + 1 < list.len() && !(list[end] == 0 && list[end + 1] == 0) {
                end += 2;
            }
            // `end` is at the name's terminator unit, or at its last unit when the block ends without one:
            // the name runs to the terminator (excluded) or through that last unit (included, clamped to
            // the complete units the block actually holds)
            let terminated = end + 1 < list.len() && list[end] == 0 && list[end + 1] == 0;
            let name_end = if terminated { end } else { (end + 2).min(at + (list.len() - at) / 2 * 2) };
            let units: Vec<u16> = list[at..name_end].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            out.push(String::from_utf16_lossy(&units));
            at = name_end + 2; // step over the terminator (or past the block end: the walk is done)
        }
    } else {
        let mut at = 0;
        while at < list.len() {
            let end = list[at..].iter().position(|&c| c == 0).map(|p| at + p).unwrap_or(list.len());
            if end == at {
                break;
            }
            out.push(String::from_utf8_lossy(&list[at..end]).into_owned());
            at = end + 1;
        }
    }
    out
}

/// A CF_HDROP block for `names`, built the way the C++ check builds one (header, then each name with its
/// terminator, then one empty name).
pub fn build_hdrop(names: &[&str], wide: bool) -> Vec<u8> {
    let mut block = vec![0u8; DROPFILES_SIZE];
    block[0..4].copy_from_slice(&(DROPFILES_SIZE as u32).to_le_bytes());
    block[16..20].copy_from_slice(&(wide as i32).to_le_bytes());
    for n in names {
        if wide {
            for u in n.encode_utf16() {
                block.extend_from_slice(&u.to_le_bytes());
            }
            block.extend_from_slice(&0u16.to_le_bytes());
        } else {
            block.extend_from_slice(n.as_bytes());
            block.push(0);
        }
    }
    if wide {
        block.extend_from_slice(&0u16.to_le_bytes());
    } else {
        block.push(0);
    }
    block
}

/// The C++ check's self-test (`hdropSelfTestForChecks`): "" when a built wide and a built ANSI block both
/// decode to the two sample names, else what was decoded. The C++ only builds it on Windows (real
/// `GlobalAlloc` handles); the byte-for-byte build is portable, so this runs everywhere.
pub fn hdrop_self_test_for_checks() -> String {
    let names = ["C:\\Samples\\Loop A.wav", "D:\\x\\Hit B c.wav"];
    let want: Vec<String> = names.iter().map(|s| s.to_string()).collect();
    let w = files_of_hdrop(&build_hdrop(&names, true));
    if w != want {
        return format!("wide: {}", w.join(" | "));
    }
    let n = files_of_hdrop(&build_hdrop(&names, false));
    if n != want {
        return format!("ANSI: {}", n.join(" | "));
    }
    String::new()
}

// ---------------------------------------------------------------- the platform readers

/// The platform readers on their own, for the checks (the same code `files()` runs), no fallback.
pub fn read_system_files() -> Vec<String> {
    platform_read_system_files()
}

/// The clipboard's plain text: the fallback's input and (on X11) part of the token. The C++ reads it
/// through JUCE's `SystemClipboard`; each platform here reads its native text form.
pub fn clipboard_text() -> String {
    platform_clipboard_text()
}

/// The files on the system clipboard, absolute paths, in the order they were copied; empty when there are
/// none. In a test run nothing is read unless `LYNX_SYSTEM_CLIPBOARD=1`, a check allows it
/// (`allow_in_test_run`) or a provider is set (`set_provider_for_checks`).
pub fn files() -> Vec<String> {
    {
        let s = lock_state();
        if let Some(provider) = &s.provider {
            return existing_only(&provider(), exists_fs);
        }
    }
    if !may_read() {
        return Vec::new();
    }
    let system = platform_read_system_files();
    if !existing_only(&system, exists_fs).is_empty() {
        return existing_only(&system, exists_fs);
    }
    files_or_text_fallback(&system, &platform_clipboard_text(), exists_fs)
}

/// A value that changes whenever the system clipboard changes.
pub fn change_token() -> String {
    {
        let s = lock_state();
        if let Some(token) = &s.token {
            return token();
        }
        if let Some(provider) = &s.provider {
            return provider().join("\n");
        }
    }
    if !may_read() {
        return String::new();
    }
    platform_change_token()
}

/// After LYNX's own copy (`windowclip::publish`): a later paste takes the system's files only if the
/// clipboard changed since.
pub fn note_own_copy() {
    let token = change_token();
    let mut s = lock_state();
    s.token_at_own_copy = token;
    s.own_copy_noted = true;
}

/// The paste choice on already-read inputs (the C++ `filesToPaste` body): the switch, the `accepts`
/// filter (a view's `isInterestedInFileDrag`), and `ospaste::choose`.
pub fn files_to_paste_from(
    lynx_has_content: bool,
    enabled: bool,
    found: &[String],
    changed_since_own_copy: bool,
    accepts: impl Fn(&str) -> bool,
) -> Vec<String> {
    if !enabled {
        return Vec::new();
    }
    let usable: Vec<String> = found.iter().filter(|f| accepts(f)).cloned().collect();
    match os_paste::choose(true, !usable.is_empty(), lynx_has_content, changed_since_own_copy) {
        Source::SystemFiles => usable,
        Source::Lynx => Vec::new(),
    }
}

/// The files a Ctrl+V takes instead of LYNX's own clipboard, or empty: LYNX's clipboard pastes. `accepts`
/// (when given) keeps only the files the view can place.
pub fn files_to_paste(lynx_has_content: bool, accepts: Option<&dyn Fn(&str) -> bool>) -> Vec<String> {
    if !os_paste::enabled() {
        return Vec::new();
    }
    let found = files();
    let (token_at, noted) = {
        let s = lock_state();
        (s.token_at_own_copy.clone(), s.own_copy_noted)
    };
    let changed = !noted || change_token() != token_at;
    files_to_paste_from(lynx_has_content, true, &found, changed, |f| accepts.is_none_or(|a| a(f)))
}

/// Checks: read the real clipboard in a test run.
pub fn allow_in_test_run(allow: bool) {
    lock_state().allow_in_test_run = allow;
}

/// Checks: replace the reader (and optionally its change token); also forgets LYNX's own copy, as the C++
/// does, so the next paste compares against a fresh token.
pub fn set_provider_for_checks(provider: Option<Box<dyn Fn() -> Vec<String> + Send>>, token: Option<Box<dyn Fn() -> String + Send>>) {
    let mut s = lock_state();
    s.provider = provider;
    s.token = token;
    s.token_at_own_copy = String::new();
    s.own_copy_noted = false;
}

// ---------------------------------------------------------------- X11 fake owner (checks)

/// What the fake owner does with one selection request (the C++ `FakeOwner::run` branches): the property
/// to write to (`None` in the request means "use the target"), or refuse (the reply's property stays
/// `None`, so the requestor gets nothing). Pure; the X11 thread performs it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FakeReply {
    /// Answer TARGETS with `[targets, offered]` written to this property (XA_ATOM, 32-bit).
    Targets { property: u64 },
    /// Answer the offered target with the data written to this property.
    Data { property: u64 },
    /// Any other target: reply with no property.
    Refuse,
}

/// The reply rule above; `0` is X11's `None` atom/window.
pub fn fake_reply(request_property: u64, request_target: u64, targets: u64, offered: u64) -> FakeReply {
    let property = if request_property != 0 { request_property } else { request_target };
    if request_target == targets {
        FakeReply::Targets { property }
    } else if request_target == offered {
        FakeReply::Data { property }
    } else {
        FakeReply::Refuse
    }
}

/// Why no fake owner is started on `display` (the C++ `startFakeOwnerForChecks` guard): never on a
/// desktop's clipboard - WSLg's `:0` hands CLIPBOARD to Windows. `None` when it may run.
pub fn fake_owner_skip_reason(display: Option<&str>, wslg_dir_exists: bool) -> Option<String> {
    match display {
        None => Some("skipped: the display is a desktop's ()".to_string()),
        Some("") => Some("skipped: the display is a desktop's ()".to_string()),
        Some(":0") if wslg_dir_exists => Some("skipped: the display is a desktop's (:0)".to_string()),
        _ => None,
    }
}

#[cfg(any(target_os = "linux", target_os = "dragonfly", target_os = "freebsd", target_os = "netbsd", target_os = "openbsd"))]
struct FakeOwner {
    display: usize, // `Display*`, as a value so the struct is Send; only the owner thread touches it
    window: u64,
    stop: Arc<AtomicBool>,
    answered: Arc<AtomicUsize>,
    thread: Option<std::thread::JoinHandle<()>>,
}

#[cfg(any(target_os = "linux", target_os = "dragonfly", target_os = "freebsd", target_os = "netbsd", target_os = "openbsd"))]
fn fake_owner() -> &'static Mutex<Option<FakeOwner>> {
    static OWNER: OnceLock<Mutex<Option<FakeOwner>>> = OnceLock::new();
    OWNER.get_or_init(|| Mutex::new(None))
}

/// Starts the checks' stand-in for a file manager (X11): another connection owns CLIPBOARD and answers in
/// `target` form with `content`. "" when it runs; otherwise why it was skipped.
pub fn start_fake_owner_for_checks(target: &str, content: &str) -> String {
    platform_start_fake_owner(target, content)
}

/// How many selection requests the fake owner has answered with its data (0 without one).
pub fn fake_owner_answers_for_checks() -> usize {
    platform_fake_owner_answers()
}

/// Stops the fake owner; CLIPBOARD has no owner again afterwards.
pub fn stop_fake_owner_for_checks() {
    platform_stop_fake_owner()
}

// ---------------------------------------------------------------- non-X11 fallbacks for the checks

#[cfg(not(any(target_os = "linux", target_os = "dragonfly", target_os = "freebsd", target_os = "netbsd", target_os = "openbsd")))]
fn platform_start_fake_owner(_target: &str, _content: &str) -> String {
    "skipped: not X11".to_string()
}
#[cfg(not(any(target_os = "linux", target_os = "dragonfly", target_os = "freebsd", target_os = "netbsd", target_os = "openbsd")))]
fn platform_fake_owner_answers() -> usize {
    0
}
#[cfg(not(any(target_os = "linux", target_os = "dragonfly", target_os = "freebsd", target_os = "netbsd", target_os = "openbsd")))]
fn platform_stop_fake_owner() {}

// ---------------------------------------------------------------- Windows: CF_HDROP

#[cfg(windows)]
fn platform_read_system_files() -> Vec<String> {
    // SAFETY: the clipboard is opened/closed in pairs on this thread; the handle is only used while open,
    // and GlobalLock/GlobalUnlock are paired around the byte copy in `files_of_hdrop_handle`.
    unsafe { win::read_system_files() }
}
#[cfg(windows)]
fn platform_clipboard_text() -> String {
    // SAFETY: as above; the locked bytes are copied out before GlobalUnlock.
    unsafe { win::clipboard_text() }
}
#[cfg(windows)]
fn platform_change_token() -> String {
    // SAFETY: GetClipboardSequenceNumber is a plain value read.
    unsafe { win::sequence_number() }.to_string()
}

#[cfg(windows)]
mod win {
    use std::ffi::c_void;
    const CF_TEXT: u32 = 1;
    const CF_UNICODETEXT: u32 = 13;
    const CF_HDROP: u32 = 15;

    #[link(name = "user32")]
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn IsClipboardFormatAvailable(format: u32) -> i32;
        fn OpenClipboard(hwnd: *mut c_void) -> i32;
        fn CloseClipboard() -> i32;
        fn GetClipboardData(format: u32) -> *mut c_void;
        fn GetClipboardSequenceNumber() -> u32;
        fn GlobalSize(mem: *mut c_void) -> usize;
        fn GlobalLock(mem: *mut c_void) -> *mut c_void;
        fn GlobalUnlock(mem: *mut c_void) -> i32;
    }

    /// Decodes the CF_HDROP handle (the C++ `filesOfHdrop`): locks the global, copies its bytes into the
    /// portable decoder, unlocks.
    ///
    /// # Safety
    /// `hdrop` must be a clipboard-owned global (from `GetClipboardData(CF_HDROP)`) or one built by
    /// `GlobalAlloc(GMEM_MOVEABLE, ..)` in this process, valid for `GlobalSize` bytes while locked.
    pub unsafe fn files_of_hdrop_handle(hdrop: *mut c_void) -> Vec<String> {
        if hdrop.is_null() {
            return Vec::new();
        }
        let size = unsafe { GlobalSize(hdrop) };
        let base = unsafe { GlobalLock(hdrop) } as *const u8;
        if base.is_null() {
            return Vec::new();
        }
        // SAFETY: the lock pins `size` readable bytes for this call (see the fn contract).
        let block = unsafe { std::slice::from_raw_parts(base, size) };
        let out = super::files_of_hdrop(block);
        unsafe { GlobalUnlock(hdrop) };
        out
    }

    /// CF_HDROP off the clipboard; another program may hold it for a moment, so open is retried 5 times
    /// (10 ms apart), as the C++ does.
    ///
    /// # Safety
    /// Calls the Win32 clipboard APIs on the calling thread; no handles escape.
    pub unsafe fn read_system_files() -> Vec<String> {
        if unsafe { IsClipboardFormatAvailable(CF_HDROP) } == 0 {
            return Vec::new();
        }
        for _ in 0..5 {
            if unsafe { OpenClipboard(std::ptr::null_mut()) } != 0 {
                let handle = unsafe { GetClipboardData(CF_HDROP) };
                let out = unsafe { files_of_hdrop_handle(handle) };
                unsafe { CloseClipboard() };
                return out;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        Vec::new()
    }

    /// The clipboard's text: CF_UNICODETEXT (UTF-16, cut at the first NUL), else CF_TEXT (bytes lossy).
    ///
    /// # Safety
    /// As `read_system_files`; the locked bytes are copied out before unlocking.
    pub unsafe fn clipboard_text() -> String {
        for _ in 0..5 {
            if unsafe { OpenClipboard(std::ptr::null_mut()) } != 0 {
                let text = unsafe { clipboard_text_open() };
                unsafe { CloseClipboard() };
                return text;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        String::new()
    }

    unsafe fn clipboard_text_open() -> String {
        for format in [CF_UNICODETEXT, CF_TEXT] {
            let handle = unsafe { GetClipboardData(format) };
            if handle.is_null() {
                continue;
            }
            let size = unsafe { GlobalSize(handle) };
            let base = unsafe { GlobalLock(handle) } as *const u8;
            if base.is_null() {
                continue;
            }
            // SAFETY: locked global of `size` bytes, copied out below before GlobalUnlock.
            let bytes = unsafe { std::slice::from_raw_parts(base, size) };
            let text = if format == CF_UNICODETEXT {
                let units: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&u| u != 0).collect();
                String::from_utf16_lossy(&units)
            } else {
                let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
                String::from_utf8_lossy(&bytes[..end]).into_owned()
            };
            unsafe { GlobalUnlock(handle) };
            return text;
        }
        String::new()
    }

    /// `GetClipboardSequenceNumber` as text (the C++ token).
    ///
    /// # Safety
    /// A plain value read; no preconditions.
    pub unsafe fn sequence_number() -> u32 {
        unsafe { GetClipboardSequenceNumber() }
    }
}

// ---------------------------------------------------------------- macOS: NSPasteboard

#[cfg(target_os = "macos")]
fn platform_read_system_files() -> Vec<String> {
    mac::pasteboard_files()
}
#[cfg(target_os = "macos")]
fn platform_clipboard_text() -> String {
    mac::pasteboard_text()
}
#[cfg(target_os = "macos")]
fn platform_change_token() -> String {
    mac::change_count().to_string()
}

#[cfg(target_os = "macos")]
mod mac {
    use std::ffi::{c_char, c_void};

    #[link(name = "AppKit", kind = "framework")]
    unsafe extern "C" {
        static NSPasteboardURLReadingFileURLsOnlyKey: *mut c_void;
    }
    unsafe extern "C" {
        fn objc_getClass(name: *const c_char) -> *mut c_void;
        fn sel_registerName(name: *const c_char) -> *mut c_void;
        fn objc_msgSend();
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
        // SAFETY: objc_msgSend cast to the selector's documented signature; obj is a live object.
        unsafe {
            let f: unsafe extern "C" fn(Ptr, Ptr) -> Ptr = std::mem::transmute(objc_msgSend as *const c_void);
            f(obj, sel(name))
        }
    }
    unsafe fn msg1(obj: Ptr, name: &str, arg: Ptr) -> Ptr {
        // SAFETY: as msg0, with the selector's one object argument.
        unsafe {
            let f: unsafe extern "C" fn(Ptr, Ptr, Ptr) -> Ptr = std::mem::transmute(objc_msgSend as *const c_void);
            f(obj, sel(name), arg)
        }
    }
    unsafe fn msg2(obj: Ptr, name: &str, a: Ptr, b: Ptr) -> Ptr {
        // SAFETY: as msg0, with the selector's two object arguments.
        unsafe {
            let f: unsafe extern "C" fn(Ptr, Ptr, Ptr, Ptr) -> Ptr = std::mem::transmute(objc_msgSend as *const c_void);
            f(obj, sel(name), a, b)
        }
    }
    unsafe fn msg_i64(obj: Ptr, name: &str) -> i64 {
        // SAFETY: as msg0; the selector returns an integer.
        unsafe {
            let f: unsafe extern "C" fn(Ptr, Ptr) -> i64 = std::mem::transmute(objc_msgSend as *const c_void);
            f(obj, sel(name))
        }
    }
    unsafe fn msg_usize(obj: Ptr, name: &str) -> usize {
        // SAFETY: as msg0; the selector returns an unsigned count.
        unsafe {
            let f: unsafe extern "C" fn(Ptr, Ptr) -> usize = std::mem::transmute(objc_msgSend as *const c_void);
            f(obj, sel(name))
        }
    }
    unsafe fn msg_bool(obj: Ptr, name: &str) -> bool {
        // SAFETY: as msg0; a BOOL selector returns a byte.
        unsafe {
            let f: unsafe extern "C" fn(Ptr, Ptr) -> i8 = std::mem::transmute(objc_msgSend as *const c_void);
            f(obj, sel(name)) != 0
        }
    }
    unsafe fn msg_u8_arg(obj: Ptr, name: &str, arg: u8) -> Ptr {
        // SAFETY: as msg0, with the selector's byte argument.
        unsafe {
            let f: unsafe extern "C" fn(Ptr, Ptr, u8) -> Ptr = std::mem::transmute(objc_msgSend as *const c_void);
            f(obj, sel(name), arg)
        }
    }
    fn c_string(ptr: *const c_char) -> Option<String> {
        if ptr.is_null() {
            return None;
        }
        // SAFETY: a NUL-terminated UTF-8 string owned by the receiver.
        Some(unsafe { std::ffi::CStr::from_ptr(ptr) }.to_string_lossy().into_owned())
    }

    /// Finder's copied files: file URLs with a path, in pasteboard order.
    ///
    /// # Safety (internal)
    /// AppKit objects are used through documented selectors and stay alive inside the call; nothing
    /// escapes as a pointer.
    pub fn pasteboard_files() -> Vec<String> {
        // SAFETY: documented NSPasteboard/NSURL selectors; see the fn contract.
        unsafe {
            let board = msg0(class("NSPasteboard"), "generalPasteboard");
            let classes = msg1(class("NSArray"), "arrayWithObject:", class("NSURL"));
            let yes = msg_u8_arg(class("NSNumber"), "numberWithBool:", 1);
            let options = msg2(class("NSDictionary"), "dictionaryWithObject:forKey:", yes, NSPasteboardURLReadingFileURLsOnlyKey);
            let urls = msg2(board, "readObjectsForClasses:options:", classes, options);
            if urls.is_null() {
                return Vec::new();
            }
            let count = msg_usize(urls, "count");
            let mut out = Vec::with_capacity(count);
            for i in 0..count {
                let url = {
                    let f: unsafe extern "C" fn(Ptr, Ptr, usize) -> Ptr = std::mem::transmute(objc_msgSend as *const c_void);
                    f(urls, sel("objectAtIndex:"), i)
                };
                if msg_bool(url, "isFileURL") {
                    if let Some(p) = c_string(msg0(url, "path").cast::<c_char>()) {
                        out.push(p);
                    }
                }
            }
            out
        }
    }

    /// The pasteboard text (`public.utf8-plain-text`), "" when there is none.
    pub fn pasteboard_text() -> String {
        // SAFETY: documented selectors; the NSString is autoreleased into this call only.
        unsafe {
            let board = msg0(class("NSPasteboard"), "generalPasteboard");
            let type_name = {
                let c = b"public.utf8-plain-text\0";
                let f: unsafe extern "C" fn(Ptr, Ptr, *const c_char) -> Ptr = std::mem::transmute(objc_msgSend as *const c_void);
                f(class("NSString"), sel("stringWithUTF8String:"), c.as_ptr().cast::<c_char>())
            };
            let text = msg1(board, "stringForType:", type_name);
            if text.is_null() {
                return String::new();
            }
            c_string(msg0(text, "UTF8String").cast::<c_char>()).unwrap_or_default()
        }
    }

    /// The pasteboard's `changeCount` (the C++ token).
    pub fn change_count() -> i64 {
        // SAFETY: a documented selector returning a plain integer.
        unsafe { msg_i64(msg0(class("NSPasteboard"), "generalPasteboard"), "changeCount") }
    }
}

// ---------------------------------------------------------------- other platforms

#[cfg(not(any(windows, target_os = "macos", target_os = "linux", target_os = "dragonfly", target_os = "freebsd", target_os = "netbsd", target_os = "openbsd")))]
fn platform_read_system_files() -> Vec<String> {
    Vec::new()
}
#[cfg(not(any(windows, target_os = "macos", target_os = "linux", target_os = "dragonfly", target_os = "freebsd", target_os = "netbsd", target_os = "openbsd")))]
fn platform_clipboard_text() -> String {
    String::new()
}
#[cfg(not(any(windows, target_os = "macos", target_os = "linux", target_os = "dragonfly", target_os = "freebsd", target_os = "netbsd", target_os = "openbsd")))]
fn platform_change_token() -> String {
    String::new()
}

// ---------------------------------------------------------------- Linux/BSD: X11 selections

#[cfg(any(target_os = "linux", target_os = "dragonfly", target_os = "freebsd", target_os = "netbsd", target_os = "openbsd"))]
fn platform_read_system_files() -> Vec<String> {
    x11::read(true).files
}
#[cfg(any(target_os = "linux", target_os = "dragonfly", target_os = "freebsd", target_os = "netbsd", target_os = "openbsd"))]
fn platform_clipboard_text() -> String {
    x11::clipboard_text()
}
#[cfg(any(target_os = "linux", target_os = "dragonfly", target_os = "freebsd", target_os = "netbsd", target_os = "openbsd"))]
fn platform_change_token() -> String {
    // (the owner and its file list: a file manager that keeps the selection across copies is told apart
    // by the list; with no list, the text decides)
    let read = x11::read(true);
    let mut token = read.token;
    if read.files.is_empty() {
        token.push('|');
        token.push_str(&text_hash_hex(x11::clipboard_text().as_bytes()));
    }
    token
}

#[cfg(any(target_os = "linux", target_os = "dragonfly", target_os = "freebsd", target_os = "netbsd", target_os = "openbsd"))]
fn platform_start_fake_owner(target: &str, content: &str) -> String {
    x11::start_fake_owner(target, content)
}
#[cfg(any(target_os = "linux", target_os = "dragonfly", target_os = "freebsd", target_os = "netbsd", target_os = "openbsd"))]
fn platform_fake_owner_answers() -> usize {
    fake_owner().lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|o| o.answered.load(Ordering::Relaxed)).unwrap_or(0)
}
#[cfg(any(target_os = "linux", target_os = "dragonfly", target_os = "freebsd", target_os = "netbsd", target_os = "openbsd"))]
fn platform_stop_fake_owner() {
    x11::stop_fake_owner()
}

/// X11 selection reading and the fake owner, over libX11 loaded at run time with `dlopen` (JUCE's
/// `X11Symbols` does the same, so no `-lX11` link is needed). The event struct is the Xlib `XEvent`
/// union (24 pointers on LP64); only the `type` and the `XSelectionEvent` /
/// `XSelectionRequestEvent` fields are read, at their LP64 offsets, and 32-bit targets get no X11
/// (the C++'s empty result). Every premise of the `unsafe` below is stated at its site.
#[cfg(any(target_os = "linux", target_os = "dragonfly", target_os = "freebsd", target_os = "netbsd", target_os = "openbsd"))]
mod x11 {
    use super::*;
    use std::ffi::{c_char, c_int, c_long, c_uchar, c_uint, c_ulong, c_void};

    type Display = *mut c_void;
    type Window = c_ulong;
    type Atom = c_ulong;
    type Time = c_ulong;

    const NONE: Window = 0;
    const CURRENT_TIME: Time = 0;
    const ANY_PROPERTY_TYPE: Atom = 0;
    const XA_ATOM: Atom = 4;
    const PROP_MODE_REPLACE: c_int = 0;
    const SELECTION_CLEAR: c_int = 29;
    const SELECTION_REQUEST: c_int = 30;
    const SELECTION_NOTIFY: c_int = 31;

    // SAFETY: dlopen/dlsym are the standard dynamic-loading entry points; the pointers they return are
    // only cast to the documented form of the named Xlib function, and freed never (process-lifetime).
    unsafe extern "C" {
        fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    }
    const RTLD_NOW: c_int = 2;

    #[repr(C, align(8))]
    pub struct XEvent {
        data: [u64; 24],
    }
    impl XEvent {
        fn zeroed() -> Self {
            XEvent { data: [0; 24] }
        }
        fn ev_type(&self) -> c_int {
            self.data[0] as u32 as c_int
        }
        /// Word `i` of the union (8 bytes each): the selection-notify/request fields below are words
        /// 4..=9 on LP64 (type, serial, send_event+pad, display*, then the payload in order).
        fn word(&self, i: usize) -> u64 {
            self.data[i]
        }
        fn set_word(&mut self, i: usize, v: u64) {
            self.data[i] = v;
        }
    }

    macro_rules! xfn {
        ($name:ident, $ty:ty) => {
            fn $name(&self) -> $ty {
                self.$name
            }
        };
    }

    pub struct X11 {
        x_open_display: unsafe extern "C" fn(*const c_char) -> Display,
        x_close_display: unsafe extern "C" fn(Display) -> c_int,
        x_intern_atom: unsafe extern "C" fn(Display, *const c_char, c_int) -> Atom,
        x_get_selection_owner: unsafe extern "C" fn(Display, Atom) -> Window,
        x_convert_selection: unsafe extern "C" fn(Display, Atom, Atom, Atom, Window, Time) -> c_int,
        x_flush: unsafe extern "C" fn(Display) -> c_int,
        x_check_typed_window_event: unsafe extern "C" fn(Display, Window, c_int, *mut XEvent) -> c_int,
        x_get_window_property: unsafe extern "C" fn(Display, Window, Atom, c_long, c_long, c_int, Atom, *mut Atom, *mut c_int, *mut c_ulong, *mut c_ulong, *mut *mut c_uchar) -> c_int,
        x_root_window: unsafe extern "C" fn(Display, c_int) -> Window,
        x_create_simple_window: unsafe extern "C" fn(Display, Window, c_int, c_int, c_uint, c_uint, c_uint, c_ulong, c_ulong) -> Window,
        x_destroy_window: unsafe extern "C" fn(Display, Window) -> c_int,
        x_set_selection_owner: unsafe extern "C" fn(Display, Atom, Window, Time) -> c_int,
        x_send_event: unsafe extern "C" fn(Display, Window, c_int, c_long, *mut XEvent) -> c_int,
        x_change_property: unsafe extern "C" fn(Display, Window, Atom, Atom, c_int, c_int, *const c_uchar, c_int) -> c_int,
        x_events_queued: unsafe extern "C" fn(Display, c_int) -> c_int,
        x_next_event: unsafe extern "C" fn(Display, *mut XEvent) -> c_int,
        x_free: unsafe extern "C" fn(*mut c_void) -> c_int,
    }
    impl X11 {
        xfn!(x_open_display, unsafe extern "C" fn(*const c_char) -> Display);
        xfn!(x_close_display, unsafe extern "C" fn(Display) -> c_int);
        xfn!(x_intern_atom, unsafe extern "C" fn(Display, *const c_char, c_int) -> Atom);
        xfn!(x_get_selection_owner, unsafe extern "C" fn(Display, Atom) -> Window);
        xfn!(x_convert_selection, unsafe extern "C" fn(Display, Atom, Atom, Atom, Window, Time) -> c_int);
        xfn!(x_flush, unsafe extern "C" fn(Display) -> c_int);
        xfn!(x_check_typed_window_event, unsafe extern "C" fn(Display, Window, c_int, *mut XEvent) -> c_int);
        xfn!(x_get_window_property, unsafe extern "C" fn(Display, Window, Atom, c_long, c_long, c_int, Atom, *mut Atom, *mut c_int, *mut c_ulong, *mut c_ulong, *mut *mut c_uchar) -> c_int);
        xfn!(x_root_window, unsafe extern "C" fn(Display, c_int) -> Window);
        xfn!(x_create_simple_window, unsafe extern "C" fn(Display, Window, c_int, c_int, c_uint, c_uint, c_uint, c_ulong, c_ulong) -> Window);
        xfn!(x_destroy_window, unsafe extern "C" fn(Display, Window) -> c_int);
        xfn!(x_set_selection_owner, unsafe extern "C" fn(Display, Atom, Window, Time) -> c_int);
        xfn!(x_send_event, unsafe extern "C" fn(Display, Window, c_int, c_long, *mut XEvent) -> c_int);
        xfn!(x_change_property, unsafe extern "C" fn(Display, Window, Atom, Atom, c_int, c_int, *const c_uchar, c_int) -> c_int);
        xfn!(x_events_queued, unsafe extern "C" fn(Display, c_int) -> c_int);
        xfn!(x_next_event, unsafe extern "C" fn(Display, *mut XEvent) -> c_int);
        xfn!(x_free, unsafe extern "C" fn(*mut c_void) -> c_int);
    }

    fn sym<T>(handle: *mut c_void, name: &str) -> Option<T> {
        let c = std::ffi::CString::new(name).ok()?;
        // SAFETY: dlsym on a live handle with a valid C string; the cast is to the Xlib function's own
        // signature above (the symbols are only ever called when every one loaded).
        let p = unsafe { dlsym(handle, c.as_ptr()) };
        if p.is_null() {
            return None;
        }
        Some(unsafe { std::mem::transmute_copy(&p) })
    }

    fn load() -> Option<&'static X11> {
        static X: OnceLock<Option<X11>> = OnceLock::new();
        X.get_or_init(|| {
            if !cfg!(target_pointer_width = "64") {
                return None; // the event-word offsets below are LP64; elsewhere no X11 (the C++ empty)
            }
            let names: &[&str] = if cfg!(target_os = "linux") { &["libX11.so.6", "libX11.so"] } else { &["libX11.so.6", "libX11.so"] };
            let mut handle: *mut c_void = std::ptr::null_mut();
            for name in names {
                let c = std::ffi::CString::new(*name).unwrap();
                // SAFETY: dlopen of a system library name with RTLD_NOW; null on failure.
                handle = unsafe { dlopen(c.as_ptr(), RTLD_NOW) };
                if !handle.is_null() {
                    break;
                }
            }
            if handle.is_null() {
                return None;
            }
            Some(X11 {
                x_open_display: sym(handle, "XOpenDisplay")?,
                x_close_display: sym(handle, "XCloseDisplay")?,
                x_intern_atom: sym(handle, "XInternAtom")?,
                x_get_selection_owner: sym(handle, "XGetSelectionOwner")?,
                x_convert_selection: sym(handle, "XConvertSelection")?,
                x_flush: sym(handle, "XFlush")?,
                x_check_typed_window_event: sym(handle, "XCheckTypedWindowEvent")?,
                x_get_window_property: sym(handle, "XGetWindowProperty")?,
                x_root_window: sym(handle, "XRootWindow")?,
                x_create_simple_window: sym(handle, "XCreateSimpleWindow")?,
                x_destroy_window: sym(handle, "XDestroyWindow")?,
                x_set_selection_owner: sym(handle, "XSetSelectionOwner")?,
                x_send_event: sym(handle, "XSendEvent")?,
                x_change_property: sym(handle, "XChangeProperty")?,
                x_events_queued: sym(handle, "XEventsQueued")?,
                x_next_event: sym(handle, "XNextEvent")?,
                x_free: sym(handle, "XFree")?,
            })
        })
        .as_ref()
    }

    fn cstr(s: &str) -> std::ffi::CString {
        std::ffi::CString::new(s).unwrap_or_default()
    }

    /// One owned X connection with a 1x1 requestor window (JUCE's message window, ours alone).
    struct Conn {
        x: &'static X11,
        display: Display,
        window: Window,
    }
    impl Conn {
        fn open(x: &'static X11) -> Option<Conn> {
            // SAFETY: XOpenDisplay(null) uses $DISPLAY; a null result is the no-display case.
            let display = unsafe { x.x_open_display()(std::ptr::null()) };
            if display.is_null() {
                return None;
            }
            // SAFETY: a live display; the root window and a 1x1 InputOnly-sized simple window on it.
            let root = unsafe { x.x_root_window()(display, 0) };
            let window = unsafe { x.x_create_simple_window()(display, root, 0, 0, 1, 1, 0, 0, 0) };
            Some(Conn { x, display, window })
        }
        fn atom(&self, name: &str) -> Atom {
            let c = cstr(name);
            // SAFETY: a live display and a valid C string.
            unsafe { self.x.x_intern_atom()(self.display, c.as_ptr(), 0) }
        }
        /// One selection request (the C++ `requestTarget`): the owner writes the selection in `target`
        /// form into our `LYNX_FILES_SEL` property; up to ~250 ms (62 tries, 4 ms apart).
        fn request_target(&self, selection: Atom, target_name: &str) -> Vec<u8> {
            let x = self.x;
            let target = self.atom(target_name);
            let property = self.atom(super::PROP_NAME);
            // SAFETY: our window is the requestor; converting with CurrentTime, then flushing.
            unsafe {
                x.x_convert_selection()(self.display, selection, target, property, self.window, CURRENT_TIME);
                x.x_flush()(self.display);
            }
            for _ in 0..62 {
                let mut event = XEvent::zeroed();
                // SAFETY: `event` is a valid XEvent buffer; we only wait for SelectionNotify on our window.
                let got = unsafe { x.x_check_typed_window_event()(self.display, self.window, SELECTION_NOTIFY, &mut event) };
                if got != 0 {
                    if event.word(7) != property {
                        return Vec::new(); // the owner does not offer that form
                    }
                    return self.read_property(property);
                }
                std::thread::sleep(std::time::Duration::from_millis(4));
            }
            Vec::new()
        }
        fn read_property(&self, property: Atom) -> Vec<u8> {
            let x = self.x;
            let mut actual_type: Atom = 0;
            let mut actual_format: c_int = 0;
            let mut nitems: c_ulong = 0;
            let mut bytes_after: c_ulong = 0;
            let mut prop: *mut c_uchar = std::ptr::null_mut();
            // SAFETY: all out-pointers valid; delete=True (the C++ helper's `true`) consumes the property.
            let status = unsafe {
                x.x_get_window_property()(self.display, self.window, property, 0, 1 << 20, 1, ANY_PROPERTY_TYPE, &mut actual_type, &mut actual_format, &mut nitems, &mut bytes_after, &mut prop)
            };
            if status != 0 || actual_format != 8 || prop.is_null() {
                return Vec::new();
            }
            let count = (nitems as usize).min((1 << 20) * 8); // format 8: one byte per item, capped like the request length
            // SAFETY: Xlib owns `nitems` bytes at `prop`; copied out here, then freed with XFree.
            let bytes = unsafe { std::slice::from_raw_parts(prop, count) }.to_vec();
            // SAFETY: `prop` came from XGetWindowProperty.
            unsafe { x.x_free()(prop.cast::<c_void>()) };
            bytes
        }
    }
    impl Drop for Conn {
        fn drop(&mut self) {
            // SAFETY: our own window/display, destroyed once, here.
            unsafe {
                self.x.x_destroy_window()(self.display, self.window);
                self.x.x_close_display()(self.display);
            }
        }
    }

    pub struct X11Read {
        pub files: Vec<String>,
        pub token: String,
    }

    /// A selection's bytes as text: `juce::String::fromUTF8 (data, numItems)` stops at the first NUL (JUCE's
    /// range constructor returns there), so a NUL-terminated property — the usual form — and anything a
    /// sender put after a NUL both end the text. Invalid UTF-8 is lossy, as everywhere here.
    pub(super) fn text_of_bytes(bytes: &[u8]) -> String {
        let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
        String::from_utf8_lossy(&bytes[..end]).into_owned()
    }

    /// The C++ `readX11`: owner + (when the owner is someone else's and files were wanted) the file list
    /// from the first target that names any. The token is the owner's hex, plus `|` and the joined list
    /// when the loop ran.
    pub fn read(want_files: bool) -> X11Read {
        let mut out = X11Read { files: Vec::new(), token: String::new() };
        let Some(x) = load() else { return out };
        let Some(conn) = Conn::open(x) else { return out };
        let clipboard = conn.atom("CLIPBOARD");
        // SAFETY: a live display.
        let owner = unsafe { x.x_get_selection_owner()(conn.display, clipboard) };
        out.token = format!("{owner:x}"); // juce::String::toHexString((int64) owner)
        if owner == NONE || owner == conn.window || !want_files {
            return out; // (nothing, or LYNX's own copy: its text is LYNX's)
        }
        for target in super::X11_TARGETS {
            let bytes = conn.request_target(clipboard, target);
            let text = text_of_bytes(&bytes);
            for p in os_paste::paths_of_text(&text) {
                out.files.push(p);
            }
            if !out.files.is_empty() {
                break;
            }
        }
        out.token.push('|');
        out.token.push_str(&out.files.join("\n"));
        out
    }

    /// The CLIPBOARD text (UTF8_STRING, then STRING), "" when no other owner offers it.
    pub fn clipboard_text() -> String {
        let Some(x) = load() else { return String::new() };
        let Some(conn) = Conn::open(x) else { return String::new() };
        let clipboard = conn.atom("CLIPBOARD");
        // SAFETY: a live display.
        let owner = unsafe { x.x_get_selection_owner()(conn.display, clipboard) };
        if owner == NONE || owner == conn.window {
            return String::new();
        }
        for target in ["UTF8_STRING", "STRING"] {
            let bytes = conn.request_target(clipboard, target);
            if !bytes.is_empty() {
                return text_of_bytes(&bytes);
            }
        }
        String::new()
    }

    fn run_owner(x: &'static X11, display: usize, targets: Atom, offered: Atom, data: Vec<u8>, stop: Arc<AtomicBool>, answered: Arc<AtomicUsize>) {
        let display = display as Display;
        while !stop.load(Ordering::Relaxed) {
            let mut any = false;
            // SAFETY: `display` is this thread's own connection (opened for the fake owner, closed only
            // after this thread joins); events are read into a zeroed XEvent buffer.
            while unsafe { x.x_events_queued()(display, 0) } > 0 {
                any = true;
                let mut event = XEvent::zeroed();
                unsafe { x.x_next_event()(display, &mut event) };
                if event.ev_type() == SELECTION_CLEAR {
                    return;
                }
                if event.ev_type() != SELECTION_REQUEST {
                    continue;
                }
                // XSelectionRequestEvent words: owner 4, requestor 5, selection 6, target 7, property 8, time 9.
                let requestor = event.word(5);
                let selection = event.word(6);
                let target = event.word(7);
                let property_in = event.word(8);
                let time = event.word(9);
                let source_display = event.word(3);
                let mut reply = XEvent::zeroed();
                reply.set_word(0, SELECTION_NOTIFY as u64);
                reply.set_word(3, source_display);
                reply.set_word(4, requestor);
                reply.set_word(5, selection);
                reply.set_word(6, target);
                reply.set_word(8, time);
                match fake_reply(property_in, target, targets, offered) {
                    FakeReply::Targets { property } => {
                        let list: [Atom; 2] = [targets, offered];
                        // SAFETY: `list` outlives the call; XA_ATOM/32-bit as the C++.
                        unsafe { x.x_change_property()(display, requestor, property, XA_ATOM, 32, PROP_MODE_REPLACE, list.as_ptr().cast::<c_uchar>(), 2) };
                        reply.set_word(7, property);
                    }
                    FakeReply::Data { property } => {
                        // SAFETY: `data` outlives the call and is owned by this thread for its lifetime.
                        unsafe { x.x_change_property()(display, requestor, property, offered, 8, PROP_MODE_REPLACE, data.as_ptr(), data.len() as c_int) };
                        reply.set_word(7, property);
                        answered.fetch_add(1, Ordering::Relaxed);
                    }
                    FakeReply::Refuse => {}
                }
                // SAFETY: the reply is a valid XEvent; sent to the requestor, then flushed.
                unsafe {
                    x.x_send_event()(display, requestor, 0, 0, &mut reply);
                    x.x_flush()(display);
                }
            }
            if !any {
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        }
    }

    pub fn start_fake_owner(target: &str, content: &str) -> String {
        stop_fake_owner();
        // never on a desktop's clipboard: WSLg's :0 hands CLIPBOARD to Windows, and an owner already
        // there is somebody's copy
        let display_env = std::env::var("DISPLAY").ok();
        if let Some(why) = fake_owner_skip_reason(display_env.as_deref(), std::path::Path::new("/mnt/wslg").is_dir()) {
            return why;
        }
        let Some(x) = load() else { return "skipped: no X display".to_string() };
        // SAFETY: XOpenDisplay(null) uses $DISPLAY; null is the no-display case.
        let display = unsafe { x.x_open_display()(std::ptr::null()) };
        if display.is_null() {
            return "skipped: no X display".to_string();
        }
        let clipboard = {
            let c = cstr("CLIPBOARD");
            // SAFETY: a live display and a valid C string.
            unsafe { x.x_intern_atom()(display, c.as_ptr(), 0) }
        };
        // SAFETY: a live display. On any failure path the display is closed before returning.
        let existing = unsafe { x.x_get_selection_owner()(display, clipboard) };
        if existing != NONE {
            // SAFETY: our just-opened display.
            unsafe { x.x_close_display()(display) };
            return "skipped: the clipboard already has an owner".to_string();
        }
        let targets = {
            let c = cstr("TARGETS");
            // SAFETY: as above.
            unsafe { x.x_intern_atom()(display, c.as_ptr(), 0) }
        };
        let offered = {
            let c = cstr(target);
            // SAFETY: as above.
            unsafe { x.x_intern_atom()(display, c.as_ptr(), 0) }
        };
        // SAFETY: a live display; root window, 1x1 window (JUCE used XCreateWindow/InputOnly - a simple
        // window owns a selection just the same).
        let root = unsafe { x.x_root_window()(display, 0) };
        let window = unsafe { x.x_create_simple_window()(display, root, 0, 0, 1, 1, 0, 0, 0) };
        // SAFETY: we checked CLIPBOARD has no owner; take it for our window and flush.
        unsafe {
            x.x_set_selection_owner()(display, clipboard, window, CURRENT_TIME);
            x.x_flush()(display);
        }
        // SAFETY: a live display.
        let ours = unsafe { x.x_get_selection_owner()(display, clipboard) };
        if ours != window {
            // SAFETY: our window/display.
            unsafe {
                x.x_destroy_window()(display, window);
                x.x_close_display()(display);
            }
            return "skipped: could not own the clipboard".to_string();
        }
        let stop = Arc::new(AtomicBool::new(false));
        let answered = Arc::new(AtomicUsize::new(0));
        let (stop_t, answered_t, data) = (stop.clone(), answered.clone(), content.as_bytes().to_vec());
        let display_usize = display as usize;
        let thread = std::thread::spawn(move || run_owner(x, display_usize, targets, offered, data, stop_t, answered_t));
        let mut slot = fake_owner().lock().unwrap_or_else(|e| e.into_inner());
        *slot = Some(FakeOwner { display: display_usize, window, stop, answered, thread: Some(thread) });
        String::new()
    }

    pub fn stop_fake_owner() {
        let owner = fake_owner().lock().unwrap_or_else(|e| e.into_inner()).take();
        let Some(mut owner) = owner else { return };
        owner.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = owner.thread.take() {
            let _ = thread.join();
        }
        if let Some(x) = load() {
            let display = owner.display as Display;
            // SAFETY: the owner thread has joined, so only this call touches the display now;
            // destroying our window leaves CLIPBOARD without an owner.
            unsafe {
                x.x_destroy_window()(display, owner.window);
                x.x_close_display()(display);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exists_among<'a>(existing: &'a [&'a str]) -> impl Fn(&str) -> bool + 'a {
        move |p| existing.contains(&p)
    }

    #[test]
    fn hdrop_self_test_and_decode_edges() {
        // Round190tpCheck.inc: "Windows: a CF_HDROP block decodes (wide and ANSI names)"
        assert_eq!(hdrop_self_test_for_checks(), "");
        let names = ["C:\\Samples\\Loop A.wav", "D:\\x\\Hit B c.wav"];
        assert_eq!(files_of_hdrop(&build_hdrop(&names, true)), names);
        assert_eq!(files_of_hdrop(&build_hdrop(&names, false)), names);
        // wide beyond ASCII (UTF-16)
        assert_eq!(files_of_hdrop(&build_hdrop(&["C:\\Música\\日本.wav"], true)), ["C:\\Música\\日本.wav"]);
        // short block, header-only, pFiles out of range: nothing (the C++ bounds)
        assert!(files_of_hdrop(&[]).is_empty());
        assert!(files_of_hdrop(&[0; 10]).is_empty());
        assert!(files_of_hdrop(&build_hdrop(&[], true)).is_empty());
        let mut bad = build_hdrop(&names, false);
        bad[0..4].copy_from_slice(&9999u32.to_le_bytes());
        assert!(files_of_hdrop(&bad).is_empty());
        let mut bad2 = build_hdrop(&names, false);
        bad2[0..4].copy_from_slice(&5u32.to_le_bytes()); // inside the header
        assert!(files_of_hdrop(&bad2).is_empty());
        // a final name without its terminator still decodes to the block end (the C++ walk)
        let mut cut = build_hdrop(&["/tmp/a.wav"], false);
        cut.truncate(cut.len() - 1);
        assert_eq!(files_of_hdrop(&cut), ["/tmp/a.wav"]);
    }

    #[test]
    fn hdrop_adversarial_blocks_never_panic() {
        // pFiles exactly at the header end and exactly at the block end: header-only / the >= bound
        let mut at_header = build_hdrop(&["/a"], false);
        at_header[0..4].copy_from_slice(&(DROPFILES_SIZE as u32).to_le_bytes());
        assert_eq!(files_of_hdrop(&at_header), ["/a"]);
        let mut at_end = build_hdrop(&["/a"], false);
        let end = at_end.len() as u32;
        at_end[0..4].copy_from_slice(&end.to_le_bytes());
        assert!(files_of_hdrop(&at_end).is_empty());
        // pFiles just below the header, and u32::MAX: nothing
        let mut below = build_hdrop(&["/a"], false);
        below[0..4].copy_from_slice(&(DROPFILES_SIZE as u32 - 1).to_le_bytes());
        assert!(files_of_hdrop(&below).is_empty());
        let mut huge = build_hdrop(&["/a"], false);
        huge[0..4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(files_of_hdrop(&huge).is_empty());
        // wide list cut mid unit: the odd byte is ignored, the complete unit still decodes
        let mut odd = build_hdrop(&["ab"], true);
        odd.truncate(odd.len() - 3);
        assert_eq!(files_of_hdrop(&odd), ["ab"]);
        // an embedded NUL in a wide name splits it: the next unit starts a new name
        let mut embedded = vec![0u8; DROPFILES_SIZE];
        embedded[0..4].copy_from_slice(&(DROPFILES_SIZE as u32).to_le_bytes());
        embedded[16..20].copy_from_slice(&1i32.to_le_bytes());
        for u in "a\0b".encode_utf16() {
            embedded.extend_from_slice(&u.to_le_bytes());
        }
        embedded.extend_from_slice(&0u16.to_le_bytes());
        embedded.extend_from_slice(&0u16.to_le_bytes());
        assert_eq!(files_of_hdrop(&embedded), ["a", "b"]);
        // ANSI, no terminator at all: the block end ends the name
        let mut no_nul = vec![0u8; DROPFILES_SIZE];
        no_nul[0..4].copy_from_slice(&(DROPFILES_SIZE as u32).to_le_bytes());
        no_nul.extend_from_slice(b"/raw");
        assert_eq!(files_of_hdrop(&no_nul), ["/raw"]);
        // ANSI with embedded NULs: each one ends a name, the empty name stops the list
        let mut ansi_nul = vec![0u8; DROPFILES_SIZE];
        ansi_nul[0..4].copy_from_slice(&(DROPFILES_SIZE as u32).to_le_bytes());
        ansi_nul.extend_from_slice(b"/a\0/b\0\0");
        assert_eq!(files_of_hdrop(&ansi_nul), ["/a", "/b"]);
        // duplicates survive the decoder; existing_only is what de-duplicates
        assert_eq!(files_of_hdrop(&build_hdrop(&["/a", "/a"], false)), ["/a", "/a"]);
        // invalid UTF-8 is lossy, never a panic
        let mut bad_utf8 = vec![0u8; DROPFILES_SIZE];
        bad_utf8[0..4].copy_from_slice(&(DROPFILES_SIZE as u32).to_le_bytes());
        bad_utf8.extend_from_slice(&[0xff, 0xfe, b'x', 0, 0]);
        assert_eq!(files_of_hdrop(&bad_utf8).len(), 1);
        // a wide flag of any nonzero value is wide (the C++ `fWide != 0`)
        let mut flag2 = build_hdrop(&["z"], true);
        flag2[16..20].copy_from_slice(&2i32.to_le_bytes());
        assert_eq!(files_of_hdrop(&flag2), ["z"]);
        // an all-zero wide list: the first empty name ends it
        assert!(files_of_hdrop(&build_hdrop(&[], true)).is_empty());
    }

    #[test]
    fn hdrop_wide_walk_to_the_block_end() {
        // the C++ walk (`while (p < end && *p != 0)`) decodes a final name that runs to the block end
        // unterminated — including a one-wchar name, whose scan stops on its only unit
        let mut cut = build_hdrop(&["a"], true);
        cut.truncate(cut.len() - 4); // the terminator and the empty name, both gone
        assert_eq!(files_of_hdrop(&cut), ["a"]);
        let mut cut = build_hdrop(&["ab", "c"], true);
        cut.truncate(cut.len() - 4);
        assert_eq!(files_of_hdrop(&cut), ["ab", "c"]);
        let mut cut = build_hdrop(&["ab"], true);
        cut.truncate(cut.len() - 4);
        assert_eq!(files_of_hdrop(&cut), ["ab"]);
        // terminated name, but the list's empty name is cut away: the walk ends at the block end
        let mut cut = build_hdrop(&["abc"], true);
        cut.truncate(cut.len() - 2);
        assert_eq!(files_of_hdrop(&cut), ["abc"]);
        // only the first byte of the terminator unit survives: still just the name
        let mut cut = build_hdrop(&["a"], true);
        cut.truncate(cut.len() - 3);
        assert_eq!(files_of_hdrop(&cut), ["a"]);
        // ANSI, the same shape: a one-char final name with nothing after it
        let mut cut = build_hdrop(&["a"], false);
        cut.truncate(cut.len() - 2);
        assert_eq!(files_of_hdrop(&cut), ["a"]);
    }

    #[test]
    fn hdrop_wide_units_at_odd_offsets_and_bad_surrogates() {
        // pFiles lands on an odd byte: units are read from there and the trailing odd byte is dropped
        let mut odd_start = vec![0u8; DROPFILES_SIZE];
        odd_start[0..4].copy_from_slice(&(DROPFILES_SIZE as u32).to_le_bytes());
        odd_start[16..20].copy_from_slice(&1i32.to_le_bytes());
        odd_start.push(0xff);
        odd_start.extend_from_slice(&[b'a', 0, 0, 0, 0, 0]);
        assert_eq!(files_of_hdrop(&odd_start).len(), 1);
        // a lone high surrogate is lossy (U+FFFD), never a panic
        let mut surrogate = vec![0u8; DROPFILES_SIZE];
        surrogate[0..4].copy_from_slice(&(DROPFILES_SIZE as u32).to_le_bytes());
        surrogate[16..20].copy_from_slice(&1i32.to_le_bytes());
        surrogate.extend_from_slice(&0xd800u16.to_le_bytes());
        surrogate.extend_from_slice(&0u16.to_le_bytes());
        surrogate.extend_from_slice(&0u16.to_le_bytes());
        assert_eq!(files_of_hdrop(&surrogate), ["\u{fffd}"]);
        // a single list byte is not a whole unit
        let mut one = vec![0u8; DROPFILES_SIZE];
        one[0..4].copy_from_slice(&(DROPFILES_SIZE as u32).to_le_bytes());
        one[16..20].copy_from_slice(&1i32.to_le_bytes());
        one.push(0x41);
        assert!(files_of_hdrop(&one).is_empty());
    }

    #[test]
    fn existing_only_and_text_fallback() {
        let exists = exists_among(&["/tmp/a.wav", "/tmp/b c.wav", "C:\\Samples\\Kick.wav"]);
        assert_eq!(
            existing_only(&["/tmp/a.wav".into(), "relative.wav".into(), "/tmp/a.wav".into(), "/tmp/no.wav".into(), "/tmp/b c.wav".into()], &exists),
            ["/tmp/a.wav", "/tmp/b c.wav"]
        );
        // the empty entry is dropped too (the C++ p.isNotEmpty())
        assert_eq!(existing_only(&["".into(), "/tmp/a.wav".into()], &exists), ["/tmp/a.wav"]);
        // Round190tpCheck.inc: "text fallback: file:// URIs and paths" / "words stay text"
        assert_eq!(
            files_of_text_with("file:///tmp/a.wav\nfile:///tmp/b%20c.wav", &exists),
            ["/tmp/a.wav", "/tmp/b c.wav"]
        );
        // a plain path is not a URI: its %20 stays literal (OsPaste.h pathsOfText), so it is not the existing file
        assert!(files_of_text_with("file:///tmp/a.wav\n/tmp/b%20c.wav", &exists).is_empty());
        assert!(files_of_text_with("hello world", &exists).is_empty());
        assert!(files_of_text_with("/tmp/no.wav", &exists).is_empty());
        assert!(files_of_text_with("Loop A", &exists).is_empty());
        // not every path is a file: the whole text stays text
        assert!(files_of_text_with("file:///tmp/a.wav\nsome words", &exists).is_empty());
        // the faithful quirk: a duplicated existing path de-duplicates in existingOnly, sizes differ, empty
        assert!(files_of_text_with("/tmp/a.wav\n/tmp/a.wav", &exists).is_empty());
        // over the cap: nothing
        let big = format!("{}\n", "/tmp/a.wav".repeat(200_000));
        assert!(big.chars().count() > MAX_TEXT_CHARS);
        assert!(files_of_text_with(&big, &exists).is_empty());
        // exactly the cap is still read (the C++ test is `>`, not `>=`); the spaces trim off the line
        let at_cap = format!("/tmp/a.wav{}", " ".repeat(MAX_TEXT_CHARS - "/tmp/a.wav".len()));
        assert_eq!(at_cap.chars().count(), MAX_TEXT_CHARS);
        assert_eq!(files_of_text_with(&at_cap, &exists), ["/tmp/a.wav"]);
        // the cap counts characters, not bytes (JUCE String::length()): a comment line of 2-byte chars
        // taking the text past the cap in bytes but not in characters still parses
        let tail = "\n/tmp/a.wav";
        let wide = format!("#{}{}", "é".repeat(MAX_TEXT_CHARS - 1 - tail.chars().count()), tail);
        assert_eq!(wide.chars().count(), MAX_TEXT_CHARS);
        assert!(wide.len() > MAX_TEXT_CHARS, "the byte length alone would trip a byte cap");
        assert_eq!(files_of_text_with(&wide, &exists), ["/tmp/a.wav"]);
        let wider = format!("#{}{}", "é".repeat(MAX_TEXT_CHARS - tail.chars().count()), tail);
        assert_eq!(wider.chars().count(), MAX_TEXT_CHARS + 1);
        assert!(files_of_text_with(&wider, &exists).is_empty());
        // fallback order: system files first, text only when they name nothing existing
        assert_eq!(files_or_text_fallback(&["/tmp/a.wav".into()], "hello", &exists), ["/tmp/a.wav"]);
        assert_eq!(files_or_text_fallback(&["/tmp/no.wav".into()], "/tmp/b c.wav", &exists), ["/tmp/b c.wav"]);
        assert!(files_or_text_fallback(&[], "hello", &exists).is_empty());
    }

    #[test]
    fn text_cap_adversarial_boundaries() {
        let exists = exists_among(&["/tmp/a.wav", "/tmp/café.wav"]);
        // empty / comment-only text: nothing named, under the cap
        assert!(files_of_text_with("", &exists).is_empty());
        assert!(files_of_text_with("# just a comment\n\n", &exists).is_empty());
        // a unicode path itself parses (the cap is the only gate here)
        assert_eq!(files_of_text_with("/tmp/café.wav", &exists), ["/tmp/café.wav"]);
        // astral characters count once each (JUCE String::length() counts code points):
        // a comment line of emoji at exactly the cap in chars, ~4x in bytes, still parses
        let tail = "\n/tmp/a.wav";
        let wide = format!("#{}{}", "😀".repeat(MAX_TEXT_CHARS - 1 - tail.chars().count()), tail);
        assert_eq!(wide.chars().count(), MAX_TEXT_CHARS);
        assert!(wide.len() > MAX_TEXT_CHARS * 3);
        assert_eq!(files_of_text_with(&wide, &exists), ["/tmp/a.wav"]);
        let wider = format!("#{}{}", "😀".repeat(MAX_TEXT_CHARS - tail.chars().count()), tail);
        assert_eq!(wider.chars().count(), MAX_TEXT_CHARS + 1);
        assert!(files_of_text_with(&wider, &exists).is_empty());
        // combining sequences count per code point, not per grapheme: "e" + U+0301 is 2 chars
        let pairs = (MAX_TEXT_CHARS - 1 - tail.chars().count()) / 2;
        let combined = format!("#{}{}", "e\u{301}".repeat(pairs), tail);
        assert_eq!(combined.chars().count(), 1 + pairs * 2 + tail.chars().count());
        assert_eq!(files_of_text_with(&combined, &exists), ["/tmp/a.wav"]);
        // one trailing space past the cap on the path line itself: nothing
        let over = format!("/tmp/a.wav{}", " ".repeat(MAX_TEXT_CHARS + 1 - "/tmp/a.wav".len()));
        assert_eq!(over.chars().count(), MAX_TEXT_CHARS + 1);
        assert!(files_of_text_with(&over, &exists).is_empty());
    }

    #[test]
    fn text_fallback_against_real_files() {
        let dir = std::env::temp_dir().join(format!("lynx-osclip-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a.wav");
        let b = dir.join("b c.wav");
        std::fs::write(&a, b"x").unwrap();
        std::fs::write(&b, b"x").unwrap();
        let uri = |p: &std::path::Path| format!("file://{}\n", p.display().to_string().replace(' ', "%20"));
        assert_eq!(files_of_text(&format!("{}{}", uri(&a), uri(&b))), [a.to_string_lossy().into_owned(), b.to_string_lossy().into_owned()]);
        // a URI line and a plain path line together (the C++ check's form: uri(fileA) + "\n" + fileB's path)
        let mixed = format!("file://{}\n{}", a.display().to_string().replace(' ', "%20"), b.display());
        assert_eq!(files_of_text(&mixed), [a.to_string_lossy().into_owned(), b.to_string_lossy().into_owned()]);
        assert!(files_of_text(&dir.join("no.wav").display().to_string()).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn paste_choice_rules() {
        // tests/UxTracks190tpTests.inc: uxtracks190tp_paste_source, through filesToPaste's filter
        let found = ["/a.wav".to_string(), "/b.txt".to_string()];
        let wav = |f: &str| f.ends_with(".wav");
        assert_eq!(files_to_paste_from(true, true, &found, true, wav), ["/a.wav"]); // copied after LYNX's own
        assert!(files_to_paste_from(true, true, &found, false, wav).is_empty()); // before it: LYNX's clipboard
        assert_eq!(files_to_paste_from(false, true, &found, false, wav), ["/a.wav"]); // empty LYNX clipboard
        assert!(files_to_paste_from(true, false, &found, true, wav).is_empty()); // switch off
        assert!(files_to_paste_from(false, true, &found, true, |_| false).is_empty()); // nothing placeable
        assert!(files_to_paste_from(true, true, &[], true, wav).is_empty());
    }

    #[test]
    fn may_read_rules() {
        assert!(may_read_from(false, false, false));
        assert!(!may_read_from(true, false, false));
        assert!(may_read_from(true, true, false)); // LYNX_SYSTEM_CLIPBOARD=1
        assert!(may_read_from(true, false, true)); // allowInTestRun
    }

    #[test]
    fn text_hash_is_stable() {
        assert_eq!(text_hash_hex(b""), "cbf29ce484222325");
        assert_eq!(text_hash_hex(b"a"), "af63dc4c8601ec8c");
        assert_eq!(text_hash_hex(b"clip"), text_hash_hex(b"clip"));
        assert_ne!(text_hash_hex(b"a"), text_hash_hex(b"b"));
    }

    #[test]
    fn fake_reply_and_skip_rules() {
        // TARGETS answered (property falls back to the target when the request has none)
        assert_eq!(fake_reply(0, 10, 10, 20), FakeReply::Targets { property: 10 });
        assert_eq!(fake_reply(7, 10, 10, 20), FakeReply::Targets { property: 7 });
        assert_eq!(fake_reply(0, 20, 10, 20), FakeReply::Data { property: 20 });
        assert_eq!(fake_reply(7, 20, 10, 20), FakeReply::Data { property: 7 });
        assert_eq!(fake_reply(0, 99, 10, 20), FakeReply::Refuse);
        // the desktop-display guard
        assert!(fake_owner_skip_reason(None, false).is_some());
        assert!(fake_owner_skip_reason(Some(""), false).is_some());
        assert!(fake_owner_skip_reason(Some(":0"), true).is_some());
        assert!(fake_owner_skip_reason(Some(":0"), false).is_none());
        assert!(fake_owner_skip_reason(Some(":99"), true).is_none());
        // the C++ note's message, verbatim
        assert_eq!(fake_owner_skip_reason(Some(":0"), true).unwrap(), "skipped: the display is a desktop's (:0)");
        assert_eq!(fake_owner_skip_reason(None, false).unwrap(), "skipped: the display is a desktop's ()");
    }

    /// The whole state machine in one test (the state is process-global; see the C++ checks in
    /// Round190tpCheck.inc, which drive it through `setProviderForChecks` + a mutable token).
    #[test]
    fn provider_state_machine() {
        let dir = std::env::temp_dir().join(format!("lynx-osclip-state-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a.wav");
        let b = dir.join("b.txt");
        std::fs::write(&a, b"x").unwrap();
        std::fs::write(&b, b"x").unwrap();
        let copied = vec![a.to_string_lossy().into_owned(), b.to_string_lossy().into_owned()];
        let token = Arc::new(Mutex::new("copy 1".to_string()));
        let (copied_c, token_c) = (copied.clone(), token.clone());
        set_provider_for_checks(
            Some(Box::new(move || copied_c.clone())),
            Some(Box::new(move || token_c.lock().unwrap().clone())),
        );
        // provider path: existing files only, order kept
        assert_eq!(files(), copied);
        assert_eq!(change_token(), "copy 1");
        // LYNX's own copy: the same clipboard no longer wins a paste with content...
        note_own_copy();
        let wav = |f: &str| f.ends_with(".wav");
        assert!(files_to_paste(true, Some(&wav)).is_empty());
        // ...but an empty LYNX clipboard still takes the files
        assert_eq!(files_to_paste(false, Some(&wav)), [copied[0].clone()]);
        // a fresh copy in the file manager: the files win again
        *token.lock().unwrap() = "copy 2".to_string();
        assert_eq!(files_to_paste(true, Some(&wav)), [copied[0].clone()]);
        // the switch off: never the files
        let was = os_paste::enabled();
        os_paste::set_enabled(false);
        assert!(files_to_paste(false, None).is_empty());
        os_paste::set_enabled(was);
        // a new provider forgets LYNX's own copy (setProviderForChecks resets it)
        note_own_copy();
        assert!(files_to_paste(true, Some(&wav)).is_empty());
        let copied2 = copied.clone();
        set_provider_for_checks(Some(Box::new(move || copied2.clone())), Some(Box::new(|| "copy 2".to_string())));
        assert_eq!(files_to_paste(true, Some(&wav)), [copied[0].clone()]);
        // provider without a token fn: the token is the joined list (the C++ changeToken branch)
        let copied3 = copied.clone();
        set_provider_for_checks(Some(Box::new(move || copied3.clone())), None);
        assert_eq!(change_token(), copied.join("\n"));
        // a token fn alone: changeToken takes it with no file provider
        set_provider_for_checks(None, Some(Box::new(|| "tok".to_string())));
        assert_eq!(change_token(), "tok");
        // the provider's list goes through existingOnly too: a missing path and a repeat are dropped
        let a_path = a.to_string_lossy().into_owned();
        let dup = vec![a_path.clone(), a_path.clone(), dir.join("missing.wav").to_string_lossy().into_owned()];
        set_provider_for_checks(Some(Box::new(move || dup.clone())), None);
        assert_eq!(files(), [a_path.clone()]);
        // accepts None: every file is placeable
        assert_eq!(files_to_paste(true, None), [a_path]);
        // cleanup: no provider, no test-run allowance (other tests must see the plain state)
        set_provider_for_checks(None, None);
        allow_in_test_run(false);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn switch_is_shared_with_os_paste() {
        // filesToPaste checks ospaste::enabled first; the AtomicBool is that switch.
        let was = os_paste::enabled();
        os_paste::set_enabled(false);
        assert!(!os_paste::enabled());
        os_paste::set_enabled(was);
        assert_eq!(os_paste::enabled(), was);
    }

    /// JUCE's `String::fromUTF8 (data, numItems)` (the C++ `requestTarget`) stops at the first NUL: a
    /// NUL-terminated property yields its text, and anything after a NUL is not part of it.
    #[cfg(any(target_os = "linux", target_os = "dragonfly", target_os = "freebsd", target_os = "netbsd", target_os = "openbsd"))]
    #[test]
    fn x11_text_stops_at_the_first_nul() {
        use super::x11::text_of_bytes;
        assert_eq!(text_of_bytes(b"file:///tmp/a.wav"), "file:///tmp/a.wav");
        assert_eq!(text_of_bytes(b"file:///tmp/a.wav\0"), "file:///tmp/a.wav");
        assert_eq!(text_of_bytes(b"file:///tmp/a.wav\0garbage\nmore"), "file:///tmp/a.wav");
        assert_eq!(text_of_bytes(b"file:///tmp/a.wav\nfile:///tmp/b.wav\0"), "file:///tmp/a.wav\nfile:///tmp/b.wav");
        assert_eq!(text_of_bytes(b"\0abc"), "");
        assert_eq!(text_of_bytes(b""), "");
        assert_eq!(text_of_bytes("café\0x".as_bytes()), "café");
        // and the truncated text is the file list the C++ would parse
        assert_eq!(os_paste::paths_of_text(&text_of_bytes(b"file:///tmp/a.wav\0file:///tmp/b.wav")), ["/tmp/a.wav"]);
    }

    /// Round190tpCheck.inc's X11 section, end to end when a display is usable: a fake owner (another
    /// connection) answers `text/uri-list`, then GNOME's form, over the real X server. Skips - without
    /// failing - exactly where the C++ check notes the skip (desktop display, an owner already there).
    #[cfg(any(target_os = "linux", target_os = "dragonfly", target_os = "freebsd", target_os = "netbsd", target_os = "openbsd"))]
    #[test]
    fn x11_fake_owner_roundtrip() {
        let dir = std::env::temp_dir().join(format!("lynx-osclip-x11-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a.wav");
        let b = dir.join("b c.wav");
        std::fs::write(&a, b"x").unwrap();
        std::fs::write(&b, b"x").unwrap();
        let copied = vec![a.to_string_lossy().into_owned(), b.to_string_lossy().into_owned()];
        let uri = |p: &std::path::Path| format!("file://{}", p.display().to_string().replace(' ', "%20"));
        let list = format!("# from a file manager\r\n{}\r\n{}\r\n", uri(&a), uri(&b));
        set_provider_for_checks(None, None);
        let why = start_fake_owner_for_checks("text/uri-list", &list);
        if why.is_empty() {
            let got = read_system_files();
            assert_eq!(got, copied, "X11: text/uri-list read from another program's CLIPBOARD");
            assert!(fake_owner_answers_for_checks() >= 1);
            // files() reads the same owner (in a normal test run may_read is not gated)
            assert_eq!(files(), copied);
            // the token carries the owner and the list itself
            let token = change_token();
            assert!(token.contains('|') && token.ends_with(&copied.join("\n")), "token: {token}");
            stop_fake_owner_for_checks();
            assert_eq!(fake_owner_answers_for_checks(), 0);
            // GNOME's own form only
            if start_fake_owner_for_checks("x-special/gnome-copied-files", &format!("copy\n{}", uri(&b))).is_empty() {
                assert_eq!(read_system_files(), [copied[1].clone()]);
                stop_fake_owner_for_checks();
            }
            // a NUL ends the text (JUCE's string): what follows it is not read
            if start_fake_owner_for_checks("text/uri-list", &format!("{}\0{}", uri(&a), uri(&b))).is_empty() {
                assert_eq!(read_system_files(), [copied[0].clone()]);
                stop_fake_owner_for_checks();
            }
            // an owner without a file list gives no files
            if start_fake_owner_for_checks("text/html", "<b>hello</b>").is_empty() {
                assert!(read_system_files().is_empty());
                // no files: the token is the owner plus the text's hash (the C++ changeToken)
                let text = clipboard_text();
                let token = change_token();
                assert!(token.ends_with(&format!("|{}", text_hash_hex(text.as_bytes()))), "token: {token} (text: {text:?})");
                stop_fake_owner_for_checks();
            }
        } else {
            // the C++ `note ("X11 clipboard: " + why)` path: still prove the token/fallback shape
            assert!(why.starts_with("skipped:"), "{why}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

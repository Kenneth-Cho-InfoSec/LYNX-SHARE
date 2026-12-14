//! Port of `src/platform/OsClipboardFilesMac.mm` (issue #366, round 190tp): Finder's copied files on the general
//! pasteboard, and its change count.
//!
//! The NSPasteboard / NSURL calls are `cfg(target_os = "macos")` glue with documented `unsafe`; the selection rule
//! (only file URLs with a path) and the change-count text are pure and tested everywhere.

/// The files of a list of pasteboard items: each `(is_file_url, path)` keeps its path only when it is a file URL with
/// one (the C++ loop's `[url isFileURL] && [url path] != nil`).
pub fn file_paths(items: impl IntoIterator<Item = (bool, Option<String>)>) -> Vec<String> {
    items.into_iter().filter(|(is_file, path)| *is_file && path.is_some()).filter_map(|(_, path)| path).collect()
}

/// The change count as the C++ returns it (`juce::String ((juce::int64) count)`).
pub fn change_count_text(count: i64) -> String {
    count.to_string()
}

/// The Finder file list of the general pasteboard.
#[cfg(target_os = "macos")]
pub fn mac_pasteboard_files() -> Vec<String> {
    // SAFETY: AppKit objects are used through documented selectors and stay alive inside the autorelease pool.
    let items = unsafe { mac::pasteboard_urls() };
    file_paths(items)
}

/// The general pasteboard's change count as text.
#[cfg(target_os = "macos")]
pub fn mac_pasteboard_change_count() -> String {
    // SAFETY: documented NSPasteboard selector; the integer return is a plain value.
    change_count_text(unsafe { mac::change_count() })
}

#[cfg(target_os = "macos")]
mod mac {
    use std::ffi::{c_char, c_void};

    /// An Objective-C global with a raw-pointer value: `Sync` because the runtime owns it and it is only read.
    #[repr(transparent)]
    struct SyncPtr(*mut c_void);
    // SAFETY: the class / key objects are immutable for the process' life.
    unsafe impl Sync for SyncPtr {}

    #[link(name = "AppKit", kind = "framework")]
    unsafe extern "C" {
        static NSPasteboardURLReadingFileURLsOnlyKey: SyncPtr;
    }

    unsafe extern "C" {
        fn objc_getClass(name: *const c_char) -> *mut c_void;
        fn sel_registerName(name: *const c_char) -> *mut c_void;
        fn objc_msgSend();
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

    unsafe fn msg_i64(obj: Ptr, name: &str) -> i64 {
        let f: unsafe extern "C" fn(Ptr, Ptr) -> i64 = send!(_);
        f(obj, sel(name))
    }

    unsafe fn msg_usize(obj: Ptr, name: &str) -> usize {
        let f: unsafe extern "C" fn(Ptr, Ptr) -> usize = send!(_);
        f(obj, sel(name))
    }

    unsafe fn msg_bool(obj: Ptr, name: &str) -> bool {
        let f: unsafe extern "C" fn(Ptr, Ptr) -> i8 = send!(_);
        f(obj, sel(name)) != 0
    }

    unsafe fn ns_array_object(array: Ptr, index: usize) -> Ptr {
        let f: unsafe extern "C" fn(Ptr, Ptr, usize) -> Ptr = send!(_);
        f(array, sel("objectAtIndex:"), index)
    }

    fn c_string(ptr: *const c_char) -> Option<String> {
        if ptr.is_null() {
            return None;
        }
        // SAFETY: a NUL-terminated UTF-8 string owned by the URL.
        Some(unsafe { std::ffi::CStr::from_ptr(ptr) }.to_string_lossy().into_owned())
    }

    unsafe fn msg_i8_arg(obj: Ptr, name: &str, arg: i8) -> Ptr {
        let f: unsafe extern "C" fn(Ptr, Ptr, i8) -> Ptr = send!(_);
        f(obj, sel(name), arg)
    }

    /// `(isFileURL, path)` for every URL the pasteboard read returns.
    pub unsafe fn pasteboard_urls() -> Vec<(bool, Option<String>)> {
        let board = msg0(class("NSPasteboard"), "generalPasteboard");
        // [NSArray arrayWithObject:[NSURL class]]
        let classes = {
            let f: unsafe extern "C" fn(Ptr, Ptr, Ptr) -> Ptr = send!(_);
            f(class("NSArray"), sel("arrayWithObject:"), class("NSURL"))
        };
        // [NSNumber numberWithBool:YES]
        let yes = msg_i8_arg(class("NSNumber"), "numberWithBool:", 1);
        // [NSDictionary dictionaryWithObject:yes forKey:NSPasteboardURLReadingFileURLsOnlyKey]
        let options = {
            let f: unsafe extern "C" fn(Ptr, Ptr, Ptr, Ptr) -> Ptr = send!(_);
            f(class("NSDictionary"), sel("dictionaryWithObject:forKey:"), yes, NSPasteboardURLReadingFileURLsOnlyKey.0)
        };
        // [board readObjectsForClasses:classes options:options]
        let urls = {
            let f: unsafe extern "C" fn(Ptr, Ptr, Ptr, Ptr) -> Ptr = send!(_);
            f(board, sel("readObjectsForClasses:options:"), classes, options)
        };
        if urls.is_null() {
            return Vec::new();
        }
        let count = msg_usize(urls, "count");
        let mut out = Vec::with_capacity(count);
        for i in 0..count {
            let url = ns_array_object(urls, i);
            let is_file = msg_bool(url, "isFileURL");
            let path = c_string(msg0(url, "path").cast::<c_char>());
            out.push((is_file, path));
        }
        out
    }

    pub unsafe fn change_count() -> i64 {
        let board = msg0(class("NSPasteboard"), "generalPasteboard");
        msg_i64(board, "changeCount")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_file_urls_with_a_path_are_files() {
        let items = vec![
            (true, Some("/tmp/a.wav".to_owned())),
            (false, Some("https://example.com".to_owned())),
            (true, None),
            (true, Some("/tmp/b.txt".to_owned())),
        ];
        assert_eq!(file_paths(items), vec!["/tmp/a.wav".to_owned(), "/tmp/b.txt".to_owned()]);
        assert!(file_paths(Vec::<(bool, Option<String>)>::new()).is_empty());
    }

    #[test]
    fn the_change_count_is_decimal_text() {
        assert_eq!(change_count_text(0), "0");
        assert_eq!(change_count_text(-1), "-1");
        assert_eq!(change_count_text(12345), "12345");
    }
}

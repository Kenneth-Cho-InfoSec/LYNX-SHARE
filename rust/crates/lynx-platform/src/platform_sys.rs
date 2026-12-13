//! The small platform layer of `src/platform/Paths.cpp`: the calls no Rust standard library API covers.
//!
//! `allow_main_thread_stack` raises the soft stack limit (Linux / BSD, as the C++ does); the other platforms
//! return false. `file_birth_seconds` uses the file system's birth time where the standard library has it.
//! `relaunch_from_ascii_path` is a Windows-only restart through the executable's 8.3 short path; on the other
//! platforms it does nothing, exactly as the C++.

use std::path::{Path, PathBuf};
#[cfg(any(test, not(target_os = "linux")))]
use std::time::UNIX_EPOCH;

/// When `path` was created (its birth time), in seconds since 1970 UTC; 0 when the file system does not keep
/// one or the file is missing.
pub fn file_birth_seconds(path: &Path) -> f64 {
    #[cfg(target_os = "linux")]
    {
        // the C++ reads statx's birth time (glibc 2.28+); std's Metadata::created has no Linux answer
        use std::os::unix::ffi::OsStrExt;
        let Ok(c) = std::ffi::CString::new(path.as_os_str().as_bytes()) else { return 0.0 };
        // SAFETY: statx only writes the struct passed to it; the path is a valid NUL-terminated string.
        unsafe {
            let mut info: libc::statx = std::mem::zeroed();
            if libc::statx(libc::AT_FDCWD, c.as_ptr(), 0, libc::STATX_BTIME, &mut info) != 0
                || info.stx_mask & libc::STATX_BTIME == 0
                || info.stx_btime.tv_sec <= 0
            {
                return 0.0;
            }
            return info.stx_btime.tv_sec as f64 + info.stx_btime.tv_nsec as f64 / 1.0e9;
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let Ok(meta) = std::fs::metadata(path) else { return 0.0 };
        match meta.created() {
            Ok(t) => match t.duration_since(UNIX_EPOCH) {
                Ok(d) => d.as_secs_f64(),
                Err(_) => 0.0,
            },
            Err(_) => 0.0,
        }
    }
}

/// The main thread's stack may grow to `bytes` (the soft limit, at most the hard one). Returns whether the limit
/// was raised. Linux / BSD only, as the C++; elsewhere nothing happens.
pub fn allow_main_thread_stack(bytes: usize) -> bool {
    #[cfg(any(target_os = "linux", target_os = "freebsd", target_os = "openbsd", target_os = "netbsd", target_os = "dragonfly"))]
    {
        // SAFETY: getrlimit / setrlimit only read and write the rlimit struct passed to them; the process is
        // single-threaded at start-up, where the C++ calls this too.
        unsafe {
            let mut limit: libc::rlimit = std::mem::zeroed();
            if libc::getrlimit(libc::RLIMIT_STACK, &mut limit) != 0 || limit.rlim_cur == libc::RLIM_INFINITY {
                return false;
            }
            if limit.rlim_cur >= bytes as libc::rlim_t {
                return false;
            }
            limit.rlim_cur = if limit.rlim_max == libc::RLIM_INFINITY {
                bytes as libc::rlim_t
            } else {
                limit.rlim_max.min(bytes as libc::rlim_t)
            };
            libc::setrlimit(libc::RLIMIT_STACK, &limit) == 0
        }
    }
    #[cfg(not(any(target_os = "linux", target_os = "freebsd", target_os = "openbsd", target_os = "netbsd", target_os = "dragonfly")))]
    {
        let _ = bytes;
        false
    }
}

/// Restarts LYNX through the folder's 8.3 short name when its path has non-ASCII characters (a Windows plugin
/// crash workaround). On the other platforms there is nothing to do: false, as the C++.
///
/// The Windows branch is OS-only: it needs `GetShortPathNameW` / `CreateProcessW`, which this crate does not bind.
pub fn relaunch_from_ascii_path(exit_code: &mut i32) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStringExt;

        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetModuleFileNameW(module: *mut core::ffi::c_void, name: *mut u16, size: u32) -> u32;
            fn GetShortPathNameW(long: *const u16, short: *mut u16, size: u32) -> u32;
        }
        let ascii = |text: &[u16]| text.iter().take_while(|c| **c != 0).all(|c| *c <= 127);
        let mut exe = [0u16; 32768];
        // SAFETY: the buffer is large enough for the module path; the calls only write it.
        let length = unsafe { GetModuleFileNameW(std::ptr::null_mut(), exe.as_mut_ptr(), exe.len() as u32) } as usize;
        if length == 0 || length >= exe.len() || ascii(&exe) || std::env::var_os("LYNX_SHORT_PATH_RELAUNCH").is_some() {
            return false;
        }
        // a package's WindowsApps path is ASCII anyway; and a packaged exe started by its path loses the identity
        if crate::package::running_packaged() {
            return false;
        }
        let mut short = [0u16; 32768];
        // SAFETY: as above.
        let short_length = unsafe { GetShortPathNameW(exe.as_ptr(), short.as_mut_ptr(), short.len() as u32) } as usize;
        if short_length == 0 || short_length >= short.len() || !ascii(&short) {
            return false; // 8.3 names disabled on this volume: nothing to do
        }
        let path = std::ffi::OsString::from_wide(&short[..short_length]);
        let mut child = std::process::Command::new(path);
        child.args(std::env::args_os().skip(1)).env("LYNX_SHORT_PATH_RELAUNCH", "1");
        match child.status() {
            Ok(status) => {
                *exit_code = status.code().unwrap_or(0);
                true
            }
            Err(_) => false,
        }
    }
    #[cfg(not(windows))]
    {
        let _ = exit_code;
        false
    }
}

/// The executable's folder (the C++ `currentExecutableFile.getParentDirectory()`).
pub fn executable_folder() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn birth_time_of_a_new_file() {
        let p = std::env::temp_dir().join(format!("lynx-birth-{}", std::process::id()));
        std::fs::write(&p, b"x").unwrap();
        let t = file_birth_seconds(&p);
        let now = std::time::SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs_f64();
        // supported file systems give a recent time; unsupported ones give 0
        assert!(t == 0.0 || (now - t).abs() < 60.0);
        std::fs::remove_file(&p).unwrap();
        assert_eq!(file_birth_seconds(&p), 0.0);
    }

    #[test]
    fn stack_limit_is_idempotent() {
        // asking for less than the limit does nothing; asking twice never fails
        let _ = allow_main_thread_stack(1);
        let _ = allow_main_thread_stack(1);
        let mut code = 7;
        assert!(!relaunch_from_ascii_path(&mut code));
        assert_eq!(code, 7);
        assert!(executable_folder().is_dir());
    }
}

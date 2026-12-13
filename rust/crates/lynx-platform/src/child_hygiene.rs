//! Port of the portable logic of `src/platform/ChildHygiene.{h,cpp}` (issue #359).
//!
//! The C++ exports its own `waitpid` from the executable so that plugins bind to it: a call for one child that fails
//! with ECHILD sets `*status` to 0, which ends JUCE's `GtkChildProcess::killChild` loop. A Rust binary cannot override
//! the C library's `waitpid` symbol this way without a `#[no_mangle]` definition that would clash with libc's, so the
//! rewrite is ported as [`rescue_status`] (the rule) and the exported symbol is documented as OS/linker-only.
//!
//! [`StartFds`] and [`close_on_exec_for_own_descriptors`] are the descriptor hygiene: every descriptor LYNX opened
//! after start-up (before the first plugin loads) gets `FD_CLOEXEC`, so a plugin's helper does not inherit it; the ones
//! LYNX was started with are left alone. Linux/BSD reads /proc/self/fd, as the C++.

/// The descriptors open when the process started (fds 0-1023, one bit each).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartFds {
    words: [u64; 16],
}

pub const TRACKED_FDS: i32 = 1024;

impl Default for StartFds {
    fn default() -> Self {
        Self { words: [0; 16] }
    }
}

impl StartFds {
    pub fn from_fds(fds: impl IntoIterator<Item = i32>) -> Self {
        let mut s = Self::default();
        for fd in fds {
            if (0..TRACKED_FDS).contains(&fd) {
                s.words[(fd / 64) as usize] |= 1 << (fd % 64);
            }
        }
        s
    }

    /// Records the descriptors open now: call once at start-up, before any plugin is loaded.
    pub fn record_now() -> Self {
        Self::from_fds(open_fds().unwrap_or_default())
    }

    pub fn started_with(&self, fd: i32) -> bool {
        (0..TRACKED_FDS).contains(&fd) && self.words[(fd / 64) as usize] & (1 << (fd % 64)) != 0
    }
}

/// The descriptors currently open (from /proc/self/fd on Linux/BSD); none where that does not exist. The directory's
/// own descriptor is left out, as the C++ does.
#[cfg(unix)]
pub fn open_fds() -> Option<Vec<i32>> {
    // SAFETY: opendir / readdir / closedir on a valid directory stream; d_name is a NUL-terminated string.
    unsafe {
        let dir = libc::opendir(c"/proc/self/fd".as_ptr());
        if dir.is_null() {
            return None;
        }
        let own = libc::dirfd(dir);
        let mut out = Vec::new();
        loop {
            let entry = libc::readdir(dir);
            if entry.is_null() {
                break;
            }
            let name = std::ffi::CStr::from_ptr((*entry).d_name.as_ptr());
            if let Ok(text) = name.to_str() {
                if let Ok(fd) = text.parse::<i32>() {
                    if fd != own {
                        out.push(fd);
                    }
                }
            }
        }
        libc::closedir(dir);
        Some(out)
    }
}

#[cfg(not(unix))]
pub fn open_fds() -> Option<Vec<i32>> {
    let dir = std::fs::read_dir("/proc/self/fd").ok()?;
    let mut out = Vec::new();
    for entry in dir.flatten() {
        if let Some(fd) = entry.file_name().to_str().and_then(|s| s.parse::<i32>().ok()) {
            out.push(fd);
        }
    }
    Some(out)
}

/// The C++ waitpid wrapper's rule: a call for one child (`pid > 0`) that failed with ECHILD sets `status` to 0.
/// Returns whether it did (the caller's waitpid still returns the error).
pub fn rescue_status(result: i64, errno: i32, pid: i32, status: &mut i32) -> bool {
    #[cfg(unix)]
    let echld = libc::ECHILD;
    #[cfg(not(unix))]
    let echld = 10;
    if result < 0 && errno == echld && pid > 0 {
        *status = 0;
        true
    } else {
        false
    }
}

/// Sets FD_CLOEXEC on `fd` (unless it is stdin/stdout/stderr). Returns whether it changed anything.
#[cfg(any(target_os = "linux", target_os = "android"))]
pub fn set_cloexec(fd: i32) -> std::io::Result<bool> {
    if (0..=2).contains(&fd) {
        return Ok(false);
    }
    // SAFETY: fcntl only reads and writes the descriptor's flags; `fd` is a plain integer.
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFD) };
    if flags < 0 {
        return Err(std::io::Error::last_os_error());
    }
    if flags & libc::FD_CLOEXEC != 0 {
        return Ok(false);
    }
    // SAFETY: as above.
    if unsafe { libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC) } < 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(true)
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
pub fn set_cloexec(_fd: i32) -> std::io::Result<bool> {
    Ok(false)
}

/// Gives every descriptor opened after start-up FD_CLOEXEC. Returns how many were changed. Call once, on the main
/// thread, before any plugin is loaded.
pub fn close_on_exec_for_own_descriptors(started: &StartFds) -> usize {
    let mut changed = 0;
    for fd in open_fds().unwrap_or_default() {
        if started.started_with(fd) {
            continue;
        }
        if matches!(set_cloexec(fd), Ok(true)) {
            changed += 1;
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_set_remembers_descriptors() {
        let s = StartFds::from_fds([0, 1, 2, 63, 64, 2000, -1]);
        assert!(s.started_with(0) && s.started_with(63) && s.started_with(64));
        assert!(!s.started_with(65) && !s.started_with(2000) && !s.started_with(-1));
        assert!(!StartFds::default().started_with(1));
    }

    #[test]
    fn waitpid_status_rescue() {
        let mut status = 1234;
        assert!(rescue_status(-1, 10, 42, &mut status)); // ECHILD on Linux
        assert_eq!(status, 0);
        let mut status = 1234;
        assert!(!rescue_status(-1, 4, 42, &mut status)); // EINTR: untouched
        assert_eq!(status, 1234);
        let mut status = 7;
        assert!(!rescue_status(-1, 10, -1, &mut status)); // not one child
        assert_eq!(status, 7);
        let mut status = 7;
        assert!(!rescue_status(42, 0, 42, &mut status)); // a normal wait
        assert_eq!(status, 7);
    }

    #[cfg(any(target_os = "linux", target_os = "android"))]
    #[test]
    fn new_descriptors_get_close_on_exec() {
        let before = StartFds::record_now();
        // a pipe: the C library makes its ends without FD_CLOEXEC
        let mut fds = [0i32; 2];
        // SAFETY: pipe writes two descriptors into the array.
        assert_eq!(unsafe { libc::pipe(fds.as_mut_ptr()) }, 0);
        let fd = fds[0];
        assert!(!before.started_with(fd));
        assert!(set_cloexec(fd).unwrap());
        assert!(!set_cloexec(fd).unwrap()); // already set
        // a descriptor that was open at start-up is left as it is
        assert!(!set_cloexec(1).unwrap());
        assert_eq!(set_cloexec(-1).unwrap_err().raw_os_error(), Some(libc::EBADF));
        // SAFETY: both descriptors came from the pipe above and are closed once.
        unsafe {
            libc::close(fds[0]);
            libc::close(fds[1]);
        }
    }
}

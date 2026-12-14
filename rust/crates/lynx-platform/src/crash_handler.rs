//! Port of the portable crash-reporting core of `src/platform/CrashGuard.cpp`: the last-resort signal handlers, the
//! text report (signal, address, pid, time, frames) and the watchdog that ends a handler that hangs.
//!
//! This is genuinely OS code and every entry point here is `unsafe` where it installs process-wide state. The handler
//! runs on a broken thread and writes with open / write only; the frame walk uses the C library's backtrace (pre-warmed
//! at install, because its first call may allocate), which is what the C++ does as well. On Windows the branch below
//! installs an unhandled-exception filter that writes the report and, when dbghelp is present, a minidump.
//!
//! A crash leaves the process in an unknown state: the handler writes what it can and exits.

use std::path::Path;

/// The facts a report carries.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CrashInfo {
    pub signal: i32,
    pub code: u32,
    pub address: u64,
    pub pid: u32,
    pub seconds: u64,
}

/// Short English description of an exception code ("access violation", ...), or "exception".
pub fn describe_exception(code: u32) -> &'static str {
    // a signal caught by call() on Linux / macOS (the C++ checks this before the NTSTATUS table there)
    #[cfg(all(unix, not(windows)))]
    if code & 0xFFFF_0000 == 0x4C59_0000 {
        let signal = (code & 0xFF) as i32;
        return if signal == libc::SIGSEGV {
            "segmentation fault"
        } else if signal == libc::SIGBUS {
            "bus error"
        } else if signal == libc::SIGILL {
            "illegal instruction"
        } else if signal == libc::SIGFPE {
            "floating-point exception"
        } else {
            "signal"
        };
    }
    match code {
        0xC000_0005 => "access violation",
        0xC000_001D => "illegal instruction",
        0xC000_0094 => "integer division by zero",
        0xC000_00FD => "stack overflow",
        0xC000_008E | 0xC000_0090 | 0xC000_0091 | 0xC000_0093 => "floating-point exception",
        0xC000_0409 => "buffer overrun",
        0xC000_0374 => "heap corruption",
        0xE06D_7363 | 0x2047_4343 => "C++ exception",
        _ => "exception",
    }
}

/// A signal's short name.
pub fn signal_name(signal: i32) -> &'static str {
    match signal {
        4 => "SIGILL",
        6 => "SIGABRT",
        7 => "SIGBUS",
        8 => "SIGFPE",
        11 => "SIGSEGV",
        31 => "SIGSYS",
        _ => "signal",
    }
}

/// The report's text: the signal (and Windows code), the address, pid and time, then one line per frame.
pub fn crash_report_text(info: &CrashInfo, frames: &[u64]) -> String {
    let mut text = String::from("LYNX crash report\n");
    text += &format!("signal={} ({})", info.signal, signal_name(info.signal));
    if info.code != 0 {
        text += &format!(" code=0x{:08X} ({})", info.code, describe_exception(info.code));
    }
    text += "\n";
    text += &format!("address=0x{:016X}\npid={}\ntime={}\n", info.address, info.pid, info.seconds);
    text += &format!("frames={}\n", frames.len());
    for (i, f) in frames.iter().enumerate() {
        text += &format!("{i}: 0x{f:016X}\n");
    }
    text
}

/// Whether the watchdog ends a handler that has hung: armed, and past its limit.
pub fn watchdog_should_exit(armed_at_ms: Option<u64>, now_ms: u64, limit_ms: u64) -> bool {
    armed_at_ms.is_some_and(|at| now_ms.saturating_sub(at) >= limit_ms)
}

#[cfg(unix)]
mod unix {
    use std::ffi::c_void;
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, AtomicU8, Ordering};

    // the C library's (glibc / libSystem) frame walker; declared here so the same code builds on every Unix
    unsafe extern "C" {
        fn backtrace(buffer: *mut *mut c_void, size: libc::c_int) -> libc::c_int;
    }

    const MAX_FOLDER: usize = 3500;
    // The folder is written once by install() and read by the signal handler. Atomics keep that a data-race-free
    // handover: the C++ used a plain global, which the handler only read after the write.
    static FOLDER: [AtomicU8; MAX_FOLDER] = [const { AtomicU8::new(0) }; MAX_FOLDER];
    static FOLDER_LEN: AtomicU64 = AtomicU64::new(0);
    static ARMED_AT_MS: AtomicU64 = AtomicU64::new(0);
    static ARMED: AtomicBool = AtomicBool::new(false);
    static WATCHDOG_MS: AtomicU64 = AtomicU64::new(60_000);
    static EXIT_CODE: AtomicI32 = AtomicI32::new(0);

    /// Stores the crash folder for the signal handler. The bytes go through the atomics slot by
    /// slot and the length is stored last (SeqCst), so the handler never sees a half-written
    /// folder. Writing the plain `[u8; MAX_FOLDER]` static through a `*const` cast to `*mut`
    /// instead was the SIGSEGV: an immutable static need not live in writable pages.
    pub(super) fn store_folder(folder: &[u8]) {
        let n = folder.len().min(MAX_FOLDER);
        for (slot, b) in FOLDER.iter().zip(folder.iter()).take(n) {
            slot.store(*b, Ordering::Relaxed);
        }
        FOLDER_LEN.store(n as u64, Ordering::SeqCst);
    }

    /// Copies the stored folder into `buf`; returns the length copied.
    pub(super) fn folder_into(buf: &mut [u8]) -> usize {
        let n = (FOLDER_LEN.load(Ordering::SeqCst) as usize).min(MAX_FOLDER).min(buf.len());
        for (dst, slot) in buf.iter_mut().zip(&FOLDER[..n]) {
            *dst = slot.load(Ordering::Relaxed);
        }
        n
    }

    fn now_ms() -> u64 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
    }

    fn push_str(buf: &mut [u8], at: &mut usize, text: &str) {
        for b in text.bytes() {
            if *at < buf.len() {
                buf[*at] = b;
                *at += 1;
            }
        }
    }

    fn push_u64(buf: &mut [u8], at: &mut usize, mut v: u64) {
        let mut digits = [0u8; 20];
        let mut n = 0;
        loop {
            digits[n] = b'0' + (v % 10) as u8;
            n += 1;
            v /= 10;
            if v == 0 {
                break;
            }
        }
        while n > 0 {
            n -= 1;
            if *at < buf.len() {
                buf[*at] = digits[n];
                *at += 1;
            }
        }
    }

    fn push_hex(buf: &mut [u8], at: &mut usize, v: u64) {
        push_str(buf, at, "0x");
        for shift in (0..16).rev() {
            let d = ((v >> (shift * 4)) & 0xf) as u8;
            if *at < buf.len() {
                buf[*at] = if d < 10 { b'0' + d } else { b'a' + d - 10 };
                *at += 1;
            }
        }
    }

    /// The handler's report header, written into `buf` without allocating. Returns the length written.
    pub(super) fn write_report(buf: &mut [u8], signal: i32, address: u64, pid: u64, secs: u64) -> usize {
        let mut at = 0;
        push_str(buf, &mut at, "LYNX crash report\nsignal=");
        push_u64(buf, &mut at, signal as u64);
        push_str(buf, &mut at, " (");
        push_str(buf, &mut at, super::signal_name(signal));
        push_str(buf, &mut at, ")\naddress=");
        push_hex(buf, &mut at, address);
        push_str(buf, &mut at, "\npid=");
        push_u64(buf, &mut at, pid);
        push_str(buf, &mut at, "\ntime=");
        push_u64(buf, &mut at, secs);
        push_str(buf, &mut at, "\nframes=\n");
        at
    }

    #[allow(unsafe_op_in_unsafe_fn)]
    unsafe extern "C" fn on_signal(signal: i32, info: *mut libc::siginfo_t, _context: *mut c_void) {
        // arm first: a handler that hangs is ended by the watchdog
        ARMED.store(true, Ordering::SeqCst);
        ARMED_AT_MS.store(now_ms(), Ordering::SeqCst);
        EXIT_CODE.store(128 + signal, Ordering::SeqCst);

        let mut path = [0u8; MAX_FOLDER + 64];
        let mut at = 0;
        at += folder_into(&mut path[at..]);
        push_str(&mut path, &mut at, "/crash-");
        push_u64(&mut path, &mut at, std::process::id() as u64);
        path[at] = b'-';
        at += 1;
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        push_u64(&mut path, &mut at, secs);
        push_str(&mut path, &mut at, ".txt");
        path[at] = 0;

        #[cfg(target_os = "linux")]
        let address = if info.is_null() { 0 } else { (*info).si_addr() as u64 };
        #[cfg(not(target_os = "linux"))]
        let address = if info.is_null() { 0 } else { (*info).si_addr as u64 };
        let fd = libc::open(path.as_ptr() as *const libc::c_char, libc::O_WRONLY | libc::O_CREAT | libc::O_TRUNC, 0o600);
        if fd >= 0 {
            // no allocation here: the header is built in a stack buffer
            let mut text = [0u8; 512];
            let at = write_report(&mut text, signal, address, std::process::id() as u64, secs);
            libc::write(fd, text.as_ptr() as *const c_void, at);
            let mut frames = [std::ptr::null_mut(); 64];
            let n = backtrace(frames.as_mut_ptr(), frames.len() as i32);
            for frame in frames.iter().take(n.max(0) as usize) {
                let mut line = [0u8; 64];
                let mut at = 0;
                push_hex(&mut line, &mut at, *frame as usize as u64);
                push_str(&mut line, &mut at, "\n");
                libc::write(fd, line.as_ptr() as *const c_void, at);
            }
            libc::close(fd);
        }
        libc::_exit(128 + signal);
    }

    /// Installs the handlers and starts the watchdog. Call once, on the main thread, after the folder exists.
    #[allow(unsafe_op_in_unsafe_fn)]
    pub unsafe fn install(folder: &Path, watchdog_seconds: u64) -> std::io::Result<()> {
        std::fs::create_dir_all(folder)?;
        let bytes = folder.to_string_lossy();
        store_folder(bytes.as_bytes());
        WATCHDOG_MS.store(watchdog_seconds.max(1) * 1000, Ordering::SeqCst);
        // the C library's unwinder may allocate on its first use: do that now, not in the handler
        let mut warm = [std::ptr::null_mut(); 8];
        unsafe {
            backtrace(warm.as_mut_ptr(), warm.len() as i32);
        }
        let mut action: libc::sigaction = unsafe { std::mem::zeroed() };
        action.sa_sigaction = on_signal as *const () as usize;
        action.sa_flags = libc::SA_SIGINFO | libc::SA_NODEFER;
        unsafe {
            libc::sigemptyset(&mut action.sa_mask);
            for sig in [libc::SIGSEGV, libc::SIGBUS, libc::SIGILL, libc::SIGFPE, libc::SIGABRT] {
                if libc::sigaction(sig, &action, std::ptr::null_mut()) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
            }
        }
        std::thread::Builder::new().name("crash-watchdog".to_owned()).spawn(|| loop {
            std::thread::sleep(std::time::Duration::from_millis(100));
            if ARMED.load(Ordering::SeqCst)
                && super::watchdog_should_exit(Some(ARMED_AT_MS.load(Ordering::SeqCst)), now_ms(), WATCHDOG_MS.load(Ordering::SeqCst))
            {
                unsafe { libc::_exit(EXIT_CODE.load(Ordering::SeqCst)) }
            }
        })?;
        Ok(())
    }
}

#[cfg(windows)]
mod windows {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use std::sync::atomic::{AtomicPtr, Ordering};
    use std::sync::OnceLock;

    type Handle = *mut c_void;
    type Hwnd = *mut c_void;
    type Bool = i32;

    #[repr(C)]
    pub struct ExceptionRecord {
        code: u32,
        flags: u32,
        record: *mut ExceptionRecord,
        address: *mut c_void,
        number_parameters: u32,
        information: [usize; 15],
    }

    #[repr(C)]
    pub struct ExceptionPointers {
        record: *mut ExceptionRecord,
        context: *mut c_void,
    }

    #[repr(C)]
    struct ExceptionInformation {
        thread_id: u32,
        exception_pointers: *mut ExceptionPointers,
        client_pointers: i32,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> Handle;
        fn GetCurrentProcessId() -> u32;
        fn GetCurrentThreadId() -> u32;
        fn SetUnhandledExceptionFilter(filter: Option<unsafe extern "system" fn(*mut ExceptionPointers) -> i32>) -> *mut c_void;
        fn GetModuleHandleW(name: *const u16) -> *mut c_void;
        fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
        fn CreateFileW(name: *const u16, access: u32, share: u32, security: *mut c_void, creation: u32, flags: u32, template: Handle) -> Handle;
        fn WriteFile(file: Handle, data: *const c_void, len: u32, written: *mut u32, overlapped: *mut c_void) -> Bool;
        fn CloseHandle(handle: Handle) -> Bool;
    }

    type MiniDumpWriteDump = unsafe extern "system" fn(Handle, u32, Handle, i32, *mut c_void, *mut c_void, *mut c_void) -> Bool;

    static DUMP: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
    static TEXT_PATH: OnceLock<Vec<u16>> = OnceLock::new();
    static DUMP_PATH: OnceLock<Vec<u16>> = OnceLock::new();

    fn wide(p: &Path) -> Vec<u16> {
        p.as_os_str().encode_wide().chain(std::iter::once(0)).collect()
    }

    #[allow(unsafe_op_in_unsafe_fn)]
    unsafe extern "system" fn filter(info: *mut ExceptionPointers) -> i32 {
        let (code, address) = if info.is_null() || unsafe { (*info).record.is_null() } {
            (0, 0)
        } else {
            unsafe { ((*(*info).record).code, (*(*info).record).address as usize as u64) }
        };
        let crash = super::CrashInfo { signal: 0, code, address, pid: unsafe { GetCurrentProcessId() }, seconds: 0 };
        let text = super::crash_report_text(&crash, &[]);
        // SAFETY: the paths were made at install; CreateFileW / WriteFile only touch the file.
        unsafe {
            if let Some(path) = TEXT_PATH.get() {
                let h = CreateFileW(path.as_ptr(), 0x4000_0000, 0, std::ptr::null_mut(), 2, 0x80, std::ptr::null_mut());
                if h as isize != -1 {
                    let mut written = 0u32;
                    WriteFile(h, text.as_ptr() as *const c_void, text.len() as u32, &mut written, std::ptr::null_mut());
                    CloseHandle(h);
                }
            }
            let dump = DUMP.load(Ordering::SeqCst);
            if !dump.is_null() {
                if let Some(path) = DUMP_PATH.get() {
                    let h = CreateFileW(path.as_ptr(), 0x4000_0000, 0, std::ptr::null_mut(), 2, 0x80, std::ptr::null_mut());
                    if h as isize != -1 {
                        let mut ei = ExceptionInformation { thread_id: GetCurrentThreadId(), exception_pointers: info, client_pointers: 0 };
                        let f: MiniDumpWriteDump = std::mem::transmute(dump);
                        f(GetCurrentProcess(), GetCurrentProcessId(), h, 0, &mut ei as *mut _ as *mut c_void, std::ptr::null_mut(), std::ptr::null_mut());
                        CloseHandle(h);
                    }
                }
            }
        }
        1 // EXCEPTION_EXECUTE_HANDLER
    }

    /// Installs the unhandled-exception filter (and loads dbghelp when it is there).
    #[allow(unsafe_op_in_unsafe_fn)]
    pub unsafe fn install(folder: &Path, _watchdog_seconds: u64) -> std::io::Result<()> {
        std::fs::create_dir_all(folder)?;
        let _ = TEXT_PATH.set(wide(&folder.join("crash.txt")));
        let _ = DUMP_PATH.set(wide(&folder.join("crash.dmp")));
        unsafe {
            SetUnhandledExceptionFilter(Some(filter));
            let dbghelp = GetModuleHandleW(b"dbghelp.dll\0".as_ptr() as *const u16);
            if !dbghelp.is_null() {
                if let Some(p) = std::mem::transmute::<*mut c_void, Option<MiniDumpWriteDump>>(GetProcAddress(dbghelp, b"MiniDumpWriteDump\0".as_ptr())) {
                    DUMP.store(p as *mut c_void, Ordering::SeqCst);
                }
            }
        }
        Ok(())
    }
}

/// Installs the crash handlers and starts the watchdog. Unsafe: it changes process-wide signal / exception state and
/// keeps running threads; call once at start-up, on the main thread.
///
/// # Safety
/// The caller must not depend on a normal return after a crash (the handler exits the process) and must keep the folder
/// alive for the process's life.
pub unsafe fn install(folder: &Path, watchdog_seconds: u64) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        unsafe { unix::install(folder, watchdog_seconds) }
    }
    #[cfg(windows)]
    {
        unsafe { windows::install(folder, watchdog_seconds) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exception_and_signal_names() {
        assert_eq!(describe_exception(0xC000_0005), "access violation");
        assert_eq!(describe_exception(0xC000_0374), "heap corruption");
        assert_eq!(describe_exception(0xE06D_7363), "C++ exception");
        assert_eq!(describe_exception(1), "exception");
        #[cfg(all(unix, not(windows)))]
        {
            assert_eq!(describe_exception(0x4C59_0000 | libc::SIGSEGV as u32), "segmentation fault");
            assert_eq!(describe_exception(0x4C59_0000 | libc::SIGBUS as u32), "bus error");
            assert_eq!(describe_exception(0x4C59_0000 | libc::SIGILL as u32), "illegal instruction");
            assert_eq!(describe_exception(0x4C59_0000 | libc::SIGFPE as u32), "floating-point exception");
            assert_eq!(describe_exception(0x4C59_0000 | 99), "signal");
        }
        assert_eq!(signal_name(libc::SIGSEGV), "SIGSEGV");
        assert_eq!(signal_name(libc::SIGABRT), "SIGABRT");
        assert_eq!(signal_name(99), "signal");
    }

    #[test]
    fn report_text_has_every_fact() {
        let info = CrashInfo { signal: 11, code: 0xC000_0005, address: 0xdead_beef, pid: 42, seconds: 1700 };
        let text = crash_report_text(&info, &[0x1000, 0x2000]);
        assert!(text.contains("signal=11 (SIGSEGV) code=0xC0000005 (access violation)\n"));
        assert!(text.contains("address=0x00000000DEADBEEF\npid=42\ntime=1700\n"));
        assert!(text.contains("frames=2\n0: 0x0000000000001000\n1: 0x0000000000002000\n"));
        assert_eq!(crash_report_text(&CrashInfo::default(), &[]), "LYNX crash report\nsignal=0 (signal)\naddress=0x0000000000000000\npid=0\ntime=0\nframes=0\n");
    }

    #[cfg(unix)]
    #[test]
    fn crash_report_header_is_written_without_crashing() {
        let mut buf = [0u8; 512];
        let n = unix::write_report(&mut buf, 11, 0xdead_beef, 42, 1700);
        assert_eq!(
            &buf[..n],
            b"LYNX crash report\nsignal=11 (SIGSEGV)\naddress=0x00000000deadbeef\npid=42\ntime=1700\nframes=\n"
        );
        // a small buffer is truncated, never overrun
        let mut tiny = [0u8; 10];
        let n = unix::write_report(&mut tiny, 6, 0, 1, 2);
        assert_eq!(n, 10);
        assert_eq!(&tiny, b"LYNX crash");
    }

    #[cfg(unix)]
    #[test]
    fn folder_round_trips_through_the_atomics() {
        // the immutable-static write that used to SIGSEGV: storing must not crash, and the
        // handler's copy sees exactly the bytes stored (truncated at MAX_FOLDER)
        unix::store_folder(b"/tmp/lynx-crashes");
        let mut buf = [0u8; 64];
        let n = unix::folder_into(&mut buf);
        assert_eq!(&buf[..n], b"/tmp/lynx-crashes");
        unix::store_folder(&vec![b'x'; 5000]);
        let mut big = [0u8; 5000];
        assert_eq!(unix::folder_into(&mut big), 3500); // MAX_FOLDER: longer folders truncate
        assert!(big[..3500].iter().all(|b| *b == b'x'));
        unix::store_folder(b"");
        assert_eq!(unix::folder_into(&mut buf), 0);
    }

    #[test]
    fn watchdog_limit() {
        assert!(!watchdog_should_exit(None, 1000, 500));
        assert!(!watchdog_should_exit(Some(1000), 1499, 500));
        assert!(watchdog_should_exit(Some(1000), 1500, 500));
        assert!(watchdog_should_exit(Some(1000), 2000, 500));
    }
}

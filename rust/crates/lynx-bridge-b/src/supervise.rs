//! Crash and hang recovery, process supervision and the teardown lifecycle of `engine/PluginSandbox.cpp`.
//!
//! Three portable pieces of the sandbox's process management:
//!  - [`watch_child`]: notices the moment a child process ends (a crash, an abort, a kill) so its plugins are
//!    marked dead at once, instead of waiting for the audio block's timeout or the pipe's ping. Linux uses a
//!    pidfd polled with `poll`, macOS a kqueue `EVFILT_PROC`, Windows a wait on the process handle; the C++
//!    does the same in `SandboxProcess::watchChild` / `stopWatching`.
//!  - [`record_death`] / [`deaths`]: the fixed ring of deaths the UI shows ("Plugin crashed"), written from
//!    any thread (even the audio thread) without allocating or locking.
//!  - [`retire`] / [`finish_teardowns`]: ending a sandbox session on a thread of its own, so the message
//!    thread never waits for a dead child's pipe (issue #159), and the brief wait at exit.
//!
//! The C++'s group registry and sandbox mode are in [`crate::lifecycle`].

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::Duration;

// ---------------------------------------------------------------------------------------------------
// Watching a child process.

/// A watch on a child process: it runs `on_exit` once when the process ends, unless [`stop`](Self::stop) is
/// called first. Dropping it stops it.
pub struct ChildWatch {
    #[cfg(unix)]
    stop_fd: i32,
    #[cfg(unix)]
    thread: Option<std::thread::JoinHandle<()>>,
    #[cfg(windows)]
    stop_event: win::Handle,
    #[cfg(windows)]
    process: win::Handle,
    #[cfg(windows)]
    thread: Option<std::thread::JoinHandle<()>>,
}

/// Starts watching `pid` (a child of this process). `None` when the platform has no watch or the pid is
/// invalid. The callback runs on the watcher thread.
pub fn watch_child<F>(pid: i32, on_exit: F) -> Option<ChildWatch>
where
    F: FnOnce() + Send + 'static,
{
    if pid <= 0 {
        return None;
    }
    #[cfg(target_os = "linux")]
    {
        watch_linux(pid, on_exit)
    }
    #[cfg(target_os = "macos")]
    {
        watch_macos(pid, on_exit)
    }
    #[cfg(windows)]
    {
        watch_windows(pid, on_exit)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        let _ = (pid, on_exit);
        None
    }
}

impl ChildWatch {
    /// `stopWatching`: wakes the watcher and waits for it (a callback in flight finishes first).
    pub fn stop(&mut self) {
        #[cfg(unix)]
        {
            if self.stop_fd >= 0 {
                #[cfg(target_os = "linux")]
                {
                    let one: u64 = 1;
                    // SAFETY: eventfd takes 8 bytes
                    unsafe { libc::write(self.stop_fd, &one as *const u64 as *const libc::c_void, 8) };
                }
                #[cfg(target_os = "macos")]
                {
                    let mut stop: libc::kevent = unsafe { std::mem::zeroed() };
                    stop.ident = 1;
                    stop.filter = libc::EVFILT_USER;
                    stop.fflags = libc::NOTE_TRIGGER;
                    // SAFETY: a kevent on our own queue
                    unsafe { libc::kevent(self.stop_fd, &stop, 1, std::ptr::null_mut(), 0, std::ptr::null()) };
                }
            }
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
            if self.stop_fd >= 0 {
                // SAFETY: our descriptor
                unsafe { libc::close(self.stop_fd) };
                self.stop_fd = -1;
            }
        }
        #[cfg(windows)]
        {
            if !self.stop_event.is_null() {
                unsafe {
                    win::SetEvent(self.stop_event);
                }
            }
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
            unsafe {
                for handle in [self.stop_event, self.process] {
                    if !handle.is_null() {
                        win::CloseHandle(handle);
                    }
                }
            }
            self.stop_event = std::ptr::null_mut();
            self.process = std::ptr::null_mut();
        }
    }
}

impl Drop for ChildWatch {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(target_os = "linux")]
fn watch_linux<F>(pid: i32, on_exit: F) -> Option<ChildWatch>
where
    F: FnOnce() + Send + 'static,
{
    // SAFETY: pidfd_open(pid, 0); kernels before 5.3 return ENOSYS
    let pidfd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid as libc::pid_t, 0) as i32 };
    // SAFETY: eventfd(0, EFD_CLOEXEC) for the stop signal
    let stop_fd = unsafe { libc::eventfd(0, libc::EFD_CLOEXEC) };
    if stop_fd < 0 {
        if pidfd >= 0 {
            unsafe { libc::close(pidfd) };
        }
        return None;
    }
    if pidfd < 0 {
        // no pidfd (an old kernel): poll the process, as the C++ did before round 161
        let spawned = std::thread::Builder::new()
            .name("LYNX sandbox watch".into())
            .spawn(move || {
                loop {
                    let mut stop = libc::pollfd { fd: stop_fd, events: libc::POLLIN, revents: 0 };
                    // SAFETY: one pollfd of ours
                    let n = unsafe { libc::poll(&mut stop, 1, 50) };
                    if n > 0 {
                        return; // stopped
                    }
                    // SAFETY: kill(pid, 0) only checks the process
                    let alive = unsafe { libc::kill(pid, 0) } == 0
                        || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM);
                    if !alive {
                        on_exit();
                        return;
                    }
                }
            });
        return match spawned {
            Ok(thread) => Some(ChildWatch { stop_fd, thread: Some(thread) }),
            Err(_) => {
                // SAFETY: our descriptor
                unsafe { libc::close(stop_fd) };
                None
            }
        };
    }

    let spawned = std::thread::Builder::new()
        .name("LYNX sandbox watch".into())
        .spawn(move || {
            let mut fds = [
                libc::pollfd { fd: pidfd, events: libc::POLLIN, revents: 0 },
                libc::pollfd { fd: stop_fd, events: libc::POLLIN, revents: 0 },
            ];
            loop {
                // SAFETY: two pollfds of ours
                let n = unsafe { libc::poll(fds.as_mut_ptr(), 2, -1) };
                if n < 0 {
                    if std::io::Error::last_os_error().raw_os_error() == Some(libc::EINTR) {
                        continue;
                    }
                    break;
                }
                if fds[1].revents & libc::POLLIN != 0 {
                    break; // stopped
                }
                if fds[0].revents & libc::POLLIN != 0 {
                    on_exit();
                    break;
                }
            }
            // SAFETY: our descriptor
            unsafe { libc::close(pidfd) };
        });
    match spawned {
        Ok(thread) => Some(ChildWatch { stop_fd, thread: Some(thread) }),
        Err(_) => {
            // SAFETY: our descriptors
            unsafe {
                libc::close(pidfd);
                libc::close(stop_fd);
            }
            None
        }
    }
}

#[cfg(target_os = "macos")]
fn watch_macos<F>(pid: i32, on_exit: F) -> Option<ChildWatch>
where
    F: FnOnce() + Send + 'static,
{
    // SAFETY: kqueue() gives a new queue
    let queue = unsafe { libc::kqueue() };
    if queue < 0 {
        return None;
    }
    let mut changes: [libc::kevent; 2] = unsafe { std::mem::zeroed() };
    changes[0].ident = pid as libc::uintptr_t;
    changes[0].filter = libc::EVFILT_PROC;
    changes[0].flags = libc::EV_ADD | libc::EV_ONESHOT;
    changes[0].fflags = libc::NOTE_EXIT;
    changes[1].ident = 1;
    changes[1].filter = libc::EVFILT_USER;
    changes[1].flags = libc::EV_ADD | libc::EV_CLEAR;
    // SAFETY: registering our two events
    if unsafe { libc::kevent(queue, changes.as_ptr(), 2, std::ptr::null_mut(), 0, std::ptr::null()) } != 0 {
        unsafe { libc::close(queue) };
        return None;
    }
    let thread = std::thread::Builder::new()
        .name("LYNX sandbox watch".into())
        .spawn(move || {
            let mut event: libc::kevent = unsafe { std::mem::zeroed() };
            loop {
                // SAFETY: one event into our buffer
                let n = unsafe { libc::kevent(queue, std::ptr::null(), 0, &mut event, 1, std::ptr::null()) };
                if n < 0 && std::io::Error::last_os_error().raw_os_error() == Some(libc::EINTR) {
                    continue;
                }
                if n > 0 && event.filter == libc::EVFILT_PROC {
                    on_exit();
                }
                break;
            }
        })
        .ok()?;
    Some(ChildWatch { stop_fd: queue, thread: Some(thread) })
}

#[cfg(windows)]
mod win {
    use std::ffi::c_void;
    pub type Handle = *mut c_void;
    pub const SYNCHRONIZE: u32 = 0x0010_0000;
    pub const INFINITE: u32 = 0xffff_ffff;
    pub const WAIT_OBJECT_0: u32 = 0;

    // kernel32: OpenProcess + a wait, as JUCE's ChildProcessCoordinator does with
    // RegisterWaitForSingleObject (a wait thread has the same effect)
    unsafe extern "system" {
        pub fn OpenProcess(access: u32, inherit: i32, pid: u32) -> Handle;
        pub fn CreateEventW(attributes: *mut c_void, manual_reset: i32, initial: i32, name: *const u16) -> Handle;
        pub fn SetEvent(event: Handle) -> i32;
        pub fn WaitForMultipleObjects(count: u32, handles: *const Handle, wait_all: i32, milliseconds: u32) -> u32;
        pub fn CloseHandle(handle: Handle) -> i32;
    }
}

#[cfg(windows)]
fn watch_windows<F>(pid: i32, on_exit: F) -> Option<ChildWatch>
where
    F: FnOnce() + Send + 'static,
{
    unsafe {
        let process = win::OpenProcess(win::SYNCHRONIZE, 0, pid as u32);
        if process.is_null() {
            return None;
        }
        let stop_event = win::CreateEventW(std::ptr::null_mut(), 0, 0, std::ptr::null());
        if stop_event.is_null() {
            win::CloseHandle(process);
            return None;
        }
        // the handles as plain integers: a raw pointer is not `Send`, a handle is usable from any thread
        let (process_raw, stop_raw) = (process as usize, stop_event as usize);
        let thread = std::thread::Builder::new()
            .name("LYNX sandbox watch".into())
            .spawn(move || {
                let handles = [process_raw as win::Handle, stop_raw as win::Handle];
                // SAFETY: two valid handles
                let result = unsafe { win::WaitForMultipleObjects(2, handles.as_ptr(), 0, win::INFINITE) };
                if result == win::WAIT_OBJECT_0 {
                    on_exit();
                }
            })
            .ok()?;
        Some(ChildWatch { stop_event, process, thread: Some(thread) })
    }
}

// ---------------------------------------------------------------------------------------------------
// The deaths the UI reports.

const DEATH_SLOTS: usize = 16;
const NAME_BYTES: usize = 128;
const GROUP_BYTES: usize = 64;

/// One reported death (`SandboxDeath`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Death {
    pub plugin: String,
    pub crashed: bool,
    pub bits32: bool,
    pub group: String,
    /// The only plugin in its process when it died (else the others in it died with it).
    pub alone: bool,
}

impl Default for Death {
    /// `SandboxDeath`'s defaults: `alone` is true, the rest empty / false.
    fn default() -> Self {
        Self { plugin: String::new(), crashed: false, bits32: false, group: String::new(), alone: true }
    }
}

#[derive(Clone, Copy)]
struct DeathSlot {
    name: [u8; NAME_BYTES],
    group: [u8; GROUP_BYTES],
    crashed: bool,
    bits32: bool,
    alone: bool,
}

impl DeathSlot {
    const fn empty() -> Self {
        // DeathSlot's default member initializers in the C++ (`alone = true` there too)
        Self { name: [0; NAME_BYTES], group: [0; GROUP_BYTES], crashed: false, bits32: false, alone: true }
    }
}

struct DeathRing {
    slots: std::cell::UnsafeCell<[DeathSlot; DEATH_SLOTS]>,
    next: AtomicUsize,
    recorded: AtomicUsize,
    alerts: AtomicBool,
}

// SAFETY: a slot is written by one thread before `recorded` is raised, and readers only trust slots
// below `recorded` (the C++ writes the same plain array with the same two atomics).
unsafe impl Sync for DeathRing {}

fn death_ring() -> &'static DeathRing {
    static RING: OnceLock<DeathRing> = OnceLock::new();
    RING.get_or_init(|| DeathRing {
        slots: std::cell::UnsafeCell::new([DeathSlot::empty(); DEATH_SLOTS]),
        next: AtomicUsize::new(0),
        recorded: AtomicUsize::new(0),
        alerts: AtomicBool::new(true),
    })
}

/// `SandboxSession::setPluginName`'s `copyToUTF8` into the fixed slot: whole characters only, the
/// last byte stays the NUL terminator (a character that does not fit whole is dropped, not split).
fn copy_text(dest: &mut [u8], text: &str) {
    dest.fill(0);
    let capacity = dest.len().saturating_sub(1);
    let mut used = 0;
    for ch in text.chars() {
        let len = ch.len_utf8();
        if used + len > capacity {
            break;
        }
        ch.encode_utf8(&mut dest[used..used + len]);
        used += len;
    }
}

fn slot_text(bytes: &[u8]) -> String {
    let len = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..len]).into_owned()
}

/// `setPluginSandboxAlerts(false)`: the tests run without the death prompt.
pub fn set_alerts(show: bool) {
    death_ring().alerts.store(show, Ordering::Release);
}

/// `recordDeath`: any thread, no allocation, no lock.
pub fn record_death(name: &str, group: &str, crashed: bool, bits32: bool, alone: bool) {
    let ring = death_ring();
    if !ring.alerts.load(Ordering::Acquire) {
        return;
    }
    let n = ring.next.fetch_add(1, Ordering::AcqRel);
    // SAFETY: only this thread writes slot n % DEATH_SLOTS before raising `recorded`; readers stop at
    // `recorded` (the C++'s same lock-free ring).
    let slot = unsafe { &mut (&mut *ring.slots.get())[n % DEATH_SLOTS] };
    copy_text(&mut slot.name, name);
    copy_text(&mut slot.group, group);
    slot.crashed = crashed;
    slot.bits32 = bits32;
    slot.alone = alone;
    ring.recorded.fetch_add(1, Ordering::AcqRel);
}

/// `pluginSandboxDeathCount`: only grows, so the UI notices a new death by comparing it.
pub fn death_count() -> usize {
    death_ring().recorded.load(Ordering::Acquire)
}

/// `pluginSandboxDeaths`: the last [`DEATH_SLOTS`] deaths, oldest first.
pub fn deaths() -> Vec<Death> {
    let ring = death_ring();
    let n = death_count();
    (n.saturating_sub(DEATH_SLOTS)..n)
        .map(|i| {
            // SAFETY: slot i is below `recorded`, so it was written completely.
            let slot = unsafe { (*ring.slots.get())[i % DEATH_SLOTS] };
            Death {
                plugin: slot_text(&slot.name),
                crashed: slot.crashed,
                bits32: slot.bits32,
                group: slot_text(&slot.group),
                alone: slot.alone,
            }
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------------
// Teardowns on their own thread.

struct Retirements {
    running: Mutex<usize>,
    done: Condvar,
}

fn retirements() -> &'static Retirements {
    static R: OnceLock<Retirements> = OnceLock::new();
    R.get_or_init(|| Retirements { running: Mutex::new(0), done: Condvar::new() })
}

fn teardown_finished() {
    let r = retirements();
    let mut running = r.running.lock().unwrap_or_else(|e| e.into_inner());
    *running = running.saturating_sub(1);
    r.done.notify_all();
}

/// `retireSession`: ends the session on a thread of its own (issue #159: JUCE's pipe waits up to 10 s for a
/// dead child). Without a thread to be had, it runs here, as the C++'s catch does.
pub fn retire<F>(job: F)
where
    F: FnOnce() + Send + 'static,
{
    let r = retirements();
    *r.running.lock().unwrap_or_else(|e| e.into_inner()) += 1;
    let shared = std::sync::Arc::new(Mutex::new(Some(job)));
    let thread_side = std::sync::Arc::clone(&shared);
    let spawned = std::thread::Builder::new().name("LYNX sandbox teardown".into()).spawn(move || {
        let _done = DoneGuard;
        let job = thread_side.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(job) = job {
            job();
        }
    });
    if spawned.is_err() {
        let job = shared.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(job) = job {
            job();
        }
        teardown_finished();
    }
}

struct DoneGuard;

impl Drop for DoneGuard {
    fn drop(&mut self) {
        teardown_finished();
    }
}

/// `finishSandboxTeardowns`: waits up to `timeout_ms` for the running teardowns; false if some are left.
pub fn finish_teardowns(timeout_ms: i32) -> bool {
    let r = retirements();
    let running = r.running.lock().unwrap_or_else(|e| e.into_inner());
    let (running, _) = r
        .done
        .wait_timeout_while(running, Duration::from_millis(timeout_ms.max(0) as u64), |n| *n > 0)
        .unwrap_or_else(|e| e.into_inner());
    *running == 0
}

/// `sandboxTeardownsRunning` (tests).
pub fn teardowns_running() -> usize {
    *retirements().running.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::sync::Mutex;
    use std::time::Instant;

    // the death ring and the teardown counter are process-wide: these tests run one at a time
    static DEATH_TEST_LOCK: Mutex<()> = Mutex::new(());
    static TEARDOWN_TEST_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn a_child_process_ending_runs_the_callback() {
        let mut child = std::process::Command::new("sh").arg("-c").arg("exit 0").spawn().unwrap();
        let (tx, rx) = mpsc::channel();
        let watch = watch_child(child.id() as i32, move || {
            let _ = tx.send(());
        })
        .unwrap();
        assert!(rx.recv_timeout(Duration::from_secs(5)).is_ok());
        child.wait().unwrap();
        drop(watch);
    }

    #[test]
    fn a_missing_process_is_noticed_too() {
        // no such child: the polling fallback (or a pidfd that signals at once) notices it
        let (tx, rx) = mpsc::channel();
        let _watch = watch_child(0x7fff_fff0, move || {
            let _ = tx.send(());
        })
        .unwrap();
        assert!(rx.recv_timeout(Duration::from_secs(5)).is_ok());
    }

    #[test]
    fn stopping_a_watch_does_not_run_the_callback() {
        let mut child = std::process::Command::new("sh").arg("-c").arg("sleep 5").spawn().unwrap();
        let (tx, rx) = mpsc::channel();
        let mut watch = watch_child(child.id() as i32, move || {
            let _ = tx.send(());
        })
        .unwrap();
        watch.stop();
        assert!(rx.recv_timeout(Duration::from_millis(200)).is_err());
        child.kill().unwrap();
        child.wait().unwrap();
    }

    #[test]
    fn an_invalid_pid_has_no_watch() {
        assert!(watch_child(0, || {}).is_none());
        assert!(watch_child(-5, || {}).is_none());
    }

    #[test]
    fn the_death_ring_keeps_the_last_sixteen_in_order() {
        let _serial = DEATH_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let start = death_count();
        set_alerts(true);
        for i in 0..20 {
            record_death(&format!("plugin {i}"), if i % 2 == 0 { "vendor:a" } else { "" }, i % 3 == 0, i % 5 == 0, i == 0);
        }
        assert_eq!(death_count(), start + 20);
        let reported = deaths();
        assert_eq!(reported.len(), DEATH_SLOTS);
        assert_eq!(reported[0].plugin, "plugin 4");
        assert_eq!(reported[DEATH_SLOTS - 1].plugin, "plugin 19");
        assert_eq!(reported[DEATH_SLOTS - 1].group, "");
        assert!(reported[0].crashed == false); // 4 % 3 != 0
        assert!(reported[2].crashed); // i = 6
        assert!(reported.iter().any(|d| d.group == "vendor:a"));
        assert!(reported.iter().any(|d| d.bits32));
        // alerts off: nothing is recorded
        set_alerts(false);
        let before = death_count();
        record_death("hidden", "", true, false, true);
        assert_eq!(death_count(), before);
        set_alerts(true);
    }

    #[test]
    fn a_death_name_is_copied_by_whole_characters() {
        // copyToUTF8 into nameCopy[128] / groupCopy[64]: a multi-byte character that would be
        // split by the limit is dropped whole, and the buffer stays NUL-terminated
        let mut dest = [0u8; 8]; // 7 bytes of text, then the NUL
        copy_text(&mut dest, "abcdéé"); // é is 2 bytes: the second does not fit whole
        assert_eq!(slot_text(&dest), "abcdé");
        assert_eq!(dest[7], 0);
        let mut dest = [0xffu8; 8];
        copy_text(&mut dest, "1234567é"); // exactly full: the é is dropped, the rest zeroed
        assert_eq!(slot_text(&dest), "1234567");
        assert_eq!(dest[7], 0);
    }

    #[test]
    fn a_teardown_runs_off_the_calling_thread() {
        let _serial = TEARDOWN_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (tx, rx) = mpsc::channel();
        let (release, wait) = mpsc::channel::<()>();
        retire(move || {
            let _ = wait.recv();
            let _ = tx.send(());
        });
        assert!(teardowns_running() >= 1);
        assert!(!finish_teardowns(0));
        release.send(()).unwrap();
        let start = Instant::now();
        assert!(finish_teardowns(5000));
        assert!(start.elapsed() < Duration::from_secs(5));
        assert_eq!(teardowns_running(), 0);
        assert!(rx.try_recv().is_ok());
    }

    #[test]
    fn a_child_watch_reports_once() {
        let mut child = std::process::Command::new("sh").arg("-c").arg("exit 0").spawn().unwrap();
        let (tx, rx) = mpsc::channel();
        let watch = watch_child(child.id() as i32, move || {
            let _ = tx.send(());
        })
        .unwrap();
        assert!(rx.recv_timeout(Duration::from_secs(5)).is_ok());
        assert!(rx.recv_timeout(Duration::from_millis(200)).is_err()); // one callback, not a loop
        child.wait().unwrap();
        drop(watch);
    }

    #[test]
    fn an_empty_or_exactly_fitting_name_fills_the_slot() {
        // copyToUTF8 into the fixed buffer: an empty name clears it, an exact fit keeps every byte
        let mut dest = [0xffu8; 6];
        copy_text(&mut dest, "");
        assert_eq!(dest, [0; 6]);
        assert_eq!(slot_text(&dest), "");
        let mut dest = [0u8; 4];
        copy_text(&mut dest, "abc"); // capacity 3: exactly full
        assert_eq!(slot_text(&dest), "abc");
        assert_eq!(dest[3], 0);
    }

    #[test]
    fn a_teardown_wait_clamps_and_counts_every_job() {
        let _serial = TEARDOWN_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let gate = std::sync::Arc::new(std::sync::Barrier::new(3)); // two jobs and this test
        for _ in 0..2 {
            let gate = std::sync::Arc::clone(&gate);
            retire(move || {
                gate.wait();
            });
        }
        assert_eq!(teardowns_running(), 2);
        assert!(!finish_teardowns(-5)); // a negative timeout clamps to none
        gate.wait();
        assert!(finish_teardowns(5000));
        assert_eq!(teardowns_running(), 0);
    }

    #[test]
    fn stopping_a_watch_twice_then_dropping_it_is_safe() {
        // stopWatching: the thread is joined once; the second stop and the drop have nothing left
        let mut child = std::process::Command::new("sh").arg("-c").arg("sleep 5").spawn().unwrap();
        let (tx, rx) = mpsc::channel();
        let mut watch = watch_child(child.id() as i32, move || {
            let _ = tx.send(());
        })
        .unwrap();
        watch.stop();
        watch.stop();
        drop(watch);
        assert!(rx.recv_timeout(Duration::from_millis(200)).is_err());
        child.kill().unwrap();
        child.wait().unwrap();
    }

    #[test]
    fn a_watch_whose_child_ended_can_still_be_stopped() {
        let mut child = std::process::Command::new("sh").arg("-c").arg("exit 0").spawn().unwrap();
        let (tx, rx) = mpsc::channel();
        let mut watch = watch_child(child.id() as i32, move || {
            let _ = tx.send(());
        })
        .unwrap();
        assert!(rx.recv_timeout(Duration::from_secs(5)).is_ok());
        child.wait().unwrap();
        watch.stop(); // the watcher already returned: the join is immediate
        assert!(rx.recv_timeout(Duration::from_millis(200)).is_err());
    }

    #[test]
    fn a_default_death_is_alone() {
        // SandboxDeath (PluginSandbox.h): crashed/bits32 false, alone true, empty strings;
        // DeathSlot carries the same defaults before any death is recorded into it
        let death = Death::default();
        assert!(death.plugin.is_empty() && death.group.is_empty());
        assert!(!death.crashed && !death.bits32 && death.alone);
        assert!(DeathSlot::empty().alone);
    }

    #[test]
    fn finishing_with_no_teardowns_returns_at_once() {
        let _serial = TEARDOWN_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // finishSandboxTeardowns's predicate is `running == 0`: an idle registry returns true
        assert_eq!(teardowns_running(), 0);
        let start = Instant::now();
        assert!(finish_teardowns(5000));
        assert!(start.elapsed() < Duration::from_secs(1));
    }
}

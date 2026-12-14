//! The real `SandboxChannel` of `engine/SandboxShared.h`: the shared block plus the two doorbells, created by
//! the parent and opened by the child.
//!
//! - Linux / BSD: a POSIX shared-memory object (`/dev/shm/<name>`) holding two process-shared semaphores and
//!   the block.
//! - macOS: the same shared memory, but no process-shared `sem_init` and no timed `sem_wait`, so each
//!   doorbell is a named FIFO (one byte per signal, `poll` to wait).
//! - Windows: a named file mapping and two auto-reset events.
//!
//! Every `unsafe` call here is an OS call on a valid object, documented at the site. The channel is
//! `Send + Sync` because the memory is process-shared and the doorbells are thread-safe.

use crate::channel::Doorbells;
use crate::shared::SharedBlock;

#[cfg(unix)]
mod imp {
    use super::*;
    use std::ffi::CString;
    use std::mem::size_of;
    use std::ptr;
    use std::sync::atomic::{AtomicBool, Ordering};

    /// The mapped object: two semaphores then the block (Linux / BSD), or only the block (macOS, whose
    /// doorbells are FIFOs).
    #[cfg(not(target_os = "macos"))]
    #[repr(C)]
    struct Posix {
        request: libc::sem_t,
        response: libc::sem_t,
        block: SharedBlock,
    }

    #[cfg(target_os = "macos")]
    #[repr(C)]
    struct Posix {
        block: SharedBlock,
    }

    pub struct Channel {
        name: String,
        posix: *mut Posix,
        owner: bool,
        unlinked: AtomicBool,
        #[cfg(not(target_os = "macos"))]
        semaphores: bool,
        #[cfg(target_os = "macos")]
        request_fd: i32,
        #[cfg(target_os = "macos")]
        response_fd: i32,
    }

    // SAFETY: the mapped memory is shared between processes by design, and the semaphores / FIFOs are
    // thread-safe OS objects. No Rust aliasing rule is relied on beyond the &mut returned by block_mut,
    // which the caller holds exclusively in this process (the other side is another process).
    unsafe impl Send for Channel {}
    unsafe impl Sync for Channel {}

    fn shm_path(name: &str) -> CString {
        CString::new(format!("/{name}")).unwrap()
    }

    #[cfg(target_os = "macos")]
    fn fifo_path(name: &str, suffix: &str) -> CString {
        let dir = std::env::temp_dir();
        CString::new(dir.join(format!("{name}{suffix}")).to_string_lossy().as_bytes()).unwrap()
    }

    fn map(fd: i32) -> *mut Posix {
        // SAFETY: fd is an open shared-memory descriptor of at least size_of::<Posix>() bytes; the mapping is
        // shared read/write and is unmapped in close().
        let p = unsafe {
            libc::mmap(ptr::null_mut(), size_of::<Posix>(), libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, fd, 0)
        };
        if p == libc::MAP_FAILED { ptr::null_mut() } else { p as *mut Posix }
    }

    pub fn create(name: &str) -> Option<Channel> {
        let path = shm_path(name);
        // SAFETY: valid NUL-terminated path; the descriptor is closed below; the mapping is owned by Channel.
        unsafe {
            libc::shm_unlink(path.as_ptr()); // a leftover of a crashed process with the same pid
            let fd = libc::shm_open(path.as_ptr(), libc::O_RDWR | libc::O_CREAT | libc::O_EXCL, 0o600);
            if fd < 0 {
                return None;
            }
            if libc::ftruncate(fd, size_of::<Posix>() as libc::off_t) != 0 {
                libc::close(fd);
                return None;
            }
            let posix = map(fd);
            libc::close(fd);
            if posix.is_null() {
                return None;
            }
            // the block is 555 KB: zero it in place instead of building one on the stack
            ptr::write_bytes(ptr::addr_of_mut!((*posix).block).cast::<u8>(), 0, size_of::<SharedBlock>());
            (*posix).block.magic = crate::shared::MAGIC;

            #[cfg(not(target_os = "macos"))]
            {
                if libc::sem_init(ptr::addr_of_mut!((*posix).request), 1, 0) != 0
                    || libc::sem_init(ptr::addr_of_mut!((*posix).response), 1, 0) != 0
                {
                    libc::munmap(posix.cast(), size_of::<Posix>());
                    return None;
                }
                Some(Channel { name: name.to_owned(), posix, owner: true, unlinked: AtomicBool::new(false), semaphores: true })
            }
            #[cfg(target_os = "macos")]
            {
                for suffix in ["-req", "-resp"] {
                    let fifo = fifo_path(name, suffix);
                    libc::unlink(fifo.as_ptr());
                    if libc::mkfifo(fifo.as_ptr(), 0o600) != 0 {
                        libc::munmap(posix.cast(), size_of::<Posix>());
                        return None;
                    }
                }
                let mut channel = Channel {
                    name: name.to_owned(),
                    posix,
                    owner: true,
                    unlinked: AtomicBool::new(false),
                    request_fd: -1,
                    response_fd: -1,
                };
                if !channel.open_fifos() {
                    channel.close_fifo_fds();
                    libc::munmap(posix.cast(), size_of::<Posix>());
                    return None;
                }
                Some(channel)
            }
        }
    }

    pub fn open(name: &str) -> Option<Channel> {
        let path = shm_path(name);
        // SAFETY: valid path; the descriptor is closed after mapping; the mapping is owned by Channel.
        unsafe {
            let fd = libc::shm_open(path.as_ptr(), libc::O_RDWR, 0o600);
            if fd < 0 {
                return None;
            }
            let posix = map(fd);
            libc::close(fd);
            if posix.is_null() || (*posix).block.magic != crate::shared::MAGIC {
                if !posix.is_null() {
                    libc::munmap(posix.cast(), size_of::<Posix>());
                }
                return None;
            }
            #[cfg(not(target_os = "macos"))]
            {
                Some(Channel { name: name.to_owned(), posix, owner: false, unlinked: AtomicBool::new(false), semaphores: false })
            }
            #[cfg(target_os = "macos")]
            {
                let mut channel =
                    Channel { name: name.to_owned(), posix, owner: false, unlinked: AtomicBool::new(false), request_fd: -1, response_fd: -1 };
                if !channel.open_fifos() {
                    channel.close_fifo_fds();
                    libc::munmap(posix.cast(), size_of::<Posix>());
                    return None;
                }
                Some(channel)
            }
        }
    }

    impl Channel {
        pub fn block(&self) -> &SharedBlock {
            // SAFETY: posix is a valid mapping for the channel's lifetime.
            unsafe { &(*self.posix).block }
        }

        pub fn block_mut(&mut self) -> &mut SharedBlock {
            // SAFETY: posix is a valid mapping; &mut self means this process has no other live reference.
            unsafe { &mut (*self.posix).block }
        }

        pub fn unlink_name(&self) {
            if !self.owner || self.unlinked.swap(true, Ordering::AcqRel) {
                return;
            }
            let path = shm_path(&self.name);
            // SAFETY: valid NUL-terminated path; errors (already gone) are ignored.
            unsafe {
                libc::shm_unlink(path.as_ptr());
                #[cfg(target_os = "macos")]
                for suffix in ["-req", "-resp"] {
                    let fifo = fifo_path(&self.name, suffix);
                    libc::unlink(fifo.as_ptr());
                }
            }
        }

        #[cfg(not(target_os = "macos"))]
        pub fn post(&self, request: bool) {
            // SAFETY: the semaphore was initialised by the creator and is still mapped.
            unsafe {
                let sem = if request { ptr::addr_of_mut!((*self.posix).request) } else { ptr::addr_of_mut!((*self.posix).response) };
                libc::sem_post(sem);
            }
        }

        #[cfg(not(target_os = "macos"))]
        pub fn wait(&self, request: bool, timeout_ms: i32) -> bool {
            let timeout = timeout_ms.max(0) as i64;
            let mut until: libc::timespec = unsafe { std::mem::zeroed() };
            // SAFETY: valid out pointer for the real-time clock.
            if unsafe { libc::clock_gettime(libc::CLOCK_REALTIME, &mut until) } != 0 {
                return false;
            }
            until.tv_sec += (timeout / 1000) as libc::time_t;
            until.tv_nsec += ((timeout % 1000) * 1_000_000) as libc::c_long;
            if until.tv_nsec >= 1_000_000_000 {
                until.tv_sec += 1;
                until.tv_nsec -= 1_000_000_000;
            }
            loop {
                // SAFETY: mapped, initialised process-shared semaphore; the deadline is absolute on CLOCK_REALTIME.
                let r = unsafe {
                    let sem = if request { ptr::addr_of_mut!((*self.posix).request) } else { ptr::addr_of_mut!((*self.posix).response) };
                    libc::sem_timedwait(sem, &until)
                };
                if r == 0 {
                    return true;
                }
                if std::io::Error::last_os_error().raw_os_error() != Some(libc::EINTR) {
                    return false;
                }
            }
        }

        #[cfg(target_os = "macos")]
        fn close_fifo_fds(&mut self) {
            // SAFETY: the descriptors were opened in open_fifos; a negative one is skipped.
            unsafe {
                for fd in [self.request_fd, self.response_fd] {
                    if fd >= 0 {
                        libc::close(fd);
                    }
                }
            }
            self.request_fd = -1;
            self.response_fd = -1;
        }

        #[cfg(target_os = "macos")]
        fn open_fifos(&mut self) -> bool {
            let request = fifo_path(&self.name, "-req");
            let response = fifo_path(&self.name, "-resp");
            // SAFETY: O_RDWR never blocks waiting for the other side and a FIFO with no other writer never reads
            // as closed; the descriptors are closed in close().
            unsafe {
                self.request_fd = libc::open(request.as_ptr(), libc::O_RDWR | libc::O_NONBLOCK | libc::O_CLOEXEC);
                self.response_fd = libc::open(response.as_ptr(), libc::O_RDWR | libc::O_NONBLOCK | libc::O_CLOEXEC);
            }
            self.request_fd >= 0 && self.response_fd >= 0
        }

        #[cfg(target_os = "macos")]
        pub fn post(&self, request: bool) {
            let ring = 1u8;
            // SAFETY: an open FIFO descriptor; a failed write (pipe full) is ignored as the C++ does.
            unsafe {
                libc::write(if request { self.request_fd } else { self.response_fd }, ptr::addr_of!(ring).cast(), 1);
            }
        }

        #[cfg(target_os = "macos")]
        pub fn wait(&self, request: bool, timeout_ms: i32) -> bool {
            let mut p = libc::pollfd { fd: if request { self.request_fd } else { self.response_fd }, events: libc::POLLIN, revents: 0 };
            loop {
                // SAFETY: one valid pollfd on an open descriptor.
                let n = unsafe { libc::poll(&mut p, 1, timeout_ms.max(0)) };
                if n > 0 {
                    let mut ring = 0u8;
                    // SAFETY: reading one byte from the readable FIFO.
                    return unsafe { libc::read(p.fd, ptr::addr_of_mut!(ring).cast(), 1) } == 1;
                }
                if n == 0 || std::io::Error::last_os_error().raw_os_error() != Some(libc::EINTR) {
                    return false;
                }
            }
        }

        pub fn close(&mut self) {
            #[cfg(target_os = "macos")]
            // SAFETY: the descriptors were opened in open_fifos.
            unsafe {
                for fd in [self.request_fd, self.response_fd] {
                    if fd >= 0 {
                        libc::close(fd);
                    }
                }
            }
            #[cfg(not(target_os = "macos"))]
            if self.semaphores {
                // SAFETY: both were initialised by create() and are still mapped.
                unsafe {
                    libc::sem_destroy(ptr::addr_of_mut!((*self.posix).request));
                    libc::sem_destroy(ptr::addr_of_mut!((*self.posix).response));
                }
            }
            if !self.posix.is_null() {
                // SAFETY: the mapping was made in create / open with exactly this length.
                unsafe { libc::munmap(self.posix.cast(), size_of::<Posix>()) };
                self.posix = ptr::null_mut();
            }
            self.unlink_name();
        }
    }
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr;

    type Handle = *mut c_void;
    const INVALID_HANDLE_VALUE: Handle = -1isize as Handle;
    const PAGE_READWRITE: u32 = 0x04;
    const FILE_MAP_ALL_ACCESS: u32 = 0xF001F;
    const EVENT_MODIFY_STATE: u32 = 0x0002;
    const SYNCHRONIZE: u32 = 0x0010_0000;
    const WAIT_OBJECT_0: u32 = 0;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateFileMappingW(file: Handle, attributes: *mut c_void, protect: u32, high: u32, low: u32, name: *const u16) -> Handle;
        fn OpenFileMappingW(access: u32, inherit: i32, name: *const u16) -> Handle;
        fn MapViewOfFile(mapping: Handle, access: u32, high: u32, low: u32, bytes: usize) -> *mut c_void;
        fn UnmapViewOfFile(address: *const c_void) -> i32;
        fn CreateEventW(attributes: *mut c_void, manual_reset: i32, initial: i32, name: *const u16) -> Handle;
        fn OpenEventW(access: u32, inherit: i32, name: *const u16) -> Handle;
        fn SetEvent(event: Handle) -> i32;
        fn WaitForSingleObject(handle: Handle, ms: u32) -> u32;
        fn CloseHandle(handle: Handle) -> i32;
    }

    fn wide(text: &str) -> Vec<u16> {
        std::ffi::OsStr::new(text).encode_wide().chain(std::iter::once(0)).collect()
    }

    pub struct Channel {
        name: String,
        mapping: Handle,
        request: Handle,
        response: Handle,
        shared: *mut SharedBlock,
        owner: bool,
        unlinked: std::sync::atomic::AtomicBool,
    }

    // SAFETY: as the Unix branch: the memory is process-shared and the events are thread-safe OS handles.
    unsafe impl Send for Channel {}
    unsafe impl Sync for Channel {}

    fn object_name(name: &str, suffix: &str) -> Vec<u16> {
        wide(&format!("Local\\{name}{suffix}"))
    }

    pub fn create(name: &str) -> Option<Channel> {
        let memory = object_name(name, "-mem");
        let request = object_name(name, "-req");
        let response = object_name(name, "-resp");
        // SAFETY: valid NUL-terminated names; the handles are closed in close().
        unsafe {
            let mapping = CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                ptr::null_mut(),
                PAGE_READWRITE,
                0,
                std::mem::size_of::<SharedBlock>() as u32,
                memory.as_ptr(),
            );
            let shared = if mapping.is_null() { ptr::null_mut() } else { MapViewOfFile(mapping, FILE_MAP_ALL_ACCESS, 0, 0, std::mem::size_of::<SharedBlock>()) as *mut SharedBlock };
            let request = CreateEventW(ptr::null_mut(), 0, 0, request.as_ptr());
            let response = CreateEventW(ptr::null_mut(), 0, 0, response.as_ptr());
            if shared.is_null() || request.is_null() || response.is_null() {
                return None;
            }
            ptr::write_bytes(shared.cast::<u8>(), 0, std::mem::size_of::<SharedBlock>());
            (*shared).magic = crate::shared::MAGIC;
            Some(Channel { name: name.to_owned(), mapping, request, response, shared, owner: true, unlinked: std::sync::atomic::AtomicBool::new(false) })
        }
    }

    pub fn open(name: &str) -> Option<Channel> {
        let memory = object_name(name, "-mem");
        let request = object_name(name, "-req");
        let response = object_name(name, "-resp");
        // SAFETY: valid names; handles are closed in close().
        unsafe {
            let mapping = OpenFileMappingW(FILE_MAP_ALL_ACCESS, 0, memory.as_ptr());
            let shared = if mapping.is_null() { ptr::null_mut() } else { MapViewOfFile(mapping, FILE_MAP_ALL_ACCESS, 0, 0, std::mem::size_of::<SharedBlock>()) as *mut SharedBlock };
            let request = OpenEventW(SYNCHRONIZE | EVENT_MODIFY_STATE, 0, request.as_ptr());
            let response = OpenEventW(SYNCHRONIZE | EVENT_MODIFY_STATE, 0, response.as_ptr());
            if shared.is_null() || request.is_null() || response.is_null() || (*shared).magic != crate::shared::MAGIC {
                return None;
            }
            Some(Channel { name: name.to_owned(), mapping, request, response, shared, owner: false, unlinked: std::sync::atomic::AtomicBool::new(false) })
        }
    }

    impl Channel {
        pub fn block(&self) -> &SharedBlock {
            // SAFETY: shared points at a mapping for the channel's lifetime.
            unsafe { &*self.shared }
        }

        pub fn block_mut(&mut self) -> &mut SharedBlock {
            // SAFETY: as above; &mut self is exclusive in this process.
            unsafe { &mut *self.shared }
        }

        pub fn unlink_name(&self) {
            // Windows named objects end with their last handle; the parent's handles are closed in close().
            let _ = self.owner;
            self.unlinked.store(true, std::sync::atomic::Ordering::Release);
        }

        pub fn post(&self, request: bool) {
            // SAFETY: a live event handle.
            unsafe {
                SetEvent(if request { self.request } else { self.response });
            }
        }

        pub fn wait(&self, request: bool, timeout_ms: i32) -> bool {            // SAFETY: a live event handle; an auto-reset event is consumed by the wait.
            unsafe { WaitForSingleObject(if request { self.request } else { self.response }, timeout_ms.max(0) as u32) == WAIT_OBJECT_0 }
        }

        pub fn close(&mut self) {
            // SAFETY: the handles and the mapping were created / opened by this Channel.
            unsafe {
                if !self.shared.is_null() {
                    UnmapViewOfFile(self.shared.cast());
                    self.shared = ptr::null_mut();
                }
                for handle in [self.mapping, self.request, self.response] {
                    if !handle.is_null() {
                        CloseHandle(handle);
                    }
                }
            }
            self.unlink_name();
        }
    }
}

pub struct SandboxChannel {
    inner: imp::Channel,
}

impl SandboxChannel {
    /// The parent creates the objects under `name` (`LYNX-sandbox-<pid>-<n>`).
    pub fn create(name: &str) -> Option<Self> {
        imp::create(name).map(|inner| Self { inner })
    }

    /// The child opens the parent's objects.
    pub fn open(name: &str) -> Option<Self> {
        imp::open(name).map(|inner| Self { inner })
    }

    /// The child has mapped the block: the name is no longer needed (nothing is left behind if LYNX dies).
    pub fn unlink_name(&self) {
        self.inner.unlink_name();
    }

    pub fn block(&self) -> &SharedBlock {
        self.inner.block()
    }

    pub fn block_mut(&mut self) -> &mut SharedBlock {
        self.inner.block_mut()
    }
}

impl Doorbells for SandboxChannel {
    fn signal_request(&self) {
        self.inner.post(true);
    }

    fn signal_response(&self) {
        self.inner.post(false);
    }

    fn wait_request(&self, timeout_ms: i32) -> bool {
        self.inner.wait(true, timeout_ms)
    }

    fn wait_response(&self, timeout_ms: i32) -> bool {
        self.inner.wait(false, timeout_ms)
    }

    fn child_attached(&self) {
        self.unlink_name();
    }
}

impl Drop for SandboxChannel {
    fn drop(&mut self) {
        self.inner.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT: AtomicUsize = AtomicUsize::new(0);

    fn unique_name() -> String {
        format!("lynx-bridge-test-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed))
    }

    #[test]
    fn parent_and_child_share_the_block_and_the_doorbells() {
        let name = unique_name();
        let mut parent = SandboxChannel::create(&name).unwrap();
        let child = SandboxChannel::open(&name).unwrap();
        assert!(child.block().is_valid());
        parent.block_mut().frames = 512;
        parent.block_mut().audio[0][0] = 0.25;
        parent.signal_request();
        assert!(child.wait_request(100));
        assert_eq!(child.block().frames, 512);
        assert_eq!(child.block().audio[0][0], 0.25);
        child.signal_response();
        assert!(parent.wait_response(100));
        // the name can go once the child has mapped it; both handles still work
        parent.unlink_name();
        assert!(child.wait_response(1) == false);
    }

    #[test]
    fn a_wait_times_out() {
        let name = unique_name();
        let channel = SandboxChannel::create(&name).unwrap();
        assert!(!channel.wait_request(1));
    }

    #[test]
    fn opening_a_missing_channel_fails() {
        assert!(SandboxChannel::open(&unique_name()).is_none());
    }

    #[test]
    fn a_signal_wakes_another_thread() {
        use std::sync::Arc;
        use std::thread;
        use std::time::Duration;
        let name = unique_name();
        let channel = Arc::new(SandboxChannel::create(&name).unwrap());
        let waiter = {
            let channel = Arc::clone(&channel);
            thread::spawn(move || channel.wait_response(5000))
        };
        thread::sleep(Duration::from_millis(5));
        channel.signal_response();
        assert!(waiter.join().unwrap());
    }
}

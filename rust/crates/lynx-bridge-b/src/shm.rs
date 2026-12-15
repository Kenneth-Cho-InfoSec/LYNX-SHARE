//! The real `SandboxChannel` of `engine/SandboxShared.h`: the shared block both processes map plus the
//! two "doorbells" (request parent -> child, response child -> parent).
//!
//! Per platform, as the C++:
//!  - Windows: a named file mapping (`Local\<name>-mem`) and two auto-reset events (`-req`, `-resp`);
//!  - Linux / BSD: a POSIX shared-memory object (`/<name>`) holding `sem_t request, sem_t response`
//!    followed by the block, with the two process-shared semaphores as the doorbells;
//!  - macOS: the same shared memory, but no process-shared `sem_init` and no timed `sem_wait`, so each
//!    doorbell is a named FIFO in the temporary folder (`<name>-req`, `<name>-resp`), one byte per ring,
//!    waited on with `poll`.
//!
//! The block itself is [`SharedBlock`], a plain-data type (the portable `SharedBlock` of
//! `lynx-bridge::shared`). The parent creates the objects, the child opens them and the parent unlinks
//! the names once the child has mapped them (nothing is left in `/dev/shm` if LYNX dies). Everything here
//! is `unsafe` OS territory: every foreign call is documented with the C++ call it replaces.

use std::marker::PhantomData;
use std::ptr;

/// The block the two processes share. `lynx_bridge::shared::SharedBlock` is the real one; this crate
/// must stay usable without it (tests use a small stand-in).
///
/// # Safety
/// Implementors must be plain data: no pointers, no `Drop`, and every bit pattern valid (a `#[repr(C)]`
/// struct of integers, floats and arrays). The mapping is handed out as `&Self` for memory the other
/// process wrote.
pub unsafe trait SharedBlock: Sized {
    /// `SharedBlock::magicValue`.
    const MAGIC: u32;
    fn magic(&self) -> u32;
    fn set_magic(&mut self);
}

fn round_up(value: usize, align: usize) -> usize {
    (value + align - 1) & !(align - 1)
}

/// Where the block starts inside the POSIX object: after `sem_t request, response`, padded for the
/// block's alignment (the C++ `struct Posix` layout).
#[cfg(unix)]
pub fn block_offset<B>() -> usize {
    round_up(2 * std::mem::size_of::<libc::sem_t>(), std::mem::align_of::<B>())
}

/// The size of the mapped object on this platform.
#[cfg(unix)]
pub fn layout_len<B>() -> usize {
    let align = std::mem::align_of::<B>().max(std::mem::align_of::<libc::sem_t>());
    round_up(block_offset::<B>() + std::mem::size_of::<B>(), align)
}

/// The size of the mapped object on this platform.
#[cfg(windows)]
pub fn layout_len<B>() -> usize {
    std::mem::size_of::<B>()
}

/// `SandboxChannel::shmPath`: POSIX shared-memory object name (`"/" + base`).
/// (macOS: at most 31 characters; `"/LYNX-sandbox-<pid>-<n>"` fits.)
pub fn posix_shm_name(base: &str) -> String {
    format!("/{base}")
}

/// `SandboxChannel::fifoPath` file name component: `<base><suffix>` (the C++ joins it with the temp dir).
pub fn fifo_file_name(base: &str, suffix: &str) -> String {
    format!("{base}{suffix}")
}

/// `SandboxChannel::objectName` on Windows: `"Local\\" + base + suffix`.
pub fn windows_object_name(base: &str, suffix: &str) -> String {
    format!("Local\\{base}{suffix}")
}

/// The shared-memory object and its two doorbells.
pub struct SandboxChannel<B: SharedBlock> {
    base: String,
    mapping: *mut u8,
    block: *mut B,
    len: usize,
    owner: bool,
    unlinked: bool,
    #[cfg(all(unix, not(target_os = "macos")))]
    semaphores: bool,
    #[cfg(target_os = "macos")]
    request_fd: i32,
    #[cfg(target_os = "macos")]
    response_fd: i32,
    #[cfg(windows)]
    file_mapping: win::Handle,
    #[cfg(windows)]
    request_event: win::Handle,
    #[cfg(windows)]
    response_event: win::Handle,
    _block: PhantomData<fn() -> B>,
}

// The block is shared memory; the doorbells are OS objects safe to signal and wait on from any thread.
unsafe impl<B: SharedBlock + Send> Send for SandboxChannel<B> {}
unsafe impl<B: SharedBlock + Sync> Sync for SandboxChannel<B> {}

impl<B: SharedBlock> SandboxChannel<B> {
    /// `SandboxChannel::create`: the parent makes the objects under `base`.
    pub fn create(base: &str) -> std::io::Result<Self> {
        #[cfg(unix)]
        {
            Self::create_posix(base)
        }
        #[cfg(windows)]
        {
            Self::create_windows(base)
        }
    }

    /// `SandboxChannel::open`: the child opens the parent's objects.
    pub fn open(base: &str) -> std::io::Result<Self> {
        #[cfg(unix)]
        {
            Self::open_posix(base)
        }
        #[cfg(windows)]
        {
            Self::open_windows(base)
        }
    }

    /// The mapped block.
    pub fn block(&self) -> &B {
        // SAFETY: the trait requires plain data, and the mapping is live for self's lifetime.
        unsafe { &*self.block }
    }

    /// The mapped block, exclusively.
    pub fn block_mut(&mut self) -> &mut B {
        // SAFETY: as block(), and &mut self gives exclusive access.
        unsafe { &mut *self.block }
    }

    /// The mapped block, for the audio thread's in-place processing (the C++ hands out a raw
    /// `SharedBlock*`): the caller keeps the access rules (one writer per field).
    ///
    /// # Safety
    /// The caller must not create a Rust reference aliasing another one at the same time.
    pub unsafe fn block_ptr(&self) -> *mut B {
        self.block
    }

    /// The object's base name (`LYNX-sandbox-<pid>-<n>`).
    pub fn name(&self) -> &str {
        &self.base
    }

    pub fn signal_request(&self) {
        self.post(true);
    }

    pub fn signal_response(&self) {
        self.post(false);
    }

    pub fn wait_request(&self, timeout_ms: i32) -> bool {
        self.wait(true, timeout_ms)
    }

    pub fn wait_response(&self, timeout_ms: i32) -> bool {
        self.wait(false, timeout_ms)
    }

    /// `SandboxChannel::unlinkName`: the parent removes the names once the child has mapped them (the
    /// objects live on while both sides hold them).
    pub fn unlink_name(&mut self) {
        if !self.owner || self.unlinked {
            return;
        }
        #[cfg(unix)]
        unsafe {
            let path = shm_path(&self.base);
            self.unlinked = libc::shm_unlink(path.as_ptr()) == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::ENOENT);
            #[cfg(target_os = "macos")]
            {
                // both sides hold the FIFOs open: the names can go
                let _ = std::fs::remove_file(fifo_path(&self.base, "-req"));
                let _ = std::fs::remove_file(fifo_path(&self.base, "-resp"));
            }
        }
        #[cfg(windows)]
        {
            // a named mapping and events live while a handle is open: nothing to unlink
            self.unlinked = true;
        }
    }
}

#[cfg(unix)]
impl<B: SharedBlock> SandboxChannel<B> {
    fn create_posix(base: &str) -> std::io::Result<Self> {
        let path = shm_path(base);
        let len = layout_len::<B>();
        unsafe {
            // a leftover of a crashed LYNX with the same name
            libc::shm_unlink(path.as_ptr());
            let fd = libc::shm_open(path.as_ptr(), libc::O_RDWR | libc::O_CREAT | libc::O_EXCL, 0o600);
            if fd < 0 {
                return Err(std::io::Error::last_os_error());
            }
            if libc::ftruncate(fd, len as libc::off_t) != 0 {
                let error = std::io::Error::last_os_error();
                libc::close(fd);
                libc::shm_unlink(path.as_ptr());
                return Err(error);
            }
            let mapping = libc::mmap(ptr::null_mut(), len, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, fd, 0);
            libc::close(fd);
            if mapping == libc::MAP_FAILED {
                let error = std::io::Error::last_os_error();
                libc::shm_unlink(path.as_ptr());
                return Err(error);
            }
            let mapping = mapping as *mut u8;
            let block = mapping.add(block_offset::<B>()) as *mut B;
            // the C++ zeroes the block and sets its magic
            ptr::write_bytes(block as *mut u8, 0, std::mem::size_of::<B>());
            (*block).set_magic();

            let mut channel = Self {
                base: base.to_owned(),
                mapping,
                block,
                len,
                owner: true,
                unlinked: false,
                #[cfg(not(target_os = "macos"))]
                semaphores: false,
                #[cfg(target_os = "macos")]
                request_fd: -1,
                #[cfg(target_os = "macos")]
                response_fd: -1,
                _block: PhantomData,
            };

            #[cfg(not(target_os = "macos"))]
            {
                // sem_init (pshared = 1): the two sides' doorbells
                if libc::sem_init(channel.sem(true), 1, 0) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                if libc::sem_init(channel.sem(false), 1, 0) != 0 {
                    let error = std::io::Error::last_os_error();
                    libc::sem_destroy(channel.sem(true));
                    return Err(error);
                }
                channel.semaphores = true;
            }

            #[cfg(target_os = "macos")]
            {
                // mkfifo, then open O_RDWR (opening never waits for the other side)
                for suffix in ["-req", "-resp"] {
                    let fifo = fifo_path(base, suffix);
                    let _ = std::fs::remove_file(&fifo);
                    let name = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
                    if libc::mkfifo(name.as_ptr(), 0o600) != 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                }
                if !channel.open_fifos() {
                    return Err(std::io::Error::last_os_error());
                }
            }

            Ok(channel)
        }
    }

    fn open_posix(base: &str) -> std::io::Result<Self> {
        let path = shm_path(base);
        let len = layout_len::<B>();
        unsafe {
            let fd = libc::shm_open(path.as_ptr(), libc::O_RDWR, 0o600);
            if fd < 0 {
                return Err(std::io::Error::last_os_error());
            }
            let mapping = libc::mmap(ptr::null_mut(), len, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, fd, 0);
            libc::close(fd);
            if mapping == libc::MAP_FAILED {
                return Err(std::io::Error::last_os_error());
            }
            let mapping = mapping as *mut u8;
            let block = mapping.add(block_offset::<B>()) as *mut B;

            let channel = Self {
                base: base.to_owned(),
                mapping,
                block,
                len,
                owner: false,
                unlinked: false,
                #[cfg(not(target_os = "macos"))]
                semaphores: false,
                #[cfg(target_os = "macos")]
                request_fd: -1,
                #[cfg(target_os = "macos")]
                response_fd: -1,
                _block: PhantomData,
            };

            #[cfg(target_os = "macos")]
            let channel = {
                let mut channel = channel;
                if !channel.open_fifos() {
                    return Err(std::io::Error::last_os_error());
                }
                channel
            };

            if (*block).magic() != B::MAGIC {
                return Err(std::io::Error::from(std::io::ErrorKind::InvalidData));
            }
            Ok(channel)
        }
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    fn sem(&self, request: bool) -> *mut libc::sem_t {
        let at = if request { 0 } else { std::mem::size_of::<libc::sem_t>() };
        // SAFETY: the mapping is at least two sem_t long (layout_len)
        unsafe { self.mapping.add(at) as *mut libc::sem_t }
    }

    #[cfg(not(target_os = "macos"))]
    fn post(&self, request: bool) {
        // sem_post (async-signal-safe, any thread)
        unsafe { libc::sem_post(self.sem(request)) };
    }

    #[cfg(not(target_os = "macos"))]
    fn wait(&self, request: bool, timeout_ms: i32) -> bool {
        let sem = self.sem(request);
        // the C++ uses sem_clockwait(CLOCK_MONOTONIC); sem_timedwait takes CLOCK_REALTIME
        let deadline = realtime_deadline(timeout_ms);
        loop {
            if unsafe { libc::sem_timedwait(sem, &deadline) } == 0 {
                return true;
            }
            if std::io::Error::last_os_error().raw_os_error() != Some(libc::EINTR) {
                return false;
            }
        }
    }

    #[cfg(target_os = "macos")]
    fn open_fifos(&mut self) -> bool {
        let open = |suffix: &str| {
            let path = fifo_path(&self.base, suffix);
            let name = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
            // O_RDWR: opening never blocks, and a FIFO with no other writer never reads as closed
            unsafe { libc::open(name.as_ptr(), libc::O_RDWR | libc::O_NONBLOCK | libc::O_CLOEXEC) }
        };
        self.request_fd = open("-req");
        self.response_fd = open("-resp");
        self.request_fd >= 0 && self.response_fd >= 0
    }

    #[cfg(target_os = "macos")]
    fn post(&self, request: bool) {
        let ring = 1u8;
        let fd = if request { self.request_fd } else { self.response_fd };
        // one byte per ring
        unsafe { libc::write(fd, &ring as *const u8 as *const libc::c_void, 1) };
    }

    #[cfg(target_os = "macos")]
    fn wait(&self, request: bool, timeout_ms: i32) -> bool {
        let fd = if request { self.request_fd } else { self.response_fd };
        let mut p = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
        loop {
            let n = unsafe { libc::poll(&mut p, 1, timeout_ms) };
            if n > 0 {
                let mut ring = 0u8;
                return unsafe { libc::read(fd, &mut ring as *mut u8 as *mut libc::c_void, 1) } == 1;
            }
            if n == 0 || std::io::Error::last_os_error().raw_os_error() != Some(libc::EINTR) {
                return false;
            }
        }
    }

    fn close_posix(&mut self) {
        if self.mapping.is_null() {
            return;
        }
        unsafe {
            #[cfg(not(target_os = "macos"))]
            if self.semaphores {
                libc::sem_destroy(self.sem(true));
                libc::sem_destroy(self.sem(false));
            }
            #[cfg(target_os = "macos")]
            for fd in [self.request_fd, self.response_fd] {
                if fd >= 0 {
                    libc::close(fd);
                }
            }
            libc::munmap(self.mapping as *mut libc::c_void, self.len);
        }
        self.mapping = ptr::null_mut();
        self.block = ptr::null_mut();
        self.unlink_name();
    }
}

#[cfg(unix)]
fn shm_path(name: &str) -> std::ffi::CString {
    // "/" + name: a POSIX shared-memory name (macOS: at most 31 characters, "/LYNX-sandbox-<pid>-<n>" fits)
    std::ffi::CString::new(posix_shm_name(name)).expect("a channel name has no NUL")
}

#[cfg(target_os = "macos")]
fn fifo_path(base: &str, suffix: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(fifo_file_name(base, suffix))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn realtime_deadline(timeout_ms: i32) -> libc::timespec {
    let mut now = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: a valid timespec
    unsafe { libc::clock_gettime(libc::CLOCK_REALTIME, &mut now) };
    let add = timeout_ms.max(0) as i64;
    let mut sec = now.tv_sec + (add / 1000) as libc::time_t;
    let mut nsec = now.tv_nsec + ((add % 1000) as libc::c_long) * 1_000_000;
    if nsec >= 1_000_000_000 {
        nsec -= 1_000_000_000;
        sec += 1;
    }
    libc::timespec { tv_sec: sec, tv_nsec: nsec }
}

impl<B: SharedBlock> Drop for SandboxChannel<B> {
    fn drop(&mut self) {
        #[cfg(unix)]
        self.close_posix();
        #[cfg(windows)]
        self.close_windows();
    }
}

// ---------------------------------------------------------------------------------------------------
// Windows: named file mapping + two auto-reset events (SandboxShared.h's JUCE_WINDOWS branch).

#[cfg(windows)]
mod win {
    use std::ffi::c_void;
    pub type Handle = *mut c_void;
    pub const INVALID_HANDLE_VALUE: Handle = -1isize as Handle;
    pub const PAGE_READWRITE: u32 = 0x04;
    pub const FILE_MAP_ALL_ACCESS: u32 = 0x000f_001f;
    pub const SYNCHRONIZE: u32 = 0x0010_0000;
    pub const EVENT_MODIFY_STATE: u32 = 0x0002;
    pub const WAIT_OBJECT_0: u32 = 0;
    pub const INFINITE: u32 = 0xffff_ffff;

    // kernel32, as juce_win32_Threads / juce_win32_Files call them
    unsafe extern "system" {
        pub fn CreateFileMappingW(mapping: Handle, attributes: *mut c_void, protect: u32, high: u32, low: u32, name: *const u16) -> Handle;
        pub fn OpenFileMappingW(access: u32, inherit: i32, name: *const u16) -> Handle;
        pub fn MapViewOfFile(mapping: Handle, access: u32, high: u32, low: u32, bytes: usize) -> *mut c_void;
        pub fn UnmapViewOfFile(base: *const c_void) -> i32;
        pub fn CreateEventW(attributes: *mut c_void, manual_reset: i32, initial: i32, name: *const u16) -> Handle;
        pub fn OpenEventW(access: u32, inherit: i32, name: *const u16) -> Handle;
        pub fn SetEvent(event: Handle) -> i32;
        pub fn WaitForSingleObject(handle: Handle, milliseconds: u32) -> u32;
        pub fn CloseHandle(handle: Handle) -> i32;
    }
}

#[cfg(windows)]
impl<B: SharedBlock> SandboxChannel<B> {
    fn wide_name(base: &str, suffix: &str) -> Vec<u16> {
        windows_object_name(base, suffix).encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn create_windows(base: &str) -> std::io::Result<Self> {
        let len = std::mem::size_of::<B>();
        let memory_name = Self::wide_name(base, "-mem");
        let request_name = Self::wide_name(base, "-req");
        let response_name = Self::wide_name(base, "-resp");
        unsafe {
            let file_mapping = win::CreateFileMappingW(
                win::INVALID_HANDLE_VALUE,
                ptr::null_mut(),
                win::PAGE_READWRITE,
                0,
                len as u32,
                memory_name.as_ptr(),
            );
            if file_mapping.is_null() {
                return Err(std::io::Error::last_os_error());
            }
            let mapping = win::MapViewOfFile(file_mapping, win::FILE_MAP_ALL_ACCESS, 0, 0, len) as *mut u8;
            let request_event = win::CreateEventW(ptr::null_mut(), 0, 0, request_name.as_ptr());
            let response_event = win::CreateEventW(ptr::null_mut(), 0, 0, response_name.as_ptr());
            if mapping.is_null() || request_event.is_null() || response_event.is_null() {
                let error = std::io::Error::last_os_error();
                if !mapping.is_null() {
                    win::UnmapViewOfFile(mapping as *const _);
                }
                for handle in [file_mapping, request_event, response_event] {
                    if !handle.is_null() {
                        win::CloseHandle(handle);
                    }
                }
                return Err(error);
            }
            ptr::write_bytes(mapping, 0, len);
            let block = mapping as *mut B;
            (*block).set_magic();
            Ok(Self {
                base: base.to_owned(),
                mapping,
                block,
                len,
                owner: true,
                unlinked: false,
                file_mapping,
                request_event,
                response_event,
                _block: PhantomData,
            })
        }
    }

    fn open_windows(base: &str) -> std::io::Result<Self> {
        let len = std::mem::size_of::<B>();
        let memory_name = Self::wide_name(base, "-mem");
        let request_name = Self::wide_name(base, "-req");
        let response_name = Self::wide_name(base, "-resp");
        unsafe {
            let file_mapping = win::OpenFileMappingW(win::FILE_MAP_ALL_ACCESS, 0, memory_name.as_ptr());
            if file_mapping.is_null() {
                return Err(std::io::Error::last_os_error());
            }
            let mapping = win::MapViewOfFile(file_mapping, win::FILE_MAP_ALL_ACCESS, 0, 0, len) as *mut u8;
            let request_event = win::OpenEventW(win::SYNCHRONIZE | win::EVENT_MODIFY_STATE, 0, request_name.as_ptr());
            let response_event = win::OpenEventW(win::SYNCHRONIZE | win::EVENT_MODIFY_STATE, 0, response_name.as_ptr());
            if mapping.is_null() || request_event.is_null() || response_event.is_null() {
                let error = std::io::Error::last_os_error();
                if !mapping.is_null() {
                    win::UnmapViewOfFile(mapping as *const _);
                }
                for handle in [file_mapping, request_event, response_event] {
                    if !handle.is_null() {
                        win::CloseHandle(handle);
                    }
                }
                return Err(error);
            }
            let block = mapping as *mut B;
            if (*block).magic() != B::MAGIC {
                win::UnmapViewOfFile(mapping as *const _);
                win::CloseHandle(file_mapping);
                win::CloseHandle(request_event);
                win::CloseHandle(response_event);
                return Err(std::io::Error::from(std::io::ErrorKind::InvalidData));
            }
            Ok(Self {
                base: base.to_owned(),
                mapping,
                block,
                len,
                owner: false,
                unlinked: false,
                file_mapping,
                request_event,
                response_event,
                _block: PhantomData,
            })
        }
    }

    fn post(&self, request: bool) {
        unsafe { win::SetEvent(if request { self.request_event } else { self.response_event }) };
    }

    fn wait(&self, request: bool, timeout_ms: i32) -> bool {
        let event = if request { self.request_event } else { self.response_event };
        let timeout = if timeout_ms < 0 { win::INFINITE } else { timeout_ms as u32 };
        unsafe { win::WaitForSingleObject(event, timeout) == win::WAIT_OBJECT_0 }
    }

    fn close_windows(&mut self) {
        if !self.mapping.is_null() {
            unsafe {
                win::UnmapViewOfFile(self.mapping as *const _);
                for handle in [self.file_mapping, self.request_event, self.response_event] {
                    if !handle.is_null() {
                        win::CloseHandle(handle);
                    }
                }
            }
            self.mapping = ptr::null_mut();
            self.block = ptr::null_mut();
        }
        self.unlink_name();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::Instant;

    #[repr(C, align(8))]
    #[derive(Default)]
    struct FakeBlock {
        magic: u32,
        counter: u64,
        data: [u64; 4],
    }

    unsafe impl SharedBlock for FakeBlock {
        const MAGIC: u32 = 0x4C59_4E58;
        fn magic(&self) -> u32 {
            self.magic
        }
        fn set_magic(&mut self) {
            self.magic = Self::MAGIC;
        }
    }

    /// The real `SharedBlock`'s size and alignment (`lynx-bridge::shared`): only the layout is needed.
    #[repr(C, align(8))]
    struct RealBlock([u8; 555_120]);

    unsafe impl SharedBlock for RealBlock {
        const MAGIC: u32 = 0x4C59_4E58;
        fn magic(&self) -> u32 {
            u32::from_le_bytes(self.0[..4].try_into().unwrap())
        }
        fn set_magic(&mut self) {
            self.0[..4].copy_from_slice(&Self::MAGIC.to_le_bytes());
        }
    }

    fn unique_name() -> String {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        // short: macOS limits a shared-memory name to 31 characters
        format!("LynxT-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed))
    }

    #[cfg(unix)]
    #[test]
    fn the_posix_layout_matches_the_cpp_struct() {
        let sem = std::mem::size_of::<libc::sem_t>();
        let offset = round_up(2 * sem, 8);
        assert_eq!(block_offset::<RealBlock>(), offset);
        assert_eq!(layout_len::<RealBlock>(), round_up(offset + 555_120, 8));
        // the C++ static_asserts pin SharedBlock's alignment at 8; on x86_64 sem_t is 32 bytes
        #[cfg(all(target_arch = "x86_64", target_os = "linux"))]
        {
            assert_eq!(block_offset::<RealBlock>(), 64);
            assert_eq!(layout_len::<RealBlock>(), 64 + 555_120);
        }
    }

    #[test]
    fn a_created_channel_maps_its_block_and_leaves_nothing_behind() {
        let name = unique_name();
        {
            let mut channel = SandboxChannel::<FakeBlock>::create(&name).unwrap();
            assert!(channel.block().magic() == FakeBlock::MAGIC);
            channel.block_mut().counter = 42;
            assert_eq!(channel.block().counter, 42);
            assert_eq!(channel.name(), name);
        }
        // the name is unlinked: a child can no longer open it
        assert!(SandboxChannel::<FakeBlock>::open(&name).is_err());
    }

    #[test]
    fn two_views_share_the_block_and_the_doorbells() {
        let name = unique_name();
        let mut parent = SandboxChannel::<FakeBlock>::create(&name).unwrap();
        let child = SandboxChannel::<FakeBlock>::open(&name).unwrap();
        parent.block_mut().counter = 7;
        assert_eq!(child.block().counter, 7);

        // a signal before the wait is kept (a semaphore / an auto-reset event)
        child.signal_request();
        assert!(parent.wait_request(1000));
        assert!(!parent.wait_request(5)); // one signal, one wait

        parent.signal_response();
        assert!(child.wait_response(1000));
    }

    // POSIX semaphores (and the macOS FIFO's bytes) count: each signal is one wait. The Windows
    // events are auto-reset, so two SetEvent calls before a wait would collapse into one.
    #[cfg(unix)]
    #[test]
    fn two_signals_are_two_waits() {
        let name = unique_name();
        let channel = SandboxChannel::<FakeBlock>::create(&name).unwrap();
        channel.signal_request();
        channel.signal_request();
        assert!(channel.wait_request(1000));
        assert!(channel.wait_request(1000));
        assert!(!channel.wait_request(5));
    }

    #[test]
    fn a_timed_out_wait_does_not_consume_a_later_signal() {
        let name = unique_name();
        let channel = SandboxChannel::<FakeBlock>::create(&name).unwrap();
        assert!(!channel.wait_response(5));
        channel.signal_response();
        assert!(channel.wait_response(1000));
    }

    #[test]
    fn a_child_end_does_not_unlink_the_parents_name() {
        let name = unique_name();
        let mut parent = SandboxChannel::<FakeBlock>::create(&name).unwrap();
        let child = SandboxChannel::<FakeBlock>::open(&name).unwrap();
        // unlinkName is the owner's only: the child's call does nothing
        let mut child = child;
        child.unlink_name();
        drop(child);
        // the name is still there for another child, and the parent still owns it
        let grandchild = SandboxChannel::<FakeBlock>::open(&name).unwrap();
        parent.block_mut().counter = 9;
        assert_eq!(grandchild.block().counter, 9);
    }

    #[test]
    fn a_wait_times_out() {
        let name = unique_name();
        let channel = SandboxChannel::<FakeBlock>::create(&name).unwrap();
        let start = Instant::now();
        assert!(!channel.wait_response(10));
        assert!(start.elapsed() >= std::time::Duration::from_millis(10));
    }

    // SandboxShared.h's POSIX wait builds the deadline as now + timeoutMs: a negative timeout is
    // already past, so it answers at once (a posted doorbell still answers). Linux/BSD only: the
    // macOS FIFO poll treats a negative timeout as infinite, as the C++ does there too.
    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn a_negative_wait_is_immediate_and_a_posted_doorbell_still_answers() {
        let name = unique_name();
        let channel = SandboxChannel::<FakeBlock>::create(&name).unwrap();
        let start = Instant::now();
        assert!(!channel.wait_response(-100));
        assert!(start.elapsed() < std::time::Duration::from_secs(1));
        channel.signal_response();
        assert!(channel.wait_response(-100));
    }

    #[test]
    fn unlink_name_is_the_parents_and_happens_once() {
        let name = unique_name();
        let mut parent = SandboxChannel::<FakeBlock>::create(&name).unwrap();
        let child = SandboxChannel::<FakeBlock>::open(&name).unwrap();
        parent.unlink_name();
        // the child still holds the object open
        child.signal_request();
        assert!(parent.wait_request(100));
        // a second unlink does nothing
        parent.unlink_name();
    }

    #[cfg(unix)]
    #[test]
    fn a_leftover_name_of_a_crashed_owner_is_replaced() {
        let name = unique_name();
        // a crashed owner: the object exists but nothing cleans it up
        let path = shm_path(&name);
        let len = layout_len::<FakeBlock>();
        unsafe {
            let fd = libc::shm_open(path.as_ptr(), libc::O_RDWR | libc::O_CREAT | libc::O_EXCL, 0o600);
            assert!(fd >= 0);
            assert_eq!(libc::ftruncate(fd, len as libc::off_t), 0);
            libc::close(fd);
        }
        // create unlinks the leftover first
        let channel = SandboxChannel::<FakeBlock>::create(&name).unwrap();
        assert_eq!(channel.block().magic(), FakeBlock::MAGIC);
    }

    #[test]
    fn opening_a_missing_channel_fails() {
        let name = unique_name();
        let err = SandboxChannel::<FakeBlock>::open(&name).err().unwrap();
        assert_eq!(err.kind(), std::io::ErrorKind::NotFound);
    }

    #[cfg(unix)]
    #[test]
    fn opening_a_channel_with_the_wrong_magic_fails() {
        let name = unique_name();
        let path = shm_path(&name);
        let len = layout_len::<FakeBlock>();
        unsafe {
            let fd = libc::shm_open(path.as_ptr(), libc::O_RDWR | libc::O_CREAT | libc::O_EXCL, 0o600);
            assert!(fd >= 0);
            assert_eq!(libc::ftruncate(fd, len as libc::off_t), 0);
            let mapping = libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, fd, 0);
            assert_ne!(mapping, libc::MAP_FAILED);
            libc::close(fd);
            // wrong magic at the block
            let block = (mapping as *mut u8).add(block_offset::<FakeBlock>()) as *mut FakeBlock;
            (*block).magic = 0xDEAD_BEEF;
            libc::munmap(mapping, len);
        }
        let err = match SandboxChannel::<FakeBlock>::open(&name) {
            Ok(_) => panic!("wrong magic must be refused"),
            Err(e) => e,
        };
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
        // clean up the object we created by hand
        unsafe { libc::shm_unlink(path.as_ptr()); }
    }

    #[test]
    fn channel_object_names_match_cpp_sandboxshared() {
        // SandboxShared.h: objectName(suffix) = "Local\\" + name + suffix (Windows),
        // shmPath() = "/" + name (POSIX), fifoPath(suffix) = tempDir / (name + suffix) (macOS).
        let base = "LYNX-sandbox-4242-1";
        assert_eq!(posix_shm_name(base), "/LYNX-sandbox-4242-1");
        assert_eq!(fifo_file_name(base, "-req"), "LYNX-sandbox-4242-1-req");
        assert_eq!(fifo_file_name(base, "-resp"), "LYNX-sandbox-4242-1-resp");
        assert_eq!(windows_object_name(base, "-mem"), "Local\\LYNX-sandbox-4242-1-mem");
        assert_eq!(windows_object_name(base, "-req"), "Local\\LYNX-sandbox-4242-1-req");
        assert_eq!(windows_object_name(base, "-resp"), "Local\\LYNX-sandbox-4242-1-resp");
    }
}

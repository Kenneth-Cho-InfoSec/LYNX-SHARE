//! Windows mapped cache files: `CreateFileMapping` / `MapViewOfFile` and the working-set +
//! `VirtualLock` page locking of the C++ `lockedpages` (`src/engine/SampleLibrary.cpp`).
//!
//! Included as `mod mmap_windows` on Windows and, for type-checking only, under
//! `--features os-typecheck` on other hosts (it cannot link or run there, like `aac_windows`).
#![allow(dead_code)]

use std::ffi::c_void;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::{Mutex, OnceLock};

type Handle = *mut c_void;
type Bool = i32;

const PAGE_READONLY: u32 = 0x02;
const FILE_MAP_READ: u32 = 0x0004;
const GENERIC_READ: u32 = 0x8000_0000;
const FILE_SHARE_READ: u32 = 0x0000_0001;
const FILE_SHARE_WRITE: u32 = 0x0000_0002;
const OPEN_EXISTING: u32 = 3;
const SLACK: usize = 4 << 20;

unsafe extern "system" {
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        security: *mut c_void,
        creation: u32,
        flags: u32,
        template: Handle,
    ) -> Handle;
    fn GetFileSizeEx(file: Handle, size: *mut i64) -> Bool;
    fn CreateFileMappingW(
        file: Handle,
        attributes: *mut c_void,
        protect: u32,
        max_hi: u32,
        max_lo: u32,
        name: *const u16,
    ) -> Handle;
    fn MapViewOfFile(mapping: Handle, access: u32, off_hi: u32, off_lo: u32, count: usize) -> *mut c_void;
    fn UnmapViewOfFile(base: *const c_void) -> Bool;
    fn CloseHandle(handle: Handle) -> Bool;
    fn VirtualLock(at: *mut c_void, bytes: usize) -> Bool;
    fn VirtualUnlock(at: *mut c_void, bytes: usize) -> Bool;
    fn GetCurrentProcess() -> Handle;
    fn GetProcessWorkingSetSize(process: Handle, least: *mut usize, most: *mut usize) -> Bool;
    fn SetProcessWorkingSetSize(process: Handle, least: usize, most: usize) -> Bool;
    fn GetModuleHandleW(name: *const u16) -> Handle;
    fn GetProcAddress(module: Handle, name: *const u8) -> *mut c_void;
    fn GetSystemInfo(info: *mut SystemInfo);
}

#[repr(C)]
struct SystemInfo {
    processor_architecture: u16,
    reserved: u16,
    page_size: u32,
    minimum_application_address: *mut c_void,
    maximum_application_address: *mut c_void,
    active_processor_mask: usize,
    number_of_processors: u32,
    processor_type: u32,
    allocation_granularity: u32,
    processor_level: u16,
    processor_revision: u16,
}

/// One `PSAPI_WORKING_SET_EX_INFORMATION` block (flags bit 0 Valid, bit 22 Locked).
#[repr(C)]
struct WorkingSetBlock {
    virtual_address: *mut c_void,
    flags: usize,
}

type QueryWorkingSetEx = unsafe extern "system" fn(Handle, *mut WorkingSetBlock, u32) -> Bool;

/// `lockedpages::lockedBytes()` (Windows branch): resident+locked bytes of
/// `[ptr, ptr+len)`, page-rounded and capped at `len`; -1 when the query
/// API is unavailable or fails.
pub(super) fn locked_bytes_at(ptr: *const u8, len: usize) -> i64 {
    if ptr.is_null() || len == 0 {
        return 0;
    }
    // SAFETY: all pointers below are to live stack values or the caller's mapping.
    unsafe {
        let module = GetModuleHandleW(b"kernel32.dll\0".iter().map(|&b| b as u16).chain(std::iter::once(0)).collect::<Vec<_>>().as_ptr());
        if module.is_null() {
            return -1;
        }
        let proc = GetProcAddress(module, b"K32QueryWorkingSetEx\0".as_ptr());
        if proc.is_null() {
            return -1;
        }
        let query: QueryWorkingSetEx = std::mem::transmute(proc);
        let mut info = SystemInfo {
            processor_architecture: 0,
            reserved: 0,
            page_size: 0,
            minimum_application_address: std::ptr::null_mut(),
            maximum_application_address: std::ptr::null_mut(),
            active_processor_mask: 0,
            number_of_processors: 0,
            processor_type: 0,
            allocation_granularity: 0,
            processor_level: 0,
            processor_revision: 0,
        };
        GetSystemInfo(&mut info);
        let page = info.page_size as usize;
        if page == 0 {
            return -1;
        }
        let addr = ptr as usize;
        let first = addr / page * page;
        let pages = (addr + len - first + page - 1) / page;
        let mut blocks: Vec<WorkingSetBlock> = (0..pages)
            .map(|i| WorkingSetBlock {
                virtual_address: (first + i * page) as *mut c_void,
                flags: 0,
            })
            .collect();
        if query(GetCurrentProcess(), blocks.as_mut_ptr(), (blocks.len() * std::mem::size_of::<WorkingSetBlock>()) as u32) == 0 {
            return -1;
        }
        let mut total: i64 = 0;
        for block in &blocks {
            if block.flags & 1 != 0 && block.flags & (1 << 22) != 0 {
                total += page as i64;
            }
        }
        total.min(len as i64)
    }
}

fn budget() -> &'static Mutex<()> {
    static BUDGET: OnceLock<Mutex<()>> = OnceLock::new();
    BUDGET.get_or_init(|| Mutex::new(()))
}

fn wide(path: &Path) -> Vec<u16> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        path.as_os_str().encode_wide().chain(std::iter::once(0)).collect()
    }
    #[cfg(not(windows))]
    {
        // only so the module type-checks on other hosts; never called there
        path.to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect()
    }
}

/// A read-only shared mapping of a cache file (the Windows twin of the Unix `MmapFile`).
pub(super) struct MmapFile {
    pub(super) ptr: *mut u8,
    pub(super) len: usize,
    view: *mut c_void,
    mapping: Handle,
    file: Handle,
}

impl MmapFile {
    pub(super) fn open(path: &Path) -> Option<std::sync::Arc<Self>> {
        let wide = wide(path);
        // SAFETY: NUL-terminated path; every handle is closed again below or in Drop.
        unsafe {
            let file = CreateFileW(
                wide.as_ptr(),
                GENERIC_READ,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null_mut(),
                OPEN_EXISTING,
                0,
                std::ptr::null_mut(),
            );
            if file.is_null() || file as isize == -1 {
                return None;
            }
            let mut size: i64 = 0;
            if GetFileSizeEx(file, &mut size) == 0 || size <= 0 {
                CloseHandle(file);
                return None;
            }
            let len = size as usize;
            let mapping = CreateFileMappingW(file, std::ptr::null_mut(), PAGE_READONLY, 0, 0, std::ptr::null());
            if mapping.is_null() {
                CloseHandle(file);
                return None;
            }
            let view = MapViewOfFile(mapping, FILE_MAP_READ, 0, 0, len);
            if view.is_null() {
                CloseHandle(mapping);
                CloseHandle(file);
                return None;
            }
            Some(std::sync::Arc::new(Self { ptr: view as *mut u8, len, view, mapping, file }))
        }
    }

    pub(super) fn as_slice(&self) -> &[u8] {
        // SAFETY: the mapping is readable for `len` bytes and lives as long as `self`.
        unsafe { std::slice::from_raw_parts(self.ptr, self.len) }
    }
}

impl Drop for MmapFile {
    fn drop(&mut self) {
        // SAFETY: the view and handles are exactly what open created.
        unsafe {
            UnmapViewOfFile(self.view);
            CloseHandle(self.mapping);
            CloseHandle(self.file);
        }
    }
}

// SAFETY: the mapping is read-only and outlives every reference handed out from it.
unsafe impl Send for MmapFile {}
unsafe impl Sync for MmapFile {}

/// Locks `[ptr, ptr+len)` in RAM (`VirtualLock` after raising the working set, as the C++ does);
/// returns the bytes locked (0 when the system refused). `LYNX_STRETCH_MAP=0` turns locking off.
pub(super) fn lock_pages(ptr: *const u8, len: usize) -> usize {
    if len == 0 || std::env::var("LYNX_STRETCH_MAP").is_ok_and(|v| v.starts_with('0')) {
        return 0;
    }
    let _guard = budget().lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: ptr/len are a live read-only mapping of at least `len` bytes (checked by the caller).
    unsafe {
        let process = GetCurrentProcess();
        let (mut least, mut most) = (0usize, 0usize);
        if GetProcessWorkingSetSize(process, &mut least, &mut most) == 0 {
            return 0;
        }
        let raised = least + len + SLACK;
        if SetProcessWorkingSetSize(process, raised, most.max(raised) + len) == 0 {
            return 0;
        }
        if VirtualLock(ptr as *mut c_void, len) == 0 {
            SetProcessWorkingSetSize(process, least, most);
            return 0;
        }
    }
    super::LOCKED_BYTES.fetch_add(len as i64, Ordering::Relaxed);
    len
}

pub(super) fn unlock_pages(ptr: *const u8, len: usize) {
    if len == 0 {
        return;
    }
    let _guard = budget().lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: the same range VirtualLock accepted.
    unsafe {
        VirtualUnlock(ptr as *mut c_void, len);
        let process = GetCurrentProcess();
        let (mut least, mut most) = (0usize, 0usize);
        if GetProcessWorkingSetSize(process, &mut least, &mut most) != 0 && least > len {
            SetProcessWorkingSetSize(process, least - len, if most > len { most - len } else { most });
        }
    }
    super::LOCKED_BYTES.fetch_sub(len as i64, Ordering::Relaxed);
}

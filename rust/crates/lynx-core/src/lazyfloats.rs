//! A block of floats whose address range is reserved at once but whose memory is only made real as
//! far as it is used. Port of `src/core/LazyFloats.h`.

use std::ffi::c_void;

const PROT_READ: i32 = 0x1;
const PROT_WRITE: i32 = 0x2;
const MAP_PRIVATE: i32 = 0x02;
const MAP_ANONYMOUS: i32 = 0x20;
const MAP_NORESERVE: i32 = 0x4000;

unsafe extern "C" {
    fn mmap(addr: *mut c_void, length: usize, prot: i32, flags: i32, fd: i32, offset: i64) -> *mut c_void;
    fn munmap(addr: *mut c_void, length: usize) -> i32;
}

// The C++ reserves address space with mmap and commits it lazily; Rust's allocator cannot reserve
// without committing, so this calls mmap directly, exactly as the C++ does on Linux. The class owns
// the mapping and unmaps it on drop.
pub struct LazyFloats {
    data: *mut f32,
    reserved: usize,
    committed: usize,
}

// The mapping is owned by this value; moving it to another thread is what the C++ move does.
unsafe impl Send for LazyFloats {}

impl Default for LazyFloats {
    fn default() -> Self {
        Self { data: std::ptr::null_mut(), reserved: 0, committed: 0 }
    }
}

impl Drop for LazyFloats {
    fn drop(&mut self) {
        self.release();
    }
}

impl LazyFloats {
    pub fn new() -> Self {
        Self::default()
    }

    // Reserves `count` floats (off the audio thread). False: the system refused.
    pub fn reserve(&mut self, count: usize) -> bool {
        self.release();
        if count == 0 {
            return false;
        }
        let bytes = count * std::mem::size_of::<f32>();
        // SAFETY: a fresh anonymous mapping; the result is checked against MAP_FAILED.
        let at = unsafe { mmap(std::ptr::null_mut(), bytes, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS | MAP_NORESERVE, -1, 0) };
        if at as isize == -1 {
            return false;
        }
        self.data = at as *mut f32;
        self.reserved = count;
        self.committed = 0;
        true
    }

    // Makes the first `count` floats usable (they read as zeros the first time).
    pub fn commit(&mut self, count: usize) -> bool {
        let count = count.min(self.reserved);
        if count <= self.committed {
            return true;
        }
        // on Linux the mapping is already readable / writable; the pages become real when touched
        self.committed = count;
        true
    }

    pub fn data(&self) -> *mut f32 {
        self.data
    }
    pub fn size(&self) -> usize {
        self.reserved
    }
    pub fn usable(&self) -> usize {
        self.committed
    }

    // The usable part (never the reserved pages past it).
    pub fn as_slice(&self) -> &[f32] {
        if self.data.is_null() || self.committed == 0 {
            return &[];
        }
        // SAFETY: the first `committed` floats were committed and belong to this mapping.
        unsafe { std::slice::from_raw_parts(self.data, self.committed) }
    }

    pub fn as_mut_slice(&mut self) -> &mut [f32] {
        if self.data.is_null() || self.committed == 0 {
            return &mut [];
        }
        // SAFETY: as above; &mut self guarantees exclusive access.
        unsafe { std::slice::from_raw_parts_mut(self.data, self.committed) }
    }

    fn release(&mut self) {
        if !self.data.is_null() {
            // SAFETY: the pointer and length are the ones mmap returned / was given.
            unsafe {
                munmap(self.data as *mut c_void, self.reserved * std::mem::size_of::<f32>());
            }
        }
        self.data = std::ptr::null_mut();
        self.reserved = 0;
        self.committed = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reserves_lazily_and_only_the_committed_part_is_usable() {
        let mut b = LazyFloats::new();
        assert_eq!(b.size(), 0);
        assert!(!b.reserve(0));
        assert!(b.reserve(1000));
        assert_eq!(b.size(), 1000);
        assert_eq!(b.usable(), 0);
        assert!(b.as_slice().is_empty());
        assert!(b.commit(10));
        assert_eq!(b.usable(), 10);
        assert_eq!(b.as_slice(), &[0.0f32; 10]); // a fresh block reads as zeros
        b.as_mut_slice()[3] = 2.5;
        assert_eq!(b.as_slice()[3], 2.5);
        // committing past the reservation is held to it; a smaller commit changes nothing
        assert!(b.commit(5000));
        assert_eq!(b.usable(), 1000);
        assert!(b.commit(3));
        assert_eq!(b.usable(), 1000);
        // reserving again releases the old mapping
        assert!(b.reserve(4));
        assert_eq!((b.size(), b.usable()), (4, 0));
    }
}

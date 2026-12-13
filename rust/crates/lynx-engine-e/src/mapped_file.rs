//! A read-only memory-mapped file, the C++'s `juce::MemoryMappedFile` for the sample cache.
//!
//! On Unix it maps the file with `mmap` (the OS call is the documented unsafe part below); elsewhere it reads the
//! file into memory. The mapping is read-only and shared by the process, so it can be sent between threads.

#[cfg(unix)]
mod imp {
    use std::ffi::c_void;
    use std::fs::File;
    use std::io;
    use std::os::fd::AsRawFd;
    use std::path::Path;

    #[link(name = "c")]
    unsafe extern "C" {
        fn mmap(addr: *mut c_void, len: usize, prot: i32, flags: i32, fd: i32, offset: i64) -> *mut c_void;
        fn munmap(addr: *mut c_void, len: usize) -> i32;
    }
    const PROT_READ: i32 = 1;
    const MAP_PRIVATE: i32 = 2;
    const MAP_FAILED: *mut c_void = usize::MAX as *mut c_void;

    pub struct MappedFile {
        ptr: *mut c_void,
        len: usize,
    }

    // SAFETY: the mapping is read-only; the bytes behind it do not change through this handle, and the OS mapping
    // may be shared between threads.
    unsafe impl Send for MappedFile {}
    unsafe impl Sync for MappedFile {}

    impl MappedFile {
        pub fn open(path: &Path) -> io::Result<Self> {
            let file = File::open(path)?;
            let len = file.metadata()?.len() as usize;
            if len == 0 {
                return Ok(Self { ptr: std::ptr::null_mut(), len: 0 });
            }
            // SAFETY: the fd is open for the call, the length is the file's, and the result is checked before use;
            // `munmap` in Drop releases exactly this range.
            let ptr = unsafe { mmap(std::ptr::null_mut(), len, PROT_READ, MAP_PRIVATE, file.as_raw_fd(), 0) };
            if ptr == MAP_FAILED {
                return Err(io::Error::last_os_error());
            }
            Ok(Self { ptr, len })
        }

        pub fn len(&self) -> usize {
            self.len
        }
        pub fn is_empty(&self) -> bool {
            self.len == 0
        }

        pub fn as_slice(&self) -> &[u8] {
            if self.len == 0 {
                return &[];
            }
            // SAFETY: the mapping is `len` readable bytes owned by `self`; the returned slice's lifetime is tied to it.
            unsafe { std::slice::from_raw_parts(self.ptr as *const u8, self.len) }
        }
    }

    impl Drop for MappedFile {
        fn drop(&mut self) {
            if self.len > 0 {
                // SAFETY: the range is the one mmap returned, released once.
                unsafe {
                    munmap(self.ptr, self.len);
                }
            }
        }
    }
}

#[cfg(not(unix))]
mod imp {
    use std::io;
    use std::path::Path;

    pub struct MappedFile {
        bytes: Vec<u8>,
    }

    impl MappedFile {
        pub fn open(path: &Path) -> io::Result<Self> {
            Ok(Self { bytes: std::fs::read(path)? })
        }
        pub fn len(&self) -> usize {
            self.bytes.len()
        }
        pub fn is_empty(&self) -> bool {
            self.bytes.is_empty()
        }
        pub fn as_slice(&self) -> &[u8] {
            &self.bytes
        }
    }
}

pub use imp::MappedFile;

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn mapped_file_reads_the_whole_file() {
        let path = std::env::temp_dir().join(format!("lynx-mmap-{}.bin", std::process::id()));
        let mut f = std::fs::File::create(&path).unwrap();
        f.write_all(&[1u8, 2, 3, 4, 5]).unwrap();
        drop(f);
        let mapped = MappedFile::open(&path).unwrap();
        assert_eq!(mapped.len(), 5);
        assert_eq!(mapped.as_slice(), &[1, 2, 3, 4, 5]);
        drop(mapped);

        // an empty file maps to nothing
        std::fs::write(&path, b"").unwrap();
        let mapped = MappedFile::open(&path).unwrap();
        assert!(mapped.is_empty());
        assert_eq!(mapped.as_slice(), &[] as &[u8]);
        let _ = std::fs::remove_file(&path);
    }
}

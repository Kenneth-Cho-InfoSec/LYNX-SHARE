//! Port of `src/platform/ThreadInstructions.h` (round 190lu): the instructions the calling thread retires in user
//! space, for `--paintbench`.
//!
//! Linux only (`perf_event_open`); -1 where the counter cannot be read (macOS, Windows, a VM without the PMU,
//! `perf_event_paranoid` too strict), as in the C++.

/// A per-thread hardware instruction counter.
pub struct ThreadInstructions {
    fd: i32,
}

impl Default for ThreadInstructions {
    fn default() -> Self {
        Self::new()
    }
}

/// The platform's counter: real on Linux, an always-unavailable one elsewhere.
mod perf {
    #[cfg(target_os = "linux")]
    mod linux {
        #[repr(C)]
        #[derive(Default)]
        struct PerfEventAttr {
            type_: u32,
            size: u32,
            config: u64,
            sample_period: u64,
            sample_type: u64,
            read_format: u64,
            /// the bitfield word: disabled (bit 0), inherit (1), pinned (2), exclusive (3), exclude_user (4),
            /// exclude_kernel (5), exclude_hv (6), ...
            flags: u64,
        }

        const PERF_TYPE_HARDWARE: u32 = 0;
        const PERF_COUNT_HW_INSTRUCTIONS: u64 = 1;
        /// `_IO('$', 0)`: PERF_EVENT_IOC_ENABLE
        const PERF_EVENT_IOC_ENABLE: libc::c_ulong = 0x2400;
        const FLAG_DISABLED: u64 = 1 << 0;
        const FLAG_EXCLUDE_KERNEL: u64 = 1 << 5;
        const FLAG_EXCLUDE_HV: u64 = 1 << 6;

        pub fn open() -> i32 {
            let mut attr = PerfEventAttr {
                type_: PERF_TYPE_HARDWARE,
                size: std::mem::size_of::<PerfEventAttr>() as u32,
                config: PERF_COUNT_HW_INSTRUCTIONS,
                flags: FLAG_DISABLED | FLAG_EXCLUDE_KERNEL | FLAG_EXCLUDE_HV,
                ..PerfEventAttr::default()
            };
            // SAFETY: perf_event_open only reads the (documented layout) attr; a failure leaves fd < 0.
            unsafe {
                let fd = libc::syscall(libc::SYS_perf_event_open, &mut attr as *mut PerfEventAttr, 0, -1, -1, 0) as i32;
                if fd >= 0 {
                    libc::ioctl(fd, PERF_EVENT_IOC_ENABLE, 0);
                }
                fd
            }
        }

        pub fn read_raw(fd: i32) -> (isize, i64) {
            let mut v: i64 = -1;
            // SAFETY: fd is an open perf event (or < 0, checked by the caller) and v is a valid i64 buffer.
            let n = unsafe { libc::read(fd, (&mut v as *mut i64).cast(), std::mem::size_of::<i64>()) };
            (n, v)
        }

        pub fn close(fd: i32) {
            // SAFETY: the descriptor is ours and still open; closing it once is what Drop guarantees.
            unsafe { libc::close(fd) };
        }
    }

    #[cfg(not(target_os = "linux"))]
    mod other {
        pub fn open() -> i32 {
            -1
        }
        pub fn read_raw(_fd: i32) -> (isize, i64) {
            (-1, 0)
        }
        pub fn close(_fd: i32) {}
    }

    #[cfg(target_os = "linux")]
    pub use linux::{close, open, read_raw};
    #[cfg(not(target_os = "linux"))]
    pub use other::{close, open, read_raw};
}

/// Interprets one counter read: `-1` unless the descriptor was open and the read returned a whole `i64`. Portable, so
/// the Linux read path's answer is tested on every OS.
pub fn counter_value(fd: i32, read_bytes: isize, value: i64) -> i64 {
    if fd < 0 || read_bytes != std::mem::size_of::<i64>() as isize {
        -1
    } else {
        value
    }
}

impl ThreadInstructions {
    pub fn new() -> Self {
        Self { fd: perf::open() }
    }

    /// The running count (-1: not available); the difference of two reads is what the thread retired between them.
    pub fn now(&self) -> i64 {
        let (read_bytes, value) = perf::read_raw(self.fd);
        counter_value(self.fd, read_bytes, value)
    }

    pub fn available(&self) -> bool {
        self.fd >= 0
    }
}

impl Drop for ThreadInstructions {
    fn drop(&mut self) {
        if self.fd >= 0 {
            perf::close(self.fd);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_counter_is_honest_about_being_available() {
        let t = ThreadInstructions::new();
        assert_eq!(t.available(), t.now() >= 0);
        if t.available() {
            // a second read never goes backwards
            let a = t.now();
            let b = t.now();
            assert!(a >= 0 && b >= a);
        } else {
            assert_eq!(t.now(), -1);
        }
        if !cfg!(target_os = "linux") {
            assert!(!t.available());
            assert_eq!(t.now(), -1);
        }
    }

    #[test]
    fn a_counter_read_is_a_whole_i64_or_minus_one() {
        assert_eq!(counter_value(3, 8, 42), 42);
        assert_eq!(counter_value(-1, 8, 42), -1);
        assert_eq!(counter_value(3, 0, 42), -1);
        assert_eq!(counter_value(3, 4, 42), -1);
    }

    #[test]
    fn a_whole_read_keeps_the_value_verbatim() {
        // the C++ checks only fd >= 0 and the exact byte count: the value is neither clamped nor interpreted
        assert_eq!(counter_value(0, 8, 0), 0); // fd 0 passes the descriptor check
        assert_eq!(counter_value(3, 8, -5), -5); // a full read of a negative counter is returned as is
        assert_eq!(counter_value(3, 8, i64::MAX), i64::MAX);
        assert_eq!(counter_value(3, 16, 42), -1); // a longer read is not one counter
        assert_eq!(counter_value(i32::MIN, 8, 42), -1);
    }
}

//! Shared pieces of the benchmark tools: C's number parsing, the calling thread's counters and a hardware
//! instruction counter.

// C's atoi: optional sign, leading digits, 0 when there are none.
pub fn atoi(s: &str) -> i32 {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() && b[i].is_ascii_whitespace() {
        i += 1;
    }
    let mut sign = 1i64;
    if i < b.len() && (b[i] == b'-' || b[i] == b'+') {
        if b[i] == b'-' {
            sign = -1;
        }
        i += 1;
    }
    let mut v = 0i64;
    while i < b.len() && b[i].is_ascii_digit() {
        v = v * 10 + (b[i] - b'0') as i64;
        i += 1;
    }
    (sign * v) as i32
}

pub fn atof(s: &str) -> f64 {
    // The values passed to the tools are complete numbers; anything else is C's 0.
    s.trim().parse().unwrap_or(0.0)
}

// --- the calling thread's counters ----------------------------------------------------------------------------------

/// getrusage(RUSAGE_THREAD): minor / major page faults and voluntary / involuntary context switches.
#[cfg(target_os = "linux")]
pub fn thread_usage() -> (i64, i64, i64, i64) {
    let stat = std::fs::read_to_string("/proc/thread-self/stat").unwrap_or_default();
    // the comm field may contain spaces and parentheses: fields start after the last ')'
    let Some(pos) = stat.rfind(')') else { return (0, 0, 0, 0) };
    let f: Vec<&str> = stat[pos + 1..].split_whitespace().collect();
    let g = |i: usize| f.get(i).and_then(|x| x.parse::<i64>().ok()).unwrap_or(0);
    // field 3 is f[0]: minflt 10, majflt 12, nvcsw 42, nivcsw 43
    (g(7), g(9), g(39), g(40))
}

#[cfg(not(target_os = "linux"))]
pub fn thread_usage() -> (i64, i64, i64, i64) {
    (0, 0, 0, 0)
}

/// A per-thread hardware instruction counter (perf_event_open), -1 where it cannot be read.
pub struct InstructionCounter {
    #[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))]
    fd: i32,
}

#[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))]
mod perf {
    use std::ffi::c_void;
    use std::os::raw::{c_int, c_long, c_ulong};

    #[repr(C)]
    #[derive(Default)]
    pub struct PerfEventAttr {
        pub type_: u32,
        pub size: u32,
        pub config: u64,
        pub sample_period: u64,
        pub sample_type: u64,
        pub read_format: u64,
        /// disabled (bit 0), inherit (1), pinned (2), exclusive (3), exclude_user (4), exclude_kernel (5),
        /// exclude_hv (6), ...
        pub flags: u64,
        /// the kernel requires at least PERF_ATTR_SIZE_VER0 (64) bytes; the rest stays zero
        pub reserved: [u64; 2],
    }

    pub const PERF_TYPE_HARDWARE: u32 = 0;
    pub const PERF_COUNT_HW_INSTRUCTIONS: u64 = 1;
    pub const FLAG_DISABLED: u64 = 1 << 0;
    pub const FLAG_EXCLUDE_KERNEL: u64 = 1 << 5;
    pub const FLAG_EXCLUDE_HV: u64 = 1 << 6;
    pub const IOC_ENABLE: c_ulong = 0x2400;
    pub const IOC_DISABLE: c_ulong = 0x2401;
    pub const IOC_RESET: c_ulong = 0x2403;

    #[cfg(target_arch = "x86_64")]
    pub const SYS_PERF_EVENT_OPEN: c_long = 298;
    #[cfg(target_arch = "aarch64")]
    pub const SYS_PERF_EVENT_OPEN: c_long = 241;

    unsafe extern "C" {
        pub fn syscall(num: c_long, ...) -> c_long;
        pub fn ioctl(fd: c_int, request: c_ulong, ...) -> c_int;
        pub fn read(fd: c_int, buf: *mut c_void, count: usize) -> isize;
        pub fn close(fd: c_int) -> c_int;
    }
}

impl InstructionCounter {
    pub fn new() -> Self {
        #[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))]
        {
            use std::os::raw::{c_int, c_ulong};
            use perf::*;
            let mut attr = PerfEventAttr {
                type_: PERF_TYPE_HARDWARE,
                size: std::mem::size_of::<PerfEventAttr>() as u32,
                config: PERF_COUNT_HW_INSTRUCTIONS,
                flags: FLAG_DISABLED | FLAG_EXCLUDE_KERNEL | FLAG_EXCLUDE_HV,
                ..PerfEventAttr::default()
            };
            // SAFETY: perf_event_open only reads the (documented layout) attr; a failure leaves fd < 0.
            let fd = unsafe {
                syscall(
                    SYS_PERF_EVENT_OPEN,
                    &mut attr as *mut PerfEventAttr,
                    0 as c_int,
                    -1 as c_int,
                    -1 as c_int,
                    0 as c_ulong,
                ) as i32
            };
            return Self { fd };
        }
        #[cfg(not(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64"))))]
        {
            Self {}
        }
    }

    pub fn start(&self) {
        #[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))]
        if self.fd >= 0 {
            // SAFETY: fd is an open perf event and the request takes no argument.
            unsafe {
                perf::ioctl(self.fd, perf::IOC_RESET);
                perf::ioctl(self.fd, perf::IOC_ENABLE);
            }
        }
    }

    pub fn stop(&self) -> i64 {
        #[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))]
        {
            if self.fd >= 0 {
                let mut v: i64 = -1;
                // SAFETY: fd is an open perf event and v is a valid i64 buffer of the size read.
                let n = unsafe {
                    perf::ioctl(self.fd, perf::IOC_DISABLE);
                    perf::read(self.fd, (&mut v as *mut i64).cast(), std::mem::size_of::<i64>())
                };
                if n == std::mem::size_of::<i64>() as isize {
                    return v;
                }
            }
            return -1;
        }
        #[cfg(not(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64"))))]
        {
            -1
        }
    }
}

#[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))]
impl Drop for InstructionCounter {
    fn drop(&mut self) {
        if self.fd >= 0 {
            // SAFETY: the descriptor is ours and still open; Drop runs once.
            unsafe { perf::close(self.fd) };
        }
    }
}

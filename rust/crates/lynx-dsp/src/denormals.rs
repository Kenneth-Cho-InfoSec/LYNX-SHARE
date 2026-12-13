//! Port of `src/core/Denormals.h`.
//!
//! Enables flush-to-zero/denormals-are-zero on the thread while the object exists. Reverb
//! tails, filters and delays decay into denormal numbers, which on x86 cost tens of times
//! more per operation; zeroing them changes nothing audible.
//!
//! Difference from the C++: the x87 control word (64-bit precision, `ScopedExtendedPrecision`)
//! cannot be read or written from stable Rust (no inline asm, no intrinsic), so that part is a
//! no-op here and `control_word()` reports the default 0x037F - which is what every Linux /
//! macOS thread already runs at. The SSE control register (MXCSR: FTZ, DAZ, rounding) is
//! read and written with `std::arch` on x86 / x86-64, exactly like the C++. On other targets
//! these scopes are no-ops (the C++ has the same `#if` guard).

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
mod mxcsr {
    #[cfg(target_arch = "x86")]
    use core::arch::x86::{_mm_getcsr, _mm_setcsr};
    #[cfg(target_arch = "x86_64")]
    use core::arch::x86_64::{_mm_getcsr, _mm_setcsr};

    /// the SSE control register (unsafe only because the intrinsics are: they touch a
    /// thread-local CPU register, nothing in memory)
    pub fn get() -> u32 {
        unsafe { _mm_getcsr() }
    }

    pub fn set(v: u32) {
        unsafe { _mm_setcsr(v) }
    }
}

/// Round 190po: the x87 unit at 64-bit precision on the calling thread while the object exists.
/// The C++ only acts on Windows / MinGW; elsewhere every thread already has 0x037F. Stable Rust
/// cannot touch the x87 control word, so this is a no-op here (documented in the module docs).
pub struct ScopedExtendedPrecision;

impl ScopedExtendedPrecision {
    pub fn new() -> Self {
        Self
    }

    /// the calling thread's x87 control word (0x037F where LYNX uses no x87 unit)
    pub fn control_word() -> u32 {
        0x037F
    }

    pub fn leave_default() -> bool {
        false
    }
}

impl Default for ScopedExtendedPrecision {
    fn default() -> Self {
        Self::new()
    }
}

pub struct ScopedFlushDenormals {
    precision: ScopedExtendedPrecision,
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    saved: u32,
}

impl ScopedFlushDenormals {
    pub fn new() -> Self {
        let precision = ScopedExtendedPrecision::new();
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        {
            let saved = mxcsr::get();
            mxcsr::set(saved | 0x8040); // FTZ (bit 15) + DAZ (bit 6)
            Self { precision, saved }
        }
        #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
        {
            let _ = &precision;
            Self { precision }
        }
    }
}

impl Default for ScopedFlushDenormals {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for ScopedFlushDenormals {
    fn drop(&mut self) {
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        mxcsr::set(self.saved);
        let _ = &self.precision;
    }
}

/// Keeps this thread's floating-point mode (MXCSR) across foreign code - a hosted plugin's
/// process call. Restores only when the mode changed (`ldmxcsr` is not free).
pub struct KeepFloatMode {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    csr: u32,
}

impl KeepFloatMode {
    pub fn new() -> Self {
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        {
            Self { csr: mxcsr::get() }
        }
        #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
        {
            Self {}
        }
    }
}

impl Default for KeepFloatMode {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for KeepFloatMode {
    fn drop(&mut self) {
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        if mxcsr::get() != self.csr {
            mxcsr::set(self.csr);
        }
    }
}

/// A thread's floating-point mode, to give it to helper threads: work split over threads then
/// rounds and flushes exactly like it would on the thread that asked for it.
#[derive(Clone, Copy, Debug, Default)]
pub struct FloatMode {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    csr: u32,
}

impl FloatMode {
    pub fn current() -> Self {
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        {
            Self { csr: mxcsr::get() }
        }
        #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
        {
            Self {}
        }
    }

    pub fn apply_here(&self) {
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        mxcsr::set(self.csr);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flush_denormals_sets_and_restores_the_mode() {
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        {
            let before = mxcsr::get();
            {
                let _scope = ScopedFlushDenormals::new();
                let during = mxcsr::get();
                assert_eq!(during & 0x8040, 0x8040);
            }
            assert_eq!(mxcsr::get(), before);
        }
    }

    #[test]
    fn keep_float_mode_restores_what_foreign_code_changed() {
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        {
            let before = mxcsr::get();
            {
                let _keep = KeepFloatMode::new();
                mxcsr::set(before | 0x8040); // "a plugin" turns FTZ on
            }
            assert_eq!(mxcsr::get(), before);
        }
    }

    #[test]
    fn float_mode_round_trips() {
        let mode = FloatMode::current();
        mode.apply_here();
        let again = FloatMode::current();
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        assert_eq!(mode.csr, again.csr);
        #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
        let _ = again;
    }

    #[test]
    fn extended_precision_reports_the_default() {
        assert_eq!(ScopedExtendedPrecision::control_word(), 0x037F);
        let _s = ScopedExtendedPrecision::new();
    }
}

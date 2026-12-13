//! SSE mode for the duration of a render (shared by the engines that run in the plug-ins' own
//! MXCSR mode).

#[cfg(target_arch = "x86_64")]
pub(crate) struct CsrMode {
    saved: u32,
}

#[cfg(target_arch = "x86_64")]
impl CsrMode {
    #[allow(deprecated)]
    pub(crate) fn new(bits: u32) -> Self {
        use std::arch::x86_64::*;
        unsafe {
            let saved = _mm_getcsr();
            _mm_setcsr((saved & !0x6000) | bits);
            Self { saved }
        }
    }
}

#[cfg(target_arch = "x86_64")]
impl Drop for CsrMode {
    #[allow(deprecated)]
    fn drop(&mut self) {
        use std::arch::x86_64::*;
        unsafe { _mm_setcsr(self.saved) }
    }
}

#[cfg(not(target_arch = "x86_64"))]
pub(crate) struct CsrMode;

#[cfg(not(target_arch = "x86_64"))]
impl CsrMode {
    pub(crate) fn new(_bits: u32) -> Self {
        Self
    }
}

/// float square root as one SSE instruction, rounded in the current mode
#[cfg(target_arch = "x86_64")]
pub(crate) fn sqrt_f(v: f32) -> f32 {
    use std::arch::x86_64::*;
    unsafe { _mm_cvtss_f32(_mm_sqrt_ss(_mm_set_ss(v))) }
}

#[cfg(not(target_arch = "x86_64"))]
pub(crate) fn sqrt_f(v: f32) -> f32 {
    v.sqrt()
}

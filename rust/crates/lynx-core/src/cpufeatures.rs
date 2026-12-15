//! Runtime CPU dispatch level (round 190kz, codegen): what the CPU and the OS support
//! (CPUID, and XGETBV for the AVX register state), capped by the environment variable
//! `LYNX_CPU=sse2|sse4|avx|avx2` (tests and benchmarks hash both paths on one machine).
//! `set_level_for_test` caps it from code (tests); it never raises it above the hardware.
//!
//! Port of `core/CpuFeatures.h`. The C++ reads CPUID directly; Rust's
//! `is_x86_feature_detected!` is the same software/OS feature detection (for AVX it also
//! checks OSXSAVE and the XCR0 register state, as the C++ leaf-1 checks do).

use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::OnceLock;

pub const BASELINE: i32 = 0; // not x86, or no dispatch: the portable code only
pub const SSE2: i32 = 1;
pub const SSE41: i32 = 2;
pub const AVX: i32 = 3;
pub const AVX2: i32 = 4;

/// What the hardware and the OS support (no environment cap).
pub fn detect_level() -> i32 {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    {
        let mut level = SSE2;
        if !std::is_x86_feature_detected!("sse4.1") {
            return level;
        }
        level = SSE41;
        if !std::is_x86_feature_detected!("avx") {
            return level;
        }
        level = AVX;
        if std::is_x86_feature_detected!("avx2") {
            level = AVX2;
        }
        return level;
    }
    #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
    {
        BASELINE
    }
}

/// The cap `LYNX_CPU` sets, parsed: unset or unknown is no cap (AVX2, the top level);
/// "baseline" / "scalar" is no dispatched path at all.
pub fn environment_cap_for(value: Option<&str>) -> i32 {
    match value {
        None => AVX2,
        Some(v) if v.is_empty() => AVX2,
        Some("baseline") | Some("scalar") => BASELINE,
        Some("sse2") => SSE2,
        Some("sse4") | Some("sse41") => SSE41,
        Some("avx") => AVX,
        Some(_) => AVX2,
    }
}

/// The cap `LYNX_CPU` sets on this process.
pub fn environment_cap() -> i32 {
    environment_cap_for(std::env::var("LYNX_CPU").ok().as_deref())
}

static LEVEL_SLOT: AtomicI32 = AtomicI32::new(-1);

fn hardware_slot() -> &'static OnceLock<i32> {
    static HW: OnceLock<i32> = OnceLock::new();
    &HW
}

/// The hardware level, detected once.
pub fn hardware_level() -> i32 {
    *hardware_slot().get_or_init(detect_level)
}

/// The level the dispatched loops use: the hardware level capped by `LYNX_CPU`, computed once
/// (unless a test resets it).
pub fn level() -> i32 {
    let mut v = LEVEL_SLOT.load(Ordering::Relaxed);
    if v < 0 {
        let hw = hardware_level();
        let cap = environment_cap();
        v = hw.min(cap);
        LEVEL_SLOT.store(v, Ordering::Relaxed);
    }
    v
}

pub fn has_sse41() -> bool {
    level() >= SSE41
}

pub fn has_avx() -> bool {
    level() >= AVX
}

pub fn has_avx2() -> bool {
    level() >= AVX2
}

/// Tests: run the dispatched loops at most at `cap` (never above the hardware); -1 = back to
/// the hardware / `LYNX_CPU`.
pub fn set_level_for_test(cap: i32) {
    LEVEL_SLOT.store(-1, Ordering::Relaxed);
    if cap < 0 {
        return;
    }
    let v = level();
    LEVEL_SLOT.store(cap.min(v), Ordering::Relaxed);
}

pub fn level_name(level: i32) -> &'static str {
    match level {
        SSE2 => "sse2",
        SSE41 => "sse4.1",
        AVX => "avx",
        AVX2 => "avx2",
        _ => "baseline",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Codegen190kzTests.inc: level() <= hw, and the names.
    #[test]
    fn level_never_exceeds_hardware_and_names_match() {
        let hw = hardware_level();
        assert_eq!(hw, detect_level());
        assert!(level() <= hw);
        assert_eq!(level_name(BASELINE), "baseline");
        assert_eq!(level_name(SSE2), "sse2");
        assert_eq!(level_name(SSE41), "sse4.1");
        assert_eq!(level_name(AVX), "avx");
        assert_eq!(level_name(AVX2), "avx2");
        assert_eq!(level_name(-1), "baseline");
        assert_eq!(level_name(99), "baseline");
        // the predicates agree with the level they read
        assert_eq!(has_sse41(), level() >= SSE41);
        assert_eq!(has_avx(), level() >= AVX);
        assert_eq!(has_avx2(), level() >= AVX2);
        // (in this same test, so the process-wide level slot is never raced)
        set_level_for_test(SSE2);
        if hw >= SSE2 {
            assert_eq!(level(), SSE2);
        } else {
            assert_eq!(level(), hw);
        }
        // a cap above the hardware level never raises it above the hardware
        set_level_for_test(AVX2);
        assert!(level() <= hw);
        // -1 goes back to the hardware / environment computation
        set_level_for_test(-1);
        assert_eq!(level(), hw.min(environment_cap()));
    }

    #[test]
    fn environment_cap_parsing() {
        assert_eq!(environment_cap_for(None), AVX2);
        assert_eq!(environment_cap_for(Some("")), AVX2);
        assert_eq!(environment_cap_for(Some("baseline")), BASELINE);
        assert_eq!(environment_cap_for(Some("scalar")), BASELINE);
        assert_eq!(environment_cap_for(Some("sse2")), SSE2);
        assert_eq!(environment_cap_for(Some("sse4")), SSE41);
        assert_eq!(environment_cap_for(Some("sse41")), SSE41);
        assert_eq!(environment_cap_for(Some("avx")), AVX);
        assert_eq!(environment_cap_for(Some("avx2")), AVX2);
        assert_eq!(environment_cap_for(Some("nonsense")), AVX2);
        // and on this process the cap is one of the levels, never above AVX2
        assert!((BASELINE..=AVX2).contains(&environment_cap()));
    }

}

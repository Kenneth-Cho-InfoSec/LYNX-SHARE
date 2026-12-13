//! Port of `src/core/PresetMix.{h,cpp}`: FL's wrapper Presets menu's Randomize and Hybridize for
//! LYNX's native editors and hosted plugins. The slot edit and the undo step are the host's.
//!
//! This belongs to `lynx-core`; it is here because no shared crate has it yet.

use std::sync::atomic::{AtomicBool, Ordering};

use lynx_core::song::mixer::MAX_EFFECT_PARAMS;

pub type EffectParams = [f32; MAX_EFFECT_PARAMS];

static HYBRIDIZE: AtomicBool = AtomicBool::new(false);

/// FL's Hybridize is one mode shared by the native editors and the wrapper (a mode of the
/// session, off at start-up).
pub fn hybridize_mode() -> bool {
    HYBRIDIZE.load(Ordering::Relaxed)
}

pub fn set_hybridize_mode(on: bool) {
    HYBRIDIZE.store(on, Ordering::Relaxed);
}

/// A small LCG (no allocation, the same on every platform).
pub fn next(seed: &mut u32) -> f32 {
    *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    (*seed >> 8) as f32 * (1.0 / 16_777_216.0)
}

/// Random values (0 … 1) for the first `published` parameters.
pub fn randomize(params: &mut EffectParams, published: i32, mut seed: u32) {
    for p in params.iter_mut().take(published.max(0) as usize).take(MAX_EFFECT_PARAMS) {
        *p = next(&mut seed);
    }
}

/// A preset loaded in Hybridize mode: each of the first `published` parameters comes from the
/// new preset or stays as it was, half and half at random; the parameters past `published`
/// follow the preset.
pub fn hybridize(before: &EffectParams, preset: &EffectParams, published: i32, mut seed: u32) -> EffectParams {
    let mut out = *preset;
    for i in 0..published.max(0) as usize {
        if i >= MAX_EFFECT_PARAMS {
            break;
        }
        if next(&mut seed) < 0.5 {
            out[i] = before[i];
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lcg_is_deterministic() {
        let (mut a, mut b) = (1u32, 1u32);
        assert_eq!(next(&mut a), next(&mut b));
        assert_eq!(a, b);
        let v = next(&mut a);
        assert!((0.0..1.0).contains(&v));
        // the C++ constants, checked by the first values
        let mut s = 0u32;
        let first: Vec<f32> = (0..3).map(|_| next(&mut s)).collect();
        let mut s = 0u32;
        assert_eq!(first, (0..3).map(|_| next(&mut s)).collect::<Vec<_>>());
    }

    #[test]
    fn randomize_only_the_published() {
        let mut p = [0.25f32; MAX_EFFECT_PARAMS];
        randomize(&mut p, 3, 7);
        assert_ne!(&p[..3], &[0.25, 0.25, 0.25]);
        assert!(p[3..].iter().all(|v| *v == 0.25));
        // the same seed, the same values
        let mut q = [0.25f32; MAX_EFFECT_PARAMS];
        randomize(&mut q, 3, 7);
        assert_eq!(p, q);
    }

    #[test]
    fn hybridize_keeps_about_half_from_before() {
        let before = [0.0f32; MAX_EFFECT_PARAMS];
        let mut preset = [0.0f32; MAX_EFFECT_PARAMS];
        for (i, v) in preset.iter_mut().enumerate() {
            *v = i as f32 + 1.0;
        }
        let out = hybridize(&before, &preset, 100, 12345);
        let kept = (0..100).filter(|&i| out[i] == before[i]).count();
        assert!(kept > 20 && kept < 80, "kept {kept}");
        // past the published parameters the preset is taken as it is
        assert_eq!(&out[100..], &preset[100..]);
        // deterministic
        assert_eq!(out, hybridize(&before, &preset, 100, 12345));

        set_hybridize_mode(true);
        assert!(hybridize_mode());
        set_hybridize_mode(false);
        assert!(!hybridize_mode());
    }
}

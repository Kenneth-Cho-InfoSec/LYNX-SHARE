//! FL's wrapper Presets menu (Randomize and Hybridize) for LYNX's native editors.
//! Port of `src/core/PresetMix.h`.

use std::sync::atomic::{AtomicBool, Ordering};

use lynx_core::song::MAX_EFFECT_PARAMS;

static HYBRIDIZE_MODE: AtomicBool = AtomicBool::new(false);

/// Returns whether Hybridize mode is currently enabled for the session.
pub fn hybridize_mode() -> bool {
    HYBRIDIZE_MODE.load(Ordering::Relaxed)
}

/// Sets whether Hybridize mode is enabled for the session.
pub fn set_hybridize_mode(on: bool) {
    HYBRIDIZE_MODE.store(on, Ordering::Relaxed);
}

/// Small deterministic LCG matching C++ `lynx::presetmix::next`.
pub fn next(seed: &mut u32) -> f32 {
    *seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
    ((*seed >> 8) as f64 * (1.0 / 16777216.0)) as f32
}

/// Randomizes the first `published` parameters in `[0, 1)`, leaving the rest untouched.
pub fn randomize(params: &mut [f32; MAX_EFFECT_PARAMS], published: i32, mut seed: u32) {
    let limit = published.max(0).min(MAX_EFFECT_PARAMS as i32) as usize;
    for slot in &mut params[..limit] {
        *slot = next(&mut seed);
    }
}

/// Blends `before` and `preset`: each of the first `published` parameters is taken
/// from `preset` or kept from `before` with 50% probability; parameters past `published`
/// follow `preset`.
pub fn hybridize(
    before: &[f32; MAX_EFFECT_PARAMS],
    preset: &[f32; MAX_EFFECT_PARAMS],
    published: i32,
    mut seed: u32,
) -> [f32; MAX_EFFECT_PARAMS] {
    let mut out = *preset;
    let limit = published.max(0).min(MAX_EFFECT_PARAMS as i32) as usize;
    for i in 0..limit {
        if next(&mut seed) < 0.5 {
            out[i] = before[i];
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/Details190ihTests.inc: details190ih_presets_randomize_and_hybridize
    #[test]
    fn details190ih_presets_randomize_and_hybridize() {
        let mut p = [0.25f32; MAX_EFFECT_PARAMS];
        randomize(&mut p, 10, 12345);
        let mut changed = 0;
        for &val in &p[..10] {
            assert!((0.0..1.0).contains(&val));
            if val != 0.25 {
                changed += 1;
            }
        }
        assert!(changed >= 9);
        assert_eq!(p[10], 0.25);
        assert_eq!(p[MAX_EFFECT_PARAMS - 1], 0.25);

        let mut again = [0.25f32; MAX_EFFECT_PARAMS];
        randomize(&mut again, 10, 12345);
        assert_eq!(again, p);

        let before = [0.0f32; MAX_EFFECT_PARAMS];
        let preset = [1.0f32; MAX_EFFECT_PARAMS];
        let mixed = hybridize(&before, &preset, 100, 777);
        let from_preset = mixed[..100].iter().filter(|&&v| v == 1.0).count();
        assert!(from_preset > 30 && from_preset < 70);
        assert_eq!(mixed[100], 1.0);
    }

    #[test]
    fn hybridize_mode_toggles() {
        let initial = hybridize_mode();
        set_hybridize_mode(!initial);
        assert_eq!(hybridize_mode(), !initial);
        set_hybridize_mode(initial);
        assert_eq!(hybridize_mode(), initial);
    }
}

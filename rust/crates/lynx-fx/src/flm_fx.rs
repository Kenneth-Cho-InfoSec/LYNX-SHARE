//! The pure control laws of `src/core/FlmEffects.cpp` (FL Studio Mobile's effects).
//!
//! This is the slice that needs no FLM module or effect slot: the frequency, Q and
//! integer-control laws. The module mapping and the slot engines are not ported here.

/// The EQ preset frequency law: 2^(9.25v + 5).
pub fn equalizer_hz(v: f32) -> f64 {
    (2.0f64).powf(9.25 * v as f64 + 5.0)
}

/// The Filter frequency law: 2^(10.3v + 4).
pub fn filter_hz(v: f32) -> f64 {
    (2.0f64).powf(10.3 * v as f64 + 4.0)
}

/// The Filter resonance law: 2v² + 0.8.
pub fn filter_q(v: f32) -> f64 {
    2.0 * (v as f64) * (v as f64) + 0.8
}

/// FLM's integer control: floor((hi − lo)·c + lo + 0.5) with c clamped to 0…1.
pub fn raw_control(v: f32, lo: f32, hi: f32) -> i32 {
    let c = v.clamp(0.0, 1.0);
    ((hi - lo) * c + lo + 0.5).floor() as i32
}

/// Tuned EQ's tuning note, 0 = C … 11 = B.
pub fn tuned_eq_note(v: f32) -> i32 {
    ((11.0 * v + 0.001) as i32).clamp(0, 11)
}

/// Tuned EQ's band centre: 110 Hz × 2^((note − 9)/12 + band).
pub fn tuned_eq_hz(note: i32, band: i32) -> f64 {
    110.0 * (2.0f64).powf((note - 9) as f64 / 12.0 + band as f64)
}

/// Tuned EQ's bandwidth in octaves: max(10v³ + 0.1, 0.0001).
pub fn tuned_eq_octaves(v: f32) -> f64 {
    (10.0 * v as f64 * v as f64 * v as f64 + 0.1).max(0.0001)
}

/// Lynx Tune's retune time parameter for a time in ms (clamped to 0…400).
pub fn retune_value(ms: f64) -> f32 {
    (ms.clamp(0.0, 400.0) / 400.0).sqrt() as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/FlmImport188fTests.inc flm188f_effect_laws, and PocketFx190byTests.inc for the Tuned EQ
    #[test]
    fn control_laws_match_cpp() {
        assert!((equalizer_hz(0.07) - 50.1).abs() < 0.1);
        assert!((equalizer_hz(0.2863) - 200.6).abs() < 0.2);
        assert!((filter_hz(0.0) - 16.0).abs() < 1e-9);
        assert!((filter_hz(1.0) - (2.0f64).powf(14.3)).abs() < 1e-6);
        assert!((filter_q(0.5) - 1.3).abs() < 1e-9);
        assert_eq!(raw_control(0.0187, 19.0, 3000.0), 75);
        assert_eq!(raw_control(0.16, 5.0, 221.0), 40);
        assert_eq!(raw_control(0.068, 1.0, 200.0), 15);
        assert_eq!(raw_control(0.2405, 25.0, 2000.0), 500);
        assert_eq!(raw_control(0.0, -361.0, 60.0), -361);
        assert_eq!(raw_control(2.0, 0.0, 10.0), 10);
    }

    #[test]
    fn tuned_eq_laws_match_cpp() {
        assert_eq!(tuned_eq_note(0.0), 0);
        assert_eq!(tuned_eq_note(9.0 / 11.0), 9);
        assert_eq!(tuned_eq_note(1.0), 11);
        assert_eq!(tuned_eq_note(0.5), 5);
        assert!((tuned_eq_hz(9, 0) - 110.0).abs() < 1e-9);
        assert!((tuned_eq_hz(9, 7) - 14080.0).abs() < 1e-6);
        assert!((tuned_eq_hz(0, 2) - 261.6256).abs() < 1e-3);
        assert!((tuned_eq_hz(11, 0) - 123.4708).abs() < 1e-3);
        assert!((tuned_eq_octaves(0.6) - 2.26).abs() < 1e-6);
        assert!((tuned_eq_octaves(0.0) - 0.1).abs() < 1e-9);
        assert!((tuned_eq_octaves(1.0) - 10.1).abs() < 1e-6);
        assert!((tuned_eq_octaves(-1.0) - 0.0001).abs() < 1e-9);
    }

    #[test]
    fn retune_law() {
        assert_eq!(retune_value(0.0), 0.0);
        assert_eq!(retune_value(400.0), 1.0);
        assert_eq!(retune_value(1000.0), 1.0);
        assert!((retune_value(100.0) - 0.5).abs() < 1e-6);
    }
}

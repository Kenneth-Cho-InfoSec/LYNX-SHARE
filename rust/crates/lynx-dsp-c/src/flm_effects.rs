//! Port of `src/core/FlmEffects.{h,cpp}`, the pure law slice: FL Studio Mobile's band design
//! helpers (bandwidth in octaves → Q / shelf slope), the Tuned EQ note / frequency / bandwidth
//! laws, the Equalizer / Filter frequency and Q laws, the raw-control rounding and the retune
//! time value.
//!
//! Documented boundary: the module → `EffectSlot` mapping (`map` / `automate`) needs FLM's
//! `Module` plus LYNX Tune's parameter indices, and is not ported here. Nothing here is a stub.

pub const DESIGN_RATE: f64 = 48000.0;
const PI: f64 = 3.141592653589793;
const HALF_LN2: f64 = 0.34657359027997264; // ln 2 / 2: the cookbook's bandwidth term

/// A cookbook band's bandwidth in octaves at normalised frequency `w` (radians per sample).
pub fn bandwidth_term(octaves: f64, w: f64) -> f64 {
    let s = w.sin();
    if s > 1e-12 {
        (HALF_LN2 * octaves * w / s).sinh()
    } else {
        (HALF_LN2 * octaves).sinh()
    }
}

/// The Q of a peak band with `octaves` of bandwidth at `w`.
pub fn peak_q(octaves: f64, w: f64) -> f64 {
    1.0 / (2.0 * bandwidth_term(octaves, w).max(1e-9))
}

/// The shelf slope `S` that gives the same alpha for a shelf of linear amplitude `a`.
pub fn shelf_slope(octaves: f64, w: f64, a: f64) -> f64 {
    let t = 2.0 * bandwidth_term(octaves, w);
    let inverse = 1.0 + (t * t - 2.0) / (a + 1.0 / a);
    if inverse > 1e-9 {
        1.0 / inverse
    } else {
        1e9
    }
}

/// Tuned EQ's tuning note (0 = C … 9 = A … 11 = B).
pub fn tuned_eq_note(v: f32) -> i32 {
    ((11.0 * v + 0.001) as i32).clamp(0, 11)
}

/// Tuned EQ's band centre: 110 Hz × the note, an octave per band.
pub fn tuned_eq_hz(note: i32, band: i32) -> f64 {
    110.0 * 2.0f64.powf((note - 9) as f64 / 12.0 + band as f64)
}

/// Tuned EQ's bandwidth in octaves: `10v³ + 0.1`.
pub fn tuned_eq_octaves(v: f32) -> f64 {
    (10.0 * (v as f64) * (v as f64) * (v as f64) + 0.1).max(0.0001)
}

/// Equalizer's frequency law.
pub fn equalizer_hz(v: f32) -> f64 {
    2.0f64.powf(9.25 * v as f64 + 5.0)
}

/// Filter's frequency law.
pub fn filter_hz(v: f32) -> f64 {
    2.0f64.powf(10.3 * v as f64 + 4.0)
}

/// Filter's Q law.
pub fn filter_q(v: f32) -> f64 {
    2.0 * v as f64 * v as f64 + 0.8
}

/// FLM's raw-control rounding: `floor((hi − lo)·clamp(v) + lo + 0.5)`.
pub fn raw_control(v: f32, lo: f32, hi: f32) -> i32 {
    let c = v.clamp(0.0, 1.0);
    ((hi - lo) * c + lo + 0.5).floor() as i32
}

/// A retune time (ms) as LYNX Tune's 0..1 value (`400·v²` ms).
pub fn retune_value(ms: f64) -> f32 {
    (ms.clamp(0.0, 400.0) / 400.0).sqrt() as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    // Values printed by the C++ laws (g++ -O2 -std=c++20), design rate 48000.
    fn close(a: f64, b: f64) {
        assert!((a - b).abs() <= 1e-12 * b.abs().max(1.0), "{a} vs {b}");
    }

    #[test]
    fn band_design_helpers_match_cpp() {
        let w = 2.0 * PI * 1000.0 / DESIGN_RATE;
        let a = 10.0f64.powf(6.0 / 40.0);
        close(bandwidth_term(0.6, w), 0.21005399065157682);
        close(bandwidth_term(0.6, 0.0), 0.20944600849434039);
        close(peak_q(0.6, w), 2.38034039938506);
        close(shelf_slope(0.6, w, a), 7.1402985041395493);
    }

    #[test]
    fn tuned_eq_laws_match_cpp() {
        assert_eq!(tuned_eq_note(0.0), 0);
        assert_eq!(tuned_eq_note(0.25), 2);
        assert_eq!(tuned_eq_note(0.5), 5);
        assert_eq!(tuned_eq_note(0.75), 8);
        assert_eq!(tuned_eq_note(1.0), 11);
        for (v, octaves) in [(0.0, 0.1), (0.25, 0.25624999999999998), (0.5, 1.35), (0.75, 4.31875), (1.0, 10.1)] {
            close(tuned_eq_octaves(v), octaves);
        }
        close(tuned_eq_hz(9, 0), 110.0);
        close(tuned_eq_hz(0, 7), 8372.0180896191559);
    }

    #[test]
    fn equalizer_filter_and_control_laws_match_cpp() {
        for (v, eq, flt, q) in [
            (0.0, 32.0, 16.0, 0.8),
            (0.25, 158.95779994540595, 95.339357639852963, 0.925),
            (0.5, 789.61194260886566, 568.09956969873679, 1.3),
            (0.75, 3922.3430377413579, 3385.1405031596546, 1.925),
            (1.0, 19483.969372204581, 20171.07006824312, 2.8),
        ] {
            close(equalizer_hz(v), eq);
            close(filter_hz(v), flt);
            close(filter_q(v), q);
        }
        assert_eq!(raw_control(0.3, 0.0, 10.0), 3);
        assert_eq!(raw_control(0.3, -361.0, 60.0), -235);
        assert_eq!(raw_control(2.0, 1.0, 200.0), 200);
        assert_eq!(raw_control(-1.0, 1.0, 200.0), 1);
        assert_eq!(retune_value(100.0), 0.5);
        assert_eq!(retune_value(400.0), 1.0);
        assert_eq!(retune_value(1000.0), 1.0);
        assert_eq!(retune_value(-5.0), 0.0);
    }
}

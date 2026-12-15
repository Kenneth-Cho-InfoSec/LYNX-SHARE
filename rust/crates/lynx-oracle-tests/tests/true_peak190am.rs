//! Translation of `extras190am_true_peak_clears_to_silence` from `tests/TruePeak190amTests.inc`,
//! against the public `TruePeak` API. The C++ `push (x)` carries the default `above = 0.0`, passed
//! explicitly here. Skipped: nothing else in that file (its one case is translated whole).

use lynx_dsp::loudness::TruePeak;

#[test]
fn extras190am_true_peak_clears_to_silence() {
    let mut tp = TruePeak::new();
    let mut seed: u32 = 190;
    let mut loud = 0.0f64;
    for _ in 0..2000 {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        loud = loud.max(tp.push(((seed >> 8) as f64 / 8388608.0 - 1.0) * 0.9, 0.0));
    }
    assert!(loud > 0.5, "{loud}");
    tp.clear();
    let mut quiet = 0.0f64;
    for _ in 0..500 {
        quiet = quiet.max(tp.push(0.0, 0.0));
    }
    assert!(quiet < 1e-6, "{quiet}");
}

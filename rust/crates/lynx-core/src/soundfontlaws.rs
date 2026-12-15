//! SoundFont 2 / 3 laws used when a preset becomes a DirectWave program (round 190sx, issue
//! #149). Port of the exposed helpers of `core/SoundFontProgram.{h,cpp}` (the preset reader
//! itself needs the sampler import model of another crate).

// Timecents to seconds (SF2's -1200 = 1 s... here the plain 2^(tc / 1200) law).
pub fn seconds_of_timecents(timecents: f64) -> f64 {
    2.0f64.powf(timecents / 1200.0)
}

// SF2 cut-off (absolute cents, 8.176 Hz · 2^(c / 1200)) in Hz.
pub fn hertz_of_cents(cents: f64) -> f64 {
    8.176 * 2.0f64.powf(cents / 1200.0)
}

// SF2 filter Q (centibels of resonance peak) → DirectWave's resonance value (its two cascaded
// biquads at Q = 0.7071 / (1.01 − v) peak about twice the dB of one).
pub fn resonance_value(centibels: f64) -> f64 {
    // DirectWave runs two biquads in series: each takes half the peak's dB. A 2-pole low-pass of
    // quality Q peaks at Q / √(1 − 1/(4Q²)) (Q > 0.7071): for a peak L, Q² = (L² + √(L⁴ − L²)) / 2
    let l = 10.0f64.powf(centibels.clamp(0.0, 960.0) / 10.0 / 40.0);
    let q = ((l * l + (l * l * l * l - l * l).max(0.0).sqrt()) / 2.0).sqrt();
    (1.01 - 0.70710677 / q.max(0.70710677)).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    // formats190sx_soundfont_laws
    #[test]
    fn soundfont_laws() {
        assert!((hertz_of_cents(6900.0) - 440.0).abs() < 0.1);
        assert!((seconds_of_timecents(-1200.0) - 0.5).abs() < 1e-12);
        assert!(resonance_value(0.0) < 0.011 && resonance_value(960.0) > 0.97 && resonance_value(120.0) > resonance_value(60.0));
    }
}

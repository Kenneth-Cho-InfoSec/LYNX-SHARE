//! Output protection of the Master (device output and export). Up to round 159 this was a soft clipper that bent
//! everything above 0.9 (−0.9 dBFS) with a tanh: a mastered mix peaking at −0.3 dBFS lost 0.07 dB on every peak and
//! gained odd harmonics (THD 0.29 % on a −0.3 dBFS sine, 0.65 % at −0.1 dBFS; REA_rodada160 §3). FL leaves the mix
//! untouched up to full scale; LYNX now does the same: samples within ±1 pass bit-exact, overs are clamped to ±1
//! (what the driver or the integer file format would do anyway) and NaN/inf become silence.
//!
//! Port of `core/SoftClip.h`. The previous soft clip is kept for reference/measurements only."""

/// Clamp overs to ±1 in place; NaN becomes silence, ±inf becomes ±1 (the C++ `copysign` arm).
pub fn clip_overs(samples: &mut [f32]) {
    for x in samples.iter_mut() {
        // `!(abs <= 1)` also catches NaN, exactly as in the C++
        if !(x.abs() <= 1.0) {
            *x = if x.is_nan() { 0.0 } else { x.signum() };
        }
    }
}

/// The previous soft clip, kept for reference/measurements only.
pub fn legacy_soft_clip(samples: &mut [f32]) {
    const KNEE: f32 = 0.9;
    const HEADROOM: f32 = 1.0 - KNEE;
    for x in samples.iter_mut() {
        let a = x.abs();
        if a > KNEE {
            *x = (KNEE + HEADROOM * ((a - KNEE) / HEADROOM).tanh()).copysign(*x);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // output_protection_is_transparent_up_to_full_scale (tests.cpp, round 160)
    #[test]
    fn transparent_up_to_full_scale() {
        let mut s = [0.5f32, -0.89, 1.5, -3.0, 0.95, 0.999, f32::NAN, -1.0];
        clip_overs(&mut s);
        assert_eq!(s[0], 0.5);
        assert_eq!(s[1], -0.89);
        assert_eq!(s[4], 0.95);
        assert_eq!(s[5], 0.999);
        assert_eq!(s[7], -1.0);
        assert_eq!(s[2], 1.0);
        assert_eq!(s[3], -1.0);
        assert_eq!(s[6], 0.0);
    }

    #[test]
    fn infinities_clamp_and_the_band_below_one_is_bit_exact() {
        let mut s = [f32::INFINITY, f32::NEG_INFINITY, 0.0, -0.0, 1.0];
        let before = s;
        clip_overs(&mut s);
        assert_eq!(s[0], 1.0);
        assert_eq!(s[1], -1.0);
        assert_eq!(s[2], before[2]);
        assert_eq!(s[3].to_bits(), before[3].to_bits()); // −0.0 untouched
        assert_eq!(s[4], 1.0);
    }

    // q160_master_protection_distortion_before_and_after (Quality160Tests.inc):
    // a mastered mix peaking at −0.3 dBFS: clip_overs is bit-exact, the legacy curve audibly changed it.
    #[test]
    fn mastered_mix_bit_exact_but_legacy_bends_it() {
        let amp = 10f64.powf(-0.3 / 20.0);
        let orig: Vec<f32> = (0..44100u32)
            .map(|i| (amp * (2.0 * std::f64::consts::PI * 1000.0 * i as f64 / 44100.0).sin()) as f32)
            .collect();
        let mut b = orig.clone();
        clip_overs(&mut b);
        assert_eq!(b, orig);

        let mut legacy = orig.clone();
        legacy_soft_clip(&mut legacy);
        let (mut diff, mut refr) = (0f64, 0f64);
        for i in 0..orig.len() {
            let d = legacy[i] as f64 - orig[i] as f64;
            diff += d * d;
            refr += (orig[i] as f64) * (orig[i] as f64);
        }
        assert!(10.0 * (diff / refr).log10() > -60.0); // ≈ −48 dB, REA_rodada160
        // the legacy knee: at/below 0.9 untouched, above it bent toward 1 but never past it
        let mut v = [0.89f32, -0.9, 0.95, -0.99, 100.0];
        legacy_soft_clip(&mut v);
        assert_eq!(v[0], 0.89);
        assert_eq!(v[1], -0.9);
        assert!(v[2] > 0.9 && v[2] < 0.95);
        assert!(v[3] < -0.9 && v[3] > -0.99);
        // far over the knee the tanh saturates at ±1 (f32 tanh(991) == 1 exactly)
        assert_eq!(v[4], 1.0);
    }
}

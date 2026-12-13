//! Port of `src/core/SoftClip.h`.
//!
//! Output protection of the Master (device output and export). Up to round 159 this was
//! a soft clipper that bent everything above 0.9 (-0.9 dBFS) with a tanh; FL leaves the
//! mix untouched up to full scale and LYNX now does the same: samples within ±1 pass
//! bit-exact, overs are clamped to ±1 and NaN/inf become silence.

pub fn clip_overs(samples: &mut [f32]) {
    for x in samples.iter_mut() {
        let v = *x;
        if !(v.abs() <= 1.0) {
            // also catches NaN
            *x = if v.is_nan() { 0.0 } else { 1.0f32.copysign(v) };
        }
    }
}

/// The previous soft clip, kept for reference/measurements only.
pub fn legacy_soft_clip(samples: &mut [f32]) {
    const KNEE: f32 = 0.9;
    const HEADROOM: f32 = 1.0 - KNEE;

    for x in samples.iter_mut() {
        let v = *x;
        let a = v.abs();
        if a > KNEE {
            *x = (KNEE + HEADROOM * ((a - KNEE) / HEADROOM).tanh()).copysign(v);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn in_range_passes_bit_exact() {
        let mut s = [0.5f32, -0.25, 0.999, -1.0, 1.0, 0.0];
        let orig = s;
        clip_overs(&mut s);
        assert_eq!(s, orig);
    }

    #[test]
    fn overs_clamp_and_nan_is_silence() {
        let mut s = [1.5f32, -2.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY];
        clip_overs(&mut s);
        assert_eq!([s[0], s[1]], [1.0, -1.0]);
        assert_eq!(s[2], 0.0);
        assert_eq!([s[3], s[4]], [1.0, -1.0]);
    }

    #[test]
    fn legacy_clip_is_continuous_at_the_knee() {
        let mut a = [0.9f32];
        let mut b = [0.9f32 + 1e-6];
        legacy_soft_clip(&mut a);
        legacy_soft_clip(&mut b);
        assert_eq!(a[0], 0.9);
        assert!((b[0] - 0.9).abs() < 1e-5);
        let mut big = [10.0f32];
        legacy_soft_clip(&mut big);
        assert!(big[0] > 0.9 && big[0] <= 1.0);
    }
}

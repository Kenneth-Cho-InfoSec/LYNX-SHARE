//! Round 190lf: the Limiter's L2 law (docs/analise/REA_rodada190lf.md §2) and round 190mg's
//! IDR output requantizer, as the numbers LYNX fitted. Port of the constants of `core/LimiterLaw.h`;
//! the limiter engine itself is another crate.

pub const LAW_PARAM: usize = 3; // hidden: 0 = classic, L2_LAW_VALUE = the L2 law
pub const ARC_PARAM: usize = 4; // hidden, L2 law only: >= 0.5 = the programme-dependent release
pub const TRIM_PARAM: usize = 5; // hidden, L2 law only: v × 24 dB taken off the Gain knob
pub const L2_LAW_VALUE: f32 = 1.0 / 16.0;

pub fn is_l2(v: f32) -> bool {
    v >= 0.5 / 16.0
}

// structure at 48 kHz (scaled with the rate): window = latency = 64 samples, the smoothing = two moving
// averages of 27 and 38 samples (window = 27 + 38 − 1)
pub const WINDOW_AT_48K: i32 = 64;
pub const BOX_A_AT_48K: i32 = 27;
pub const BOX_B_AT_48K: i32 = 38;
// the make-up is min (ceiling, 0.999) / threshold
pub const CEILING_MAX: f64 = 0.999;
// manual release: the Release time is the 90 % recovery of the linear gain (time constant = ms / ln 10)
pub const MANUAL_TIME_SCALE: f64 = 0.43429448190325176;
// ARC: a follower of the window's minimum and the release rate of the gain d
pub const ARC_FOLLOW_ATTACK_S: f64 = 0.10743;
pub const ARC_FOLLOW_RELEASE_S: f64 = 0.21765;
pub const ARC_LAW: [f64; 6] = [9.3181, 9.6655, 6.9906, -6.9001, 0.9427, -1.2230];
pub const ARC_DEPTH_FLOOR: f64 = -2.7631021115928547; // ln (10^(−24/20))
// IDR: the output requantizer's hidden parameters
pub const DITHER_BITS_PARAM: usize = 6;
pub const DITHER_TYPE_PARAM: usize = 7;
pub const DITHER_SHAPE_PARAM: usize = 8;
pub const DITHER_TAPS: usize = 48;

#[cfg(test)]
mod tests {
    use super::*;

    // parity190lf_limiter_l2_law_is_hidden_and_off_for_new_and_old_limiters (the pure lines)
    #[test]
    fn l2_law_is_hidden_and_off_by_default() {
        assert_eq!(LAW_PARAM, 3); // hidden: no control, no string
        assert!(!is_l2(0.0)); // a new (and every old) limiter
        assert!(is_l2(L2_LAW_VALUE));
        // the structure's numbers: the smoothing boxes make the window
        assert_eq!(WINDOW_AT_48K, BOX_A_AT_48K + BOX_B_AT_48K - 1);
        assert!((ARC_DEPTH_FLOOR - (10f64.powf(-24.0 / 20.0)).ln()).abs() < 1e-15);
        assert_eq!(ARC_LAW.len(), 6);
    }
}

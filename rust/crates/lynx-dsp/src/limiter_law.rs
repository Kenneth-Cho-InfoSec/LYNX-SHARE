//! Port of `src/core/LimiterLaw.h`.
//!
//! Round 190lf: the Limiter's L2 law (docs/analise/REA_rodada190lf.md §2). The REA of the Waves L2 DSP showed its
//! structure (a look-ahead brickwall: the gain each sample needs, a running minimum over the look-ahead window, a
//! slower follower of that minimum, a release stage whose speed follows the depth and the follower — ARC — and a
//! trapezoid smoothing of the gain over the window); every number below is LYNX's own, fitted on our black-box renders
//! of the Waves demo (cap/l2d probes: gain trajectories after bursts of 5 ms … 4 s at 3 … 20 dB of reduction).
//! The law sits behind a hidden parameter: 0 = the classic Limiter, exactly as every project saved before has it.

/// hidden: 0 = classic, [`L2_LAW_VALUE`] = the L2 law
pub const LAW_PARAM: i32 = 3;
/// hidden, L2 law only: >= 0.5 = the programme-dependent release (else the Release knob)
pub const ARC_PARAM: i32 = 4;
/// hidden, L2 law only: v × 24 dB taken off the Gain knob (L2 thresholds above the ceiling)
pub const TRIM_PARAM: i32 = 5;
pub const L2_LAW_VALUE: f32 = 1.0 / 16.0;

#[inline]
pub fn is_l2(v: f32) -> bool {
    v >= 0.5 / 16.0
}

// structure at 48 kHz (scaled with the rate): window = latency = 64 samples, the smoothing = two moving averages of 27
// and 38 samples (window = 27 + 38 − 1, so the smoothed gain reaches the needed one when the peak comes out)
pub const WINDOW_AT_48K: i32 = 64;
pub const BOX_A_AT_48K: i32 = 27;
pub const BOX_B_AT_48K: i32 = 38;
/// the make-up is min (ceiling, 0.999) / threshold (at Ceiling 0 dB the small-signal gain is 0.0087 dB below the threshold's)
pub const CEILING_MAX: f64 = 0.999;
/// manual release: the Release time is the 90 % recovery of the linear gain (time constant = ms / ln 10)
pub const MANUAL_TIME_SCALE: f64 = 0.434_294_481_903_251_76;

/// ARC: a follower of the window's minimum (attack / release time constants, linear gain) and the release rate of the
/// gain d (per second) exp (q0 + q1 u + q2 v + q3 u v + q4 u² + q5 v²), u = ln d (clamped at −24 dB), v = (follower − d)
/// / follower: fast after short peaks (the follower stayed high), slow after sustained limiting (lab/fitarc.py on 8
/// probes: 0.061 dB rms over every sample after the 1.5 s lead; the scored refcap182 programme was not used)
pub const ARC_FOLLOW_ATTACK_S: f64 = 0.10743;
pub const ARC_FOLLOW_RELEASE_S: f64 = 0.21765;
pub const ARC_LAW: [f64; 6] = [9.3181, 9.6655, 6.9906, -6.9001, 0.9427, -1.2230];
/// ln (10^(−24/20))
pub const ARC_DEPTH_FLOOR: f64 = -2.763_102_111_592_854_7;

// Round 190mg: IDR, the L2's output requantizer (docs/analise/REA_rodada190mg_dyn.md §2), as LYNX measured it on the demo:
// the output rounded to the Quantize word length (24 / 22 / 20 / 18 / 16 bits) through an error-feedback noise shaper
// (none, moderate, normal, ultra: our minimum-phase fits of the measured noise spectra, below) with, at Type 1, a
// triangular (TPDF) random dither of ±1 LSB — the white error of every Type 1 render is 0.250 LSB² (TPDF 1/6 + the
// rounding's 1/12); with no shaping, digital silence stays silent. The other two dither settings add no random dither
// (the error follows the signal, as the reference's does: measured, the exact sequence is not modelled). Hidden, L2
// law only, all 0 = no requantizer (every project before): [6] bits / 32, [7] (dither setting + 1) / 4 (the state's
// value: 1 = Type 1), [8] (shaping + 1) / 8 (0 none … 3 ultra).
pub const DITHER_BITS_PARAM: i32 = 6;
pub const DITHER_TYPE_PARAM: i32 = 7;
pub const DITHER_SHAPE_PARAM: i32 = 8;

/// l2dither:begin (lab/gen_l2d.py: moderate: white 0.2493 LSB², shape 0.26 dB rms (0.87 max), total 1.02 LSB²; normal: white 0.2501 LSB², shape 0.24 dB rms (0.56 max), total 3.95 LSB²; ultra: white 0.2496 LSB², shape 0.56 dB rms (1.15 max), total 15.25 LSB²)
pub const DITHER_TAPS: usize = 48;
pub const DITHER_SHAPING: [[f64; DITHER_TAPS]; 3] = [
    [
        -1.347935, 0.992230, -0.116241, -0.279292, 0.316107, 0.102850, -0.157444, 0.087655, 0.132179,
        -0.068916, 0.030200, 0.079960, 0.015810, -0.028028, 0.069495, 0.022048, -0.012503, 0.035305,
        0.031419, -0.006215, 0.017981, 0.026832, 0.003705, 0.007864, 0.019372, 0.005687, 0.008052,
        0.009367, 0.011225, 0.005144, 0.008158, 0.005998, 0.006577, 0.004279, 0.009545, 0.000806,
        0.007997, 0.002974, 0.004263, 0.002318, 0.007274, 0.001397, 0.001150, 0.009072, -0.002451,
        0.002069, 0.007534, -0.001816,
    ],
    [
        -2.073634, 2.470766, -1.669353, 0.453585, 0.587751, -0.691509, 0.250813, 0.312762, -0.378049,
        0.151909, 0.192677, -0.227364, 0.094193, 0.125159, -0.126110, 0.033184, 0.116648, -0.104000,
        0.031480, 0.089975, -0.087631, 0.041953, 0.047592, -0.047160, 0.020036, 0.042958, -0.041477,
        0.025833, 0.022400, -0.022099, 0.012374, 0.024581, -0.026181, 0.020137, 0.010454, -0.012182,
        0.008645, 0.015154, -0.014002, 0.010074, 0.008983, -0.006297, 0.003760, 0.011954, -0.010215,
        0.010587, 0.000474, 0.000855,
    ],
    [
        -2.625055, 4.105793, -4.315016, 3.161046, -1.045332, -0.763382, 1.542042, -1.060474, 0.064682,
        0.747228, -0.796364, 0.299137, 0.351381, -0.614178, 0.463573, -0.055607, -0.201121, 0.197032,
        0.046870, -0.243420, 0.267176, -0.070874, -0.145313, 0.255851, -0.165816, -0.003768, 0.146967,
        -0.142302, 0.040398, 0.092127, -0.138584, 0.097787, 0.005437, -0.073265, 0.078824, -0.019211,
        -0.035018, 0.054904, -0.017167, -0.032074, 0.065334, -0.047781, 0.007240, 0.031350, -0.032114,
        0.007900, 0.026275, -0.038465,
    ],
];
// l2dither:end

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn law_selection_matches_cpp() {
        // C++: isL2(v) = v >= 0.5f / 16.0f; l2LawValue = 1.0f / 16.0f
        assert!(!is_l2(0.0));
        assert!(!is_l2(0.5 / 16.0 - 0.0001));
        assert!(is_l2(0.5 / 16.0));
        assert!(is_l2(L2_LAW_VALUE));
        assert!(is_l2(1.0));
    }

    #[test]
    fn constants_match_cpp_header() {
        assert_eq!(LAW_PARAM, 3);
        assert_eq!(ARC_PARAM, 4);
        assert_eq!(TRIM_PARAM, 5);
        assert_eq!(L2_LAW_VALUE, 1.0f32 / 16.0f32);
        assert_eq!(WINDOW_AT_48K, 64);
        assert_eq!(BOX_A_AT_48K, 27);
        assert_eq!(BOX_B_AT_48K, 38);
        // window = 27 + 38 - 1
        assert_eq!(BOX_A_AT_48K + BOX_B_AT_48K - 1, WINDOW_AT_48K);
        assert!((CEILING_MAX - 0.999).abs() < 1e-15);
        assert!((MANUAL_TIME_SCALE - 0.434_294_481_903_251_76).abs() < 1e-15);
        assert!((ARC_FOLLOW_ATTACK_S - 0.10743).abs() < 1e-15);
        assert!((ARC_FOLLOW_RELEASE_S - 0.21765).abs() < 1e-15);
        assert!((ARC_DEPTH_FLOOR - (-2.763_102_111_592_854_7)).abs() < 1e-15);
    }

    #[test]
    fn arc_law_coefficients_match_cpp() {
        let expected = [9.3181, 9.6655, 6.9906, -6.9001, 0.9427, -1.2230];
        assert_eq!(ARC_LAW.len(), expected.len());
        for (a, b) in ARC_LAW.iter().zip(expected.iter()) {
            assert!((*a - *b).abs() < 1e-15, "arc coeff mismatch: {a} vs {b}");
        }
    }

    #[test]
    fn dither_params_and_tables_match_cpp() {
        assert_eq!(DITHER_BITS_PARAM, 6);
        assert_eq!(DITHER_TYPE_PARAM, 7);
        assert_eq!(DITHER_SHAPE_PARAM, 8);
        assert_eq!(DITHER_TAPS, 48);
        assert_eq!(DITHER_SHAPING.len(), 3);
        for row in &DITHER_SHAPING {
            assert_eq!(row.len(), DITHER_TAPS);
        }
        // pin first/last of each shaping row (from C++ header)
        let first = [-1.347935, -2.073634, -2.625055];
        let last = [-0.001816, 0.000855, -0.038465];
        for i in 0..3 {
            assert!((DITHER_SHAPING[i][0] - first[i]).abs() < 1e-15);
            assert!((DITHER_SHAPING[i][DITHER_TAPS - 1] - last[i]).abs() < 1e-15);
        }
        // a middle value to catch ordering mistakes
        assert!((DITHER_SHAPING[0][10] - 0.030200).abs() < 1e-15);
        assert!((DITHER_SHAPING[1][20] - (-0.087631)).abs() < 1e-15);
        assert!((DITHER_SHAPING[2][30] - (-0.138584)).abs() < 1e-15);
    }
}

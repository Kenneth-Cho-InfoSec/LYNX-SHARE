//! The parameter laws of Crest, Sentry and Facet, ported as data from `src/core/DynamicsSuite.cpp`
//! and `src/core/FacetEq.cpp` (plus the EQ Eight Q adaptation of `src/core/AlsDevices.cpp`).
//!
//! Only the value → parameter direction is needed to map a DAWproject device onto a LYNX effect,
//! so these are the `…Value` laws (a normalised parameter from a physical value) with the
//! parameter indices they belong to. No DSP is involved.

/// Crest Compressor (`dyn::crest`).
pub mod crest {
    // indices of the Crest Param enum
    pub const STYLE: usize = 0;
    pub const THRESHOLD: usize = 1;
    pub const RATIO: usize = 2;
    pub const KNEE: usize = 3;
    pub const RANGE: usize = 4;
    pub const ATTACK: usize = 5;
    pub const RELEASE: usize = 6;
    pub const HOLD: usize = 8;
    pub const AUTO_GAIN: usize = 34;
    pub const OUTPUT: usize = 37;
    /// The voicing parameter (0 = none: the style runs).
    pub const VOICING: usize = 50;

    /// The 11 styles the style parameter has.
    pub const STYLES: usize = 11;

    fn ratio_law_value(r: f64) -> f32 {
        (r.max(1.0).ln() / 100f64.ln()).powf(1.0 / 2.2).clamp(0.0, 1.0) as f32
    }

    /// The ratio parameter of a ratio in `1..=100` (`ratioLawValue`).
    pub fn ratio_value(r: f64) -> f32 {
        ratio_law_value(r)
    }

    /// The attack parameter of a time in ms (`logValue(ms, 0.005, 250)`).
    pub fn attack_value(ms: f64) -> f32 {
        ((ms.clamp(0.005, 250.0) / 0.005).ln() / (250.0f64 / 0.005).ln()).clamp(0.0, 1.0) as f32
    }

    /// The release parameter of a time in ms (`logValue(ms, 10, 2500)`).
    pub fn release_value(ms: f64) -> f32 {
        ((ms.clamp(10.0, 2500.0) / 10.0).ln() / (2500.0f64 / 10.0).ln()).clamp(0.0, 1.0) as f32
    }

    /// The style parameter of a style index (`(int) s / (styles - 1)`, or Allround's value past the 11 styles).
    pub fn style_value(style: usize) -> f32 {
        if style < STYLES {
            style as f32 / (STYLES - 1) as f32
        } else {
            1.0f32 / (STYLES - 1) as f32
        }
    }

    /// The voicing parameter of a style index (0 for the 11 styles, else `(s - styles + 1) / (voicings - 1)`).
    pub fn voicing_value(style: usize) -> f32 {
        if style < STYLES {
            0.0
        } else {
            (style - STYLES + 1) as f32 / 3.0
        }
    }

    /// The ratio from a ratio parameter (`ratioLaw`: `exp(log(100) * v^2.2)`).
    pub fn ratio_of(v: f32) -> f64 {
        if v >= 1.0 {
            1.0e9
        } else {
            (100f64.ln() * (v.clamp(0.0, 1.0) as f64).powf(2.2)).exp()
        }
    }

    /// The time in ms from an attack parameter (`logMap`).
    pub fn attack_ms(v: f32) -> f64 {
        0.005 * (250.0f64 / 0.005).powf(v.clamp(0.0, 1.0) as f64)
    }

    /// The time in ms from a release parameter (`logMap`).
    pub fn release_ms(v: f32) -> f64 {
        10.0 * (2500.0f64 / 10.0).powf(v.clamp(0.0, 1.0) as f64)
    }

    /// A linear parameter over `lo..hi`.
    fn lin(v: f32, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * v.clamp(0.0, 1.0) as f64
    }

    pub fn threshold_db(v: f32) -> f64 {
        lin(v, -60.0, 0.0)
    }

    pub fn knee_db(v: f32) -> f64 {
        lin(v, 0.0, 72.0)
    }

    pub fn range_db(v: f32) -> f64 {
        lin(v, 0.0, 60.0)
    }

    pub fn hold_ms(v: f32) -> f64 {
        500.0 * (v as f64) * (v as f64)
    }

    /// The hold parameter of a time in ms (`sqrt(clamp(ms / 500))`).
    pub fn hold_value(ms: f64) -> f32 {
        (ms / 500.0).clamp(0.0, 1.0).sqrt() as f32
    }

    pub fn lookahead_ms(v: f32) -> f64 {
        lin(v, 0.0, 20.0)
    }

    /// The latency of the max-lookahead parameter: off, 1, 2, 5, 10, 20 ms (`pick(v, 6)`).
    pub fn max_lookahead_ms(v: f32) -> f64 {
        const MS: [f64; 6] = [0.0, 1.0, 2.0, 5.0, 10.0, 20.0];
        let k = (v.clamp(0.0, 1.0) * 5.0f32).round() as i32;
        MS[k.clamp(0, 5) as usize]
    }

    pub fn trim_db(v: f32) -> f64 {
        lin(v, -36.0, 36.0)
    }
}

/// Sentry Gate (`dyn::sentry`).
pub mod sentry {
    // indices of the Sentry Param enum
    pub const STYLE: usize = 0;
    pub const THRESHOLD: usize = 1;
    pub const RATIO: usize = 2;
    pub const RANGE: usize = 3;
    pub const ATTACK: usize = 4;
    pub const RELEASE: usize = 5;

    /// The 5 styles the style parameter has.
    pub const STYLES: usize = 5;

    /// The attack parameter (`unit((ms / 1000)^0.25)`, `AlsDevicesLot2.cpp`).
    pub fn attack_value(ms: f64) -> f32 {
        (ms / 1000.0).clamp(0.0, 1.0).powf(0.25) as f32
    }

    /// The release parameter (`unit((ms / 5000)^(1/3))`, `AlsDevicesLot2.cpp`).
    pub fn release_value(ms: f64) -> f32 {
        (ms / 5000.0).clamp(0.0, 1.0).cbrt() as f32
    }

    /// The style parameter of a style index (`(int) s / (styles - 1)`, unclamped as in C++).
    pub fn style_value(style: usize) -> f32 {
        style as f32 / (STYLES - 1) as f32
    }

    /// How far below the threshold an open gate of this style closes, in dB (`hysteresisDb`).
    pub fn hysteresis_db(style: usize) -> f64 {
        const OFFSETS: [f64; 5] = [7.9, 4.3, 0.2, 0.0, 0.0];
        OFFSETS[style]
    }

    /// The hold parameter of a time in ms (`alsdev::sentryHoldValue`: `sqrt(clamp(ms / 250))`).
    pub fn hold_value(ms: f64) -> f32 {
        (ms / 250.0).clamp(0.0, 1.0).sqrt() as f32
    }

    /// The side-chain filter parameter of a frequency in Hz (`filterValue`, log 5 … 30000).
    pub fn filter_value(hz: f64) -> f32 {
        ((hz.clamp(5.0, 30000.0) / 5.0).ln() / (30000.0f64 / 5.0).ln()).clamp(0.0, 1.0) as f32
    }

    fn lin(v: f32, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * v.clamp(0.0, 1.0) as f64
    }

    pub fn threshold_db(v: f32) -> f64 {
        lin(v, -60.0, 0.0)
    }

    /// The same ratio law as Crest's `ratioLaw` (without Crest's `ratioOf` top special case).
    pub fn ratio_of(v: f32) -> f64 {
        (100f64.ln() * (v.clamp(0.0, 1.0) as f64).powf(2.2)).exp()
    }

    pub fn range_db(v: f32) -> f64 {
        lin(v, 0.0, 100.0)
    }

    pub fn attack_ms(v: f32) -> f64 {
        1000.0 * (v.clamp(0.0, 1.0) as f64).powf(4.0)
    }

    pub fn release_ms(v: f32) -> f64 {
        5000.0 * (v.clamp(0.0, 1.0) as f64).powf(3.0)
    }

    pub fn hold_ms(v: f32) -> f64 {
        250.0 * (v as f64) * (v as f64)
    }

    pub fn knee_db(v: f32) -> f64 {
        lin(v, 0.0, 30.0)
    }

    pub fn lookahead_ms(v: f32) -> f64 {
        lin(v, 0.0, 10.0)
    }

    pub fn filter_hz(v: f32) -> f64 {
        5.0 * (30000.0f64 / 5.0).powf(v.clamp(0.0, 1.0) as f64)
    }

    pub fn up_threshold_db(v: f32) -> f64 {
        lin(v, -30.0, 0.0)
    }

    pub fn up_ratio_of(v: f32) -> f64 {
        lin(v, 1.0, 3.0)
    }
}

/// Facet EQ (`lynx::facet`).
pub mod facet {
    pub const BANDS: usize = 8;
    pub const FIELDS_PER_BAND: usize = 5;
    pub const OUTPUT_PARAM: usize = 40;
    pub const POWER_PARAM0: usize = 64;
    pub const PLACEMENT_PARAM0: usize = 72;
    /// dB/oct of each slope entry.
    pub const SLOPES: [i32; 9] = [6, 12, 18, 24, 30, 36, 48, 72, 96];

    /// The parameter of one band field: 0 shape, 1 freq, 2 gain, 3 Q, 4 slope.
    pub fn param(band: usize, field: usize) -> usize {
        band * FIELDS_PER_BAND + field
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Shape {
        Off,
        Bell,
        LowShelf,
        HighShelf,
        LowCut,
        HighCut,
        Notch,
        BandPass,
        TiltShelf,
        FlatTilt,
        AllPass,
    }

    impl Shape {
        pub fn index(self) -> i32 {
            match self {
                Shape::Off => 0,
                Shape::Bell => 1,
                Shape::LowShelf => 2,
                Shape::HighShelf => 3,
                Shape::LowCut => 4,
                Shape::HighCut => 5,
                Shape::Notch => 6,
                Shape::BandPass => 7,
                Shape::TiltShelf => 8,
                Shape::FlatTilt => 9,
                Shape::AllPass => 10,
            }
        }

        /// bell, shelves and tilts: the shapes a gain applies to.
        pub fn has_gain(self) -> bool {
            matches!(self, Shape::Bell | Shape::LowShelf | Shape::HighShelf | Shape::TiltShelf | Shape::FlatTilt)
        }
    }

    pub fn shape_value(s: Shape) -> f32 {
        match s {
            Shape::FlatTilt => 1.0 / 16.0,
            Shape::AllPass => 3.0 / 16.0,
            _ => s.index() as f32 / 8.0,
        }
    }

    pub fn hz_value(hz: f64) -> f32 {
        ((hz / 10.0).ln() / 3000f64.ln()).clamp(0.0, 1.0) as f32
    }

    /// The frequency in Hz of a frequency parameter (`10 * 3000^clamp(v)`).
    pub fn hz(v: f32) -> f64 {
        10.0 * 3000f64.powf(v.clamp(0.0, 1.0) as f64)
    }

    pub fn gain_value(db: f64) -> f32 {
        (db / 60.0 + 0.5).clamp(0.0, 1.0) as f32
    }

    /// The gain in dB of a gain parameter (`(v - 0.5) * 60`, unclamped as in C++).
    pub fn gain_db(v: f32) -> f64 {
        (v as f64 - 0.5) * 60.0
    }

    pub fn q_value(q: f64) -> f32 {
        ((q / 0.025).ln() / 1600f64.ln()).clamp(0.0, 1.0) as f32
    }

    /// The Q of a Q parameter (`0.025 * 1600^clamp(v)`).
    pub fn q(v: f32) -> f64 {
        0.025 * 1600f64.powf(v.clamp(0.0, 1.0) as f64)
    }

    /// The slope in dB/oct of a slope parameter (`slopes[clamp(lround(v * 8), 0, 8)]`).
    pub fn slope_db(v: f32) -> i32 {
        let k = (v.clamp(0.0, 1.0) * 8.0f32).round() as i32;
        SLOPES[k.clamp(0, 8) as usize]
    }

    /// The output gain in dB of an output parameter (`(v - 0.5) * 48`, unclamped as in C++).
    pub fn output_db(v: f32) -> f64 {
        (v as f64 - 0.5) * 48.0
    }

    /// The dynamic range in dB of a range parameter (`(clamp(v) - 0.5) * 60`).
    pub fn range_db(v: f32) -> f64 {
        (v.clamp(0.0, 1.0) as f64 - 0.5) * 60.0
    }

    /// The dynamic threshold in dB of a threshold parameter (`-80 + 80 * clamp(v)`).
    pub fn threshold_db(v: f32) -> f64 {
        -80.0 + 80.0 * v.clamp(0.0, 1.0) as f64
    }

    /// The dynamic attack in ms of an attack parameter (`0.25 * 200^clamp(v)`).
    pub fn attack_ms(v: f32) -> f64 {
        0.25 * 200f64.powf(v.clamp(0.0, 1.0) as f64)
    }

    /// The dynamic release in ms of a release parameter (`20 * 200^clamp(v)`).
    pub fn release_ms(v: f32) -> f64 {
        20.0 * 200f64.powf(v.clamp(0.0, 1.0) as f64)
    }

    pub fn slope_value(db: i32) -> f32 {
        for (i, &s) in SLOPES.iter().enumerate() {
            if s >= db {
                return i as f32 / 8.0;
            }
        }
        1.0
    }

    pub fn placement_value(placement: usize) -> f32 {
        placement.min(4) as f32 / 4.0
    }

    /// The dynamic range parameter (0.5 = 0 dB, ±30 dB).
    pub fn range_value(db: f64) -> f32 {
        (db / 60.0 + 0.5).clamp(0.0, 1.0) as f32
    }

    /// The dynamic threshold parameter (−80 … 0 dB).
    pub fn threshold_value(db: f64) -> f32 {
        ((db + 80.0) / 80.0).clamp(0.0, 1.0) as f32
    }

    /// EQ Eight's band mode, in the C++ order.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Eq8Mode {
        LowCut48,
        LowCut12,
        LowShelf,
        Bell,
        Notch,
        HighShelf,
        HighCut12,
        HighCut48,
    }

    /// EQ Eight's 48 dB cut section scale (`alsdev::eq8CutSectionScale`).
    pub fn eq8_cut_section_scale(live_q: f64) -> f64 {
        (1.0 + 0.2632 * (live_q.max(1.0e-3) / 0.7071).ln()).max(0.05)
    }

    /// EQ Eight's adaptive-Q multiplier (`alsdev::eq8AdaptiveQ`): `q * clamp(factor, 1, 4)^(min(|gain|, 60) - 6)`.
    pub fn eq8_adaptive_q(q: f64, gain_db: f64, factor: f64) -> f64 {
        q * factor.clamp(1.0, 4.0).powf(gain_db.abs().min(60.0) - 6.0)
    }

    /// EQ Eight's shelf cookbook Q (`alsdev::eq8ShelfCookbookQ`, a polynomial in `log(clamp(q, 0.1, 18))`).
    pub fn eq8_shelf_cookbook_q(live_q: f64) -> f64 {
        let l = live_q.clamp(0.1, 18.0).ln();
        (((((-0.000248 * l + 0.002322) * l - 0.004732) * l - 0.036516) * l + 0.410151) * l - 0.200340).exp()
    }

    /// The Q Facet takes for an EQ Eight band (`facetQUnclamped`, clamped to 0.025 … 40).
    pub fn facet_q(mode: Eq8Mode, live_q: f64, adaptive: f64) -> f64 {
        let q = live_q.max(1.0e-3);
        let v = match mode {
            Eq8Mode::Bell => std::f64::consts::SQRT_2 * q * adaptive,
            Eq8Mode::Notch | Eq8Mode::LowCut12 | Eq8Mode::HighCut12 => std::f64::consts::SQRT_2 * q,
            Eq8Mode::LowShelf | Eq8Mode::HighShelf => {
                (eq8_shelf_cookbook_q(q) * adaptive / 0.5f64.sqrt()).powf(1.0 / 0.4697)
            }
            Eq8Mode::LowCut48 | Eq8Mode::HighCut48 => eq8_cut_section_scale(q),
        };
        v.clamp(0.025, 40.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    #[test]
    fn crest_laws() {
        assert_eq!(crest::ratio_value(100.0), 1.0);
        assert!(near(crest::ratio_value(10.0) as f64, 0.5f64.powf(1.0 / 2.2)));
        assert!(near(crest::ratio_of(crest::ratio_value(4.0)), 4.0));
        assert_eq!(crest::ratio_of(1.0), 1.0e9);
        assert_eq!(crest::attack_value(0.005), 0.0);
        assert_eq!(crest::attack_value(250.0), 1.0);
        assert!(near(crest::attack_value((0.005f64 * 250.0).sqrt()) as f64, 0.5)); // log: the geometric mean
        assert_eq!(crest::release_value(10.0), 0.0);
        assert_eq!(crest::release_value(2500.0), 1.0);
        assert!(near(crest::release_ms(crest::release_value(100.0)) as f64, 100.0));
        assert_eq!(crest::style_value(0), 0.0);
        assert_eq!(crest::style_value(10), 1.0);
        assert_eq!(crest::style_value(13), 0.1); // past the styles: Allround's value
        assert_eq!(crest::voicing_value(0), 0.0);
        assert_eq!(crest::voicing_value(11), 1.0 / 3.0);
        assert_eq!(crest::voicing_value(13), 1.0);
        assert!(near(crest::hold_value(125.0) as f64, 0.5));
        assert_eq!(crest::max_lookahead_ms(0.0), 0.0);
        assert_eq!(crest::max_lookahead_ms(0.5), 5.0);
        assert_eq!(crest::max_lookahead_ms(1.0), 20.0);
    }

    #[test]
    fn sentry_laws() {
        assert_eq!(sentry::attack_value(1000.0), 1.0);
        assert_eq!(sentry::attack_value(62.5), 0.5); // (1/16)^0.25
        assert_eq!(sentry::release_value(5000.0), 1.0);
        assert_eq!(sentry::release_value(625.0), 0.5); // (1/8)^(1/3)
        assert_eq!(sentry::style_value(0), 0.0);
        assert_eq!(sentry::style_value(4), 1.0);
        assert_eq!(sentry::style_value(8), 2.0); // unclamped, as in C++
        assert_eq!(sentry::hysteresis_db(0), 7.9);
        assert_eq!(sentry::hysteresis_db(4), 0.0);
        assert!(near(sentry::hold_value(62.5) as f64, 0.5));
        assert!(near(sentry::filter_value((5.0f64 * 30000.0).sqrt()) as f64, 0.5));
    }

    #[test]
    fn facet_laws() {
        assert_eq!(facet::hz_value(10.0), 0.0);
        assert_eq!(facet::hz_value(30000.0), 1.0);
        assert!(near(facet::hz_value((10.0f64 * 30000.0).sqrt()) as f64, 0.5));
        assert_eq!(facet::gain_value(0.0), 0.5);
        assert_eq!(facet::gain_value(30.0), 1.0);
        assert_eq!(facet::gain_value(-30.0), 0.0);
        assert_eq!(facet::q_value(0.025), 0.0);
        assert_eq!(facet::q_value(40.0), 1.0);
        assert_eq!(facet::slope_value(12), 1.0 / 8.0);
        assert_eq!(facet::slope_value(96), 1.0);
        assert_eq!(facet::shape_value(facet::Shape::Bell), 1.0 / 8.0);
        assert_eq!(facet::shape_value(facet::Shape::FlatTilt), 1.0 / 16.0);
        assert!(facet::Shape::Bell.has_gain() && !facet::Shape::LowCut.has_gain());
        assert!(near(facet::facet_q(facet::Eq8Mode::Bell, 1.0, 1.0), std::f64::consts::SQRT_2));
        // a 48 dB cut's Q is the section scale
        assert!(near(facet::facet_q(facet::Eq8Mode::LowCut48, 0.7071, 1.0), 1.0));
        assert_eq!(facet::param(3, 2), 17);
        assert_eq!(facet::placement_value(0), 0.0);
        assert_eq!(facet::placement_value(4), 1.0);
        assert!(near(facet::hz(0.5), (10.0f64 * 30000.0).sqrt()));
        assert_eq!(facet::gain_db(0.5), 0.0);
        assert!(near(facet::q(0.5), 1.0)); // 0.025 * sqrt(1600)
        assert_eq!(facet::slope_db(0.0), 6);
        assert_eq!(facet::slope_db(0.5), 30);
        assert_eq!(facet::slope_db(1.0), 96);
        assert_eq!(facet::output_db(0.5), 0.0);
        assert_eq!(facet::range_db(0.5), 0.0);
        assert_eq!(facet::threshold_db(0.5), -40.0);
        assert_eq!(facet::attack_ms(0.0), 0.25);
        assert_eq!(facet::release_ms(0.0), 20.0);
        assert!(near(facet::eq8_adaptive_q(1.0, 6.0, 1.12), 1.0));
        assert_eq!(facet::shape_value(facet::Shape::AllPass), 3.0 / 16.0);
    }
}

//! The pure constants and helpers of the Master looks (`core/MasterLooks.h`).
//!
//! A look is a short chain of FL's own effects at the end of the Master insert. The chain building,
//! apply/remove/bypass and the FL export depend on effect engines and `Song` mutation that are not
//! ported here; this module keeps the portable identity and level math.

/// Look ids (the C++ `looks::Id`). `0` = none.
pub const NONE: i32 = 0;
pub const BALANCED: i32 = 1;
pub const LOUD: i32 = 2;
pub const CLARITY: i32 = 3;
pub const WARM_TAPE: i32 = 4;
pub const GENTLE: i32 = 5;
pub const PUNCHY: i32 = 6;
pub const WIDE: i32 = 7;
pub const CINEMATIC: i32 = 8;

/// Number of real looks (ids 1..=COUNT).
pub const COUNT: i32 = 8;
/// Slots a current look occupies (EQ, multiband, finisher, limiter, true-peak stage).
pub const CHAIN_SLOTS: usize = 5;
/// Slots a look applied before round 190ea occupied (no true-peak stage).
pub const LEGACY_SLOTS: usize = 4;
/// Every look's true-peak ceiling (dBTP).
pub const TRUE_CEILING_DB: f32 = -1.0;
/// The Apex slot's ceiling sits this much lower (its guard's 16x tolerance).
pub const TRUE_PEAK_MARGIN_DB: f32 = 0.05;
/// The level the looks are tuned for (LUFS).
pub const REFERENCE_LUFS: f64 = -18.0;

struct LookInfo {
    name: &'static str,
    description: &'static str,
}

// clang-format off
const TABLE: [LookInfo; COUNT as usize] = [
    LookInfo { name: "Balanced",  description: "Even and polished, a little louder" },
    LookInfo { name: "Loud",      description: "As loud as it gets, still clean" },
    LookInfo { name: "Clarity",   description: "Brighter and cleaner, less mud" },
    LookInfo { name: "Warm tape", description: "Round lows, soft highs, gentle saturation" },
    LookInfo { name: "Gentle",    description: "Light touch, keeps the dynamics" },
    LookInfo { name: "Punchy",    description: "Tight lows and strong hits" },
    LookInfo { name: "Wide",      description: "A wider stereo image" },
    LookInfo { name: "Cinematic", description: "Big, deep and open" },
];
// clang-format on

/// English name (the UI translates it). Empty for id 0 / out of range.
pub fn name(id: i32) -> &'static str {
    if (1..=COUNT).contains(&id) {
        TABLE[(id - 1) as usize].name
    } else {
        ""
    }
}

/// One short line for the tile's tooltip. Empty for id 0 / out of range.
pub fn description(id: i32) -> &'static str {
    if (1..=COUNT).contains(&id) {
        TABLE[(id - 1) as usize].description
    } else {
        ""
    }
}

/// Auto level: the input gain (dB, -18..+18) that brings a mix measured at `input_lufs`
/// (integrated, before the look) to the level the looks are tuned for. Silence (or no
/// measurement, lufs < -70) gives 0.
pub fn auto_input_gain_db(input_lufs: f64) -> f32 {
    if !input_lufs.is_finite() || input_lufs < -70.0 {
        return 0.0;
    }
    (REFERENCE_LUFS - input_lufs).clamp(-18.0, 18.0) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    // `tests/MasterLooks189kTests.inc`: the auto level and the name checks
    #[test]
    fn auto_input_gain() {
        assert_eq!(auto_input_gain_db(-24.0), 6.0);
        assert_eq!(auto_input_gain_db(-10.0), -8.0);
        assert_eq!(auto_input_gain_db(-90.0), 0.0);
        assert_eq!(auto_input_gain_db(-60.0), 18.0);
        // silence / no measurement
        assert_eq!(auto_input_gain_db(-71.0), 0.0);
        assert_eq!(auto_input_gain_db(f64::NEG_INFINITY), 0.0);
        assert_eq!(auto_input_gain_db(f64::NAN), 0.0);
        // clamped to the range
        assert_eq!(auto_input_gain_db(20.0), -18.0);
        assert_eq!(auto_input_gain_db(-50.0), 18.0);
    }

    #[test]
    fn names_and_descriptions() {
        assert_eq!(name(NONE), "");
        assert_eq!(description(NONE), "");
        assert_eq!(name(COUNT + 1), "");
        for id in 1..=COUNT {
            let n = name(id);
            let d = description(id);
            assert!(!n.is_empty(), "look {id} has no name");
            assert!(!d.is_empty(), "look {id} has no description");
        }
        assert_eq!(name(BALANCED), "Balanced");
        assert_eq!(name(CINEMATIC), "Cinematic");
        assert_eq!(name(LOUD), "Loud");
    }

    #[test]
    fn constants_match_header() {
        assert_eq!(COUNT, 8);
        assert_eq!(CHAIN_SLOTS, 5);
        assert_eq!(LEGACY_SLOTS, 4);
        assert_eq!(TRUE_CEILING_DB, -1.0);
        assert_eq!(TRUE_PEAK_MARGIN_DB, 0.05);
        assert_eq!(REFERENCE_LUFS, -18.0);
    }
}

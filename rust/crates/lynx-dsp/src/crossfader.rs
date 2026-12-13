//! Port of `src/core/Crossfader.h` (and its `CrossfaderCurves.inc` table).
//!
//! Live's crossfader (round 190kc, the Clip-launch layout). What Live 12's manual says:
//!   - each track has two Crossfade Assign buttons, A and B; with neither on the crossfader does
//!     not touch the track;
//!   - the crossfader "merely influences the signal volume at each track's gain stage" (a VCA:
//!     routing is unchanged);
//!   - seven curves, chosen in the crossfader's context menu: Dipped, Intermediate, Constant
//!     Power, Slow Fade, Slow Cut, Fast Cut, Transition (the menu's order = 0..6; default 2);
//!   - the crossfader can be MIDI-mapped; its left, centre and right positions are separately
//!     mappable.
//! The gains: a track assigned to A hears the crossfader through t = (1 - x) / 2 of its own side
//! (1 at the far left, 0 at the far right), one on B through t = (1 + x) / 2; each curve maps t to
//! a gain (measured from Live 12.4's renders).

use crate::crossfader_tables::{CROSSFADER_TABLE, CROSSFADER_TABLE_SIZE};

pub const CURVE_COUNT: usize = 7;
pub const DEFAULT_CURVE: usize = 2; // Constant Power (Live's default set)

/// `CrossfadeAssign` of `Song.h`: which side of the crossfader a track follows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CrossfadeAssign {
    A,
    #[default]
    None,
    B,
}

pub fn curve_name(curve: usize) -> &'static str {
    const NAMES: [&str; CURVE_COUNT] = ["Dipped", "Intermediate", "Constant Power", "Slow Fade", "Slow Cut", "Fast Cut", "Transition"];
    if curve < CURVE_COUNT { NAMES[curve] } else { NAMES[DEFAULT_CURVE] }
}

/// The part of the crossfader's travel a track hears: 1 = all of it (its own side), 0 = none.
pub fn fraction_for(side: CrossfadeAssign, position: f32) -> f32 {
    let position = position.clamp(-1.0, 1.0);
    match side {
        CrossfadeAssign::A => (1.0 - position) * 0.5,
        _ => (1.0 + position) * 0.5,
    }
}

/// The gain of curve `curve` at fraction t (0..1); 1 = unattenuated: Live's measured table,
/// linear between its 257 points.
pub fn curve_gain(curve: usize, t: f32) -> f32 {
    let curve = if curve >= CURVE_COUNT { DEFAULT_CURVE } else { curve };
    let t = t.clamp(0.0, 1.0) * (CROSSFADER_TABLE_SIZE as f32 - 1.0);
    let i = (t as usize).min(CROSSFADER_TABLE_SIZE - 2);
    let f = t - i as f32;
    let row = &CROSSFADER_TABLE[curve];
    row[i] + (row[i + 1] - row[i]) * f
}

/// The gain the crossfader gives an insert with assignment `side` at `position` (-1..1).
pub fn gain(curve: usize, side: CrossfadeAssign, position: f32) -> f32 {
    if side == CrossfadeAssign::None {
        return 1.0;
    }
    curve_gain(curve, fraction_for(side, position))
}

/// Live's three key-mappable positions (Crossfader Left / Center / Right).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    Left,
    Centre,
    Right,
}

pub fn spot_position(s: Spot) -> f32 {
    match s {
        Spot::Left => -1.0,
        Spot::Right => 1.0,
        Spot::Centre => 0.0,
    }
}

/// The automation / MIDI value of a position (0..1) and back.
pub fn value_of(position: f32) -> f32 {
    ((position + 1.0) * 0.5).clamp(0.0, 1.0)
}

pub fn position_of(value: f32) -> f32 {
    (value * 2.0 - 1.0).clamp(-1.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fractions_at_the_ends() {
        assert_eq!(fraction_for(CrossfadeAssign::A, -1.0), 1.0);
        assert_eq!(fraction_for(CrossfadeAssign::A, 1.0), 0.0);
        assert_eq!(fraction_for(CrossfadeAssign::B, -1.0), 0.0);
        assert_eq!(fraction_for(CrossfadeAssign::B, 1.0), 1.0);
        assert_eq!(fraction_for(CrossfadeAssign::A, 0.0), 0.5);
        // out-of-range positions clamp
        assert_eq!(fraction_for(CrossfadeAssign::A, -5.0), 1.0);
    }

    #[test]
    fn centre_gains_match_the_measured_curves() {
        // at the centre (t = 0.5): Dipped 0.500, Intermediate 0.582, Constant Power 0.707, the rest 1.0
        let want = [0.500f32, 0.582, 0.707, 1.0, 1.0, 1.0, 1.0];
        for (c, w) in want.iter().enumerate() {
            let g = curve_gain(c, 0.5);
            assert!((g - w).abs() < 0.01, "curve {c}: {g} vs {w}");
        }
    }

    #[test]
    fn ends_are_the_full_gain_of_each_side() {
        for c in 0..CURVE_COUNT {
            assert!((curve_gain(c, 0.0) - CROSSFADER_TABLE[c][0]).abs() < 1e-7);
            assert!((curve_gain(c, 1.0) - CROSSFADER_TABLE[c][256]).abs() < 1e-7);
        }
    }

    #[test]
    fn none_is_unity_and_bad_curve_falls_back() {
        assert_eq!(gain(0, CrossfadeAssign::None, 0.3), 1.0);
        assert_eq!(curve_name(99), "Constant Power");
        assert_eq!(curve_gain(99, 0.5), curve_gain(DEFAULT_CURVE, 0.5));
    }

    #[test]
    fn positions_and_values_round_trip() {
        for x in [-1.0f32, -0.25, 0.0, 0.5, 1.0] {
            assert!((position_of(value_of(x)) - x).abs() < 1e-6);
        }
        assert_eq!(value_of(-1.0), 0.0);
        assert_eq!(value_of(1.0), 1.0);
        assert_eq!(spot_position(Spot::Left), -1.0);
        assert_eq!(spot_position(Spot::Centre), 0.0);
        assert_eq!(spot_position(Spot::Right), 1.0);
    }

    #[test]
    fn a_and_b_are_complementary_at_the_centre_for_constant_power() {
        let ga = gain(DEFAULT_CURVE, CrossfadeAssign::A, 0.0);
        let gb = gain(DEFAULT_CURVE, CrossfadeAssign::B, 0.0);
        assert!((ga * ga + gb * gb - 1.0).abs() < 0.01);
    }
}

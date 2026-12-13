//! Port of `src/core/MeterScale.h`.
//!
//! Round 190lx (DF-61): FL's General › Miscellaneous "Alternate meter scale". LYNX's peak meters
//! show -60 … +6 dB on a straight dB axis; with the alternate scale they use FL's alternate law,
//! which spreads the top of the range over most of the meter.
//!
//! Round 190mf: the default (normal) scale in the Pattern layout is FL's own normal law,
//! measured from the same 43 readings; the Clip-launch and Simple layouts keep LYNX's straight
//! -60 … +6 dB axis. The alternate scale stays one switch for all peak meters.

use crate::layout_style;
use std::sync::atomic::{AtomicBool, Ordering};

static ALTERNATE: AtomicBool = AtomicBool::new(false);

pub fn alternate() -> bool {
    ALTERNATE.load(Ordering::Relaxed)
}

pub fn set_alternate(on: bool) {
    ALTERNATE.store(on, Ordering::Relaxed);
}

/// FL's alternate law: height / H = 0.7686 · ln (1 + 2.01 · gain), so 0 dB sits at 85 % of the
/// height, -6 dB at 54 % and the top is about +2.5 dB.
pub const ALT_K: f32 = 0.7686;
pub const ALT_A: f32 = 2.01;

/// FL's normal law: height / H = 0.22656 · ln (1 + 41 · gain), so 0 dB sits at 85 % of the
/// height, -6 dB at 70 %, -24 dB at 29 % and the top is about +6 dB (gain 1.99).
pub const FL_K: f32 = 0.22656;
pub const FL_A: f32 = 41.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Law {
    /// LYNX's -60 … +6 dB axis, linear in dB (the Clip-launch and Simple layouts)
    Straight,
    /// FL's normal law (the Pattern layout's default)
    FlNormal,
    /// FL's "Alternate meter scale" (every layout, when the option is on)
    FlAlternate,
}

/// the law the mixer meters use now: the option, else the shown layout's look
pub fn current() -> Law {
    if alternate() {
        return Law::FlAlternate;
    }
    if layout_style::current() == layout_style::Style::Pattern { Law::FlNormal } else { Law::Straight }
}

pub fn position_of_gain(gain: f32, k: f32, a: f32) -> f32 {
    (k * (a * gain.max(0.0)).ln_1p()).clamp(0.0, 1.0)
}

pub fn gain_at_position(pos: f32, k: f32, a: f32) -> f32 {
    (pos / k).exp_m1() / a
}

/// height 0..1 of a level in dB
pub fn position_of_db(db: f32, law: Law) -> f32 {
    if law == Law::Straight {
        return ((db + 60.0) / 66.0).clamp(0.0, 1.0);
    }
    let gain = if db <= -120.0 { 0.0 } else { 10.0f32.powf(db / 20.0) };
    if law == Law::FlNormal { position_of_gain(gain, FL_K, FL_A) } else { position_of_gain(gain, ALT_K, ALT_A) }
}

/// the dB at a height 0..1 (the hint bar's reading under the pointer)
pub fn db_at_position(pos: f32, law: Law) -> f32 {
    let pos = pos.clamp(0.0, 1.0);
    if law == Law::Straight {
        return -60.0 + 66.0 * pos;
    }
    let gain = if law == Law::FlNormal { gain_at_position(pos, FL_K, FL_A) } else { gain_at_position(pos, ALT_K, ALT_A) };
    if gain > 1.0e-6 { 20.0 * gain.log10() } else { -120.0 }
}

/// a linear gain's height (silence: 0)
pub fn position(gain: f32, law: Law) -> f32 {
    match law {
        Law::FlNormal => position_of_gain(gain, FL_K, FL_A),
        Law::FlAlternate => position_of_gain(gain, ALT_K, ALT_A),
        Law::Straight => {
            let db = if gain > 1.0e-3 { 20.0 * gain.log10() } else { -60.0 };
            position_of_db(db.max(-60.0), Law::Straight)
        }
    }
}

/// (round 190lx's two-law forms: false = straight, true = alternate)
pub fn law_of(alt: bool) -> Law {
    if alt { Law::FlAlternate } else { Law::Straight }
}

pub fn position_of_db_alt(db: f32, alt: bool) -> f32 {
    position_of_db(db, law_of(alt))
}

pub fn db_at_position_alt(pos: f32, alt: bool) -> f32 {
    db_at_position(pos, law_of(alt))
}

pub fn position_alt(gain: f32, alt: bool) -> f32 {
    position(gain, law_of(alt))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn straight_law_is_linear_in_db() {
        assert_eq!(position_of_db(-60.0, Law::Straight), 0.0);
        assert_eq!(position_of_db(6.0, Law::Straight), 1.0);
        assert!((position_of_db(0.0, Law::Straight) - 60.0 / 66.0).abs() < 1e-6);
        for db in [-60.0f32, -24.0, 0.0, 6.0] {
            assert!((db_at_position(position_of_db(db, Law::Straight), Law::Straight) - db).abs() < 1e-5);
        }
    }

    #[test]
    fn zero_db_sits_at_eighty_five_percent() {
        for law in [Law::FlNormal, Law::FlAlternate] {
            let p = position_of_db(0.0, law);
            assert!((p - 0.85).abs() < 0.005, "{law:?}: {p}");
        }
    }

    #[test]
    fn gain_and_position_round_trip() {
        for law in [Law::FlNormal, Law::FlAlternate] {
            for pos in [0.0f32, 0.2, 0.5, 0.85, 1.0] {
                let g = gain_at_position(pos, if law == Law::FlNormal { FL_K } else { ALT_K }, if law == Law::FlNormal { FL_A } else { ALT_A });
                let back = position_of_gain(g, if law == Law::FlNormal { FL_K } else { ALT_K }, if law == Law::FlNormal { FL_A } else { ALT_A });
                assert!((back - pos).abs() < 1e-5, "{law:?} {pos} -> {back}");
            }
        }
    }

    #[test]
    fn db_and_position_round_trip() {
        for law in [Law::FlNormal, Law::FlAlternate] {
            for db in [-40.0f32, -12.0, -6.0, 0.0] {
                let back = db_at_position(position_of_db(db, law), law);
                assert!((back - db).abs() < 0.01, "{law:?} {db} -> {back}");
            }
        }
    }

    #[test]
    fn position_of_gain_matches_position_of_db() {
        for db in [-30.0f32, -6.0, 0.0] {
            let g = 10.0f32.powf(db / 20.0);
            assert!((position(g, Law::FlNormal) - position_of_db(db, Law::FlNormal)).abs() < 1e-6);
        }
        assert_eq!(position(0.0, Law::Straight), 0.0);
        assert_eq!(position(1e-9, Law::FlNormal), position_of_gain(1e-9, FL_K, FL_A));
    }

    #[test]
    fn alternate_switch_selects_the_alternate_law() {
        set_alternate(true);
        assert_eq!(current(), Law::FlAlternate);
        set_alternate(false);
        layout_style::set_current(layout_style::Style::Pattern);
        assert_eq!(current(), Law::FlNormal);
        layout_style::set_current(layout_style::Style::Simple);
        assert_eq!(current(), Law::Straight);
        layout_style::set_current(layout_style::Style::Pattern);
    }
}

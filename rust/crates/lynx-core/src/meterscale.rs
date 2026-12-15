//! FL's peak-meter scales (round 190lx, DF-61; the normal law's default in the Pattern layout, round 190mf):
//! LYNX's straight -60..+6 dB axis, FL's normal law, and FL's "Alternate meter scale" law. Port of `core/MeterScale.h`.

use crate::layoutstyle::{self, Style};
use std::sync::atomic::{AtomicBool, Ordering};

static ALTERNATE: AtomicBool = AtomicBool::new(false);

pub fn alternate() -> bool {
    ALTERNATE.load(Ordering::Relaxed)
}

pub fn set_alternate(on: bool) {
    ALTERNATE.store(on, Ordering::Relaxed);
}

/// FL's alternate law: height / H = 0.7686 · ln (1 + 2.01 · gain).
pub const ALT_K: f32 = 0.7686;
pub const ALT_A: f32 = 2.01;
/// FL's normal law: height / H = 0.22656 · ln (1 + 41 · gain).
pub const FL_K: f32 = 0.22656;
pub const FL_A: f32 = 41.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Law {
    /// LYNX's -60..+6 dB axis, linear in dB (the Clip-launch and Simple layouts).
    Straight,
    /// FL's normal law (the Pattern layout's default).
    FlNormal,
    /// FL's "Alternate meter scale" (every layout, when the option is on).
    FlAlternate,
}

/// The law the mixer meters use now: the option, else the shown layout's look.
pub fn current() -> Law {
    if alternate() {
        Law::FlAlternate
    } else if layoutstyle::current() == Style::Pattern {
        Law::FlNormal
    } else {
        Law::Straight
    }
}

pub fn position_of_gain(gain: f32, k: f32, a: f32) -> f32 {
    (k * (1.0 + a * gain.max(0.0)).ln()).clamp(0.0, 1.0)
}

pub fn gain_at_position(pos: f32, k: f32, a: f32) -> f32 {
    ((pos / k).exp() - 1.0) / a
}

/// Height 0..1 of a level in dB.
pub fn position_of_db(db: f32, law: Law) -> f32 {
    if law == Law::Straight {
        return ((db + 60.0) / 66.0).clamp(0.0, 1.0);
    }
    let gain = if db <= -120.0 { 0.0 } else { 10f32.powf(db / 20.0) };
    match law {
        Law::FlNormal => position_of_gain(gain, FL_K, FL_A),
        _ => position_of_gain(gain, ALT_K, ALT_A),
    }
}

/// The dB at a height 0..1 (the hint bar's reading under the pointer).
pub fn db_at_position(pos: f32, law: Law) -> f32 {
    let pos = pos.clamp(0.0, 1.0);
    if law == Law::Straight {
        return -60.0 + 66.0 * pos;
    }
    let gain = match law {
        Law::FlNormal => gain_at_position(pos, FL_K, FL_A),
        _ => gain_at_position(pos, ALT_K, ALT_A),
    };
    if gain > 1.0e-6 {
        20.0 * gain.log10()
    } else {
        -120.0
    }
}

/// A linear gain's height (silence: 0).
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

// The two-law forms: false = straight, true = alternate.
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

    fn close(a: f32, b: f32, tol: f32) -> bool {
        (a - b).abs() < tol
    }

    // details190lx_alternate_meter_scale_law
    #[test]
    fn alternate_meter_scale_law() {
        assert!(close(position_of_db(-60.0, Law::Straight), 0.0, 1.0e-6));
        assert!(close(position_of_db(6.0, Law::Straight), 1.0, 1.0e-6));
        assert!(close(db_at_position(0.5, Law::Straight), -27.0, 1.0e-4));
        // FL's Master meter (capture 190lx A1, H = 346 px, bottom 555): 0 dB at y 262, -6 dB at y 370
        assert!(close(position_of_db(0.0, Law::FlAlternate), (555.0 - 262.0) / 346.0, 0.004));
        assert!(close(position_of_db(-6.0, Law::FlAlternate), (555.0 - 370.0) / 346.0, 0.004));
        assert!(close(db_at_position((555.0 - 304.0) / 346.0, Law::FlAlternate), -2.14, 0.1));
        assert!(close(db_at_position((555.0 - 480.0) / 346.0, Law::FlAlternate), -15.79, 0.3));
        let mut last = -1.0f32;
        let mut db = -60.0f32;
        while db <= 2.0 {
            let p = position_of_db(db, Law::FlAlternate);
            assert!(p > last && (0.0..=1.0).contains(&p));
            assert!(close(db_at_position(p, Law::FlAlternate), db, 0.01));
            last = p;
            db += 0.5;
        }
        assert!(close(position(1.0, Law::Straight), position_of_db(0.0, Law::Straight), 1.0e-5));
        assert_eq!(position(0.0, Law::FlAlternate), 0.0);
        assert!(close(position(1.0, Law::FlAlternate), position_of_db(0.0, Law::FlAlternate), 1.0e-5));
        // the bool forms agree
        assert!(close(position_of_db_alt(-60.0, false), 0.0, 1.0e-6));
        assert!(close(position_of_db_alt(0.0, true), (555.0 - 262.0) / 346.0, 0.004));
    }

    // details190mf_fl_normal_meter_law (the MeterScale part)
    #[test]
    fn fl_normal_meter_law() {
        layoutstyle::set_current(Style::Pattern);
        set_alternate(false);
        assert_eq!(current(), Law::FlNormal);
        assert!(close(position_of_db(0.0, Law::FlNormal), (555.0 - 262.0) / 346.0, 0.004));
        assert!(close(position_of_db(-6.0, Law::FlNormal), (555.0 - 314.0) / 346.0, 0.004));
        let readings: [[f32; 2]; 10] = [
            [216.0, 5.19],
            [248.0, 1.59],
            [264.0, -0.23],
            [304.0, -4.81],
            [352.0, -10.44],
            [400.0, -16.38],
            [448.0, -22.96],
            [496.0, -31.25],
            [528.0, -39.98],
            [544.0, -48.70],
        ];
        for r in readings {
            assert!(close(position_of_db(r[1], Law::FlNormal) * 346.0, 555.0 - r[0], 0.25), "reading {} dB", r[1]);
        }
        assert!(close(db_at_position(1.0, Law::FlNormal), 5.97, 0.05));
        assert_eq!(position(0.0, Law::FlNormal), 0.0);
        let mut last = -1.0f32;
        let mut db = -80.0f32;
        while db <= 5.5 {
            let p = position_of_db(db, Law::FlNormal);
            assert!(p > last && (0.0..=1.0).contains(&p));
            assert!(close(db_at_position(p, Law::FlNormal), db, 0.01));
            assert!(close(position(10f32.powf(db / 20.0), Law::FlNormal), p, 1.0e-5));
            last = p;
            db += 0.5;
        }
        layoutstyle::set_current(Style::ClipLaunch);
        assert_eq!(current(), Law::Straight);
        layoutstyle::set_current(Style::Simple);
        assert_eq!(current(), Law::Straight);
        set_alternate(true);
        assert_eq!(current(), Law::FlAlternate);
        layoutstyle::set_current(Style::Pattern);
        assert_eq!(current(), Law::FlAlternate);
        set_alternate(false);
    }
}

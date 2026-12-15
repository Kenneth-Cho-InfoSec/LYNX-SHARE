//! Ableton Live 12.4's mixer fader law (round als190ka, issue #193; docs/analise/ALS_FORMAT.md §27). A set stores a
//! track's volume and its sends as linear gains (Volume 0.000316…1.995 = −70…+6 dB, Send 0.000316…1 = −70…0 dB), but
//! Live moves an envelope in a straight line along the fader's travel (its "position" 0…1), not in gain. Measured on
//! Live's own renders of a 1 kHz sine under a −70 → +6 dB volume ramp, a send ramp and a return's volume ramp:
//!   - above position 0.4 the fader is linear in dB: dB = 40·p − 34 (0 dB at 0.85, +6 dB at 1, −18 dB at 0.4);
//!   - below it the table here (every 0.0125), down to −65.5 dB at 0.0125; position 0 is silence;
//!   - a send is the same fader 6 dB lower (0 dB at the top).
//! Live's curved segments (CurveControl1X/1Y/2X/2Y) bend that straight line in the same position space (within
//! 0.09 dB of the renders). No JUCE here (tests/Als190kaTests.inc).
//!
//! Port of `core/LiveFader.h`."""

pub const STEP: f64 = 0.0125;
/// dB at position k·step, k = 0 … 32 (position 0 is −inf in Live; −70 dB here is only the inverse's end)
pub const LOW_TABLE: [f64; 33] = [
    -70.0, -65.49, -62.06, -59.473, -57.14, -54.915, -52.737, -50.613, -48.559, -46.581, -44.644, -42.774, -40.982,
    -39.225, -37.553, -35.943, -34.374, -32.895, -31.46, -30.089, -28.796, -27.544, -26.366, -25.251, -24.193,
    -23.202, -22.271, -21.404, -20.599, -19.857, -19.176, -18.558, -18.0,
];
pub const SEND_OFFSET_DB: f64 = 6.0;

/// The volume fader's gain in dB at position p (−inf at 0)
pub fn volume_db(p: f64) -> f64 {
    if p >= 0.4 {
        return 40.0 * p.min(1.0) - 34.0;
    }
    if p <= 0.0 {
        return f64::NEG_INFINITY;
    }
    let x = p / STEP;
    let k = (x as i32).min(31);
    LOW_TABLE[k as usize] + (LOW_TABLE[k as usize + 1] - LOW_TABLE[k as usize]) * (x - k as f64)
}

/// The position of the volume fader that gives `db` (0 at −70 dB and below, 1 at +6 dB and above)
pub fn volume_position(db: f64) -> f64 {
    if !(db > -70.0) {
        return 0.0;
    }
    if db >= -18.0 {
        return ((db + 34.0) / 40.0).min(1.0);
    }
    let mut k = 0usize;
    while k < 31 && LOW_TABLE[k + 1] < db {
        k += 1;
    }
    (k as f64 + (db - LOW_TABLE[k]) / (LOW_TABLE[k + 1] - LOW_TABLE[k])) * STEP
}

/// A stored gain ↔ its position, for the track volume (`send` false) or a send (`send` true)
pub fn position_of_gain(gain: f64, send: bool) -> f64 {
    if !(gain > 0.000316228 * 1.0001) {
        return 0.0;
    }
    volume_position(20.0 * gain.log10() + if send { SEND_OFFSET_DB } else { 0.0 })
}

pub fn gain_at(p: f64, send: bool) -> f64 {
    if p <= 0.0 {
        return 0.0;
    }
    10f64.powf((volume_db(p) - if send { SEND_OFFSET_DB } else { 0.0 }) / 20.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f64, b: f64, tol: f64) {
        assert!((a - b).abs() <= tol, "{a} vs {b} (tol {tol})");
    }

    // The measured law (LiveFader.h comments / ALS_FORMAT.md §27): anchors of both segments.
    #[test]
    fn volume_fader_anchors() {
        assert_eq!(volume_db(0.0), f64::NEG_INFINITY);
        assert_eq!(volume_db(-1.0), f64::NEG_INFINITY);
        approx(volume_db(0.0125), -65.49, 1e-9);
        approx(volume_db(0.4), -18.0, 1e-9);
        approx(volume_db(0.85), 0.0, 1e-9);
        approx(volume_db(1.0), 6.0, 1e-9);
        approx(volume_db(2.0), 6.0, 1e-9); // clamped at the top
        // table interpolates linearly between its knots
        approx(volume_db(0.00625), (-70.0 + -65.49) / 2.0, 1e-9);
    }

    #[test]
    fn position_inverts_the_db_law() {
        for p in [0.0125, 0.05, 0.1, 0.2, 0.399, 0.4, 0.6, 0.85, 1.0] {
            approx(volume_position(volume_db(p)), p, 1e-9);
        }
        assert_eq!(volume_position(-70.0), 0.0);
        assert_eq!(volume_position(-200.0), 0.0);
        assert_eq!(volume_position(f64::NAN), 0.0); // `!(db > -70)` catches NaN
        assert_eq!(volume_position(6.0), 1.0);
        assert_eq!(volume_position(30.0), 1.0);
        // the low table is increasing, so the inverse walks it in order
        for k in 0..32 {
            approx(volume_position(LOW_TABLE[k + 1]), (k + 1) as f64 * STEP, 1e-9);
        }
    }

    #[test]
    fn gain_and_position_round_trip_and_send_is_6db_lower() {
        assert_eq!(gain_at(0.0, false), 0.0);
        assert_eq!(gain_at(-0.5, true), 0.0);
        approx(gain_at(0.85, false), 1.0, 1e-12);
        approx(gain_at(1.0, false), 10f64.powf(0.3), 1e-12);
        approx(gain_at(1.0, true), 1.0, 1e-12); // a send's top is 0 dB
        for p in [0.05, 0.3, 0.85, 1.0] {
            approx(position_of_gain(gain_at(p, false), false), p, 1e-9);
            approx(position_of_gain(gain_at(p, true), true), p, 1e-9);
            // a send at the same position sits exactly 6 dB under the volume fader
            approx(gain_at(p, true) / gain_at(p, false), 10f64.powf(-6.0 / 20.0), 1e-12);
        }
        // at/below the −70 dB floor gain there is no position
        assert_eq!(position_of_gain(0.0, false), 0.0);
        assert_eq!(position_of_gain(0.000316228, false), 0.0);
        assert_eq!(position_of_gain(f64::NAN, true), 0.0);
    }
}

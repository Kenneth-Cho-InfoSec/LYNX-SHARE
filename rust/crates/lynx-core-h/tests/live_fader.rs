//! Ported from the measurements documented in `core/LiveFader.h` (and used by
//! `tests/Als190kaTests.inc`): the numbers below come from the C++ header itself.

use lynx_core_h::live_fader::{
    gain_at, position_of_gain, volume_db, volume_position, LOW_TABLE, SEND_OFFSET_DB, STEP,
};

fn near(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() <= tol
}

#[test]
fn the_measured_table_below_point_four() {
    assert_eq!(STEP, 0.0125);
    assert!(volume_db(0.0).is_infinite() && volume_db(0.0) < 0.0);
    // every table point inside the interpolation range, to the C++ values
    let table = [
        (0.0125, -65.49),
        (0.025, -62.06),
        (0.1, -48.559),
        (0.2, -34.374),
        (0.3, -24.193),
        (0.39, -18.4464),
    ];
    for (p, db) in table {
        assert!(near(volume_db(p), db, 1e-12), "{p}: {}", volume_db(p));
    }
    // between two points: straight in the table
    assert!(near(volume_db(0.00625), (-70.0 + -65.49) / 2.0, 1e-12));
}

#[test]
fn the_linear_part_above_point_four() {
    assert_eq!(volume_db(0.4), -18.0);
    assert_eq!(volume_db(0.5), -14.0);
    assert_eq!(volume_db(0.85), 0.0);
    assert_eq!(volume_db(1.0), 6.0);
    assert_eq!(volume_db(1.2), 6.0); // clamped
}

#[test]
fn the_inverse_gives_the_position_back() {
    assert_eq!(volume_position(-100.0), 0.0);
    assert_eq!(volume_position(-70.0), 0.0);
    assert!(near(volume_position(-65.49), 0.0125, 1e-12));
    assert!(near(volume_position(-50.0), 0.091230525803310605, 1e-12));
    assert!(near(volume_position(-30.0), 0.23836040216550658, 1e-12));
    assert_eq!(volume_position(-18.0), 0.4);
    assert_eq!(volume_position(-10.0), 0.6);
    assert_eq!(volume_position(0.0), 0.85);
    assert_eq!(volume_position(6.0), 1.0);
    assert_eq!(volume_position(20.0), 1.0);
    // position → dB → position over the whole travel
    for i in 0..=1000 {
        let p = f64::from(i) / 1000.0;
        if p > 0.0 && p < 1.0 {
            assert!(near(volume_position(volume_db(p)), p, 1e-12), "{p}");
        }
    }
}

#[test]
fn a_send_is_the_same_fader_six_db_lower() {
    assert_eq!(SEND_OFFSET_DB, 6.0);
    assert_eq!(gain_at(1.0, true), gain_at(0.85, false)); // 0 dB send at the top
    assert!(near(gain_at(0.5, true), 0.1, 1e-15));
    assert!(near(gain_at(0.5, false), 0.19952623149688797, 1e-15));
    assert_eq!(gain_at(1.0, true), 1.0);
}

#[test]
fn gains_give_positions_and_positions_give_gains() {
    assert_eq!(gain_at(0.0, false), 0.0);
    assert_eq!(gain_at(-1.0, true), 0.0);
    // the stored-gain floor: at or below it is position 0
    assert_eq!(position_of_gain(0.0, false), 0.0);
    assert_eq!(position_of_gain(0.0001, false), 0.0);
    assert_eq!(position_of_gain(0.000316228, false), 0.0);
    assert_eq!(position_of_gain(0.000316229, false), 0.0);
    assert!(near(position_of_gain(0.001, false), 0.034953614224971008, 1e-12));
    assert!(near(position_of_gain(0.001, true), 0.067751377410468314, 1e-12));
    assert!(near(position_of_gain(0.1, false), 0.36009097035040433, 1e-12));
    assert_eq!(position_of_gain(0.1, true), 0.5);
    assert!(near(position_of_gain(0.5, false), 0.69948500216800935, 1e-12));
    assert!(near(position_of_gain(1.0, false), 0.85, 1e-12));
    assert_eq!(position_of_gain(1.0, true), 1.0);
    assert!(near(position_of_gain(1.99526231, false), 1.0, 1e-9));
    // gainAt and positionOfGain are inverses for a track and for a send
    for (gain, send) in [(0.001, false), (0.1, false), (0.5, true), (1.0, true)] {
        assert!(near(gain_at(position_of_gain(gain, send), send), gain, 1e-9), "{gain} {send}");
    }
}

#[test]
fn the_table_endpoints_match_the_law() {
    assert_eq!(LOW_TABLE.len(), 33);
    assert_eq!(LOW_TABLE[0], -70.0); // (only the inverse's end: position 0 is -inf)
    assert_eq!(LOW_TABLE[32], -18.0);
    assert_eq!(volume_db(0.0), f64::NEG_INFINITY);
    assert_eq!(volume_db(0.4), LOW_TABLE[32]); // the table meets the straight line exactly
    // every table point of the interpolation range
    for k in 1..=31 {
        assert!(near(volume_db(k as f64 * STEP), LOW_TABLE[k], 1e-9), "{k}");
    }
    assert_eq!(volume_position(-70.0), 0.0);
    assert_eq!(volume_position(LOW_TABLE[32]), 0.4);
    assert_eq!(volume_position(6.0), 1.0);
}

#[test]
fn the_fader_law_is_monotone() {
    // position → dB and → gain (track and send), never going down
    let mut prev_db = f64::NEG_INFINITY;
    let mut prev_gain = 0.0;
    let mut prev_send = 0.0;
    for i in 0..=10000 {
        let p = f64::from(i) / 10000.0;
        let db = volume_db(p);
        assert!(db >= prev_db, "{p}");
        let gain = gain_at(p, false);
        assert!(gain >= prev_gain, "{p}");
        let send = gain_at(p, true);
        assert!(send >= prev_send, "{p}");
        prev_db = db;
        prev_gain = gain;
        prev_send = send;
    }
    // and gain → position
    let mut prev = 0.0;
    for i in 0..=10000 {
        let gain = 10.0_f64.powf(-4.0 + 4.0 * f64::from(i) / 10000.0);
        let pos = position_of_gain(gain, false);
        assert!(pos >= prev, "{gain}");
        prev = pos;
    }
}

#[test]
fn position_of_gain_inverts_gain_at() {
    for send in [false, true] {
        // (below this the stored-gain floor keeps the position at 0, as in C++)
        let start = if send { 0.03 } else { 0.002 };
        for i in 0..=1000 {
            let p = start + (1.0 - start) * f64::from(i) / 1000.0;
            let back = position_of_gain(gain_at(p, send), send);
            assert!(near(back, p, 1e-9), "{p} {send} -> {back}");
        }
    }
    // the bottom of the travel: a gain under the floor is position 0
    assert_eq!(position_of_gain(gain_at(1e-6, false), false), 0.0);
    assert_eq!(position_of_gain(gain_at(0.01, true), true), 0.0);
}

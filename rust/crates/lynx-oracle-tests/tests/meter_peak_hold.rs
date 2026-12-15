//! Translation of `meter_peak_hold` from `tests/UiRackMixerTests.inc`, against the public
//! `PeakHold` API. The C++ `tick (peak, decay, hold)` defaults `peakFall` to 0.92 and the
//! one-argument `tick (peak)` to `decay 0.86, hold 45, peakFall 0.92` (core/MeterBallistics.h);
//! those defaults are passed explicitly here.

use lynx_dsp::meter_ballistics::PeakHold;

fn tick3(m: &mut PeakHold, peak: f32, decay: f32, hold: i32) {
    m.tick(peak, decay, hold, 0.92);
}

fn tick1(m: &mut PeakHold, peak: f32) {
    m.tick(peak, 0.86, 45, 0.92);
}

#[test]
fn meter_peak_hold() {
    let mut m = PeakHold::default();
    tick3(&mut m, 0.5, 0.86, 10);
    assert_eq!(m.level, 0.5);
    assert_eq!(m.peak, 0.5);
    assert!(!m.clipped);

    // the bar falls at once, the hold line stays for holdTicks
    for _ in 0..10 {
        tick3(&mut m, 0.0, 0.86, 10);
    }
    assert!(m.level < 0.5 * 0.3, "{}", m.level);
    assert_eq!(m.peak, 0.5);

    // then it falls, never below the bar
    m.tick(0.0, 0.86, 10, 0.5);
    assert!(m.peak < 0.5 && m.peak >= m.level, "peak {} level {}", m.peak, m.level);
    for _ in 0..200 {
        m.tick(0.0, 0.86, 10, 0.5);
    }
    assert_eq!(m.peak, 0.0);
    assert_eq!(m.level, 0.0);

    // a louder block restarts the hold
    tick3(&mut m, 0.2, 0.86, 3);
    tick3(&mut m, 0.1, 0.86, 3);
    assert_eq!(m.peak, 0.2);
    assert_eq!(m.hold_left, 2);

    // clip latches until reset
    tick1(&mut m, 1.2);
    for _ in 0..100 {
        tick1(&mut m, 0.0);
    }
    assert!(m.clipped);
    m.reset_clip();
    assert!(!m.clipped && m.peak == m.level);

    // negative input is treated as silence
    let mut n = PeakHold::default();
    tick1(&mut n, -1.0);
    assert_eq!(n.level, 0.0);
    assert_eq!(n.peak, 0.0);
}

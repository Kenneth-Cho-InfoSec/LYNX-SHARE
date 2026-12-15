//! Translation of `issue437_a_wheel_gesture_begins_after_a_pause` from `tests/Wheel190vyTests.inc`,
//! against the public `WheelGestureLatch` API. Skipped: nothing else in that file.

use lynx_platform::value_math::WheelGestureLatch;

#[test]
fn issue437_a_wheel_gesture_begins_after_a_pause() {
    // #437: the Theme page's knobs turned while the page scrolled under the pointer. A gesture is
    // the wheel events less than 300 ms apart; only its first event decides what owns it.
    let mut latch = WheelGestureLatch::default();
    assert!(latch.begins(10000.0)); // the first event ever starts one
    assert!(!latch.begins(10016.0)); // a trackpad's events, 16 ms apart
    assert!(!latch.begins(10032.0));
    assert!(!latch.begins(10290.0)); // inertia tail, 258 ms after the last one: still the gesture
    assert!(!latch.begins(10580.0)); // (each event renews the hold)
    assert!(latch.begins(10900.0)); // 320 ms of nothing: a new gesture
    assert!(latch.begins(11300.0)); // a mouse wheel's separate notches, 400 ms apart: each its own
    assert!(latch.begins(5000.0)); // a clock that went back starts over
}

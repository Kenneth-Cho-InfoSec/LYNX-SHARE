//! Port of `src/core/StretchGrip.h`.
//!
//! Issue #291: stretch a long audio clip at any zoom. With the Playlist's STRETCH switch on, the band under an audio
//! clip's title is a grip: drag stretches the clip from its start so the grabbed audio point follows the mouse; wheel
//! moves one grid step at the pointer; keys lengthen / shorten the selected audio clips. FL 2026 changes these gestures
//! when the grip is on, so it is off by default in the Pattern layout and on in the Clip-launch and Simple layouts.

use std::sync::atomic::{AtomicBool, Ordering};

static PATTERN_ON: AtomicBool = AtomicBool::new(false); // "playlist.stretchGrip": the Pattern (FL) layout
static OTHER_ON: AtomicBool = AtomicBool::new(true); // "playlist.stretchGripOther": the Clip-launch and Simple layouts

pub fn pattern_on() -> bool {
    PATTERN_ON.load(Ordering::Relaxed)
}
pub fn set_pattern_on(on: bool) {
    PATTERN_ON.store(on, Ordering::Relaxed);
}
pub fn other_on() -> bool {
    OTHER_ON.load(Ordering::Relaxed)
}
pub fn set_other_on(on: bool) {
    OTHER_ON.store(on, Ordering::Relaxed);
}

pub fn enabled(pattern_layout: bool) -> bool {
    if pattern_layout { pattern_on() } else { other_on() }
}

pub const BAND_HEIGHT: i32 = 8; // px under the clip's title (the warp markers' flag strip)
pub const FINE_FACTOR: f64 = 0.1; // Shift (drag) / Alt (wheel, keys): a tenth
pub const MIN_STRETCH: f64 = 0.01;
pub const MAX_STRETCH: f64 = 100.0; // Clip::stretch's own range

/// The new length of a clip of `length` ticks whose audio point `grab` ticks from its start is dropped `target` ticks
/// from its start (both > 0), kept within the clip stretch's range around `stretch` (the clip's stretch before).
/// 0: no change.
pub fn length_for(length: i64, grab: f64, target: f64, stretch: f64) -> i64 {
    if length <= 0 || !(grab > 0.0) || !(target > 0.0) {
        return 0;
    }
    let ratio = (target / grab).clamp(MIN_STRETCH / stretch.max(1.0e-9), MAX_STRETCH / stretch.max(1.0e-9));
    ((length as f64 * ratio).round() as i64).max(1)
}

/// The target of a drag: where the grabbed point goes. `pointer` is the tick under the mouse now, `down` the tick
/// under it at the press (= `grab` + start), `fine`: a tenth of the move.
pub fn drag_target(grab_tick: f64, down_tick: f64, pointer_tick: f64, fine: bool) -> f64 {
    if fine { grab_tick + (pointer_tick - down_tick) * FINE_FACTOR } else { pointer_tick }
}

/// The new length for `notches` wheel notches (or key presses; > 0 longer) of `step` ticks at the point `grab` ticks
/// from the clip's start (the end itself for the keys: grab = length).
pub fn length_for_steps(length: i64, grab: f64, step: f64, notches: f64, stretch: f64) -> i64 {
    length_for(length, grab, grab + step * notches, stretch)
}

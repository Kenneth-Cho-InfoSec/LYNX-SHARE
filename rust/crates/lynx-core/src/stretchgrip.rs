//! Issue #291 (round 190st): stretch a long audio clip at any zoom, from the Playlist's stretch
//! grip. Port of `core/StretchGrip.h`.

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

// The new length of a clip of `length` ticks whose audio point `grab` ticks from its start is
// dropped `target` ticks from its start (both > 0), kept within the clip stretch's range around
// `stretch` (the clip's stretch before). 0: no change.
pub fn length_for(length: i64, grab: f64, target: f64, stretch: f64) -> i64 {
    if length <= 0 || !(grab > 0.0) || !(target > 0.0) {
        return 0;
    }
    let mut ratio = target / grab;
    ratio = ratio.clamp(MIN_STRETCH / stretch.max(1.0e-9), MAX_STRETCH / stretch.max(1.0e-9));
    (length as f64 * ratio).round().max(1.0) as i64
}

// The target of a drag: where the grabbed point goes. `pointer` is the tick under the mouse now,
// `down` the tick under it at the press (= `grab` + start), `fine`: a tenth of the move.
pub fn drag_target(grab_tick: f64, down_tick: f64, pointer_tick: f64, fine: bool) -> f64 {
    if fine { grab_tick + (pointer_tick - down_tick) * FINE_FACTOR } else { pointer_tick }
}

// The new length for `notches` wheel notches (or key presses; > 0 longer) of `step` ticks at the
// point `grab` ticks from the clip's start (the end itself for the keys: grab = length).
pub fn length_for_steps(length: i64, grab: f64, step: f64, notches: f64, stretch: f64) -> i64 {
    length_for(length, grab, grab + step * notches, stretch)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PPQ: i64 = crate::song::meter::PPQ;

    // audioedit190st_stretch_grip_lengths (the StretchGrip lines)
    #[test]
    fn stretch_grip_lengths() {
        // a 16-beat clip; its beat 4 (3840 ticks) dropped on beat 3.875: the clip shortens by the same ratio
        assert_eq!(length_for(16 * PPQ, 4.0 * PPQ as f64, 3.875 * PPQ as f64, 1.0), 15 * PPQ + 480);
        assert!(length_for(16 * PPQ, 4.0 * PPQ as f64, 0.0, 1.0) == 0 && length_for(0, 1.0, 1.0, 1.0) == 0);
        // within the clip stretch's range (0.01..100 overall, the clip's stretch already counted)
        assert_eq!(length_for(1000, 10.0, 1.0e9, 50.0), 2000);
        // Shift: a tenth of the mouse move
        assert!((drag_target(3840.0, 3840.0, 3840.0 + 960.0, true) - (3840.0 + 96.0)).abs() < 1e-9);
        // the wheel: one grid step (240) at beat 4 of 16 -> the point moves 240 ticks, the length by 16/4 of it
        assert_eq!(length_for_steps(16 * PPQ, 4.0 * PPQ as f64, 240.0, 1.0, 1.0), 16 * PPQ + 960);
        // the keys: one step at the end
        assert_eq!(length_for_steps(16 * PPQ, 16.0 * PPQ as f64, 240.0, -1.0, 1.0), 16 * PPQ - 240);
        assert!(!pattern_on() && other_on() && !enabled(true) && enabled(false));
    }
}

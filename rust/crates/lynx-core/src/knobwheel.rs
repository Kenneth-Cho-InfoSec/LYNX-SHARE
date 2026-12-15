//! Issue #302 (round 190sr): Settings › General › "Mouse wheel on knobs and faders": Always (FL
//! Studio's behaviour, the default), Only with Ctrl held, or Never. Port of `core/KnobWheel.h`.

use std::sync::atomic::{AtomicI32, Ordering};

pub const ALWAYS: i32 = 0; // FL Studio: the wheel turns the knob or fader under the mouse
pub const WITH_CTRL: i32 = 1; // only while Ctrl is held (Ctrl then turns at the normal speed; Shift still fine-tunes)
pub const NEVER: i32 = 2; // never: the wheel scrolls the view under it

static MODE: AtomicI32 = AtomicI32::new(ALWAYS);

pub fn mode() -> i32 {
    MODE.load(Ordering::Relaxed)
}

pub fn set_mode(m: i32) {
    MODE.store(clamp(m), Ordering::Relaxed);
}

pub const fn clamp(m: i32) -> i32 {
    if m < ALWAYS {
        ALWAYS
    } else if m > NEVER {
        NEVER
    } else {
        m
    }
}

// Whether a wheel move with Ctrl held (or not) turns the control.
pub const fn turns(m: i32, ctrl_down: bool) -> bool {
    m == ALWAYS || (m == WITH_CTRL && ctrl_down)
}

// Whether Ctrl still means "fine" for the wheel (in withCtrl mode it is what lets the wheel turn the
// control at all).
pub const fn ctrl_is_fine(m: i32) -> bool {
    m != WITH_CTRL
}

#[cfg(test)]
mod tests {
    use super::*;

    // knobwheel_190sr_issue302_modes
    #[test]
    fn issue302_modes() {
        assert!(turns(ALWAYS, false) && turns(ALWAYS, true)); // FL Studio
        assert!(!turns(WITH_CTRL, false) && turns(WITH_CTRL, true));
        assert!(!turns(NEVER, false) && !turns(NEVER, true));
        assert!(ctrl_is_fine(ALWAYS) && !ctrl_is_fine(WITH_CTRL) && ctrl_is_fine(NEVER));
        assert!(clamp(-3) == ALWAYS && clamp(7) == NEVER && clamp(1) == WITH_CTRL);
        assert_eq!(mode(), ALWAYS); // (the default)
    }
}

//! Port of `src/core/KnobWheel.h`: Settings › General › "Mouse wheel on knobs and faders".
//!
//! Always (FL Studio's behaviour, the default), Only with Ctrl held, or Never. With the wheel kept
//! off a knob, the Channel Rack and the Mixer scroll under it instead.

use std::sync::atomic::{AtomicI32, Ordering};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(i32)]
pub enum Mode {
    /// FL Studio: the wheel turns the knob or fader under the mouse.
    #[default]
    Always = 0,
    /// Only while Ctrl is held (Ctrl then turns at the normal speed; Shift still fine-tunes).
    WithCtrl = 1,
    /// Never: the wheel scrolls the view under it.
    Never = 2,
}

static MODE: AtomicI32 = AtomicI32::new(Mode::Always as i32);

pub fn mode() -> Mode {
    match MODE.load(Ordering::Relaxed) {
        1 => Mode::WithCtrl,
        2 => Mode::Never,
        _ => Mode::Always,
    }
}

pub fn set_mode(m: Mode) {
    MODE.store(m as i32, Ordering::Relaxed);
}

pub const fn clamp(m: i32) -> i32 {
    if m < Mode::Always as i32 {
        Mode::Always as i32
    } else if m > Mode::Never as i32 {
        Mode::Never as i32
    } else {
        m
    }
}

/// Whether a wheel move with Ctrl held (or not) turns the control.
pub const fn turns(m: i32, ctrl_down: bool) -> bool {
    m == Mode::Always as i32 || (m == Mode::WithCtrl as i32 && ctrl_down)
}

/// Whether Ctrl still means "fine" for the wheel (in `WithCtrl` mode it is what lets the wheel turn
/// the control at all).
pub const fn ctrl_is_fine(m: i32) -> bool {
    m != Mode::WithCtrl as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/SmallBugs190srTests.inc
    #[test]
    fn knobwheel_190sr_issue302_modes() {
        let (always, with_ctrl, never) = (Mode::Always as i32, Mode::WithCtrl as i32, Mode::Never as i32);
        assert!(turns(always, false) && turns(always, true)); // FL Studio
        assert!(!turns(with_ctrl, false) && turns(with_ctrl, true));
        assert!(!turns(never, false) && !turns(never, true));
        assert!(ctrl_is_fine(always) && !ctrl_is_fine(with_ctrl) && ctrl_is_fine(never));
        assert_eq!((clamp(-3), clamp(7), clamp(1)), (always, never, with_ctrl));
        assert_eq!(mode(), Mode::Always); // (the default)
    }
}

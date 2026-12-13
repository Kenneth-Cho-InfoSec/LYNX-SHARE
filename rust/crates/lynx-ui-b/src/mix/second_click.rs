//! Port of `src/core/SecondClick.h`: a mixer insert slot's double-click across a popup menu.
//!
//! FL opens the slot's plugin menu on the first press, so the second press of a double-click lands
//! on that menu's window where the slot never sees it: the slot remembers its press and a press
//! near it (screen pixels) soon after (the system's double-click time) counts as the second click.

/// Pixel slop around the first press.
pub const SLOP: i32 = 4;

/// A remembered mouse press in screen coordinates. `ms < 0` means none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Press {
    pub x: i32,
    pub y: i32,
    pub ms: i64,
}

impl Default for Press {
    fn default() -> Self {
        Self { x: 0, y: 0, ms: -1 }
    }
}

/// Whether `now` counts as the second click of `first` within `timeout_ms`.
pub const fn is_second(first: Press, now: Press, timeout_ms: i64) -> bool {
    first.ms >= 0
        && now.ms >= first.ms
        && now.ms - first.ms <= timeout_ms
        && (now.x - first.x).abs() <= SLOP
        && (now.y - first.y).abs() <= SLOP
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/Issues190lwTests.inc
    #[test]
    fn issues190lw_second_click_counts_only_near_and_soon() {
        let first = Press { x: 100, y: 200, ms: 1000 };
        assert!(is_second(first, Press { x: 102, y: 199, ms: 1300 }, 400));
        assert!(!is_second(first, Press { x: 102, y: 199, ms: 1500 }, 400)); // too late
        assert!(!is_second(first, Press { x: 110, y: 200, ms: 1100 }, 400)); // too far
        assert!(!is_second(first, Press { x: 100, y: 200, ms: 900 }, 400)); // before it
        assert!(!is_second(Press::default(), Press { x: 0, y: 0, ms: 10 }, 400)); // no first press
    }
}

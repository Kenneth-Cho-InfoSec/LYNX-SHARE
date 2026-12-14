//! Port of `src/core/WheelZones.h`: "Wheel: scroll over the track headers, zoom over the arrangement".
//!
//! Off by default (FL and Live scroll with the plain wheel everywhere and zoom with Ctrl+wheel).
//! When on, a vertical wheel scrolls over the track header column and zooms over the arrangement;
//! Ctrl swaps the two. Sideways wheels always scroll sideways when the switch is on.

use std::sync::atomic::{AtomicBool, Ordering};

static ENABLED: AtomicBool = AtomicBool::new(false);

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

/// Whether a vertical wheel step zooms the time line (`true`) or scrolls (`false`).
pub const fn zooms(on: bool, over_headers: bool, ctrl: bool, vertical: bool) -> bool {
    if !on {
        return ctrl;
    }
    if !vertical {
        return false;
    }
    if over_headers { ctrl } else { !ctrl }
}

/// Same as [`zooms`] using the global setting.
pub fn zooms_here(over_headers: bool, ctrl: bool, vertical: bool) -> bool {
    zooms(enabled(), over_headers, ctrl, vertical)
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/Workflow190iuTests.inc
    #[test]
    fn workflow190iu_wheel_zones_scroll_over_headers_zoom_over_arrangement() {
        // off (the default, FL and Live): Ctrl zooms, the plain wheel scrolls, wherever the pointer is
        assert!(!enabled());
        assert!(!zooms(false, true, false, true) && !zooms(false, false, false, true));
        assert!(zooms(false, true, true, true) && zooms(false, false, true, true));
        assert!(zooms(false, false, true, false)); // a sideways wheel with Ctrl: as before
        // on (#186): over the headers the plain wheel scrolls, over the arrangement it zooms; Ctrl swaps both
        assert!(!zooms(true, true, false, true) && zooms(true, true, true, true));
        assert!(zooms(true, false, false, true) && !zooms(true, false, true, true));
        // a sideways wheel or swipe keeps scrolling sideways
        assert!(!zooms(true, false, false, false) && !zooms(true, true, true, false));
        // the global switch
        set_enabled(true);
        assert!(zooms_here(false, false, true) && !zooms_here(true, false, true));
        set_enabled(false);
        assert!(!zooms_here(false, false, true));
    }
}

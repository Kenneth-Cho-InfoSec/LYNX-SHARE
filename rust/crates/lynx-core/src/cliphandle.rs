//! Issue #274 (round 190qr), a LYNX extra (on by default since round 190ro: it only shows where FL shows
//! no handle at all, and a press beside its half circle still moves the clip): the Playlist's clip gain
//! handle stays in view. FL Studio 2026 draws an audio clip's gain handle (a semicircle on its bottom edge)
//! in the middle of the clip, so when one zooms in on a long clip its middle is often off screen and the
//! handle with it (REAPER keeps its item volume in the item's title bar). On: while the clip's middle is
//! scrolled out of view, the handle sits in the middle of the part of the clip that shows; with the middle
//! in view it is where FL has it. Settings › LYNX extras, ui-options.txt "gainHandleFollowsView".
//!
//! Port of `core/ClipHandle.h` (header-only in the C++).

use std::sync::atomic::{AtomicBool, Ordering};

static GAIN_FOLLOWS_VIEW: AtomicBool = AtomicBool::new(true);

pub fn gain_follows_view() -> bool {
    GAIN_FOLLOWS_VIEW.load(Ordering::Relaxed)
}

pub fn set_gain_follows_view(on: bool) {
    GAIN_FOLLOWS_VIEW.store(on, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn on_by_default_and_switches() {
        set_gain_follows_view(true);
        assert!(gain_follows_view()); // on since round 190ro
        set_gain_follows_view(false);
        assert!(!gain_follows_view()); // FL's fixed middle handle
        set_gain_follows_view(true);
        assert!(gain_follows_view());
    }
}

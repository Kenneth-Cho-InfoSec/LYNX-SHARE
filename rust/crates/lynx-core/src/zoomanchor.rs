//! Issue #276 (round 190qr), a LYNX extra (off by default): zooming keeps the song position where
//! it is on screen. Port of `core/ZoomAnchor.h`.

use std::sync::atomic::{AtomicBool, Ordering};

static AT_SONG_POSITION: AtomicBool = AtomicBool::new(false);

pub fn at_song_position() -> bool {
    AT_SONG_POSITION.load(Ordering::Relaxed)
}

pub fn set_at_song_position(on: bool) {
    AT_SONG_POSITION.store(on, Ordering::Relaxed);
}

// The x (in the view's own pixels) a zoom keeps in place: the song position's `song_x` when the
// extra is `on` and it lies in [left, right] (the visible grid), else `usual` (the mouse for the
// wheel, the view's centre for the keys).
pub fn anchor_x(on: bool, usual: f64, song_x: f64, left: f64, right: f64) -> f64 {
    if on && song_x >= left && song_x <= right { song_x } else { usual }
}

#[cfg(test)]
mod tests {
    use super::*;

    // issues190qr_276_zoom_anchor
    #[test]
    fn zoom_anchor() {
        assert!(!at_song_position()); // off by default: FL's zoom around the mouse
        assert_eq!(anchor_x(false, 300.0, 120.0, 0.0, 1000.0), 300.0);
        assert_eq!(anchor_x(true, 300.0, 120.0, 0.0, 1000.0), 120.0);
        assert_eq!(anchor_x(true, 300.0, -5.0, 0.0, 1000.0), 300.0); // the song position off view (left): as usual
        assert_eq!(anchor_x(true, 300.0, 1000.5, 0.0, 1000.0), 300.0); // (right)
        assert_eq!(anchor_x(true, 300.0, 1000.0, 0.0, 1000.0), 1000.0); // (on the edge: in view)
    }
}

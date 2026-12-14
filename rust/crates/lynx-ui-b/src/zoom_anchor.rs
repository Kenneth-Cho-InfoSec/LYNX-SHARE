//! Port of `src/core/ZoomAnchor.h`: the LYNX extra "Zoom around the song position" (off by default).
//!
//! With it on, the Playlist's and Piano roll's wheel / zoom keys keep the song position (the playhead)
//! where it is on screen while it is in view. Off view they zoom as usual (the mouse for the wheel,
//! the view's centre for the keys).

use std::sync::atomic::{AtomicBool, Ordering};

static AT_SONG_POSITION: AtomicBool = AtomicBool::new(false);

pub fn at_song_position() -> bool {
    AT_SONG_POSITION.load(Ordering::Relaxed)
}

pub fn set_at_song_position(on: bool) {
    AT_SONG_POSITION.store(on, Ordering::Relaxed);
}

/// The x (in the view's own pixels) a zoom keeps in place: the song position's `song_x` when the extra
/// is `on` and it lies in `[left, right]` (the visible grid), else `usual`.
pub const fn anchor_x(on: bool, usual: f64, song_x: f64, left: f64, right: f64) -> f64 {
    if on && song_x >= left && song_x <= right {
        song_x
    } else {
        usual
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/Issues274_190qrTests.inc
    #[test]
    fn issues190qr_276_zoom_anchor() {
        assert!(!at_song_position()); // off by default: FL's zoom around the mouse
        assert_eq!(anchor_x(false, 300.0, 120.0, 0.0, 1000.0), 300.0);
        assert_eq!(anchor_x(true, 300.0, 120.0, 0.0, 1000.0), 120.0);
        assert_eq!(anchor_x(true, 300.0, -5.0, 0.0, 1000.0), 300.0); // off view (left): as usual
        assert_eq!(anchor_x(true, 300.0, 1000.5, 0.0, 1000.0), 300.0); // (right)
        assert_eq!(anchor_x(true, 300.0, 1000.0, 0.0, 1000.0), 1000.0); // (on the edge: in view)
    }
}

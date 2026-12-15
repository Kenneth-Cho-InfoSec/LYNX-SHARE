//! Port of `src/core/SessionRing.h`: the Session ring's model (the coloured box around the part of
//! the Session grid a controller's pad matrix shows). Only the model: a surface moves it a track /
//! scene at a time or a whole page.
//!
//! Matching C++ test: `tests/ClipLaunch190kcTests.inc` `cliplaunch190kc_session_ring_model`.

/// The ring: its top-left slot and the surface's pad size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ring {
    pub track: i32,
    pub scene: i32,
    pub width: i32,
    pub height: i32,
}

impl Default for Ring {
    fn default() -> Self {
        // APC40: 8 x 5 (Push and Launchpad are 8 x 8).
        Self { track: 0, scene: 0, width: 8, height: 5 }
    }
}

/// The ring kept inside a grid of `tracks` x `scenes` (a grid smaller than the ring keeps it at 0).
pub fn clamped(mut r: Ring, tracks: i32, scenes: i32) -> Ring {
    r.width = r.width.max(1);
    r.height = r.height.max(1);
    r.track = r.track.clamp(0, (tracks - r.width).max(0));
    r.scene = r.scene.clamp(0, (scenes - r.height).max(0));
    r
}

/// Moved by `d_tracks` / `d_scenes` slots (a surface's arrows), kept inside the grid.
pub fn moved(mut r: Ring, d_tracks: i32, d_scenes: i32, tracks: i32, scenes: i32) -> Ring {
    r.track += d_tracks;
    r.scene += d_scenes;
    clamped(r, tracks, scenes)
}

/// A page further (Shift + arrow on most surfaces): the ring's own width / height.
pub fn paged(r: Ring, pages_right: i32, pages_down: i32, tracks: i32, scenes: i32) -> Ring {
    moved(r, pages_right * r.width, pages_down * r.height, tracks, scenes)
}

pub fn contains(r: &Ring, track: i32, scene: i32) -> bool {
    track >= r.track && track < r.track + r.width && scene >= r.scene && scene < r.scene + r.height
}

/// The grid slot under pad (column, row) of the surface; `None` when the pad is outside the ring.
pub fn slot_of(r: &Ring, column: i32, row: i32) -> Option<(i32, i32)> {
    if column < 0 || row < 0 || column >= r.width || row >= r.height {
        return None;
    }
    Some((r.track + column, r.scene + row))
}

/// The ring moved so that slot (track, scene) is inside it (the highlighted scene / selected track
/// followed), with the least movement.
pub fn reveal(mut r: Ring, track: i32, scene: i32, tracks: i32, scenes: i32) -> Ring {
    if track < r.track {
        r.track = track;
    } else if track >= r.track + r.width {
        r.track = track - r.width + 1;
    }
    if scene < r.scene {
        r.scene = scene;
    } else if scene >= r.scene + r.height {
        r.scene = scene - r.height + 1;
    }
    clamped(r, tracks, scenes)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Port of tests/ClipLaunch190kcTests.inc `cliplaunch190kc_session_ring_model`.
    #[test]
    fn cliplaunch190kc_session_ring_model() {
        let r = Ring::default(); // 8 x 5 at the top left
        assert!(contains(&r, 0, 0) && contains(&r, 7, 4) && !contains(&r, 8, 0) && !contains(&r, 0, 5));
        // kept inside a 15-track, 13-scene grid (the Patience set)
        assert_eq!(moved(r, 100, 100, 15, 13), Ring { track: 7, scene: 8, ..r });
        assert_eq!(moved(r, -3, -3, 15, 13), Ring { track: 0, scene: 0, ..r });
        assert_eq!(paged(r, 1, 1, 15, 13), Ring { track: 7, scene: 5, ..r });
        assert_eq!(slot_of(&Ring { track: 2, scene: 3, ..r }, 1, 4), Some((3, 7)));
        assert_eq!(slot_of(&r, 8, 0), None);
        assert_eq!(reveal(r, 10, 6, 15, 13), Ring { track: 3, scene: 2, ..r });
        // a grid smaller than the ring
        assert_eq!(clamped(Ring { track: 4, scene: 4, ..r }, 3, 2), Ring { track: 0, scene: 0, ..r });
    }
}

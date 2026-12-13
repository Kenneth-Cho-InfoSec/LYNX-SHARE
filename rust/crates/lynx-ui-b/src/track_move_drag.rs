//! Port of `src/core/TrackMoveDrag.h`: moving a Playlist track by dragging its header.
//!
//! A plain press on a header's plain area starts a move when the "drag moves tracks" extra is on
//! (the default), or when Alt is held. Ctrl/Shift keep FL's range selection, and the Simple layout's
//! headers never start a move. The actual reorder is the host's; this module is the decision.

/// Default for Settings > LYNX extras > "Drag a track header to move the track" (on = FL-exact off).
pub const PLAIN_DRAG_MOVES_DEFAULT: bool = true;

/// Whether a left press on a header's plain area (not its LED, buttons, arrow or resize band)
/// starts the move drag. A press that does not leave its row moves nothing, so a click stays a click.
pub const fn starts_move(
    alt: bool,
    ctrl: bool,
    shift: bool,
    plain_drag_on: bool,
    simple_headers: bool,
) -> bool {
    if simple_headers || ctrl || shift {
        return false;
    }
    alt || plain_drag_on
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/UxTracks190tpTests.inc
    #[test]
    fn uxtracks190tp_header_drag_rules() {
        // a plain press moves only with the extra on; Alt always; Ctrl/Shift keep FL's selections; Simple: never
        assert!(starts_move(false, false, false, true, false));
        assert!(!starts_move(false, false, false, false, false));
        assert!(starts_move(true, false, false, false, false));
        assert!(starts_move(true, false, false, true, false));
        assert!(!starts_move(false, true, false, true, false));
        assert!(!starts_move(false, false, true, true, false));
        assert!(!starts_move(true, true, false, true, false));
        assert!(!starts_move(false, false, false, true, true));
        assert!(!starts_move(true, false, false, true, true));
        assert_eq!(PLAIN_DRAG_MOVES_DEFAULT, true);
    }
}

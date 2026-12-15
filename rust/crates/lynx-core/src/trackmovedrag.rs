//! Issue #365 (round 190tp): moving a Playlist track by dragging its header. A plain drag moves the
//! track when the LYNX extra "playlist.dragMovesTracks" (`trackDragMoves`) is on; Alt+drag always
//! does; Ctrl / Shift keep FL's selections and the Simple layout's headers never move. Port of
//! `core/TrackMoveDrag.h`.

use std::sync::atomic::{AtomicBool, Ordering};

static PLAIN_DRAG_MOVES: AtomicBool = AtomicBool::new(true);

pub fn plain_drag_moves() -> bool {
    PLAIN_DRAG_MOVES.load(Ordering::Relaxed)
}

pub fn set_plain_drag_moves(on: bool) {
    PLAIN_DRAG_MOVES.store(on, Ordering::Relaxed);
}

// Whether a left press on a header's plain area (not its LED, buttons, arrow or resize band)
// starts the move drag. A press that does not leave its row moves nothing, so a click stays a
// click.
pub const fn starts_move(alt: bool, ctrl: bool, shift: bool, plain_drag_on: bool, simple_headers: bool) -> bool {
    if simple_headers || ctrl || shift {
        return false;
    }
    alt || plain_drag_on
}

#[cfg(test)]
mod tests {
    use super::*;

    // uxtracks190tp_header_drag_rules + uxtracks190tp_extras_listed_and_on (the track drag's lines)
    #[test]
    fn header_drag_rules() {
        // a plain press moves only with the extra on; Alt always; Ctrl / Shift keep FL's selections; Simple: never
        assert!(starts_move(false, false, false, true, false));
        assert!(!starts_move(false, false, false, false, false));
        assert!(starts_move(true, false, false, false, false));
        assert!(starts_move(true, false, false, true, false));
        assert!(!starts_move(false, true, false, true, false));
        assert!(!starts_move(false, false, true, true, false));
        assert!(!starts_move(true, true, false, true, false));
        assert!(!starts_move(false, false, false, true, true));
        assert!(!starts_move(true, false, false, true, true));
        use crate::extrasdefaults::default_on;
        assert!(default_on("playlist.dragMovesTracks"));
        assert_eq!(plain_drag_moves(), default_on("playlist.dragMovesTracks"));
    }
}

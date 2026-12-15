//! Round 190tb: the arrow keys' rule. In FL's Piano roll and Playlist the plain arrows scroll the view and
//! leave the selection; the LYNX extra "Arrow keys move the selection without Shift"
//! (`plainArrowsMove`) brings the plain arrows back to moving it in the Pattern layout. Port of
//! `core/ArrowKeys.h`.

use std::sync::atomic::{AtomicBool, Ordering};

static PLAIN_MOVES: AtomicBool = AtomicBool::new(false);

pub fn plain_moves() -> bool {
    PLAIN_MOVES.load(Ordering::Relaxed)
}

pub fn set_plain_moves(on: bool) {
    PLAIN_MOVES.store(on, Ordering::Relaxed);
}

// Whether an arrow key with no modifier scrolls the editor's view (FL) instead of moving the
// selection.
pub fn plain_scrolls(pattern_layout: bool) -> bool {
    pattern_layout && !plain_moves()
}

pub const PIANO_ROLL_ROWS_PER_KEY: i32 = 3; // FL: Up / Down = 54 px at 18 px a row
pub const PIANO_ROLL_PIXELS_PER_KEY: i32 = 3; // FL: Left / Right = 2-3 px

#[cfg(test)]
mod tests {
    use super::*;

    // details190tb_arrow_keys_scroll_in_the_pattern_layout (the rule and the extra's entry)
    #[test]
    fn arrow_keys_scroll_in_the_pattern_layout() {
        let was = plain_moves();
        set_plain_moves(false);
        assert!(plain_scrolls(true) && !plain_scrolls(false));
        set_plain_moves(true);
        assert!(!plain_scrolls(true) && !plain_scrolls(false));
        set_plain_moves(was);
        // the extra is listed, off by default (it changes what FL's keys do)
        use crate::extrasdefaults::default_on;
        use crate::lynxextras::ITEMS;
        assert!(ITEMS.iter().any(|i| i.id == "editing.plainArrowsMove" && i.settings_key == "ui-options.txt:plainArrowsMove"));
        assert!(!default_on("editing.plainArrowsMove"));
    }
}

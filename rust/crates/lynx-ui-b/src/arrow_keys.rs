//! Port of `src/core/ArrowKeys.h`: whether plain arrow keys scroll (FL Pattern layout) or move the selection.

use std::sync::atomic::{AtomicBool, Ordering};

pub const PIANO_ROLL_ROWS_PER_KEY: i32 = 3;
pub const PIANO_ROLL_PIXELS_PER_KEY: i32 = 3;

static PLAIN_MOVES: AtomicBool = AtomicBool::new(false);

pub fn plain_moves() -> bool {
    PLAIN_MOVES.load(Ordering::Relaxed)
}

pub fn set_plain_moves(on: bool) {
    PLAIN_MOVES.store(on, Ordering::Relaxed);
}

/// Whether an arrow key with no modifier scrolls the editor's view (FL) instead of moving the selection.
pub fn plain_scrolls(pattern_layout: bool) -> bool {
    pattern_layout && !plain_moves()
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/Details190tbTests.inc
    #[test]
    fn details190tb_arrow_keys_rule() {
        let was = plain_moves();
        set_plain_moves(false);
        assert!(plain_scrolls(true) && !plain_scrolls(false));
        set_plain_moves(true);
        assert!(!plain_scrolls(true) && !plain_scrolls(false));
        set_plain_moves(was);
        assert_eq!(PIANO_ROLL_ROWS_PER_KEY, 3);
        assert_eq!(PIANO_ROLL_PIXELS_PER_KEY, 3);
    }
}

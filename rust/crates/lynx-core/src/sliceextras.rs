//! Round 190st (issues #339, #340): the Playlist's Slice tool extras. Escape while the tool is held
//! drops the cut, and a hover line shows where a click would cut. Port of `core/SliceExtras.h`.

use std::sync::atomic::{AtomicBool, Ordering};

static ESCAPE_CANCELS: AtomicBool = AtomicBool::new(true);
static HOVER_LINE: AtomicBool = AtomicBool::new(true);

pub fn escape_cancels() -> bool {
    ESCAPE_CANCELS.load(Ordering::Relaxed)
}

pub fn set_escape_cancels(on: bool) {
    ESCAPE_CANCELS.store(on, Ordering::Relaxed);
}

pub fn hover_line() -> bool {
    HOVER_LINE.load(Ordering::Relaxed)
}

pub fn set_hover_line(on: bool) {
    HOVER_LINE.store(on, Ordering::Relaxed);
}

// FL 2026's line while the Slice tool is held: 1 px #72a3ff with an anti-aliased #3c77f2 column on
// its left. The hover line is the same at this alpha.
pub const LINE_COLOUR: u32 = 0xff72a3ff;
pub const LINE_EDGE_COLOUR: u32 = 0xff3c77f2;
pub const HOVER_ALPHA: f32 = 0.45;

#[cfg(test)]
mod tests {
    use super::*;

    // audioedit190st_slice_extras_listed_and_on (the slice extras' lines)
    #[test]
    fn slice_extras_listed_and_on() {
        use crate::extrasdefaults::{default_on, fl_exact_on};
        for id in ["playlist.sliceEscape", "playlist.sliceHoverLine"] {
            assert!(default_on(id) && !fl_exact_on(id));
        }
        assert_eq!(escape_cancels(), default_on("playlist.sliceEscape"));
        assert_eq!(hover_line(), default_on("playlist.sliceHoverLine"));
    }
}

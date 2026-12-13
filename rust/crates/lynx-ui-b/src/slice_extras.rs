//! Port of `src/core/SliceExtras.h`: the Playlist's Slice tool extras and guide line constants.

use std::sync::atomic::{AtomicBool, Ordering};

pub const ESCAPE_CANCELS_DEFAULT: bool = true;
pub const HOVER_LINE_DEFAULT: bool = true;

/// FL 2026's slice line colour while the Slice tool is held (`#72a3ff`).
pub const LINE_COLOUR: u32 = 0xff72_a3ff;
/// Anti-aliased left edge column colour (`#3c77f2`).
pub const LINE_EDGE_COLOUR: u32 = 0xff3c_77f2;
/// Alpha used for the hover preview line.
pub const HOVER_ALPHA: f32 = 0.45;

static ESCAPE_CANCELS: AtomicBool = AtomicBool::new(ESCAPE_CANCELS_DEFAULT);
static HOVER_LINE: AtomicBool = AtomicBool::new(HOVER_LINE_DEFAULT);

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

#[cfg(test)]
mod tests {
    use super::*;

    // tests/AudioEdit190stTests.inc
    #[test]
    fn audioedit190st_slice_extras_defaults_and_colours() {
        assert!(ESCAPE_CANCELS_DEFAULT);
        assert!(HOVER_LINE_DEFAULT);
        assert!(escape_cancels());
        assert!(hover_line());
        assert_eq!(LINE_COLOUR, 0xff72_a3ff);
        assert_eq!(LINE_EDGE_COLOUR, 0xff3c_77f2);
        assert!((HOVER_ALPHA - 0.45).abs() < 1.0e-6);
    }
}

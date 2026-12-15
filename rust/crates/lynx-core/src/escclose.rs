//! Issue #217 (round 190ng): Esc closes the focused window, with LYNX's first Esc clearing the
//! Playlist / Piano roll selection. Port of `core/EscClose.h`.

use std::sync::atomic::{AtomicBool, Ordering};

static ENABLED: AtomicBool = AtomicBool::new(true);
static CLEARS_SELECTION_FIRST: AtomicBool = AtomicBool::new(true);

// The switch (Settings › LYNX extras, "escClosesWindows"), on by default as in FL.
pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

// The LYNX extra "Esc clears the selection first" ("escClearsSelection"), on by default.
pub fn clears_selection_first() -> bool {
    CLEARS_SELECTION_FIRST.load(Ordering::Relaxed)
}

pub fn set_clears_selection_first(on: bool) {
    CLEARS_SELECTION_FIRST.store(on, Ordering::Relaxed);
}

// Esc on a docked or floating panel (Playlist, Channel rack, Piano roll, Mixer) that nothing else used.
pub fn closes_panel(on: bool, pattern_layout: bool, panel_shown: bool) -> bool {
    on && pattern_layout && panel_shown
}

pub fn clears_selection(has_selection: bool, clears_first: bool, closes_on: bool, pattern_layout: bool) -> bool {
    has_selection && (clears_first || !closes_on || !pattern_layout)
}

#[cfg(test)]
mod tests {
    use super::*;

    // issues190ng_esc_closes_the_focused_window (the pure lines)
    #[test]
    fn esc_closes_the_focused_window() {
        assert!(enabled()); // FL 2026: on by default
        assert!(closes_panel(true, true, true));
        assert!(!closes_panel(false, true, true)); // the switch off: windows stay
        assert!(!closes_panel(true, false, true)); // Clip-launch / Simple: their views stay
        assert!(!closes_panel(true, true, false)); // a hidden panel
    }

    // details190td_esc_clears_the_selection_first
    #[test]
    fn esc_clears_the_selection_first() {
        assert!(clears_selection_first()); // on by default (LYNX's #217)
        // on: a selection is cleared first
        assert!(clears_selection(true, true, true, true));
        // off, FL-exact: the Pattern layout's Esc closes the window and keeps the selection
        assert!(!clears_selection(true, false, true, true));
        // off, but nothing closes there (Clip-launch / Simple, or Esc closes nothing): the selection is still cleared
        assert!(clears_selection(true, false, true, false));
        assert!(clears_selection(true, false, false, true));
        // no selection: nothing to clear either way
        assert!(!clears_selection(false, true, true, true));
    }
}

//! Issue #323 (round 190se): what a double click on an audio file in the Browser does.
//!
//! Port of `src/core/BrowserDoubleClick.h`. FL previews on double click and adds nothing; LYNX's
//! "add a new channel" is the `browser.doubleClickAdds` extra, off by default, always on in the
//! Clip-launch layout (Live loads a double-clicked sample into the selected track). No JUCE.

use std::sync::atomic::{AtomicBool, Ordering};

use lynx_core::layoutstyle::{self, Style};

static DOUBLE_CLICK_ADDS: AtomicBool = AtomicBool::new(false);

/// The switch (Settings › LYNX extras), off by default.
pub fn double_click_adds() -> bool {
    DOUBLE_CLICK_ADDS.load(Ordering::Relaxed)
}

pub fn set_double_click_adds(on: bool) {
    DOUBLE_CLICK_ADDS.store(on, Ordering::Relaxed);
}

/// Does a double click on an audio file in the Browser add it to a new channel in this layout?
pub fn adds_on_double_click(switch_on: bool, style: Style) -> bool {
    switch_on || style == Style::ClipLaunch
}

pub fn adds_on_double_click_now() -> bool {
    adds_on_double_click(double_click_adds(), layoutstyle::current())
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/Issues190seTests.inc
    #[test]
    fn issue323_190se_double_click_adds_only_with_the_extra_or_in_clip_launch() {
        // off in a fresh profile, as FL
        set_double_click_adds(false);
        assert!(!double_click_adds());
        assert!(!adds_on_double_click(false, Style::Pattern));
        assert!(!adds_on_double_click(false, Style::Simple));
        assert!(adds_on_double_click(false, Style::ClipLaunch));
        assert!(
            adds_on_double_click(true, Style::Pattern)
                && adds_on_double_click(true, Style::Simple)
                && adds_on_double_click(true, Style::ClipLaunch)
        );
        // reset so other tests see the default
        set_double_click_adds(false);
    }
}

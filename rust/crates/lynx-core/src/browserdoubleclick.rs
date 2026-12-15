//! Issue #323 (round 190se): what a double click on an audio file in the Browser does. FL 2026
//! previews it and adds nothing; adding it to a new channel is the LYNX extra
//! "browser.doubleClickAdds", off by default, always on in the Clip-launch layout and following
//! the switch in the Simple layout. Port of `core/BrowserDoubleClick.h`.

use std::sync::atomic::{AtomicBool, Ordering};

use crate::layoutstyle::{self, Style};

static DOUBLE_CLICK_ADDS: AtomicBool = AtomicBool::new(false);

// The switch (Settings › LYNX extras), off by default.
pub fn double_click_adds() -> bool {
    DOUBLE_CLICK_ADDS.load(Ordering::Relaxed)
}

pub fn set_double_click_adds(on: bool) {
    DOUBLE_CLICK_ADDS.store(on, Ordering::Relaxed);
}

// Does a double click on an audio file in the Browser add it to a new channel in this layout?
pub fn adds_on_double_click(switch_on: bool, style: Style) -> bool {
    switch_on || style == Style::ClipLaunch
}

pub fn adds_on_double_click_now() -> bool {
    adds_on_double_click(double_click_adds(), layoutstyle::current())
}

#[cfg(test)]
mod tests {
    use super::*;

    // issue323_190se_double_click_adds_only_with_the_extra_or_in_clip_launch
    #[test]
    fn double_click_adds_only_with_the_extra_or_in_clip_launch() {
        use Style::{ClipLaunch, Pattern, Simple};
        assert!(!double_click_adds()); // off in a fresh profile, as FL
        assert!(!adds_on_double_click(false, Pattern));
        assert!(!adds_on_double_click(false, Simple));
        assert!(adds_on_double_click(false, ClipLaunch));
        assert!(adds_on_double_click(true, Pattern) && adds_on_double_click(true, Simple) && adds_on_double_click(true, ClipLaunch));
    }
}

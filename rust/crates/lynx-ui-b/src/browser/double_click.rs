//! Port of `src/core/BrowserDoubleClick.h`: what a double click on an audio file in the Browser does.
//!
//! FL previews on double click (and adds nothing). Live loads into the selected track. The
//! "browser.doubleClickAdds" extra (off by default) makes a double click add a new channel; the
//! Clip-launch layout always adds.

use lynx_core::layoutstyle::Style;

/// Default for the "browser.doubleClickAdds" extra (off in a fresh profile, as FL).
pub const DOUBLE_CLICK_ADDS_DEFAULT: bool = false;

/// Does a double click on an audio file in the Browser add it to a new channel in this layout?
pub const fn adds_on_double_click(switch_on: bool, style: Style) -> bool {
    switch_on || matches!(style, Style::ClipLaunch)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::layoutstyle::Style;

    // tests/Issues190seTests.inc
    #[test]
    fn issue323_190se_double_click_adds_only_with_the_extra_or_in_clip_launch() {
        assert!(!DOUBLE_CLICK_ADDS_DEFAULT); // off in a fresh profile, as FL
        assert!(!adds_on_double_click(false, Style::Pattern));
        assert!(!adds_on_double_click(false, Style::Simple));
        assert!(adds_on_double_click(false, Style::ClipLaunch));
        assert!(adds_on_double_click(true, Style::Pattern));
        assert!(adds_on_double_click(true, Style::Simple));
        assert!(adds_on_double_click(true, Style::ClipLaunch));
    }
}

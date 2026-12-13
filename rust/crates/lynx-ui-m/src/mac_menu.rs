//! Port of `src/core/MacMenuBar.h`: on macOS, the menu bar mode and a menu item's title / shortcut split, without
//! JUCE.
//!
//! Test from `tests/Batch292Tests190sw.inc`.

use lynx_platform::modmap::Os;

/// Where the menus go: the Mac menu bar only, both, or the in-window row only.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    SystemBar,
    Both,
    Window,
}

impl Mode {
    pub const fn value(self) -> i32 {
        match self {
            Mode::SystemBar => 0,
            Mode::Both => 1,
            Mode::Window => 2,
        }
    }
}

/// A saved `macMenuBar` value: only 0, 1 and 2 mean anything.
pub fn clamp(v: i32) -> Mode {
    match v {
        1 => Mode::Both,
        2 => Mode::Window,
        _ => Mode::SystemBar,
    }
}

/// Whether the menus go to the system menu bar.
pub const fn system_bar(mode: Mode, os: Os) -> bool {
    matches!(os, Os::Mac) && !matches!(mode, Mode::Window)
}

/// Whether the in-window menu row shows.
pub const fn window_row(mode: Mode, os: Os) -> bool {
    !matches!(os, Os::Mac) || !matches!(mode, Mode::SystemBar)
}

/// A menu item's text split into its title and its shortcut's display string.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Split {
    pub title: String,
    pub shortcut: String,
}

/// A menu item's text as LYNX writes it: the title, a tab, then the shortcut. The system menu bar shows the shortcut
/// itself, so the text loses its tail.
pub fn split(text: &str) -> Split {
    match text.find('\t') {
        None => Split { title: text.to_owned(), shortcut: String::new() },
        Some(tab) => Split {
            title: text[..tab].trim_end().to_owned(),
            shortcut: text[tab + 1..].trim_start().to_owned(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn issue322_190sw_the_menu_bar_mode_and_the_shortcut_split() {
        assert_eq!(Mode::default(), Mode::SystemBar); // (the default: macOS's menu bar)
        assert!(system_bar(Mode::SystemBar, Os::Mac) && !window_row(Mode::SystemBar, Os::Mac));
        assert!(system_bar(Mode::Both, Os::Mac) && window_row(Mode::Both, Os::Mac));
        assert!(!system_bar(Mode::Window, Os::Mac) && window_row(Mode::Window, Os::Mac));
        for os in [Os::Windows, Os::Linux] {
            for m in [Mode::SystemBar, Mode::Both, Mode::Window] {
                assert!(!system_bar(m, os) && window_row(m, os));
            }
        }
        assert_eq!(clamp(0), Mode::SystemBar);
        assert_eq!(clamp(1), Mode::Both);
        assert_eq!(clamp(2), Mode::Window);
        assert_eq!(clamp(7), Mode::SystemBar);
        assert_eq!(clamp(-1), Mode::SystemBar);
        let a = split("Save\t\u{2318}S");
        assert_eq!((a.title.as_str(), a.shortcut.as_str()), ("Save", "\u{2318}S"));
        let b = split("Undo  \t  Ctrl+Z");
        assert_eq!((b.title.as_str(), b.shortcut.as_str()), ("Undo", "Ctrl+Z"));
        let c = split("Pattern");
        assert_eq!((c.title.as_str(), c.shortcut.as_str()), ("Pattern", ""));
    }
}

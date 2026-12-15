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
            // the C++ pops / erases only ' ', not every kind of whitespace
            title: text[..tab].trim_end_matches(' ').to_owned(),
            shortcut: text[tab + 1..].trim_start_matches(' ').to_owned(),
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

    /// `clamp` maps every saved value to one of the three modes, and a mode is already clamped.
    #[test]
    fn issue322_every_saved_value_has_one_mode() {
        for v in (-5..=5).chain([i32::MIN, i32::MAX]) {
            let m = clamp(v);
            let want = match v {
                1 => Mode::Both,
                2 => Mode::Window,
                _ => Mode::SystemBar,
            };
            assert_eq!(m, want, "{v}");
            assert_eq!(clamp(m.value()), m);
        }
        assert_eq!(Mode::default(), Mode::SystemBar);
        assert_eq!((Mode::SystemBar.value(), Mode::Both.value(), Mode::Window.value()), (0, 1, 2));
    }

    /// The two questions are the C++'s: the bar is macOS only, the row hides only on macOS with the bar alone.
    #[test]
    fn issue322_bar_and_row_laws() {
        for m in [Mode::SystemBar, Mode::Both, Mode::Window] {
            for os in [Os::Mac, Os::Windows, Os::Linux] {
                let (bar, row) = (system_bar(m, os), window_row(m, os));
                assert!(bar || row, "both gone: {m:?} {os:?}");
                assert_eq!(bar, matches!(os, Os::Mac) && m != Mode::Window);
                assert_eq!(row, !(matches!(os, Os::Mac) && m == Mode::SystemBar));
                assert_eq!(bar && row, matches!(os, Os::Mac) && m == Mode::Both);
            }
        }
    }

    /// `split`: the first tab only, and exactly the spaces around it go (the C++ pops / erases `' '`).
    #[test]
    fn issue322_split_edges() {
        for (text, title, shortcut) in [
            ("", "", ""),
            ("Pattern", "Pattern", ""),
            ("  Pattern  ", "  Pattern  ", ""), // no tab: untouched
            ("\tCmd", "", "Cmd"),
            ("Cmd\t", "Cmd", ""),
            ("A\tB\tC", "A", "B\tC"), // only the first tab splits
            ("A  B\t  C  D", "A  B", "C  D"),
            ("A\t\tB", "A", "\tB"), // a tab is not a space
            ("A\n\tX", "A\n", "X"), // nor is a newline
        ] {
            let s = split(text);
            assert_eq!((s.title.as_str(), s.shortcut.as_str()), (title, shortcut), "{text:?}");
        }
    }
}

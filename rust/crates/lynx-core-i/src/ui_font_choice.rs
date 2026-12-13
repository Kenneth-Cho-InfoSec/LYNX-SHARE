//! Port of `src/core/UiFontChoice.h`: Settings › General › Interface font (round 179a).
//!
//! What a saved choice means at start-up. An empty result is the platform's default font: nothing saved, or a font
//! that is no longer installed (the choice stays in the file, so it works again when the font comes back). No message:
//! a missing font is not worth an error.

/// Resolves a saved interface-font name against the set of currently installed fonts.
///
/// Trims leading and trailing ASCII spaces, tabs, CR, and LF (matching C++ `isSpace`), then returns the trimmed name
/// if it is non-empty and `installed(trimmed)` returns `true`, or an empty `String` otherwise.
pub fn choose_ui_font<F>(saved: &str, mut installed: F) -> String
where
    F: FnMut(&str) -> bool,
{
    let trimmed = saved.trim_matches(|c| matches!(c, ' ' | '\t' | '\r' | '\n'));
    if !trimmed.is_empty() && installed(trimmed) {
        trimmed.to_owned()
    } else {
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/UiFont179aTests.inc: uifont179a_saved_font_is_used_when_installed
    #[test]
    fn saved_font_is_used_when_installed() {
        let installed = |name: &str| name == "Noto Sans";
        assert_eq!(choose_ui_font("Noto Sans", installed), "Noto Sans");
        assert_eq!(choose_ui_font(" Noto Sans\r\n", installed), "Noto Sans"); // (a file edited by hand)
    }

    // tests/UiFont179aTests.inc: uifont179a_missing_or_blank_font_means_the_default
    #[test]
    fn missing_or_blank_font_means_the_default() {
        let installed = |name: &str| name == "Noto Sans";
        assert!(choose_ui_font("Gone Font", installed).is_empty());
        assert!(choose_ui_font("", installed).is_empty());
        assert!(choose_ui_font(" \n", installed).is_empty());
    }

    #[test]
    fn blank_input_does_not_query_installed_and_unicode_is_preserved() {
        let mut queried = false;
        assert!(choose_ui_font(" \t\r\n ", |_| {
            queried = true;
            true
        })
        .is_empty());
        assert!(!queried);

        assert_eq!(choose_ui_font("\t Noto Sans JP \n", |n| n == "Noto Sans JP"), "Noto Sans JP");
        assert_eq!(choose_ui_font("日本語フォント\r\n", |n| n == "日本語フォント"), "日本語フォント");
    }
}

//! Settings › General › Interface font (round 179a): what a saved choice means at start-up. An
//! empty result is the platform's default font: nothing saved, or a font that is no longer
//! installed (the choice stays in the file, so it works again when the font comes back). Port of
//! `core/UiFontChoice.h`.

// The saved name without its surrounding whitespace, when it is installed; "" otherwise.
pub fn choose_ui_font<F: Fn(&str) -> bool>(saved: &str, installed: F) -> String {
    let saved = saved.trim_matches(|c| c == ' ' || c == '\t' || c == '\r' || c == '\n');
    if !saved.is_empty() && installed(saved) {
        saved.to_string()
    } else {
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn installed(name: &str) -> bool {
        name == "Noto Sans"
    }

    // uifont179a_saved_font_is_used_when_installed
    #[test]
    fn saved_font_is_used_when_installed() {
        assert_eq!(choose_ui_font("Noto Sans", installed), "Noto Sans");
        assert_eq!(choose_ui_font(" Noto Sans\r\n", installed), "Noto Sans"); // (a file edited by hand)
    }

    // uifont179a_missing_or_blank_font_means_the_default
    #[test]
    fn missing_or_blank_font_means_the_default() {
        assert!(choose_ui_font("Gone Font", installed).is_empty());
        assert!(choose_ui_font("", installed).is_empty());
        assert!(choose_ui_font(" \n", installed).is_empty());
    }
}

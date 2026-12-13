//! Port of the JUCE-free helpers of `src/ui/MenuCustomUi.cpp`: an item's key from its shown text.

use crate::i18n;
use crate::menu_custom;
use crate::menu_mnemonic;

/// "Text\tCtrl+S" -> "Text"; the mnemonic mark out.
pub fn plain_text(shown: &str) -> String {
    let text = match shown.find('\t') {
        Some(tab) => &shown[..tab],
        None => shown,
    };
    text.replace(menu_mnemonic::MARK, "").trim().to_owned()
}

/// "Metronome volume (100% (0.0 dB))..." -> "Metronome volume...": the bracket that closes the text (before a
/// closing "...").
pub fn without_bracket_value(text: &str) -> String {
    let dots = text.ends_with("...");
    let body = if dots { &text[..text.len() - 3] } else { text };
    if !body.ends_with(')') {
        return text.to_owned();
    }
    let chars: Vec<(usize, char)> = body.char_indices().collect();
    let mut depth = 0;
    for at in (1..chars.len()).rev() {
        let (_, c) = chars[at];
        if c == ')' {
            depth += 1;
        } else if c == '(' {
            depth -= 1;
            if depth == 0 {
                let before = chars[at - 1].1;
                if before == ' ' {
                    return format!("{}{}", body[..chars[at - 1].0].trim(), if dots { "..." } else { "" });
                }
                return text.to_owned();
            }
        }
    }
    text.to_owned()
}

fn english_of(text: &str) -> String {
    let mut key = i18n::english(text);
    if key == text && text.contains('&') {
        // (a menu mnemonic's marker: the key has none)
        key = i18n::english(&text.replace('&', ""));
    }
    key
}

/// An item's key: its English text without the shortcut and the mnemonic marker, and without a value in brackets at
/// its end ("New (Basic with limiter)" → "New"), so the edit outlives a change of language or of the value.
pub fn key_of(shown_text: &str) -> String {
    let text = plain_text(shown_text);
    let mut english = english_of(&text);
    if english != text {
        english = without_bracket_value(&english); // (a known text: its English, without a value at its end)
    } else {
        english = english_of(&without_bracket_value(&text)); // (a text with a value filled in: its start)
    }
    menu_custom::clean(&english)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_texts() {
        assert_eq!(plain_text("Open...\tCtrl+O"), "Open...");
        assert_eq!(plain_text(&format!("{mark}Save", mark = menu_mnemonic::MARK)), "Save");
        assert_eq!(plain_text("  spaced  "), "spaced");
    }

    #[test]
    fn bracket_values_go() {
        assert_eq!(without_bracket_value("Metronome volume (100% (0.0 dB))..."), "Metronome volume...");
        assert_eq!(without_bracket_value("Level (50%)"), "Level");
        assert_eq!(without_bracket_value("No bracket"), "No bracket");
        assert_eq!(without_bracket_value("Open (1) (2)"), "Open (1)");
        // a bracket not after a space stays (it is part of the text)
        assert_eq!(without_bracket_value("Level(50%)"), "Level(50%)");
        assert_eq!(without_bracket_value("x (a) y"), "x (a) y");
    }

    #[test]
    fn keys() {
        assert_eq!(key_of("Open...\tCtrl+O"), "Open...");
        assert_eq!(key_of("New (Basic with limiter)"), "New");
        assert_eq!(key_of(&format!("{mark}Save", mark = menu_mnemonic::MARK)), "Save");
        assert_eq!(key_of("Tab\tkey"), "Tab");
        assert_eq!(key_of("a\tb\nc"), "a");
    }
}

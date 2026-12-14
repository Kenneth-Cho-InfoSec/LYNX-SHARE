//! Port of `src/core/MenuMnemonic.h`: menu accelerator letters, without JUCE.

/// The mark put before the accelerator letter (U+0001).
pub const MARK: char = '\u{1}';

/// `text` with the mark before the letter `key` (ASCII letter or digit). Text after a tab (a shortcut column) is left
/// alone. Text that already has a mark is returned unchanged.
pub fn apply(text: &str, key: char) -> String {
    if text.contains(MARK) || !key.is_ascii_alphanumeric() {
        return text.to_owned();
    }
    let (label, rest) = match text.find('\t') {
        Some(tab) => (&text[..tab], &text[tab..]),
        None => (text, ""),
    };
    let lower = key.to_ascii_lowercase();
    let matches = |c: char| c.to_ascii_lowercase() == lower;

    let bytes = label.as_bytes();
    let mut at = None;
    for (i, c) in label.char_indices() {
        // a word's first letter first
        if matches(c)
            && (i == 0 || matches!(bytes[i - 1], b' ' | b'(' | b'-' | b'/'))
        {
            at = Some(i);
            break;
        }
    }
    if at.is_none() {
        at = label.char_indices().find(|(_, c)| matches(*c)).map(|(i, _)| i);
    }
    if let Some(at) = at {
        return format!("{}{}{}{}", &label[..at], MARK, &label[at..], rest);
    }
    // not in the translation: "Text (K)", the mark on the key
    let shown = key.to_ascii_uppercase();
    format!("{label} ({MARK}{shown}){rest}")
}

/// `text` without the mark; the byte index (in the result) of the marked character, or -1.
pub fn strip(text: &str) -> (String, i32) {
    let at = text.find(MARK);
    let index = match at {
        Some(at) if at + 1 < text.len() => at as i32,
        _ => -1,
    };
    (text.chars().filter(|c| *c != MARK).collect(), index)
}

/// The key of a marked text (lower case), or 0.
pub fn key_of(text: &str) -> char {
    match text.find(MARK) {
        Some(at) if at + 1 < text.len() => text[at + 1..].chars().next().unwrap().to_ascii_lowercase(),
        _ => '\0',
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_a_word_letter_first() {
        // tests/Rack170aTests.inc: rack170a_menu_mnemonics
        assert_eq!(apply("Delete...", 'D'), format!("{MARK}Delete..."));
        assert_eq!(apply("Cut\tCtrl+X", 't'), format!("Cu{MARK}t\tCtrl+X"));
        assert_eq!(apply("Copy", 'o'), format!("C{MARK}opy"));
        // a word's first letter is preferred ("Receive &notes from")
        assert_eq!(apply("Receive notes from", 'n'), format!("Receive {MARK}notes from"));
        assert_eq!(apply("Fill each 4 steps", '4'), format!("Fill each {MARK}4 steps"));
        // a translation without the letter: FL's key in brackets
        assert_eq!(apply("Excluir...", 'D'), format!("Excluir... ({MARK}D)"));
        assert_eq!(apply("Excluir...\tAlt+Del", 'D'), format!("Excluir... ({MARK}D)\tAlt+Del"));
        // UTF-8 text is never split
        assert_eq!(apply("Löschen", 'l'), format!("{MARK}Löschen"));
        // a word's first letter is preferred over an earlier letter inside a word
        assert_eq!(apply("Clone", 'o'), format!("Cl{MARK}one"));
        assert_eq!(apply("Save\tCtrl+S", 'S'), format!("{MARK}Save\tCtrl+S"));
        assert_eq!(apply("Save", 'S'), format!("{MARK}Save"));
        // already marked / no key: unchanged
        assert_eq!(apply(&apply("Paste", 'p'), 'a'), apply("Paste", 'p'));
        assert_eq!(apply("already\u{1}marked", 'a'), "already\u{1}marked");
        assert_eq!(apply("Copy", ' '), "Copy");
    }

    #[test]
    fn strips_and_reads_the_key() {
        let marked = apply("Copy", 'p');
        assert_eq!(strip(&marked), ("Copy".to_owned(), 2));
        assert_eq!(key_of(&marked), 'p');
        assert_eq!(strip("plain"), ("plain".to_owned(), -1));
        assert_eq!(key_of("plain"), '\0');
    }
}

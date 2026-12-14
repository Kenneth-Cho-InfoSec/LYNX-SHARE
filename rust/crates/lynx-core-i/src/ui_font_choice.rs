//! Port of `src/core/UiFontChoice.h`: Settings › General › Interface font (round 179a).
//!
//! What a saved choice means at start-up. An empty result is the platform's default font: nothing saved, or a font
//! that is no longer installed (the choice stays in the file, so it works again when the font comes back). No message:
//! a missing font is not worth an error.

/// Resolves a saved interface-font name against the set of currently installed fonts.
///
/// Trims leading and trailing ASCII spaces, tabs, CR, and LF (matching C++ `isSpace`), then returns the trimmed name
/// if it is non-empty and `installed(trimmed)` returns `true`, or an empty `String` otherwise.
///
/// No case folding happens here: the trimmed name reaches `installed` verbatim. The C++ caller
/// (Theme.cpp `applyInterfaceFont`) passes `StringArray::contains` with its default
/// `ignoreCase = false`, i.e. an exact, case-sensitive match; a caller wanting any other
/// comparison owns it in the predicate.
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

    // Small LCG, no proptest dependency (same approach as font_metrics / text_fit).
    fn lcg(state: &mut u64) -> u32 {
        *state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (*state >> 33) as u32
    }

    fn generated_string(state: &mut u64, len: usize) -> String {
        // ASCII whitespace the C++ trims, ordinary characters, and multi-byte Unicode.
        const PIECES: [&str; 12] = ["a", "Z", " ", "\t", "\r", "\n", "\u{b}", "\u{c}", "é", "日", "\u{a0}", "\u{3000}"];
        (0..len).map(|_| PIECES[lcg(state) as usize % PIECES.len()]).collect()
    }

    fn trimmed(s: &str) -> &str {
        s.trim_matches(|c| matches!(c, ' ' | '\t' | '\r' | '\n'))
    }

    #[test]
    fn arbitrary_names_never_panic_and_return_the_trimmed_name_or_empty() {
        let mut state = 0x9e37_79b9_7f4a_7c15;
        for case in 0..2000 {
            let len = (lcg(&mut state) % 16) as usize;
            let saved = generated_string(&mut state, len);
            let mode = lcg(&mut state) % 3;
            let len = (lcg(&mut state) % 6) as usize;
            let wanted = generated_string(&mut state, len);
            let mut calls = 0;
            let got = choose_ui_font(&saved, |name| {
                calls += 1;
                assert!(!name.is_empty(), "the installed check got a blank name");
                assert_eq!(name, trimmed(&saved), "the installed check got an untrimmed name");
                match mode {
                    0 => name == wanted,
                    1 => true,
                    _ => false,
                }
            });
            assert!(calls <= 1, "case {case}: the installed check ran {calls} times");
            assert_eq!(calls == 1, !trimmed(&saved).is_empty(), "case {case}: check ran iff non-blank");
            if trimmed(&saved).is_empty() || mode == 2 || (mode == 0 && trimmed(&saved) != wanted) {
                assert!(got.is_empty(), "case {case}: expected the default font");
            } else {
                assert_eq!(got, trimmed(&saved), "case {case}: expected the trimmed name");
            }
        }
    }

    #[test]
    fn only_ascii_space_tab_cr_lf_are_trimmed_and_trimming_is_idempotent() {
        let mut state = 0x1234_5678_9abc_def1;
        for _ in 0..500 {
            let len = (lcg(&mut state) % 20) as usize;
            let saved = generated_string(&mut state, len);
            let once = choose_ui_font(&saved, |_| true);
            let twice = choose_ui_font(&once, |_| true);
            assert_eq!(once, twice, "trimming is idempotent");
            assert_eq!(once.is_empty(), trimmed(&saved).is_empty());
            assert_eq!(once.len(), trimmed(&saved).len());
            assert!(!once.starts_with([' ', '\t', '\r', '\n']));
            assert!(!once.ends_with([' ', '\t', '\r', '\n']));
        }
        // Unicode whitespace is not ASCII space, so the C++ (and the port) keeps it.
        assert_eq!(choose_ui_font("\u{a0}Noto\u{3000}", |_| true), "\u{a0}Noto\u{3000}");
    }

    // Case pin: this port (and the C++ caller, StringArray::contains with ignoreCase=false)
    // never folds case. The predicate sees the name verbatim, so Turkish dotted I, sharp S
    // and accented capitals are distinct from their ASCII/case counterparts.
    #[test]
    fn font_name_case_is_preserved_and_never_folded_here() {
        // an exact predicate rejects every other casing, and sees the saved casing untouched
        for (saved, installed_as) in [
            ("nOtO SaNs", "Noto Sans"),
            ("NOTO SANS", "Noto Sans"),
            ("İstanbul", "istanbul"),   // U+0130 vs ASCII i: no fold makes these equal
            ("STRASSE", "straße"),      // ß never becomes SS (or ss) here
            ("straße", "STRASSE"),
            ("CAFÉ", "café"),
            ("Café", "CAFÉ"),
        ] {
            let mut seen = String::new();
            let got = choose_ui_font(saved, |n| {
                seen = n.to_owned();
                n == installed_as
            });
            assert_eq!(seen, saved, "{saved} -> {installed_as}");
            assert!(got.is_empty(), "{saved} -> {installed_as}");
            // and the verbatim name passes an exact predicate unchanged, case and all
            assert_eq!(choose_ui_font(saved, |n| n == saved), saved);
        }
        // a caller folding ASCII-only still cannot equate İ/i or ß/ss through this function:
        // the predicate receives the original bytes, its comparison is its own
        assert!(choose_ui_font("İstanbul", |n| n.eq_ignore_ascii_case("istanbul")).is_empty());
        assert!(choose_ui_font("STRASSE", |n| n.eq_ignore_ascii_case("straße")).is_empty());
        assert_eq!(choose_ui_font("nOtO SaNs", |n| n.eq_ignore_ascii_case("Noto Sans")), "nOtO SaNs");
    }

    // Trim pin (UiFontChoice.h's own isSpace lambda, not JUCE trim): space/tab/CR/LF come off
    // both ends; vertical tab, form feed (both trimmed by JUCE's trim, see label_font) and every
    // Unicode space/separator stay, and the installed check sees them.
    #[test]
    fn edge_characters_outside_space_tab_cr_lf_are_never_trimmed() {
        for c in [' ', '\t', '\r', '\n'] {
            assert_eq!(choose_ui_font(&format!("{c}{c}Noto Sans{c}\n"), |n| n == "Noto Sans"), "Noto Sans", "{c:?}");
        }
        for c in ['\u{b}', '\u{c}', '\u{a0}', '\u{200b}', '\u{2007}', '\u{2028}', '\u{2029}', '\u{3000}', '\u{feff}', '\u{85}'] {
            let padded = format!("{c}Noto Sans{c}");
            let mut seen = String::new();
            let got = choose_ui_font(&padded, |n| {
                seen = n.to_owned();
                n == padded
            });
            assert_eq!(got, padded, "{c:?}");
            assert_eq!(seen, padded, "{c:?}: the check must see the untrimmed name");
            // an edge-only name is not blank: it is queried and kept when installed
            let edge_only = c.to_string();
            assert_eq!(choose_ui_font(&edge_only, |n| n == edge_only), edge_only, "{c:?}");
            // trimmable padding outside untrimmable padding still comes off first
            assert_eq!(choose_ui_font(&format!(" \t{c}Noto{c}\r\n"), |n| n == format!("{c}Noto{c}")), format!("{c}Noto{c}"), "{c:?}");
        }
    }
}

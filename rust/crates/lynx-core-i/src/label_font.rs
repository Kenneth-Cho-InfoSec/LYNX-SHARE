//! Port of the pure decision in `src/ui/LabelFont.h` + `src/ui/Theme.cpp` (round 190je):
//! Settings > General > "Condensed labels (FL style)".
//!
//! Off (the default): `labelFont(size, bold)` is `font(size, bold)` itself, pixel for pixel
//! (kind 0 plain, kind 1 bold in `Theme.cpp`'s `cachedFont` codes).
//! On: the condensed face, a step larger (kind 3, or kind 4 when bold), because Open Sans
//! Condensed is about 80 % as wide, so the text keeps its width.
//!
//! JUCE-facing parts stay in the C++: building the `juce::Font`, loading the condensed
//! typefaces (`condensedFace`), the font cache `labelFont` reads, and the settings file
//! path (`platform::settingsFile("ui-condensed-labels.txt")`). What is ported here is every
//! decision those layers make: the 1.15 size step, the kind choice, when a change clears
//! the font cache, the saved-file text, and the start-up rule in `Main.cpp`
//! (`--condensedlabels` for one run, or the saved choice).

/// The size step for condensed labels (`condensedScale` in `Theme.cpp`).
pub const CONDENSED_SCALE: f32 = 1.15;
/// The settings file holding the saved choice (`ui-condensed-labels.txt`).
pub const CONDENSED_LABELS_FILE: &str = "ui-condensed-labels.txt";
/// The file's whole text when the choice is saved on; off saves by deleting the file.
pub const SAVED_ON_TEXT: &str = "1";

/// `cachedFont` kind codes from `Theme.cpp`: 0 plain, 1 bold, 3 condensed, 4 condensed bold.
pub const KIND_PLAIN: u8 = 0;
pub const KIND_BOLD: u8 = 1;
pub const KIND_CONDENSED: u8 = 3;
pub const KIND_CONDENSED_BOLD: u8 = 4;

/// The font `labelFont(size, bold)` decides on: a size and a `cachedFont` kind.
///
/// Off: `(size, bold ? KIND_BOLD : KIND_PLAIN)` -- passed to `font()`, whose own
/// bold-text promotion (`textsize::boldFor`) is Theme's, not this rule's.
/// On: `(size * CONDENSED_SCALE, bold ? KIND_CONDENSED_BOLD : KIND_CONDENSED)`,
/// with no `font()` promotion on that path, as in the C++.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LabelFontChoice {
    pub size: f32,
    pub kind: u8,
}

/// `labelFont(size, bold)` with the condensed-labels switch at `condensed_on`.
pub fn label_font_choice(size: f32, bold: bool, condensed_on: bool) -> LabelFontChoice {
    if condensed_on {
        LabelFontChoice {
            size: size * CONDENSED_SCALE,
            kind: if bold { KIND_CONDENSED_BOLD } else { KIND_CONDENSED },
        }
    } else {
        LabelFontChoice { size, kind: if bold { KIND_BOLD } else { KIND_PLAIN } }
    }
}

/// The switch itself (`condensedOn` in `Theme.cpp`, off at start-up until `Main.cpp` sets it).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CondensedLabels {
    on: bool,
}

impl CondensedLabels {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn condensed_labels(&self) -> bool {
        self.on
    }

    /// `setCondensedLabels(on)`: returns true when the value changed -- the only case in
    /// which the C++ clears the font cache.
    pub fn set_condensed_labels(&mut self, on: bool) -> bool {
        let changed = on != self.on;
        self.on = on;
        changed
    }
}

fn trimmed(text: &str) -> &str {
    // JUCE 8.0.4 String::trim(): CharPointer_UTF8::isWhitespace -> iswspace(wchar) in the
    // process "C" locale (LYNX sets no locale) = space + '\t'..='\r' (9..=13: tab, LF, VT, FF,
    // CR). The char overload is the same set (`c == ' ' || 9 <= c <= 13`). Distinct from
    // UiFontChoice.h's own isSpace (space/tab/CR/LF), which ui_font_choice.rs keeps.
    text.trim_matches(|c| matches!(c, ' ' | '\t' | '\n' | '\u{b}' | '\u{c}' | '\r'))
}

/// `savedCondensedLabels()` over the settings file's text: trimmed text equals `"1"`.
/// A missing or empty file reads as `""` in the C++, hence off.
pub fn saved_condensed_labels(file_text: Option<&str>) -> bool {
    trimmed(file_text.unwrap_or_default()) == SAVED_ON_TEXT
}

/// `saveCondensedLabels(on)` as file contents: `Some("1")` writes the file, `None` deletes it.
pub fn condensed_labels_file_text(on: bool) -> Option<&'static str> {
    if on {
        Some(SAVED_ON_TEXT)
    } else {
        None
    }
}

/// The start-up rule (`Main.cpp`): `--condensedlabels` for one run, or the saved choice.
pub fn startup_condensed_labels(condensed_flag: bool, saved_file_text: Option<&str>) -> bool {
    condensed_flag || saved_condensed_labels(saved_file_text)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Theme.cpp labelFont: off is font(size, bold) itself; on is condensed, a step larger.
    #[test]
    fn off_keeps_the_size_and_the_plain_or_bold_kind() {
        assert_eq!(label_font_choice(13.0, false, false), LabelFontChoice { size: 13.0, kind: KIND_PLAIN });
        assert_eq!(label_font_choice(13.0, true, false), LabelFontChoice { size: 13.0, kind: KIND_BOLD });
        assert_eq!(label_font_choice(0.0, false, false).size, 0.0);
    }

    #[test]
    fn on_scales_by_1_15_and_takes_the_condensed_kinds() {
        let plain = label_font_choice(20.0, false, true);
        assert_eq!(plain.kind, KIND_CONDENSED);
        assert!((plain.size - 23.0).abs() < 1e-6, "{}", plain.size);
        let bold = label_font_choice(20.0, true, true);
        assert_eq!(bold.kind, KIND_CONDENSED_BOLD);
        assert_eq!(bold.size, plain.size);
        // the same f32 multiply the C++ does, bit for bit, for any size
        for size in [9.0f32, 13.0, 16.25, 100.0, -5.0, 0.0] {
            assert_eq!(label_font_choice(size, false, true).size.to_bits(), (size * CONDENSED_SCALE).to_bits());
        }
        assert!(label_font_choice(f32::INFINITY, false, true).size.is_infinite());
        assert!(label_font_choice(f32::NAN, false, true).size.is_nan());
    }

    // Theme.cpp savedCondensedLabels: loadFileAsString().trim() == "1"; save writes "1" or deletes.
    #[test]
    fn saved_choice_is_the_trimmed_text_1() {
        assert!(saved_condensed_labels(Some("1")));
        assert!(saved_condensed_labels(Some(" 1\r\n"))); // (a file edited by hand)
        assert!(saved_condensed_labels(Some("\t1 ")));
        assert!(!saved_condensed_labels(None)); // (no file: off)
        assert!(!saved_condensed_labels(Some("")));
        assert!(!saved_condensed_labels(Some(" \n")));
        assert!(!saved_condensed_labels(Some("0")));
        assert!(!saved_condensed_labels(Some("10")));
        assert!(!saved_condensed_labels(Some("1 0")));
        assert!(!saved_condensed_labels(Some("yes")));
        assert!(!saved_condensed_labels(Some("\u{FF11}"))); // (fullwidth 1 is not "1")
        assert_eq!(condensed_labels_file_text(true), Some("1"));
        assert_eq!(condensed_labels_file_text(false), None);
        // round trip: what save writes is what saved reads back
        assert!(saved_condensed_labels(condensed_labels_file_text(true)));
        assert!(!saved_condensed_labels(condensed_labels_file_text(false)));
    }

    // Theme.cpp setCondensedLabels: the font cache clears only when the value changes.
    #[test]
    fn setting_the_same_value_changes_nothing() {
        let mut labels = CondensedLabels::new();
        assert!(!labels.condensed_labels());
        assert!(!labels.set_condensed_labels(false)); // (already off: no clear)
        assert!(labels.set_condensed_labels(true));
        assert!(labels.condensed_labels());
        assert!(!labels.set_condensed_labels(true));
        assert!(labels.set_condensed_labels(false));
        assert!(!labels.condensed_labels());
    }

    // Main.cpp start-up: --condensedlabels for one run, or the saved choice.
    // Duplicate audit: two settings models carry this switch as a plain bool defaulting off
    // (crates/lynx-ui-c/src/settings_pages.rs:15,45 and crates/lynx-ui-g/src/settings.rs:108,177).
    // The C++ switch also starts off, so the defaults must agree wherever they are read.
    #[test]
    fn default_switch_is_off_like_both_settings_models() {
        assert!(!CondensedLabels::new().condensed_labels());
        assert!(!CondensedLabels::default().condensed_labels());
        assert!(!startup_condensed_labels(false, None));
        assert_eq!(label_font_choice(13.0, true, CondensedLabels::default().condensed_labels()).kind, KIND_BOLD);
    }

    #[test]
    fn startup_is_the_flag_or_the_saved_choice() {
        assert!(startup_condensed_labels(true, None));
        assert!(startup_condensed_labels(true, Some("0")));
        assert!(startup_condensed_labels(false, Some("1")));
        assert!(!startup_condensed_labels(false, Some("0")));
        assert!(!startup_condensed_labels(false, None));
    }

    fn lcg(seed: &mut u64) -> u64 {
        *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        *seed >> 11
    }

    // Trim pin (JUCE 8.0.4 String::trim, "C" locale): space and chars 9..=13 are trimmed --
    // tab, LF, VT, FF, CR. Unicode whitespace (NBSP, ZWSP, ideographic space, BOM,
    // line/paragraph separators, NEL) is not iswspace in the C locale and stays.
    #[test]
    fn saved_choice_trims_only_the_juce_set() {
        for c in [' ', '\t', '\n', '\u{b}', '\u{c}', '\r'] {
            assert!(saved_condensed_labels(Some(&format!("{c}1{c}"))), "{c:?}");
            assert!(saved_condensed_labels(Some(&format!("{c}{c}1"))), "{c:?}");
        }
        for c in ['\u{a0}', '\u{200b}', '\u{3000}', '\u{feff}', '\u{2028}', '\u{2029}', '\u{85}'] {
            assert!(!saved_condensed_labels(Some(&format!("{c}1{c}"))), "{c:?}");
            assert!(!saved_condensed_labels(Some(&format!("{c}1"))), "{c:?}");
            assert!(!saved_condensed_labels(Some(&format!("1{c}"))), "{c:?}");
            assert!(!saved_condensed_labels(Some(&format!("{c}"))), "{c:?}");
        }
        // mixed edge: the JUCE-trimmable padding comes off, the untrimmable stays and blocks the match
        assert!(!saved_condensed_labels(Some(" \u{a0}1\n")));
        assert!(saved_condensed_labels(Some(" \u{b}\u{c}1\n\r\t ")));
    }

    #[test]
    fn arbitrary_saved_text_and_sizes_never_panic_and_agree_with_the_cpp_rule() {
        let mut seed = 0x13_u64;
        const PIECES: [&str; 16] = ["1", "0", " ", "\t", "\r", "\n", "x", "é", "日", "\u{FF11}", "\u{b}", "\u{c}", "\u{a0}", "\u{200b}", "\u{3000}", "\u{feff}"];
        for _ in 0..2000 {
            let text: String = (0..lcg(&mut seed) % 12).map(|_| PIECES[(lcg(&mut seed) % 16) as usize]).collect();
            // the C++ rule restated: JUCE trim (space + 9..=13), compare with "1"
            let expected = text.trim_matches(|c| matches!(c, ' ' | '\t' | '\n' | '\u{b}' | '\u{c}' | '\r')) == "1";
            assert_eq!(saved_condensed_labels(Some(&text)), expected, "{text:?}");
            assert_eq!(startup_condensed_labels(false, Some(&text)), expected);
            assert!(startup_condensed_labels(true, Some(&text)));
            // sizes: any f32 bit pattern scales without panic, off is the identity
            let size = f32::from_bits(lcg(&mut seed) as u32);
            let off = label_font_choice(size, true, false);
            assert_eq!(off.size.to_bits(), size.to_bits());
            assert_eq!(off.kind, KIND_BOLD);
            let on = label_font_choice(size, false, true);
            assert_eq!(on.kind, KIND_CONDENSED);
            assert_eq!(on.size.to_bits(), (size * CONDENSED_SCALE).to_bits());
        }
    }
}

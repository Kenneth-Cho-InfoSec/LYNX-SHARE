//! Port of the JUCE-free decision in `src/ui/UndoNameText.h` (round 190td): the text of an
//! undo step in the layout shown now.
//!
//! `undoStepName(label, list)` in the C++ is three lines of logic between two calls it does
//! not own: `undonames::inLayout(label.action, label.actionArg, layoutstyle::current(), list)`
//! (FL's name in the Pattern layout, Live's in Clip-launch, both in English, empty in Simple)
//! and `tr(label.text, {label.arg})` (LYNX's own name, translated). A non-empty layout name
//! wins as it stands; otherwise the translated name is shown.
//!
//! Both neighbours live in `lynx-core` / the UI in the Rust port (`undonames::in_layout`,
//! the i18n `tr`), so they are parameters here, not dependencies: the caller computes
//! `layout_name` and passes the translator. The translator runs only on the fallback path,
//! exactly as the C++ only calls `tr` there.

/// `undoStepName`'s choice: `layout_name` when it is not empty, else `translate(text, arg)`.
///
/// `text` is LYNX's undo name in English (may contain `{0}`) and `arg` is what `{0}` stands
/// for, both from the history label; the translator substitutes as `tr(text, {arg})` does.
/// A whitespace-only `layout_name` is non-empty and wins unchanged -- the C++ tests
/// `app.empty()`, it does not trim.
pub fn undo_step_name<F>(layout_name: &str, text: &str, arg: &str, translate: F) -> String
where
    F: FnOnce(&str, &str) -> String,
{
    if !layout_name.is_empty() {
        return layout_name.to_owned();
    }
    translate(text, arg)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    /// The `tr(text, {arg})` stand-in: substitutes `{0}`, as the UI's translator does.
    fn fake_tr(text: &str, arg: &str) -> String {
        text.replace("{0}", arg)
    }

    // UndoNameText.h: a layout name (FL / Live) is shown as it stands, in English.
    #[test]
    fn layout_name_wins_and_the_fallback_never_runs() {
        let called = Cell::new(false);
        let got = undo_step_name("Playlist move clip", "Edit clips", "Pattern 1", |text, arg| {
            called.set(true);
            fake_tr(text, arg)
        });
        assert_eq!(got, "Playlist move clip");
        assert!(!called.get());
    }

    // UndoNameText.h: no layout name (Simple layout, or an action FL / Live has no name
    // for) shows LYNX's translated name, with the label's arg substituted for {0}.
    #[test]
    fn empty_layout_name_falls_back_to_the_translated_text() {
        assert_eq!(undo_step_name("", "Add notes: {0}", "Pattern 1", fake_tr), "Add notes: Pattern 1");
        assert_eq!(undo_step_name("", "Edit", "", fake_tr), "Edit");
        assert_eq!(undo_step_name("", "", "", fake_tr), "");
    }

    // The C++ checks emptiness only: a blank-but-present name still wins.
    #[test]
    fn whitespace_layout_name_is_non_empty_and_wins() {
        let called = Cell::new(false);
        let got = undo_step_name(" ", "Edit", "", |_, _| {
            called.set(true);
            String::new()
        });
        assert_eq!(got, " ");
        assert!(!called.get());
    }

    // Trim pin: UndoNameText.h trims nothing (empty check only). Layout names made solely of
    // whitespace-like edge characters -- ASCII or Unicode -- win verbatim, and the fallback
    // receives text/arg untrimmed.
    #[test]
    fn edge_whitespace_layout_names_win_verbatim_and_fallback_args_are_untrimmed() {
        for layout in ["\u{b}", "\u{c}", "\u{a0}", "\u{200b}", "\u{3000}", "\u{feff}", "\u{2028}", " \t\r\n", "\u{a0}\u{200b}"] {
            let called = Cell::new(false);
            let got = undo_step_name(layout, "Edit", "", |_, _| {
                called.set(true);
                String::new()
            });
            assert_eq!(got, layout, "{layout:?}");
            assert!(!called.get(), "{layout:?}");
        }
        for c in ['\u{b}', '\u{c}', '\u{a0}', '\u{200b}', '\u{3000}', '\u{feff}'] {
            let text = format!("Edit{c}{{0}}{c}");
            let arg = format!("{c}Pattern{c}");
            assert_eq!(undo_step_name("", &text, &arg, fake_tr), format!("Edit{c}{c}Pattern{c}{c}"), "{c:?}");
        }
    }

    // Case pin: nothing here folds case (the C++ compares only emptiness); both paths
    // return their text byte-for-byte, Turkish/accented/sharp-S included.
    #[test]
    fn case_is_preserved_verbatim_on_both_paths() {
        assert_eq!(undo_step_name("Playlist Move Clip", "Edit", "", fake_tr), "Playlist Move Clip");
        assert_eq!(undo_step_name("İstanbul ß CAFÉ", "Edit", "", fake_tr), "İstanbul ß CAFÉ");
        assert_eq!(undo_step_name("", "Knob Tweak ({0})", "KICK", fake_tr), "Knob Tweak (KICK)");
        assert_eq!(undo_step_name("", "Edit {0}", "İSTANBUL", fake_tr), "Edit İSTANBUL");
    }

    #[test]
    fn fallback_gets_text_and_arg_verbatim_including_unicode() {
        let got = undo_step_name("", "Knob tweak ({0} - Volume)", "日本語 \u{1F600}", fake_tr);
        assert_eq!(got, "Knob tweak (日本語 \u{1F600} - Volume)");
        // a {0} in the arg is data, not re-substituted
        assert_eq!(undo_step_name("", "{0}", "{0}", fake_tr), "{0}");
    }

    fn lcg(seed: &mut u64) -> u64 {
        *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        *seed >> 11
    }

    #[test]
    fn arbitrary_names_never_panic_and_match_the_cpp_choice() {
        let mut seed = 0x190_u64;
        const PIECES: [&str; 10] = ["", " ", "Edit", "{0}", "é", "日", "\n", "\u{1F600}", "Playlist move clip", "0"];
        for _ in 0..2000 {
            let pick = |seed: &mut u64| -> String {
                (0..lcg(seed) % 8).map(|_| PIECES[(lcg(seed) % 10) as usize]).collect()
            };
            let (layout, text, arg) = (pick(&mut seed), pick(&mut seed), pick(&mut seed));
            let called = Cell::new(false);
            let got = undo_step_name(&layout, &text, &arg, |t, a| {
                called.set(true);
                assert_eq!(t, text);
                assert_eq!(a, arg);
                fake_tr(t, a)
            });
            if layout.is_empty() {
                assert!(called.get());
                assert_eq!(got, fake_tr(&text, &arg));
            } else {
                assert!(!called.get());
                assert_eq!(got, layout);
            }
        }
    }
}

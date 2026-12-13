//! Port of the text-measuring helpers of `src/ui/Theme.h` / `Theme.cpp`: the font folders JUCE scans, FL's middle
//! ellipsis, and the label / button / translation widths. Measuring a string is the UI toolkit's job (JUCE's
//! `GlyphArrangement::getStringWidth` there), so every helper takes a measuring closure here.

/// Upper case for small caption headers, including accented Latin letters (ã -> Ã), which the C runtime's towupper
/// leaves alone on Windows.
pub fn caps(text: &str) -> String {
    text.chars()
        .map(|c| {
            if ('\u{e0}'..='\u{fe}').contains(&c) && c != '\u{f7}' {
                char::from_u32(c as u32 - 0x20).unwrap_or(c)
            } else {
                c.to_uppercase().next().unwrap_or(c)
            }
        })
        .collect()
}

fn is_absolute_folder(folder: &str) -> bool {
    if cfg!(windows) {
        let b = folder.as_bytes();
        (b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':')
            || (b.len() >= 2 && (b[0] == b'\\' || b[0] == b'/') && (b[1] == b'\\' || b[1] == b'/'))
    } else {
        folder.starts_with('/')
    }
}

/// The font folders handed to JUCE: fontconfig's list without the missing ones and the ones inside another of the
/// list (JUCE scans each folder with everything below it, so a nested folder would list every face twice).
pub fn font_folders_to_scan(folders: &[&str], exists: impl Fn(&str) -> bool) -> Vec<String> {
    let mut kept: Vec<String> = Vec::new();
    for raw in folders {
        let mut folder = raw.trim().to_owned();
        while folder.len() > 1 && folder.ends_with('/') {
            folder.pop();
        }
        if folder.is_empty() || folder.contains(';') || folder.contains(',') || !is_absolute_folder(&folder) || !exists(&folder) {
            continue;
        }
        let inside = |child: &str, parent: &str| child == parent || parent == "/" || child.starts_with(&format!("{parent}/"));
        let mut covered = false;
        for i in (0..kept.len()).rev() {
            if inside(&folder, &kept[i]) {
                covered = true;
            } else if inside(&kept[i], &folder) {
                kept.remove(i);
            }
        }
        if !covered {
            kept.push(folder);
        }
    }
    kept
}

/// How many characters of an `n`-character text to keep at its start and at its end so that start + ".." + end fits in
/// `width`; `dots` is the width of "..", `width_of(first, count)` measures a range. The start gets up to half of the room
/// left after the dots, the end the rest. `(n, 0)` when the whole text fits, `(0, 0)` when not even one character on each
/// side fits.
pub fn middle_ellipsis_split(n: usize, width: f32, dots: f32, width_of: impl Fn(usize, usize) -> f32) -> (usize, usize) {
    if n == 0 || width_of(0, n) <= width {
        return (n, 0);
    }
    let room = width - dots;
    if room <= 0.0 {
        return (0, 0);
    }
    let mut head = 0;
    while head + 1 < n.saturating_sub(1) && width_of(0, head + 1) <= room * 0.5 {
        head += 1;
    }
    if head == 0 {
        return (0, 0);
    }
    let left = room - width_of(0, head);
    let mut tail = 0;
    while tail + 1 <= n - head - 1 && width_of(n - tail - 1, tail + 1) <= left {
        tail += 1;
    }
    if tail == 0 {
        return (0, 0);
    }
    (head, tail)
}

/// FL's middle ellipsis: `text` as it fits in `width`, start + ".." + end when it is too long.
pub fn fit_middle(text: &str, width: f32, dots: f32, width_of: impl Fn(&str) -> f32) -> String {
    let chars: Vec<char> = text.chars().collect();
    let n = chars.len();
    let part = |first: usize, count: usize| -> String { chars[first..first + count].iter().collect() };
    let (head, tail) = middle_ellipsis_split(n, width, dots, |first, count| width_of(&part(first, count)));
    if tail == 0 && head == n {
        text.to_owned()
    } else if head == 0 {
        chars.first().map(|c| c.to_string()).unwrap_or_default()
    } else {
        format!("{}..{}", part(0, head).trim_end(), part(n - tail, tail).trim_start())
    }
}

/// The width a column of labels needs: `min_width` when every text fits, else the widest text (+ its extra width) up to
/// `max_width`.
pub fn label_column_width<'a>(
    labels: impl IntoIterator<Item = (&'a str, f32)>,
    measure: impl Fn(&str) -> f32,
    min_width: i32,
    max_width: i32,
) -> i32 {
    let mut widest = 0.0f32;
    for (text, extra) in labels {
        if !text.is_empty() {
            widest = widest.max(measure(text) + extra);
        }
    }
    (widest.ceil() as i32).clamp(min_width, max_width.max(min_width))
}

/// A text button's width for its text (the C++ adds its 18 px padding).
pub fn button_width(text: &str, measure: impl Fn(&str) -> f32, min_width: i32, max_width: i32) -> i32 {
    let needed = (measure(text) + 18.0).ceil() as i32;
    needed.clamp(min_width, max_width.max(min_width))
}

/// How much wider than its English text the translation of any of `english` is (the largest difference; 0 when no
/// translation is longer).
pub fn translation_extra(english: &[&str], translate: impl Fn(&str) -> String, measure: impl Fn(&str) -> f32) -> i32 {
    let mut extra = 0.0f32;
    for text in english {
        let shown = translate(text);
        if shown != *text {
            extra = extra.max(measure(&shown) - measure(text));
        }
    }
    extra.ceil().max(0.0) as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caps_handles_latin_accents() {
        assert_eq!(caps("hello"), "HELLO");
        assert_eq!(caps("ãéîõü"), "ÃÉÎÕÜ");
        assert_eq!(caps("÷"), "÷"); // (division sign is not a letter)
    }

    #[cfg(not(windows))]
    #[test]
    fn font_folders_drop_missing_duplicates_and_nested_ones() {
        // the C++ selftest's assertions
        let not_opt = |folder: &str| !folder.starts_with("/opt");
        assert_eq!(
            font_folders_to_scan(
                &[
                    "/usr/share/fonts/truetype",
                    "/usr/share/fonts/",
                    "/nix/store/a-dejavu/share/fonts",
                    "/usr/share/fonts",
                    "/usr/share/fontsx",
                    "relative/fonts",
                    "/a;b",
                    "/opt/fonts",
                    "",
                ],
                not_opt
            )
            .join(";"),
            "/usr/share/fonts;/nix/store/a-dejavu/share/fonts;/usr/share/fontsx"
        );
        assert_eq!(font_folders_to_scan(&["/a/b", "/", "/c"], |_| true).join(";"), "/");
        assert!(font_folders_to_scan(&[], |_| true).is_empty());
        // trailing separators and whitespace are trimmed; a nested later entry is dropped
        assert_eq!(font_folders_to_scan(&[" /a/b/ ", "/a"], |_| true), vec!["/a"]);
        assert_eq!(font_folders_to_scan(&["/a", "/a/b"], |_| true), vec!["/a"]);
    }

    fn char_width(text: &str) -> f32 {
        text.chars().count() as f32 * 10.0
    }

    #[test]
    fn middle_ellipsis_keeps_both_ends() {
        // everything fits: unchanged
        assert_eq!(fit_middle("Kick", 100.0, 20.0, char_width), "Kick");
        // 10 chars wide room for 5 chars + dots: keeps the start and the end
        let fitted = fit_middle("Titey Tom #2", 70.0, 20.0, char_width);
        assert!(fitted.contains(".."));
        assert!(fitted.starts_with("Ti"));
        assert!(fitted.ends_with("#2"));
        assert!(char_width(&fitted) <= 70.0);
        // no room at all: the first character (the caller clips it)
        assert_eq!(fit_middle("abc", 5.0, 20.0, char_width), "a");
        // multibyte text is never split mid-character
        let fitted = fit_middle("日本語のファイル名", 70.0, 20.0, char_width);
        assert!(fitted.is_char_boundary(fitted.len()));
        assert!(fitted.starts_with('日') && fitted.ends_with('名'));
        // exact split counts
        let range_width = |_first: usize, count: usize| count as f32 * 10.0;
        assert_eq!(middle_ellipsis_split(4, 40.0, 20.0, range_width), (4, 0));
        assert_eq!(middle_ellipsis_split(10, 20.0, 20.0, range_width), (0, 0));
    }

    #[test]
    fn label_button_and_translation_widths() {
        let measure = |s: &str| s.chars().count() as f32 * 7.0;
        assert_eq!(label_column_width([("Level", 4.0), ("Pan", 4.0)], measure, 40, 200), 40);
        assert_eq!(label_column_width([("Sustain", 4.0), ("Pan", 4.0)], measure, 40, 200), 53);
        assert_eq!(label_column_width([("", 0.0)], measure, 40, 200), 40);
        assert_eq!(label_column_width([("a very long label", 0.0)], measure, 40, 80), 80);
        assert_eq!(button_width("OK", measure, 20, 200), 32);
        assert_eq!(button_width("Apply tempo", measure, 20, 200), 95);
        let translate = |s: &str| if s == "Apply" { "Übernehmen".to_owned() } else { s.to_owned() };
        assert_eq!(translation_extra(&["Apply", "Sync"], translate, measure), 35);
        assert_eq!(translation_extra(&["Sync"], translate, measure), 0);
    }
}

//! Port of `tests/TextFit190ulTests.inc`: the lint that finds text squeezed to fit in the C++ UI sources.
//!
//! JUCE's drawFittedText / Label / GlyphArrangement take a minimum horizontal scale: below 1 they narrow the glyphs
//! before they cut the text. This scans the C++ source tree (read-only) for such calls and for a font narrowed to a
//! width, with the same rules as the C++ test. It verifies the lint logic itself: the first test runs it on samples,
//! the second on the real tree.

use std::path::{Path, PathBuf};

struct Finding {
    where_: String,
    what: String,
}

fn is_word(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// ECMAScript regex `\s` (the C++ test's `\s*\(`): space and bytes 9..=13.
/// `u8::is_ascii_whitespace` differs: it has no vertical tab (0x0B).
fn is_regex_space(c: u8) -> bool {
    matches!(c, b' ' | 9..=13)
}

fn trimmed(s: &str) -> &str {
    s.trim_matches(|c| matches!(c, ' ' | '\t' | '\r' | '\n'))
}

/// `^([0-9]*\.?[0-9]+)f?$` and the captured number < 1.
fn literal_below_one(arg: &str) -> bool {
    let t = trimmed(arg);
    let t = t.strip_suffix('f').unwrap_or(t);
    let bytes = t.as_bytes();
    let mut i = 0;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i < bytes.len() && bytes[i] == b'.' {
        i += 1;
    }
    let fraction = i;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i != bytes.len() || i == fraction {
        return false;
    }
    t.parse::<f64>().map(|v| v < 1.0).unwrap_or(false)
}

/// The arguments of the call whose "(" is at `open` (top-level commas; strings, chars and // comments skipped).
fn call_arguments(s: &str, open: usize) -> Vec<String> {
    let b = s.as_bytes();
    let mut args = Vec::new();
    let mut cur: Vec<u8> = Vec::new();
    let mut depth = 0i32;
    let mut i = open;
    while i < b.len() {
        let c = b[i];
        if c == b'"' || c == b'\'' {
            let q = c;
            cur.push(c);
            i += 1;
            while i < b.len() && b[i] != q {
                if b[i] == b'\\' {
                    cur.push(b[i]);
                    i += 1;
                    if i >= b.len() {
                        break;
                    }
                }
                cur.push(b[i]);
                i += 1;
            }
            cur.push(q);
            i += 1;
            continue;
        }
        if c == b'/' && i + 1 < b.len() && b[i + 1] == b'/' {
            match b[i..].iter().position(|&x| x == b'\n') {
                Some(p) => {
                    i += p;
                    continue;
                }
                None => break,
            }
        }
        if c == b'(' || c == b'[' || c == b'{' {
            depth += 1;
            if depth == 1 {
                i += 1;
                continue;
            }
        } else if c == b')' || c == b']' || c == b'}' {
            depth -= 1;
            if depth == 0 {
                args.push(String::from_utf8_lossy(&cur).into_owned());
                return args;
            }
        } else if c == b',' && depth == 1 {
            args.push(String::from_utf8_lossy(&cur).into_owned());
            cur.clear();
            i += 1;
            continue;
        }
        cur.push(c);
        i += 1;
    }
    Vec::new()
}

const NAMES: [&str; 5] = [
    "drawFittedText",
    "addFittedText",
    "setMinimumHorizontalScale",
    "withHorizontalScale",
    "setHorizontalScale",
];

/// Every drawFittedText / addFittedText / setMinimumHorizontalScale in `text` that asks for a scale literal below 1,
/// and every withHorizontalScale / setHorizontalScale whose scale is worked out from a width.
fn squeezes(text: &str, file: &str) -> Vec<Finding> {
    let b = text.as_bytes();
    let mut found = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let Some((name, len)) = NAMES.iter().find_map(|&n| {
            let nb = n.as_bytes();
            b[i..].starts_with(nb).then_some((n, nb.len()))
        }) else {
            i += 1;
            continue;
        };
        if i > 0 && is_word(b[i - 1]) {
            i += 1;
            continue;
        }
        let after = i + len;
        if after < b.len() && is_word(b[after]) {
            i += 1;
            continue;
        }
        let mut open = after;
        while open < b.len() && is_regex_space(b[open]) {
            open += 1;
        }
        if open >= b.len() || b[open] != b'(' {
            i += 1;
            continue;
        }
        let at = i;
        i = open + 1;

        let line_start = text[..at].rfind('\n').map(|p| p + 1).unwrap_or(0);
        let head = &text[line_start..at];
        if head.contains("void ") || head.contains("inline ") || head.contains("//") {
            continue; // (a declaration, or a comment)
        }
        let args = call_arguments(text, open);
        let before = if at >= 2 { &b[at - 2..at] } else { &b[..0] };
        let member = before == b"->" || before.last() == Some(&b'.');
        let n = args.len();
        let scale_arg: i32 = match name {
            "setMinimumHorizontalScale" => 0,
            "addFittedText" => {
                if n == 9 {
                    8
                } else {
                    -1
                }
            }
            "drawFittedText" => {
                // (Graphics' own, or textcache's with g first)
                if member {
                    if n == 5 {
                        4
                    } else if n == 8 {
                        7
                    } else {
                        -1
                    }
                } else if n == 6 {
                    5
                } else if n == 9 {
                    8
                } else {
                    -1
                }
            }
            _ => -1,
        };
        let line = 1 + text[..at].matches('\n').count();
        // an unterminated call has no arguments at all: nothing to flag, and no index to take
        if scale_arg >= 0 && (scale_arg as usize) < n {
            let arg = &args[scale_arg as usize];
            if literal_below_one(arg) {
                found.push(Finding {
                    where_: format!("{file}:{line}"),
                    what: format!("{name} (... {})", trimmed(arg)),
                });
            }
        }
        if (name == "withHorizontalScale" || name == "setHorizontalScale")
            && n == 1
            && !literal_below_one(&args[0])
            && trimmed(&args[0]) != "1.0f"
            && (args[0].contains("Width") || args[0].contains("width"))
        {
            found.push(Finding {
                where_: format!("{file}:{line}"),
                what: format!("{name} ({}) narrows a font to fit", trimmed(&args[0])),
            });
        }
    }
    found
}

fn source_root() -> Option<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../src");
    root.join("ui/Theme.cpp").is_file().then_some(root)
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("read_dir") {
        let entry = entry.expect("entry");
        let path = entry.path();
        let kind = entry.file_type().expect("file type");
        if kind.is_dir() {
            walk(&path, out);
        } else if kind.is_file() {
            out.push(path);
        }
    }
}

// textfit190ul_the_finder_sees_a_squeeze
#[test]
fn the_finder_sees_a_squeeze() {
    // (the test's own finder, on samples: else it could pass by seeing nothing)
    assert_eq!(squeezes("    g.drawFittedText (t, r, j, 1, 0.8f);\n", "a").len(), 1);
    assert_eq!(squeezes("    g.drawFittedText (t, x, y, w, h, j, 2, .7);\n", "a").len(), 1);
    assert_eq!(squeezes("    textcache::drawFittedText (g, t, r, j, 1, 0.85f);\n", "a").len(), 1);
    assert_eq!(
        squeezes("    textcache::drawFittedText (g, t, x, y, w, h, j, 1,\n        0.6f);\n", "a").len(),
        1
    );
    assert_eq!(squeezes("    ga.addFittedText (f, t, 0.0f, 0.0f, w, h, j, 1, 0.9f);\n", "a").len(), 1);
    assert_eq!(squeezes("    label.setMinimumHorizontalScale (0.7f);\n", "a").len(), 1);
    assert_eq!(
        squeezes(
            "    auto f = font.withHorizontalScale (juce::jmax (0.8f, box.getWidth() / natural));\n",
            "a"
        )
        .len(),
        1
    );
    assert!(squeezes("    g.drawFittedText (t, r, j, 1, 1.0f);\n    g.drawFittedText (t, r, j, 2);\n", "a").is_empty());
    assert!(squeezes(
        "    textcache::drawFittedText (g, t, r, j, 1);\n    label.setMinimumHorizontalScale (1.0f);\n",
        "a"
    )
    .is_empty());
    assert!(squeezes(
        "    g.drawFittedText (tr (\"a, b\"), r, j, 1, 1.0f); // drawFittedText (x, 0.5f)\n",
        "a"
    )
    .is_empty());
}

// regression: an unterminated call has no arguments (call_arguments returns none), so there is nothing to flag
#[test]
fn unterminated_calls_are_not_flagged_and_never_panic() {
    assert!(squeezes("label.setMinimumHorizontalScale (0.7f", "a").is_empty());
    assert!(squeezes("g.drawFittedText (t, r, 0.5f", "a").is_empty());
    assert!(squeezes("font.withHorizontalScale (box.getWidth()", "a").is_empty());
    assert!(squeezes("g.drawFittedText (\"unterminated", "a").is_empty());
    assert!(squeezes("g.drawFittedText (\"trailing backslash\\", "a").is_empty());
    assert!(squeezes("label.setMinimumHorizontalScale", "a").is_empty());
    assert!(squeezes("label.setMinimumHorizontalScale()", "a").is_empty());
    // literal_below_one on arbitrary text: only the ^[0-9]*\.?[0-9]+f?$ shape below 1 counts
    for (arg, want) in [
        ("0.5", true),
        (" .7f ", true),
        ("1.0f", false),
        ("", false),
        (".", false),
        ("0.9x", false),
        ("٥", false), // Arabic-Indic digit: not ASCII, never a match
        ("５", false), // fullwidth digit
        ("é0.5", false),
        ("0.5é", false),
    ] {
        assert_eq!(literal_below_one(arg), want, "{arg:?}");
    }
}

// arbitrary Unicode (names, quotes, comments, escapes spliced together) must never panic the finder
#[test]
fn arbitrary_unicode_never_panics_the_finder() {
    const PIECES: [&str; 18] = [
        "drawFittedText", "addFittedText", "setMinimumHorizontalScale", "withHorizontalScale", "setHorizontalScale", "(", ")", ",",
        "0.5f", "\"a\\", "'", "// x\n", "\n", "é", "日本語", "İ", "\u{10FFFF}", "\\",
    ];
    let mut seed = 0x2545_f491u64;
    let mut next = move || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        seed
    };
    for _ in 0..2000 {
        let mut text = String::new();
        for _ in 0..(next() % 24) {
            text.push_str(PIECES[(next() >> 32) as usize % PIECES.len()]);
        }
        let _ = squeezes(&text, "fuzz");
        let _ = literal_below_one(&text);
        let _ = call_arguments(&text, 0);
        let _ = trimmed(&text);
    }
    for text in ["", "é", "日本語", "İ ß \u{10FFFF}", "drawFittedText(é,0.5f)", "é.setMinimumHorizontalScale(0.5f)"] {
        let _ = squeezes(text, "fuzz");
    }
}

// call_arguments is only ever called at a "(" by squeezes, but as a text helper it must survive any index:
// past the end, inside a multi-byte character, on a quote or a backslash
#[test]
fn call_arguments_accepts_any_open_index_and_is_word_matches_ascii() {
    for c in 0u16..=255 {
        let b = c as u8;
        assert_eq!(is_word(b), b.is_ascii_alphanumeric() || b == b'_', "{b}");
    }
    let mut seed = 0x5eed_cafe_1234u64;
    let mut next = move || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        seed
    };
    let alphabet: Vec<char> = "ab(),\"'\\ \n\té日€\u{10FFFF}\0".chars().collect();
    for _ in 0..2000 {
        let text: String = (0..(next() % 40)).map(|_| alphabet[(next() >> 32) as usize % alphabet.len()]).collect();
        for _ in 0..4 {
            let open = (next() % (text.len() as u64 + 4)) as usize;
            let _ = call_arguments(&text, open);
        }
        let _ = squeezes(&text, "fuzz");
    }
    // a call whose "(" is the last byte, or missing entirely, has no arguments
    assert!(call_arguments("f(", 1).is_empty());
    assert!(call_arguments("f(", 99).is_empty());
    assert!(call_arguments("", 0).is_empty());
    assert!(call_arguments("é", 1).is_empty()); // inside the 2-byte char: still just bytes, never a panic
}

// Whitespace sweep: the two C++ sets in TextFit190ulTests.inc are `\s` (space + 9..=13, in the
// call regex) and trimmed()'s " \t\r\n" (in literalBelowOne). Rust's is_ascii_whitespace (no VT)
// matched neither exactly at the regex site.
#[test]
fn finder_spaces_match_the_cpp_regex_and_trimmed_sets() {
    for c in 0u16..=255 {
        let b = c as u8;
        assert_eq!(is_regex_space(b), b == b' ' || (9..=13).contains(&b), "{b}");
    }
    // every regex space between the name and "(" still finds the call
    for c in [' ', '\t', '\n', '\u{b}', '\u{c}', '\r'] {
        assert_eq!(squeezes(&format!("label.setMinimumHorizontalScale{c}(0.7f);\n"), "a").len(), 1, "{c:?}");
    }
    // NBSP / ideographic space (multi-byte) are not regex \s: no call is found there
    for c in ['\u{a0}', '\u{3000}', '\u{200b}'] {
        assert!(squeezes(&format!("label.setMinimumHorizontalScale{c}(0.7f);\n"), "a").is_empty(), "{c:?}");
    }
    // literalBelowOne's trimmed() is " \t\r\n" only: VT/FF padding blocks the literal match
    for c in ['\u{b}', '\u{c}'] {
        assert!(!literal_below_one(&format!("{c}0.5")), "{c:?}");
        assert!(!literal_below_one(&format!("0.5{c}")), "{c:?}");
        assert_eq!(trimmed(&format!("{c}0.5{c}")), format!("{c}0.5{c}"), "{c:?}");
    }
    for c in [' ', '\t', '\r', '\n'] {
        assert!(literal_below_one(&format!("{c}0.5{c}")), "{c:?}");
    }
}

// Case pin: the C++ flags only the exact spellings "Width" and "width"
// (args[0].find("Width") || find("width")); other casings are not a width-derived scale.
#[test]
fn width_spelling_is_case_exact() {
    for arg in ["box.getWidth()", "box.getwidth()", "naturalWidth", "width"] {
        assert_eq!(squeezes(&format!("font.withHorizontalScale ({arg});\n"), "a").len(), 1, "{arg}");
    }
    for arg in ["box.getWIDTH()", "box.WiDtH()", "WIDTH", "widTH"] {
        assert!(squeezes(&format!("font.withHorizontalScale ({arg});\n"), "a").is_empty(), "{arg}");
    }
}

// textfit190ul_no_text_is_squeezed_to_fit
#[test]
fn no_text_is_squeezed_to_fit() {
    let Some(root) = source_root() else {
        eprintln!("  (skipped: the sources are not next to the tests)");
        return;
    };
    let mut paths = Vec::new();
    walk(&root, &mut paths);
    let mut found = Vec::new();
    let mut files = 0;
    for path in paths {
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        if !matches!(ext, "cpp" | "h" | "inc" | "mm") {
            continue;
        }
        if path.file_name().and_then(|n| n.to_str()) == Some("Round190ulCheck.inc") {
            continue; // (its control case draws a squeeze on purpose)
        }
        let data = std::fs::read(&path).expect("read");
        let text = String::from_utf8_lossy(&data);
        let file = path.strip_prefix(&root).unwrap().display().to_string();
        files += 1;
        found.extend(squeezes(&text, &file));
    }
    for f in &found {
        eprintln!("  squeezed text: {} {}", f.where_, f.what);
    }
    assert!(files > 300, "only {files} files scanned");
    assert!(found.is_empty(), "{} squeezed text(s)", found.len());
}

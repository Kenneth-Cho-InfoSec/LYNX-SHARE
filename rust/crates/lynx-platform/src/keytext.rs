//! Port of `src/core/KeyText.cpp`: every text that names a key shows the key of the platform LYNX runs on.

use crate::keys::{self, Chord};
use crate::modmap::Os;
use std::sync::atomic::{AtomicU8, Ordering};

static DISPLAY_OS: AtomicU8 = AtomicU8::new(host_os_code());

const fn host_os_code() -> u8 {
    match crate::modmap::host_os() {
        Os::Windows => 0,
        Os::Linux => 1,
        Os::Mac => 2,
    }
}

fn os_code(os: Os) -> u8 {
    match os {
        Os::Windows => 0,
        Os::Linux => 1,
        Os::Mac => 2,
    }
}

fn os_from_code(code: u8) -> Os {
    match code {
        0 => Os::Windows,
        2 => Os::Mac,
        _ => Os::Linux,
    }
}

/// The platform whose key names the texts use.
pub fn display_os() -> Os {
    os_from_code(DISPLAY_OS.load(Ordering::Relaxed))
}

pub fn set_display_os(os: Os) {
    DISPLAY_OS.store(os_code(os), Ordering::Relaxed);
}

fn is_word_char(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// `word` at `i` of `s`, as a whole word (an ASCII letter / digit on neither side).
fn word_at(s: &str, i: usize, word: &str) -> bool {
    let b = s.as_bytes();
    let n = word.len();
    i + n <= b.len()
        && &b[i..i + n] == word.as_bytes()
        && (i == 0 || !is_word_char(b[i - 1]))
        && (i + n >= b.len() || !is_word_char(b[i + n]))
}

fn has_word(s: &str, word: &str) -> bool {
    let mut at = 0;
    while let Some(pos) = s[at..].find(word) {
        let pos = at + pos;
        if word_at(s, pos, word) {
            return true;
        }
        at = pos + 1;
    }
    false
}

const CMD: &str = "\u{2318}"; // ⌘
const OPT: &str = "\u{2325}"; // ⌥
const SHIFT_G: &str = "\u{21E7}"; // ⇧

struct ModWord {
    word: &'static str,
    mod_: u8,
}

const MOD_WORDS: &[ModWord] = &[
    ModWord { word: "Ctrl", mod_: keys::CTRL },
    ModWord { word: "Strg", mod_: keys::CTRL },
    ModWord { word: "Alt", mod_: keys::ALT },
    ModWord { word: "Shift", mod_: keys::SHIFT },
    ModWord { word: "Umschalt", mod_: keys::SHIFT },
    ModWord { word: "Maj", mod_: keys::SHIFT },
    ModWord { word: "Maiusc", mod_: keys::SHIFT },
];

struct KeyWord {
    word: &'static str,
    key: i32,
}

const KEY_WORDS: &[KeyWord] = &[
    KeyWord { word: "F10", key: keys::key::F10 },
    KeyWord { word: "F11", key: keys::key::F11 },
    KeyWord { word: "F12", key: keys::key::F12 },
    KeyWord { word: "F1", key: keys::key::F1 },
    KeyWord { word: "F2", key: keys::key::F2 },
    KeyWord { word: "F3", key: keys::key::F3 },
    KeyWord { word: "F4", key: keys::key::F4 },
    KeyWord { word: "F5", key: keys::key::F5 },
    KeyWord { word: "F6", key: keys::key::F6 },
    KeyWord { word: "F7", key: keys::key::F7 },
    KeyWord { word: "F8", key: keys::key::F8 },
    KeyWord { word: "F9", key: keys::key::F9 },
    KeyWord { word: "Numpad +", key: keys::key::NUMPAD_PLUS },
    KeyWord { word: "Numpad -", key: keys::key::NUMPAD_MINUS },
    KeyWord { word: "Numpad *", key: keys::key::NUMPAD_MULTIPLY },
    KeyWord { word: "Numpad /", key: keys::key::NUMPAD_DIVIDE },
    KeyWord { word: "Space", key: keys::key::SPACE },
    KeyWord { word: "Enter", key: keys::key::ENTER },
    KeyWord { word: "Return", key: keys::key::ENTER },
    KeyWord { word: "Escape", key: keys::key::ESCAPE },
    KeyWord { word: "Esc", key: keys::key::ESCAPE },
    KeyWord { word: "Tab", key: keys::key::TAB },
    KeyWord { word: "Backspace", key: keys::key::BACKSPACE },
    KeyWord { word: "Delete", key: keys::key::DEL },
    KeyWord { word: "Del", key: keys::key::DEL },
    KeyWord { word: "Insert", key: keys::key::INSERT },
    KeyWord { word: "Ins", key: keys::key::INSERT },
    KeyWord { word: "Up", key: keys::key::UP },
    KeyWord { word: "Down", key: keys::key::DOWN },
    KeyWord { word: "Left", key: keys::key::LEFT },
    KeyWord { word: "Right", key: keys::key::RIGHT },
    KeyWord { word: "PageUp", key: keys::key::PAGE_UP },
    KeyWord { word: "PageDown", key: keys::key::PAGE_DOWN },
    KeyWord { word: "PgUp", key: keys::key::PAGE_UP },
    KeyWord { word: "PgDn", key: keys::key::PAGE_DOWN },
    KeyWord { word: "Home", key: keys::key::HOME },
    KeyWord { word: "End", key: keys::key::END },
];

/// The key whose name starts at `i` (and ends at a word boundary): its code and length, else 0.
fn key_at(s: &str, i: usize) -> (i32, usize) {
    let b = s.as_bytes();
    if i >= b.len() {
        return (0, 0);
    }
    for k in KEY_WORDS {
        let n = k.word.len();
        let last = *k.word.as_bytes().last().unwrap();
        if i + n <= b.len()
            && &b[i..i + n] == k.word.as_bytes()
            && (i + n >= b.len() || !is_word_char(last) || !is_word_char(b[i + n]))
        {
            return (k.key, n);
        }
    }
    // one character: a letter or digit not followed by another letter or digit ("Ctrl+B duplicates", not "Ctrl+LMB"),
    // or punctuation FL's keys use
    let c = b[i];
    if (c.is_ascii_uppercase() || c.is_ascii_digit()) && (i + 1 >= b.len() || !is_word_char(b[i + 1])) {
        return (c as i32, 1);
    }
    if b"=,.;'`[]\\".contains(&c) && (i + 1 >= b.len() || b[i + 1] == b' ' || b[i + 1] == b')') {
        return (c as i32, 1);
    }
    (0, 0)
}

/// A key's name on `os`: keys::toString's names ("F5", "Space", "Up", "Numpad +"); on macOS the glyphs its menus show
/// for the keys that have one (↑ ↓ ← → ↩ ⌫ ⌦ ⎋ ⇥).
pub fn key_name(key: i32, os: Os) -> String {
    if matches!(os, Os::Mac) {
        match key {
            keys::key::UP => return "\u{2191}".into(),        // ↑
            keys::key::DOWN => return "\u{2193}".into(),      // ↓
            keys::key::LEFT => return "\u{2190}".into(),      // ←
            keys::key::RIGHT => return "\u{2192}".into(),     // →
            keys::key::ENTER => return "\u{21A9}".into(),     // ↩
            keys::key::BACKSPACE => return "\u{232B}".into(), // ⌫ (the Mac's delete key)
            keys::key::DEL => return "\u{2326}".into(),       // ⌦ (forward delete)
            keys::key::ESCAPE => return "\u{238B}".into(),    // ⎋
            keys::key::TAB => return "\u{21E5}".into(),       // ⇥
            _ => {}
        }
    }
    keys::to_string(&Chord::new(key, keys::NONE))
}

/// A key-map chord as `os`'s menus write it. Windows / Linux: keys::toString. macOS: Apple's style with FL for Mac's
/// keys (FL's Ctrl -> ⌘, Alt -> ⌥, Apple's order ⌥⇧⌘). "" for no key.
pub fn chord_label(c: &Chord, os: Os) -> String {
    if !c.is_valid() {
        return String::new();
    }
    if !matches!(os, Os::Mac) {
        return keys::to_string(c);
    }
    let mut out = String::new();
    if c.mods & keys::ALT != 0 {
        out += OPT;
    }
    if c.mods & keys::SHIFT != 0 {
        out += SHIFT_G;
    }
    if c.mods & keys::CTRL != 0 {
        out += CMD;
    }
    out + &key_name(c.key, os)
}

/// chordLabel read back: a key text in `os`'s style or keys::toString's -> the chord; an invalid chord for a text that
/// is not one key.
pub fn parse_label(text: &str, os: Os) -> Chord {
    if let Some(c) = keys::parse_chord(text) {
        return c;
    }
    if !matches!(os, Os::Mac) {
        return Chord::default();
    }
    let mut c = Chord::default();
    let mut rest = text;
    loop {
        if let Some(r) = rest.strip_prefix(OPT) {
            c.mods |= keys::ALT;
            rest = r;
        } else if let Some(r) = rest.strip_prefix(SHIFT_G) {
            c.mods |= keys::SHIFT;
            rest = r;
        } else if let Some(r) = rest.strip_prefix(CMD) {
            c.mods |= keys::CTRL;
            rest = r;
        } else {
            break;
        }
    }
    if rest.is_empty() {
        return Chord::default();
    }
    for key in [
        keys::key::UP,
        keys::key::DOWN,
        keys::key::LEFT,
        keys::key::RIGHT,
        keys::key::ENTER,
        keys::key::BACKSPACE,
        keys::key::DEL,
        keys::key::ESCAPE,
        keys::key::TAB,
    ] {
        if rest == key_name(key, os) {
            return Chord::new(key, c.mods);
        }
    }
    if let Some(plain) = keys::parse_chord(rest) {
        if plain.mods == 0 {
            return Chord::new(plain.key, c.mods);
        }
    }
    Chord::default()
}

/// What actionLabel needs from a key map.
pub trait ChordsFor {
    fn chords_for(&self, action_id: &str) -> &[Chord];
}

/// The first key of action `action_id` in `map` as chordLabel writes it; "" when the action has no key.
pub fn action_label<M: ChordsFor>(map: &M, action_id: &str, os: Os) -> String {
    let chords = map.chords_for(action_id);
    match chords.first() {
        Some(c) => chord_label(c, os),
        None => String::new(),
    }
}

/// The English texts whose "Ctrl" / "Alt" are names, not keys.
pub fn names_not_keys() -> &'static [&'static str] {
    &[
        "Alt",                                                                   // a plugin's "Alternate" switch
        "Ctrl",                                                                  // the remote control's MIDI controller label
        "Chain Selector Filters MIDI Ctrl",                                      // Live's rack menu item
        "Alt solo selected track(s)",                                            // FL's Mixer menu item
        "Alt solo the selected mixer track(s) (with the tracks that feed them)", // its key-map action
    ]
}

/// The key chords with a modifier an English text names, the ones platformText rewrites.
pub fn chords_in(english: &str) -> Vec<Chord> {
    let mut out = Vec::new();
    let shift_chord = english.contains("Shift+");
    if names_not_keys().contains(&english) {
        return out;
    }
    let b = english.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if i > 0 && is_word_char(b[i - 1]) {
            i += 1;
            continue;
        }
        let mut mods = 0u8;
        let mut j = i;
        let mut more = true;
        while more {
            more = false;
            for m in [
                ModWord { word: "Ctrl", mod_: keys::CTRL },
                ModWord { word: "Alt", mod_: keys::ALT },
                ModWord { word: "Shift", mod_: keys::SHIFT },
            ] {
                let n = m.word.len();
                if word_at(english, j, m.word) && j + n < b.len() && b[j + n] == b'+' {
                    mods |= m.mod_;
                    j += n + 1;
                    more = true;
                }
            }
        }
        if mods == 0 || ((mods & (keys::CTRL | keys::ALT)) == 0 && !shift_chord) {
            i += 1;
            continue;
        }
        let (mut key, mut n) = key_at(english, j);
        while key != 0 {
            out.push(Chord::new(key, mods));
            j += n;
            i = j - 1; // (the scan goes on after the chord: "Ctrl+Shift+S" is one chord, not also Shift+S)
            if j + 1 >= b.len() || b[j] != b'/' {
                break;
            }
            let next = key_at(english, j + 1);
            key = next.0;
            n = next.1;
            j += 1;
        }
        i += 1;
    }
    out
}

/// A translated text (`shown`, the translation of `english`) with the platform's key names. Windows / Linux:
/// unchanged. macOS: a key chord written in it as chordLabel writes it, and the modifiers of gestures with FL for
/// Mac's names (⌘, ⌥). Only the modifiers the English text names as keys change.
pub fn platform_text(english: &str, shown: &str, os: Os) -> String {
    if !matches!(os, Os::Mac) {
        return shown.to_owned();
    }
    let ctrl_key = has_word(english, "Ctrl");
    let alt_key = has_word(english, "Alt");
    let shift_chord = english.contains("Shift+");
    if !ctrl_key && !alt_key && !shift_chord {
        return shown.to_owned();
    }
    if names_not_keys().contains(&english) {
        return shown.to_owned();
    }
    let mod_at = |s: &str, i: usize| -> Option<&'static ModWord> {
        for m in MOD_WORDS {
            if word_at(s, i, m.word)
                && ((m.mod_ == keys::CTRL && ctrl_key)
                    || (m.mod_ == keys::ALT && alt_key)
                    || m.mod_ == keys::SHIFT)
            {
                return Some(m);
            }
        }
        None
    };
    let b = shown.as_bytes();
    let mut out = String::with_capacity(shown.len() + 8);
    let mut i = 0;
    while i < b.len() {
        if i > 0 && is_word_char(b[i - 1]) {
            let c = shown[i..].chars().next().unwrap();
            out.push(c);
            i += c.len_utf8();
            continue;
        }
        // a chord: modifier words joined by '+', then a key ("Ctrl+Shift+F", "Alt+Up/Down")
        let mut mods = 0u8;
        let mut j = i;
        while let Some(m) = mod_at(shown, j) {
            let end = j + m.word.len();
            if end >= b.len() || b[end] != b'+' {
                break;
            }
            mods |= m.mod_;
            j = end + 1;
        }
        if mods != 0 && (mods & (keys::CTRL | keys::ALT)) == 0 && !shift_chord {
            mods = 0; // (Shift alone chords only where the English writes one)
        }
        if mods != 0 {
            let (key, n) = key_at(shown, j);
            if key != 0 {
                out += &chord_label(&Chord::new(key, mods), os);
                j += n;
                // "Alt+Up/Down", "Ctrl+X/C/V": the keys after a slash with the same modifiers
                while j + 1 < b.len() && b[j] == b'/' {
                    let (next, m) = key_at(shown, j + 1);
                    if next == 0 {
                        break;
                    }
                    out += "/";
                    out += &key_name(next, os);
                    j += 1 + m;
                }
                i = j;
                continue;
            }
        }
        // a modifier of a gesture or of a key a panel reads ("Ctrl+click", "[Ctrl]", "Alt: free")
        if ctrl_key && (word_at(shown, i, "Ctrl") || word_at(shown, i, "Strg")) {
            out += CMD;
            i += 4;
            continue;
        }
        if alt_key && word_at(shown, i, "Alt") {
            out += OPT;
            i += 3;
            continue;
        }
        let c = shown[i..].chars().next().unwrap();
        out.push(c);
        i += c.len_utf8();
    }
    out
}

/// platformText for an English text.
pub fn platform_text_en(english: &str, os: Os) -> String {
    platform_text(english, english, os)
}

/// A text with key placeholders filled: {0}, {1}... by `keys`. A key that is empty leaves its placeholder out with the
/// brackets around it; a placeholder that stands alone becomes "—".
pub fn fill_keys(mut text: String, keys: &[String]) -> String {
    let replace_all = |text: &mut String, from: &str, to: &str| {
        let mut at = 0;
        while let Some(pos) = text[at..].find(from) {
            let pos = at + pos;
            text.replace_range(pos..pos + from.len(), to);
            at = pos + to.len();
        }
    };
    for (n, key) in keys.iter().enumerate() {
        let p = format!("{{{n}}}");
        if !key.is_empty() {
            replace_all(&mut text, &p, key);
            continue;
        }
        for form in [
            format!(" ({p})"),
            format!("({p})"),
            format!(" \u{FF08}{p}\u{FF09}"),
            format!("\u{FF08}{p}\u{FF09}"),
            format!(" [{p}]"),
            format!("[{p}] "),
            format!("[{p}]"),
        ] {
            replace_all(&mut text, &form, "");
        }
        replace_all(&mut text, &p, "\u{2014}"); // —
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/KeyText190uvTests.inc: keytext190uv_chord_labels_per_platform
    #[test]
    fn chord_labels_per_platform() {
        for os in [Os::Windows, Os::Linux] {
            assert_eq!(chord_label(&Chord::new('F' as i32, keys::CTRL), os), "Ctrl+F");
            assert_eq!(chord_label(&Chord::new(keys::key::SPACE, keys::CTRL | keys::SHIFT), os), "Ctrl+Shift+Space");
            assert_eq!(chord_label(&Chord::new(keys::key::UP, keys::ALT), os), "Alt+Up");
            assert_eq!(chord_label(&Chord::new(keys::key::F5, keys::NONE), os), "F5");
        }
        assert_eq!(chord_label(&Chord::new('F' as i32, keys::CTRL), Os::Mac), "⌘F");
        assert_eq!(chord_label(&Chord::new(keys::key::SPACE, keys::CTRL | keys::SHIFT), Os::Mac), "⇧⌘Space");
        assert_eq!(chord_label(&Chord::new('Q' as i32, keys::CTRL | keys::ALT), Os::Mac), "⌥⌘Q");
        assert_eq!(chord_label(&Chord::new(keys::key::UP, keys::ALT), Os::Mac), "⌥↑");
        assert_eq!(chord_label(&Chord::new(keys::key::BACKSPACE, keys::NONE), Os::Mac), "⌫");
        assert_eq!(chord_label(&Chord::new(keys::key::F5, keys::NONE), Os::Mac), "F5");
    }

    #[test]
    fn labels_parse_back() {
        for os in [Os::Windows, Os::Linux, Os::Mac] {
            for c in [
                Chord::new('F' as i32, keys::CTRL),
                Chord::new(keys::key::SPACE, keys::CTRL | keys::SHIFT),
                Chord::new(keys::key::UP, keys::ALT),
                Chord::new(keys::key::F5, keys::NONE),
            ] {
                assert_eq!(parse_label(&chord_label(&c, os), os), c, "{os:?}");
                assert_eq!(parse_label(&keys::to_string(&c), os), c, "{os:?}");
            }
        }
        assert!(!parse_label("Ctrl+click", Os::Mac).is_valid());
    }

    #[test]
    fn platform_text_cases_from_the_cpp() {
        // tests/KeyText190uvTests.inc (keytext190uv_platform_text_mac_windows_linux)
        let (cmd, opt, shift) = ("\u{2318}", "\u{2325}", "\u{21e7}");
        let cases = [
            ("Search (Ctrl+F)", format!("Search ({cmd}F)")),
            ("Ctrl+click or Ctrl+Shift+click: add or remove", format!("{cmd}+click or {cmd}+Shift+click: add or remove")),
            ("[RMB] delete  [Ctrl][LMB] select  [Alt] no snap", format!("[RMB] delete  [{cmd}][LMB] select  [{opt}] no snap")),
            ("Alt+Up/Down moves", format!("{opt}\u{2191}/\u{2193} moves")),
            ("Range: Delete, Ctrl+X / C / V, Ctrl+B duplicates", format!("Range: Delete, {cmd}X / C / V, {cmd}B duplicates")),
            ("Previous match (Shift+Enter, Shift+F3)", format!("Previous match ({shift}\u{21a9}, {shift}F3)")),
            ("Shift+click / drag", "Shift+click / drag".to_string()),
            ("[Ctrl+C/V] copy, paste", format!("[{cmd}C/V] copy, paste")),
            ("1..0 / Ctrl+1..0", format!("1..0 / {cmd}1..0")),
            ("drag (Ctrl: fine), wheel, Alt+click resets", format!("drag ({cmd}: fine), wheel, {opt}+click resets")),
            ("Hold Alt to snap", format!("Hold {opt} to snap")),
            ("Alt solo selected track(s)", "Alt solo selected track(s)".to_string()),
            ("Chain Selector Filters MIDI Ctrl", "Chain Selector Filters MIDI Ctrl".to_string()),
            ("Alternate pluck mode", "Alternate pluck mode".to_string()),
            ("Control the volume (Ctrl+Z undoes)", format!("Control the volume ({cmd}Z undoes)")),
        ];
        for (english, mac) in cases {
            assert_eq!(platform_text_en(english, Os::Mac), mac, "{english}");
            assert_eq!(platform_text_en(english, Os::Windows), english);
            assert_eq!(platform_text_en(english, Os::Linux), english);
        }
        assert_eq!(platform_text("Search (Ctrl+F)", "Suchen (Strg+F)", Os::Mac), format!("Suchen ({cmd}F)"));
        assert_eq!(platform_text("Shift+arrows", "Umschalt+Pfeile", Os::Mac), "Umschalt+Pfeile");
        assert_eq!(platform_text("Low mid", "Alt orta", Os::Mac), "Alt orta");
        assert!(platform_text("Move (snaps; Alt: free)", "Ta\u{15f}\u{131} (yap\u{131}\u{15f}t\u{131}r; Alt: serbest)", Os::Mac)
            .contains(&format!("{opt}: serbest")));
        assert_eq!(platform_text("Copy (Ctrl+C)", "\u{30b3}\u{30d4}\u{30fc} (Ctrl+C\u{3067})", Os::Mac), format!("\u{30b3}\u{30d4}\u{30fc} ({cmd}C\u{3067})"));
        // the chords a text names
        assert_eq!(
            chords_in("Alt+Up/Down moves, Ctrl+Shift+S saves"),
            vec![
                Chord::new(keys::key::UP, keys::ALT),
                Chord::new(keys::key::DOWN, keys::ALT),
                Chord::new('S' as i32, keys::CTRL | keys::SHIFT),
            ]
        );
        assert!(chords_in("Ctrl+click, [Ctrl+LMB], Shift+drag").is_empty());
    }

    #[test]
    fn mac_platform_text() {
        assert_eq!(platform_text_en("Ctrl+click", Os::Mac), "⌘+click");
        assert_eq!(platform_text_en("Ctrl+click", Os::Windows), "Ctrl+click");
        assert_eq!(platform_text_en("Alt+Up/Down", Os::Mac), "⌥↑/↓");
        assert_eq!(platform_text_en("Ctrl+X/C/V", Os::Mac), "⌘X/C/V");
        assert_eq!(platform_text_en("Alt solo selected track(s)", Os::Mac), "Alt solo selected track(s)");
        // a translation whose Alt is not a key ("Alt orta" = Low mid) stays
        assert_eq!(platform_text("Low mid", "Alt orta", Os::Mac), "Alt orta");
    }

    #[test]
    fn chords_in_texts() {
        assert_eq!(chords_in("Search (Ctrl+F)"), vec![Chord::new('F' as i32, keys::CTRL)]);
        assert_eq!(
            chords_in("Alt+Up/Down"),
            vec![Chord::new(keys::key::UP, keys::ALT), Chord::new(keys::key::DOWN, keys::ALT)]
        );
        assert!(chords_in("Alt solo selected track(s)").is_empty());
        assert!(chords_in("Ctrl").is_empty());
    }

    #[test]
    fn fills_key_placeholders() {
        assert_eq!(fill_keys("Search ({0})".into(), &["⌘F".into()]), "Search (⌘F)");
        assert_eq!(fill_keys("Search ({0})".into(), &[String::new()]), "Search");
        assert_eq!(fill_keys("[{0}] typing piano".into(), &[String::new()]), "typing piano");
        assert_eq!(fill_keys("{0}".into(), &[String::new()]), "—");
        // tests/KeyText190uvTests.inc (keytext190uv_fill_keys)
        assert_eq!(fill_keys("\u{641c}\u{7d22}\u{ff08}{0}\u{ff09}".into(), &[String::new()]), "\u{641c}\u{7d22}");
        assert_eq!(fill_keys("[{0}] typing piano: {1}".into(), &[String::new(), "on".into()]), "typing piano: on");
        assert_eq!(fill_keys("Copied {0} notes: {1} pastes them".into(), &["4".into(), String::new()]), "Copied 4 notes: \u{2014} pastes them");
        assert_eq!(fill_keys("On: {0} keeps stepping back. Off: {0} undoes".into(), &["Ctrl+Z".into()]), "On: Ctrl+Z keeps stepping back. Off: Ctrl+Z undoes");
    }
}

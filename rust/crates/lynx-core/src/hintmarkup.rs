//! Markup of the hint bar texts (docs/WORKFLOW_FL.md, G12). A hint is plain text with optional tokens in
//! square brackets that the hint bar draws as glyphs instead of words:
//!   [LMB] left button (click / drag)   [2xLMB] double-click   [RMB] right button   [MMB] middle button
//!   [Wheel] mouse wheel
//!   [Ctrl] [Shift] [Alt] [Space] [F5] [Del] [L] ...   any other short key name is drawn as a key cap
//! Example: "Volume: [LMB] drag  [Ctrl] fine  [Wheel] step  [Alt][LMB] reset  [RMB] menu".
//! Only tokens of 1..10 letters, digits, '+' or '-' are markup; anything else in brackets stays text.
//! No JUCE here, so the parser is unit-tested with the core.
//!
//! Port of `core/HintMarkup.h` (header-only in the C++).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Text,  // plain words
    Mouse, // value: "LMB", "2xLMB", "RMB", "MMB" or "Wheel"
    Key,   // value: the key name as written ("Ctrl", "F5"...)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    pub kind: Kind,
    pub value: String,
}

impl Segment {
    pub fn text(value: &str) -> Self {
        Self { kind: Kind::Text, value: value.to_owned() }
    }
    pub fn mouse(value: &str) -> Self {
        Self { kind: Kind::Mouse, value: value.to_owned() }
    }
    pub fn key(value: &str) -> Self {
        Self { kind: Kind::Key, value: value.to_owned() }
    }
}

pub fn is_mouse_token(t: &str) -> bool {
    matches!(t, "LMB" | "2xLMB" | "RMB" | "MMB" | "Wheel")
}

pub fn is_token(t: &str) -> bool {
    if t.is_empty() || t.len() > 10 {
        return false;
    }
    t.bytes().all(|c| c.is_ascii_alphabetic() || c.is_ascii_digit() || c == b'+' || c == b'-')
}

/// Splits `text` into runs of text and glyph tokens (adjacent text is merged).
pub fn parse(text: &str) -> Vec<Segment> {
    let bytes = text.as_bytes();
    let mut out: Vec<Segment> = Vec::new();
    let mut add_text = |out: &mut Vec<Segment>, s: &str| {
        if s.is_empty() {
            return;
        }
        if let Some(last) = out.last_mut() {
            if last.kind == Kind::Text {
                last.value.push_str(s);
                return;
            }
        }
        out.push(Segment::text(s));
    };

    let mut i = 0usize;
    while i < bytes.len() {
        let open = match bytes[i..].iter().position(|&c| c == b'[') {
            Some(p) => i + p,
            None => {
                add_text(&mut out, &text[i..]);
                break;
            }
        };
        let close = match bytes[open + 1..].iter().position(|&c| c == b']') {
            Some(p) => open + 1 + p,
            None => {
                add_text(&mut out, &text[i..]);
                break;
            }
        };
        let token = &text[open + 1..close];
        if !is_token(token) {
            add_text(&mut out, &text[i..open + 1]); // keep the '[' and look for the next token after it
            i = open + 1;
            continue;
        }
        add_text(&mut out, &text[i..open]);
        out.push(if is_mouse_token(token) {
            Segment::mouse(token)
        } else {
            Segment::key(token)
        });
        i = close + 1;
    }
    out
}

/// The 1..10-char token rule on its own (the C++ `isToken` spelled in Rust style).
pub fn is_markup_token(t: &str) -> bool {
    is_token(t)
}

/// The text without markup, for places that cannot draw glyphs (tooltips, logs): [LMB] -> "click",
/// [Ctrl][LMB] -> "Ctrl+click"... `words` gives the words for LMB, 2xLMB, RMB, MMB and Wheel in that order.
/// Round 190sc (RC sweep, the #296 bubble showed "Alt++click"): a key gets its "+" only when the next token follows it
/// directly ([Ctrl][LMB], [Ctrl][Shift][LMB]); a text that writes the "+" itself ([Alt]+[LMB]) keeps its one "+", and a key
/// before a word ("[Ctrl] fine") gets none.
pub fn plain(text: &str) -> String {
    plain_with_words(text, &["click", "double-click", "right-click", "middle-click", "wheel"])
}

pub fn plain_with_words(text: &str, words: &[&str]) -> String {
    const MICE: [&str; 5] = ["LMB", "2xLMB", "RMB", "MMB", "Wheel"];
    let segments = parse(text);
    let mut out = String::new();
    for (idx, s) in segments.iter().enumerate() {
        match s.kind {
            Kind::Text => out.push_str(&s.value),
            Kind::Key => {
                out.push_str(&s.value);
                if idx + 1 < segments.len() && segments[idx + 1].kind != Kind::Text {
                    out.push('+');
                }
            }
            Kind::Mouse => {
                for (m, mouse) in MICE.iter().enumerate() {
                    if s.value == *mouse {
                        out.push_str(if m < words.len() { words[m] } else { &s.value });
                    }
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modifiermap::{key_names, Os};

    // ui_hint_markup_parses_mouse_and_key_tokens (UiChromeTests.inc)
    #[test]
    fn parses_mouse_and_key_tokens() {
        let s = parse("Volume: [LMB] drag  [Ctrl] fine  [Alt][LMB] reset");
        assert_eq!(s.len(), 8);
        assert_eq!(s[0], Segment::text("Volume: "));
        assert_eq!(s[1], Segment::mouse("LMB"));
        assert_eq!(s[2], Segment::text(" drag  "));
        assert_eq!(s[3], Segment::key("Ctrl"));
        assert_eq!(s[5], Segment::key("Alt"));
        assert_eq!(s[6], Segment::mouse("LMB"));
        assert_eq!(s[7], Segment::text(" reset"));

        let t = parse("[2xLMB] rename  [RMB] menu  [Wheel] zoom  [MMB] pan  [F5] [L]");
        assert_eq!(t[0].kind, Kind::Mouse);
        assert_eq!(t[0].value, "2xLMB");
        assert_eq!(t[2].value, "RMB");
        assert_eq!(t[4].value, "Wheel");
        assert_eq!(t[6].value, "MMB");
        assert_eq!(t[8].kind, Kind::Key);
        assert_eq!(t[8].value, "F5");
        assert_eq!(t.last().unwrap().kind, Kind::Key);
        assert_eq!(t.last().unwrap().value, "L"); // a letter key is a key cap

        // not markup: spaces, punctuation, empty and unclosed brackets stay text (merged into one run)
        let u = parse("a [not a key] b [] c [x");
        assert_eq!(u.len(), 1);
        assert_eq!(u[0], Segment::text("a [not a key] b [] c [x"));
        let nested = parse("[[RMB]]");
        assert_eq!(nested.len(), 3);
        assert_eq!(nested[1].kind, Kind::Mouse);
        assert!(parse("").is_empty());

        assert_eq!(plain("[Ctrl][LMB] adds"), "Ctrl+click adds");
        assert_eq!(plain_with_words("[RMB] menu", &["a", "b", "c", "d", "e"]), "c menu");
    }

    #[test]
    fn plain_one_plus_per_join_190sc() {
        assert_eq!(plain("[Alt]+[LMB] reset"), "Alt+click reset");
        assert_eq!(plain("[Ctrl]+[LMB] adds"), "Ctrl+click adds");
        assert_eq!(plain("[Shift]+[LMB] adds"), "Shift+click adds");
        assert_eq!(plain("[Alt][LMB] reset"), "Alt+click reset");
        assert_eq!(plain("[Shift][LMB] adds"), "Shift+click adds");
        assert_eq!(plain("[Ctrl][Shift][LMB] copies"), "Ctrl+Shift+click copies");
        assert_eq!(plain("[Ctrl]+[Shift]+[LMB] copies"), "Ctrl+Shift+click copies");
        assert_eq!(plain("[Ctrl]+[Shift] T"), "Ctrl+Shift T");
        assert_eq!(plain("[Ctrl][Wheel] zoom  [Alt][RMB] menu"), "Ctrl+wheel zoom  Alt+right-click menu");
        assert_eq!(plain("[Alt]+[Up] up"), "Alt+Up up");
        assert_eq!(plain("[Ctrl] fine  [Space] play"), "Ctrl fine  Space play");
        assert_eq!(plain("[Ctrl][R]"), "Ctrl+R");
    }

    #[test]
    fn plain_feeds_mac_key_names() {
        assert_eq!(key_names(&plain("[Ctrl]+[LMB] adds"), Os::Mac), "⌘+click adds");
        assert_eq!(key_names(&plain("[Alt][LMB] reset"), Os::Mac), "⌥+click reset");
        assert_eq!(key_names(&plain("[Ctrl][Shift][LMB]"), Os::Mac), "⌘+Shift+click");
        assert_eq!(key_names(&plain("[Alt]+[LMB]"), Os::Windows), "Alt+click");
    }

    #[test]
    fn token_edges() {
        assert!(is_mouse_token("Wheel") && !is_mouse_token("wheel") && !is_mouse_token("LMB "));
        assert!(is_token("F5") && is_token("Ctrl+Shift") && is_token("a-b") && is_token("+"));
        assert!(!is_token("") && !is_token("0123456789x") && !is_token("a b") && !is_token("a_b") && !is_token("a.b]"));
        // an 11-char bracket is text; a 10-char one is a key cap
        assert_eq!(parse("[0123456789x]").len(), 1);
        assert_eq!(parse("[0123456789]")[0].kind, Kind::Key);
        // adjacent text merges across a rejected bracket, and '[' alone at the end stays text
        assert_eq!(parse("a["), vec![Segment::text("a[")]);
        assert_eq!(plain("plain text"), "plain text");
        assert_eq!(plain("[MMB] pan [2xLMB] rename"), "middle-click pan double-click rename");
        // words shorter than the mouse table fall back to the token itself (the C++ `words[m]` guard)
        assert_eq!(plain_with_words("[Wheel] zoom", &["only"]), "Wheel zoom");
    }

}

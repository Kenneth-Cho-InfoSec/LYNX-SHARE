//! Port of the chord part of `src/core/KeyMap.h` / `.cpp`: key codes, modifiers, a chord's text and parsing.
//! The full key map (actions, defaults, JSON) is not part of this crate yet.

pub mod key {
    pub const SPACE: i32 = ' ' as i32;
    pub const F1: i32 = 0x10001;
    pub const F2: i32 = F1 + 1;
    pub const F3: i32 = F1 + 2;
    pub const F4: i32 = F1 + 3;
    pub const F5: i32 = F1 + 4;
    pub const F6: i32 = F1 + 5;
    pub const F7: i32 = F1 + 6;
    pub const F8: i32 = F1 + 7;
    pub const F9: i32 = F1 + 8;
    pub const F10: i32 = F1 + 9;
    pub const F11: i32 = F1 + 10;
    pub const F12: i32 = F1 + 11;
    pub const UP: i32 = 0x10020;
    pub const DOWN: i32 = UP + 1;
    pub const LEFT: i32 = UP + 2;
    pub const RIGHT: i32 = UP + 3;
    pub const PAGE_UP: i32 = UP + 4;
    pub const PAGE_DOWN: i32 = UP + 5;
    pub const HOME: i32 = UP + 6;
    pub const END: i32 = UP + 7;
    pub const ENTER: i32 = 0x10030;
    pub const ESCAPE: i32 = ENTER + 1;
    pub const TAB: i32 = ENTER + 2;
    pub const BACKSPACE: i32 = ENTER + 3;
    pub const DEL: i32 = ENTER + 4;
    pub const INSERT: i32 = ENTER + 5;
    pub const NUMPAD_PLUS: i32 = 0x10040;
    pub const NUMPAD_MINUS: i32 = NUMPAD_PLUS + 1;
    pub const NUMPAD_MULTIPLY: i32 = NUMPAD_PLUS + 2;
    pub const NUMPAD_DIVIDE: i32 = NUMPAD_PLUS + 3;
    pub const NUMPAD0: i32 = 0x10050;
    pub const NUMPAD1: i32 = NUMPAD0 + 1;
    pub const NUMPAD2: i32 = NUMPAD0 + 2;
    pub const NUMPAD3: i32 = NUMPAD0 + 3;
    pub const NUMPAD4: i32 = NUMPAD0 + 4;
    pub const NUMPAD5: i32 = NUMPAD0 + 5;
    pub const NUMPAD6: i32 = NUMPAD0 + 6;
    pub const NUMPAD7: i32 = NUMPAD0 + 7;
    pub const NUMPAD8: i32 = NUMPAD0 + 8;
    pub const NUMPAD9: i32 = NUMPAD0 + 9;
}

pub const NONE: u8 = 0;
pub const CTRL: u8 = 1;
pub const SHIFT: u8 = 2;
pub const ALT: u8 = 4;

/// The upper-case printable character of a key code, or 0 for any other key.
pub fn letter_of_key_code(code: i32) -> i32 {
    if code > ' ' as i32 && code < 0x7f {
        if ('a' as i32..='z' as i32).contains(&code) { code - 'a' as i32 + 'A' as i32 } else { code }
    } else {
        0
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Chord {
    pub key: i32,
    pub mods: u8,
}

impl Chord {
    pub const fn new(key: i32, mods: u8) -> Self {
        Self { key, mods }
    }

    /// A plain character key (letter, digit, punctuation), Space excluded.
    pub fn is_printable(&self) -> bool {
        self.key > ' ' as i32 && self.key < 0x7f
    }

    pub fn is_valid(&self) -> bool {
        self.key != 0
    }
}

struct KeyName {
    key: i32,
    name: &'static str,
}

const KEY_NAMES: &[KeyName] = &[
    KeyName { key: key::SPACE, name: "Space" },
    KeyName { key: key::ENTER, name: "Enter" },
    KeyName { key: key::ESCAPE, name: "Esc" },
    KeyName { key: key::TAB, name: "Tab" },
    KeyName { key: key::BACKSPACE, name: "Backspace" },
    KeyName { key: key::DEL, name: "Delete" },
    KeyName { key: key::INSERT, name: "Insert" },
    KeyName { key: key::UP, name: "Up" },
    KeyName { key: key::DOWN, name: "Down" },
    KeyName { key: key::LEFT, name: "Left" },
    KeyName { key: key::RIGHT, name: "Right" },
    KeyName { key: key::PAGE_UP, name: "PageUp" },
    KeyName { key: key::PAGE_DOWN, name: "PageDown" },
    KeyName { key: key::HOME, name: "Home" },
    KeyName { key: key::END, name: "End" },
    KeyName { key: key::NUMPAD_PLUS, name: "Numpad +" },
    KeyName { key: key::NUMPAD_MINUS, name: "Numpad -" },
    KeyName { key: key::NUMPAD_MULTIPLY, name: "Numpad *" },
    KeyName { key: key::NUMPAD_DIVIDE, name: "Numpad /" },
    KeyName { key: key::NUMPAD0, name: "Numpad 0" },
    KeyName { key: key::NUMPAD1, name: "Numpad 1" },
    KeyName { key: key::NUMPAD2, name: "Numpad 2" },
    KeyName { key: key::NUMPAD3, name: "Numpad 3" },
    KeyName { key: key::NUMPAD4, name: "Numpad 4" },
    KeyName { key: key::NUMPAD5, name: "Numpad 5" },
    KeyName { key: key::NUMPAD6, name: "Numpad 6" },
    KeyName { key: key::NUMPAD7, name: "Numpad 7" },
    KeyName { key: key::NUMPAD8, name: "Numpad 8" },
    KeyName { key: key::NUMPAD9, name: "Numpad 9" },
];

fn lower(s: &str) -> String {
    s.chars().map(|c| c.to_ascii_lowercase()).collect()
}

fn trim(s: &str) -> &str {
    s.trim_matches([' ', '\t', '\r', '\n'])
}

/// "Ctrl+Shift+F4", "Alt+Up", "Numpad +", "Space"... (English key names, used in the JSON file and menus).
pub fn to_string(c: &Chord) -> String {
    let mut out = String::new();
    if c.mods & CTRL != 0 {
        out += "Ctrl+";
    }
    if c.mods & SHIFT != 0 {
        out += "Shift+";
    }
    if c.mods & ALT != 0 {
        out += "Alt+";
    }
    if (key::F1..=key::F12).contains(&c.key) {
        return out + &format!("F{}", c.key - key::F1 + 1);
    }
    for k in KEY_NAMES {
        if k.key == c.key {
            return out + k.name;
        }
    }
    if c.is_printable() {
        return out + &(c.key as u8 as char).to_string();
    }
    out + "?"
}

pub fn parse_chord(text: &str) -> Option<Chord> {
    let mut rest = trim(text);
    let mut c = Chord::default();
    loop {
        let l = lower(rest);
        let mut take = |prefix: &str, m: u8| -> bool {
            let p = prefix;
            if l.len() > p.len() && l.starts_with(p) {
                c.mods |= m;
                rest = trim(&rest[p.len()..]);
                true
            } else {
                false
            }
        };
        if !(take("ctrl+", CTRL) || take("shift+", SHIFT) || take("alt+", ALT)) {
            break;
        }
    }
    let name = lower(rest);
    if name.is_empty() {
        return None;
    }
    if name.len() >= 2 && name.starts_with('f') && name[1..].bytes().all(|b| b.is_ascii_digit()) {
        let n: i32 = name[1..].parse().ok()?;
        if !(1..=12).contains(&n) {
            return None;
        }
        c.key = key::F1 + n - 1;
        return Some(c);
    }
    for k in KEY_NAMES {
        if lower(k.name) == name {
            c.key = k.key;
            return Some(c);
        }
    }
    if name == "del" {
        c.key = key::DEL;
    } else if name == "ins" {
        c.key = key::INSERT;
    } else if name == "escape" {
        c.key = key::ESCAPE;
    } else if name == "return" {
        c.key = key::ENTER;
    } else if rest.len() == 1 && rest.as_bytes()[0] > b' ' && rest.as_bytes()[0] < 0x7f {
        c.key = rest.as_bytes()[0].to_ascii_uppercase() as i32;
    } else {
        return None;
    }
    Some(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_round_trip() {
        for c in [
            Chord::new('F' as i32, CTRL),
            Chord::new(key::SPACE, CTRL | SHIFT),
            Chord::new(key::UP, ALT),
            Chord::new(key::F5, NONE),
            Chord::new(key::NUMPAD_PLUS, NONE),
        ] {
            assert_eq!(parse_chord(&to_string(&c)), Some(c));
        }
        assert_eq!(to_string(&Chord::new('F' as i32, CTRL)), "Ctrl+F");
        assert_eq!(to_string(&Chord::new(key::SPACE, CTRL | SHIFT)), "Ctrl+Shift+Space");
        assert_eq!(parse_chord("Numpad +"), Some(Chord::new(key::NUMPAD_PLUS, NONE)));
        assert_eq!(parse_chord(""), None);
        assert_eq!(parse_chord("F13"), None);
        assert_eq!(parse_chord("del"), Some(Chord::new(key::DEL, NONE)));
    }

    // KeyMap.cpp letterOfKeyCode(): printable ASCII only, letters upper-cased.
    #[test]
    fn letter_of_key_code_bounds() {
        assert_eq!(letter_of_key_code('a' as i32), 'A' as i32);
        assert_eq!(letter_of_key_code('z' as i32), 'Z' as i32);
        assert_eq!(letter_of_key_code('A' as i32), 'A' as i32);
        assert_eq!(letter_of_key_code('0' as i32), '0' as i32);
        assert_eq!(letter_of_key_code('!' as i32), '!' as i32);
        assert_eq!(letter_of_key_code(0x7e), 0x7e);
        assert_eq!(letter_of_key_code(' ' as i32), 0); // Space is not printable here
        assert_eq!(letter_of_key_code(0x7f), 0); // the limit is exclusive
        assert_eq!(letter_of_key_code(key::F1), 0);
    }

    #[test]
    fn chord_validity_and_printability() {
        assert!(!Chord::default().is_valid());
        assert!(Chord::new('A' as i32, NONE).is_valid());
        assert!(!Chord::new(' ' as i32, NONE).is_printable()); // Space is a named key
        assert!(Chord::new('!' as i32, NONE).is_printable());
        assert!(Chord::new(0x7e, NONE).is_printable());
        assert!(!Chord::new(0x7f, NONE).is_printable());
        assert!(!Chord::new(key::F1, NONE).is_printable());
    }

    // KeyMap.cpp toString(): fixed modifier order, F keys, named keys, printable keys, "?" otherwise.
    #[test]
    fn chord_texts_cover_every_branch() {
        let text = |k: i32, m: u8| to_string(&Chord::new(k, m));
        assert_eq!(text('F' as i32, CTRL | SHIFT | ALT), "Ctrl+Shift+Alt+F");
        assert_eq!(text('F' as i32, SHIFT | CTRL), "Ctrl+Shift+F"); // the order does not depend on the bits
        assert_eq!(text(key::F1, NONE), "F1");
        assert_eq!(text(key::F12, CTRL), "Ctrl+F12");
        assert_eq!(text(key::ENTER, NONE), "Enter");
        assert_eq!(text(key::ESCAPE, NONE), "Esc");
        assert_eq!(text(key::BACKSPACE, NONE), "Backspace");
        assert_eq!(text(key::DEL, NONE), "Delete");
        assert_eq!(text(key::PAGE_DOWN, ALT), "Alt+PageDown");
        assert_eq!(text(key::NUMPAD9, NONE), "Numpad 9");
        assert_eq!(text(' ' as i32, NONE), "Space");
        assert_eq!(text(';' as i32, NONE), ";");
        assert_eq!(text('f' as i32, NONE), "f"); // printable keys keep their case here
        assert_eq!(text(0, NONE), "?"); // no name and not printable
        assert_eq!(text(0x7f, NONE), "?");
        assert_eq!(text(key::F1, 8), "F1"); // unknown modifier bits are ignored
    }

    // KeyMap.cpp parseChord(): case-insensitive modifiers, key aliases and the rejects.
    #[test]
    fn chord_parsing_edge_cases() {
        let none = NONE;
        assert_eq!(parse_chord(" ctrl+SHIFT+f "), Some(Chord::new('F' as i32, CTRL | SHIFT)));
        assert_eq!(parse_chord("Alt+Ctrl+Shift+X"), Some(Chord::new('X' as i32, CTRL | SHIFT | ALT)));
        assert_eq!(parse_chord("Ctrl+Ctrl+F"), Some(Chord::new('F' as i32, CTRL))); // repeated modifier
        assert_eq!(parse_chord("F01"), Some(Chord::new(key::F1, none))); // leading zeros still parse
        assert_eq!(parse_chord("F"), Some(Chord::new('F' as i32, none))); // the single letter, not a function key
        assert_eq!(parse_chord("a"), Some(Chord::new('A' as i32, none))); // a lone key is upper-cased
        assert_eq!(parse_chord("5"), Some(Chord::new('5' as i32, none)));
        assert_eq!(parse_chord("+"), Some(Chord::new('+' as i32, none))); // plain plus is the character
        assert_eq!(parse_chord("Ctrl++"), Some(Chord::new('+' as i32, CTRL)));
        assert_eq!(parse_chord("Numpad +"), Some(Chord::new(key::NUMPAD_PLUS, none)));
        assert_eq!(parse_chord("escape"), Some(Chord::new(key::ESCAPE, none)));
        assert_eq!(parse_chord("return"), Some(Chord::new(key::ENTER, none)));
        assert_eq!(parse_chord("ins"), Some(Chord::new(key::INSERT, none)));
        assert_eq!(parse_chord("Delete"), Some(Chord::new(key::DEL, none)));
        assert_eq!(parse_chord("   "), None);
        assert_eq!(parse_chord("Ctrl+"), None); // a modifier without a key
        assert_eq!(parse_chord("Ctrl + F"), None); // the space breaks the modifier prefix
        assert_eq!(parse_chord("Numpad+"), None); // the key's name has a space
        assert_eq!(parse_chord("ab"), None);
        assert_eq!(parse_chord("\u{e9}"), None); // two UTF-8 bytes: not one key
        assert_eq!(parse_chord("F0"), None);
    }
}

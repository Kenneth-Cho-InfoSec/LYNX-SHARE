//! Port of the pure part of `src/ui/ShortcutManager.cpp`: a JUCE key event as a LYNX key-map chord, and the
//! shortcut set saved beside `keys.json`.
//!
//! The JUCE `KeyPress` itself is a platform widget type; [`KeyPress`] here is the data it carries.

use crate::keys::{self, Chord};
use crate::paths;
use std::path::PathBuf;

/// The data of a JUCE `KeyPress`: its key code and the modifiers held.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeyPress {
    pub key_code: i32,
    pub command: bool,
    pub shift: bool,
    pub alt: bool,
}

/// JUCE's key codes for the non-character keys (the values are JUCE's; the names are what matters).
pub mod key_code {
    pub const SPACE: i32 = ' ' as i32;
    pub const RETURN: i32 = '\r' as i32;
    pub const ESCAPE: i32 = 27;
    pub const TAB: i32 = '\t' as i32;
    pub const BACKSPACE: i32 = 8;
    pub const DELETE: i32 = 127;
    pub const INSERT: i32 = 0x10000 + 0x2d;
    pub const UP: i32 = 0x10000 + 0x26;
    pub const DOWN: i32 = 0x10000 + 0x28;
    pub const LEFT: i32 = 0x10000 + 0x25;
    pub const RIGHT: i32 = 0x10000 + 0x27;
    pub const PAGE_UP: i32 = 0x10000 + 0x21;
    pub const PAGE_DOWN: i32 = 0x10000 + 0x22;
    pub const HOME: i32 = 0x10000 + 0x24;
    pub const END: i32 = 0x10000 + 0x23;
    pub const NUMPAD_ADD: i32 = 0x10000 + 0x6b;
    pub const NUMPAD_SUBTRACT: i32 = 0x10000 + 0x6d;
    pub const NUMPAD_MULTIPLY: i32 = 0x10000 + 0x6a;
    pub const NUMPAD_DIVIDE: i32 = 0x10000 + 0x6f;
    pub const F1: i32 = 0x10000 + 0x70;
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
}

/// A JUCE key event -> LYNX key map chord.
pub fn chord_from_key_press(key: KeyPress) -> Chord {
    let mut c = Chord::default();
    c.mods = (if key.command { keys::CTRL } else { 0 })
        | (if key.shift { keys::SHIFT } else { 0 })
        | (if key.alt { keys::ALT } else { 0 });

    let specials: &[(i32, i32)] = &[
        (key_code::SPACE, keys::key::SPACE),
        (key_code::RETURN, keys::key::ENTER),
        (key_code::ESCAPE, keys::key::ESCAPE),
        (key_code::TAB, keys::key::TAB),
        (key_code::BACKSPACE, keys::key::BACKSPACE),
        (key_code::DELETE, keys::key::DEL),
        (key_code::INSERT, keys::key::INSERT),
        (key_code::UP, keys::key::UP),
        (key_code::DOWN, keys::key::DOWN),
        (key_code::LEFT, keys::key::LEFT),
        (key_code::RIGHT, keys::key::RIGHT),
        (key_code::PAGE_UP, keys::key::PAGE_UP),
        (key_code::PAGE_DOWN, keys::key::PAGE_DOWN),
        (key_code::HOME, keys::key::HOME),
        (key_code::END, keys::key::END),
        (key_code::NUMPAD_ADD, keys::key::NUMPAD_PLUS),
        (key_code::NUMPAD_SUBTRACT, keys::key::NUMPAD_MINUS),
        (key_code::NUMPAD_MULTIPLY, keys::key::NUMPAD_MULTIPLY),
        (key_code::NUMPAD_DIVIDE, keys::key::NUMPAD_DIVIDE),
        (key_code::F1, keys::key::F1),
        (key_code::F2, keys::key::F2),
        (key_code::F3, keys::key::F3),
        (key_code::F4, keys::key::F4),
        (key_code::F5, keys::key::F5),
        (key_code::F6, keys::key::F6),
        (key_code::F7, keys::key::F7),
        (key_code::F8, keys::key::F8),
        (key_code::F9, keys::key::F9),
        (key_code::F10, keys::key::F10),
        (key_code::F11, keys::key::F11),
        (key_code::F12, keys::key::F12),
    ];
    for (juce_code, lynx_key) in specials {
        if key.key_code == *juce_code {
            c.key = *lynx_key;
            return c;
        }
    }

    let letter = keys::letter_of_key_code(key.key_code);
    if letter != 0 {
        c.key = letter;
    }

    // On Linux X11 hands JUCE the shifted character, so Shift+1 arrived as '!': with Shift held, the US layout's
    // shifted symbols are their keys again.
    if key.shift {
        const SHIFTED: &str = ")!@#$%^&*(?_+{}|:\"<>~";
        const PLAIN: &str = "0123456789/-=[]\\;',.`";
        if c.key > 0 && c.key < 0x7f {
            if let Some(ch) = char::from_u32(c.key as u32) {
                if let Some(at) = SHIFTED.chars().position(|s| s == ch) {
                    c.key = PLAIN.chars().nth(at).unwrap() as i32;
                }
            }
        }
    }

    c
}

/// FL Studio's keys or Live / Reaper style (Settings › General › "Shortcut set").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ShortcutSet {
    #[default]
    Fl,
    LiveReaper,
}

pub fn shortcut_set_id(set: ShortcutSet) -> &'static str {
    match set {
        ShortcutSet::Fl => "fl",
        ShortcutSet::LiveReaper => "liveReaper",
    }
}

pub fn shortcut_set_from_id(id: &str) -> ShortcutSet {
    if id == "liveReaper" { ShortcutSet::LiveReaper } else { ShortcutSet::Fl }
}

pub fn shortcut_set_name(set: ShortcutSet) -> &'static str {
    match set {
        ShortcutSet::Fl => "FL Studio",
        ShortcutSet::LiveReaper => "Live / Reaper style",
    }
}

/// The key map file.
pub fn key_map_file() -> PathBuf {
    paths::settings_file("keys.json")
}

/// The chosen shortcut set (`keys-set.txt` beside `keys.json`; FL Studio's when there is none).
pub fn saved_shortcut_set() -> ShortcutSet {
    let f = paths::settings_file("keys-set.txt");
    if f.is_file() {
        shortcut_set_from_id(std::fs::read_to_string(f).map(|s| s.trim().to_owned()).unwrap_or_default().as_str())
    } else {
        ShortcutSet::Fl
    }
}

pub fn save_shortcut_set(set: ShortcutSet) -> std::io::Result<()> {
    std::fs::create_dir_all(paths::settings_folder())?;
    std::fs::write(paths::settings_file("keys-set.txt"), shortcut_set_id(set))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_and_special_keys() {
        assert_eq!(chord_from_key_press(KeyPress { key_code: 'A' as i32, ..KeyPress::default() }), Chord::new('A' as i32, keys::NONE));
        assert_eq!(chord_from_key_press(KeyPress { key_code: 'a' as i32, ..KeyPress::default() }), Chord::new('A' as i32, keys::NONE));
        assert_eq!(
            chord_from_key_press(KeyPress { key_code: 'B' as i32, command: true, shift: true, alt: true }),
            Chord::new('B' as i32, keys::CTRL | keys::SHIFT | keys::ALT)
        );
        assert_eq!(chord_from_key_press(KeyPress { key_code: key_code::SPACE, ..KeyPress::default() }), Chord::new(keys::key::SPACE, 0));
        assert_eq!(chord_from_key_press(KeyPress { key_code: key_code::F5, ..KeyPress::default() }), Chord::new(keys::key::F5, 0));
        assert_eq!(
            chord_from_key_press(KeyPress { key_code: key_code::NUMPAD_ADD, ..KeyPress::default() }),
            Chord::new(keys::key::NUMPAD_PLUS, 0)
        );
    }

    #[test]
    fn shifted_symbols_become_their_keys() {
        // X11 sends '!' for Shift+1
        assert_eq!(chord_from_key_press(KeyPress { key_code: '!' as i32, shift: true, ..KeyPress::default() }), Chord::new('1' as i32, keys::SHIFT));
        assert_eq!(chord_from_key_press(KeyPress { key_code: '?' as i32, shift: true, ..KeyPress::default() }), Chord::new('/' as i32, keys::SHIFT));
        // without Shift the symbol stays as typed
        assert_eq!(chord_from_key_press(KeyPress { key_code: '!' as i32, ..KeyPress::default() }), Chord::new('!' as i32, 0));
    }

    #[test]
    fn shortcut_set_ids() {
        for set in [ShortcutSet::Fl, ShortcutSet::LiveReaper] {
            assert_eq!(shortcut_set_from_id(shortcut_set_id(set)), set);
        }
        assert_eq!(shortcut_set_from_id("bogus"), ShortcutSet::Fl);
        assert_eq!(shortcut_set_name(ShortcutSet::Fl), "FL Studio");
    }
}

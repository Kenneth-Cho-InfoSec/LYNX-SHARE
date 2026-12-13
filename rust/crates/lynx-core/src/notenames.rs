//! Note names as FL's Settings › General › Note names / Black notes. Octave numbers stay FL's:
//! key 60 = C5. Port of `src/core/NoteNames.h`.

use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Style {
    #[default]
    English,
    Germanic, // B natural is H, B flat is B
    Solfege,  // do, re, mi, fa, sol, la, si
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum KeyLabels {
    None = 0,
    All = 1,
    #[default]
    Root = 2,
    Highlighted = 3,
}

pub static CURRENT_STYLE: AtomicI32 = AtomicI32::new(0);
pub static CURRENT_FLATS: AtomicBool = AtomicBool::new(false);
pub static KEY_LABELS: AtomicI32 = AtomicI32::new(KeyLabels::Root as i32);
pub static WHITE_KEYS_ONLY: AtomicBool = AtomicBool::new(true);

pub fn key_label_mode() -> KeyLabels {
    match KEY_LABELS.load(Ordering::Relaxed) {
        0 => KeyLabels::None,
        1 => KeyLabels::All,
        2 => KeyLabels::Root,
        3 => KeyLabels::Highlighted,
        _ => KeyLabels::Root,
    }
}

pub fn every_key_named() -> bool {
    key_label_mode() == KeyLabels::All && !WHITE_KEYS_ONLY.load(Ordering::Relaxed)
}

// LYNX's "Note names on every key" switch: on = All notes on every key, off = Root notes.
pub fn set_every_key_named(on: bool) {
    KEY_LABELS.store(if on { KeyLabels::All as i32 } else { KeyLabels::Root as i32 }, Ordering::Relaxed);
    if on {
        WHITE_KEYS_ONLY.store(false, Ordering::Relaxed);
    }
}

// Whether the Piano roll's key `key` shows its name.
pub fn labels_key(key: i32, root: bool, in_scale: bool, scale_shown: bool) -> bool {
    let pc = ((key % 12) + 12) % 12;
    let black = pc == 1 || pc == 3 || pc == 6 || pc == 8 || pc == 10;
    let white = !(black && WHITE_KEYS_ONLY.load(Ordering::Relaxed));
    match key_label_mode() {
        KeyLabels::None => false,
        KeyLabels::All => white,
        KeyLabels::Highlighted => {
            if scale_shown {
                in_scale && white
            } else {
                root
            }
        }
        KeyLabels::Root => root,
    }
}

pub fn style() -> Style {
    match CURRENT_STYLE.load(Ordering::Relaxed) {
        1 => Style::Germanic,
        2 => Style::Solfege,
        _ => Style::English,
    }
}

pub fn flats() -> bool {
    CURRENT_FLATS.load(Ordering::Relaxed)
}

// The name of pitch class 0..11 (0 = C).
pub fn pitch_name(pitch_class: i32, s: Style, use_flats: bool) -> String {
    const ENGLISH: [[&str; 12]; 2] = [
        ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"],
        ["C", "Db", "D", "Eb", "E", "F", "Gb", "G", "Ab", "A", "Bb", "B"],
    ];
    const GERMANIC: [[&str; 12]; 2] = [
        ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "B", "H"],
        ["C", "Db", "D", "Eb", "E", "F", "Gb", "G", "Ab", "A", "B", "H"],
    ];
    const SOLFEGE: [[&str; 12]; 2] = [
        ["Do", "Do#", "Re", "Re#", "Mi", "Fa", "Fa#", "Sol", "Sol#", "La", "La#", "Si"],
        ["Do", "Reb", "Re", "Mib", "Mi", "Fa", "Solb", "Sol", "Lab", "La", "Sib", "Si"],
    ];
    let pc = (((pitch_class % 12) + 12) % 12) as usize;
    let f = if use_flats { 1 } else { 0 };
    match s {
        Style::Germanic => GERMANIC[f][pc].to_string(),
        Style::Solfege => SOLFEGE[f][pc].to_string(),
        Style::English => ENGLISH[f][pc].to_string(),
    }
}

pub fn pitch_name_current(pitch_class: i32) -> String {
    pitch_name(pitch_class, style(), flats())
}

// "C5" for key 60 (FL's octave numbering), in the current style.
pub fn key_name(key: i32) -> String {
    format!("{}{}", pitch_name_current(key), key / 12)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn note_names_english_germanic_solfege() {
        assert_eq!(pitch_name(10, Style::English, false), "A#");
        assert_eq!(pitch_name(10, Style::English, true), "Bb");
        assert_eq!(pitch_name(11, Style::Germanic, false), "H");
        assert_eq!(pitch_name(10, Style::Germanic, true), "B");
        assert_eq!(pitch_name(0, Style::Solfege, false), "Do");
        assert_eq!(pitch_name(7, Style::Solfege, false), "Sol");
        assert_eq!(pitch_name(3, Style::Solfege, true), "Mib");
        assert_eq!(pitch_name(-1, Style::English, false), "B");
        assert_eq!(pitch_name(12, Style::English, false), "C");
        assert_eq!(pitch_name(13, Style::English, false), "C#");
    }

    #[test]
    fn key_names_use_fls_octaves() {
        CURRENT_STYLE.store(Style::English as i32, Ordering::Relaxed);
        CURRENT_FLATS.store(false, Ordering::Relaxed);
        assert_eq!(key_name(60), "C5");
        assert_eq!(key_name(61), "C#5");
        assert_eq!(key_name(0), "C0");
    }

    #[test]
    fn key_label_modes() {
        KEY_LABELS.store(KeyLabels::Root as i32, Ordering::Relaxed);
        WHITE_KEYS_ONLY.store(true, Ordering::Relaxed);
        assert_eq!(key_label_mode(), KeyLabels::Root);
        assert!(!every_key_named());
        assert!(labels_key(60, true, false, false));
        assert!(!labels_key(61, false, false, false));
        set_every_key_named(true);
        assert_eq!(key_label_mode(), KeyLabels::All);
        assert!(every_key_named());
        assert!(labels_key(61, false, false, false)); // white-keys-only was turned off
        set_every_key_named(false);
        assert_eq!(key_label_mode(), KeyLabels::Root);
        KEY_LABELS.store(KeyLabels::Highlighted as i32, Ordering::Relaxed);
        assert!(labels_key(62, false, true, true));
        assert!(!labels_key(63, false, false, true));
        assert!(labels_key(60, true, false, false)); // no scale: the roots
        KEY_LABELS.store(99, Ordering::Relaxed);
        assert_eq!(key_label_mode(), KeyLabels::Root);
    }
}

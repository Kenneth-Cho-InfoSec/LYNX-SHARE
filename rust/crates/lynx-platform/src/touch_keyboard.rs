//! The Touch keyboard: which note is under a point, how hard a touch plays it (velocity by how far down the key), the
//! octave shift that keeps every key in MIDI's range, and the held-note / sustain state. Port of `src/core/TouchKeyboard.h`
//! and the pure logic of `src/ui/TouchKeyboard.cpp`; sending the notes and painting are host glue.

use std::collections::{BTreeMap, BTreeSet};

pub fn is_black(note: i32) -> bool {
    matches!(note.rem_euclid(12), 1 | 3 | 6 | 8 | 10)
}

/// The index of the white key at or below `note`, counted from note 0.
pub fn white_index(note: i32) -> i32 {
    const IN_OCTAVE: [i32; 12] = [0, 0, 1, 1, 2, 3, 3, 4, 4, 5, 5, 6];
    let octave = if note >= 0 { note / 12 } else { (note - 11) / 12 };
    octave * 7 + IN_OCTAVE[note.rem_euclid(12) as usize]
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct KeyRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl KeyRect {
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    /// The leftmost key, always a C (48 = C4 as LYNX names keys).
    pub lowest: i32,
    /// White keys shown (3 octaves).
    pub white_keys: i32,
    pub width: f32,
    pub height: f32,
    /// Black keys' length, part of the height.
    pub black_length: f32,
    /// Black keys' width, part of a white key.
    pub black_width: f32,
}

impl Default for Layout {
    fn default() -> Self {
        Self { lowest: 48, white_keys: 21, width: 700.0, height: 120.0, black_length: 0.62, black_width: 0.62 }
    }
}

impl Layout {
    pub fn white_width(&self) -> f32 {
        self.width / self.white_keys.max(1) as f32
    }

    /// The last white key shown.
    pub fn highest(&self) -> i32 {
        let mut note = self.lowest;
        for _ in 1..self.white_keys {
            note += if is_black(note + 1) { 2 } else { 1 };
        }
        note
    }

    pub fn key_rect(&self, note: i32) -> KeyRect {
        let ww = self.white_width();
        if !is_black(note) {
            return KeyRect { x: (white_index(note) - white_index(self.lowest)) as f32 * ww, y: 0.0, w: ww, h: self.height };
        }
        let left = (white_index(note) - white_index(self.lowest) + 1) as f32 * ww;
        let bw = ww * self.black_width;
        KeyRect { x: left - bw * 0.5, y: 0.0, w: bw, h: self.height * self.black_length }
    }

    /// The note under (x, y): black keys are on top; -1 outside the keyboard.
    pub fn note_at(&self, x: f32, y: f32) -> i32 {
        if x < 0.0 || y < 0.0 || x >= self.width || y >= self.height {
            return -1;
        }
        let ww = self.white_width();
        let white = (x / ww).floor() as i32;
        let mut note = self.lowest;
        for _ in 0..white {
            note += if is_black(note + 1) { 2 } else { 1 };
        }
        if y < self.height * self.black_length {
            for candidate in [note - 1, note + 1] {
                if candidate >= self.lowest && candidate <= self.highest() + 1 && is_black(candidate) && self.key_rect(candidate).contains(x, y) {
                    return if (0..=127).contains(&candidate) { candidate } else { -1 };
                }
            }
        }
        if (0..=127).contains(&note) { note } else { -1 }
    }

    /// Velocity for a touch at `y`: 0.2 at the key's top, 1 at its bottom (a curve reaching ~0.8 at two thirds).
    pub fn velocity_at(&self, note: i32, y: f32) -> f32 {
        let r = self.key_rect(note);
        let t = if r.h > 0.0 { ((y - r.y) / r.h).clamp(0.0, 1.0) } else { 1.0 };
        0.2 + 0.8 * t.sqrt()
    }
}

/// Shifts the keyboard by octaves, keeping every key in 0..127 and the lowest key a C.
pub fn shift_octave(lowest: i32, octaves: i32, white_keys: i32) -> i32 {
    let mut probe = Layout { lowest, white_keys, ..Layout::default() };
    let mut best = lowest - lowest.rem_euclid(12);
    for _ in 0..octaves.abs() {
        let next = best + if octaves > 0 { 12 } else { -12 };
        probe.lowest = next;
        if next < 0 || probe.highest() > 127 {
            break;
        }
        best = next;
    }
    probe.lowest = best;
    while best >= 12 && probe.highest() > 127 {
        best -= 12;
        probe.lowest = best;
    }
    best
}

/// A key's label: the note's name, and the typing letter when the keyboard shows them.
pub fn key_label(note: i32, typing_letter: Option<&str>, flats: bool) -> String {
    let name = lynx_core::notenames::key_name(note, flats);
    match typing_letter {
        Some(letter) if !letter.is_empty() => format!("{name} {letter}"),
        _ => name,
    }
}

/// The notes held by a play surface, with Sustain: a released note sounds on until Sustain goes off (or it is played
/// again). Sends through [`NoteOut`].
pub trait NoteOut {
    fn send(&mut self, channel: i32, key: i32, velocity: f32, on: bool);
}

#[derive(Clone, Debug, Default)]
pub struct HeldNotes {
    sustained: BTreeSet<(i32, i32)>,
    sustain: bool,
    /// key -> velocity, for drawing the pressed keys.
    pub shown: BTreeMap<i32, f32>,
}

impl HeldNotes {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn sustain(&self) -> bool {
        self.sustain
    }

    pub fn note(&mut self, out: &mut dyn NoteOut, channel: i32, key: i32, velocity: f32, on: bool) {
        if !on && self.sustain {
            self.sustained.insert((channel, key));
            return;
        }
        if on && self.sustained.remove(&(channel, key)) {
            out.send(channel, key, 0.0, false);
        }
        out.send(channel, key, velocity, on);
        if on {
            self.shown.insert(key, velocity);
        } else {
            self.shown.remove(&key);
        }
    }

    /// The notes Sustain holds stop.
    pub fn flush(&mut self, out: &mut dyn NoteOut) {
        let held: Vec<_> = self.sustained.iter().copied().collect();
        self.sustained.clear();
        for (channel, key) in held {
            out.send(channel, key, 0.0, false);
            self.shown.remove(&key);
        }
    }

    pub fn set_sustain(&mut self, on: bool, out: &mut dyn NoteOut) {
        self.sustain = on;
        if !on {
            self.flush(out);
        }
    }

    pub fn release_all(&mut self, out: &mut dyn NoteOut) {
        for key in self.shown.keys().copied().collect::<Vec<_>>() {
            out.send(0, key, 0.0, false);
        }
        self.shown.clear();
        self.sustain = false;
        self.flush(out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Log {
        sent: Vec<(i32, i32, f32, bool)>,
    }
    impl NoteOut for Log {
        fn send(&mut self, channel: i32, key: i32, velocity: f32, on: bool) {
            self.sent.push((channel, key, velocity, on));
        }
    }

    #[test]
    fn black_keys_and_white_indices() {
        let black: Vec<i32> = (0..12).filter(|n| is_black(*n)).collect();
        assert_eq!(black, vec![1, 3, 6, 8, 10]);
        assert!(!is_black(-1) && is_black(-11)); // wraps
        assert_eq!(white_index(0), 0);
        assert_eq!(white_index(1), 0);
        assert_eq!(white_index(2), 1);
        assert_eq!(white_index(12), 7);
        assert_eq!(white_index(-1), -1);
    }

    #[test]
    fn the_layout_and_its_hit_test() {
        let l = Layout::default();
        assert_eq!(l.white_width(), 700.0 / 21.0);
        assert_eq!(l.highest(), 48 + 36); // three octaves of whites from C
        assert_eq!(l.note_at(0.0, 110.0), 48);
        assert_eq!(l.note_at(-1.0, 10.0), -1);
        assert_eq!(l.note_at(10.0, 200.0), -1);
        // the first black key after C sits over the boundary of the first two whites
        let ww = l.white_width();
        let c_sharp = l.key_rect(49);
        assert!(c_sharp.w < ww);
        assert_eq!(l.note_at(c_sharp.x + c_sharp.w / 2.0, 5.0), 49);
        // below the black key's length: the white key under it
        assert_eq!(l.note_at(c_sharp.x + c_sharp.w / 2.0, l.height - 1.0), 48);
    }

    #[test]
    fn velocity_grows_down_the_key() {
        let l = Layout::default();
        let top = l.velocity_at(48, 0.0);
        let mid = l.velocity_at(48, l.height / 2.0);
        let bottom = l.velocity_at(48, l.height);
        assert!((top - 0.2).abs() < 1.0e-6);
        assert!(top < mid && mid < bottom);
        assert!((bottom - 1.0).abs() < 1.0e-6);
        assert!(mid > 0.7); // most of the key plays at a useful level
    }

    #[test]
    fn the_octave_shift_stays_in_range() {
        assert_eq!(shift_octave(48, 1, 21), 60);
        assert_eq!(shift_octave(48, -1, 21), 36);
        assert_eq!(shift_octave(0, -1, 21), 0); // already at the floor
        // three octaves of whites: up until the top would pass 127
        let high = shift_octave(96, 3, 21);
        let probe = Layout { lowest: high, white_keys: 21, ..Layout::default() };
        assert!(probe.highest() <= 127);
        assert_eq!(high % 12, 0); // always a C
    }

    #[test]
    fn labels() {
        assert_eq!(key_label(60, Some("Q"), false), "C5 Q");
        assert_eq!(key_label(60, None, true), "C5");
        assert_eq!(key_label(61, Some(""), true), "Db5");
    }

    #[test]
    fn sustain_holds_a_released_note() {
        let mut log = Log::default();
        let mut held = HeldNotes::new();
        held.note(&mut log, 0, 60, 0.8, true);
        assert_eq!(held.shown.get(&60), Some(&0.8));
        held.note(&mut log, 0, 60, 0.0, false);
        assert_eq!(log.sent.last(), Some(&(0, 60, 0.0, false)));
        // with sustain on, a release is held back
        held.set_sustain(true, &mut log);
        held.note(&mut log, 0, 62, 0.7, true);
        held.note(&mut log, 0, 62, 0.0, false);
        assert_eq!(log.sent.last(), Some(&(0, 62, 0.7, true)));
        assert!(held.shown.contains_key(&62));
        // sustain off: the held note stops
        held.set_sustain(false, &mut log);
        assert_eq!(log.sent.last(), Some(&(0, 62, 0.0, false)));
        assert!(!held.shown.contains_key(&62));
        // playing the same key again while it is sustained releases it first
        held.set_sustain(true, &mut log);
        held.note(&mut log, 0, 64, 0.5, true);
        held.note(&mut log, 0, 64, 0.0, false);
        let before = log.sent.len();
        held.note(&mut log, 0, 64, 0.9, true);
        assert_eq!(log.sent[before], (0, 64, 0.0, false));
        assert_eq!(log.sent[before + 1], (0, 64, 0.9, true));
        held.release_all(&mut log);
        assert!(held.shown.is_empty());
        assert!(!held.sustain());
    }
}

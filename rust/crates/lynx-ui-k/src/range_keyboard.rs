//! The Sampler's range keyboard (`RangeKeyboard`, FL's `TQuickVectorMIDIKb`).
//!
//! Port of the pure geometry and mouse laws of `src/ui/SampleProperties.cpp`: the 128 keys laid out as 75 white
//! keys of `1001 / 75` px, the black keys over them, the key under a point, centring a key, and the click / drag
//! that sets the middle note or the low…high range. Painting and the JUCE component stay with the host.

/// The white keys of 0…127: 75 of them.
pub fn white_keys() -> Vec<i32> {
    (0..128).filter(|&k| !is_black(k)).collect()
}

/// FL's black-key mask (`0x54a`, bit `key % 12`): C# D# F# G# A#.
pub fn is_black(key: i32) -> bool {
    ((0x54a >> (key.rem_euclid(12))) & 1) != 0
}

/// The width of one white key: 1001 px for the 75 keys.
pub fn key_width() -> f32 {
    1001.0 / 75.0
}

/// The rectangle of a white key by its index in [`white_keys`]: `(x, y, width, height)`.
pub fn white_rect(index: i32, height: f32, offset: f32) -> (f32, f32, f32, f32) {
    (index as f32 * key_width() + offset, 0.0, key_width(), height)
}

/// The rectangle of `key` when it is a black key (the caller draws only those): over the white keys before it,
/// 60 % wide and high.
pub fn black_rect(key: i32, height: f32, offset: f32) -> (f32, f32, f32, f32) {
    let w = key_width();
    let whites_before = (0..key.max(0)).filter(|&k| !is_black(k)).count() as f32;
    (whites_before * w - w * 0.3 + offset, 0.0, w * 0.6, height * 0.6)
}

fn contains(r: (f32, f32, f32, f32), x: f32, y: f32) -> bool {
    x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3
}

/// The key under a point: a black key first, else the white key of its column (held to 0…127).
pub fn key_at(x: f32, y: f32, height: f32, offset: f32) -> i32 {
    for key in 0..128 {
        if is_black(key) && contains(black_rect(key, height, offset), x, y) {
            return key;
        }
    }
    let i = (((x - offset) / key_width()).floor() as i32).clamp(0, 74);
    white_keys()[i as usize]
}

/// The scroll that puts `key` in the middle of a `width`-wide keyboard: `centreOn`.
pub fn centre_on(key: i32, width: f32) -> f32 {
    let whites_before = (0..key.max(0)).filter(|&k| !is_black(k)).count() as f32;
    let lower = (width - 1001.0).min(0.0);
    (width * 0.5 - (whites_before + 0.5) * key_width()).clamp(lower, 0.0)
}

/// The keyboard's state and its mouse laws: a press anchors a key, a drag sets the range, a click sets the middle
/// note.
#[derive(Clone, Debug, PartialEq)]
pub struct RangeKeyboard {
    pub low: i32,
    pub high: i32,
    pub middle: i32,
    pub offset: f32,
    anchor: i32,
    dragged: bool,
}

impl Default for RangeKeyboard {
    fn default() -> Self {
        Self { low: 0, high: 127, middle: 60, offset: 0.0, anchor: -1, dragged: false }
    }
}

impl RangeKeyboard {
    pub fn key_at(&self, x: f32, y: f32, height: f32) -> i32 {
        key_at(x, y, height, self.offset)
    }

    pub fn centre_on(&mut self, key: i32, width: f32) {
        self.offset = centre_on(key, width);
    }

    /// `mouseDown`: remember the key under the point.
    pub fn mouse_down(&mut self, x: f32, y: f32, height: f32) {
        self.anchor = self.key_at(x, y, height);
        self.dragged = false;
    }

    /// `mouseDrag`: the new low…high range once the pointer leaves the anchor (or was already dragging).
    pub fn mouse_drag(&mut self, x: f32, y: f32, height: f32) -> Option<(i32, i32)> {
        let k = self.key_at(x, y, height);
        if k != self.anchor || self.dragged {
            self.dragged = true;
            return Some((self.anchor.min(k), self.anchor.max(k)));
        }
        None
    }

    /// `mouseUp`: the middle note when the press did not drag.
    pub fn mouse_up(&mut self) -> Option<i32> {
        if !self.dragged && self.anchor >= 0 {
            return Some(self.anchor);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-5
    }

    #[test]
    fn the_black_keys_are_fls_pattern() {
        let pattern: Vec<bool> = (0..12).map(is_black).collect();
        assert_eq!(pattern, [false, true, false, true, false, false, true, false, true, false, true, false]);
        assert!(!is_black(12) && is_black(13), "it repeats every octave");
    }

    #[test]
    fn seventy_five_white_keys_run_from_c_to_g() {
        let w = white_keys();
        assert_eq!(w.len(), 75);
        assert_eq!(&w[..8], &[0, 2, 4, 5, 7, 9, 11, 12]);
        assert_eq!(*w.last().unwrap(), 127);
        assert!(near(key_width(), 1001.0 / 75.0));
    }

    #[test]
    fn black_keys_sit_above_the_whites_before_them() {
        let w = key_width();
        let (x, y, width, height) = black_rect(1, 36.0, 0.0); // C#
        assert!(near(x, 0.7 * w) && near(width, 0.6 * w) && y == 0.0 && near(height, 21.6));
        let (x, _, _, _) = black_rect(3, 36.0, 0.0); // D#: after C and D
        assert!(near(x, 1.7 * w));
        let (x, _, _, _) = black_rect(6, 36.0, 10.0); // F#, scrolled
        assert!(near(x, 3.7 * w + 10.0));
        let white = white_rect(1, 36.0, 10.0);
        assert!(near(white.0, w + 10.0) && near(white.2, w) && white.3 == 36.0);
    }

    #[test]
    fn the_key_under_a_point_is_black_first_then_white() {
        let w = key_width();
        // the middle of a black key, high enough to be in it
        assert_eq!(key_at(w, 1.0, 36.0, 0.0), 1);
        // below the black key: the white key of the column (D)
        assert_eq!(key_at(w, 30.0, 36.0, 0.0), 2);
        // the white columns
        assert_eq!(key_at(0.5 * w, 20.0, 36.0, 0.0), 0);
        assert_eq!(key_at(1.5 * w, 20.0, 36.0, 0.0), 2);
        // held to the keyboard
        assert_eq!(key_at(-100.0, 20.0, 36.0, 0.0), 0);
        assert_eq!(key_at(10000.0, 20.0, 36.0, 0.0), 127);
        // the scroll moves the keys
        assert_eq!(key_at(w + 10.0, 1.0, 36.0, 10.0), 1);
    }

    #[test]
    fn centring_a_key_scrolls_it_to_the_middle() {
        let w = key_width();
        // C5 (60) has 35 white keys before it: its centre is 35.5 keys in, and 235 is the middle of 470 px
        assert!(near(centre_on(60, 470.0), 235.0 - 35.5 * w));
        assert!(centre_on(60, 470.0) < 0.0);
        // the first key cannot scroll right of 0
        assert_eq!(centre_on(0, 470.0), 0.0);
        // a narrow keyboard scrolls further left, a wide one no further than 0
        assert!(centre_on(60, 100.0) < centre_on(60, 470.0));
        assert_eq!(centre_on(60, 1200.0), 0.0);
    }

    #[test]
    fn a_click_sets_the_middle_and_a_drag_the_range() {
        let w = key_width();
        let h = 36.0;
        let mut k = RangeKeyboard::default();
        assert_eq!((k.low, k.high, k.middle), (0, 127, 60));
        // a click on C5 (white index 35) does not move the middle yet, it does on release
        k.mouse_down(35.5 * w, 30.0, h);
        assert_eq!(k.mouse_drag(35.5 * w, 30.0, h), None);
        assert_eq!(k.mouse_up(), Some(60));
        // a drag from C5 to E5 sets the range and consumes the release
        k.mouse_down(35.5 * w, 30.0, h);
        assert_eq!(k.mouse_drag(37.5 * w, 30.0, h), Some((60, 64)));
        assert_eq!(k.mouse_drag(36.5 * w, 30.0, h), Some((60, 62)), "the range follows back");
        assert_eq!(k.mouse_up(), None);
        // once dragged, returning to the anchor still reports it
        k.mouse_down(35.5 * w, 30.0, h);
        k.mouse_drag(37.5 * w, 30.0, h);
        assert_eq!(k.mouse_drag(35.5 * w, 30.0, h), Some((60, 60)));
        // a black key anchors too (key 1, C#)
        k.mouse_down(w, 1.0, h);
        assert_eq!(k.mouse_up(), Some(1));
    }
}

//! "Jump to time marker 1…9" (REAPER's number keys, round 190so): Marker N is the Nth marker
//! of the current arrangement from the left, as the ruler shows them, whatever its kind. The
//! plain number keys are a LYNX extra, off by default: with it on, a plain 1-9 in the focused
//! Playlist jumps to that marker while the typing keyboard is off. Port of
//! `src/core/MarkerJump.h`.

use std::sync::atomic::{AtomicBool, Ordering};

use super::marker::Marker;

static NUMBER_KEYS: AtomicBool = AtomicBool::new(false);

pub fn number_keys() -> bool {
    NUMBER_KEYS.load(Ordering::Relaxed)
}

pub fn set_number_keys(on: bool) {
    NUMBER_KEYS.store(on, Ordering::Relaxed);
}

// The index into `markers` (sorted by tick) of marker number `n` (1-based); -1 when there is none.
pub fn index_of(markers: &[Marker], n: i32) -> i32 {
    if n >= 1 && (n as usize) <= markers.len() {
        n - 1
    } else {
        -1
    }
}

// The marker number a key press asks for (1..9), or 0: not a plain number key, or the typing
// keyboard has it. `key`: the key code (the upper-case ASCII code for printable keys).
pub fn number_of_key(key: i32, any_modifier: bool, typing_keyboard: bool) -> i32 {
    if any_modifier || typing_keyboard || !(b'1' as i32..=b'9' as i32).contains(&key) {
        return 0;
    }
    key - b'0' as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    // playlistview190so_marker_numbers_count_the_arrangement_s_markers_in_time_order
    #[test]
    fn marker_numbers_count_in_time_order() {
        let mut list = vec![Marker::default(); 4];
        list[0].tick = 0;
        list[0].name = "Intro".to_string();
        list[1].tick = 384;
        list[1].numerator = 3; // a time signature change: listed on the ruler, counted too (what the user sees, left to right)
        list[2].tick = 768;
        list[3].tick = 1536;
        assert_eq!(index_of(&list, 1), 0);
        assert_eq!(index_of(&list, 3), 2);
        assert_eq!(index_of(&list, 4), 3);
        assert_eq!(index_of(&list, 5), -1); // no 5th marker: nothing happens
        assert_eq!(index_of(&list, 0), -1);
        assert_eq!(index_of(&list, -2), -1);
        // The keys: plain 1-9 in the focused Playlist only with the extra on and the typing keyboard off.
        assert!(!number_keys());
        assert_eq!(number_of_key('1' as i32, false, false), 1);
        assert_eq!(number_of_key('9' as i32, false, false), 9);
        assert_eq!(number_of_key('0' as i32, false, false), 0);
        assert_eq!(number_of_key('A' as i32, false, false), 0);
        assert_eq!(number_of_key('3' as i32, true, false), 0); // a modifier: not this key
        assert_eq!(number_of_key('3' as i32, false, true), 0); // the typing keyboard is on: the key plays its note
        set_number_keys(true);
        assert!(number_keys());
        set_number_keys(false);
        assert!(!number_keys());
    }
}

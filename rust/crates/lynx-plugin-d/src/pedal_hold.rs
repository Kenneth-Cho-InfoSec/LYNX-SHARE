//! Port of `src/core/PedalHold.h`: FL's Settings › MIDI › "Foot pedal controls note off" (round 187a).
//!
//! CC 64 at 64 or more is sustain (mode 1), CC 66 at 64 or more is sostenuto (mode 2), either below 64 is off
//! (mode 0). Per channel: pedal down marks every key 2 ("not played since the pedal went down"); sustain holds a
//! note-off back (flag 1), and a key struck again while held is released first; sostenuto only holds keys that were
//! down when it went down (flag still 2). Pedal up sends every held-back note-off.

use std::collections::HashMap;

pub const KEYS: usize = 132; // (FL's 0x84)

#[derive(Clone, Copy)]
struct State {
    mode: i32,
    flags: [u8; KEYS],
}

impl Default for State {
    fn default() -> Self {
        Self { mode: 0, flags: [0; KEYS] }
    }
}

#[derive(Default)]
pub struct PedalHold {
    channels: HashMap<i32, State>,
}

impl PedalHold {
    /// Returns false when nothing changed. `release(key)` runs for each held-back key when the pedal comes up.
    pub fn set_mode<F: FnMut(usize)>(&mut self, channel: i32, mode: i32, mut release: F) -> bool {
        let s = self.channels.entry(channel).or_default();
        if (s.mode == 0) == (mode == 0) {
            return false;
        }
        s.mode = mode;
        if mode <= 0 {
            for k in 0..KEYS {
                if s.flags[k] & 1 != 0 {
                    s.flags[k] = 0;
                    release(k);
                }
            }
        } else {
            s.flags = [2; KEYS];
        }
        true
    }

    /// A note-on: true when the same key's held-back note must be released before it plays again.
    pub fn note_on(&mut self, channel: i32, key: i32) -> bool {
        let Some(s) = self.find(channel, key) else { return false };
        let mode = s.mode;
        let flag = &mut s.flags[key as usize];
        let release_first = mode == 1 && *flag != 2; // (FL: also a second note-on of a key still down)
        *flag = 0;
        release_first
    }

    /// A note-off: true when the pedal holds it back (it is sent when the pedal comes up).
    pub fn note_off(&mut self, channel: i32, key: i32) -> bool {
        let Some(s) = self.find(channel, key) else { return false };
        let mode = s.mode;
        let flag = &mut s.flags[key as usize];
        if mode == 1 || *flag != 0 {
            *flag = 1;
            return true;
        }
        false
    }

    pub fn mode(&self, channel: i32) -> i32 {
        self.channels.get(&channel).map(|s| s.mode).unwrap_or(0)
    }

    pub fn clear(&mut self) {
        self.channels.clear();
    }

    /// The mode a pedal message sets: CC 64 (sustain) / CC 66 (sostenuto); -1: not a pedal FL takes.
    pub fn mode_for(controller: i32, value: i32) -> i32 {
        if controller != 64 && controller != 66 {
            return -1;
        }
        if value < 64 {
            0
        } else if controller == 66 {
            2
        } else {
            1
        }
    }

    fn find(&mut self, channel: i32, key: i32) -> Option<&mut State> {
        if key < 0 || key >= KEYS as i32 {
            return None;
        }
        let s = self.channels.get_mut(&channel)?;
        if s.mode <= 0 { None } else { Some(s) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::preferences::MidiPrefs;

    // tests/Pedal187aTests.inc: pedal187a_only_cc64_and_cc66_are_pedals
    #[test]
    fn only_cc64_and_cc66_are_pedals() {
        assert_eq!(PedalHold::mode_for(64, 127), 1);
        assert_eq!(PedalHold::mode_for(64, 64), 1);
        assert_eq!(PedalHold::mode_for(64, 63), 0);
        assert_eq!(PedalHold::mode_for(66, 100), 2);
        assert_eq!(PedalHold::mode_for(66, 0), 0);
        assert_eq!(PedalHold::mode_for(65, 127), -1); // (FL's mask 0x05 over CC 64..71: 64 and 66 only)
        assert_eq!(PedalHold::mode_for(67, 127), -1);
        assert_eq!(PedalHold::mode_for(1, 127), -1);
    }

    // tests/Pedal187aTests.inc: pedal187a_sustain_holds_note_offs_until_the_pedal_comes_up
    #[test]
    fn sustain_holds_note_offs_until_the_pedal_comes_up() {
        let mut h = PedalHold::default();
        let mut released = Vec::new();
        let mut rel = |k| released.push(k);

        assert!(!h.note_off(0, 60)); // no pedal: nothing held
        assert!(h.set_mode(0, 1, &mut rel));
        assert!(!h.note_on(0, 60)); // first strike after the pedal: plays
        assert!(h.note_off(0, 60)); // held back
        assert!(!h.note_on(0, 62));
        assert!(h.note_off(0, 62));
        assert!(h.note_on(0, 60)); // struck again while held: released first
        assert!(h.note_off(0, 60));
        assert!(!h.note_off(1, 60)); // another channel has no pedal
        assert!(!h.set_mode(0, 2, &mut rel)); // (FL: down stays down; sustain -> sostenuto changes nothing)
        assert_eq!(h.mode(0), 1);
        assert!(h.set_mode(0, 0, &mut rel));
        assert!(!h.set_mode(0, 0, &mut rel));
        drop(rel);
        released.sort();
        assert_eq!(released, vec![60, 62]);
        assert!(!h.note_off(0, 60)); // pedal up: plain note-offs again
    }

    // tests/Pedal187aTests.inc: pedal187a_sostenuto_holds_only_keys_down_when_pressed
    #[test]
    fn sostenuto_holds_only_keys_down_when_pressed() {
        let mut h = PedalHold::default();
        let mut released = Vec::new();
        let mut rel = |k| released.push(k);
        // C held, then the sostenuto pedal, then E played and released, then C released
        assert!(h.set_mode(3, 2, &mut rel));
        assert!(!h.note_on(3, 64)); // a key struck after the pedal: plays and stops as usual
        assert!(!h.note_off(3, 64));
        assert!(h.note_off(3, 60)); // C was down before the pedal (its flag still 2): held back
        assert!(!h.note_on(3, 60)); // sostenuto never releases first
        assert!(!h.note_off(3, 60)); // ...and the new strike stops as usual
        assert!(h.set_mode(3, 0, &mut rel));
        drop(rel);
        assert!(released.is_empty()); // (the held one was struck again and ended)
        assert!(!h.note_off(3, 200)); // out of range
    }

    // tests/Pedal187aTests.inc: pedal187a_option_is_on_by_default_and_saved
    #[test]
    fn option_is_on_by_default_and_saved() {
        let p = MidiPrefs::default();
        assert!(p.foot_pedal_note_off);
        assert!(MidiPrefs::from_text("velocity=hard").foot_pedal_note_off);
        let mut p = p;
        p.foot_pedal_note_off = false;
        let back = MidiPrefs::from_text(&p.to_text());
        assert_eq!(back, p);
        assert!(!back.foot_pedal_note_off);
    }
}

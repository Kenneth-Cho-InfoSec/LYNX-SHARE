//! Port of `core/HostKeyGate.h`: who owns a key pressed with the focus in a hosted plugin's view.
//!
//! A key the host takes on its first key-down stays the host's until it is released: the plugin never sees the
//! repeats or the key-up of a press it did not get, and it still gets the whole of any key the host left alone. The
//! host's repeats run again, as a held key repeats over the main window.

const KEYS: usize = 256;

/// The gate for the 256 key codes (`HostKeyGate`).
pub struct HostKeyGate {
    taken: [bool; KEYS],
}

impl Default for HostKeyGate {
    fn default() -> Self {
        Self { taken: [false; KEYS] }
    }
}

impl HostKeyGate {
    pub fn new() -> Self {
        Self::default()
    }

    /// True when the plugin must not get this keyboard message.
    ///
    /// `wanted` runs once per press, on its first key-down; `again` runs on each repeat of a press the host took.
    pub fn message(
        &mut self,
        key: usize,
        down: bool,
        repeat: bool,
        wanted: impl FnOnce() -> bool,
        again: impl FnOnce(),
    ) -> bool {
        if key >= KEYS {
            return false;
        }
        if !down {
            let mine = self.taken[key];
            self.taken[key] = false;
            return mine;
        }
        if !repeat {
            self.taken[key] = wanted();
        } else if self.taken[key] {
            again();
        }
        self.taken[key]
    }

    /// The same, without a repeat action.
    pub fn message_plain(
        &mut self,
        key: usize,
        down: bool,
        repeat: bool,
        wanted: impl FnOnce() -> bool,
    ) -> bool {
        self.message(key, down, repeat, wanted, || {})
    }

    pub fn holds(&self, key: usize) -> bool {
        key < KEYS && self.taken[key]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    /// Derived from `tests/Keys96Tests.inc` (`keys96_gate_keeps_a_taken_key_whole`).
    #[test]
    fn a_taken_key_stays_whole() {
        let mut gate = HostKeyGate::new();
        let asked = Cell::new(0);
        let yes = || {
            asked.set(asked.get() + 1);
            true
        };
        let no = || {
            asked.set(asked.get() + 1);
            false
        };

        // taken: the press, its repeats and its key-up all stay away from the plugin; asked once
        assert!(gate.message_plain(b'Q' as usize, true, false, yes));
        assert!(gate.message_plain(b'Q' as usize, true, true, yes));
        assert!(gate.message_plain(b'Q' as usize, true, true, no));
        assert_eq!(asked.get(), 1);
        assert!(gate.message_plain(b'Q' as usize, false, false, no));
        assert_eq!(asked.get(), 1);
        // released: nothing is left behind, the next key-up is the plugin's
        assert!(!gate.message_plain(b'Q' as usize, false, false, no));

        // left alone: the plugin gets the whole key
        assert!(!gate.message_plain(b'W' as usize, true, false, no));
        assert_eq!(asked.get(), 2);
        assert!(!gate.message_plain(b'W' as usize, true, true, yes));
        assert_eq!(asked.get(), 2);
        assert!(!gate.message_plain(b'W' as usize, false, false, yes));

        // a repeat of a key pressed before the plugin had the focus is not a new press
        assert!(!gate.message_plain(b'E' as usize, true, true, yes));
        assert_eq!(asked.get(), 2);

        // two keys at once are independent
        assert!(gate.message_plain(b'A' as usize, true, false, yes));
        assert!(!gate.message_plain(b'S' as usize, true, false, no));
        assert!(!gate.message_plain(b'S' as usize, false, false, no));
        assert!(gate.message_plain(b'A' as usize, false, false, no));

        // out of range never touches anything
        assert!(!gate.message_plain(300, true, false, yes));
        assert!(!gate.message_plain(300, false, false, yes));
    }

    /// Derived from `tests/Keys96Tests.inc` (`keys187a_a_taken_key_repeats_for_the_host`).
    #[test]
    fn a_taken_key_repeats_for_the_host() {
        let mut gate = HostKeyGate::new();
        let asked = Cell::new(0);
        let again = Cell::new(0);
        let yes = || {
            asked.set(asked.get() + 1);
            true
        };
        let no = || {
            asked.set(asked.get() + 1);
            false
        };
        let rep = || again.set(again.get() + 1);

        assert!(gate.message(0x20, true, false, yes, rep)); // Space
        assert!(gate.holds(0x20));
        assert!(gate.message(0x20, true, true, yes, rep));
        assert!(gate.message(0x20, true, true, no, rep));
        assert_eq!((asked.get(), again.get()), (1, 2));
        assert!(gate.message(0x20, false, false, no, rep));
        assert!(!gate.holds(0x20));
        assert_eq!(again.get(), 2);

        assert!(!gate.message(0x26, true, false, no, rep)); // Up, left to the plugin
        assert!(!gate.message(0x26, true, true, yes, rep));
        assert_eq!((asked.get(), again.get()), (2, 2));
        assert!(!gate.message(0x26, false, false, yes, rep));

        // a repeat of a press made before the focus came here is nobody's new press
        assert!(!gate.message(0x27, true, true, yes, rep));
        assert_eq!((asked.get(), again.get()), (2, 2));
    }
}

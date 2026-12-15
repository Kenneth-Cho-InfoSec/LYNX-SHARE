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

    /// The C++ gate's whole state machine for one key: `wanted` only on a first key-down, `again` only on a
    /// repeat the host took, key-up clears and reports what was held.
    #[test]
    fn the_gate_follows_the_cpp_state_machine() {
        let mut gate = HostKeyGate::new();
        let key = 255; // the last key it knows
        let mut taken = false;
        for (down, repeat, want) in [
            (true, false, true),
            (true, true, false),
            (true, true, false),
            (true, false, false), // a new press while held: the wanted result replaces the hold
            (true, true, true),
            (false, false, false),
            (true, true, true), // a repeat after the release: no press
            (false, false, true),
            (false, false, true), // a second key-up is not the host's
            (true, false, false),
            (true, true, true),
            (false, false, true),
        ] {
            let (mut wanted, mut again) = (0, 0);
            let got = gate.message(
                key,
                down,
                repeat,
                || {
                    wanted += 1;
                    want
                },
                || again += 1,
            );
            let (want_got, want_wanted, want_again) = if !down {
                let mine = taken;
                taken = false;
                (mine, 0, 0)
            } else if !repeat {
                taken = want;
                (taken, 1, 0)
            } else {
                (taken, 0, usize::from(taken))
            };
            assert_eq!((got, wanted, again), (want_got, want_wanted, want_again), "{down} {repeat} {want}");
            assert_eq!(gate.holds(key), taken);
        }
    }

    /// Out-of-range keys never touch the bits or run either action.
    #[test]
    fn out_of_range_keys_do_nothing() {
        let mut gate = HostKeyGate::new();
        for key in [256, 300, usize::MAX] {
            let calls = Cell::new(0);
            let wanted = || {
                calls.set(calls.get() + 1);
                true
            };
            let again = || calls.set(calls.get() + 1);
            assert!(!gate.message(key, true, false, wanted, again));
            assert!(!gate.message(key, true, true, wanted, again));
            assert!(!gate.message(key, false, false, wanted, again));
            assert!(!gate.holds(key));
            assert_eq!(calls.get(), 0);
        }
        // the boundary just inside still works
        assert!(gate.message(255, true, false, || true, || {}));
        assert!(gate.holds(255));
    }
}

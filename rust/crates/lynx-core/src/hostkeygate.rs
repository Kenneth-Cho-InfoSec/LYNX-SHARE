//! Who owns a key pressed with the focus in a hosted plugin's view (round 181c / 187a, issue #96):
//! a key the host takes on its first key-down stays the host's until it is released. Port of
//! `core/HostKeyGate.h`.

#[derive(Clone, Debug)]
pub struct HostKeyGate {
    taken: [bool; 256],
}

impl Default for HostKeyGate {
    fn default() -> Self {
        Self { taken: [false; 256] }
    }
}

impl HostKeyGate {
    // true: the plugin does not get this keyboard message. `wanted` runs once per press, on its first
    // key-down; `again` on each repeat of a press the host took.
    pub fn message<W: FnMut() -> bool, A: FnMut()>(&mut self, key: usize, down: bool, repeat: bool, mut wanted: W, mut again: A) -> bool {
        if key >= self.taken.len() {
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

    pub fn holds(&self, key: usize) -> bool {
        key < self.taken.len() && self.taken[key]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // keys96_gate_keeps_a_taken_key_whole
    #[test]
    fn gate_keeps_a_taken_key_whole() {
        let mut gate = HostKeyGate::default();
        let asked = std::cell::Cell::new(0);
        let mut yes = || {
            asked.set(asked.get() + 1);
            true
        };
        let mut no = || {
            asked.set(asked.get() + 1);
            false
        };
        // taken: the press, its repeats and its key-up all stay away from the plugin; asked once
        assert!(gate.message(b'Q' as usize, true, false, &mut yes, || {}));
        assert!(gate.message(b'Q' as usize, true, true, &mut yes, || {}));
        assert!(gate.message(b'Q' as usize, true, true, &mut no, || {}));
        assert_eq!(asked.get(), 1);
        assert!(gate.message(b'Q' as usize, false, false, &mut no, || {}));
        assert_eq!(asked.get(), 1);
        // released: nothing is left behind, the next key-up is the plugin's
        assert!(!gate.message(b'Q' as usize, false, false, &mut no, || {}));
        // left alone: the plugin gets the whole key
        assert!(!gate.message(b'W' as usize, true, false, &mut no, || {}));
        assert_eq!(asked.get(), 2);
        assert!(!gate.message(b'W' as usize, true, true, &mut yes, || {}));
        assert_eq!(asked.get(), 2);
        assert!(!gate.message(b'W' as usize, false, false, &mut yes, || {}));
        // a repeat of a key pressed before the plugin had the focus isn't a new press
        assert!(!gate.message(b'E' as usize, true, true, &mut yes, || {}));
        assert_eq!(asked.get(), 2);
        // two keys at once are independent
        assert!(gate.message(b'A' as usize, true, false, &mut yes, || {}));
        assert!(!gate.message(b'S' as usize, true, false, &mut no, || {}));
        assert!(!gate.message(b'S' as usize, false, false, &mut no, || {}));
        assert!(gate.message(b'A' as usize, false, false, &mut no, || {}));
        // out of range never touches anything
        assert!(!gate.message(300, true, false, &mut yes, || {}));
        assert!(!gate.message(300, false, false, &mut yes, || {}));
    }

    // keys96_host_repeats_a_taken_key_and_holds_it
    #[test]
    fn host_repeats_a_taken_key_and_holds_it() {
        let mut gate = HostKeyGate::default();
        let asked = std::cell::Cell::new(0);
        let again = std::cell::Cell::new(0);
        let mut yes = || {
            asked.set(asked.get() + 1);
            true
        };
        let mut no = || {
            asked.set(asked.get() + 1);
            false
        };
        let mut rep = || again.set(again.get() + 1);
        assert!(gate.message(0x20, true, false, &mut yes, &mut rep)); // Space
        assert!(gate.holds(0x20));
        assert!(gate.message(0x20, true, true, &mut yes, &mut rep));
        assert!(gate.message(0x20, true, true, &mut no, &mut rep));
        assert!(asked.get() == 1 && again.get() == 2);
        assert!(gate.message(0x20, false, false, &mut no, &mut rep));
        assert!(!gate.holds(0x20) && again.get() == 2);
    }
}

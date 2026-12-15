//! GitHub #198 (round 190ks): a hosted plugin's own notes, told apart from the echo of the notes
//! it was sent (a "MIDI thru" plugin passes its input on), so a take records each note once.
//! Port of `core/OwnNotes.h`.

// How long after a note on went in the same key coming out is its echo (50 ms).
pub const ECHO_SECONDS: f64 = 0.05;

#[derive(Clone, Debug)]
pub struct EchoGuard {
    in_at: [i64; 128],  // 1 + the sample the key's last note on went in (0: never)
    own_on: [bool; 128], // the key's last note on out was the plugin's own (its note off is too)
}

impl Default for EchoGuard {
    fn default() -> Self {
        Self { in_at: [0; 128], own_on: [false; 128] }
    }
}

impl EchoGuard {
    // A note on of `key` went into the plugin at sample `now` (the instance's running sample count).
    pub fn note_in(&mut self, key: i32, now: i64) {
        if (0..128).contains(&key) {
            self.in_at[key as usize] = now + 1;
        }
    }

    // A note on / off of `key` came out at sample `now`: true = the plugin's own (record it). A note
    // on is an echo when the same key went in within `window` samples; a note off is the plugin's
    // own when its key's last note on was.
    pub fn note_out(&mut self, key: i32, on: bool, now: i64, window: i64) -> bool {
        if !(0..128).contains(&key) {
            return false;
        }
        let k = key as usize;
        if !on {
            let own = self.own_on[k];
            self.own_on[k] = false;
            return own;
        }
        let own = self.in_at[k] == 0 || now - (self.in_at[k] - 1) > window;
        self.own_on[k] = own;
        own
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // own190ks_echo_guard_keeps_the_plugins_own_notes_and_drops_the_echo_of_its_input
    #[test]
    fn echo_guard_keeps_the_plugins_own_notes_and_drops_the_echo_of_its_input() {
        let mut g = EchoGuard::default();
        let window = 2400; // 50 ms at 48 kHz
        // a pad clicked: its note on and off are the plugin's own
        assert!(g.note_out(36, true, 1000, window));
        assert!(g.note_out(36, false, 1500, window));
        // a note the host sent that a "MIDI thru" plugin passes on: not its own, nor its off
        g.note_in(38, 5000);
        assert!(!g.note_out(38, true, 5000, window));
        assert!(!g.note_out(38, true, 5000 + window, window)); // (a plugin that delays it by up to 50 ms)
        assert!(!g.note_out(38, false, 9000, window));
        // the same pad clicked later than 50 ms after the host's note: its own again
        assert!(g.note_out(38, true, 5000 + window + 1, window));
        assert!(g.note_out(38, false, 20000, window));
        // a stray note off (no note on of its own before): nothing to record
        assert!(!g.note_out(40, false, 20000, window));
        // out-of-range keys are ignored
        assert!(!g.note_out(128, true, 0, window));
        g.note_in(-1, 0);
    }
}

//! GitHub #198 (round 190ks): a hosted plugin's own notes — what it plays from its own window (pads or keys clicked in it)
//! and sends on its MIDI output — told apart from the echo of the notes it was sent (a "MIDI thru" plugin passes its
//! input on), so a take records each note once. Audio thread, per plugin instance; no allocation.
//!
//! Port of `core/OwnNotes.h`.

/// how long after a note on went in the same key coming out is its echo (50 ms)
pub const ECHO_SECONDS: f64 = 0.05;

pub struct EchoGuard {
    in_at: [i64; 128], // 1 + the sample the key's last note on went in (0: never)
    own_on: [bool; 128], // the key's last note on out was the plugin's own (its note off is too)
}

impl Default for EchoGuard {
    fn default() -> Self {
        Self::new()
    }
}

impl EchoGuard {
    pub fn new() -> Self {
        Self {
            in_at: [0; 128],
            own_on: [false; 128],
        }
    }

    /// a note on of `key` went into the plugin at sample `now` (the instance's running sample count)
    pub fn note_in(&mut self, key: i32, now: i64) {
        if (0..128).contains(&key) {
            self.in_at[key as usize] = now + 1;
        }
    }

    /// a note on / off of `key` came out at sample `now`: true = the plugin's own (record it). A note on is an echo when
    /// the same key went in within `window` samples; a note off is the plugin's own when its key's last note on was.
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

//! Port of `src/core/VoiceLimit.h`: a channel's "Max polyphony" voice order.
//!
//! With a limit, a new note beyond it releases the oldest sounding note first (FL: "the excess
//! releases the oldest voices"). Fixed storage, no allocation.

/// Tracks sounding note keys in age order for voice-stealing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VoiceOrder {
    keys: [i8; 128],
    count: u8,
}

impl Default for VoiceOrder {
    fn default() -> Self {
        Self {
            keys: [0; 128],
            count: 0,
        }
    }
}

impl VoiceOrder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Before starting `key`: the key to release first (the oldest note) when `limit` (> 0)
    /// voices already sound, else -1. The new note becomes the newest one (a key played again
    /// moves to the end).
    pub fn note_on(&mut self, key: i32, limit: i32) -> i32 {
        if !(0..=127).contains(&key) {
            return -1;
        }
        self.remove(key);
        let mut victim = -1;
        if limit > 0 && (self.count as i32) >= limit {
            victim = self.keys[0] as i32;
            self.remove_at(0);
        }
        self.keys[self.count as usize] = key as i8;
        self.count += 1;
        victim
    }

    pub fn note_off(&mut self, key: i32) {
        self.remove(key);
    }

    pub fn clear(&mut self) {
        self.count = 0;
    }

    pub fn sounding(&self) -> i32 {
        self.count as i32
    }

    pub fn oldest(&self) -> i32 {
        if self.count > 0 {
            self.keys[0] as i32
        } else {
            -1
        }
    }

    fn remove(&mut self, key: i32) {
        let mut i = 0u8;
        while i < self.count {
            if self.keys[i as usize] as i32 == key {
                self.remove_at(i);
                return;
            }
            i += 1;
        }
    }

    fn remove_at(&mut self, i: u8) {
        let mut k = i + 1;
        while k < self.count {
            self.keys[(k - 1) as usize] = self.keys[k as usize];
            k += 1;
        }
        self.count -= 1;
    }
}

/// The limit the renderer applies to a channel: 0 = none. FL's limiter does not run on a Mono
/// channel (its notes share one voice anyway).
pub fn voice_limit_for(max_polyphony: i32, mono: bool) -> i32 {
    if max_polyphony <= 0 || mono {
        0
    } else {
        max_polyphony
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steals_oldest_when_over_limit() {
        let mut o = VoiceOrder::new();
        assert_eq!(o.note_on(60, 2), -1);
        assert_eq!(o.note_on(64, 2), -1);
        assert_eq!(o.sounding(), 2);
        assert_eq!(o.oldest(), 60);
        // third note steals the oldest (60)
        assert_eq!(o.note_on(67, 2), 60);
        assert_eq!(o.sounding(), 2);
        assert_eq!(o.oldest(), 64);
        // next steals 64
        assert_eq!(o.note_on(70, 2), 64);
        assert_eq!(o.oldest(), 67);
    }

    #[test]
    fn retrigger_moves_key_to_end() {
        let mut o = VoiceOrder::new();
        o.note_on(60, 4);
        o.note_on(64, 4);
        o.note_on(67, 4);
        // re-play 60: no steal, but 60 becomes newest
        assert_eq!(o.note_on(60, 4), -1);
        assert_eq!(o.sounding(), 3);
        assert_eq!(o.oldest(), 64);
        // now stealing removes 64, not 60
        assert_eq!(o.note_on(72, 3), 64);
        assert_eq!(o.oldest(), 67);
    }

    #[test]
    fn note_off_and_clear() {
        let mut o = VoiceOrder::new();
        o.note_on(60, 0);
        o.note_on(64, 0);
        o.note_off(60);
        assert_eq!(o.sounding(), 1);
        assert_eq!(o.oldest(), 64);
        o.note_off(99); // unknown, no-op
        assert_eq!(o.sounding(), 1);
        o.clear();
        assert_eq!(o.sounding(), 0);
        assert_eq!(o.oldest(), -1);
    }

    #[test]
    fn out_of_range_key_is_ignored() {
        let mut o = VoiceOrder::new();
        assert_eq!(o.note_on(-1, 1), -1);
        assert_eq!(o.note_on(128, 1), -1);
        assert_eq!(o.sounding(), 0);
    }

    #[test]
    fn no_limit_never_steals() {
        let mut o = VoiceOrder::new();
        for k in 0..128 {
            assert_eq!(o.note_on(k, 0), -1);
        }
        assert_eq!(o.sounding(), 128);
        assert_eq!(o.oldest(), 0);
    }

    #[test]
    fn limit_one_is_mono_voice_stealing() {
        let mut o = VoiceOrder::new();
        assert_eq!(o.note_on(60, 1), -1);
        assert_eq!(o.note_on(61, 1), 60);
        assert_eq!(o.note_on(62, 1), 61);
        assert_eq!(o.sounding(), 1);
        assert_eq!(o.oldest(), 62);
    }

    #[test]
    fn voice_limit_for_matches_fl_rule() {
        assert_eq!(voice_limit_for(0, false), 0);
        assert_eq!(voice_limit_for(-1, false), 0);
        assert_eq!(voice_limit_for(8, false), 8);
        // FL's limiter does not run on a Mono channel
        assert_eq!(voice_limit_for(8, true), 0);
        assert_eq!(voice_limit_for(0, true), 0);
    }
}

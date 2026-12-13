//! A channel's "Max polyphony" (FL's Channel settings > Polyphony > Max).
//! Port of `src/core/VoiceLimit.h`.

/// Tracks sounding voices in age order so the oldest can be released first.
#[derive(Clone, Debug)]
pub struct VoiceOrder {
    keys: [i8; 128],
    count: i32,
}

impl Default for VoiceOrder {
    fn default() -> Self {
        Self { keys: [0; 128], count: 0 }
    }
}

impl VoiceOrder {
    /// Before starting `key`: the key to release first (the oldest note) when
    /// `limit` (> 0) voices already sound, else -1. The new note becomes the
    /// newest one (a key played again moves to the end).
    pub fn note_on(&mut self, key: i32, limit: i32) -> i32 {
        if !(0..=127).contains(&key) {
            return -1;
        }
        self.remove(key);
        let mut victim = -1;
        if limit > 0 && self.count >= limit {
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
        self.count
    }

    pub fn oldest(&self) -> i32 {
        if self.count > 0 {
            self.keys[0] as i32
        } else {
            -1
        }
    }

    fn remove(&mut self, key: i32) {
        let mut i = 0;
        while i < self.count {
            if self.keys[i as usize] as i32 == key {
                self.remove_at(i);
                return;
            }
            i += 1;
        }
    }

    fn remove_at(&mut self, i: i32) {
        let mut k = i + 1;
        while k < self.count {
            self.keys[(k - 1) as usize] = self.keys[k as usize];
            k += 1;
        }
        self.count -= 1;
    }
}

/// The limit the renderer applies to a channel: 0 = none. FL's limiter does not
/// run on a Mono channel (its notes share one voice anyway).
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
    fn rea139_max_polyphony_releases_the_oldest() {
        let mut order = VoiceOrder::default();
        assert_eq!(order.note_on(60, 2), -1);
        assert_eq!(order.note_on(64, 2), -1);
        assert_eq!(order.note_on(67, 2), 60); // the oldest goes
        assert_eq!(order.sounding(), 2);
        assert_eq!(order.oldest(), 64);
        order.note_off(64);
        assert_eq!(order.note_on(70, 2), -1);
        assert_eq!(order.oldest(), 67);
        assert_eq!(order.note_on(67, 2), -1); // played again: the newest
        assert_eq!(order.oldest(), 70);
        // (round 168l: FL's limiter does not run on a Mono channel at all)
        assert_eq!(voice_limit_for(0, false), 0);
        assert_eq!(voice_limit_for(1, true), 0);
        assert_eq!(voice_limit_for(1, false), 1);
        assert_eq!(voice_limit_for(4, true), 0);
    }

    #[test]
    fn out_of_range_and_clear() {
        let mut order = VoiceOrder::default();
        assert_eq!(order.note_on(-1, 2), -1);
        assert_eq!(order.note_on(128, 2), -1);
        assert_eq!(order.sounding(), 0);
        order.note_on(60, 0);
        order.note_on(61, 0);
        assert_eq!(order.sounding(), 2);
        order.clear();
        assert_eq!(order.sounding(), 0);
        assert_eq!(order.oldest(), -1);
    }
}

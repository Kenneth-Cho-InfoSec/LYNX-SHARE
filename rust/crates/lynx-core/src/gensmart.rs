//! FL's smart disable for a generator (a hosted instrument), round 190ok: after 4 s of continuous
//! silence with nothing sent, the generator is not called until it has events again. Port of
//! `core/GeneratorSmartDisable.h`.

pub const SILENCE_LEVEL: f32 = 1.5849e-5; // -96 dBFS
pub const HOLD_SECONDS: f64 = 4.0;

// Samples of the hold at `sample_rate` (FL: rate << 2).
pub const fn hold_samples(sample_rate: f64) -> i64 {
    if sample_rate > 0.0 { (sample_rate * HOLD_SECONDS) as i64 } else { (44100 * 4) as i64 }
}

// True when every sample of the `channels` buffers (`n` each) is at or under -96 dB.
pub fn silent(channels: &[Option<&[f32]>], n: usize) -> bool {
    for x in channels {
        let Some(x) = x else { continue };
        for &v in x.iter().take(n) {
            // (a NaN counts as sound: the plugin is not put to sleep)
            if !(v.abs() <= SILENCE_LEVEL) {
                return false;
            }
        }
    }
    true
}

#[derive(Clone, Copy, Debug, Default)]
pub struct State {
    pub silent_samples: i64,
}

impl State {
    // The generator is asleep: not called while nothing is sent to it.
    pub fn asleep(&self, hold: i64) -> bool {
        self.silent_samples >= hold
    }

    // After a rendered block of `n` samples: `events` = something was sent to it for this block,
    // `quiet` = its output was silent.
    pub fn rendered(&mut self, n: i32, events: bool, quiet: bool) {
        if events || !quiet {
            self.silent_samples = 0;
        } else {
            self.silent_samples += n as i64;
        }
    }

    // Something is sent to it (it wakes and counts from zero).
    pub fn wake(&mut self) {
        self.silent_samples = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // perf190ok_generator_smart_disable_sleeps_after_4_s_of_silence_and_wakes_on_events
    #[test]
    fn generator_smart_disable_sleeps_after_4_s_of_silence_and_wakes_on_events() {
        let hold = hold_samples(48000.0);
        assert_eq!(hold, 192000);
        let mut s = State::default();
        // 3.9 s of silence: still awake; an audible block starts the count again
        for _ in 0..3900 * 48 / 256 {
            s.rendered(256, false, true);
        }
        assert!(!s.asleep(hold));
        s.rendered(256, false, false);
        assert_eq!(s.silent_samples, 0);
        // an event (a note sent) also starts it again, even on a silent block
        for _ in 0..100 {
            s.rendered(256, false, true);
        }
        s.rendered(256, true, true);
        assert_eq!(s.silent_samples, 0);
        // 4 s of continuous silence with nothing sent: asleep
        let mut i = 0;
        while i * 256 < hold {
            s.rendered(256, false, true);
            i += 1;
        }
        assert!(s.asleep(hold));
        s.wake();
        assert!(!s.asleep(hold));
        // the silence test: -96 dB and under is silence, a NaN or anything louder is not
        let mut a = vec![1.0e-5f32; 256];
        let mut b = vec![-1.5e-5f32; 256];
        assert!(silent(&[Some(&a), Some(&b)], 256));
        b[100] = 2.0e-5;
        assert!(!silent(&[Some(&a), Some(&b)], 256));
        b[100] = f32::NAN;
        assert!(!silent(&[Some(&a), Some(&b)], 256));
        assert!(silent(&[None], 256));
    }
}

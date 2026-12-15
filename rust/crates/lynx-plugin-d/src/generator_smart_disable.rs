//! FL's smart disable for a hosted generator. Port of `src/core/GeneratorSmartDisable.h`.
//!
//! While the generator's smart disable is on and it has no events pending, each rendered
//! block is tested for silence. Silent blocks add their length to a counter; at the hold
//! (4 s) the generator is not called until it has events again. An event or an audible
//! block starts the count again.

/// -96 dBFS, the level at or under which a sample is silence.
pub const SILENCE_LEVEL: f32 = 1.5849e-5;
pub const HOLD_SECONDS: f64 = 4.0;

/// Samples of the hold at `sample_rate` (FL: rate << 2). A non-positive rate uses 44.1 kHz.
pub fn hold_samples(sample_rate: f64) -> i64 {
    if sample_rate > 0.0 {
        (sample_rate * HOLD_SECONDS) as i64
    } else {
        (44100.0 * HOLD_SECONDS) as i64
    }
}

/// True when every sample of the first `n` of each channel is at or under -96 dB.
/// A `None` channel is skipped; a NaN counts as sound.
pub fn silent(channels: &[Option<&[f32]>], n: usize) -> bool {
    for channel in channels {
        let Some(x) = channel else { continue };
        for &sample in x.iter().take(n) {
            if !(sample.abs() <= SILENCE_LEVEL) {
                return false;
            }
        }
    }
    true
}

/// The audio thread's counter for one generator.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub silent_samples: i64,
}

impl State {
    /// The generator is asleep: not called while nothing is sent to it.
    pub fn asleep(&self, hold: i64) -> bool {
        self.silent_samples >= hold
    }

    /// After a rendered block: `events` = something was sent for this block,
    /// `quiet` = its output was silent.
    pub fn rendered(&mut self, n: i32, events: bool, quiet: bool) {
        if events || !quiet {
            self.silent_samples = 0;
        } else {
            self.silent_samples += n as i64;
        }
    }

    /// Something is sent to it: it wakes and counts from zero.
    pub fn wake(&mut self) {
        self.silent_samples = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/Perf190okTests.inc: perf190ok_generator_smart_disable_sleeps_after_4_s_of_silence_and_wakes_on_events
    #[test]
    fn sleeps_after_four_seconds_of_silence_and_wakes_on_events() {
        let hold = hold_samples(48000.0);
        assert_eq!(hold, 192000);
        let mut state = State::default();
        // 3.9 s of silence: still awake; an audible block starts the count again
        for _ in 0..3900 * 48 / 256 {
            state.rendered(256, false, true);
        }
        assert!(!state.asleep(hold));
        state.rendered(256, false, false);
        assert_eq!(state.silent_samples, 0);
        // an event also starts it again, even on a silent block
        for _ in 0..100 {
            state.rendered(256, false, true);
        }
        state.rendered(256, true, true);
        assert_eq!(state.silent_samples, 0);
        // 4 s of continuous silence with nothing sent: asleep
        let mut i = 0;
        while i * 256 < hold {
            state.rendered(256, false, true);
            i += 1;
        }
        assert!(state.asleep(hold));
        state.wake();
        assert!(!state.asleep(hold));

        // -96 dB and under is silence; anything louder or a NaN is not
        let mut a = vec![1.0e-5_f32; 256];
        let mut b = vec![-1.5e-5_f32; 256];
        assert!(silent(&[Some(&a[..]), Some(&b[..])], 256));
        b[100] = 2.0e-5;
        assert!(!silent(&[Some(&a[..]), Some(&b[..])], 256));
        b[100] = f32::NAN;
        assert!(!silent(&[Some(&a[..]), Some(&b[..])], 256));
        assert!(silent(&[None], 256));
        a[0] = 2.0e-5;
        assert!(!silent(&[Some(&a[..])], 1));
        assert!(silent(&[Some(&a[..])], 0));
    }
}

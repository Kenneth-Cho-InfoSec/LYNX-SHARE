//! Port of `src/core/PluginWarmup.h`: export "Plugin warm-up" (round 155).
//!
//! An export builds its own engine: every hosted plugin is a fresh instance whose saved state was just restored,
//! then it is re-prepared for the offline render mode. Some plugins finish that work later — bridged plugins
//! forwarding state over IPC, samplers streaming in the background, convolution reverbs loading their impulse.
//! An offline render runs much faster than real time, so without a wait the first second of the file is rendered
//! by half-loaded plugins.
//!
//! Before the render starts, silent blocks are processed and thrown away until at least the minimum audio and
//! wall time passed and what the plugins report (`signature`) stayed the same for the stable window, or the
//! maximum wall time passed.

/// How long the warm-up waits at least / at most.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub min_audio_seconds: f64,
    pub min_wall_seconds: f64,
    pub stable_wall_seconds: f64,
    pub max_wall_seconds: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Self { min_audio_seconds: 1.0, min_wall_seconds: 1.0, stable_wall_seconds: 0.3, max_wall_seconds: 10.0 }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Result {
    pub blocks: i32,
    pub audio_seconds: f64,
    pub wall_seconds: f64,
    pub signature_changes: i32, // how many times what the plugins report changed during the warm-up
    pub timed_out: bool,
    pub cancelled: bool, // process() returned a negative length
}

/// Runs the warm-up. `process()` renders one discarded silent block and returns its length in samples
/// (negative: cancel); `signature()` is a hash of what the plugins report; `now()` is a clock in seconds;
/// `idle(seconds)` lets other threads run (the blocks are paced so the audio processed does not run ahead of
/// real time by more than a block or so).
pub fn run<P, S, N, I>(settings: &Settings, sample_rate: f64, mut process: P, mut signature: S, mut now: N, mut idle: I) -> Result
where
    P: FnMut() -> i32,
    S: FnMut() -> u64,
    N: FnMut() -> f64,
    I: FnMut(f64),
{
    let mut r = Result::default();
    let start = now();
    let mut last = signature();
    let mut stable_since = start;
    let mut samples: i64 = 0;
    let rate = sample_rate.max(1.0);

    loop {
        let t = now();
        r.wall_seconds = t - start;
        r.audio_seconds = samples as f64 / rate;

        if r.wall_seconds >= settings.max_wall_seconds {
            r.timed_out = true;
            break;
        }

        let sig = signature();
        if sig != last {
            last = sig;
            stable_since = t;
            r.signature_changes += 1;
        }

        if r.audio_seconds >= settings.min_audio_seconds
            && r.wall_seconds >= settings.min_wall_seconds
            && t - stable_since >= settings.stable_wall_seconds
        {
            break;
        }

        // ahead of real time: give the plugins' threads (and the message thread) a moment instead of spinning
        if r.audio_seconds > r.wall_seconds + 0.02 && r.audio_seconds >= settings.min_audio_seconds {
            idle((r.audio_seconds - r.wall_seconds).min(0.01));
            continue;
        }

        let n = process();
        if n < 0 {
            r.cancelled = true;
            break;
        }
        samples += n.max(1) as i64;
        r.blocks += 1;
    }

    r
}

/// FNV-1a over the values that make up a signature (latency, quantised parameter values).
#[derive(Clone, Copy, Debug)]
pub struct Hash {
    pub value: u64,
}

impl Default for Hash {
    fn default() -> Self {
        Self { value: 1469598103934665603 }
    }
}

impl Hash {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, v: u64) {
        for i in 0..8 {
            self.value ^= (v >> (i * 8)) & 0xff;
            self.value = self.value.wrapping_mul(1099511628211);
        }
    }

    // parameter values are quantised so float noise in a plugin's cache does not count as a change
    pub fn add_value(&mut self, v: f32) {
        self.add((v * 100000.0) as i64 as u64);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    // tests/Render155Tests.inc: render155_warm_up_minimums_timeout_and_cancel
    #[test]
    fn stops_at_the_minimums_when_nothing_changes() {
        let clock = Cell::new(0.0);
        let blocks = Cell::new(0);
        let s = Settings::default();
        let r = run(
            &s,
            48000.0,
            || {
                blocks.set(blocks.get() + 1);
                clock.set(clock.get() + 0.0001);
                512
            },
            || 7u64,
            || clock.get(),
            |d| clock.set(clock.get() + d),
        );
        assert!(!r.timed_out && !r.cancelled && r.signature_changes == 0);
        assert!(r.audio_seconds >= s.min_audio_seconds && r.wall_seconds >= s.min_wall_seconds && r.wall_seconds < s.min_wall_seconds + 0.1);
        assert_eq!(r.blocks, blocks.get());
    }

    #[test]
    fn a_plugin_that_never_stops_changing_times_out() {
        let clock = Cell::new(0.0);
        let n = Cell::new(0u64);
        let mut s = Settings::default();
        s.max_wall_seconds = 2.0;
        let r = run(
            &s,
            48000.0,
            || {
                clock.set(clock.get() + 0.001);
                512
            },
            || {
                n.set(n.get() + 1);
                n.get()
            },
            || clock.get(),
            |d| clock.set(clock.get() + d),
        );
        assert!(r.timed_out && r.wall_seconds >= 2.0 && r.wall_seconds < 2.1);
    }

    #[test]
    fn a_negative_block_cancels() {
        let clock = Cell::new(0.0);
        let blocks = Cell::new(0);
        let r = run(
            &Settings::default(),
            48000.0,
            || {
                clock.set(clock.get() + 0.001);
                blocks.set(blocks.get() + 1);
                if blocks.get() > 5 { -1 } else { 512 }
            },
            || 1u64,
            || clock.get(),
            |d| clock.set(clock.get() + d),
        );
        assert!(r.cancelled && r.blocks == 5);
    }

    #[test]
    fn quantised_values_hide_float_noise() {
        let (mut a, mut b, mut c) = (Hash::new(), Hash::new(), Hash::new());
        a.add_value(0.5);
        b.add_value(0.5 + 1.0e-7);
        c.add_value(0.51);
        assert_eq!(a.value, b.value);
        assert_ne!(a.value, c.value);
    }

    // tests/Render155Tests.inc: render155_warm_up_waits_for_a_state_applied_late_in_real_time (the timing half)
    #[test]
    fn waits_for_the_signature_to_settle_in_real_time() {
        let clock = Cell::new(0.0f64);
        // values arrive one by one from 0.3 s to 2.0 s of wall time, whatever the block count
        let gain = RefCell::new(0.0f32);
        let s = Settings::default();
        let r = run(
            &s,
            48000.0,
            || {
                clock.set(clock.get() + 0.001);
                let t = clock.get();
                if t >= 2.0 {
                    *gain.borrow_mut() = 0.5; // the state landed
                } else if t >= 0.3 {
                    // one more reported value every 0.2 s (tests/Render155Tests.inc: LateState)
                    *gain.borrow_mut() = 0.75 - 0.01 * ((t - 0.3) / 0.2) as i32 as f32;
                }
                512
            },
            || {
                let mut h = Hash::new();
                h.add_value(*gain.borrow());
                h.value
            },
            || clock.get(),
            |d| clock.set(clock.get() + d),
        );
        assert!(!r.timed_out);
        assert!(r.signature_changes >= 5, "changes: {}", r.signature_changes);
        assert!(r.wall_seconds >= 2.0 + s.stable_wall_seconds - 0.02 && r.wall_seconds < 2.5, "wall: {}", r.wall_seconds);
        // paced: the discarded audio does not run far ahead of real time once the minimum is processed
        assert!(r.audio_seconds <= r.wall_seconds + 0.05, "audio {} wall {}", r.audio_seconds, r.wall_seconds);
    }
}

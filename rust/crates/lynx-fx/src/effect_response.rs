//! Port of `src/core/EffectResponse.h`: measured pictures of a built-in effect for its
//! editor — the magnitude response of a fresh instance of the slot's engine with the
//! slot's settings (an impulse after the engine settled), and its input → output curve
//! over one cycle of a full-scale sine. Nothing here runs on the audio thread.
//!
//! Boundary: the C++ takes an `EffectSlot` and builds a fresh instance with
//! `makeEffect(slot)`; here the caller passes the fresh instance (the slot/factory
//! types live with the song model), exactly as the other ports in this crate take a
//! made effect. The measurement itself is operation-for-operation the C++.

use lynx_dsp::effects::{Effect, EffectParams};

/// The C++ defaults: 48 kHz, 8192 settle samples, 8192 response samples.
pub const DEFAULT_SAMPLE_RATE: f64 = 48000.0;
pub const DEFAULT_SETTLE: i32 = 8192;
pub const DEFAULT_LENGTH: i32 = 8192;
const BLOCK: usize = 256;

/// Magnitude (dB) at each frequency of `hz`, from the impulse response of a fresh
/// instance (C++ `fxresponse::responseDb` with the defaults).
pub fn response_db(fx: &mut dyn Effect, params: &EffectParams, hz: &[f64]) -> Vec<f32> {
    response_db_with(fx, params, hz, DEFAULT_SAMPLE_RATE, DEFAULT_SETTLE, DEFAULT_LENGTH)
}

/// `response_db` with the sample rate, settle run and response length spelled out.
pub fn response_db_with(
    fx: &mut dyn Effect,
    params: &EffectParams,
    hz: &[f64],
    sample_rate: f64,
    settle: i32,
    length: i32,
) -> Vec<f32> {
    // The engine first runs on silence for `settle` samples so its parameter glides
    // end; the impulse is 0.25 (well inside every engine's linear range), the
    // response is read over `length` samples.
    fx.prepare(sample_rate);
    fx.reset();
    let (mut l, mut r) = (vec![0.0f32; BLOCK], vec![0.0f32; BLOCK]);
    let mut done = 0;
    while done < settle {
        l.fill(0.0);
        r.fill(0.0);
        fx.process(&mut l, &mut r, BLOCK, params, 120.0);
        done += BLOCK as i32;
    }
    let length = length.max(0) as usize;
    let mut ir = vec![0.0f32; length];
    let latency = fx.latency_samples().max(0);
    let mut done = 0usize;
    while done < length + latency as usize {
        l.fill(0.0);
        r.fill(0.0);
        if done == 0 {
            l[0] = 0.25;
            r[0] = 0.25;
        }
        fx.process(&mut l, &mut r, BLOCK, params, 120.0);
        for i in 0..BLOCK {
            let at = done as i32 + i as i32 - latency;
            if at >= 0 && (at as usize) < length {
                ir[at as usize] = 0.5 * (l[i] + r[i]) * 4.0;
            }
        }
        done += BLOCK;
    }
    let mut out = Vec::with_capacity(hz.len());
    for &f in hz {
        let w = 6.283185307179586 * f / sample_rate;
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for n in 0..length {
            re += ir[n] as f64 * (w * n as f64).cos();
            im -= ir[n] as f64 * (w * n as f64).sin();
        }
        out.push((10.0 * (1e-12f64).max(re * re + im * im).log10()) as f32);
    }
    out
}

/// One cycle of the output (left channel, `points` samples) for a full-scale
/// 93.75 Hz sine at 48 kHz after 0.5 s (C++ `fxresponse::transferCycle` with the
/// defaults): a waveshaper's curve is read as output against the input sine.
pub fn transfer_cycle(fx: &mut dyn Effect, params: &EffectParams, points: usize) -> Vec<f32> {
    transfer_cycle_with(fx, params, points, DEFAULT_SAMPLE_RATE)
}

/// `transfer_cycle` with the sample rate spelled out.
pub fn transfer_cycle_with(fx: &mut dyn Effect, params: &EffectParams, points: usize, sample_rate: f64) -> Vec<f32> {
    fx.prepare(sample_rate);
    fx.reset();
    let period = (sample_rate / 93.75).round().max(1.0) as usize; // 512 samples at 48 kHz
    let (mut l, mut r) = (vec![0.0f32; BLOCK], vec![0.0f32; BLOCK]);
    let mut last = vec![0.0f32; period];
    let total = ((sample_rate * 0.5) as usize / period + 1) * period;
    let latency = fx.latency_samples().max(0) as usize;
    let mut done = 0usize;
    while done < total + latency {
        for i in 0..BLOCK {
            l[i] = (6.283185307179586 * ((done + i) % period) as f64 / period as f64).sin() as f32;
            r[i] = l[i];
        }
        fx.process(&mut l, &mut r, BLOCK, params, 120.0);
        for i in 0..BLOCK {
            let at = done as i32 + i as i32 - latency as i32;
            if at >= 0 && (at as usize) >= total - period && (at as usize) < total {
                last[at as usize - (total - period)] = l[i];
            }
        }
        done += BLOCK;
    }
    (0..points).map(|p| last[(p * period / points.max(1)).min(period - 1)]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fl_legacy_fx::{make_bass_boost, make_eq7};
    use std::any::Any;

    // An identity effect, and the same delayed by `latency` samples reporting that
    // latency: the exactness checks for the impulse scaling and latency alignment.
    struct Pass {
        latency: i32,
        buf: Vec<f32>,
        at: usize,
    }
    impl Pass {
        fn new(latency: i32) -> Self {
            Pass { latency, buf: vec![0.0; latency.max(1) as usize], at: 0 }
        }
    }
    impl Effect for Pass {
        fn prepare(&mut self, _sample_rate: f64) {}
        fn reset(&mut self) {
            self.buf.iter_mut().for_each(|v| *v = 0.0);
            self.at = 0;
        }
        fn process(&mut self, l: &mut [f32], r: &mut [f32], n: usize, _p: &EffectParams, _bpm: f64) {
            for i in 0..n {
                if self.latency == 0 {
                    r[i] = l[i];
                    continue;
                }
                let d = self.buf[self.at];
                self.buf[self.at] = l[i];
                self.at = (self.at + 1) % self.buf.len();
                l[i] = d;
                r[i] = d;
            }
        }
        fn latency_samples(&self) -> i32 {
            self.latency
        }
        fn as_any(&self) -> &dyn Any {
            self
        }
        fn as_any_mut(&mut self) -> &mut dyn Any {
            self
        }
    }

    fn params() -> EffectParams {
        [0.0; lynx_dsp::effects::MAX_EFFECT_PARAMS]
    }

    #[test]
    fn impulse_response_of_a_passthrough_is_flat() {
        // ir = [1, 0, …] (0.25 impulse, mono-summed ×4): the DFT magnitude is 1
        // at every frequency, latency or not.
        for latency in [0, 3] {
            let mut fx = Pass::new(latency);
            let out = response_db_with(&mut fx, &params(), &[0.0, 100.0, 1000.0, 10000.0, 20000.0], 48000.0, 256, 8192);
            assert_eq!(out.len(), 5);
            for v in &out {
                assert!(v.abs() < 1e-3, "latency {latency}: {v} dB");
            }
        }
        assert!(response_db_with(&mut Pass::new(0), &params(), &[], 48000.0, 256, 8192).is_empty());
    }

    #[test]
    fn transfer_cycle_of_a_passthrough_is_the_sine() {
        let mut fx = Pass::new(0);
        let curve = transfer_cycle(&mut fx, &params(), 64);
        assert_eq!(curve.len(), 64);
        assert!(curve[0].abs() < 1e-6);
        assert!((curve[16] - 1.0).abs() < 1e-6, "top = {}", curve[16]);
        assert!((curve[48] + 1.0).abs() < 1e-6);
    }

    #[test]
    fn transfer_cycle_aligns_by_the_reported_latency() {
        // Delayed by 3, but the C++ reads the last period back by the latency:
        // the curve is the sine aligned to the input again (an unaligned read
        // would lag it by 3 samples: sin(2π·61/512) ≈ 0.682 at p = 8).
        let mut fx = Pass::new(3);
        let curve = transfer_cycle(&mut fx, &params(), 64);
        let want = (6.283185307179586f64 * 64.0 / 512.0).sin() as f32;
        assert!((curve[8] - want).abs() < 1e-5, "{} vs {want}", curve[8]);
    }

    // Design168rTests.inc `design168r_response_and_transfer_pictures`: Bass Boost
    // lifts the lows, a flat 7-band EQ is flat.
    #[test]
    fn design168r_response_pictures() {
        let mut p = params();
        p[0] = 0.3; // Frequency
        p[1] = 1.0; // Amount
        let b = response_db(&mut *make_bass_boost(), &p, &[60.0, 5000.0]);
        assert_eq!(b.len(), 2);
        assert!(b[0] > b[1] + 2.0, "bass boost {} dB at 60 Hz vs {} at 5 kHz", b[0], b[1]);

        let mut p = params();
        for v in &mut p[..7] {
            *v = 0.5; // every band at 0 dB
        }
        let flat = response_db(&mut *make_eq7(), &p, &[63.0, 1000.0, 8000.0]);
        assert_eq!(flat.len(), 3);
        for v in &flat {
            assert!(v.abs() < 1.0, "flat EQ at {v} dB");
        }
    }
}

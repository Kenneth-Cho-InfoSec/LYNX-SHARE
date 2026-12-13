//! Port of `LynxModelInstrument`, the instrument wrapper at the end of
//! `src/core/physmod/LynxModel.cpp`, against `lynx_core`'s `ChannelDef`.
//!
//! `lynx_core` has `ChannelDef` and `EngineParam` but no `Instrument` trait yet
//! (it lives with the engine in the C++), so the trait here is the subset of
//! `core/Instruments.h` the wrapper overrides. `LiveChannelPitch` is the
//! already-ported `lynx_dsp_b::host_slide` one.

use std::sync::atomic::{AtomicU32, Ordering};

use lynx_core::song::ChannelDef;
use lynx_dsp_b::host_slide::LiveChannelPitch;

use crate::lynx_model::{self as lm, Engine, MAX_BLOCK, STATE_SIZE};

/// The instrument methods `LynxModelInstrument` overrides (`core/Instruments.h`).
pub trait Instrument {
    fn prepare(&mut self, sample_rate: f64);
    fn configure(&mut self, channel: &ChannelDef, sample_rate: f64);
    fn set_parameter(&mut self, index: i32, value: f32);
    fn set_next_note_expression(&mut self, value: f32, cents: f32, is_pitch: bool);
    fn set_channel_pitch_now(&mut self, knob: f32, rest: f32);
    fn pitch_bend(&mut self, semitones: f32);
    fn note_on(&mut self, key: i32, velocity: f32);
    fn note_off(&mut self, key: i32);
    fn all_notes_off(&mut self);
    fn panic(&mut self);
    fn idle(&self) -> bool;
    fn render(&mut self, left: &mut [f32], right: &mut [f32], n: usize, gain_left: f32, gain_right: f32);
}

/// `lynx::LynxModelInstrument`.
pub struct LynxModelInstrument {
    engine: Engine,
    values: [AtomicU32; STATE_SIZE], // the parameters, as f32 bits
    version: AtomicU32,
    taken: u32,
    pitch_cents: AtomicU32,
    live: LiveChannelPitch,
    next_cents: f32,
    bend: f32,
    rate: f64,
    buf_l: [f32; MAX_BLOCK],
    buf_r: [f32; MAX_BLOCK],
}

impl LynxModelInstrument {
    pub fn new() -> Self {
        let d = lm::defaults();
        let values = std::array::from_fn(|i| AtomicU32::new((d[i] as f32).to_bits()));
        Self {
            engine: Engine::new(),
            values,
            version: AtomicU32::new(1),
            taken: 0,
            pitch_cents: AtomicU32::new(0.0f32.to_bits()),
            live: LiveChannelPitch::default(),
            next_cents: 0.0,
            bend: 0.0,
            rate: 48000.0,
            buf_l: [0.0; MAX_BLOCK],
            buf_r: [0.0; MAX_BLOCK],
        }
    }

    fn load(&self, i: usize) -> f32 {
        f32::from_bits(self.values[i].load(Ordering::Relaxed))
    }

    fn store(&self, i: usize, v: f32) {
        self.values[i].store(v.to_bits(), Ordering::Relaxed);
    }

    fn live_rest(&self) -> f32 {
        if self.live.rest.is_nan() { 0.0 } else { self.live.rest }
    }

    fn take(&mut self) {
        let v = self.version.load(Ordering::Relaxed);
        if v == self.taken {
            return;
        }
        self.taken = v;
        let mut state = [0.0f64; STATE_SIZE];
        for (i, s) in state.iter_mut().enumerate() {
            *s = self.load(i) as f64;
        }
        self.engine.set_values(&state);
    }
}

impl Default for LynxModelInstrument {
    fn default() -> Self {
        Self::new()
    }
}

impl Instrument for LynxModelInstrument {
    fn prepare(&mut self, sample_rate: f64) {
        self.engine.prepare(sample_rate);
        self.rate = sample_rate;
        self.taken = 0;
    }

    fn configure(&mut self, channel: &ChannelDef, _sample_rate: f64) {
        self.pitch_cents.store((channel.sampler.pitch * 100.0).to_bits(), Ordering::Relaxed);
        let d = lm::defaults();
        let mut changed = false;
        for i in 0..STATE_SIZE {
            let mut v = if i < channel.model_params.len() { channel.model_params[i] } else { d[i] as f32 };
            if !v.is_finite() {
                v = d[i] as f32;
            }
            if self.values[i].swap(v.to_bits(), Ordering::Relaxed) != v.to_bits() {
                changed = true;
            }
        }
        if changed {
            self.version.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn set_parameter(&mut self, index: i32, value: f32) {
        if index < 0 || !value.is_finite() {
            return;
        }
        let Some(p) = lm::engine_params().get(index as usize) else { return };
        let raw = p.raw(value);
        self.store(index as usize, raw);
        self.engine.set_param(index as usize, raw as f64);
    }

    fn set_next_note_expression(&mut self, _value: f32, cents: f32, _is_pitch: bool) {
        self.next_cents = cents;
    }

    fn set_channel_pitch_now(&mut self, knob: f32, rest: f32) {
        self.live.set(knob, rest);
    }

    fn pitch_bend(&mut self, semitones: f32) {
        self.bend = if semitones.is_finite() { semitones } else { 0.0 };
    }

    fn note_on(&mut self, key: i32, velocity: f32) {
        self.take();
        self.engine.note(
            key.clamp(0, 127),
            velocity.clamp(0.0, 1.0).max(1.0 / 127.0),
            self.next_cents - self.live_rest(),
        );
        self.next_cents = 0.0;
    }

    fn note_off(&mut self, key: i32) {
        self.engine.note(key.clamp(0, 127), 0.0, 0.0);
    }

    fn all_notes_off(&mut self) {
        self.engine.all_notes_off();
    }

    fn panic(&mut self) {
        self.engine.reset();
    }

    fn idle(&self) -> bool {
        self.engine.idle()
    }

    fn render(&mut self, left: &mut [f32], right: &mut [f32], n: usize, gain_left: f32, gain_right: f32) {
        self.take();
        if n == 0 || self.engine.sample_rate() != self.rate {
            return;
        }
        let pitch = if self.live.knob.is_nan() {
            f32::from_bits(self.pitch_cents.load(Ordering::Relaxed))
        } else {
            self.live.now()
        };
        self.engine.set_pitch_offset(pitch * 0.01 + self.bend);
        let mut pos = 0;
        while pos < n {
            let c = MAX_BLOCK.min(n - pos);
            for x in &mut self.buf_l[..c] {
                *x = 0.0;
            }
            for x in &mut self.buf_r[..c] {
                *x = 0.0;
            }
            self.engine.render(&mut self.buf_l[..c], &mut self.buf_r[..c], c);
            for i in 0..c {
                left[pos + i] += self.buf_l[i] * gain_left;
                right[pos + i] += self.buf_r[i] * gain_right;
            }
            pos += c;
        }
    }
}

/// `lynx::makeLynxModelInstrument`.
pub fn make_lynx_model_instrument() -> Box<dyn Instrument> {
    Box::new(LynxModelInstrument::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instrument_controls_and_note_lifecycle() {
        let mut inst = LynxModelInstrument::new();
        inst.prepare(48000.0);

        let mut c = ChannelDef::default();
        c.instrument = lynx_core::song::InstrumentKind::LynxModel;
        c.model_params = lm::preset(lm::model::MARIMBA);
        c.model_params[lm::p::HARDNESS] = f32::NAN;
        inst.configure(&c, 48000.0);

        // Non-finite parameters and out-of-range indices are ignored.
        inst.set_parameter(-1, 0.5);
        inst.set_parameter(lm::p::HARDNESS as i32, f32::NAN);

        inst.set_channel_pitch_now(100.0, 25.0);
        inst.set_next_note_expression(0.5, 50.0, true);
        inst.pitch_bend(f32::NAN);
        inst.pitch_bend(1.5);
        inst.note_on(60, 0.8);
        assert!(!inst.idle());

        let mut l = [0.0f32; 512];
        let mut r = [0.0f32; 512];
        inst.render(&mut l, &mut r, 512, 1.0, 1.0);
        assert!(l.iter().any(|&x| x != 0.0));

        inst.note_off(60);
        inst.all_notes_off();
        inst.panic();
        assert!(inst.idle());
    }
}

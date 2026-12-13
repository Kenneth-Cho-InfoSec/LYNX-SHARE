//! Port of `src/core/Effects.h` - the built-in effects' shared interface.
//!
//! Ported here: `EffectParams` (the parameter array), `NoteMask` and the `Effect` trait with
//! every method that needs no model type outside this crate. The methods that take
//! `SlotConnections`, `LiveInput` / `HardwareOutput` (and the `EffectKind` / `EffectSlot`
//! factories) belong with `Song.h` and are not in this crate yet.
//!
//! Parameter values are all 0..1 in the model; each effect maps them to its own units.

use std::any::Any;

/// Round 165x: a slot's parameters (768 bytes). An effect reads only its own count.
pub const MAX_EFFECT_PARAMS: usize = 192;

pub type EffectParams = [f32; MAX_EFFECT_PARAMS];

/// Notes held on a Channel Rack channel: bit k of word k / 64 = MIDI key k
pub type NoteMask = [u64; 2];

/// Parameter description for the UI (all values are 0..1 in the model).
#[derive(Clone, Copy, Debug)]
pub struct EffectParamInfo {
    pub name: &'static str,
    pub default_value: f32,
}

#[derive(Clone, Debug)]
pub struct EffectInfo {
    pub name: &'static str,
    pub params: Vec<EffectParamInfo>,
}

/// Output pairs that may go elsewhere (the slot taps): `Song.h` `maxSlotSends`.
pub const MAX_SLOT_SENDS: usize = 8;

/// Minimal view of `Song.h` `SlotConnections`: only what the DSP reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SlotConnections {
    pub routed: bool,
    /// input 1: -1 the slot's own input, -2 silence, >= 1 the insert whose audio replaces it
    pub main_source: i32,
    /// input 2 (routed): -1 the slot's own input, -2 silence, >= 1 that insert
    pub side_source: i32,
    /// per output pair: -1 into the insert, -2 silent, >= 0 that track
    pub outputs: [i32; MAX_SLOT_SENDS],
}

impl Default for SlotConnections {
    fn default() -> Self {
        Self { routed: false, main_source: -1, side_source: -1, outputs: [-1; MAX_SLOT_SENDS] }
    }
}

/// Minimal view of `LiveInput.h` `LiveInput`: the audio thread's input channels for one
/// render call (the device's input buffers). The UI-side fields (arming, recording, meters,
/// taps) are not read by the DSP.
pub const MAX_LIVE_CHANNELS: usize = 64;

#[derive(Clone, Copy, Debug)]
pub struct LiveInput<'a> {
    pub channels: [Option<&'a [f32]>; MAX_LIVE_CHANNELS],
    pub num_channels: i32,
}

impl Default for LiveInput<'_> {
    fn default() -> Self {
        Self { channels: [None; MAX_LIVE_CHANNELS], num_channels: 0 }
    }
}

impl<'a> LiveInput<'a> {
    pub fn channel(&self, c: i32) -> Option<&'a [f32]> {
        if c < 0 || c >= self.num_channels {
            return None;
        }
        self.channels[c as usize]
    }
}

/// Minimal view of `HardwareOutput.h` `HardwareOutput`: per-device-output-channel buses filled
/// by the renderer and drained by the callback. Only the DSP-visible part (the buffers, the
/// active flag, the cue gain and the dirty mask).
pub const MAX_HW_CHANNELS: usize = 64;
pub const HW_CAPACITY: usize = 8192; // samples per callback piece

#[derive(Debug)]
pub struct HardwareOutput {
    buffers: Vec<f32>,
    /// true only while a device plays live (not during an export)
    pub active: std::sync::atomic::AtomicBool,
    /// the Cue Volume as a gain, for the cued tracks' routes to the Cue Out
    pub cue_gain: std::sync::atomic::AtomicU32, // f32 bits
    dirty: u64,
}

impl Default for HardwareOutput {
    fn default() -> Self {
        Self::new()
    }
}

impl HardwareOutput {
    pub fn new() -> Self {
        Self {
            buffers: vec![0.0; MAX_HW_CHANNELS * HW_CAPACITY],
            active: std::sync::atomic::AtomicBool::new(false),
            cue_gain: std::sync::atomic::AtomicU32::new(1.0f32.to_bits()),
            dirty: 0,
        }
    }

    pub fn cue_gain(&self) -> f32 {
        f32::from_bits(self.cue_gain.load(std::sync::atomic::Ordering::Relaxed))
    }

    pub fn set_cue_gain(&self, v: f32) {
        self.cue_gain.store(v.to_bits(), std::sync::atomic::Ordering::Relaxed);
    }

    /// renderer: adds into channel `c` at `offset` within the current callback piece
    pub fn bus(&mut self, c: i32, offset: usize, n: usize) -> Option<&mut [f32]> {
        if c < 0 || c as usize >= MAX_HW_CHANNELS || offset + n > HW_CAPACITY {
            return None;
        }
        self.dirty |= 1u64 << c;
        let base = c as usize * HW_CAPACITY + offset;
        Some(&mut self.buffers[base..base + n])
    }

    /// callback: adds the buses into the device outputs (`slot_of(c)` = callback index of device
    /// channel c, -1 = closed: that channel's sound is dropped) and clears them.
    pub fn drain_into<S: Fn(i32) -> i32>(&mut self, outputs: &mut [&mut [f32]], num_outputs: usize, slot_of: S, n: usize) {
        if self.dirty == 0 {
            return;
        }
        let n = n.min(HW_CAPACITY);
        for c in 0..MAX_HW_CHANNELS {
            if (self.dirty & (1u64 << c)) == 0 {
                continue;
            }
            let data = &mut self.buffers[c * HW_CAPACITY..(c + 1) * HW_CAPACITY];
            let slot = slot_of(c as i32);
            if slot >= 0 && (slot as usize) < num_outputs {
                let out = &mut outputs[slot as usize];
                for i in 0..n {
                    out[i] += data[i];
                }
            }
            data[..n].fill(0.0);
        }
        self.dirty = 0;
    }

    /// for tests / the callback: which channels hold a bus
    pub fn dirty_mask(&self) -> u64 {
        self.dirty
    }
}

/// The built-in effects' interface (the abstract methods of the C++ `Effect`).
pub trait Effect {
    fn prepare(&mut self, sample_rate: f64);
    fn reset(&mut self);

    /// FL's Settings › Audio › "Reset plugins on transport": playback started or jumped.
    fn transport_reset(&mut self) {
        self.reset();
    }

    /// Processes in place. Parameters arrive every block (they may change at any time).
    fn process(&mut self, left: &mut [f32], right: &mut [f32], n: usize, params: &EffectParams, bpm: f64);

    /// Automated plugin parameter. 0..1.
    fn set_parameter(&mut self, _index: usize, _value: f32) {}

    /// The slot's engine revision, given once by the factory right after the effect is made.
    fn set_engine_rev(&mut self, _rev: i32) {}

    /// A change inside the next process() call; hosted CLAP / VST3 only.
    fn takes_timed_parameters(&self) -> bool {
        false
    }
    fn set_parameter_at(&mut self, _index: usize, _value: f32, _offset: i32) {}

    /// A hosted plugin's parameter value now (0..1; -1 = unknown).
    fn parameter_value(&self, _index: usize) -> f32 {
        -1.0
    }

    /// Control output ("controller" effects such as the Peak Controller), 0..1.
    fn control_output(&self, _output: usize) -> f32 {
        0.0
    }

    /// Whether that output has sent a value yet.
    fn control_sent(&self, _output: usize) -> bool {
        true
    }

    /// Whether an editor shows this slot's live meters now.
    fn set_meters_shown(&mut self, _shown: bool) {}

    /// Song position at the start of the block, in ticks (for tempo-synced effects).
    fn set_song_position(&mut self, _ticks: f64) {}

    /// Whether the song is playing during the next process().
    fn set_playing(&mut self, _playing: bool) {}

    /// Sidechain input for the next process(): another track's output, or None if silent.
    fn set_sidechain(&mut self, _left: Option<&[f32]>, _right: Option<&[f32]>) {}

    /// Second side input (Vocodex carrier), same rules.
    fn set_sidechain2(&mut self, _left: Option<&[f32]>, _right: Option<&[f32]>) {}

    /// The notes held on every Channel Rack channel during the next process().
    fn set_held_notes(&mut self, _channels: &[NoteMask]) {}

    /// True for an effect that can read those held notes while it processes.
    fn follows_held_notes(&self) -> bool {
        false
    }

    /// ... with these parameter values: does it read them?
    fn follows_held_notes_with(&self, _params: &EffectParams) -> bool {
        self.follows_held_notes()
    }

    /// A note reaching the effect through its MIDI input port. `velocity` 1…127, 0 = note off.
    fn midi_note(&mut self, _key: i32, _velocity: i32, _midi_channel: i32) {}

    /// Only the slot's state changed: true = the effect takes it itself.
    fn accept_state(&mut self, _state: &[u8]) -> bool {
        false
    }

    /// Effects that send audio to another insert: the buffers the next process() adds into.
    fn set_send_output(&mut self, _left: Option<&mut [f32]>, _right: Option<&mut [f32]>) {}

    /// The same for an effect with several sent outputs.
    fn set_extra_output(&mut self, output: i32, left: Option<&mut [f32]>, right: Option<&mut [f32]>) {
        if output == 0 {
            self.set_send_output(left, right);
        }
    }

    /// Latency the effect introduces (plugins), in samples.
    fn latency_samples(&self) -> i32 {
        0
    }

    /// After this many samples of silent input the effect's output has settled. -1 = not declared.
    fn tail_samples(&self) -> i32 {
        -1
    }

    /// The transport is stopped and silent units may sleep.
    fn set_stopped_sleep(&mut self, _on: bool) {}

    /// Type-erased access for factories and tests.
    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Null;

    impl Effect for Null {
        fn prepare(&mut self, _sample_rate: f64) {}
        fn reset(&mut self) {}
        fn process(&mut self, _l: &mut [f32], _r: &mut [f32], _n: usize, _p: &EffectParams, _bpm: f64) {}
        fn as_any(&self) -> &dyn Any {
            self
        }
        fn as_any_mut(&mut self) -> &mut dyn Any {
            self
        }
    }

    #[test]
    fn defaults_match_the_cxx_interface() {
        let mut e = Null;
        assert!(!e.takes_timed_parameters());
        assert_eq!(e.parameter_value(0), -1.0);
        assert_eq!(e.control_output(0), 0.0);
        assert!(e.control_sent(0));
        assert!(!e.follows_held_notes());
        assert!(!e.accept_state(&[1, 2, 3]));
        assert_eq!(e.latency_samples(), 0);
        assert_eq!(e.tail_samples(), -1);
        let p: EffectParams = [0.0; MAX_EFFECT_PARAMS];
        assert!(!e.follows_held_notes_with(&p));
        e.transport_reset(); // calls reset()
    }
}

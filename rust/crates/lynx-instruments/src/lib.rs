//! Port of the LYNX SHARE instrument framework (`src/core/Instruments.h` and
//! the framework parts of `Instruments.cpp`). See `PORTING.md`.
//!
//! Shared types are reused from the crates that already ported them:
//! `lynx-core` for `ChannelDef`, `EngineParam`, `ModEnvelope`, `ChannelLfo`,
//! `ClipEnvelope`, `SampleZone` and the synth parameters; `lynx-dsp` for
//! `LiveInput` / `HardwareOutput`. The DSP engines themselves are trait
//! boundaries here ([`instrument::Instrument`]) registered through
//! [`registry`].

pub mod controller;
pub mod drum;
pub mod fruity_slicer;
pub mod keep_pitch;
pub mod modulation;
pub mod precompute;
pub mod slicer;
pub mod host;
pub mod instrument;
pub mod noise;
pub mod registry;
pub mod sample;
pub mod sampler;
pub mod synth;
pub mod voice;

pub use controller::*;
pub use drum::*;
pub use fruity_slicer as fslicer;
pub use keep_pitch::{KeepPitchShifter, PitchShifterState};
pub use modulation::{
    LfoCoefficients, LfoState, ModCoefficients, ModState, SvfCoefficients,
};
pub use slicer::detect_slices;
pub use host::*;
pub use instrument::*;
pub use noise::Noise;
pub use registry::*;
pub use sample::*;
pub use sampler::{SamplerInstrument, DECLICK_MODE_NAMES, DECLICK_RELEASE_MS};
pub use synth::{KeplerChorus, SynthInstrument};

pub use lynx_core::song::engineparams::EngineParam;
pub use lynx_core::song::links::ClipEnvelope;
pub use lynx_core::song::synthparams as synth_params;
pub use lynx_core::song::{ChannelDef, ChannelLfo, ModEnvelope, SampleZone};
pub use lynx_dsp::effects::{HardwareOutput, LiveInput};

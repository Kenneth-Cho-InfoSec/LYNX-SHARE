//! Port of the corresponding LYNX SHARE C++ sources. See ../PORTING.md.
//!
//! The drum engines not carried by `lynx-dsp` / `lynx-dsp-b`: LYNX's own Kick/Snare/Clap/Hat, Fruity
//! DrumSynth Live, BassDrum, Drumaxx and Fruit Kick.

pub mod bass_drum;
pub mod drum_param_ranges;
pub mod drum_synth_live;
pub mod drumaxx;
pub mod file_provider;
pub mod flangus_fast_dist;
pub mod fruit_kick;
pub mod host_shaper;
pub mod lynx_drums;
pub mod native_cabinets;
pub mod native_data;

#[cfg(test)]
mod property_tests;

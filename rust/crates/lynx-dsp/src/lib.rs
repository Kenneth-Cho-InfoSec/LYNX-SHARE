//! Port of the LYNX SHARE C++ DSP sources. See ../PORTING.md.
//!
//! One module per original translation unit, keeping the C++ names where they are
//! headers (`biquad`, `dither`) and snake_case of the file stem otherwise.

pub mod apex_limiter;
pub mod biquad;
pub mod block_convolver;
pub mod complex;
pub mod corrode;
pub mod crossfader;
pub mod crossfader_tables;
pub mod denormals;
pub mod diptych;
pub mod dither;
pub mod effects;
pub mod ember_classic;
pub mod ember_tape;
pub mod fast_math;
pub mod fixed_block;
pub mod half_band_block;
pub mod harmonia;
pub mod ildsp_math;
pub mod ildsp_tables;
pub mod layout_style;
pub mod loudness;
pub mod lr_crossover;
pub mod meter_ballistics;
pub mod meter_scale;
pub mod mixsuite;
pub mod oversampler;
pub mod peak_shapes;
pub mod physmod;
pub mod plate_reverb;
pub mod platter;
pub mod ren_dynamics;
pub mod soft_clip;
pub mod soundboard;
pub mod spectral_core;
pub mod strike_shaper;
pub mod timeprism;
pub mod vox_strip;

pub use biquad::Biquad;
pub use dither::Dither;

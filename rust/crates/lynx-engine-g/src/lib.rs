//! Port of the corresponding LYNX SHARE C++ sources. See ../PORTING.md.

pub mod als_warp_modes;
pub mod auto_warp;
pub mod clip_sample;
pub mod clip_warp;
pub mod gross_beat;
pub mod gross_beat_locator;
pub mod stretch_grip;
pub mod tempo_detect;
pub mod warp_edit;
pub mod warp_modes;
pub mod warp_tools;
pub mod warp_view;
pub mod wave_analysis;

#[cfg(test)]
mod fake_rack;
#[cfg(test)]
mod onset_bank;
#[cfg(test)]
mod tests;

//! Port of the corresponding LYNX SHARE C++ sources. See `PORTING.md`.
//!
//! This crate owns the non-drawing logic of the UI Component / Layout / Look files that no other
//! lynx-* crate has ported. The JUCE widgets and the final draw calls stay in the host as glue.

pub mod chord_readout;
pub mod chord_strip_view;
pub mod clip_grid;
pub mod clip_grid_drag;
pub mod editor_feel;
pub mod last_tweaked;
pub mod live_grid;
pub mod live_look;
pub mod master_looks;
pub mod piano_roll;
pub mod toolbar_looks;
pub mod track_header;
pub mod tracker_looks;

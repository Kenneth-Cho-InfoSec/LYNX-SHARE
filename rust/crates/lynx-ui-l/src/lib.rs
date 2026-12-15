//! Port of the corresponding LYNX SHARE C++ sources. See ../PORTING.md.
//!
//! The Plugin*, Wrapper* and Mixer* UI files: their JUCE-free logic lives here, the drawing and
//! windowing stay with the host.

pub mod art;
pub mod detail_chain;
pub mod drop_ui;
pub mod dropouts;
pub mod editors;
pub mod hosts;
pub mod keys_test;
pub mod knob_geometry;
pub mod manager;
pub mod mixer_basics;
pub mod monitor;
pub mod off_panel;
pub mod off_tag;
pub mod perfmon;
pub mod picker;
pub mod picker_view;
pub mod png;
pub mod preset_container;
pub mod plugin_drop;
pub mod preset_cycle;
pub mod preset_io;
pub mod preset_mix;
pub mod presets;
pub mod skin;
pub mod skin_meter;
pub mod skin_shapes;
pub mod skin_surface;
pub mod skin_title;
pub mod thumbs;
pub mod window;

#[cfg(windows)]
pub mod windows_host;

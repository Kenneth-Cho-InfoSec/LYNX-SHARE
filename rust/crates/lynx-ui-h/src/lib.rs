//! Port of the non-drawing logic of `src/ui/ChannelSettings.cpp` (and the `SamplerPage.h` laws it
//! applies), plus the crate's share of the Pattern / Channel files.
//!
//! The channel windows are JUCE components; every decision they make (ranges, texts, layouts, enabled
//! states, what a press does, which window is open) is here. The final draw calls stay with the host
//! behind [`render::RenderHost`]. See `PORTING.md` for what is ported and what is left.

pub mod channel_ref;
pub mod copy_name;
pub mod dialog_state;
pub mod frame;
pub mod frame_knob;
pub mod generator_state;
pub mod geom;
pub mod header;
pub mod misc;
pub mod model_panel;
pub mod modulation;
pub mod plugin_page;
pub mod precompute;
pub mod preset_bar;
pub mod render;
pub mod sample_host;
pub mod sampler_page;
pub mod settings_panel;
pub mod synth_panel;
pub mod window_host;
pub mod widgets;
pub mod windows;
pub mod wrapper_menu;

/// `PatternBlocksView` is already ported in `lynx-platform` (`pattern_blocks_view`); it is re-exported
/// here rather than ported twice.
pub use lynx_platform::pattern_blocks_view;

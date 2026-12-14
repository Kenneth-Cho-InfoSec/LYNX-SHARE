//! Port of the corresponding LYNX SHARE C++ sources. See ../PORTING.md.
//!
//! This crate owns the non-drawing logic of `src/ui/AdrWindow.cpp`, `src/ui/VideoTracks.cpp`,
//! `src/ui/VideoPlayerView.cpp` and `src/ui/VideoMedia.cpp`. The JUCE drawing and windowing stay
//! in the host as glue.
//!
//! The video-track tempo map and the Video Player model are in `lynx-core-j`; dialogue
//! alignment is in `lynx-engine-i`. This crate uses those instead of porting them again.

pub mod adr_align;
pub mod adr_cycle;
pub mod adr_engine;
pub mod adr_panel;
pub mod video_editor_ui;
pub mod video_export;
pub mod video_ffmpeg;
pub mod video_lanes;
pub mod video_lanes_edit;
pub mod video_media;
pub mod video_media_state;
pub mod video_player_editor;
pub mod video_player_view;
pub mod video_thumbs;

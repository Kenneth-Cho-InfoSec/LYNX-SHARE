//! Remote control, its project-document staging and the control-protocol support.
//! Port of the corresponding LYNX SHARE C++ sources. See ../PORTING.md.

#[cfg(test)]
mod testing;

pub mod controller_io;
mod effect_kinds;
pub mod json;
pub mod live_host;
pub mod project_codec;
pub mod remote_auth;
pub mod remote_control;
pub mod remote_document;
pub mod remote_error;
pub mod remote_instrument_control;
pub mod remote_instrument_edits;
pub mod remote_json;
pub mod remote_notes;
pub mod remote_pattern_control;
pub mod remote_pattern_edits;
pub mod remote_playlist_control;
pub mod remote_playlist_edits;
pub mod remote_plugin_control;
pub mod remote_project_control;

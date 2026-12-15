//! Port of the corresponding LYNX SHARE C++ sources. See ../PORTING.md.
//!
//! The Browser modules owned by this crate (`src/ui/Browser*` except `BrowserComponent.cpp`, which is
//! `lynx-ui-b`'s): their pure models are here, the JUCE drawing stays in the host.

pub mod browser_collections;
pub mod browser_double_click;
pub mod browser_drop;
pub mod browser_keys;
pub mod browser_open;
pub mod browser_places;
pub mod browser_prefs;
pub mod browser_preview;
pub mod browser_qol;
pub mod browser_rows;
pub mod browser_scope;
pub mod browser_status;
pub mod browser_send;
pub mod browser_tags;
pub mod browser_tags_live;
pub mod browser_tree;
pub mod key_follow;
pub mod loop_keywords;
pub mod loop_browser_parts;
pub mod midi_preview;
pub mod preview_tempo;
pub mod search_index;
pub mod search_service;

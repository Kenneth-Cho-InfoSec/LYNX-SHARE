//! Port of the remaining LYNX SHARE plugin sources (`src/plugin` and the ARA model they use). See `PORTING.md`.
//!
//! The shared engine side is `lynx-platform`: `export_catalog` (the one plugin table), `export_processor` (the
//! portable hosted-processor logic), `plugin_host` (identity, format flags and `AudioProcessorHost`) and `link_anchor`.
//! This crate adds the per-format entries, the ARA host and region model, the CLAP entry and LV2 defines, and the
//! bank factories whose engines are in the workspace.

pub mod ara_host;
pub mod ara_regions;
pub mod bank;
pub mod clap_entry;
pub mod lv2_defines;
pub mod lv2_entry;
pub mod vst3_entry;

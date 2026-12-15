//! Port of the remaining LYNX SHARE plugin sources: the ARA host adapter behind traits, bank factory parameter
//! tables, and the plugin scan / Plugin-database logic. See `PORTING.md`.
//!
//! The shared pieces are in other crates: `lynx-platform` (`plugin_host`, `audio_host`, `plugin_catalog`,
//! `lynx_banks`, `export_catalog`, `export_processor`), `lynx-platform-b` (`clap_entry`, `lv2_defines`) and
//! `lynx-plugin-c` (the VST3 / LV2 / CLAP entries and the ARA region model).

pub mod ara_host;
pub mod auto_scan;
pub mod bank_bassdrum;
pub mod bank_flkeys;
pub mod bank_lynx_model;
pub mod bank_minisynth;
pub mod bank_slayer;
pub mod bank_states;
pub mod bank_trims;
pub mod chain_presets;
pub mod effect_presets;
pub mod flatpak;
pub mod generator_presets;
pub mod generator_smart_disable;
pub mod goal_knobs;
pub mod hot_swap;
pub mod native_data;
pub mod param_help;
pub mod pedal_hold;
pub mod plugin_db_folder;
pub mod plugin_drop;
pub mod plugin_folders;
pub mod plugin_help;
pub mod plugin_hold;
pub mod plugin_monitor;
pub mod plugin_picks;
pub mod plugin_presets;
pub mod plugin_warmup;
pub mod preset_cycle;
pub mod preset_mix;
pub mod scan_policy;
pub mod substitutes_data;
pub mod substitutes_match;
pub mod synth_presets;

pub use ara_host::{any_ara_channel, is_ara_channel, AraBackend, AraHost, PluginDescription};
pub use plugin_db_folder::{Entry, Plugin, Report, State};
pub use plugin_folders::{Folders, MenuFolder, MenuView};

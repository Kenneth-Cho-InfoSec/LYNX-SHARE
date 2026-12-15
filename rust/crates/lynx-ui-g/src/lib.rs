//! Port of the corresponding LYNX SHARE C++ sources. See ../PORTING.md.
//!
//! The Settings / Preferences / Dialog / Update panels' models, with the JUCE drawing left as host
//! glue: the dialog rules, the update check, the Settings find/reset model, the splash animation,
//! the dialogs' data and the LYNX extras list.

pub mod about;
pub mod dialog_rules;
pub mod dialog_windows;
pub mod dialogs;
pub mod download;
pub mod extras;
pub mod files_page;
pub mod fl_install;
pub mod fl_settings;
pub mod installer;
pub mod remote_control;
pub mod settings;
pub mod settings_options;
pub mod settings_panel;
pub mod splash;
pub mod startup_guard;
pub mod update_check;
pub mod updater;

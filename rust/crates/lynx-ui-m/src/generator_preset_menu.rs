//! Port of the file rules of `src/ui/GeneratorPresetMenu.cpp`: what counts as a generator preset, what can be read,
//! and whether a preset fits a channel.
//!
//! The file system, the dialog and the actual save / load are the host's. The preset text format
//! (`genpresets::toText` / `fromText` / `withPreset`) is a `core` model of another crate.

use std::path::{Path, PathBuf};

/// The largest preset file read (256 MiB).
pub const MAX_PRESET_BYTES: u64 = 256 * 1024 * 1024;

pub const EXTENSION: &str = "lynxpreset";

/// The folder of a generator's presets: the presets root, the generators folder, then the instrument's.
pub fn folder_for(root: &Path, generators_folder: &str, instrument_folder: &str) -> PathBuf {
    root.join(generators_folder).join(instrument_folder)
}

/// A candidate file: the right extension, it exists, and its first bytes look like a preset (`looksLikePreset`).
pub fn is_preset_file(
    file_name: &str,
    exists_as_file: bool,
    first_bytes: &str,
    looks_like_preset: impl FnOnce(&str) -> bool,
) -> bool {
    Path::new(file_name).extension().and_then(|e| e.to_str()) == Some(EXTENSION)
        && exists_as_file
        && looks_like_preset(first_bytes)
}

/// Whether `read` opens the file: the right extension and at most [`MAX_PRESET_BYTES`].
pub fn readable(file_name: &str, size: u64) -> bool {
    Path::new(file_name).extension().and_then(|e| e.to_str()) == Some(EXTENSION) && size <= MAX_PRESET_BYTES
}

/// The preset's name: the one in the file, or the file's name when it has none.
pub fn display_name(parsed_name: Option<&str>, file_stem: &str) -> String {
    match parsed_name {
        Some(n) if !n.is_empty() => n.to_owned(),
        _ => file_stem.to_owned(),
    }
}

/// The file a save writes: `<fileNameFor (name)>.<extension>`.
pub fn save_file_name(file_name_for: &str) -> String {
    format!("{file_name_for}.{EXTENSION}")
}

/// What loading a preset into channel `channel` does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadCheck {
    /// The channel is there and the preset is for its instrument.
    Ok,
    /// No such channel.
    NoChannel,
    /// The preset is for another engine.
    WrongKind,
}

/// Whether the preset fits the channel (`withPreset` checks the instrument kind).
pub fn load_check(channel_exists: bool, preset_kind: &str, channel_kind: &str) -> LoadCheck {
    if !channel_exists {
        LoadCheck::NoChannel
    } else if preset_kind != channel_kind {
        LoadCheck::WrongKind
    } else {
        LoadCheck::Ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_rules() {
        assert!(is_preset_file("Pad.lynxpreset", true, "name=Pad", |_| true));
        assert!(!is_preset_file("Pad.lynxpreset", false, "name=Pad", |_| true));
        assert!(!is_preset_file("Pad.wav", true, "name=Pad", |_| true));
        assert!(!is_preset_file("Pad.lynxpreset", true, "junk", |b| b.starts_with("name=")));
        assert!(readable("Pad.lynxpreset", MAX_PRESET_BYTES));
        assert!(!readable("Pad.lynxpreset", MAX_PRESET_BYTES + 1));
        assert!(!readable("Pad.fxp", 10));
    }

    #[test]
    fn names_and_folders() {
        assert_eq!(display_name(Some("Bass"), "file"), "Bass");
        assert_eq!(display_name(Some(""), "file"), "file");
        assert_eq!(display_name(None, "file"), "file");
        assert_eq!(save_file_name("My sound"), "My sound.lynxpreset");
        assert_eq!(
            folder_for(Path::new("/p"), "Generators", "Synth"),
            PathBuf::from("/p/Generators/Synth")
        );
    }

    #[test]
    fn a_preset_fits_only_its_engine() {
        assert_eq!(load_check(true, "Synth", "Synth"), LoadCheck::Ok);
        assert_eq!(load_check(false, "Synth", "Synth"), LoadCheck::NoChannel);
        assert_eq!(load_check(true, "Synth", "Sampler"), LoadCheck::WrongKind);
    }
}

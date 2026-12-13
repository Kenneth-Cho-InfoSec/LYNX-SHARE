//! The file-system access the preset and window code needs, behind a documented trait, with the preset rules on top.
//!
//! The real host uses `std::fs`; [`MemoryFileSystem`] is the in-memory fake for the tests.

use std::collections::{BTreeMap, BTreeSet};

/// What the preset code asks of the file system.
pub trait FileAccess {
    /// A regular file is there.
    fn exists(&self, path: &str) -> bool;
    /// Its size in bytes (0 when it is not there).
    fn size(&self, path: &str) -> u64;
    /// Its whole text (invalid UTF-8 is replaced), `None` when it cannot be read.
    fn read_text(&self, path: &str) -> Option<String>;
    /// Writes the text, `false` when it cannot be written.
    fn write_text(&mut self, path: &str, text: &str) -> bool;
    /// The files directly in `folder` whose name has one of `extensions` (without the dot), in name order.
    fn list(&self, folder: &str, extensions: &[&str]) -> Vec<String>;
    fn create_dir(&mut self, path: &str) -> bool;
    fn delete(&mut self, path: &str) -> bool;
}

/// The result of reading a preset file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PresetRead {
    /// Not the preset extension.
    NotPreset,
    /// Over the read limit.
    TooLarge,
    Missing,
    Text(String),
}

/// Reads a LYNX preset: the right extension, at most `max_bytes`, and the file's text.
pub fn read_preset(fs: &dyn FileAccess, path: &str, extension: &str, max_bytes: u64) -> PresetRead {
    if std::path::Path::new(path).extension().and_then(|e| e.to_str()) != Some(extension) {
        return PresetRead::NotPreset;
    }
    if fs.size(path) > max_bytes {
        return PresetRead::TooLarge;
    }
    match fs.read_text(path) {
        Some(text) => PresetRead::Text(text),
        None => PresetRead::Missing,
    }
}

/// Writes a preset into `folder` (made first): the folder must be there and the write must work.
pub fn save_preset(fs: &mut dyn FileAccess, folder: &str, file_name: &str, text: &str) -> bool {
    if !fs.create_dir(folder) {
        return false;
    }
    fs.write_text(&format!("{folder}/{file_name}"), text)
}

/// A plugin folder's preset files: the known extensions only, in name order.
pub fn user_presets(fs: &dyn FileAccess, folder: &str, extensions: &[&str]) -> Vec<String> {
    fs.list(folder, extensions)
}

/// An in-memory file system: `path -> text` files and a set of folders.
#[derive(Debug, Default)]
pub struct MemoryFileSystem {
    files: BTreeMap<String, String>,
    dirs: BTreeSet<String>,
}

impl MemoryFileSystem {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn add_file(&mut self, path: &str, text: &str) {
        self.files.insert(path.to_string(), text.to_string());
        if let Some(parent) = std::path::Path::new(path).parent() {
            self.dirs.insert(parent.to_string_lossy().into_owned());
        }
    }
    pub fn add_dir(&mut self, path: &str) {
        self.dirs.insert(path.to_string());
    }
    pub fn file(&self, path: &str) -> Option<&str> {
        self.files.get(path).map(String::as_str)
    }
}

impl FileAccess for MemoryFileSystem {
    fn exists(&self, path: &str) -> bool {
        self.files.contains_key(path)
    }
    fn size(&self, path: &str) -> u64 {
        self.files.get(path).map(|t| t.len() as u64).unwrap_or(0)
    }
    fn read_text(&self, path: &str) -> Option<String> {
        self.files.get(path).cloned()
    }
    fn write_text(&mut self, path: &str, text: &str) -> bool {
        self.add_file(path, text);
        true
    }
    fn list(&self, folder: &str, extensions: &[&str]) -> Vec<String> {
        let prefix = format!("{}/", folder.trim_end_matches('/'));
        let mut out: Vec<String> = self
            .files
            .keys()
            .filter(|path| path.starts_with(&prefix) && !path[prefix.len()..].contains('/'))
            .filter(|path| {
                std::path::Path::new(path)
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| extensions.contains(&e))
            })
            .cloned()
            .collect();
        out.sort();
        out
    }
    fn create_dir(&mut self, path: &str) -> bool {
        self.dirs.insert(path.to_string());
        true
    }
    fn delete(&mut self, path: &str) -> bool {
        self.files.remove(path).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fs() -> MemoryFileSystem {
        let mut fs = MemoryFileSystem::new();
        fs.add_file("/p/Plugins/Bass.lynxpreset", "name=Bass");
        fs.add_file("/p/Plugins/Pad.fxp", "fxp");
        fs.add_file("/p/Plugins/notes.txt", "x");
        fs
    }

    #[test]
    fn preset_reads_check_the_extension_and_the_limit() {
        let fs = fs();
        assert_eq!(read_preset(&fs, "/p/Plugins/Bass.lynxpreset", "lynxpreset", 64), PresetRead::Text("name=Bass".into()));
        assert_eq!(read_preset(&fs, "/p/Plugins/Bass.lynxpreset", "lynxpreset", 2), PresetRead::TooLarge);
        assert_eq!(read_preset(&fs, "/p/Plugins/Pad.fxp", "lynxpreset", 64), PresetRead::NotPreset);
        assert_eq!(read_preset(&fs, "/p/Plugins/Gone.lynxpreset", "lynxpreset", 64), PresetRead::Missing);
    }

    #[test]
    fn saves_make_the_folder() {
        let mut fs = MemoryFileSystem::new();
        assert!(save_preset(&mut fs, "/p/New", "A.lynxpreset", "name=A"));
        assert_eq!(fs.file("/p/New/A.lynxpreset"), Some("name=A"));
    }

    #[test]
    fn lists_only_the_known_extensions_directly_in_the_folder() {
        let mut fs = fs();
        fs.add_file("/p/Plugins/Sub/Deep.lynxpreset", "x");
        assert_eq!(
            user_presets(&fs, "/p/Plugins", &["lynxpreset", "fxp"]),
            vec!["/p/Plugins/Bass.lynxpreset", "/p/Plugins/Pad.fxp"]
        );
        assert!(user_presets(&fs, "/p/Nowhere", &["lynxpreset"]).is_empty());
    }
}

//! The file side of the drum engines: a documented provider for the data they read at run time.
//!
//! BassDrum reads `sounddata` and `Noise Samples/<name>` from its plugin folder (or the user's FL
//! installation), DrumSynth Live reads its recorded waves from `drumsynth_eng_x64.dll`. None of that
//! is bundled. The engines take a `FileProvider` instead of opening files themselves, so a caller can
//! hand them the installation's bytes, a test fixture, or nothing:
//!
//! ```
//! use lynx_dsp_f::file_provider::{FileProvider, MemoryFiles};
//! let mut files = MemoryFiles::default();
//! files.insert ("/data/sounddata", vec![0u8; 4]);
//! assert_eq! (files.read ("/data/sounddata").map (|b| b.len()), Some (4));
//! assert_eq! (files.read ("/missing"), None);
//! ```

use std::collections::BTreeMap;

/// Reads a file's bytes by path; `None` when the path is not available.
pub trait FileProvider {
    fn read(&self, path: &str) -> Option<Vec<u8>>;
}

/// A provider with no files: the engines then run without their optional data.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoFiles;

impl FileProvider for NoFiles {
    fn read(&self, _path: &str) -> Option<Vec<u8>> {
        None
    }
}

/// An in-memory provider (tests, or an installation already read into memory).
#[derive(Clone, Debug, Default)]
pub struct MemoryFiles {
    files: BTreeMap<String, Vec<u8>>,
}

impl MemoryFiles {
    pub fn insert(&mut self, path: impl Into<String>, bytes: Vec<u8>) {
        self.files.insert(path.into(), bytes);
    }
}

impl FileProvider for MemoryFiles {
    fn read(&self, path: &str) -> Option<Vec<u8>> {
        self.files.get(path).cloned()
    }
}

/// FL's path join: the folder's own separator (a '/' when it has none of either).
pub fn join_path(dir: &str, name: &str) -> String {
    let mut d = dir.to_string();
    if !d.is_empty() && !d.ends_with('/') && !d.ends_with('\\') {
        let sep = if d.contains('\\') && !d.contains('/') { '\\' } else { '/' };
        d.push(sep);
    }
    d.push_str(name);
    d
}

/// Tries `path`, then the same path with '\' turned into '/'.
pub fn read_any_separator(provider: &dyn FileProvider, path: &str) -> Option<Vec<u8>> {
    if let Some(b) = provider.read(path) {
        return Some(b);
    }
    let p = path.replace('\\', "/");
    if p != path { provider.read(&p) } else { None }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joining_and_separator_fallback() {
        assert_eq!(join_path("/a", "sounddata"), "/a/sounddata");
        assert_eq!(join_path("/a/", "sounddata"), "/a/sounddata");
        assert_eq!(join_path("C:\\x", "sounddata"), "C:\\x\\sounddata");
        assert_eq!(join_path("", "sounddata"), "sounddata");
        let mut files = MemoryFiles::default();
        files.insert("/a/sounddata", vec![1, 2]);
        assert_eq!(read_any_separator(&files, "\\a\\sounddata"), Some(vec![1, 2]));
        assert_eq!(read_any_separator(&NoFiles, "/a/sounddata"), None);
    }
}

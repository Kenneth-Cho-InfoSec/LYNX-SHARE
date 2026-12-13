//! Port of the pure listing / notice logic of `src/ui/RecentDownloads.cpp`: the Downloads folder rules, the recent
//! audio list, which files are new, and the one notice. The folder watcher, the Browser panel and the notice window are
//! the host's.

use crate::sample_analysis::{recent_audio, FileInfo};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// How long a file counts as recent, and how many are listed.
pub const MAX_AGE_DAYS: i32 = 30;
pub const MAX_FILES: usize = 60;

static SHOWN: AtomicBool = AtomicBool::new(true);

/// The LYNX extra's switch (on by default).
pub fn shown() -> bool {
    SHOWN.load(Ordering::Relaxed)
}

pub fn set_shown(on: bool) {
    SHOWN.store(on, Ordering::Relaxed);
}

/// The OS whose Downloads folder is asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    Windows,
    Mac,
    Linux,
}

/// The user's Downloads folder: the profile's under LYNX_PROFILE_DIR, Windows' Known Folder, macOS ~/Downloads,
/// Linux XDG's user-dirs.dirs entry, else ~/Downloads.
pub fn os_downloads_folder(os: Os, home: &Path, profile: Option<&Path>, xdg_text: Option<&str>, windows_known: Option<&Path>) -> PathBuf {
    if let Some(profile) = profile {
        return profile.join("Downloads");
    }
    match os {
        Os::Windows => windows_known.map(Path::to_path_buf).unwrap_or_else(|| home.join("Downloads")),
        Os::Mac => home.join("Downloads"),
        Os::Linux => xdg_text
            .and_then(|text| {
                let dir = crate::sample_analysis::xdg_download_dir(text, &home.to_string_lossy());
                (!dir.is_empty()).then(|| PathBuf::from(dir))
            })
            .unwrap_or_else(|| home.join("Downloads")),
    }
}

/// Where "Get from a link" saves: Documents/LYNX/Downloaded.
pub fn link_folder(documents: &Path) -> PathBuf {
    documents.join("LYNX").join("Downloaded")
}

/// A notice for new audio.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub text: String,
    pub detail: String,
    pub action_text: String,
    pub id: String,
    /// the file the Analyse button acts on
    pub file: PathBuf,
}

/// The listing state: what was seen, what LYNX itself saved, what was announced, and the newest list.
#[derive(Clone, Debug, Default)]
pub struct ServiceState {
    pub current: Vec<FileInfo>,
    seen: BTreeSet<String>,
    own: BTreeSet<String>,
    announced: BTreeSet<String>,
    first_listing: bool,
    fresh: Vec<String>,
    pub listings: usize,
}

impl ServiceState {
    pub fn new() -> Self {
        Self { first_listing: true, ..Self::default() }
    }

    pub fn files(&self) -> &[FileInfo] {
        &self.current
    }

    /// A file a link brought: listed at once and not announced by a notice.
    pub fn note_own_file(&mut self, path: &Path) {
        self.own.insert(path.to_string_lossy().into_owned());
    }

    /// Lists `listing` (the files of the wanted folders), keeps the recent audio, and returns the paths that are new
    /// since the last listing (not on the first one, not LYNX's own).
    pub fn list(&mut self, listing: Vec<FileInfo>, now_ms: i64, is_audio_extension: impl Fn(&str) -> bool) -> Vec<String> {
        let recent = recent_audio(listing, now_ms, MAX_AGE_DAYS, MAX_FILES, is_audio_extension);
        let mut arrived = Vec::new();
        for f in &recent {
            if self.seen.insert(f.path.clone()) && !self.first_listing && !self.own.contains(&f.path) {
                self.fresh.push(f.path.clone());
            }
        }
        self.first_listing = false;
        self.current = recent;
        self.listings += 1;
        arrived.extend(self.fresh.iter().cloned());
        arrived
    }

    /// The fresh paths, taken.
    pub fn take_fresh(&mut self) -> Vec<String> {
        std::mem::take(&mut self.fresh)
    }

    /// The notice for the newest arrived file (the C++ uses the last of `fresh`), once per file; None when notices are
    /// off, nothing arrived, the switch is off, or it was announced already.
    pub fn handle_update(&mut self, notices: bool, shown: bool) -> Option<Notice> {
        let arrived = self.take_fresh();
        if !notices || arrived.is_empty() || !shown {
            return None;
        }
        let newest = arrived.last()?.clone();
        if !self.announced.insert(newest.clone()) {
            return None;
        }
        let file = PathBuf::from(&newest);
        let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let text = if arrived.len() == 1 {
            format!("New audio in Downloads: {name}")
        } else {
            format!("{} new audio files in Downloads, the newest: {name}", arrived.len())
        };
        Some(Notice {
            text,
            detail: "Find its tempo and key, then use it in the project. Also in the Browser's Recent downloads.".to_owned(),
            action_text: "Analyse".to_owned(),
            id: "downloads.new".to_owned(),
            file,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str, modified: i64) -> FileInfo {
        FileInfo { path: format!("/d/{name}"), name: name.to_owned(), size: 10, modified }
    }

    #[test]
    fn downloads_folders() {
        let home = Path::new("/home/u");
        assert_eq!(os_downloads_folder(Os::Linux, home, None, Some("XDG_DOWNLOAD_DIR=\"/data/dl\"\n"), None), PathBuf::from("/data/dl"));
        assert_eq!(os_downloads_folder(Os::Linux, home, None, Some("XDG_MUSIC_DIR=\"/m\"\n"), None), home.join("Downloads"));
        assert_eq!(os_downloads_folder(Os::Linux, home, None, None, None), home.join("Downloads"));
        assert_eq!(os_downloads_folder(Os::Mac, home, None, None, None), home.join("Downloads"));
        assert_eq!(
            os_downloads_folder(Os::Windows, home, None, None, Some(Path::new("D:/Downloads"))),
            PathBuf::from("D:/Downloads")
        );
        assert_eq!(os_downloads_folder(Os::Windows, home, None, None, None), home.join("Downloads"));
        // the profile wins on every OS
        assert_eq!(os_downloads_folder(Os::Windows, home, Some(Path::new("/p")), None, Some(Path::new("D:/D"))), PathBuf::from("/p/Downloads"));
        assert_eq!(link_folder(Path::new("/home/u/Documents")), PathBuf::from("/home/u/Documents/LYNX/Downloaded"));
        let was = shown();
        set_shown(!was);
        assert_eq!(shown(), !was);
        set_shown(was);
    }

    #[test]
    fn new_files_and_one_notice() {
        let audio = |e: &str| matches!(e, "wav" | "mp3");
        let now = 1_000_000_000i64;
        let mut s = ServiceState::new();
        // the first listing announces nothing
        assert!(s.list(vec![file("a.wav", now), file("b.part", now), file("c.txt", now)], now, audio).is_empty());
        assert_eq!(s.files().len(), 1);
        assert_eq!(s.listings, 1);
        // the next one: one new file
        let arrived = s.list(vec![file("a.wav", now), file("b.wav", now - 10)], now, audio);
        assert_eq!(arrived, vec!["/d/b.wav"]);
        let notice = s.handle_update(true, true).unwrap();
        assert_eq!(notice.text, "New audio in Downloads: b.wav");
        assert_eq!(notice.id, "downloads.new");
        assert_eq!(notice.file, PathBuf::from("/d/b.wav"));
        assert_eq!(notice.action_text, "Analyse");
        // announced once
        assert_eq!(s.handle_update(true, true), None);
        // two more
        let arrived = s.list(vec![file("a.wav", now), file("b.wav", now - 10), file("c.wav", now - 5), file("d.wav", now - 20)], now, audio);
        assert_eq!(arrived.len(), 2);
        let notice = s.handle_update(true, true).unwrap();
        assert_eq!(notice.text, "2 new audio files in Downloads, the newest: d.wav"); // the C++ takes fresh.back()
        // the switch or notices off: no notice, and the files stay announced
        let _ = s.list(vec![file("e.wav", now), file("a.wav", now)], now, audio);
        assert_eq!(s.handle_update(false, true), None);
        let _ = s.list(vec![file("f.wav", now), file("e.wav", now), file("a.wav", now)], now, audio);
        assert_eq!(s.handle_update(true, false), None);
        // LYNX's own file is not fresh
        s.note_own_file(Path::new("/d/own.wav"));
        let arrived = s.list(vec![file("own.wav", now), file("f.wav", now), file("e.wav", now), file("a.wav", now)], now, audio);
        assert_eq!(arrived, Vec::<String>::new());
        assert_eq!(s.take_fresh(), Vec::<String>::new());
    }
}

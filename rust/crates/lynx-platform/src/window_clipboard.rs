//! Port of the pure rules of `src/ui/WindowClipboard.cpp`: LYNX's own clipboard stamp, when another window's copy is
//! taken, the side folder and the "Pasted from" text. The system clipboard and the engine's live plugin states are the
//! host's.

use crate::cross_clipboard::{Envelope, Kind};
use std::path::{Path, PathBuf};

/// The last copy this window made, so its own copy is not pasted back.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OwnStamp(String);

impl OwnStamp {
    pub fn new(stamp: impl Into<String>) -> Self {
        Self(stamp.into())
    }
    pub fn get(&self) -> &str {
        &self.0
    }
    pub fn set(&mut self, stamp: impl Into<String>) {
        self.0 = stamp.into();
    }
}

/// The copy on the system clipboard is LYNX's, of `kind`, from another window, not already pasted and its file is there.
pub fn waiting(envelope: Option<&Envelope>, kind: Kind, own: &OwnStamp, current_pid: i32, file_exists: impl Fn(&Path) -> bool) -> bool {
    let Some(e) = envelope else { return false };
    e.kind == kind
        && e.stamp != own.get()
        && e.pid != current_pid
        && e.file.as_deref().is_none_or(&file_exists)
}

/// Reads the clipboard text's envelope, then (when the clipboard is empty) the last copy from the side folder.
pub fn envelope_of(text: &str, latest_file_text: Option<&str>) -> Option<Envelope> {
    crate::cross_clipboard::envelope_of(text).or_else(|| latest_file_text.and_then(crate::cross_clipboard::envelope_of))
}

/// The clipboard works in this run.
pub fn enabled(test_mode: bool, system_clipboard_env: Option<&str>) -> bool {
    !test_mode || system_clipboard_env == Some("1")
}

/// Big copies go through this folder.
pub fn side_folder(settings_folder: &Path) -> PathBuf {
    settings_folder.join("Clipboard")
}

/// The last copy any window made, for when the system clipboard is empty.
pub fn latest_file(settings_folder: &Path) -> PathBuf {
    side_folder(settings_folder).join("latest.txt")
}

/// The hint after a paste from another window.
pub fn pasted_from(project: &str) -> String {
    if project.is_empty() {
        "Pasted from another LYNX SHARE window".to_owned()
    } else {
        format!("Pasted from {project}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn envelope(kind: Kind, stamp: &str, pid: i32, file: Option<&str>) -> Envelope {
        Envelope { kind, stamp: stamp.into(), pid, document: file.is_none().then(|| "doc".into()), file: file.map(PathBuf::from) }
    }

    #[test]
    fn waiting_rules() {
        let own = OwnStamp::new("mine");
        let e = envelope(Kind::Notes, "other", 2, None);
        assert!(waiting(Some(&e), Kind::Notes, &own, 1, |_| false));
        assert!(!waiting(Some(&e), Kind::Clips, &own, 1, |_| false)); // another kind
        assert!(!waiting(Some(&e), Kind::Notes, &OwnStamp::new("other"), 1, |_| false)); // its own copy
        assert!(!waiting(Some(&e), Kind::Notes, &own, 2, |_| false)); // its own process
        assert!(!waiting(None, Kind::Notes, &own, 1, |_| false));
        let with_file = envelope(Kind::Points, "s", 3, Some("/tmp/x.json"));
        assert!(waiting(Some(&with_file), Kind::Points, &own, 1, |p| p == Path::new("/tmp/x.json")));
        assert!(!waiting(Some(&with_file), Kind::Points, &own, 1, |_| false)); // the file is gone
    }

    #[test]
    fn folder_and_fallback() {
        let text = format!("{} 1\nnotes s 4\ninline", crate::cross_clipboard::MAGIC);
        assert_eq!(envelope_of(&text, None).unwrap().document.as_deref(), Some("inline"));
        assert!(envelope_of("other", None).is_none());
        let latest = format!("{} 1\nclips s 4\nfrom the file", crate::cross_clipboard::MAGIC);
        assert_eq!(envelope_of("", Some(&latest)).unwrap().document.as_deref(), Some("from the file"));
        assert_eq!(side_folder(Path::new("/s")), PathBuf::from("/s/Clipboard"));
        assert_eq!(latest_file(Path::new("/s")), PathBuf::from("/s/Clipboard/latest.txt"));
        assert!(enabled(false, None));
        assert!(!enabled(true, None));
        assert!(enabled(true, Some("1")));
        assert_eq!(pasted_from("Demo"), "Pasted from Demo");
        assert_eq!(pasted_from(""), "Pasted from another LYNX SHARE window");
        let mut own = OwnStamp::default();
        assert_eq!(own.get(), "");
        own.set("x");
        assert_eq!(own.get(), "x");
    }
}

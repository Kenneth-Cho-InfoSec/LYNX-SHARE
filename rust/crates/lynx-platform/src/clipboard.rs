//! Port of the pure parts of `src/platform/OsClipboardFiles.cpp`: the CF_HDROP list of copied files and which clipboard
//! a Ctrl+V takes. Reading the system clipboard (X11, NSPasteboard, OpenClipboard) is OS/JUCE code; the text forms are in
//! [`crate::os_paste`].

use crate::os_paste::{self, Source};

/// DROPFILES: `pFiles` (u32), a POINT (two i32), `fNC` (i32) and `fWide` (i32) = 20 bytes.
pub const DROPFILES_SIZE: usize = 20;

/// The file names of a Windows `CF_HDROP` block (a DROPFILES header and a list of names ending with an empty one).
/// Wide names are UTF-16, ANSI ones are read as UTF-8 (ASCII kept), as the C++ does. Other OSes never see one.
pub fn files_of_hdrop(block: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    if block.len() < DROPFILES_SIZE {
        return out;
    }
    let p_files = u32::from_le_bytes([block[0], block[1], block[2], block[3]]) as usize;
    let wide = i32::from_le_bytes([block[16], block[17], block[18], block[19]]) != 0;
    if p_files < DROPFILES_SIZE || p_files >= block.len() {
        return out;
    }
    let list = &block[p_files..];
    if wide {
        let mut at = 0;
        while at + 1 < list.len() {
            let mut end = at;
            while end + 1 < list.len() && !(list[end] == 0 && list[end + 1] == 0) {
                end += 2;
            }
            if end == at {
                break; // the empty name ends the list
            }
            let units: Vec<u16> = list[at..end].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            out.push(String::from_utf16_lossy(&units));
            at = end + 2;
        }
    } else {
        let mut at = 0;
        while at < list.len() {
            let end = list[at..].iter().position(|&c| c == 0).map(|p| at + p).unwrap_or(list.len());
            if end == at {
                break;
            }
            out.push(String::from_utf8_lossy(&list[at..end]).into_owned());
            at = end + 1;
        }
    }
    out
}

/// A file list without empty, relative, missing or repeated entries.
pub fn existing_only(files: &[String], exists: impl Fn(&str) -> bool) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for f in files {
        if !f.is_empty() && os_paste::is_absolute_path(f) && exists(f) && !out.contains(f) {
            out.push(f.clone());
        }
    }
    out
}

/// LYNX's own copy, remembered so that a later paste takes the system's files only if the clipboard changed since.
#[derive(Clone, Debug, Default)]
pub struct OwnCopy {
    token: String,
    noted: bool,
}

impl OwnCopy {
    pub fn note(&mut self, token: impl Into<String>) {
        self.token = token.into();
        self.noted = true;
    }

    pub fn changed_since(&self, token: &str) -> bool {
        !self.noted || token != self.token
    }
}

/// The files a Ctrl+V takes instead of LYNX's own clipboard (or empty: LYNX's clipboard pastes): the system's files,
/// kept by `accepts` (a view's `isInterestedInFileDrag`), when the switch is on and the clipboard is newer than LYNX's
/// own copy or LYNX's clipboard is empty.
pub fn files_to_paste(
    lynx_has_content: bool,
    system_changed_since_lynx_copy: bool,
    found: &[String],
    accepts: impl Fn(&str) -> bool,
) -> Vec<String> {
    if !os_paste::enabled() {
        return Vec::new();
    }
    let usable: Vec<String> = found.iter().filter(|f| accepts(f)).cloned().collect();
    match os_paste::choose(true, !usable.is_empty(), lynx_has_content, system_changed_since_lynx_copy) {
        Source::SystemFiles => usable,
        Source::Lynx => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hdrop(names: &[&str], wide: bool) -> Vec<u8> {
        let mut block = vec![0u8; DROPFILES_SIZE];
        block[0..4].copy_from_slice(&(DROPFILES_SIZE as u32).to_le_bytes());
        block[16..20].copy_from_slice(&(wide as i32).to_le_bytes());
        for n in names {
            if wide {
                for u in n.encode_utf16() {
                    block.extend_from_slice(&u.to_le_bytes());
                }
            } else {
                block.extend_from_slice(n.as_bytes());
            }
            block.push(0);
            if wide {
                block.push(0);
            }
        }
        block.push(0);
        if wide {
            block.push(0);
        }
        block
    }

    #[test]
    fn hdrop_decodes_wide_and_ansi_names() {
        assert_eq!(files_of_hdrop(&hdrop(&["C:\\a.wav", "C:\\b c.wav"], true)), vec!["C:\\a.wav", "C:\\b c.wav"]);
        assert_eq!(files_of_hdrop(&hdrop(&["/tmp/a.wav"], false)), vec!["/tmp/a.wav"]);
        // a wide name beyond ASCII (UTF-16)
        assert_eq!(files_of_hdrop(&hdrop(&["C:\\Música\\日本.wav"], true)), vec!["C:\\Música\\日本.wav"]);
        assert!(files_of_hdrop(&[]).is_empty());
        assert!(files_of_hdrop(&[0; 10]).is_empty());
        let mut bad = hdrop(&["x"], false);
        bad[0..4].copy_from_slice(&100u32.to_le_bytes()); // pFiles past the block
        assert!(files_of_hdrop(&bad).is_empty());
    }

    #[test]
    fn existing_files_only() {
        let exists = |p: &str| p == "/tmp/a.wav" || p == "/tmp/b.wav";
        assert_eq!(
            existing_only(&["/tmp/a.wav".into(), "relative.wav".into(), "/tmp/a.wav".into(), "/tmp/no.wav".into(), "/tmp/b.wav".into()], exists),
            vec!["/tmp/a.wav", "/tmp/b.wav"]
        );
    }

    #[test]
    fn own_copy_rule_and_paste_choice() {
        let mut own = OwnCopy::default();
        assert!(own.changed_since("t1"));
        own.note("t1");
        assert!(!own.changed_since("t1"));
        assert!(own.changed_since("t2"));
        let files = vec!["/tmp/a.wav".to_string(), "/tmp/b.txt".to_string()];
        let accepts = |f: &str| f.ends_with(".wav");
        // no LYNX clipboard content: the system's files
        assert_eq!(files_to_paste(false, false, &files, accepts), vec!["/tmp/a.wav"]);
        // LYNX has content and the system did not change: LYNX's clipboard
        assert!(files_to_paste(true, false, &files, accepts).is_empty());
        // changed since: the system's
        assert_eq!(files_to_paste(true, true, &files, accepts), vec!["/tmp/a.wav"]);
        // nothing the view can place
        assert!(files_to_paste(false, true, &files, |_| false).is_empty());
    }
}

//! Port of `src/platform/OsClipboardFiles.cpp`: the CF_HDROP list of copied files, the system clipboard readers and
//! which clipboard a Ctrl+V takes.
//!
//! The native clipboard APIs are JUCE's in the C++ (X11 selection, NSPasteboard, OpenClipboard). Here the Linux reader
//! asks the usual command-line clipboard tools (`wl-paste`, `xclip`, `xsel`), the macOS reader `pbpaste` and the Windows
//! reader PowerShell's `Get-Clipboard`; a host with no such tool reads nothing, as the C++ does when the clipboard is
//! empty. The text forms are in [`crate::os_paste`].

use crate::os_paste::{self, Source};
use std::sync::{Mutex, OnceLock};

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

/// The system clipboard tools this platform is read with (program, arguments).
pub fn clipboard_commands() -> &'static [(&'static str, &'static [&'static str])] {
    #[cfg(windows)]
    {
        &[("powershell", &["-NoProfile", "-Command", "Get-Clipboard"])]
    }
    #[cfg(target_os = "macos")]
    {
        &[("pbpaste", &[])]
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        // Wayland first (a Wayland session), then X11; each also before the next in the same session
        &[
            ("wl-paste", &["--no-newline", "--type", "text/uri-list"]),
            ("wl-paste", &["--no-newline", "--type", "x-special/gnome-copied-files"]),
            ("wl-paste", &["--no-newline"]),
            ("xclip", &["-selection", "clipboard", "-t", "text/uri-list", "-o"]),
            ("xclip", &["-selection", "clipboard", "-o"]),
            ("xsel", &["--clipboard", "--output"]),
        ]
    }
}

/// Runs one clipboard command; None when it is missing or fails.
pub fn command_output(program: &str, args: &[&str]) -> Option<String> {
    let out = std::process::Command::new(program).args(args).output().ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The first of `outputs` that is a file list of existing files (a command's text, in order).
pub fn read_system_files_from(outputs: impl IntoIterator<Item = String>, exists: impl Fn(&str) -> bool) -> Vec<String> {
    for text in outputs {
        let paths = os_paste::paths_of_text(&text);
        if paths.is_empty() {
            continue;
        }
        let found = existing_only(&paths, &exists);
        if !found.is_empty() {
            return found;
        }
    }
    Vec::new()
}

/// The files on the system clipboard, read with the platform's clipboard tools (none when no tool is installed).
pub fn read_system_files() -> Vec<String> {
    read_system_files_from(
        clipboard_commands().iter().filter_map(|(program, args)| command_output(program, args)),
        |p| std::path::Path::new(p).exists(),
    )
}

/// The clipboard's plain text, from the first tool that answers with something.
pub fn clipboard_text() -> String {
    clipboard_commands()
        .iter()
        .filter_map(|(program, args)| command_output(program, args))
        .find(|text| !text.is_empty())
        .unwrap_or_default()
}

/// A value that changes with the clipboard: a hash of its files and text (the sequence number / change count of the
/// native APIs in the C++).
pub fn token_for(files: &[String], text: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    files.hash(&mut h);
    text.hash(&mut h);
    format!("{:016x}", h.finish())
}

struct State {
    allow_in_test_run: bool,
    provider: Option<Box<dyn Fn() -> Vec<String> + Send>>,
    token: Option<Box<dyn Fn() -> String + Send>>,
    own: OwnCopy,
}

fn state() -> &'static Mutex<State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(State { allow_in_test_run: false, provider: None, token: None, own: OwnCopy::default() }))
}

/// In a test run the clipboard belongs to the person at the computer: read the real one anyway.
pub fn allow_in_test_run(allow: bool) {
    state().lock().unwrap().allow_in_test_run = allow;
}

/// Checks: replace the system reader (and optionally its change token).
pub fn set_provider_for_checks(provider: Option<Box<dyn Fn() -> Vec<String> + Send>>, token: Option<Box<dyn Fn() -> String + Send>>) {
    let mut s = state().lock().unwrap();
    s.provider = provider;
    s.token = token;
    s.own = OwnCopy::default();
}

fn may_read(allow_in_test_run: bool) -> bool {
    !crate::paths::test_mode()
        || std::env::var("LYNX_SYSTEM_CLIPBOARD").ok().as_deref() == Some("1")
        || allow_in_test_run
}

/// The files a clipboard read gives: the system reader's existing files, else the text's when it is a file list (the
/// C++ `files()`).
pub fn files_from_sources(system: Vec<String>, text: &str) -> Vec<String> {
    let found = existing_only(&system, |p| std::path::Path::new(p).exists());
    if !found.is_empty() {
        return found;
    }
    crate::os_paste::files_of_text(text).into_iter().map(|p| p.to_string_lossy().into_owned()).collect()
}

/// The files on the system clipboard (the provider in a check), existing ones only. When the system reader has no
/// files, the clipboard's text is tried, as the C++ does.
pub fn files() -> Vec<String> {
    let s = state().lock().unwrap();
    if let Some(provider) = &s.provider {
        return existing_only(&provider(), |p| std::path::Path::new(p).exists());
    }
    if !may_read(s.allow_in_test_run) {
        return Vec::new();
    }
    drop(s);
    files_from_sources(read_system_files(), &clipboard_text())
}

/// A value that changes whenever the system clipboard changes.
pub fn change_token() -> String {
    let s = state().lock().unwrap();
    if let Some(token) = &s.token {
        return token();
    }
    if let Some(provider) = &s.provider {
        return provider().join("\n");
    }
    drop(s);
    token_for(&read_system_files(), &clipboard_text())
}

/// After LYNX's own copy: a later paste takes the system's files only if the clipboard changed since.
pub fn note_own_copy() {
    let token = change_token();
    state().lock().unwrap().own.note(token);
}

/// The files a Ctrl+V takes now, reading the clipboard (see [`files_to_paste`]).
pub fn files_to_paste_now(lynx_has_content: bool, accepts: impl Fn(&str) -> bool) -> Vec<String> {
    let found = files();
    let token = change_token();
    let changed = state().lock().unwrap().own.changed_since(&token);
    files_to_paste(lynx_has_content, changed, &found, accepts)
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

    #[test]
    fn system_files_win_over_the_text_fallback() {
        let folder = std::env::temp_dir().join(format!("lynx-clip-fallback-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let a = folder.join("a.wav");
        let b = folder.join("b.wav");
        std::fs::write(&a, b"x").unwrap();
        std::fs::write(&b, b"x").unwrap();
        let a_text = a.to_string_lossy().into_owned();
        let b_text = b.to_string_lossy().into_owned();
        // no system files: the text's file list
        assert_eq!(files_from_sources(Vec::new(), &format!("file://{a_text}\n")), vec![a_text.clone()]);
        // system files: the text is not looked at
        assert_eq!(files_from_sources(vec![b_text.clone()], &format!("file://{a_text}\n")), vec![b_text]);
        // text that is not a file list
        assert!(files_from_sources(Vec::new(), "hello").is_empty());
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn command_text_lists_are_read_in_order() {
        let folder = std::env::temp_dir().join(format!("lynx-clipboard-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let a = folder.join("a.wav");
        let b = folder.join("b c.wav");
        std::fs::write(&a, b"x").unwrap();
        std::fs::write(&b, b"x").unwrap();
        let uri = |p: &std::path::Path| format!("file://{}\n", p.display().to_string().replace(' ', "%20"));
        let outputs = vec!["hello\n".to_owned(), format!("{}{}", uri(&a), uri(&b)), uri(&a)];
        let found = read_system_files_from(outputs, |p| std::path::Path::new(p).exists());
        assert_eq!(found, vec![a.to_string_lossy(), b.to_string_lossy()]);
        // a list naming a missing file gives nothing from that output
        assert!(read_system_files_from(vec![uri(&folder.join("no.wav"))], |p| std::path::Path::new(p).exists()).is_empty());
        assert!(command_output("lynx-no-such-clipboard-tool-142", &[]).is_none());
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn change_tokens_differ_and_the_provider_is_used() {
        assert_eq!(token_for(&[], ""), token_for(&[], ""));
        assert_ne!(token_for(&["/a".into()], ""), token_for(&[], ""));
        assert_ne!(token_for(&[], "a"), token_for(&[], "b"));
        let lock = state().lock().unwrap();
        drop(lock);
        set_provider_for_checks(Some(Box::new(|| vec!["/tmp/x".to_owned()])), Some(Box::new(|| "tok".to_owned())));
        assert_eq!(change_token(), "tok");
        note_own_copy();
        assert!(!state().lock().unwrap().own.changed_since("tok"));
        assert!(state().lock().unwrap().own.changed_since("other"));
        set_provider_for_checks(None, None);
    }
}

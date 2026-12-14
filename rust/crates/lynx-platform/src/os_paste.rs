//! Port of `src/core/OsPaste.h`: the rules for pasting the files copied in the file manager.
//!
//! Ctrl+V takes the system clipboard's files when it is newer than LYNX's own copy, or when LYNX's clipboard is
//! empty. This module holds the rules only (no JUCE): the switch, which clipboard a paste takes, and the text forms a
//! file list comes in (text/uri-list, GNOME's x-special/gnome-copied-files, KDE's and plain paths).

/// Settings › LYNX extras › "Ctrl+V pastes files copied in the file manager".
pub static ENABLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

pub fn enabled() -> bool {
    ENABLED.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn set_enabled(on: bool) {
    ENABLED.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Which clipboard a Ctrl+V takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Lynx,
    SystemFiles,
}

/// `system_has_files`: the system clipboard holds files LYNX can place; `lynx_has_content`: the view's own clipboard
/// would paste something; `system_changed_since_lynx_copy`: the system clipboard changed after LYNX's last copy.
pub fn choose(switch_on: bool, system_has_files: bool, lynx_has_content: bool, system_changed_since_lynx_copy: bool) -> Source {
    if !switch_on || !system_has_files {
        return Source::Lynx;
    }
    if !lynx_has_content || system_changed_since_lynx_copy {
        return Source::SystemFiles;
    }
    Source::Lynx
}

pub fn hex_value(c: u8) -> i32 {
    match c {
        b'0'..=b'9' => (c - b'0') as i32,
        b'a'..=b'f' => (c - b'a' + 10) as i32,
        b'A'..=b'F' => (c - b'A' + 10) as i32,
        _ => -1,
    }
}

/// "file:///home/me/My%20loop.wav" -> "/home/me/My loop.wav"; "file://localhost/..." and "file:/..." too. On Windows
/// "file:///C:/x/y.wav" -> "C:/x/y.wav". Empty for any other scheme.
pub fn path_of_file_uri(uri: &str) -> String {
    let b = uri.as_bytes();
    let starts = |p: &str| {
        let p = p.as_bytes();
        b.len() >= p.len() && b[..p.len()].iter().zip(p).all(|(c, w)| c.to_ascii_lowercase() == *w)
    };
    let rest: &[u8] = if starts("file://localhost/") {
        &b[16..]
    } else if starts("file:///") {
        &b[7..]
    } else if starts("file:/") {
        &b[5..]
    } else {
        return String::new();
    };
    let mut out: Vec<u8> = Vec::with_capacity(rest.len());
    let mut i = 0;
    while i < rest.len() {
        if rest[i] == b'%' && i + 2 < rest.len() && hex_value(rest[i + 1]) >= 0 && hex_value(rest[i + 2]) >= 0 {
            out.push((hex_value(rest[i + 1]) * 16 + hex_value(rest[i + 2])) as u8);
            i += 3;
        } else {
            out.push(rest[i]);
            i += 1;
        }
    }
    // "/C:/x" (a Windows drive in a URI): the drive letter starts the path
    if out.len() >= 3 && out[0] == b'/' && out[1].is_ascii_alphabetic() && out[2] == b':' {
        out.remove(0);
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn is_absolute_path(p: &str) -> bool {
    let b = p.as_bytes();
    if b.first() == Some(&b'/') {
        return true;
    }
    if b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/') {
        return true; // C:\ or C:/
    }
    b.len() > 2 && b[0] == b'\\' && b[1] == b'\\' // \\server\share
}

/// The paths a clipboard text names, in order: one per line, as text/uri-list (comments "#..." skipped), GNOME's
/// "copy" / "cut" first line, or plain absolute paths. Any other line makes the text "not a file list": nothing is
/// returned, so copied text never turns into files.
pub fn paths_of_text(text: &str) -> Vec<String> {
    let b = text.as_bytes();
    let mut paths = Vec::new();
    let mut at = 0;
    let mut first = true;
    while at <= b.len() {
        let mut end = b[at..].iter().position(|&c| c == b'\n').map(|p| at + p).unwrap_or(b.len());
        if end < at {
            end = at;
        }
        let mut line = &b[at..end];
        at = end + 1;
        while let Some(&c) = line.last() {
            if c == b'\r' || c == b' ' || c == b'\t' || c == 0 {
                line = &line[..line.len() - 1];
            } else {
                break;
            }
        }
        while let Some(&c) = line.first() {
            if c == b' ' || c == b'\t' {
                line = &line[1..];
            } else {
                break;
            }
        }
        let was_first = first;
        first = false;
        if line.is_empty() || line[0] == b'#' {
            if end == b.len() {
                break;
            }
            continue;
        }
        let line_text = String::from_utf8_lossy(line).into_owned();
        if was_first && (line_text == "copy" || line_text == "cut") {
            // x-special/gnome-copied-files
            if end == b.len() {
                break;
            }
            continue;
        }
        let p = path_of_file_uri(&line_text);
        if !p.is_empty() {
            paths.push(p);
        } else if is_absolute_path(&line_text) {
            paths.push(line_text);
        } else {
            return Vec::new();
        }
        if end == b.len() {
            break;
        }
    }
    paths
}

/// The files a clipboard text names (existing files only): empty unless every path is a file, so copied text never
// turns into files.
pub fn files_of_text(text: &str) -> Vec<std::path::PathBuf> {
    if text.chars().count() > (1 << 20) {
        return Vec::new();
    }
    let paths: Vec<std::path::PathBuf> = paths_of_text(text).into_iter().map(std::path::PathBuf::from).collect();
    // the C++: existingOnly (absolute, existing, no repeats) must keep every one, else it is text
    let mut existing: Vec<&std::path::PathBuf> = Vec::new();
    for p in &paths {
        if p.is_absolute() && p.exists() && !existing.contains(&p) {
            existing.push(p);
        }
    }
    if existing.len() == paths.len() {
        paths
    } else {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/UxTracks190tpTests.inc: the uri-list checks
    #[test]
    fn file_uris_and_path_lists() {
        assert_eq!(path_of_file_uri("file:///home/me/My%20loop.wav"), "/home/me/My loop.wav");
        assert_eq!(path_of_file_uri("file://localhost/tmp/a.wav"), "/tmp/a.wav");
        assert_eq!(path_of_file_uri("FILE:///tmp/b.wav"), "/tmp/b.wav");
        assert_eq!(path_of_file_uri("file:///C:/Samples/Kick%2001.wav"), "C:/Samples/Kick 01.wav");
        assert_eq!(path_of_file_uri("file:///tmp/%C3%A1gua.wav"), "/tmp/água.wav");
        assert!(path_of_file_uri("http://example.com/a.wav").is_empty());
        assert_eq!(path_of_file_uri("file:///tmp/50%"), "/tmp/50%"); // (a lone % stays)

        // text/uri-list: CRLF lines, comments
        let a = paths_of_text("# copied\r\nfile:///tmp/a.wav\r\nfile:///tmp/b%20c.wav\r\n");
        assert!(a.len() == 2 && a[0] == "/tmp/a.wav" && a[1] == "/tmp/b c.wav");
        // GNOME's x-special/gnome-copied-files ("copy" / "cut" first)
        let g = paths_of_text("copy\nfile:///tmp/a.wav\nfile:///tmp/b.wav");
        assert!(g.len() == 2 && g[1] == "/tmp/b.wav");
        assert_eq!(paths_of_text("cut\nfile:///tmp/a.wav").len(), 1);
        // plain paths (KDE's text, the Browser's "Copy the file path")
        assert_eq!(paths_of_text("/tmp/a.wav\n/tmp/b.wav\n").len(), 2);
        let w = paths_of_text("C:\\Samples\\Kick.wav\r\n\\\\server\\share\\x.wav");
        assert!(w.len() == 2 && w[0] == "C:\\Samples\\Kick.wav");
        // text that is not a file list stays text
        assert!(paths_of_text("hello world").is_empty());
        assert!(paths_of_text("/tmp/a.wav\nsome words").is_empty());
        assert!(paths_of_text("copy").is_empty());
        assert!(paths_of_text("").is_empty());
        assert!(paths_of_text("https://lynx-share.com/x.wav").is_empty());
    }

    #[test]
    fn file_uri_tokens_are_strict() {
        // the C++ pathOfFileUri: only file: URIs, percent escapes only when complete and hex
        assert_eq!(path_of_file_uri("file:/tmp/a.wav"), "/tmp/a.wav");
        assert_eq!(path_of_file_uri("FILE://LOCALHOST/tmp/A.wav"), "/tmp/A.wav");
        assert_eq!(path_of_file_uri("file:///tmp/a%2"), "/tmp/a%2");
        assert_eq!(path_of_file_uri("file:///tmp/%zz.wav"), "/tmp/%zz.wav");
        assert_eq!(path_of_file_uri("file:///tmp/a%00b"), "/tmp/a\0b");
        assert_eq!(path_of_file_uri("file:///C:/x"), "C:/x");
        assert_eq!(path_of_file_uri("file:///1:/x"), "/1:/x"); // not a drive letter
        assert!(path_of_file_uri("http://x/y").is_empty());
    }

    #[test]
    fn path_list_token_edges() {
        // GNOME's marker only counts on the very first line (a comment first makes "copy" a word)
        assert!(paths_of_text("# c\ncopy\nfile:///tmp/a.wav").is_empty());
        assert_eq!(paths_of_text("copy\nfile:///tmp/a.wav"), vec!["/tmp/a.wav"]);
        assert!(paths_of_text("file:///tmp/a.wav\ncopy").is_empty());
        // blank lines, CR, spaces, tabs and NUL are trimmed; comments are skipped anywhere
        assert_eq!(paths_of_text("\r\n \tfile:///tmp/a.wav \t\r\n"), vec!["/tmp/a.wav"]);
        assert_eq!(paths_of_text("/tmp/a\n#x\n/tmp/b"), vec!["/tmp/a", "/tmp/b"]);
        assert_eq!(paths_of_text("\0\n \n"), Vec::<String>::new());
        // one bad line rejects the whole list, so a partial file list never pastes
        assert!(paths_of_text("/tmp/a\nrelative").is_empty());
        // file: URIs and plain Windows paths mix
        assert_eq!(paths_of_text("file:///tmp/a\r\nC:\\b.wav"), vec!["/tmp/a", "C:\\b.wav"]);
    }

    #[test]
    fn text_files_need_every_path_existing_and_once() {
        let folder = std::env::temp_dir().join(format!("lynx-ospaste-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let a = folder.join("a.wav");
        let b = folder.join("b.wav");
        std::fs::write(&a, b"x").unwrap();
        std::fs::write(&b, b"x").unwrap();
        let text = format!("{}\n{}\n", a.display(), b.display());
        assert_eq!(files_of_text(&text), vec![a.clone(), b.clone()]);
        // a repeated path: existingOnly would drop one, so the C++ answers nothing
        assert!(files_of_text(&format!("{}\n{}\n", a.display(), a.display())).is_empty());
        // one missing file: text, not files
        assert!(files_of_text(&format!("{}\n{}\n", a.display(), folder.join("no.wav").display())).is_empty());
        assert!(files_of_text("hello").is_empty());
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn which_clipboard_a_paste_takes() {        assert_eq!(choose(false, true, true, true), Source::Lynx);
        assert_eq!(choose(true, false, true, true), Source::Lynx);
        assert_eq!(choose(true, true, false, false), Source::SystemFiles);
        assert_eq!(choose(true, true, true, true), Source::SystemFiles);
        assert_eq!(choose(true, true, true, false), Source::Lynx);
        assert_eq!(hex_value(b'A'), 10);
        assert_eq!(hex_value(b'g'), -1);
        assert!(is_absolute_path("/x") && is_absolute_path("C:\\x") && is_absolute_path("\\\\s\\x"));
        assert!(!is_absolute_path("x") && !is_absolute_path(""));
    }
}

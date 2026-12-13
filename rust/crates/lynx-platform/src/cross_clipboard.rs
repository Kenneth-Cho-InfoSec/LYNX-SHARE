//! Port of the text envelope of `src/engine/CrossClipboard.{h,cpp}`: LYNX's own clipboard document on the system
//! clipboard, its kind line, the side-channel file for big copies, and the pruning order. The payload's JSON is the
//! project file's own code (not in this crate); [`clipboard_text`] takes the document as text.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// What was copied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Notes,
    Clips,
    Steps,
    Channels,
    MixerTracks,
    Points,
}

pub const KINDS: [Kind; 6] = [Kind::Notes, Kind::Clips, Kind::Steps, Kind::Channels, Kind::MixerTracks, Kind::Points];

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Notes => "notes",
            Kind::Clips => "clips",
            Kind::Steps => "steps",
            Kind::Channels => "channels",
            Kind::MixerTracks => "mixerTracks",
            Kind::Points => "points",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        KINDS.into_iter().find(|k| k.name() == name)
    }
}

pub const FORMAT_VERSION: u32 = 1;
pub const MAGIC: &str = "LYNX SHARE clipboard";
/// A document up to this size goes on the clipboard itself.
pub const INLINE_LIMIT: usize = 64 * 1024;

/// What sits on the system clipboard: the kind line and the document, or the file that holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Envelope {
    pub kind: Kind,
    pub stamp: String,
    pub pid: i32,
    pub document: Option<String>,
    pub file: Option<PathBuf>,
}

/// The first line and the index after it (its end trimmed).
pub fn first_line(text: &str) -> (String, usize) {
    match text.find('\n') {
        Some(end) => (text[..end].trim_end().to_owned(), end + 1),
        None => (text.to_owned(), text.len()),
    }
}

/// The envelope of a clipboard text; None when it is not LYNX's (or a newer format).
pub fn envelope_of(text: &str) -> Option<Envelope> {
    let (first, next) = first_line(text);
    if !first.starts_with(MAGIC) {
        return None;
    }
    let version: u32 = first[MAGIC.len()..].trim().parse().unwrap_or(0);
    if version < 1 || version > FORMAT_VERSION {
        return None;
    }
    let rest = &text[next..];
    let (second, after) = first_line(rest);
    let words: Vec<&str> = second.split_whitespace().collect();
    if words.len() < 3 {
        return None;
    }
    let kind = Kind::from_name(words[0])?;
    let mut e = Envelope { kind, stamp: words[1].to_owned(), pid: words[2].parse().unwrap_or(0), document: None, file: None };
    let rest = &rest[after..];
    if let Some(path) = rest.strip_prefix("file ") {
        e.file = Some(PathBuf::from(first_line(path).0));
    } else {
        e.document = Some(rest.to_owned());
    }
    Some(e)
}

/// The two header lines of a clipboard text.
pub fn header(kind: Kind, stamp: &str, pid: i32) -> String {
    format!("{MAGIC} {FORMAT_VERSION}\n{} {stamp} {pid}\n", kind.name())
}

/// JUCE's `File::createLegalFileName`: the characters no file name may hold become '_', and trailing dots / spaces go.
pub fn legal_file_name(name: &str) -> String {
    let mut out: String = name
        .chars()
        .map(|c| if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') { '_' } else { c })
        .collect();
    while out.ends_with('.') || out.ends_with(' ') {
        out.pop();
    }
    out
}

/// The clipboard text for a document: inline when it fits, else written to `side_folder` and pointed at. `write` returns
/// whether the file was written (atomically, in the app).
pub fn clipboard_text(
    kind: Kind,
    stamp: &str,
    pid: i32,
    document: &str,
    side_folder: &Path,
    limit: usize,
    write: impl FnOnce(&Path, &str) -> bool,
) -> Option<String> {
    let mut text = header(kind, stamp, pid);
    if document.len() <= limit {
        text.push_str(document);
        return Some(text);
    }
    let file = side_folder.join(format!("{}.json", legal_file_name(stamp)));
    if !write(&file, document) {
        return None;
    }
    text.push_str("file ");
    text.push_str(&file.to_string_lossy());
    Some(text)
}

/// The document an envelope holds: its inline text, or the file read by `read`.
pub fn document_of(envelope: &Envelope, read: impl FnOnce(&Path) -> Option<String>) -> Option<String> {
    match (&envelope.document, &envelope.file) {
        (Some(d), _) => Some(d.clone()),
        (_, Some(f)) => read(f),
        _ => None,
    }
}

/// The files to delete: the `*.json` side files, newest first, beyond the `keep_newest` newest.
pub fn prune_order(files: &[(PathBuf, SystemTime)], keep_newest: usize) -> Vec<PathBuf> {
    let mut sorted: Vec<&(PathBuf, SystemTime)> = files.iter().filter(|(p, _)| p.extension().is_some_and(|e| e == "json")).collect();
    sorted.sort_by(|a, b| b.1.cmp(&a.1));
    sorted.into_iter().skip(keep_newest).map(|(p, _)| p.clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kind_names() {
        for k in KINDS {
            assert_eq!(Kind::from_name(k.name()), Some(k));
        }
        assert_eq!(Kind::from_name("nope"), None);
        assert_eq!(Kind::Notes.name(), "notes");
        assert_eq!(Kind::MixerTracks.name(), "mixerTracks");
    }

    #[test]
    fn envelope_round_trip_and_rejections() {
        let text = header(Kind::Clips, "abc", 42) + "{\"a\":1}";
        let e = envelope_of(&text).unwrap();
        assert_eq!(e.kind, Kind::Clips);
        assert_eq!(e.stamp, "abc");
        assert_eq!(e.pid, 42);
        assert_eq!(e.document.as_deref(), Some("{\"a\":1}"));
        assert_eq!(e.file, None);
        let file = header(Kind::Points, "s", 7) + "file /tmp/x.json";
        let e = envelope_of(&file).unwrap();
        assert_eq!(e.file, Some(PathBuf::from("/tmp/x.json")));
        assert_eq!(e.document, None);
        assert!(envelope_of("other text").is_none());
        assert!(envelope_of("LYNX SHARE clipboard 99\nnotes a 1\nx").is_none());
        assert!(envelope_of("LYNX SHARE clipboard 1\nnope a 1\nx").is_none());
        assert!(envelope_of("LYNX SHARE clipboard 1\nnotes a\nx").is_none());
        assert_eq!(first_line("a b  \nrest"), ("a b".into(), 6));
        assert_eq!(first_line("last"), ("last".into(), 4));
    }

    #[test]
    fn side_channel_and_pruning() {
        let folder = Path::new("/side");
        let inline = clipboard_text(Kind::Notes, "s", 1, "doc", folder, 10, |_, _| false).unwrap();
        assert_eq!(inline, header(Kind::Notes, "s", 1) + "doc");
        let big = clipboard_text(Kind::Notes, "s/1", 1, "a long document", folder, 3, |p, d| {
            assert_eq!(p, Path::new("/side/s_1.json"));
            assert_eq!(d, "a long document");
            true
        })
        .unwrap();
        assert!(big.ends_with("file /side/s_1.json"));
        assert!(clipboard_text(Kind::Notes, "s", 1, "long", folder, 1, |_, _| false).is_none());
        let e = envelope_of(&big).unwrap();
        assert_eq!(document_of(&e, |p| Some(format!("{} contents", p.display()))), Some("/side/s_1.json contents".into()));
        assert_eq!(document_of(&envelope_of(&inline).unwrap(), |_| None), Some("doc".into()));
        assert_eq!(legal_file_name("a/b:c*?"), "a_b_c__");
        assert_eq!(legal_file_name("name... "), "name");
        let now = SystemTime::now();
        let old = now - std::time::Duration::from_secs(100);
        let files = vec![
            (PathBuf::from("/s/old.json"), old),
            (PathBuf::from("/s/new.json"), now),
            (PathBuf::from("/s/mid.json"), now - std::time::Duration::from_secs(50)),
            (PathBuf::from("/s/other.txt"), now),
        ];
        assert_eq!(prune_order(&files, 2), vec![PathBuf::from("/s/old.json")]);
        assert_eq!(prune_order(&files, 1), vec![PathBuf::from("/s/mid.json"), PathBuf::from("/s/old.json")]);
        assert!(prune_order(&files, 9).is_empty());
    }
}

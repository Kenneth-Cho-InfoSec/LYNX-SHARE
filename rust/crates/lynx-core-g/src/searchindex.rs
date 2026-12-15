//! The Browser's search index. Port of `core/SearchIndex.{h,cpp}`.
//!
//! REA round 134; FL's browser cache "BrowserCache.TDirtyFolder" / "Indexing", interpreted: the file names of every
//! folder under the Browser's roots are kept in memory (and in a file between sessions), so a search reads the index
//! instead of walking the disk. Before a search the index is refreshed cheaply: only each known folder's modification
//! time is read, and only the folders whose time changed (files added, removed or renamed in them) are listed again -
//! FL's "dirty folders". No JUCE: the file system goes through callbacks.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

use lynx_platform::search_query;

/// One folder's direct contents, as the file system reported them.
#[derive(Clone, Debug, Default)]
pub struct FolderListing {
    pub exists: bool,
    /// modification time (any unit; only compared for equality)
    pub time: i64,
    /// names (no path) of the files the Browser lists
    pub files: Vec<String>,
    /// names of the subfolders
    pub subfolders: Vec<String>,
}

/// Which indexed folders hold, at any depth, a file a filter accepts (round 164: the Browser's content filter hides
/// the folders it would show empty). A folder that is not indexed, or not inside a tree walked to the end, is unknown.
#[derive(Clone, Debug, Default)]
pub struct FolderMatches {
    pub some: BTreeSet<String>,
    pub none: BTreeSet<String>,
    /// `Index::generation` when it was worked out
    pub generation: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Contents {
    Unknown,
    None,
    Some,
}

impl FolderMatches {
    pub fn of(&self, folder: &str) -> Contents {
        if self.some.contains(folder) {
            Contents::Some
        } else if self.none.contains(folder) {
            Contents::None
        } else {
            Contents::Unknown
        }
    }
}

/// The file system, through callbacks (the C++ leaves them empty when there is none).
pub struct FileSystem {
    /// −1 when the folder no longer exists
    pub folder_time: Option<Box<dyn Fn(&str) -> i64>>,
    pub list: Option<Box<dyn Fn(&str) -> FolderListing>>,
    pub separator: char,
}

impl Default for FileSystem {
    fn default() -> Self {
        Self { folder_time: None, list: None, separator: '/' }
    }
}

/// The names in `folder` (POSIX opendir/readdir, no "." / ".."), for the Browser on macOS (issue #42, PR #44): JUCE's
/// macOS iterator turns every name into an NSString/NSURL and a name that can't become one throws an Objective-C
/// exception that ends the app. Names that are not valid UTF-8 (bad bytes, overlong forms, surrogates, past U+10FFFF:
/// the cases NSString rejects) are skipped and counted in `skipped`. Hidden files and links are kept (the caller
/// decides); a folder that can't be opened (missing, no permission) gives an empty list and `opened` false.
/// Thread-safe (no shared state).
pub fn list_folder_names(folder: &str, mut opened: Option<&mut bool>, mut skipped: Option<&mut i32>) -> Vec<String> {
    let mut names = Vec::new();
    if let Some(o) = opened.as_deref_mut() {
        *o = false;
    }
    if let Some(s) = skipped.as_deref_mut() {
        *s = 0;
    }
    let Ok(dir) = std::fs::read_dir(folder) else { return names };
    if let Some(o) = opened.as_deref_mut() {
        *o = true;
    }
    for entry in dir.flatten() {
        let raw = entry.file_name();
        let bytes = raw.as_encoded_bytes();
        if bytes == b"." || bytes == b".." {
            continue;
        }
        if !is_well_formed_utf8(bytes) {
            if let Some(s) = skipped.as_deref_mut() {
                *s += 1;
            }
            continue;
        }
        names.push(String::from_utf8_lossy(bytes).into_owned());
    }
    names
}

/// True when the `text` bytes are well-formed UTF-8 (RFC 3629: no overlong forms, no surrogates, at most U+10FFFF)
/// without a NUL byte.
pub fn is_well_formed_utf8(text: &[u8]) -> bool {
    let mut i = 0;
    while i < text.len() {
        let c = text[i];
        if c == 0 {
            return false;
        }
        if c < 0x80 {
            i += 1;
            continue;
        }
        let extra: usize;
        let (mut lo, mut hi) = (0x80u8, 0xbfu8); // allowed range of the second byte
        if (0xc2..=0xdf).contains(&c) {
            extra = 1;
        } else if (0xe0..=0xef).contains(&c) {
            extra = 2;
            if c == 0xe0 {
                lo = 0xa0; // overlong
            } else if c == 0xed {
                hi = 0x9f; // surrogates U+D800..U+DFFF
            }
        } else if (0xf0..=0xf4).contains(&c) {
            extra = 3;
            if c == 0xf0 {
                lo = 0x90; // overlong
            } else if c == 0xf4 {
                hi = 0x8f; // past U+10FFFF
            }
        } else {
            return false; // continuation byte, overlong C0/C1, or F5..FF
        }
        if text.len() - i <= extra {
            return false;
        }
        if text[i + 1] < lo || text[i + 1] > hi {
            return false;
        }
        for k in 2..=extra {
            if !(0x80..=0xbf).contains(&text[i + k]) {
                return false;
            }
        }
        i += extra + 1;
    }
    true
}

/// `folder` + `name`, with `separator` when `folder` does not already end in one.
fn join(folder: &str, name: &str, separator: char) -> String {
    if !folder.is_empty() && matches!(folder.chars().last(), Some('/') | Some('\\')) {
        format!("{folder}{name}")
    } else {
        format!("{folder}{separator}{name}")
    }
}

/// True when `path` is `root` or below it.
pub fn is_under(path: &str, root: &str) -> bool {
    if root.is_empty() || path.len() < root.len() || !path.starts_with(root) {
        return false;
    }
    if path.len() == root.len() {
        return true;
    }
    let last = root.chars().last().unwrap_or(' ');
    let next = path[root.len()..].chars().next().unwrap_or(' ');
    matches!(last, '/' | '\\') || matches!(next, '/' | '\\')
}

#[derive(Clone, Debug, Default)]
struct Folder {
    time: i64,
    files: Vec<String>,
    subfolders: Vec<String>,
    /// the `begin_rebuild` mark current when it was last listed / reached
    listed_in: u64,
    seen_in: u64,
}

/// The search index, in memory (and in a file between sessions).
#[derive(Clone, Debug, Default)]
pub struct Index {
    folders: BTreeMap<String, Folder>, // full path -> contents
    complete: BTreeSet<String>,
    generation: u64,
    mark: u64,
}

impl Index {
    fn drop_folder(&mut self, folder: &str, separator: char) {
        let Some(found) = self.folders.remove(folder) else { return };
        self.generation += 1;
        for s in found.subfolders {
            self.drop_folder(&join(folder, &s, separator), separator);
        }
    }

    /// Brings the folders under `root` up to date (adds root when new). Returns how many folders were listed again;
    /// stops early (leaving the rest for the next refresh) when `should_stop` returns true (checked between folders).
    /// With `guard`, the index is only locked while it is read or changed, never while the disk is read, so searches
    /// of what is already indexed are not held up by a long walk (round 162, issue #9). Folders not listed since
    /// `relist_before` (a `begin_rebuild` mark) are listed again even when their time did not change.
    pub fn refresh(
        &mut self,
        root: &str,
        fs: &FileSystem,
        should_stop: Option<&dyn Fn() -> bool>,
        guard: Option<&Mutex<()>>,
        relist_before: u64,
    ) -> i32 {
        let (Some(folder_time), Some(list)) = (fs.folder_time.as_ref(), fs.list.as_ref()) else { return 0 };
        if root.is_empty() {
            return 0;
        }

        let mut listed = 0;
        let mut pending = vec![root.to_string()];
        while let Some(folder) = pending.pop() {
            if should_stop.is_some_and(|f| f()) {
                break;
            }
            if folder.len() > 1024 {
                // a runaway path (a link loop the file system did not report): not followed
                continue;
            }
            let time = folder_time(&folder); // (the disk: without the lock)

            let mut subs = Vec::new();
            let dirty;
            {
                let _lock = guard.map(|g| g.lock().unwrap());
                if time < 0 {
                    self.drop_folder(&folder, fs.separator);
                    continue;
                }
                // new, "dirty" or not listed since a rebuild began: list it again
                dirty = match self.folders.get(&folder) {
                    Some(known) if known.time == time && known.listed_in >= relist_before => {
                        subs = known.subfolders.clone();
                        false
                    }
                    _ => true,
                };
            }

            if dirty {
                let listing = list(&folder);
                listed += 1;
                let _lock = guard.map(|g| g.lock().unwrap());
                if !listing.exists {
                    self.drop_folder(&folder, fs.separator);
                    continue;
                }
                if let Some(known) = self.folders.get(&folder) {
                    let known_subs = known.subfolders.clone();
                    for old in &known_subs {
                        if !listing.subfolders.contains(old) {
                            self.drop_folder(&join(&folder, old, fs.separator), fs.separator);
                        }
                    }
                }
                self.generation += 1;
                let entry = self.folders.entry(folder.clone()).or_default();
                entry.time = time;
                entry.listed_in = self.mark;
                entry.seen_in = self.mark;
                entry.files = listing.files;
                entry.subfolders = listing.subfolders;
                subs = entry.subfolders.clone();
            }

            // depth-first, in name order (pushed reversed)
            for s in subs.iter().rev() {
                pending.push(join(&folder, s, fs.separator));
            }
        }
        listed
    }

    /// Files whose name matches `query` under the given roots (full paths), in folder order, at most `max`.
    /// Returns `(found, truncated)`.
    pub fn find(&self, query: &str, roots: &[String], max: usize) -> (Vec<String>, bool) {
        let mut found = Vec::new();
        let parsed = search_query::parse(query);
        for (path, folder) in &self.folders {
            if !roots.iter().any(|r| is_under(path, r)) {
                continue;
            }
            let separator = if path.contains('\\') { '\\' } else { '/' };
            for name in &folder.files {
                if !search_query::matches_query(&parsed, name) {
                    continue;
                }
                if found.len() >= max {
                    return (found, true);
                }
                found.push(join(path, name, separator));
            }
        }
        (found, false)
    }

    pub fn folder_count(&self) -> usize {
        self.folders.len()
    }

    pub fn file_count(&self) -> usize {
        self.folders.values().map(|f| f.files.len()).sum()
    }

    pub fn contains(&self, folder: &str) -> bool {
        self.folders.contains_key(folder)
    }

    pub fn clear(&mut self) {
        self.folders.clear();
        self.complete.clear();
        self.generation += 1;
    }

    /// A rebuild without forgetting the index first (round 164): searches keep reading what is indexed while every
    /// folder is listed again (refresh with the returned mark as `relist_before`); `sweep(mark)` then drops the folders
    /// no refresh reached since the mark (gone from the disk, or outside the rebuilt trees).
    pub fn begin_rebuild(&mut self) -> u64 {
        self.mark += 1;
        self.mark
    }

    pub fn sweep(&mut self, since: u64) {
        let before = self.folders.len();
        self.folders.retain(|_, f| f.seen_in >= since);
        self.generation += (before - self.folders.len()) as u64;
        let before = self.complete.len();
        self.complete.retain(|r| self.folders.contains_key(r));
        self.generation += (before - self.complete.len()) as u64;
    }

    /// Changes whenever the index does (round 164: what was worked out from it is out of date).
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// The folders holding (directly or below) a file `accept` takes, and those of the complete trees holding none.
    pub fn folder_matches(&self, accept: &dyn Fn(&str) -> bool) -> FolderMatches {
        let mut result = FolderMatches { generation: self.generation, ..FolderMatches::default() };
        for (path, folder) in &self.folders {
            if result.some.contains(path) || !folder.files.iter().any(|f| accept(f)) {
                continue;
            }
            // this folder and every indexed folder above it hold something
            let mut at = path.clone();
            while result.some.insert(at.clone()) {
                let Some(cut) = at.rfind(['/', '\\']) else { break };
                if cut == 0 {
                    break;
                }
                let mut parent = at[..cut].to_string();
                if !self.folders.contains_key(&parent) {
                    parent.push(at.chars().nth(cut).unwrap()); // a drive's root keeps its separator ("C:\\")
                    if !self.folders.contains_key(&parent) {
                        break;
                    }
                }
                at = parent;
            }
        }
        for path in self.folders.keys() {
            if !result.some.contains(path) && self.is_complete(path) {
                result.none.insert(path.clone());
            }
        }
        result
    }

    /// A folder tree walked to the end (round 162): searching it needs no walk first. A folder inside one counts too.
    pub fn mark_complete(&mut self, root: &str) {
        if self.complete.insert(root.to_string()) {
            self.generation += 1;
        }
    }

    pub fn is_complete(&self, folder: &str) -> bool {
        self.complete.iter().any(|r| is_under(folder, r) && self.folders.contains_key(r))
    }

    pub fn is_under(path: &str, root: &str) -> bool {
        is_under(path, root)
    }

    /// The index another process wrote (round 190hd: the Browser's indexer process): its folder trees replace these
    /// where it walked them to the end (folders it found gone are dropped), the rest of its folders come in where
    /// this index has no complete tree of its own; trees only this index walked to the end stay as they are.
    pub fn adopt(&mut self, newer: &Index) {
        self.folders.retain(|path, _| !(newer.is_complete(path) && !newer.folders.contains_key(path)));
        let taken: Vec<&String> =
            newer.folders.keys().filter(|p| newer.is_complete(p) || !self.is_complete(p)).collect();
        for path in taken {
            let source = &newer.folders[path];
            let entry = self.folders.entry(path.clone()).or_default();
            let (listed_in, seen_in) = (entry.listed_in, entry.seen_in); // (this index's own rebuild marks)
            *entry = source.clone();
            entry.listed_in = listed_in;
            entry.seen_in = seen_in;
        }
        self.complete.extend(newer.complete.iter().cloned());
        self.generation += 1;
    }

    /// Text form for the index file: one "D\t<time>\t<folder>" line per folder followed by "F\t<name>" / "S\t<name>";
    /// "R\t<folder>" lines name the complete trees.
    pub fn to_text(&self) -> String {
        let mut out = String::from("LYNX browser index 1\n");
        for r in &self.complete {
            out.push_str(&format!("R\t{r}\n"));
        }
        for (path, folder) in &self.folders {
            out.push_str(&format!("D\t{}\t{}\n", folder.time, path));
            for f in &folder.files {
                out.push_str(&format!("F\t{f}\n"));
            }
            for s in &folder.subfolders {
                out.push_str(&format!("S\t{s}\n"));
            }
        }
        out
    }

    pub fn from_text(&mut self, text: &str) -> bool {
        self.clear();
        self.generation += 1;
        let mut lines = text.lines();
        if lines.next() != Some("LYNX browser index 1") {
            return false;
        }
        let mut current: Option<String> = None;
        for line in lines {
            let line = line.strip_suffix('\r').unwrap_or(line);
            if line.len() < 2 || line.as_bytes()[1] != b'\t' {
                continue;
            }
            let kind = line.as_bytes()[0];
            let rest = &line[2..];
            match kind {
                b'D' => {
                    let Some(tab) = rest.find('\t') else {
                        current = None;
                        continue;
                    };
                    let path = rest[tab + 1..].to_string();
                    let time = rest[..tab].parse::<i64>().unwrap_or(0);
                    let entry = self.folders.entry(path.clone()).or_default();
                    entry.time = time;
                    current = Some(path);
                }
                b'R' => {
                    self.complete.insert(rest.to_string());
                }
                b'F' => {
                    if let Some(path) = &current {
                        self.folders.get_mut(path).unwrap().files.push(rest.to_string());
                    }
                }
                b'S' => {
                    if let Some(path) = &current {
                        self.folders.get_mut(path).unwrap().subfolders.push(rest.to_string());
                    }
                }
                _ => {}
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::rc::Rc;

    fn ok(s: &[u8]) -> bool {
        is_well_formed_utf8(s)
    }

    #[test]
    fn utf8_validation_matches_what_nsstring_accepts() {
        assert!(ok(b""));
        assert!(ok(b"kick.wav"));
        assert!(ok("Café.wav".as_bytes())); // precomposed é
        assert!(ok("Cafe\u{301}.wav".as_bytes())); // e + combining acute (NFD)
        assert!(ok("€ 808".as_bytes()));
        assert!(ok("🎹 keys".as_bytes())); // 4 bytes
        assert!(ok("\u{ffff}".as_bytes())); // U+FFFF, last 3-byte code point
        assert!(ok("\u{10ffff}".as_bytes())); // U+10FFFF, the last code point
        assert!(ok("\u{d7ff}".as_bytes())); // just below the surrogates
        assert!(!ok(b"\xff bad.wav")); // never valid in UTF-8
        assert!(!ok(b"caf\xe9.wav")); // Latin-1 é
        assert!(!ok(b"\xc0\xaf")); // overlong '/'
        assert!(!ok(b"\xc1\xbf"));
        assert!(!ok(b"\xe0\x80\xaf")); // overlong 3-byte
        assert!(!ok(b"\xf0\x80\x80\xaf")); // overlong 4-byte
        assert!(!ok(b"\xed\xa0\x80")); // U+D800 (a lone surrogate)
        assert!(!ok(b"\xed\xbf\xbf")); // U+DFFF
        assert!(!ok(b"\xf4\x90\x80\x80")); // past U+10FFFF
        assert!(!ok(b"\xf5\x80\x80\x80"));
        assert!(!ok(b"\xe2\x82")); // cut short
        assert!(!ok(b"\x80")); // a lone continuation byte
        assert!(!ok(b"ab\xc3")); // cut short at the end
        assert!(!ok(b"a\0b")); // NUL
    }

    #[test]
    fn is_under_respects_separators() {
        assert!(is_under("/a/b", "/a"));
        assert!(is_under("/a", "/a"));
        assert!(!is_under("/ab", "/a"));
        assert!(is_under("C:\\a", "C:\\"));
        assert!(!is_under("", "/a"));
        assert!(!is_under("/a", ""));
    }

    fn fake_fs(folders: Rc<RefCell<HashMap<String, FolderListing>>>) -> FileSystem {
        let times = folders.clone();
        let lists = folders.clone();
        FileSystem {
            folder_time: Some(Box::new(move |path: &str| times.borrow().get(path).map(|f| f.time).unwrap_or(-1))),
            list: Some(Box::new(move |path: &str| lists.borrow().get(path).cloned().unwrap_or_default())),
            separator: '/',
        }
    }

    #[test]
    fn refresh_finds_and_filters() {
        let mut data = HashMap::new();
        data.insert(
            "/music".to_string(),
            FolderListing {
                exists: true,
                time: 1,
                files: vec!["kick.wav".into(), "note.txt".into()],
                subfolders: vec!["hats".into()],
            },
        );
        data.insert(
            "/music/hats".to_string(),
            FolderListing { exists: true, time: 2, files: vec!["open hat.wav".into()], subfolders: vec![] },
        );
        let data = Rc::new(RefCell::new(data));
        let fs = fake_fs(data.clone());
        let mut index = Index::default();
        assert_eq!(index.refresh("/music", &fs, None, None, 0), 2);
        assert_eq!(index.folder_count(), 2);
        assert_eq!(index.file_count(), 3);

        let roots = vec!["/music".to_string()];
        let (found, truncated) = index.find("wav", &roots, 10);
        assert_eq!(found, vec!["/music/kick.wav", "/music/hats/open hat.wav"]);
        assert!(!truncated);
        let (found, truncated) = index.find("wav", &roots, 1);
        assert_eq!(found.len(), 1);
        assert!(truncated);

        // a cached walk: nothing dirty, nothing listed again
        assert_eq!(index.refresh("/music", &fs, None, None, 0), 0);

        // a file gone from a listed folder: dirty, and the folder's listing replaces the old one
        data.borrow_mut().get_mut("/music").unwrap().files = vec!["snare.wav".into()];
        data.borrow_mut().get_mut("/music").unwrap().time = 3;
        assert_eq!(index.refresh("/music", &fs, None, None, 0), 1);
        assert_eq!(index.find("kick", &roots, 10).0, Vec::<String>::new());

        // folder matches: /music holds a wav below it, /music/hats directly
        let matches = index.folder_matches(&|name: &str| name.ends_with(".wav"));
        assert_eq!(matches.of("/music"), Contents::Some);
        assert_eq!(matches.of("/music/hats"), Contents::Some);
        index.mark_complete("/music");
        let matches = index.folder_matches(&|name: &str| name.ends_with(".wav"));
        assert_eq!(matches.of("/music"), Contents::Some);
    }

    #[test]
    fn folder_matches_and_text_edges() {
        // Some wins when a folder is in both sets
        let mut fm = FolderMatches::default();
        assert_eq!(fm.of("/x"), Contents::Unknown);
        fm.none.insert("/x".into());
        assert_eq!(fm.of("/x"), Contents::None);
        fm.some.insert("/x".into());
        assert_eq!(fm.of("/x"), Contents::Some);

        let mut index = Index::default();
        let text = "LYNX browser index 1\r\n\
            D\t5\t/a\r\n\
            F\tx.wav\r\n\
            S\tb\r\n\
            D\t6\t/a/b\r\n\
            F\ty.txt\r\n\
            D\t7\t/a/c\r\n\
            R\t/a\r\n";
        assert!(index.from_text(text));
        let m = index.folder_matches(&|n: &str| n.ends_with(".wav"));
        assert_eq!((m.of("/a"), m.of("/a/b"), m.of("/a/c"), m.of("/other")), (Contents::Some, Contents::None, Contents::None, Contents::Unknown));
        let m = index.folder_matches(&|n: &str| n.ends_with(".txt"));
        assert_eq!((m.of("/a"), m.of("/a/b")), (Contents::Some, Contents::Some));

        // a bad header clears and fails; odd lines are ignored or end the current folder
        assert!(!index.from_text("nope"));
        assert_eq!(index.folder_count(), 0);
        let text = "LYNX browser index 1\n\
            D\t5\t/x\n\
            F\ta.wav\n\
            S\tsub\n\
            bad line\n\
            F\tbefore\n\
            D\tno-tab\n\
            F\tafter\n\
            D\tnotanumber\t/y\n\
            F\tb.wav\n\
            Q\tignored\n\
            R\t/x\n";
        assert!(index.from_text(text));
        assert_eq!(index.folders.get("/x").unwrap().time, 5);
        assert_eq!(index.folders.get("/x").unwrap().files, vec!["a.wav".to_string(), "before".to_string()]);
        assert_eq!(index.folders.get("/x").unwrap().subfolders, vec!["sub".to_string()]);
        assert_eq!(index.folders.get("/y").unwrap().time, 0);
        assert_eq!(index.folders.get("/y").unwrap().files, vec!["b.wav".to_string()]);
        assert!(index.is_complete("/x"));
        let out = index.to_text();
        assert!(out.starts_with("LYNX browser index 1\nR\t/x\n"));
    }

    #[test]
    fn adopt_find_limits_and_sweep() {
        let mut older = Index::default();
        assert!(older.from_text("LYNX browser index 1\nR\t/a\nD\t1\t/a\nF\ta.wav\nD\t1\t/a/gone\nD\t1\t/keep\nF\tk.wav\n"));
        let mut newer = Index::default();
        assert!(newer.from_text("LYNX browser index 1\nR\t/a\nD\t2\t/a\nF\tnew.wav\nD\t2\t/new\nF\tn.wav\n"));
        older.adopt(&newer);
        assert_eq!(older.folders.get("/a").unwrap().files, vec!["new.wav".to_string()]);
        assert!(!older.contains("/a/gone")); // the newer tree is complete and lost it
        assert!(older.contains("/new")); // the newer index had no complete tree here
        assert!(older.contains("/keep")); // this index's own complete tree stays
        assert!(older.is_complete("/a/b"));

        // find: no roots, no query hits, and max 0
        assert!(older.find("wav", &[], 10).0.is_empty());
        assert_eq!(older.find("zzz", &["/a".to_string()], 10), (Vec::<String>::new(), false));
        assert_eq!(older.find("wav", &["/a".to_string()], 0), (Vec::<String>::new(), true));
        let (found, truncated) = older.find("wav", &["/a".to_string()], 10);
        assert_eq!(found, vec!["/a/new.wav".to_string()]);
        assert!(!truncated);

        // a rebuild mark: only folders reached since it stay
        let mark = older.begin_rebuild();
        older.folders.get_mut("/keep").unwrap().seen_in = mark;
        older.sweep(mark);
        assert_eq!(older.folder_count(), 1);
        assert!(older.contains("/keep"));
        assert!(!older.is_complete("/a")); // the complete root is gone with its folder
    }

    #[test]
    fn text_round_trip_and_sweep() {
        let mut index = Index::default();
        index.folders.insert(
            "/a".into(),
            Folder { time: 7, files: vec!["x.wav".into()], subfolders: vec!["b".into()], ..Folder::default() },
        );
        index.folders.insert("/a/b".into(), Folder { time: 8, files: vec![], subfolders: vec![], ..Folder::default() });
        index.mark_complete("/a");
        let text = index.to_text();
        let mut back = Index::default();
        assert!(back.from_text(&text));
        assert_eq!(back.to_text(), text);
        assert!(back.is_complete("/a/b"));
        assert!(!Index::default().from_text("nope"));

        let mark = back.begin_rebuild();
        back.sweep(mark);
        assert_eq!(back.folder_count(), 0);
        assert!(!back.is_complete("/a"));
    }

    #[cfg(unix)]
    #[test]
    fn pr44_listing_skips_names_nsstring_rejects_and_keeps_the_rest() {
        use std::ffi::OsString;
        use std::os::unix::ffi::OsStringExt;
        use std::os::unix::fs::{symlink, PermissionsExt};
        use std::sync::atomic::{AtomicI32, Ordering};
        use std::thread;
        use std::time::{SystemTime, UNIX_EPOCH};

        fn make_file(path: &std::path::Path) -> bool {
            std::fs::write(path, b"").is_ok()
        }

        let uniq = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("lynx_pr44_{}_{}", std::process::id(), uniq));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir(&dir).unwrap();

        let good: Vec<OsString> = vec![
            OsString::from("kick.wav"),
            OsString::from(".hidden.wav"),
            OsString::from_vec(b"Cafe\xCC\x81.wav".to_vec()),
            OsString::from_vec(b"Caf\xC3\xA9 2.wav".to_vec()),
            OsString::from_vec(b"\xF0\x9F\x8E\xB9 keys.mid".to_vec()),
            OsString::from("sub folder"),
            OsString::from("link to kick.wav"),
            OsString::from("link to sub"),
            OsString::from("broken link.wav"),
        ];
        let bad: Vec<OsString> = vec![
            OsString::from_vec(b"\xFF bad.wav".to_vec()),
            OsString::from_vec(b"caf\xE9.wav".to_vec()),
            OsString::from_vec(b"\xC0\xAF overlong.wav".to_vec()),
            OsString::from_vec(b"\xED\xA0\x80 surrogate.wav".to_vec()),
            OsString::from_vec(b"\xF4\x90\x80\x80 past.wav".to_vec()),
            OsString::from_vec(b"cut \xE2\x82.wav".to_vec()),
            OsString::from_vec(b"bad folder \xFE".to_vec()),
        ];

        assert!(make_file(&dir.join("kick.wav")));
        assert!(make_file(&dir.join(".hidden.wav")));
        assert!(make_file(&dir.join(OsString::from_vec(b"Cafe\xCC\x81.wav".to_vec()))));
        assert!(make_file(&dir.join(OsString::from_vec(b"Caf\xC3\xA9 2.wav".to_vec()))));
        assert!(make_file(&dir.join(OsString::from_vec(b"\xF0\x9F\x8E\xB9 keys.mid".to_vec()))));
        std::fs::create_dir(dir.join("sub folder")).unwrap();
        symlink("kick.wav", dir.join("link to kick.wav")).unwrap();
        symlink("sub folder", dir.join("link to sub")).unwrap();
        symlink("nowhere.wav", dir.join("broken link.wav")).unwrap();

        // Linux file systems take every odd name; APFS/HFS+ refuse non-UTF8 with EILSEQ.
        let mut made = 0i32;
        let mut refused_other = 0i32;
        for b in &bad {
            let p = dir.join(b);
            let is_dir = b.as_encoded_bytes().starts_with(b"bad folder");
            let res = if is_dir { std::fs::create_dir(&p) } else { std::fs::write(&p, b"") };
            match res {
                Ok(()) => made += 1,
                Err(e) => {
                    #[cfg(target_os = "linux")]
                    const EILSEQ: i32 = 84;
                    #[cfg(target_os = "macos")]
                    const EILSEQ: i32 = 92;
                    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
                    const EILSEQ: i32 = -1;
                    if e.raw_os_error() == Some(EILSEQ) { /* fs refused non-UTF8 name */ }
                    else { refused_other += 1; }
                }
            }
        }
        assert_eq!(refused_other, 0);
        #[cfg(target_os = "linux")]
        assert_eq!(made, bad.len() as i32);

        let mut opened = false;
        let mut skipped = -1;
        let mut names = list_folder_names(dir.to_str().unwrap(), Some(&mut opened), Some(&mut skipped));
        names.sort();
        let mut want: Vec<String> = good
            .iter()
            .map(|n| String::from_utf8_lossy(n.as_encoded_bytes()).into_owned())
            .collect();
        want.sort();
        assert!(opened);
        assert_eq!(skipped, made);
        assert_eq!(names, want); // no ".", "..", nothing invalid; the NFD name kept byte for byte
        for n in &names {
            assert!(is_well_formed_utf8(n.as_bytes()));
        }

        // a trailing separator is fine too
        let trailing = format!("{}/", dir.to_string_lossy());
        assert_eq!(list_folder_names(&trailing, None, None).len(), good.len());
        // an empty folder
        let mut opened2 = false;
        let mut skipped2 = -1;
        let empty = list_folder_names(dir.join("sub folder").to_str().unwrap(), Some(&mut opened2), Some(&mut skipped2));
        assert!(empty.is_empty() && opened2 && skipped2 == 0);
        // a missing folder, a file
        let mut opened3 = false;
        assert!(list_folder_names(dir.join("missing").to_str().unwrap(), Some(&mut opened3), None).is_empty() && !opened3);
        let mut opened4 = false;
        assert!(list_folder_names(dir.join("kick.wav").to_str().unwrap(), Some(&mut opened4), None).is_empty() && !opened4);

        // a folder that can't be read (no permission): empty, not opened, no crash
        let locked = dir.join("locked");
        std::fs::create_dir(&locked).unwrap();
        make_file(&locked.join("inside.wav"));
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
        unsafe extern "C" { fn geteuid() -> u32; }
        if unsafe { geteuid() } != 0 {
            let mut opened5 = false;
            assert!(list_folder_names(locked.to_str().unwrap(), Some(&mut opened5), None).is_empty() && !opened5);
        }
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();

        // the background search lists from its own thread while the Browser opens folders: four threads at once
        let mut threads = Vec::new();
        let same = std::sync::Arc::new(AtomicI32::new(0));
        let dir_s = dir.to_string_lossy().into_owned();
        for _ in 0..4 {
            let dir_s = dir_s.clone();
            let want = want.clone();
            let same = same.clone();
            threads.push(thread::spawn(move || {
                for _ in 0..50 {
                    let mut sk = 0i32;
                    let mut got = list_folder_names(&dir_s, None, Some(&mut sk));
                    got.sort();
                    got.retain(|n| n != "locked");
                    if got == want && sk == made {
                        same.fetch_add(1, Ordering::Relaxed);
                    }
                }
            }));
        }
        for t in threads {
            t.join().unwrap();
        }
        assert_eq!(same.load(Ordering::Relaxed), 200);

        let _ = std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

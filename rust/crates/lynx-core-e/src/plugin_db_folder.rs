//! The Plugin database as a folder on disk. Port of `core/PluginDbFolder.{h,cpp}` (round 190ba,
//! issue #104): the entry-file naming and text format, plus the tree half (`refresh`, `apply`,
//! `entry_file`, `group_folder`).
//!
//! The user-folder model is [`lynx_plugin_d::plugin_folders::Folders`] (the C++ header says
//! `plugincatalog`; the Rust split put it in `lynx-plugin-d`). All disk access goes through the
//! [`FileSystem`] trait: [`StdFileSystem`] is the real one and [`MemoryFileSystem`] is a fake for
//! tests. The C++ writes `Installed` on a thread of its own (`installedLater`, round 190go);
//! [`refresh`] writes it synchronously here, which gives the same final tree.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use lynx_plugin_d::plugin_folders::{clean_folder, parent_folder, Folders, LYNX_CATEGORY};

pub const ENTRY_EXTENSION: &str = ".lynxplugin";
pub const INDEX_FILE: &str = "database.index";

// A name as a file / folder name on every system.
pub fn safe_file_name(name: &str) -> String {
    let mut out: Vec<u8> = Vec::with_capacity(name.len());
    for &c in name.as_bytes() {
        let u = c as u32;
        let bad = u < 32 || u == 127 || matches!(c, b'\\' | b'/' | b':' | b'*' | b'?' | b'"' | b'<' | b'>' | b'|');
        out.push(if bad { b'_' } else { c });
    }
    while out.first() == Some(&b' ') {
        out.remove(0);
    }
    if out.len() > 120 {
        let mut cut = 120usize;
        while cut > 0 && (out[cut] & 0xc0) == 0x80 {
            // (not inside a UTF-8 character)
            cut -= 1;
        }
        out.truncate(cut);
    }
    while out.last().is_some_and(|&c| c == b' ' || c == b'.') {
        out.pop();
    }
    if out.is_empty() {
        return "Plugin".to_string();
    }
    let mut out = String::from_utf8(out).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned());
    let mut device = out.split('.').next().unwrap_or("").to_lowercase();
    while device.ends_with(' ') {
        device.pop();
    }
    let numbered = device.len() == 4
        && (device.starts_with("com") || device.starts_with("lpt"))
        && device.as_bytes()[3].is_ascii_digit();
    if matches!(device.as_str(), "con" | "prn" | "aux" | "nul") || numbered {
        out.insert(0, '_');
    }
    out
}

pub fn kind_folder(root: &str, instruments: bool) -> String {
    format!("{root}/{}", if instruments { "Generators" } else { "Effects" })
}

pub fn folder_on_disk(root: &str, instruments: bool, user_folder: &str) -> String {
    let mut out = kind_folder(root, instruments);
    for part in user_folder.split('/') {
        if !part.is_empty() {
            out.push('/');
            out.push_str(&safe_file_name(part));
        }
    }
    out
}

// One entry file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    pub key: String,
    pub name: String,
    pub format: String,
    pub file: String,
    pub shown: String,
    pub instrument: bool,
}

pub fn format_entry(entry: &Entry) -> String {
    let line = |value: &str| format!("{}\n", value.replace(['\r', '\n'], " "));
    let mut out = String::from("LYNX plugin 1\n");
    out.push_str(&format!("key={}", line(&entry.key)));
    out.push_str(&format!("name={}", line(&entry.name)));
    out.push_str(&format!("format={}", line(&entry.format)));
    out.push_str(&format!("kind={}\n", if entry.instrument { "generator" } else { "effect" }));
    out.push_str(&format!("file={}", line(&entry.file)));
    if !entry.shown.is_empty() {
        out.push_str(&format!("shown={}", line(&entry.shown)));
    }
    out
}

pub fn parse_entry(text: &str, entry: &mut Entry) -> bool {
    *entry = Entry::default();
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut lines = text.lines();
    match lines.next() {
        Some(line) if line.starts_with("LYNX plugin") => {}
        _ => return false,
    }
    for line in lines {
        let line = line.strip_suffix('\r').unwrap_or(line);
        let Some(eq) = line.find('=') else { continue };
        let (tag, value) = (&line[..eq], &line[eq + 1..]);
        match tag {
            "key" => entry.key = value.to_string(),
            "name" => entry.name = value.to_string(),
            "format" => entry.format = value.to_string(),
            "file" => entry.file = value.to_string(),
            "shown" => entry.shown = value.to_string(),
            "kind" => entry.instrument = value == "generator",
            _ => {}
        }
    }
    !entry.key.is_empty()
}

// ---------------------------------------------------------------------------------------------------------------
// The filesystem
// ---------------------------------------------------------------------------------------------------------------

/// One name in a directory listing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirEntry {
    pub path: PathBuf,
    pub is_dir: bool,
}

/// Every disk access of the plugin database goes through this trait, so the tree can be tested on a fake as well as
/// on the real filesystem. Paths are ordinary [`Path`]s; implementations decide what an error means.
///
/// `write` creates missing parent folders, and `remove` removes a file or an empty folder (like the C++'s
/// `std::filesystem::remove`).
pub trait FileSystem {
    fn exists(&self, path: &Path) -> bool;
    fn is_dir(&self, path: &Path) -> bool;
    fn read_dir(&self, path: &Path) -> io::Result<Vec<DirEntry>>;
    /// Text of a file (lossy UTF-8: entry files are UTF-8, anything else is ignored by the parser).
    fn read(&self, path: &Path) -> io::Result<String>;
    fn write(&self, path: &Path, text: &str) -> io::Result<()>;
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()>;
    /// `create_dir_all`.
    fn create_dir(&self, path: &Path) -> io::Result<()>;
    fn remove(&self, path: &Path) -> io::Result<()>;
}

/// The real filesystem.
#[derive(Clone, Copy, Debug, Default)]
pub struct StdFileSystem;

impl FileSystem for StdFileSystem {
    fn exists(&self, path: &Path) -> bool {
        path.exists()
    }

    fn is_dir(&self, path: &Path) -> bool {
        path.is_dir()
    }

    fn read_dir(&self, path: &Path) -> io::Result<Vec<DirEntry>> {
        let mut out = Vec::new();
        for entry in std::fs::read_dir(path)? {
            let entry = entry?;
            // file_type does not follow symlinks, like the C++ recursive iterator
            let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
            out.push(DirEntry { path: entry.path(), is_dir });
        }
        out.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(out)
    }

    fn read(&self, path: &Path) -> io::Result<String> {
        std::fs::read(path).map(|b| String::from_utf8_lossy(&b).into_owned())
    }

    fn write(&self, path: &Path, text: &str) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, text)
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        std::fs::rename(from, to)
    }

    fn create_dir(&self, path: &Path) -> io::Result<()> {
        std::fs::create_dir_all(path)
    }

    fn remove(&self, path: &Path) -> io::Result<()> {
        if path.is_dir() {
            std::fs::remove_dir(path)
        } else {
            std::fs::remove_file(path)
        }
    }
}

#[derive(Clone, Debug)]
enum Node {
    Dir,
    File(String),
}

/// An in-memory filesystem for tests: files as text, folders made on demand.
#[derive(Default)]
pub struct MemoryFileSystem {
    nodes: Mutex<BTreeMap<PathBuf, Node>>,
}

impl MemoryFileSystem {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert_dir(&self, path: impl AsRef<Path>) {
        self.create_dir(path.as_ref()).unwrap();
    }

    pub fn insert_file(&self, path: impl AsRef<Path>, text: impl Into<String>) {
        self.write(path.as_ref(), &text.into()).unwrap();
    }

    pub fn file_text(&self, path: impl AsRef<Path>) -> Option<String> {
        match self.nodes.lock().unwrap().get(&normalize(path.as_ref())) {
            Some(Node::File(text)) => Some(text.clone()),
            _ => None,
        }
    }

    /// Every path in the fake (files and folders), in order.
    pub fn paths(&self) -> Vec<PathBuf> {
        self.nodes.lock().unwrap().keys().cloned().collect()
    }
}

fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

impl FileSystem for MemoryFileSystem {
    fn exists(&self, path: &Path) -> bool {
        self.nodes.lock().unwrap().contains_key(&normalize(path))
    }

    fn is_dir(&self, path: &Path) -> bool {
        matches!(self.nodes.lock().unwrap().get(&normalize(path)), Some(Node::Dir))
    }

    fn read_dir(&self, path: &Path) -> io::Result<Vec<DirEntry>> {
        let path = normalize(path);
        let nodes = self.nodes.lock().unwrap();
        if !matches!(nodes.get(&path), Some(Node::Dir)) {
            return Err(io::Error::new(io::ErrorKind::NotFound, "not a folder"));
        }
        Ok(nodes
            .iter()
            .filter(|(p, _)| p.parent() == Some(path.as_path()))
            .map(|(p, node)| DirEntry { path: p.clone(), is_dir: matches!(node, Node::Dir) })
            .collect())
    }

    fn read(&self, path: &Path) -> io::Result<String> {
        match self.nodes.lock().unwrap().get(&normalize(path)) {
            Some(Node::File(text)) => Ok(text.clone()),
            Some(Node::Dir) => Err(io::Error::new(io::ErrorKind::IsADirectory, "is a folder")),
            None => Err(io::Error::new(io::ErrorKind::NotFound, "not found")),
        }
    }

    fn write(&self, path: &Path, text: &str) -> io::Result<()> {
        let path = normalize(path);
        if let Some(parent) = path.parent() {
            self.create_dir(parent)?;
        }
        self.nodes.lock().unwrap().insert(path, Node::File(text.to_owned()));
        Ok(())
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        let from = normalize(from);
        let to = normalize(to);
        let mut nodes = self.nodes.lock().unwrap();
        let Some(node) = nodes.remove(&from) else {
            return Err(io::Error::new(io::ErrorKind::NotFound, "not found"));
        };
        if from == to {
            nodes.insert(from, node);
            return Ok(());
        }
        if to.starts_with(&from) || !matches!(to.parent().and_then(|p| nodes.get(p)), Some(Node::Dir)) {
            nodes.insert(from, node);
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "bad destination"));
        }
        match (nodes.get(&to), &node) {
            (Some(Node::File(_)), _) => {
                nodes.remove(&to);
            }
            (Some(Node::Dir), Node::Dir) => {}
            (Some(_), _) => {
                nodes.insert(from, node);
                return Err(io::Error::new(io::ErrorKind::AlreadyExists, "destination is a folder"));
            }
            (None, _) => {}
        }
        if matches!(node, Node::Dir) {
            let moved: Vec<(PathBuf, Node)> = nodes
                .iter()
                .filter(|(p, _)| p.starts_with(&from))
                .map(|(p, n)| (to.join(p.strip_prefix(&from).unwrap()), n.clone()))
                .collect();
            let keys: Vec<PathBuf> = nodes.keys().filter(|p| p.starts_with(&from)).cloned().collect();
            for key in keys {
                nodes.remove(&key);
            }
            nodes.insert(to.clone(), Node::Dir);
            for (path, n) in moved {
                nodes.insert(path, n);
            }
        } else {
            nodes.insert(to, node);
        }
        Ok(())
    }

    fn create_dir(&self, path: &Path) -> io::Result<()> {
        let path = normalize(path);
        let mut nodes = self.nodes.lock().unwrap();
        let mut current = PathBuf::new();
        for component in path.components() {
            current.push(component.as_os_str());
            match nodes.get(&current) {
                Some(Node::File(_)) => {
                    return Err(io::Error::new(io::ErrorKind::AlreadyExists, "a file is in the way"));
                }
                Some(Node::Dir) => {}
                None => {
                    nodes.insert(current.clone(), Node::Dir);
                }
            }
        }
        Ok(())
    }

    fn remove(&self, path: &Path) -> io::Result<()> {
        let path = normalize(path);
        let mut nodes = self.nodes.lock().unwrap();
        match nodes.get(&path) {
            Some(Node::File(_)) => {
                nodes.remove(&path);
                Ok(())
            }
            Some(Node::Dir) => {
                if nodes.keys().any(|p| p != &path && p.starts_with(&path)) {
                    return Err(io::Error::new(io::ErrorKind::DirectoryNotEmpty, "folder is not empty"));
                }
                nodes.remove(&path);
                Ok(())
            }
            None => Err(io::Error::new(io::ErrorKind::NotFound, "not found")),
        }
    }
}

fn path_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn is_file(fs: &dyn FileSystem, path: &Path) -> bool {
    fs.exists(path) && !fs.is_dir(path)
}

fn kind_folder_path(root: &Path, instruments: bool) -> PathBuf {
    root.join(if instruments { "Generators" } else { "Effects" })
}

fn folder_path(base: &Path, user_folder: &str) -> PathBuf {
    let mut out = base.to_path_buf();
    for part in user_folder.split('/').filter(|p| !p.is_empty()) {
        out.push(safe_file_name(part));
    }
    out
}

// ---------------------------------------------------------------------------------------------------------------
// The tree
// ---------------------------------------------------------------------------------------------------------------

/// One plugin LYNX has.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plugin {
    /// what it is stored under
    pub key: String,
    /// its own name (stable: English for the built-in ones)
    pub name: String,
    /// "LYNX", "FL engines", "VFX", "VST3", "CLAP"... (the Installed sub-folder)
    pub format: String,
    pub instrument: bool,
    pub builtin: bool,
    /// built-in: its folder until the user moves it
    pub default_folder: String,
}

/// What the rest of LYNX reads: the user's folders and the names the user gave.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub folders: Folders,
    pub names: BTreeMap<String, String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// the folder could be read / made
    pub ok: bool,
    /// the tree was made from `state` (first run)
    pub migrated: bool,
    pub created: i32,
    pub moved: i32,
    pub renamed: i32,
    pub removed: i32,
    pub folders_made: i32,
    pub folders_removed: i32,
}

// session memory, like the C++ function-local statics
fn last_dirs() -> &'static Mutex<BTreeMap<PathBuf, BTreeSet<String>>> {
    static DIRS: OnceLock<Mutex<BTreeMap<PathBuf, BTreeSet<String>>>> = OnceLock::new();
    DIRS.get_or_init(Default::default)
}

fn installed_signature() -> &'static Mutex<BTreeMap<PathBuf, String>> {
    static SIG: OnceLock<Mutex<BTreeMap<PathBuf, String>>> = OnceLock::new();
    SIG.get_or_init(Default::default)
}

fn installed_mutex() -> &'static Mutex<()> {
    static M: OnceLock<Mutex<()>> = OnceLock::new();
    M.get_or_init(|| Mutex::new(()))
}

/// Waits until `Installed` writes started by [`refresh`] are done. This port writes synchronously, so there is never
/// a write in flight; the call stays for callers written against the C++ contract.
pub fn finish_installed_writes() {}

/// Forgets what this process remembers of `root`, as a new start of LYNX would.
pub fn forget_session(root: &Path) {
    finish_installed_writes();
    last_dirs().lock().unwrap().remove(root);
    let _guard = installed_mutex().lock().unwrap();
    installed_signature().lock().unwrap().remove(root);
}

fn is_entry_file(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| format!(".{}", e.to_string_lossy()).to_ascii_lowercase() == ENTRY_EXTENSION)
}

fn read_entry(fs: &dyn FileSystem, path: &Path, entry: &mut Entry) -> bool {
    let Ok(text) = fs.read(path) else {
        *entry = Entry::default();
        return false;
    };
    text.len() < 65536 && parse_entry(&text, entry)
}

#[derive(Clone, Debug)]
struct Found {
    path: PathBuf,
    folder: String,
    stem: String,
    entry: Entry,
}

impl Found {
    /// The name it shows: the file's when it was renamed in the file manager, else the one given in LYNX.
    fn shown_name(&self) -> String {
        if self.stem == self.entry.file { self.entry.shown.clone() } else { self.stem.clone() }
    }
}

#[derive(Default)]
struct Tree {
    entries: BTreeMap<String, Found>,
    dirs: BTreeSet<String>,
}

fn walk(fs: &dyn FileSystem, base: &Path, dir: &Path, tree: &mut Tree, files: &mut Vec<(String, PathBuf)>) {
    let Ok(entries) = fs.read_dir(dir) else {
        return;
    };
    for entry in entries {
        let Ok(rel) = entry.path.strip_prefix(base) else {
            continue;
        };
        let rel = rel.to_string_lossy().replace('\\', "/");
        if entry.is_dir {
            let folder = clean_folder(&rel);
            if !folder.is_empty() {
                tree.dirs.insert(folder);
            }
            walk(fs, base, &entry.path, tree, files);
        } else if is_entry_file(&entry.path) {
            files.push((rel, entry.path));
        }
    }
}

fn read_kind(fs: &dyn FileSystem, root: &Path, instruments: bool) -> Tree {
    let mut tree = Tree::default();
    let base = kind_folder_path(root, instruments);
    let mut files = Vec::new();
    walk(fs, &base, &base, &mut tree, &mut files);
    files.sort_by(|a, b| a.0.cmp(&b.0));
    for (rel, path) in files {
        let mut entry = Entry::default();
        if !read_entry(fs, &path, &mut entry) || entry.instrument != instruments {
            continue;
        }
        let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let folder = rel.rfind('/').map_or(String::new(), |slash| clean_folder(&rel[..slash]));
        let found = Found { path, folder, stem, entry: entry.clone() };
        tree.entries.entry(entry.key).or_insert(found);
    }
    tree
}

fn load_index(fs: &dyn FileSystem, root: &Path) -> (BTreeSet<String>, bool) {
    let file = root.join(INDEX_FILE);
    let exists = is_file(fs, &file);
    let mut seen = BTreeSet::new();
    if exists {
        if let Ok(text) = fs.read(&file) {
            for line in text.lines() {
                let line = line.strip_suffix('\r').unwrap_or(line);
                if let Some(key) = line.strip_prefix("seen\t") {
                    if !key.is_empty() {
                        seen.insert(key.to_owned());
                    }
                }
            }
        }
    }
    (seen, exists)
}

fn save_index(fs: &dyn FileSystem, root: &Path, seen: &BTreeSet<String>) {
    let mut text = String::from("LYNX plugin database 1\n");
    for key in seen {
        if !key.contains(['\r', '\n']) {
            text.push_str(&format!("seen\t{key}\n"));
        }
    }
    let file = root.join(INDEX_FILE);
    if !is_file(fs, &file) || fs.read(&file).ok().as_deref() != Some(text.as_str()) {
        let _ = fs.write(&file, &text);
    }
}

fn entry_of(p: &Plugin, stem: &str, shown: &str) -> Entry {
    Entry { key: p.key.clone(), name: p.name.clone(), format: p.format.clone(), file: stem.to_owned(), shown: shown.to_owned(), instrument: p.instrument }
}

fn free_stem(fs: &dyn FileSystem, dir: &Path, stem: &str, format: &str) -> String {
    let taken = |s: &str| fs.exists(&dir.join(format!("{s}{ENTRY_EXTENSION}")));
    if !taken(stem) {
        return stem.to_owned();
    }
    if !format.is_empty() {
        let with_format = safe_file_name(&format!("{stem} ({format})"));
        if !taken(&with_format) {
            return with_format;
        }
    }
    for n in 2..1000 {
        let numbered = safe_file_name(&format!("{stem} ({n})"));
        if !taken(&numbered) {
            return numbered;
        }
    }
    stem.to_owned()
}

fn create_entry(fs: &dyn FileSystem, root: &Path, p: &Plugin, folder: &str, shown: &str) -> bool {
    let dir = folder_path(&kind_folder_path(root, p.instrument), folder);
    let _ = fs.create_dir(&dir);
    let stem = free_stem(fs, &dir, &safe_file_name(if shown.is_empty() { &p.name } else { shown }), &p.format);
    fs.write(&dir.join(format!("{stem}{ENTRY_EXTENSION}")), &format_entry(&entry_of(p, &stem, shown))).is_ok()
}

fn default_folders(plugins: &[Plugin], instruments: bool) -> BTreeSet<String> {
    plugins
        .iter()
        .filter(|p| p.builtin && p.instrument == instruments && !p.default_folder.is_empty())
        .map(|p| p.default_folder.clone())
        .collect()
}

fn signature_hash(signature: &str) -> String {
    let mut h: u64 = 1469598103934665603;
    for c in signature.bytes() {
        h = (h ^ c as u64).wrapping_mul(1099511628211);
    }
    format!("{h:016x}")
}

/// `Installed/Effects|Generators/<format>/`: one entry per plugin, as the list says now.
fn write_installed(fs: &dyn FileSystem, root: &Path, plugins: &[Plugin]) {
    let mut signature = String::new();
    for p in plugins {
        signature.push_str(&format!("{}\t{}\t{}\t{}\n", p.key, p.name, p.format, if p.instrument { "g" } else { "f" }));
    }
    let installed = root.join("Installed");
    if installed_signature().lock().unwrap().get(root).is_some_and(|s| *s == signature) && fs.is_dir(&installed) {
        return;
    }
    let mut sorted = plugins.to_vec();
    sorted.sort_by(|a, b| a.key.cmp(&b.key));
    let mut files: Vec<(PathBuf, String)> = Vec::new();
    let mut wanted: BTreeSet<String> = BTreeSet::new();
    let mut taken_names: BTreeSet<String> = BTreeSet::new();
    for p in &sorted {
        let dir = installed
            .join(if p.instrument { "Generators" } else { "Effects" })
            .join(safe_file_name(if p.format.is_empty() { "Other" } else { &p.format }));
        let mut stem = safe_file_name(&p.name);
        let mut n = 2;
        while !taken_names.insert(path_text(&dir.join(&stem)).to_ascii_lowercase()) && n < 1000 {
            stem = safe_file_name(&format!("{} ({n})", p.name));
            n += 1;
        }
        let file = dir.join(format!("{stem}{ENTRY_EXTENSION}"));
        wanted.insert(path_text(&file));
        files.push((file, format_entry(&entry_of(p, &stem, ""))));
    }
    let mut present = BTreeSet::new();
    let mut stale = Vec::new();
    let mut dirs = Vec::new();
    if fs.is_dir(&installed) {
        let mut stack = vec![installed.clone()];
        while let Some(dir) = stack.pop() {
            let Ok(entries) = fs.read_dir(&dir) else {
                continue;
            };
            for entry in entries {
                if entry.is_dir {
                    dirs.push(entry.path.clone());
                    stack.push(entry.path);
                } else if is_entry_file(&entry.path) {
                    let text = path_text(&entry.path);
                    if wanted.contains(&text) {
                        present.insert(text);
                    } else {
                        stale.push(entry.path);
                    }
                }
            }
        }
    }
    let index_path = root.join("installed.index");
    let hash = signature_hash(&signature);
    if stale.is_empty()
        && present.len() == wanted.len()
        && is_file(fs, &index_path)
        && fs.read(&index_path).ok().as_deref() == Some(format!("LYNX installed 1\n{hash}\n").as_str())
    {
        installed_signature().lock().unwrap().insert(root.to_path_buf(), signature);
        return;
    }
    for (file, text) in &files {
        if !present.contains(&path_text(file)) || fs.read(file).ok().as_deref() != Some(text.as_str()) {
            let _ = fs.write(file, text);
        }
    }
    for file in &stale {
        let _ = fs.remove(file);
    }
    dirs.sort_by_key(|d| std::cmp::Reverse(d.as_os_str().len()));
    for dir in dirs {
        let _ = fs.remove(&dir); // (only when empty)
    }
    let _ = fs.write(&index_path, &format!("LYNX installed 1\n{hash}\n"));
    installed_signature().lock().unwrap().insert(root.to_path_buf(), signature);
}

fn write_read_me(fs: &dyn FileSystem, root: &Path) {
    let file = root.join("Read me.txt");
    if fs.exists(&file) {
        return;
    }
    let _ = fs.write(
        &file,
        "LYNX SHARE: Plugin database\r\n\r\nEffects and Generators hold one small file per plugin (.lynxplugin). The folders here are the folders\r\nof the Browser's Plugin database, the Plugin picker and the plugin menus of the Mixer, the Channel Rack\r\nand the Add menu.\r\n\r\nYou can arrange them here, in the file manager:\r\n- make folders and subfolders (up to 4 levels) and move the files into them;\r\n- rename a file to rename the plugin in the menus;\r\n- delete a file to take the plugin out of the menus (it is not uninstalled).\r\n\r\nInstalled holds an entry for every plugin LYNX has; LYNX writes that folder again by itself. To bring a\r\nplugin back, or to add a scanned VST / CLAP plugin to a folder, copy its file from Installed into a\r\nfolder under Effects or Generators.\r\n\r\nLYNX reads the folders again when a plugin menu or the Browser opens.\r\n",
    );
}

fn apply_impl(fs: &dyn FileSystem, root: &Path, plugins: &[Plugin], state: &State, seen: &mut BTreeSet<String>, first: bool) -> Report {
    let mut r = Report::default();
    for instruments in [false, true] {
        let base = kind_folder_path(root, instruments);
        let _ = fs.create_dir(&base);
        let tree = read_kind(fs, root, instruments);
        let set = state.folders.kind(instruments).clone();
        let defaults = default_folders(plugins, instruments);
        let mut known = BTreeSet::new();
        for p in plugins.iter().filter(|p| p.instrument == instruments) {
            known.insert(p.key.clone());
            let want: Option<String> = if let Some(folder) = state.folders.of.get(&p.key) {
                set.contains(folder).then(|| folder.clone())
            } else if state.folders.top.contains(&p.key) {
                Some(String::new())
            } else if p.builtin && !state.folders.hidden.contains(&p.key) {
                Some(p.default_folder.clone())
            } else {
                None
            };
            let want_name = state.names.get(&p.key).filter(|n| **n != p.name).cloned().unwrap_or_default();

            let Some(f) = tree.entries.get(&p.key) else {
                if let Some(want) = &want {
                    if create_entry(fs, root, p, want, &want_name) {
                        r.created += 1;
                        seen.insert(p.key.clone());
                    }
                }
                continue;
            };
            seen.insert(p.key.clone());
            let Some(want) = &want else {
                if !first && fs.remove(&f.path).is_ok() {
                    r.removed += 1;
                }
                continue;
            };
            let mut shown = f.shown_name();
            if shown == p.name {
                shown.clear();
            }
            let rename = shown != want_name;
            // (a built-in one at the top of the kind's folder stays there: the model has no word for it)
            let to_move =
                f.folder != *want && !(f.folder.is_empty() && p.builtin && *want == p.default_folder && !state.folders.of.contains_key(&p.key));
            if !rename && !to_move {
                continue;
            }
            let dir = if to_move { folder_path(&base, want) } else { f.path.parent().unwrap_or(&base).to_path_buf() };
            let _ = fs.create_dir(&dir);
            if rename {
                let wanted = safe_file_name(if want_name.is_empty() { &p.name } else { &want_name });
                let same = !to_move && wanted.to_ascii_lowercase() == f.stem.to_ascii_lowercase();
                let stem = if same { wanted } else { free_stem(fs, &dir, &wanted, &p.format) };
                let target = dir.join(format!("{stem}{ENTRY_EXTENSION}"));
                if same {
                    let _ = fs.rename(&f.path, &target);
                }
                if fs.write(&target, &format_entry(&entry_of(p, &stem, &want_name))).is_ok() {
                    if !same {
                        let _ = fs.remove(&f.path);
                    }
                    r.renamed += 1;
                    if to_move {
                        r.moved += 1;
                    }
                }
            } else {
                let stem = free_stem(fs, &dir, &f.stem, &p.format);
                let mut e = f.entry.clone();
                if stem != f.stem {
                    // (its name was taken there: the new file name is LYNX's, not a rename)
                    e.shown = f.shown_name();
                    e.file = stem.clone();
                }
                let target = dir.join(format!("{stem}{ENTRY_EXTENSION}"));
                if fs.rename(&f.path, &target).is_ok() {
                    if stem != f.stem {
                        let _ = fs.write(&target, &format_entry(&e));
                    }
                    r.moved += 1;
                }
            }
        }
        for folder in &set {
            let dir = folder_path(&base, folder);
            if !fs.is_dir(&dir) && fs.create_dir(&dir).is_ok() {
                r.folders_made += 1;
            }
        }
        if first {
            continue;
        }
        // folders taken out in LYNX: those read at the last refresh that the model no longer has (deepest first)
        let mut gone: Vec<String> = last_dirs()
            .lock()
            .unwrap()
            .get(root)
            .into_iter()
            .flatten()
            .filter_map(|tagged| {
                let prefix = if instruments { "gen:" } else { "fx:" };
                tagged.strip_prefix(prefix).map(str::to_owned)
            })
            .filter(|folder| !set.contains(folder) && !defaults.contains(folder))
            .collect();
        gone.sort_by_key(|f| std::cmp::Reverse(f.len()));
        for folder in gone {
            let dir = folder_path(&base, &folder);
            if !fs.is_dir(&dir) {
                continue;
            }
            let mut left = Vec::new();
            if let Ok(entries) = fs.read_dir(&dir) {
                for entry in entries {
                    let mut e = Entry::default();
                    if !entry.is_dir && is_entry_file(&entry.path) && read_entry(fs, &entry.path, &mut e) && !known.contains(&e.key) {
                        left.push(entry.path);
                    }
                }
            }
            for file in left {
                if fs.remove(&file).is_ok() {
                    r.removed += 1;
                }
            }
            if fs.remove(&dir).is_ok() {
                r.folders_removed += 1;
            }
        }
    }
    r.ok = true;
    r
}

/// Disk → `state` (the view and the names of plugins without an entry are kept).
fn read_state(fs: &dyn FileSystem, root: &Path, plugins: &[Plugin], seen: &BTreeSet<String>, state: &mut State) {
    let mut out = State { folders: Folders { view: state.folders.view, ..Default::default() }, names: state.names.clone() };
    let mut dirs_now = BTreeSet::new();
    for instruments in [false, true] {
        let tree = read_kind(fs, root, instruments);
        for (key, f) in &tree.entries {
            if !f.folder.is_empty() {
                out.folders.of.insert(key.clone(), f.folder.clone());
            }
        }
        let mut used = BTreeSet::new(); // the folders holding a plugin that is not there by default
        for p in plugins.iter().filter(|p| p.instrument == instruments) {
            let Some(f) = tree.entries.get(&p.key) else {
                out.folders.of.remove(&p.key);
                if p.builtin && seen.contains(&p.key) {
                    out.folders.hidden.insert(p.key.clone());
                }
                continue;
            };
            if f.folder.is_empty() {
                out.folders.top.insert(p.key.clone()); // a root entry
            }
            if f.folder.is_empty() || (p.builtin && f.folder == p.default_folder) {
                out.folders.of.remove(&p.key);
            } else {
                used.insert(f.folder.clone());
            }
            let shown = f.shown_name();
            if shown.is_empty() || shown == p.name {
                out.names.remove(&p.key);
            } else {
                out.names.insert(p.key.clone(), shown);
            }
        }
        // a default folder ("Dynamics") holding only what is there by default is not one of the user's
        let defaults = default_folders(plugins, instruments);
        for dir in &tree.dirs {
            dirs_now.insert(format!("{}{}", if instruments { "gen:" } else { "fx:" }, dir));
            let mut implicit = defaults.contains(dir) && !used.contains(dir);
            if implicit {
                for other in &tree.dirs {
                    if other.len() > dir.len() && other.starts_with(&format!("{dir}/")) {
                        implicit = false;
                    }
                }
            }
            if !implicit {
                out.folders.kind_mut(instruments).insert(dir.clone());
            }
        }
        // (a default folder used by a plugin of the user's is one of the user's folders, with its parents)
        for folder in &used {
            let mut path = folder.as_str();
            while !path.is_empty() {
                out.folders.kind_mut(instruments).insert(path.to_owned());
                path = parent_folder(path);
            }
        }
    }
    *last_dirs().lock().unwrap().entry(root.to_path_buf()).or_default() = dirs_now;
    *state = out;
}

/// Disk → model. The first time (no Effects / Generators folder with entries yet) the tree is made from `state` and
/// the built-in plugins' default folders. After that `state` is replaced by what the tree says; new plugins get their
/// entries and `Installed` is brought up to date. `installed_later` is kept for the C++ signature: this port writes
/// `Installed` synchronously (the C++ thread only kept that work off the UI thread).
pub fn refresh(fs: &dyn FileSystem, root: &Path, plugins: &[Plugin], state: &mut State, installed_later: bool) -> Report {
    let mut r = Report::default();
    if root.as_os_str().is_empty() {
        return r;
    }
    for instruments in [false, true] {
        let dir = kind_folder_path(root, instruments);
        let _ = fs.create_dir(&dir);
        if !fs.is_dir(&dir) {
            return r;
        }
    }
    let (mut seen, indexed) = load_index(fs, root);
    let before = seen.clone();
    let effects = read_kind(fs, root, false);
    let generators = read_kind(fs, root, true);
    if !indexed && effects.entries.is_empty() && generators.entries.is_empty() {
        // the first time: the tree from what LYNX kept in its settings
        r = apply_impl(fs, root, plugins, state, &mut seen, true);
        r.migrated = true;
    } else {
        // new built-in plugins get their entry; a deleted one (seen before) stays out
        for p in plugins {
            let tree = if p.instrument { &generators } else { &effects };
            if tree.entries.contains_key(&p.key) {
                seen.insert(p.key.clone());
            } else if p.builtin && !seen.contains(&p.key) && create_entry(fs, root, p, &p.default_folder, "") {
                seen.insert(p.key.clone());
                r.created += 1;
            }
        }
    }
    read_state(fs, root, plugins, &seen, state);
    if !indexed || seen != before {
        save_index(fs, root, &seen);
    }
    let _ = installed_later;
    {
        let _guard = installed_mutex().lock().unwrap();
        write_installed(fs, root, plugins);
    }
    write_read_me(fs, root);
    r.ok = true;
    r
}

/// The folder on disk of one of the Browser's own groups: "LYNX" = LYNX SHARE's default folder, "FL engines" / "VFX"
/// = their Installed format folder, "" = Installed/<kind>. A folder that is not there gives the nearest one that is.
pub fn group_folder(fs: &dyn FileSystem, root: &Path, instruments: bool, group: &str) -> PathBuf {
    finish_installed_writes();
    let _guard = installed_mutex().lock().unwrap();
    let installed = root.join("Installed").join(if instruments { "Generators" } else { "Effects" });
    if group == "LYNX" {
        let own = folder_path(&kind_folder_path(root, instruments), LYNX_CATEGORY);
        if fs.is_dir(&own) {
            return own;
        }
    }
    if !group.is_empty() {
        let format = installed.join(safe_file_name(group));
        if fs.is_dir(&format) {
            return format;
        }
    }
    if fs.is_dir(&installed) {
        installed
    } else {
        root.to_path_buf()
    }
}

/// The entry file of a plugin: its place under Effects / Generators (the first A-Z), else its `Installed` entry;
/// `None` = none.
pub fn entry_file(fs: &dyn FileSystem, root: &Path, key: &str, instrument: bool) -> Option<PathBuf> {
    if root.as_os_str().is_empty() || key.is_empty() {
        return None;
    }
    let tree = read_kind(fs, root, instrument);
    if let Some(f) = tree.entries.get(key) {
        return Some(f.path.clone());
    }
    // not filed: its entry under Installed
    finish_installed_writes();
    let _guard = installed_mutex().lock().unwrap();
    let installed = root.join("Installed").join(if instrument { "Generators" } else { "Effects" });
    let mut stack = vec![installed];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs.read_dir(&dir) else {
            continue;
        };
        for entry in entries {
            if entry.is_dir {
                stack.push(entry.path);
                continue;
            }
            let mut e = Entry::default();
            if is_entry_file(&entry.path) && read_entry(fs, &entry.path, &mut e) && e.key == key && e.instrument == instrument {
                return Some(entry.path);
            }
        }
    }
    None
}

/// Model → disk, after a change made in LYNX. Call [`refresh`] afterwards.
pub fn apply(fs: &dyn FileSystem, root: &Path, plugins: &[Plugin], state: &State) -> Report {
    let mut r = Report::default();
    if root.as_os_str().is_empty() || !fs.is_dir(root) {
        return r;
    }
    let (mut seen, indexed) = load_index(fs, root);
    let before = seen.clone();
    r = apply_impl(fs, root, plugins, state, &mut seen, false);
    if !indexed || seen != before {
        save_index(fs, root, &seen);
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/PluginDb190baTests.inc: plugindb190ba_safe_file_names
    #[test]
    fn plugindb190ba_safe_file_names() {
        assert_eq!(safe_file_name("Pro-Q 3"), "Pro-Q 3");
        assert_eq!(safe_file_name("A/B\\C:D*E?F\"G<H>I|J"), "A_B_C_D_E_F_G_H_I_J");
        assert_eq!(safe_file_name("  name. . "), "name");
        assert!(safe_file_name("") == "Plugin" && safe_file_name(" .. ") == "Plugin");
        assert!(safe_file_name("CON") == "_CON" && safe_file_name("nul.txt") == "_nul.txt");
        assert!(safe_file_name("COM1") == "_COM1" && safe_file_name("Console") == "Console");
        assert_eq!(safe_file_name("tab\there"), "tab_here");
        assert_eq!(safe_file_name("Ré•verb 日本"), "Ré•verb 日本"); // UTF-8 kept
        let long: String = "é".repeat(100); // 200 bytes
        let cut = safe_file_name(&long);
        assert_eq!(cut.len(), 120);
        assert_eq!(cut.as_bytes().last().unwrap() & 0xc0, 0x80); // cut between characters
    }

    // tests/PluginDb190baTests.inc: plugindb190ba_entry_round_trip
    #[test]
    fn plugindb190ba_entry_round_trip() {
        let e = Entry {
            key: "VST3-Some=Plugin-1".into(),
            name: "Some = Plugin".into(),
            format: "VST3".into(),
            file: "Some = Plugin".into(),
            shown: "1_EQ".into(),
            instrument: true,
        };
        let mut back = Entry::default();
        assert!(parse_entry(&format_entry(&e), &mut back));
        assert_eq!(back, e);
        assert!(parse_entry("\u{feff}LYNX plugin 1\r\nkey=k\r\nkind=effect\r\n", &mut back));
        assert!(back.key == "k" && !back.instrument);
        assert!(!parse_entry("something else\nkey=k\n", &mut back));
        assert!(!parse_entry("LYNX plugin 1\nname=no key\n", &mut back));
    }
}

#[cfg(test)]
mod tree_tests {
    use super::*;
    use lynx_plugin_d::plugin_folders::{add_folder, move_to_folder, remove_folder, rename_folder};

    fn set(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|s| s.to_string()).collect()
    }

    fn plugins() -> Vec<Plugin> {
        vec![
            Plugin { key: "lynx:fx:Fruity Limiter".into(), name: "Fruity Limiter".into(), format: "FL engines".into(), instrument: false, builtin: true, default_folder: "Dynamics".into() },
            Plugin { key: "lynx:fx:Maximus".into(), name: "Maximus".into(), format: "FL engines".into(), instrument: false, builtin: true, default_folder: "Dynamics".into() },
            Plugin { key: "lynx:fx:Facet EQ".into(), name: "Facet EQ".into(), format: "LYNX".into(), instrument: false, builtin: true, default_folder: "LYNX SHARE".into() },
            Plugin { key: "lynx:gen:Sytrus".into(), name: "Sytrus".into(), format: "FL engines".into(), instrument: true, builtin: true, default_folder: "Synth classic".into() },
            Plugin { key: "VST3-ProQ-1234".into(), name: "Pro-Q 3".into(), format: "VST3".into(), instrument: false, builtin: false, default_folder: String::new() },
            Plugin { key: "VST-ProQ-99".into(), name: "Pro-Q 3".into(), format: "VST".into(), instrument: false, builtin: false, default_folder: String::new() },
            Plugin { key: "CLAP-synth-1".into(), name: "Vital".into(), format: "CLAP".into(), instrument: true, builtin: false, default_folder: String::new() },
        ]
    }

    fn fx(root: &Path, rel: &str) -> PathBuf {
        root.join("Effects").join(rel)
    }

    fn genf(root: &Path, rel: &str) -> PathBuf {
        root.join("Generators").join(rel)
    }

    fn entry_files(fs: &dyn FileSystem, dir: &Path) -> usize {
        let mut n = 0;
        let mut stack = vec![dir.to_path_buf()];
        while let Some(d) = stack.pop() {
            let Ok(entries) = fs.read_dir(&d) else { continue };
            for e in entries {
                if e.is_dir {
                    stack.push(e.path);
                } else if is_entry_file(&e.path) {
                    n += 1;
                }
            }
        }
        n
    }

    fn copy_file(fs: &dyn FileSystem, from: &Path, to: &Path) {
        let text = fs.read(from).unwrap();
        fs.write(to, &text).unwrap();
    }

    fn remove_all(fs: &dyn FileSystem, path: &Path) {
        if fs.is_dir(path) {
            if let Ok(entries) = fs.read_dir(path) {
                for e in entries {
                    remove_all(fs, &e.path);
                }
            }
        }
        let _ = fs.remove(path);
    }

    fn edit(fs: &dyn FileSystem, root: &Path, all: &[Plugin], state: &mut State, change: impl FnOnce(&mut State)) -> Report {
        change(state);
        let r = apply(fs, root, all, state);
        refresh(fs, root, all, state, false);
        r
    }

    // tests/PluginDb190baTests.inc: plugindb190ba_first_run_makes_the_tree_from_the_settings
    #[test]
    fn plugindb190ba_first_run_makes_the_tree_from_the_settings() {
        let fs = MemoryFileSystem::new();
        let root = Path::new("/mem/first-run/Plugin database");
        let mut state = State::default();
        move_to_folder(&mut state.folders, false, "lynx:fx:Maximus", "Stock/Dynamics");
        move_to_folder(&mut state.folders, false, "VST3-ProQ-1234", "Third party");
        add_folder(&mut state.folders, true, "Empty one");
        state.names.insert("lynx:fx:Fruity Limiter".into(), "1_Limiter".into());
        state.folders.view = 2;
        let wanted = state.clone();

        let r = refresh(&fs, root, &plugins(), &mut state, false);
        assert!(r.ok && r.migrated && r.created == 5);
        assert!(fs.exists(&fx(root, "Stock/Dynamics/Maximus.lynxplugin")));
        assert!(fs.exists(&fx(root, "Third party/Pro-Q 3.lynxplugin")));
        assert!(fs.exists(&fx(root, "Dynamics/1_Limiter.lynxplugin")));
        assert!(fs.exists(&fx(root, "LYNX SHARE/Facet EQ.lynxplugin")));
        assert!(fs.exists(&genf(root, "Synth classic/Sytrus.lynxplugin")));
        assert!(fs.is_dir(&genf(root, "Empty one")));
        assert!(fs.exists(&root.join(INDEX_FILE)) && fs.exists(&root.join("Read me.txt")));
        assert_eq!(entry_files(&fs, &root.join("Effects")), 4);
        assert_eq!(entry_files(&fs, &root.join("Generators")), 1);
        assert!(fs.exists(&root.join("Installed/Effects/VST3/Pro-Q 3.lynxplugin")));
        assert!(fs.exists(&root.join("Installed/Effects/VST/Pro-Q 3.lynxplugin")));
        assert!(fs.exists(&root.join("Installed/Generators/CLAP/Vital.lynxplugin")));
        assert!(fs.exists(&root.join("Installed/Effects/LYNX/Facet EQ.lynxplugin")));
        assert_eq!(entry_files(&fs, &root.join("Installed")), 7);
        assert_eq!(state, wanted);
        assert_eq!(state.folders.effects, set(&["Stock", "Stock/Dynamics", "Third party"]));
        assert_eq!(state.folders.view, 2);

        // again: nothing changes
        let again = refresh(&fs, root, &plugins(), &mut state, false);
        assert!(again.ok && !again.migrated && again.created == 0 && again.moved == 0 && again.removed == 0);
        assert_eq!(state, wanted);
        assert_eq!(entry_files(&fs, root), 12);
        forget_session(root);
    }

    // tests/PluginDb190baTests.inc: plugindb190ba_changes_made_in_the_file_manager_are_respected
    #[test]
    fn plugindb190ba_changes_made_in_the_file_manager_are_respected() {
        let fs = MemoryFileSystem::new();
        let root = Path::new("/mem/file-manager/Plugin database");
        let mut state = State::default();
        refresh(&fs, root, &plugins(), &mut state, false);
        assert!(state.folders.of.is_empty() && state.folders.effects.is_empty() && state.names.is_empty());

        fs.insert_dir(fx(root, "Image-Line/Dynamics"));
        fs.rename(&fx(root, "Dynamics/Maximus.lynxplugin"), &fx(root, "Image-Line/Dynamics/Maximus.lynxplugin")).unwrap();
        fs.insert_dir(fx(root, "3rd Party/日本 EQ"));
        copy_file(&fs, &root.join("Installed/Effects/VST3/Pro-Q 3.lynxplugin"), &fx(root, "3rd Party/日本 EQ/Pro-Q 3.lynxplugin"));
        fs.rename(&fx(root, "Dynamics/Fruity Limiter.lynxplugin"), &fx(root, "Dynamics/1_Limiter.lynxplugin")).unwrap();
        fs.remove(&fx(root, "LYNX SHARE/Facet EQ.lynxplugin")).unwrap();
        fs.insert_dir(genf(root, "Later"));

        let r = refresh(&fs, root, &plugins(), &mut state, false);
        assert!(r.ok && r.created == 0);
        assert_eq!(state.folders.of.get("lynx:fx:Maximus").map(String::as_str), Some("Image-Line/Dynamics"));
        assert_eq!(state.folders.of.get("VST3-ProQ-1234").map(String::as_str), Some("3rd Party/日本 EQ"));
        assert_eq!(state.folders.effects, set(&["3rd Party", "3rd Party/日本 EQ", "Image-Line", "Image-Line/Dynamics"]));
        assert_eq!(state.folders.generators, set(&["Later"]));
        assert_eq!(state.names.get("lynx:fx:Fruity Limiter").map(String::as_str), Some("1_Limiter"));
        assert_eq!(state.names.len(), 1);
        assert_eq!(state.folders.hidden, set(&["lynx:fx:Facet EQ"]));
        assert!(!state.folders.of.contains_key("lynx:fx:Fruity Limiter"));

        // the entry copied back from Installed brings the plugin back; a folder renamed in the file manager is followed
        copy_file(&fs, &root.join("Installed/Effects/LYNX/Facet EQ.lynxplugin"), &fx(root, "Image-Line/Facet EQ.lynxplugin"));
        fs.rename(&fx(root, "3rd Party"), &fx(root, "Third")).unwrap();
        refresh(&fs, root, &plugins(), &mut state, false);
        assert!(state.folders.hidden.is_empty());
        assert_eq!(state.folders.of.get("lynx:fx:Facet EQ").map(String::as_str), Some("Image-Line"));
        assert_eq!(state.folders.of.get("VST3-ProQ-1234").map(String::as_str), Some("Third/日本 EQ"));
        assert!(!state.folders.effects.contains("3rd Party"));

        // a whole folder deleted: its built-in plugins leave the menus, the scanned one is simply unfiled
        remove_all(&fs, &fx(root, "Third"));
        remove_all(&fs, &fx(root, "Image-Line"));
        refresh(&fs, root, &plugins(), &mut state, false);
        assert!(state.folders.effects.is_empty());
        assert!(!state.folders.of.contains_key("VST3-ProQ-1234"));
        assert_eq!(state.folders.hidden, set(&["lynx:fx:Facet EQ", "lynx:fx:Maximus"]));

        // a plugin that is new to LYNX gets its entry in its default folder; one that left keeps its file
        let mut more = plugins();
        more.push(Plugin { key: "lynx:fx:New One".into(), name: "New One".into(), format: "LYNX".into(), instrument: false, builtin: true, default_folder: "LYNX SHARE".into() });
        more.remove(0); // Fruity Limiter (e.g. the FL engines' data is not there now)
        let r = refresh(&fs, root, &more, &mut state, false);
        assert!(r.created == 1 && fs.exists(&fx(root, "LYNX SHARE/New One.lynxplugin")) && fs.exists(&fx(root, "Dynamics/1_Limiter.lynxplugin")));
        assert!(!fs.exists(&root.join("Installed/Effects/FL engines/Fruity Limiter.lynxplugin")));
        assert!(fs.exists(&root.join("Installed/Effects/LYNX/New One.lynxplugin")));
        refresh(&fs, root, &plugins(), &mut state, false);
        assert_eq!(state.names.get("lynx:fx:Fruity Limiter").map(String::as_str), Some("1_Limiter"));
        forget_session(root);
    }

    // tests/PluginDb190baTests.inc: plugindb190ba_changes_made_in_lynx_go_to_the_tree
    #[test]
    fn plugindb190ba_changes_made_in_lynx_go_to_the_tree() {
        let fs = MemoryFileSystem::new();
        let root = Path::new("/mem/lynx-changes/Plugin database");
        let all = plugins();
        let mut state = State::default();
        refresh(&fs, root, &all, &mut state, false);

        // Move to folder (a new one), for a built-in and for both builds of a scanned plugin with one name
        let r = edit(&fs, root, &all, &mut state, |s| {
            move_to_folder(&mut s.folders, false, "lynx:fx:Maximus", "Mix/Bus");
            move_to_folder(&mut s.folders, false, "VST3-ProQ-1234", "Mix/Bus");
            move_to_folder(&mut s.folders, false, "VST-ProQ-99", "Mix/Bus");
        });
        assert!(r.ok && r.moved == 1 && r.created == 2);
        assert!(fs.exists(&fx(root, "Mix/Bus/Maximus.lynxplugin")) && !fs.exists(&fx(root, "Dynamics/Maximus.lynxplugin")));
        // two plugins of one name in one folder: the second one's file carries its format, and that is not a rename
        assert!(fs.exists(&fx(root, "Mix/Bus/Pro-Q 3.lynxplugin")) && fs.exists(&fx(root, "Mix/Bus/Pro-Q 3 (VST).lynxplugin")));
        assert!(state.names.is_empty());
        assert_eq!(state.folders.of.get("VST3-ProQ-1234").map(String::as_str), Some("Mix/Bus"));
        assert_eq!(state.folders.of.get("VST-ProQ-99").map(String::as_str), Some("Mix/Bus"));

        // Rename... and Original name
        let r = edit(&fs, root, &all, &mut state, |s| {
            s.names.insert("lynx:fx:Maximus".into(), "2_Max: bus?".into());
        });
        assert!(r.renamed == 1);
        assert!(fs.exists(&fx(root, "Mix/Bus/2_Max_ bus_.lynxplugin")) && !fs.exists(&fx(root, "Mix/Bus/Maximus.lynxplugin")));
        assert_eq!(state.names.get("lynx:fx:Maximus").map(String::as_str), Some("2_Max: bus?"));
        let r = edit(&fs, root, &all, &mut state, |s| {
            s.names.remove("lynx:fx:Maximus");
        });
        assert!(r.renamed == 1 && fs.exists(&fx(root, "Mix/Bus/Maximus.lynxplugin")) && state.names.is_empty());

        // Rename folder: its entries follow, the old folder goes
        let r = edit(&fs, root, &all, &mut state, |s| {
            assert!(rename_folder(&mut s.folders, false, "Mix", "Mixing"));
        });
        assert!(r.moved == 3 && fs.exists(&fx(root, "Mixing/Bus/Maximus.lynxplugin")) && !fs.exists(&fx(root, "Mix")));
        assert_eq!(state.folders.effects, set(&["Mixing", "Mixing/Bus"]));

        // a folder made in the file manager since the last refresh is not touched by a change made in LYNX
        fs.insert_dir(fx(root, "Made outside"));
        let r = edit(&fs, root, &all, &mut state, |s| {
            add_folder(&mut s.folders, false, "Made in LYNX");
        });
        assert!(r.folders_made == 1 && fs.is_dir(&fx(root, "Made outside")) && fs.is_dir(&fx(root, "Made in LYNX")));
        assert!(state.folders.effects.contains("Made outside") && state.folders.effects.contains("Made in LYNX"));

        // No folder: a built-in one goes back to its default folder, a scanned one loses its entry
        let r = edit(&fs, root, &all, &mut state, |s| {
            move_to_folder(&mut s.folders, false, "lynx:fx:Maximus", "");
            move_to_folder(&mut s.folders, false, "VST-ProQ-99", "");
        });
        assert!(r.moved == 1 && r.removed == 1 && fs.exists(&fx(root, "Dynamics/Maximus.lynxplugin")) && state.folders.hidden.is_empty());
        assert_eq!(entry_files(&fs, &fx(root, "Mixing/Bus")), 1);

        // Delete folder (its plugins go back): the folder and its subfolder are removed, another file in it keeps it
        fs.insert_file(fx(root, "Made outside/notes.txt"), "mine");
        let mut keys: Vec<String> = all.iter().map(|p| p.key.clone()).collect();
        let r = edit(&fs, root, &all, &mut state, |s| {
            remove_folder(&mut s.folders, false, "Mixing", &keys);
            remove_folder(&mut s.folders, false, "Made outside", &keys);
            keys.clear();
        });
        assert!(r.folders_removed == 2 && !fs.exists(&fx(root, "Mixing")) && fs.exists(&fx(root, "Made outside/notes.txt")));
        assert!(!state.folders.of.contains_key("VST3-ProQ-1234") && !state.folders.effects.contains("Mixing"));

        // a plugin taken out in the file manager comes back when it is filed in LYNX
        fs.remove(&fx(root, "LYNX SHARE/Facet EQ.lynxplugin")).unwrap();
        refresh(&fs, root, &all, &mut state, false);
        assert!(state.folders.hidden.contains("lynx:fx:Facet EQ"));
        edit(&fs, root, &all, &mut state, |s| {
            move_to_folder(&mut s.folders, false, "lynx:fx:Facet EQ", "Back");
        });
        assert!(fs.exists(&fx(root, "Back/Facet EQ.lynxplugin")) && state.folders.hidden.is_empty());
        assert_eq!(state.folders.of.get("lynx:fx:Facet EQ").map(String::as_str), Some("Back"));

        // a folder name a file system cannot hold is stored under a safe one, and the model follows the tree
        edit(&fs, root, &all, &mut state, |s| {
            move_to_folder(&mut s.folders, true, "CLAP-synth-1", "What?");
        });
        assert!(fs.exists(&genf(root, "What_/Vital.lynxplugin")));
        assert_eq!(state.folders.of.get("CLAP-synth-1").map(String::as_str), Some("What_"));
        forget_session(root);
    }

    // tests/PluginDb190baTests.inc: plugindb190ba_odd_trees
    #[test]
    fn plugindb190ba_odd_trees() {
        let fs = MemoryFileSystem::new();
        let root = Path::new("/mem/odd-trees/Plugin database");
        let mut state = State::default();
        refresh(&fs, root, &plugins(), &mut state, false);
        // the same plugin in two folders: the first path counts, the other file is left alone
        fs.insert_dir(fx(root, "A"));
        fs.insert_dir(fx(root, "B"));
        copy_file(&fs, &fx(root, "Dynamics/Maximus.lynxplugin"), &fx(root, "A/Maximus.lynxplugin"));
        copy_file(&fs, &fx(root, "Dynamics/Maximus.lynxplugin"), &fx(root, "B/Maximus.lynxplugin"));
        // an effect's entry dropped under Generators, a file that is not an entry, an entry at the top, a folder too deep
        copy_file(&fs, &fx(root, "Dynamics/Maximus.lynxplugin"), &genf(root, "Maximus.lynxplugin"));
        fs.insert_file(fx(root, "A/broken.lynxplugin"), "not an entry");
        fs.rename(&fx(root, "LYNX SHARE/Facet EQ.lynxplugin"), &fx(root, "Facet EQ.lynxplugin")).unwrap();
        fs.insert_dir(fx(root, "1/2/3/4/5/6"));
        copy_file(&fs, &root.join("Installed/Effects/VST3/Pro-Q 3.lynxplugin"), &fx(root, "1/2/3/4/5/6/Pro-Q 3.lynxplugin"));

        let r = refresh(&fs, root, &plugins(), &mut state, false);
        assert!(r.ok && r.created == 0);
        assert_eq!(state.folders.of.get("lynx:fx:Maximus").map(String::as_str), Some("A"));
        assert!(fs.exists(&fx(root, "B/Maximus.lynxplugin")) && fs.exists(&fx(root, "Dynamics/Maximus.lynxplugin")));
        assert!(!state.folders.of.contains_key("lynx:fx:Facet EQ") && state.folders.hidden.is_empty());
        assert_eq!(state.folders.of.get("VST3-ProQ-1234").map(String::as_str), Some("1/2/3/4"));
        assert!(state.folders.effects.contains("1/2/3/4") && !state.folders.effects.contains("1/2/3/4/5"));
        assert!(state.folders.generators.is_empty());

        // a change in LYNX leaves all of that where it is
        let a = apply(&fs, root, &plugins(), &state);
        assert!(a.ok && a.moved == 0 && a.removed == 0 && a.created == 0 && a.renamed == 0 && a.folders_removed == 0);

        // no folder to write to: nothing happens, the model stays
        let keep = state.clone();
        assert!(!refresh(&fs, Path::new(""), &plugins(), &mut state.clone(), false).ok);
        fs.insert_file(root.join("a file"), "x");
        let mut kept = keep.clone();
        assert!(!refresh(&fs, &root.join("a file").join("db"), &plugins(), &mut kept, false).ok && kept == keep);

        // an index lost with the tree still there: the tree is read, not made again from the settings
        fs.remove(&root.join(INDEX_FILE)).unwrap();
        let mut stale = State::default();
        move_to_folder(&mut stale.folders, false, "lynx:fx:Maximus", "Old place");
        let lost = refresh(&fs, root, &plugins(), &mut stale, false);
        assert!(lost.ok && !lost.migrated);
        assert_eq!(stale.folders.of.get("lynx:fx:Maximus").map(String::as_str), Some("A"));
        assert!(!fs.exists(&fx(root, "Old place")));
        forget_session(root);
    }

    #[test]
    fn duplicate_groups_keep_the_first_path() {
        let fs = MemoryFileSystem::new();
        let root = Path::new("/mem/duplicates/Plugin database");
        let mut state = State::default();
        refresh(&fs, root, &plugins(), &mut state, false);
        fs.insert_dir(fx(root, "Zeta"));
        fs.insert_dir(fx(root, "Alpha"));
        copy_file(&fs, &fx(root, "Dynamics/Maximus.lynxplugin"), &fx(root, "Zeta/Maximus.lynxplugin"));
        copy_file(&fs, &fx(root, "Dynamics/Maximus.lynxplugin"), &fx(root, "Alpha/Maximus.lynxplugin"));
        refresh(&fs, root, &plugins(), &mut state, false);
        assert_eq!(state.folders.of.get("lynx:fx:Maximus").map(String::as_str), Some("Alpha"));
        assert!(fs.exists(&fx(root, "Zeta/Maximus.lynxplugin")));
        forget_session(root);
    }

    #[test]
    fn missing_and_damaged_entries_are_skipped() {
        let fs = MemoryFileSystem::new();
        let root = Path::new("/mem/damaged/Plugin database");
        let mut state = State::default();
        refresh(&fs, root, &plugins(), &mut state, false);
        fs.remove(&fx(root, "Dynamics/Maximus.lynxplugin")).unwrap();
        fs.insert_file(fx(root, "Dynamics/Fruity Limiter.lynxplugin"), "LYNX plugin 1\nname=no key\n");
        fs.insert_file(fx(root, "Dynamics/broken.lynxplugin"), "not an entry");
        refresh(&fs, root, &plugins(), &mut state, false);
        assert!(state.folders.hidden.contains("lynx:fx:Maximus"));
        assert!(state.folders.hidden.contains("lynx:fx:Fruity Limiter"));
        assert!(!state.folders.of.contains_key("lynx:fx:Maximus"));
        forget_session(root);
    }

    #[test]
    fn apply_is_idempotent() {
        let fs = MemoryFileSystem::new();
        let root = Path::new("/mem/idempotent/Plugin database");
        let all = plugins();
        let mut state = State::default();
        refresh(&fs, root, &all, &mut state, false);
        move_to_folder(&mut state.folders, false, "lynx:fx:Maximus", "New/Place");
        let first = apply(&fs, root, &all, &state);
        assert!(first.ok && first.moved == 1);
        refresh(&fs, root, &all, &mut state, false);
        let second = apply(&fs, root, &all, &state);
        assert!(second.ok);
        assert_eq!(
            (second.created, second.moved, second.renamed, second.removed, second.folders_made, second.folders_removed),
            (0, 0, 0, 0, 0, 0)
        );
        forget_session(root);
    }

    #[test]
    fn entry_file_and_group_folder_find_the_entries() {
        let fs = MemoryFileSystem::new();
        let root = Path::new("/mem/find/Plugin database");
        let mut state = State::default();
        refresh(&fs, root, &plugins(), &mut state, false);
        let filed = entry_file(&fs, root, "lynx:fx:Maximus", false).unwrap();
        assert!(path_text(&filed).ends_with("Dynamics/Maximus.lynxplugin"));
        let unfiled = entry_file(&fs, root, "VST-ProQ-99", false).unwrap();
        assert!(path_text(&unfiled).contains("Installed") && path_text(&unfiled).ends_with("Pro-Q 3.lynxplugin"));
        assert_eq!(entry_file(&fs, root, "no-such", false), None);
        assert!(path_text(&group_folder(&fs, root, false, "LYNX")).ends_with("LYNX SHARE"));
        assert!(path_text(&group_folder(&fs, root, false, "VST3")).ends_with("Installed/Effects/VST3"));
        assert!(path_text(&group_folder(&fs, root, false, "")).ends_with("Installed/Effects"));
        forget_session(root);
    }

    #[test]
    fn std_file_system_round_trip() {
        let unique = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("lynx-core-e-plugindb-{}-{unique}", std::process::id()));
        let root = dir.join("Plugin database");
        let fs = StdFileSystem;
        let mut state = State::default();
        let r = refresh(&fs, &root, &plugins(), &mut state, false);
        assert!(r.ok && r.migrated && r.created == 4, "{r:?}"); // the four built-in ones
        assert!(root.join("Effects/Dynamics/Maximus.lynxplugin").is_file());
        assert!(root.join("Installed/Effects/VST3/Pro-Q 3.lynxplugin").is_file());
        let mut again = state.clone();
        let second = refresh(&fs, &root, &plugins(), &mut again, false);
        assert!(second.ok && !second.migrated && second.created == 0);
        assert_eq!(again, state);
        forget_session(&root);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

//! Port of `src/core/PluginDbFolder.{h,cpp}` (round 190ba, issue #104): the Plugin database as a folder on disk.
//!
//! Entries are small text files (`.lynxplugin`) under `Effects` / `Generators`; the user arranges them in the file
//! manager. `Installed/Effects|Generators/<format>` holds one entry per plugin LYNX has, and `database.index` /
//! `installed.index` are LYNX's own notes. [`refresh`] reads the tree into the model the rest of LYNX uses and
//! [`apply`] writes a change back. No JUCE, message thread only.
//!
//! The C++ writes `Installed` on a thread of its own (`installedLater`, round 190go) to keep a first start's ~1 400
//! entries off the UI thread. Rust callers get the same final tree with a synchronous write; see [`refresh`].

use crate::plugin_folders::{clean_folder, parent_folder, Folders, LYNX_CATEGORY};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

pub const ENTRY_EXTENSION: &str = ".lynxplugin";
pub const INDEX_FILE: &str = "database.index";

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

/// A name as a file / folder name on every system.
pub fn safe_file_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        let bad = (c as u32) < 32 || c == '\u{7f}' || "\\/:*?\"<>|".contains(c);
        out.push(if bad { '_' } else { c });
    }
    while out.starts_with(' ') {
        out.remove(0);
    }
    if out.len() > 120 {
        let cut = out.char_indices().take_while(|(i, _)| *i < 120).last().map_or(0, |(i, c)| i + c.len_utf8());
        out.truncate(cut);
    }
    while out.ends_with(' ') || out.ends_with('.') {
        out.pop();
    }
    if out.is_empty() {
        return "Plugin".to_owned();
    }
    let device = out.split('.').next().unwrap_or("").to_ascii_lowercase();
    let device = device.trim_end_matches(' ');
    let numbered = device.len() == 4 && (device.starts_with("com") || device.starts_with("lpt")) && device.as_bytes()[3].is_ascii_digit();
    if matches!(device, "con" | "prn" | "aux" | "nul") || numbered {
        out.insert(0, '_');
    }
    out
}

/// `root`/Effects or `root`/Generators.
pub fn kind_folder(root: &str, instruments: bool) -> PathBuf {
    Path::new(root).join(if instruments { "Generators" } else { "Effects" })
}

fn folder_path(base: &Path, user_folder: &str) -> PathBuf {
    let mut out = base.to_path_buf();
    for part in user_folder.split('/').filter(|p| !p.is_empty()) {
        out.push(safe_file_name(part));
    }
    out
}

/// The folder on disk of a user folder path.
pub fn folder_on_disk(root: &str, instruments: bool, user_folder: &str) -> PathBuf {
    folder_path(&kind_folder(root, instruments), user_folder)
}

/// One entry file's text.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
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
    let mut lines = text.split('\n');
    match lines.next() {
        Some(first) if first.starts_with("LYNX plugin") => {}
        _ => return false,
    }
    for line in lines {
        let line = line.strip_suffix('\r').unwrap_or(line);
        let Some((tag, value)) = line.split_once('=') else { continue };
        match tag {
            "key" => entry.key = value.to_owned(),
            "name" => entry.name = value.to_owned(),
            "format" => entry.format = value.to_owned(),
            "file" => entry.file = value.to_owned(),
            "shown" => entry.shown = value.to_owned(),
            "kind" => entry.instrument = value == "generator",
            _ => {}
        }
    }
    !entry.key.is_empty()
}

// --- session memory -----------------------------------------------------------------------------------------------

fn cache() -> &'static Mutex<BTreeMap<String, Cached>> {
    static CACHE: OnceLock<Mutex<BTreeMap<String, Cached>>> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}

#[derive(Clone, Debug, Default)]
struct Cached {
    time: i64,
    size: u64,
    ok: bool,
    entry: Entry,
}

fn last_dirs() -> &'static Mutex<BTreeMap<String, BTreeSet<String>>> {
    static DIRS: OnceLock<Mutex<BTreeMap<String, BTreeSet<String>>>> = OnceLock::new();
    DIRS.get_or_init(Default::default)
}

fn installed_signature() -> &'static Mutex<BTreeMap<String, String>> {
    static SIG: OnceLock<Mutex<BTreeMap<String, String>>> = OnceLock::new();
    SIG.get_or_init(Default::default)
}

fn installed_mutex() -> &'static Mutex<()> {
    static M: OnceLock<Mutex<()>> = OnceLock::new();
    M.get_or_init(|| Mutex::new(()))
}

/// Waits until `Installed` writes started by [`refresh`] are done. The Rust port writes synchronously, so there is
/// never a write in flight; the call stays for callers written against the C++ contract.
pub fn finish_installed_writes() {}

/// Forgets what this process remembers of `root`, as a new start of LYNX would.
pub fn forget_session(root: &str) {
    finish_installed_writes();
    last_dirs().lock().unwrap().remove(root);
    let _guard = installed_mutex().lock().unwrap();
    installed_signature().lock().unwrap().remove(root);
}

// --- reading the tree ---------------------------------------------------------------------------------------------

fn path_text(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

fn read_file(path: &Path) -> String {
    fs::read(path).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default()
}

fn write_file(path: &Path, text: &str) -> bool {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    fs::File::create(path).and_then(|mut f| f.write_all(text.as_bytes())).is_ok()
}

fn is_entry_file(path: &Path) -> bool {
    path.extension().is_some_and(|e| format!(".{}", e.to_string_lossy()).to_ascii_lowercase() == ENTRY_EXTENSION)
}

fn read_entry(path: &Path, entry: &mut Entry) -> bool {
    let meta = fs::metadata(path);
    let time = meta
        .as_ref()
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos() as i64);
    let size = meta.as_ref().map(|m| m.len()).unwrap_or(0);
    let key = path_text(path);
    let mut cache = cache().lock().unwrap();
    let c = cache.entry(key).or_default();
    if c.time != time || c.size != size || time == 0 {
        c.time = time;
        c.size = size;
        c.entry = Entry::default();
        c.ok = meta.is_ok() && size < 65536 && parse_entry(&read_file(path), &mut c.entry);
    }
    *entry = c.entry.clone();
    c.ok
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

fn walk(base: &Path, dir: &Path, tree: &mut Tree, files: &mut Vec<(String, PathBuf)>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for entry in rd.flatten() {
        let path = entry.path();
        let Ok(rel) = path.strip_prefix(base) else { continue };
        let rel = rel.to_string_lossy().replace('\\', "/");
        if path.is_dir() {
            let folder = clean_folder(&rel);
            if !folder.is_empty() {
                tree.dirs.insert(folder);
            }
            walk(base, &path, tree, files);
        } else if is_entry_file(&path) {
            files.push((rel, path));
        }
    }
}

fn read_kind(root: &str, instruments: bool) -> Tree {
    let mut tree = Tree::default();
    let base = kind_folder(root, instruments);
    let mut files = Vec::new();
    walk(&base, &base, &mut tree, &mut files);
    files.sort_by(|a, b| a.0.cmp(&b.0));
    for (rel, path) in files {
        let mut entry = Entry::default();
        if !read_entry(&path, &mut entry) || entry.instrument != instruments {
            continue;
        }
        let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let folder = rel.rfind('/').map_or(String::new(), |slash| clean_folder(&rel[..slash]));
        let found = Found { path, folder, stem, entry: entry.clone() };
        tree.entries.entry(entry.key).or_insert(found);
    }
    tree
}

fn load_index(root: &str) -> (BTreeSet<String>, bool) {
    let file = Path::new(root).join(INDEX_FILE);
    let exists = file.is_file();
    let mut seen = BTreeSet::new();
    if exists {
        for line in read_file(&file).lines() {
            let line = line.strip_suffix('\r').unwrap_or(line);
            if let Some(key) = line.strip_prefix("seen\t") {
                if !key.is_empty() {
                    seen.insert(key.to_owned());
                }
            }
        }
    }
    (seen, exists)
}

fn save_index(root: &str, seen: &BTreeSet<String>) {
    let mut text = String::from("LYNX plugin database 1\n");
    for key in seen {
        if !key.contains(['\r', '\n']) {
            text.push_str(&format!("seen\t{key}\n"));
        }
    }
    let file = Path::new(root).join(INDEX_FILE);
    if !file.is_file() || read_file(&file) != text {
        write_file(&file, &text);
    }
}

fn entry_of(p: &Plugin, stem: &str, shown: &str) -> Entry {
    Entry { key: p.key.clone(), name: p.name.clone(), format: p.format.clone(), file: stem.to_owned(), shown: shown.to_owned(), instrument: p.instrument }
}

fn free_stem(dir: &Path, stem: &str, format: &str) -> String {
    let taken = |s: &str| dir.join(format!("{s}{ENTRY_EXTENSION}")).exists();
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

fn create_entry(root: &str, p: &Plugin, folder: &str, shown: &str) -> bool {
    let dir = folder_path(&kind_folder(root, p.instrument), folder);
    let _ = fs::create_dir_all(&dir);
    let stem = free_stem(&dir, &safe_file_name(if shown.is_empty() { &p.name } else { shown }), &p.format);
    write_file(&dir.join(format!("{stem}{ENTRY_EXTENSION}")), &format_entry(&entry_of(p, &stem, shown)))
}

fn default_folders(plugins: &[Plugin], instruments: bool) -> BTreeSet<String> {
    plugins
        .iter()
        .filter(|p| p.builtin && p.instrument == instruments && !p.default_folder.is_empty())
        .map(|p| p.default_folder.clone())
        .collect()
}

// --- Installed --------------------------------------------------------------------------------------------------

fn signature_hash(signature: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for c in signature.bytes() {
        h = (h ^ c as u64).wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{h:016x}")
}

/// `Installed/Effects|Generators/<format>/`: one entry per plugin, as the list says now.
fn write_installed(root: &str, plugins: &[Plugin]) {
    let mut signature = String::new();
    for p in plugins {
        signature.push_str(&format!("{}\t{}\t{}\t{}\n", p.key, p.name, p.format, if p.instrument { "g" } else { "f" }));
    }
    let installed = Path::new(root).join("Installed");
    if installed_signature().lock().unwrap().get(root).is_some_and(|s| *s == signature) && installed.is_dir() {
        return;
    }
    let mut sorted = plugins.to_vec();
    sorted.sort_by(|a, b| a.key.cmp(&b.key));
    let mut files: Vec<(PathBuf, String)> = Vec::new();
    let mut wanted: BTreeSet<String> = BTreeSet::new();
    let mut taken_names: BTreeSet<String> = BTreeSet::new();
    for p in &sorted {
        let dir = installed.join(if p.instrument { "Generators" } else { "Effects" }).join(safe_file_name(if p.format.is_empty() { "Other" } else { &p.format }));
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
    if installed.is_dir() {
        let mut stack = vec![installed.clone()];
        while let Some(dir) = stack.pop() {
            let Ok(rd) = fs::read_dir(&dir) else { continue };
            for entry in rd.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    dirs.push(path.clone());
                    stack.push(path);
                } else if is_entry_file(&path) {
                    if wanted.contains(&path_text(&path)) {
                        present.insert(path_text(&path));
                    } else {
                        stale.push(path);
                    }
                }
            }
        }
    }
    let index_path = Path::new(root).join("installed.index");
    let hash = signature_hash(&signature);
    if stale.is_empty() && present.len() == wanted.len() && index_path.is_file() && read_file(&index_path) == format!("LYNX installed 1\n{hash}\n") {
        installed_signature().lock().unwrap().insert(root.to_owned(), signature);
        return;
    }
    for (file, text) in &files {
        if !present.contains(&path_text(file)) || read_file(file) != *text {
            write_file(file, text);
        }
    }
    for f in &stale {
        let _ = fs::remove_file(f);
    }
    dirs.sort_by_key(|d| std::cmp::Reverse(d.as_os_str().len()));
    for d in dirs {
        let _ = fs::remove_dir(d); // (only when empty)
    }
    write_file(&index_path, &format!("LYNX installed 1\n{hash}\n"));
    installed_signature().lock().unwrap().insert(root.to_owned(), signature);
}

fn write_read_me(root: &str) {
    let file = Path::new(root).join("Read me.txt");
    if file.exists() {
        return;
    }
    write_file(
        &file,
        "LYNX SHARE: Plugin database\r\n\r\nEffects and Generators hold one small file per plugin (.lynxplugin). The folders here are the folders\r\nof the Browser's Plugin database, the Plugin picker and the plugin menus of the Mixer, the Channel Rack\r\nand the Add menu.\r\n\r\nYou can arrange them here, in the file manager:\r\n- make folders and subfolders (up to 4 levels) and move the files into them;\r\n- rename a file to rename the plugin in the menus;\r\n- delete a file to take the plugin out of the menus (it is not uninstalled).\r\n\r\nInstalled holds an entry for every plugin LYNX has; LYNX writes that folder again by itself. To bring a\r\nplugin back, or to add a scanned VST / CLAP plugin to a folder, copy its file from Installed into a\r\nfolder under Effects or Generators.\r\n\r\nLYNX reads the folders again when a plugin menu or the Browser opens.\r\n",
    );
}

// --- apply ------------------------------------------------------------------------------------------------------

fn apply_impl(root: &str, plugins: &[Plugin], state: &State, seen: &mut BTreeSet<String>, first: bool) -> Report {
    let mut r = Report::default();
    for instruments in [false, true] {
        let base = kind_folder(root, instruments);
        let _ = fs::create_dir_all(&base);
        let tree = read_kind(root, instruments);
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
                    if create_entry(root, p, want, &want_name) {
                        r.created += 1;
                        seen.insert(p.key.clone());
                    }
                }
                continue;
            };
            seen.insert(p.key.clone());
            let Some(want) = &want else {
                if !first && fs::remove_file(&f.path).is_ok() {
                    r.removed += 1;
                }
                continue;
            };
            let mut shown = f.shown_name();
            if shown == p.name {
                shown.clear();
            }
            let rename = shown != want_name;
            let to_move = f.folder != *want && !(f.folder.is_empty() && p.builtin && *want == p.default_folder && !state.folders.of.contains_key(&p.key));
            if !rename && !to_move {
                continue;
            }
            let dir = if to_move { folder_path(&base, want) } else { f.path.parent().unwrap_or(&base).to_path_buf() };
            let _ = fs::create_dir_all(&dir);
            if rename {
                let wanted = safe_file_name(if want_name.is_empty() { &p.name } else { &want_name });
                let same = !to_move && wanted.to_ascii_lowercase() == f.stem.to_ascii_lowercase();
                let stem = if same { wanted } else { free_stem(&dir, &wanted, &p.format) };
                let target = dir.join(format!("{stem}{ENTRY_EXTENSION}"));
                if same {
                    let _ = fs::rename(&f.path, &target);
                }
                if write_file(&target, &format_entry(&entry_of(p, &stem, &want_name))) {
                    if !same {
                        let _ = fs::remove_file(&f.path);
                    }
                    r.renamed += 1;
                    if to_move {
                        r.moved += 1;
                    }
                }
            } else {
                let stem = free_stem(&dir, &f.stem, &p.format);
                let mut e = f.entry.clone();
                if stem != f.stem {
                    e.shown = f.shown_name();
                    e.file = stem.clone();
                }
                let target = dir.join(format!("{stem}{ENTRY_EXTENSION}"));
                if fs::rename(&f.path, &target).is_ok() {
                    if stem != f.stem {
                        write_file(&target, &format_entry(&e));
                    }
                    r.moved += 1;
                }
            }
        }
        for folder in &set {
            let dir = folder_path(&base, folder);
            if !dir.is_dir() && fs::create_dir_all(&dir).is_ok() {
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
            if !dir.is_dir() {
                continue;
            }
            let mut left = Vec::new();
            if let Ok(rd) = fs::read_dir(&dir) {
                for e in rd.flatten() {
                    let path = e.path();
                    let mut entry = Entry::default();
                    if !path.is_dir() && is_entry_file(&path) && read_entry(&path, &mut entry) && !known.contains(&entry.key) {
                        left.push(path);
                    }
                }
            }
            for file in left {
                if fs::remove_file(file).is_ok() {
                    r.removed += 1;
                }
            }
            if fs::remove_dir(&dir).is_ok() {
                r.folders_removed += 1;
            }
        }
    }
    r.ok = true;
    r
}

// Disk → `state` (the view and the names of plugins without an entry are kept).
fn read_state(root: &str, plugins: &[Plugin], seen: &BTreeSet<String>, state: &mut State) {
    let mut out = State { folders: Folders { view: state.folders.view, ..Default::default() }, names: state.names.clone() };
    let mut dirs_now = BTreeSet::new();
    for instruments in [false, true] {
        let tree = read_kind(root, instruments);
        for (key, f) in &tree.entries {
            if !f.folder.is_empty() {
                out.folders.of.insert(key.clone(), f.folder.clone());
            }
        }
        let mut used = BTreeSet::new();
        for p in plugins.iter().filter(|p| p.instrument == instruments) {
            let Some(f) = tree.entries.get(&p.key) else {
                out.folders.of.remove(&p.key);
                if p.builtin && seen.contains(&p.key) {
                    out.folders.hidden.insert(p.key.clone());
                }
                continue;
            };
            if f.folder.is_empty() {
                out.folders.top.insert(p.key.clone());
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
        for folder in &used {
            let mut path = folder.as_str();
            while !path.is_empty() {
                out.folders.kind_mut(instruments).insert(path.to_owned());
                path = parent_folder(path);
            }
        }
    }
    *last_dirs().lock().unwrap().entry(root.to_owned()).or_default() = dirs_now;
    *state = out;
}

/// Disk → model. The first time the tree is made from `state`; after that `state` is replaced by what the tree says.
/// `installed_later` is kept for the C++ signature; the Rust port writes `Installed` synchronously (the C++ thread
/// only kept that work off the UI thread).
pub fn refresh(root: &str, plugins: &[Plugin], state: &mut State, installed_later: bool) -> Report {
    let mut r = Report::default();
    if root.is_empty() {
        return r;
    }
    for instruments in [false, true] {
        let dir = kind_folder(root, instruments);
        let _ = fs::create_dir_all(&dir);
        if !dir.is_dir() {
            return r;
        }
    }
    let (mut seen, indexed) = load_index(root);
    let before = seen.clone();
    let effects = read_kind(root, false);
    let generators = read_kind(root, true);
    if !indexed && effects.entries.is_empty() && generators.entries.is_empty() {
        r = apply_impl(root, plugins, state, &mut seen, true);
        r.migrated = true;
    } else {
        for p in plugins {
            let tree = if p.instrument { &generators } else { &effects };
            if tree.entries.contains_key(&p.key) {
                seen.insert(p.key.clone());
            } else if p.builtin && !seen.contains(&p.key) && create_entry(root, p, &p.default_folder, "") {
                seen.insert(p.key.clone());
                r.created += 1;
            }
        }
    }
    read_state(root, plugins, &seen, state);
    if !indexed || seen != before {
        save_index(root, &seen);
    }
    // shortcut: the C++ posts this to a writer thread when `installed_later`; the write is synchronous here, which
    // keeps the same final tree. A caller that needs the UI kept free can run refresh on its own thread.
    let _ = installed_later;
    {
        let _guard = installed_mutex().lock().unwrap();
        write_installed(root, plugins);
    }
    write_read_me(root);
    r.ok = true;
    r
}

/// The folder on disk of one of the Browser's own groups: "LYNX" = LYNX SHARE's default folder, "FL engines" / "VFX"
/// = their Installed format folder, "" = Installed/<kind>. A folder that is not there gives the nearest one that is.
pub fn group_folder(root: &str, instruments: bool, group: &str) -> String {
    finish_installed_writes();
    let _guard = installed_mutex().lock().unwrap();
    let installed = Path::new(root).join("Installed").join(if instruments { "Generators" } else { "Effects" });
    if group == "LYNX" {
        let own = folder_on_disk(root, instruments, LYNX_CATEGORY);
        if own.is_dir() {
            return path_text(&own);
        }
    }
    if !group.is_empty() {
        let format = installed.join(safe_file_name(group));
        if format.is_dir() {
            return path_text(&format);
        }
    }
    if installed.is_dir() { path_text(&installed) } else { root.to_owned() }
}

/// The entry file of a plugin: its place under Effects / Generators (the first A-Z), else its Installed entry; "" = none.
pub fn entry_file(root: &str, key: &str, instrument: bool) -> String {
    if root.is_empty() || key.is_empty() {
        return String::new();
    }
    let tree = read_kind(root, instrument);
    if let Some(f) = tree.entries.get(key) {
        return path_text(&f.path);
    }
    finish_installed_writes();
    let _guard = installed_mutex().lock().unwrap();
    let installed = Path::new(root).join("Installed").join(if instrument { "Generators" } else { "Effects" });
    let mut stack = vec![installed];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let path = e.path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            let mut entry = Entry::default();
            if is_entry_file(&path) && read_entry(&path, &mut entry) && entry.key == key && entry.instrument == instrument {
                return path_text(&path);
            }
        }
    }
    String::new()
}

/// Model → disk, after a change made in LYNX. Call [`refresh`] afterwards.
pub fn apply(root: &str, plugins: &[Plugin], state: &State) -> Report {
    let mut r = Report::default();
    if root.is_empty() || !Path::new(root).is_dir() {
        return r;
    }
    let (mut seen, indexed) = load_index(root);
    let before = seen.clone();
    r = apply_impl(root, plugins, state, &mut seen, false);
    if !indexed || seen != before {
        save_index(root, &seen);
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugin_folders::{add_folder, move_to_folder};

    fn temp_root(tag: &str) -> String {
        let dir = std::env::temp_dir().join(format!("lynx-plugindb190ba-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir.join("Plugin database").to_string_lossy().into_owned()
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

    fn entry_files(dir: &Path) -> usize {
        let mut n = 0;
        let mut stack = vec![dir.to_path_buf()];
        while let Some(d) = stack.pop() {
            let Ok(rd) = fs::read_dir(&d) else { continue };
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                } else if is_entry_file(&p) {
                    n += 1;
                }
            }
        }
        n
    }

    // tests/PluginDb190baTests.inc
    #[test]
    fn safe_file_names() {
        assert_eq!(safe_file_name("Pro-Q 3"), "Pro-Q 3");
        assert_eq!(safe_file_name("A/B\\C:D*E?F\"G<H>I|J"), "A_B_C_D_E_F_G_H_I_J");
        assert_eq!(safe_file_name("  name. . "), "name");
        assert_eq!(safe_file_name(""), "Plugin");
        assert_eq!(safe_file_name(" .. "), "Plugin");
        assert_eq!(safe_file_name("CON"), "_CON");
        assert_eq!(safe_file_name("nul.txt"), "_nul.txt");
        assert_eq!(safe_file_name("COM1"), "_COM1");
        assert_eq!(safe_file_name("Console"), "Console");
        assert_eq!(safe_file_name("tab\there"), "tab_here");
        assert_eq!(safe_file_name("Ré•verb 日本"), "Ré•verb 日本");
        let long: String = "é".repeat(100);
        let cut = safe_file_name(&long);
        assert_eq!(cut.len(), 120);
        assert_eq!(cut.as_bytes()[119] & 0xc0, 0x80);
    }

    #[test]
    fn entry_round_trip() {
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
        assert_eq!(back.key, "k");
        assert!(!back.instrument);
        assert!(!parse_entry("something else\nkey=k\n", &mut back));
        assert!(!parse_entry("LYNX plugin 1\nname=no key\n", &mut back));
    }

    #[test]
    fn first_run_makes_the_tree_from_the_settings() {
        let root = temp_root("first");
        let mut state = State::default();
        move_to_folder(&mut state.folders, false, "lynx:fx:Maximus", "Stock/Dynamics");
        move_to_folder(&mut state.folders, false, "VST3-ProQ-1234", "Third party");
        add_folder(&mut state.folders, true, "Empty one");
        state.names.insert("lynx:fx:Fruity Limiter".into(), "1_Limiter".into());
        state.folders.view = 2;
        let wanted = state.clone();

        let r = refresh(&root, &plugins(), &mut state, false);
        assert!(r.ok && r.migrated && r.created == 5);
        let fx = |rel: &str| kind_folder(&root, false).join(rel);
        let genf = |rel: &str| kind_folder(&root, true).join(rel);
        assert!(fx("Stock/Dynamics/Maximus.lynxplugin").exists());
        assert!(fx("Third party/Pro-Q 3.lynxplugin").exists());
        assert!(fx("Dynamics/1_Limiter.lynxplugin").exists());
        assert!(fx("LYNX SHARE/Facet EQ.lynxplugin").exists());
        assert!(genf("Synth classic/Sytrus.lynxplugin").exists());
        assert!(genf("Empty one").is_dir());
        assert!(Path::new(&root).join("database.index").exists() && Path::new(&root).join("Read me.txt").exists());
        assert_eq!(entry_files(&kind_folder(&root, false)), 4);
        assert_eq!(entry_files(&kind_folder(&root, true)), 1);
        assert!(Path::new(&root).join("Installed/Effects/VST3/Pro-Q 3.lynxplugin").exists());
        assert!(Path::new(&root).join("Installed/Effects/VST/Pro-Q 3.lynxplugin").exists());
        assert!(Path::new(&root).join("Installed/Generators/CLAP/Vital.lynxplugin").exists());
        assert!(Path::new(&root).join("Installed/Effects/LYNX/Facet EQ.lynxplugin").exists());
        assert_eq!(entry_files(&Path::new(&root).join("Installed")), 7);
        assert_eq!(state, wanted);
        assert_eq!(state.folders.view, 2);
        forget_session(&root);
        let _ = fs::remove_dir_all(Path::new(&root).parent().unwrap());
    }

    #[test]
    fn the_tree_is_what_counts_after_the_first_run() {
        let root = temp_root("tree");
        let mut state = State::default();
        refresh(&root, &plugins(), &mut state, false);
        // the user moves an entry in the file manager and deletes another
        let from = kind_folder(&root, false).join("Dynamics/Maximus.lynxplugin");
        let to_dir = kind_folder(&root, false).join("Mine");
        fs::create_dir_all(&to_dir).unwrap();
        fs::rename(&from, to_dir.join("Maximus.lynxplugin")).unwrap();
        let limiter = kind_folder(&root, false).join("Dynamics/Fruity Limiter.lynxplugin");
        fs::remove_file(&limiter).unwrap();
        forget_session(&root);
        refresh(&root, &plugins(), &mut state, false);
        assert_eq!(state.folders.of.get("lynx:fx:Maximus").map(String::as_str), Some("Mine"));
        assert!(state.folders.hidden.contains("lynx:fx:Fruity Limiter"));
        assert!(state.folders.effects.contains("Mine"));
        // apply puts the model back: the hidden one stays out, the folder is made
        let r = apply(&root, &plugins(), &state);
        assert!(r.ok);
        assert!(kind_folder(&root, false).join("Mine/Maximus.lynxplugin").exists());
        assert!(!kind_folder(&root, false).join("Dynamics/Fruity Limiter.lynxplugin").exists());
        forget_session(&root);
        let _ = fs::remove_dir_all(Path::new(&root).parent().unwrap());
    }

    #[test]
    fn entry_file_and_group_folder_find_the_entries() {
        let root = temp_root("find");
        let mut state = State::default();
        refresh(&root, &plugins(), &mut state, false);
        let filed = entry_file(&root, "lynx:fx:Maximus", false);
        assert!(filed.ends_with("Dynamics/Maximus.lynxplugin"));
        let unfiled = entry_file(&root, "VST-ProQ-99", false);
        assert!(unfiled.contains("Installed") && unfiled.ends_with("Pro-Q 3.lynxplugin"));
        assert_eq!(entry_file(&root, "no-such", false), "");
        assert!(group_folder(&root, false, "LYNX").ends_with("LYNX SHARE"));
        assert!(group_folder(&root, false, "VST3").ends_with("Installed/Effects/VST3"));
        assert!(group_folder(&root, false, "").ends_with("Installed/Effects"));
        forget_session(&root);
        let _ = fs::remove_dir_all(Path::new(&root).parent().unwrap());
    }
}

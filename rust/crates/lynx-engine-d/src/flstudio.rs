//! Where FL Studio is on this computer, and what it was told about its folders. Port of the pure
//! decision part of `src/engine/FlStudio.{h,cpp}`: `FlStudioInstall` (`found`, `name`,
//! `pluginDatabase`), `hasData`, `existingFolder`, the platform candidate folders, `probeFlStudio`'s
//! precedence (variable, setting, registry, newest detected folder), FL's user and shared data
//! folders, its VST folders, `detectFlFolders` and the `flQuestion` stamp `findFlStudio` caches on.
//!
//! Boundary: the worker thread and the answer cache of `findFlStudio` (a slow drive never holds
//! the window), the registry itself, the settings file and the mounted-drive scan
//! (`flinstall::onMountedDrives`) are the caller's. [`FlEnv`] carries their answers and
//! [`FlFiles`] the file system, so the decisions stay testable without a disk.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use lynx_core::song::channel::{ForeignPlugin, ForeignPluginFormat};
use lynx_core::song::values::PluginOutputRoute;
use lynx_formats::flp::EventReader;

/// The platform branches of the C++ (`JUCE_WINDOWS`, `JUCE_MAC`, the rest).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    Windows,
    Mac,
    Linux,
}

/// How an installation was found (`FlStudioInstall::Source`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Source {
    #[default]
    None,
    Variable,
    Setting,
    Detected,
}

/// The FL Studio installation on this PC, as FL itself records it (read-only).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FlStudioInstall {
    /// e.g. `C:\Program Files\Image-Line\FL Studio 2026` (`%FLStudioFactoryData%`).
    pub install_dir: PathBuf,
    /// e.g. `Documents\Image-Line\FL Studio` (`%FLStudioUserData%`).
    pub user_data: PathBuf,
    /// e.g. `Documents\Image-Line` (FL's "Shared data").
    pub shared_data: PathBuf,
    /// The plugin folders FL is configured with (existing ones).
    pub vst_folders: Vec<String>,
    pub source: Source,
}

impl FlStudioInstall {
    pub fn found(&self, files: &dyn FlFiles) -> bool {
        files.is_dir(&self.install_dir) || files.is_dir(&self.user_data)
    }

    pub fn name(&self, files: &dyn FlFiles) -> String {
        if files.is_dir(&self.install_dir) {
            self.install_dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
        } else {
            "FL Studio".into()
        }
    }

    /// FL's list of the plugins it found on this PC (`Presets\Plugin database\Installed`).
    pub fn plugin_database(&self) -> PathBuf {
        self.user_data.join("Presets").join("Plugin database").join("Installed")
    }
}

/// Everything the C++ reads from the environment, the registry and the settings file.
#[derive(Clone, Debug, Default)]
pub struct FlEnv {
    pub platform: Platform,
    /// Environment variables (name → value, untrimmed).
    pub variables: BTreeMap<String, String>,
    /// The saved Settings › Files › FL Studio folder (the file's text).
    pub setting: String,
    /// Registry values (key → value); the C++ tries HKCU then HKLM, which the caller does.
    pub registry: BTreeMap<String, String>,
    pub home: PathBuf,
    pub documents: PathBuf,
    pub logon_name: String,
    /// The installations `flinstall::onMountedDrives` finds on mounted drives.
    pub mounted: Vec<String>,
    /// The platform's global applications folder (Program Files, /Applications).
    pub applications: PathBuf,
}

impl Default for Platform {
    fn default() -> Self {
        Platform::Linux
    }
}

impl FlEnv {
    pub fn var(&self, name: &str) -> String {
        self.variables.get(name).cloned().unwrap_or_default()
    }

    fn registry_value(&self, key: &str) -> String {
        self.registry.get(key).map(|v| v.trim().to_string()).unwrap_or_default()
    }

    fn setting_folder(&self) -> String {
        self.setting.trim().to_string()
    }
}

/// The file system calls the search needs. Never writes.
pub trait FlFiles {
    fn is_dir(&self, path: &Path) -> bool;
    /// The direct child folders of `folder` (empty when it cannot be listed).
    fn list_dirs(&self, folder: &Path) -> Vec<PathBuf>;
}

/// The real file system.
pub struct RealFiles;

impl FlFiles for RealFiles {
    fn is_dir(&self, path: &Path) -> bool {
        !path.as_os_str().is_empty() && path.is_dir()
    }

    fn list_dirs(&self, folder: &Path) -> Vec<PathBuf> {
        let Ok(entries) = std::fs::read_dir(folder) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for entry in entries.flatten() {
            if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                out.push(entry.path());
            }
        }
        out.sort();
        out
    }
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn name_text(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn equals_ignore_case(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

fn add_unique(list: &mut Vec<String>, value: String) {
    if !list.iter().any(|v| equals_ignore_case(v, &value)) {
        list.push(value);
    }
}

// juce::File::isAbsolutePath for the modelled platform: a Windows drive or UNC path counts even
// when this build runs on a POSIX system (the tests model a Windows computer).
fn is_absolute(path: &str, platform: Platform) -> bool {
    if Path::new(path).is_absolute() {
        return true;
    }
    if platform != Platform::Windows {
        return false;
    }
    let bytes = path.as_bytes();
    (bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && (bytes[2] == b'\\' || bytes[2] == b'/'))
        || path.starts_with("\\\\")
}

/// A folder named by `path` that is there (`existingFolder`): "" or a relative path is none.
pub fn existing_folder(path: &str, files: &dyn FlFiles, platform: Platform) -> Option<PathBuf> {
    if path.is_empty() || !is_absolute(path, platform) {
        return None;
    }
    let folder = PathBuf::from(path);
    files.is_dir(&folder).then_some(folder)
}

// the same folder spelled with another case (`existingPathIgnoringCase`): each part is matched
// against a real child of the part before it
fn existing_dir_ignoring_case(files: &dyn FlFiles, path: &Path) -> Option<PathBuf> {
    if files.is_dir(path) {
        return Some(path.to_path_buf());
    }
    let parent = existing_dir_ignoring_case(files, path.parent()?)?;
    let name = path.file_name()?;
    files
        .list_dirs(&parent)
        .into_iter()
        .find(|child| child.file_name().map(|n| n.to_string_lossy().eq_ignore_ascii_case(&name.to_string_lossy())).unwrap_or(false))
}

/// Data next to the installation's program (`hasData`). On Windows only the exact name counts;
/// elsewhere a Windows drive mounted on a case-sensitive file system may spell it "data".
pub fn has_data(install: &Path, files: &dyn FlFiles, platform: Platform) -> bool {
    if install.as_os_str().is_empty() {
        return false;
    }
    if files.is_dir(&install.join("Data")) {
        return true;
    }
    if platform == Platform::Windows {
        return false;
    }
    existing_dir_ignoring_case(files, &install.join("Data")).is_some()
}

/// drive C: of the Wine prefix (`$WINEPREFIX`, else `~/.wine`), where a Windows FL Studio would be
/// installed on Linux.
pub fn wine_drive_c(env: &FlEnv) -> PathBuf {
    let prefix = env.var("WINEPREFIX");
    let root = if !prefix.is_empty() && Path::new(&prefix).is_absolute() {
        PathBuf::from(prefix)
    } else {
        env.home.join(".wine")
    };
    root.join("drive_c")
}

/// The "FL Studio*" folders that may hold an installation (each must contain Data to count).
pub fn fl_studio_candidates(env: &FlEnv, files: &dyn FlFiles) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    match env.platform {
        Platform::Windows => {
            let image_line = env.applications.join("Image-Line");
            dirs.extend(files.list_dirs(&image_line).into_iter().filter(|d| name_text(d).starts_with("FL Studio")));
        }
        Platform::Mac => {
            for app in files.list_dirs(&env.applications).into_iter().filter(|d| {
                let name = name_text(d);
                name.starts_with("FL Studio") && name.ends_with(".app")
            }) {
                dirs.push(app.join("Contents").join("Resources").join("FL"));
            }
        }
        Platform::Linux => {
            let drive_c = wine_drive_c(env);
            for programs in ["Program Files/Image-Line", "Program Files (x86)/Image-Line"] {
                dirs.extend(
                    files
                        .list_dirs(&drive_c.join(programs))
                        .into_iter()
                        .filter(|d| name_text(d).starts_with("FL Studio")),
                );
            }
        }
    }
    dirs
}

/// Where FL Studio is and which folders it uses (`probeFlStudio`): `LYNX_FL_INSTALL`, then the
/// setting, then the registry, then the newest detected folder. `LYNX_NO_FL` (not "" or "0")
/// answers nothing at all; a variable or setting whose folder is gone is passed over, not
/// forgotten (the caller keeps the setting).
pub fn probe_fl_studio(env: &FlEnv, files: &dyn FlFiles) -> FlStudioInstall {
    let mut fl = FlStudioInstall::default();
    let no_fl = env.var("LYNX_NO_FL");
    let no_fl = no_fl.trim();
    if !no_fl.is_empty() && no_fl != "0" {
        return fl;
    }

    fl.install_dir = existing_folder(&env.var("LYNX_FL_INSTALL"), files, env.platform).unwrap_or_default();
    fl.source = Source::Variable;
    if !has_data(&fl.install_dir, files, env.platform) {
        fl.install_dir = existing_folder(&env.setting_folder(), files, env.platform).unwrap_or_default();
        fl.source = Source::Setting;
    }
    if !has_data(&fl.install_dir, files, env.platform) {
        fl.install_dir = existing_folder(&env.registry_value("Software\\Image-Line\\Shared\\Paths\\Install path"), files, env.platform).unwrap_or_default();
        fl.source = Source::Detected;
    }
    if !has_data(&fl.install_dir, files, env.platform) {
        fl.install_dir = PathBuf::new();
        for dir in fl_studio_candidates(env, files) {
            if has_data(&dir, files, env.platform) && name_text(&dir) > name_text(&fl.install_dir) {
                fl.install_dir = dir;
            }
        }
        if fl.install_dir.as_os_str().is_empty() {
            fl.source = Source::None;
        }
    }

    // a test hook: LYNX_FL_USER_DATA stands in for FL's user data folder
    if let Some(test_folder) = existing_folder(&env.var("LYNX_FL_USER_DATA"), files, env.platform) {
        fl.user_data = test_folder;
    }

    // user data: "Shared data" (possibly under OneDrive) + "FL Studio"
    fl.shared_data = existing_folder(&env.registry_value("Software\\Image-Line\\Shared\\Paths\\Shared data"), files, env.platform).unwrap_or_default();
    if !files.is_dir(&fl.user_data) {
        let user = fl.shared_data.join("FL Studio");
        if files.is_dir(&fl.shared_data) && files.is_dir(&user) {
            fl.user_data = user;
        }
    }
    if !files.is_dir(&fl.user_data) {
        let user = env.documents.join("Image-Line").join("FL Studio");
        if files.is_dir(&user) {
            fl.user_data = user;
        }
    }
    if env.platform == Platform::Linux && !files.is_dir(&fl.user_data) {
        let drive_c = wine_drive_c(env);
        for users in [drive_c.join("users").join(&env.logon_name), drive_c.join("users").join("steamuser")] {
            let user = users.join("Documents").join("Image-Line").join("FL Studio");
            if files.is_dir(&user) {
                fl.user_data = user;
                break;
            }
        }
    }

    // Shared data without FL's key (a Wine prefix, a test folder): the folder holding user data
    if !files.is_dir(&fl.shared_data) && files.is_dir(&fl.user_data) && equals_ignore_case(&name_text(&fl.user_data), "FL Studio") {
        fl.shared_data = fl.user_data.parent().map(Path::to_path_buf).unwrap_or_default();
    }
    if !files.is_dir(&fl.shared_data) {
        let shared = env.documents.join("Image-Line");
        if files.is_dir(&shared) {
            fl.shared_data = shared;
        }
    }

    // the plugin folders FL was told about
    for key in [
        "Software\\Image-Line\\Shared\\Paths\\VST plugins",
        "Software\\Image-Line\\Shared\\Plugins\\FL Studio\\VstDir64",
        "Software\\Image-Line\\Shared\\Plugins\\FL Studio\\VstDir",
    ] {
        for part in tokens(&env.registry_value(key)) {
            if let Some(folder) = existing_folder(&part, files, env.platform) {
                add_unique(&mut fl.vst_folders, text(&folder));
            }
        }
    }

    fl
}

// juce::StringArray::fromTokens (value, ";", "\""): split on ; outside quotes, then trim.
fn tokens(value: &str) -> Vec<String> {
    let mut out = Vec::new();
    let (mut current, mut quoted) = (String::new(), false);
    for c in value.chars() {
        match c {
            '"' => quoted = !quoted,
            ';' if !quoted => {
                out.push(current.trim().to_string());
                current.clear();
            }
            _ => current.push(c),
        }
    }
    out.push(current.trim().to_string());
    out
}

/// The installations Detect finds: the registry's, the usual folders and mounted drives.
pub fn detect_fl_folders(env: &FlEnv, files: &dyn FlFiles) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(folder) = existing_folder(&env.registry_value("Software\\Image-Line\\Shared\\Paths\\Install path"), files, env.platform) {
        if has_data(&folder, files, env.platform) {
            out.push(text(&folder));
        }
    }
    for dir in fl_studio_candidates(env, files) {
        if has_data(&dir, files, env.platform) {
            add_unique(&mut out, text(&dir));
        }
    }
    for dir in &env.mounted {
        add_unique(&mut out, dir.clone());
    }
    out
}

/// The folder `LYNX_FL_INSTALL` names ("" when the variable is not set).
pub fn fl_folder_variable(env: &FlEnv) -> String {
    env.var("LYNX_FL_INSTALL").trim().to_string()
}

/// What an answer depends on besides the disk: another value means another question.
pub fn fl_question(env: &FlEnv) -> String {
    let mut q: Vec<String> = ["LYNX_NO_FL", "LYNX_FL_INSTALL", "LYNX_FL_USER_DATA", "WINEPREFIX"]
        .iter()
        .map(|name| env.var(name))
        .collect();
    q.push(env.setting_folder());
    q.join("\n")
}

/// Whether two answers are the same (the finder keeps the last one).
pub fn same(a: &FlStudioInstall, b: &FlStudioInstall) -> bool {
    a.install_dir == b.install_dir
        && a.user_data == b.user_data
        && a.shared_data == b.shared_data
        && a.vst_folders == b.vst_folders
        && a.source == b.source
}

// --- findFlStudio's worker and answer cache (FlFinder / startLooking) ----------------------------------------------

/// The wait a caller gets without asking: `flStudioWaitMs`.
pub const FL_STUDIO_WAIT_MS: i32 = 800;
/// An answer older than this is looked at again in the background.
pub const REFRESH_MS: u64 = 5000;

/// What a caller does after [`Finder::ask`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AskAction {
    /// The answer is known (a refresh may have started in the background).
    Answer(FlStudioInstall),
    /// Wait for this look to end ([`Finder::finish`] with this turn, or [`Finder::timed_out`]).
    Wait(u32),
    /// This question already timed out once: go on without FL.
    NoWait,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    pub action: AskAction,
    /// The turn of a look started by this call (the worker runs it).
    pub started: Option<u32>,
}

/// The state `findFlStudio` keeps between calls (`FlFinder`), without its mutex/thread: one look
/// at a time, the newest turn wins, and an answer is refreshed after [`REFRESH_MS`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Finder {
    question: String,
    answer: FlStudioInstall,
    known: bool,
    looking: bool,
    waited_out: bool,
    turn: u32,
    answered_ms: u64,
}

impl Finder {
    pub fn question(&self) -> &str {
        &self.question
    }

    pub fn answer(&self) -> &FlStudioInstall {
        &self.answer
    }

    pub fn known(&self) -> bool {
        self.known
    }

    pub fn looking(&self) -> bool {
        self.looking
    }

    pub fn waited_out(&self) -> bool {
        self.waited_out
    }

    pub fn turn(&self) -> u32 {
        self.turn
    }

    // (the lock held) begin a look: one newer worker, older ones are ignored when they return
    fn start_looking(&mut self) -> u32 {
        self.looking = true;
        self.turn = self.turn.wrapping_add(1);
        self.turn
    }

    /// The deciding half of `findFlStudio` under its lock: switch to a new question (its old
    /// answer is dropped), refresh an answer older than [`REFRESH_MS`], answer at once when
    /// known, or wait. A question that already timed out is not waited for again unless the
    /// caller allows more than [`FL_STUDIO_WAIT_MS`] (an import does).
    pub fn ask(&mut self, question: &str, wait_ms: i32, now_ms: u64) -> Ask {
        let mut start = false;
        if question != self.question {
            self.question = question.to_string();
            self.known = false;
            self.waited_out = false;
            self.answer = FlStudioInstall::default();
            start = true;
        }
        if self.known {
            if !self.looking && now_ms.saturating_sub(self.answered_ms) > REFRESH_MS {
                start = true; // (the next caller gets what it finds)
            }
            let started = if start { Some(self.start_looking()) } else { None };
            return Ask { action: AskAction::Answer(self.answer.clone()), started };
        }
        let started = if start { Some(self.start_looking()) } else { None };
        if self.waited_out && wait_ms <= FL_STUDIO_WAIT_MS {
            return Ask { action: AskAction::NoWait, started };
        }
        Ask { action: AskAction::Wait(self.turn), started }
    }

    /// The worker's answer (`startLooking`'s thread body): `None` when a newer look replaced it.
    /// `Some(changed)` says whether the caller must announce a change: a late answer after a
    /// wait had given up counts, and so does a different answer than the known one.
    pub fn finish(&mut self, turn: u32, found: FlStudioInstall, now_ms: u64) -> Option<bool> {
        if turn != self.turn {
            return None;
        }
        let changed = self.waited_out || (self.known && !same(&self.answer, &found));
        self.answer = found;
        self.known = true;
        self.looking = false;
        self.waited_out = false;
        self.answered_ms = now_ms;
        Some(changed)
    }

    /// The wait ended without an answer: the next call for this question does not wait again.
    pub fn timed_out(&mut self, turn: u32) {
        if turn == self.turn {
            self.waited_out = true;
        }
    }
}

// --- readFlPluginDatabase's decisions (the parsers and cache format are the caller's) ---------------------------------

/// The largest plugin-database file that is read (as in the C++).
pub const PLUGIN_DB_FILE_LIMIT: i64 = 8 * 1024 * 1024;

/// A database file's listing: what the cache is keyed by.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct FileStamp {
    pub path: String,
    pub size: i64,
    /// Milliseconds since 1970.
    pub modified: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DbFormat {
    /// A channel/effect preset (FL's Fruity Wrapper record).
    Fst,
    /// The text description.
    Nfo,
}

/// One file of FL's plugin database, as listed and read by the caller.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DbFile {
    pub path: String,
    pub size: i64,
    pub modified: i64,
    pub format: DbFormat,
    /// `None` = the file could not be read.
    pub bytes: Option<Vec<u8>>,
}

/// A plugin database entry: what the caller's parser fills in and its database merges.
pub trait PluginEntry: Clone + Default {
    fn set_source(&mut self, source: &str);
    fn set_role(&mut self, role: i32);
}

/// FL's plugin database (`FlPluginDb`): entries are added in visit order.
pub trait PluginDb {
    type Entry;
    fn add(&mut self, entry: Self::Entry);
}

/// The between-starts cache (`FlPluginDbCache`): kept entries per file stamp, and its text.
pub trait PluginDbCache {
    type Entry;
    fn find(&self, stamp: &FileStamp) -> Option<&[Self::Entry]>;
    fn put(&mut self, stamp: FileStamp, entries: Vec<Self::Entry>);
    fn len(&self) -> usize;
    fn serialise(&self) -> String;
}

/// The format parsers (`parseFlPluginFst` / `parseFlPluginNfo`), which live outside this crate.
pub trait PluginParsers {
    type Entry;
    fn parse_fst(&self, bytes: &[u8], out: &mut Self::Entry) -> bool;
    fn parse_nfo(&self, bytes: &[u8], source: &str) -> Vec<Self::Entry>;
}

/// What one read did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReadStats {
    /// Files looked at (skipped ones are not counted).
    pub files: usize,
    /// A file was read and kept.
    pub changed: bool,
    /// The old cache failed its seal (the caller's verdict).
    pub damaged: bool,
    /// The cache must be written again.
    pub write_cache: bool,
}

/// The last part of a path, either separator (a Windows path on Linux too).
fn base_name(path: &str) -> &str {
    match path.rfind(['\\', '/']) {
        Some(i) => &path[i + 1..],
        None => path,
    }
}

/// `ps_file_type`'s fallback from the folder: Generators = 2, Effects = 1, else 0.
pub fn role_under(path: &str) -> i32 {
    let under = |sub: &str| path.contains(&format!("\\{sub}\\")) || path.contains(&format!("/{sub}/"));
    if under("Generators") {
        2
    } else if under("Effects") {
        1
    } else {
        0
    }
}

/// The decisions of `readFlPluginDatabase`: `files` are in the C++ visit order (`*.fst` then
/// `*.nfo`), `cached` is the parsed old cache (with the caller's seal verdict in `damaged`).
/// Returns the new cache and what happened; the caller seals [PluginDbCache::serialise] and
/// writes it when [`ReadStats::write_cache`] is set. An entry's parser output goes to `db`.
pub fn read_plugin_database<D, C, P>(
    folder_exists: bool,
    files: &[DbFile],
    cache_given: bool,
    cached: &C,
    damaged: bool,
    db: &mut D,
    parsers: &P,
) -> (C, ReadStats)
where
    D: PluginDb,
    D::Entry: PluginEntry,
    C: PluginDbCache<Entry = D::Entry> + Default,
    P: PluginParsers<Entry = D::Entry>,
{
    let mut next = C::default();
    let mut count = 0;
    let mut changed = false;
    if folder_exists {
        for file in files {
            let name = base_name(&file.path);
            if name.eq_ignore_ascii_case("VerifiedIDs.nfo") || file.size > PLUGIN_DB_FILE_LIMIT {
                continue;
            }
            count += 1;
            let stamp = FileStamp { path: file.path.clone(), size: file.size, modified: file.modified };
            let mut keep = cache_given;
            let mut found: Vec<D::Entry>;
            if let Some(kept) = cached.find(&stamp) {
                found = kept.to_vec();
            } else {
                found = Vec::new();
                let read;
                match file.format {
                    DbFormat::Fst => {
                        let mut entry = D::Entry::default();
                        entry.set_source(&stamp.path);
                        entry.set_role(role_under(&stamp.path));
                        read = match &file.bytes {
                            // the C++ parses only a file it loaded, even when its size changed
                            Some(bytes) => {
                                if parsers.parse_fst(bytes, &mut entry) {
                                    found.push(entry);
                                }
                                bytes.len() as i64 == stamp.size
                            }
                            None => false,
                        };
                    }
                    DbFormat::Nfo => {
                        let bytes = file.bytes.as_deref().unwrap_or(&[]);
                        read = file.bytes.as_ref().map(|b| b.len() as i64 == stamp.size).unwrap_or(false);
                        found = parsers.parse_nfo(bytes, &stamp.path);
                    }
                }
                keep = keep && read;
                changed = changed || keep;
            }
            for entry in &found {
                db.add(entry.clone());
            }
            if keep {
                next.put(stamp, found);
            }
        }
    }
    let write_cache = cache_given && (changed || damaged || next.len() != cached.len());
    (next, ReadStats { files: count, changed, damaged, write_cache })
}

// --- the .nfo / .fst parsers (FlPluginDb.cpp, FlWrapper.cpp) --------------------------------------------------------

/// One FL plugin-database entry (`FlPluginDbEntry`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FlPluginEntry {
    pub name: String,
    pub vendor: String,
    /// The plugin binary FL loads (`.dll`, `.vst3`, `.clap`).
    pub path: String,
    /// The database file this came from (diagnostics).
    pub source: String,
    pub format: ForeignPluginFormat,
    /// 0 unknown, 1 effect, 2 generator (FL's `ps_file_type`).
    pub role: i32,
    pub class_id: [u8; 16],
    pub has_class_id: bool,
    pub clap_id: String,
    pub vst2_id: u32,
}

impl PluginEntry for FlPluginEntry {
    fn set_source(&mut self, source: &str) {
        self.source = source.to_string();
    }
    fn set_role(&mut self, role: i32) {
        self.role = role;
    }
}

fn lower(s: &str) -> String {
    s.to_ascii_lowercase()
}

fn trim(s: &str) -> &str {
    s.trim_matches([' ', '\t', '\r', '\n'])
}

// backslashes, lower case, no trailing separator: two spellings of one Windows path compare equal
fn path_key(s: &str) -> String {
    let mut s = s.replace('/', "\\");
    while s.ends_with('\\') {
        s.pop();
    }
    lower(&s)
}

fn entry_file_name(path: &str) -> &str {
    match path.rfind(['\\', '/']) {
        Some(i) => &path[i + 1..],
        None => path,
    }
}

fn entry_stem(path: &str) -> &str {
    let name = entry_file_name(path);
    match name.rfind('.') {
        Some(i) if i > 0 => &name[..i],
        _ => name,
    }
}

fn hex_digit(c: char) -> i32 {
    match c {
        '0'..='9' => c as i32 - '0' as i32,
        'a'..='f' => c as i32 - 'a' as i32 + 10,
        'A'..='F' => c as i32 - 'A' as i32 + 10,
        _ => -1,
    }
}

// "{01234567-89AB-...}" or 32 hex digits → 16 bytes in the order written
fn parse_guid(text: &str, out: &mut [u8; 16]) -> bool {
    let mut hex = String::new();
    for c in text.chars() {
        if hex_digit(c) >= 0 {
            hex.push(c);
        } else if c != '{' && c != '}' && c != '-' && c != ' ' {
            return false;
        }
    }
    if hex.len() != 32 {
        return false;
    }
    let bytes = hex.as_bytes();
    for i in 0..16 {
        out[i] = (hex_digit(bytes[2 * i] as char) * 16 + hex_digit(bytes[2 * i + 1] as char)) as u8;
    }
    out.iter().any(|&b| b != 0)
}

/// The plugin format from a binary's extension: `.vst3`, `.clap`, `.dll` (else none).
pub fn plugin_format_from_path(path: &str) -> ForeignPluginFormat {
    let p = lower(trim(path));
    if p.ends_with(".vst3") {
        ForeignPluginFormat::Vst3
    } else if p.ends_with(".clap") {
        ForeignPluginFormat::Clap
    } else if p.ends_with(".dll") {
        ForeignPluginFormat::Vst2
    } else {
        ForeignPluginFormat::None
    }
}

fn is_plugin_binary(value: &str) -> bool {
    plugin_format_from_path(value) != ForeignPluginFormat::None && value.contains(['\\', '/'])
}

/// An `.nfo` of FL's plugin database: `key=value` lines, one entry per indexed file that names a
/// plugin binary. `role` falls back to the Effects / Generators folder.
pub fn parse_fl_plugin_nfo(text: &str, source_path: &str) -> Vec<FlPluginEntry> {
    let mut values: BTreeMap<String, String> = BTreeMap::new();
    for line in text.lines() {
        let Some(eq) = line.find('=') else { continue };
        values.insert(lower(trim(&line[..eq])), trim(&line[eq + 1..]).to_string());
    }

    let folder = path_key(source_path);
    let folder_role = if folder.contains("\\generators\\") {
        2
    } else if folder.contains("\\effects\\") {
        1
    } else {
        0
    };

    // indexed keys: ps_file_<field>_<N>
    let mut files: BTreeMap<i32, BTreeMap<String, String>> = BTreeMap::new();
    for (key, value) in &values {
        let Some(rest) = key.strip_prefix("ps_file_") else { continue };
        let Some(under) = rest.rfind('_') else { continue };
        let index = &rest[under + 1..];
        if index.is_empty() || !index.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let Ok(index) = index.parse::<i32>() else { continue };
        files.entry(index).or_default().insert(rest[..under].to_string(), value.clone());
    }

    let mut out = Vec::new();
    for fields in files.values() {
        let mut e = FlPluginEntry::default();
        // the binary: any *name* field holding a plugin path
        for field in ["filename", "name", "path"] {
            if let Some(value) = fields.get(field) {
                if is_plugin_binary(value) {
                    e.path = value.clone();
                    break;
                }
            }
        }
        if e.path.is_empty() {
            for (field, value) in fields {
                if field.contains("name") && is_plugin_binary(value) {
                    e.path = value.clone();
                    break;
                }
            }
        }
        if e.path.is_empty() {
            continue;
        }

        e.format = plugin_format_from_path(&e.path);
        e.source = source_path.to_string();
        e.vendor = fields.get("vendorname").cloned().unwrap_or_default();
        e.name = match fields.get("pluginname") {
            Some(name) if !name.is_empty() => name.clone(),
            _ => values.get("ps_name").cloned().unwrap_or_default(),
        };
        if e.name.is_empty() {
            e.name = entry_stem(&e.path).to_string();
        }
        let type_ = fields.get("type").map(String::as_str).unwrap_or("");
        e.role = if type_ == "1" {
            1
        } else if type_ == "2" {
            2
        } else {
            folder_role
        };
        if let Some(guid) = fields.get("guid") {
            e.has_class_id = parse_guid(guid, &mut e.class_id);
        }
        if let Some(magic) = fields.get("magic") {
            if !magic.is_empty() {
                let m = magic.as_bytes();
                if m.len() == 4 {
                    e.vst2_id = (m[0] as u32) << 24 | (m[1] as u32) << 16 | (m[2] as u32) << 8 | m[3] as u32;
                } else if m.len() <= 10 && m.iter().all(|b| b.is_ascii_digit()) {
                    e.vst2_id = magic.parse::<u32>().unwrap_or(0);
                }
            }
        }
        out.push(e);
    }
    out
}

fn u32_at(data: &[u8], offset: usize) -> u32 {
    if offset + 4 <= data.len() {
        u32::from_le_bytes([data[offset], data[offset + 1], data[offset + 2], data[offset + 3]])
    } else {
        0
    }
}

fn i32_at(data: &[u8], offset: usize) -> i32 {
    u32_at(data, offset) as i32
}

// walks {u32 id, u64 size, data}; stops at a truncated record
fn for_each_record(data: &[u8], mut f: impl FnMut(u32, &[u8])) {
    let mut pos = 0;
    while data.len() - pos >= 12 {
        let id = u32_at(data, pos);
        let size = u64::from_le_bytes([
            data[pos + 4],
            data[pos + 5],
            data[pos + 6],
            data[pos + 7],
            data[pos + 8],
            data[pos + 9],
            data[pos + 10],
            data[pos + 11],
        ]) as usize;
        pos += 12;
        if size > data.len() - pos {
            return;
        }
        f(id, &data[pos..pos + size]);
        pos += size;
    }
}

// unterminated text: UTF-8 from version 9 on; before that ANSI (Latin-1 in ASCII)
fn wrapper_text(p: &[u8], utf8: bool) -> String {
    let bytes: Vec<u8> = p.iter().take_while(|&&c| c != 0).copied().collect();
    if utf8 {
        String::from_utf8_lossy(&bytes).into_owned()
    } else {
        bytes.iter().map(|&c| c as char).collect()
    }
}

/// FL's "Fruity Wrapper" record (`parseFlWrapper`): the plugin a channel or effect preset is for.
pub fn parse_fl_wrapper(blob: &[u8]) -> Option<ForeignPlugin> {
    if blob.len() < 4 {
        return None;
    }
    let version = u32_at(blob, 0);
    if !(5..=12).contains(&version) {
        return None;
    }
    let utf8 = version >= 9;
    let mut plugin_type: u32 = 0xFFFF_FFFF;
    let mut out = ForeignPlugin { wrapper_version: version, ..Default::default() };
    for_each_record(&blob[4..], |id, p| match id {
        0x32 => {
            if p.len() >= 4 {
                plugin_type = u32_at(p, 0);
            }
        }
        0x33 => {
            if p.len() >= 4 {
                out.vst2_id = u32_at(p, 0);
            }
        }
        0x34 => {
            if p.len() >= 16 {
                out.class_id.copy_from_slice(&p[..16]);
                out.has_class_id = out.class_id.iter().any(|&b| b != 0);
            }
        }
        0x3A => out.clap_id = wrapper_text(p, utf8),
        0x36 => out.name = wrapper_text(p, utf8),
        0x37 => out.path = wrapper_text(p, utf8),
        0x35 => out.state = p.to_vec(),
        0x01 => {
            if p.len() >= 8 {
                out.midi_in_port = i32_at(p, 0);
                out.midi_out_port = i32_at(p, 4);
            }
            if p.len() >= 12 {
                out.bend_range = i32_at(p, 8);
            }
        }
        0x02 => {
            if p.len() >= 17 {
                out.wrapper_flags = u32_at(p, 9);
                out.fixed_options = u32_at(p, 13);
                out.has_wrapper_options = true;
                if p.len() >= 25 {
                    out.wrapper_flags2 = u32_at(p, 21);
                    out.has_wrapper_flags2 = true;
                }
            }
        }
        0x1F | 0x20 => {
            let list = if id == 0x1F { &mut out.input_routes } else { &mut out.output_routes };
            list.clear();
            let mut k = 0;
            while k + 12 <= p.len() && list.len() < 256 {
                let offset = i32_at(p, k).clamp(-999, 999);
                let active = if u32_at(p, k + 4) != 0 { 1 } else { 0 };
                list.push(PluginOutputRoute { offset, active });
                k += 12;
            }
            out.has_routes = true;
        }
        _ => {}
    });
    out.format = match plugin_type {
        0 | 4 => ForeignPluginFormat::Vst2,
        7 | 8 => ForeignPluginFormat::Vst3,
        11 | 12 => ForeignPluginFormat::Clap,
        0xFFFF_FFFF => return None,
        _ => ForeignPluginFormat::Other,
    };
    Some(out)
}

/// An `.fst` of FL's plugin database: FL's preset whose 0xD5 record holds the wrapper. Fills the
/// plugin fields of `out` (its source and role stay), as the C++ does.
pub fn parse_fl_plugin_fst(bytes: &[u8], out: &mut FlPluginEntry) -> bool {
    let Ok(mut reader) = EventReader::new(bytes) else { return false };
    loop {
        let event = match reader.next() {
            Ok(Some(event)) => event,
            _ => return false,
        };
        if event.id != 0xD5 || event.data.len() < 16 {
            continue;
        }
        let Some(plugin) = parse_fl_wrapper(event.data) else { continue };
        if plugin.format == ForeignPluginFormat::None || plugin.format == ForeignPluginFormat::Other {
            continue;
        }
        out.name = plugin.name;
        out.path = plugin.path;
        out.format = plugin.format;
        out.class_id = plugin.class_id;
        out.has_class_id = plugin.has_class_id;
        out.clap_id = plugin.clap_id;
        out.vst2_id = plugin.vst2_id;
        return !out.name.is_empty() || !out.path.is_empty();
    }
}

/// The in-crate parsers for [`read_plugin_database`]. The text is read as UTF-8 (JUCE also
/// detects UTF-16).
#[derive(Clone, Copy, Debug, Default)]
pub struct FlPluginParser;

impl PluginParsers for FlPluginParser {
    type Entry = FlPluginEntry;
    fn parse_fst(&self, bytes: &[u8], out: &mut FlPluginEntry) -> bool {
        parse_fl_plugin_fst(bytes, out)
    }
    fn parse_nfo(&self, bytes: &[u8], source: &str) -> Vec<FlPluginEntry> {
        parse_fl_plugin_nfo(&String::from_utf8_lossy(bytes), source)
    }
}

// --- setFlFolderSetting's path decisions ---------------------------------------------------------------------------

/// What saving the FL Studio folder does to `<settings>/fl-studio-folder.txt`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingAction {
    /// No folder and no file: nothing to do.
    Nothing,
    /// No folder: remove the file.
    Delete,
    /// A folder: make its parent and write the path.
    MakeDirAndWrite,
}

/// The path decisions of `setFlFolderSetting`: an empty folder clears the setting.
pub fn setting_action(folder: Option<&Path>, file_exists: bool) -> SettingAction {
    match folder {
        None if file_exists => SettingAction::Delete,
        None => SettingAction::Nothing,
        Some(_) => SettingAction::MakeDirAndWrite,
    }
}

/// The text written for a folder (`None` = clear).
pub fn setting_text(folder: Option<&Path>) -> Option<String> {
    folder.map(|f| f.to_string_lossy().into_owned())
}

/// Whether `setFlFolderSetting` reports success, from what the file system did: a missing file
/// is already cleared, a delete must succeed, a write needs its parent folder and then the write.
pub fn setting_saved(folder: Option<&Path>, file_exists: bool, delete_ok: bool, make_dir_ok: bool, write_ok: bool) -> bool {
    match setting_action(folder, file_exists) {
        SettingAction::Nothing => true,
        SettingAction::Delete => delete_ok,
        SettingAction::MakeDirAndWrite => make_dir_ok && write_ok,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[derive(Default)]
    struct Fake {
        dirs: BTreeSet<PathBuf>,
    }

    impl Fake {
        fn dir(mut self, path: &str) -> Self {
            let p = PathBuf::from(path);
            let mut current = PathBuf::new();
            for part in p.components() {
                current.push(part.as_os_str());
                self.dirs.insert(current.clone());
            }
            self
        }
    }

    impl FlFiles for Fake {
        fn is_dir(&self, path: &Path) -> bool {
            !path.as_os_str().is_empty() && self.dirs.contains(path)
        }

        fn list_dirs(&self, folder: &Path) -> Vec<PathBuf> {
            self.dirs.iter().filter(|d| d.parent() == Some(folder)).cloned().collect()
        }
    }

    fn env(platform: Platform) -> FlEnv {
        FlEnv {
            platform,
            home: "/home/me".into(),
            documents: "/home/me/Documents".into(),
            logon_name: "me".into(),
            applications: "/Program Files".into(),
            ..FlEnv::default()
        }
    }

    fn var(env: &mut FlEnv, name: &str, value: &str) {
        env.variables.insert(name.into(), value.into());
    }

    fn reg(env: &mut FlEnv, key: &str, value: &str) {
        env.registry.insert(key.into(), value.into());
    }

    // FlStudio.cpp: hasData, existingFolder
    #[test]
    fn a_folder_counts_only_with_data() {
        let files = Fake::default().dir("/fl/FL Studio 21/Data").dir("/other");
        assert!(has_data(Path::new("/fl/FL Studio 21"), &files, Platform::Windows));
        assert!(!has_data(Path::new("/other"), &files, Platform::Windows));
        assert!(!has_data(Path::new(""), &files, Platform::Windows));
        assert_eq!(existing_folder("/other", &files, Platform::Windows), Some(PathBuf::from("/other")));
        assert_eq!(existing_folder("relative", &files, Platform::Windows), None);
        assert_eq!(existing_folder("", &files, Platform::Windows), None);
        assert_eq!(existing_folder("/gone", &files, Platform::Windows), None);
    }

    // non-Windows: a Windows drive mounted on a case-sensitive file system
    #[test]
    fn data_is_found_ignoring_case_outside_windows() {
        let files = Fake::default().dir("/fl/FL Studio 21/data");
        assert!(!has_data(Path::new("/fl/FL Studio 21"), &files, Platform::Windows));
        assert!(has_data(Path::new("/fl/FL Studio 21"), &files, Platform::Linux));
    }

    // NoFl190rhCheck.inc: LYNX_FL_INSTALL wins over the setting
    #[test]
    fn the_variable_wins_over_the_setting() {
        let mut e = env(Platform::Linux);
        var(&mut e, "LYNX_FL_INSTALL", "/from/var");
        e.setting = "/from/setting\n".into();
        let files = Fake::default().dir("/from/var/Data").dir("/from/setting/Data");
        let fl = probe_fl_studio(&e, &files);
        assert_eq!(fl.install_dir, PathBuf::from("/from/var"));
        assert_eq!(fl.source, Source::Variable);
    }

    // NoFl190rhCheck.inc: the setting is used, and a folder that is gone is passed over (not forgotten)
    #[test]
    fn the_setting_is_used_when_it_is_there_and_passed_over_when_gone() {
        let mut e = env(Platform::Linux);
        e.setting = "/from/setting\n".into();
        let files = Fake::default().dir("/from/setting/Data");
        let fl = probe_fl_studio(&e, &files);
        assert_eq!(fl.install_dir, PathBuf::from("/from/setting"));
        assert_eq!(fl.source, Source::Setting);

        // the folder went away: the registry's is used instead, the setting text is untouched
        reg(&mut e, "Software\\Image-Line\\Shared\\Paths\\Install path", "/from/registry");
        let files = Fake::default().dir("/from/registry/Data");
        let fl = probe_fl_studio(&e, &files);
        assert_eq!(fl.install_dir, PathBuf::from("/from/registry"));
        assert_eq!(fl.source, Source::Detected);
        assert_eq!(e.setting, "/from/setting\n");
    }

    // probeFlStudio: the newest "FL Studio*" wins, and one without Data does not count
    #[test]
    fn the_newest_candidate_with_data_wins() {
        let mut e = env(Platform::Windows);
        e.applications = "/Program Files".into();
        let files = Fake::default()
            .dir("/Program Files/Image-Line/FL Studio 20/Data")
            .dir("/Program Files/Image-Line/FL Studio 21/Data")
            .dir("/Program Files/Image-Line/FL Studio 22");
        let fl = probe_fl_studio(&e, &files);
        assert_eq!(fl.install_dir, PathBuf::from("/Program Files/Image-Line/FL Studio 21"));
        assert_eq!(fl.source, Source::Detected);
    }

    #[test]
    fn nothing_found_is_no_source() {
        let e = env(Platform::Linux);
        let fl = probe_fl_studio(&e, &Fake::default());
        assert_eq!(fl.source, Source::None);
        assert_eq!(fl, FlStudioInstall::default());
        assert!(!fl.found(&Fake::default()));
    }

    // probeFlStudio: LYNX_NO_FL answers nothing, "0" does not
    #[test]
    fn no_fl_skips_the_search() {
        let mut e = env(Platform::Linux);
        var(&mut e, "LYNX_FL_INSTALL", "/fl");
        var(&mut e, "LYNX_NO_FL", "1");
        let files = Fake::default().dir("/fl/Data");
        assert_eq!(probe_fl_studio(&e, &files), FlStudioInstall::default());
        var(&mut e, "LYNX_NO_FL", "0");
        assert_eq!(probe_fl_studio(&e, &files).source, Source::Variable);
    }

    // probeFlStudio: user data from the shared data, Documents, or the test hook
    #[test]
    fn user_data_follows_the_cpp_fallbacks() {
        let mut e = env(Platform::Linux);
        reg(&mut e, "Software\\Image-Line\\Shared\\Paths\\Shared data", "/shared");
        let files = Fake::default().dir("/shared/FL Studio");
        let fl = probe_fl_studio(&e, &files);
        assert_eq!(fl.user_data, PathBuf::from("/shared/FL Studio"));
        assert_eq!(fl.shared_data, PathBuf::from("/shared"));
        assert_eq!(fl.plugin_database(), PathBuf::from("/shared/FL Studio/Presets/Plugin database/Installed"));

        let files = Fake::default().dir("/home/me/Documents/Image-Line/FL Studio");
        let fl = probe_fl_studio(&e, &files);
        assert_eq!(fl.user_data, PathBuf::from("/home/me/Documents/Image-Line/FL Studio"));
        assert_eq!(fl.shared_data, PathBuf::from("/home/me/Documents/Image-Line"));

        let mut e2 = e.clone();
        var(&mut e2, "LYNX_FL_USER_DATA", "/test/user data");
        let files = Fake::default().dir("/test/user data");
        assert_eq!(probe_fl_studio(&e2, &files).user_data, PathBuf::from("/test/user data"));
    }

    // probeFlStudio (Linux): FL under Wine keeps its user data in the prefix's Documents
    #[test]
    fn wine_user_data_is_found() {
        let mut e = env(Platform::Linux);
        e.home = "/home/me".into();
        var(&mut e, "WINEPREFIX", "/wine");
        let files = Fake::default().dir("/wine/drive_c/users/me/Documents/Image-Line/FL Studio");
        let fl = probe_fl_studio(&e, &files);
        assert_eq!(fl.user_data, PathBuf::from("/wine/drive_c/users/me/Documents/Image-Line/FL Studio"));
        assert_eq!(fl.shared_data, PathBuf::from("/wine/drive_c/users/me/Documents/Image-Line"));
    }

    // probeFlStudio: the VST folder values split on ; and quotes, existing folders only, no repeats
    #[test]
    fn vst_folders_are_split_and_deduplicated() {
        let mut e = env(Platform::Windows);
        reg(&mut e, "Software\\Image-Line\\Shared\\Paths\\VST plugins", "\"/vst\";/vst2; /gone ;/VST");
        let files = Fake::default().dir("/vst").dir("/vst2");
        let fl = probe_fl_studio(&e, &files);
        assert_eq!(fl.vst_folders, vec!["/vst".to_string(), "/vst2".to_string()]);
    }

    // detectFlFolders: the registry, the candidates and the mounted drives, each once
    #[test]
    fn detect_lists_each_installation_once() {
        let mut e = env(Platform::Windows);
        e.applications = "/Program Files".into();
        reg(&mut e, "Software\\Image-Line\\Shared\\Paths\\Install path", "/reg/FL");
        e.mounted = vec!["/mount/FL".into(), "/reg/FL".into()];
        let files = Fake::default()
            .dir("/reg/FL/Data")
            .dir("/Program Files/Image-Line/FL Studio 21/Data");
        assert_eq!(detect_fl_folders(&e, &files), vec!["/reg/FL", "/Program Files/Image-Line/FL Studio 21", "/mount/FL"]);
    }

    // flQuestion: every value the answer depends on, one per line (the setting trimmed)
    #[test]
    fn the_question_lists_the_values_and_the_setting() {
        let mut e = env(Platform::Linux);
        e.setting = " /fl \n".into();
        var(&mut e, "WINEPREFIX", "/wine");
        assert_eq!(fl_question(&e), "\n\n\n/wine\n/fl");
        assert_eq!(fl_folder_variable(&e), "");
        var(&mut e, "LYNX_FL_INSTALL", " /fl2 ".into());
        assert_eq!(fl_folder_variable(&e), "/fl2");
    }

    #[test]
    fn same_compares_every_field() {
        let e = env(Platform::Linux);
        let files = Fake::default();
        let a = probe_fl_studio(&e, &files);
        assert!(same(&a, &a.clone()));
        let mut b = a.clone();
        b.source = Source::Detected;
        assert!(!same(&a, &b));
    }

    // findFlStudio / startLooking: one look at a time, the newest turn wins
    #[test]
    fn a_new_question_drops_the_old_answer_and_ignores_its_late_worker() {
        let mut f = Finder::default();
        let first = f.ask("q1", FL_STUDIO_WAIT_MS, 0);
        assert_eq!(first.action, AskAction::Wait(1));
        assert_eq!(first.started, Some(1));
        assert!(f.looking());
        assert_eq!(f.finish(1, FlStudioInstall { source: Source::Variable, ..FlStudioInstall::default() }, 10), Some(false));
        assert!(f.known());
        assert!(!f.looking());
        assert_eq!(f.ask("q1", FL_STUDIO_WAIT_MS, 20).action, AskAction::Answer(FlStudioInstall { source: Source::Variable, ..FlStudioInstall::default() }));

        // another question: the old answer is dropped, a new look starts
        let second = f.ask("q2", FL_STUDIO_WAIT_MS, 30);
        assert_eq!(second.action, AskAction::Wait(2));
        assert_eq!(second.started, Some(2));
        assert!(!f.known());
        assert_eq!(f.answer(), &FlStudioInstall::default());
        // the first worker comes back late: ignored
        assert_eq!(f.finish(1, FlStudioInstall { source: Source::Setting, ..FlStudioInstall::default() }, 40), None);
        assert!(!f.known());
        assert_eq!(f.finish(2, FlStudioInstall { source: Source::Setting, ..FlStudioInstall::default() }, 50), Some(false));
    }

    // findFlStudio: an answer older than 5 s is looked at again, but the old one is returned now
    #[test]
    fn an_old_answer_is_refreshed_in_the_background() {
        let mut f = Finder::default();
        f.ask("q", FL_STUDIO_WAIT_MS, 0);
        f.finish(1, FlStudioInstall::default(), 1000);
        let at_5s = f.ask("q", FL_STUDIO_WAIT_MS, 1000 + REFRESH_MS);
        assert_eq!(at_5s.action, AskAction::Answer(FlStudioInstall::default()));
        assert_eq!(at_5s.started, None);
        let after = f.ask("q", FL_STUDIO_WAIT_MS, 1000 + REFRESH_MS + 1);
        assert_eq!(after.action, AskAction::Answer(FlStudioInstall::default()));
        assert_eq!(after.started, Some(2));
        assert!(f.looking());
        // a second caller while it looks does not start another
        assert_eq!(f.ask("q", FL_STUDIO_WAIT_MS, 1000 + REFRESH_MS + 2).started, None);
    }

    // findFlStudio: a question that did not answer in time is not waited for again, unless an
    // import asks for longer; a late answer after giving up is announced
    #[test]
    fn a_timed_out_question_does_not_wait_again() {
        let mut f = Finder::default();
        let ask = f.ask("q", FL_STUDIO_WAIT_MS, 0);
        assert_eq!(ask.action, AskAction::Wait(1));
        f.timed_out(1);
        assert!(f.waited_out());
        assert_eq!(f.ask("q", FL_STUDIO_WAIT_MS, 10).action, AskAction::NoWait);
        // a stale timeout does not mark the newer look
        f.timed_out(0);
        assert!(f.waited_out());
        // an import waits longer
        assert_eq!(f.ask("q", 15000, 20).action, AskAction::Wait(1));
        // the worker comes back after the wait gave up: the answer is a change even when equal
        assert_eq!(f.finish(1, FlStudioInstall::default(), 30), Some(true));
        assert!(!f.waited_out());
        assert_eq!(f.ask("q", FL_STUDIO_WAIT_MS, 40).action, AskAction::Answer(FlStudioInstall::default()));
    }

    #[test]
    fn a_different_late_answer_is_a_change() {
        let mut f = Finder::default();
        f.ask("q", FL_STUDIO_WAIT_MS, 0);
        assert_eq!(f.finish(1, FlStudioInstall::default(), 0), Some(false));
        f.ask("q", FL_STUDIO_WAIT_MS, REFRESH_MS + 1);
        assert_eq!(f.finish(2, FlStudioInstall { install_dir: "/fl".into(), ..FlStudioInstall::default() }, 10), Some(true));
    }

    // setFlFolderSetting: an empty folder clears, a folder writes its full path
    #[test]
    fn the_setting_is_cleared_or_written() {
        assert_eq!(setting_action(None, false), SettingAction::Nothing);
        assert_eq!(setting_action(None, true), SettingAction::Delete);
        assert_eq!(setting_action(Some(Path::new("/fl")), false), SettingAction::MakeDirAndWrite);
        assert_eq!(setting_text(None), None);
        assert_eq!(setting_text(Some(Path::new("/fl"))).as_deref(), Some("/fl"));

        assert!(setting_saved(None, false, false, false, false)); // no file: already clear
        assert!(!setting_saved(None, true, false, false, false));
        assert!(setting_saved(None, true, true, false, false));
        assert!(!setting_saved(Some(Path::new("/fl")), false, false, false, true));
        assert!(!setting_saved(Some(Path::new("/fl")), false, false, true, false));
        assert!(setting_saved(Some(Path::new("/fl")), false, false, true, true));
    }

    // Perf190sbCheck.inc: readFlPluginDatabase's cache decisions
    use std::cell::RefCell;

    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    struct TestEntry {
        name: String,
        source: String,
        role: i32,
    }

    impl PluginEntry for TestEntry {
        fn set_source(&mut self, source: &str) {
            self.source = source.to_string();
        }
        fn set_role(&mut self, role: i32) {
            self.role = role;
        }
    }

    #[derive(Default)]
    struct TestDb {
        entries: Vec<TestEntry>,
    }

    impl PluginDb for TestDb {
        type Entry = TestEntry;
        fn add(&mut self, entry: TestEntry) {
            self.entries.push(entry);
        }
    }

    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    struct TestCache {
        files: BTreeMap<FileStamp, Vec<TestEntry>>,
    }

    impl PluginDbCache for TestCache {
        type Entry = TestEntry;
        fn find(&self, stamp: &FileStamp) -> Option<&[TestEntry]> {
            self.files.get(stamp).map(|v| v.as_slice())
        }
        fn put(&mut self, stamp: FileStamp, entries: Vec<TestEntry>) {
            self.files.insert(stamp, entries);
        }
        fn len(&self) -> usize {
            self.files.len()
        }
        fn serialise(&self) -> String {
            self.files.keys().map(|k| k.path.clone()).collect::<Vec<_>>().join("\n")
        }
    }

    #[derive(Default)]
    struct TestParsers {
        fst: RefCell<Vec<String>>,
        nfo: RefCell<Vec<String>>,
    }

    impl PluginParsers for TestParsers {
        type Entry = TestEntry;
        fn parse_fst(&self, bytes: &[u8], out: &mut TestEntry) -> bool {
            self.fst.borrow_mut().push(out.source.clone());
            if bytes.is_empty() {
                return false;
            }
            out.name = String::from_utf8_lossy(bytes).into_owned();
            true
        }
        fn parse_nfo(&self, bytes: &[u8], source: &str) -> Vec<TestEntry> {
            self.nfo.borrow_mut().push(source.to_string());
            String::from_utf8_lossy(bytes)
                .lines()
                .filter_map(|l| l.strip_prefix("ps_name="))
                .map(|name| TestEntry { name: name.to_string(), source: source.to_string(), role: role_under(source) })
                .collect()
        }
    }

    fn db_file(path: &str, size: i64, modified: i64, format: DbFormat, bytes: Option<&[u8]>) -> DbFile {
        DbFile { path: path.to_string(), size, modified, format, bytes: bytes.map(|b| b.to_vec()) }
    }

    fn database_files() -> Vec<DbFile> {
        vec![
            db_file("C:\\FL\\Generators\\VST3\\Alpha.fst", 5, 100, DbFormat::Fst, Some(b"ALPHA")),
            db_file("C:\\FL\\Effects\\CLAP\\Beta.nfo", 13, 100, DbFormat::Nfo, Some(b"ps_name=Beta\n")),
            db_file("C:\\FL\\Effects\\VST\\Gamma.nfo", 14, 100, DbFormat::Nfo, Some(b"ps_name=Gamma\n")),
        ]
    }

    #[test]
    fn a_first_read_fills_the_cache_and_the_next_reads_it() {
        let files = database_files();
        let parsers = TestParsers::default();
        let mut db = TestDb::default();
        let (cache, stats) = read_plugin_database(true, &files, true, &TestCache::default(), false, &mut db, &parsers);
        assert_eq!(stats.files, 3);
        assert!(stats.changed && stats.write_cache);
        assert_eq!(cache.len(), 3);
        assert_eq!(db.entries.len(), 3);
        assert_eq!(db.entries[0].role, 2);
        assert_eq!(db.entries[1].role, 1);
        let fst_calls = parsers.fst.borrow().len();
        let nfo_calls = parsers.nfo.borrow().len();

        let mut db2 = TestDb::default();
        let (cache2, stats2) = read_plugin_database(true, &files, true, &cache, false, &mut db2, &parsers);
        assert_eq!(parsers.fst.borrow().len(), fst_calls, "an unchanged file is not parsed again");
        assert_eq!(parsers.nfo.borrow().len(), nfo_calls);
        assert!(!stats2.changed);
        assert!(!stats2.write_cache);
        assert_eq!(cache2, cache);
        assert_eq!(db2.entries, db.entries);
    }

    #[test]
    fn an_unchanged_listing_keeps_the_cached_text() {
        let files = database_files();
        let parsers = TestParsers::default();
        let mut db = TestDb::default();
        let (cache, _) = read_plugin_database(true, &files, true, &TestCache::default(), false, &mut db, &parsers);
        // same size and time, other bytes: the listing did not change
        let mut changed = files.clone();
        changed[0].bytes = Some(b"OTHER".to_vec());
        let mut db2 = TestDb::default();
        let (_, stats) = read_plugin_database(true, &changed, true, &cache, false, &mut db2, &parsers);
        assert!(!stats.changed);
        assert_eq!(db2.entries[0].name, "ALPHA");
    }

    #[test]
    fn changed_removed_and_new_files_rewrite_the_cache() {
        let files = database_files();
        let parsers = TestParsers::default();
        let mut db = TestDb::default();
        let (cache, _) = read_plugin_database(true, &files, true, &TestCache::default(), false, &mut db, &parsers);
        let mut changed = files.clone();
        changed[0].size = 6;
        changed[0].bytes = Some(b"ALPHA2".to_vec());
        changed.remove(2);
        changed.push(db_file("C:\\FL\\Generators\\VST3\\Delta.nfo", 14, 100, DbFormat::Nfo, Some(b"ps_name=Delta\n")));
        let mut db2 = TestDb::default();
        let (next, stats) = read_plugin_database(true, &changed, true, &cache, false, &mut db2, &parsers);
        assert!(stats.changed && stats.write_cache);
        assert_eq!(next.len(), 3);
        let names: Vec<&str> = db2.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["ALPHA2", "Beta", "Delta"]);
    }

    #[test]
    fn a_damaged_cache_is_written_again() {
        let files = database_files();
        let parsers = TestParsers::default();
        let mut db = TestDb::default();
        let (cache, _) = read_plugin_database(true, &files, true, &TestCache::default(), false, &mut db, &parsers);
        let mut db2 = TestDb::default();
        let (_, stats) = read_plugin_database(true, &files, true, &cache, true, &mut db2, &parsers);
        assert!(!stats.changed);
        assert!(stats.damaged);
        assert!(stats.write_cache);
    }

    #[test]
    fn without_a_cache_file_files_are_parsed_but_nothing_is_kept() {
        let files = database_files();
        let parsers = TestParsers::default();
        let mut db = TestDb::default();
        let (next, stats) = read_plugin_database(true, &files, false, &TestCache::default(), false, &mut db, &parsers);
        assert_eq!(stats.files, 3);
        assert!(!stats.changed);
        assert!(!stats.write_cache);
        assert_eq!(next.len(), 0);
        assert_eq!(db.entries.len(), 3);
    }

    // VerifiedIDs.nfo and files over 8 MiB are skipped; the limit itself counts
    #[test]
    fn verified_ids_and_big_files_are_skipped() {
        let files = vec![
            db_file("C:\\FL\\Installed\\VerifiedIDs.nfo", 10, 0, DbFormat::Nfo, Some(b"ps_name=x")),
            db_file("C:\\FL\\Installed\\Big.nfo", PLUGIN_DB_FILE_LIMIT + 1, 0, DbFormat::Nfo, Some(b"ps_name=x")),
            db_file("C:\\FL\\Installed\\Edge.nfo", PLUGIN_DB_FILE_LIMIT, 0, DbFormat::Nfo, Some(b"ps_name=x")),
        ];
        let parsers = TestParsers::default();
        let mut db = TestDb::default();
        let (_, stats) = read_plugin_database(true, &files, false, &TestCache::default(), false, &mut db, &parsers);
        assert_eq!(stats.files, 1);
        assert_eq!(parsers.nfo.borrow().len(), 1);
    }

    // A file that could not be read: the .nfo parser still sees empty text, neither is kept
    #[test]
    fn an_unreadable_file_is_not_kept() {
        let files = vec![
            db_file("C:\\FL\\Generators\\A.fst", 5, 0, DbFormat::Fst, None),
            db_file("C:\\FL\\Effects\\B.nfo", 5, 0, DbFormat::Nfo, None),
        ];
        let parsers = TestParsers::default();
        let mut db = TestDb::default();
        let (next, stats) = read_plugin_database(true, &files, true, &TestCache::default(), false, &mut db, &parsers);
        assert!(!stats.changed);
        assert_eq!(next.len(), 0);
        assert!(parsers.fst.borrow().is_empty(), "a .fst is only parsed when loaded");
        assert_eq!(parsers.nfo.borrow().len(), 1);
    }

    #[test]
    fn the_folder_role_and_file_name_use_both_separators() {
        assert_eq!(role_under("C:\\FL\\Generators\\VST3\\A.fst"), 2);
        assert_eq!(role_under("C:\\FL\\Effects\\A.nfo"), 1);
        assert_eq!(role_under("/fl/Generators/A.fst"), 2);
        assert_eq!(role_under("C:\\FL\\Other\\A.nfo"), 0);
        assert_eq!(base_name("C:\\FL\\Installed\\A.nfo"), "A.nfo");
        assert_eq!(base_name("/fl/Installed/A.nfo"), "A.nfo");
        assert_eq!(base_name("A.nfo"), "A.nfo");
    }

    // tests/tests.cpp fl_plugin_db_nfo_parsing
    #[test]
    fn nfo_parsing_follows_the_cpp_test() {
        let nfo = "ps_name=Vital\r\n\
                   ps_file_name_0=C:\\Program Files\\Common Files\\VST3\\Vital.vst3\r\n\
                   ps_file_vendorname_0=Vital Audio\r\n\
                   ps_file_type_0=2\r\n\
                   ps_file_name_1=C:\\VSTPlugins\\Vital_x64.dll\r\n\
                   ps_file_type_1=2\r\n\
                   ps_file_magic_1=Vita\r\n\
                   ps_file_name_2=not a plugin\r\n\
                   garbage line without equals\r\n";
        let entries = parse_fl_plugin_nfo(nfo, "D:\\FL\\Presets\\Plugin database\\Installed\\Generators\\VST3\\Vital.nfo");
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].name, "Vital");
        assert_eq!(entries[0].vendor, "Vital Audio");
        assert_eq!(entries[0].role, 2);
        assert_eq!(entries[0].format, ForeignPluginFormat::Vst3);
        assert_eq!(entries[1].format, ForeignPluginFormat::Vst2);
        assert_eq!(entries[1].vst2_id, 0x56697461);

        // no type field: the role comes from the Effects / Generators folder; an ID in GUID form is read
        let fx = parse_fl_plugin_nfo(
            "ps_name=Fancy Comp\nps_file_filename_0=C:/CLAP/Fancy Comp.clap\nps_file_guid_0={01234567-89AB-CDEF-0123-456789ABCDEF}\n",
            "C:\\x\\Installed\\Effects\\CLAP\\Fancy Comp.nfo",
        );
        assert_eq!(fx.len(), 1);
        assert_eq!(fx[0].role, 1);
        assert_eq!(fx[0].format, ForeignPluginFormat::Clap);
        assert!(fx[0].has_class_id);
        assert_eq!(fx[0].class_id[0], 0x01);
        assert_eq!(fx[0].class_id[15], 0xEF);
        assert!(parse_fl_plugin_nfo("Tip=All of the plugins found in your system.", "").is_empty());
        assert_eq!(plugin_format_from_path("a\\b.CLAP"), ForeignPluginFormat::Clap);
    }

    fn push_u32(b: &mut Vec<u8>, v: u32) {
        b.extend_from_slice(&v.to_le_bytes());
    }

    fn wrapper_record(b: &mut Vec<u8>, id: u32, payload: &[u8]) {
        push_u32(b, id);
        push_u32(b, payload.len() as u32);
        push_u32(b, 0);
        b.extend_from_slice(payload);
    }

    fn wrapper_blob(type_: u32, name: &str, path: &str, class_id: &[u8]) -> Vec<u8> {
        let mut b = Vec::new();
        push_u32(&mut b, 12);
        wrapper_record(&mut b, 0x32, &type_.to_le_bytes());
        if !class_id.is_empty() {
            wrapper_record(&mut b, 0x34, class_id);
        }
        wrapper_record(&mut b, 0x36, name.as_bytes());
        wrapper_record(&mut b, 0x37, path.as_bytes());
        b
    }

    fn varint(mut n: usize) -> Vec<u8> {
        let mut out = Vec::new();
        loop {
            let b = (n & 0x7F) as u8;
            n >>= 7;
            if n == 0 {
                out.push(b);
                break;
            }
            out.push(b | 0x80);
        }
        out
    }

    fn fst_file(events: &[(u8, Vec<u8>)]) -> Vec<u8> {
        let mut data = Vec::new();
        for (id, payload) in events {
            data.push(*id);
            data.extend(varint(payload.len()));
            data.extend(payload);
        }
        let mut f = Vec::new();
        f.extend(b"FLhd");
        push_u32(&mut f, 6);
        f.extend(0u16.to_le_bytes());
        f.extend(1u16.to_le_bytes());
        f.extend(96u16.to_le_bytes());
        f.extend(b"FLdt");
        push_u32(&mut f, data.len() as u32);
        f.extend(data);
        f
    }

    // tests/tests.cpp fl_plugin_db_fst_parsing_and_matching
    #[test]
    fn fst_parsing_reads_the_wrapper_record() {
        let class_id: Vec<u8> = (0x10..0x20).collect();
        let blob = wrapper_blob(8, "Surge XT", "E:\\Plugins\\VST3\\Surge XT.vst3", &class_id);
        let fst = fst_file(&[(0xD5, blob)]);
        let mut e = FlPluginEntry { source: "kept".into(), role: 2, ..FlPluginEntry::default() };
        assert!(parse_fl_plugin_fst(&fst, &mut e));
        assert_eq!(e.name, "Surge XT");
        assert_eq!(e.format, ForeignPluginFormat::Vst3);
        assert!(e.has_class_id);
        assert_eq!(e.class_id[0], 0x10);
        assert_eq!((e.source.as_str(), e.role), ("kept", 2));

        let mut bad = FlPluginEntry::default();
        assert!(!parse_fl_plugin_fst(b"FLhd", &mut bad));
        // a type FL has no wrapper for is not a foreign plugin
        let other = fst_file(&[(0xD5, wrapper_blob(99, "x", "y", &[]))]);
        assert!(!parse_fl_plugin_fst(&other, &mut bad));
    }

    #[derive(Default)]
    struct EntryDb {
        entries: Vec<FlPluginEntry>,
    }

    impl PluginDb for EntryDb {
        type Entry = FlPluginEntry;
        fn add(&mut self, entry: FlPluginEntry) {
            self.entries.push(entry);
        }
    }

    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    struct EntryCache {
        files: BTreeMap<FileStamp, Vec<FlPluginEntry>>,
    }

    impl PluginDbCache for EntryCache {
        type Entry = FlPluginEntry;
        fn find(&self, stamp: &FileStamp) -> Option<&[FlPluginEntry]> {
            self.files.get(stamp).map(|v| v.as_slice())
        }
        fn put(&mut self, stamp: FileStamp, entries: Vec<FlPluginEntry>) {
            self.files.insert(stamp, entries);
        }
        fn len(&self) -> usize {
            self.files.len()
        }
        fn serialise(&self) -> String {
            String::new()
        }
    }

    // the in-crate parser plugs into read_plugin_database
    #[test]
    fn the_in_crate_parser_feeds_the_database_read() {
        let nfo = "ps_name=A\nps_file_name_0=/x/A.vst3\nps_file_type_0=2\n";
        let files = vec![db_file("/db/A.nfo", nfo.len() as i64, 1, DbFormat::Nfo, Some(nfo.as_bytes()))];
        let mut db = EntryDb::default();
        let (cache, stats) = read_plugin_database(true, &files, true, &EntryCache::default(), false, &mut db, &FlPluginParser);
        assert_eq!(stats.files, 1);
        assert!(stats.write_cache);
        assert_eq!(cache.len(), 1);
        assert_eq!(db.entries.len(), 1);
        assert_eq!(db.entries[0].name, "A");
        assert_eq!(db.entries[0].role, 2);
        assert_eq!(db.entries[0].format, ForeignPluginFormat::Vst3);
    }
}

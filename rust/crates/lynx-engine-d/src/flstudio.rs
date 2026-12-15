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
}

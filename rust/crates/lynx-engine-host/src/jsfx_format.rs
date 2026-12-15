//! Port of the file side of `src/engine/JsfxFormat.{h,cpp}`: the JSFX roots, the file-read policy, the bundled
//! pack installation, and the scan helpers (`fileMightContainThisPluginType`, `searchPathsForPlugins`). The pure
//! string rules (normalise / locate / unique ids / header roles) are `lynx-engine-f::jsfx`, and the ysfx runtime
//! and its `Instance` live there too; this module is the filesystem glue the C++ kept in JsfxFormat.cpp's anonymous
//! namespace and in `jsfx::`'s folder functions: `canonical`, `refreshPolicy` / `policyAllows`, `roots`,
//! `userFolders` / `setUserFolders`, `reaperEffectsFolder`, `installPack`, `hashOfFile`, `headLooksLikeJsfx` and
//! the directory walk of `searchPathsForPlugins`. Header parsing (`readHeader`, ysfx) stays with the runtime in
//! lynx-engine-f, and zlib inflation is the caller's closure (the C++ `core/Inflate.h`), as with the FLAC codec
//! boundary in `media_pack`.

use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock};

use lynx_engine_f::jsfx as core;

// JUCE_WINDOWS || JUCE_MAC in the C++.
pub const CASE_INSENSITIVE_PATHS: bool = cfg!(any(windows, target_os = "macos"));

// --- canonical -------------------------------------------------------------------------------------------------------

/// `canonical` in JsfxFormat.cpp: `std::filesystem::weakly_canonical`, then the JSFX normalise. The existing
/// prefix is canonicalised (symlinks resolved) and the rest appended lexically; on any failure the normalised
/// input is the answer, exactly as the C++ falls back on `ec`.
pub fn canonical(path: &Path) -> String {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(path)
    };
    // The longest existing ancestor is canonicalised (weakly_canonical resolves its symlinks too).
    let mut ancestor: Option<&Path> = Some(absolute.as_path());
    while let Some(p) = ancestor {
        if p.exists() {
            break;
        }
        ancestor = p.parent();
    }
    let Some(ancestor) = ancestor else {
        return core::normalise(&path.to_string_lossy());
    };
    let Ok(resolved) = fs::canonicalize(ancestor) else {
        return core::normalise(&path.to_string_lossy());
    };
    let rest = absolute.strip_prefix(ancestor).unwrap_or(Path::new(""));
    let mut out = resolved;
    for part in rest.components() {
        if let Component::Normal(name) = part {
            out.push(name);
        } else if part == Component::ParentDir {
            out.push("..");
        } else if part == Component::CurDir {
            out.push(".");
        }
    }
    core::normalise(&out.to_string_lossy())
}

/// JUCE's `File::isAbsolutePath`: a leading `/` or `\`, or a drive letter with a separator after it.
pub fn is_absolute_path(path: &str) -> bool {
    let b = path.as_bytes();
    !b.is_empty()
        && (b[0] == b'/' || b[0] == b'\\' || (b.len() > 2 && b[1] == b':' && (b[2] == b'/' || b[2] == b'\\')))
}

// --- the JSFX roots ----------------------------------------------------------------------------------------------------

/// `reaperEffectsFolder` on Linux: `$XDG_CONFIG_HOME` when set, non-empty and absolute, else `~/.config`,
/// then `REAPER/Effects`.
pub fn reaper_effects_folder_unix(xdg_config_home: Option<&str>, home: &Path) -> PathBuf {
    let config = match xdg_config_home {
        Some(xdg) if !xdg.is_empty() && is_absolute_path(xdg) => PathBuf::from(xdg),
        _ => home.join(".config"),
    };
    config.join("REAPER").join("Effects")
}

/// `reaperEffectsFolder` on Windows: `%APPDATA%\REAPER\Effects`.
pub fn reaper_effects_folder_windows(app_data: &Path) -> PathBuf {
    app_data.join("REAPER").join("Effects")
}

/// `reaperEffectsFolder` on macOS: `~/Library/Application Support/REAPER/Effects`.
pub fn reaper_effects_folder_macos(home: &Path) -> PathBuf {
    home.join("Library/Application Support/REAPER/Effects")
}

/// This OS's REAPER Effects folder, from the environment (`$XDG_CONFIG_HOME` / the home folder on Linux,
/// `%APPDATA%` is read as `home/AppData/Roaming`'s stand-in by the caller-free wrapper only on Windows paths the
/// tests never take; the parameterised forms above are the ported logic).
pub fn reaper_effects_folder() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    if cfg!(target_os = "macos") {
        reaper_effects_folder_macos(&home)
    } else if cfg!(windows) {
        let app_data = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| home.join("AppData").join("Roaming"));
        reaper_effects_folder_windows(&app_data)
    } else {
        reaper_effects_folder_unix(std::env::var("XDG_CONFIG_HOME").ok().as_deref(), &home)
    }
}

/// `<settings>/jsfx-folders.txt` is the caller's settings folder; this reads the user folders from that file's
/// text (`userFolders`): absolute, trimmed, de-duplicated lines.
pub fn user_folders(list_file: &Path) -> Vec<String> {
    let text = fs::read_to_string(list_file).unwrap_or_default();
    core::parse_user_folders(&text)
}

/// `setUserFolders`: the joined text (one folder per line, a trailing newline when there are any) written
/// through the safe writer. The settings folder is made first, as `platform::settingsFolder` does in the C++.
pub fn set_user_folders(list_file: &Path, folders: &[String]) -> Result<(), String> {
    if let Some(parent) = list_file.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let text = core::join_user_folders(folders);
    crate::safe_write::replace_with_data(list_file, text.as_bytes())
}

/// `jsfx::roots`: the user's folder and the pack folder always, REAPER's Effects folder and the user's own
/// folders when they are directories, each once (`addIfNotAlreadyThere`).
pub fn roots(user_folder: &Path, pack_folder: &Path, reaper_effects: &Path, user_folders: &[String]) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = vec![user_folder.to_path_buf(), pack_folder.to_path_buf()];
    if reaper_effects.is_dir() && !out.iter().any(|p| p == reaper_effects) {
        out.push(reaper_effects.to_path_buf());
    }
    for f in user_folders {
        let path = PathBuf::from(f);
        if path.is_dir() && !out.contains(&path) {
            out.push(path);
        }
    }
    out
}

// --- the file policy ---------------------------------------------------------------------------------------------------

#[derive(Default)]
struct PolicyState {
    folders: Vec<String>,
    project: PathBuf,
}

/// The script file policy (`refreshPolicy` / `policyAllows` / `setProjectFolder`): the folders below every root
/// (the root, its `Data` child and the `Data` beside it) and the open project's folder. In the C++ these are
/// file-static, guarded by one mutex, and installed into ysfx once; here they are one value the host owns, and
/// `allows` is what the ysfx path filter calls.
#[derive(Default)]
pub struct FilePolicy {
    state: Mutex<PolicyState>,
}

impl FilePolicy {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> MutexGuard<'_, PolicyState> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// `refreshPolicy`: rebuild the allowed folders from `roots` and the current project folder, which counts
    /// only when it is a directory.
    pub fn refresh(&self, roots: &[PathBuf]) {
        let project = self.lock().project.clone();
        let folders = policy_folders(roots, project.is_dir().then_some(&project));
        self.lock().folders = folders;
    }

    /// `setProjectFolder`: a folder that is already current changes nothing (and does not refresh).
    pub fn set_project_folder(&self, folder: &Path, roots: &[PathBuf]) {
        {
            let mut state = self.lock();
            if state.project == folder {
                return;
            }
            state.project = folder.to_path_buf();
        }
        self.refresh(roots);
    }

    pub fn project_folder(&self) -> PathBuf {
        self.lock().project.clone()
    }

    /// The allowed folders, canonical, as `refreshPolicy` computed them.
    pub fn allowed_folders(&self) -> Vec<String> {
        self.lock().folders.clone()
    }

    /// `policyAllows` for a path: canonicalised first, so a `..` that leaves a root is seen leaving it.
    pub fn allows(&self, path: &Path) -> bool {
        self.allows_canonical(&canonical(path), CASE_INSENSITIVE_PATHS)
    }

    pub fn allows_with_case(&self, path: &Path, case_insensitive: bool) -> bool {
        self.allows_canonical(&canonical(path), case_insensitive)
    }

    fn allows_canonical(&self, file: &str, case_insensitive: bool) -> bool {
        let folders = self.lock().folders.clone();
        folders.iter().any(|f| core::is_inside(file, f, case_insensitive))
    }

    /// `policyAllows(nullptr)` is false; `mayRead` is `policyAllows` over the file's full path.
    pub fn allows_str(&self, path: Option<&str>) -> bool {
        path.is_some_and(|p| self.allows(Path::new(p)))
    }
}

/// The folders of `refreshPolicy`, canonical: each root, its `Data` child, the `Data` beside it, and the project
/// folder when it is a directory (`project_folder` is the already-checked folder, if any).
pub fn policy_folders(roots: &[PathBuf], project_folder: Option<&Path>) -> Vec<String> {
    let mut folders = Vec::new();
    for root in roots {
        folders.push(canonical(root));
        folders.push(canonical(&root.join("Data")));
        let sibling_data = root.parent().map(|parent| parent.join("Data"));
        if let Some(sibling) = sibling_data {
            folders.push(canonical(&sibling));
        }
    }
    if let Some(project) = project_folder {
        folders.push(canonical(project));
    }
    folders
}

// --- the bundled pack --------------------------------------------------------------------------------------------------

/// One embedded pack file (`jsfxpack::files`): its path inside the pack folder, its zlib bytes and the size it
/// inflates to.
pub struct PackFile<'a> {
    pub path: &'a str,
    pub zlib: &'a [u8],
    pub size: usize,
}

fn installing() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

/// `installPack`: when the stamp inside `folder` already names this build's pack, nothing is written (0). Else
/// every file that inflates to its recorded size is written (through the safe writer), files an earlier pack
/// wrote and this one no longer has are deleted (only those, and never through a `..`), and the file list and
/// stamp are rewritten. Returns how many files were written. `inflate_zlib` is `core/Inflate.h`'s `inflateZlib`:
/// `None` is a failed inflate, and a size mismatch skips the file (and its place in the new list) too.
pub fn install_pack<F>(folder: &Path, hash: &str, files: &[PackFile<'_>], inflate_zlib: F) -> i32
where
    F: Fn(&[u8]) -> Option<Vec<u8>>,
{
    let _guard = installing().lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let stamp = folder.join(".lynx-pack");
    let current = fs::read_to_string(&stamp).unwrap_or_default();
    if current.trim() == hash {
        return 0;
    }
    let before = fs::read_to_string(folder.join(".lynx-pack-files")).unwrap_or_default();
    let mut now: Vec<String> = Vec::new();
    let mut written = 0;
    for file in files {
        let Some(data) = inflate_zlib(file.zlib) else { continue };
        if data.len() != file.size {
            continue;
        }
        let target = folder.join(file.path);
        if let Some(parent) = target.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if crate::safe_write::replace_with_data(&target, &data).is_ok() {
            written += 1;
        }
        now.push(file.path.to_string());
    }
    for old in before.lines() {
        if !old.is_empty() && !now.iter().any(|p| p == old) && !old.contains("..") {
            let _ = fs::remove_file(folder.join(old));
        }
    }
    let _ = fs::create_dir_all(folder);
    let list_text = format!("{}\n", now.join("\n"));
    let _ = crate::safe_write::replace_with_data(&folder.join(".lynx-pack-files"), list_text.as_bytes());
    let _ = crate::safe_write::replace_with_data(&stamp, format!("{hash}\n").as_bytes());
    written
}

// --- scanning ----------------------------------------------------------------------------------------------------------

/// `headLooksLikeJsfx`: the first 4096 bytes read as a JSFX header (`looksLikeJsfx` is lynx-engine-f's).
pub fn head_looks_like_jsfx(path: &Path) -> bool {
    let Ok(mut file) = fs::File::open(path) else { return false };
    let mut buffer = [0u8; 4096];
    let Ok(n) = file.read(&mut buffer) else { return false };
    n > 0 && core::looks_like_jsfx(&buffer[..n])
}

/// `JsfxPluginFormat::fileMightContainThisPluginType`: an absolute path to an existing file that either has the
/// `.jsfx` extension or is extensionless, under 8 MiB and headed like a JSFX.
pub fn file_might_contain(path: &Path) -> bool {
    let text = path.to_string_lossy();
    if !is_absolute_path(&text) || !path.is_file() {
        return false;
    }
    if core::has_jsfx_extension(&text) {
        return true;
    }
    let size = fs::metadata(path).map(|m| m.len()).unwrap_or(u64::MAX);
    core::extensionless(&text) && size < 8 * 1024 * 1024 && head_looks_like_jsfx(path)
}

/// `searchPathsForPlugins`: the files below each directory that a scan would offer — `*.jsfx`, and
/// extensionless files whose head is a JSFX header — skipping dotfiles and hidden entries, in directory order,
/// each once. Symlinked directories are not descended into (JUCE's `FollowSymlinks::noCycles`); with
/// `recursive` false only the directories' own entries are listed. (The C++ imposes no size cap here, unlike
/// `fileMightContainThisPluginType`.)
pub fn search_paths_for_plugins(directories: &[PathBuf], recursive: bool) -> Vec<String> {
    let mut files: Vec<String> = Vec::new();
    for dir in directories {
        if !dir.is_dir() {
            continue;
        }
        collect(dir, recursive, &mut files);
    }
    files
}

fn collect(dir: &Path, recursive: bool, files: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let Ok(file_type) = entry.file_type() else { continue };
        if file_type.is_dir() {
            if recursive {
                collect(&path, true, files);
            }
        } else if file_type.is_file() || file_type.is_symlink() {
            // A symlink to a file is listed (JUCE lists it); a symlink to a directory is not descended into.
            let is_file = path.is_file();
            let text = path.to_string_lossy().into_owned();
            if is_file && (core::has_jsfx_extension(&text) || (core::extensionless(&text) && head_looks_like_jsfx(&path))) {
                if !files.contains(&text) {
                    files.push(text);
                }
            }
        }
    }
}

/// `hashOfFile`: the FNV-1a `sourceHash` of the whole file, 0 when it cannot be read.
pub fn hash_of_file(path: &Path) -> u64 {
    match fs::read(path) {
        Ok(data) => core::source_hash(&data),
        Err(_) => 0,
    }
}

/// The file's last-modification time in milliseconds since the epoch (0 when there is none), for
/// `pluginNeedsRescanning` against a description's recorded stamp.
pub fn file_mod_stamp_ms(path: &Path) -> i64 {
    let Ok(modified) = fs::metadata(path).and_then(|m| m.modified()) else { return 0 };
    modified
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// `pluginNeedsRescanning` against the file on disk now.
pub fn plugin_needs_rescanning(path: &Path, described_stamp_ms: i64) -> bool {
    file_mod_stamp_ms(path) != described_stamp_ms
}

/// `doesPluginStillExist`.
pub fn plugin_still_exists(path: &Path) -> bool {
    path.is_file()
}

/// The root a script lies in, for `relativeIdOf` / `findPortable`: lynx-engine-f's rules over `roots`
/// (`locateScript` in the C++): outside every root the relative id is the file name.
pub fn locate_script(file: &Path, roots: &[PathBuf]) -> core::Located {
    let root_strings: Vec<String> = roots.iter().map(|r| r.to_string_lossy().into_owned()).collect();
    let mut located = core::locate(&file.to_string_lossy(), &root_strings, CASE_INSENSITIVE_PATHS);
    if located.root < 0 {
        located.relative = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    }
    located
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("lynx-jsfx-format-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn roots_order_filter_and_dedup() {
        let base = temp_dir("roots");
        let user = base.join("user");
        let pack = base.join("pack");
        let reaper = base.join("reaper");
        let extra = base.join("extra");
        fs::create_dir_all(&reaper).unwrap();
        fs::create_dir_all(&extra).unwrap();
        let missing = base.join("missing");
        let got = roots(
            &user,
            &pack,
            &reaper,
            &[extra.to_string_lossy().into_owned(), missing.to_string_lossy().into_owned(), reaper.to_string_lossy().into_owned()],
        );
        // the first two are always there (made on first use), reaper and the existing user folder follow once
        assert_eq!(got, vec![user.clone(), pack.clone(), reaper.clone(), extra.clone()]);
        // a reaper folder that is not there is left out
        let got = roots(&user, &pack, &missing, &[]);
        assert_eq!(got, vec![user, pack]);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn reaper_folder_unix_xdg_rules() {
        let home = Path::new("/home/me");
        assert_eq!(
            reaper_effects_folder_unix(Some("/home/me/.config"), home),
            Path::new("/home/me/.config/REAPER/Effects")
        );
        // a relative or empty XDG_CONFIG_HOME does not count
        assert_eq!(reaper_effects_folder_unix(Some("relative/cfg"), home), Path::new("/home/me/.config/REAPER/Effects"));
        assert_eq!(reaper_effects_folder_unix(Some(""), home), Path::new("/home/me/.config/REAPER/Effects"));
        assert_eq!(reaper_effects_folder_unix(None, home), Path::new("/home/me/.config/REAPER/Effects"));
        assert_eq!(reaper_effects_folder_macos(home), Path::new("/home/me/Library/Application Support/REAPER/Effects"));
        assert_eq!(reaper_effects_folder_windows(Path::new("C:\\Users\\me\\AppData\\Roaming")), Path::new("C:\\Users\\me\\AppData\\Roaming\\REAPER\\Effects"));
    }

    #[test]
    fn user_folders_round_trip_through_the_list_file() {
        let base = temp_dir("userfolders");
        let list = base.join("jsfx-folders.txt");
        assert!(user_folders(&list).is_empty()); // a missing file reads as none
        let folders = vec!["/effects/one".to_string(), "/effects/two".to_string()];
        set_user_folders(&list, &folders).unwrap();
        assert_eq!(fs::read_to_string(&list).unwrap(), "/effects/one\n/effects/two\n");
        assert_eq!(user_folders(&list), folders);
        // relative lines and duplicates in a hand-written file are dropped (parse rules in lynx-engine-f)
        fs::write(&list, "relative/one\n/effects/one\n/effects/one\n  /effects/two  \n").unwrap();
        assert_eq!(user_folders(&list), folders);
        set_user_folders(&list, &[]).unwrap();
        assert_eq!(fs::read_to_string(&list).unwrap(), "");
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn canonical_collapses_and_resolves() {
        let base = temp_dir("canonical");
        let real = base.join("real");
        fs::create_dir_all(real.join("sub")).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&real, base.join("link")).unwrap();
        assert_eq!(canonical(&real.join("sub/../x.jsfx")), canonical(&real.join("x.jsfx")));
        assert_eq!(canonical(&real.join("./x.jsfx")), canonical(&real.join("x.jsfx")));
        #[cfg(unix)]
        assert_eq!(canonical(&base.join("link/sub")), canonical(&real.join("sub")));
        // a path that does not exist yet still collapses lexically
        assert!(canonical(&base.join("nope/../x.jsfx")).ends_with("/x.jsfx"));
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn policy_allows_roots_data_sibling_and_project() {
        let base = temp_dir("policy");
        let root = base.join("fx");
        let project = base.join("proj");
        fs::create_dir_all(root.join("Data")).unwrap();
        fs::create_dir_all(base.join("Data")).unwrap();
        fs::create_dir_all(&project).unwrap();
        let inside = root.join("a.jsfx");
        fs::write(&inside, "desc:x\n").unwrap();

        let policy = FilePolicy::new();
        policy.refresh(&[root.clone()]);
        assert!(policy.allows(&inside));
        assert!(policy.allows(&root.join("Data/d.bin")));
        assert!(policy.allows(&base.join("Data/d.bin"))); // the sibling Data folder
        assert!(!policy.allows(&project.join("song.flp")));
        assert!(!policy.allows_str(None));

        policy.set_project_folder(&project, &[root.clone()]);
        assert!(policy.allows(&project.join("song.flp")));
        // setting the same folder again changes nothing
        let before = policy.allowed_folders();
        policy.set_project_folder(&project, &[root.clone()]);
        assert_eq!(policy.allowed_folders(), before);

        // a `..` that leaves the root is not inside it
        assert!(!policy.allows(&root.join("../secret.txt")));
        assert!(!policy.allows(&base.join("other.txt")));

        // a project folder that is not a directory is not added
        let file_project = base.join("afile");
        fs::write(&file_project, "x").unwrap();
        let policy2 = FilePolicy::new();
        policy2.set_project_folder(&file_project, &[root.clone()]);
        assert!(!policy2.allows(&file_project.join("x")));
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn install_pack_writes_skips_and_removes_only_its_own() {
        let base = temp_dir("pack");
        let folder = base.join("JSFX pack");
        fs::create_dir_all(&folder).unwrap();
        // an earlier pack wrote these; one is gone from this pack, one name tries to escape
        fs::write(folder.join("old.jsfx"), "old").unwrap();
        fs::write(folder.join("mine.txt"), "keep me").unwrap();
        fs::write(base.join("keep.txt"), "outside").unwrap();
        fs::write(folder.join(".lynx-pack-files"), "old.jsfx\n..\n../keep.txt\n").unwrap();

        let files = vec![
            PackFile { path: "chokehold/clipper.jsfx", zlib: b"clip", size: 4 },
            PackFile { path: "LICENSE.txt", zlib: b"licence-bytes", size: 999 }, // inflates short: skipped
            PackFile { path: "chokehold/LICENSE.txt", zlib: b"MIT", size: 3 },
        ];
        let written = install_pack(&folder, "hash2", &files, |z| Some(z.to_vec()));
        assert_eq!(written, 2);
        assert_eq!(fs::read(folder.join("chokehold/clipper.jsfx")).unwrap(), b"clip");
        assert_eq!(fs::read(folder.join("chokehold/LICENSE.txt")).unwrap(), b"MIT");
        assert!(!folder.join("LICENSE.txt").exists());
        // the earlier pack's file is removed, the user's own and the escaping-`..` names are not
        assert!(!folder.join("old.jsfx").exists());
        assert_eq!(fs::read(folder.join("mine.txt")).unwrap(), b"keep me");
        assert_eq!(fs::read(base.join("keep.txt")).unwrap(), b"outside");
        assert_eq!(fs::read_to_string(folder.join(".lynx-pack-files")).unwrap(), "chokehold/clipper.jsfx\nchokehold/LICENSE.txt\n");
        assert_eq!(fs::read_to_string(folder.join(".lynx-pack")).unwrap(), "hash2\n");
        // current: writing again does nothing
        assert_eq!(install_pack(&folder, "hash2", &files, |z| Some(z.to_vec())), 0);
        // a failed inflate writes nothing for that file and counts nothing
        let folder2 = base.join("pack2");
        assert_eq!(install_pack(&folder2, "h", &files, |_| None), 0);
        assert!(!folder2.join("chokehold/clipper.jsfx").exists());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn file_might_contain_and_scan() {
        let base = temp_dir("scan");
        let sub = base.join("sub");
        fs::create_dir_all(&sub).unwrap();
        let fx = base.join("volume.jsfx");
        fs::write(&fx, "not even a header\n").unwrap();
        let plain = base.join("plainvolume");
        fs::write(&plain, "// a REAPER effect\ndesc:Plain volume\n@sample\nspl0=spl0;\n").unwrap();
        let noise = base.join("README");
        fs::write(&noise, "not a script\n").unwrap();
        let hidden = sub.join(".hidden.jsfx");
        fs::write(&hidden, "desc:x\n").unwrap();
        let nested = sub.join("nested.jsfx");
        fs::write(&nested, "desc:x\n").unwrap();

        assert!(file_might_contain(&fx)); // the extension alone is enough
        assert!(file_might_contain(&plain));
        assert!(!file_might_contain(&noise));
        assert!(!file_might_contain(Path::new("relative/volume.jsfx")));
        assert!(!file_might_contain(&base.join("missing.jsfx")));
        assert!(head_looks_like_jsfx(&plain));
        assert!(!head_looks_like_jsfx(&noise));

        // an extensionless file of 8 MiB or more is too big for the format's sniff, not for the scan walk
        let big = base.join("bigone");
        let f = fs::File::create(&big).unwrap();
        f.set_len(8 * 1024 * 1024).unwrap();
        drop(f);
        assert!(!file_might_contain(&big));

        let mut found = search_paths_for_plugins(&[base.clone()], true);
        found.sort();
        let mut expect = vec![
            fx.to_string_lossy().into_owned(),
            plain.to_string_lossy().into_owned(),
            nested.to_string_lossy().into_owned(),
        ];
        expect.sort();
        assert_eq!(found, expect);
        // not recursive: the nested script is missed; a repeated directory adds nothing twice
        let shallow = search_paths_for_plugins(&[base.clone(), base.clone()], false);
        assert_eq!(shallow.len(), 2);
        assert!(shallow.contains(&fx.to_string_lossy().into_owned()));
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn hash_and_stamps_and_locate() {
        let base = temp_dir("hash");
        let file = base.join("Utility/volume.jsfx");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, b"desc:volume\n").unwrap();
        assert_eq!(hash_of_file(&file), core::source_hash(b"desc:volume\n"));
        assert_eq!(hash_of_file(&base.join("missing")), 0);
        let empty = base.join("empty");
        fs::write(&empty, b"").unwrap();
        assert_eq!(hash_of_file(&empty), 14695981039346656037); // the FNV offset basis (Jsfx190pjTests)

        assert!(plugin_still_exists(&file));
        assert!(!plugin_still_exists(&base.join("nope.jsfx")));
        assert_eq!(file_mod_stamp_ms(&base.join("nope")), 0);
        assert!(plugin_needs_rescanning(&base.join("nope"), 12345));
        assert!(!plugin_needs_rescanning(&base.join("nope"), 0));

        let roots = vec![base.clone()];
        let located = locate_script(&file, &roots);
        assert_eq!(located.root, 0);
        assert_eq!(located.relative, "Utility/volume.jsfx");
        let outside = locate_script(&base.join("../elsewhere.jsfx"), &roots);
        assert_eq!(outside.root, -1);
        assert_eq!(outside.relative, "elsewhere.jsfx"); // (the file name, C++ locateScript)
        let _ = fs::remove_dir_all(&base);
    }
}

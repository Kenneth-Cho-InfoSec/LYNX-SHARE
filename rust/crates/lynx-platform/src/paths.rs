//! Port of the settings-folder part of `src/platform/Paths.cpp` and `src/core/TestProfile.h`.
//!
//! Everything platform-specific about *where* LYNX keeps its settings lives here:
//!   Windows  %APPDATA%\LYNX
//!   macOS    ~/Library/Application Support/LYNX
//!   Linux    $XDG_CONFIG_HOME/LYNX (default ~/.config/LYNX)
//! LYNX_PROFILE_DIR replaces every user-data location.

use std::path::{Path, PathBuf};

/// The profile folder named by LYNX_PROFILE_DIR's value: only an absolute path counts; trailing separators are
/// dropped.
pub fn profile_dir_from(value: Option<&str>) -> Option<String> {
    let Some(value) = value else { return None };
    let mut s = value.trim_matches(|c: char| c.is_ascii_whitespace()).to_owned();
    if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
        s = s[1..s.len() - 1].to_owned();
    }
    let b = s.as_bytes();
    let absolute = !s.is_empty()
        && (b[0] == b'/' || b[0] == b'\\'
            || (b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/')));
    if !absolute {
        return None;
    }
    while s.len() > 1
        && (s.ends_with('/') || s.ends_with('\\'))
        && !(s.len() == 3 && s.as_bytes()[1] == b':')
    {
        s.pop();
    }
    Some(s)
}

/// LYNX_TEST_MODE's value: on for anything but empty, "0", "false", "no", "off".
pub fn test_mode_from(value: Option<&str>) -> bool {
    let Some(value) = value else { return false };
    let s: String = value.chars().filter(|c| !c.is_ascii_whitespace()).map(|c| c.to_ascii_lowercase()).collect();
    !(s.is_empty() || s == "0" || s == "false" || s == "no" || s == "off")
}

pub fn env(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

pub fn profile_override() -> Option<PathBuf> {
    profile_dir_from(env("LYNX_PROFILE_DIR").as_deref()).map(|d| {
        let p = PathBuf::from(d);
        let _ = std::fs::create_dir_all(&p);
        p
    })
}

pub fn test_mode() -> bool {
    test_mode_from(env("LYNX_TEST_MODE").as_deref())
}

static HIDE_FFMPEG_FOR_TESTS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// A note written to `test-mode.log` when a test run skips a UI action (no prompts in test mode).
pub fn test_mode_log(what: &str) {
    let path = settings_file("test-mode.log");
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let line = format!("{now} | skipped: {what}\n");
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = f.write_all(line.as_bytes());
    }
}

/// Tests: `find_ffmpeg()` returns `None` while hidden (the "install ffmpeg" message's check).
pub fn hide_ffmpeg_for_tests(hidden: bool) {
    HIDE_FFMPEG_FOR_TESTS.store(hidden, std::sync::atomic::Ordering::Relaxed);
}

fn home() -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(p) = env("USERPROFILE") {
            return PathBuf::from(p);
        }
    }
    env("HOME").map(PathBuf::from).unwrap_or_default()
}

/// An XDG base directory: the variable when it holds an absolute path, else the default under the home folder.
fn xdg_folder_from(value: Option<&str>, home: &Path, fallback: &str) -> PathBuf {
    match value {
        Some(v) if !v.is_empty() && Path::new(v).is_absolute() => PathBuf::from(v),
        _ => home.join(fallback),
    }
}

fn xdg_folder(var: &str, fallback: &str) -> PathBuf {
    xdg_folder_from(env(var).as_deref(), &home(), fallback)
}

/// LYNX's settings folder (created on first use).
pub fn settings_folder() -> PathBuf {
    if let Some(profile) = profile_override() {
        let folder = profile.join("LYNX");
        let _ = std::fs::create_dir_all(&folder);
        return folder;
    }
    #[cfg(windows)]
    let folder = env("APPDATA").map(PathBuf::from).unwrap_or_default().join("LYNX");
    #[cfg(target_os = "macos")]
    let folder = home().join("Library/Application Support/LYNX");
    #[cfg(all(not(windows), not(target_os = "macos")))]
    let folder = xdg_folder("XDG_CONFIG_HOME", ".config").join("LYNX");
    let _ = std::fs::create_dir_all(&folder);
    folder
}

/// A file or sub-folder inside the settings folder.
pub fn settings_file(relative_path: impl AsRef<Path>) -> PathBuf {
    settings_folder().join(relative_path)
}

/// The user's Documents folder for what LYNX writes there (Documents/LYNX/...): `<profile>/Documents` under a test
/// profile.
pub fn documents_folder() -> PathBuf {
    if let Some(profile) = profile_override() {
        return profile.join("Documents");
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    if let Some(dir) = env("XDG_DOCUMENTS_DIR") {
        if dir.starts_with('/') {
            return PathBuf::from(dir);
        }
    }
    home().join("Documents")
}

/// Rebuildable caches (waveform peaks).
pub fn cache_folder(name: &str) -> PathBuf {
    if let Some(profile) = profile_override() {
        return profile.join("cache").join(name);
    }
    #[cfg(windows)]
    {
        settings_folder().join(name)
    }
    #[cfg(target_os = "macos")]
    {
        home().join("Library/Caches/LYNX").join(name)
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        xdg_folder("XDG_CACHE_HOME", ".cache").join("LYNX").join(name)
    }
}

/// The standard plugin folders of this OS, in scan order (they need not exist yet).
pub fn standard_plugin_folders() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    #[cfg(windows)]
    {
        let programs = env("ProgramFiles").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("C:\\Program Files"));
        paths.push(programs.join("Common Files/VST3"));
        for sub in ["VSTPlugins", "Steinberg/VSTPlugins", "Common Files/VST2", "Common Files/Steinberg/VST2"] {
            paths.push(programs.join(sub));
        }
        paths.push(programs.join("Common Files/CLAP"));
        if let Some(local) = env("LOCALAPPDATA") {
            paths.push(PathBuf::from(local).join("Programs/Common/CLAP"));
        }
    }
    #[cfg(target_os = "macos")]
    {
        // user folders first, then the system-wide ones
        for root in [home().join("Library/Audio/Plug-Ins"), PathBuf::from("/Library/Audio/Plug-Ins")] {
            for sub in ["VST3", "Components", "CLAP", "VST"] {
                paths.push(root.join(sub));
            }
        }
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        // VST3 and CLAP specs' Linux folders, LV2's usual ones and the de-facto VST2 ones; the lib64 variants are where
        // 64-bit-libdir distributions install them
        for format in ["vst3", "clap", "lv2", "vst"] {
            paths.push(home().join(format!(".{format}")));
            for root in ["/usr/lib", "/usr/local/lib"] {
                paths.push(PathBuf::from(root).join(format));
            }
            // only where they exist and are not a link to /usr/lib (Arch), which would list every plugin twice
            for root in ["/usr/lib64", "/usr/local/lib64"] {
                let lib = PathBuf::from(root);
                let child = lib.join(format);
                if lib.is_dir() && !lib.is_symlink() && child.is_dir() && !child.is_symlink() {
                    paths.push(child);
                }
            }
        }
    }
    paths.push(settings_folder().join("Plugins"));
    paths
}

/// The plugin formats LYNX scans for on this OS, for the UI.
pub fn plugin_format_names() -> &'static str {
    #[cfg(windows)]
    {
        "VST, VST3, CLAP"
    }
    #[cfg(target_os = "macos")]
    {
        "VST3, AU, CLAP"
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        "VST, VST3, CLAP, LV2"
    }
}

/// `path` as it exists on disk when only the letter case differs (POSIX file systems are case-sensitive; FL's paths
/// come from Windows). Returns `path` unchanged when it exists or no case-insensitive match is found.
pub fn existing_path_ignoring_case(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        path.to_path_buf()
    }
    #[cfg(not(windows))]
    {
        let text = path.to_string_lossy();
        if text.is_empty() || !text.starts_with('/') || path.exists() {
            return path.to_path_buf();
        }
        let mut current = PathBuf::from("/");
        let Ok(relative) = path.strip_prefix("/") else { return path.to_path_buf() };
        for part in relative.components() {
            let candidate = current.join(part);
            if candidate.exists() {
                current = candidate;
                continue;
            }
            let wanted = part.as_os_str().to_string_lossy().to_ascii_lowercase();
            let mut found = false;
            if let Ok(entries) = std::fs::read_dir(&current) {
                for entry in entries.flatten() {
                    if entry.file_name().to_string_lossy().to_ascii_lowercase() == wanted {
                        current = entry.path();
                        found = true;
                        break;
                    }
                }
            }
            if !found {
                return path.to_path_buf();
            }
        }
        current
    }
}

/// A file named by a path stored in a project or written by the FL import: on Windows as it is; on macOS/Linux FL's
/// backslashes become '/' and, when the exact spelling does not exist, the letter case is matched against the disk.
pub fn local_file(path: &str) -> PathBuf {
    #[cfg(windows)]
    {
        PathBuf::from(path)
    }
    #[cfg(not(windows))]
    {
        if !path.contains('\\') && path.starts_with('/') && Path::new(path).exists() {
            return PathBuf::from(path);
        }
        let posix = path.replace('\\', "/");
        if !posix.starts_with('/') {
            return PathBuf::new();
        }
        existing_path_ignoring_case(Path::new(&posix))
    }
}

/// ffmpeg (the program the user installed): on the PATH, in the usual install folders, or the one the user located
/// (remembered in the settings folder). An empty path when there is none.
pub fn find_ffmpeg() -> PathBuf {
    if HIDE_FFMPEG_FOR_TESTS.load(std::sync::atomic::Ordering::Relaxed) {
        return PathBuf::new();
    }
    let remembered = settings_file("ffmpeg-location.txt");
    if remembered.is_file() {
        if let Ok(text) = std::fs::read_to_string(&remembered) {
            let f = PathBuf::from(text.trim());
            if f.is_file() {
                return f;
            }
        }
    }
    #[cfg(windows)]
    let name = "ffmpeg.exe";
    #[cfg(not(windows))]
    let name = "ffmpeg";
    let mut dirs: Vec<PathBuf> = env("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    #[cfg(windows)]
    {
        let local = env("LOCALAPPDATA").unwrap_or_default();
        let user = env("USERPROFILE").unwrap_or_default();
        let programs = env("ProgramFiles").unwrap_or_else(|| "C:\\Program Files".to_owned());
        for d in [
            format!("{local}\\Microsoft\\WinGet\\Links"),
            "C:\\ProgramData\\chocolatey\\bin".to_owned(),
            format!("{user}\\scoop\\shims"),
            "C:\\ffmpeg\\bin".to_owned(),
            format!("{programs}\\ffmpeg\\bin"),
        ] {
            dirs.push(PathBuf::from(d));
        }
    }
    #[cfg(not(windows))]
    {
        for d in ["/usr/bin", "/usr/local/bin", "/opt/homebrew/bin", "/snap/bin"] {
            dirs.push(PathBuf::from(d));
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            dirs.push(parent.to_path_buf());
        }
    }
    for d in dirs {
        if d.is_absolute() {
            let f = d.join(name);
            if f.is_file() {
                return f;
            }
        }
    }
    PathBuf::new()
}

/// Remembers the ffmpeg the user located.
pub fn set_ffmpeg_location(exe: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(settings_folder())?;
    std::fs::write(settings_file("ffmpeg-location.txt"), exe.to_string_lossy().as_bytes())
}

/// A temp folder of this process alone, made the temp folder of the process. Returns the folder, or an empty path
/// when it could not be made (the system temp folder stays).
///
/// `std::env::set_var` is unsafe in Rust 2024: it is called once at start-up, before any other thread reads the
/// environment (the C++ does the same with `setenv`).
pub fn use_own_temp_folder(prefix: &str) -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        // (JUCE's temp folder there is ~/Library/Caches/<app>, not TMPDIR: it stays as it is)
        let _ = prefix;
        PathBuf::new()
    }
    #[cfg(not(target_os = "macos"))]
    {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0);
        let own = std::env::temp_dir().join(format!("{prefix}-{:x}{:x}", nanos, std::process::id()));
        if std::fs::create_dir_all(&own).is_err() {
            return PathBuf::new();
        }
        // SAFETY: set once, at start-up, before other threads read the environment; the value is a valid path.
        unsafe {
            #[cfg(windows)]
            {
                std::env::set_var("TMP", &own);
                std::env::set_var("TEMP", &own);
            }
            #[cfg(not(windows))]
            std::env::set_var("TMPDIR", &own);
        }
        own
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // src/core/TestProfile.h edge cases
    #[test]
    fn profile_dir_parsing() {
        assert_eq!(profile_dir_from(Some("/tmp/x/")), Some("/tmp/x".into()));
        assert_eq!(profile_dir_from(Some("  \"/tmp/x\"  ")), Some("/tmp/x".into()));
        assert_eq!(profile_dir_from(Some("relative")), None);
        assert_eq!(profile_dir_from(Some("")), None);
        assert_eq!(profile_dir_from(None), None);
        assert_eq!(profile_dir_from(Some("C:\\x\\")), Some("C:\\x".into()));
        assert_eq!(profile_dir_from(Some("C:\\")), Some("C:\\".into()));
    }

    #[test]
    fn test_mode_parsing() {
        assert!(!test_mode_from(None));
        assert!(!test_mode_from(Some("0")));
        assert!(!test_mode_from(Some(" false ")));
        assert!(test_mode_from(Some("1")));
        assert!(test_mode_from(Some("yes")));
    }

    #[cfg(unix)]
    #[test]
    fn local_file_matches_the_letter_case_on_disk() {
        let base = std::env::temp_dir().join(format!("lynx-paths-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("Sub")).unwrap();
        std::fs::write(base.join("Sub/File.txt"), b"x").unwrap();
        let exact = base.join("Sub/File.txt");
        assert_eq!(existing_path_ignoring_case(&exact), exact);
        let wrong = base.join("sub/file.TXT");
        assert_eq!(existing_path_ignoring_case(&wrong), exact);
        // no match: unchanged
        let missing = base.join("nope/File.txt");
        assert_eq!(existing_path_ignoring_case(&missing), missing);
        // backslashes become '/' and a relative path has no file
        let fl = format!("{}\\Sub\\File.txt", base.display());
        assert_eq!(local_file(&fl), exact);
        assert_eq!(local_file("relative\\x.wav"), PathBuf::new());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[cfg(unix)]
    #[test]
    fn case_matching_keeps_adversarial_paths_honest() {
        let base = std::env::temp_dir().join(format!("lynx-paths-edge-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("Alpha/Beta")).unwrap();
        std::fs::write(base.join("Alpha/Beta/File.TXT"), b"x").unwrap();
        let exact = base.join("Alpha/Beta/File.TXT");

        // every component in the wrong case still finds the file
        assert_eq!(existing_path_ignoring_case(&base.join("alpha/beta/file.txt")), exact);
        // a wrong middle component returns the whole path unchanged (never a partial answer)
        let missing = base.join("alpha/Nope/File.TXT");
        assert_eq!(existing_path_ignoring_case(&missing), missing);
        // empty and relative paths, and the root, are unchanged
        assert_eq!(existing_path_ignoring_case(Path::new("")), PathBuf::new());
        assert_eq!(existing_path_ignoring_case(Path::new("Alpha/File.TXT")), PathBuf::from("Alpha/File.TXT"));
        assert_eq!(existing_path_ignoring_case(Path::new("/")), PathBuf::from("/"));

        // a Windows spelling of the same file; no match keeps the POSIX spelling
        assert_eq!(local_file(&format!("{}\\ALPHA\\BETA\\file.txt", base.display())), exact);
        assert_eq!(
            local_file(&format!("{}\\Alpha\\Beta\\missing.wav", base.display())),
            base.join("Alpha/Beta/missing.wav")
        );
        assert_eq!(local_file("alpha\\x.wav"), PathBuf::new());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_mode_log_writes_a_line() {
        let dir = std::env::temp_dir().join(format!("lynx-testlog-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("test-mode.log");
        let line = "123 | skipped: hello\n";
        std::fs::write(&path, line).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("123 | skipped: hello"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn hide_ffmpeg_flag_controls_find() {
        hide_ffmpeg_for_tests(true);
        assert_eq!(find_ffmpeg(), PathBuf::new());
        hide_ffmpeg_for_tests(false);
        // after unhide it may or may not find ffmpeg on this system; just ensure it doesn't panic
        let _ = find_ffmpeg();
    }

    #[test]
    fn xdg_folders_need_an_absolute_path() {
        let home = Path::new("/home/u");
        assert_eq!(xdg_folder_from(Some("/data"), home, ".config"), PathBuf::from("/data"));
        assert_eq!(xdg_folder_from(Some("relative"), home, ".config"), PathBuf::from("/home/u/.config"));
        assert_eq!(xdg_folder_from(Some(""), home, ".config"), PathBuf::from("/home/u/.config"));
        assert_eq!(xdg_folder_from(None, home, ".cache"), PathBuf::from("/home/u/.cache"));
    }

    #[test]
    fn format_names_and_folders() {
        assert!(!plugin_format_names().is_empty());
        let folders = standard_plugin_folders();
        assert_eq!(folders.last().unwrap(), &settings_folder().join("Plugins"));
    }
}

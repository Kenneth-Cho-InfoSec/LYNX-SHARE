//! The `--paths` and `--packageinfo` diagnostic modes of `src/Main.cpp`.
//!
//! `--paths` in C++ reports the applications folder and the FL Studio installations it can see.
//! Only the platform folders are ported, so this report prints those. `--packageinfo` uses the
//! package identity and report text already ported in `lynx-platform` (`package`, `store_package`,
//! `paths`); the real MSIX identity query is Windows-only.

use std::path::Path;

use lynx_platform::package::{PackageReport, PackageState, package_family_name, package_full_name, package_report};
use lynx_platform::paths;

/// The folders LYNX reads and writes, as `--paths <file>` writes them.
pub fn paths_report() -> String {
    let mut out = String::new();
    let exe = std::env::current_exe().unwrap_or_default();
    out.push_str(&format!("programs={}\n", exe.parent().unwrap_or(Path::new("")).display()));
    out.push_str(&format!("settings={}\n", paths::settings_folder().display()));
    out.push_str(&format!("documents={}\n", paths::documents_folder().display()));
    out.push_str(&format!("cache={}\n", paths::cache_folder("").display()));
    for folder in paths::standard_plugin_folders() {
        out.push_str(&format!("plugins={}\n", folder.display()));
    }
    let ffmpeg = paths::find_ffmpeg();
    if !ffmpeg.as_os_str().is_empty() {
        out.push_str(&format!("ffmpeg={}\n", ffmpeg.display()));
    }
    out.push_str(&format!("profileOverride={}\n", if paths::profile_override().is_some() { "yes" } else { "no" }));
    out.push_str(&format!("testMode={}\n", if paths::test_mode() { "yes" } else { "no" }));
    out
}

/// The `--packageinfo` text for a settings folder (the write probe goes there).
pub fn package_info(settings: &Path) -> String {
    let family = package_family_name().unwrap_or_default();
    let full_name = package_full_name().unwrap_or_default();
    let state = if !full_name.is_empty() {
        PackageState::Packaged
    } else if !family.is_empty() {
        PackageState::Simulated
    } else {
        PackageState::NotPackaged
    };
    let exe = std::env::current_exe().unwrap_or_default();
    let cache = paths::cache_folder("");
    let temp = std::env::temp_dir();
    let plugins = paths::standard_plugin_folders()
        .iter()
        .map(|p| p.display().to_string())
        .collect::<Vec<_>>()
        .join(";");
    let probe = settings.join("package-probe.txt");
    let probe_written = std::fs::write(&probe, b"LYNX package probe\n").is_ok();
    let _ = std::fs::remove_file(&probe);
    let exe_text = exe.display().to_string();
    let settings_text = settings.display().to_string();
    let cache_text = cache.display().to_string();
    let temp_text = temp.display().to_string();
    let probe_text = probe.display().to_string();
    let report = PackageReport {
        state,
        family: &family,
        full_name: &full_name,
        exe: &exe_text,
        settings: &settings_text,
        cache: &cache_text,
        temp: &temp_text,
        plugin_folders: &plugins,
        expected_settings: None,
        profile_override: paths::profile_override().is_some(),
        migration: "",
        probe_path: &probe_text,
        probe_written,
    };
    package_report(&report)
}

/// Write a diagnostic report where the flag asked, as the C++ modes do.
pub fn write_report(path: &Path, text: &str) -> Result<(), String> {
    std::fs::write(path, text).map_err(|e| format!("cannot write {}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_report_has_the_folders() {
        let text = paths_report();
        for key in ["programs=", "settings=", "documents=", "cache=", "profileOverride=", "testMode="] {
            assert!(text.contains(key), "missing {key} in {text}");
        }
    }

    #[test]
    fn package_report_for_a_writable_folder() {
        let dir = std::env::temp_dir().join(format!("lynx-package-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let text = package_info(&dir);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(text.contains("packaged="), "{text}");
        assert!(text.contains("settings="), "{text}");
        assert!(text.contains("probe="), "{text}");
        assert!(text.contains("result="), "{text}");
    }

    #[test]
    fn writes_the_report() {
        let dir = std::env::temp_dir().join(format!("lynx-report-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("paths.txt");
        write_report(&file, "settings=/x\n").unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "settings=/x\n");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

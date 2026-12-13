//! Port of the settings-folder migration of `src/platform/Package.cpp` (round 165n, the Microsoft Store build): the
//! first start of the packaged LYNX on a PC that ran the installer / zip build copies the old `%APPDATA%\LYNX`
//! entries the package keeps, never overwriting what it already has, and writes a marker once.
//!
//! The folder rule is `lynx-platform`'s `store_package`; the migration is the portable state machine here. The real
//! package identity and the relaunch are `lynx-platform::package`.

use std::path::{Path, PathBuf};

use lynx_platform::store_package::{migrates_from_unpackaged, MIGRATION_MARKER};

/// The marker's text: what was copied and from where.
pub fn marker_text(old: &Path, copied: &[String]) -> String {
    format!(
        "Copied from {} on first start of the packaged LYNX SHARE:\n{}\n",
        old.display(),
        copied.join("\n")
    )
}

fn copy_dir_all(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let destination = to.join(entry.file_name());
        if file_type.is_dir() {
            copy_dir_all(&entry.path(), &destination)?;
        } else if file_type.is_file() {
            std::fs::copy(entry.path(), &destination)?;
        }
    }
    Ok(())
}

/// Copies the old unpackaged settings folder's entries into `target` once (the C++ `migrateFromUnpackaged`).
/// Returns the copied names. Nothing happens when the marker exists.
pub fn migrate_from_unpackaged(target: &Path, old: &Path) -> std::io::Result<Vec<String>> {
    let marker = target.join(MIGRATION_MARKER);
    if marker.exists() {
        return Ok(Vec::new());
    }
    let mut copied = Vec::new();
    if old.is_dir() && old != target {
        for entry in std::fs::read_dir(old)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let is_dir = entry.file_type()?.is_dir();
            if !migrates_from_unpackaged(&name, is_dir) {
                continue;
            }
            let destination = target.join(&name);
            if destination.exists() {
                continue; // never overwrite what the packaged LYNX already has
            }
            let ok = if is_dir {
                copy_dir_all(&entry.path(), &destination).is_ok()
            } else {
                std::fs::copy(entry.path(), &destination).is_ok()
            };
            if ok {
                copied.push(name);
            }
        }
    }
    std::fs::create_dir_all(target)?;
    std::fs::write(&marker, marker_text(old, &copied))?;
    Ok(copied)
}

/// How `relaunchApp` starts LYNX again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Relaunch {
    /// through the package identity (`shell:AppsFolder\<family>!LYNX`)
    AppsFolder(String),
    /// this executable
    Executable,
}

/// The relaunch target: the package when the process has a real package identity, else the executable. A simulated
/// family (`LYNX_SIMULATE_PACKAGE_FAMILY` on a PC without the package) is not a real identity, as in the C++
/// (`runningPackaged() && ! simulated`); the launch itself is `lynx_platform::package::relaunch_app`.
pub fn relaunch_target(state: lynx_platform::package::PackageState, family: &str, _exe: &Path) -> Relaunch {
    if state == lynx_platform::package::PackageState::Packaged && !family.is_empty() {
        Relaunch::AppsFolder(lynx_platform::store_package::apps_folder_target(family))
    } else {
        Relaunch::Executable
    }
}

/// The settings folder a packaged LYNX redirects to, from a local-app-data root and a family name
/// (`store_package::packaged_settings_folder`, made a path).
pub fn packaged_settings_folder_from(local_app_data: &str, family_name: &str) -> Option<PathBuf> {
    let path = lynx_platform::store_package::packaged_settings_folder(local_app_data, family_name);
    (!path.is_empty()).then(|| PathBuf::from(path))
}

/// `$XDG_CONFIG_HOME` when it is an absolute path, else `<home>/.config` (the Linux application-data folder JUCE uses).
pub fn config_home_from(xdg: Option<&Path>, home: &Path) -> PathBuf {
    match xdg {
        Some(p) if p.is_absolute() => p.to_path_buf(),
        _ => home.join(".config"),
    }
}

/// The local-app-data root of the platform (`juce::File::windowsLocalAppData` on Windows,
/// `userApplicationDataDirectory` elsewhere).
pub fn local_app_data() -> PathBuf {
    if cfg!(windows) {
        if let Some(p) = std::env::var_os("LOCALAPPDATA") {
            return PathBuf::from(p);
        }
    }
    if cfg!(target_os = "macos") {
        return std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default().join("Library/Application Support");
    }
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    config_home_from(std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).as_deref(), &home)
}

/// The old unpackaged settings folder (`%APPDATA%\LYNX` on Windows, the platform's application-data folder / LYNX).
pub fn unpackaged_settings_folder() -> PathBuf {
    if cfg!(windows) {
        if let Some(p) = std::env::var_os("APPDATA") {
            return PathBuf::from(p).join("LYNX");
        }
    }
    local_app_data().join("LYNX")
}

/// The packaged settings folder of this process, migrated on first use, or None when it is not packaged.
pub fn migrate_packaged_settings() -> Option<PathBuf> {
    let family = lynx_platform::package::package_family_name()?;
    let target = packaged_settings_folder_from(&local_app_data().to_string_lossy(), &family)?;
    if std::fs::create_dir_all(&target).is_err() {
        return None;
    }
    let _ = migrate_from_unpackaged(&target, &unpackaged_settings_folder());
    Some(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("lynx-package-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn only_the_kept_entries_come_and_nothing_is_overwritten() {
        let base = temp("migrate");
        let old = base.join("old");
        let target = base.join("target");
        std::fs::create_dir_all(old.join("Presets")).unwrap();
        std::fs::create_dir_all(old.join("wavecache")).unwrap();
        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(old.join("plugins.xml"), b"old list").unwrap();
        std::fs::write(old.join("app.log"), b"log").unwrap();
        std::fs::write(old.join("session-running.txt"), b"marker").unwrap();
        std::fs::write(old.join("Presets/p1.fst"), b"preset").unwrap();
        std::fs::write(target.join("plugins.xml"), b"new list").unwrap();

        let mut copied = migrate_from_unpackaged(&target, &old).unwrap();
        copied.sort();
        assert_eq!(copied, vec!["Presets".to_owned()]);

        assert_eq!(std::fs::read(target.join("Presets/p1.fst")).unwrap(), b"preset");
        assert_eq!(std::fs::read(target.join("plugins.xml")).unwrap(), b"new list");
        assert!(!target.join("wavecache").exists());
        assert!(!target.join("app.log").exists());
        assert!(!target.join("session-running.txt").exists());

        let marker = std::fs::read_to_string(target.join(MIGRATION_MARKER)).unwrap();
        assert!(marker.starts_with("Copied from "));
        assert!(marker.contains("Presets"));

        // the second start does nothing (and keeps the marker)
        std::fs::write(old.join("later.xml"), b"x").unwrap();
        assert!(migrate_from_unpackaged(&target, &old).unwrap().is_empty());
        assert!(!target.join("later.xml").exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn no_old_folder_still_writes_the_marker() {
        let base = temp("no-old");
        let target = base.join("target");
        assert!(migrate_from_unpackaged(&target, &base.join("missing")).unwrap().is_empty());
        assert!(target.join(MIGRATION_MARKER).is_file());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn the_package_folder_follows_the_family() {
        let p = packaged_settings_folder_from("C:\\Users\\a\\AppData\\Local", "LYNX.LYNX_abc").unwrap();
        assert!(p.to_string_lossy().ends_with("Packages\\LYNX.LYNX_abc\\LocalCache\\Roaming\\LYNX"));
        assert_eq!(packaged_settings_folder_from("", "LYNX.LYNX_abc"), None);
        assert_eq!(packaged_settings_folder_from("C:\\x", ""), None);
    }

    #[test]
    fn the_config_home_is_absolute_or_under_home() {
        let home = Path::new("/home/u");
        assert_eq!(config_home_from(Some(Path::new("/custom/cfg")), home), PathBuf::from("/custom/cfg"));
        assert_eq!(config_home_from(Some(Path::new("relative")), home), PathBuf::from("/home/u/.config"));
        assert_eq!(config_home_from(None, home), PathBuf::from("/home/u/.config"));
    }

    #[test]
    fn a_packaged_relaunch_goes_through_the_package() {
        use lynx_platform::package::PackageState;
        let exe = Path::new("C:\\LYNX\\LYNX.exe");
        assert_eq!(
            relaunch_target(PackageState::Packaged, "LYNX.LYNX_abc", exe),
            Relaunch::AppsFolder("shell:AppsFolder\\LYNX.LYNX_abc!LYNX".to_owned())
        );
        assert_eq!(relaunch_target(PackageState::NotPackaged, "LYNX.LYNX_abc", exe), Relaunch::Executable);
        // a simulated family is not a real identity: the exe starts again, never the AppsFolder target
        assert_eq!(relaunch_target(PackageState::Simulated, "LYNX.LYNX_abc", exe), Relaunch::Executable);
        assert_eq!(relaunch_target(PackageState::Packaged, "", exe), Relaunch::Executable);
    }

    #[test]
    fn nested_folders_copy_wholesale_and_existing_entries_survive_a_rerun() {
        let base = temp("nested");
        let old = base.join("old");
        let target = base.join("target");
        std::fs::create_dir_all(old.join("Presets/fx/deep")).unwrap();
        std::fs::write(old.join("Presets/fx/deep/p.fst"), b"deep").unwrap();
        std::fs::write(old.join("Presets/top.fst"), b"top").unwrap();
        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(target.join("Presets"), b"a file already there").unwrap();
        // a top-level name that already exists is skipped whole (never overwritten)
        let copied = migrate_from_unpackaged(&target, &old).unwrap();
        assert!(!copied.contains(&"Presets".to_owned()));
        assert_eq!(std::fs::read(target.join("Presets")).unwrap(), b"a file already there");
        // with the name free, the whole tree comes, nested files included
        std::fs::remove_file(target.join("Presets")).unwrap();
        std::fs::remove_file(target.join(MIGRATION_MARKER)).unwrap();
        let copied = migrate_from_unpackaged(&target, &old).unwrap();
        assert_eq!(copied, vec!["Presets".to_owned()]);
        assert_eq!(std::fs::read(target.join("Presets/fx/deep/p.fst")).unwrap(), b"deep");
        assert_eq!(std::fs::read(target.join("Presets/top.fst")).unwrap(), b"top");
        // even with the marker gone, a rerun never overwrites what is already there
        std::fs::write(old.join("Presets/top.fst"), b"changed").unwrap();
        std::fs::remove_file(target.join(MIGRATION_MARKER)).unwrap();
        assert!(migrate_from_unpackaged(&target, &old).unwrap().is_empty());
        assert_eq!(std::fs::read(target.join("Presets/top.fst")).unwrap(), b"top");
        let _ = std::fs::remove_dir_all(&base);
    }
}

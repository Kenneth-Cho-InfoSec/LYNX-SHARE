//! Port of `src/core/StorePackage.h`: the pure folder rules of the Microsoft Store (MSIX) build.

/// The application id in AppxManifest.xml: "shell:AppsFolder\\<family>!LYNX" starts it.
pub const APPLICATION_ID: &str = "LYNX";

/// The settings folder of a packaged LYNX: `<LocalAppData>\Packages\<family>\LocalCache\Roaming\LYNX` — where Windows
/// redirects `%APPDATA%\LYNX` for this package. Empty when either part is missing.
pub fn packaged_settings_folder(local_app_data: &str, family_name: &str) -> String {
    if local_app_data.is_empty() || family_name.is_empty() {
        return String::new();
    }
    let mut path = local_app_data.to_owned();
    if !path.ends_with('\\') && !path.ends_with('/') {
        path.push('\\');
    }
    path += "Packages\\";
    path += family_name;
    path += "\\LocalCache\\Roaming\\LYNX";
    path
}

/// The shell target that starts the packaged app.
pub fn apps_folder_target(family_name: &str) -> String {
    format!("shell:AppsFolder\\{family_name}!{APPLICATION_ID}")
}

/// First start of the Store build on a PC that already ran the installer / zip build: which top-level entries of the
/// old `%APPDATA%\LYNX` are copied into the packaged settings folder.
pub fn migrates_from_unpackaged(name: &str, is_directory: bool) -> bool {
    if name.is_empty() || name == "." || name == ".." {
        return false;
    }
    if is_directory {
        return !matches!(name, "wavecache" | "autosave" | "flp-embedded" | "crash-reports" | "sessions");
    }
    let ends_with = |suffix: &str| name.len() >= suffix.len() && name.ends_with(suffix);
    if ends_with(".log") || ends_with(".tmp") {
        return false;
    }
    !matches!(name, "session-running.txt" | "migrated-from-appdata.txt" | "package-probe.txt")
}

/// The marker written once the copy is done.
pub const MIGRATION_MARKER: &str = "migrated-from-appdata.txt";

#[cfg(test)]
mod tests {
    use super::*;

    // tests/Store165Tests.inc
    #[test]
    fn packaged_folder_rules() {
        assert_eq!(
            packaged_settings_folder("C:\\Users\\ana\\AppData\\Local", "LYNX.LYNX_abc123"),
            "C:\\Users\\ana\\AppData\\Local\\Packages\\LYNX.LYNX_abc123\\LocalCache\\Roaming\\LYNX"
        );
        assert_eq!(
            packaged_settings_folder("C:\\Users\\ana\\AppData\\Local\\", "F_x"),
            "C:\\Users\\ana\\AppData\\Local\\Packages\\F_x\\LocalCache\\Roaming\\LYNX"
        );
        assert!(packaged_settings_folder("", "F_x").is_empty());
        assert!(packaged_settings_folder("C:\\L", "").is_empty());
        assert_eq!(apps_folder_target("LYNX.LYNX_abc123"), "shell:AppsFolder\\LYNX.LYNX_abc123!LYNX");
    }

    #[test]
    fn migration_keeps_preferences_not_caches() {
        for name in [
            "plugins.xml",
            "plugin-favourites.txt",
            "ui-options.txt",
            "keys.json",
            "audio-device.xml",
            "recentes.txt",
            "crash-reports.txt",
            "setup-done.txt",
            "browser-folders.txt",
            "workspace.txt",
        ] {
            assert!(migrates_from_unpackaged(name, false), "{name}");
        }
        for name in ["Presets", "Themes", "layouts", "Plugins"] {
            assert!(migrates_from_unpackaged(name, true), "{name}");
        }
        for name in ["wavecache", "autosave", "flp-embedded", "crash-reports", "sessions"] {
            assert!(!migrates_from_unpackaged(name, true), "{name}");
        }
        for name in [
            "session-running.txt",
            "ui.log",
            "audio-glitches.log",
            "startup.log",
            "x.tmp",
            "migrated-from-appdata.txt",
            "package-probe.txt",
            "",
            ".",
            "..",
        ] {
            assert!(!migrates_from_unpackaged(name, false), "{name:?}");
        }
    }
}

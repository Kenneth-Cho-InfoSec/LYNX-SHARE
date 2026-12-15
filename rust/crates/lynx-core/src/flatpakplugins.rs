//! PR #386, round 190uo: inside the Flatpak, plugins come from the
//! org.freedesktop.LinuxAudio.Plugins extensions, merged at `/app/extensions/Plugins/{vst3,clap,lv2,vst}`.
//! Port of `core/FlatpakPlugins.h`.

use std::path::{Path, PathBuf};

// Flatpak puts /.flatpak-info in every sandbox (its own documented marker) and `flatpak run` sets
// FLATPAK_ID. Either one counts.
pub fn running(info: &Path) -> bool {
    if std::fs::metadata(info).map(|m| m.is_file()).unwrap_or(false) {
        return true;
    }
    std::env::var_os("FLATPAK_ID").map(|id| !id.is_empty()).unwrap_or(false)
}

pub const PLUGIN_EXTENSION_ROOT: &str = "/app/extensions/Plugins";

// The folder of `format` ("vst3", "clap", "lv2", "vst") under the extension root when LYNX runs in
// a Flatpak and the folder exists; empty otherwise.
pub fn plugin_folder(format: &str, in_flatpak: bool, root: &Path) -> PathBuf {
    if !in_flatpak {
        return PathBuf::new();
    }
    let folder = root.join(format);
    if folder.is_dir() { folder } else { PathBuf::new() }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn set_env(name: &str, value: Option<&str>) {
        // (this test is the only reader of FLATPAK_ID)
        unsafe {
            match value {
                Some(v) => std::env::set_var(name, v),
                None => std::env::remove_var(name),
            }
        }
    }

    // flatpak386_extension_plugin_folders (the pure parts; the platform folder list is another slice)
    #[test]
    fn extension_plugin_folders() {
        let saved = std::env::var("FLATPAK_ID").unwrap_or_default();
        let no_info = std::env::temp_dir().join("lynx-flatpak386-no-such-file");

        // detection: FLATPAK_ID (flatpak run) or the sandbox's /.flatpak-info (a fake one here)
        set_env("FLATPAK_ID", None);
        assert!(!running(&no_info));
        set_env("FLATPAK_ID", Some(""));
        assert!(!running(&no_info));
        set_env("FLATPAK_ID", Some("com.lynx_share.LYNX"));
        assert!(running(&no_info));
        set_env("FLATPAK_ID", None);
        let root = std::env::temp_dir().join(format!("lynx-flatpak386-{}", std::process::id()));
        fs::create_dir_all(root.join("Plugins/vst3")).unwrap();
        fs::create_dir_all(root.join("Plugins/lv2")).unwrap();
        fs::write(root.join("Plugins/clap"), "not a folder").unwrap(); // (a file named like a format is no folder)
        fs::write(root.join("flatpak-info"), "[Application]\nname=com.lynx_share.LYNX\n").unwrap();
        assert!(running(&root.join("flatpak-info")));
        assert!(!running(&root)); // (a folder is not the marker file)

        // the folders: only in a Flatpak, only those that exist
        let plugins = root.join("Plugins");
        assert_eq!(plugin_folder("vst3", true, &plugins), plugins.join("vst3"));
        assert_eq!(plugin_folder("lv2", true, &plugins), plugins.join("lv2"));
        assert!(plugin_folder("clap", true, &plugins).as_os_str().is_empty());
        assert!(plugin_folder("vst", true, &plugins).as_os_str().is_empty());
        assert!(plugin_folder("vst3", false, &plugins).as_os_str().is_empty()); // native builds: unchanged
        assert!(plugin_folder("lv2", false, &plugins).as_os_str().is_empty());

        // the real root outside a Flatpak (this test machine): nothing, whatever exists
        if !running(Path::new("/.flatpak-info")) {
            for f in ["vst3", "clap", "lv2", "vst"] {
                assert!(plugin_folder(f, running(Path::new("/.flatpak-info")), Path::new(PLUGIN_EXTENSION_ROOT)).as_os_str().is_empty());
            }
        }

        let _ = fs::remove_dir_all(&root);
        set_env("FLATPAK_ID", if saved.is_empty() { None } else { Some(&saved) });
    }
}

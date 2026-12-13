//! Port of `src/core/FlatpakPlugins.h`: inside the Flatpak, plugins come from the
//! `org.freedesktop.LinuxAudio.Plugins` extensions, merged at `/app/extensions/Plugins/{vst3,clap,lv2,vst}`. The
//! standard plugin folders add the ones that exist, only in a Flatpak; native builds keep their folders as they were.

use std::path::{Path, PathBuf};

/// Flatpak puts `/.flatpak-info` in every sandbox (its own documented marker) and `flatpak run` sets `FLATPAK_ID`.
/// Either one counts: outside a Flatpak neither exists (a leaked `FLATPAK_ID` only makes LYNX look for
/// `/app/extensions/Plugins`, which a host does not have).
pub fn running(info: &Path) -> bool {
    if info.is_file() {
        return true;
    }
    std::env::var_os("FLATPAK_ID").is_some_and(|id| !id.is_empty())
}

/// `running` with the sandbox marker at its documented place.
pub fn running_here() -> bool {
    running(Path::new("/.flatpak-info"))
}

pub const PLUGIN_EXTENSION_ROOT: &str = "/app/extensions/Plugins";

/// The folder of `format` ("vst3", "clap", "lv2", "vst") under the extension root when LYNX runs in a Flatpak and the
/// folder exists; `None` otherwise.
pub fn plugin_folder(format: &str, in_flatpak: bool, root: &Path) -> Option<PathBuf> {
    if !in_flatpak {
        return None;
    }
    let folder = root.join(format);
    folder.is_dir().then_some(folder)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("lynx-flatpak386-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    // tests/Flatpak386Tests.inc
    #[test]
    fn extension_plugin_folders() {
        // (the environment is shared: keep this test to a fake marker file, never set FLATPAK_ID)
        let root = temp_dir("root");
        std::fs::create_dir_all(root.join("Plugins/vst3")).unwrap();
        std::fs::create_dir_all(root.join("Plugins/lv2")).unwrap();
        std::fs::write(root.join("Plugins/clap"), "not a folder").unwrap();
        std::fs::write(root.join("flatpak-info"), "[Application]\nname=com.lynx_share.LYNX\n").unwrap();

        let no_info = root.join("no-such-file");
        if std::env::var_os("FLATPAK_ID").is_none() {
            assert!(!running(&no_info));
        }
        assert!(running(&root.join("flatpak-info")));
        assert!(!running(&root));

        let plugins = root.join("Plugins");
        assert_eq!(plugin_folder("vst3", true, &plugins), Some(plugins.join("vst3")));
        assert_eq!(plugin_folder("lv2", true, &plugins), Some(plugins.join("lv2")));
        assert_eq!(plugin_folder("clap", true, &plugins), None);
        assert_eq!(plugin_folder("vst", true, &plugins), None);
        assert_eq!(plugin_folder("vst3", false, &plugins), None);
        assert_eq!(plugin_folder("lv2", false, &plugins), None);

        // the real root outside a Flatpak (this test machine): nothing, whatever exists
        if !running_here() {
            for f in ["vst3", "clap", "lv2", "vst"] {
                assert_eq!(plugin_folder(f, running_here(), Path::new(PLUGIN_EXTENSION_ROOT)), None);
            }
        }
        let _ = std::fs::remove_dir_all(&root);
    }
}

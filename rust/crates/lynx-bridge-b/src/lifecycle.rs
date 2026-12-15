//! The sandbox's settings and process grouping (`engine/PluginSandbox.cpp`): how plugins are grouped into
//! sandbox processes, the 32-bit bridge's separate-plugin list, and the registry of running group
//! processes a plugin joins.
//!
//! The modes are Bitwig-style hosting modes: one process per plugin, per plugin type, per vendor or one
//! for all. The group key decides which running process a new plugin joins; a crash takes only that
//! process. The registry is the C++'s `groups()` map: an entry is a weak reference, so a process that
//! ended is pruned when the next plugin looks.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};

/// `SandboxMode` (`sandbox.txt`: "0" / none, "1", "type", "vendor", "all").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SandboxMode {
    #[default]
    InProcess,
    PerPlugin,
    PerVendor,
    AllTogether,
    PerPluginType,
}

impl SandboxMode {
    /// `pluginSandboxMode`: the settings file's trimmed text.
    pub fn from_settings(text: &str) -> Self {
        match text.trim() {
            "1" => Self::PerPlugin,
            "vendor" => Self::PerVendor,
            "all" => Self::AllTogether,
            "type" => Self::PerPluginType,
            _ => Self::InProcess,
        }
    }

    /// `setPluginSandboxMode`: what is written to `sandbox.txt`.
    pub fn to_settings(self) -> &'static str {
        match self {
            Self::InProcess => "0",
            Self::PerPlugin => "1",
            Self::PerVendor => "vendor",
            Self::AllTogether => "all",
            Self::PerPluginType => "type",
        }
    }

    pub fn enabled(self) -> bool {
        self != Self::InProcess
    }

    /// `setPluginSandboxEnabled`: on is per-plugin, off is in-process.
    pub fn for_enabled(enabled: bool) -> Self {
        if enabled { Self::PerPlugin } else { Self::InProcess }
    }
}

/// The parts of a plugin description the group key needs (`juce::PluginDescription`).
#[derive(Clone, Copy, Debug, Default)]
pub struct PluginId<'a> {
    pub manufacturer: &'a str,
    pub file_or_identifier: &'a str,
    pub format: &'a str,
    pub unique_id: i32,
}

/// `sandboxGroupFor`: the key of the process a plugin joins, empty for a process of its own.
pub fn sandbox_group_for(plugin: &PluginId<'_>, mode: SandboxMode) -> String {
    match mode {
        SandboxMode::PerVendor => {
            // the vendor as the plugin reports it; one without a vendor name: by its file's folder
            let mut vendor = plugin.manufacturer.trim().to_owned();
            if vendor.is_empty() && is_absolute_path(plugin.file_or_identifier) {
                if let Some(parent) = parent_directory(plugin.file_or_identifier) {
                    vendor = format!("folder:{parent}");
                }
            }
            if vendor.is_empty() {
                String::new()
            } else {
                format!("vendor:{}", vendor.to_lowercase())
            }
        }
        SandboxMode::AllTogether => "all".to_owned(),
        SandboxMode::PerPluginType => format!(
            "plugin:{}|{}|{}",
            plugin.format, plugin.file_or_identifier, plugin.unique_id
        ),
        SandboxMode::InProcess | SandboxMode::PerPlugin => String::new(),
    }
}

/// The key of a running process: a 32-bit bridge process is a group of its own (`"32|"`).
pub fn process_group_key(group: &str, bits32: bool) -> String {
    if group.is_empty() {
        String::new()
    } else if bits32 {
        format!("32|{group}")
    } else {
        group.to_owned()
    }
}

/// `juce::File::isAbsolutePath`: a leading separator, or a drive letter and a separator.
pub fn is_absolute_path(path: &str) -> bool {
    let bytes = path.as_bytes();
    path.starts_with('/')
        || path.starts_with('\\')
        || (bytes.len() >= 3 && bytes[1] == b':' && matches!(bytes[2], b'/' | b'\\'))
}

/// `juce::File::getParentDirectory().getFullPathName()` for the separators JUCE accepts.
pub fn parent_directory(path: &str) -> Option<String> {
    let trimmed = path.trim_end_matches(['/', '\\']);
    let at = trimmed.rfind(['/', '\\'])?;
    let parent = &trimmed[..at];
    if parent.is_empty() {
        Some("/".to_owned())
    } else if parent.len() == 2 && parent.as_bytes()[1] == b':' {
        Some(format!("{parent}\\"))
    } else {
        Some(parent.to_owned())
    }
}

/// `separate-process.txt`: one plugin name per line (`StringArray::fromLines`, trimmed, empty removed).
pub fn parse_separate_list(text: &str) -> Vec<String> {
    text.lines().map(str::trim).filter(|line| !line.is_empty()).map(str::to_owned).collect()
}

/// `pluginAlwaysSeparate`: empty names never match, the rest case-insensitively.
pub fn separate_list_contains(list: &[String], name: &str) -> bool {
    let name = name.trim();
    !name.is_empty() && list.iter().any(|entry| entry.trim().eq_ignore_ascii_case(name))
}

/// `setPluginAlwaysSeparate`: the list without `name`, then with it when `on`.
pub fn toggle_separate(list: &mut Vec<String>, name: &str, on: bool) {
    let name = name.trim();
    if name.is_empty() {
        return;
    }
    list.retain(|entry| !entry.trim().eq_ignore_ascii_case(name));
    if on {
        list.push(name.to_owned());
    }
}

/// The text `setPluginAlwaysSeparate` writes: the entries and a final newline (empty for an empty list).
pub fn format_separate_list(list: &[String]) -> String {
    if list.is_empty() {
        String::new()
    } else {
        format!("{}\n", list.join("\n"))
    }
}

/// `bridge32Supported`: a 32-bit module can only be loaded by a 32-bit process, so the bridge exists on
/// Windows x64 only.
pub fn bridge32_supported() -> bool {
    cfg!(all(windows, target_arch = "x86_64"))
}

/// `bridge32Executable` for a given environment value and running executable: `LYNX_BRIDGE32` (tests)
/// when it is set and not empty, else `LYNX-bridge32.exe` beside the executable.
pub fn bridge32_executable_in(custom: Option<&std::path::Path>, current_executable: &std::path::Path) -> std::path::PathBuf {
    match custom {
        Some(path) if !path.as_os_str().is_empty() => path.to_path_buf(),
        _ => current_executable.with_file_name("LYNX-bridge32.exe"),
    }
}

/// `bridge32Executable`: the 32-bit bridge beside this executable, or the one `LYNX_BRIDGE32` names.
pub fn bridge32_executable() -> std::path::PathBuf {
    let custom = std::env::var_os("LYNX_BRIDGE32").map(std::path::PathBuf::from);
    let current = std::env::current_exe().unwrap_or_default();
    bridge32_executable_in(custom.as_deref(), &current)
}

/// The running processes by group key (`groups()`): a plugin of a group joins its process while it lives.
pub struct GroupRegistry<T> {
    groups: Mutex<HashMap<String, Weak<T>>>,
}

impl<T> Default for GroupRegistry<T> {
    fn default() -> Self {
        Self { groups: Mutex::new(HashMap::new()) }
    }
}

impl<T> GroupRegistry<T> {
    /// `createSandboxedPlugin`'s lookup: the group's live process, else `create()` (a new one, registered
    /// under the key; an empty key is a process of its own, never registered). Ended processes are pruned.
    pub fn join(&self, key: &str, create: impl FnOnce() -> Arc<T>, is_dead: impl Fn(&T) -> bool) -> Arc<T> {
        if key.is_empty() {
            return create();
        }
        let mut groups = self.groups.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(alive) = groups.get(key).and_then(Weak::upgrade) {
            if !is_dead(&alive) {
                return alive;
            }
        }
        let process = create();
        groups.insert(key.to_owned(), Arc::downgrade(&process));
        groups.retain(|_, weak| weak.strong_count() > 0);
        process
    }

    /// `sandboxProcessCount`: the registered processes that are still alive.
    pub fn alive_count(&self, is_dead: impl Fn(&T) -> bool) -> usize {
        let groups = self.groups.lock().unwrap_or_else(|e| e.into_inner());
        groups.values().filter_map(Weak::upgrade).filter(|p| !is_dead(p)).count()
    }

    /// Drops the entries whose process is gone.
    pub fn prune(&self) {
        let mut groups = self.groups.lock().unwrap_or_else(|e| e.into_inner());
        groups.retain(|_, weak| weak.strong_count() > 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[test]
    fn the_sandbox_mode_is_read_and_written_as_the_cpp_text() {
        assert_eq!(SandboxMode::from_settings("1"), SandboxMode::PerPlugin);
        assert_eq!(SandboxMode::from_settings(" vendor \n"), SandboxMode::PerVendor);
        assert_eq!(SandboxMode::from_settings("all"), SandboxMode::AllTogether);
        assert_eq!(SandboxMode::from_settings("type"), SandboxMode::PerPluginType);
        assert_eq!(SandboxMode::from_settings("0"), SandboxMode::InProcess);
        assert_eq!(SandboxMode::from_settings(""), SandboxMode::InProcess);
        for mode in [SandboxMode::InProcess, SandboxMode::PerPlugin, SandboxMode::PerVendor, SandboxMode::AllTogether, SandboxMode::PerPluginType] {
            assert_eq!(SandboxMode::from_settings(mode.to_settings()), mode);
        }
        assert!(!SandboxMode::InProcess.enabled());
        assert!(SandboxMode::PerPlugin.enabled());
        // setPluginSandboxEnabled: on is per-plugin, off is in-process
        assert_eq!(SandboxMode::for_enabled(true), SandboxMode::PerPlugin);
        assert_eq!(SandboxMode::for_enabled(false).to_settings(), "0");
    }

    #[test]
    fn the_group_key_follows_the_mode() {
        let plugin = PluginId {
            manufacturer: "  Acme Audio ",
            file_or_identifier: "/plugins/Acme/Synth.vst3",
            format: "VST3",
            unique_id: 0x4c58,
        };
        assert_eq!(sandbox_group_for(&plugin, SandboxMode::PerPlugin), "");
        assert_eq!(sandbox_group_for(&plugin, SandboxMode::InProcess), "");
        assert_eq!(sandbox_group_for(&plugin, SandboxMode::AllTogether), "all");
        assert_eq!(sandbox_group_for(&plugin, SandboxMode::PerVendor), "vendor:acme audio");
        assert_eq!(sandbox_group_for(&plugin, SandboxMode::PerPluginType), "plugin:VST3|/plugins/Acme/Synth.vst3|19544");
        // no vendor name: the file's folder
        let own = PluginId { manufacturer: "", ..plugin };
        assert_eq!(sandbox_group_for(&own, SandboxMode::PerVendor), "vendor:folder:/plugins/acme");
        // and no folder either: a process of its own
        let bare = PluginId { manufacturer: "", file_or_identifier: "SomePlugin", ..plugin };
        assert_eq!(sandbox_group_for(&bare, SandboxMode::PerVendor), "");
    }

    #[test]
    fn the_bridge_is_a_group_of_its_own() {
        assert_eq!(process_group_key("", false), "");
        assert_eq!(process_group_key("", true), "");
        assert_eq!(process_group_key("all", false), "all");
        assert_eq!(process_group_key("all", true), "32|all");
    }

    #[test]
    fn paths_use_both_separators() {
        assert!(is_absolute_path("/a/b"));
        assert!(is_absolute_path("C:\\a\\b"));
        assert!(is_absolute_path("C:/a/b"));
        assert!(!is_absolute_path("a/b"));
        assert_eq!(parent_directory("/a/b/c.dll").as_deref(), Some("/a/b"));
        assert_eq!(parent_directory("C:\\a\\c.dll").as_deref(), Some("C:\\a"));
        assert_eq!(parent_directory("C:\\c.dll").as_deref(), Some("C:\\"));
        assert_eq!(parent_directory("/c.dll").as_deref(), Some("/"));
        assert_eq!(parent_directory("c.dll"), None);
    }

    #[test]
    fn the_separate_list_is_trimmed_and_case_insensitive() {
        let mut list = parse_separate_list(" Synth X \n\n old delay\r\n");
        assert_eq!(list, ["Synth X", "old delay"]);
        assert!(separate_list_contains(&list, "synth x"));
        assert!(!separate_list_contains(&list, ""));
        assert!(!separate_list_contains(&list, "other"));
        toggle_separate(&mut list, "SYNTH X", true); // moves it to the end, once
        assert_eq!(list, ["old delay", "SYNTH X"]);
        toggle_separate(&mut list, "new", true);
        assert_eq!(format_separate_list(&list), "old delay\nSYNTH X\nnew\n");
        toggle_separate(&mut list, "old delay", false);
        assert_eq!(list, ["SYNTH X", "new"]);
        toggle_separate(&mut list, "  ", true); // ignored
        assert_eq!(list.len(), 2);
        assert_eq!(format_separate_list(&[]), "");
    }

    #[test]
    fn the_bridge_executable_is_the_environment_override_or_a_sibling() {
        use std::path::{Path, PathBuf};
        let current = Path::new("/opt/lynx/LYNX");
        assert_eq!(bridge32_executable_in(None, current), PathBuf::from("/opt/lynx/LYNX-bridge32.exe"));
        assert_eq!(bridge32_executable_in(Some(Path::new("")), current), PathBuf::from("/opt/lynx/LYNX-bridge32.exe"));
        assert_eq!(bridge32_executable_in(Some(Path::new("/tmp/other-bridge.exe")), current), PathBuf::from("/tmp/other-bridge.exe"));
    }

    struct FakeProcess {
        dead: AtomicBool,
    }

    #[test]
    fn a_plugin_joins_its_groups_live_process() {
        let registry = GroupRegistry::<FakeProcess>::default();
        let make = || Arc::new(FakeProcess { dead: AtomicBool::new(false) });
        let first = registry.join("all", &make, |p| p.dead.load(Ordering::Acquire));
        let second = registry.join("all", &make, |p| p.dead.load(Ordering::Acquire));
        assert!(Arc::ptr_eq(&first, &second));
        assert_eq!(registry.alive_count(|p| p.dead.load(Ordering::Acquire)), 1);
        // a dead process is replaced
        first.dead.store(true, Ordering::Release);
        let third = registry.join("all", &make, |p| p.dead.load(Ordering::Acquire));
        assert!(!Arc::ptr_eq(&first, &third));
        // an empty key is never registered
        let own = registry.join("", &make, |_| false);
        drop(own);
        assert_eq!(registry.alive_count(|p| p.dead.load(Ordering::Acquire)), 1);
        // an ended process is pruned when its Arc goes
        drop(third);
        registry.prune();
        assert_eq!(registry.alive_count(|p| p.dead.load(Ordering::Acquire)), 0);
    }

    #[test]
    fn the_mode_text_is_exact() {
        // pluginSandboxMode compares the trimmed text exactly: other case is in-process
        assert_eq!(SandboxMode::from_settings(" Vendor "), SandboxMode::InProcess);
        assert_eq!(SandboxMode::from_settings("ALL"), SandboxMode::InProcess);
        assert_eq!(SandboxMode::from_settings(" vendor\n"), SandboxMode::PerVendor);
        assert_eq!(SandboxMode::from_settings("type\r\n"), SandboxMode::PerPluginType);
    }

    #[test]
    fn paths_cover_unc_drive_relative_and_roots() {
        assert!(is_absolute_path("\\\\server\\share\\x.dll"));
        assert!(is_absolute_path("\\server"));
        assert!(!is_absolute_path(""));
        assert!(!is_absolute_path("C:foo")); // a drive-relative path has no separator after the colon
        assert_eq!(parent_directory("/a/b/").as_deref(), Some("/a"));
        assert_eq!(parent_directory("C:\\a\\").as_deref(), Some("C:\\"));
        assert_eq!(parent_directory("a/b").as_deref(), Some("a"));
        assert_eq!(parent_directory("b").as_deref(), None);
    }

    #[test]
    fn a_vendorless_plugin_at_a_drive_root_groups_by_the_root() {
        // sandboxGroupFor: File(file).getParentDirectory().getFullPathName() - "/Synth.dll" is "/"
        let plugin = PluginId { manufacturer: "", file_or_identifier: "/Synth.dll", format: "VST3", unique_id: 1 };
        assert_eq!(sandbox_group_for(&plugin, SandboxMode::PerVendor), "vendor:folder:/");
    }
}

//! Pure-logic sandbox configuration, grouping, separate-process list, bitness cache, and death log
//! from `src/engine/PluginSandbox.h` and `src/engine/PluginSandbox.cpp`.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

use crate::plugin::PluginDescription;

pub const PLUGIN_SANDBOX_ID: &str = "lynx-plugin-host";
pub const DEATH_SLOTS: usize = 16;

/// How plugins run when sandboxing is enabled (`src/engine/PluginSandbox.h`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(i32)]
pub enum SandboxMode {
    #[default]
    InProcess = 0,
    PerPlugin = 1,
    PerVendor = 2,
    AllTogether = 3,
    PerPluginType = 4,
}

impl SandboxMode {
    /// Parses `sandbox.txt` contents (`"1"`, `"vendor"`, `"all"`, `"type"`; else `InProcess`).
    pub fn from_config_str(s: &str) -> Self {
        match s.trim() {
            "1" => Self::PerPlugin,
            "vendor" => Self::PerVendor,
            "all" => Self::AllTogether,
            "type" => Self::PerPluginType,
            _ => Self::InProcess,
        }
    }

    /// Formats the mode for `sandbox.txt`.
    pub fn as_config_str(self) -> &'static str {
        match self {
            Self::InProcess => "0",
            Self::PerPlugin => "1",
            Self::PerVendor => "vendor",
            Self::AllTogether => "all",
            Self::PerPluginType => "type",
        }
    }

    pub fn is_enabled(self) -> bool {
        self != Self::InProcess
    }
}

/// Reads `sandbox.txt` if present; missing or unreadable files default to `SandboxMode::InProcess`.
pub fn read_sandbox_mode(path: &Path) -> SandboxMode {
    std::fs::read_to_string(path)
        .map(|s| SandboxMode::from_config_str(&s))
        .unwrap_or(SandboxMode::InProcess)
}

/// Writes `sandbox.txt`.
pub fn write_sandbox_mode(path: &Path, mode: SandboxMode) -> std::io::Result<()> {
    std::fs::write(path, mode.as_config_str())
}

fn is_absolute_plugin_path(path: &str) -> bool {
    let bytes = path.as_bytes();
    path.starts_with('/')
        || path.starts_with('\\')
        || (bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && (bytes[2] == b'\\' || bytes[2] == b'/'))
}

fn parent_directory(path: &str) -> &str {
    let trimmed = path.trim_end_matches(['/', '\\']);
    match trimmed.rfind(['/', '\\']) {
        Some(0) => {
            if trimmed.starts_with('/') {
                "/"
            } else {
                ""
            }
        }
        Some(idx) => {
            if idx == 2 && trimmed.as_bytes().get(1) == Some(&b':') {
                &trimmed[..=idx]
            } else {
                &trimmed[..idx]
            }
        }
        None => "",
    }
}

/// Returns the process group key for `description` under `mode` (empty string = own process).
pub fn sandbox_group_for(description: &PluginDescription, mode: SandboxMode) -> String {
    match mode {
        SandboxMode::PerVendor => {
            let mut vendor = description.manufacturer_name.trim().to_string();
            if vendor.is_empty() && is_absolute_plugin_path(&description.file_or_identifier) {
                let parent = parent_directory(&description.file_or_identifier);
                if !parent.is_empty() {
                    vendor = format!("folder:{parent}");
                }
            }
            if vendor.is_empty() {
                String::new()
            } else {
                format!("vendor:{}", vendor.to_lowercase())
            }
        }
        SandboxMode::AllTogether => "all".to_string(),
        SandboxMode::PerPluginType => format!(
            "plugin:{}|{}|{}",
            description.plugin_format_name,
            description.file_or_identifier,
            description.unique_id as i32
        ),
        SandboxMode::InProcess | SandboxMode::PerPlugin => String::new(),
    }
}

/// Parses `separate-process.txt` lines: trims each line and drops empty entries.
pub fn parse_separate_list(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .collect()
}

/// Formats `separate-process.txt` contents (`name\n` per line, empty if no entries).
pub fn format_separate_list(list: &[String]) -> String {
    if list.is_empty() {
        String::new()
    } else {
        format!("{}\n", list.join("\n"))
    }
}

/// Case-insensitive membership check matching JUCE's `StringArray::contains(name.trim(), true)`.
pub fn plugin_always_separate(list: &[String], name: &str) -> bool {
    let trimmed = name.trim();
    !trimmed.is_empty() && list.iter().any(|entry| entry.eq_ignore_ascii_case(trimmed))
}

/// Adds or removes `name` (case-insensitive, trimmed) in `list`.
pub fn set_plugin_always_separate(list: &mut Vec<String>, name: &str, on: bool) {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return;
    }
    list.retain(|entry| !entry.eq_ignore_ascii_case(trimmed));
    if on {
        list.push(trimmed.to_string());
    }
}

/// Reads `separate-process.txt`, returning an empty list if missing.
pub fn read_separate_list(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path)
        .map(|s| parse_separate_list(&s))
        .unwrap_or_default()
}

/// Writes `separate-process.txt`.
pub fn write_separate_list(path: &Path, list: &[String]) -> std::io::Result<()> {
    std::fs::write(path, format_separate_list(list))
}

/// A sandboxed plugin whose child process died during the session (`SandboxDeath`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SandboxDeath {
    pub plugin: String,
    pub crashed: bool,
    pub bits32: bool,
    pub group: String,
    pub alone: bool,
}

/// Fixed-capacity (`DEATH_SLOTS = 16`) ring buffer of sandbox deaths (`pluginSandboxDeaths`).
pub struct DeathLog {
    slots: Mutex<[SandboxDeath; DEATH_SLOTS]>,
    death_count: AtomicUsize,
    recorded: AtomicUsize,
    show_alerts: AtomicBool,
}

impl Default for DeathLog {
    fn default() -> Self {
        Self::new()
    }
}

impl DeathLog {
    pub fn new() -> Self {
        Self {
            slots: Mutex::new(std::array::from_fn(|_| SandboxDeath::default())),
            death_count: AtomicUsize::new(0),
            recorded: AtomicUsize::new(0),
            show_alerts: AtomicBool::new(true),
        }
    }

    pub fn set_alerts(&self, show: bool) {
        self.show_alerts.store(show, Ordering::SeqCst);
    }

    pub fn alerts_enabled(&self) -> bool {
        self.show_alerts.load(Ordering::SeqCst)
    }

    /// Records a death if alerts are enabled; returns `true` when recorded.
    pub fn record(&self, plugin: &str, group: &str, crashed: bool, bits32: bool, alone: bool) -> bool {
        if !self.alerts_enabled() {
            return false;
        }
        let n = self.death_count.fetch_add(1, Ordering::AcqRel);
        if let Ok(mut slots) = self.slots.lock() {
            slots[n % DEATH_SLOTS] = SandboxDeath {
                plugin: truncate_utf8(plugin, 127),
                crashed,
                bits32,
                group: truncate_utf8(group, 63),
                alone,
            };
        }
        self.recorded.fetch_add(1, Ordering::AcqRel);
        true
    }

    pub fn count(&self) -> usize {
        self.recorded.load(Ordering::Acquire)
    }

    /// Returns up to the most recent `DEATH_SLOTS` deaths, oldest first / newest last.
    pub fn deaths(&self) -> Vec<SandboxDeath> {
        let n = self.count();
        let start = n.saturating_sub(DEATH_SLOTS);
        let Ok(slots) = self.slots.lock() else {
            return Vec::new();
        };
        (start..n).map(|i| slots[i % DEATH_SLOTS].clone()).collect()
    }
}

fn truncate_utf8(s: &str, max_bytes: usize) -> String {
    if s.len() <= max_bytes {
        return s.to_string();
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_string()
}

fn global_death_log() -> &'static DeathLog {
    static LOG: OnceLock<DeathLog> = OnceLock::new();
    LOG.get_or_init(DeathLog::new)
}

pub fn set_plugin_sandbox_alerts(show: bool) {
    global_death_log().set_alerts(show);
}

pub fn record_plugin_sandbox_death(plugin: &str, group: &str, crashed: bool, bits32: bool, alone: bool) -> bool {
    global_death_log().record(plugin, group, crashed, bits32, alone)
}

pub fn plugin_sandbox_death_count() -> usize {
    global_death_log().count()
}

pub fn plugin_sandbox_deaths() -> Vec<SandboxDeath> {
    global_death_log().deaths()
}

/// True for plugin formats backed by a native module file (`"VST"` or `"VST3"`).
pub fn has_module_file(description: &PluginDescription) -> bool {
    description.plugin_format_name == "VST" || description.plugin_format_name == "VST3"
}

/// Cached 32-bit module answers (`plugin-bits.txt`: `"<0|1>\t<date_ms>\t<path>"`).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct BitsCache {
    entries: BTreeMap<String, (i64, bool)>,
    dirty: bool,
}

impl BitsCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn load_from_str(&mut self, text: &str) {
        for line in text.lines() {
            let Some((bits, rest)) = line.split_once('\t') else {
                continue;
            };
            let Some((stamp_str, path)) = rest.split_once('\t') else {
                continue;
            };
            if (bits == "0" || bits == "1") && !path.is_empty() {
                let stamp = stamp_str.trim().parse::<i64>().unwrap_or(0);
                self.entries.insert(path.to_string(), (stamp, bits == "1"));
            }
        }
    }

    pub fn to_config_string(&self) -> String {
        let mut out = String::new();
        for (path, (stamp, is32)) in &self.entries {
            out.push(if *is32 { '1' } else { '0' });
            out.push('\t');
            out.push_str(&stamp.to_string());
            out.push('\t');
            out.push_str(path);
            out.push('\n');
        }
        out
    }

    pub fn get(&self, file_or_identifier: &str, stamp_ms: i64) -> Option<bool> {
        self.entries
            .get(file_or_identifier)
            .filter(|(cached_stamp, _)| *cached_stamp == stamp_ms)
            .map(|(_, is32)| *is32)
    }

    pub fn known(&self, description: &PluginDescription, bridge32_supported: bool) -> Option<bool> {
        if !bridge32_supported || !has_module_file(description) {
            return Some(false);
        }
        self.entries
            .get(&description.file_or_identifier)
            .map(|(_, is32)| *is32)
    }

    pub fn insert(&mut self, file_or_identifier: impl Into<String>, stamp_ms: i64, is32: bool) -> bool {
        let key = file_or_identifier.into();
        let changed = self.entries.get(&key).is_none_or(|(_, old)| *old != is32);
        self.entries.insert(key, (stamp_ms, is32));
        self.dirty = true;
        changed
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn clear_dirty(&mut self) {
        self.dirty = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sandbox_mode_config_round_trip() {
        for (raw, expected) in [
            ("1", SandboxMode::PerPlugin),
            ("  vendor \n", SandboxMode::PerVendor),
            ("all", SandboxMode::AllTogether),
            ("type", SandboxMode::PerPluginType),
            ("0", SandboxMode::InProcess),
            ("", SandboxMode::InProcess),
            ("unknown", SandboxMode::InProcess),
        ] {
            assert_eq!(SandboxMode::from_config_str(raw), expected);
        }

        for mode in [
            SandboxMode::InProcess,
            SandboxMode::PerPlugin,
            SandboxMode::PerVendor,
            SandboxMode::AllTogether,
            SandboxMode::PerPluginType,
        ] {
            assert_eq!(SandboxMode::from_config_str(mode.as_config_str()), mode);
            assert_eq!(mode.is_enabled(), mode != SandboxMode::InProcess);
        }
    }

    #[test]
    fn sandbox_group_for_all_modes() {
        let mut desc = PluginDescription {
            name: "Synth".into(),
            plugin_format_name: "VST3".into(),
            manufacturer_name: "  Acme Audio  ".into(),
            file_or_identifier: "/opt/plugins/Acme/Synth.vst3".into(),
            unique_id: 42,
            ..Default::default()
        };

        assert_eq!(sandbox_group_for(&desc, SandboxMode::InProcess), "");
        assert_eq!(sandbox_group_for(&desc, SandboxMode::PerPlugin), "");
        assert_eq!(sandbox_group_for(&desc, SandboxMode::AllTogether), "all");
        assert_eq!(sandbox_group_for(&desc, SandboxMode::PerVendor), "vendor:acme audio");
        assert_eq!(
            sandbox_group_for(&desc, SandboxMode::PerPluginType),
            "plugin:VST3|/opt/plugins/Acme/Synth.vst3|42"
        );

        // Missing manufacturer falls back to parent folder for absolute paths.
        desc.manufacturer_name.clear();
        assert_eq!(
            sandbox_group_for(&desc, SandboxMode::PerVendor),
            "vendor:folder:/opt/plugins/acme"
        );

        // Relative / non-path identifier with empty manufacturer yields empty group.
        desc.file_or_identifier = "InternalSynth".into();
        assert_eq!(sandbox_group_for(&desc, SandboxMode::PerVendor), "");
    }

    #[test]
    fn separate_process_list_parse_format_and_update() {
        let mut list = parse_separate_list("  Serum \n\n  Diva\r\n");
        assert_eq!(list, vec!["Serum".to_string(), "Diva".to_string()]);
        assert!(plugin_always_separate(&list, "serum"));
        assert!(plugin_always_separate(&list, " DIVA "));
        assert!(!plugin_always_separate(&list, ""));
        assert!(!plugin_always_separate(&list, "Vital"));

        // Case-insensitive replace / deduplication.
        set_plugin_always_separate(&mut list, "SERUM", true);
        assert_eq!(list, vec!["Diva".to_string(), "SERUM".to_string()]);

        set_plugin_always_separate(&mut list, "   ", true);
        assert_eq!(list.len(), 2);

        set_plugin_always_separate(&mut list, "diva", false);
        assert_eq!(list, vec!["SERUM".to_string()]);
        assert_eq!(format_separate_list(&list), "SERUM\n");

        set_plugin_always_separate(&mut list, "serum", false);
        assert!(list.is_empty());
        assert_eq!(format_separate_list(&list), "");
    }

    #[test]
    fn death_log_ring_buffer_and_alerts_toggle() {
        let log = DeathLog::new();
        assert_eq!(log.count(), 0);
        assert!(log.deaths().is_empty());

        log.set_alerts(false);
        assert!(!log.record("Muted", "", true, false, true));
        assert_eq!(log.count(), 0);

        log.set_alerts(true);
        for i in 0..20 {
            assert!(log.record(&format!("Plugin{i}"), "vendor:acme", i % 2 == 0, i % 3 == 0, i == 0));
        }

        assert_eq!(log.count(), 20);
        let recent = log.deaths();
        assert_eq!(recent.len(), DEATH_SLOTS);
        assert_eq!(recent[0].plugin, "Plugin4");
        assert_eq!(recent[15].plugin, "Plugin19");
        assert_eq!(recent[15].group, "vendor:acme");
        assert!(!recent[15].crashed);
        assert!(!recent[15].alone);
    }

    #[test]
    fn bits_cache_parse_lookup_and_format() {
        let mut cache = BitsCache::new();
        cache.load_from_str("1\t1700000\t/plugins/a.dll\n0\t1700001\t/plugins/b.vst3\nbadline\n2\t10\t/x\n");
        assert_eq!(cache.get("/plugins/a.dll", 1700000), Some(true));
        assert_eq!(cache.get("/plugins/a.dll", 1700009), None);
        assert_eq!(cache.get("/plugins/b.vst3", 1700001), Some(false));

        let vst = PluginDescription {
            plugin_format_name: "VST".into(),
            file_or_identifier: "/plugins/a.dll".into(),
            ..Default::default()
        };
        let au = PluginDescription {
            plugin_format_name: "AudioUnit".into(),
            file_or_identifier: "AU:Test".into(),
            ..Default::default()
        };
        assert_eq!(cache.known(&vst, true), Some(true));
        assert_eq!(cache.known(&vst, false), Some(false));
        assert_eq!(cache.known(&au, true), Some(false));

        assert!(!cache.is_dirty());
        assert!(!cache.insert("/plugins/a.dll", 1700002, true));
        assert!(cache.is_dirty());
        assert!(cache.insert("/plugins/c.dll", 1700003, true));
        assert_eq!(
            cache.to_config_string(),
            "1\t1700002\t/plugins/a.dll\n0\t1700001\t/plugins/b.vst3\n1\t1700003\t/plugins/c.dll\n"
        );
    }
}

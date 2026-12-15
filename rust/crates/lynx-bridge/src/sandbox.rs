//! Pure-logic sandbox configuration, grouping, separate-process list, bitness cache, and death log
//! from `src/engine/PluginSandbox.h` and `src/engine/PluginSandbox.cpp`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, UNIX_EPOCH};

use lynx_platform::pearch;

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

/// `pluginSandboxEnabled`: anything but in-process.
pub fn plugin_sandbox_enabled(path: &Path) -> bool {
    read_sandbox_mode(path).is_enabled()
}

/// `setPluginSandboxEnabled`: on is per-plugin, off is in-process.
pub fn set_plugin_sandbox_enabled(path: &Path, enabled: bool) -> std::io::Result<()> {
    write_sandbox_mode(path, if enabled { SandboxMode::PerPlugin } else { SandboxMode::InProcess })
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

/// `canAlwaysRunSeparately` (`ui/PluginWindow.cpp`): the "Always run … in a separate process" offer —
/// a named plugin ("?" is the unknown name), not when every plugin already runs separately
/// (`pluginSandboxEnabled`), and not when it is already on the separate list.
pub fn can_always_run_separately(plugin: &str, sandbox_enabled: bool, separate_list: &[String]) -> bool {
    !plugin.is_empty() && plugin != "?" && !sandbox_enabled && !plugin_always_separate(separate_list, plugin)
}

/// MainComponent's sandbox-death watch (`pluginSandboxDeathCount() != sandboxDeathsSeen`): a prompt
/// is due when the count moved, and `fresh` is how many deaths arrived since `seen` — at least 1,
/// as its `jmax(1, deaths - seen)`.
pub fn fresh_sandbox_death_count(total: usize, seen: usize) -> Option<usize> {
    (total != seen).then(|| total.saturating_sub(seen).max(1))
}

/// The other plugins that died with the last death (`withIt` in MainComponent): same process group,
/// another name, among the last `fresh` records, deduped in order. Empty when the last death was
/// alone in its process.
pub fn sandbox_death_companions(deaths: &[SandboxDeath], fresh: usize) -> Vec<String> {
    let Some(last) = deaths.last() else { return Vec::new() };
    if last.alone {
        return Vec::new();
    }
    let start = deaths.len().saturating_sub(fresh);
    let mut out: Vec<String> = Vec::new();
    for death in &deaths[start..deaths.len() - 1] {
        if death.group == last.group && death.plugin != last.plugin && !out.contains(&death.plugin) {
            out.push(death.plugin.clone());
        }
    }
    out
}

/// The tail of a sandbox death's `plugin-crashes.log` line, after `<time>  <plugin>  `
/// (MainComponent): crashed or stopped responding, where it ran, and ", with …" for its group.
pub fn sandbox_death_log_tail(death: &SandboxDeath, with_it: &[String]) -> String {
    let mut tail = if death.crashed { "crashed".to_string() } else { "stopped responding".to_string() };
    if death.bits32 {
        tail.push_str(" (32-bit bridge)");
    } else if !death.group.is_empty() {
        tail.push_str(&format!(" (process group {})", death.group));
    } else {
        tail.push_str(" (separate process)");
    }
    if !with_it.is_empty() {
        tail.push_str(&format!(", with {}", with_it.join(", ")));
    }
    tail
}

/// What the separate-process death prompt's answer does (MainComponent's
/// `announceSeparateProcessCrash`; JUCE: first button 1, the last 0): Reload (the whole group when
/// it came down together, else that plugin), Save as…, or nothing (Close).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SandboxDeathChoice {
    ReloadAll,
    ReloadPlugin,
    SaveAsNew,
    Nothing,
}

/// Maps the prompt's result: 1 Reload, 2 Save as…, anything else (Close is 0) nothing.
pub fn sandbox_death_choice(result: i32, whole_group_down: bool) -> SandboxDeathChoice {
    match result {
        1 if whole_group_down => SandboxDeathChoice::ReloadAll,
        1 => SandboxDeathChoice::ReloadPlugin,
        2 => SandboxDeathChoice::SaveAsNew,
        _ => SandboxDeathChoice::Nothing,
    }
}

/// What the in-process crash prompt's answer does (MainComponent; JUCE: first button 1, last 0):
/// 1 is Reload when offered, and the separate-process button is then 2, else 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CrashPromptChoice {
    Reload,
    RunSeparately,
    Nothing,
}

/// Maps the prompt's result given its buttons: `reload` offered, `separate` offered.
pub fn crash_prompt_choice(result: i32, reload: bool, separate: bool) -> CrashPromptChoice {
    if result == 1 && reload {
        CrashPromptChoice::Reload
    } else if separate && result == if reload { 2 } else { 1 } {
        CrashPromptChoice::RunSeparately
    } else {
        CrashPromptChoice::Nothing
    }
}

/// True for plugin formats backed by a native module file (`"VST"` or `"VST3"`).
pub fn has_module_file(description: &PluginDescription) -> bool {
    description.plugin_format_name == "VST" || description.plugin_format_name == "VST3"
}

/// `juce::String::getLargeIntValue`: skip leading whitespace, an optional sign, then digits until the
/// first non-digit; saturate at the end of the `i64` range; `0` when there is no digit.
fn parse_large_int(s: &str) -> i64 {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    let mut negative = false;
    if i < bytes.len() && (bytes[i] == b'-' || bytes[i] == b'+') {
        negative = bytes[i] == b'-';
        i += 1;
    }
    // Saturate at the end of the range, symmetric for both signs, so every i64 survives a save/load.
    let limit = if negative { i64::MAX as u64 + 1 } else { i64::MAX as u64 };
    let mut current: u64 = 0;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        current = current.saturating_mul(10).saturating_add(u64::from(bytes[i] - b'0'));
        if current >= limit {
            current = limit;
            break;
        }
        i += 1;
    }
    if negative {
        if current == i64::MAX as u64 + 1 { i64::MIN } else { -(current as i64) }
    } else {
        current as i64
    }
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
                let stamp = parse_large_int(stamp_str);
                self.entries.insert(path.to_string(), (stamp, bits == "1"));
            }
        }
    }

    /// Loads `plugin-bits.txt`. A missing or unreadable file adds nothing (`loadFileAsString`).
    pub fn load_from_file(&mut self, path: &Path) {
        if let Ok(text) = std::fs::read_to_string(path) {
            self.load_from_str(&text);
        }
    }

    /// Writes `plugin-bits.txt` when dirty. A failed write keeps the cache dirty for a retry.
    pub fn save_to_file(&mut self, path: &Path) -> std::io::Result<()> {
        if !self.dirty {
            return Ok(());
        }
        std::fs::write(path, self.to_config_string())?;
        self.dirty = false;
        Ok(())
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

/// `bridge32Supported` (`PluginSandbox.cpp`): only a Windows x64 build can run 32-bit modules.
pub fn bridge32_supported() -> bool {
    cfg!(all(windows, target_arch = "x86_64"))
}

/// `bridge32Executable`: `LYNX_BRIDGE32` (tests) when set and non-empty, else `LYNX-bridge32.exe`
/// beside the current executable.
pub fn bridge32_executable_from(custom: Option<&str>, current_executable: &Path) -> PathBuf {
    if let Some(custom) = custom.filter(|custom| !custom.is_empty()) {
        return PathBuf::from(custom);
    }
    match current_executable.parent() {
        Some(parent) => parent.join("LYNX-bridge32.exe"),
        None => PathBuf::from("LYNX-bridge32.exe"),
    }
}

/// `bridge32Executable` with this process's environment and executable.
pub fn bridge32_executable() -> PathBuf {
    bridge32_executable_from(
        std::env::var("LYNX_BRIDGE32").ok().as_deref(),
        &std::env::current_exe().unwrap_or_default(),
    )
}

/// `moduleStamp`: the module file's last-modification time in milliseconds; `0` for a relative
/// path (JUCE reads `File("")`) and for a file that cannot be stat'ed.
pub fn module_stamp(file_or_identifier: &str) -> i64 {
    if !is_absolute_plugin_path(file_or_identifier) {
        return 0;
    }
    let Ok(modified) = std::fs::metadata(file_or_identifier).and_then(|m| m.modified()) else {
        return 0;
    };
    match modified.duration_since(UNIX_EPOCH) {
        Ok(elapsed) => elapsed.as_millis() as i64,
        Err(before_epoch) => -(before_epoch.duration().as_millis() as i64),
    }
}

fn file_arch(path: &Path) -> pearch::Arch {
    use std::io::Read;

    let Ok(mut file) = std::fs::File::open(path) else {
        return pearch::Arch::Unknown;
    };
    let mut head = [0u8; pearch::HEADER_BYTES];
    let got = file.read(&mut head).unwrap_or(0);
    pearch::from_header(&head[..got])
}

/// `moduleArch`: a DLL / single-file `.vst3` by its header; a VST3 bundle by the module it has (a
/// bundle with a 64-bit module is 64-bit even when it also carries a 32-bit one: x64, then arm64,
/// then x86 is probed).
pub fn module_arch(path: &str) -> pearch::Arch {
    if !is_absolute_plugin_path(path) {
        return pearch::Arch::Unknown;
    }
    let file = Path::new(path);
    if file.is_dir() {
        let contents = file.join("Contents");
        if let Some(name) = file.file_name() {
            for arch in [pearch::Arch::X64, pearch::Arch::Arm64, pearch::Arch::X86] {
                let module = contents.join(pearch::vst3_folder(arch)).join(name);
                if module.is_file() {
                    return file_arch(&module);
                }
            }
        }
        pearch::Arch::Unknown
    } else if file.is_file() {
        file_arch(file)
    } else {
        pearch::Arch::Unknown
    }
}

type StampFn = dyn Fn(&str) -> i64 + Send + Sync;
type ArchFn = dyn Fn(&str) -> pearch::Arch + Send + Sync;

/// `refreshPluginBitness` / `waitForPluginBitness` / `isModule32Bit` / `knownPlugin32Bit` /
/// `isPlugin32Bit` over a [`BitsCache`]: the cache is loaded from `file` (`plugin-bits.txt`) once,
/// answers are refreshed on one background thread at a time, and the cache is saved when a refresh
/// finishes (an `is_module_32_bit` lookup only marks it dirty).
pub struct BitnessRefresher {
    cache: Arc<Mutex<BitsCache>>,
    refreshing: Arc<AtomicBool>,
    supported: bool,
    file: PathBuf,
    stamp: Arc<StampFn>,
    arch: Arc<ArchFn>,
}

impl BitnessRefresher {
    pub fn new(supported: bool, file: impl Into<PathBuf>) -> Self {
        Self::with_providers(supported, file, Arc::new(module_stamp), Arc::new(module_arch))
    }

    pub(crate) fn with_providers(
        supported: bool,
        file: impl Into<PathBuf>,
        stamp: Arc<StampFn>,
        arch: Arc<ArchFn>,
    ) -> Self {
        let file = file.into();
        let mut cache = BitsCache::new();
        cache.load_from_file(&file);
        Self {
            cache: Arc::new(Mutex::new(cache)),
            refreshing: Arc::new(AtomicBool::new(false)),
            supported,
            file,
            stamp,
            arch,
        }
    }

    fn lock_cache(&self) -> std::sync::MutexGuard<'_, BitsCache> {
        self.cache.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn is_refreshing(&self) -> bool {
        self.refreshing.load(Ordering::Acquire)
    }

    /// `knownPlugin32Bit`: the cached answer, `Some(false)` when unsupported or not a module
    /// format, `None` when nobody looked yet (the file's date is not consulted).
    pub fn known_plugin_32_bit(&self, description: &PluginDescription) -> Option<bool> {
        self.lock_cache().known(description, self.supported)
    }

    /// `isPlugin32Bit`.
    pub fn is_plugin_32_bit(&self, description: &PluginDescription) -> bool {
        has_module_file(description) && self.is_module_32_bit(&description.file_or_identifier)
    }

    /// `isModule32Bit`: cached by path and date; a miss reads the module's architecture and
    /// caches the answer (dirty, saved by the next refresh).
    pub fn is_module_32_bit(&self, path: &str) -> bool {
        if !self.supported {
            return false;
        }
        let stamp = (self.stamp)(path);
        if let Some(is32) = self.lock_cache().get(path, stamp) {
            return is32;
        }
        let is32 = (self.arch)(path) == pearch::Arch::X86;
        self.lock_cache().insert(path.to_string(), stamp, is32);
        is32
    }

    /// `refreshPluginBitness`: one refresh at a time (a second call while one runs is dropped);
    /// `changed` runs after the refresh when any answer is new or flipped.
    pub fn refresh_plugin_bitness(
        &self,
        types: &[PluginDescription],
        changed: Option<Box<dyn FnOnce() + Send>>,
    ) {
        if !self.supported || self.refreshing.swap(true, Ordering::AcqRel) {
            return;
        }
        let mut paths: Vec<String> = Vec::new();
        for description in types {
            if has_module_file(description) && !paths.contains(&description.file_or_identifier) {
                paths.push(description.file_or_identifier.clone());
            }
        }
        let cache = Arc::clone(&self.cache);
        let refreshing = Arc::clone(&self.refreshing);
        let stamp = Arc::clone(&self.stamp);
        let arch = Arc::clone(&self.arch);
        let file = self.file.clone();
        let launched = std::thread::Builder::new()
            .name("LYNX plugin bitness".to_string())
            .spawn(move || {
                let mut any = false;
                for path in &paths {
                    let stamp = stamp(path);
                    {
                        let cache = cache.lock().unwrap_or_else(|e| e.into_inner());
                        if cache.get(path, stamp).is_some() {
                            continue; // (the date matches: nobody needs to open the file)
                        }
                    }
                    let is32 = arch(path) == pearch::Arch::X86;
                    let mut cache = cache.lock().unwrap_or_else(|e| e.into_inner());
                    any |= cache.insert(path.clone(), stamp, is32);
                }
                {
                    let mut cache = cache.lock().unwrap_or_else(|e| e.into_inner());
                    let _ = cache.save_to_file(&file);
                }
                refreshing.store(false, Ordering::Release);
                if any {
                    if let Some(changed) = changed {
                        changed();
                    }
                }
            })
            .is_ok();
        if !launched {
            self.refreshing.store(false, Ordering::Release);
        }
    }

    /// `waitForPluginBitness`: poll every 5 ms until the deadline; `true` when no refresh runs.
    pub fn wait_for_plugin_bitness(&self, ms: i32) -> bool {
        let deadline = Instant::now() + Duration::from_millis(u64::try_from(ms.max(0)).unwrap_or(0));
        while self.is_refreshing() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        !self.is_refreshing()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::Rng;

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
    fn sandbox_enabled_reads_and_writes_the_mode_file() {
        let path = temp_dir("sandbox-enabled").join("sandbox.txt");
        assert!(!plugin_sandbox_enabled(&path)); // missing: in-process
        set_plugin_sandbox_enabled(&path, true).unwrap();
        assert!(plugin_sandbox_enabled(&path));
        assert_eq!(read_sandbox_mode(&path), SandboxMode::PerPlugin);
        set_plugin_sandbox_enabled(&path, false).unwrap();
        assert!(!plugin_sandbox_enabled(&path));
        assert_eq!(read_sandbox_mode(&path), SandboxMode::InProcess);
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

    fn temp_dir(name: &str) -> std::path::PathBuf {
        // (under target/, not $TMPDIR: /tmp tmpfs quotas out under parallel sessions)
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/lynx-bridge-sandbox-tests")
            .join(format!("{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn death_log_truncates_like_the_cpp_char_arrays() {
        let log = DeathLog::new();
        log.record(&"n".repeat(200), &"g".repeat(100), true, true, false);
        let death = &log.deaths()[0];
        assert_eq!(death.plugin.len(), 127);
        assert_eq!(death.group.len(), 63);

        // A multi-byte character straddling the limit is dropped whole, never split.
        let log = DeathLog::new();
        log.record(&format!("{}é", "a".repeat(126)), "g", false, false, true);
        let death = &log.deaths()[0];
        assert_eq!(death.plugin.len(), 126);
        assert!(death.plugin.chars().all(|c| c == 'a'));

        // Exactly at the limit: kept unchanged.
        let log = DeathLog::new();
        log.record(&"x".repeat(127), &"y".repeat(63), false, false, true);
        let death = &log.deaths()[0];
        assert_eq!(death.plugin, "x".repeat(127));
        assert_eq!(death.group, "y".repeat(63));
    }

    #[test]
    fn death_log_shorter_than_the_ring_is_returned_oldest_first() {
        let log = DeathLog::new();
        for i in 0..3 {
            log.record(&format!("P{i}"), "", false, false, true);
        }
        let deaths = log.deaths();
        assert_eq!(deaths.len(), 3);
        assert_eq!(deaths.iter().map(|d| d.plugin.as_str()).collect::<Vec<_>>(), ["P0", "P1", "P2"]);

        log.set_alerts(false);
        assert!(!log.record("Muted", "", true, true, false));
        log.set_alerts(true);
        assert_eq!(log.count(), 3);
        assert_eq!(log.deaths().len(), 3);
    }

    #[test]
    fn death_log_concurrent_records_are_counted_once_each() {
        use std::sync::Arc;

        let log = Arc::new(DeathLog::new());
        let threads: Vec<_> = (0..8)
            .map(|t| {
                let log = Arc::clone(&log);
                std::thread::spawn(move || {
                    for i in 0..50 {
                        log.record(&format!("T{t}-P{i}"), "group", i % 2 == 0, false, true);
                    }
                })
            })
            .collect();
        for thread in threads {
            thread.join().unwrap();
        }
        assert_eq!(log.count(), 400);
        let deaths = log.deaths();
        assert_eq!(deaths.len(), DEATH_SLOTS);
        let unique: std::collections::BTreeSet<_> = deaths.iter().map(|d| d.plugin.clone()).collect();
        assert_eq!(unique.len(), DEATH_SLOTS);
    }

    #[test]
    fn death_prompt_decisions_follow_main_component() {
        // fresh count: due only when the count moved, at least 1 however it moved
        assert_eq!(fresh_sandbox_death_count(10, 10), None);
        assert_eq!(fresh_sandbox_death_count(13, 10), Some(3));
        assert_eq!(fresh_sandbox_death_count(5, 10), Some(1));

        let death = |plugin: &str, group: &str, alone: bool| SandboxDeath {
            plugin: plugin.to_string(),
            group: group.to_string(),
            crashed: true,
            alone,
            ..Default::default()
        };
        let deaths = vec![
            death("Old", "vendor:acme", false),
            death("Alpha", "vendor:acme", false),
            death("Beta", "vendor:other", false),
            death("Gamma", "vendor:acme", false),
            death("Alpha", "vendor:acme", false), // a second instance: deduped
            death("Delta", "vendor:acme", false),
        ];
        // the last death's companions: its group, other names, newest first window, each once
        assert_eq!(sandbox_death_companions(&deaths, 6), vec!["Old".to_string(), "Alpha".to_string(), "Gamma".to_string()]);
        assert_eq!(sandbox_death_companions(&deaths, 3), vec!["Gamma".to_string(), "Alpha".to_string()]);
        assert_eq!(sandbox_death_companions(&deaths, 1), Vec::<String>::new()); // only itself arrived
        assert_eq!(sandbox_death_companions(&deaths, 99), sandbox_death_companions(&deaths, 6));
        assert_eq!(sandbox_death_companions(&[], 4), Vec::<String>::new());
        // alone in its process: nobody went with it, whatever the group says
        let mut alone = deaths.clone();
        alone.last_mut().unwrap().alone = true;
        assert_eq!(sandbox_death_companions(&alone, 6), Vec::<String>::new());

        // the choices: 1 Reload (all when the group came down), 2 Save as…, 0 Close
        use SandboxDeathChoice as S;
        assert_eq!(sandbox_death_choice(1, true), S::ReloadAll);
        assert_eq!(sandbox_death_choice(1, false), S::ReloadPlugin);
        assert_eq!(sandbox_death_choice(2, true), S::SaveAsNew);
        assert_eq!(sandbox_death_choice(2, false), S::SaveAsNew);
        assert_eq!(sandbox_death_choice(0, true), S::Nothing);
        assert_eq!(sandbox_death_choice(3, false), S::Nothing);
        assert_eq!(sandbox_death_choice(-1, false), S::Nothing);
    }

    #[test]
    fn death_log_tail_and_crash_prompt_choices_match_the_cpp() {
        let mut d = SandboxDeath { plugin: "Serum".into(), crashed: true, bits32: true, ..Default::default() };
        assert_eq!(sandbox_death_log_tail(&d, &[]), "crashed (32-bit bridge)");
        d = SandboxDeath { plugin: "Serum".into(), crashed: false, group: "vendor:acme".into(), ..Default::default() };
        assert_eq!(
            sandbox_death_log_tail(&d, &["Alpha".into(), "Beta".into()]),
            "stopped responding (process group vendor:acme), with Alpha, Beta"
        );
        d = SandboxDeath { plugin: "Serum".into(), crashed: true, ..Default::default() };
        assert_eq!(sandbox_death_log_tail(&d, &[]), "crashed (separate process)");

        // canAlwaysRunSeparately: named, not "?", sandbox off, not already listed (case-insensitive)
        let list = vec!["Serum".to_string(), "Diva".to_string()];
        assert!(can_always_run_separately("Vital", false, &list));
        assert!(!can_always_run_separately("", false, &list));
        assert!(!can_always_run_separately("?", false, &list));
        assert!(!can_always_run_separately("Vital", true, &list));
        assert!(!can_always_run_separately("serum", false, &list));
        assert!(!can_always_run_separately(" DIVA ", false, &list));

        // in-process crash prompt: Reload is 1 when offered; Separate is then 2, else 1; Close is 0
        use CrashPromptChoice as C;
        assert_eq!(crash_prompt_choice(1, true, true), C::Reload);
        assert_eq!(crash_prompt_choice(2, true, true), C::RunSeparately);
        assert_eq!(crash_prompt_choice(1, false, true), C::RunSeparately);
        assert_eq!(crash_prompt_choice(2, false, true), C::Nothing); // no such button: Close is 0
        assert_eq!(crash_prompt_choice(1, true, false), C::Reload);
        assert_eq!(crash_prompt_choice(2, true, false), C::Nothing);
        assert_eq!(crash_prompt_choice(0, true, true), C::Nothing);
        assert_eq!(crash_prompt_choice(0, false, false), C::Nothing);
    }

    #[test]
    fn bits_cache_stamp_parsing_matches_juce_large_int() {
        let mut cache = BitsCache::new();
        cache.load_from_str(concat!(
            "1\t123abc\t/a\n",
            "0\t  -42  \t/b\n",
            "1\t99999999999999999999999\t/c\n",
            "0\tnope\t/d\n",
            "1\t+7\t/e\n",
        ));
        assert_eq!(cache.get("/a", 123), Some(true));
        assert_eq!(cache.get("/b", -42), Some(false));
        assert_eq!(cache.get("/c", i64::MAX), Some(true));
        assert_eq!(cache.get("/d", 0), Some(false));
        assert_eq!(cache.get("/e", 7), Some(true));

        // The low end of the range is exact too, so every stamp survives a save/load.
        assert_eq!(parse_large_int("-9223372036854775808"), i64::MIN);
        assert_eq!(parse_large_int("-99999999999999999999999"), i64::MIN);
    }

    #[test]
    fn bits_cache_skips_corrupt_lines_and_keeps_extra_tabs_in_the_path() {
        let mut cache = BitsCache::new();
        cache.load_from_str(concat!(
            "\n",
            "\t\t\n",
            "1\t10\n",
            "1\t10\t\n",
            "2\t10\t/x\n",
            " 1\t10\t/y\n",
            "0\t20\t/z\r\n",
            "1\t30\t/z\n",
            "1\t40\t/tab\there\n",
        ));
        assert_eq!(cache.get("/x", 10), None);
        assert_eq!(cache.get("/y", 10), None);
        assert_eq!(cache.get("/z", 20), None);
        assert_eq!(cache.get("/z", 30), Some(true)); // the later line wins
        assert_eq!(cache.get("/tab\there", 40), Some(true));
        assert_eq!(cache.to_config_string().lines().count(), 2);
    }

    #[test]
    fn bits_cache_a_stale_date_is_a_miss_but_known_ignores_it() {
        let mut cache = BitsCache::new();
        cache.load_from_str("1\t100\t/plugins/a.dll\n");
        assert_eq!(cache.get("/plugins/a.dll", 100), Some(true));
        assert_eq!(cache.get("/plugins/a.dll", 101), None);

        let desc = PluginDescription {
            plugin_format_name: "VST".into(),
            file_or_identifier: "/plugins/a.dll".into(),
            ..Default::default()
        };
        assert_eq!(cache.known(&desc, true), Some(true));
        assert_eq!(cache.known(&desc, false), Some(false));
    }

    #[test]
    fn bits_cache_loads_a_partial_write_and_a_missing_file() {
        let dir = temp_dir("bits-partial");
        let file = dir.join("plugin-bits.txt");
        std::fs::write(&file, "1\t10\t/a\n0\t20\t/b\n1\t3").unwrap();

        let mut cache = BitsCache::new();
        cache.load_from_file(&file);
        assert_eq!(cache.get("/a", 10), Some(true));
        assert_eq!(cache.get("/b", 20), Some(false));
        assert_eq!(cache.to_config_string().lines().count(), 2);

        let mut missing = BitsCache::new();
        missing.load_from_file(&dir.join("absent.txt"));
        assert_eq!(missing, BitsCache::new());
        assert!(!missing.is_dirty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bits_cache_file_round_trip_and_save_is_dirty_only() {
        let dir = temp_dir("bits-round-trip");
        let file = dir.join("plugin-bits.txt");

        let mut cache = BitsCache::new();
        cache.insert("/a", 10, true);
        cache.insert("/b", 20, false);
        assert!(cache.save_to_file(&file).is_ok());
        assert!(!cache.is_dirty());

        let mut loaded = BitsCache::new();
        loaded.load_from_file(&file);
        assert_eq!(loaded, cache);

        // Nothing dirty: no write, so a stale file is left alone.
        std::fs::write(&file, "0\t1\t/kept\n").unwrap();
        assert!(loaded.save_to_file(&file).is_ok());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "0\t1\t/kept\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bits_cache_a_failed_save_stays_dirty() {
        let dir = temp_dir("bits-missing-dir");
        let file = dir.join("no-such-dir").join("plugin-bits.txt");

        let mut cache = BitsCache::new();
        cache.insert("/a", 10, true);
        assert!(cache.save_to_file(&file).is_err());
        assert!(cache.is_dirty());

        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        assert!(cache.save_to_file(&file).is_ok());
        assert!(!cache.is_dirty());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "1\t10\t/a\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn bits_cache_an_unreadable_file_loads_nothing() {
        use std::os::unix::fs::PermissionsExt;

        let dir = temp_dir("bits-permissions");
        let file = dir.join("plugin-bits.txt");
        std::fs::write(&file, "1\t10\t/a\n").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o000)).unwrap();

        if std::fs::read_to_string(&file).is_ok() {
            // A privileged user can read it anyway; the edge needs a normal user.
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
            let _ = std::fs::remove_dir_all(&dir);
            return;
        }

        let mut cache = BitsCache::new();
        cache.load_from_file(&file);
        assert_eq!(cache, BitsCache::new());
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bits_cache_concurrent_writers_keep_every_entry() {
        use std::sync::{Arc, Mutex};

        let cache = Arc::new(Mutex::new(BitsCache::new()));
        let threads: Vec<_> = (0..8)
            .map(|t| {
                let cache = Arc::clone(&cache);
                std::thread::spawn(move || {
                    for i in 0..100 {
                        cache.lock().unwrap().insert(format!("/p/{t}/{i}"), i, i % 2 == 0);
                    }
                })
            })
            .collect();
        for thread in threads {
            thread.join().unwrap();
        }

        let mut cache = cache.lock().unwrap();
        assert!(cache.is_dirty());
        assert_eq!(cache.to_config_string().lines().count(), 800);
        let dir = temp_dir("bits-concurrent");
        let file = dir.join("plugin-bits.txt");
        cache.save_to_file(&file).unwrap();
        let mut loaded = BitsCache::new();
        loaded.load_from_file(&file);
        assert_eq!(loaded, *cache);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bits_cache_save_load_round_trips_generated_entries() {
        const PATH_CHARS: &[char] = &['a', 'Z', '0', '/', '\\', ' ', '.', '-', 'é', '中', '\'', '"', '#'];
        let dir = temp_dir("bits-property");
        let file = dir.join("plugin-bits.txt");
        let mut rng = Rng::new(0x5EED_0005);

        for iteration in 0..40 {
            let mut cache = BitsCache::new();
            for _ in 0..rng.below(8) {
                // paths are non-empty and hold no tab, CR or LF (the file format's separators)
                let path: String = (1..=1 + rng.below(12)).map(|_| *rng.pick(PATH_CHARS)).collect();
                // every i64 a caller can store must survive the text file
                let stamp = match rng.below(4) {
                    0 => rng.i64(),
                    1 => [i64::MIN, i64::MAX, 0, -1][rng.below(4)],
                    _ => (rng.below(2_000_000) as i64) - 1_000_000,
                };
                cache.insert(path, stamp, rng.chance(50));
            }
            cache.save_to_file(&file).unwrap();
            assert!(!cache.is_dirty());

            let mut loaded = BitsCache::new();
            loaded.load_from_file(&file);
            assert_eq!(loaded, cache, "iteration {iteration}");
            assert_eq!(loaded.to_config_string(), cache.to_config_string());
            let _ = std::fs::remove_file(&file);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn pe_bytes(machine: u16) -> Vec<u8> {
        pe_bytes_at(machine, 0x80)
    }

    // tests/Bridge176aTests.inc's peHeader: MZ, e_lfanew at 0x3c, PE\0\0 and the machine at e_lfanew + 4
    fn pe_bytes_at(machine: u16, at: u32) -> Vec<u8> {
        let mut bytes = vec![0u8; at as usize + 64];
        bytes[0] = b'M';
        bytes[1] = b'Z';
        bytes[0x3c..0x40].copy_from_slice(&at.to_le_bytes());
        bytes[at as usize..at as usize + 4].copy_from_slice(b"PE\0\0");
        bytes[at as usize + 4] = (machine & 0xff) as u8;
        bytes[at as usize + 5] = (machine >> 8) as u8;
        bytes
    }

    fn write_pe(dir: &Path, name: &str, machine: u16) -> String {
        let path = dir.join(name);
        std::fs::write(&path, pe_bytes(machine)).unwrap();
        path.to_str().unwrap().to_string()
    }

    #[test]
    fn bridge32_executable_prefers_the_env_override_then_sits_beside_the_exe() {
        let exe = Path::new("/opt/lynx/LYNX.exe");
        assert_eq!(
            bridge32_executable_from(Some("/tests/bridge32.exe"), exe),
            PathBuf::from("/tests/bridge32.exe")
        );
        for custom in [None, Some("")] {
            assert_eq!(
                bridge32_executable_from(custom, exe),
                PathBuf::from("/opt/lynx/LYNX-bridge32.exe")
            );
        }
        assert_eq!(
            bridge32_executable_from(None, Path::new("LYNX.exe")),
            PathBuf::from("LYNX-bridge32.exe")
        );
        assert_eq!(bridge32_supported(), cfg!(all(windows, target_arch = "x86_64")));
    }

    #[test]
    fn module_stamp_is_zero_for_relative_and_missing_and_the_mtime_otherwise() {
        assert_eq!(module_stamp("relative/plugin.dll"), 0);
        assert_eq!(module_stamp(""), 0);
        assert_eq!(module_stamp("/no/such/plugin.dll"), 0);

        let dir = temp_dir("stamp");
        let path = write_pe(&dir, "a.dll", 0x014c);
        let expected = std::fs::metadata(&path)
            .unwrap()
            .modified()
            .unwrap()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;
        assert_eq!(module_stamp(&path), expected);
        assert!(expected > 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn module_arch_reads_pe_files_and_prefers_a_bundles_64bit_module() {
        let dir = temp_dir("arch");
        assert_eq!(module_arch(&write_pe(&dir, "x86.dll", 0x014c)), pearch::Arch::X86);
        assert_eq!(module_arch(&write_pe(&dir, "x64.dll", 0x8664)), pearch::Arch::X64);
        let garbage = dir.join("garbage.dll");
        std::fs::write(&garbage, b"not a pe").unwrap();
        assert_eq!(module_arch(garbage.to_str().unwrap()), pearch::Arch::Unknown);
        assert_eq!(module_arch("/no/such.dll"), pearch::Arch::Unknown);
        assert_eq!(module_arch("relative.dll"), pearch::Arch::Unknown);

        // A bundle carrying both modules answers with the 64-bit one (LYNX loads that one itself).
        let bundle = dir.join("Both.vst3");
        let x64_dir = bundle.join("Contents").join("x86_64-win");
        let x86_dir = bundle.join("Contents").join("x86-win");
        std::fs::create_dir_all(&x64_dir).unwrap();
        std::fs::create_dir_all(&x86_dir).unwrap();
        std::fs::write(x64_dir.join("Both.vst3"), pe_bytes(0x8664)).unwrap();
        std::fs::write(x86_dir.join("Both.vst3"), pe_bytes(0x014c)).unwrap();
        assert_eq!(module_arch(bundle.to_str().unwrap()), pearch::Arch::X64);

        // Only the 32-bit module left: the bundle is 32-bit.
        std::fs::remove_file(x64_dir.join("Both.vst3")).unwrap();
        assert_eq!(module_arch(bundle.to_str().unwrap()), pearch::Arch::X86);

        let empty = dir.join("Empty.vst3");
        std::fs::create_dir_all(&empty).unwrap();
        assert_eq!(module_arch(empty.to_str().unwrap()), pearch::Arch::Unknown);
        let _ = std::fs::remove_dir_all(&dir);
    }

    // tests/Bridge176aTests.inc through PluginSandbox.cpp's fileArch/moduleArch: the PE header far
    // into the file, ARM64EC, another machine, and what is not a PE file at all.
    #[test]
    fn module_arch_follows_the_bridge176a_pe_cases() {
        let dir = temp_dir("arch176a");
        let write_at = |name: &str, machine: u16, at: u32| {
            let path = dir.join(name);
            std::fs::write(&path, pe_bytes_at(machine, at)).unwrap();
            path.to_str().unwrap().to_string()
        };
        // the PE header far into the file (some linkers put a long DOS stub first)
        assert_eq!(module_arch(&write_at("far.dll", 0x014c, 0xe00)), pearch::Arch::X86);
        assert_eq!(module_arch(&write_at("arm64ec.dll", 0xa641, 0x80)), pearch::Arch::Arm64);
        // other machines (IA-64 0x0200) are not x86
        assert_eq!(module_arch(&write_at("ia64.dll", 0x0200, 0x80)), pearch::Arch::Other);

        // cut short, no MZ, no PE signature, e_lfanew past the end, an ELF: all unknown
        let write_bytes = |name: &str, bytes: &[u8]| {
            let path = dir.join(name);
            std::fs::write(&path, bytes).unwrap();
            path.to_str().unwrap().to_string()
        };
        assert_eq!(module_arch(&write_bytes("truncated.dll", &pe_bytes(0x014c)[..0x82])), pearch::Arch::Unknown);
        let mut bad = pe_bytes(0x014c);
        bad[0] = b'Z';
        assert_eq!(module_arch(&write_bytes("bad.dll", &bad)), pearch::Arch::Unknown);
        let mut no_pe = pe_bytes(0x014c);
        no_pe[0x81] = b'X';
        assert_eq!(module_arch(&write_bytes("nope.dll", &no_pe)), pearch::Arch::Unknown);
        let mut huge = pe_bytes(0x014c);
        huge[0x3c..0x40].copy_from_slice(&0xfffffff0u32.to_le_bytes());
        assert_eq!(module_arch(&write_bytes("huge.dll", &huge)), pearch::Arch::Unknown);
        let mut elf = vec![0u8; 64];
        elf[0..4].copy_from_slice(&[0x7f, b'E', b'L', b'F']);
        assert_eq!(module_arch(&write_bytes("elf.dll", &elf)), pearch::Arch::Unknown);

        // A bundle with only arm64 and x86 modules answers arm64 (x64, then arm64, then x86 is probed).
        let bundle = dir.join("Arm.vst3");
        let arm_dir = bundle.join("Contents").join("arm64-win");
        let x86_dir = bundle.join("Contents").join("x86-win");
        std::fs::create_dir_all(&arm_dir).unwrap();
        std::fs::create_dir_all(&x86_dir).unwrap();
        std::fs::write(arm_dir.join("Arm.vst3"), pe_bytes(0xaa64)).unwrap();
        std::fs::write(x86_dir.join("Arm.vst3"), pe_bytes(0x014c)).unwrap();
        assert_eq!(module_arch(bundle.to_str().unwrap()), pearch::Arch::Arm64);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn is_module_and_plugin_32bit_ask_the_cache_by_path_and_date() {
        let dir = temp_dir("is32");
        let dll32 = write_pe(&dir, "old.dll", 0x014c);
        let dll64 = write_pe(&dir, "new.dll", 0x8664);
        let file = dir.join("plugin-bits.txt");
        let refresher = BitnessRefresher::new(true, &file);

        assert!(refresher.is_module_32_bit(&dll32));
        assert!(!refresher.is_module_32_bit(&dll64));
        assert_eq!(refresher.known_plugin_32_bit(&PluginDescription {
            plugin_format_name: "VST".into(),
            file_or_identifier: dll32.clone(),
            ..Default::default()
        }), Some(true));

        // A stale entry (an old date) is not an answer: the file is read again.
        let stale_file = dir.join("stale-bits.txt");
        std::fs::write(&stale_file, format!("0\t{}\t{}\n", module_stamp(&dll32) - 1, dll32)).unwrap();
        let stale = BitnessRefresher::new(true, &stale_file);
        assert!(stale.is_module_32_bit(&dll32));

        let vst3 = PluginDescription {
            plugin_format_name: "VST3".into(),
            file_or_identifier: dll64.clone(),
            ..Default::default()
        };
        assert!(!refresher.is_plugin_32_bit(&vst3));
        let au = PluginDescription { plugin_format_name: "AudioUnit".into(), file_or_identifier: dll32.clone(), ..Default::default() };
        assert!(!refresher.is_plugin_32_bit(&au));
        assert_eq!(refresher.known_plugin_32_bit(&au), Some(false));

        // Unsupported builds never answer 32-bit and never cache.
        let unsupported = BitnessRefresher::new(false, &file);
        assert!(!unsupported.is_module_32_bit(&dll32));
        assert_eq!(unsupported.known_plugin_32_bit(&vst3), Some(false));

        // Lookups alone do not save (only a refresh does).
        assert!(!file.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn desc(format: &str, path: &str) -> PluginDescription {
        PluginDescription {
            plugin_format_name: format.into(),
            file_or_identifier: path.into(),
            ..Default::default()
        }
    }

    #[test]
    fn refresh_answers_missing_and_flipped_only_and_dedups_the_types() {
        let dir = temp_dir("refresh");
        let dll32 = write_pe(&dir, "a.dll", 0x014c);
        let dll64 = write_pe(&dir, "b.dll", 0x8664);
        let file = dir.join("plugin-bits.txt");
        // a.dll cached as 64-bit with a stale stamp (the answer flips), b.dll cached 64-bit with
        // its real stamp (up to date: skipped, and not a change).
        let stamp32 = module_stamp(&dll32);
        let stamp64 = module_stamp(&dll64);
        std::fs::write(&file, format!("0\t{}\t{}\n0\t{}\t{}\n", stamp32 - 1, dll32, stamp64, dll64)).unwrap();

        let checked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let checked_in_arch = Arc::clone(&checked);
        let refresher = BitnessRefresher::with_providers(
            true,
            &file,
            Arc::new(module_stamp),
            Arc::new(move |path: &str| {
                checked_in_arch.fetch_add(1, Ordering::SeqCst);
                module_arch(path)
            }),
        );
        let types = vec![
            desc("VST", &dll32),
            desc("VST3", &dll32), // duplicate path: checked once
            desc("VST3", &dll64),
            desc("AudioUnit", &dll32), // not a module format: never checked
        ];
        assert_eq!(refresher.known_plugin_32_bit(&types[0]), Some(false));

        let (tx, rx) = std::sync::mpsc::channel();
        refresher.refresh_plugin_bitness(&types, Some(Box::new(move || {
            let _ = tx.send(());
        })));
        assert!(refresher.wait_for_plugin_bitness(5000));
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).is_ok(), true, "the flip calls changed");
        assert_eq!(checked.load(Ordering::SeqCst), 1, "only the stale entry is re-read");
        assert_eq!(refresher.known_plugin_32_bit(&types[0]), Some(true));
        assert_eq!(refresher.known_plugin_32_bit(&types[2]), Some(false));

        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains(&format!("1\t{stamp32}\t{dll32}\n")), "saved: {text:?}");

        // Everything up to date now: a second refresh changes nothing and stays silent.
        let (tx, rx) = std::sync::mpsc::channel();
        refresher.refresh_plugin_bitness(&types, Some(Box::new(move || {
            let _ = tx.send(());
        })));
        assert!(refresher.wait_for_plugin_bitness(5000));
        assert_eq!(rx.recv_timeout(Duration::from_millis(200)).is_err(), true);
        assert_eq!(checked.load(Ordering::SeqCst), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn refresh_is_one_at_a_time_and_wait_times_out_while_it_runs() {
        let dir = temp_dir("refresh-lock");
        let dll = write_pe(&dir, "a.dll", 0x014c);
        let file = dir.join("plugin-bits.txt");
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let release_rx = Arc::new(Mutex::new(release_rx));
        let refresher = BitnessRefresher::with_providers(
            true,
            &file,
            Arc::new(module_stamp),
            Arc::new(move |_path: &str| {
                let _ = release_rx.lock().unwrap().recv();
                pearch::Arch::X86
            }),
        );

        let types = vec![desc("VST", &dll)];
        let (tx, rx) = std::sync::mpsc::channel();
        refresher.refresh_plugin_bitness(&types, Some(Box::new(move || {
            let _ = tx.send(());
        })));
        for _ in 0..100 {
            if refresher.is_refreshing() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(refresher.is_refreshing());
        assert!(!refresher.wait_for_plugin_bitness(0));
        assert!(!refresher.wait_for_plugin_bitness(-5)); // a negative timeout clamps to none
        assert!(!refresher.wait_for_plugin_bitness(30));

        // A second refresh while one runs is dropped: its callback never fires.
        let (dropped_tx, dropped_rx) = std::sync::mpsc::channel();
        refresher.refresh_plugin_bitness(&types, Some(Box::new(move || {
            let _ = dropped_tx.send(());
        })));

        release_tx.send(()).unwrap();
        assert!(refresher.wait_for_plugin_bitness(5000));
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).is_ok(), true);
        assert_eq!(dropped_rx.recv_timeout(Duration::from_millis(200)).is_err(), true);
        assert_eq!(refresher.known_plugin_32_bit(&types[0]), Some(true));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn refresh_on_an_unsupported_build_is_a_noop() {
        let dir = temp_dir("refresh-unsupported");
        let dll = write_pe(&dir, "a.dll", 0x014c);
        let file = dir.join("plugin-bits.txt");
        let refresher = BitnessRefresher::new(false, &file);
        let (tx, rx) = std::sync::mpsc::channel();
        refresher.refresh_plugin_bitness(&[desc("VST", &dll)], Some(Box::new(move || {
            let _ = tx.send(());
        })));
        assert!(!refresher.is_refreshing());
        assert!(refresher.wait_for_plugin_bitness(0));
        assert_eq!(rx.recv_timeout(Duration::from_millis(100)).is_err(), true);
        assert!(!file.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

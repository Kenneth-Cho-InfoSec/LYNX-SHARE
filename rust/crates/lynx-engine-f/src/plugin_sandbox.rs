//! Port of `src/engine/PluginSandbox.cpp`: the out-of-process plugin policy and bookkeeping around the child
//! process. The child process protocol and the JUCE proxy instance are the SDK boundary; this module is
//! everything that decides *what* runs where and remembers what happened:
//!
//! - the sandbox mode (`sandbox.txt`) and the process group a plugin joins;
//! - the always-separate list (`separate-process.txt`);
//! - the 32-bit module cache (`plugin-bits.txt`, issue #209) and the PE architecture reader it stores;
//! - the death log the UI shows ("Plugin crashed").
//!
//! File access and module dates go through [`SandboxFiles`]; reading a module's architecture goes through
//! [`ArchReader`]. In the app those are std::fs and the PE header reader below; in tests, in-memory values.

use std::collections::BTreeMap;

// ---------------------------------------------------------------------------------------------------------------
// The PE architecture (core/PeArch.h)
// ---------------------------------------------------------------------------------------------------------------

/// The CPU a Windows module (DLL / EXE, a PE file) was built for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Arch {
    #[default]
    Unknown,
    X86,
    X64,
    Arm64,
    Other,
}

/// How many leading bytes [`from_header`] may need: the DOS header names where the PE header is.
pub const HEADER_BYTES: usize = 4096;

pub fn from_header(data: &[u8]) -> Arch {
    if data.len() < 0x40 || data[0] != b'M' || data[1] != b'Z' {
        return Arch::Unknown;
    }
    let pe_offset = u32::from_le_bytes([data[0x3c], data[0x3d], data[0x3e], data[0x3f]]) as usize;
    if pe_offset > data.len() || data.len() - pe_offset < 6 || &data[pe_offset..pe_offset + 4] != b"PE\0\0" {
        return Arch::Unknown;
    }
    let machine = u16::from_le_bytes([data[pe_offset + 4], data[pe_offset + 5]]);
    match machine {
        0x014c => Arch::X86,
        0x8664 => Arch::X64,
        0xaa64 | 0xa641 => Arch::Arm64,
        _ => Arch::Other,
    }
}

/// The module a VST3 bundle runs on this architecture, Steinberg's folder names.
pub fn vst3_folder(arch: Arch) -> &'static str {
    match arch {
        Arch::X86 => "x86-win",
        Arch::X64 => "x86_64-win",
        Arch::Arm64 => "arm64-win",
        _ => "",
    }
}

/// Reading a module's architecture: the app opens the file's header; tests answer directly.
pub trait ArchReader {
    fn file_arch(&self, path: &str) -> Arch;
    /// Whether `path` is a directory (a VST3 bundle).
    fn is_directory(&self, path: &str) -> bool;
    fn file_name(&self, path: &str) -> String;
    fn child(&self, path: &str, name: &str) -> String;
    fn exists(&self, path: &str) -> bool;
}

/// A module's architecture: a DLL / single-file .vst3 by its header; a VST3 bundle by the module it has (a
/// bundle with a 64-bit module is 64-bit even when it also carries a 32-bit one: LYNX loads that one itself).
pub fn module_arch(path: &str, files: &impl ArchReader) -> Arch {
    if !is_absolute_path(path) {
        return Arch::Unknown;
    }
    if files.is_directory(path) {
        let contents = files.child(path, "Contents");
        for arch in [Arch::X64, Arch::Arm64, Arch::X86] {
            let module = files.child(&files.child(&contents, vst3_folder(arch)), &files.file_name(path));
            if files.exists(&module) {
                return files.file_arch(&module);
            }
        }
        return Arch::Unknown;
    }
    if files.exists(path) { files.file_arch(path) } else { Arch::Unknown }
}

fn is_absolute_path(p: &str) -> bool {
    p.starts_with('/') || (p.len() >= 2 && p.as_bytes()[1] == b':')
}

// ---------------------------------------------------------------------------------------------------------------
// Settings and the sandbox mode
// ---------------------------------------------------------------------------------------------------------------

/// The settings-folder files the sandbox keeps. The app reads / writes them (safely: whole file);
/// tests keep them in memory.
pub trait SandboxFiles {
    fn read(&mut self, name: &str) -> Option<String>;
    fn write(&mut self, name: &str, text: &str);
    /// The module's last-modification time in milliseconds (0 when it has no file).
    fn module_stamp(&self, file_or_identifier: &str) -> i64;
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SandboxMode {
    #[default]
    InProcess,
    PerPlugin,
    PerVendor,
    AllTogether,
    PerPluginType,
}

/// `sandbox.txt`: "1" (each plugin in its own process), "type", "vendor", "all"; else in LYNX's process.
pub fn plugin_sandbox_mode(files: &mut impl SandboxFiles) -> SandboxMode {
    let text = files.read("sandbox.txt").unwrap_or_default();
    match text.trim() {
        "1" => SandboxMode::PerPlugin,
        "vendor" => SandboxMode::PerVendor,
        "all" => SandboxMode::AllTogether,
        "type" => SandboxMode::PerPluginType,
        _ => SandboxMode::InProcess,
    }
}

pub fn set_plugin_sandbox_mode(files: &mut impl SandboxFiles, mode: SandboxMode) {
    let text = match mode {
        SandboxMode::PerPlugin => "1",
        SandboxMode::PerVendor => "vendor",
        SandboxMode::AllTogether => "all",
        SandboxMode::PerPluginType => "type",
        SandboxMode::InProcess => "0",
    };
    files.write("sandbox.txt", text);
}

pub fn plugin_sandbox_enabled(files: &mut impl SandboxFiles) -> bool {
    plugin_sandbox_mode(files) != SandboxMode::InProcess
}

pub fn set_plugin_sandbox_enabled(files: &mut impl SandboxFiles, enabled: bool) {
    set_plugin_sandbox_mode(files, if enabled { SandboxMode::PerPlugin } else { SandboxMode::InProcess });
}

/// What the group decision needs of a plugin description.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PluginId {
    pub manufacturer: String,
    pub file_or_identifier: String,
    pub format_name: String,
    pub unique_id: i32,
}

/// The group a plugin joins under `mode` (the key of its process; empty = a process of its own).
pub fn sandbox_group_for(description: &PluginId, mode: SandboxMode) -> String {
    match mode {
        SandboxMode::PerVendor => {
            // The vendor as the plugin reports it; one without a vendor name: by its file's folder (a vendor's
            // plugins usually share one), else on its own.
            let mut vendor = description.manufacturer.trim().to_string();
            if vendor.is_empty() && is_absolute_path(&description.file_or_identifier) {
                let parent = description.file_or_identifier.rsplit_once('/').map_or("", |(p, _)| p);
                vendor = format!("folder:{parent}");
            }
            if vendor.is_empty() { String::new() } else { format!("vendor:{}", vendor.to_lowercase()) }
        }
        SandboxMode::AllTogether => "all".to_string(),
        // Every instance of one plugin (its file and class).
        SandboxMode::PerPluginType => format!(
            "plugin:{}|{}|{}",
            description.format_name, description.file_or_identifier, description.unique_id
        ),
        SandboxMode::InProcess | SandboxMode::PerPlugin => String::new(),
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The always-separate list (separate-process.txt)
// ---------------------------------------------------------------------------------------------------------------

fn separate_list(files: &mut impl SandboxFiles) -> Vec<String> {
    let text = files.read("separate-process.txt").unwrap_or_default();
    text.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect()
}

pub fn plugin_always_separate(files: &mut impl SandboxFiles, name: &str) -> bool {
    !name.is_empty() && separate_list(files).iter().any(|n| n.eq_ignore_ascii_case(name.trim()))
}

pub fn plugins_always_separate(files: &mut impl SandboxFiles) -> Vec<String> {
    separate_list(files)
}

pub fn set_plugin_always_separate(files: &mut impl SandboxFiles, name: &str, on: bool) {
    let name = name.trim();
    if name.is_empty() {
        return;
    }
    let mut list = separate_list(files);
    list.retain(|n| !n.eq_ignore_ascii_case(name));
    if on {
        list.push(name.to_string());
    }
    let text = if list.is_empty() { String::new() } else { format!("{}\n", list.join("\n")) };
    files.write("separate-process.txt", &text);
}

// ---------------------------------------------------------------------------------------------------------------
// The death log (round 176a)
// ---------------------------------------------------------------------------------------------------------------

/// A separate-process plugin whose process died this session.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SandboxDeath {
    pub plugin: String,
    pub crashed: bool,
    pub bits32: bool,
    /// The group of its process ("" = a process of its own).
    pub group: String,
    /// The only plugin in its process when it died (else the others in it died with it).
    pub alone: bool,
}

pub const DEATH_SLOTS: usize = 16;

/// The last [`DEATH_SLOTS`] deaths, oldest first. `count` only grows, so the UI notices a new one by
/// comparing it.
#[derive(Debug, Default)]
pub struct DeathLog {
    slots: [Option<SandboxDeath>; DEATH_SLOTS],
    count: u64,
}

impl DeathLog {
    pub fn record(&mut self, death: SandboxDeath) {
        let index = (self.count % DEATH_SLOTS as u64) as usize;
        self.slots[index] = Some(death);
        self.count += 1;
    }

    pub fn count(&self) -> u64 {
        self.count
    }

    /// Newest last; at most [`DEATH_SLOTS`] entries.
    pub fn deaths(&self) -> Vec<SandboxDeath> {
        let start = self.count.saturating_sub(DEATH_SLOTS as u64);
        (start..self.count)
            .filter_map(|i| self.slots[(i % DEATH_SLOTS as u64) as usize].clone())
            .collect()
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The 32-bit module cache (plugin-bits.txt, issue #209)
// ---------------------------------------------------------------------------------------------------------------

/// The answers by module path: the file's date when it was read and whether it is 32-bit. Kept in
/// `plugin-bits.txt` ("<0|1>\t<date ms>\t<path>" lines) so a new run need not open the plugins' files again.
#[derive(Debug, Default)]
pub struct BitsCache {
    pub entries: BTreeMap<String, (i64, bool)>,
    loaded: bool,
    dirty: bool,
}

impl BitsCache {
    pub fn load(&mut self, files: &mut impl SandboxFiles) {
        if self.loaded {
            return;
        }
        self.loaded = true;
        let text = files.read("plugin-bits.txt").unwrap_or_default();
        for line in text.lines() {
            let mut parts = line.splitn(3, '\t');
            let (Some(bits), Some(stamp), Some(path)) = (parts.next(), parts.next(), parts.next()) else { continue };
            if (bits == "0" || bits == "1") && !path.is_empty() {
                self.entries.insert(path.to_string(), (stamp.parse().unwrap_or(0), bits == "1"));
            }
        }
    }

    pub fn save(&mut self, files: &mut impl SandboxFiles) {
        if !self.dirty {
            return;
        }
        self.dirty = false;
        let mut text = String::new();
        for (path, (stamp, is32)) in &self.entries {
            text.push_str(if *is32 { "1" } else { "0" });
            text.push('\t');
            text.push_str(&stamp.to_string());
            text.push('\t');
            text.push_str(path);
            text.push('\n');
        }
        files.write("plugin-bits.txt", &text);
    }
}

/// This build can run 32-bit plugins (Windows x64 only; elsewhere the option is hidden).
pub const fn bridge32_supported() -> bool {
    cfg!(all(target_os = "windows", target_arch = "x86_64"))
}

fn has_module_file(format_name: &str) -> bool {
    format_name == "VST" || format_name == "VST3"
}

/// Reads (and remembers) a module's architecture. The cache is keyed by path and date: the menus and the
/// scan ask often, and the answer only changes with the file.
pub fn is_module_32_bit(cache: &mut BitsCache, files: &mut impl SandboxFiles, reader: &impl ArchReader, file_or_identifier: &str) -> bool {
    is_module_32_bit_for(cache, files, reader, file_or_identifier, bridge32_supported())
}

/// [`is_module_32_bit`] for a given build decision (tests run where bridge32 is not this build).
pub fn is_module_32_bit_for(cache: &mut BitsCache, files: &mut impl SandboxFiles, reader: &impl ArchReader, file_or_identifier: &str, bridge32: bool) -> bool {
    if !bridge32 {
        return false;
    }
    let stamp = files.module_stamp(file_or_identifier);
    cache.load(files);
    if let Some((known_stamp, is32)) = cache.entries.get(file_or_identifier) {
        if *known_stamp == stamp {
            return *is32;
        }
    }
    let is32 = module_arch(file_or_identifier, reader) == Arch::X86;
    cache.entries.insert(file_or_identifier.to_string(), (stamp, is32));
    cache.dirty = true;
    is32
}

/// What this run or an earlier one found, `None` when nobody looked yet.
pub fn known_plugin_32_bit(cache: &mut BitsCache, files: &mut impl SandboxFiles, description: &PluginId) -> Option<bool> {
    known_plugin_32_bit_for(cache, files, description, bridge32_supported())
}

/// [`known_plugin_32_bit`] for a given build decision.
pub fn known_plugin_32_bit_for(cache: &mut BitsCache, files: &mut impl SandboxFiles, description: &PluginId, bridge32: bool) -> Option<bool> {
    if !bridge32 || !has_module_file(&description.format_name) {
        return Some(false);
    }
    cache.load(files);
    cache.entries.get(&description.file_or_identifier).map(|(_, is32)| *is32)
}

/// Looks at the plugins whose answer is missing or whose file changed. Returns the paths whose answer is
/// new (the caller then calls `changed` on the message thread).
pub fn refresh_plugin_bitness(
    cache: &mut BitsCache,
    files: &mut impl SandboxFiles,
    reader: &impl ArchReader,
    types: &[PluginId],
) -> Vec<String> {
    refresh_plugin_bitness_for(cache, files, reader, types, bridge32_supported())
}

/// [`refresh_plugin_bitness`] for a given build decision.
pub fn refresh_plugin_bitness_for(
    cache: &mut BitsCache,
    files: &mut impl SandboxFiles,
    reader: &impl ArchReader,
    types: &[PluginId],
    bridge32: bool,
) -> Vec<String> {
    if !bridge32 {
        return Vec::new();
    }
    let mut paths: Vec<String> = Vec::new();
    for t in types {
        if has_module_file(&t.format_name) && !paths.contains(&t.file_or_identifier) {
            paths.push(t.file_or_identifier.clone());
        }
    }
    let mut changed = Vec::new();
    for path in paths {
        let stamp = files.module_stamp(&path); // (the date: no read of the file itself)
        cache.load(files);
        if cache.entries.get(&path).is_some_and(|(known, _)| *known == stamp) {
            continue;
        }
        let is32 = module_arch(&path, reader) == Arch::X86;
        let was = cache.entries.get(&path).map(|(_, is32)| *is32);
        if was != Some(is32) {
            changed.push(path.clone());
        }
        cache.entries.insert(path, (stamp, is32));
        cache.dirty = true;
    }
    cache.save(files);
    changed
}

pub fn is_plugin_32_bit(cache: &mut BitsCache, files: &mut impl SandboxFiles, reader: &impl ArchReader, description: &PluginId) -> bool {
    is_plugin_32_bit_for(cache, files, reader, description, bridge32_supported())
}

/// [`is_plugin_32_bit`] for a given build decision.
pub fn is_plugin_32_bit_for(cache: &mut BitsCache, files: &mut impl SandboxFiles, reader: &impl ArchReader, description: &PluginId, bridge32: bool) -> bool {
    has_module_file(&description.format_name) && is_module_32_bit_for(cache, files, reader, &description.file_or_identifier, bridge32)
}

// ---------------------------------------------------------------------------------------------------------------
// The running group processes (round 190jg) and the teardown threads (issue #159)
// ---------------------------------------------------------------------------------------------------------------

/// The running group processes by group key: a plugin of a group joins its process while it lives. An entry is a
/// weak reference, so a process that ended is pruned when the next plugin looks.
#[derive(Debug)]
pub struct GroupRegistry<P> {
    groups: BTreeMap<String, std::sync::Weak<P>>,
}

impl<P> Default for GroupRegistry<P> {
    fn default() -> Self {
        Self { groups: BTreeMap::new() }
    }
}

impl<P> GroupRegistry<P> {
    /// The group's running process, or a new one from `make` (registered under the key).
    pub fn join(&mut self, key: &str, make: impl FnOnce() -> std::sync::Arc<P>) -> std::sync::Arc<P> {
        if let Some(existing) = self.groups.get(key).and_then(std::sync::Weak::upgrade) {
            return existing;
        }
        let process = make();
        self.groups.insert(key.to_string(), std::sync::Arc::downgrade(&process));
        process
    }

    /// The group's running process, if any.
    pub fn get(&self, key: &str) -> Option<std::sync::Arc<P>> {
        self.groups.get(key).and_then(std::sync::Weak::upgrade)
    }

    /// Drops the entries whose process ended.
    pub fn prune(&mut self) {
        self.groups.retain(|_, weak| weak.strong_count() > 0);
    }

    /// Replaces the group's entry (a dead process is never joined again, even while a caller still
    /// holds its `Arc`).
    pub fn insert(&mut self, key: &str, value: std::sync::Arc<P>) {
        self.groups.insert(key.to_string(), std::sync::Arc::downgrade(&value));
    }

    /// Keeps only the groups whose process satisfies `keep`.
    pub fn retain_alive(&mut self, keep: impl Fn(&P) -> bool) {
        self.groups.retain(|_, weak| weak.upgrade().is_some_and(|p| keep(&p)));
    }

    pub fn live_count(&self) -> usize {
        self.groups.values().filter(|weak| weak.strong_count() > 0).count()
    }

    pub fn keys(&self) -> impl Iterator<Item = &String> {
        self.groups.keys()
    }
}

/// Runs a teardown on a thread of its own. The app spawns a thread; tests keep the jobs and run them.
pub trait TeardownSpawner {
    fn spawn(&self, job: Box<dyn FnOnce() + Send>) -> bool;
}

/// The real spawner: a detached thread named "LYNX sandbox teardown".
#[derive(Clone, Copy, Debug, Default)]
pub struct ThreadSpawner;

impl TeardownSpawner for ThreadSpawner {
    fn spawn(&self, job: Box<dyn FnOnce() + Send>) -> bool {
        std::thread::Builder::new()
            .name("LYNX sandbox teardown".into())
            .spawn(job)
            .map(|_| true)
            .unwrap_or(false)
    }
}

#[derive(Default)]
struct RetirementState {
    running: i32,
}

/// Ending a sandbox session sends the child JUCE's "kill" message, and JUCE's pipe waits up to 10 s for a child that
/// is gone. A session ends on a thread of its own; nothing waits for it but the app's exit, and only briefly.
#[derive(Default)]
pub struct Retirements {
    state: std::sync::Arc<std::sync::Mutex<RetirementState>>,
    done: std::sync::Arc<std::sync::Condvar>,
}

impl Retirements {
    pub fn new() -> Self {
        Self::default()
    }

    /// Starts `job` on a thread (or runs it here when no thread can be had, as before). Returns whether it ran on
    /// its own thread.
    pub fn retire(&self, spawner: &impl TeardownSpawner, job: impl FnOnce() + Send + 'static) -> bool {
        {
            let mut state = self.state.lock().unwrap();
            state.running += 1;
        }
        let boxed: Box<dyn FnOnce() + Send> = Box::new(job);
        // The thread owns the job now; it decrements the counter when it ends.
        let state = self.state.clone();
        let done = self.done.clone();
        let wrapped: Box<dyn FnOnce() + Send> = Box::new(move || {
            boxed();
            if let Ok(mut s) = state.lock() {
                s.running -= 1;
            }
            done.notify_all();
        });
        // The job sits in a shared slot until a thread takes it, so a failed spawn can still run it here.
        let slot = std::sync::Arc::new(std::sync::Mutex::new(Some(wrapped)));
        let taken = slot.clone();
        if spawner.spawn(Box::new(move || {
            if let Some(job) = taken.lock().unwrap().take() {
                job();
            }
        })) {
            return true;
        }
        // No thread to be had: the caller's thread runs it, as before.
        if let Some(job) = slot.lock().unwrap().take() {
            job();
        }
        false
    }

    pub fn running(&self) -> i32 {
        self.state.lock().unwrap().running
    }

    /// Waits up to `timeout` for the running teardowns; false if some are left.
    pub fn finish(&self, timeout: std::time::Duration) -> bool {
        let deadline = std::time::Instant::now() + timeout;
        let mut state = self.state.lock().unwrap();
        while state.running > 0 {
            let now = std::time::Instant::now();
            if now >= deadline {
                return false;
            }
            let (s, _) = self.done.wait_timeout(state, deadline - now).unwrap();
            state = s;
        }
        true
    }
}

/// One sandbox session's death state: the first death is recorded (no allocation, no lock in the C++).
#[derive(Clone, Debug, Default)]
pub struct SessionState {
    pub plugin: String,
    pub group: String,
    pub bits32: bool,
    pub dead: bool,
}

impl SessionState {
    /// Marks it dead; Some(the death) only the first time. `alone`: the only plugin in its process.
    pub fn mark_dead(&mut self, crashed: bool, alone: bool) -> Option<SandboxDeath> {
        if self.dead {
            return None;
        }
        self.dead = true;
        Some(SandboxDeath {
            plugin: self.plugin.clone(),
            crashed,
            bits32: self.bits32,
            group: self.group.clone(),
            alone,
        })
    }
}

/// `SandboxProcess::markDead`: a closing process does not mark its sessions (they end with it); otherwise each
/// session is marked once, `alone` when it was the only one.
pub fn mark_process_dead(sessions: &mut [SessionState], closing: bool, crashed: bool) -> Vec<SandboxDeath> {
    if closing {
        return Vec::new();
    }
    let alone = sessions.len() == 1;
    sessions.iter_mut().filter_map(|s| s.mark_dead(crashed, alone)).collect()
}

// ---------------------------------------------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Memory {
        files: BTreeMap<String, String>,
        stamps: BTreeMap<String, i64>,
    }
    impl SandboxFiles for Memory {
        fn read(&mut self, name: &str) -> Option<String> {
            self.files.get(name).cloned()
        }
        fn write(&mut self, name: &str, text: &str) {
            self.files.insert(name.to_string(), text.to_string());
        }
        fn module_stamp(&self, file_or_identifier: &str) -> i64 {
            self.stamps.get(file_or_identifier).copied().unwrap_or(0)
        }
    }

    struct Modules {
        dirs: Vec<String>,
        files: BTreeMap<String, Arch>,
    }
    impl ArchReader for Modules {
        fn file_arch(&self, path: &str) -> Arch {
            self.files.get(path).copied().unwrap_or(Arch::Unknown)
        }
        fn is_directory(&self, path: &str) -> bool {
            self.dirs.iter().any(|d| d == path)
        }
        fn file_name(&self, path: &str) -> String {
            path.rsplit('/').next().unwrap_or(path).to_string()
        }
        fn child(&self, path: &str, name: &str) -> String {
            format!("{}/{name}", path.trim_end_matches('/'))
        }
        fn exists(&self, path: &str) -> bool {
            self.files.contains_key(path) || self.is_directory(path)
        }
    }

    fn modules() -> Modules {
        let mut files = BTreeMap::new();
        files.insert("/p/plugin.vst3/Contents/x86_64-win/plugin.vst3".to_string(), Arch::X64);
        files.insert("/p/old.dll".to_string(), Arch::X86);
        Modules { dirs: vec!["/p/plugin.vst3".to_string()], files }
    }

    #[test]
    fn the_pe_architecture_comes_from_the_header() {
        let mut pe = vec![0u8; 0x100];
        pe[0] = b'M';
        pe[1] = b'Z';
        pe[0x3c..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        pe[0x80..0x84].copy_from_slice(b"PE\0\0");
        pe[0x84..0x86].copy_from_slice(&0x8664u16.to_le_bytes());
        assert_eq!(from_header(&pe), Arch::X64);
        pe[0x84..0x86].copy_from_slice(&0x014cu16.to_le_bytes());
        assert_eq!(from_header(&pe), Arch::X86);
        pe[0x84..0x86].copy_from_slice(&0xaa64u16.to_le_bytes());
        assert_eq!(from_header(&pe), Arch::Arm64);
        assert_eq!(from_header(b"MZ"), Arch::Unknown);
        assert_eq!(from_header(b""), Arch::Unknown);
        assert_eq!(vst3_folder(Arch::X64), "x86_64-win");
        assert_eq!(vst3_folder(Arch::X86), "x86-win");
        assert_eq!(vst3_folder(Arch::Arm64), "arm64-win");
        assert_eq!(vst3_folder(Arch::Unknown), "");
    }

    #[test]
    fn bridge176a_pe_header_rejects_non_pe_and_handles_far_e_lfanew() {
        let make_pe = |machine: u16, at: usize| {
            let mut h = vec![0u8; at + 64];
            h[0] = b'M';
            h[1] = b'Z';
            h[0x3c..0x40].copy_from_slice(&(at as u32).to_le_bytes());
            h[at..at + 4].copy_from_slice(b"PE\0\0");
            h[at + 4] = (machine & 0xff) as u8;
            h[at + 5] = (machine >> 8) as u8;
            h
        };
        let far = make_pe(0x014c, 0xe00);
        assert_eq!(from_header(&far), Arch::X86);
        let ia64 = make_pe(0x0200, 0x80);
        assert_eq!(from_header(&ia64), Arch::Other);

        let h = make_pe(0x014c, 0x80);
        assert_eq!(from_header(&h[..0x30]), Arch::Unknown);
        assert_eq!(from_header(&h[..0x82]), Arch::Unknown);

        let mut bad = h.clone();
        bad[0] = b'Z';
        assert_eq!(from_header(&bad), Arch::Unknown);

        let mut no_pe = h.clone();
        no_pe[0x81] = b'X';
        assert_eq!(from_header(&no_pe), Arch::Unknown);

        let mut huge = h;
        huge[0x3c..0x40].copy_from_slice(&0xffff_fff0u32.to_le_bytes());
        assert_eq!(from_header(&huge), Arch::Unknown);

        let mut elf = [0u8; 64];
        elf[..4].copy_from_slice(b"\x7fELF");
        assert_eq!(from_header(&elf), Arch::Unknown);
    }

    #[test]
    fn a_bundle_uses_the_module_it_carries() {
        let m = modules();
        assert_eq!(module_arch("/p/plugin.vst3", &m), Arch::X64);
        assert_eq!(module_arch("/p/old.dll", &m), Arch::X86);
        assert_eq!(module_arch("/p/missing.dll", &m), Arch::Unknown);
        assert_eq!(module_arch("relative.dll", &m), Arch::Unknown);
    }

    #[test]
    fn the_sandbox_mode_round_trips_through_the_settings_file() {
        let mut files = Memory::default();
        assert_eq!(plugin_sandbox_mode(&mut files), SandboxMode::InProcess);
        assert!(!plugin_sandbox_enabled(&mut files));
        for (mode, text) in [
            (SandboxMode::PerPlugin, "1"),
            (SandboxMode::PerVendor, "vendor"),
            (SandboxMode::AllTogether, "all"),
            (SandboxMode::PerPluginType, "type"),
            (SandboxMode::InProcess, "0"),
        ] {
            set_plugin_sandbox_mode(&mut files, mode);
            assert_eq!(files.files["sandbox.txt"], text);
            assert_eq!(plugin_sandbox_mode(&mut files), mode);
        }
        set_plugin_sandbox_enabled(&mut files, true);
        assert_eq!(plugin_sandbox_mode(&mut files), SandboxMode::PerPlugin);
        // Unknown text: in process.
        files.files.insert("sandbox.txt".into(), "nonsense".into());
        assert_eq!(plugin_sandbox_mode(&mut files), SandboxMode::InProcess);
    }

    #[test]
    fn groups_follow_the_mode() {
        let d = PluginId {
            manufacturer: " Acme ".into(),
            file_or_identifier: "/plugins/acme/synth.vst3".into(),
            format_name: "VST3".into(),
            unique_id: 7,
        };
        assert_eq!(sandbox_group_for(&d, SandboxMode::PerVendor), "vendor:acme");
        assert_eq!(sandbox_group_for(&d, SandboxMode::AllTogether), "all");
        assert_eq!(sandbox_group_for(&d, SandboxMode::PerPluginType), "plugin:VST3|/plugins/acme/synth.vst3|7");
        assert_eq!(sandbox_group_for(&d, SandboxMode::PerPlugin), "");
        assert_eq!(sandbox_group_for(&d, SandboxMode::InProcess), "");

        let no_vendor = PluginId { manufacturer: String::new(), ..d.clone() };
        assert_eq!(sandbox_group_for(&no_vendor, SandboxMode::PerVendor), "vendor:folder:/plugins/acme");
        let anonymous = PluginId { file_or_identifier: "not a path".into(), ..no_vendor };
        assert_eq!(sandbox_group_for(&anonymous, SandboxMode::PerVendor), "");
    }

    #[test]
    fn the_separate_list_is_case_insensitive_and_persisted() {
        let mut files = Memory::default();
        assert!(!plugin_always_separate(&mut files, "Crashy Synth"));
        set_plugin_always_separate(&mut files, " Crashy Synth ", true);
        set_plugin_always_separate(&mut files, "Other", true);
        assert!(plugin_always_separate(&mut files, "crashy synth"));
        assert_eq!(plugins_always_separate(&mut files), vec!["Crashy Synth", "Other"]);
        set_plugin_always_separate(&mut files, "CRASHY SYNTH", false);
        assert!(!plugin_always_separate(&mut files, "Crashy Synth"));
        set_plugin_always_separate(&mut files, "   ", true);
        assert_eq!(plugins_always_separate(&mut files), vec!["Other"]);
    }

    #[test]
    fn the_death_log_keeps_the_newest_sixteen() {
        let mut log = DeathLog::default();
        assert_eq!(log.count(), 0);
        for i in 0..20 {
            log.record(SandboxDeath { plugin: format!("p{i}"), crashed: i % 2 == 0, alone: true, ..SandboxDeath::default() });
        }
        assert_eq!(log.count(), 20);
        let deaths = log.deaths();
        assert_eq!(deaths.len(), DEATH_SLOTS);
        assert_eq!(deaths.first().unwrap().plugin, "p4");
        assert_eq!(deaths.last().unwrap().plugin, "p19");
        assert!(!deaths.last().unwrap().crashed); // p19: an even index crashed
    }

    #[test]
    fn the_bitness_cache_parses_saves_and_reuses_answers() {
        let mut files = Memory::default();
        files.files.insert("plugin-bits.txt".into(), "1\t100\t/p/old.dll\n0\t200\t/p/new.vst3\n".into());
        files.stamps.insert("/p/old.dll".into(), 100);
        files.stamps.insert("/p/new.vst3".into(), 200);
        let modules = modules();
        let mut cache = BitsCache::default();
        let old = PluginId { file_or_identifier: "/p/old.dll".into(), format_name: "VST".into(), ..PluginId::default() };
        let new = PluginId { file_or_identifier: "/p/new.vst3".into(), format_name: "VST3".into(), ..PluginId::default() };
        assert_eq!(known_plugin_32_bit_for(&mut cache, &mut files, &old, true), Some(true));
        assert_eq!(known_plugin_32_bit_for(&mut cache, &mut files, &new, true), Some(false));
        let unknown = PluginId { file_or_identifier: "/p/unknown.dll".into(), format_name: "VST".into(), ..PluginId::default() };
        assert_eq!(known_plugin_32_bit_for(&mut cache, &mut files, &unknown, true), None);

        // A changed file is read again; the answer is kept in the cache text.
        files.stamps.insert("/p/new.vst3".into(), 300);
        let changed = refresh_plugin_bitness_for(&mut cache, &mut files, &modules, &[old.clone(), new.clone(), unknown.clone()], true);
        assert_eq!(changed, vec!["/p/unknown.dll"]);
        assert!(files.files["plugin-bits.txt"].contains("0\t300\t/p/new.vst3"));
        assert!(files.files["plugin-bits.txt"].contains("0\t0\t/p/unknown.dll"));
    }

    #[test]
    fn group_processes_are_shared_while_alive_and_pruned_after() {
        let mut groups: GroupRegistry<u32> = GroupRegistry::default();
        let a = groups.join("vendor:acme", || std::sync::Arc::new(1));
        let b = groups.join("vendor:acme", || std::sync::Arc::new(2));
        assert!(std::sync::Arc::ptr_eq(&a, &b));
        let c = groups.join("all", || std::sync::Arc::new(3));
        assert_eq!(*c, 3);
        assert_eq!(groups.live_count(), 2);
        assert_eq!(groups.get("vendor:acme").map(|p| *p), Some(1));
        drop(a);
        drop(b);
        assert_eq!(groups.get("vendor:acme"), None);
        groups.prune();
        assert_eq!(groups.live_count(), 1);
        assert_eq!(groups.keys().cloned().collect::<Vec<_>>(), vec!["all".to_string()]);
    }

    #[derive(Default)]
    struct KeptJobs {
        jobs: std::sync::Mutex<Vec<Box<dyn FnOnce() + Send>>>,
        can_spawn: bool,
    }
    impl TeardownSpawner for KeptJobs {
        fn spawn(&self, job: Box<dyn FnOnce() + Send>) -> bool {
            if !self.can_spawn {
                // The C++ runs the job here when no thread can be had.
                job();
                return true;
            }
            self.jobs.lock().unwrap().push(job);
            true
        }
    }

    #[test]
    fn a_teardown_runs_on_its_thread_and_the_exit_waits_briefly() {
        let retirements = Retirements::new();
        let ran = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let kept = KeptJobs { can_spawn: true, ..KeptJobs::default() };
        let r = ran.clone();
        assert!(retirements.retire(&kept, move || {
            r.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }));
        assert_eq!(retirements.running(), 1);
        assert!(!retirements.finish(std::time::Duration::from_millis(0)));
        let jobs: Vec<_> = kept.jobs.lock().unwrap().drain(..).collect();
        for job in jobs {
            job();
        }
        assert!(retirements.finish(std::time::Duration::from_millis(100)));
        assert_eq!(ran.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert_eq!(retirements.running(), 0);
    }

    #[test]
    fn a_process_death_marks_each_session_once() {
        let mut sessions = vec![
            SessionState { plugin: "a".into(), group: "g".into(), ..SessionState::default() },
            SessionState { plugin: "b".into(), group: "g".into(), bits32: true, ..SessionState::default() },
        ];
        let deaths = mark_process_dead(&mut sessions, false, true);
        assert_eq!(deaths.len(), 2);
        assert_eq!(deaths[0], SandboxDeath { plugin: "a".into(), group: "g".into(), crashed: true, alone: false, bits32: false });
        assert_eq!(deaths[1], SandboxDeath { plugin: "b".into(), group: "g".into(), crashed: true, alone: false, bits32: true });
        assert!(mark_process_dead(&mut sessions, false, true).is_empty()); // already dead
        assert!(sessions.iter().all(|s| s.dead));

        // A closing process ends its sessions quietly.
        let mut closing = vec![SessionState { plugin: "c".into(), ..SessionState::default() }];
        assert!(mark_process_dead(&mut closing, true, true).is_empty());
        assert!(!closing[0].dead);

        // One session in the process: it died alone.
        let mut one = vec![SessionState { plugin: "d".into(), ..SessionState::default() }];
        assert!(mark_process_dead(&mut one, false, false)[0].alone);
    }

    #[test]
    fn bridge32_is_a_build_decision() {
        // The test host is not necessarily Windows x64; the function must agree with cfg!.
        assert_eq!(bridge32_supported(), cfg!(all(target_os = "windows", target_arch = "x86_64")));
    }

    #[test]
    fn pe_headers_report_the_machine_they_name() {
        use crate::test_support::Rng;
        for seed in 0..64u64 {
            let mut rng = Rng::new(seed ^ 0x2b);
            for _ in 0..20 {
                let at = 0x40 + rng.below(0x800) as usize;
                let machine = rng.below(0x1_0000) as u16;
                let mut header = vec![0u8; at + 64];
                header[0] = b'M';
                header[1] = b'Z';
                header[0x3c..0x40].copy_from_slice(&(at as u32).to_le_bytes());
                header[at..at + 4].copy_from_slice(b"PE\0\0");
                header[at + 4..at + 6].copy_from_slice(&machine.to_le_bytes());
                let want = match machine {
                    0x014c => Arch::X86,
                    0x8664 => Arch::X64,
                    0xaa64 | 0xa641 => Arch::Arm64,
                    _ => Arch::Other,
                };
                assert_eq!(from_header(&header), want, "seed {seed} machine {machine:#06x}");
                // A header cut anywhere before the machine field cannot claim an architecture.
                let cut = rng.below(at as u32 + 6) as usize;
                assert_eq!(from_header(&header[..cut]), Arch::Unknown, "seed {seed} cut {cut}");
            }
        }
    }

    #[test]
    fn the_bitness_cache_keys_on_the_file_date_and_round_trips() {
        use crate::test_support::Rng;
        for seed in 0..32u64 {
            let mut rng = Rng::new(seed ^ 0x6d);
            let path = format!("/p/{}.dll", rng.below(100));
            let stamp = rng.range(0, 1_000_000) as i64;
            let mut files = Memory::default();
            files.stamps.insert(path.clone(), stamp);
            let x86 = Modules { dirs: Vec::new(), files: BTreeMap::from([(path.clone(), Arch::X86)]) };
            let x64 = Modules { dirs: Vec::new(), files: BTreeMap::from([(path.clone(), Arch::X64)]) };
            let mut cache = BitsCache::default();
            assert!(is_module_32_bit_for(&mut cache, &mut files, &x86, &path, true));
            // Same date: the remembered answer is used, the reader is not asked again.
            assert!(is_module_32_bit_for(&mut cache, &mut files, &x64, &path, true));
            // Changed date: read again.
            files.stamps.insert(path.clone(), stamp + 1);
            assert!(!is_module_32_bit_for(&mut cache, &mut files, &x64, &path, true));
            // No 32-bit bridge: never 32-bit.
            assert!(!is_module_32_bit_for(&mut cache, &mut files, &x86, &path, false));

            cache.dirty = true;
            cache.save(&mut files);
            let mut back = BitsCache::default();
            back.load(&mut files);
            assert_eq!(back.entries, cache.entries, "seed {seed}");
        }
    }
}

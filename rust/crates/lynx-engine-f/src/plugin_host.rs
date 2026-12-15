//! Port of `src/engine/PluginHost.cpp`: the plugin host's own logic around JUCE's plugin list and instances.
//! The JUCE `AudioPluginFormatManager`, `KnownPluginList`, `AudioPluginInstance` and the scan child process are
//! the SDK boundary. Ported here:
//!
//! - the crash log of hosted plugins this session ([`CrashLog`]);
//! - module identity ([`same_module`]) and the VST3 class-id hashes ([`vst3_hash`], [`vst3_normalised_hash`])
//!   with [`plain_name`] and [`bitness_key`];
//! - [`HostedParameterChanges`]: parameter moves from the audio thread deferred to the message thread,
//!   tagged with a restore epoch;
//! - [`TimedParameterQueue`]: sample-accurate parameter changes for one block;
//! - FL's fixed block size ([`fl_fixed_block_size`], [`FixedBlock`]) and the "Use fixed size buffers" setting.
//!
//! The plugin instance itself (calling into it, its editor, its MIDI) is JUCE glue and stays outside.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

// ---------------------------------------------------------------------------------------------------------------
// The crash log
// ---------------------------------------------------------------------------------------------------------------

/// A hosted plugin that crashed during this session.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PluginCrash {
    pub plugin: String,
    pub code: u32,
    /// It crashed while its saved settings were being loaded into it: it was left out and reloading would do
    /// the same again.
    pub on_load: bool,
}

pub const CRASH_SLOTS: usize = 16;

/// The last [`CRASH_SLOTS`] crashes, oldest first. `count` only grows, so the UI notices a new one by
/// comparing it.
#[derive(Debug, Default)]
pub struct CrashLog {
    slots: [Option<PluginCrash>; CRASH_SLOTS],
    count: u64,
}

impl CrashLog {
    pub fn record(&mut self, crash: PluginCrash) {
        let index = (self.count % CRASH_SLOTS as u64) as usize;
        self.slots[index] = Some(crash);
        self.count += 1;
    }

    /// Records only the first fault of one plugin (`crashed` is its "already recorded" flag).
    pub fn record_once(&mut self, crashed: &AtomicBool, name: &str, code: u32) {
        if !crashed.swap(true, Ordering::AcqRel) {
            self.record(PluginCrash { plugin: name.to_string(), code, on_load: false });
        }
    }

    pub fn count(&self) -> u64 {
        self.count
    }

    pub fn crashes(&self) -> Vec<PluginCrash> {
        let start = self.count.saturating_sub(CRASH_SLOTS as u64);
        (start..self.count)
            .filter_map(|i| self.slots[(i % CRASH_SLOTS as u64) as usize].clone())
            .collect()
    }
}

/// Whether two paths name the same plugin module: equal, or one inside the other (JUCE may describe a VST3 by
/// its bundle folder or by the module file inside it).
pub fn same_module(a: &str, b: &str) -> bool {
    fn inside(outer: &str, inner: &str) -> bool {
        inner.len() > outer.len()
            && inner.starts_with(outer)
            && matches!(inner.as_bytes()[outer.len()], b'/' | b'\\')
    }
    !a.is_empty() && !b.is_empty() && (a == b || inside(a, b) || inside(b, a))
}

// ---------------------------------------------------------------------------------------------------------------
// Plugin identity
// ---------------------------------------------------------------------------------------------------------------

/// The `deprecatedUid` JUCE assigns to a VST3 class: hash-31 over the TUID's 16 bytes as `char` (signed, like
/// the SDK's TUID). FL stores the TUID in the same memory order.
pub fn vst3_hash(tuid: &[u8; 16]) -> i32 {
    let mut value: u32 = 0;
    for &b in tuid {
        value = value.wrapping_mul(31).wrapping_add((b as i8 as i32) as u32);
    }
    value as i32
}

/// JUCE's "normalised" uniqueId: the same hash over the FUID's 4 integers (COM layout on Windows).
pub fn vst3_normalised_hash(d: &[u8; 16]) -> i32 {
    let make = |a: u32, b: u32, c: u32, e: u32| (a << 24) | (b << 16) | (c << 8) | e;
    let longs = [
        make(d[3] as u32, d[2] as u32, d[1] as u32, d[0] as u32),
        make(d[5] as u32, d[4] as u32, d[7] as u32, d[6] as u32),
        make(d[8] as u32, d[9] as u32, d[10] as u32, d[11] as u32),
        make(d[12] as u32, d[13] as u32, d[14] as u32, d[15] as u32),
    ];
    let mut value: u32 = 0;
    for l in longs {
        value = value.wrapping_mul(31).wrapping_add(l);
    }
    value as i32
}

/// Lower-case letters and digits only.
pub fn plain_name(s: &str) -> String {
    s.chars()
        .filter_map(|c| {
            let l = c.to_ascii_lowercase();
            (l.is_ascii_lowercase() || l.is_ascii_digit()).then_some(l)
        })
        .collect()
}

/// The key of a plugin across its 32- and 64-bit builds.
pub fn bitness_key(format_name: &str, unique_id: i32, name: &str) -> String {
    format!("{format_name}|{:x}|{name}", unique_id as u32)
}

// ---------------------------------------------------------------------------------------------------------------
// HostedParameterChanges
// ---------------------------------------------------------------------------------------------------------------

struct Value {
    /// Restore epoch and float bits, published as one value.
    deferred: AtomicU64,
    cached: AtomicU32,
}

const NEGATIVE_ONE: u32 = (-1.0f32).to_bits();

/// Parameter moves from the audio thread, deferred to the message thread. A restore bumps the epoch so
/// moves queued for the old state are dropped.
pub struct HostedParameterChanges {
    values: Vec<Value>,
    pending: AtomicBool,
    restore_epoch: AtomicU32,
    holding: AtomicBool,
}

impl HostedParameterChanges {
    pub fn new(count: usize) -> Self {
        Self {
            values: (0..count).map(|_| Value { deferred: AtomicU64::new(0), cached: AtomicU32::new(NEGATIVE_ONE) }).collect(),
            pending: AtomicBool::new(false),
            restore_epoch: AtomicU32::new(1),
            holding: AtomicBool::new(false),
        }
    }

    pub fn size(&self) -> usize {
        self.values.len()
    }

    pub fn contains(&self, index: i32) -> bool {
        index >= 0 && (index as usize) < self.values.len()
    }

    fn slot(&self, index: i32) -> Option<&Value> {
        self.contains(index).then(|| &self.values[index as usize])
    }

    pub fn defer(&self, index: i32, value: f32) {
        let Some(v) = self.slot(index) else { return };
        let epoch = self.restore_epoch.load(Ordering::Acquire);
        v.deferred.store(((epoch as u64) << 32) | value.to_bits() as u64, Ordering::Release);
        self.pending.store(true, Ordering::Release);
    }

    pub fn clear(&self, index: i32) {
        if let Some(v) = self.slot(index) {
            v.deferred.swap(0, Ordering::AcqRel);
        }
    }

    pub fn latest(&self, index: i32) -> f32 {
        let Some(v) = self.slot(index) else { return -1.0 };
        let deferred = v.deferred.load(Ordering::Acquire);
        if deferred != 0 && (deferred >> 32) as u32 == self.restore_epoch.load(Ordering::Acquire) {
            f32::from_bits(deferred as u32)
        } else {
            f32::from_bits(v.cached.load(Ordering::Relaxed))
        }
    }

    pub fn observed(&self, index: i32, value: f32) {
        if let Some(v) = self.slot(index) {
            v.cached.store(value.to_bits(), Ordering::Relaxed);
        }
    }

    pub fn begin_restore(&self) {
        self.restore_epoch.fetch_add(1, Ordering::AcqRel);
    }

    pub fn take_pending(&self) -> bool {
        self.pending.swap(false, Ordering::AcqRel)
    }

    pub fn take(&self, index: i32) -> Option<f32> {
        let v = self.slot(index)?;
        let deferred = v.deferred.swap(0, Ordering::AcqRel);
        if deferred == 0 || (deferred >> 32) as u32 != self.restore_epoch.load(Ordering::Acquire) {
            return None;
        }
        Some(f32::from_bits(deferred as u32))
    }

    /// While a state is captured with the modulated parameters at their base, the audio thread's values wait.
    pub fn hold(&self, on: bool) {
        self.holding.store(on, Ordering::Release);
    }

    pub fn held(&self) -> bool {
        self.holding.load(Ordering::Acquire)
    }
}

// ---------------------------------------------------------------------------------------------------------------
// TimedParameterQueue
// ---------------------------------------------------------------------------------------------------------------

/// Sample-accurate parameter changes of one block, for plugins whose format takes them (CLAP, VST3).
pub struct TimedParameterQueue {
    pub capacity: usize,
    chunk: u64,
    count: usize,
    indices: Vec<i32>,
    offsets: Vec<i32>,
    values: Vec<f32>,
}

impl Default for TimedParameterQueue {
    fn default() -> Self {
        Self::new()
    }
}

impl TimedParameterQueue {
    pub const CAPACITY: usize = 512;

    pub fn new() -> Self {
        Self {
            capacity: Self::CAPACITY,
            chunk: 0,
            count: 0,
            indices: vec![0; Self::CAPACITY],
            offsets: vec![0; Self::CAPACITY],
            values: vec![0.0; Self::CAPACITY],
        }
    }

    /// Whether this plugin can take them: CLAP or VST3, in LYNX's process or a separate one (not the 32-bit
    /// bridge).
    pub fn supports(format_name: &str, bridged32: bool) -> bool {
        !bridged32 && (format_name == "CLAP" || format_name == "VST3")
    }

    pub fn add(&mut self, index: i32, value: f32, offset: i32, now_chunk: u64) {
        if now_chunk != self.chunk {
            self.chunk = now_chunk;
            self.count = 0;
        }
        if self.count < self.capacity && index >= 0 && offset >= 0 {
            self.indices[self.count] = index;
            self.offsets[self.count] = offset;
            self.values[self.count] = value;
            self.count += 1;
        }
    }

    /// The changes in `[from, from + count)` of the current chunk, offsets made relative to `from`; the earlier
    /// ones are dropped. Empty when the queue belongs to another chunk.
    pub fn take_range(&mut self, from: i32, count: i32, now_chunk: u64) -> Vec<(i32, i32, f32)> {
        let mut out = Vec::new();
        if self.count > 0 && self.chunk == now_chunk {
            for i in 0..self.count {
                let at = self.offsets[i] - from;
                if at >= 0 && at < count {
                    out.push((self.indices[i], at, self.values[i]));
                }
            }
        }
        out
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Fixed-size buffers (core/FixedBlock.h)
// ---------------------------------------------------------------------------------------------------------------

/// The block FL's wrapper uses: "Use fixed size buffers" alone = 2 ms of audio rounded up to a multiple of 4
/// samples; with "Process maximum size buffers" the host's maximum block.
pub fn fl_fixed_block_size(sample_rate: f64, device_block: i32, maximum_size: bool) -> i32 {
    if maximum_size {
        return device_block.max(16);
    }
    let two_ms = (sample_rate * 2.0 / 1000.0 + 0.5) as i32;
    ((two_ms + 3) & !3).max(16)
}

/// The fixed block setting: the device's block and rate, clamped as the host keeps them.
#[derive(Clone, Copy, Debug)]
pub struct FixedBlockSetting {
    samples: i32,
    rate: f64,
}

impl Default for FixedBlockSetting {
    fn default() -> Self {
        Self { samples: 512, rate: 44100.0 }
    }
}

impl FixedBlockSetting {
    pub const MAX_BLOCK_SIZE: i32 = 4096;

    pub fn set(&mut self, device_block: i32, sample_rate: f64) {
        self.samples = device_block.clamp(16, Self::MAX_BLOCK_SIZE);
        if sample_rate > 0.0 {
            self.rate = sample_rate;
        }
    }

    pub fn plugin_block(&self, maximum_size: bool) -> i32 {
        fl_fixed_block_size(self.rate, self.samples, maximum_size).clamp(16, Self::MAX_BLOCK_SIZE)
    }
}

/// The session-wide fixed-block setting (`setFixedPluginBlock` / `fixedPluginBlock`): the audio device's
/// block and rate, held as atomics so the message thread can update it and plugin creation can read it.
#[derive(Debug)]
pub struct GlobalFixedBlock {
    samples: AtomicU32,
    rate_bits: AtomicU64,
}

impl Default for GlobalFixedBlock {
    fn default() -> Self {
        Self {
            samples: AtomicU32::new(512),
            rate_bits: AtomicU64::new(44100.0f64.to_bits()),
        }
    }
}

impl GlobalFixedBlock {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set(&self, device_block: i32, sample_rate: f64) {
        let clamped = device_block.clamp(16, FixedBlockSetting::MAX_BLOCK_SIZE) as u32;
        self.samples.store(clamped, Ordering::Relaxed);
        if sample_rate > 0.0 {
            self.rate_bits.store(sample_rate.to_bits(), Ordering::Relaxed);
        }
    }

    pub fn block(&self, maximum_size: bool) -> i32 {
        let rate = f64::from_bits(self.rate_bits.load(Ordering::Relaxed));
        let samples = self.samples.load(Ordering::Relaxed) as i32;
        fl_fixed_block_size(rate, samples, maximum_size).clamp(16, FixedBlockSetting::MAX_BLOCK_SIZE)
    }

    pub fn samples(&self) -> i32 {
        self.samples.load(Ordering::Relaxed) as i32
    }

    pub fn rate(&self) -> f64 {
        f64::from_bits(self.rate_bits.load(Ordering::Relaxed))
    }
}

/// FL's fixed-size buffer: input is collected until a whole block is there; the processed block is played
/// back while the next one fills (the output is the input delayed by exactly `block` samples).
pub struct FixedBlock {
    block: usize,
    num_channels: usize,
    input: Vec<f32>,
    output: Vec<f32>,
    pos: usize,
}

impl FixedBlock {
    pub fn new(block_size: i32, channels: i32) -> Self {
        let block = block_size.max(1) as usize;
        let num_channels = channels.max(1) as usize;
        Self { block, num_channels, input: vec![0.0; block * num_channels], output: vec![0.0; block * num_channels], pos: 0 }
    }

    pub fn block_size(&self) -> usize {
        self.block
    }

    pub fn latency(&self) -> usize {
        self.block
    }

    /// Where the next input sample goes inside the block being collected.
    pub fn position(&self) -> usize {
        self.pos
    }

    /// `io[c]` is replaced with the delayed output. `process` gets the complete block (channel-major, `block`
    /// samples per channel) and where its input ended in this call.
    pub fn run<F>(&mut self, io: &mut [&mut [f32]], has_input: bool, mut process: F)
    where
        F: FnMut(&mut [f32], i32),
    {
        let n = io.first().map_or(0, |c| c.len());
        let mut done = 0;
        while done < n {
            let count = (n - done).min(self.block - self.pos);
            for (c, channel) in io.iter_mut().enumerate().take(self.num_channels) {
                for i in 0..count {
                    let x = channel[done + i];
                    channel[done + i] = self.output[c * self.block + self.pos + i];
                    self.input[c * self.block + self.pos + i] = if has_input { x } else { 0.0 };
                }
            }
            self.pos += count;
            done += count;
            if self.pos == self.block {
                process(&mut self.input, done as i32);
                self.output.copy_from_slice(&self.input);
                self.pos = 0;
            }
        }
    }

    pub fn clear(&mut self) {
        self.input.fill(0.0);
        self.output.fill(0.0);
        self.pos = 0;
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Scan persistence (PluginHost.cpp: scan-empty.txt, scan-misses.txt, scan decisions)
// ---------------------------------------------------------------------------------------------------------------

use lynx_core::song::{ForeignPlugin, ForeignPluginFormat};
use lynx_plugin_d::scan_policy::{self, ChildWatch};

/// Seven days: a plugin FL used but this PC did not find is not looked for again for that long.
pub const MISS_MEMORY_MS: i64 = 7 * 24 * 3600 * 1000;

/// The scan limit for a file holding `classes` plugins (reused from `lynx-plugin-d`'s `scan_policy`).
pub fn scan_timeout_ms(classes: i64) -> i64 {
    scan_policy::timeout_ms(classes)
}

/// The format of a file the scan could not describe (the Plugin Manager's "Failed to load" rows).
pub fn scan_failure_format(path: &str) -> &'static str {
    scan_policy::format_of_file(path)
}

/// How many one-time blacklist retries older scans have done (`scan-retry.txt`).
pub const BLACKLIST_RETRIES: i32 = 3;

/// Whether files blacklisted by older scans get another try (`scan-retry.txt` is below 3). The caller clears the
/// blacklist (if not empty) and writes [`blacklist_retry_text`].
pub fn should_retry_blacklisted(done: i32) -> bool {
    done < BLACKLIST_RETRIES
}

pub fn blacklist_retry_text() -> &'static str {
    "3\n"
}

/// Whether `scanFiles` scans a file now: its format can scan and knows the file, its listing is not up to date, no
/// known plugin is listed inside it, and it is not a remembered empty scan.
pub fn needs_scan(
    can_scan: bool,
    file_might_contain: bool,
    listing_up_to_date: bool,
    listed_inside: bool,
    empty_scan_current: bool,
) -> bool {
    can_scan && file_might_contain && !listing_up_to_date && !listed_inside && !empty_scan_current
}

/// `File::isAChildOf`: a path inside another (not equal), by whole components. Case-insensitive where the file
/// system is.
fn is_child_path(child: &str, parent: &str, case_insensitive: bool) -> bool {
    let (c, p) = if case_insensitive {
        (child.to_lowercase(), parent.to_lowercase())
    } else {
        (child.to_string(), parent.to_string())
    };
    if c.len() <= p.len() || !c.starts_with(&p) {
        return false;
    }
    p.ends_with(['/', '\\']) || matches!(c.as_bytes()[p.len()], b'/' | b'\\')
}

/// One entry of the plugin list for [`listed_inside`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ListedPlugin {
    pub format_name: String,
    pub file_or_identifier: String,
    /// Its format says the file changed since it was described.
    pub needs_rescanning: bool,
}

/// `listedInside`: `file` is an absolute bundle folder and some listed plugin of `format_name` is inside it and
/// up to date. A listed plugin inside it that needs rescanning makes it false (the bundle is scanned again).
pub fn listed_inside(format_name: &str, file: &str, file_is_directory: bool, known: &[ListedPlugin]) -> bool {
    if !is_absolute_path(file) || !file_is_directory {
        return false;
    }
    let mut any = false;
    for d in known {
        if d.format_name != format_name
            || !is_absolute_path(&d.file_or_identifier)
            || !is_child_path(&d.file_or_identifier, file, cfg!(windows))
        {
            continue;
        }
        if d.needs_rescanning {
            return false;
        }
        any = true;
    }
    any
}

/// `PluginHost::sameModule`: the description's file is the file, or a module inside it when it is a folder.
pub fn same_module_file(described_file: &str, file: &str, file_is_directory: bool) -> bool {
    described_file == file
        || (is_absolute_path(file)
            && is_absolute_path(described_file)
            && file_is_directory
            && is_child_path(described_file, file, cfg!(windows)))
}

/// The `scan-lv2.txt` stamp: the bundle stamp and how many LV2 plugins are listed (a lost list is not "nothing
/// changed").
pub fn lv2_scan_stamp(stamp: &str, listed: usize) -> String {
    format!("{stamp}{listed}")
}

/// Whether the saved LV2 stamp is still current.
pub fn lv2_scan_is_current(saved: &str, stamp: &str, listed: usize) -> bool {
    saved == lv2_scan_stamp(stamp, listed)
}

/// The file extensions `filesToScanFor` treats as a hosted plugin, case-insensitive.
pub fn hosted_plugin_file(path: &str) -> bool {
    let p = path.to_ascii_lowercase();
    [".vst3", ".clap", ".dll", ".component", ".lv2"].iter().any(|e| p.ends_with(e))
}

/// `PluginHost::suggestedFolders`: the standard folders first (even before they exist, as plugins
/// installed later land there), then FL Studio's VST folders and the FL plugin database's plugin
/// folders — the latter two only where the folder exists, the database ones only where the path is
/// absolute. Each folder once (`addIfNotAlreadyThere`). `is_directory` is the filesystem question.
pub fn suggested_folders(
    standard: &[String],
    fl_vst_folders: &[String],
    fl_database_folders: &[String],
    is_directory: impl Fn(&str) -> bool,
) -> Vec<String> {
    let mut paths: Vec<String> = Vec::new();
    let mut add_if_absent = |paths: &mut Vec<String>, folder: &str| {
        if !paths.iter().any(|p| p == folder) {
            paths.push(folder.to_string());
        }
    };
    for folder in standard {
        add_if_absent(&mut paths, folder);
    }
    let mut add_existing = |paths: &mut Vec<String>, folder: &str| {
        if is_directory(folder) {
            add_if_absent(paths, folder);
        }
    };
    for folder in fl_vst_folders {
        add_existing(&mut paths, folder);
    }
    for folder in fl_database_folders {
        if is_absolute_path(folder) {
            add_existing(&mut paths, folder);
        }
    }
    paths
}

/// `PluginHost::filesToScanFor`'s filter: the candidate paths worth loading, in order, once each
/// (case-insensitive), without blacklisted files, at most 32 (a project rarely needs more; the rest waits for
/// the background scan). The directory walk and the plugin database match are the caller's.
pub fn scan_files_worth_loading(
    candidates: &[String],
    windows: bool,
    exists: impl Fn(&str) -> bool,
    blacklisted: &[String],
) -> Vec<String> {
    let mut files: Vec<String> = Vec::new();
    for candidate in candidates {
        let path = if windows { candidate.replace('/', "\\") } else { candidate.clone() };
        if path.is_empty() || !is_absolute_path(&path) || !hosted_plugin_file(&path) || !exists(&path) {
            continue;
        }
        if !files.iter().any(|f| f.eq_ignore_ascii_case(&path)) {
            files.push(path);
        }
    }
    files.retain(|f| !blacklisted.contains(f));
    files.truncate(32);
    files
}

/// One foreign plugin the project uses, as `filesToScanFor` sees it.
#[derive(Clone, Copy, Debug)]
pub struct ScanUse<'a> {
    pub plugin: &'a ForeignPlugin,
    pub instrument: bool,
}

/// `PluginHost::filesToScanFor`: the files worth describing for the project's foreign plugins, in order, once
/// each, without blacklisted ones, at most 32. `already_listed` is `findForeign` (a listed plugin needs no
/// scan); `database_path` is FL's plugin database match for it; `folder_files` is
/// `listPluginFiles(formats, pluginFolders())`; `matches` is `pluginFileMatches`.
#[allow(clippy::too_many_arguments)]
pub fn files_to_scan_for(
    uses: &[ScanUse<'_>],
    mut already_listed: impl FnMut(&ForeignPlugin, bool) -> bool,
    mut database_path: impl FnMut(&ForeignPlugin, bool) -> Option<String>,
    folder_files: &[String],
    matches: impl Fn(&str, &ForeignPlugin, Option<&str>) -> bool,
    exists: impl Fn(&str) -> bool,
    blacklisted: &[String],
) -> Vec<String> {
    let mut needed: Vec<(&ForeignPlugin, Option<String>)> = Vec::new();
    for use_ in uses {
        if already_listed(use_.plugin, use_.instrument) {
            continue;
        }
        needed.push((use_.plugin, database_path(use_.plugin, use_.instrument)));
    }
    if needed.is_empty() {
        return Vec::new();
    }
    let mut candidates = Vec::new();
    for (plugin, entry) in &needed {
        candidates.push(plugin.path.clone());
        if let Some(entry) = entry {
            candidates.push(entry.clone());
        }
    }
    // Same-named plugin files in the scan folders (listing only: nothing is loaded here).
    for file in folder_files {
        if needed.iter().any(|(plugin, entry)| matches(file, plugin, entry.as_deref())) {
            candidates.push(file.clone());
        }
    }
    scan_files_worth_loading(&candidates, cfg!(windows), exists, blacklisted)
}

/// The file of a scan-empty.txt line ("<date>|<file>", "|bridge32" after it for a 32-bit module the bridge
/// described).
pub fn empty_scan_file(line: &str) -> &str {
    let file = line.split_once('|').map_or("", |(_, rest)| rest);
    file.strip_suffix("|bridge32").unwrap_or(file)
}

/// Whether a file's empty scan is still current: same date, and a 32-bit module counts as empty only when the
/// 32-bit bridge described it.
pub fn empty_scan_is_current(lines: &[String], file: &str, stamp_ms: i64, is_module_32_bit: bool) -> bool {
    let wanted = format!("{stamp_ms}|{file}{}", if is_module_32_bit { "|bridge32" } else { "" });
    lines.iter().any(|l| l == &wanted)
}

/// Remembers a file that held nothing, replacing its older lines.
pub fn remember_empty_scan(lines: &mut Vec<String>, file: &str, stamp_ms: i64, is_module_32_bit: bool) {
    lines.retain(|l| !l.trim().is_empty() && empty_scan_file(l) != file);
    lines.push(format!("{stamp_ms}|{file}{}", if is_module_32_bit { "|bridge32" } else { "" }));
}

/// Forgets a file (it was removed or described).
pub fn forget_file_from_empty_scan(lines: &mut Vec<String>, file: &str) {
    lines.retain(|l| empty_scan_file(l) != file);
}

/// One plugin use from an FL project: what the miss memory is keyed by.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PluginUse {
    pub plugin: ForeignPlugin,
    pub instrument: bool,
    /// A Waves shell's sub-plugin name (which one the shell entry is).
    pub waves_name: String,
}

/// The key of a use in scan-misses.txt.
pub fn miss_key(use_: &PluginUse) -> String {
    let p = &use_.plugin;
    let mut key = format!(
        "{}:{}:{}:{}:{}",
        p.format as i32,
        if use_.instrument { "i" } else { "e" },
        p.name,
        p.path,
        p.vst2_id as i64
    );
    if p.has_class_id {
        key.push(':');
        for b in &p.class_id {
            key.push_str(&format!("{b:02x}"));
        }
    }
    if !p.clap_id.is_empty() {
        key.push(':');
        key.push_str(&p.clap_id);
    }
    key.push(':');
    key.push_str(&use_.waves_name);
    key.replace(['\r', '\n'], "  ")
}

/// Whether the use was looked for and missed recently.
pub fn recently_missed(lines: &[String], key: &str, now_ms: i64) -> bool {
    lines.iter().filter_map(|l| l.split_once('|')).any(|(when, k)| {
        if k != key {
            return false;
        }
        let when: i64 = when.parse().unwrap_or(0);
        now_ms >= when && now_ms - when < MISS_MEMORY_MS
    })
}

/// Remembers the uses that were not found (one line each, the newest date).
pub fn remember_misses(lines: &mut Vec<String>, keys: &[String], now_ms: i64) {
    for key in keys {
        lines.retain(|l| !l.trim().is_empty() && l.split_once('|').map_or("", |(_, k)| k) != key);
        lines.push(format!("{now_ms}|{key}"));
    }
}

/// What a finished scan child means for one plugin file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScanDecision {
    /// The descriptions (if any were written) are used.
    pub accepted: bool,
    /// The scan was cancelled: not the plugin's fault, try it again next time.
    pub retry: bool,
    /// Why nothing was described (scan-failures.log).
    pub failure: Option<String>,
}

/// The decision after waiting for a scan child (`PluginHost::scanOne`): `started` the child ran,
/// `was_running` it had to be killed (it was still running at the limit), `stopped` the scan was cancelled,
/// `result_complete` its result file already holds plugins, `watch` the child watch of the file.
pub fn scan_decision(
    started: bool,
    stopped: bool,
    was_running: bool,
    exit_code: i32,
    result_complete: bool,
    watch: &ChildWatch,
    elapsed_ms: i64,
    classes_known: bool,
) -> ScanDecision {
    let mut ok = started;
    let mut failure = None;
    if was_running {
        if stopped {
            // Not the plugin's fault: try it again next time.
            return ScanDecision { accepted: false, retry: true, failure: None };
        }
        // The description may be complete and only the plugin's shutdown hung: keep it then.
        ok = result_complete;
        failure = Some(if result_complete {
            "result kept, child killed after it".to_string()
        } else {
            format!(
                "{} ({})",
                if classes_known { "timeout while describing" } else { "timeout before the class count" },
                watch.why(elapsed_ms)
            )
        });
    } else if exit_code != 0 {
        failure = Some(format!("exit code {exit_code}"));
    }
    // On Linux and macOS JUCE reports exit code 0 for a child killed by a signal: no answer is the only sign.
    ok = ok && (was_running || exit_code == 0 || result_complete);
    if ok && !result_complete && !was_running {
        failure.get_or_insert_with(|| "ended without an answer".to_string());
        ok = false;
    }
    ScanDecision { accepted: ok, retry: false, failure }
}

/// An entry of the plugin list, as the scan persistence needs it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KnownPlugin {
    pub format_name: String,
    pub unique_id: i32,
    pub name: String,
    pub file_or_identifier: String,
}

impl KnownPlugin {
    pub fn key(&self) -> String {
        format!("{}|{:x}|{}", self.format_name, self.unique_id as u32, self.name)
    }
}

/// The plugin list as the scan result XML (`<PLUGINS>`), through the bridge's `PluginDescription` codec.
pub fn plugin_list_xml(plugins: &[KnownPlugin]) -> String {
    let descriptions: Vec<BridgeDescription> = plugins
        .iter()
        .map(|p| BridgeDescription {
            name: p.name.clone(),
            plugin_format_name: p.format_name.clone(),
            unique_id: p.unique_id as u32,
            file_or_identifier: p.file_or_identifier.clone(),
            ..BridgeDescription::default()
        })
        .collect();
    lynx_bridge::plugin::scan_result_xml(&descriptions)
}

/// Reads [`plugin_list_xml`] back; entries keep the fields [`KnownPlugin`] has. `None` when the text is not a
/// `<PLUGINS>` tree.
pub fn parse_plugin_list_xml(text: &str) -> Option<Vec<KnownPlugin>> {
    lynx_bridge::plugin::parse_scan_result(text).map(|descriptions| {
        descriptions
            .into_iter()
            .map(|d| KnownPlugin {
                format_name: d.plugin_format_name,
                unique_id: d.unique_id as i32,
                name: d.name,
                file_or_identifier: d.file_or_identifier,
            })
            .collect()
    })
}

/// The plugin of another build (32 / 64-bit) with the same key, if any.
pub fn other_build<'a>(plugins: &'a [KnownPlugin], description: &KnownPlugin, is32: impl Fn(&KnownPlugin) -> bool) -> Option<&'a KnownPlugin> {
    let key = description.key();
    let want = !is32(description);
    plugins.iter().find(|t| t.file_or_identifier != description.file_or_identifier && t.key() == key && is32(t) == want)
}

// ---------------------------------------------------------------------------------------------------------------
// Background scan scheduling and the scan's save cadence (PluginHost.cpp BackgroundScan, startBackgroundScan,
// startBackgroundScanOfFiles, cancelBackgroundScan, scanFiles)
// ---------------------------------------------------------------------------------------------------------------

/// The published state of the background scan (`PluginHost::ScanState`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScanState {
    pub running: bool,
    pub progress: f32,
    /// The file being examined (its name only).
    pub file: String,
    /// New plugins of the last (or current) background scan.
    pub found: i32,
    /// Background scans finished since start (changes when one ends).
    pub finished: i32,
}

/// The background scan's scheduling decisions. The thread itself is the caller's; this is what it publishes and
/// what a start or cancel changes.
#[derive(Clone, Debug, Default)]
pub struct BackgroundScan {
    state: ScanState,
    /// `background != nullptr`: a thread object exists. It stays after the scan ends, until the next start.
    job: bool,
    /// `stopScan` / `threadShouldExit`: a cancel asked the scan to stop.
    stop: bool,
}

impl BackgroundScan {
    /// `backgroundScan()`: the published state.
    pub fn state(&self) -> ScanState {
        self.state.clone()
    }

    /// `startBackgroundScan(paths)`: false when a scan is already running. A new scan publishes a fresh state.
    /// The scan thread resets `stopScan` when it begins, so a start clears the cancel.
    pub fn start(&mut self) -> bool {
        if self.state.running {
            return false;
        }
        self.job = true;
        self.stop = false;
        self.state.running = true;
        self.state.progress = 0.0;
        self.state.found = 0;
        self.state.file.clear();
        true
    }

    /// `startBackgroundScanOfFiles(files)`: a targeted scan, nothing to scan starts nothing.
    pub fn start_of_files(&mut self, files: &[String]) -> bool {
        if files.is_empty() {
            return false;
        }
        self.start()
    }

    /// The scan thread's progress callback: publishes `done` and the file's name, and says whether to keep going
    /// (`! threadShouldExit()`).
    pub fn progress(&mut self, done: f32, file: &str) -> bool {
        self.state.progress = done;
        self.state.file = path_file_name(file).to_string();
        !self.stop
    }

    /// The scan thread ends: publishes what it found and counts the scan.
    pub fn finish(&mut self, found: i32) {
        self.state.running = false;
        self.state.found = found;
        self.state.progress = 1.0;
        self.state.file.clear();
        self.state.finished += 1;
    }

    /// `cancelBackgroundScan`: asks the scan to stop when a background scan object exists. It stays running until
    /// its thread ends. True when a cancel was signalled.
    pub fn cancel(&mut self) -> bool {
        if !self.job {
            return false;
        }
        self.stop = true;
        true
    }

    /// `stopScan` as the scan loop reads it.
    pub fn stopped(&self) -> bool {
        self.stop
    }
}

/// `scanFiles`' saving: the plugin list is written at most every 5 s while it changes, and once more at the end
/// when it changed (or the caller asked to save an unchanged list).
#[derive(Clone, Copy, Debug)]
pub struct ScanSave {
    last_ms: i64,
    unsaved: bool,
}

impl ScanSave {
    pub fn new(now_ms: i64) -> Self {
        Self { last_ms: now_ms, unsaved: false }
    }

    /// A file was scanned: the list may have changed.
    pub fn scanned(&mut self) {
        self.unsaved = true;
    }

    /// Whether to save now: a change is pending and more than 5 s passed since the last save. The clock restarts
    /// and nothing is pending after it.
    pub fn due(&mut self, now_ms: i64) -> bool {
        if self.unsaved && now_ms - self.last_ms > 5000 {
            self.last_ms = now_ms;
            self.unsaved = false;
            true
        } else {
            false
        }
    }

    /// The end of the scan: save when something is pending, or always when `save_unchanged`.
    pub fn finish(&mut self, save_unchanged: bool) -> bool {
        let save = self.unsaved || save_unchanged;
        self.unsaved = false;
        save
    }

    pub fn unsaved(&self) -> bool {
        self.unsaved
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Scan process orchestration (PluginHost.cpp scan / scanFiles / scanJsfx / forgetFile / forgetAll)
// ---------------------------------------------------------------------------------------------------------------

/// The plugin list the scan edits (`juce::KnownPluginList`'s portable part).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScanList {
    pub types: Vec<ListedPlugin>,
    pub blacklisted: Vec<String>,
}

impl ScanList {
    pub fn count(&self) -> usize {
        self.types.len()
    }

    pub fn is_blacklisted(&self, file: &str) -> bool {
        self.blacklisted.iter().any(|f| f == file)
    }
}

/// The host side of the scan: the format boundary, the child scans, the list's file data and the cancel flag.
/// The app implements it over JUCE; tests with a fake.
pub trait ScanHost {
    /// The plugin list, edited in place.
    fn known(&mut self) -> &mut ScanList;
    /// The first format that can scan the file and may contain it, or None.
    fn format_for(&mut self, file: &str) -> Option<String>;
    /// `known.isListingUpToDate(file, format)`.
    fn listing_up_to_date(&mut self, format: &str, file: &str) -> bool;
    /// Whether the path is a folder (VST3 / CLAP bundles).
    fn is_directory(&mut self, file: &str) -> bool;
    /// One file in a scan child (`scanOne`): true when it was described.
    fn scan_one(&mut self, format: &str, file: &str) -> bool;
    /// One JSFX file in this process; the number of plugins added.
    fn scan_jsfx(&mut self, file: &str) -> usize;
    /// `emptyScanIsCurrent(file)`.
    fn empty_scan_current(&mut self, file: &str) -> bool;
    /// `rememberEmptyScan(file)`.
    fn remember_empty_scan(&mut self, file: &str);
    /// Writes the plugin list (`save`).
    fn save(&mut self);
    /// The clock of the save cadence.
    fn now_ms(&mut self) -> i64;
    /// `describeLv2`: true when the LV2 folders were described (or were current).
    fn describe_lv2(&mut self, progress: &mut dyn FnMut(f32, &str) -> bool) -> bool;
    /// `listPluginFiles`: the candidate files; LV2 ones only when `with_lv2`.
    fn list_plugin_files(&mut self, with_lv2: bool) -> Vec<String>;
    /// The JSFX scripts of the roots; None when there is no JSFX format.
    fn jsfx_files(&mut self) -> Option<Vec<String>>;
    /// `forgetMisses`.
    fn forget_misses(&mut self);
    /// `stopScan`.
    fn stop(&self) -> bool;
    fn set_stop(&mut self, stop: bool);
}

/// `PluginHost::scanFiles`: scans the files that need it, saving at most every 5 s and once at the end. Returns
/// the plugins added. The directory walk is the caller's.
pub fn scan_files(
    host: &mut dyn ScanHost,
    files: &[String],
    save_unchanged: bool,
    progress: &mut dyn FnMut(f32, &str) -> bool,
) -> usize {
    host.set_stop(false);
    let before = host.known().count();
    let mut save = ScanSave::new(host.now_ms());
    let total = files.len().max(1);
    for (i, file) in files.iter().enumerate() {
        if host.stop() {
            break;
        }
        if !progress(i as f32 / total as f32, file) {
            break;
        }
        if host.known().is_blacklisted(file) {
            continue;
        }
        let Some(format) = host.format_for(file) else { continue };
        if host.listing_up_to_date(&format, file) {
            continue;
        }
        let is_directory = host.is_directory(file);
        if listed_inside(&format, file, is_directory, &host.known().types) || host.empty_scan_current(file) {
            continue;
        }
        // JSFX: only a text header is read, nothing is loaded or run, so it is done in this process.
        if format == crate::jsfx::FORMAT_NAME {
            if host.scan_jsfx(file) == 0 {
                host.remember_empty_scan(file);
            }
        } else {
            host.scan_one(&format, file);
        }
        save.scanned();
        if save.due(host.now_ms()) {
            host.save();
        }
    }
    if save.finish(save_unchanged) {
        host.save();
    }
    host.known().count() - before
}

/// `PluginHost::scan`: the LV2 batch first, then the files (LV2 skipped when the batch described them), then
/// the miss memory is forgotten when the scan was not stopped. Returns the plugins added.
pub fn scan(host: &mut dyn ScanHost, progress: &mut dyn FnMut(f32, &str) -> bool) -> usize {
    let before = host.known().count();
    host.set_stop(false);
    let lv2_done = host.describe_lv2(progress);
    if !host.stop() {
        let files = host.list_plugin_files(!lv2_done);
        scan_files(host, &files, true, progress);
    }
    if !host.stop() {
        host.forget_misses();
    }
    host.known().count() - before
}

/// `PluginHost::scanJsfx`: lists the JSFX scripts, drops the listed ones that are gone, scans the rest. Saves
/// when something was removed and nothing new was found. Returns the scripts added.
pub fn scan_jsfx(host: &mut dyn ScanHost) -> usize {
    let Some(files) = host.jsfx_files() else { return 0 };
    let before = host.known().types.len();
    host.known().types.retain(|t| t.format_name != crate::jsfx::FORMAT_NAME || files.iter().any(|f| f == &t.file_or_identifier));
    let removed = host.known().types.len() != before;
    let mut none = |_: f32, _: &str| true;
    let found = scan_files(host, &files, false, &mut none);
    if removed && found == 0 {
        host.save();
    }
    found
}

/// `PluginHost::forgetFile`: the list and settings files after one plugin file is forgotten (its plugins, its
/// failed-scan mark, its empty-scan lines; an LV2 URI's stamp too). The caller writes them and saves.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ForgotFile {
    pub types: Vec<ListedPlugin>,
    pub blacklisted: Vec<String>,
    pub empty_scan_lines: Vec<String>,
    /// The file is not an absolute path (an LV2 URI): the next scan describes the LV2 folders again.
    pub delete_lv2_stamp: bool,
}

pub fn forget_file(file: &str, file_is_directory: bool, types: &[ListedPlugin], blacklisted: &[String], empty_scan_lines: &[String]) -> ForgotFile {
    ForgotFile {
        types: types.iter().filter(|t| !same_module_file(&t.file_or_identifier, file, file_is_directory)).cloned().collect(),
        blacklisted: blacklisted.iter().filter(|f| f.as_str() != file).cloned().collect(),
        empty_scan_lines: empty_scan_lines.iter().filter(|l| empty_scan_file(l) != file).cloned().collect(),
        delete_lv2_stamp: !is_absolute_path(file),
    }
}

/// `PluginHost::forgetAll`: clears the list and the blacklist, and says which settings files to delete.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ForgotAll {
    pub delete_empty_scan: bool,
    pub delete_lv2_stamp: bool,
    pub forget_misses: bool,
}

pub fn forget_all(list: &mut ScanList) -> ForgotAll {
    list.types.clear();
    list.blacklisted.clear();
    ForgotAll { delete_empty_scan: true, delete_lv2_stamp: true, forget_misses: true }
}

// ---------------------------------------------------------------------------------------------------------------
// The scan child process (PluginHost.cpp scanOne / scanOneFile): spawn, wait with the child watch,
// parse the answer, persist the outcome. The process and its files are behind traits; tests fake both.
// ---------------------------------------------------------------------------------------------------------------

use lynx_bridge::plugin::{parse_scan_result, PluginDescription as BridgeDescription};
use lynx_plugin_d::scan_policy::ChildActivity;

/// The limits of one scan child (`makeChildWatch`): base, stall and busy cap in ms.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScanLimits {
    pub base_ms: i64,
    pub stall_ms: i64,
    pub cap_ms: i64,
}

impl Default for ScanLimits {
    fn default() -> Self {
        Self { base_ms: 30_000, stall_ms: 30_000, cap_ms: 300_000 }
    }
}

/// What to spawn for one file: `<exe> --scan-one <format> <file> <result>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScanSpec {
    pub executable: String,
    pub format_name: String,
    pub file: String,
    pub result_path: String,
    pub is32: bool,
}

impl ScanSpec {
    pub fn args(&self) -> Vec<String> {
        vec![self.executable.clone(), "--scan-one".into(), self.format_name.clone(), self.file.clone(), self.result_path.clone()]
    }
}

/// The scan child process: JUCE's `ChildProcess` in the app, a scripted fake in tests.
pub trait ScanProcess {
    /// Starts the child; false when it could not be started.
    fn start(&mut self, spec: &ScanSpec) -> bool;
    fn is_running(&self) -> bool;
    /// Waits up to `timeout_ms` for the child to end.
    fn wait(&mut self, timeout_ms: i32);
    fn exit_code(&self) -> i32;
    fn kill(&mut self);
    /// Milliseconds since the child started (the parent's clock).
    fn elapsed_ms(&self) -> i64;
}

/// The result / class-count / activity files: the app's temp directory, a map in tests.
pub trait ScanFiles {
    fn exists(&self, path: &str) -> bool;
    fn read(&self, path: &str) -> Option<String>;
    fn write(&mut self, path: &str, text: &str);
    fn remove(&mut self, path: &str);
}

/// `classCountFile (result)`: the result path with its extension replaced by `classes`.
pub fn class_count_path(result_path: &str) -> String {
    replace_extension(result_path, "classes")
}

/// `activityFile (result)`: the result path with its extension replaced by `alive`.
pub fn activity_path(result_path: &str) -> String {
    replace_extension(result_path, "alive")
}

fn replace_extension(path: &str, ext: &str) -> String {
    let slash = path.rfind('/').map_or(0, |i| i + 1);
    match path[slash..].rfind('.') {
        Some(dot) if dot > 0 => format!("{}.{}", &path[..slash + dot], ext),
        _ => format!("{path}.{ext}"),
    }
}

/// `readActivity`: "<cpuMs> <readBytes> <faults> <windows>", missing parts are 0.
pub fn parse_activity(text: &str) -> ChildActivity {
    let mut parts = text.split_whitespace();
    let mut next = |parts: &mut std::str::SplitWhitespace<'_>| parts.next().and_then(|p| p.parse::<i64>().ok()).unwrap_or(0);
    ChildActivity { cpu_ms: next(&mut parts), read_bytes: next(&mut parts), faults: next(&mut parts), windows: next(&mut parts) as i32 }
}

/// The child's activity line (`ActivityReporter` writes it twice a second).
pub fn format_activity(a: &ChildActivity) -> String {
    format!("{} {} {} {}", a.cpu_ms, a.read_bytes, a.faults, a.windows)
}

/// The class-count file's text: only a file with more than one class tells the parent (the C++ writes
/// it only then, for VST3).
pub fn class_count_text(classes: i64) -> Option<String> {
    (classes > 1).then(|| classes.to_string())
}

/// `scanResultComplete`: the child wrote its whole answer (a PLUGINS tree with entries).
pub fn scan_result_complete(text: &str) -> bool {
    parse_scan_result(text).is_some_and(|found| !found.is_empty())
}

/// The scan-failures.log line for a failure (`logScanFailure`).
pub fn scan_failure_line(file: &str, why: &str, elapsed_ms: i64) -> String {
    format!("{file} | {why} | {:.1} s", elapsed_ms as f64 / 1000.0)
}

/// One file's scan outcome: what was added, and what the caller persists (the empty-scan memory, the
/// blacklist, the failure log).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScanOutcome {
    pub accepted: bool,
    pub retry: bool,
    pub added: Vec<KnownPlugin>,
    /// The child answered with nothing in the file: remember the empty scan.
    pub empty: bool,
    /// The file goes on the blacklist (no answer, or a failed child).
    pub blacklist: bool,
    pub failure: Option<String>,
    pub failure_line: Option<String>,
    pub spawned: bool,
}

fn known_of(d: &BridgeDescription) -> KnownPlugin {
    KnownPlugin {
        format_name: d.plugin_format_name.clone(),
        unique_id: d.unique_id as i32,
        name: d.name.clone(),
        file_or_identifier: d.file_or_identifier.clone(),
    }
}

/// `scanOne`: describes one file in a child. `own_exe` is this process (the child is the same program
/// with `--scan-one`); a 32-bit module needs the bridge executable, and without it the file is skipped
/// (not blacklisted). `keep_going` false cancels the scan: the child is killed and the file retried.
#[allow(clippy::too_many_arguments)]
pub fn scan_one<P: ScanProcess, F: ScanFiles>(
    process: &mut P,
    files: &mut F,
    format_name: &str,
    file: &str,
    result_path: &str,
    is32: bool,
    own_exe: &str,
    bridge_exe: Option<&str>,
    limits: ScanLimits,
    keep_going: &dyn Fn() -> bool,
) -> ScanOutcome {
    let executable = if is32 {
        match bridge_exe {
            Some(exe) if files.exists(exe) => exe.to_string(),
            _ => return ScanOutcome { spawned: false, ..ScanOutcome::default() },
        }
    } else {
        own_exe.to_string()
    };
    let spec = ScanSpec { executable, format_name: format_name.to_string(), file: file.to_string(), result_path: result_path.to_string(), is32 };
    let classes_path = class_count_path(result_path);
    let alive_path = activity_path(result_path);
    let cleanup = |files: &mut F| {
        files.remove(result_path);
        files.remove(&classes_path);
        files.remove(&alive_path);
    };

    let started = process.start(&spec);
    let mut watch = ChildWatch::new(limits.base_ms, limits.stall_ms, limits.cap_ms);
    let mut classes_known = false;
    let mut stopped = false;
    let mut last_report = 0i64;
    if started {
        while process.is_running() && !stopped && !watch.expired(process.elapsed_ms()) {
            process.wait(100);
            if !keep_going() {
                stopped = true;
            }
            if !classes_known {
                if let Some(text) = files.read(&classes_path) {
                    classes_known = true;
                    watch.set_classes(text.trim().parse().unwrap_or(0));
                }
            }
            let elapsed = process.elapsed_ms();
            if elapsed - last_report >= 500 {
                if let Some(text) = files.read(&alive_path) {
                    last_report = elapsed;
                    watch.report(elapsed, parse_activity(&text));
                }
            }
        }
    }
    let elapsed = process.elapsed_ms();
    let was_running = started && process.is_running();
    if was_running {
        process.kill();
        if stopped {
            cleanup(files);
            return ScanOutcome { retry: true, spawned: started, ..ScanOutcome::default() };
        }
    }

    let result_text = files.read(result_path);
    let result_complete = result_text.as_deref().is_some_and(scan_result_complete);
    let mut decision = scan_decision(started, stopped, was_running, process.exit_code(), result_complete, &watch, elapsed, classes_known);
    let parsed = result_text.as_deref().and_then(parse_scan_result);
    // An empty PLUGINS answer is a complete answer too (the C++ remembers the empty scan for it).
    if parsed.as_ref().is_some_and(|found| found.is_empty()) && !was_running && process.exit_code() == 0 && started {
        decision.accepted = true;
        decision.failure = None;
    }

    let mut outcome = ScanOutcome { spawned: started, retry: decision.retry, failure: decision.failure.clone(), ..ScanOutcome::default() };
    match parsed {
        Some(found) if decision.accepted => {
            outcome.accepted = true;
            outcome.empty = found.is_empty();
            outcome.added = found.iter().map(known_of).collect();
            outcome.failure = decision.failure.clone();
        }
        _ => {
            outcome.blacklist = started || was_running;
            outcome.failure = decision.failure.clone().or_else(|| decision.accepted.then(|| "ended without an answer".to_string()));
        }
    }
    if let Some(why) = &outcome.failure {
        outcome.failure_line = Some(scan_failure_line(file, why, elapsed));
    }
    cleanup(files);
    outcome
}

/// The child's side (`scanOneFile`): the answer XML for one format in one file, through the bridge's
/// format boundary. The class count is told to the parent separately ([`class_count_text`]).
pub fn scan_child_xml(formats: &[&dyn lynx_bridge::plugin_host::PluginFormat], format_name: &str, file: &str) -> String {
    let mut found = Vec::new();
    for format in formats {
        if format.name() == format_name {
            format.find_all_types_for_file(file, &mut found);
        }
    }
    lynx_bridge::plugin::scan_result_xml(&found)
}

// ---------------------------------------------------------------------------------------------------------------
// Plugin resolution, bitness selection, portable identity, Online Sessions sharing and FL wrapper matching
// (PluginHost.cpp: buildFor, playedElsewhere, isInstalled, portableIdentity, findByIdentity,
// applyValues, readValues, findForeign, stateFromFlWrapper)
// ---------------------------------------------------------------------------------------------------------------

use lynx_core::song::channel::PluginRef;
use lynx_core_e::plugin_substitutes::PluginIdentity as ForeignPluginIdentity;
use lynx_core_e::plugin_substitutes::plugin_identity;
use lynx_core_h::remote_plugins;

/// Maximum parameters listed per shared plugin (`remoteplug::maxParams`).
pub const MAX_SHARED_PARAMS: usize = 1024;

/// Picks the build (`Native` = 64-bit when available, `32` = 32-bit) that `bit_size` asks for (`PluginHost::buildFor`).
pub fn build_for<'a>(
    plugins: &'a [BridgeDescription],
    id: &str,
    bit_size: i32,
    matches_id: impl Fn(&BridgeDescription, &str) -> bool,
    is32: impl Fn(&BridgeDescription) -> bool,
) -> Option<&'a BridgeDescription> {
    let description = plugins.iter().find(|d| matches_id(d, id))?;
    let want_32 = bit_size == 32;
    if is32(description) != want_32 {
        let key = bitness_key(&description.plugin_format_name, description.unique_id as i32, &description.name);
        if let Some(other) = plugins.iter().find(|t| {
            t.file_or_identifier != description.file_or_identifier
                && bitness_key(&t.plugin_format_name, t.unique_id as i32, &t.name) == key
                && is32(t) == want_32
        }) {
            return Some(other);
        }
    }
    Some(description)
}

/// True when `played_by` belongs to another participant of the active live session (`PluginHost::playedElsewhere`).
pub fn played_elsewhere(session_tag: u32, played_by: u32) -> bool {
    session_tag != 0 && played_by != 0 && played_by != session_tag
}

/// True when `ref_` is present in `plugins`, its file still exists, and it is not played by another session participant.
pub fn is_installed(
    plugins: &[BridgeDescription],
    ref_: &PluginRef,
    session_tag: u32,
    matches_id: impl Fn(&BridgeDescription, &str) -> bool,
    file_still_there: impl Fn(&str) -> bool,
) -> bool {
    if ref_.id.is_empty() || played_elsewhere(session_tag, ref_.played_by) {
        return false;
    }
    plugins
        .iter()
        .find(|d| matches_id(d, &ref_.id))
        .is_some_and(|d| file_still_there(&d.file_or_identifier))
}

/// Portable plugin identity across computers (`PluginHost::Identity`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PluginIdentity {
    pub ref_id: String,
    pub name: String,
    pub format: String,
    pub manufacturer: String,
    pub version: String,
    pub file: String,
    pub unique_id: i32,
    pub deprecated_uid: i32,
    pub instrument: bool,
}

fn path_file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

fn path_file_stem(path: &str) -> &str {
    let name = path_file_name(path);
    match name.rfind('.') {
        Some(dot) if dot > 0 => &name[..dot],
        _ => name,
    }
}

fn normalise_path_for_compare(path: &str) -> String {
    let replaced = path.replace('\\', "/");
    if cfg!(windows) {
        replaced.to_lowercase()
    } else {
        replaced
    }
}

fn is_absolute_path(path: &str) -> bool {
    if path.starts_with('/') || path.starts_with('\\') {
        return true;
    }
    let bytes = path.as_bytes();
    bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && (bytes[2] == b'/' || bytes[2] == b'\\')
}

/// Extracts the portable identity of `d` for `ref_id` (`PluginHost::portableIdentity`).
pub fn portable_identity(d: &BridgeDescription, ref_id: &str) -> PluginIdentity {
    PluginIdentity {
        ref_id: ref_id.to_string(),
        name: d.name.clone(),
        format: d.plugin_format_name.clone(),
        manufacturer: d.manufacturer_name.clone(),
        version: d.version.clone(),
        file: path_file_name(&d.file_or_identifier).to_string(),
        unique_id: d.unique_id as i32,
        deprecated_uid: d.deprecated_uid as i32,
        instrument: d.is_instrument,
    }
}

/// Resolves a portable identity against `plugins`, returning `(description, same_format)` (`PluginHost::findByIdentity`).
pub fn find_by_identity<'a>(
    plugins: &'a [BridgeDescription],
    identity: &PluginIdentity,
    file_still_there: impl Fn(&str) -> bool,
) -> Option<(&'a BridgeDescription, bool)> {
    let id_plain_name = plain_name(&identity.name);
    for d in plugins {
        if d.plugin_format_name == identity.format
            && file_still_there(&d.file_or_identifier)
            && ((identity.unique_id != 0 && d.unique_id as i32 == identity.unique_id)
                || (identity.deprecated_uid != 0 && d.deprecated_uid as i32 == identity.deprecated_uid))
            && (identity.name.is_empty() || plain_name(&d.name) == id_plain_name)
        {
            return Some((d, true));
        }
    }
    let id_plain_mfg = plain_name(&identity.manufacturer);
    for d in plugins {
        if d.is_instrument == identity.instrument
            && file_still_there(&d.file_or_identifier)
            && plain_name(&d.name) == id_plain_name
            && (identity.manufacturer.is_empty() || plain_name(&d.manufacturer_name) == id_plain_mfg)
        {
            return Some((d, d.plugin_format_name == identity.format));
        }
    }
    None
}

/// `PluginHost::identityOf`: an imported FL plugin's identity comes from its wrapper record; otherwise the JUCE
/// identifier gives the format (and the VST2 id) and the saved state the raw state (VST3: the `IComponent` part
/// of JUCE's XML state).
pub fn identity_of(ref_: &PluginRef) -> ForeignPluginIdentity {
    if ref_.foreign.format != ForeignPluginFormat::None {
        return plugin_identity(&ref_.foreign);
    }
    let mut id = ForeignPluginIdentity { name: ref_.name.clone(), ..ForeignPluginIdentity::default() };
    // JUCE's identifier: "<format>-<name>-<file hash>-<unique id>" (hex)
    let text = ref_.id.as_str();
    let format = text.split_once('-').map_or(text, |(format, _)| format);
    id.format = match format {
        "VST3" => ForeignPluginFormat::Vst3,
        f if f == crate::vst2_format::FORMAT_NAME => ForeignPluginFormat::Vst2,
        f if f == crate::clap_format::FORMAT_NAME => ForeignPluginFormat::Clap,
        _ => ForeignPluginFormat::Other,
    };
    if id.format == ForeignPluginFormat::Vst2 {
        id.vst2_id = u32::from_str_radix(text.rsplit('-').next().unwrap_or(""), 16).unwrap_or(0);
    }

    let state_text = ref_.state.str();
    if state_text.is_empty() {
        return id;
    }
    let Some(state) = lynx_bridge::base64::decode(state_text) else { return id };
    if id.format == ForeignPluginFormat::Vst3 {
        // JUCE's VST3 state: XML "VST3PluginState" whose IComponent element holds the component state in base64
        if let Ok(xml) = std::str::from_utf8(&state) {
            if let Some(component) = xml_element_text(xml, "IComponent") {
                if let Some(raw) = lynx_bridge::base64::decode(component) {
                    id.state = raw;
                }
            }
        }
    } else {
        id.state = state; // VST2: FL's layout (LYNX's VST2 host); CLAP: the plugin's own
    }
    id
}

/// The trimmed text of the first `<tag ...>` element in `xml`; None when it is absent or empty. The bridge's XML
/// reader drops text content, and JUCE's VST3 state keeps the component state there.
fn xml_element_text<'a>(xml: &'a str, tag: &str) -> Option<&'a str> {
    let open = format!("<{tag}");
    let start = xml.find(&open)?;
    let after = &xml[start + open.len()..];
    let gt = after.find('>')?;
    if after[..gt].trim_end().ends_with('/') {
        return None;
    }
    let body = &after[gt + 1..];
    let close = format!("</{tag}>");
    let end = body.find(&close)?;
    let text = body[..end].trim();
    (!text.is_empty()).then_some(text)
}

// ---------------------------------------------------------------------------------------------------------------
// Preloading and the file-existence cache (PluginHost.cpp preloadKey / preload / preloadChecked /
// discardPreloaded / clearPreloaded / preloadedCount / fileStillThere)
// ---------------------------------------------------------------------------------------------------------------

/// One ready instance (`PluginHost::Preloaded`): why it failed, empty when it is ready. The instance itself is
/// the host's.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Preloaded {
    pub error: String,
}

/// The ready instances per key (`PluginHost::preloaded`), with the preload decisions around them.
#[derive(Clone, Debug, Default)]
pub struct PreloadCache {
    ready: std::collections::BTreeMap<String, Vec<Preloaded>>,
}

impl PreloadCache {
    /// Whether `preload` makes one more: a real plugin, not switched off, and fewer ready ones than wanted.
    pub fn needed(&self, id: &str, held: bool, key: &str, wanted: usize) -> bool {
        !id.is_empty() && !held && self.count_of(key) < wanted
    }

    /// Adds a made instance, ready or failed (a failure is kept too, so it is tried once). Returns the key's count.
    pub fn push(&mut self, key: &str, error: impl Into<String>) -> usize {
        let list = self.ready.entry(key.to_string()).or_default();
        list.push(Preloaded { error: error.into() });
        list.len()
    }

    /// `discardPreloaded`: takes the key's instances out (their teardown is the caller's).
    pub fn take(&mut self, key: &str) -> Vec<Preloaded> {
        self.ready.remove(key).unwrap_or_default()
    }

    /// `clearPreloaded`: every ready instance goes (and the existence cache with it, in the host).
    pub fn clear(&mut self) {
        self.ready.clear();
    }

    /// `preloadedCount`.
    pub fn count(&self) -> usize {
        self.ready.values().map(Vec::len).sum()
    }

    pub fn count_of(&self, key: &str) -> usize {
        self.ready.get(key).map_or(0, Vec::len)
    }
}

/// `preloadKey`: the plugin id, a hash of its state, the state's size and the rate, plus the process mode and the
/// bit size when they are set. `state_hash` is the caller's hash of the state (the C++ uses `std::hash`).
pub fn preload_key(id: &str, state_hash: u64, state_len: usize, sample_rate: f64, separate_process: bool, bit_size: i32) -> String {
    let mut key = format!("{id}|{state_hash}|{state_len}|{}", sample_rate.round() as i64);
    if separate_process {
        key.push_str("|own process");
    }
    if bit_size != 0 {
        key.push_str(&format!("|bits{bit_size}"));
    }
    key
}

/// `preloadChecked`'s first check: a real identity and a usable rate. Its error text is [`PRELOAD_INVALID`].
pub fn preload_checked_allowed(id: &str, sample_rate: f64) -> bool {
    !id.is_empty() && sample_rate.is_finite() && sample_rate > 0.0
}

pub const PRELOAD_INVALID: &str = "Invalid plugin identity or sample rate";

/// `PluginHost::fileStillThere`'s per-open cache: a relative path (an identifier, not a file) is always there;
/// an absolute one is checked once and remembered until [`Self::clear`] (one check per file per open).
#[derive(Clone, Debug, Default)]
pub struct ExistsCache {
    cache: std::collections::BTreeMap<String, bool>,
}

impl ExistsCache {
    pub fn still_there(&mut self, file: &str, exists: impl FnOnce(&str) -> bool) -> bool {
        if !is_absolute_path(file) {
            return true;
        }
        if let Some(&there) = self.cache.get(file) {
            return there;
        }
        let there = exists(file);
        self.cache.insert(file.to_string(), there);
        there
    }

    pub fn clear(&mut self) {
        self.cache.clear();
    }

    pub fn len(&self) -> usize {
        self.cache.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cache.is_empty()
    }
}

/// Whether a parameter is shared with remote session guests (`sharedParameter` in `PluginHost.cpp`).
pub fn shared_parameter(is_automatable: bool, name: &str) -> bool {
    is_automatable && !name.starts_with("MIDI CC ")
}

/// One parameter of a hosted plugin, as `describeForSharing` reads it from `AudioProcessorParameter`.
pub struct SharingParam<'a> {
    pub index: i32,
    pub name: &'a str,
    pub unit: &'a str,
    /// What a fresh instance has.
    pub value: f32,
    pub automatable: bool,
    pub discrete: bool,
    /// `getNumSteps` (1 for continuous).
    pub num_steps: i32,
    /// `getText(value, maxLength)`: the plugin's text for a normalised value.
    pub text: &'a dyn Fn(f32) -> String,
}

fn cut_chars(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

/// `PluginHost::describeForSharing`'s parameter list: the shared parameters of a fresh instance, in index order,
/// up to `remoteplug::maxParams`. The instance and its creation are the host's.
pub fn describe_for_sharing(
    id: &str,
    name: &str,
    vendor: &str,
    format: &str,
    instrument: bool,
    params: &[SharingParam<'_>],
) -> remote_plugins::Shared {
    let mut shared = remote_plugins::Shared {
        id: id.to_string(),
        name: name.to_string(),
        vendor: vendor.to_string(),
        format: format.to_string(),
        instrument,
        params: Vec::new(),
    };
    for p in params {
        if shared.params.len() >= remote_plugins::MAX_PARAMS {
            break;
        }
        if !shared_parameter(p.automatable, p.name) {
            continue;
        }
        let text = p.text;
        let mut out = remote_plugins::Param {
            index: p.index,
            name: cut_chars(p.name, 48),
            unit: cut_chars(p.unit, 12),
            // (what a fresh instance has, which is not always the default the plugin declares)
            def: p.value.clamp(0.0, 1.0),
            low: cut_chars(&text(0.0), 24),
            high: cut_chars(&text(1.0), 24),
            ..remote_plugins::Param::default()
        };
        if p.discrete && (2..=(1 << 16)).contains(&p.num_steps) {
            out.steps = p.num_steps;
            if p.num_steps <= remote_plugins::MAX_STEPS {
                for k in 0..p.num_steps {
                    out.step_names.push(cut_chars(&text(k as f32 / (p.num_steps - 1) as f32), 24));
                }
            }
        }
        shared.params.push(out);
    }
    remote_plugins::clean_shared(&mut shared);
    shared
}

/// Parameter view for [`apply_values`] and [`read_values`].
#[derive(Clone, Debug, PartialEq)]
pub struct SharedParam {
    pub index: i32,
    pub value: f32,
    pub default_value: f32,
    pub automatable: bool,
    pub name: String,
}

/// Applies `values` onto `params`, clamping to `0.0..=1.0` and skipping non-shared parameters (`PluginHost::applyValues`).
pub fn apply_values(params: &mut [SharedParam], values: &[(i32, f32)]) {
    for &(index, value) in values {
        if index >= 0 && (index as usize) < params.len() {
            let p = &mut params[index as usize];
            if shared_parameter(p.automatable, &p.name) {
                p.value = value.clamp(0.0, 1.0);
            }
        }
    }
}

/// Reads non-default shared parameter values up to [`MAX_SHARED_PARAMS`] (`PluginHost::readValues`).
pub fn read_values(params: &[SharedParam], fresh_defaults: &[(i32, f32)]) -> Vec<(i32, f32)> {
    let mut out = Vec::new();
    for (i, p) in params.iter().enumerate() {
        if out.len() >= MAX_SHARED_PARAMS {
            break;
        }
        if !shared_parameter(p.automatable, &p.name) {
            continue;
        }
        let v = p.value.clamp(0.0, 1.0);
        let base = fresh_defaults
            .iter()
            .find(|&&(idx, _)| idx == i as i32)
            .map(|&(_, def)| def)
            .unwrap_or_else(|| p.default_value.clamp(0.0, 1.0));
        if (v - base).abs() > 1.0e-4 {
            out.push((i as i32, v));
        }
    }
    out
}

/// Result of resolving an FL Studio [`ForeignPlugin`] against the local plugin list.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ForeignMatch<'a> {
    pub description: &'a BridgeDescription,
    pub reason: &'static str,
}

/// Resolves an FL Studio [`ForeignPlugin`] against `types` (`PluginHost::findForeign`).
///
/// `fl_db_path` is the matching path from FL Studio's plugin database (when available), and `waves_name`
/// is the sub-plugin name extracted from the Waves shell state (when `waveshell` is matched).
pub fn find_foreign<'a>(
    types: &'a [BridgeDescription],
    plugin: &ForeignPlugin,
    instrument: bool,
    fl_db_path: Option<&str>,
    waves_name: Option<&str>,
    file_still_there: impl Fn(&str) -> bool,
    is_skipped: impl Fn(&str) -> bool,
) -> Option<ForeignMatch<'a>> {
    let active: Vec<&BridgeDescription> = types
        .iter()
        .filter(|d| !is_skipped(&d.file_or_identifier) && file_still_there(&d.file_or_identifier))
        .collect();

    let mut file_name = plain_name(path_file_stem(&plugin.path.replace('\\', "/")));
    let mut name = plain_name(&plugin.name);
    let shell = name.starts_with("waveshell") || file_name.starts_with("waveshell");
    if shell {
        file_name.clear();
        name = plain_name(waves_name.unwrap_or(""));
    }

    // 1) Same plugin, by its format identifier.
    for &d in &active {
        if plugin.format == ForeignPluginFormat::Vst3
            && plugin.has_class_id
            && d.plugin_format_name == "VST3"
            && (d.deprecated_uid as i32 == vst3_hash(&plugin.class_id)
                || d.unique_id as i32 == vst3_normalised_hash(&plugin.class_id))
        {
            return Some(ForeignMatch { description: d, reason: "same VST3 class ID" });
        }
        if plugin.format == ForeignPluginFormat::Vst2
            && plugin.vst2_id != 0
            && d.plugin_format_name == crate::vst2_format::FORMAT_NAME
            && d.unique_id == plugin.vst2_id
        {
            return Some(ForeignMatch { description: d, reason: "same VST2 ID" });
        }
        if plugin.format == ForeignPluginFormat::Clap
            && !plugin.clap_id.is_empty()
            && d.plugin_format_name == crate::clap_format::FORMAT_NAME
            && d.unique_id as i32 == crate::clap_format::id_hash(&plugin.clap_id)
        {
            return Some(ForeignMatch { description: d, reason: "same CLAP id" });
        }
    }

    // 2) File FL Studio uses for it on this PC, or the exact file saved in the project (not for Waves shells).
    let same_file = |path: &str| -> Option<&'a BridgeDescription> {
        if path.is_empty() || !is_absolute_path(path) {
            return None;
        }
        let target = normalise_path_for_compare(path);
        active
            .iter()
            .copied()
            .find(|d| {
                d.is_instrument == instrument
                    && is_absolute_path(&d.file_or_identifier)
                    && normalise_path_for_compare(&d.file_or_identifier) == target
            })
    };
    if !shell {
        if let Some(db_path) = fl_db_path {
            if let Some(d) = same_file(db_path) {
                return Some(ForeignMatch { description: d, reason: "FL Studio's plugin database" });
            }
        }
        if let Some(d) = same_file(&plugin.path) {
            return Some(ForeignMatch { description: d, reason: "same file as in the project" });
        }
    }

    // 3) Fallback: same name (plugin or file), same role.
    if name.is_empty() && file_name.is_empty() {
        return None;
    }
    let same_format = match plugin.format {
        ForeignPluginFormat::Vst3 => "VST3",
        ForeignPluginFormat::Clap => crate::clap_format::FORMAT_NAME,
        ForeignPluginFormat::Vst2 => crate::vst2_format::FORMAT_NAME,
        _ => "",
    };
    let mut by_name: Option<&'a BridgeDescription> = None;
    for &d in &active {
        if d.is_instrument != instrument {
            continue;
        }
        let candidate = plain_name(&d.name);
        let candidate_file = plain_name(path_file_stem(&d.file_or_identifier.replace('\\', "/")));
        if shell {
            if !name.is_empty() && (candidate == format!("{name}stereo") || candidate == name) {
                return Some(ForeignMatch { description: d, reason: "same Waves plugin" });
            }
            if !name.is_empty() && candidate == format!("{name}mono") && by_name.is_none() {
                by_name = Some(d);
            }
            continue;
        }
        if (!name.is_empty() && (candidate == name || candidate_file == name))
            || (!file_name.is_empty() && (candidate == file_name || candidate_file == file_name))
        {
            if d.plugin_format_name == same_format {
                return Some(ForeignMatch { description: d, reason: "same name" });
            }
            if by_name.is_none() {
                by_name = Some(d);
            }
        }
    }
    by_name.map(|d| ForeignMatch { description: d, reason: "same name, other format" })
}

/// Converts FL's CLAP wrapper state (`u32 0 + clap_plugin_state.save` bytes) into base64 JUCE state.
pub fn clap_state_from_fl_wrapper(fl_state: &[u8]) -> String {
    if fl_state.len() > 4 {
        lynx_bridge::base64::encode(&fl_state[4..])
    } else {
        String::new()
    }
}

/// Wraps base64 JUCE CLAP state into FL's CLAP wrapper state (`u32 0 + raw bytes`).
pub fn clap_state_to_fl_wrapper(base64_state: &str) -> Vec<u8> {
    let Some(bytes) = lynx_bridge::base64::decode(base64_state) else {
        return Vec::new();
    };
    if bytes.is_empty() {
        return Vec::new();
    }
    let mut out = vec![0u8; 4];
    out.extend_from_slice(&bytes);
    out
}

// ---------------------------------------------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_crash_log_keeps_the_newest_sixteen_and_records_once() {
        let mut log = CrashLog::default();
        for i in 0..20u32 {
            log.record(PluginCrash { plugin: format!("p{i}"), code: i, on_load: false });
        }
        assert_eq!(log.count(), 20);
        let crashes = log.crashes();
        assert_eq!(crashes.len(), CRASH_SLOTS);
        assert_eq!(crashes.first().unwrap().plugin, "p4");
        assert_eq!(crashes.last().unwrap().plugin, "p19");

        let mut log = CrashLog::default();
        let crashed = AtomicBool::new(false);
        log.record_once(&crashed, "synth", 3);
        log.record_once(&crashed, "synth", 3);
        assert_eq!(log.count(), 1);
        assert_eq!(log.crashes()[0], PluginCrash { plugin: "synth".into(), code: 3, on_load: false });
    }

    #[test]
    fn modules_match_when_one_is_inside_the_other() {
        assert!(same_module("/a/b/plugin.vst3", "/a/b/plugin.vst3"));
        assert!(same_module("/a/b/plugin.vst3", "/a/b/plugin.vst3/Contents/x86_64-win/plugin.vst3"));
        assert!(same_module("/a/b/plugin.vst3/Contents/x86_64-win/plugin.vst3", "/a/b/plugin.vst3"));
        assert!(!same_module("/a/b/plugin.vst3", "/a/b/plugin.vst3other"));
        assert!(!same_module("", "/a/b"));
        assert!(!same_module("/a/b", "/c/d"));
    }

    #[test]
    fn vst3_hashes_and_names() {
        let tuid = [
            0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f, 0x10,
        ];
        // Both are hash-31; the normalised one uses the FUID's 4 integers.
        assert_ne!(vst3_hash(&tuid), vst3_normalised_hash(&tuid));
        let mut value: u32 = 0;
        for &b in &tuid {
            value = value.wrapping_mul(31).wrapping_add((b as i8 as i32) as u32);
        }
        assert_eq!(vst3_hash(&tuid), value as i32);
        assert_eq!(plain_name("Acme Super-Synth 3!"), "acmesupersynth3");
        assert_eq!(bitness_key("VST3", 0x4c6e7846, "Synth"), "VST3|4c6e7846|Synth");
    }

    #[test]
    fn parameter_changes_are_deferred_and_epoch_tagged() {
        let changes = HostedParameterChanges::new(2);
        assert_eq!(changes.size(), 2);
        assert!(changes.contains(1) && !changes.contains(2) && !changes.contains(-1));
        assert_eq!(changes.latest(0), -1.0);
        changes.defer(0, 0.5);
        assert!(changes.take_pending());
        assert_eq!(changes.latest(0), 0.5);
        assert_eq!(changes.take(0), Some(0.5));
        assert_eq!(changes.take(0), None);

        changes.defer(1, 0.25);
        changes.begin_restore(); // the value was for the old state
        assert_eq!(changes.take(1), None);
        assert_eq!(changes.take(1), None);

        changes.observed(0, 0.75);
        assert_eq!(changes.latest(0), 0.75);
        changes.defer(0, 0.1);
        changes.clear(0);
        assert_eq!(changes.latest(0), 0.75);

        assert!(!changes.held());
        changes.hold(true);
        assert!(changes.held());
        changes.hold(false);
        assert!(!changes.held());
    }

    #[test]
    fn timed_parameters_keep_their_sample_offsets() {
        assert!(TimedParameterQueue::supports("CLAP", false));
        assert!(TimedParameterQueue::supports("VST3", false));
        assert!(!TimedParameterQueue::supports("VST3", true));
        assert!(!TimedParameterQueue::supports("VST", false));

        let mut queue = TimedParameterQueue::new();
        queue.add(3, 0.5, 100, 7);
        queue.add(4, 0.25, 110, 7);
        queue.add(5, 0.75, 300, 7);
        assert_eq!(queue.take_range(100, 64, 7), vec![(3, 0, 0.5), (4, 10, 0.25)]);
        assert_eq!(queue.take_range(100, 64, 8), Vec::new());
        // A new chunk drops what is left of the last one.
        queue.add(6, 1.0, 5, 8);
        assert_eq!(queue.take_range(0, 10, 8), vec![(6, 5, 1.0)]);
        // Reading does not consume: the entries stay until the next chunk.
        assert_eq!(queue.take_range(0, 10, 8), vec![(6, 5, 1.0)]);
    }

    #[test]
    fn the_scan_decision_follows_the_child_watch() {
        let mut watch = ChildWatch::new(30_000, 30_000, 300_000);
        watch.set_classes(4);
        watch.report(1_000, lynx_plugin_d::scan_policy::ChildActivity { cpu_ms: 900, ..Default::default() });

        // The child ended cleanly with a description.
        assert_eq!(scan_decision(true, false, false, 0, true, &watch, 2_000, true), ScanDecision { accepted: true, retry: false, failure: None });
        // A cancelled scan is retried, not blamed on the plugin.
        assert_eq!(scan_decision(true, true, true, 0, false, &watch, 2_000, true), ScanDecision { accepted: false, retry: true, failure: None });
        // Killed at the limit, but the description was complete: kept, and the log says why.
        let kept = scan_decision(true, false, true, 0, true, &watch, 40_000, true);
        assert!(kept.accepted);
        assert_eq!(kept.failure.as_deref(), Some("result kept, child killed after it"));
        // Killed with nothing: a timeout, explained by the watch.
        let timed_out = scan_decision(true, false, true, 0, false, &watch, 40_000, true);
        assert!(!timed_out.accepted);
        assert!(timed_out.failure.unwrap().starts_with("timeout while describing"));
        let no_count = scan_decision(true, false, true, 0, false, &watch, 40_000, false);
        assert!(no_count.failure.unwrap().starts_with("timeout before the class count"));
        // A non-zero exit, and a "clean" exit with no answer.
        assert_eq!(scan_decision(true, false, false, 3, false, &watch, 2_000, true).failure.as_deref(), Some("exit code 3"));
        let no_answer = scan_decision(true, false, false, 0, false, &watch, 2_000, true);
        assert!(!no_answer.accepted);
        assert_eq!(no_answer.failure.as_deref(), Some("ended without an answer"));
        // It never started.
        assert!(!scan_decision(false, false, false, 0, false, &watch, 0, false).accepted);
        assert_eq!(scan_timeout_ms(4), 36_000);
        assert_eq!(scan_failure_format("/x/y.vst3"), "VST3");
    }

    #[test]
    fn suggested_folders_are_standard_then_existing_fl_folders() {
        // PluginHost::suggestedFolders: the standard folders unconditionally (even before they
        // exist), FL's VST folders where they are directories, then the database's absolute
        // folders where they are directories — each once.
        let standard: Vec<String> = ["/usr/lib/vst3", "/usr/lib/vst3", "/missing/standard"].iter().map(|s| s.to_string()).collect();
        let fl_vst: Vec<String> = ["/fl/VstPlugins", "/fl/original", "/usr/lib/vst3"].iter().map(|s| s.to_string()).collect();
        let fl_db: Vec<String> = ["relative/db-folder", "/db/exists", "/db/missing", "C:\\db\\win"].iter().map(|s| s.to_string()).collect();
        let found = suggested_folders(&standard, &fl_vst, &fl_db, |p| p != "/missing/standard" && p != "/fl/original" && p != "/db/missing");
        assert_eq!(
            found,
            vec!["/usr/lib/vst3".to_string(), "/missing/standard".to_string(), "/fl/VstPlugins".to_string(), "/db/exists".to_string(), "C:\\db\\win".to_string()]
        );
        // Nothing anywhere: the standard folders still lead, once each.
        let only = suggested_folders(&standard, &[], &[], |_| false);
        assert_eq!(only, vec!["/usr/lib/vst3".to_string(), "/missing/standard".to_string()]);
        assert!(suggested_folders(&[], &[], &[], |_| true).is_empty());
    }

    #[test]
    fn scan_candidates_are_hosted_absolute_existing_unique_and_capped() {
        assert!(hosted_plugin_file("/p/a.VST3"));
        assert!(hosted_plugin_file("/p/a.component"));
        assert!(!hosted_plugin_file("/p/a.txt"));
        let candidates: Vec<String> =
            ["C:/p/a.dll", "C:/p/A.DLL", "p/relative.dll", "C:/p/b.vst3", "C:/p/c.txt", "C:/p/gone.clap"]
                .iter()
                .map(|s| s.to_string())
                .collect();
        let blacklisted = vec!["C:\\p\\b.vst3".to_string()];
        let worth = scan_files_worth_loading(&candidates, true, |p| p != "C:\\p\\gone.clap", &blacklisted);
        assert_eq!(worth, vec!["C:\\p\\a.dll"]);
        // On Linux the path keeps its slashes; the cap keeps the first 32.
        let many: Vec<String> = (0..40).map(|i| format!("/p/{i}.dll")).collect();
        let mut linux = many.clone();
        linux.insert(0, "/p/x.clap".into());
        let kept = scan_files_worth_loading(&linux, false, |_| true, &[]);
        assert_eq!(kept.len(), 32);
        assert_eq!(kept[0], "/p/x.clap");
        assert_eq!(kept[1], "/p/0.dll");
    }

    #[test]
    fn scan_files_for_the_projects_plugins_follow_the_database_and_folders() {
        let mut wanted = ForeignPlugin::default();
        wanted.name = "Serum".into();
        wanted.path = "/vst3/Serum.vst3".into();
        let mut listed = ForeignPlugin::default();
        listed.name = "Vital".into();
        listed.path = "/clap/Vital.clap".into();
        let uses = [ScanUse { plugin: &wanted, instrument: true }, ScanUse { plugin: &listed, instrument: true }];
        let folders = vec!["/vst3/Serum.vst3".to_string(), "/vst3/Other.vst3".to_string(), "/vst3/serum-old.vst3".to_string()];
        let exists = |p: &str| p != "/vst3/serum-old.vst3";

        let files = files_to_scan_for(
            &uses,
            |p, _| p.name == "Vital", // already in the plugin list
            |p, _| (p.name == "Serum").then(|| "/db/Serum.vst3".to_string()),
            &folders,
            |file, _, entry| file.to_ascii_lowercase().contains("serum") || entry == Some(file),
            exists,
            &[],
        );
        // the project's file, the database's, then the folder listings (once each, the missing one dropped)
        assert_eq!(files, vec!["/vst3/Serum.vst3", "/db/Serum.vst3"]);

        // a blacklisted candidate is dropped
        let files = files_to_scan_for(&uses, |p, _| p.name == "Vital", |_, _| None, &folders, |_, _, _| false, exists, &["/vst3/Serum.vst3".to_string()]);
        assert!(files.is_empty());

        // every use is already listed: nothing is looked at
        let files = files_to_scan_for(
            &uses,
            |_, _| true,
            |_, _| panic!("no database lookup for a listed plugin"),
            &folders,
            |_, _, _| panic!("no folder listing for a listed plugin"),
            |_| panic!("no file check"),
            &[],
        );
        assert!(files.is_empty());
    }

    #[test]
    fn empty_scans_are_keyed_by_date_and_bitness() {
        let mut lines = Vec::new();
        remember_empty_scan(&mut lines, "/p/a.dll", 100, false);
        assert!(empty_scan_is_current(&lines, "/p/a.dll", 100, false));
        assert!(!empty_scan_is_current(&lines, "/p/a.dll", 101, false));
        // A 32-bit module only counts when the 32-bit bridge described it.
        remember_empty_scan(&mut lines, "/p/old.dll", 200, true);
        assert!(empty_scan_is_current(&lines, "/p/old.dll", 200, true));
        assert!(!empty_scan_is_current(&lines, "/p/old.dll", 200, false));
        // Re-remembering replaces the old line.
        remember_empty_scan(&mut lines, "/p/a.dll", 300, false);
        assert_eq!(lines.iter().filter(|l| empty_scan_file(l) == "/p/a.dll").count(), 1);
        assert!(empty_scan_is_current(&lines, "/p/a.dll", 300, false));
        forget_file_from_empty_scan(&mut lines, "/p/a.dll");
        assert!(!empty_scan_is_current(&lines, "/p/a.dll", 300, false));
        assert_eq!(empty_scan_file("100|/p/a.dll|bridge32"), "/p/a.dll");
    }

    #[test]
    fn blacklist_scan_and_lv2_stamp_decisions() {
        // The blacklist retry happens below 3 and is recorded as 3.
        assert!(should_retry_blacklisted(0));
        assert!(should_retry_blacklisted(2));
        assert!(!should_retry_blacklisted(3));
        assert!(!should_retry_blacklisted(4));
        assert_eq!(blacklist_retry_text(), "3\n");

        // A file is scanned only when every condition holds.
        assert!(needs_scan(true, true, false, false, false));
        assert!(!needs_scan(false, true, false, false, false));
        assert!(!needs_scan(true, false, false, false, false));
        assert!(!needs_scan(true, true, true, false, false));
        assert!(!needs_scan(true, true, false, true, false));
        assert!(!needs_scan(true, true, false, false, true));

        // The LV2 stamp carries the listed count.
        assert_eq!(lv2_scan_stamp("bundles", 2), "bundles2");
        assert!(lv2_scan_is_current("bundles2", "bundles", 2));
        assert!(!lv2_scan_is_current("bundles2", "bundles", 3));
        assert!(!lv2_scan_is_current("bundles1", "bundles", 2));
    }

    #[test]
    fn the_background_scan_publishes_start_progress_and_finish() {
        let mut scan = BackgroundScan::default();
        assert_eq!(scan.state(), ScanState::default());
        assert!(!scan.stopped());
        assert!(!scan.cancel()); // no background scan object yet

        assert!(scan.start());
        assert_eq!(scan.state(), ScanState { running: true, progress: 0.0, file: String::new(), found: 0, finished: 0 });
        // a second start is ignored while it runs
        assert!(!scan.start());
        assert!(!scan.start_of_files(&["/p/a.dll".to_string()]));

        // progress publishes the fraction and only the file's name (either separator)
        assert!(scan.progress(0.25, "/p/one.vst3"));
        assert_eq!(scan.state().progress, 0.25);
        assert_eq!(scan.state().file, "one.vst3");
        assert!(scan.progress(0.5, "C:\\p\\two.dll"));
        assert_eq!(scan.state().file, "two.dll");

        // the end publishes the count and keeps the finished counter
        scan.finish(7);
        assert_eq!(scan.state(), ScanState { running: false, progress: 1.0, file: String::new(), found: 7, finished: 1 });
        // a new scan resets the current state but not the counter
        assert!(scan.start());
        assert_eq!(scan.state(), ScanState { running: true, progress: 0.0, file: String::new(), found: 0, finished: 1 });
        scan.finish(0);
        assert_eq!(scan.state().finished, 2);
        assert_eq!(scan.state().found, 0);
    }

    #[test]
    fn a_targeted_scan_needs_files_and_a_cancel_stops_only_a_running_job() {
        let mut scan = BackgroundScan::default();
        assert!(!scan.start_of_files(&[]));
        assert!(!scan.state().running);
        assert!(scan.start_of_files(&["/p/a.dll".to_string()]));
        assert!(scan.state().running);

        assert!(scan.progress(0.1, "/p/a.dll"));
        assert!(scan.cancel());
        assert!(scan.stopped());
        // the progress callback sees the cancel and the loop stops
        assert!(!scan.progress(0.2, "/p/a.dll"));
        // the thread still ends normally, and the job stays until the next start
        scan.finish(2);
        assert!(!scan.state().running);
        assert_eq!(scan.state().found, 2);
        assert!(scan.cancel()); // the thread object is still there
        // a new start clears the cancel
        assert!(scan.start());
        assert!(!scan.stopped());
        assert!(scan.progress(0.0, "/p/b.dll"));
    }

    #[test]
    fn the_scan_saves_at_most_every_five_seconds_and_once_more_at_the_end() {
        let mut save = ScanSave::new(1000);
        assert!(!save.unsaved());
        assert!(!save.due(100_000)); // nothing changed
        assert!(!save.finish(false));
        assert!(save.finish(true)); // the caller asked to save an unchanged list

        save.scanned();
        assert!(save.unsaved());
        assert!(!save.due(6000)); // exactly 5 s: not yet (strictly more)
        assert!(save.due(6001));
        assert!(!save.unsaved());
        assert!(!save.due(7000)); // the clock restarted

        // several files in one window: one save
        save.scanned();
        save.scanned();
        assert!(save.due(11_002));
        assert!(!save.due(20_000));
        // the end saves what is left
        save.scanned();
        assert!(save.finish(false));
        assert!(!save.finish(false));
    }

    #[derive(Default)]
    struct FakeHost {
        list: ScanList,
        formats: std::collections::BTreeMap<String, String>,
        up_to_date: std::collections::BTreeSet<String>,
        directories: std::collections::BTreeSet<String>,
        empty_current: std::collections::BTreeSet<String>,
        remembered_empty: Vec<String>,
        scanned: Vec<String>,
        jsfx_scanned: Vec<String>,
        saves: i32,
        now: i64,
        step_ms: i64,
        stop: bool,
        stop_after_lv2: bool,
        lv2: bool,
        lv2_calls: i32,
        listed_calls: Vec<bool>,
        listed_files: Vec<String>,
        jsfx: Option<Vec<String>>,
        misses_forgotten: i32,
        log: Vec<String>,
    }

    impl ScanHost for FakeHost {
        fn known(&mut self) -> &mut ScanList {
            &mut self.list
        }
        fn format_for(&mut self, file: &str) -> Option<String> {
            self.formats.get(file).cloned()
        }
        fn listing_up_to_date(&mut self, _format: &str, file: &str) -> bool {
            self.up_to_date.contains(file)
        }
        fn is_directory(&mut self, file: &str) -> bool {
            self.directories.contains(file)
        }
        fn scan_one(&mut self, format: &str, file: &str) -> bool {
            self.log.push(format!("one:{file}"));
            self.scanned.push(file.to_string());
            self.list.types.push(ListedPlugin { format_name: format.into(), file_or_identifier: file.into(), needs_rescanning: false });
            self.now += self.step_ms;
            true
        }
        fn scan_jsfx(&mut self, file: &str) -> usize {
            self.log.push(format!("jsfx:{file}"));
            self.jsfx_scanned.push(file.to_string());
            self.list.types.push(ListedPlugin { format_name: crate::jsfx::FORMAT_NAME.into(), file_or_identifier: file.into(), needs_rescanning: false });
            self.now += self.step_ms;
            1
        }
        fn empty_scan_current(&mut self, file: &str) -> bool {
            self.empty_current.contains(file)
        }
        fn remember_empty_scan(&mut self, file: &str) {
            self.remembered_empty.push(file.to_string());
        }
        fn save(&mut self) {
            self.saves += 1;
            self.log.push("save".into());
        }
        fn now_ms(&mut self) -> i64 {
            self.now
        }
        fn describe_lv2(&mut self, _progress: &mut dyn FnMut(f32, &str) -> bool) -> bool {
            self.lv2_calls += 1;
            self.log.push("lv2".into());
            if self.stop_after_lv2 {
                self.stop = true;
            }
            self.lv2
        }
        fn list_plugin_files(&mut self, with_lv2: bool) -> Vec<String> {
            self.listed_calls.push(with_lv2);
            self.log.push("files".into());
            self.listed_files.clone()
        }
        fn jsfx_files(&mut self) -> Option<Vec<String>> {
            self.jsfx.clone()
        }
        fn forget_misses(&mut self) {
            self.misses_forgotten += 1;
            self.log.push("misses".into());
        }
        fn stop(&self) -> bool {
            self.stop
        }
        fn set_stop(&mut self, stop: bool) {
            self.stop = stop;
        }
    }

    fn paths(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn scan_files_skips_blacklisted_up_to_date_listed_inside_and_empty() {
        let mut host = FakeHost::default();
        for file in ["/p/bad.dll", "/p/up.vst3", "/p/bundle.vst3", "/p/empty.clap", "/p/new.vst3"] {
            host.formats.insert(file.into(), "VST3".into());
        }
        host.list.blacklisted.push("/p/bad.dll".into());
        host.up_to_date.insert("/p/up.vst3".into());
        host.directories.insert("/p/bundle.vst3".into());
        host.list.types.push(ListedPlugin {
            format_name: "VST3".into(),
            file_or_identifier: "/p/bundle.vst3/Contents/x.vst3".into(),
            needs_rescanning: false,
        });
        host.empty_current.insert("/p/empty.clap".into());

        let files = paths(&["/p/bad.dll", "/p/up.vst3", "/p/bundle.vst3", "/p/empty.clap", "/p/new.vst3"]);
        let added = scan_files(&mut host, &files, false, &mut |_, _| true);
        assert_eq!(host.scanned, vec!["/p/new.vst3"]);
        assert_eq!(added, 1);
        assert_eq!(host.list.count(), 2);
        assert_eq!(host.saves, 1); // the new plugin, at the end of the scan

        // a listed plugin inside the bundle that needs rescanning makes the bundle scan again
        host.list.types[0].needs_rescanning = true;
        host.scanned.clear();
        scan_files(&mut host, &paths(&["/p/bundle.vst3"]), false, &mut |_, _| true);
        assert_eq!(host.scanned, vec!["/p/bundle.vst3"]);
    }

    #[test]
    fn scan_files_saves_every_five_seconds_and_at_the_end() {
        let mut host = FakeHost::default();
        host.now = 1000;
        host.step_ms = 3000;
        for i in 0..3 {
            host.formats.insert(format!("/p/{i}.dll"), "VST".into());
        }
        let files = paths(&["/p/0.dll", "/p/1.dll", "/p/2.dll"]);
        scan_files(&mut host, &files, false, &mut |_, _| true);
        // after the second file 6 s passed (a save); the third is saved at the end
        assert_eq!(host.saves, 2);
        // an unchanged list is saved only when asked to
        host.saves = 0;
        scan_files(&mut host, &[], true, &mut |_, _| true);
        assert_eq!(host.saves, 1);
    }

    #[test]
    fn scan_runs_lv2_then_files_then_forgets_misses() {
        let mut host = FakeHost::default();
        host.lv2 = true;
        host.listed_files = paths(&["/p/a.dll"]);
        host.formats.insert("/p/a.dll".into(), "VST".into());
        scan(&mut host, &mut |_, _| true);
        assert_eq!(host.log, vec!["lv2", "files", "one:/p/a.dll", "save", "misses"]);
        assert_eq!(host.listed_calls, vec![false]); // LV2 already described

        // a scan stopped after the LV2 batch lists nothing and keeps the miss memory
        host.log.clear();
        host.stop_after_lv2 = true;
        scan(&mut host, &mut |_, _| true);
        assert_eq!(host.log, vec!["lv2"]);

        // no LV2 batch: the file listing includes LV2
        host.log.clear();
        host.stop_after_lv2 = false;
        host.lv2 = false;
        host.listed_files.clear();
        scan(&mut host, &mut |_, _| true);
        assert_eq!(host.listed_calls.last(), Some(&true));
        assert_eq!(host.misses_forgotten, 2);
    }

    #[test]
    fn scan_jsfx_drops_gone_scripts_and_saves_when_nothing_new() {
        let mut host = FakeHost::default();
        host.list.types = vec![
            ListedPlugin { format_name: "JSFX".into(), file_or_identifier: "/p/a.jsfx".into(), needs_rescanning: false },
            ListedPlugin { format_name: "JSFX".into(), file_or_identifier: "/p/gone.jsfx".into(), needs_rescanning: false },
            ListedPlugin { format_name: "VST3".into(), file_or_identifier: "/p/b.vst3".into(), needs_rescanning: false },
        ];
        host.jsfx = Some(paths(&["/p/a.jsfx"]));
        host.up_to_date.insert("/p/a.jsfx".into());
        assert_eq!(scan_jsfx(&mut host), 0);
        assert!(host.list.types.iter().all(|t| t.file_or_identifier != "/p/gone.jsfx"));
        assert_eq!(host.list.types.len(), 2);
        assert_eq!(host.saves, 1); // something removed, nothing new

        // a new script is scanned; its own save comes from the file scan
        host.saves = 0;
        host.jsfx = Some(paths(&["/p/a.jsfx", "/p/new.jsfx"]));
        host.formats.insert("/p/new.jsfx".into(), crate::jsfx::FORMAT_NAME.into());
        assert_eq!(scan_jsfx(&mut host), 1);
        assert_eq!(host.jsfx_scanned, vec!["/p/new.jsfx"]);
        assert_eq!(host.saves, 1);

        // no JSFX format: nothing happens
        host.jsfx = None;
        host.saves = 0;
        assert_eq!(scan_jsfx(&mut host), 0);
        assert_eq!(host.saves, 0);
    }

    #[test]
    fn forgetting_a_file_drops_its_plugins_marks_and_empty_scan() {
        let types = vec![
            ListedPlugin { format_name: "VST3".into(), file_or_identifier: "/p/bundle.vst3".into(), needs_rescanning: false },
            ListedPlugin { format_name: "VST3".into(), file_or_identifier: "/p/bundle.vst3/Contents/x.vst3".into(), needs_rescanning: false },
            ListedPlugin { format_name: "VST".into(), file_or_identifier: "/p/other.dll".into(), needs_rescanning: false },
        ];
        let blacklisted = paths(&["/p/bundle.vst3", "/p/other.dll"]);
        let empty = paths(&["100|/p/bundle.vst3", "200|/p/bundle.vst3|bridge32", "300|/p/other.dll"]);
        let plan = forget_file("/p/bundle.vst3", true, &types, &blacklisted, &empty);
        assert_eq!(plan.types.len(), 1);
        assert_eq!(plan.types[0].file_or_identifier, "/p/other.dll");
        assert_eq!(plan.blacklisted, vec!["/p/other.dll"]);
        assert_eq!(plan.empty_scan_lines, vec!["300|/p/other.dll"]);
        assert!(!plan.delete_lv2_stamp);
        // an LV2 URI is not an absolute path: the stamp goes
        assert!(forget_file("http://lv2/x", false, &[], &[], &[]).delete_lv2_stamp);
    }

    #[test]
    fn forgetting_all_clears_the_list_and_names_the_files() {
        let mut list = ScanList { types: vec![ListedPlugin::default()], blacklisted: paths(&["/p/x"]) };
        let plan = forget_all(&mut list);
        assert_eq!(list, ScanList::default());
        assert!(plan.delete_empty_scan);
        assert!(plan.delete_lv2_stamp);
        assert!(plan.forget_misses);
    }

    #[test]
    fn listed_plugins_inside_a_bundle_are_recognised() {
        let entry = |format: &str, file: &str, needs: bool| ListedPlugin {
            format_name: format.into(),
            file_or_identifier: file.into(),
            needs_rescanning: needs,
        };
        let child = entry("VST3", "/p/bundle.vst3/Contents/x.vst3", false);
        assert!(listed_inside("VST3", "/p/bundle.vst3", true, std::slice::from_ref(&child)));
        assert!(!listed_inside("VST3", "/p/bundle.vst3", false, std::slice::from_ref(&child)));
        assert!(!listed_inside("VST3", "p/bundle.vst3", true, std::slice::from_ref(&child)));
        assert!(!listed_inside("CLAP", "/p/bundle.vst3", true, std::slice::from_ref(&child)));
        assert!(!listed_inside("VST3", "/p/bundle.vst3", true, &[]));
        // A sibling is not inside, a relative listed file is ignored, and one needing a rescan clears it.
        assert!(!listed_inside("VST3", "/p/bundle.vst3", true, &[entry("VST3", "/p/bundle2/x.vst3", false)]));
        assert!(!listed_inside("VST3", "/p/bundle.vst3", true, &[entry("VST3", "p/bundle.vst3/x.vst3", false)]));
        assert!(!listed_inside("VST3", "/p/bundle.vst3", true, &[child.clone(), entry("VST3", "/p/bundle.vst3/y.vst3", true)]));

        assert!(is_child_path("/a/b", "/", false));
        assert!(is_child_path("/a/b", "/a", false));
        assert!(!is_child_path("/ab", "/a", false));
        assert!(!is_child_path("/a", "/a", false));
        assert!(is_child_path("C:\\A\\b.dll", "c:\\a", true));
        assert!(!is_child_path("C:\\A\\b.dll", "c:\\a", false));

        assert!(same_module_file("/p/a.dll", "/p/a.dll", false));
        assert!(same_module_file("/p/bundle/x.vst3", "/p/bundle", true));
        assert!(!same_module_file("/p/bundle/x.vst3", "/p/bundle", false));
        assert!(!same_module_file("bundle/x.vst3", "/p/bundle", true));
    }

    #[test]
    fn miss_memory_remembers_for_seven_days() {
        let use_ = PluginUse {
            plugin: ForeignPlugin { format: ForeignPluginFormat::Vst3, name: "Synth".into(), path: "/p/synth.vst3".into(), vst2_id: 7, class_id: [1, 2, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], has_class_id: true, clap_id: "com.x".into(), ..ForeignPlugin::default() },
            instrument: true,
            waves_name: "Sub".into(),
        };
        let key = miss_key(&use_);
        assert!(key.starts_with("2:i:Synth:/p/synth.vst3:7:"));
        assert!(key.ends_with(":com.x:Sub"));
        let now = 1_000_000_000i64;
        let mut lines = Vec::new();
        assert!(!recently_missed(&lines, &key, now));
        remember_misses(&mut lines, std::slice::from_ref(&key), now);
        assert!(recently_missed(&lines, &key, now + 1000));
        assert!(!recently_missed(&lines, &key, now + MISS_MEMORY_MS));
        remember_misses(&mut lines, std::slice::from_ref(&key), now + 2000);
        assert_eq!(lines.len(), 1); // replaced
        // A line with a future date is not trusted.
        assert!(!recently_missed(&[format!("{}|{key}", now + 5000)], &key, now));
        // Newlines in a name cannot split a line.
        let mut odd = use_.clone();
        odd.plugin.name = "a\nb".into();
        assert!(!miss_key(&odd).contains('\n'));
    }

    #[test]
    fn a_plugin_finds_its_other_bitness_build() {
        let plugins = vec![
            KnownPlugin { format_name: "VST3".into(), unique_id: 7, name: "Synth".into(), file_or_identifier: "/p/x64/synth.vst3".into() },
            KnownPlugin { format_name: "VST3".into(), unique_id: 7, name: "Synth".into(), file_or_identifier: "/p/x86/synth.vst3".into() },
            KnownPlugin { format_name: "VST3".into(), unique_id: 8, name: "Other".into(), file_or_identifier: "/p/other.vst3".into() },
        ];
        let is32 = |p: &KnownPlugin| p.file_or_identifier.contains("x86");
        let found = other_build(&plugins, &plugins[0], is32).unwrap();
        assert_eq!(found.file_or_identifier, "/p/x86/synth.vst3");
        assert!(other_build(&plugins, &plugins[2], is32).is_none());
    }

    #[test]
    fn the_plugin_list_round_trips_through_its_xml() {
        let list = vec![
            KnownPlugin { format_name: "VST".into(), unique_id: 0x1234, name: "Verb".into(), file_or_identifier: "/p/verb.dll".into() },
            KnownPlugin { format_name: "CLAP".into(), unique_id: -2, name: "Synth".into(), file_or_identifier: "/p/synth.clap".into() },
        ];
        let xml = plugin_list_xml(&list);
        assert!(xml.starts_with("<PLUGINS"));
        assert_eq!(parse_plugin_list_xml(&xml), Some(list));
        assert_eq!(parse_plugin_list_xml("<OTHER/>"), None);
        // A child that is not a PLUGIN is skipped; attributes the list does not keep are ignored.
        let mixed = "<PLUGINS><NOTPLUGIN/><PLUGIN name=\"A\" format=\"VST\" uniqueId=\"7\" file=\"/p/a.dll\" numInputs=\"2\"/></PLUGINS>";
        assert_eq!(
            parse_plugin_list_xml(mixed),
            Some(vec![KnownPlugin { format_name: "VST".into(), unique_id: 7, name: "A".into(), file_or_identifier: "/p/a.dll".into() }])
        );
    }

    /// A scripted scan child and its files, shared: each wait advances the clock and plays the next
    /// step the test scripted (write the class count / activity / answer, then end).
    #[derive(Default)]
    struct FakeFiles {
        map: std::rc::Rc<std::cell::RefCell<std::collections::BTreeMap<String, String>>>,
    }
    impl ScanFiles for FakeFiles {
        fn exists(&self, path: &str) -> bool {
            self.map.borrow().contains_key(path)
        }
        fn read(&self, path: &str) -> Option<String> {
            self.map.borrow().get(path).cloned()
        }
        fn write(&mut self, path: &str, text: &str) {
            self.map.borrow_mut().insert(path.to_string(), text.to_string());
        }
        fn remove(&mut self, path: &str) {
            self.map.borrow_mut().remove(path);
        }
    }
    struct FakeScan {
        files: std::rc::Rc<std::cell::RefCell<std::collections::BTreeMap<String, String>>>,
        steps: std::collections::VecDeque<Box<dyn FnOnce(&mut std::collections::BTreeMap<String, String>)>>,
        elapsed: i64,
        running: bool,
        exit: i32,
        spec: Option<ScanSpec>,
        killed: bool,
        start_ok: bool,
    }
    impl FakeScan {
        fn new(files: &FakeFiles) -> Self {
            Self { files: files.map.clone(), steps: Default::default(), elapsed: 0, running: false, exit: 0, spec: None, killed: false, start_ok: true }
        }
        fn step<F: FnOnce(&mut std::collections::BTreeMap<String, String>) + 'static>(&mut self, f: F) {
            self.steps.push_back(Box::new(f));
        }
    }
    impl ScanProcess for FakeScan {
        fn start(&mut self, spec: &ScanSpec) -> bool {
            self.spec = Some(spec.clone());
            self.running = self.start_ok;
            self.start_ok
        }
        fn is_running(&self) -> bool {
            self.running
        }
        fn wait(&mut self, timeout_ms: i32) {
            self.elapsed += timeout_ms as i64;
            if let Some(step) = self.steps.pop_front() {
                step(&mut self.files.borrow_mut());
            } else if self.running {
                // out of scripted steps: the child ends (its answer, if any, is already written)
                self.running = false;
            }
        }
        fn exit_code(&self) -> i32 {
            self.exit
        }
        fn kill(&mut self) {
            self.killed = true;
            self.running = false;
        }
        fn elapsed_ms(&self) -> i64 {
            self.elapsed
        }
    }

    fn scan_xml(name: &str) -> String {
        lynx_bridge::plugin::scan_result_xml(&[BridgeDescription {
            name: name.into(),
            descriptive_name: name.into(),
            plugin_format_name: "VST3".into(),
            file_or_identifier: "/p/synth.vst3".into(),
            unique_id: 7,
            ..BridgeDescription::default()
        }])
    }

    #[test]
    fn a_scan_spawns_waits_parses_and_persists() {
        let mut files = FakeFiles::default();
        let mut child = FakeScan::new(&files);
        child.step(|m| {
            m.insert("/t/result.classes".into(), "4".into());
        });
        child.step(|m| {
            m.insert("/t/result.alive".into(), "900 0 0 0".into());
            m.insert("/t/result.xml".into(), scan_xml("Synth"));
        });
        let limits = ScanLimits { base_ms: 1000, stall_ms: 1000, cap_ms: 5000 };
        let outcome = scan_one(&mut child, &mut files, "VST3", "/p/synth.vst3", "/t/result.xml", false, "/exe/lynx", None, limits, &|| true);
        assert!(outcome.accepted && outcome.spawned);
        assert_eq!(outcome.added.len(), 1);
        assert_eq!(outcome.added[0].name, "Synth");
        assert!(!outcome.empty && !outcome.blacklist && outcome.failure.is_none());
        // the spawn is the C++ command line, and the temp files are cleaned up
        assert_eq!(child.spec.unwrap().args(), vec!["/exe/lynx", "--scan-one", "VST3", "/p/synth.vst3", "/t/result.xml"]);
        assert!(files.map.borrow().is_empty());
    }

    #[test]
    fn an_empty_scan_is_remembered_and_a_hung_child_is_blacklisted() {
        let mut files = FakeFiles::default();
        let mut child = FakeScan::new(&files);
        child.step(|m| {
            m.insert("/t/result.xml".into(), lynx_bridge::plugin::scan_result_xml(&[]));
        });
        let outcome = scan_one(&mut child, &mut files, "VST3", "/p/empty.vst3", "/t/result.xml", false, "/exe/lynx", None, ScanLimits::default(), &|| true);
        assert!(outcome.accepted && outcome.empty && outcome.added.is_empty());
        let mut lines = Vec::new();
        if outcome.empty {
            remember_empty_scan(&mut lines, "/p/empty.vst3", 100, false);
        }
        assert!(empty_scan_is_current(&lines, "/p/empty.vst3", 100, false));

        // a child that never answers is killed at the limit and blacklisted, with a failure line
        let mut files = FakeFiles::default();
        let mut child = FakeScan::new(&files);
        child.steps = (0..50).map(|_| Box::new(|_: &mut std::collections::BTreeMap<String, String>| {}) as Box<dyn FnOnce(&mut std::collections::BTreeMap<String, String>)>).collect();
        let limits = ScanLimits { base_ms: 1000, stall_ms: 1000, cap_ms: 5000 };
        let outcome = scan_one(&mut child, &mut files, "VST3", "/p/hung.vst3", "/t/result.xml", false, "/exe/lynx", None, limits, &|| true);
        assert!(!outcome.accepted && outcome.blacklist && child.killed);
        assert!(outcome.failure.as_deref().unwrap().starts_with("timeout before the class count"));
        assert!(outcome.failure_line.unwrap().contains("/p/hung.vst3"));
    }

    #[test]
    fn a_cancelled_or_bridged_scan_follows_the_child_rules() {
        // cancelled: killed, retried next time, not blacklisted, files cleaned
        let mut files = FakeFiles::default();
        let mut child = FakeScan::new(&files);
        child.steps = (0..50).map(|_| Box::new(|_: &mut std::collections::BTreeMap<String, String>| {}) as Box<dyn FnOnce(&mut std::collections::BTreeMap<String, String>)>).collect();
        let outcome = scan_one(&mut child, &mut files, "VST3", "/p/x.vst3", "/t/result.xml", false, "/exe/lynx", None, ScanLimits::default(), &|| false);
        assert!(outcome.retry && !outcome.accepted && !outcome.blacklist && child.killed);

        // a 32-bit module without the bridge is skipped without spawning
        let mut files = FakeFiles::default();
        let mut child = FakeScan::new(&files);
        let outcome = scan_one(&mut child, &mut files, "VST", "/p/old.dll", "/t/result.xml", true, "/exe/lynx", None, ScanLimits::default(), &|| true);
        assert!(!outcome.spawned && !outcome.blacklist && child.spec.is_none());
        // with the bridge present it spawns the bridge
        files.map.borrow_mut().insert("/exe/bridge32".into(), String::new());
        child.step(|m| {
            m.insert("/t/result.xml".into(), scan_xml("Old"));
        });
        let outcome = scan_one(&mut child, &mut files, "VST", "/p/old.dll", "/t/result.xml", true, "/exe/lynx", Some("/exe/bridge32"), ScanLimits::default(), &|| true);
        assert!(outcome.accepted);
        assert_eq!(child.spec.unwrap().executable, "/exe/bridge32");

        // a non-zero exit with a complete answer is kept (only the shutdown crashed)
        let mut files = FakeFiles::default();
        let mut child = FakeScan::new(&files);
        child.exit = 3;
        child.step(|m| {
            m.insert("/t/result.xml".into(), scan_xml("Kept"));
        });
        let outcome = scan_one(&mut child, &mut files, "VST3", "/p/y.vst3", "/t/result.xml", false, "/exe/lynx", None, ScanLimits::default(), &|| true);
        assert!(outcome.accepted);
        assert_eq!(outcome.failure.as_deref(), Some("exit code 3"));
    }

    #[test]
    fn the_child_side_writes_the_same_answer_the_parent_parses() {
        struct FakeFormat;
        impl lynx_bridge::plugin_host::PluginFormat for FakeFormat {
            fn name(&self) -> &str {
                "VST3"
            }
            fn find_all_types_for_file(&self, file: &str, found: &mut Vec<BridgeDescription>) {
                found.push(BridgeDescription { name: "Synth".into(), plugin_format_name: "VST3".into(), file_or_identifier: file.into(), unique_id: 7, ..BridgeDescription::default() });
            }
            fn create_plugin_instance(&self, _d: &BridgeDescription, _r: f64, _b: i32) -> Result<Box<dyn lynx_bridge::plugin_host::AudioPluginInstance>, String> {
                Err("unused".into())
            }
        }
        let format = FakeFormat;
        let xml = scan_child_xml(&[&format], "VST3", "/p/synth.vst3");
        assert!(scan_result_complete(&xml));
        let parsed = parse_scan_result(&xml).unwrap();
        assert_eq!(parsed[0].name, "Synth");
        assert_eq!(scan_child_xml(&[&format], "CLAP", "/p/synth.vst3"), lynx_bridge::plugin::scan_result_xml(&[]));
        assert_eq!(class_count_path("/t/result.xml"), "/t/result.classes");
        assert_eq!(activity_path("/t/result"), "/t/result.alive");
        assert_eq!(class_count_text(1), None);
        assert_eq!(class_count_text(4).as_deref(), Some("4"));
        let a = parse_activity("900 12 3 1");
        assert_eq!((a.cpu_ms, a.read_bytes, a.faults, a.windows), (900, 12, 3, 1));
        assert_eq!(format_activity(&a), "900 12 3 1");
        assert_eq!(parse_activity("junk").cpu_ms, 0);
    }

    #[test]
    fn fixed_blocks_follow_fl() {
        assert_eq!(fl_fixed_block_size(44100.0, 512, false), 88);
        assert_eq!(fl_fixed_block_size(48000.0, 512, false), 96);
        assert_eq!(fl_fixed_block_size(48000.0, 512, true), 512);
        assert_eq!(fl_fixed_block_size(48000.0, 4, false), 96);
        assert_eq!(fl_fixed_block_size(1000.0, 4, false), 16);
        let mut setting = FixedBlockSetting::default();
        assert_eq!(setting.plugin_block(false), 88);
        setting.set(1024, 48000.0);
        assert_eq!(setting.plugin_block(true), 1024);
        assert_eq!(setting.plugin_block(false), 96);
        setting.set(1, 0.0);
        assert_eq!(setting.plugin_block(true), 16);
    }

    #[test]
    fn global_fixed_block_tracks_device_and_clamps() {
        let g = GlobalFixedBlock::new();
        assert_eq!(g.samples(), 512);
        assert_eq!(g.rate(), 44100.0);
        assert_eq!(g.block(false), 88);
        g.set(1024, 48000.0);
        assert_eq!(g.block(true), 1024);
        assert_eq!(g.block(false), 96);
        g.set(1, 0.0); // clamps block, keeps the previous rate
        assert_eq!(g.samples(), 16);
        assert_eq!(g.block(true), 16);
        assert_eq!(g.rate(), 48000.0);
    }

    #[test]
    fn a_fixed_block_delays_its_input_by_one_block() {
        let mut fixed = FixedBlock::new(4, 1);
        assert_eq!(fixed.latency(), 4);
        let mut processed = Vec::new();
        let mut channel: Vec<f32> = (1..=4).map(|i| i as f32).collect();
        {
            let mut io = [channel.as_mut_slice()];
            fixed.run(&mut io, true, |block, _end| {
                processed.push(block.to_vec());
                for v in block.iter_mut() {
                    *v *= 2.0;
                }
            });
        }
        // The first block was only collected: the output is still silence.
        assert_eq!(channel, vec![0.0, 0.0, 0.0, 0.0]);
        assert_eq!(processed, vec![vec![1.0, 2.0, 3.0, 4.0]]);
        let mut next: Vec<f32> = (5..=8).map(|i| i as f32).collect();
        {
            let mut io = [next.as_mut_slice()];
            fixed.run(&mut io, true, |block, _end| {
                for v in block.iter_mut() {
                    *v *= 2.0;
                }
            });
        }
        // The first block's doubled input comes back.
        assert_eq!(next, vec![2.0, 4.0, 6.0, 8.0]);
    }

    #[test]
    fn a_fixed_block_instrument_mode_takes_no_input_and_plays_its_clicks_a_block_late() {
        // FixedBlockTests118's instrument case: no input, the processed block comes out one block later.
        let mut fixed = FixedBlock::new(32, 2);
        let mut l = vec![5.0f32; 100];
        let mut r = vec![5.0f32; 100];
        let mut calls = 0;
        let mut positions = Vec::new();
        for at in (0..100).step_by(10) {
            positions.push(fixed.position());
            let mut io = [&mut l[at..at + 10], &mut r[at..at + 10]];
            fixed.run(&mut io, false, |block, _end| {
                calls += 1;
                assert!(block.iter().all(|v| *v == 0.0)); // (no input for instruments)
                block[0] = 1.0; // (an instrument: one click at the start of each block)
            });
        }
        assert_eq!(calls, 3);
        assert_eq!(positions, vec![0, 10, 20, 30 % 32, 40 % 32, 50 % 32, 60 % 32, 70 % 32, 80 % 32, 90 % 32]);
        // The clicks come out one block later: samples 32, 64 and 96.
        assert_eq!((l[0], l[31], l[32], l[33], l[64], l[96]), (0.0, 0.0, 1.0, 0.0, 1.0, 1.0));
        assert!(r.iter().all(|v| *v == 0.0));
        fixed.clear();
        assert_eq!(fixed.position(), 0);
    }

    #[test]
    fn fixed_blocks_sequence_whole_blocks_in_order() {
        use crate::test_support::Rng;

        for seed in 0..32u64 {
            let mut rng = Rng::new(seed ^ 0xf1);
            let block = rng.range(1, 64) as usize;
            let channels = rng.range(1, 4) as usize;
            let total = rng.range(0, 500) as usize;
            let input: Vec<Vec<f32>> =
                (0..channels).map(|_| (0..total).map(|_| rng.range(-8, 8) as f32 / 8.0).collect()).collect();
            let mut fixed = FixedBlock::new(block as i32, channels as i32);
            assert_eq!(fixed.latency(), block);

            let mut ends = Vec::new(); // the absolute end of every processed block, in order
            let mut out: Vec<Vec<f32>> = vec![Vec::new(); channels];
            let mut fed = 0;
            while fed < total {
                let n = (rng.range(1, 120) as usize).min(total - fed);
                let mut chunk: Vec<Vec<f32>> = input.iter().map(|channel| channel[fed..fed + n].to_vec()).collect();
                {
                    let mut io: Vec<&mut [f32]> = chunk.iter_mut().map(Vec::as_mut_slice).collect();
                    let base = fed;
                    fixed.run(&mut io, true, |block_data, end| {
                        let index = ends.len();
                        ends.push(base + end as usize);
                        for v in block_data.iter_mut() {
                            *v += index as f32;
                        }
                    });
                }
                for (channel, samples) in chunk.iter().enumerate() {
                    out[channel].extend_from_slice(samples);
                }
                fed += n;
                assert_eq!(fixed.position(), fed % block, "seed {seed}: position is the block offset");
            }

            assert_eq!(ends.len(), total / block, "seed {seed}: only whole blocks are processed");
            for (index, end) in ends.iter().enumerate() {
                assert_eq!(*end, (index + 1) * block, "seed {seed}: blocks out of order");
            }
            for channel in 0..channels {
                for sample in 0..total {
                    let want = if sample < block {
                        0.0
                    } else {
                        let index = sample / block - 1;
                        input[channel][sample - block] + index as f32
                    };
                    assert_eq!(out[channel][sample], want, "seed {seed}: channel {channel} sample {sample}");
                }
            }
        }
    }

    #[test]
    fn build_for_selects_requested_bitness_when_both_exist() {
        let x64 = BridgeDescription {
            name: "Synth".into(),
            plugin_format_name: "VST".into(),
            file_or_identifier: "/p/x64/synth.dll".into(),
            unique_id: 0x1234,
            ..BridgeDescription::default()
        };
        let x86 = BridgeDescription {
            name: "Synth".into(),
            plugin_format_name: "VST".into(),
            file_or_identifier: "/p/x86/synth.dll".into(),
            unique_id: 0x1234,
            ..BridgeDescription::default()
        };
        let plugins = [x64, x86];
        let matches = |d: &BridgeDescription, id: &str| d.file_or_identifier == id;
        let is32 = |d: &BridgeDescription| d.file_or_identifier.contains("x86");

        let picked_32 = build_for(&plugins, "/p/x64/synth.dll", 32, matches, is32).unwrap();
        assert_eq!(picked_32.file_or_identifier, "/p/x86/synth.dll");

        let picked_64 = build_for(&plugins, "/p/x86/synth.dll", 64, matches, is32).unwrap();
        assert_eq!(picked_64.file_or_identifier, "/p/x64/synth.dll");

        // Native (0) picks 64-bit too.
        let picked_native = build_for(&plugins, "/p/x86/synth.dll", 0, matches, is32).unwrap();
        assert_eq!(picked_native.file_or_identifier, "/p/x64/synth.dll");
    }

    #[test]
    fn played_elsewhere_and_is_installed_respect_session_tag() {
        assert!(!played_elsewhere(0, 2));
        assert!(!played_elsewhere(1, 0));
        assert!(!played_elsewhere(1, 1));
        assert!(played_elsewhere(1, 2));

        let d = BridgeDescription {
            name: "Synth".into(),
            plugin_format_name: "VST3".into(),
            file_or_identifier: "/p/synth.vst3".into(),
            ..BridgeDescription::default()
        };
        let mut r = PluginRef::default();
        r.id = "/p/synth.vst3".into();
        r.played_by = 2;

        let plugins = [d];
        let matches = |d: &BridgeDescription, id: &str| d.file_or_identifier == id;
        assert!(is_installed(&plugins, &r, 2, matches, |_| true));
        assert!(!is_installed(&plugins, &r, 1, matches, |_| true));
        assert!(!is_installed(&plugins, &r, 2, matches, |_| false));
    }

    #[test]
    fn portable_identity_round_trips_by_uid_or_name() {
        let vst3 = BridgeDescription {
            name: "Pro-Q 3".into(),
            plugin_format_name: "VST3".into(),
            manufacturer_name: "FabFilter".into(),
            version: "3.0".into(),
            file_or_identifier: "/Library/Audio/Plug-Ins/VST3/Pro-Q 3.vst3".into(),
            unique_id: 0x1122_3344,
            deprecated_uid: 0x5566_7788,
            is_instrument: false,
            ..BridgeDescription::default()
        };
        let id = portable_identity(&vst3, "VST3-Pro-Q 3");
        assert_eq!(id.file, "Pro-Q 3.vst3");

        let other_path = BridgeDescription {
            file_or_identifier: "C:\\Program Files\\Common Files\\VST3\\Pro-Q 3.vst3".into(),
            ..vst3.clone()
        };
        let list = [other_path];
        let (found, same_format) = find_by_identity(&list, &id, |_| true).unwrap();
        assert!(same_format);
        assert_eq!(found.unique_id, 0x1122_3344);

        // Fallback to name + manufacturer across formats.
        let clap = BridgeDescription {
            plugin_format_name: "CLAP".into(),
            unique_id: 99,
            deprecated_uid: 0,
            file_or_identifier: "/usr/lib/clap/Pro-Q 3.clap".into(),
            ..vst3
        };
        let clap_list = [clap];
        let (found_other, same_fmt_other) = find_by_identity(&clap_list, &id, |_| true).unwrap();
        assert!(!same_fmt_other);
        assert_eq!(found_other.plugin_format_name, "CLAP");
    }

    #[test]
    fn shared_values_apply_and_read_back_ignoring_midi_cc() {
        let mut params = vec![
            SharedParam { index: 0, value: 0.25, default_value: 0.25, automatable: true, name: "Cutoff".into() },
            SharedParam { index: 1, value: 0.0, default_value: 0.0, automatable: true, name: "MIDI CC 1".into() },
            SharedParam { index: 2, value: 0.5, default_value: 0.5, automatable: false, name: "Hidden".into() },
        ];
        apply_values(&mut params, &[(0, 1.5), (1, 0.9), (2, 0.9), (99, 0.5)]);
        assert_eq!(params[0].value, 1.0);
        assert_eq!(params[1].value, 0.0);
        assert_eq!(params[2].value, 0.5);

        let diff = read_values(&params, &[(0, 0.25)]);
        assert_eq!(diff, vec![(0, 1.0)]);
    }

    #[test]
    fn preload_keys_follow_state_rate_process_and_bits() {
        assert_eq!(preload_key("VST3-Serum", 42, 7, 44100.0, false, 0), "VST3-Serum|42|7|44100");
        // the rate is rounded (llround: half away from zero)
        assert_eq!(preload_key("x", 1, 0, 44100.6, false, 0), "x|1|0|44101");
        assert_eq!(preload_key("x", 1, 0, 44100.5, false, 0), "x|1|0|44101");
        assert_eq!(preload_key("x", 1, 0, 48000.0, true, 32), "x|1|0|48000|own process|bits32");
        assert_eq!(preload_key("x", 1, 0, 48000.0, false, 64), "x|1|0|48000|bits64");
    }

    #[test]
    fn preload_bookkeeping_creates_only_what_is_wanted() {
        let mut cache = PreloadCache::default();
        let key = preload_key("p", 9, 3, 44100.0, false, 0);
        assert!(!cache.needed("", false, &key, 1));
        assert!(!cache.needed("p", true, &key, 1)); // switched off
        assert!(cache.needed("p", false, &key, 1));
        assert_eq!(cache.push(&key, ""), 1);
        assert!(!cache.needed("p", false, &key, 1)); // one is ready
        assert!(cache.needed("p", false, &key, 2));
        // a failure is kept too...
        assert_eq!(cache.push(&key, "load failed"), 2);
        assert_eq!(cache.count(), 2);
        assert_eq!(cache.count_of(&key), 2);
        // ...until the key is discarded or everything is cleared
        assert_eq!(cache.take(&key).len(), 2);
        assert!(cache.take(&key).is_empty());
        assert_eq!(cache.count(), 0);
        cache.push(&key, "");
        cache.clear();
        assert_eq!(cache.count(), 0);
    }

    #[test]
    fn preload_checked_needs_a_real_identity_and_rate() {
        assert!(preload_checked_allowed("p", 44100.0));
        assert!(!preload_checked_allowed("", 44100.0));
        assert!(!preload_checked_allowed("p", 0.0));
        assert!(!preload_checked_allowed("p", -1.0));
        assert!(!preload_checked_allowed("p", f64::NAN));
        assert_eq!(PRELOAD_INVALID, "Invalid plugin identity or sample rate");
    }

    #[test]
    fn file_existence_is_checked_once_per_open() {
        let mut cache = ExistsCache::default();
        // a relative path is an identifier: no check
        assert!(cache.still_there("com.vendor.synth", |_| panic!("no check for a relative path")));
        assert!(cache.is_empty());
        let mut checks = 0;
        assert!(cache.still_there("/p/a.vst3", |_| {
            checks += 1;
            true
        }));
        // the second answer is the cached one
        assert!(cache.still_there("/p/a.vst3", |_| {
            checks += 1;
            false
        }));
        assert_eq!(checks, 1);
        assert!(!cache.still_there("/p/b.vst3", |_| {
            checks += 1;
            false
        }));
        assert_eq!(checks, 2);
        assert_eq!(cache.len(), 2);
        cache.clear();
        assert!(cache.is_empty());
        assert!(cache.still_there("/p/a.vst3", |_| {
            checks += 1;
            true
        }) && checks == 3);
    }

    #[test]
    fn the_plugin_identity_comes_from_the_wrapper_record_or_the_juce_identifier() {
        // an imported FL plugin: its wrapper record's identity
        let mut foreign = ForeignPlugin::default();
        foreign.format = ForeignPluginFormat::Vst3;
        foreign.name = "Serum".into();
        foreign.path = "/vst3/Serum.vst3".into();
        foreign.class_id = [1; 16];
        foreign.has_class_id = true;
        let ref_ = PluginRef { foreign, ..PluginRef::default() };
        assert_eq!(identity_of(&ref_), plugin_identity(&ref_.foreign));

        // a hosted VST3: the format from the identifier, the state from the XML's IComponent text
        let xml = "<VST3PluginState><IComponent>AAEC</IComponent><Other>x</Other></VST3PluginState>";
        let ref_ = PluginRef {
            id: "VST3-Serum-ABCDEF-12345678".into(),
            name: "Serum".into(),
            state: lynx_bridge::base64::encode(xml.as_bytes()).into(),
            ..PluginRef::default()
        };
        let id = identity_of(&ref_);
        assert_eq!(id.format, ForeignPluginFormat::Vst3);
        assert_eq!(id.name, "Serum");
        assert_eq!(id.state, vec![0, 1, 2]);
        assert_eq!(id.vst2_id, 0);

        // VST2: the id is the identifier's last hex part, and the state is kept as it is
        let raw = lynx_bridge::base64::encode(&[0x35, 0x00, 0xff]);
        let ref_ = PluginRef { id: "VST-Verb-0011-0a0b0c0d".into(), state: raw.into(), ..PluginRef::default() };
        let id = identity_of(&ref_);
        assert_eq!(id.format, ForeignPluginFormat::Vst2);
        assert_eq!(id.vst2_id, 0x0a0b_0c0d);
        assert_eq!(id.state, vec![0x35, 0x00, 0xff]);

        // CLAP keeps the raw state; an unknown format is Other; bad base64 leaves no state
        let ref_ = PluginRef { id: "CLAP-X-1-2".into(), state: lynx_bridge::base64::encode(&[7, 8]).into(), ..PluginRef::default() };
        let id = identity_of(&ref_);
        assert_eq!(id.format, ForeignPluginFormat::Clap);
        assert_eq!(id.state, vec![7, 8]);
        assert_eq!(identity_of(&PluginRef { id: "AU-X-1-2".into(), ..PluginRef::default() }).format, ForeignPluginFormat::Other);
        assert!(identity_of(&PluginRef { id: "VST-X-1-2".into(), state: "not base64!".into(), ..PluginRef::default() }).state.is_empty());

        // the XML text reader: trimmed text, attributes, empty and missing elements
        assert_eq!(xml_element_text("<A><IComponent> x </IComponent></A>", "IComponent"), Some("x"));
        assert_eq!(xml_element_text("<IComponent a=\"1\"> y </IComponent>", "IComponent"), Some("y"));
        assert_eq!(xml_element_text("<IComponent/>", "IComponent"), None);
        assert_eq!(xml_element_text("<Other/>", "IComponent"), None);
    }

    #[test]
    fn sharing_lists_only_automatable_parameters_with_their_steps() {
        let long_name = "N".repeat(60);
        let long_unit = "u".repeat(20);
        let text = |v: f32| format!("{v:.2} {}", "x".repeat(40));
        let params = vec![
            SharingParam { index: 0, name: &long_name, unit: &long_unit, value: 2.0, automatable: true, discrete: true, num_steps: 3, text: &text },
            SharingParam { index: 1, name: "MIDI CC 1", unit: "", value: 0.5, automatable: true, discrete: false, num_steps: 1, text: &text },
            SharingParam { index: 2, name: "Hidden", unit: "", value: 0.5, automatable: false, discrete: false, num_steps: 1, text: &text },
            SharingParam { index: 3, name: "One", unit: "", value: 0.5, automatable: true, discrete: true, num_steps: 1, text: &text },
            SharingParam { index: 4, name: "Too many", unit: "", value: -1.0, automatable: true, discrete: true, num_steps: 70_000, text: &text },
        ];
        let shared = describe_for_sharing("id", "Synth", "Vendor", "VST3", true, &params);
        assert_eq!(shared.id, "id");
        assert_eq!(shared.name, "Synth");
        assert!(shared.instrument);
        assert_eq!(shared.params.len(), 3); // the MIDI CC and the non-automatable one are not shared
        let p = &shared.params[0];
        assert_eq!(p.index, 0);
        assert_eq!(p.name.chars().count(), 48);
        assert_eq!(p.unit.chars().count(), 12);
        assert_eq!(p.def, 1.0); // clamped
        assert_eq!(p.steps, 3);
        assert_eq!(p.step_names.len(), 3);
        assert!(p.step_names.iter().all(|n| n.chars().count() == 24));
        assert!(p.low.starts_with("0.00") && p.low.chars().count() == 24);
        assert_eq!(shared.params[1].steps, 0); // one step is not stepped
        assert_eq!(shared.params[2].steps, 0); // too many steps: no step info
        assert_eq!(shared.params[2].def, 0.0); // clamped from -1

        // at most maxParams are listed
        let many: Vec<SharingParam> = (0..=lynx_core_h::remote_plugins::MAX_PARAMS as i32)
            .map(|index| SharingParam { index, name: "P", unit: "", value: 0.5, automatable: true, discrete: false, num_steps: 1, text: &text })
            .collect();
        assert_eq!(describe_for_sharing("id", "S", "V", "VST3", false, &many).params.len(), lynx_core_h::remote_plugins::MAX_PARAMS);
    }

    #[test]
    fn find_foreign_matches_ids_paths_waves_and_fallback_names() {
        let tuid = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16];
        let vst3 = BridgeDescription {
            name: "Serum".into(),
            plugin_format_name: "VST3".into(),
            file_or_identifier: "/vst3/Serum.vst3".into(),
            unique_id: vst3_normalised_hash(&tuid) as u32,
            is_instrument: true,
            ..BridgeDescription::default()
        };
        let clap = BridgeDescription {
            name: "Vital".into(),
            plugin_format_name: "CLAP".into(),
            file_or_identifier: "/clap/Vital.clap".into(),
            unique_id: crate::clap_format::id_hash("audio.vital.synth") as u32,
            is_instrument: true,
            ..BridgeDescription::default()
        };
        let waves_stereo = BridgeDescription {
            name: "SSLComp Stereo".into(),
            plugin_format_name: "VST3".into(),
            file_or_identifier: "/vst3/WaveShell.vst3".into(),
            is_instrument: false,
            ..BridgeDescription::default()
        };
        let list = [vst3, clap, waves_stereo];

        let mut f_vst3 = ForeignPlugin::default();
        f_vst3.format = ForeignPluginFormat::Vst3;
        f_vst3.has_class_id = true;
        f_vst3.class_id = tuid;
        let m1 = find_foreign(&list, &f_vst3, true, None, None, |_| true, |_| false).unwrap();
        assert_eq!(m1.reason, "same VST3 class ID");
        assert_eq!(m1.description.name, "Serum");

        let mut f_clap = ForeignPlugin::default();
        f_clap.format = ForeignPluginFormat::Clap;
        f_clap.clap_id = "audio.vital.synth".into();
        let m2 = find_foreign(&list, &f_clap, true, None, None, |_| true, |_| false).unwrap();
        assert_eq!(m2.reason, "same CLAP id");
        assert_eq!(m2.description.name, "Vital");

        let mut f_waves = ForeignPlugin::default();
        f_waves.name = "WaveShell1-VST3 14.0".into();
        let m3 = find_foreign(&list, &f_waves, false, None, Some("SSLComp"), |_| true, |_| false).unwrap();
        assert_eq!(m3.reason, "same Waves plugin");
        assert_eq!(m3.description.name, "SSLComp Stereo");
    }

    #[test]
    fn clap_fl_wrapper_state_round_trips() {
        let fl = vec![0, 0, 0, 0, b'C', b'L', b'A', b'P'];
        let b64 = clap_state_from_fl_wrapper(&fl);
        assert_eq!(clap_state_to_fl_wrapper(&b64), fl);
        assert!(clap_state_from_fl_wrapper(&[0, 0, 0, 0]).is_empty());
    }

    #[test]
    fn fixed_block_settings_clamp_and_follow_the_rate() {
        use crate::test_support::Rng;
        for seed in 0..64u64 {
            let mut rng = Rng::new(seed ^ 0x51);
            let mut setting = FixedBlockSetting::default();
            let mut global = GlobalFixedBlock::new();
            let mut rate = 44100.0f64;
            for step in 0..20 {
                let block = rng.range(-100, 5000);
                let new_rate = match rng.below(4) {
                    0 => 0.0,
                    1 => -48000.0,
                    2 => f64::NAN,
                    _ => rng.range(8000, 192000) as f64,
                };
                setting.set(block, new_rate);
                global.set(block, new_rate);
                if new_rate > 0.0 {
                    rate = new_rate;
                }
                let samples = block.clamp(16, FixedBlockSetting::MAX_BLOCK_SIZE);
                assert_eq!(setting.plugin_block(true), samples, "seed {seed} step {step}");
                assert_eq!(global.block(true), samples);
                assert_eq!(global.samples(), samples);
                assert_eq!(global.rate().to_bits(), rate.to_bits());
                let two_ms = (rate * 2.0 / 1000.0 + 0.5) as i32;
                let expected = ((two_ms + 3) & !3).max(16).clamp(16, FixedBlockSetting::MAX_BLOCK_SIZE);
                assert_eq!(setting.plugin_block(false), expected, "seed {seed} step {step}");
                assert_eq!(global.block(false), expected);
            }
        }
    }

    #[test]
    fn plugin_matching_is_symmetric_and_names_normalise() {
        use crate::test_support::Rng;
        let parts = ["a", "b", "plugin.vst3", "x86", "Contents", "plug in", "é", ""];
        for seed in 0..64u64 {
            let mut rng = Rng::new(seed ^ 0x77);
            let mut text = |rng: &mut Rng| {
                let mut s = String::new();
                for _ in 0..rng.below(6) {
                    s.push_str(parts[rng.below(parts.len() as u32) as usize]);
                    s.push(if rng.below(2) == 0 { '/' } else { '\\' });
                }
                s
            };
            let a = text(&mut rng);
            let b = text(&mut rng);
            assert_eq!(same_module(&a, &b), same_module(&b, &a), "seed {seed}");
            if !a.is_empty() {
                assert!(same_module(&a, &a));
                let sep = if rng.below(2) == 0 { '/' } else { '\\' };
                let child = format!("{a}{sep}{}", parts[rng.below(parts.len() as u32) as usize]);
                assert!(same_module(&a, &child), "seed {seed}");
            }
            assert!(!same_module(&a, ""));
            assert!(!same_module(&a, &format!("{a}x")), "seed {seed}");

            let plain = plain_name(&a);
            assert!(plain.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()));
            assert_eq!(plain_name(&plain), plain);
            assert_eq!(plain_name(&a.to_ascii_uppercase()), plain);

            let id = rng.next_u64() as u32 as i32;
            let key = bitness_key("VST3", id, &a);
            assert_eq!(key, bitness_key("VST3", id as u32 as i32, &a));
            assert_eq!(key, format!("VST3|{:x}|{}", id as u32, a));
        }
    }

    #[test]
    fn hosted_parameter_changes_follow_their_restore_epoch() {
        use crate::test_support::Rng;
        for seed in 0..64u64 {
            let mut rng = Rng::new(seed ^ 0x33);
            let count = rng.below(6) as usize;
            let changes = HostedParameterChanges::new(count);
            let mut deferred = vec![None::<(u32, u32)>; count];
            let mut cached = vec![(-1.0f32).to_bits(); count];
            let mut epoch = 1u32;
            let mut pending = false;
            for step in 0..120 {
                let index = rng.range(-2, count as i32 + 1);
                let valid = index >= 0 && (index as usize) < count;
                let i = index as usize;
                match rng.below(6) {
                    0 => {
                        let v = f32::from_bits(rng.next_u64() as u32);
                        changes.defer(index, v);
                        if valid {
                            deferred[i] = Some((epoch, v.to_bits()));
                            pending = true;
                        }
                    }
                    1 => {
                        let got = changes.take(index);
                        let want = deferred.get(i).copied().flatten().and_then(|(e, b)| (e == epoch).then_some(b));
                        if valid {
                            deferred[i] = None;
                        }
                        assert_eq!(got.map(f32::to_bits), want, "seed {seed} step {step}");
                    }
                    2 => {
                        let got = changes.latest(index);
                        let want = match deferred.get(i).copied().flatten() {
                            Some((e, b)) if e == epoch => b,
                            _ => cached.get(i).copied().unwrap_or((-1.0f32).to_bits()),
                        };
                        assert_eq!(got.to_bits(), want, "seed {seed} step {step}");
                    }
                    3 => {
                        let v = f32::from_bits(rng.next_u64() as u32);
                        changes.observed(index, v);
                        if valid {
                            cached[i] = v.to_bits();
                        }
                    }
                    4 => {
                        changes.begin_restore();
                        epoch = epoch.wrapping_add(1);
                    }
                    _ => {
                        changes.clear(index);
                        if valid {
                            deferred[i] = None;
                        }
                    }
                }
                if rng.below(4) == 0 {
                    assert_eq!(changes.take_pending(), pending, "seed {seed} step {step}");
                    pending = false;
                }
            }
        }
    }
}

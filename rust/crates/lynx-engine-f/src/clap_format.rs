//! Port of `src/engine/ClapFormat.cpp`: CLAP plugin hosting. The CLAP ABI (`clap_plugin_t`, the host callbacks,
//! the extension structs) and the JUCE `AudioPluginFormat` / `AudioPluginInstance` are the SDK boundary. This
//! module ports the logic LYNX adds around it:
//!
//! - descriptor identity: the JUCE-style id hash and the plugin description ([`id_hash`], [`describe`]);
//! - the state-context scope (`clap.state-context`), thread-local as in the C++ ([`ScopedStateContext`]);
//! - the remote-control pages and voice info the UI reads ([`remote_pages`], [`voice_info`]), the
//!   `--clapext` description text ([`describe_clap_plugin`]) and the format's scan-path decisions
//!   ([`file_might_contain_clap`], [`find_all_types`], [`search_paths_for_clap`],
//!   [`default_locations_clap`]);
//! - the deferred teardown queue (CLAP's threading rules, issue #46): instances deleted off the message thread
//!   are torn down there, and the deleting thread waits a bounded time ([`PendingTeardowns`]);
//! - preset discovery's file filter and limits.

use std::cell::Cell;

/// `hasFeature`
pub fn has_feature<'a>(features: impl IntoIterator<Item = &'a str>, feature: &str) -> bool {
    features.into_iter().any(|f| f == feature)
}

/// `juce::String::hashCode` over UTF-16 code units: `h = 31 * h + unit`.
pub fn juce_string_hash_code(s: &str) -> i32 {
    let mut h: i32 = 0;
    for unit in s.encode_utf16() {
        h = h.wrapping_mul(31).wrapping_add(unit as i32);
    }
    h
}

/// `idHash`: the CLAP plugin id's JUCE hash.
pub fn id_hash(plugin_id: &str) -> i32 {
    juce_string_hash_code(plugin_id)
}

/// What a CLAP descriptor says (the `clap_plugin_descriptor_t` fields LYNX reads).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClapDescriptor {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub vendor: Option<String>,
    pub version: Option<String>,
    pub features: Vec<String>,
}

/// LYNX's plugin description fields (JUCE's `PluginDescription` without the JUCE type).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DescribedPlugin {
    pub name: String,
    pub descriptive_name: String,
    pub plugin_format_name: String,
    pub manufacturer_name: String,
    pub version: String,
    pub file_or_identifier: String,
    pub unique_id: i32,
    pub deprecated_uid: i32,
    pub is_instrument: bool,
    pub num_input_channels: i32,
    pub num_output_channels: i32,
    pub has_shared_container: bool,
    pub category: String,
}

pub const FORMAT_NAME: &str = "CLAP";
pub const FEATURE_INSTRUMENT: &str = "instrument";

/// `describe`: one scanned CLAP plugin.
pub fn describe(d: &ClapDescriptor, file: &str, plugins_in_file: usize) -> DescribedPlugin {
    let is_instrument = has_feature(d.features.iter().map(String::as_str), FEATURE_INSTRUMENT);
    DescribedPlugin {
        name: d.name.clone(),
        descriptive_name: d.description.clone().unwrap_or_else(|| d.name.clone()),
        plugin_format_name: FORMAT_NAME.to_string(),
        manufacturer_name: d.vendor.clone().unwrap_or_default(),
        version: d.version.clone().unwrap_or_default(),
        file_or_identifier: file.to_string(),
        unique_id: id_hash(&d.id),
        deprecated_uid: id_hash(&d.id),
        is_instrument,
        num_input_channels: if is_instrument { 0 } else { 2 },
        num_output_channels: 2,
        has_shared_container: plugins_in_file > 1,
        category: d.features.join("|"),
    }
}

// ---------------------------------------------------------------------------------------------------------------
// clap.state-context
// ---------------------------------------------------------------------------------------------------------------

/// What a state saved or loaded on this thread is for (`clap.state-context`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ClapStateContext {
    Preset = 1,
    Duplicate = 2,
    #[default]
    Project = 3,
}

impl ClapStateContext {
    /// The CLAP context type (`CLAP_STATE_CONTEXT_FOR_...`).
    pub fn clap_value(self) -> u32 {
        self as u32
    }
}

thread_local! {
    static STATE_CONTEXT: Cell<ClapStateContext> = const { Cell::new(ClapStateContext::Project) };
}

/// `clapStateContext` now.
pub fn state_context() -> ClapStateContext {
    STATE_CONTEXT.with(Cell::get)
}

/// `ScopedClapStateContext`: sets the context for this thread while it lives.
pub struct ScopedStateContext {
    previous: ClapStateContext,
}

impl ScopedStateContext {
    pub fn new(context: ClapStateContext) -> Self {
        let previous = STATE_CONTEXT.with(|c| c.replace(context));
        Self { previous }
    }
}

impl Drop for ScopedStateContext {
    fn drop(&mut self) {
        STATE_CONTEXT.with(|c| c.set(self.previous));
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Remote controls and voice info
// ---------------------------------------------------------------------------------------------------------------

/// `clap.remote-controls`: one page of 8 knobs, each the index of a parameter (-1: none).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClapRemotePage {
    pub section: String,
    pub name: String,
    pub params: [i32; 8],
    pub for_preset: bool,
}

/// `clap.voice-info`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClapVoiceInfo {
    pub valid: bool,
    pub count: i32,
    pub capacity: i32,
    pub overlapping_notes: bool,
}

/// `CLAP_INVALID_ID`: a remote page's empty knob.
pub const INVALID_ID: u32 = u32::MAX;
/// `CLAP_REMOTE_CONTROLS_COUNT`: knobs on one page.
pub const REMOTE_CONTROLS_PER_PAGE: usize = 8;
/// `readRemoteControls` reads at most this many pages (`jmin (64u, count)`).
pub const MAX_REMOTE_PAGES: usize = 64;
/// `CLAP_VOICE_INFO_SUPPORTS_OVERLAPPING_NOTES`.
pub const VOICE_INFO_SUPPORTS_OVERLAPPING_NOTES: u32 = 1 << 0;

/// One page as the `clap.remote-controls` extension reports it (the `get` call's output).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RawRemotePage {
    pub section: String,
    pub name: String,
    pub param_ids: [u32; REMOTE_CONTROLS_PER_PAGE],
    pub for_preset: bool,
}

/// `readRemoteControls`: at most [`MAX_REMOTE_PAGES`] pages, a page whose `get` failed (`None`) skipped;
/// each knob is the index of its parameter id in `param_ids_by_index` (`-1` for `CLAP_INVALID_ID` or an
/// id the plugin does not have). A duplicated parameter id indexes its last occurrence (the C++ builds a
/// `std::map` in parameter order). No extension: `raw_pages` is empty, so the result is empty.
pub fn remote_pages(param_ids_by_index: &[u32], raw_pages: &[Option<RawRemotePage>]) -> Vec<ClapRemotePage> {
    let mut index_of: std::collections::BTreeMap<u32, i32> = std::collections::BTreeMap::new();
    for (i, id) in param_ids_by_index.iter().enumerate() {
        index_of.insert(*id, i as i32);
    }
    let mut out = Vec::new();
    for raw in raw_pages.iter().take(MAX_REMOTE_PAGES) {
        let Some(raw) = raw else { continue };
        let mut params = [-1; REMOTE_CONTROLS_PER_PAGE];
        for (slot, id) in params.iter_mut().zip(raw.param_ids.iter()) {
            if *id != INVALID_ID {
                if let Some(index) = index_of.get(id) {
                    *slot = *index;
                }
            }
        }
        out.push(ClapRemotePage {
            section: raw.section.clone(),
            name: raw.name.clone(),
            params,
            for_preset: raw.for_preset,
        });
    }
    out
}

/// What `clap.voice-info` reports when its `get` succeeds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RawVoiceInfo {
    pub voice_count: u32,
    pub voice_capacity: u32,
    pub flags: u32,
}

/// `readVoiceInfo`: valid only with the extension present, on the message thread, and a successful `get`;
/// anything else is the default (invalid) info `clapVoiceInfo` returns for another plugin too.
pub fn voice_info(has_extension: bool, is_message_thread: bool, raw: Option<RawVoiceInfo>) -> ClapVoiceInfo {
    if !has_extension || !is_message_thread {
        return ClapVoiceInfo::default();
    }
    match raw {
        Some(raw) => ClapVoiceInfo {
            valid: true,
            count: raw.voice_count as i32,
            capacity: raw.voice_capacity as i32,
            overlapping_notes: raw.flags & VOICE_INFO_SUPPORTS_OVERLAPPING_NOTES != 0,
        },
        None => ClapVoiceInfo::default(),
    }
}

/// The extension ids `extensionsOffered` probes, in the C++ order (the CLAP 1.2 header values).
pub const EXTENSIONS_PROBED: &[&str] = &[
    "clap.params",
    "clap.state",
    "clap.state-context/2",
    "clap.gui",
    "clap.latency",
    "clap.tail",
    "clap.render",
    "clap.audio-ports",
    "clap.audio-ports-config",
    "clap.note-ports",
    "clap.note-name",
    "clap.voice-info",
    "clap.thread-pool",
    "clap.timer-support",
    "clap.posix-fd-support",
    "clap.remote-controls/2",
    "clap.remote-controls.draft/2",
    "clap.preset-load/2",
    "clap.preset-load.draft/2",
    "clap.param-indication/4",
    "clap.context-menu/1",
    "clap.track-info/1",
    "clap.ambisonic/3",
    "clap.surround/4",
    "clap.configurable-audio-ports/1",
    "clap.audio-ports-activation/2",
];

/// `extensionsOffered`: the probed ids the plugin offers, in probe order.
pub fn extensions_offered(mut offered: impl FnMut(&str) -> bool) -> Vec<String> {
    EXTENSIONS_PROBED.iter().filter(|id| offered(id)).map(|id| id.to_string()).collect()
}

/// What `describeClapPlugin` reads off a hosted plugin (the JUCE / preset-crawl parts are the caller's).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ClapExtDescription {
    /// False: not one of LYNX's CLAP plugins.
    pub is_clap: bool,
    pub name: String,
    /// The descriptor id; `None` is a plugin with no descriptor (`"?"` in the text).
    pub plugin_id: Option<String>,
    pub extensions: Vec<String>,
    pub num_parameters: usize,
    pub latency_samples: i32,
    pub tail_seconds: f64,
    pub voices: ClapVoiceInfo,
    pub pages: Vec<ClapRemotePage>,
    /// How long the preset crawl took when the description ran.
    pub preset_crawl_ms: f64,
    pub preset_names: Vec<String>,
}

fn bracketed_names<'a>(items: impl Iterator<Item = &'a str>, shown: usize) -> String {
    let mut out = String::new();
    for (i, name) in items.take(shown).enumerate() {
        out.push_str(if i == 0 { " [" } else { ", " });
        out.push_str(name);
    }
    out
}

/// `describeClapPlugin` (round 190jg, `--clapext`): "not a CLAP plugin" for another plugin, else the
/// plugin / extensions / parameters / latency / tail / voice-info / remote-pages / preset lines, remote
/// pages showing the first four (`section/name`) and presets the first five. shortcut: `tail_seconds` is
/// formatted with Rust's shortest-round-trip spelling; JUCE's `%g`-style spelling differs only outside
/// ordinary tail lengths.
pub fn describe_clap_plugin(d: &ClapExtDescription) -> String {
    if !d.is_clap {
        return "not a CLAP plugin\n".to_string();
    }
    let mut out = format!(
        "plugin={} id={}\n",
        d.name,
        d.plugin_id.as_deref().unwrap_or("?")
    );
    out.push_str(&format!("extensions={}\n", d.extensions.join(" ")));
    out.push_str(&format!("parameters={}\n", d.num_parameters));
    out.push_str(&format!("latency={} tail_seconds={}\n", d.latency_samples, d.tail_seconds));
    let voices = &d.voices;
    if voices.valid {
        out.push_str(&format!(
            "voice_info={}/{}{}\n",
            voices.count,
            voices.capacity,
            if voices.overlapping_notes { " overlapping" } else { "" }
        ));
    } else {
        out.push_str("voice_info=none\n");
    }
    out.push_str(&format!("remote_pages={}", d.pages.len()));
    let page_names: Vec<String> = d.pages.iter().map(|p| format!("{}/{}", p.section, p.name)).collect();
    out.push_str(&bracketed_names(page_names.iter().map(String::as_str), 4));
    if !d.pages.is_empty() {
        out.push(']');
    }
    out.push('\n');
    out.push_str(&format!("preset_crawl_ms={:.0} (background thread)\n", d.preset_crawl_ms));
    out.push_str(&format!("presets={}", d.preset_names.len()));
    out.push_str(&bracketed_names(d.preset_names.iter().map(String::as_str), 5));
    if !d.preset_names.is_empty() {
        out.push(']');
    }
    out.push('\n');
    out
}

// ---------------------------------------------------------------------------------------------------------------
// The teardown queue
// ---------------------------------------------------------------------------------------------------------------

/// One CLAP instance waiting to be torn down: deactivate and destroy on the message thread.
pub trait Teardown {
    /// Stops processing, deactivates and destroys the plugin (the message thread).
    fn tear_down(&mut self);
    /// Waits up to `ms` for the teardown to finish; false on timeout.
    fn wait(&self, ms: i32) -> bool;
}

/// The teardowns that wait for the message thread (`ClapLife::Pending`). `deferred` counts the ones the deleting
/// thread went on without (diagnostics, tests).
#[derive(Default)]
pub struct PendingTeardowns {
    list: Vec<Box<dyn Teardown>>,
    wait_ms: i32,
    deferred: i32,
}

impl PendingTeardowns {
    pub fn new() -> Self {
        Self { wait_ms: 10_000, ..Self::default() }
    }

    /// How long the deleting thread waits for the message thread.
    pub fn set_wait_ms(&mut self, ms: i32) {
        self.wait_ms = ms.max(0);
    }

    pub fn wait_ms(&self) -> i32 {
        self.wait_ms
    }

    /// How many wait for the message thread now.
    pub fn pending(&self) -> usize {
        self.list.len()
    }

    /// How many the deleting thread ever went on without.
    pub fn deferred(&self) -> i32 {
        self.deferred
    }

    fn queue(&mut self, teardown: Box<dyn Teardown>) {
        self.list.push(teardown);
    }

    /// Runs every queued teardown; on the message thread only (anywhere else it does nothing). Returns how many
    /// ran.
    pub fn drain(&mut self, is_message_thread: bool) -> usize {
        if !is_message_thread {
            return 0;
        }
        let mut total = 0;
        loop {
            let now = std::mem::take(&mut self.list);
            if now.is_empty() {
                return total;
            }
            for mut teardown in now {
                teardown.tear_down();
                total += 1;
            }
        }
    }

    /// The end of an instance, on whatever thread deletes it. `can_post` says whether a message could be
    /// posted to run [`drain`] (false once the message loop has ended).
    pub fn finish(&mut self, mut teardown: Box<dyn Teardown>, is_message_thread: bool, can_post: bool) {
        if is_message_thread {
            teardown.tear_down();
            return;
        }
        self.queue(teardown);
        // Not posted: the message loop has ended and `drain` runs at close. The deleting thread waits a moment.
        let posted = can_post;
        if !posted || !self.list.last().is_some_and(|t| t.wait(self.wait_ms)) {
            self.deferred += 1;
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Preset discovery
// ---------------------------------------------------------------------------------------------------------------

pub const MAX_PRESETS: usize = 8192;
pub const MAX_FILES: usize = 20000;

/// Whether a file of this extension is one the discovery provider declared ("" = any).
pub fn preset_file_wanted(extensions: &[String], file_extension: &str) -> bool {
    if extensions.is_empty() {
        return true;
    }
    let ext = file_extension.trim_start_matches('.');
    extensions.iter().any(|e| {
        let e = e.trim_start_matches('.');
        e.is_empty() || e.eq_ignore_ascii_case(ext)
    })
}

// ---------------------------------------------------------------------------------------------------------------
// The format (`ClapPluginFormat`): which files are CLAP, and where a scan looks
// ---------------------------------------------------------------------------------------------------------------

fn file_name(path: &str) -> &str {
    let trimmed = path.trim_end_matches(['/', '\\']);
    trimmed.rsplit(['/', '\\']).next().unwrap_or(trimmed)
}

/// `fileMightContainThisPluginType`: a `.clap` extension (JUCE's `hasFileExtension`, case-insensitive)
/// on something that exists (a file or a bundle directory: the C++ uses `exists()`, not `existsAsFile()`).
pub fn file_might_contain_clap(path: &str, exists: bool) -> bool {
    exists && file_name(path).to_ascii_lowercase().ends_with(".clap")
}

/// `getNameOfPluginFromIdentifier`: the file name without its extension (JUCE: from the last `.`
/// that is not the name's first character).
/// `clapPluginId`: the descriptor id whose hash is the description's unique id, for a CLAP description.
/// Descriptors are in the module's factory order; the first match wins.
pub fn plugin_id_for_unique_id(format_name: &str, unique_id: i32, descriptor_ids: &[String]) -> Option<String> {
    if format_name != FORMAT_NAME {
        return None;
    }
    descriptor_ids.iter().find(|id| id_hash(id) == unique_id).cloned()
}

pub fn name_of_plugin_from_identifier(path: &str) -> String {
    let name = file_name(path);
    match name.rfind('.') {
        Some(dot) if dot > 0 => name[..dot].to_string(),
        _ => name.to_string(),
    }
}

/// `pluginNeedsRescanning`: the file's modification time differs from the description's.
pub fn plugin_needs_rescanning(file_stamp_ms: i64, described_stamp_ms: i64) -> bool {
    file_stamp_ms != described_stamp_ms
}

/// `findAllTypesForFile`: nothing for a file that might not be CLAP; else one description per
/// descriptor the factory returns (`None` in `descriptors` is a null descriptor, skipped).
pub fn find_all_types(path: &str, exists: bool, descriptors: &[Option<ClapDescriptor>]) -> Vec<DescribedPlugin> {
    if !file_might_contain_clap(path, exists) {
        return Vec::new();
    }
    let count = descriptors.len();
    descriptors.iter().filter_map(|d| d.as_ref().map(|d| describe(d, path, count))).collect()
}

/// `searchPathsForPlugins`: the `*.clap` files and directories under the search folders
/// (`entries` is what the directory walk found), each listed once.
pub fn search_paths_for_clap(entries: &[String]) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for entry in entries {
        if file_name(entry).to_ascii_lowercase().ends_with(".clap") && !found.contains(entry) {
            found.push(entry.clone());
        }
    }
    found
}

/// `getDefaultLocationsToSearch`: the CLAP folders among the standard plugin folders — a folder
/// whose name is "CLAP" ignoring case, ".clap" or "clap".
pub fn default_locations_clap(standard_folders: &[String]) -> Vec<String> {
    standard_folders
        .iter()
        .filter(|folder| {
            let name = file_name(folder);
            name.eq_ignore_ascii_case("CLAP") || name == ".clap" || name == "clap"
        })
        .cloned()
        .collect()
}

// ---------------------------------------------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Arc;

    #[test]
    fn a_descriptor_becomes_juce_style_identity() {
        let d = ClapDescriptor {
            id: "com.acme.synth".into(),
            name: "Super Synth".into(),
            description: Some("A synth".into()),
            vendor: Some("Acme".into()),
            version: Some("1.2".into()),
            features: vec!["instrument".into(), "synth".into()],
        };
        let p = describe(&d, "/plugins/synth.clap", 2);
        assert_eq!(p.name, "Super Synth");
        assert_eq!(p.descriptive_name, "A synth");
        assert_eq!(p.plugin_format_name, "CLAP");
        assert_eq!(p.manufacturer_name, "Acme");
        assert_eq!(p.unique_id, p.deprecated_uid);
        assert_eq!(p.unique_id, id_hash("com.acme.synth"));
        assert!(p.is_instrument);
        assert_eq!(p.num_input_channels, 0);
        assert_eq!(p.num_output_channels, 2);
        assert!(p.has_shared_container);
        assert_eq!(p.category, "instrument|synth");

        let empty = describe(&ClapDescriptor { id: "x".into(), name: "X".into(), ..ClapDescriptor::default() }, "/x", 1);
        assert_eq!(empty.descriptive_name, "X");
        assert_eq!(empty.manufacturer_name, "");
        assert!(!empty.is_instrument);
        assert_eq!(empty.num_input_channels, 2);
        assert!(!empty.has_shared_container);

        assert!(has_feature(["a", "b"], "b"));
        assert!(!has_feature(["a", "b"], "c"));
    }

    #[test]
    fn the_string_hash_is_juce_hash_code() {
        assert_eq!(juce_string_hash_code(""), 0);
        assert_eq!(juce_string_hash_code("a"), 97);
        assert_eq!(juce_string_hash_code("ab"), 97 * 31 + 98);
        // Over UTF-16 units, not code points.
        assert_eq!(juce_string_hash_code("é"), 0xe9);
        assert_eq!(juce_string_hash_code("😀"), juce_string_hash_code("😀"));
        assert_ne!(juce_string_hash_code("😀"), juce_string_hash_code("\u{fffd}"));
    }

    #[test]
    fn the_state_context_is_scoped_per_thread() {
        assert_eq!(state_context(), ClapStateContext::Project);
        assert_eq!(ClapStateContext::Preset.clap_value(), 1);
        {
            let _scope = ScopedStateContext::new(ClapStateContext::Preset);
            assert_eq!(state_context(), ClapStateContext::Preset);
            {
                let _inner = ScopedStateContext::new(ClapStateContext::Duplicate);
                assert_eq!(state_context(), ClapStateContext::Duplicate);
            }
            assert_eq!(state_context(), ClapStateContext::Preset);
        }
        assert_eq!(state_context(), ClapStateContext::Project);

        let seen = std::thread::spawn(|| state_context()).join().unwrap();
        assert_eq!(seen, ClapStateContext::Project);
    }

    #[test]
    fn remote_pages_and_voice_info_are_plain_data() {
        let page = ClapRemotePage {
            section: "Filter".into(),
            name: "Cutoff".into(),
            params: [1, -1, -1, -1, -1, -1, -1, -1],
            for_preset: true,
        };
        assert_eq!(page.params[0], 1);
        assert_eq!(page.params[1], -1);
        let info = ClapVoiceInfo { valid: true, count: 2, capacity: 16, overlapping_notes: false };
        assert!(info.valid && info.count == 2 && info.capacity == 16);
    }

    struct FakeTeardown {
        torn: Arc<AtomicBool>,
        runs: Arc<AtomicUsize>,
        wait_result: bool,
        waited: Arc<AtomicUsize>,
    }
    impl Teardown for FakeTeardown {
        fn tear_down(&mut self) {
            self.torn.store(true, Ordering::SeqCst);
            self.runs.fetch_add(1, Ordering::SeqCst);
        }
        fn wait(&self, _ms: i32) -> bool {
            self.waited.fetch_add(1, Ordering::SeqCst);
            self.wait_result
        }
    }

    fn fake(wait_result: bool) -> (Box<dyn Teardown>, Arc<AtomicBool>, Arc<AtomicUsize>, Arc<AtomicUsize>) {
        let torn = Arc::new(AtomicBool::new(false));
        let runs = Arc::new(AtomicUsize::new(0));
        let waited = Arc::new(AtomicUsize::new(0));
        (
            Box::new(FakeTeardown {
                torn: torn.clone(),
                runs: runs.clone(),
                wait_result,
                waited: waited.clone(),
            }),
            torn,
            runs,
            waited,
        )
    }

    #[test]
    fn a_teardown_on_the_message_thread_runs_at_once() {
        let mut pending = PendingTeardowns::new();
        let (teardown, torn, runs, waited) = fake(true);
        pending.finish(teardown, true, true);
        assert!(torn.load(Ordering::SeqCst));
        assert_eq!(runs.load(Ordering::SeqCst), 1);
        assert_eq!(waited.load(Ordering::SeqCst), 0); // no wait needed
        assert_eq!(pending.pending(), 0);
        assert_eq!(pending.deferred(), 0);
    }

    #[test]
    fn a_teardown_off_the_message_thread_waits_in_the_queue() {
        let mut pending = PendingTeardowns::new();
        let (teardown, torn, _, waited) = fake(true);
        pending.finish(teardown, false, true);
        assert!(!torn.load(Ordering::SeqCst));
        assert_eq!(waited.load(Ordering::SeqCst), 1);
        assert_eq!(pending.pending(), 1);
        assert_eq!(pending.deferred(), 0);
        // Drain anywhere but the message thread does nothing.
        assert_eq!(pending.drain(false), 0);
        assert_eq!(pending.pending(), 1);
        assert_eq!(pending.drain(true), 1);
        assert!(torn.load(Ordering::SeqCst));
        assert_eq!(pending.pending(), 0);
    }

    #[test]
    fn a_teardown_nobody_ran_is_counted_as_deferred() {
        let mut pending = PendingTeardowns::new();
        pending.set_wait_ms(0);
        // A wait that times out.
        let (teardown, _, _, _) = fake(false);
        pending.finish(teardown, false, true);
        assert_eq!(pending.deferred(), 1);
        // No message could be posted: no wait at all.
        let (teardown, _, _, waited) = fake(true);
        pending.finish(teardown, false, false);
        assert_eq!(waited.load(Ordering::SeqCst), 0);
        assert_eq!(pending.deferred(), 2);
    }

    fn raw_page(section: &str, name: &str, param_ids: [u32; 8]) -> RawRemotePage {
        RawRemotePage { section: section.into(), name: name.into(), param_ids, for_preset: false }
    }

    #[test]
    fn remote_pages_map_ids_to_parameter_indexes() {
        // HostingTests.cpp (LYNX Test Ext): page "Main" knobs are indexes 1, 0, then empty.
        let by_index = [20, 10, 30]; // parameter ids in getParameters() order
        let pages = remote_pages(
            &by_index,
            &[
                Some(raw_page(
                    "Test",
                    "Main",
                    [10, 20, INVALID_ID, 999, INVALID_ID, INVALID_ID, INVALID_ID, INVALID_ID],
                )),
                None, // a get() that failed: skipped
            ],
        );
        assert_eq!(pages.len(), 1);
        assert_eq!(pages[0].section, "Test");
        assert_eq!(pages[0].name, "Main");
        assert_eq!(pages[0].params, [1, 0, -1, -1, -1, -1, -1, -1]);
        assert!(!pages[0].for_preset);

        // A duplicated parameter id indexes its last occurrence (the C++ std::map build order).
        let dup = remote_pages(&[7, 7], &[Some(raw_page("", "", [7, INVALID_ID, 0, 0, 0, 0, 0, 0]))]);
        assert_eq!(dup[0].params[0], 1);
        // INVALID_ID is -1 even when a parameter carries that id.
        let invalid = remote_pages(&[INVALID_ID], &[Some(raw_page("", "", [INVALID_ID, 0, 0, 0, 0, 0, 0, 0]))]);
        assert_eq!(invalid[0].params[0], -1);
        // No extension: no pages. Past 64 pages: capped (None entries still use a slot).
        assert!(remote_pages(&by_index, &[]).is_empty());
        let many: Vec<Option<RawRemotePage>> = (0..70).map(|_| Some(raw_page("s", "n", [INVALID_ID; 8]))).collect();
        assert_eq!(remote_pages(&by_index, &many).len(), MAX_REMOTE_PAGES);
    }

    #[test]
    fn voice_info_needs_ext_message_thread_and_a_successful_get() {
        // HostingTests.cpp: the test plugin reports 3 of 16, overlapping notes.
        let raw = RawVoiceInfo { voice_count: 3, voice_capacity: 16, flags: VOICE_INFO_SUPPORTS_OVERLAPPING_NOTES };
        assert_eq!(
            voice_info(true, true, Some(raw)),
            ClapVoiceInfo { valid: true, count: 3, capacity: 16, overlapping_notes: true }
        );
        let flat = RawVoiceInfo { voice_count: 1, voice_capacity: 4, flags: 0 };
        assert!(!voice_info(true, true, Some(flat)).overlapping_notes);
        assert_eq!(voice_info(false, true, Some(raw)), ClapVoiceInfo::default());
        assert_eq!(voice_info(true, false, Some(raw)), ClapVoiceInfo::default());
        assert_eq!(voice_info(true, true, None), ClapVoiceInfo::default());
    }

    #[test]
    fn extensions_offered_keeps_probe_order() {
        assert_eq!(EXTENSIONS_PROBED.len(), 26);
        let offered = extensions_offered(|id| id == "clap.tail" || id == "clap.params" || id == "clap.remote-controls/2");
        assert_eq!(offered, vec!["clap.params", "clap.tail", "clap.remote-controls/2"]);
        assert!(extensions_offered(|_| false).is_empty());
    }

    #[test]
    fn describing_a_clap_plugin_matches_the_clapext_text() {
        // HostingTests.cpp (--clapext): the description contains every extension the test plugin
        // offers, the voice line, the one remote page and its three presets.
        let d = ClapExtDescription {
            is_clap: true,
            name: "LYNX Test Ext".into(),
            plugin_id: Some("com.lynx.test-ext".into()),
            extensions: extensions_offered(|id| {
                ["clap.thread-pool", "clap.tail", "clap.render", "clap.voice-info", "clap.state-context/2", "clap.remote-controls/2", "clap.preset-load/2"]
                    .contains(&id)
            }),
            num_parameters: 2,
            latency_samples: 0,
            tail_seconds: 0.1,
            voices: ClapVoiceInfo { valid: true, count: 3, capacity: 16, overlapping_notes: true },
            pages: vec![ClapRemotePage {
                section: "Test".into(),
                name: "Main".into(),
                params: [1, 0, -1, -1, -1, -1, -1, -1],
                for_preset: false,
            }],
            preset_crawl_ms: 12.4,
            preset_names: vec!["Low".into(), "Mid".into(), "High".into()],
        };
        let text = describe_clap_plugin(&d);
        for ext in ["clap.thread-pool", "clap.tail", "clap.render", "clap.voice-info", "clap.state-context/2", "clap.remote-controls/2", "clap.preset-load/2"] {
            assert!(text.contains(ext), "missing {ext}:\n{text}");
        }
        assert_eq!(
            text,
            "plugin=LYNX Test Ext id=com.lynx.test-ext\n\
             extensions=clap.state-context/2 clap.tail clap.render clap.voice-info clap.thread-pool clap.remote-controls/2 clap.preset-load/2\n\
             parameters=2\n\
             latency=0 tail_seconds=0.1\n\
             voice_info=3/16 overlapping\n\
             remote_pages=1 [Test/Main]\n\
             preset_crawl_ms=12 (background thread)\n\
             presets=3 [Low, Mid, High]\n"
        );

        // Another plugin, a plugin with no descriptor, and truncation past 4 pages / 5 presets.
        assert_eq!(describe_clap_plugin(&ClapExtDescription::default()), "not a CLAP plugin\n");
        let mut many = d.clone();
        many.plugin_id = None;
        many.voices = ClapVoiceInfo::default();
        many.pages = (0..6).map(|i| ClapRemotePage { section: format!("S{i}"), name: format!("P{i}"), ..ClapRemotePage::default() }).collect();
        many.preset_names = (0..7).map(|i| format!("preset{i}")).collect();
        let text = describe_clap_plugin(&many);
        assert!(text.contains("id=?\n"));
        assert!(text.contains("voice_info=none\n"));
        assert!(text.contains("remote_pages=6 [S0/P0, S1/P1, S2/P2, S3/P3]\n"), "{text}");
        assert!(text.contains("presets=7 [preset0, preset1, preset2, preset3, preset4]\n"), "{text}");
        assert!(!text.contains("S4/P4"));
    }

    #[test]
    fn clap_files_folders_and_stems_follow_the_format() {
        assert!(file_might_contain_clap("/p/synth.clap", true));
        assert!(file_might_contain_clap("/p/synth.CLAP", true));
        assert!(file_might_contain_clap("/p/bundle.clap", true)); // a bundle directory exists()
        assert!(!file_might_contain_clap("/p/synth.clap", false));
        assert!(!file_might_contain_clap("/p/synth.clapx", true));
        assert!(!file_might_contain_clap("/p/synth.vst3", true));

        assert_eq!(name_of_plugin_from_identifier("/p/My.Synth.clap"), "My.Synth");
        assert_eq!(name_of_plugin_from_identifier("C:\\p\\synth.clap"), "synth");
        assert_eq!(name_of_plugin_from_identifier("/p/noext"), "noext");

        assert!(!plugin_needs_rescanning(100, 100));
        assert!(plugin_needs_rescanning(101, 100));

        let desc = |id: &str| {
            Some(ClapDescriptor { id: id.into(), name: id.into(), ..ClapDescriptor::default() })
        };
        let found = find_all_types("/p/a.clap", true, &[desc("com.a.one"), None, desc("com.a.two")]);
        assert_eq!(found.len(), 2);
        assert!(found.iter().all(|p| p.has_shared_container));
        assert!(find_all_types("/p/a.vst3", true, &[desc("com.a.one")]).is_empty());
        assert!(find_all_types("/p/a.clap", false, &[desc("com.a.one")]).is_empty());

        let entries: Vec<String> = ["/p/a.clap", "/p/b.txt", "/p/c.CLAP", "/p/a.clap", "/p/d.clapx"]
            .iter().map(|s| s.to_string()).collect();
        assert_eq!(search_paths_for_clap(&entries), vec!["/p/a.clap", "/p/c.CLAP"]);

        let folders: Vec<String> = ["/usr/lib/clap", "/usr/lib/CLAP", "/home/me/.clap", "/usr/lib/vst3", "/opt/Clap/"]
            .iter().map(|s| s.to_string()).collect();
        assert_eq!(
            default_locations_clap(&folders),
            vec!["/usr/lib/clap", "/usr/lib/CLAP", "/home/me/.clap", "/opt/Clap/"]
        );
    }

    #[test]
    fn a_clap_description_finds_its_descriptor_id_by_hash() {
        let ids = vec!["com.a.one".to_string(), "com.a.two".to_string(), "com.a.two".to_string()];
        assert_eq!(plugin_id_for_unique_id("CLAP", id_hash("com.a.two"), &ids).as_deref(), Some("com.a.two"));
        assert_eq!(plugin_id_for_unique_id("CLAP", id_hash("com.a.three"), &ids), None);
        assert_eq!(plugin_id_for_unique_id("VST3", id_hash("com.a.one"), &ids), None);
        assert_eq!(plugin_id_for_unique_id("CLAP", id_hash("com.a.one"), &[]), None);
    }

    #[test]
    fn preset_files_follow_the_declared_extensions() {
        assert!(preset_file_wanted(&[], "fxp"));
        assert!(preset_file_wanted(&["fxp".into(), "fxb".into()], "FXP"));
        assert!(preset_file_wanted(&["fxp".into(), ".fxb".into()], ".fxb"));
        assert!(!preset_file_wanted(&["fxp".into()], "wav"));
        assert!(preset_file_wanted(&["".into()], "anything"));
    }
}

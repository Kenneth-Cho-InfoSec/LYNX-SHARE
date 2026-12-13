//! Port of `src/engine/ClapFormat.cpp`: CLAP plugin hosting. The CLAP ABI (`clap_plugin_t`, the host callbacks,
//! the extension structs) and the JUCE `AudioPluginFormat` / `AudioPluginInstance` are the SDK boundary. This
//! module ports the logic LYNX adds around it:
//!
//! - descriptor identity: the JUCE-style id hash and the plugin description ([`id_hash`], [`describe`]);
//! - the state-context scope (`clap.state-context`), thread-local as in the C++ ([`ScopedStateContext`]);
//! - the remote-control pages and voice info the UI reads ([`ClapRemotePage`], [`ClapVoiceInfo`]);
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

    #[test]
    fn preset_files_follow_the_declared_extensions() {
        assert!(preset_file_wanted(&[], "fxp"));
        assert!(preset_file_wanted(&["fxp".into(), "fxb".into()], "FXP"));
        assert!(preset_file_wanted(&["fxp".into(), ".fxb".into()], ".fxb"));
        assert!(!preset_file_wanted(&["fxp".into()], "wav"));
        assert!(preset_file_wanted(&["".into()], "anything"));
    }
}

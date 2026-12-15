//! Port of the portable logic of `src/engine/AraHost.{h,cpp}` (round 190kx, ARA 2 hosting): the document, region,
//! audio-access, content-access, model-update and editor-selection state machines behind [`AraBackend`].
//!
//! The backend is the ARA SDK / JUCE side (document controller, model objects, plugin instances, renderers). This
//! module keeps the rules the C++ keeps:
//! - every model edit happens between `begin_edit` / `end_edit`;
//! - playback regions are added to or removed from an instance's renderers only while it is not prepared:
//!   `release`, the change, `prepare` (the callback lock and the audio thread are the backend's glue);
//! - a document's archive is given back after the model objects it describes exist again (same persistent ids);
//! - the timeline (tempo entries and bar signatures) is only reported to the plugin when it changed.

use std::collections::{BTreeMap, BTreeSet};

use lynx_core::song::{AraDocumentArchive, ChannelDef, Song};

use crate::ara_regions::{self, BarSignature, Region, TempoEntry, TimeMap};

// ---------------------------------------------------------------------------------------------------------------
// Audio access: the host's AudioAccessController.
/// An immutable sample a plugin's reader reads (the C++ `SampleData`).
pub struct AudioSample<'a> {
    pub left: &'a [f32],
    pub right: &'a [f32],
    pub stereo: bool,
}

impl AudioSample<'_> {
    pub fn frames(&self) -> usize {
        self.left.len()
    }
    fn channel(&self, channel: usize) -> &[f32] {
        if channel == 0 || !self.stereo { self.left } else { self.right }
    }
}

/// One host buffer: float or double samples, as `readAudioSamples` asks.
pub enum AudioBuffer<'a> {
    F32(&'a mut [f32]),
    F64(&'a mut [f64]),
}

impl AudioBuffer<'_> {
    fn len(&self) -> usize {
        match self {
            AudioBuffer::F32(b) => b.len(),
            AudioBuffer::F64(b) => b.len(),
        }
    }
    fn set(&mut self, index: usize, value: f32) {
        match self {
            AudioBuffer::F32(b) => b[index] = value,
            AudioBuffer::F64(b) => b[index] = value as f64,
        }
    }
}

/// `AudioAccess::readAudioSamples`: a reader reads its own immutable sample. Any thread; a position or count below
/// zero, or no sample, is a refusal. Past the sample's end the plugin reads silence.
pub fn read_audio_samples(sample: Option<&AudioSample>, position: i64, count: i64, buffers: &mut [AudioBuffer]) -> bool {
    let Some(sample) = sample else { return false };
    if count < 0 || position < 0 {
        return false;
    }
    let frames = sample.frames();
    let channels = if sample.stereo { 2 } else { 1 };
    for (ch, buffer) in buffers.iter_mut().enumerate() {
        if ch >= channels {
            break;
        }
        let src = sample.channel(ch);
        let n = (count as usize).min(buffer.len());
        for i in 0..n {
            let at = position as usize + i;
            buffer.set(i, if at < frames { src.get(at).copied().unwrap_or(0.0) } else { 0.0 });
        }
    }
    true
}

// ---------------------------------------------------------------------------------------------------------------
// Content access: the host's ContentAccessController.
/// What the musical context offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContentType {
    TempoEntries,
    BarSignatures,
}

/// The song's tempo and meter as the musical context's content (the C++ `Timeline`).
#[derive(Clone, Debug, PartialEq)]
pub struct Timeline {
    pub tempos: Vec<TempoEntry>,
    pub bars: Vec<BarSignature>,
}

impl Default for Timeline {
    fn default() -> Self {
        Self {
            tempos: vec![TempoEntry { seconds: 0.0, quarters: 0.0 }, TempoEntry { seconds: 2.0, quarters: 4.0 }],
            bars: vec![BarSignature::default()],
        }
    }
}

pub fn musical_context_content_available(content: ContentType) -> bool {
    matches!(content, ContentType::TempoEntries | ContentType::BarSignatures)
}

/// One content reader: the timeline copied when the plugin asked for it.
#[derive(Clone, Debug, PartialEq)]
pub struct ContentReader {
    pub content: ContentType,
    pub tempos: Vec<TempoEntry>,
    pub bars: Vec<BarSignature>,
}

impl ContentReader {
    pub fn event_count(&self) -> i32 {
        match self.content {
            ContentType::TempoEntries => self.tempos.len() as i32,
            ContentType::BarSignatures => self.bars.len() as i32,
        }
    }

    pub fn tempo_at(&self, index: i32) -> Option<TempoEntry> {
        (self.content == ContentType::TempoEntries).then(|| self.tempos.get(index as usize).copied()).flatten()
    }

    pub fn bar_at(&self, index: i32) -> Option<BarSignature> {
        (self.content == ContentType::BarSignatures).then(|| self.bars.get(index as usize).copied()).flatten()
    }
}

pub fn create_musical_context_reader(timeline: &Timeline, content: ContentType) -> ContentReader {
    ContentReader {
        content,
        tempos: if content == ContentType::TempoEntries { timeline.tempos.clone() } else { Vec::new() },
        bars: if content == ContentType::BarSignatures { timeline.bars.clone() } else { Vec::new() },
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Model updates and playback.
/// The host's ModelUpdateController: what a plugin reports.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModelUpdates {
    /// a plugin's audio modification content changed
    pub edits: u64,
}

impl ModelUpdates {
    /// `notifyAudioSourceAnalysisProgress`: the source is analysing until the plugin reports completion.
    pub fn audio_source_analysis_progress(&mut self, analysing: &mut bool, completed: bool) {
        *analysing = !completed;
    }

    pub fn audio_modification_content_changed(&mut self) {
        self.edits += 1;
    }
}

/// What a plugin asks the host's transport to do (the C++ `Playback::post` arguments).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PlaybackRequest {
    Start,
    Stop,
    SetPosition(f64),
}

/// The playback controller: requests are queued; delivering them to the app's transport is glue.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Playback {
    pub requests: Vec<PlaybackRequest>,
}

impl Playback {
    pub fn request_start(&mut self) {
        self.requests.push(PlaybackRequest::Start);
    }
    pub fn request_stop(&mut self) {
        self.requests.push(PlaybackRequest::Stop);
    }
    pub fn request_set_position(&mut self, seconds: f64) {
        self.requests.push(PlaybackRequest::SetPosition(seconds));
    }
    pub fn take(&mut self) -> Vec<PlaybackRequest> {
        std::mem::take(&mut self.requests)
    }
}

/// What the editor view is told to show (the C++ `ARA::ARAViewSelection` without the SDK struct).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Selection {
    pub playback_regions: Vec<u64>,
    pub region_sequences: Vec<u64>,
    pub time_range: Option<(f64, f64)>,
}

// ---------------------------------------------------------------------------------------------------------------
// The backend.
/// What a document's factory says.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DocumentInfo {
    /// the plugin time-stretches (the ARA playback transformation flag)
    pub time_stretch: bool,
    /// the factory's document archive id
    pub archive_id: String,
    /// what the plugin analyses (ARA content type values, opaque here)
    pub analyzeable: Vec<i32>,
}

/// Giving a saved archive back to a fresh document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RestoreOutcome {
    Restored,
    /// the bytes decoded but the plugin rejected them
    Rejected,
    /// the archive was not valid base64: nothing is reported, as the C++ does
    NotDecoded,
}

/// The ARA SDK / JUCE side of the host. Handles are opaque ids the backend owns; the state machine never looks into
/// them. Everything that is a JUCE call (document controller creation, model object constructors, renderer
/// registries, instance binding, message posting) is one of these methods.
pub trait AraBackend {
    /// The installed plugin's name for `plugin_id`, or None when it is not installed.
    fn find_plugin(&mut self, plugin_id: &str) -> Option<String>;
    /// Creates (or returns) the document of `plugin_id`; Err = it could not be made.
    fn open_document(&mut self, plugin_id: &str, plugin_name: &str) -> Result<u64, String>;
    fn document_info(&mut self, doc: u64) -> DocumentInfo;
    fn drop_document(&mut self, doc: u64);
    fn begin_edit(&mut self, doc: u64);
    fn end_edit(&mut self, doc: u64);
    /// Creates a channel's AudioSource / AudioModification / RegionSequence; Err = its sample is not loaded.
    fn make_channel(&mut self, doc: u64, def: &ChannelDef, order: i32) -> Result<u64, String>;
    fn sequence_of(&mut self, channel: u64) -> u64;
    fn sample_seconds(&mut self, channel: u64) -> f64;
    fn drop_channel(&mut self, doc: u64, channel: u64);
    fn create_region(&mut self, doc: u64, channel: u64, props: &RegionProps) -> u64;
    fn update_region(&mut self, doc: u64, region: u64, props: &RegionProps);
    fn remove_region(&mut self, doc: u64, region: u64);
    /// Binds an instance to the document and its channel; Err = the plugin refused the document.
    fn bind(&mut self, doc: u64, channel: u64, sample_rate: f64) -> Result<u64, String>;
    /// The instance's renderers stop taking regions (releaseResources); `prepare` starts them again.
    fn release(&mut self, binding: u64);
    fn prepare(&mut self, binding: u64, sample_rate: f64);
    fn add_region_to_renderers(&mut self, binding: u64, region: u64);
    fn restore_archive(&mut self, doc: u64, archive: &AraDocumentArchive) -> RestoreOutcome;
    fn store_archive(&mut self, doc: u64) -> Option<String>;
    fn update_musical_context(&mut self, doc: u64);
    fn set_play_head_map(&mut self, binding: u64, map: &TimeMap);
    fn notify_model_updates(&mut self, doc: u64);
    fn is_audio_source_content_analysis_incomplete(&mut self, channel: u64, content: i32) -> bool;
    fn notify_selection(&mut self, binding: u64, selection: &Selection) -> bool;
}

/// The properties of one playback region (the C++ `regionProps`).
#[derive(Clone, Debug, PartialEq)]
pub struct RegionProps {
    pub time_stretch: bool,
    pub start_in_modification: f64,
    pub duration_in_modification: f64,
    pub start_in_playback: f64,
    pub duration_in_playback: f64,
    pub name: String,
}

pub fn region_props(region: &Region, stretch_ok: bool, name: &str) -> RegionProps {
    let stretch = region.stretched() && stretch_ok;
    RegionProps {
        time_stretch: stretch,
        start_in_modification: region.source_start,
        duration_in_modification: if stretch { region.source_duration } else { region.play_duration },
        start_in_playback: region.play_start,
        duration_in_playback: region.play_duration,
        name: name.to_owned(),
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The session's model.
#[derive(Clone, Debug)]
struct PlacedRegion {
    region: Region,
    handle: u64,
}

#[derive(Clone, Debug, Default)]
struct BindingModel {
    handle: u64,
    sample_rate: f64,
}

#[derive(Clone, Debug)]
struct ChannelModel {
    path: String,
    name: String,
    handle: u64,
    regions: BTreeMap<u64, PlacedRegion>,
    binding: Option<BindingModel>,
    stretch_ok: bool,
    seen: bool,
    analysing: bool,
}

#[derive(Clone, Debug)]
struct DocumentModel {
    plugin_id: String,
    handle: u64,
    timeline: Timeline,
    map: TimeMap,
    stretch_ok: bool,
    archive_id: String,
    analyzeable: Vec<i32>,
    channels: BTreeMap<u64, ChannelModel>,
}

struct RegionChanges {
    added: Vec<u64>,
    removed: Vec<u64>,
}

impl RegionChanges {
    fn changed(&self) -> bool {
        !self.added.is_empty() || !self.removed.is_empty()
    }
}

struct PendingChange {
    channel_uid: u64,
    added: Vec<u64>,
    removed: Vec<u64>,
}

/// `AraHost::araPlugins`: the ARA plugins of the plugin list (a VST3 with an ARA main factory, as the scan found
/// them), sorted by name with JUCE's natural comparison (`String::compareNatural`: digit runs by value, so
/// "Synth 2" comes before "Synth 10").
pub fn ara_plugins<T>(plugins: Vec<T>, name: impl Fn(&T) -> &str, has_ara_extension: impl Fn(&T) -> bool) -> Vec<T> {
    let mut out: Vec<T> = plugins.into_iter().filter(|p| has_ara_extension(p)).collect();
    out.sort_by(|a, b| lynx_core::preset_cycle::compare_natural(name(a), name(b)).cmp(&0));
    out
}

/// The host session: every plugin's document, its channels and regions.
pub struct Session<B: AraBackend> {
    backend: B,
    docs: BTreeMap<String, DocumentModel>,
    /// plugin ids that could not be hosted (not tried again)
    failed: BTreeSet<String>,
    /// the song's archives for documents not made yet
    pending_archives: Vec<AraDocumentArchive>,
    sample_rate: f64,
    error: Option<String>,
    busy: bool,
}

impl<B: AraBackend> Session<B> {
    pub fn new(backend: B) -> Self {
        Self {
            backend,
            docs: BTreeMap::new(),
            failed: BTreeSet::new(),
            pending_archives: Vec::new(),
            sample_rate: 44_100.0,
            error: None,
            busy: false,
        }
    }

    pub fn backend(&self) -> &B {
        &self.backend
    }
    pub fn backend_mut(&mut self) -> &mut B {
        &mut self.backend
    }
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }
    pub fn document_count(&self) -> usize {
        self.docs.len()
    }
    pub fn instance_count(&self) -> usize {
        self.docs.values().flat_map(|d| d.channels.values()).filter(|c| c.binding.is_some()).count()
    }
    pub fn failed_plugins(&self) -> impl Iterator<Item = &String> {
        self.failed.iter()
    }

    /// A plugin with an ARA main factory is hosted; without the ARA SDK nothing is.
    pub fn is_ara_plugin(has_ara_extension: bool) -> bool {
        has_ara_extension
    }

    /// A new project: every document and instance goes.
    pub fn reset(&mut self) {
        let docs: Vec<u64> = self.docs.values().map(|d| d.handle).collect();
        for doc in docs {
            self.backend.drop_document(doc);
        }
        self.docs.clear();
        self.failed.clear();
        self.pending_archives.clear();
        self.busy = false;
    }

    /// Brings the documents in line with `song` (message thread, before the rack is built from it).
    pub fn sync(&mut self, song: &Song, sample_rate: f64) {
        if sample_rate > 0.0 {
            self.sample_rate = sample_rate;
        }
        // the archives of documents not made yet (a project just opened); a made document keeps its own state
        for a in &song.ara_documents {
            if !self.docs.contains_key(&a.plugin_id) {
                match self.pending_archives.iter_mut().find(|p| p.plugin_id == a.plugin_id) {
                    Some(p) => *p = a.clone(),
                    None => self.pending_archives.push(a.clone()),
                }
            }
        }
        for doc in self.docs.values_mut() {
            for c in doc.channels.values_mut() {
                c.seen = false;
            }
        }

        // the ARA channels by plugin
        let mut by_plugin: BTreeMap<String, Vec<i32>> = BTreeMap::new();
        for (i, c) in song.channels.iter().enumerate() {
            if ara_regions::is_ara_channel(song, i as i32) && !self.failed.contains(&c.ara.plugin_id) {
                by_plugin.entry(c.ara.plugin_id.clone()).or_default().push(i as i32);
            }
        }

        for (plugin_id, indices) in by_plugin {
            let Some(plugin_name) = self.backend.find_plugin(&plugin_id) else {
                let name = song.channels.vec()[indices[0] as usize].ara.plugin_name.clone();
                self.error = Some(format!("{name}: not installed"));
                continue;
            };
            let (doc_handle, fresh);
            if let Some(doc) = self.docs.get(&plugin_id) {
                doc_handle = doc.handle;
                fresh = false;
            } else {
                match self.backend.open_document(&plugin_id, &plugin_name) {
                    Ok(handle) => {
                        let info = self.backend.document_info(handle);
                        self.docs.insert(
                            plugin_id.clone(),
                            DocumentModel {
                                plugin_id: plugin_id.clone(),
                                handle,
                                timeline: Timeline::default(),
                                map: ara_regions::time_map(&Song::default(), 0.0),
                                stretch_ok: info.time_stretch,
                                archive_id: info.archive_id,
                                analyzeable: info.analyzeable,
                                channels: BTreeMap::new(),
                            },
                        );
                        doc_handle = handle;
                        fresh = true;
                    }
                    Err(e) => {
                        self.error = Some(e);
                        self.failed.insert(plugin_id.clone());
                        continue;
                    }
                }
            }

            self.sync_timeline(&plugin_id, song);

            self.backend.begin_edit(doc_handle);
            let mut changes: Vec<PendingChange> = Vec::new();
            let mut unbound: Vec<u64> = Vec::new();
            {
                let doc = self.docs.get_mut(&plugin_id).unwrap();
                let mut order = 0;
                for i in indices {
                    let def = &song.channels.vec()[i as usize];
                    // another sample: the channel starts over (its edits were for the old audio)
                    if doc.channels.get(&def.uid).is_some_and(|c| c.path != def.sample_path) {
                        if let Some(c) = doc.channels.get(&def.uid) {
                            if let Some(binding) = &c.binding {
                                self.backend.release(binding.handle);
                            }
                            let handle = c.handle;
                            self.backend.drop_channel(doc_handle, handle);
                        }
                        doc.channels.remove(&def.uid);
                    }
                    if !doc.channels.contains_key(&def.uid) {
                        match self.backend.make_channel(doc_handle, def, order) {
                            Ok(handle) => {
                                doc.channels.insert(
                                    def.uid,
                                    ChannelModel {
                                        path: def.sample_path.clone(),
                                        name: def.name.clone(),
                                        handle,
                                        regions: BTreeMap::new(),
                                        binding: None,
                                        stretch_ok: doc.stretch_ok,
                                        seen: false,
                                        analysing: false,
                                    },
                                );
                            }
                            Err(_) => {
                                self.error = Some(format!(
                                    "channel {}: its sample is not loaded ({})",
                                    def.name, def.sample_path
                                ));
                                continue;
                            }
                        }
                    }
                    let channel = doc.channels.get_mut(&def.uid).unwrap();
                    channel.seen = true;
                    let seconds = self.backend.sample_seconds(channel.handle);
                    let wanted = ara_regions::regions_of(song, i, seconds, Some(&doc.map));
                    let change = place_regions(&mut self.backend, doc_handle, channel, &wanted);
                    if change.changed() {
                        changes.push(PendingChange { channel_uid: def.uid, added: change.added, removed: change.removed });
                    }
                    if channel.binding.is_none() {
                        unbound.push(def.uid);
                    }
                    order += 1;
                }
            }

            if fresh {
                if let Some(at) = self.pending_archives.iter().position(|p| p.plugin_id == plugin_id) {
                    let archive = self.pending_archives.remove(at);
                    if self.backend.restore_archive(doc_handle, &archive) == RestoreOutcome::Rejected {
                        self.error = Some(format!("{plugin_name}: its saved edits could not be read"));
                    }
                }
            }
            self.backend.end_edit(doc_handle);

            // the renderers follow the region sets (each bound instance unprepared around its own change)
            for change in changes {
                let doc = self.docs.get_mut(&plugin_id).unwrap();
                let channel = doc.channels.get_mut(&change.channel_uid).unwrap();
                let binding = channel.binding.as_ref().map(|b| b.handle);
                if let Some(binding) = binding {
                    self.backend.release(binding);
                }
                for r in &change.added {
                    if let Some(binding) = binding {
                        self.backend.add_region_to_renderers(binding, *r);
                    }
                }
                self.backend.begin_edit(doc_handle);
                for uid in &change.removed {
                    if let Some(placed) = channel.regions.remove(uid) {
                        self.backend.remove_region(doc_handle, placed.handle);
                    }
                }
                self.backend.end_edit(doc_handle);
                if let Some(binding) = binding {
                    self.backend.prepare(binding, self.sample_rate);
                }
            }

            // an instance for each channel that has none yet
            for uid in unbound {
                let doc = self.docs.get_mut(&plugin_id).unwrap();
                let channel = doc.channels.get_mut(&uid).unwrap();
                match self.backend.bind(doc_handle, channel.handle, self.sample_rate) {
                    Ok(handle) => {
                        channel.binding = Some(BindingModel { handle, sample_rate: self.sample_rate });
                        // the C++ bind adds the channel's regions to the new instance's renderers
                        let regions: Vec<u64> = channel.regions.values().map(|r| r.handle).collect();
                        for region in regions {
                            self.backend.add_region_to_renderers(handle, region);
                        }
                    }
                    Err(e) => self.error = Some(e),
                }
            }
        }

        // channels that are no longer ARA channels (or gone), then documents without channels
        let mut empty_docs = Vec::new();
        for (plugin_id, doc) in self.docs.iter_mut() {
            let unseen: Vec<u64> =
                doc.channels.iter().filter(|(_, c)| !c.seen).map(|(uid, _)| *uid).collect();
            for uid in unseen {
                if let Some(channel) = doc.channels.get(&uid) {
                    if let Some(binding) = &channel.binding {
                        self.backend.release(binding.handle);
                    }
                    let handle = channel.handle;
                    self.backend.begin_edit(doc.handle);
                    self.backend.drop_channel(doc.handle, handle);
                    self.backend.end_edit(doc.handle);
                }
                doc.channels.remove(&uid);
            }
            if doc.channels.is_empty() {
                empty_docs.push((plugin_id.clone(), doc.handle));
            }
        }
        for (plugin_id, handle) in empty_docs {
            self.backend.drop_document(handle);
            self.docs.remove(&plugin_id);
        }
        self.poll();
    }

    fn sync_timeline(&mut self, plugin_id: &str, song: &Song) {
        let map = ara_regions::time_map(song, 0.0);
        let doc = self.docs.get_mut(plugin_id).unwrap();
        let map_changed = map != doc.map;
        if map_changed {
            doc.map = map.clone();
        }
        let tempos = ara_regions::tempo_entries_of(&map);
        let bars = ara_regions::bar_signatures(song);
        let changed = tempos != doc.timeline.tempos || bars != doc.timeline.bars;
        doc.timeline.tempos = tempos;
        doc.timeline.bars = bars;
        let handle = doc.handle;
        let bindings: Vec<u64> = doc.channels.values().filter_map(|c| c.binding.as_ref().map(|b| b.handle)).collect();
        if changed {
            self.backend.update_musical_context(handle);
        }
        if map_changed {
            for binding in bindings {
                self.backend.set_play_head_map(binding, &map);
            }
        }
    }

    /// The heartbeat: asks each document for its updates and whether a source is still analysing.
    pub fn poll(&mut self) -> bool {
        let handles: Vec<u64> = self.docs.values().map(|d| d.handle).collect();
        let mut any = false;
        for doc_handle in handles {
            self.backend.notify_model_updates(doc_handle);
            let mut incomplete_of: Vec<(u64, Vec<i32>)> = Vec::new();
            if let Some(doc) = self.docs.values().find(|d| d.handle == doc_handle) {
                for c in doc.channels.values() {
                    if !doc.analyzeable.is_empty() {
                        incomplete_of.push((c.handle, doc.analyzeable.clone()));
                    }
                }
            }
            let mut any_here = false;
            for (channel, analyzeable) in incomplete_of {
                let incomplete = analyzeable.iter().any(|&t| self.backend.is_audio_source_content_analysis_incomplete(channel, t));
                if let Some(c) = self.docs.values_mut().find(|d| d.handle == doc_handle).and_then(|d| d.channels.values_mut().find(|c| c.handle == channel)) {
                    c.analysing = incomplete;
                }
                any_here = any_here || incomplete;
            }
            any = any || any_here;
        }
        self.busy = any;
        any
    }

    /// Whether any plugin is still analysing audio (an export waits for it).
    pub fn analysing(&mut self) -> bool {
        self.poll()
    }

    /// The instrument of an ARA channel: the bound instance (after `sync`). None: the plugin is missing or failed.
    pub fn instrument_for(&mut self, channel: &ChannelDef, sample_rate: f64) -> Option<u64> {
        let doc = self.docs.get(&channel.ara.plugin_id)?;
        let handle = doc.channels.get(&channel.uid)?.binding.as_ref()?.handle;
        let old_rate = doc.channels.get(&channel.uid)?.binding.as_ref()?.sample_rate;
        if sample_rate > 0.0 && old_rate != sample_rate {
            self.backend.release(handle);
            self.backend.prepare(handle, sample_rate);
            if let Some(b) = self.docs.get_mut(&channel.ara.plugin_id).and_then(|d| d.channels.get_mut(&channel.uid)).and_then(|c| c.binding.as_mut()) {
                b.sample_rate = sample_rate;
            }
        }
        Some(handle)
    }

    /// `AraHost::isAraInstrument`: whether `instrument` is an ARA channel's instrument (a bound instance made by
    /// `instrument_for`), as opposed to any other instrument.
    pub fn is_ara_instrument(&self, instrument: u64) -> bool {
        self.docs
            .values()
            .flat_map(|doc| doc.channels.values())
            .any(|channel| channel.binding.as_ref().is_some_and(|binding| binding.handle == instrument))
    }

    pub fn plugin_of(&self, channel_uid: u64) -> Option<u64> {
        self.docs.values().find_map(|d| d.channels.get(&channel_uid)?.binding.as_ref().map(|b| b.handle))
    }

    pub fn owner_of(&self, channel_uid: u64) -> Option<u64> {
        self.plugin_of(channel_uid)
    }

    /// Tells the plugin's editor view which regions to show: the clips `clip_uids` of the channel (empty: all).
    pub fn show_in_editor(&mut self, channel_uid: u64, clip_uids: &[u64]) -> bool {
        let Some((channel, binding)) = self.find_channel(channel_uid) else { return false };
        let selection = Selection {
            playback_regions: channel
                .regions
                .iter()
                .filter(|(uid, _)| clip_uids.is_empty() || clip_uids.contains(uid))
                .map(|(_, r)| r.handle)
                .collect(),
            region_sequences: vec![self.backend.sequence_of(channel.handle)],
            time_range: None,
        };
        self.backend.notify_selection(binding, &selection)
    }

    /// The editor of channel `editor_channel` shows every region of the channels `channel_uids`.
    pub fn show_channels_in_editor(&mut self, editor_channel: u64, channel_uids: &[u64]) -> bool {
        let Some((_, binding)) = self.find_channel(editor_channel) else { return false };
        let mut regions = Vec::new();
        let mut sequences = Vec::new();
        for uid in channel_uids {
            if let Some(channel) = self.docs.values().find_map(|d| d.channels.get(uid)) {
                sequences.push(self.backend.sequence_of(channel.handle));
                regions.extend(channel.regions.values().map(|r| r.handle));
            }
        }
        self.backend.notify_selection(binding, &Selection { playback_regions: regions, region_sequences: sequences, time_range: None })
    }

    fn find_channel(&self, uid: u64) -> Option<(&ChannelModel, u64)> {
        self.docs.values().find_map(|d| {
            let c = d.channels.get(&uid)?;
            Some((c, c.binding.as_ref()?.handle))
        })
    }

    /// Every document as the plugin archives it now, plus the pending archives of documents not made.
    pub fn archives(&mut self) -> Vec<AraDocumentArchive> {
        let docs: Vec<(String, u64, String)> =
            self.docs.values().map(|d| (d.plugin_id.clone(), d.handle, d.archive_id.clone())).collect();
        let mut out = Vec::new();
        for (plugin_id, handle, archive_id) in docs {
            if let Some(archive) = self.backend.store_archive(handle) {
                out.push(AraDocumentArchive { plugin_id, archive, archive_id });
            }
        }
        for p in &self.pending_archives {
            if !out.iter().any(|a| a.plugin_id == p.plugin_id) {
                out.push(p.clone());
            }
        }
        out
    }
}

fn place_regions<B: AraBackend>(
    backend: &mut B,
    doc: u64,
    channel: &mut ChannelModel,
    wanted: &[Region],
) -> RegionChanges {
    let mut keep = BTreeSet::new();
    let mut added = Vec::new();
    let mut removed = Vec::new();
    for region in wanted {
        keep.insert(region.clip_uid);
        let props = region_props(region, channel.stretch_ok, &channel.name);
        if let Some(placed) = channel.regions.get_mut(&region.clip_uid) {
            if placed.region != *region {
                backend.update_region(doc, placed.handle, &props);
                placed.region = region.clone();
            }
        } else {
            let handle = backend.create_region(doc, channel.handle, &props);
            channel.regions.insert(region.clip_uid, PlacedRegion { region: region.clone(), handle });
            added.push(handle);
        }
    }
    for uid in channel.regions.keys() {
        if !keep.contains(uid) {
            removed.push(*uid);
        }
    }
    RegionChanges { added, removed }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::{AraLink, Clip, ClipKind, InstrumentKind};

    use std::collections::{BTreeMap, BTreeSet};

    #[derive(Clone, Debug, Default)]
    struct MemBinding {
        doc: u64,
        channel: u64,
        regions: BTreeSet<u64>,
        prepared: bool,
    }

    /// A complete in-memory ARA backend: documents, channels, regions, bindings and their renderer sets.
    #[derive(Default)]
    struct Fake {
        next: u64,
        calls: Vec<String>,
        restore: Vec<String>,
        selection: Vec<Selection>,
        installed: bool,
        refuse: bool,
        rejected_archive: bool,
        incomplete: bool,
        docs: BTreeMap<u64, String>,
        /// channel -> document
        channels: BTreeMap<u64, u64>,
        /// region -> (channel, properties)
        regions: BTreeMap<u64, (u64, RegionProps)>,
        bindings: BTreeMap<u64, MemBinding>,
        /// binding -> the play-head map it was given
        maps: BTreeMap<u64, TimeMap>,
        /// open begin_edit calls (must be 0 between syncs)
        edits_open: i32,
    }

    impl Fake {
        fn id(&mut self) -> u64 {
            self.next += 1;
            self.next
        }
        fn log(&mut self, what: impl Into<String>) {
            self.calls.push(what.into());
        }
    }

    impl AraBackend for Fake {
        fn find_plugin(&mut self, plugin_id: &str) -> Option<String> {
            self.installed.then(|| format!("name of {plugin_id}"))
        }
        fn open_document(&mut self, plugin_id: &str, _plugin_name: &str) -> Result<u64, String> {
            let id = self.id();
            self.docs.insert(id, plugin_id.to_owned());
            Ok(id)
        }
        fn document_info(&mut self, _doc: u64) -> DocumentInfo {
            DocumentInfo { time_stretch: true, archive_id: "archive-id".to_owned(), analyzeable: vec![1] }
        }
        fn drop_document(&mut self, doc: u64) {
            self.log(format!("drop document {doc}"));
            self.docs.remove(&doc);
            let channels: Vec<u64> = self.channels.iter().filter(|(_, d)| **d == doc).map(|(c, _)| *c).collect();
            for channel in channels {
                self.channels.remove(&channel);
                self.regions.retain(|_, (c, _)| *c != channel);
                self.bindings.retain(|_, b| b.channel != channel);
            }
        }
        fn begin_edit(&mut self, doc: u64) {
            self.log(format!("begin {doc}"));
            self.edits_open += 1;
        }
        fn end_edit(&mut self, doc: u64) {
            self.log(format!("end {doc}"));
            self.edits_open -= 1;
        }
        fn make_channel(&mut self, doc: u64, def: &ChannelDef, order: i32) -> Result<u64, String> {
            self.log(format!("channel {} order {order}", def.uid));
            let id = self.id();
            self.channels.insert(id, doc);
            Ok(id)
        }
        fn sequence_of(&mut self, channel: u64) -> u64 {
            channel + 1000
        }
        fn sample_seconds(&mut self, _channel: u64) -> f64 {
            10.0
        }
        fn drop_channel(&mut self, _doc: u64, channel: u64) {
            self.log(format!("drop channel {channel}"));
            self.channels.remove(&channel);
            self.regions.retain(|_, (c, _)| *c != channel);
            self.bindings.retain(|_, b| b.channel != channel);
        }
        fn create_region(&mut self, _doc: u64, channel: u64, props: &RegionProps) -> u64 {
            self.log(format!("create region {} {}", props.start_in_playback, props.duration_in_playback));
            let id = self.id();
            self.regions.insert(id, (channel, props.clone()));
            id
        }
        fn update_region(&mut self, _doc: u64, region: u64, props: &RegionProps) {
            self.log(format!("update region {region}"));
            if let Some((_, p)) = self.regions.get_mut(&region) {
                *p = props.clone();
            }
        }
        fn remove_region(&mut self, _doc: u64, region: u64) {
            self.log(format!("remove region {region}"));
            self.regions.remove(&region);
            for b in self.bindings.values_mut() {
                b.regions.remove(&region);
            }
        }
        fn bind(&mut self, doc: u64, channel: u64, _sample_rate: f64) -> Result<u64, String> {
            if self.refuse {
                return Err("refused".to_owned());
            }
            self.log(format!("bind {channel}"));
            let id = self.id();
            self.bindings.insert(id, MemBinding { doc, channel, regions: BTreeSet::new(), prepared: true });
            Ok(id)
        }
        fn release(&mut self, binding: u64) {
            self.log(format!("release {binding}"));
            if let Some(b) = self.bindings.get_mut(&binding) {
                b.prepared = false;
            }
        }
        fn prepare(&mut self, binding: u64, _sample_rate: f64) {
            self.log(format!("prepare {binding}"));
            if let Some(b) = self.bindings.get_mut(&binding) {
                b.prepared = true;
            }
        }
        fn add_region_to_renderers(&mut self, binding: u64, region: u64) {
            self.log(format!("renderer {binding} gets {region}"));
            if let Some(b) = self.bindings.get_mut(&binding) {
                b.regions.insert(region);
            }
        }
        fn restore_archive(&mut self, _doc: u64, archive: &AraDocumentArchive) -> RestoreOutcome {
            self.restore.push(archive.archive.clone());
            if self.rejected_archive { RestoreOutcome::Rejected } else { RestoreOutcome::Restored }
        }
        fn store_archive(&mut self, _doc: u64) -> Option<String> {
            Some("saved".to_owned())
        }
        fn update_musical_context(&mut self, doc: u64) {
            self.log(format!("musical context {doc}"));
        }
        fn set_play_head_map(&mut self, binding: u64, map: &TimeMap) {
            self.log(format!("map {binding}"));
            self.maps.insert(binding, map.clone());
        }
        fn notify_model_updates(&mut self, _doc: u64) {}
        fn is_audio_source_content_analysis_incomplete(&mut self, _channel: u64, _content: i32) -> bool {
            self.incomplete
        }
        fn notify_selection(&mut self, _binding: u64, selection: &Selection) -> bool {
            self.selection.push(selection.clone());
            true
        }
    }

    fn song_with_ara_clip() -> Song {
        let mut s = Song::default();
        s.bpm = 120.0;
        s.channels.push(ChannelDef {
            instrument: InstrumentKind::AudioClip,
            uid: 77,
            name: "Vocal".to_owned(),
            sample_path: "vocal.wav".to_owned(),
            ara: AraLink { plugin_id: "VST3-Melodyne-1234".to_owned(), plugin_name: "Melodyne".to_owned() },
            ..ChannelDef::default()
        });
        s.playlist.push(Clip { kind: ClipKind::Audio, channel: 0, start: 0, length: 1920, uid: 1, ..Clip::default() });
        s
    }

    fn session() -> Session<Fake> {
        let mut fake = Fake::default();
        fake.installed = true;
        Session::new(fake)
    }

    #[test]
    fn ara_plugins_are_the_ara_ones_by_name() {
        // AraHost::araPlugins: only plugins with an ARA extension, in natural name order
        let plugins = vec![
            ("Synth 10".to_owned(), true),
            ("Synth 2".to_owned(), true),
            ("Other".to_owned(), false),
            ("alpha".to_owned(), true),
        ];
        let filtered = ara_plugins(plugins, |p| &p.0, |p| p.1);
        let names: Vec<&str> = filtered.iter().map(|p| p.0.as_str()).collect();
        assert_eq!(names, vec!["alpha", "Synth 2", "Synth 10"]);
        assert!(ara_plugins(Vec::<(String, bool)>::new(), |p| &p.0, |p| p.1).is_empty());
        assert!(Session::<Fake>::is_ara_plugin(true) && !Session::<Fake>::is_ara_plugin(false));
    }

    #[test]
    fn a_bound_instance_is_recognised_as_an_ara_instrument() {
        // AraHost::isAraInstrument: the instrument instrumentFor made, and nothing else
        let mut s = session();
        let song = song_with_ara_clip();
        let channel = song.channels.vec()[0].clone();
        s.sync(&song, 48_000.0);
        let instrument = s.instrument_for(&channel, 48_000.0).unwrap();
        assert!(s.is_ara_instrument(instrument));
        assert!(!s.is_ara_instrument(999_999));
        s.reset();
        assert!(!s.is_ara_instrument(instrument));
    }

    #[test]
    fn sync_makes_the_document_channel_region_and_binding() {
        let mut s = session();
        s.sync(&song_with_ara_clip(), 48_000.0);
        assert_eq!(s.document_count(), 1);
        assert_eq!(s.instance_count(), 1);
        let calls = &s.backend().calls;
        assert!(calls.iter().any(|c| c.starts_with("channel 77 order 0")));
        assert!(calls.iter().any(|c| c == "create region 0 1"));
        assert!(calls.iter().any(|c| c.starts_with("bind ")));
        assert!(calls.iter().any(|c| c.starts_with("renderer ")));
        // every edit is balanced
        let begins = calls.iter().filter(|c| c.starts_with("begin ")).count();
        let ends = calls.iter().filter(|c| c.starts_with("end ")).count();
        assert_eq!(begins, ends);
    }

    #[test]
    fn a_second_sync_changes_nothing_and_a_moved_clip_updates() {
        let mut s = session();
        let mut song = song_with_ara_clip();
        s.sync(&song, 48_000.0);
        let before = s.backend().calls.len();
        s.sync(&song, 48_000.0);
        // the edit guard wraps every sync; nothing else happens
        assert_eq!(s.backend().calls.len(), before + 2, "{:?}", s.backend().calls);
        assert!(!s.backend().calls[before..].iter().any(|c| c.starts_with("create") || c.starts_with("update") || c.starts_with("remove") || c.starts_with("bind")));
        song.playlist.edit()[0].start = 1920;
        s.sync(&song, 48_000.0);
        assert!(s.backend().calls.iter().any(|c| c.starts_with("update region ")));
    }

    #[test]
    fn a_removed_clip_is_removed_from_the_renderers_around_a_release() {
        let mut s = session();
        let mut song = song_with_ara_clip();
        s.sync(&song, 48_000.0);
        song.playlist.edit().clear();
        s.sync(&song, 48_000.0);
        let calls = &s.backend().calls;
        let release = calls.iter().rposition(|c| c.starts_with("release ")).unwrap();
        let remove = calls.iter().rposition(|c| c.starts_with("remove region ")).unwrap();
        let prepare = calls.iter().rposition(|c| c.starts_with("prepare ")).unwrap();
        assert!(release < remove && remove < prepare);
    }

    #[test]
    fn a_channel_that_leaves_ara_drops_its_channel_and_document() {
        let mut s = session();
        let mut song = song_with_ara_clip();
        s.sync(&song, 48_000.0);
        song.channels.edit()[0].ara = AraLink::default();
        s.sync(&song, 48_000.0);
        assert_eq!(s.document_count(), 0);
        assert!(s.backend().calls.iter().any(|c| c.starts_with("drop channel ")));
        assert!(s.backend().calls.iter().any(|c| c.starts_with("drop document ")));
    }

    #[test]
    fn a_missing_plugin_is_not_retried_and_an_archive_is_restored_once() {
        let mut s = Session::new(Fake::default()); // not installed
        let mut song = song_with_ara_clip();
        song.ara_documents.push(AraDocumentArchive { plugin_id: "VST3-Melodyne-1234".to_owned(), archive: "abc".to_owned(), archive_id: String::new() });
        s.sync(&song, 48_000.0);
        assert_eq!(s.document_count(), 0);
        assert_eq!(s.error(), Some("Melodyne: not installed"));
        // (not failed for good: the plugin list may still be loading)
        assert_eq!(s.failed_plugins().count(), 0);
        s.backend_mut().installed = true;
        s.sync(&song, 48_000.0);
        assert_eq!(s.document_count(), 1);
        assert_eq!(s.backend().restore, vec!["abc".to_owned()]);
        // and the pending archive is gone: a second document sync does not restore it again
        let restores = s.backend().restore.len();
        s.sync(&song, 48_000.0);
        assert_eq!(s.backend().restore.len(), restores);
    }

    #[test]
    fn a_rejected_archive_is_reported_and_archives_keep_the_pending_ones() {
        let mut s = session();
        s.backend_mut().rejected_archive = true;
        let mut song = song_with_ara_clip();
        song.ara_documents.push(AraDocumentArchive { plugin_id: "VST3-Melodyne-1234".to_owned(), archive: "abc".to_owned(), archive_id: String::new() });
        s.sync(&song, 48_000.0);
        assert!(s.error().unwrap().contains("saved edits could not be read"));
        let archives = s.archives();
        assert_eq!(archives.len(), 1);
        assert_eq!(archives[0].archive, "saved");
        assert_eq!(archives[0].archive_id, "archive-id");
        // a document that is not made keeps the project's archive
        let mut other = session();
        other.pending_archives.push(AraDocumentArchive { plugin_id: "x".to_owned(), archive: "kept".to_owned(), archive_id: "id".to_owned() });
        assert_eq!(other.archives(), vec![AraDocumentArchive { plugin_id: "x".to_owned(), archive: "kept".to_owned(), archive_id: "id".to_owned() }]);
    }

    #[test]
    fn a_tempo_change_updates_the_context_and_the_play_head() {
        let mut s = session();
        let mut song = song_with_ara_clip();
        s.sync(&song, 48_000.0);
        let before = s.backend().calls.iter().filter(|c| c.starts_with("musical context ")).count();
        song.bpm = 90.0;
        s.sync(&song, 48_000.0);
        assert!(s.backend().calls.iter().filter(|c| c.starts_with("musical context ")).count() > before);
        assert!(s.backend().calls.iter().any(|c| c.starts_with("map ")));
    }

    #[test]
    fn a_refused_binding_is_an_error() {
        let mut s = session();
        s.backend_mut().refuse = true;
        s.sync(&song_with_ara_clip(), 48_000.0);
        assert_eq!(s.error(), Some("refused"));
        assert_eq!(s.instance_count(), 0);
    }

    #[test]
    fn editor_selections_list_the_channels_regions() {
        let mut s = session();
        s.sync(&song_with_ara_clip(), 48_000.0);
        assert!(s.show_in_editor(77, &[]));
        assert_eq!(s.backend().selection[0].playback_regions.len(), 1);
        assert_eq!(s.backend().selection[0].region_sequences.len(), 1);
        assert!(s.show_in_editor(77, &[999]));
        assert!(s.backend().selection[1].playback_regions.is_empty());
        assert!(!s.show_in_editor(999, &[])); // no such channel
        assert!(s.show_channels_in_editor(77, &[77]));
        assert_eq!(s.backend().selection[2].playback_regions.len(), 1);
        assert_eq!(s.backend().selection[2].region_sequences.len(), 1);
    }

    #[test]
    fn analysis_polling_and_instruments() {
        let mut s = session();
        let song = song_with_ara_clip();
        s.sync(&song, 48_000.0);
        s.backend_mut().incomplete = true;
        assert!(s.analysing());
        s.backend_mut().incomplete = false;
        assert!(!s.analysing());

        let channel = &song.channels.vec()[0];
        let binding = s.instrument_for(channel, 44_100.0).unwrap();
        assert!(s.backend().calls.iter().any(|c| c == &format!("release {binding}")));
        assert!(s.backend().calls.iter().any(|c| c == &format!("prepare {binding}")));
        assert_eq!(s.plugin_of(77), Some(binding));
        assert_eq!(s.owner_of(77), Some(binding));
        assert_eq!(s.instrument_for(channel, 44_100.0), Some(binding)); // same rate: no release
    }

    #[test]
    fn audio_access_reads_and_zero_fills() {
        let left = [0.5f32, -0.5, 0.25];
        let right = [1.0f32, 2.0];
        let sample = AudioSample { left: &left, right: &right, stereo: true };
        let mut l = [9.0f32; 4];
        let mut r = [9.0f32; 4];
        {
            let mut bufs = [AudioBuffer::F32(&mut l), AudioBuffer::F32(&mut r)];
            assert!(read_audio_samples(Some(&sample), 1, 3, &mut bufs));
        }
        assert_eq!(l, [-0.5, 0.25, 0.0, 9.0]);
        assert_eq!(r, [2.0, 0.0, 0.0, 9.0]);
        let mut d = [9.0f64; 2];
        {
            let mut bufs = [AudioBuffer::F64(&mut d)];
            assert!(read_audio_samples(Some(&sample), 0, 2, &mut bufs));
        }
        assert_eq!(d, [0.5, -0.5]);
        // a mono sample feeds one channel; refusals
        let mono = AudioSample { left: &left, right: &[], stereo: false };
        let mut m = [0.0f32; 2];
        {
            let mut bufs = [AudioBuffer::F32(&mut m)];
            assert!(read_audio_samples(Some(&mono), 0, 2, &mut bufs));
        }
        assert_eq!(m, [0.5, -0.5]);
        let mut one = [0.0f32; 1];
        assert!(!read_audio_samples(None, 0, 1, &mut [AudioBuffer::F32(&mut one)]));
        assert!(!read_audio_samples(Some(&sample), -1, 1, &mut [AudioBuffer::F32(&mut one)]));
        assert!(!read_audio_samples(Some(&sample), 0, -1, &mut [AudioBuffer::F32(&mut one)]));
    }

    #[test]
    fn content_readers_copy_the_timeline() {
        let timeline = Timeline::default();
        assert!(musical_context_content_available(ContentType::TempoEntries));
        assert!(musical_context_content_available(ContentType::BarSignatures));
        let tempos = create_musical_context_reader(&timeline, ContentType::TempoEntries);
        assert_eq!(tempos.event_count(), 2);
        assert_eq!(tempos.tempo_at(1), Some(TempoEntry { seconds: 2.0, quarters: 4.0 }));
        assert_eq!(tempos.tempo_at(2), None);
        assert_eq!(tempos.bar_at(0), None);
        let bars = create_musical_context_reader(&timeline, ContentType::BarSignatures);
        assert_eq!(bars.event_count(), 1);
        assert_eq!(bars.bar_at(0), Some(BarSignature::default()));
        assert_eq!(bars.tempo_at(0), None);
    }

    #[test]
    fn model_updates_and_playback_requests() {
        let mut updates = ModelUpdates::default();
        let mut analysing = false;
        updates.audio_source_analysis_progress(&mut analysing, false);
        assert!(analysing);
        updates.audio_source_analysis_progress(&mut analysing, true);
        assert!(!analysing);
        updates.audio_modification_content_changed();
        assert_eq!(updates.edits, 1);

        let mut playback = Playback::default();
        playback.request_start();
        playback.request_set_position(2.5);
        playback.request_stop();
        assert_eq!(playback.take(), vec![PlaybackRequest::Start, PlaybackRequest::SetPosition(2.5), PlaybackRequest::Stop]);
        assert!(playback.take().is_empty());
    }

    #[test]
    fn the_memory_backend_runs_the_whole_state_machine_end_to_end() {
        let mut s = session();
        let mut song = song_with_ara_clip();
        s.sync(&song, 48_000.0);
        {
            let f = s.backend();
            assert_eq!(f.docs.len(), 1);
            assert_eq!(f.channels.len(), 1);
            assert_eq!(f.regions.len(), 1);
            assert_eq!(f.bindings.len(), 1);
            let b = f.bindings.values().next().unwrap();
            assert_eq!(b.doc, *f.docs.keys().next().unwrap());
            assert!(b.prepared);
            assert_eq!(b.regions.len(), 1);
            assert_eq!(f.edits_open, 0);
        }
        // moving the clip updates the region in place
        let region = *s.backend().regions.keys().next().unwrap();
        song.playlist.edit()[0].start = 1920;
        s.sync(&song, 48_000.0);
        assert_eq!(s.backend().regions.len(), 1);
        assert_eq!(s.backend().regions[&region].1.start_in_playback, 1.0);
        // removing the clip removes the region; the instance is released and prepared again
        song.playlist.edit().clear();
        s.sync(&song, 48_000.0);
        assert!(s.backend().regions.is_empty());
        let b = s.backend().bindings.values().next().unwrap();
        assert!(b.prepared);
        assert!(b.regions.is_empty());
        assert_eq!(s.backend().edits_open, 0);
        // a tempo change reaches the play head
        song.bpm = 90.0;
        s.sync(&song, 48_000.0);
        let binding = *s.backend().bindings.keys().next().unwrap();
        assert_eq!(s.backend().maps[&binding].seconds_at(1920.0), 120.0 / 90.0); // 1920 ticks = two beats
        // a channel that leaves ARA takes its instance, channel and document with it
        song.channels.edit()[0].ara = AraLink::default();
        s.sync(&song, 48_000.0);
        let f = s.backend();
        assert!(f.docs.is_empty() && f.channels.is_empty() && f.bindings.is_empty() && f.regions.is_empty());
        assert_eq!(f.edits_open, 0);
    }

    #[test]
    fn region_properties_follow_stretch_support() {
        let region = Region { play_start: 2.0, play_duration: 1.0, source_start: 0.5, source_duration: 0.5, ..Region::default() };
        let stretched = region_props(&region, true, "Vocal");
        assert!(stretched.time_stretch);
        assert_eq!(stretched.start_in_modification, 0.5);
        assert_eq!(stretched.duration_in_modification, 0.5);
        assert_eq!(stretched.start_in_playback, 2.0);
        assert_eq!(stretched.duration_in_playback, 1.0);
        let plain = region_props(&region, false, "Vocal");
        assert!(!plain.time_stretch);
        assert_eq!(plain.duration_in_modification, 1.0);
    }
}

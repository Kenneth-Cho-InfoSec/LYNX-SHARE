//! The ARA SDK / document-controller side of the ARA host boundary: documented traits plus a complete in-memory
//! implementation used by the tests. Port of the portable interfaces of `src/engine/AraHost.cpp`.
//!
//! The C++ uses JUCE's `ARAHostDocumentController` and Celemony's ARA host model objects. Here:
//! - [`AraDocument`] / [`AraBinding`]: the document controller and a bound plugin instance;
//! - [`AraPluginHost`]: loading the plugin and making its document;
//! - [`AudioAccess`] / [`AudioReader`]: the host's audio reader for a source's sample;
//! - [`ContentAccess`] / [`ContentReader`]: the musical context's tempo entries and bar signatures;
//! - [`ModelUpdates`]: the plugin's analysis and edit notifications;
//! - [`Archiving`] with [`ArchiveReader`] / [`ArchiveWriter`]: the document's saved edits;
//! - [`Renderer`]: a renderer's playback region registry;
//! - [`PluginInstance`]: a bound instance and its roles;
//! - [`RegionSequence`]: a channel's region sequence;
//! - [`Playback`] / [`PlaybackController`]: the plugin's transport requests.
//!
//! [`MemorySdk`] implements them all over an in-memory model (sources, modifications, sequences, regions, bindings).
//! It is the executable model of the ARA SDK side; the C ABI objects themselves are glue.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use lynx_core::song::ChannelDef;
use lynx_plugin_c::ara_regions::{BarSignature, TempoEntry, TimeMap};

use crate::ara_documents::PlaybackRegionProps;

// ---------------------------------------------------------------------------------------------------------------
// The host boundary (AraHost.h)

/// `ARA::kARAPlaybackRendererRole`.
pub const ROLE_PLAYBACK_RENDERER: u32 = 1 << 0;
/// `ARA::kARAEditorRendererRole`.
pub const ROLE_EDITOR_RENDERER: u32 = 1 << 1;
/// `ARA::kARAEditorViewRole`.
pub const ROLE_EDITOR_VIEW: u32 = 1 << 2;
/// The roles a channel's bound instance gets (playback renderer, editor renderer, editor view).
pub const ALL_ROLES: u32 = ROLE_PLAYBACK_RENDERER | ROLE_EDITOR_RENDERER | ROLE_EDITOR_VIEW;

/// `ARA::kARAContentTypeTempoEntries`.
pub const CONTENT_TEMPO_ENTRIES: u32 = 20;
/// `ARA::kARAContentTypeBarSignatures`.
pub const CONTENT_BAR_SIGNATURES: u32 = 21;

/// `ARA::kARAPlaybackTransformationTimestretch`.
pub const TRANSFORMATION_TIMESTRETCH: u32 = 1 << 0;

/// One channel's model objects in a document (the C++ `Chan`'s `source`, `modification` and `sequence`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChannelObjects {
    pub source_id: String,
    pub modification_id: String,
    pub sequence_id: String,
}

/// What an editor view is told to show (`ARA::ARAViewSelection`), by clip uid and region sequence id.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ViewSelection {
    pub playback_regions: Vec<u64>,
    pub region_sequences: Vec<String>,
}

/// The ARA document controller and the model objects it owns. Every method is called on the message thread, inside a
/// model edit where the C++ opens one.
pub trait AraDocument {
    /// The plugin factory's document archive id (`documentArchiveID`).
    fn archive_id(&self) -> String;
    /// The playback transformations the plugin supports (`supportedPlaybackTransformationFlags`).
    fn supported_transformations(&self) -> u32;
    /// What the plugin analyses (`analyzeableContentTypes`).
    fn analyzeable_content_types(&self) -> Vec<u32>;
    fn create_musical_context(&mut self, name: &str);
    fn set_timeline(&mut self, tempos: &[TempoEntry], bars: &[BarSignature]);
    /// The channel's `AudioSource`, `AudioModification` and `RegionSequence`; None when the sample is not loaded.
    fn make_channel(&mut self, def: &ChannelDef, order: i32) -> Option<ChannelObjects>;
    fn add_region(&mut self, channel_uid: u64, clip_uid: u64, props: &PlaybackRegionProps);
    fn update_region(&mut self, channel_uid: u64, clip_uid: u64, props: &PlaybackRegionProps);
    fn remove_region(&mut self, channel_uid: u64, clip_uid: u64);
    /// The channel's model objects go (its source, modification and sequence).
    fn remove_channel(&mut self, channel_uid: u64);
    /// Gives the document its saved edits back; false when the plugin could not read them.
    fn restore_archive(&mut self, data: &[u8], archive_id: &str) -> bool;
    /// The document's edits as the plugin writes them; None when it cannot.
    fn store_archive(&mut self) -> Option<Vec<u8>>;
    /// Binds a plugin instance to this document with `roles`; the binding adds the channel's existing regions.
    fn bind(&mut self, channel_uid: u64, roles: u32) -> Option<Box<dyn AraBinding>>;
    /// ARA's heartbeat: the plugin reports its analysis and edits.
    fn notify_model_updates(&mut self);
    fn is_analysis_incomplete(&self, channel_uid: u64, content: u32) -> bool;
    /// The controller and its model objects are destroyed (after every binding).
    fn destroy(&mut self);
}

/// One bound plugin instance (the C++ `Binding`): the channel's instrument renders with it, its window shows its
/// editor.
pub trait AraBinding {
    fn add_to_renderers(&mut self, clip_uid: u64);
    fn remove_from_renderers(&mut self, clip_uid: u64);
    /// Unprepared (the audio thread kept out): the renderers are released.
    fn release(&mut self);
    /// Prepared again after a region change.
    fn prepare(&mut self);
    fn is_ready(&self) -> bool;
    /// The tempo map the play head reads (under the plugin's callback lock in the C++).
    fn set_time_map(&mut self, map: &TimeMap);
    /// Stores whether the plugin's editor is open (the heartbeat reads it on the message thread).
    fn set_editor_open(&mut self, open: bool);
    fn editor_open(&self) -> bool;
    /// Tells the editor view what to show; false when it has no editor view.
    fn notify_selection(&mut self, selection: &ViewSelection) -> bool;
    fn latency_samples(&self) -> i32;
}

/// The plugin side the host asks for documents: find the ARA plugin, load it and make its document controller.
pub trait AraPluginHost {
    /// Err is the reason, logged and shown (`"<name>: not installed"`, `"no ARA"`, ...).
    fn create_document(&mut self, plugin_id: &str, plugin_name: &str) -> Result<Box<dyn AraDocument>, String>;
    /// The sample's length in seconds (the C++ `SampleProvider`); 0 = unknown.
    fn sample_seconds(&mut self, _path: &str) -> f64 {
        0.0
    }
}

/// The ARA plugin's own transport request (Melodyne's play / stop / position).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PlaybackRequest {
    Start,
    Stop,
    /// move to this second on the timeline
    SetPosition(f64),
}

/// The ARA playback controller: requests are posted for the message thread and dropped once the document is gone
/// (the C++ `Playback` with its shared `alive` flag).
#[derive(Clone, Debug, PartialEq)]
pub struct PlaybackController {
    alive: bool,
    queued: Vec<PlaybackRequest>,
}

impl Default for PlaybackController {
    fn default() -> Self {
        Self::new()
    }
}

impl PlaybackController {
    pub fn new() -> Self {
        Self { alive: true, queued: Vec::new() }
    }

    pub fn request(&mut self, request: PlaybackRequest) {
        if self.alive {
            self.queued.push(request);
        }
    }

    /// Takes what was posted (the message thread's dispatch).
    pub fn dispatch(&mut self) -> Vec<PlaybackRequest> {
        std::mem::take(&mut self.queued)
    }

    pub fn alive(&self) -> bool {
        self.alive
    }

    /// The document is gone: later requests do nothing and posted ones are dropped.
    pub fn kill(&mut self) {
        self.alive = false;
        self.queued.clear();
    }
}

/// A model object id (an ARA host ref in the C++).
pub type ObjectId = u64;

// ---------------------------------------------------------------------------------------------------------------
// Audio access

/// An immutable sample a plugin reads.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SampleData {
    pub left: Vec<f32>,
    pub right: Vec<f32>,
    pub sample_rate: f64,
}

impl SampleData {
    pub fn frames(&self) -> usize {
        self.left.len()
    }
    pub fn is_stereo(&self) -> bool {
        !self.right.is_empty()
    }
}

/// One host buffer: the type the plugin asked for.
pub enum AudioBuffer<'a> {
    F32(&'a mut [f32]),
    F64(&'a mut [f64]),
}

impl AudioBuffer<'_> {
    pub fn len(&self) -> usize {
        match self {
            AudioBuffer::F32(b) => b.len(),
            AudioBuffer::F64(b) => b.len(),
        }
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn write(&mut self, index: usize, value: f64) {
        match self {
            AudioBuffer::F32(b) => b[index] = value as f32,
            AudioBuffer::F64(b) => b[index] = value,
        }
    }
}

/// The host's audio reader (`ARA::Host::AudioAccessControllerInterface` reader).
pub trait AudioReader {
    /// Reads from `position` frames into the buffers (one per channel of the sample); false for a negative
    /// position or a buffer type the reader was not made for. Frames past the sample read as silence (the C++
    /// `readAudioSamples`).
    fn read(&mut self, position: i64, buffers: &mut [AudioBuffer<'_>]) -> bool;
}

pub trait AudioAccess {
    fn create_audio_reader(&mut self, source: ObjectId, use_64_bit_samples: bool) -> Option<Box<dyn AudioReader>>;
    fn destroy_audio_reader(&mut self, reader: Box<dyn AudioReader>);
}

// ---------------------------------------------------------------------------------------------------------------
// Content access

/// The musical context content the host provides.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ContentType {
    TempoEntries,
    BarSignatures,
}

impl ContentType {
    pub fn from_ara(value: u32) -> Option<Self> {
        match value {
            CONTENT_TEMPO_ENTRIES => Some(Self::TempoEntries),
            CONTENT_BAR_SIGNATURES => Some(Self::BarSignatures),
            _ => None,
        }
    }
    pub fn ara(self) -> u32 {
        match self {
            Self::TempoEntries => CONTENT_TEMPO_ENTRIES,
            Self::BarSignatures => CONTENT_BAR_SIGNATURES,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContentGrade {
    Initial,
    Approved,
}

/// One content reader (`ARA::Host::ContentAccessControllerInterface` reader): tempo entries or bar signatures.
pub trait ContentReader {
    fn content(&self) -> ContentType;
    fn event_count(&self) -> i32;
    fn tempo_at(&self, index: i32) -> Option<TempoEntry>;
    fn bar_at(&self, index: i32) -> Option<BarSignature>;
}

pub trait ContentAccess {
    fn musical_context_available(&self, content: ContentType) -> bool;
    fn musical_context_grade(&self, content: ContentType) -> ContentGrade;
    fn create_musical_context_reader(&self, content: ContentType) -> Option<Box<dyn ContentReader>>;
    fn audio_source_available(&self, content: ContentType) -> bool;
    fn audio_source_grade(&self, content: ContentType) -> ContentGrade;
    fn create_audio_source_reader(&self, content: ContentType) -> Option<Box<dyn ContentReader>>;
}

// ---------------------------------------------------------------------------------------------------------------
// Model updates

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnalysisProgress {
    Started,
    Completed,
}

/// The plugin's model notifications (`ARA::Host::ModelUpdateControllerInterface`).
pub trait ModelUpdates {
    fn audio_source_analysis_progress(&mut self, source: ObjectId, state: AnalysisProgress);
    fn audio_modification_content_changed(&mut self);
    fn playback_region_content_changed(&mut self);
    /// How many modification changes were reported (the C++ counts only those; a region change is a no-op there).
    fn edits(&self) -> u64;
}

// ---------------------------------------------------------------------------------------------------------------
// Archiving

/// The archive being read (the C++ `ArchiveIn`): the bytes and the plugin's document archive id.
pub trait ArchiveReader {
    fn size(&self) -> usize;
    fn read(&mut self, position: usize, length: usize) -> Option<Vec<u8>>;
    fn document_archive_id(&self) -> String;
}

/// The archive being written (the C++ `juce::MemoryOutputStream`).
pub trait ArchiveWriter {
    fn write(&mut self, position: usize, data: &[u8]) -> bool;
}

/// The host's archiving controller (`ARA::Host::ArchivingControllerInterface`).
pub trait Archiving {
    fn archive_size(&self, reader: &dyn ArchiveReader) -> usize;
    fn read_bytes(&self, reader: &mut dyn ArchiveReader, position: usize, length: usize) -> Option<Vec<u8>>;
    fn write_bytes(&self, writer: &mut dyn ArchiveWriter, position: usize, data: &[u8]) -> bool;
    fn document_archive_id(&self, reader: &dyn ArchiveReader) -> String;
}

// ---------------------------------------------------------------------------------------------------------------
// Renderers, instances, sequences

/// A renderer's playback region registry.
pub trait Renderer {
    fn add(&mut self, region: ObjectId);
    fn remove(&mut self, region: ObjectId);
    fn regions(&self) -> Vec<ObjectId>;
}

/// A bound plugin instance.
pub trait PluginInstance {
    fn id(&self) -> &str;
    fn roles(&self) -> u32;
    fn prepare(&mut self);
    fn release(&mut self);
    fn is_prepared(&self) -> bool;
    fn latency_samples(&self) -> i32;
    /// Processes `frames`; returns how many were rendered (0 when not prepared).
    fn process(&mut self, frames: usize) -> usize;
}

/// A channel's region sequence.
pub trait RegionSequence {
    fn id(&self) -> ObjectId;
    fn persistent_id(&self) -> &str;
    fn order(&self) -> i32;
}

// ---------------------------------------------------------------------------------------------------------------
// The in-memory SDK

#[derive(Clone, Debug, PartialEq)]
pub struct AudioSource {
    pub id: ObjectId,
    pub persistent_id: String,
    pub name: String,
    pub sample_path: String,
    pub sample: SampleData,
    pub analysing: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioModification {
    pub id: ObjectId,
    pub persistent_id: String,
    pub source: ObjectId,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemorySequence {
    pub id: ObjectId,
    pub persistent_id: String,
    pub order: i32,
    pub name: String,
}

impl RegionSequence for MemorySequence {
    fn id(&self) -> ObjectId {
        self.id
    }
    fn persistent_id(&self) -> &str {
        &self.persistent_id
    }
    fn order(&self) -> i32 {
        self.order
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct MemoryRegion {
    pub id: ObjectId,
    pub channel: u64,
    pub clip_uid: u64,
    pub sequence: ObjectId,
    pub modification: ObjectId,
    pub props: PlaybackRegionProps,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct MemoryChannel {
    source: ObjectId,
    modification: ObjectId,
    sequence: ObjectId,
    order: i32,
    name: String,
}

struct MemoryInner {
    log: Vec<String>,
    archive_id: String,
    transformations: u32,
    analyzeable: Vec<u32>,
    bind_ok: bool,
    restore_ok: bool,
    store: Option<Vec<u8>>,
    fail: Option<String>,
    samples: BTreeMap<String, SampleData>,
    sources: BTreeMap<ObjectId, AudioSource>,
    modifications: BTreeMap<ObjectId, AudioModification>,
    sequences: BTreeMap<ObjectId, MemorySequence>,
    regions: BTreeMap<ObjectId, MemoryRegion>,
    channels: BTreeMap<u64, MemoryChannel>,
    /// per channel: the playback and editor renderer region ids
    bindings: BTreeMap<u64, (Vec<ObjectId>, Vec<ObjectId>)>,
    timeline: (Vec<TempoEntry>, Vec<BarSignature>),
    analysis: BTreeSet<(u64, u32)>,
    restored: Vec<(Vec<u8>, String)>,
    edits: u64,
    notified: u64,
    destroyed: bool,
    next_id: ObjectId,
}

impl Default for MemoryInner {
    fn default() -> Self {
        Self {
            log: Vec::new(),
            archive_id: "memory-archive".to_owned(),
            transformations: TRANSFORMATION_TIMESTRETCH,
            analyzeable: vec![CONTENT_TEMPO_ENTRIES],
            bind_ok: true,
            restore_ok: true,
            store: None,
            fail: None,
            samples: BTreeMap::new(),
            sources: BTreeMap::new(),
            modifications: BTreeMap::new(),
            sequences: BTreeMap::new(),
            regions: BTreeMap::new(),
            channels: BTreeMap::new(),
            bindings: BTreeMap::new(),
            timeline: (Vec::new(), Vec::new()),
            analysis: BTreeSet::new(),
            restored: Vec::new(),
            edits: 0,
            notified: 0,
            destroyed: false,
            next_id: 1,
        }
    }
}

impl MemoryInner {
    fn id(&mut self) -> ObjectId {
        let id = self.next_id;
        self.next_id += 1;
        id
    }
    fn push(&mut self, line: impl Into<String>) {
        self.log.push(line.into());
    }
}

/// A shared in-memory ARA SDK: the factory / settings, and what the documents did.
#[derive(Clone, Default)]
pub struct MemorySdk {
    inner: Rc<RefCell<MemoryInner>>,
}

impl MemorySdk {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn log(&self) -> Vec<String> {
        self.inner.borrow().log.clone()
    }

    pub fn has(&self, line: &str) -> bool {
        self.inner.borrow().log.iter().any(|l| l == line)
    }

    pub fn set_archive_id(&self, id: &str) {
        self.inner.borrow_mut().archive_id = id.to_owned();
    }
    pub fn set_transformations(&self, flags: u32) {
        self.inner.borrow_mut().transformations = flags;
    }
    pub fn set_analyzeable(&self, types: Vec<u32>) {
        self.inner.borrow_mut().analyzeable = types;
    }
    pub fn set_bind_ok(&self, ok: bool) {
        self.inner.borrow_mut().bind_ok = ok;
    }
    pub fn set_restore_ok(&self, ok: bool) {
        self.inner.borrow_mut().restore_ok = ok;
    }
    pub fn set_store(&self, data: Option<Vec<u8>>) {
        self.inner.borrow_mut().store = data;
    }
    pub fn set_fail(&self, why: Option<String>) {
        self.inner.borrow_mut().fail = why;
    }
    pub fn add_sample(&self, path: &str, sample: SampleData) {
        self.inner.borrow_mut().samples.insert(path.to_owned(), sample);
    }
    pub fn set_analysis(&self, channel: u64, content: u32, incomplete: bool) {
        let mut inner = self.inner.borrow_mut();
        if incomplete {
            inner.analysis.insert((channel, content));
        } else {
            inner.analysis.remove(&(channel, content));
        }
    }

    pub fn sources(&self) -> usize {
        self.inner.borrow().sources.len()
    }
    pub fn modifications(&self) -> usize {
        self.inner.borrow().modifications.len()
    }
    pub fn sequences(&self) -> usize {
        self.inner.borrow().sequences.len()
    }
    pub fn regions(&self) -> usize {
        self.inner.borrow().regions.len()
    }
    pub fn bindings(&self) -> usize {
        self.inner.borrow().bindings.len()
    }
    pub fn restored(&self) -> Vec<(Vec<u8>, String)> {
        self.inner.borrow().restored.clone()
    }
    pub fn timeline(&self) -> (Vec<TempoEntry>, Vec<BarSignature>) {
        self.inner.borrow().timeline.clone()
    }
    pub fn renderer_regions(&self, channel: u64) -> (Vec<ObjectId>, Vec<ObjectId>) {
        self.inner.borrow().bindings.get(&channel).cloned().unwrap_or_default()
    }
    pub fn edits(&self) -> u64 {
        self.inner.borrow().edits
    }
    pub fn notified(&self) -> u64 {
        self.inner.borrow().notified
    }
    pub fn destroyed(&self) -> bool {
        self.inner.borrow().destroyed
    }

    /// A document over this SDK.
    pub fn document(&self) -> MemoryDocument {
        MemoryDocument { sdk: self.clone() }
    }

    fn region_id(&self, channel: u64, clip: u64) -> Option<ObjectId> {
        self.inner.borrow().regions.values().find(|r| r.channel == channel && r.clip_uid == clip).map(|r| r.id)
    }
}

impl AraPluginHost for MemorySdk {
    fn create_document(&mut self, plugin_id: &str, plugin_name: &str) -> Result<Box<dyn AraDocument>, String> {
        let mut inner = self.inner.borrow_mut();
        inner.push(format!("create:{plugin_id}:{plugin_name}"));
        if let Some(why) = inner.fail.clone() {
            return Err(why);
        }
        drop(inner);
        Ok(Box::new(self.document()))
    }

    fn sample_seconds(&mut self, path: &str) -> f64 {
        let inner = self.inner.borrow();
        match inner.samples.get(path) {
            Some(sample) if sample.sample_rate > 0.0 => sample.frames() as f64 / sample.sample_rate,
            _ => 0.0,
        }
    }
}

/// A document over [`MemorySdk`].
#[derive(Clone)]
pub struct MemoryDocument {
    sdk: MemorySdk,
}

impl MemoryDocument {
    pub fn sdk(&self) -> &MemorySdk {
        &self.sdk
    }
}impl AudioAccess for MemoryDocument {
    fn create_audio_reader(&mut self, source: ObjectId, use_64_bit_samples: bool) -> Option<Box<dyn AudioReader>> {
        let sample = self.sdk.inner.borrow().sources.get(&source)?.sample.clone();
        Some(Box::new(MemoryAudioReader { sample, use_64_bit_samples }))
    }

    fn destroy_audio_reader(&mut self, reader: Box<dyn AudioReader>) {
        drop(reader);
        self.sdk.inner.borrow_mut().push("audio-reader-destroyed");
    }
}

/// A reader over a source's sample.
pub struct MemoryAudioReader {
    sample: SampleData,
    use_64_bit_samples: bool,
}

impl AudioReader for MemoryAudioReader {
    fn read(&mut self, position: i64, buffers: &mut [AudioBuffer<'_>]) -> bool {
        // `AudioAccess::readAudioSamples`: a negative position fails; frames past the sample read as 0.0, and
        // only the sample's channels (1 mono, 2 stereo) are written.
        if position < 0 {
            return false;
        }
        let channels: [&[f32]; 2] = [&self.sample.left, &self.sample.right];
        let written = if self.sample.is_stereo() { 2 } else { 1 };
        // The C++ trusts ARA to pass the reader's sample type; checked here before any buffer is touched, so a
        // mismatch cannot leave a half-written block.
        if buffers[..written.min(buffers.len())]
            .iter()
            .any(|b| matches!(b, AudioBuffer::F64(_)) != self.use_64_bit_samples)
        {
            return false;
        }
        let position = position as usize;
        for (index, buffer) in buffers.iter_mut().take(written).enumerate() {
            for i in 0..buffer.len() {
                // a position near i64::MAX is past the sample, not an overflow
                let v = position.checked_add(i).and_then(|at| channels[index].get(at)).copied().unwrap_or(0.0);
                buffer.write(i, f64::from(v));
            }
        }
        true
    }
}

impl ContentAccess for MemoryDocument {
    fn musical_context_available(&self, _content: ContentType) -> bool {
        true
    }
    fn musical_context_grade(&self, _content: ContentType) -> ContentGrade {
        ContentGrade::Approved // (the user's own tempo and meter)
    }
    fn create_musical_context_reader(&self, content: ContentType) -> Option<Box<dyn ContentReader>> {
        let (tempos, bars) = self.sdk.inner.borrow().timeline.clone();
        Some(Box::new(MemoryContentReader { content, tempos, bars }))
    }
    fn audio_source_available(&self, _content: ContentType) -> bool {
        false
    }
    fn audio_source_grade(&self, _content: ContentType) -> ContentGrade {
        ContentGrade::Initial
    }
    fn create_audio_source_reader(&self, _content: ContentType) -> Option<Box<dyn ContentReader>> {
        None
    }
}

/// A musical context content reader.
pub struct MemoryContentReader {
    content: ContentType,
    tempos: Vec<TempoEntry>,
    bars: Vec<BarSignature>,
}

impl ContentReader for MemoryContentReader {
    fn content(&self) -> ContentType {
        self.content
    }
    fn event_count(&self) -> i32 {
        match self.content {
            ContentType::TempoEntries => self.tempos.len() as i32,
            ContentType::BarSignatures => self.bars.len() as i32,
        }
    }
    fn tempo_at(&self, index: i32) -> Option<TempoEntry> {
        (self.content == ContentType::TempoEntries).then(|| self.tempos.get(index as usize).copied()).flatten()
    }
    fn bar_at(&self, index: i32) -> Option<BarSignature> {
        (self.content == ContentType::BarSignatures).then(|| self.bars.get(index as usize).copied()).flatten()
    }
}

impl ModelUpdates for MemoryDocument {
    fn audio_source_analysis_progress(&mut self, source: ObjectId, state: AnalysisProgress) {
        let mut inner = self.sdk.inner.borrow_mut();
        if let Some(s) = inner.sources.get_mut(&source) {
            s.analysing = state == AnalysisProgress::Started;
        }
        inner.push(format!("analysis:{source}:{state:?}"));
    }
    fn audio_modification_content_changed(&mut self) {
        let mut inner = self.sdk.inner.borrow_mut();
        inner.edits += 1;
        inner.push("modification-changed");
    }
    fn playback_region_content_changed(&mut self) {
        // The C++ body is empty: only a modification change counts as an edit.
        self.sdk.inner.borrow_mut().push("region-changed");
    }
    fn edits(&self) -> u64 {
        self.sdk.inner.borrow().edits
    }
}

impl Archiving for MemoryDocument {
    fn archive_size(&self, reader: &dyn ArchiveReader) -> usize {
        reader.size()
    }
    fn read_bytes(&self, reader: &mut dyn ArchiveReader, position: usize, length: usize) -> Option<Vec<u8>> {
        reader.read(position, length)
    }
    fn write_bytes(&self, writer: &mut dyn ArchiveWriter, position: usize, data: &[u8]) -> bool {
        writer.write(position, data)
    }
    fn document_archive_id(&self, reader: &dyn ArchiveReader) -> String {
        reader.document_archive_id()
    }
}

/// An archive reader over bytes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MemoryArchiveReader {
    pub data: Vec<u8>,
    pub archive_id: String,
}

impl ArchiveReader for MemoryArchiveReader {
    fn size(&self) -> usize {
        self.data.len()
    }
    fn read(&mut self, position: usize, length: usize) -> Option<Vec<u8>> {
        let end = position.checked_add(length)?;
        (end <= self.data.len()).then(|| self.data[position..end].to_vec())
    }
    fn document_archive_id(&self) -> String {
        self.archive_id.clone()
    }
}

/// An archive writer over bytes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MemoryArchiveWriter {
    pub data: Vec<u8>,
}

impl ArchiveWriter for MemoryArchiveWriter {
    fn write(&mut self, position: usize, data: &[u8]) -> bool {
        let Some(end) = position.checked_add(data.len()) else {
            return false;
        };
        // An empty write places nothing (the C++ memory stream only moves its position): do not grow the
        // archive to a far position for it.
        if data.is_empty() {
            return true;
        }
        if self.data.len() < end {
            self.data.resize(end, 0);
        }
        self.data[position..end].copy_from_slice(data);
        true
    }
}

/// A renderer's region set.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MemoryRenderer {
    regions: BTreeSet<ObjectId>,
}

impl Renderer for MemoryRenderer {
    fn add(&mut self, region: ObjectId) {
        self.regions.insert(region);
    }
    fn remove(&mut self, region: ObjectId) {
        self.regions.remove(&region);
    }
    fn regions(&self) -> Vec<ObjectId> {
        self.regions.iter().copied().collect()
    }
}

/// A bound plugin instance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemoryPluginInstance {
    pub id: String,
    pub roles: u32,
    pub prepared: bool,
    pub released: bool,
    pub processed: usize,
    pub latency: i32,
}

impl PluginInstance for MemoryPluginInstance {
    fn id(&self) -> &str {
        &self.id
    }
    fn roles(&self) -> u32 {
        self.roles
    }
    fn prepare(&mut self) {
        self.prepared = true;
        self.released = false;
    }
    fn release(&mut self) {
        self.prepared = false;
        self.released = true;
    }
    fn is_prepared(&self) -> bool {
        self.prepared
    }
    fn latency_samples(&self) -> i32 {
        self.latency
    }
    fn process(&mut self, frames: usize) -> usize {
        if !self.prepared {
            return 0;
        }
        self.processed += frames;
        frames
    }
}

/// A channel's bound instance: playback / editor renderers, plugin instance, tempo map and editor selection.
pub struct MemoryBinding {
    sdk: MemorySdk,
    channel_uid: u64,
    pub playback: MemoryRenderer,
    pub editor: MemoryRenderer,
    pub plugin: MemoryPluginInstance,
    /// clip uid -> region id at bind time (removal must not depend on the model object still existing)
    placed: BTreeMap<u64, ObjectId>,
    pub ready: bool,
    pub map: Option<TimeMap>,
    pub selection: Option<ViewSelection>,
    pub editor_open: bool,
}

impl MemoryBinding {
    fn flush(&self) {
        let playback = self.playback.regions();
        let editor = self.editor.regions();
        self.sdk.inner.borrow_mut().bindings.insert(self.channel_uid, (playback, editor));
    }
}

impl AraBinding for MemoryBinding {
    fn add_to_renderers(&mut self, clip_uid: u64) {
        let id = self
            .placed
            .get(&clip_uid)
            .copied()
            .or_else(|| self.sdk.region_id(self.channel_uid, clip_uid));
        if let Some(id) = id {
            self.placed.insert(clip_uid, id);
            self.playback.add(id);
            self.editor.add(id);
        }
        self.flush();
    }
    fn remove_from_renderers(&mut self, clip_uid: u64) {
        if let Some(id) = self.placed.remove(&clip_uid) {
            self.playback.remove(id);
            self.editor.remove(id);
        }
        self.flush();
    }
    fn release(&mut self) {
        self.ready = false;
        self.plugin.release();
        self.sdk.inner.borrow_mut().push(format!("binding-release:{}", self.channel_uid));
    }
    fn prepare(&mut self) {
        self.ready = true;
        self.plugin.prepare();
        self.sdk.inner.borrow_mut().push(format!("binding-prepare:{}", self.channel_uid));
    }
    fn is_ready(&self) -> bool {
        self.ready
    }
    fn set_time_map(&mut self, map: &TimeMap) {
        self.map = Some(map.clone());
        self.sdk.inner.borrow_mut().push("timeline-map".to_owned());
    }
    fn set_editor_open(&mut self, open: bool) {
        self.editor_open = open;
    }
    fn editor_open(&self) -> bool {
        self.editor_open
    }
    fn notify_selection(&mut self, selection: &ViewSelection) -> bool {
        self.selection = Some(selection.clone());
        self.sdk
            .inner
            .borrow_mut()
            .push(format!("selection:{}:{}", selection.playback_regions.len(), selection.region_sequences.len()));
        true
    }
    fn latency_samples(&self) -> i32 {
        self.plugin.latency_samples()
    }
}

impl AraDocument for MemoryDocument {
    fn archive_id(&self) -> String {
        self.sdk.inner.borrow().archive_id.clone()
    }
    fn supported_transformations(&self) -> u32 {
        self.sdk.inner.borrow().transformations
    }
    fn analyzeable_content_types(&self) -> Vec<u32> {
        self.sdk.inner.borrow().analyzeable.clone()
    }
    fn create_musical_context(&mut self, name: &str) {
        self.sdk.inner.borrow_mut().push(format!("context:{name}"));
    }
    fn set_timeline(&mut self, tempos: &[TempoEntry], bars: &[BarSignature]) {
        let mut inner = self.sdk.inner.borrow_mut();
        inner.timeline = (tempos.to_vec(), bars.to_vec());
        inner.push(format!("timeline:{}:{}", tempos.len(), bars.len()));
    }
    fn make_channel(&mut self, def: &ChannelDef, order: i32) -> Option<ChannelObjects> {
        // `makeChannel`: no sample, or a sample with no frames, is not made
        let sample = self.sdk.inner.borrow().samples.get(&def.sample_path)?.clone();
        if sample.frames() == 0 {
            return None;
        }
        let mut inner = self.sdk.inner.borrow_mut();
        // a channel made twice replaces its old model objects (the C++ resets the Chan first)
        if let Some(old) = inner.channels.remove(&def.uid) {
            inner.sources.remove(&old.source);
            inner.modifications.remove(&old.modification);
            inner.sequences.remove(&old.sequence);
            inner.regions.retain(|_, r| r.channel != def.uid);
            inner.bindings.remove(&def.uid);
        }
        let source = inner.id();
        let modification = inner.id();
        let sequence = inner.id();
        let source_id = format!("lynx-ch-{}", def.uid);
        let modification_id = format!("lynx-mod-{}", def.uid);
        let sequence_id = format!("lynx-seq-{}", def.uid);
        inner.sources.insert(
            source,
            AudioSource {
                id: source,
                persistent_id: source_id.clone(),
                name: def.name.clone(),
                sample_path: def.sample_path.clone(),
                sample,
                analysing: false,
            },
        );
        inner.modifications.insert(
            modification,
            AudioModification { id: modification, persistent_id: modification_id.clone(), source, name: def.name.clone() },
        );
        inner.sequences.insert(
            sequence,
            MemorySequence { id: sequence, persistent_id: sequence_id.clone(), order, name: def.name.clone() },
        );
        inner.channels.insert(def.uid, MemoryChannel { source, modification, sequence, order, name: def.name.clone() });
        inner.push(format!("make-channel:{}:{order}", def.uid));
        Some(ChannelObjects { source_id, modification_id, sequence_id })
    }
    fn add_region(&mut self, channel_uid: u64, clip_uid: u64, props: &PlaybackRegionProps) {
        let mut inner = self.sdk.inner.borrow_mut();
        let Some(channel) = inner.channels.get(&channel_uid).cloned() else {
            return;
        };
        // `placeRegions` makes a region object once per clip uid: a second add updates it
        if let Some(region) = inner.regions.values_mut().find(|r| r.channel == channel_uid && r.clip_uid == clip_uid) {
            region.props = props.clone();
            inner.push(format!("add-region:{channel_uid}:{clip_uid}"));
            return;
        }
        let id = inner.id();
        inner.regions.insert(
            id,
            MemoryRegion { id, channel: channel_uid, clip_uid, sequence: channel.sequence, modification: channel.modification, props: props.clone() },
        );
        inner.push(format!("add-region:{channel_uid}:{clip_uid}"));
    }
    fn update_region(&mut self, channel_uid: u64, clip_uid: u64, props: &PlaybackRegionProps) {
        let mut inner = self.sdk.inner.borrow_mut();
        if let Some(region) = inner.regions.values_mut().find(|r| r.channel == channel_uid && r.clip_uid == clip_uid) {
            region.props = props.clone();
        }
        inner.push(format!("update-region:{channel_uid}:{clip_uid}"));
    }
    fn remove_region(&mut self, channel_uid: u64, clip_uid: u64) {
        let mut inner = self.sdk.inner.borrow_mut();
        let id = inner.regions.iter().find(|(_, r)| r.channel == channel_uid && r.clip_uid == clip_uid).map(|(id, _)| *id);
        if let Some(id) = id {
            inner.regions.remove(&id);
        }
        inner.push(format!("remove-region:{channel_uid}:{clip_uid}"));
    }
    fn remove_channel(&mut self, channel_uid: u64) {
        let mut inner = self.sdk.inner.borrow_mut();
        // the C++ resets the Chan: its source, modification and sequence go with it
        if let Some(old) = inner.channels.remove(&channel_uid) {
            inner.sources.remove(&old.source);
            inner.modifications.remove(&old.modification);
            inner.sequences.remove(&old.sequence);
        }
        inner.regions.retain(|_, r| r.channel != channel_uid);
        inner.bindings.remove(&channel_uid);
        inner.push(format!("remove-channel:{channel_uid}"));
    }
    fn restore_archive(&mut self, data: &[u8], archive_id: &str) -> bool {
        let mut inner = self.sdk.inner.borrow_mut();
        inner.restored.push((data.to_vec(), archive_id.to_owned()));
        inner.push(format!("restore:{archive_id}:{}", data.len()));
        inner.restore_ok
    }
    fn store_archive(&mut self) -> Option<Vec<u8>> {
        let mut inner = self.sdk.inner.borrow_mut();
        inner.push("store");
        inner.store.clone()
    }
    fn bind(&mut self, channel_uid: u64, roles: u32) -> Option<Box<dyn AraBinding>> {
        let mut inner = self.sdk.inner.borrow_mut();
        inner.push(format!("bind:{channel_uid}:{roles}"));
        if !inner.bind_ok {
            return None;
        }
        let region_ids: Vec<(u64, ObjectId)> = inner
            .regions
            .values()
            .filter(|r| r.channel == channel_uid)
            .map(|r| (r.clip_uid, r.id))
            .collect();
        drop(inner);
        let mut binding = MemoryBinding {
            sdk: self.sdk.clone(),
            channel_uid,
            playback: MemoryRenderer::default(),
            editor: MemoryRenderer::default(),
            plugin: MemoryPluginInstance {
                id: format!("instance-{channel_uid}"),
                roles: if roles == 0 { ALL_ROLES } else { roles },
                prepared: false,
                released: false,
                processed: 0,
                latency: 32,
            },
            placed: region_ids.iter().copied().collect(),
            ready: false,
            map: None,
            selection: None,
            editor_open: false,
        };
        for (_, id) in region_ids {
            binding.playback.add(id);
            binding.editor.add(id);
        }
        binding.flush();
        Some(Box::new(binding))
    }
    fn notify_model_updates(&mut self) {
        let mut inner = self.sdk.inner.borrow_mut();
        inner.notified += 1;
        inner.push("notify".to_owned());
    }
    fn is_analysis_incomplete(&self, channel_uid: u64, content: u32) -> bool {
        self.sdk.inner.borrow().analysis.contains(&(channel_uid, content))
    }
    fn destroy(&mut self) {
        let mut inner = self.sdk.inner.borrow_mut();
        inner.destroyed = true;
        inner.push("destroy".to_owned());
    }
}

/// The host's playback controller as the ARA SDK sees it.
pub trait Playback {
    fn request_start(&mut self);
    fn request_stop(&mut self);
    fn request_set_position(&mut self, seconds: f64);
    fn take(&mut self) -> Vec<PlaybackRequest>;
}

impl Playback for PlaybackController {
    fn request_start(&mut self) {
        self.request(PlaybackRequest::Start);
    }
    fn request_stop(&mut self) {
        self.request(PlaybackRequest::Stop);
    }
    fn request_set_position(&mut self, seconds: f64) {
        self.request(PlaybackRequest::SetPosition(seconds));
    }
    fn take(&mut self) -> Vec<PlaybackRequest> {
        self.dispatch()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::{AraLink, Clip, ClipKind, InstrumentKind, Song};

    fn sdk_with_sample() -> MemorySdk {
        let sdk = MemorySdk::new();
        sdk.add_sample(
            "vocal.wav",
            SampleData { left: vec![0.25, 0.5, 0.75, 1.0], right: vec![-0.25, -0.5, -0.75, -1.0], sample_rate: 4.0 },
        );
        sdk
    }

    fn channel(uid: u64) -> ChannelDef {
        ChannelDef {
            name: format!("Channel {uid}"),
            instrument: InstrumentKind::AudioClip,
            sample_path: "vocal.wav".to_owned(),
            uid,
            ara: AraLink { plugin_id: "VST3-Memory".to_owned(), plugin_name: "Memory ARA".to_owned() },
            ..ChannelDef::default()
        }
    }

    fn props() -> PlaybackRegionProps {
        PlaybackRegionProps {
            transformation_flags: 0,
            start_in_modification_time: 0.0,
            duration_in_modification_time: 1.0,
            start_in_playback_time: 0.0,
            duration_in_playback_time: 1.0,
            name: "region".to_owned(),
        }
    }

    #[test]
    fn the_model_objects_and_region_sequence_are_made_per_channel() {
        let sdk = sdk_with_sample();
        let mut doc = sdk.document();
        let def = channel(7);
        let objects = doc.make_channel(&def, 3).unwrap();
        assert_eq!(objects.source_id, "lynx-ch-7");
        assert_eq!(objects.modification_id, "lynx-mod-7");
        assert_eq!(objects.sequence_id, "lynx-seq-7");
        assert_eq!((sdk.sources(), sdk.modifications(), sdk.sequences()), (1, 1, 1));
        let sequence = sdk.inner.borrow().sequences.values().next().cloned().unwrap();
        assert_eq!((sequence.id(), sequence.persistent_id(), sequence.order()), (sequence.id, "lynx-seq-7", 3));
        // a channel whose sample is not loaded is not made
        // a sample with no frames is not made either (`makeChannel` rejects it)
        sdk.add_sample("empty.wav", SampleData { left: Vec::new(), right: Vec::new(), sample_rate: 4.0 });
        let mut empty = def.clone();
        empty.uid = 9;
        empty.sample_path = "empty.wav".to_owned();
        assert!(doc.make_channel(&empty, 4).is_none());
        assert_eq!(sdk.sources(), 1);
        // making the same channel again replaces its model objects, it does not leak a second set
        doc.make_channel(&def, 5).unwrap();
        assert_eq!((sdk.sources(), sdk.modifications(), sdk.sequences()), (1, 1, 1));
        let mut missing = def.clone();
        missing.uid = 8;
        missing.sample_path = "missing.wav".to_owned();
        assert!(doc.make_channel(&missing, 4).is_none());
        assert_eq!(sdk.sources(), 1);
    }

    #[test]
    fn regions_and_bindings_follow_the_model() {
        let sdk = sdk_with_sample();
        let mut doc = sdk.document();
        doc.make_channel(&channel(7), 0).unwrap();
        doc.add_region(7, 1, &props());
        doc.add_region(7, 2, &props());
        assert_eq!(sdk.regions(), 2);
        // adding the same clip again updates its region, it does not make a second one
        doc.add_region(7, 1, &PlaybackRegionProps { name: "again".to_owned(), ..props() });
        assert_eq!(sdk.regions(), 2);
        assert_eq!(sdk.inner.borrow().regions.values().find(|r| r.clip_uid == 1).unwrap().props.name, "again");
        doc.update_region(7, 1, &PlaybackRegionProps { name: "moved".to_owned(), ..props() });
        assert!(sdk.has("update-region:7:1"));
        assert_eq!(sdk.inner.borrow().regions.values().find(|r| r.clip_uid == 1).unwrap().props.name, "moved");
        // a binding gets the channel's regions in both renderers
        let mut binding = doc.bind(7, ALL_ROLES).unwrap();
        assert_eq!(sdk.bindings(), 1);
        assert_eq!(sdk.renderer_regions(7).0.len(), 2);
        assert_eq!(sdk.renderer_regions(7).1.len(), 2);
        // a new region is added to the renderers, a gone one removed
        doc.add_region(7, 3, &props());
        binding.add_to_renderers(3);
        assert_eq!(sdk.renderer_regions(7).0.len(), 3);
        doc.remove_region(7, 2);
        binding.remove_from_renderers(2);
        assert_eq!(sdk.renderer_regions(7).0.len(), 2);
        // removing a region that is not there changes nothing
        doc.remove_region(7, 99);
        assert_eq!(sdk.regions(), 2);
        // a refused binding
        sdk.set_bind_ok(false);
        assert!(doc.bind(7, ALL_ROLES).is_none());
        // removing the channel removes its regions, binding and model objects
        doc.remove_channel(7);
        assert_eq!((sdk.regions(), sdk.bindings()), (0, 0));
        assert_eq!((sdk.sources(), sdk.modifications(), sdk.sequences()), (0, 0, 0));
        assert!(sdk.has("remove-channel:7"));
    }

    #[test]
    fn an_audio_reader_reads_the_source_at_the_asked_precision() {
        let sdk = sdk_with_sample();
        let mut doc = sdk.document();
        doc.make_channel(&channel(7), 0).unwrap();
        let source = sdk.inner.borrow().sources.keys().copied().next().unwrap();

        let mut reader = doc.create_audio_reader(source, false).unwrap();
        let mut l = [0.0f32; 3];
        let mut r = [0.0f32; 3];
        assert!(reader.read(1, &mut [AudioBuffer::F32(&mut l), AudioBuffer::F32(&mut r)]));
        assert_eq!(l, [0.5, 0.75, 1.0]);
        assert_eq!(r, [-0.5, -0.75, -1.0]);
        // the reader was made for 32-bit float: a double buffer fails, and nothing is written
        let mut d = [9.0f64; 2];
        assert!(!reader.read(0, &mut [AudioBuffer::F64(&mut d)]));
        assert_eq!(d, [9.0, 9.0]);
        // past the end reads silence, overwriting the whole buffer (the C++ `at < frames ? src[at] : 0.0f`)
        let mut l = [9.0f32; 2];
        assert!(reader.read(3, &mut [AudioBuffer::F32(&mut l)])); // one frame left
        assert_eq!(l, [1.0, 0.0]);
        assert!(reader.read(5, &mut [AudioBuffer::F32(&mut l)]));
        assert_eq!(l, [0.0, 0.0]);
        // a negative position fails
        assert!(!reader.read(-1, &mut [AudioBuffer::F32(&mut l)]));
        // the far end of the position range is past the sample (silence), not an overflow
        assert!(reader.read(i64::MAX, &mut [AudioBuffer::F32(&mut l)]));
        assert_eq!(l, [0.0, 0.0]);
        // zero-length buffers read nothing and succeed
        let mut empty: [f32; 0] = [];
        assert!(reader.read(99, &mut [AudioBuffer::F32(&mut empty)]));
        // a precision mismatch on the second buffer leaves the first untouched
        let mut first = [7.0f32; 2];
        let mut second = [0.0f64; 2];
        assert!(!reader.read(0, &mut [AudioBuffer::F32(&mut first), AudioBuffer::F64(&mut second)]));
        assert_eq!(first, [7.0, 7.0]);
        // buffers past the sample's channels are not written (the C++ loops over the sample's channels only)
        let mut r2 = [0.0f32; 2];
        let mut r3 = [9.0f32; 2];
        assert!(reader.read(0, &mut [AudioBuffer::F32(&mut l), AudioBuffer::F32(&mut r2), AudioBuffer::F32(&mut r3)]));
        assert_eq!(l, [0.25, 0.5]);
        assert_eq!(r3, [9.0, 9.0]);
        doc.destroy_audio_reader(reader);

        // a 64-bit reader writes doubles
        let mut reader = doc.create_audio_reader(source, true).unwrap();
        let mut d = [0.0f64; 2];
        assert!(reader.read(2, &mut [AudioBuffer::F64(&mut d)]));
        assert_eq!(d, [0.75, 1.0]);
        // no source: no reader
        assert!(doc.create_audio_reader(999, false).is_none());
    }

    #[test]
    fn a_mono_reader_writes_only_the_first_buffer() {
        // `readAudioSamples`: the channel count is 1 for a mono sample, so a second buffer is left alone.
        let sdk = sdk_with_sample();
        sdk.add_sample("mono.wav", SampleData { left: vec![0.5, -0.5], right: Vec::new(), sample_rate: 4.0 });
        let mut doc = sdk.document();
        let mut mono = channel(9);
        mono.sample_path = "mono.wav".to_owned();
        doc.make_channel(&mono, 0).unwrap();
        let source = sdk.inner.borrow().sources.keys().copied().next().unwrap();
        let mut reader = doc.create_audio_reader(source, false).unwrap();
        let mut l = [0.0f32; 2];
        let mut r = [9.0f32; 2];
        assert!(reader.read(0, &mut [AudioBuffer::F32(&mut l), AudioBuffer::F32(&mut r)]));
        assert_eq!(l, [0.5, -0.5]);
        assert_eq!(r, [9.0, 9.0]);
    }

    #[test]
    fn content_readers_serve_the_timeline() {
        let sdk = sdk_with_sample();
        let mut doc = sdk.document();
        let tempos = vec![TempoEntry { seconds: 0.0, quarters: 0.0 }, TempoEntry { seconds: 2.0, quarters: 4.0 }];
        let bars = vec![BarSignature { numerator: 3, denominator: 4, quarters: 0.0 }];
        doc.set_timeline(&tempos, &bars);
        assert_eq!(sdk.timeline(), (tempos.clone(), bars.clone()));

        let reader = doc.create_musical_context_reader(ContentType::TempoEntries).unwrap();
        assert_eq!(reader.content(), ContentType::TempoEntries);
        assert_eq!(reader.event_count(), 2);
        assert_eq!(reader.tempo_at(1), Some(tempos[1]));
        assert_eq!(reader.tempo_at(2), None); // past the end
        assert_eq!(reader.tempo_at(-1), None); // negative index
        assert_eq!(reader.bar_at(0), None); // not this reader's content
        let reader = doc.create_musical_context_reader(ContentType::BarSignatures).unwrap();
        assert_eq!(reader.event_count(), 1);
        assert_eq!(reader.bar_at(0), Some(bars[0]));
        assert_eq!(reader.bar_at(-1), None);
        assert_eq!(reader.tempo_at(0), None);
        assert_eq!(reader.event_count(), 1);
        assert_eq!(ContentType::from_ara(CONTENT_TEMPO_ENTRIES), Some(ContentType::TempoEntries));
        assert_eq!(ContentType::BarSignatures.ara(), CONTENT_BAR_SIGNATURES);
        assert_eq!(ContentType::from_ara(99), None);
        assert_eq!(doc.musical_context_grade(ContentType::TempoEntries), ContentGrade::Approved);
        assert!(!doc.audio_source_available(ContentType::TempoEntries));
        assert!(doc.create_audio_source_reader(ContentType::TempoEntries).is_none());
    }

    #[test]
    fn model_updates_track_analysis_and_edits() {
        let sdk = sdk_with_sample();
        let mut doc = sdk.document();
        doc.make_channel(&channel(7), 0).unwrap();
        let source = sdk.inner.borrow().sources.keys().copied().next().unwrap();
        doc.audio_source_analysis_progress(source, AnalysisProgress::Started);
        assert!(sdk.inner.borrow().sources[&source].analysing);
        doc.audio_source_analysis_progress(source, AnalysisProgress::Completed);
        assert!(!sdk.inner.borrow().sources[&source].analysing);
        doc.audio_modification_content_changed();
        doc.playback_region_content_changed();
        // the C++ counts only the modification change; the region change's body is empty
        assert_eq!(doc.edits(), 1);
        doc.audio_modification_content_changed();
        doc.playback_region_content_changed();
        doc.playback_region_content_changed();
        assert_eq!(doc.edits(), 2);
        doc.notify_model_updates();
        assert_eq!(sdk.notified(), 1);
        // an analysis update for an unknown source is logged, not a panic (and marks nothing)
        doc.audio_source_analysis_progress(999, AnalysisProgress::Started);
        assert!(sdk.has("analysis:999:Started"));
    }

    #[test]
    fn an_archive_is_written_then_read_back() {
        let sdk = sdk_with_sample();
        let doc = sdk.document();
        let mut writer = MemoryArchiveWriter::default();
        assert!(doc.write_bytes(&mut writer, 0, b"hello"));
        assert!(doc.write_bytes(&mut writer, 5, b" world"));
        assert_eq!(doc.archive_size(&MemoryArchiveReader { data: writer.data.clone(), archive_id: String::new() }), 11);
        assert_eq!(writer.data, b"hello world");
        let mut reader = MemoryArchiveReader { data: writer.data, archive_id: "plugin-id".to_owned() };
        assert_eq!(doc.read_bytes(&mut reader, 6, 5), Some(b"world".to_vec()));
        assert_eq!(doc.read_bytes(&mut reader, 9, 5), None); // past the end
        assert_eq!(doc.document_archive_id(&reader), "plugin-id");
    }

    #[test]
    fn a_bound_instance_has_roles_and_processes_while_prepared() {
        let mut instance = MemoryPluginInstance {
            id: "instance-7".to_owned(),
            roles: ALL_ROLES,
            prepared: false,
            released: false,
            processed: 0,
            latency: 32,
        };
        assert!(instance.roles() == ALL_ROLES);
        assert_eq!(instance.id(), "instance-7");
        assert_eq!(instance.process(128), 0); // not prepared yet
        instance.prepare();
        assert!(instance.is_prepared());
        assert_eq!(instance.process(128), 128);
        assert_eq!(instance.process(64), 64);
        assert_eq!(instance.processed, 192);
        instance.release();
        assert!(!instance.is_prepared());
        assert!(instance.released);
        assert_eq!(instance.process(128), 0);
        assert_eq!(instance.latency_samples(), 32);

        // the binding's release / prepare follow (and hand the instance over)
        let sdk = sdk_with_sample();
        let mut doc = sdk.document();
        doc.make_channel(&channel(7), 0).unwrap();
        let mut binding = doc.bind(7, ALL_ROLES).unwrap();
        assert_eq!(binding.latency_samples(), 32);
        binding.prepare();
        assert!(binding.is_ready());
        binding.release();
        assert!(!binding.is_ready());
    }

    #[test]
    fn the_playback_controller_posts_and_drops_when_gone() {
        let mut playback = PlaybackController::new();
        playback.request_start();
        playback.request_set_position(2.5);
        playback.request_stop();
        assert_eq!(playback.take(), vec![PlaybackRequest::Start, PlaybackRequest::SetPosition(2.5), PlaybackRequest::Stop]);
        assert!(playback.take().is_empty());
        playback.kill();
        playback.request_start();
        assert!(!playback.alive());
        assert!(playback.take().is_empty());
    }

    #[test]
    fn the_memory_sdk_serves_a_whole_session() {
        let mut sdk = sdk_with_sample();
        let mut song = Song::default();
        song.bpm = 120.0;
        song.channels.push(channel(7));
        song.playlist.push(Clip { kind: ClipKind::Audio, channel: 0, start: 0, length: 1920, uid: 1, ..Clip::default() });

        let mut doc = sdk.document();
        doc.make_channel(&song.channels.vec()[0], 0).unwrap();
        // the regions come from the model mapping (`lynx-plugin-c`), placed in the document here
        let map = lynx_plugin_c::ara_regions::time_map(&song, 0.0);
        let wanted = lynx_plugin_c::ara_regions::regions_of(&song, 0, sdk.sample_seconds("vocal.wav"), Some(&map));
        let mut placed = BTreeMap::new();
        let plan = crate::ara_documents::plan_regions(&mut placed, &wanted);
        for uid in &plan.added {
            let props = crate::ara_documents::region_props(&placed[uid], true, "Voice");
            doc.add_region(7, *uid, &props);
        }
        let mut binding = doc.bind(7, ALL_ROLES).unwrap();
        for uid in &plan.added {
            binding.add_to_renderers(*uid);
        }
        assert_eq!(sdk.regions(), 1);
        assert_eq!(sdk.renderer_regions(7).0.len(), 1);

        // the archive: restored with the plugin's own id when the saved one is empty, then stored
        let archive = lynx_core::song::AraDocumentArchive {
            plugin_id: "VST3-Memory".to_owned(),
            archive: crate::ara_documents::base64_encode(b"edits"),
            archive_id: String::new(),
        };
        let restore = crate::ara_documents::archive_restore(&archive, &doc.archive_id()).unwrap();
        assert!(doc.restore_archive(&restore.data, &restore.archive_id));
        assert_eq!(sdk.restored(), vec![(b"edits".to_vec(), "memory-archive".to_owned())]);
        sdk.set_store(Some(b"saved".to_vec()));
        assert_eq!(doc.store_archive(), Some(b"saved".to_vec()));

        // the timeline and its content readers
        doc.set_timeline(&[TempoEntry { seconds: 0.0, quarters: 0.0 }], &[]);
        assert_eq!(doc.create_musical_context_reader(ContentType::TempoEntries).unwrap().event_count(), 1);

        // the analysis heartbeat
        sdk.set_analysis(7, CONTENT_TEMPO_ENTRIES, true);
        assert!(doc.is_analysis_incomplete(7, CONTENT_TEMPO_ENTRIES));
        doc.notify_model_updates();
        assert_eq!(sdk.notified(), 1);
        sdk.set_analysis(7, CONTENT_TEMPO_ENTRIES, false);
        assert!(!doc.is_analysis_incomplete(7, CONTENT_TEMPO_ENTRIES));

        // the channel's regions go with it
        doc.remove_channel(7);
        assert_eq!(sdk.regions(), 0);
        assert!(sdk.has("remove-channel:7"));
    }

    #[test]
    fn an_audio_reader_writes_only_the_buffers_it_was_given() {
        let sdk = sdk_with_sample();
        let mut doc = sdk.document();
        doc.make_channel(&channel(7), 0).unwrap();
        let source = sdk.inner.borrow().sources.keys().copied().next().unwrap();
        let mut reader = doc.create_audio_reader(source, false).unwrap();

        // fewer buffers than the sample's channels: the missing channel is skipped, not panicked on
        let mut l = [0.0f32; 2];
        assert!(reader.read(0, &mut [AudioBuffer::F32(&mut l)]));
        assert_eq!(l, [0.25, 0.5]);

        // no buffers at all: nothing to write, and the read succeeds
        let mut none: [AudioBuffer<'_>; 0] = [];
        assert!(reader.read(0, &mut none));
        assert!(!reader.read(-1, &mut none));

        // a 64-bit reader refuses a 32-bit buffer before writing it
        let mut reader = doc.create_audio_reader(source, true).unwrap();
        let mut f = [7.0f32; 2];
        assert!(!reader.read(0, &mut [AudioBuffer::F32(&mut f)]));
        assert_eq!(f, [7.0, 7.0]);

        // a mono sample writes the first buffer only, a second one is left alone
        sdk.add_sample("mono.wav", SampleData { left: vec![0.5, -0.5], right: Vec::new(), sample_rate: 4.0 });
        let mut mono = channel(9);
        mono.sample_path = "mono.wav".to_owned();
        doc.make_channel(&mono, 0).unwrap();
        let mono_source = sdk.inner.borrow().sources.values().find(|s| s.sample_path == "mono.wav").unwrap().id;
        let mut reader = doc.create_audio_reader(mono_source, true).unwrap();
        let mut d = [0.0f64; 2];
        let mut second = [9.0f32; 2];
        assert!(reader.read(0, &mut [AudioBuffer::F64(&mut d), AudioBuffer::F32(&mut second)]));
        assert_eq!(d, [0.5, -0.5]);
        assert_eq!(second, [9.0, 9.0]);
    }

    #[test]
    fn an_archive_read_and_write_are_bounded() {
        let sdk = sdk_with_sample();
        let doc = sdk.document();
        let mut reader = MemoryArchiveReader { data: b"abc".to_vec(), archive_id: String::new() };
        assert_eq!(doc.read_bytes(&mut reader, 0, 0), Some(Vec::new()));
        assert_eq!(doc.read_bytes(&mut reader, 3, 0), Some(Vec::new()));
        assert_eq!(doc.read_bytes(&mut reader, 3, 1), None);
        // a position near usize::MAX is past the archive, not an overflow
        assert_eq!(doc.read_bytes(&mut reader, usize::MAX, 1), None);

        let mut writer = MemoryArchiveWriter::default();
        // a write past the end fills the gap with zeros (the C++ memory stream grows)
        assert!(doc.write_bytes(&mut writer, 2, b"ab"));
        assert_eq!(writer.data, [0, 0, b'a', b'b']);
        // an overwrite in the middle keeps the rest
        assert!(doc.write_bytes(&mut writer, 1, b"XY"));
        assert_eq!(writer.data, [0, b'X', b'Y', b'b']);
        // an overflowing write is refused and changes nothing
        assert!(!doc.write_bytes(&mut writer, usize::MAX, b"x"));
        assert_eq!(writer.data, [0, b'X', b'Y', b'b']);
    }

    #[test]
    fn a_renderer_keeps_one_of_each_region_in_order() {
        let mut renderer = MemoryRenderer::default();
        renderer.add(3);
        renderer.add(1);
        renderer.add(3);
        assert_eq!(renderer.regions(), vec![1, 3]);
        renderer.remove(2);
        assert_eq!(renderer.regions(), vec![1, 3]);
        renderer.remove(1);
        assert_eq!(renderer.regions(), vec![3]);
    }

    #[test]
    fn making_a_channel_again_resets_its_regions_and_binding() {
        let sdk = sdk_with_sample();
        let mut doc = sdk.document();
        doc.make_channel(&channel(7), 0).unwrap();
        doc.add_region(7, 1, &props());
        doc.add_region(7, 2, &props());
        doc.bind(7, ALL_ROLES).unwrap();
        assert_eq!((sdk.regions(), sdk.bindings()), (2, 1));

        // `makeChannel` resets the Chan first: its old source / modification / sequence, regions and binding go
        doc.make_channel(&channel(7), 5).unwrap();
        assert_eq!((sdk.sources(), sdk.modifications(), sdk.sequences()), (1, 1, 1));
        assert_eq!((sdk.regions(), sdk.bindings()), (0, 0));
        assert_eq!(sdk.inner.borrow().sequences.values().next().unwrap().order, 5);
        assert_eq!(sdk.inner.borrow().channels[&7].order, 5);
    }

    #[test]
    fn region_edits_on_a_channel_that_is_not_there_do_nothing() {
        let sdk = sdk_with_sample();
        let mut doc = sdk.document();
        // an add is dropped before it is logged: there is no channel to attach it to
        doc.add_region(99, 1, &props());
        assert_eq!(sdk.regions(), 0);
        assert!(!sdk.has("add-region:99:1"));
        // an update / remove is a no-op with a log line
        doc.update_region(99, 1, &props());
        assert!(sdk.has("update-region:99:1"));
        doc.remove_region(99, 1);
        assert!(sdk.has("remove-region:99:1"));
        assert_eq!(sdk.regions(), 0);
        // a channel that was never made can still be bound (empty renderers), and removed without a panic
        doc.bind(99, ALL_ROLES).unwrap();
        assert_eq!(sdk.bindings(), 1);
        assert!(sdk.renderer_regions(99).0.is_empty());
        doc.remove_channel(99);
        assert_eq!(sdk.bindings(), 0);
        doc.remove_channel(99); // twice is harmless
        assert!(sdk.has("remove-channel:99"));
    }

    #[test]
    fn binding_again_rebuilds_the_renderers_from_the_model() {
        let sdk = sdk_with_sample();
        let mut doc = sdk.document();
        doc.make_channel(&channel(7), 0).unwrap();
        doc.add_region(7, 1, &props());
        doc.bind(7, ALL_ROLES).unwrap();
        assert_eq!(sdk.renderer_regions(7).0, sdk.renderer_regions(7).1);
        assert_eq!(sdk.renderer_regions(7).0.len(), 1);
        // a region gone from the model is gone from a new binding; one binding per channel, not two
        doc.remove_region(7, 1);
        doc.bind(7, ALL_ROLES).unwrap();
        assert_eq!(sdk.bindings(), 1);
        assert!(sdk.renderer_regions(7).0.is_empty());
        assert!(sdk.renderer_regions(7).1.is_empty());
        // roles 0 means all roles; the request is logged as asked
        doc.bind(7, 0).unwrap();
        assert!(sdk.has("bind:7:0"));
    }

    #[test]
    fn a_binding_tracks_its_editor_state() {
        let sdk = sdk_with_sample();
        let mut doc = sdk.document();
        doc.make_channel(&channel(7), 0).unwrap();
        let mut binding = doc.bind(7, ALL_ROLES).unwrap();
        assert!(!binding.is_ready());
        binding.prepare();
        assert!(binding.is_ready());
        assert!(sdk.has("binding-prepare:7"));
        binding.release();
        assert!(!binding.is_ready());
        assert!(sdk.has("binding-release:7"));
        assert_eq!(binding.latency_samples(), 32);

        binding.set_editor_open(true);
        assert!(binding.editor_open());
        binding.set_editor_open(false);
        assert!(!binding.editor_open());
        binding.set_time_map(&TimeMap { ticks: vec![0.0, 960.0], seconds: vec![0.0, 2.0] });
        assert!(sdk.has("timeline-map"));
        assert!(binding.notify_selection(&ViewSelection {
            playback_regions: vec![1, 2],
            region_sequences: vec!["lynx-seq-7".to_owned()],
        }));
        assert!(sdk.has("selection:2:1"));
    }

    #[test]
    fn sample_seconds_needs_a_loaded_sample_with_a_rate() {
        let mut sdk = sdk_with_sample();
        assert_eq!(sdk.sample_seconds("vocal.wav"), 1.0);
        assert_eq!(sdk.sample_seconds("missing.wav"), 0.0);
        sdk.add_sample("zero.wav", SampleData { left: vec![0.0; 4], right: Vec::new(), sample_rate: 0.0 });
        assert_eq!(sdk.sample_seconds("zero.wav"), 0.0);
        sdk.add_sample("negative.wav", SampleData { left: vec![0.0; 4], right: Vec::new(), sample_rate: -4.0 });
        assert_eq!(sdk.sample_seconds("negative.wav"), 0.0);
        sdk.add_sample("empty.wav", SampleData { left: Vec::new(), right: Vec::new(), sample_rate: 4.0 });
        assert_eq!(sdk.sample_seconds("empty.wav"), 0.0);
    }

    #[test]
    fn a_document_reports_the_plugin_settings_and_its_failures() {
        let mut sdk = sdk_with_sample();
        sdk.set_fail(Some("no ARA".to_owned()));
        assert_eq!(sdk.create_document("plugin", "Memory").err(), Some("no ARA".to_owned()));
        assert!(sdk.has("create:plugin:Memory"));
        sdk.set_fail(None);
        let mut doc = sdk.create_document("plugin", "Memory").unwrap();

        assert_eq!(doc.archive_id(), "memory-archive");
        sdk.set_archive_id("plugin-archive");
        assert_eq!(doc.archive_id(), "plugin-archive");
        assert_eq!(doc.supported_transformations(), TRANSFORMATION_TIMESTRETCH);
        sdk.set_transformations(0);
        assert_eq!(doc.supported_transformations(), 0);
        assert_eq!(doc.analyzeable_content_types(), vec![CONTENT_TEMPO_ENTRIES]);
        sdk.set_analyzeable(vec![CONTENT_BAR_SIGNATURES]);
        assert_eq!(doc.analyzeable_content_types(), vec![CONTENT_BAR_SIGNATURES]);
        doc.create_musical_context("Voice");
        assert!(sdk.has("context:Voice"));

        // a failed restore is still recorded, and an absent store is None
        sdk.set_restore_ok(false);
        assert!(!doc.restore_archive(b"edits", "id"));
        assert_eq!(sdk.restored(), vec![(b"edits".to_vec(), "id".to_owned())]);
        assert_eq!(doc.store_archive(), None);
        sdk.set_store(Some(vec![1, 2]));
        assert_eq!(doc.store_archive(), Some(vec![1, 2]));

        doc.destroy();
        assert!(sdk.destroyed());
        assert!(sdk.has("destroy"));
    }

    #[test]
    fn a_reader_checks_precision_only_on_the_buffers_it_writes() {
        // `readAudioSamples` loops over the sample's channels: buffers past them are never touched, whatever
        // their type.
        let sdk = sdk_with_sample();
        sdk.add_sample("mono.wav", SampleData { left: vec![0.5, -0.5], right: Vec::new(), sample_rate: 4.0 });
        let mut doc = sdk.document();
        doc.make_channel(&channel(7), 0).unwrap();
        let mut mono = channel(9);
        mono.sample_path = "mono.wav".to_owned();
        doc.make_channel(&mono, 0).unwrap();

        let mono_source = sdk.inner.borrow().sources.values().find(|s| s.sample_path == "mono.wav").unwrap().id;
        let mut reader = doc.create_audio_reader(mono_source, false).unwrap();
        let mut l = [0.0f32; 2];
        let mut extra = [9.0f64; 2];
        assert!(reader.read(0, &mut [AudioBuffer::F32(&mut l), AudioBuffer::F64(&mut extra)]));
        assert_eq!(l, [0.5, -0.5]);
        assert_eq!(extra, [9.0, 9.0]);

        let stereo_source = sdk.inner.borrow().sources.values().find(|s| s.sample_path == "vocal.wav").unwrap().id;
        let mut reader = doc.create_audio_reader(stereo_source, false).unwrap();
        let mut l = [0.0f32; 2];
        let mut r = [0.0f32; 2];
        let mut third = [9.0f64; 2];
        assert!(reader.read(0, &mut [AudioBuffer::F32(&mut l), AudioBuffer::F32(&mut r), AudioBuffer::F64(&mut third)]));
        assert_eq!(l, [0.25, 0.5]);
        assert_eq!(r, [-0.25, -0.5]);
        assert_eq!(third, [9.0, 9.0]);
    }

    #[test]
    fn an_empty_archive_write_places_nothing() {
        let sdk = sdk_with_sample();
        let doc = sdk.document();
        let mut writer = MemoryArchiveWriter::default();
        assert!(doc.write_bytes(&mut writer, 4, b""));
        assert!(doc.write_bytes(&mut writer, usize::MAX, b""));
        assert!(writer.data.is_empty());

        let mut reader = MemoryArchiveReader { data: b"abc".to_vec(), archive_id: String::new() };
        assert_eq!(doc.read_bytes(&mut reader, 3, 0), Some(Vec::new()));
        // a zero-length read at the far end is still past the archive (`position + length > size`)
        assert_eq!(doc.read_bytes(&mut reader, usize::MAX, 0), None);
    }

    #[test]
    fn re_making_or_removing_one_channel_leaves_the_others() {
        let sdk = sdk_with_sample();
        let mut doc = sdk.document();
        doc.make_channel(&channel(7), 0).unwrap();
        doc.make_channel(&channel(8), 1).unwrap();
        doc.add_region(7, 1, &props());
        doc.add_region(8, 2, &props());
        doc.bind(7, ALL_ROLES).unwrap();
        doc.bind(8, ALL_ROLES).unwrap();
        assert_eq!((sdk.sources(), sdk.regions(), sdk.bindings()), (2, 2, 2));

        // re-making channel 7 resets only its own objects, regions and binding
        doc.make_channel(&channel(7), 2).unwrap();
        assert_eq!((sdk.sources(), sdk.modifications(), sdk.sequences()), (2, 2, 2));
        assert_eq!((sdk.regions(), sdk.bindings()), (1, 1));
        assert!(sdk.renderer_regions(7).0.is_empty());
        assert_eq!(sdk.renderer_regions(8).0.len(), 1);

        // removing channel 8 leaves channel 7's model objects and regions
        doc.add_region(7, 3, &props());
        doc.remove_channel(8);
        assert_eq!((sdk.sources(), sdk.regions(), sdk.bindings()), (1, 1, 0));
        assert!(sdk.inner.borrow().regions.values().all(|r| r.channel == 7));
    }

    #[test]
    fn analysis_state_is_per_channel_and_content() {
        let sdk = sdk_with_sample();
        let doc = sdk.document();
        sdk.set_analysis(7, CONTENT_TEMPO_ENTRIES, true);
        sdk.set_analysis(7, CONTENT_BAR_SIGNATURES, true);
        sdk.set_analysis(8, CONTENT_TEMPO_ENTRIES, true);
        assert!(doc.is_analysis_incomplete(7, CONTENT_TEMPO_ENTRIES));
        assert!(doc.is_analysis_incomplete(7, CONTENT_BAR_SIGNATURES));
        assert!(doc.is_analysis_incomplete(8, CONTENT_TEMPO_ENTRIES));
        assert!(!doc.is_analysis_incomplete(8, CONTENT_BAR_SIGNATURES));
        sdk.set_analysis(7, CONTENT_TEMPO_ENTRIES, false);
        assert!(!doc.is_analysis_incomplete(7, CONTENT_TEMPO_ENTRIES));
        assert!(doc.is_analysis_incomplete(7, CONTENT_BAR_SIGNATURES));
    }

    #[test]
    fn a_binding_keeps_its_roles_and_ignores_unknown_clips() {
        let sdk = sdk_with_sample();
        let mut doc = sdk.document();
        doc.make_channel(&channel(7), 0).unwrap();
        doc.add_region(7, 1, &props());

        // roles 0 means all; an explicit set is passed on as asked
        let mut all = doc.bind(7, 0).unwrap();
        assert!(sdk.has("bind:7:0"));
        doc.make_channel(&channel(8), 0).unwrap();
        let _ = doc.bind(8, ROLE_PLAYBACK_RENDERER).unwrap();
        assert!(sdk.has(&format!("bind:8:{ROLE_PLAYBACK_RENDERER}")));

        // a clip that is not in the model is not added, and removing one never added changes nothing
        all.add_to_renderers(99);
        assert_eq!(sdk.renderer_regions(7).0.len(), 1);
        all.remove_from_renderers(99);
        assert_eq!(sdk.renderer_regions(7).0.len(), 1);
    }
}

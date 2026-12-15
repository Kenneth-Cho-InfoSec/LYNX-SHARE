//! The portable `AudioEngine` (`src/engine/AudioEngine.{h,cpp}` + `AudioEngineSession.cpp`): the graph,
//! the device callback, take / note / automation recording and the session tap, built on the pieces
//! already ported in this workspace — [`crate::transport::Transport`] (the state the callback
//! publishes), [`crate::audio_device::DeviceManager`] (the device layer), `lynx-engine`'s
//! `rack_render::build_mixer_graph` (the routing order), `lynx-core`'s scheduler (the notes a block
//! plays), `lynx-engine`'s `take_recording` (take placement, the crash-safe WAV writer, the ping)
//! and `recorder` (note/automation take commits), and this crate's sample library.
//!
//! The OS plugin formats (VST3/CLAP/...) are behind [`PluginFactory`]: a factory creates the hosted
//! effect/instrument for a slot/channel of the published song; without one, built-in channels play
//! through the sampler/tone instruments below and unhosted slots pass audio through. No audio thread
//! allocation happens in the callback proper (buffers are sized at publish); the take writer and the
//! session drain run off-thread.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU8, AtomicU64, Ordering};

use lynx_core::song::markerplan::{JumpKind, MarkerPlan, make_marker_plan, marker_step};
use lynx_core::song::pdc::DelayLine;
use lynx_core::song::scheduler::{EventBuffer, schedule_pattern_loop, schedule_song};
use lynx_core::song::project::PlayMode;
use lynx_core::song::scheduler::{EventType, NoteEvent};
use lynx_core::song::mixer::MixerTrack;
use lynx_core::song::{ChannelDef, EffectSlot, InstrumentKind, RecordSource, Song};

use lynx_engine::audio_capture::{AudioCapture, INPUT};
use lynx_engine::rack_render::{MixerGraph, apply_matrix, build_mixer_graph, mixer_matrix_stereo, pan_gains};
use lynx_engine::recorder::{
    AutomationWrite, LiveClock, NoteRecorder, RecordMode, RecordedEvent, RecordedValue, TakeQuantize, commit_automation_points,
    commit_event_points, commit_lane_points, commit_note_batch, punch_ranges as marker_punch_ranges,
    recorded_automation_destination, AutomationDestination, LayoutStyle,
    live_tick_at,
};
use lynx_engine::take_recording::{
    self, Journal, LatencyPing, SampleFormat, TakeStream, WavTakeWriter, journal_text, place,
    repair_wav,
};
use lynx_engine_d::preview_player::{BROWSER_PREVIEW_SECONDS, browser_range};

use crate::audio_device::{DeviceBackend, DeviceManager, RecordingLatency};
use crate::input_drift::InputDrift;
use crate::sample_library::{PlaybackSource, SampleLibrary, SampleReloader};
use crate::transport::{RELAXED, Transport};

// --- instruments and plugins (the hosted formats are the factory's) ------------------------------------

/// A hosted audio effect (one mixer slot): stereo in place, with the state a project saves.
pub trait AudioPlugin: Send {
    fn name(&self) -> &str;
    fn latency_samples(&self) -> i32 {
        0
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]);
    fn save_state(&self) -> Vec<u8> {
        Vec::new()
    }
    fn load_state(&mut self, _bytes: &[u8]) {}
}

/// A channel's instrument: renders the scheduled notes of one block into its channel buffer.
pub trait Instrument: Send {
    fn name(&self) -> &str {
        "instrument"
    }
    fn render(&mut self, events: &[NoteEvent], frames: usize, left: &mut [f32], right: &mut [f32], sample_rate: f64);
    fn save_state(&self) -> Vec<u8> {
        Vec::new()
    }
    fn load_state(&mut self, _bytes: &[u8]) {}
}

/// Creates hosted plugins for a published song's slots and plugin channels (the VST/CLAP host's
/// side). `None` from a method means "no host for this here": built-ins play, the slot passes through.
pub trait PluginFactory: Send + Sync {
    fn create_effect(&self, song: &Song, track: i32, slot: usize, def: &EffectSlot) -> Option<Box<dyn AudioPlugin>>;
    fn create_instrument(&self, song: &Song, channel: usize, def: &ChannelDef) -> Option<Box<dyn Instrument>>;
}

/// A plugin used as an instrument: its notes arrive as the block's events (a factory that needs
/// MIDI note rendering wraps its plugin this way), its audio runs in place.
pub struct AudioPluginInstrument {
    pub plugin: Box<dyn AudioPlugin>,
}

impl Instrument for AudioPluginInstrument {
    fn name(&self) -> &str {
        self.plugin.name()
    }
    fn render(&mut self, _events: &[NoteEvent], _frames: usize, left: &mut [f32], right: &mut [f32], _rate: f64) {
        self.plugin.process(left, right);
    }
    fn save_state(&self) -> Vec<u8> {
        self.plugin.save_state()
    }
    fn load_state(&mut self, bytes: &[u8]) {
        self.plugin.load_state(bytes);
    }
}

struct ToneVoice {
    phase: f64,
    vel: f32,
    age: usize,
    release: bool,
    rel_age: usize,
}

/// The built-in synth stand-in (a sine + harmonic with a short envelope): pattern channels with no
/// sampler sample and no hosted plugin sound through this, deterministically.
#[derive(Default)]
pub struct ToneInstrument {
    voices: BTreeMap<i32, ToneVoice>,
}

impl Instrument for ToneInstrument {
    fn name(&self) -> &str {
        "tone"
    }
    fn render(&mut self, events: &[NoteEvent], frames: usize, left: &mut [f32], right: &mut [f32], rate: f64) {
        let mut sorted: Vec<&NoteEvent> = events.iter().collect();
        sorted.sort_by_key(|e| e.sample_offset);
        let mut at = 0usize;
        let mut render_range = |from: usize, to: usize, voices: &mut BTreeMap<i32, ToneVoice>| {
            for i in from..to.min(frames) {
                let mut l = 0.0f32;
                let mut r = 0.0f32;
                for (key, v) in voices.iter_mut() {
                    let freq = 440.0 * 2f64.powf((*key as f64 - 69.0) / 12.0);
                    v.phase += freq / rate.max(1.0);
                    let attack = (v.age as f32 / (0.005 * rate as f32).max(1.0)).min(1.0);
                    let rel = if v.release {
                        (1.0 - v.rel_age as f32 / (0.08 * rate as f32).max(1.0)).max(0.0)
                    } else {
                        1.0
                    };
                    let t = v.phase as f32;
                    let s = (std::f32::consts::TAU * t).sin() * 0.7 + (std::f32::consts::TAU * t * 2.0).sin() * 0.2;
                    let g = v.vel * attack * rel;
                    l += s * g;
                    r += s * g;
                    v.age += 1;
                    if v.release {
                        v.rel_age += 1;
                    }
                }
                left[i] += l;
                right[i] += r;
            }
        };
        for e in sorted {
            let off = (e.sample_offset.max(0) as usize).min(frames);
            if off > at {
                render_range(at, off, &mut self.voices);
                at = off;
            }
            match e.r#type {
                EventType::On => {
                    self.voices.insert(e.key, ToneVoice { phase: 0.0, vel: e.velocity.max(0.01), age: 0, release: false, rel_age: 0 });
                }
                EventType::Off => {
                    if let Some(v) = self.voices.get_mut(&e.key) {
                        v.release = true;
                    }
                }
                EventType::Choke => {
                    self.voices.remove(&e.key);
                }
                _ => {}
            }
        }
        if at < frames {
            render_range(at, frames, &mut self.voices);
        }
        self.voices.retain(|_, v| !(v.release && v.rel_age as f32 > 0.08 * rate as f32));
    }
}

struct SampleVoice {
    pos: f64,
    step: f64,
    vel: f32,
    release: bool,
    rel_age: usize,
}

/// A sampler channel: the decoded (or mapped) sample at the notes' pitches, from the sample's start.
pub struct SamplerInstrument {
    pub source: PlaybackSource,
    pub root_key: i32,
    voices: BTreeMap<i32, SampleVoice>,
}

impl Instrument for SamplerInstrument {
    fn name(&self) -> &str {
        "sampler"
    }
    fn render(&mut self, events: &[NoteEvent], frames: usize, left: &mut [f32], right: &mut [f32], rate: f64) {
        let src_rate = self.source.sample_rate().max(1.0);
        let mut sorted: Vec<&NoteEvent> = events.iter().collect();
        sorted.sort_by_key(|e| e.sample_offset);
        let mut at = 0usize;
        let mut render_range = |from: usize, to: usize, inst: &mut Self| {
            for i in from..to.min(frames) {
                let mut l = 0.0f32;
                let mut r = 0.0f32;
                let mut tmp_l = [0.0f32; 1];
                let mut tmp_r = [0.0f32; 1];
                for v in inst.voices.values_mut() {
                    let idx = v.pos as usize;
                    inst.source.read_range(idx, &mut tmp_l, &mut tmp_r);
                    let rel = if v.release { (1.0 - v.rel_age as f32 / 512.0).max(0.0) } else { 1.0 };
                    l += tmp_l[0] * v.vel * rel;
                    r += tmp_r[0] * v.vel * rel;
                    v.pos += v.step;
                    if v.release {
                        v.rel_age += 1;
                    }
                }
                left[i] += l;
                right[i] += r;
            }
        };
        for e in sorted {
            let off = (e.sample_offset.max(0) as usize).min(frames);
            if off > at {
                render_range(at, off, self);
                at = off;
            }
            match e.r#type {
                EventType::On => {
                    let ratio = 2f64.powf((e.key - self.root_key) as f64 / 12.0);
                    self.voices.insert(
                        e.key,
                        SampleVoice { pos: 0.0, step: ratio * src_rate / rate.max(1.0), vel: e.velocity.max(0.01), release: false, rel_age: 0 },
                    );
                }
                EventType::Off => {
                    if let Some(v) = self.voices.get_mut(&e.key) {
                        v.release = true;
                    }
                }
                EventType::Choke => {
                    self.voices.remove(&e.key);
                }
                _ => {}
            }
        }
        if at < frames {
            render_range(at, frames, self);
        }
        self.voices.retain(|_, v| v.pos < self.source.frames() as f64 && !(v.release && v.rel_age >= 512));
    }
}

// --- the engine -------------------------------------------------------------------------------------------

struct TakeState {
    insert: i32,
    recorded_on: i32,
    source_record: RecordSource,
    path: PathBuf,
    first_tick: f64,
    ticks_per_sample: f64,
    latency: i32,
    rate: f64,
    format: SampleFormat,
    stream: Arc<TakeStream>,
    done: Arc<AtomicBool>,
    writer: Option<std::thread::JoinHandle<i64>>,
    wraps: Vec<f64>,
    loop_record: bool,
}

struct AutomationTake {
    write: AutomationWrite,
    pending: Vec<RecordedValue>,
}

/// The keys held on inputs / the typing piano, per MIDI channel (`heldKeyCount` / `heldKeyBits`),
/// plus the last key hit (`lastHitKey`, Edison's "Last hit"). Presses and releases are balanced
/// counts that saturate at 255, and each channel keeps a 128-bit mask of the keys whose count is
/// above zero. All fields are atomic: the audio and message threads share them.
pub struct HeldKeys {
    counts: [[AtomicU8; 128]; 16],
    bits: [[AtomicU64; 2]; 16],
    last_hit: AtomicI32,
}

impl Default for HeldKeys {
    fn default() -> Self {
        Self::new()
    }
}

impl HeldKeys {
    pub fn new() -> Self {
        Self {
            counts: std::array::from_fn(|_| std::array::from_fn(|_| AtomicU8::new(0))),
            bits: std::array::from_fn(|_| std::array::from_fn(|_| AtomicU64::new(0))),
            last_hit: AtomicI32::new(60),
        }
    }

    /// `markHeldKey`: a key or channel outside 0..=127 / 0..=15 is ignored. A press also becomes
    /// the last hit. The count moves by one (a press stops at 255, a release stops at 0) and the
    /// channel's mask bit follows whether the count is above zero.
    pub fn mark(&self, midi_channel: i32, key: i32, on: bool) {
        if !(0..=127).contains(&key) || !(0..=15).contains(&midi_channel) {
            return;
        }
        let channel = midi_channel as usize;
        let key = key as usize;
        if on {
            self.last_hit.store(key as i32, Ordering::Relaxed);
        }
        let count = &self.counts[channel][key];
        let mut before = count.load(Ordering::Relaxed);
        let after = loop {
            let after = if on { before.saturating_add(1) } else { before.saturating_sub(1) };
            match count.compare_exchange_weak(before, after, Ordering::Relaxed, Ordering::Relaxed) {
                Ok(_) => break after,
                Err(actual) => before = actual,
            }
        };
        let bit = 1u64 << (key & 63);
        if after > 0 {
            self.bits[channel][key >> 6].fetch_or(bit, Ordering::Relaxed);
        } else {
            self.bits[channel][key >> 6].fetch_and(!bit, Ordering::Relaxed);
        }
    }

    /// `lastPlayedKey`.
    pub fn last_hit_key(&self) -> i32 {
        self.last_hit.load(Ordering::Relaxed)
    }

    /// `heldInputKeys`: every channel's mask merged, keys ascending.
    pub fn held_keys(&self) -> Vec<i32> {
        let mut all = [0u64; 2];
        for channel in &self.bits {
            for word in 0..2 {
                all[word] |= channel[word].load(Ordering::Relaxed);
            }
        }
        let mut keys = Vec::new();
        for word in 0..2 {
            for bit in 0..64 {
                if (all[word] >> bit) & 1 != 0 {
                    keys.push((word * 64 + bit) as i32);
                }
            }
        }
        keys
    }

    /// `heldInputKeyBits`: one channel's two mask words, zeros for an invalid channel.
    pub fn bits(&self, midi_channel: i32) -> [u64; 2] {
        if !(0..=15).contains(&midi_channel) {
            return [0; 2];
        }
        let channel = midi_channel as usize;
        [
            self.bits[channel][0].load(Ordering::Relaxed),
            self.bits[channel][1].load(Ordering::Relaxed),
        ]
    }
}

/// `AudioEngine`: see the module docs. Construct with [`AudioEngine::new`], open a device, publish
/// a song (a default empty one is published), then drive [`AudioEngine::audio_callback`] from the
/// device (the fake device in tests, a real driver in the app) and the recording/project methods
/// from the UI thread.
pub struct AudioEngine {
    pub transport: Arc<Transport>,
    pub devices: DeviceManager,
    pub samples: SampleLibrary,
    song: Song,
    graph: MixerGraph,
    instruments: Vec<Option<Box<dyn Instrument>>>,
    instrument_keys: Vec<String>,
    effects: Vec<Vec<Option<Box<dyn AudioPlugin>>>>,
    effect_keys: Vec<Vec<String>>,
    factory: Option<Arc<dyn PluginFactory>>,
    // per-insert buffers and PDC delay lines, sized at publish
    track_l: Vec<Vec<f32>>,
    track_r: Vec<Vec<f32>>,
    track_delays: Vec<DelayLine>,
    scratch_l: Vec<f32>,
    scratch_r: Vec<f32>,
    peaks: Vec<f32>,
    armed: Vec<bool>,
    recording_latency: RecordingLatency,
    ping: LatencyPing,
    capture: AudioCapture,
    takes: Vec<TakeState>,
    take_counter: i32,
    note_recorder: NoteRecorder,
    note_mode: RecordMode,
    note_quantize: TakeQuantize,
    note_cleared: Vec<i32>,
    automation_takes: Vec<AutomationTake>,
    drift: InputDrift,
    drift_on: bool,
    marker_plan: MarkerPlan,
    marker_version: u32,
    held_keys: HeldKeys,
    events: EventBuffer,
    project_path: String,
    block_frames: usize,
}

impl Default for AudioEngine {
    fn default() -> Self {
        Self::new(SampleLibrary::new(Box::new(crate::sample_library::MultiDecoder)))
    }
}

impl AudioEngine {
    pub fn new(samples: SampleLibrary) -> Self {
        let transport = Arc::new(Transport::default());
        let mut engine = Self {
            transport,
            devices: DeviceManager::default(),
            samples,
            song: Song::default(),
            graph: MixerGraph::default(),
            instruments: Vec::new(),
            instrument_keys: Vec::new(),
            effects: Vec::new(),
            effect_keys: Vec::new(),
            factory: None,
            track_l: Vec::new(),
            track_r: Vec::new(),
            track_delays: Vec::new(),
            scratch_l: Vec::new(),
            scratch_r: Vec::new(),
            peaks: Vec::new(),
            armed: Vec::new(),
            recording_latency: RecordingLatency::default(),
            ping: LatencyPing::default(),
            capture: AudioCapture::new(),
            takes: Vec::new(),
            take_counter: 0,
            note_recorder: NoteRecorder::new(),
            note_mode: RecordMode::Overdub,
            note_quantize: TakeQuantize::default(),
            note_cleared: Vec::new(),
            automation_takes: Vec::new(),
            drift: InputDrift::new(),
            drift_on: false,
            marker_plan: MarkerPlan::default(),
            marker_version: 0,
            held_keys: HeldKeys::new(),
            events: EventBuffer::new(),
            project_path: String::new(),
            block_frames: 512,
        };
        engine.publish_project();
        engine
    }

    pub fn with_factory(mut self, factory: Arc<dyn PluginFactory>) -> Self {
        self.factory = Some(factory);
        self.publish_project();
        self
    }

    pub fn song(&self) -> &Song {
        &self.song
    }
    pub fn song_mut(&mut self) -> &mut Song {
        &mut self.song
    }
    pub fn graph(&self) -> &MixerGraph {
        &self.graph
    }
    pub fn is_playing(&self) -> bool {
        self.transport.playing.load(RELAXED)
    }
    pub fn position_ticks(&self) -> f64 {
        self.transport.position_ticks.load(RELAXED)
    }
    pub fn recording_latency_mut(&mut self) -> &mut RecordingLatency {
        &mut self.recording_latency
    }

    // --- device / project publication -----------------------------------------------------------------

    /// Opens the device (saved setup first, else the default — see `DeviceManager::open`) and
    /// syncs the transport clock with it. Returns whether the saved setup was used.
    pub fn open_device(&mut self, backend: &dyn DeviceBackend, saved: Option<&crate::audio_device::DeviceSetup>, skip_saved: bool) -> Result<bool, crate::audio_device::OpenError> {
        let used_saved = self.devices.open(backend, saved, skip_saved)?;
        self.sync_transport_clock();
        Ok(used_saved)
    }

    fn sync_transport_clock(&mut self) {
        if let Some(d) = self.devices.device() {
            if d.sample_rate() > 0.0 {
                self.transport.sample_rate.store(d.sample_rate(), RELAXED);
            }
            if d.buffer_size() > 0 {
                self.block_frames = d.buffer_size();
            }
        }
        self.drift.reset(self.devices.device().map(|d| d.active_input_channels()).unwrap_or(0) as i32, 0, self.transport.sample_rate.load(RELAXED));
    }

    pub fn set_block_frames(&mut self, frames: usize) {
        self.block_frames = frames.max(1);
    }
    pub fn block_frames(&self) -> usize {
        self.block_frames
    }

    /// Brings the callback's view of the song up to date (the C++ `publishSong`): transport tempo /
    /// loop / markers, the mixer graph, and every channel instrument and slot plugin — recreated
    /// only when its identity changed, with its saved state carried over. Call after editing the song.
    pub fn publish_project(&mut self) {
        if self.song.mixer.is_empty() {
            self.song.mixer.push(MixerTrack::default()); // the Master always exists
        }
        self.transport.bpm.store(self.song.bpm, RELAXED);
        self.transport.project_bpm.store(self.song.bpm, RELAXED);
        self.transport.song_mode.store(self.song.mode == PlayMode::Song, RELAXED);
        self.transport.loop_start.store(self.song.loop_start as f64, RELAXED);
        self.transport.loop_end.store(if self.song.has_loop() { self.song.loop_end as f64 } else { 0.0 }, RELAXED);
        self.transport.song_end.store(self.song.song_length() as f64, RELAXED);
        let plan = make_marker_plan(&self.song, true);
        self.transport.publish_markers(&plan);
        // the metronome's time-signature table: the song's meter, then each signature marker
        let changes: Vec<(i64, i32, i32)> = self
            .song
            .markers_ref()
            .iter()
            .filter(|m| m.is_signature())
            .map(|m| (m.tick, m.numerator, m.denominator))
            .collect();
        self.transport.publish_signatures(self.song.bar_ticks(), self.song.beat_ticks(), &changes);
        self.marker_plan = plan;
        self.graph = build_mixer_graph(&self.song, &[]);
        self.rebuild_instruments();
        self.rebuild_effects();
        let tracks = (self.song.mixer.size()).max(1);
        self.track_l.resize_with(tracks, || vec![0.0; self.block_frames]);
        self.track_r.resize_with(tracks, || vec![0.0; self.block_frames]);
        for b in self.track_l.iter_mut().chain(self.track_r.iter_mut()) {
            if b.len() != self.block_frames {
                b.resize(self.block_frames, 0.0);
            }
        }
        self.scratch_l.resize(self.block_frames, 0.0);
        self.scratch_r.resize(self.block_frames, 0.0);
        self.armed.resize(tracks, false);
        self.peaks.resize(tracks, 0.0);
        // PDC: align every insert to the slowest path to the Master.
        let lat: Vec<i32> = (0..tracks as i32).map(|t| self.insert_latency(t)).collect();
        let max_lat = lat.iter().copied().max().unwrap_or(0);
        self.track_delays = lat.iter().map(|l| DelayLine::new((max_lat - l).max(0))).collect();
    }

    /// Replaces the song (a project load) and publishes it. `path` is remembered for take journals.
    pub fn set_song(&mut self, song: Song, project_path: &str) {
        self.song = song;
        self.project_path = project_path.to_string();
        self.publish_project();
    }

    /// The latency a take recorded through `insert` is compensated by (driver/measured/manual/PDC,
    /// per the recording settings; see `take_recording::compensation`).
    pub fn current_take_latency(&self, insert: i32) -> i32 {
        let pdc = if insert == 0 { 0 } else { self.insert_latency(insert) };
        self.devices.current_latency(&self.recording_latency, pdc).total()
    }

    fn insert_latency(&self, track: i32) -> i32 {
        if track < 0 || track as usize >= self.effects.len() {
            return 0;
        }
        self.effects[track as usize].iter().flatten().map(|p| p.latency_samples()).sum()
    }

    pub fn pdc_samples(&self) -> i32 {
        (0..self.effects.len() as i32).map(|t| self.insert_latency(t)).max().unwrap_or(0)
    }

    fn rebuild_instruments(&mut self) {
        let count = self.song.channels.size();
        let rate = self.transport.sample_rate.load(RELAXED);
        let _ = rate;
        let mut next: Vec<Option<Box<dyn Instrument>>> = Vec::with_capacity(count);
        let mut keys: Vec<String> = Vec::with_capacity(count);
        for i in 0..count {
            let ch = &self.song.channels[i];
            let key = format!("{}|{:?}|{}|{}", ch.uid, ch.instrument, ch.sample_path, ch.plugin.id);
            keys.push(key.clone());
            let keep = self.instrument_keys.get(i).is_some_and(|k| k == &key);
            if keep {
                next.push(self.instruments.get_mut(i).and_then(|o| o.take()));
                continue;
            }
            // a changed identity: carry the old plugin's state into the new instance when both host
            let old_state = if i < self.instruments.len() {
                self.instruments[i].as_ref().and_then(|old| {
                    let state = old.save_state();
                    (!state.is_empty()).then_some(state)
                })
            } else {
                None
            };
            let mut inst: Option<Box<dyn Instrument>> = None;
            if let Some(factory) = &self.factory {
                inst = factory.create_instrument(&self.song, i, ch);
            }
            if inst.is_none() {
                inst = if !ch.sample_path.is_empty() {
                    let path = Path::new(&ch.sample_path);
                    self.samples.load_playback(path).map(|source| {
                        Box::new(SamplerInstrument { source, root_key: 60, voices: BTreeMap::new() }) as Box<dyn Instrument>
                    })
                } else {
                    // a plugin channel with no factory is silent (its stand-in), not a guess tone:
                    // only the purely internal kinds get the built-in tone.
                    if ch.instrument == lynx_core::song::InstrumentKind::Plugin {
                        None
                    } else if ch.instrument == lynx_core::song::InstrumentKind::AudioClip && ch.sample_path.is_empty() {
                        None
                    } else {
                        Some(Box::new(ToneInstrument::default()) as Box<dyn Instrument>)
                    }
                };
            }
            if let (Some(state), Some(new)) = (old_state, inst.as_mut()) {
                new.load_state(&state);
            }
            next.push(inst);
        }
        self.instruments = next;
        self.instrument_keys = keys;
    }

    fn rebuild_effects(&mut self) {
        let tracks = self.song.mixer.size().max(1);
        let mut next: Vec<Vec<Option<Box<dyn AudioPlugin>>>> = Vec::with_capacity(tracks);
        let mut keys: Vec<Vec<String>> = Vec::with_capacity(tracks);
        for t in 0..tracks {
            let slots = self.song.mixer[t].effects.size();
            let mut row: Vec<Option<Box<dyn AudioPlugin>>> = Vec::with_capacity(slots);
            let mut krow: Vec<String> = Vec::with_capacity(slots);
            for s in 0..slots {
                let def = &self.song.mixer[t].effects[s];
                let key = format!("{:?}|{}|{}", def.kind, def.plugin.id, def.title);
                let manual = self.effect_keys.get(t).and_then(|r| r.get(s)).is_some_and(|k| k.starts_with("manual:"));
                let keep = manual || self.effect_keys.get(t).and_then(|r| r.get(s)).is_some_and(|k| k == &key);
                if keep {
                    let mut old = self.effects.get_mut(t).and_then(|r| r.get_mut(s)).and_then(|o| o.take());
                    if let Some(old_plugin) = old.as_mut() {
                        let _ = old_plugin;
                    }
                    row.push(old.take().map(|b| b));
                    krow.push(if manual { self.effect_keys[t][s].clone() } else { key });
                    continue;
                }
                let old_state = self.effects.get(t).and_then(|r| r.get(s)).and_then(|o| o.as_ref()).and_then(|old| {
                    let state = old.save_state();
                    (!state.is_empty()).then_some(state)
                });
                let mut plugin: Option<Box<dyn AudioPlugin>> = None;
                if def.enabled {
                    if let Some(factory) = &self.factory {
                        plugin = factory.create_effect(&self.song, t as i32, s, def);
                    }
                }
                if let (Some(state), Some(p)) = (old_state, plugin.as_mut()) {
                    p.load_state(&state);
                }
                row.push(plugin);
                krow.push(key);
            }
            next.push(row);
            keys.push(krow);
        }
        self.effects = next;
        self.effect_keys = keys;
    }

    /// Registers an effect instance directly (kept across publishes until its slot's identity
    /// changes under it — a "manual:" key). The factory's instances are the project's own.
    pub fn register_insert_plugin(&mut self, track: i32, slot: usize, plugin: Box<dyn AudioPlugin>) {
        if track < 0 || track as usize >= self.song.mixer.size() {
            return;
        }
        while self.effects.len() <= track as usize {
            self.effects.push(Vec::new());
            self.effect_keys.push(Vec::new());
        }
        let t = track as usize;
        while self.effects[t].len() <= slot {
            self.effects[t].push(None);
            self.effect_keys[t].push(String::new());
        }
        let name = plugin.name().to_string();
        self.effects[t][slot] = Some(plugin);
        self.effect_keys[t][slot] = format!("manual:{name}");
        self.publish_project_pdc_only();
    }

    fn publish_project_pdc_only(&mut self) {
        let tracks = self.song.mixer.size().max(1);
        let lat: Vec<i32> = (0..tracks as i32).map(|t| self.insert_latency(t)).collect();
        let max_lat = lat.iter().copied().max().unwrap_or(0);
        self.track_delays = lat.iter().map(|l| DelayLine::new((max_lat - l).max(0))).collect();
    }

    pub fn insert_plugin_latency(&self, track: i32) -> i32 {
        self.insert_latency(track)
    }

    // --- transport ---------------------------------------------------------------

    pub fn play(&mut self) {
        self.transport.playing.store(true, RELAXED);
    }
    pub fn stop(&mut self) {
        self.transport.playing.store(false, RELAXED);
        self.transport.count_in.store(0.0, RELAXED);
        self.transport.recording.store(false, RELAXED);
        // held notes end where the transport stopped
        let pos = self.transport.position_ticks.load(RELAXED);
        self.note_recorder.end(&self.song, pos);
        self.commit_finished_notes(true);
    }
    pub fn seek(&self, tick: f64) {
        self.transport.seek_request.store(tick.max(0.0), RELAXED);
        self.transport.user_jumps.fetch_add(1, Ordering::Relaxed);
    }
    pub fn rewind(&self) {
        self.transport.rewind_requested.store(true, RELAXED);
    }
    /// Count-in of `ticks` before playback (the recording pre-roll): playback starts when it ends.
    pub fn start_with_count_in(&self, ticks: f64) {
        self.transport.count_in.store(ticks.max(0.0), RELAXED);
        self.transport.playing.store(false, RELAXED);
    }
    pub fn set_metronome(&self, on: bool) {
        self.transport.metronome.store(on, RELAXED);
    }
    pub fn set_loop(&self, start: f64, end: f64) {
        self.transport.loop_start.store(start, RELAXED);
        self.transport.loop_end.store(end, RELAXED);
    }

    // --- callback ------------------------------------------------------------------------------------------------

    /// One device block: renders the published song for `frames` samples, taps the recording
    /// sources, and advances the transport (count-in, markers, loop). `input`/`out` are the device
    /// channels in order (channel slots are the device layer's mapping, already applied by the caller).
    pub fn audio_callback(&mut self, input: &[&[f32]], out: &mut [&mut [f32]]) {
        let n = out.first().map_or(0, |c| c.len());
        if n == 0 {
            return;
        }
        self.transport.callback_samples.store(n as i32, RELAXED);
        self.transport.in_device_callback.store(true, RELAXED);
        for o in out.iter_mut() {
            o.fill(0.0);
        }
        // input drift compensation (the ASIO path): the recorded/monitored input is the pulled one
        let mut owned_storage: Vec<Vec<f32>> = Vec::new();
        let mut owned_refs: Vec<&[f32]> = Vec::new();
        if self.drift_on && !input.is_empty() {
            let ch = input.len();
            let mut interleaved = vec![0.0f32; n * ch];
            for c in 0..ch {
                for i in 0..n {
                    interleaved[i * ch + c] = input[c].get(i).copied().unwrap_or(0.0);
                }
            }
            self.drift.push(Some(&interleaved), n as i32, 0.0);
            let mut pulled = vec![0.0f32; n * ch];
            let _ = self.drift.pull(&mut pulled, n as i32, 0.0);
            owned_storage = (0..ch).map(|c| (0..n).map(|i| pulled[i * ch + c]).collect()).collect();
            owned_refs = owned_storage.iter().map(|v| v.as_slice()).collect();
        }
        let input_ref: &[&[f32]] = if self.drift_on && !owned_refs.is_empty() { &owned_refs } else { input };

        self.transport.take_position_requests();
        self.transport.read_markers(&mut self.marker_plan, &mut self.marker_version);

        // recording takes tap the input (dry) here, gated on playback below in each sub-block
        let mut done = 0usize;
        let count_in_at_start = self.transport.count_in.load(RELAXED);
        let tps_total = self.transport.ticks_per_sample();
        let total_count_in = if count_in_at_start > 0.0 && !self.transport.playing.load(RELAXED) {
            self.transport.count_in_samples(count_in_at_start, n as i32) as usize
        } else {
            0
        };
        while done < n {
            let playing = self.transport.playing.load(RELAXED);
            let ci_now = self.transport.count_in.load(RELAXED);
            let ci_left = if ci_now > 0.0 && !playing { self.transport.count_in_samples(ci_now, (n - done) as i32) as usize } else { 0 };
            let mut step = (n - done).min(if ci_left > 0 { ci_left } else { n - done });
            let pos = self.transport.position_ticks.load(RELAXED);
            let mut jump_to: Option<f64> = None;
            let mut stop_after = false;
            if self.transport.song_mode.load(RELAXED) && (playing || ci_left > 0) {
                let pending = self.transport.pending_jump_at.load(RELAXED);
                let ms = marker_step(&self.marker_plan.clone(), pos, step as i32, tps_total.max(1e-9), pending);
                if ms.samples >= 0 && (ms.samples as usize) < step && ms.samples > 0 {
                    step = ms.samples as usize;
                }
                if ms.user_jump {
                    let to = self.transport.pending_jump_to.load(RELAXED);
                    jump_to = Some(if to >= 0.0 { to } else { pos });
                    self.transport.pending_jump_at.store(-1.0, RELAXED);
                    self.transport.pending_jump_to.store(-1.0, RELAXED);
                } else if let Some(j) = ms.jump {
                    match j.kind {
                        JumpKind::Stop => stop_after = true,
                        JumpKind::Pause | JumpKind::JumpThenPause => {
                            jump_to = Some(j.to as f64);
                        }
                        JumpKind::Jump => jump_to = Some(j.to as f64),
                        JumpKind::Metronome => {
                            let cur = self.transport.metronome.load(RELAXED);
                            self.transport.metronome.store(!cur, RELAXED);
                            self.transport.marker_metronome.fetch_add(1, RELAXED);
                            jump_to = Some(j.to as f64);
                        }
                    }
                }
            }
            if step == 0 {
                step = 1;
            }
            self.render_sub_block(input_ref, out, done, step, pos, playing, ci_now);
            if playing {
                let new_pos = pos + step as f64 * tps_total;
                self.transport.position_ticks.store(new_pos, RELAXED);
                self.wrap_position(new_pos);
            } else if ci_left > 0 {
                let _ = self.transport.update_count_in(count_in_at_start, ci_now, total_count_in as i32, done as i32, step as i32);
            }
            if let Some(to) = jump_to {
                self.transport.position_ticks.store(to, RELAXED);
                self.transport.user_jumps.fetch_add(1, RELAXED);
            }
            if stop_after {
                self.transport.playing.store(false, RELAXED);
                self.transport.count_in.store(0.0, RELAXED);
                self.transport.marker_stops.fetch_add(1, RELAXED);
                // silence the rest of the block
                done = n;
                break;
            }
            done += step;
        }
        // latency ping rides on the rendered output, measured by the caller closing the loop
        if self.ping.is_running() && !out.is_empty() {
            let first_in: Option<&[f32]> = input_ref.first().copied();
            let mut outs: Vec<&mut [f32]> = out.iter_mut().map(|c| &mut **c).collect();
            self.ping.process(first_in, &mut outs, n);
        }
        self.transport.callback_offset.store(0, RELAXED);
        self.transport.in_device_callback.store(false, RELAXED);
        self.transport.callback_playing.store(self.transport.playing.load(RELAXED), RELAXED);
    }

    fn wrap_position(&mut self, pos: f64) {
        let tps = self.transport.ticks_per_sample();
        let _ = tps;
        if self.transport.song_mode.load(RELAXED) {
            let ls = self.transport.loop_start.load(RELAXED);
            let le = self.transport.loop_end.load(RELAXED);
            if le > ls && pos >= le {
                self.record_wrap(le);
                self.transport.position_ticks.store(ls + (pos - le), RELAXED);
                return;
            }
            let se = self.transport.song_end.load(RELAXED);
            if se > 0.0 && pos >= se {
                self.record_wrap(se);
                self.transport.position_ticks.store(self.transport.song_start.load(RELAXED) + (pos - se), RELAXED);
            }
        } else if let Some(pat) = self.song.patterns.get(self.song.current_pattern.max(0) as usize) {
            let len = pat.effective_length(self.song.meter()) as f64;
            if len > 0.0 && pos >= len {
                self.record_wrap(len);
                self.transport.position_ticks.store(pos - len, RELAXED);
            }
        }
    }

    fn record_wrap(&mut self, at_tick: f64) {
        let ft: Vec<f64> = self.takes.iter().map(|t| at_tick - t.first_tick).collect();
        for (t, w) in self.takes.iter_mut().zip(ft) {
            if w > 0.0 {
                t.wraps.push(w);
            }
        }
    }

    fn render_sub_block(&mut self, input: &[&[f32]], out: &mut [&mut [f32]], offset: usize, step: usize, pos: f64, playing: bool, count_in_now: f64) {
        let rate = self.transport.sample_rate.load(RELAXED).max(1.0);
        let tps = self.transport.ticks_per_sample();
        let tracks = self.track_l.len().max(1);
        for t in 0..tracks {
            self.track_l[t][offset..offset + step].fill(0.0);
            self.track_r[t][offset..offset + step].fill(0.0);
        }
        self.scratch_l[..step].fill(0.0);
        self.scratch_r[..step].fill(0.0);
        // finish takes' dry input only while playback actually runs
        if playing && self.transport.recording.load(RELAXED) {
            self.push_take_inputs(input, offset, step);
        }

        if playing {
            // schedule this sub-block's notes
            self.events.clear();
            if self.transport.song_mode.load(RELAXED) {
                schedule_song(&self.song, pos, step as i32, tps, &mut self.events, false, None, true, self.transport.play_truncated_on_transport.load(RELAXED), false);
            } else if let Some(pat) = self.song.patterns.get(self.song.current_pattern.max(0) as usize).cloned() {
                let len = pat.effective_length(self.song.meter());
                let channels: Vec<ChannelDef> = self.song.channels.iter().cloned().collect();
                schedule_pattern_loop(&pat, len, pos, step as i32, tps, &mut self.events, self.song.swing, Some(&channels), true, -1.0, self.song.chance_seed, false);
            }
            let snap: Vec<NoteEvent> = self.events.as_slice().to_vec();
            // render each channel into the scratch, then its insert
            for ci in 0..self.instruments.len() {
                let evs: Vec<&NoteEvent> = snap.iter().filter(|e| e.channel == ci as i32).collect();
                if evs.is_empty() && self.instruments[ci].as_ref().map_or(true, |i| i.name() != "sampler") {
                    // still render plugin instruments (they may sound without notes)
                    if self.instruments[ci].is_none() {
                        continue;
                    }
                }
                let ch_volume = self.song.channels[ci].volume;
                let ch_pan = self.song.channels[ci].pan;
                let muted = self.song.channels[ci].muted || self.song.channels[ci].deactivated;
                self.scratch_l[..step].fill(0.0);
                self.scratch_r[..step].fill(0.0);
                let owned: Vec<NoteEvent> = evs.iter().map(|e| (*e).clone()).collect();
                if let Some(inst) = self.instruments[ci].as_mut() {
                    inst.render(&owned, step, &mut self.scratch_l[..step], &mut self.scratch_r[..step], rate);
                }
                if muted {
                    continue;
                }
                let (gl, gr) = pan_gains(ch_pan, ch_volume);
                let ins = self.song.channels[ci].mixer_track.max(0) as usize;
                let target = ins.min(tracks - 1);
                // channel 0..n -> insert; an out-of-range insert lands on the Master
                let target = if (self.song.channels[ci].mixer_track as usize) < tracks { ins } else { 0 };
                let _ = target;
                let t = if (self.song.channels[ci].mixer_track as usize) < tracks { ins } else { 0 };
                for i in 0..step {
                    self.track_l[t][offset + i] += self.scratch_l[i] * gl;
                    self.track_r[t][offset + i] += self.scratch_r[i] * gr;
                }
            }
        }

        // hardware input monitoring into armed/monitoring inserts
        for t in 1..tracks {
            let tr = &self.song.mixer[t];
            if tr.input_channel < 0 {
                continue;
            }
            let monitor = match tr.monitor {
                lynx_core::song::InputMonitor::Off => false,
                lynx_core::song::InputMonitor::On | lynx_core::song::InputMonitor::Automatic => true,
                lynx_core::song::InputMonitor::WhenArmed => self.armed.get(t).copied().unwrap_or(false),
            };
            if monitor {
                self.add_input_to_track(input, offset, step, t, tr.input_channel as usize, tr.input_stereo);
            }
        }

        // insert effects, in slot order, on the insert's own buffer
        for t in 1..tracks {
            if t >= self.effects.len() || !self.song.mixer[t].effects_on {
                continue;
            }
            let mut l = std::mem::take(&mut self.track_l[t]);
            let mut r = std::mem::take(&mut self.track_r[t]);
            for slot in self.effects[t].iter_mut() {
                if let Some(p) = slot.as_mut() {
                    p.process(&mut l[offset..offset + step], &mut r[offset..offset + step]);
                }
            }
            self.track_l[t] = l;
            self.track_r[t] = r;
        }

        // post-fader take taps (ExternalInput takes already pushed their dry input)
        if playing && self.transport.recording.load(RELAXED) {
            self.push_take_post_taps(offset, step);
        }

        // PDC alignment for inserts heading to the Master
        for t in 1..tracks {
            if self.song.mixer[t].to_master {
                if let Some(d) = self.track_delays.get_mut(t) {
                    let mut l = self.track_l[t][offset..offset + step].to_vec();
                    let mut r = self.track_r[t][offset..offset + step].to_vec();
                    d.process(&mut l, &mut r);
                    self.track_l[t][offset..offset + step].copy_from_slice(&l);
                    self.track_r[t][offset..offset + step].copy_from_slice(&r);
                }
            }
        }

        let mut master_l = vec![0.0f32; step];
        let mut master_r = vec![0.0f32; step];
        // metronome clicks (on the count-in clock while counting in, else the transport clock;
        // shortcut: clicks on a metronome insert join it after its effects, before routing)
        if self.transport.metronome.load(RELAXED) && !(self.transport.metronome_only_recording.load(RELAXED) && !self.transport.recording.load(RELAXED)) {
            let base_tick = if count_in_now > 0.0 && !playing { -count_in_now } else { pos };
            let target_track = self.transport.metronome_track.load(RELAXED);
            let vol = self.transport.metronome_volume.load(RELAXED) as f32;
            for i in 0..step {
                let tick = base_tick + i as f64 * tps;
                let beat = (tick / lynx_core::song::PPQ as f64).floor();
                let frac = tick - beat * lynx_core::song::PPQ as f64;
                let in_click = (frac / tps.max(1e-9)) as i32;
                if in_click >= 0 && in_click < 240 {
                    let accent = if (beat as i64).rem_euclid(self.transport.beats_per_bar.load(RELAXED).max(1) as i64) == 0 { 1.0 } else { 0.6 };
                    let v = vol * accent * (1.0 - in_click as f32 / 240.0) * ((in_click as f32 * 0.7).sin());
                    if target_track > 0 && (target_track as usize) < tracks {
                        self.track_l[target_track as usize][offset + i] += v;
                        self.track_r[target_track as usize][offset + i] += v;
                    } else {
                        master_l[i] += v;
                        master_r[i] += v;
                    }
                }
            }
        }

        // route inserts to their targets (the graph's inputs; tap sends take the source's output)
        let order: Vec<i32> = self.graph.mixer_order.clone();
        let audible: Vec<bool> = self.graph.mixer_audible.clone();
        let inputs: Vec<Vec<lynx_engine::rack_render::MixerInput>> = self.graph.mixer_inputs.clone();
        for &src in &order {
            if src < 1 || src as usize >= tracks {
                continue;
            }
            if audible.get(src as usize).copied() == Some(false) {
                continue;
            }
            let tr = &self.song.mixer[src as usize];
            let matrix = mixer_matrix_stereo(tr, tr.volume, tr.pan, self.song.pan_triangular, tr.stereo);
            for (target, ins) in inputs.iter().enumerate() {
                for input_edge in ins {
                    if input_edge.source != src {
                        continue;
                    }
                    let level = input_edge.level.max(0.0);
                    if level == 0.0 {
                        continue;
                    }
                    let scaled_l: Vec<f32> = self.track_l[src as usize][offset..offset + step].iter().map(|v| v * level).collect();
                    let scaled_r: Vec<f32> = self.track_r[src as usize][offset..offset + step].iter().map(|v| v * level).collect();
                    if target == 0 {
                        apply_matrix(&scaled_l, &scaled_r, &mut master_l, &mut master_r, step, matrix, &matrix);
                    } else if target < tracks {
                        let mut tl = self.track_l[target][offset..offset + step].to_vec();
                        let mut trr = self.track_r[target][offset..offset + step].to_vec();
                        apply_matrix(&scaled_l, &scaled_r, &mut tl, &mut trr, step, matrix, &matrix);
                        self.track_l[target][offset..offset + step].copy_from_slice(&tl);
                        self.track_r[target][offset..offset + step].copy_from_slice(&trr);
                    }
                }
            }
        }
        // the Master insert's own fader rides on top of what routes into it
        if tracks > 0 && !self.song.mixer[0].muted {
            let m = self.song.mixer[0].volume;
            for i in 0..step {
                master_l[i] *= m;
                master_r[i] *= m;
            }
        }

        for (oi, o) in out.iter_mut().enumerate() {
            let src = if oi % 2 == 1 { &master_r } else { &master_l };
            for i in 0..step.min(o.len().saturating_sub(offset)) {
                o[offset + i] += src[i];
            }
        }
        if tracks > 0 {
            self.peaks[0] = self.peaks[0].max(master_l.iter().chain(&master_r).fold(0.0f32, |a, v| a.max(v.abs())));
            for t in 1..tracks {
                let p = self.track_l[t][offset..offset + step].iter().chain(self.track_r[t][offset..offset + step].iter()).fold(0.0f32, |a, v| a.max(v.abs()));
                self.peaks[t] = self.peaks[t].max(p);
            }
        }
        // session tap: Master (0), a device input (INPUT), or an insert (n > 0)
        let source = self.capture.get_source();
        if source == 0 && playing {
            let l: Vec<f32> = master_l.clone();
            let r: Vec<f32> = master_r.clone();
            self.capture.push(0, &l, Some(&r), step as i32);
        } else if source == INPUT {
            let l: Vec<f32> = (0..step).map(|i| input.get(0).and_then(|c| c.get(offset + i)).copied().unwrap_or(0.0)).collect();
            let r: Vec<f32> = (0..step).map(|i| input.get(1).and_then(|c| c.get(offset + i)).copied().unwrap_or(0.0)).collect();
            self.capture.push(INPUT, &l, Some(&r), step as i32);
        } else if source > 0 && (source as usize) < tracks {
            let l = self.track_l[source as usize][offset..offset + step].to_vec();
            let r = self.track_r[source as usize][offset..offset + step].to_vec();
            self.capture.push(source, &l, Some(&r), step as i32);
        }
    }

    fn add_input_to_track(&mut self, input: &[&[f32]], offset: usize, step: usize, track: usize, channel: usize, stereo: bool) {
        for i in 0..step {
            let l = input.get(channel).and_then(|c| c.get(offset + i)).copied().unwrap_or(0.0);
            let r = if stereo { input.get(channel + 1).and_then(|c| c.get(offset + i)).copied().unwrap_or(l) } else { l };
            self.track_l[track][offset + i] += l;
            self.track_r[track][offset + i] += r;
        }
    }

    fn push_take_inputs(&mut self, input: &[&[f32]], offset: usize, step: usize) {
        // dry (ExternalInput / ExternalAndMixer) takes
        let takes: Vec<(usize, i32, i32, bool)> = self
            .takes
            .iter()
            .enumerate()
            .filter(|(_, t)| matches!(t.source_record, RecordSource::ExternalInput | RecordSource::ExternalAndMixer))
            .map(|(i, t)| {
                let ic = self.song.mixer.get(t.recorded_on.max(0) as usize).map(|m| m.input_channel).unwrap_or(-1);
                (i, t.recorded_on, ic, self.song.mixer.get(t.recorded_on.max(0) as usize).map_or(true, |m| m.input_stereo))
            })
            .collect();
        for (idx, _rec, ic, stereo) in takes {
            if ic < 0 {
                self.takes[idx].stream.push_silence(step);
                continue;
            }
            let l: Vec<f32> = (0..step).map(|i| input.get(ic as usize).and_then(|c| c.get(offset + i)).copied().unwrap_or(0.0)).collect();
            let r: Vec<f32> = if stereo {
                (0..step).map(|i| input.get(ic as usize + 1).and_then(|c| c.get(offset + i)).copied().unwrap_or(0.0)).collect()
            } else {
                l.clone()
            };
            self.takes[idx].stream.push(&[&l, &r], step);
        }
    }

    fn push_take_post_taps(&mut self, offset: usize, step: usize) {
        let idxs: Vec<usize> = self
            .takes
            .iter()
            .enumerate()
            .filter(|(_, t)| !matches!(t.source_record, RecordSource::ExternalInput))
            .map(|(i, _)| i)
            .collect();
        for idx in idxs {
            let t = &self.takes[idx];
            let (buf_l, buf_r): (&[f32], &[f32]) = if t.recorded_on == 0 {
                // the Master take taps the insert it plays through below via track buffers; 0 = track 0
                (&[], &[])
            } else if (t.recorded_on as usize) < self.track_l.len() {
                (&self.track_l[t.recorded_on as usize][offset..offset + step], &self.track_r[t.recorded_on as usize][offset..offset + step])
            } else {
                (&[], &[])
            };
            let l: Vec<f32> = buf_l.to_vec();
            let r: Vec<f32> = buf_r.to_vec();
            let owned_l = if l.is_empty() { vec![0.0; step] } else { l };
            let owned_r = if r.is_empty() { vec![0.0; step] } else { r };
            self.takes[idx].stream.push(&[&owned_l, &owned_r], step);
        }
    }

    // --- takes ----------------------------------------------------------------------------------------------------

    pub fn set_armed(&mut self, insert: i32, armed: bool) {
        if insert >= 0 && (insert as usize) < self.armed.len() {
            self.armed[insert as usize] = armed;
        }
    }
    pub fn is_armed(&self, insert: i32) -> bool {
        insert >= 0 && self.armed.get(insert as usize).copied().unwrap_or(false)
    }

    /// Starts a take on `insert`: opens its crash-safe WAV (on the writer thread), writes its
    /// journal, and captures from the current transport position. Recording must be on
    /// (`set_recording`) for the callback to push samples.
    pub fn start_take(&mut self, insert: i32, path: &Path, format: SampleFormat) -> Result<(), String> {
        if insert < 0 || insert as usize >= self.song.mixer.size() {
            return Err(format!("no mixer insert {insert}"));
        }
        if self.takes.iter().any(|t| t.insert == insert) {
            return Err(format!("insert {insert} is already recording a take"));
        }
        let rate = self.transport.sample_rate.load(RELAXED).max(1.0);
        let channels = 2i32;
        let stream = Arc::new(TakeStream::new(channels, 1 << 16));
        let done = Arc::new(AtomicBool::new(false));
        let mut writer = WavTakeWriter::new();
        if !writer.open(&path.to_string_lossy(), rate, channels, format, 0.25, 5.0, 0.0) {
            return Err(format!("could not create {}: {}", path.display(), writer.error()));
        }
        let journal = Journal {
            wav: path.to_string_lossy().into_owned(),
            first_tick: self.transport.position_ticks.load(RELAXED),
            ticks_per_sample: self.transport.ticks_per_sample(),
            sample_rate: rate,
            latency: self.current_take_latency(insert),
            insert: take_recording::playback_insert(&self.song, insert, RecordSource::ExternalInput),
            playlist_track: -1,
            project: self.project_path.clone(),
        };
        let _ = std::fs::write(format!("{}.lynxrec", path.display()), journal_text(&journal));
        let thread_stream = stream.clone();
        let thread_done = done.clone();
        let handle = std::thread::Builder::new()
            .name("lynx-take-writer".into())
            .spawn(move || {
                let mut l = vec![0.0f32; 4096];
                let mut r = vec![0.0f32; 4096];
                loop {
                    let n = {
                        let mut outs: [&mut [f32]; 2] = [&mut l, &mut r];
                        thread_stream.pull(&mut outs, 4096)
                    };
                    if n > 0 {
                        writer.write(&[&l[..n], &r[..n]], n);
                    } else if thread_done.load(Ordering::Acquire) && thread_stream.empty() {
                        break;
                    } else {
                        std::thread::sleep(std::time::Duration::from_millis(1));
                    }
                }
                let frames = writer.frames();
                writer.close();
                frames
            })
            .map_err(|e| e.to_string())?;
        self.takes.push(TakeState {
            insert,
            recorded_on: insert,
            source_record: self.song.mixer[insert as usize].record_source,
            path: path.to_path_buf(),
            first_tick: journal.first_tick,
            ticks_per_sample: journal.ticks_per_sample,
            latency: journal.latency,
            rate,
            format,
            stream,
            done,
            writer: Some(handle),
            wraps: Vec::new(),
            loop_record: self.transport.loop_end.load(RELAXED) > self.transport.loop_start.load(RELAXED),
        });
        self.transport.recording.store(true, RELAXED);
        Ok(())
    }

    pub fn set_recording(&self, on: bool) {
        self.transport.recording.store(on, RELAXED);
    }
    pub fn is_recording(&self) -> bool {
        self.transport.recording.load(RELAXED)
    }
    pub fn active_takes(&self) -> Vec<i32> {
        self.takes.iter().map(|t| t.insert).collect()
    }

    /// Stops the take on `insert`, places it on the Playlist (punch ranges / loop passes, latency
    /// compensation, the recording insert's track) and returns its placement + parts.
    pub fn stop_take(&mut self, insert: i32, loop_record: bool) -> Option<TakeResult> {
        let pos = self.takes.iter().position(|t| t.insert == insert)?;
        let mut take = self.takes.remove(pos);
        take.stream.finish();
        take.done.store(true, Ordering::Release);
        let frames = take.writer.take().and_then(|h| h.join().ok()).unwrap_or(0);
        let _ = std::fs::remove_file(format!("{}.lynxrec", take.path.display()));
        let mut repaired = 0i64;
        let _ = repair_wav(&take.path.to_string_lossy(), Some(&mut repaired), None);
        self.take_counter += 1;
        let track_name = self.song.mixer.get(take.recorded_on.max(0) as usize).map(|m| m.name.clone()).unwrap_or_default();
        let name = take_recording::take_name(&track_name, self.take_counter);
        let tps = take.ticks_per_sample.max(1e-9);
        let placement = place(take.first_tick, frames as f64 * tps, tps, take.latency);
        let parts = if loop_record && take.loop_record {
            take_recording::loop_passes(&placement, self.transport.loop_start.load(RELAXED) as i64, self.transport.loop_end.load(RELAXED) as i64, 0, take.wraps.clone())
        } else {
            let ranges: Vec<take_recording::PunchRange> = marker_punch_ranges(self.song.markers_ref()).iter().map(|r| take_recording::PunchRange { start: r.start, end: r.end }).collect();
            take_recording::punch(&placement, &ranges)
        };
        let play_insert = take_recording::playback_insert(&self.song, take.recorded_on, take.source_record);
        let file = take_recording::TakeFile { path: take.path.to_string_lossy().into_owned(), name, insert: play_insert, recorded_on: take.recorded_on };
        take_recording::place_take_clips(&mut self.song, &[file], &parts, take_recording::TakeOptions { loop_record, blend: false, last_pass_plays: false });
        self.transport.recording.store(false, RELAXED);
        self.publish_project();
        Some(TakeResult { frames, placement, parts, path: take.path })
    }

    // --- note / automation recording ------------------------------------------------------------------------

    pub fn start_note_recording(&mut self, loop_length: i64) {
        self.note_recorder.begin(loop_length);
        if self.song.mode == PlayMode::Song {
            self.note_recorder.set_linear(false);
        } else {
            self.note_recorder.set_pattern_origin(self.transport.position_ticks.load(RELAXED));
        }
        self.note_cleared.clear();
    }

    pub fn record_note_event(&mut self, event: &RecordedEvent) {
        if !self.transport.recording.load(RELAXED) {
            return;
        }
        let song = self.song.clone();
        self.note_recorder.add(&song, event);
        self.commit_finished_notes(false);
    }

    fn commit_finished_notes(&mut self, _final: bool) {
        let notes = self.note_recorder.take_finished();
        if notes.is_empty() {
            return;
        }
        let mode = self.note_mode;
        let q = self.note_quantize;
        let mut cleared = std::mem::take(&mut self.note_cleared);
        commit_note_batch(&mut self.song, &self.note_recorder, notes, mode, &q, &mut cleared, true, true);
        self.note_cleared = cleared;
    }

    pub fn stop_note_recording(&mut self) {
        let pos = self.transport.position_ticks.load(RELAXED);
        self.note_recorder.end(&self.song, pos);
        self.commit_finished_notes(true);
        self.publish_project();
    }

    pub fn note_recording_mode(&mut self, mode: RecordMode) {
        self.note_mode = mode;
    }
    pub fn note_quantize(&mut self, q: TakeQuantize) {
        self.note_quantize = q;
    }

    /// Records one automation value into the take for `target` (created on first use).
    pub fn record_automation(&mut self, mut write: AutomationWrite, tick: f64, value: f32) {
        let idx = match self.automation_takes.iter().position(|t| t.write.target == write.target) {
            Some(i) => i,
            None => {
                self.automation_takes.push(AutomationTake { write: std::mem::take(&mut write), pending: Vec::new() });
                self.automation_takes.len() - 1
            }
        };
        self.automation_takes[idx].pending.push(RecordedValue { tick, value });
    }

    /// Commits every automation take into the song (clip / lane / pattern events by destination).
    pub fn commit_automation_takes(&mut self) {
        let takes = std::mem::take(&mut self.automation_takes);
        for mut take in takes {
            if take.pending.is_empty() {
                continue;
            }
            let dest = recorded_automation_destination(self.song.mode == PlayMode::Song, LayoutStyle::Pattern, &take.write.target);
            match dest {
                AutomationDestination::AutomationClip => {
                    let points = std::mem::take(&mut take.pending);
                    commit_automation_points(&mut self.song, &mut take.write, &points, 0, false);
                }
                AutomationDestination::Lane => {
                    let points = std::mem::take(&mut take.pending);
                    commit_lane_points(&mut self.song, &mut take.write, &points, 0, false);
                }
                AutomationDestination::PatternEvents => {
                    let points = std::mem::take(&mut take.pending);
                    let pat = self.song.current_pattern;
                    let len = self.song.patterns.get(pat.max(0) as usize).map(|p| p.effective_length(self.song.meter())).unwrap_or(0);
                    commit_event_points(&mut self.song, pat, &mut take.write, &points, len, 0);
                }
            }
        }
        self.publish_project();
    }

    // --- session capture --------------------------------------------------------------------------------------

    /// Taps a source for the session recording: 0 = Master, [`INPUT`] = the device input, n = insert n.
    pub fn set_session_capture(&self, source: i32) {
        self.capture.set_source(source);
    }
    pub fn session_capture_source(&self) -> i32 {
        self.capture.get_source()
    }
    /// Everything the tap captured since the last drain, as (left, right).
    pub fn drain_session_capture(&self) -> (Vec<f32>, Vec<f32>) {
        let mut l = Vec::new();
        let mut r = Vec::new();
        self.capture.pull(&mut l, &mut r);
        (l, r)
    }
    /// Drains the tap into a WAV file (crash-safe writer); returns the frames written.
    pub fn write_session_capture(&self, path: &Path) -> Result<i64, String> {
        let (l, r) = self.drain_session_capture();
        let rate = self.transport.sample_rate.load(RELAXED);
        let mut w = WavTakeWriter::new();
        if !w.open(&path.to_string_lossy(), rate, 2, SampleFormat::Float32, 0.25, 5.0, 0.0) {
            return Err(format!("could not create {}: {}", path.display(), w.error()));
        }
        let ok = w.write(&[&l, &r], l.len());
        let frames = w.frames();
        w.close();
        if ok {
            Ok(frames)
        } else {
            Err(w.error().to_string())
        }
    }

    // --- latency ping --------------------------------------------------------------------------------------------

    /// Starts the round-trip latency ping (clicks out, listened for on the first device input).
    pub fn start_latency_ping(&mut self, clicks: i32, period: i32, level: f32) {
        self.ping.start(clicks, period, level);
    }
    pub fn latency_ping_running(&self) -> bool {
        self.ping.is_running()
    }
    pub fn latency_ping_result(&self) -> take_recording::PingResult {
        self.ping.result()
    }

    // --- input drift --------------------------------------------------------------------------------------------

    pub fn set_input_drift(&mut self, on: bool) {
        self.drift_on = on;
        if on {
            self.sync_transport_clock();
        }
    }
    pub fn input_drift(&self) -> &InputDrift {
        &self.drift
    }

    // --- cross-engine sample reload ----------------------------------------------------------------------------

    pub fn track_peak(&self, track: i32) -> f32 {
        if track == 0 {
            self.peaks.first().copied().unwrap_or(0.0)
        } else {
            self.peaks.get(track as usize).copied().unwrap_or(0.0)
        }
    }

    /// `markHeldKey`: see [`HeldKeys::mark`].
    pub fn mark_held_key(&self, midi_channel: i32, key: i32, on: bool) {
        self.held_keys.mark(midi_channel, key, on);
    }

    /// `lastPlayedKey`.
    pub fn last_played_key(&self) -> i32 {
        self.held_keys.last_hit_key()
    }

    /// `heldInputKeys`: every channel's held keys, ascending.
    pub fn held_input_keys(&self) -> Vec<i32> {
        self.held_keys.held_keys()
    }

    /// `heldInputKeyBits`: one channel's held-key mask.
    pub fn held_input_key_bits(&self, midi_channel: i32) -> [u64; 2] {
        self.held_keys.bits(midi_channel)
    }
}

/// The result of a stopped take: its frames, placement and the parts put on the Playlist.
#[derive(Clone, Debug)]
pub struct TakeResult {
    pub frames: i64,
    pub placement: take_recording::Placement,
    pub parts: Vec<take_recording::Part>,
    pub path: PathBuf,
}

impl AudioEngine {
    /// Count-in / tapper mute gain (round 190my: FL's curve, 1 when done).
    /// `left` = time left, `total` = total time. Returns 1.0 when no mute applies.
    pub fn tapper_mute_gain(left: f64, total: f64) -> f32 {
        if !(left > 0.0) || !(total > 0.0) {
            return 1.0;
        }
        let c = (std::f64::consts::FRAC_PI_2 * (left / total).clamp(0.0, 1.0)).cos();
        (0.01 + 0.99 * c.powf(18.0)) as f32
    }

    /// `songRunsOnPastEnd`: a live engine lets the Clip-launch layout play past the arranged song's
    /// end (`songwrap::playsOnPastEnd`). An export engine has no device and keeps the old wrap.
    pub fn song_runs_on_past_end(song: &Song, clip_launch_layout: bool, live_device: bool) -> bool {
        live_device && lynx_core::song::songwrap::plays_on_past_end(song, clip_launch_layout)
    }

    /// `songPlayheadTicks`: the position the playhead shows. It runs on unwrapped while the loop
    /// region plays, while the song is linear (a recording / bounce / Clip-launch playback) and in
    /// the Clip-launch layout with nothing arranged; otherwise it wraps at the song's length.
    pub fn song_playhead_ticks(position_ticks: f64, song: &Song, clip_launch_layout: bool, linear_song: bool) -> f64 {
        let tick = position_ticks.max(0.0);
        if song.loop_plays() || linear_song {
            return tick;
        }
        // round 190uq: with nothing arranged the transport runs on in the Clip-launch layout
        if !lynx_core::song::songwrap::arranged(song) && clip_launch_layout {
            return tick;
        }
        tick % (song.song_length().max(1) as f64)
    }

    /// `playheadAdvanceTicks`: how far the shown playhead moves past the last block, from the time
    /// since it started, capped at one block. 0 while stopped or without a running clock.
    pub fn playhead_advance_ticks(playing: bool, clock_running: bool, since_ms: f64, block_duration_ms: f64, ticks_per_ms: f64) -> f64 {
        if !playing || !clock_running {
            return 0.0;
        }
        since_ms.clamp(0.0, block_duration_ms.max(0.0)) * ticks_per_ms
    }

    /// `recordTickFor`: where an event heard at `event_ms` belongs on the timeline. With a
    /// stopped clock (or no callback since Play / the count-in started) it is the transport's own
    /// position, minus the count-in left while not playing. Otherwise the live clock, moved back
    /// by the Master's delay compensation when `compensate_played` is on (a note is recorded where
    /// the song was heard). `heard_latency_ms` is the caller's `heardLatencyMs()`.
    pub fn record_tick_for(
        clock: &LiveClock,
        event_ms: f64,
        position_ticks: f64,
        playing: bool,
        count_in: f64,
        compensate_played: bool,
        heard_latency_ms: f64,
    ) -> f64 {
        if !clock.running {
            return position_ticks - if playing { 0.0 } else { count_in };
        }
        live_tick_at(clock, event_ms, if compensate_played { heard_latency_ms } else { 0.0 })
    }

    /// `getPreviewInTimeProgress`: an in-time preview's progress 0..1 (0 while it
    /// is prepared or waits for its beat), -1 when none plays. `position` is the
    /// preview player's play position (-1 = nothing playing yet), `frames` the
    /// played sample's length.
    pub fn preview_in_time_progress(
        pending: bool,
        in_time: bool,
        has_preview: bool,
        position: f64,
        handed_at_ms: f64,
        now_ms: f64,
        frames: usize,
    ) -> f64 {
        if pending {
            return 0.0;
        }
        if !in_time || !has_preview {
            return -1.0;
        }
        if position < 0.0 {
            // (the audio thread takes the sample at its next block)
            return if now_ms - handed_at_ms < 200.0 { 0.0 } else { -1.0 };
        }
        if frames > 1 {
            (position / (frames - 1) as f64).clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    /// `setPreviewRange`: what the preview player is told for a Browser preview.
    /// `None` = no preview player, do nothing. `Some((start, end, fade_out))`
    /// is `setBrowserRange` (`end` 0 = to the file's end). A missing sample, or
    /// a full preview from the file's start, clears the range.
    pub fn preview_range_action(
        has_preview: bool,
        sample: Option<(i64, f64)>,
        start_fraction: f64,
        full: bool,
    ) -> Option<(i64, i64, bool)> {
        if !has_preview {
            return None;
        }
        let Some((frames, sample_rate)) = sample else {
            return Some((0, 0, false));
        };
        if full && start_fraction <= 0.0 {
            return Some((0, 0, false));
        }
        let r = browser_range(frames, sample_rate, start_fraction, full, BROWSER_PREVIEW_SECONDS);
        Some((r.start, if r.capped { r.end } else { 0 }, r.capped))
    }

    /// `shownTempo`: the Link session's tempo when Link is on and the session has one, else the song's.
    pub fn shown_tempo(link_enabled: bool, session_tempo: f64, song_bpm: f64) -> f64 {
        let session = if link_enabled { session_tempo } else { 0.0 };
        if session > 0.0 { session } else { song_bpm }
    }

    /// `workerCount`: `LYNX_WORKERS=n` fixes it (0..31); else one worker per performance core beyond
    /// the audio thread (at most 7), or, with no known topology, logical CPUs − 2 (at most 7).
    pub fn worker_count(forced: Option<&str>, performance_cores: i32, hardware_threads: i32) -> i32 {
        if let Some(forced) = forced {
            if !forced.is_empty() {
                return leading_int(forced).clamp(0, 31);
            }
        }
        if performance_cores > 0 {
            return (performance_cores - 1).clamp(0, 7);
        }
        (hardware_threads - 2).clamp(0, 7)
    }
}

// Windows process priority classes (the values of `winbase.h`).
pub const IDLE_PRIORITY_CLASS: u32 = 0x0000_0040;
pub const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;
pub const NORMAL_PRIORITY_CLASS: u32 = 0x0000_0020;
pub const ABOVE_NORMAL_PRIORITY_CLASS: u32 = 0x0000_8000;
pub const HIGH_PRIORITY_CLASS: u32 = 0x0000_0080;
pub const REALTIME_PRIORITY_CLASS: u32 = 0x0000_0100;

/// `priorityClassName`: the diagnostic name of a Windows process priority class. Unknown values
/// are JUCE hex text (lowercase, no leading zeros); 0 is "not seen".
pub fn priority_class_name(c: u32) -> String {
    match c {
        IDLE_PRIORITY_CLASS => "idle".into(),
        BELOW_NORMAL_PRIORITY_CLASS => "below normal".into(),
        NORMAL_PRIORITY_CLASS => "normal".into(),
        ABOVE_NORMAL_PRIORITY_CLASS => "above normal".into(),
        HIGH_PRIORITY_CLASS => "high".into(),
        REALTIME_PRIORITY_CLASS => "realtime".into(),
        0 => "not seen".into(),
        other => format!("{:x}", other as i64),
    }
}

/// What `choosePriorityClass` keeps: the class first found (not overwritten by ABOVE_NORMAL) and
/// the class now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PriorityClassState {
    pub found: u32,
    pub now: u32,
}

/// `choosePriorityClass`: `LYNX_PRIORITY_CLASS=above` makes a process not already ABOVE_NORMAL ask
/// for it (FL asks ABOVE_NORMAL); by default Windows' class is left as it is. `found` is the class
/// now and `set_class` asks for one, returning the class after the request (GetPriorityClass's
/// answer, so a refused request keeps the old class).
pub fn choose_priority_class(state: &mut PriorityClassState, env: Option<&str>, found: u32, set_class: &mut dyn FnMut(u32) -> u32) {
    let ask = env.unwrap_or("") == "above";
    if state.found == 0 || found != ABOVE_NORMAL_PRIORITY_CLASS {
        state.found = found;
    }
    state.now = if ask && found != ABOVE_NORMAL_PRIORITY_CLASS {
        set_class(ABOVE_NORMAL_PRIORITY_CLASS)
    } else {
        found
    };
}

/// One CPU's topology as `/sys/devices/system/cpu/cpuN` reports it: the CPU number, its
/// `topology/core_id` (`None` when the file is empty or missing) and `topology/physical_package_id`
/// (JUCE's `getIntValue`: 0 when empty).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CpuTopology {
    pub cpu: i32,
    pub core_id: Option<i32>,
    pub package_id: i32,
}

/// `performanceCores` (Windows): the physical cores in the fastest efficiency class. Higher
/// classes are faster, so the P cores of a hybrid CPU win; all classes equal (a non-hybrid CPU)
/// counts them all. Empty = unknown (0). Mirrors the C++ loop, including a first class of -1.
pub fn performance_cores_from_efficiency_classes(classes: &[i32]) -> i32 {
    let mut best = -1i32;
    let mut count = 0i32;
    for &class in classes {
        if class > best {
            best = class;
            count = 0;
        }
        if class == best {
            count += 1;
        }
    }
    count
}

/// `performanceCores` (macOS): `hw.perflevel0.physicalcpu` when it is positive, else
/// `hw.physicalcpu` (both 0 when unread).
pub fn performance_cores_apple(perf_level0: i32, physical: i32) -> i32 {
    if perf_level0 > 0 { perf_level0 } else { physical }
}

/// Whether `cpu` is in the hybrid performance set `/sys/devices/cpu_core/cpus` (`"0-15,32-47"`).
/// Empty = every CPU. Each comma token is `from` or `from-to`, parsed with JUCE's `getIntValue`,
/// so a token with no number is the range 0-0.
pub fn hybrid_cpu_in_set(spec: &str, cpu: i32) -> bool {
    if spec.is_empty() {
        return true;
    }
    for range in spec.split(',') {
        let from = leading_int(range);
        let to = match range.split_once('-') {
            Some((_, rest)) => leading_int(rest),
            None => from,
        };
        if cpu >= from && cpu <= to {
            return true;
        }
    }
    false
}

/// `performanceCores` (Linux): the unique (package, core) pairs among the hybrid set's CPUs.
/// A CPU without a core id is skipped; the package id groups the same core number on two sockets.
pub fn performance_cores_linux(cpus: &[CpuTopology], hybrid_cpus: &str) -> i32 {
    let mut cores: Vec<(i32, i32)> = Vec::new();
    for cpu in cpus {
        let Some(core) = cpu.core_id else { continue };
        if !hybrid_cpu_in_set(hybrid_cpus, cpu.cpu) {
            continue;
        }
        let id = (cpu.package_id, core);
        if !cores.contains(&id) {
            cores.push(id);
        }
    }
    cores.len() as i32
}

/// What a position jump does: seek at once, or wait for the next quantized tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum JumpPlan {
    Seek(f64),
    Wait { at: f64, to: f64 },
}

/// `jumpTo`: the tick clamps at 0. Stopped, unquantized, or outside Song mode it seeks at once;
/// playing in Song mode with "Quantize song jumps" it waits for the next beat / bar(s), which the
/// audio thread applies at `at`.
pub fn plan_jump(tick: f64, playing: bool, quantize: i32, song_mode: bool, song: &Song, position_ticks: f64) -> JumpPlan {
    let tick = tick.max(0.0);
    if !playing || quantize <= 0 || !song_mode {
        return JumpPlan::Seek(tick);
    }
    let at = lynx_core::song::markerplan::markers::quantized_jump_tick(song, position_ticks, quantize) as f64;
    JumpPlan::Wait { at, to: tick }
}

/// `jumpToNextMarker`: the marker a next / previous jump goes to from `here` (the position, or
/// where a waiting quantized jump is going). A marker must be over half a tick away; forward
/// takes the first one, backward the last. `None` = no marker that way.
pub fn next_marker_index(marker_ticks: &[i64], here: f64, forward: bool) -> Option<usize> {
    let mut best = None;
    for (i, &tick) in marker_ticks.iter().enumerate() {
        let tick = tick as f64;
        let past = if forward { tick > here + 0.5 } else { tick < here - 0.5 };
        if past {
            if forward {
                return Some(i);
            }
            best = Some(i);
        }
    }
    best
}

/// `estimatedPositionNow`: the position only moves block by block, so the shown playhead is
/// interpolated by the time since the last block (at most 100 ms), while the transport plays.
pub fn estimated_position_now(position_ticks: f64, playing: bool, elapsed_ms: f64, sample_rate: f64, ticks_per_sample: f64) -> f64 {
    let mut tick = position_ticks;
    if playing {
        tick += elapsed_ms.clamp(0.0, 100.0) * 0.001 * sample_rate * ticks_per_sample;
    }
    tick
}

/// The audio file extensions `embeddedSampleFileName` recognises (lowercase, with the dot).
const EMBEDDED_AUDIO_EXTENSIONS: [&str; 10] = [".wav", ".wave", ".flac", ".aif", ".aiff", ".mp3", ".ogg", ".wv", ".m4a", ".opus"];

/// JUCE's `File::createLegalFileName`: characters no file name may hold become '_', and
/// trailing dots / spaces go (the same rule `lynx-platform::cross_clipboard` ports).
fn legal_file_name(name: &str) -> String {
    let mut out: String = name
        .chars()
        .map(|c| if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') { '_' } else { c })
        .collect();
    while out.ends_with('.') || out.ends_with(' ') {
        out.pop();
    }
    out
}

fn last_char_index(text: &str, wanted: char) -> Option<usize> {
    let mut found = None;
    for (index, c) in text.chars().enumerate() {
        if c == wanted {
            found = Some(index);
        }
    }
    found
}

fn char_prefix(text: &str, chars: usize) -> String {
    text.chars().take(chars).collect()
}

fn char_suffix(text: &str, from: usize) -> String {
    text.chars().skip(from).collect()
}

/// `embeddedSampleFileName` (AudioEngine.cpp, round 190rm / 190tg): the name an embedded
/// sample is saved under, `"<name>-<hash>"` plus the extension its name gives when it is an
/// audio type (a DAWproject embeds FLAC, AIFF, MP3...: "x.flac" must not be saved as
/// "x.flac-<hash>.wav"); else ".wav" (FL's embedded samples have no extension). A sample
/// that came from an earlier import keeps one hash, not one more per export -> import cycle
/// ("Loop 90.wav-1012f59c-1012f59c" in round 190rj's corpus): an earlier "-<8 hex digits>"
/// (and an audio type before it) goes, repeatedly. `hash` is the caller's hex digest text.
pub fn embedded_sample_file_name(name: &str, hash: &str) -> String {
    // juce::String::fromUTF8 (name.c_str()): the C string ends at the first NUL.
    let mut stem = name.split('\0').next().unwrap_or("").to_string();
    let mut ext = ".wav".to_string();
    if let Some(dot) = last_char_index(&stem, '.') {
        if dot > 0 {
            let e = char_suffix(&stem, dot).to_lowercase();
            if EMBEDDED_AUDIO_EXTENSIONS.contains(&e.as_str()) {
                stem = char_prefix(&stem, dot);
                ext = if e == ".wave" { ".wav".to_string() } else { e };
            }
        }
    }
    loop {
        let Some(dash) = last_char_index(&stem, '-') else { break };
        if dash == 0 || stem.chars().count() - dash != 9 {
            break;
        }
        let hex: String = stem.chars().skip(dash + 1).collect();
        if !hex.chars().all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c)) {
            break;
        }
        stem = char_prefix(&stem, dash);
        if let Some(inner) = last_char_index(&stem, '.') {
            if inner > 0 && EMBEDDED_AUDIO_EXTENSIONS.contains(&char_suffix(&stem, inner).to_lowercase().as_str()) {
                stem = char_prefix(&stem, inner);
            }
        }
    }
    format!("{}-{}{}", legal_file_name(&stem), hash, ext)
}

/// `remoteFreshTargets` (AudioEngine.cpp): the instance ids a remote transaction's staged
/// song (`after`) holds that `before` did not — fresh channels and fresh mixer effects.
/// Ids only in `before` (removed by the edit) are not reported, and duplicates collapse.
pub fn remote_fresh_targets(before: &Song, after: &Song) -> HashSet<u64> {
    let mut existing: HashSet<u64> = HashSet::new();
    for channel in before.channels.iter() {
        existing.insert(channel.instance.id);
    }
    for track in before.mixer.iter() {
        for effect in track.effects.iter() {
            existing.insert(effect.instance.id);
        }
    }
    let mut fresh: HashSet<u64> = HashSet::new();
    for channel in after.channels.iter() {
        if !existing.contains(&channel.instance.id) {
            fresh.insert(channel.instance.id);
        }
    }
    for track in after.mixer.iter() {
        for effect in track.effects.iter() {
            if !existing.contains(&effect.instance.id) {
                fresh.insert(effect.instance.id);
            }
        }
    }
    fresh
}

/// `AudioEngine::RecordingSettings` (AudioEngine.h, round 163): the recording options saved in
/// `<settings>/recording.txt` by `setRecordingSettings` and read back by `loadRecordingSettings`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordingSettings {
    pub format: SampleFormat,
    pub track_take_names: bool,
    pub manual_offset: i32,
    pub use_measured: bool,
    pub measured: BTreeMap<String, i32>,
    pub ping_output: i32,
    pub ping_input: i32,
}

impl Default for RecordingSettings {
    fn default() -> Self {
        Self {
            format: SampleFormat::Pcm24,
            track_take_names: true,
            manual_offset: 0,
            use_measured: true,
            measured: BTreeMap::new(),
            ping_output: 0,
            ping_input: 0,
        }
    }
}

/// `loadRecordingSettings` (AudioEngine.cpp): one `key=value` per line; unknown keys are
/// ignored, a repeated `measured` key overwrites, and every numeric field goes through
/// JUCE's `getIntValue` (leading int, 0 when there is none) with the C++'s clamps.
pub fn parse_recording_settings(text: &str) -> RecordingSettings {
    let mut settings = RecordingSettings::default();
    for raw in text.lines() {
        let (key, value) = match raw.find('=') {
            Some(eq) => (raw[..eq].trim(), &raw[eq + 1..]),
            // upTo/fromFirstOccurrenceOf ("=", ..., false): no '=' -> key and value are both ""
            None => ("", ""),
        };
        match key {
            "format" => {
                settings.format = match value.trim() {
                    "float32" => SampleFormat::Float32,
                    "pcm16" => SampleFormat::Pcm16,
                    _ => SampleFormat::Pcm24,
                };
            }
            "trackTakeNames" => settings.track_take_names = leading_int(value) != 0,
            "manualOffset" => settings.manual_offset = leading_int(value).clamp(-48000, 48000),
            "useMeasured" => settings.use_measured = leading_int(value) != 0,
            "pingOutput" => settings.ping_output = leading_int(value).clamp(0, 63),
            "pingInput" => settings.ping_input = leading_int(value).clamp(0, 63),
            // measured=<samples>\t<setup key>; without a tab both halves are ""
            // (from/upToFirstOccurrenceOf with returnWholeStringIfNotFound=false), so the
            // samples read as 0 under the empty setup key
            "measured" => {
                let (samples, setup_key) = match value.find('\t') {
                    Some(tab) => (&value[..tab], &value[tab + 1..]),
                    None => ("", ""),
                };
                settings.measured.insert(setup_key.to_string(), leading_int(samples));
            }
            _ => {}
        }
    }
    settings
}

/// The `recording.txt` body `setRecordingSettings` writes: fixed field order, `measured`
/// lines in setup-key order (the C++ `std::map`), every line `\n`-terminated, values as
/// stored (the clamps above are a load-time rule, not applied here).
pub fn recording_settings_text(settings: &RecordingSettings) -> String {
    let mut text = String::new();
    text.push_str("format=");
    text.push_str(match settings.format {
        SampleFormat::Float32 => "float32",
        SampleFormat::Pcm16 => "pcm16",
        SampleFormat::Pcm24 => "pcm24",
    });
    text.push_str("\ntrackTakeNames=");
    text.push_str(if settings.track_take_names { "1" } else { "0" });
    text.push_str("\nmanualOffset=");
    text.push_str(&settings.manual_offset.to_string());
    text.push_str("\nuseMeasured=");
    text.push_str(if settings.use_measured { "1" } else { "0" });
    text.push_str("\npingOutput=");
    text.push_str(&settings.ping_output.to_string());
    text.push_str("\npingInput=");
    text.push_str(&settings.ping_input.to_string());
    text.push('\n');
    for (key, samples) in &settings.measured {
        text.push_str("measured=");
        text.push_str(&samples.to_string());
        text.push('\t');
        text.push_str(key);
        text.push('\n');
    }
    text
}

/// `songSamplePaths` (AudioEngine.cpp): the sample files a song's channels and effects read
/// — what the rack build asks the sample provider for, and what an import preloads in
/// parallel (`decodeSamplesInParallel`). A channel's own `sample_path` counts only for the
/// instruments that load their channel's sample (sampler, audio clip, granulizer,
/// wavetraveller, fruityslicer, slicex, FL Keys, DirectWave); zone paths always count, as
/// do effect sample paths. Empty paths are skipped and duplicates keep their first place.
/// (Not `lynx-engine-d`'s export-packing list of the same name, which is channels only.)
pub fn song_sample_paths(song: &Song) -> Vec<String> {
    fn add_path(paths: &mut Vec<String>, path: &str) {
        if !path.is_empty() && !paths.iter().any(|p| p == path) {
            paths.push(path.to_string());
        }
    }
    let mut paths: Vec<String> = Vec::new();
    for channel in song.channels.iter() {
        if matches!(
            channel.instrument,
            InstrumentKind::Sampler
                | InstrumentKind::AudioClip
                | InstrumentKind::Granulizer
                | InstrumentKind::Wavetraveller
                | InstrumentKind::Fruityslicer
                | InstrumentKind::Slicex
                | InstrumentKind::Flkeys
                | InstrumentKind::Directwave
        ) {
            add_path(&mut paths, &channel.sample_path);
        }
        for zone in &channel.zones {
            add_path(&mut paths, &zone.path);
        }
    }
    for track in song.mixer.iter() {
        for effect in track.effects.iter() {
            add_path(&mut paths, &effect.sample_path);
        }
    }
    paths
}

/// `saveEmbeddedOnce` (AudioEngine.cpp, rounds 190rm/190tg): saves an embedded sample's
/// bytes under `file` once. A file already holding exactly these bytes is used again; one
/// that differs (a changed byte on disk, or another sample with the same start and size —
/// the name only ever keyed a hash of the name, not the content) is left as it is, for the
/// projects that already use it, and the new bytes go to a sibling named by their full
/// XXH3 hash (`"<stem>-<16 hex><ext>"`, logged the first time through the cache-check log).
/// Returns the file the bytes live in, or `None` when it could not be written
/// (`safewrite::replaceWithData`'s temp-file-then-move, via `lynx-engine-d`).
pub fn save_embedded_once(file: &Path, wav: &[u8]) -> Option<PathBuf> {
    fn same_bytes(path: &Path, wav: &[u8]) -> bool {
        std::fs::read(path).map(|existing| existing == wav).unwrap_or(false)
    }
    if !file.is_file() {
        return lynx_engine_d::safe_write::write_data(file, wav).is_ok().then(|| file.to_path_buf());
    }
    if same_bytes(file, wav) {
        return Some(file.to_path_buf());
    }
    // File::getFileNameWithoutExtension / getFileExtension: split at the file name's last '.'
    let file_name = file.file_name()?.to_string_lossy().into_owned();
    let (stem, ext) = match file_name.rfind('.') {
        Some(dot) => (&file_name[..dot], &file_name[dot..]),
        None => (file_name.as_str(), ""),
    };
    let own = file.with_file_name(format!("{}-{:016x}{}", stem, crate::cache_check::hash(wav), ext));
    if own.is_file() && same_bytes(&own, wav) {
        return Some(own);
    }
    let verdict = if std::fs::metadata(file).map(|m| m.len()).unwrap_or(u64::MAX) == wav.len() as u64 {
        crate::cache_check::Verdict::Mismatch
    } else {
        crate::cache_check::Verdict::Truncated
    };
    crate::cache_check::report_rebuilt(&file.to_string_lossy(), verdict);
    lynx_engine_d::safe_write::write_data(&own, wav).is_ok().then(|| own)
}

/// JUCE's `String::getIntValue`: the leading integer of the text, 0 when there is none.
fn leading_int(text: &str) -> i32 {
    let text = text.trim_start();
    let (sign, digits) = match text.as_bytes().first() {
        Some(b'-') => (-1i64, &text[1..]),
        Some(b'+') => (1i64, &text[1..]),
        _ => (1i64, text),
    };
    let digits: String = digits.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        return 0;
    }
    let value = digits.parse::<i64>().unwrap_or(i64::MAX);
    (sign * value).clamp(i32::MIN as i64, i32::MAX as i64) as i32
}

#[cfg(test)]
mod tests {
    use super::{AudioEngine, HeldKeys, LiveClock, Song};

    fn approx(a: f32, b: f32) {
        assert!((a - b).abs() < 1.0e-6, "{a} != {b}");
    }

    #[test]
    fn tapper_mute_gain_edges() {
        // no mute when left/total is not positive
        approx(AudioEngine::tapper_mute_gain(0.0, 1.0), 1.0);
        approx(AudioEngine::tapper_mute_gain(-1.0, 1.0), 1.0);
        approx(AudioEngine::tapper_mute_gain(1.0, 0.0), 1.0);
        approx(AudioEngine::tapper_mute_gain(1.0, -1.0), 1.0);
        // fully muted at the start (left == total): cos(pi/2)=0 -> 0.01
        approx(AudioEngine::tapper_mute_gain(1.0, 1.0), 0.01);
        // done (left tiny relative to total) -> near 1
        assert!(AudioEngine::tapper_mute_gain(0.0001, 1.0) > 0.999);
    }

    #[test]
    fn tapper_mute_gain_monotonic_and_clamped() {
        // more time left => smaller gain (more muted)
        let a = AudioEngine::tapper_mute_gain(0.25, 1.0);
        let b = AudioEngine::tapper_mute_gain(0.5, 1.0);
        let c = AudioEngine::tapper_mute_gain(0.75, 1.0);
        assert!(a > b && b > c, "{a} {b} {c}");
        // left > total clamps to total
        approx(AudioEngine::tapper_mute_gain(2.0, 1.0), AudioEngine::tapper_mute_gain(1.0, 1.0));
        // always in [0.01, 1]
        for i in 0..=20 {
            let g = AudioEngine::tapper_mute_gain(i as f64 / 20.0, 1.0);
            assert!((0.01..=1.0 + 1.0e-6).contains(&g), "{g}");
        }
    }

    #[test]
    fn held_keys_press_and_release_balance_per_channel() {
        let keys = HeldKeys::new();
        assert_eq!(keys.last_hit_key(), 60); // the C++ default
        keys.mark(0, 60, true);
        assert_eq!(keys.bits(0), [1u64 << 60, 0]);
        assert_eq!(keys.held_keys(), vec![60]);
        assert_eq!(keys.last_hit_key(), 60);
        // a second press keeps the key held, one release does not clear it
        keys.mark(0, 60, true);
        keys.mark(0, 60, false);
        assert_eq!(keys.bits(0), [1u64 << 60, 0]);
        // the balanced release clears the bit
        keys.mark(0, 60, false);
        assert_eq!(keys.bits(0), [0, 0]);
        assert!(keys.held_keys().is_empty());
        // a release with no press stays at zero
        keys.mark(0, 60, false);
        assert_eq!(keys.bits(0), [0, 0]);
    }

    #[test]
    fn held_keys_span_both_mask_words() {
        let keys = HeldKeys::new();
        keys.mark(2, 63, true);
        keys.mark(2, 64, true);
        keys.mark(2, 127, true);
        assert_eq!(keys.bits(2), [(1u64 << 63), 1 | (1u64 << 63)]);
        assert_eq!(keys.held_keys(), vec![63, 64, 127]);
        keys.mark(2, 64, false);
        assert_eq!(keys.bits(2), [(1u64 << 63), 1u64 << 63]);
    }

    #[test]
    fn held_keys_ignore_out_of_range_keys_and_channels() {
        let keys = HeldKeys::new();
        keys.mark(0, 72, true);
        for channel in [-1, 16] {
            keys.mark(channel, 61, true);
            assert_eq!(keys.bits(channel), [0, 0]);
        }
        for key in [-1, 128] {
            keys.mark(0, key, true);
        }
        assert_eq!(keys.bits(0), [0, 1u64 << 8]); // 72 is bit 8 of the second word
        assert_eq!(keys.held_keys(), vec![72]);
        assert_eq!(keys.last_hit_key(), 72); // an ignored press does not become the last hit
    }

    #[test]
    fn held_key_count_saturates_at_255() {
        let keys = HeldKeys::new();
        for _ in 0..256 {
            keys.mark(0, 40, true);
        }
        keys.mark(0, 40, false); // 255 presses were kept, so one release leaves it held
        assert_eq!(keys.bits(0), [1u64 << 40, 0]);
        for _ in 0..255 {
            keys.mark(0, 40, false);
        }
        assert_eq!(keys.bits(0), [0, 0]);
    }

    #[test]
    fn held_input_keys_merge_channels_in_key_order() {
        let keys = HeldKeys::new();
        keys.mark(1, 2, true);
        keys.mark(0, 70, true);
        keys.mark(1, 70, true);
        assert_eq!(keys.held_keys(), vec![2, 70]); // merged, no duplicate, ascending
        assert_eq!(keys.bits(0), [0, 1u64 << 6]); // 70 is bit 6 of the second word
        assert_eq!(keys.bits(1), [1u64 << 2, 1u64 << 6]); // key 2 and key 70
    }

    #[test]
    fn last_hit_is_the_newest_press_only() {
        let keys = HeldKeys::new();
        keys.mark(0, 72, true);
        assert_eq!(keys.last_hit_key(), 72);
        keys.mark(0, 72, false);
        assert_eq!(keys.last_hit_key(), 72); // a release does not move it
        keys.mark(5, 100, true);
        assert_eq!(keys.last_hit_key(), 100);
    }

    #[test]
    fn engine_exposes_the_held_keys() {
        let engine = AudioEngine::default();
        engine.mark_held_key(3, 61, true);
        assert_eq!(engine.held_input_key_bits(3), [1u64 << 61, 0]);
        assert!(engine.held_input_keys().contains(&61));
        assert_eq!(engine.last_played_key(), 61);
        engine.mark_held_key(3, 61, false);
        assert_eq!(engine.held_input_key_bits(3), [0, 0]);
    }

    #[test]
    fn publishing_a_song_publishes_its_signature_table() {
        use crate::transport::{Signature, MAX_SIGNATURES};
        // a fresh engine publishes the default song: slot 0 is its 4/4 meter (4·PPQ ticks, PPQ-tick beats)
        let engine = AudioEngine::default();
        let mut out = [Signature::default(); MAX_SIGNATURES];
        let mut version = 0;
        assert_eq!(engine.transport.read_signatures(&mut out, &mut version), Some(1));
        assert_eq!(out[0], Signature { tick: 0, length: 3840, beat: 960 });
        assert_eq!(engine.transport.read_signatures(&mut out, &mut version), None);
    }

    #[test]
    fn worker_count_follows_topology_and_the_override() {
        // no override: one worker per performance core beyond the audio thread, at most 7
        assert_eq!(AudioEngine::worker_count(None, 6, 12), 5);
        assert_eq!(AudioEngine::worker_count(None, 1, 4), 0);
        assert_eq!(AudioEngine::worker_count(None, 16, 32), 7);
        // unknown topology: logical CPUs - 2, at most 7
        assert_eq!(AudioEngine::worker_count(None, 0, 12), 7);
        assert_eq!(AudioEngine::worker_count(None, 0, 4), 2);
        assert_eq!(AudioEngine::worker_count(None, 0, 2), 0);
        assert_eq!(AudioEngine::worker_count(None, 0, 1), 0);
        // LYNX_WORKERS wins, clamped to 0..31; empty means unset
        assert_eq!(AudioEngine::worker_count(Some("3"), 6, 12), 3);
        assert_eq!(AudioEngine::worker_count(Some("99"), 6, 12), 31);
        assert_eq!(AudioEngine::worker_count(Some("-4"), 6, 12), 0);
        assert_eq!(AudioEngine::worker_count(Some("abc"), 6, 12), 0);
        assert_eq!(AudioEngine::worker_count(Some("12x"), 6, 12), 12);
        assert_eq!(AudioEngine::worker_count(Some(""), 6, 12), 5);
    }

    #[test]
    fn playhead_wraps_unless_the_song_runs_on() {
        use lynx_core::song::clip::Clip;

        let mut song = Song::default();
        let len = song.song_length().max(1) as f64;
        // the position is never shown negative
        assert_eq!(AudioEngine::song_playhead_ticks(-5.0, &song, false, false), 0.0);
        // nothing arranged, Pattern layout: wraps at the current pattern's length
        assert_eq!(AudioEngine::song_playhead_ticks(len + 3.0, &song, false, false), 3.0);
        // the Clip-launch layout runs on with nothing arranged
        assert_eq!(AudioEngine::song_playhead_ticks(len + 3.0, &song, true, false), len + 3.0);
        // a linear song (recording / bounce) runs on
        assert_eq!(AudioEngine::song_playhead_ticks(len + 3.0, &song, false, true), len + 3.0);
        // a playing loop region runs on
        song.loop_start = 0;
        song.loop_end = 100;
        assert_eq!(AudioEngine::song_playhead_ticks(len + 3.0, &song, false, false), len + 3.0);
        // arranged, no loop: wraps at the arranged end, not the bar
        let mut song = Song::default();
        song.playlist.push(Clip { length: 1000, ..Default::default() });
        assert_eq!(song.song_length(), 1000);
        assert_eq!(AudioEngine::song_playhead_ticks(2500.0, &song, false, false), 500.0);
        // ... and the Clip-launch run-on needs nothing arranged
        assert_eq!(AudioEngine::song_playhead_ticks(2500.0, &song, true, false), 500.0);
    }

    #[test]
    fn song_runs_on_past_end_needs_a_live_device() {
        use lynx_core::song::project::PlayMode;

        let mut song = Song::default();
        song.mode = PlayMode::Song;
        assert!(AudioEngine::song_runs_on_past_end(&song, true, true));
        assert!(!AudioEngine::song_runs_on_past_end(&song, true, false)); // an export engine wraps
        assert!(!AudioEngine::song_runs_on_past_end(&song, false, true));
        song.loop_start = 0;
        song.loop_end = 10;
        assert!(!AudioEngine::song_runs_on_past_end(&song, true, true));
        song.loop_off = true;
        assert!(AudioEngine::song_runs_on_past_end(&song, true, true));
        song.performance_mode = true;
        assert!(!AudioEngine::song_runs_on_past_end(&song, true, true));
    }

    #[test]
    fn playhead_advance_is_capped_by_the_block() {
        assert_eq!(AudioEngine::playhead_advance_ticks(false, true, 5.0, 10.0, 2.0), 0.0);
        assert_eq!(AudioEngine::playhead_advance_ticks(true, false, 5.0, 10.0, 2.0), 0.0);
        assert_eq!(AudioEngine::playhead_advance_ticks(true, true, 5.0, 10.0, 2.0), 10.0);
        // more time than a block advances at most one block
        assert_eq!(AudioEngine::playhead_advance_ticks(true, true, 50.0, 10.0, 2.0), 20.0);
        assert_eq!(AudioEngine::playhead_advance_ticks(true, true, -5.0, 10.0, 2.0), 0.0);
        assert_eq!(AudioEngine::playhead_advance_ticks(true, true, 5.0, -10.0, 2.0), 0.0);
    }

    #[test]
    fn record_tick_uses_the_transport_while_the_clock_is_stopped() {
        let stopped = LiveClock { tick: 960.0, time_ms: 10_000.0, ticks_per_ms: 1.92, running: false };
        // Playing: the transport's position, count-in ignored.
        assert_eq!(AudioEngine::record_tick_for(&stopped, 10_005.0, 4800.0, true, 960.0, true, 16.0), 4800.0);
        // Counting in (not playing): the position minus the count-in left.
        assert_eq!(AudioEngine::record_tick_for(&stopped, 10_005.0, 4800.0, false, 960.0, true, 16.0), 3840.0);
        // No count-in left: the position itself.
        assert_eq!(AudioEngine::record_tick_for(&stopped, 10_005.0, 4800.0, false, 0.0, true, 16.0), 4800.0);
    }

    #[test]
    fn record_tick_moves_a_running_event_back_by_the_heard_latency() {
        let running = LiveClock { tick: 960.0, time_ms: 10_000.0, ticks_per_ms: 1.92, running: true };
        // 5 ms after the stamp, no compensation: 960 + 5 * 1.92.
        assert!((AudioEngine::record_tick_for(&running, 10_005.0, 0.0, true, 0.0, false, 16.0) - (960.0 + 9.6)).abs() < 1e-9);
        // With the Master's compensation the event lands 16 ms earlier.
        assert!((AudioEngine::record_tick_for(&running, 10_005.0, 0.0, true, 0.0, true, 16.0) - (960.0 - 11.0 * 1.92)).abs() < 1e-9);
        // A stamp from another clock is clamped to a quarter second, as liveTickAt does.
        assert!((AudioEngine::record_tick_for(&running, 20_000.0, 0.0, true, 0.0, false, 0.0) - (960.0 + 250.0 * 1.92)).abs() < 1e-9);
    }

    #[test]
    fn preview_in_time_progress_follows_the_timing_state() {
        // being prepared: 0, whatever else
        assert_eq!(AudioEngine::preview_in_time_progress(true, false, false, -1.0, 0.0, 0.0, 0), 0.0);
        // no tempo or no player: -1
        assert_eq!(AudioEngine::preview_in_time_progress(false, false, true, 10.0, 0.0, 0.0, 100), -1.0);
        assert_eq!(AudioEngine::preview_in_time_progress(false, true, false, 10.0, 0.0, 0.0, 100), -1.0);
        // handed over but not started: 0 for 200 ms (strict), then -1
        assert_eq!(AudioEngine::preview_in_time_progress(false, true, true, -1.0, 1000.0, 1199.0, 100), 0.0);
        assert_eq!(AudioEngine::preview_in_time_progress(false, true, true, -1.0, 1000.0, 1200.0, 100), -1.0);
        // playing: the position over frames-1, clamped
        assert_eq!(AudioEngine::preview_in_time_progress(false, true, true, 0.0, 0.0, 0.0, 100), 0.0);
        assert_eq!(AudioEngine::preview_in_time_progress(false, true, true, 49.5, 0.0, 0.0, 100), 0.5);
        assert_eq!(AudioEngine::preview_in_time_progress(false, true, true, 99.0, 0.0, 0.0, 100), 1.0);
        assert_eq!(AudioEngine::preview_in_time_progress(false, true, true, 500.0, 0.0, 0.0, 100), 1.0);
        // a one-frame sample has no progress
        assert_eq!(AudioEngine::preview_in_time_progress(false, true, true, 0.5, 0.0, 0.0, 1), 0.0);
    }

    #[test]
    fn preview_range_action_clears_or_sets_the_browser_range() {
        // no preview player: nothing is called
        assert_eq!(AudioEngine::preview_range_action(false, Some((1000, 44100.0)), 0.5, false), None);
        // no sample: clear
        assert_eq!(AudioEngine::preview_range_action(true, None, 0.5, false), Some((0, 0, false)));
        // a full preview from the start: clear
        assert_eq!(AudioEngine::preview_range_action(true, Some((1000, 44100.0)), 0.0, true), Some((0, 0, false)));
        // a full preview from the middle: from there to the end (end 0, no fade)
        assert_eq!(AudioEngine::preview_range_action(true, Some((1000, 44100.0)), 0.5, true), Some((500, 0, false)));
        // a long file without full preview: 5 s from the start, with the fade
        assert_eq!(AudioEngine::preview_range_action(true, Some((441000, 44100.0)), 0.0, false), Some((0, 220500, true)));
        // a short file: the whole thing, no fade
        assert_eq!(AudioEngine::preview_range_action(true, Some((1000, 44100.0)), 0.0, false), Some((0, 0, false)));
        // the start fraction clamps to 0..1 and stays on a real frame
        assert_eq!(AudioEngine::preview_range_action(true, Some((1000, 44100.0)), -1.0, true), Some((0, 0, false)));
        assert_eq!(AudioEngine::preview_range_action(true, Some((1000, 44100.0)), 2.0, true), Some((999, 0, false)));
        // no frames: the default range
        assert_eq!(AudioEngine::preview_range_action(true, Some((0, 44100.0)), 0.5, false), Some((0, 0, false)));
    }

    #[test]
    fn shown_tempo_prefers_the_link_session() {
        assert_eq!(AudioEngine::shown_tempo(true, 97.0, 120.0), 97.0);
        assert_eq!(AudioEngine::shown_tempo(false, 97.0, 120.0), 120.0);
        assert_eq!(AudioEngine::shown_tempo(true, 0.0, 120.0), 120.0);
    }

    #[test]
    fn priority_class_names_match_the_windows_constants() {
        use super::*;
        assert_eq!(priority_class_name(IDLE_PRIORITY_CLASS), "idle");
        assert_eq!(priority_class_name(BELOW_NORMAL_PRIORITY_CLASS), "below normal");
        assert_eq!(priority_class_name(NORMAL_PRIORITY_CLASS), "normal");
        assert_eq!(priority_class_name(ABOVE_NORMAL_PRIORITY_CLASS), "above normal");
        assert_eq!(priority_class_name(HIGH_PRIORITY_CLASS), "high");
        assert_eq!(priority_class_name(REALTIME_PRIORITY_CLASS), "realtime");
        // 0 = no priority class was seen; unknown values are JUCE's hex text
        assert_eq!(priority_class_name(0), "not seen");
        assert_eq!(priority_class_name(0x1234_abcd), "1234abcd");
        assert_eq!(priority_class_name(0xdead_beef), "deadbeef");
        assert_eq!(priority_class_name(7), "7"); // no leading zeros
    }

    #[test]
    fn priority_class_asks_for_above_normal_unless_told_above() {
        use super::{
            ABOVE_NORMAL_PRIORITY_CLASS, HIGH_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS, PriorityClassState, choose_priority_class,
        };

        // no LYNX_PRIORITY_CLASS: Windows' class is left as it is
        let mut st = PriorityClassState::default();
        let mut class = NORMAL_PRIORITY_CLASS;
        {
            let mut set = |c: u32| {
                class = c;
                class
            };
            choose_priority_class(&mut st, None, NORMAL_PRIORITY_CLASS, &mut set);
        }
        assert_eq!((st.found, st.now, class), (NORMAL_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS));

        // LYNX_PRIORITY_CLASS=above asks for ABOVE_NORMAL
        let mut st = PriorityClassState::default();
        let mut class = NORMAL_PRIORITY_CLASS;
        {
            let mut set = |c: u32| {
                class = c;
                class
            };
            choose_priority_class(&mut st, Some("above"), NORMAL_PRIORITY_CLASS, &mut set);
        }
        assert_eq!((st.found, st.now, class), (NORMAL_PRIORITY_CLASS, ABOVE_NORMAL_PRIORITY_CLASS, ABOVE_NORMAL_PRIORITY_CLASS));

        // already ABOVE_NORMAL: nothing is asked
        let mut st = PriorityClassState::default();
        let mut asked = 0;
        {
            let mut set = |_c: u32| {
                asked += 1;
                ABOVE_NORMAL_PRIORITY_CLASS
            };
            choose_priority_class(&mut st, Some("above"), ABOVE_NORMAL_PRIORITY_CLASS, &mut set);
        }
        assert_eq!(asked, 0);
        assert_eq!((st.found, st.now), (ABOVE_NORMAL_PRIORITY_CLASS, ABOVE_NORMAL_PRIORITY_CLASS));

        // the first class found survives a later ABOVE_NORMAL sighting...
        let mut st = PriorityClassState { found: HIGH_PRIORITY_CLASS, now: HIGH_PRIORITY_CLASS };
        let mut set = |c: u32| c;
        choose_priority_class(&mut st, Some("above"), ABOVE_NORMAL_PRIORITY_CLASS, &mut set);
        assert_eq!(st.found, HIGH_PRIORITY_CLASS);
        // ...but any other class replaces it (and the request is made from it)
        choose_priority_class(&mut st, Some("above"), NORMAL_PRIORITY_CLASS, &mut set);
        assert_eq!((st.found, st.now), (NORMAL_PRIORITY_CLASS, ABOVE_NORMAL_PRIORITY_CLASS));

        // a refused request keeps the class the process had
        let mut st = PriorityClassState::default();
        let mut set = |_c: u32| NORMAL_PRIORITY_CLASS;
        choose_priority_class(&mut st, Some("above"), NORMAL_PRIORITY_CLASS, &mut set);
        assert_eq!((st.found, st.now), (NORMAL_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS));

        // the environment comparison is exact: "Above" does not ask for anything
        let mut st = PriorityClassState::default();
        let mut class = NORMAL_PRIORITY_CLASS;
        {
            let mut set = |c: u32| {
                class = c;
                class
            };
            choose_priority_class(&mut st, Some("Above"), NORMAL_PRIORITY_CLASS, &mut set);
        }
        assert_eq!(class, NORMAL_PRIORITY_CLASS);
    }

    #[test]
    fn performance_cores_count_the_fastest_efficiency_class() {
        use super::performance_cores_from_efficiency_classes as cores;
        assert_eq!(cores(&[]), 0);
        // non-hybrid: all cores share the class
        assert_eq!(cores(&[0, 0, 0, 0]), 4);
        // hybrid: only the higher class (P cores) counts
        assert_eq!(cores(&[0, 0, 1, 1, 1]), 3);
        assert_eq!(cores(&[1, 0, 1, 0]), 2);
        // the C++ loop starts at -1: a lone -1 core counts until a higher class appears
        assert_eq!(cores(&[-1]), 1);
        assert_eq!(cores(&[-1, -1]), 2);
        assert_eq!(cores(&[-1, 0]), 1);
    }

    #[test]
    fn apple_performance_cores_prefer_perflevel0() {
        use super::performance_cores_apple as cores;
        assert_eq!(cores(8, 12), 8);
        assert_eq!(cores(0, 12), 12);
        assert_eq!(cores(-1, 12), 12); // unread perflevel0
        assert_eq!(cores(8, 0), 8);
        assert_eq!(cores(0, 0), 0); // nothing read
    }

    #[test]
    fn hybrid_cpu_set_parses_juce_ranges() {
        use super::hybrid_cpu_in_set as hit;
        // empty = every CPU is a performance one
        assert!(hit("", 0));
        assert!(hit("", 200));
        assert!(hit("0-15", 0) && hit("0-15", 15));
        assert!(!hit("0-15", 16));
        assert!(hit("0-15,32-47", 32) && hit("0-15,32-47", 47));
        assert!(!hit("0-15,32-47", 31));
        assert!(hit("5", 5) && !hit("5", 4));
        // JUCE getIntValue: no number = 0, so "-5" is 0-5 and "abc" is 0-0
        assert!(hit("-5", 0) && hit("-5", 5) && !hit("-5", 6));
        assert!(hit("abc", 0) && !hit("abc", 1));
    }

    #[test]
    fn linux_performance_cores_are_unique_package_core_pairs() {
        use super::{CpuTopology, performance_cores_linux as cores};

        let cpu = |cpu, core_id, package_id| CpuTopology { cpu, core_id, package_id };
        // SMT siblings share one core
        assert_eq!(cores(&[cpu(0, Some(0), 0), cpu(1, Some(0), 0)], ""), 1);
        // the same core number on two sockets is two cores
        assert_eq!(cores(&[cpu(0, Some(0), 0), cpu(8, Some(0), 1)], ""), 2);
        // a CPU without a core id is skipped
        assert_eq!(cores(&[cpu(0, None, 0), cpu(1, Some(1), 0)], ""), 1);
        // only the hybrid set counts: CPUs 0-3 are cores 0,0,1,1 and CPU 4 is core 2
        let cpus = [
            cpu(0, Some(0), 0),
            cpu(1, Some(0), 0),
            cpu(2, Some(1), 0),
            cpu(3, Some(1), 0),
            cpu(4, Some(2), 0),
        ];
        assert_eq!(cores(&cpus, "0-3"), 2);
        assert_eq!(cores(&cpus, ""), 3);
        assert_eq!(cores(&cpus, "4"), 1);
        // a repeated pair later in the list is not counted again
        assert_eq!(cores(&[cpu(0, Some(0), 0), cpu(5, Some(0), 0)], ""), 1);
    }

    #[test]
    fn jump_plans_seek_or_wait_for_the_quantized_tick() {
        use super::{JumpPlan, plan_jump};
        let song = Song::default();
        // negative ticks clamp at 0; a stopped transport seeks
        assert_eq!(plan_jump(-5.0, false, 2, true, &song, 0.0), JumpPlan::Seek(0.0));
        // no quantize, or not Song mode: seek at once
        assert_eq!(plan_jump(500.0, true, 0, true, &song, 0.0), JumpPlan::Seek(500.0));
        assert_eq!(plan_jump(500.0, true, 2, false, &song, 0.0), JumpPlan::Seek(500.0));
        // playing in Song mode with quantize: wait for the next bar (default 4/4, at 0)
        assert_eq!(plan_jump(500.0, true, 2, true, &song, 0.0), JumpPlan::Wait { at: 3840.0, to: 500.0 });
        // asked inside a bar: the next one
        assert_eq!(plan_jump(500.0, true, 2, true, &song, 1000.0), JumpPlan::Wait { at: 3840.0, to: 500.0 });
    }

    #[test]
    fn next_marker_takes_the_first_forward_and_the_last_backward() {
        use super::next_marker_index;
        let ticks = [100, 500, 900];
        assert_eq!(next_marker_index(&ticks, 0.0, true), Some(0));
        assert_eq!(next_marker_index(&ticks, 500.0, true), Some(2));
        assert_eq!(next_marker_index(&ticks, 500.0, false), Some(0));
        assert_eq!(next_marker_index(&ticks, 950.0, true), None);
        assert_eq!(next_marker_index(&ticks, 50.0, false), None);
        assert_eq!(next_marker_index(&[], 0.0, true), None);
        // half a tick of tolerance: a marker at 500 is skipped from 499.6, taken from 499.4
        assert_eq!(next_marker_index(&[500], 499.6, true), None);
        assert_eq!(next_marker_index(&[500], 499.4, true), Some(0));
        assert_eq!(next_marker_index(&[500], 500.4, false), None);
        assert_eq!(next_marker_index(&[500], 500.6, false), Some(0));
    }

    #[test]
    fn estimated_position_interpolates_at_most_a_hundred_ms() {
        use super::estimated_position_now;
        // stopped: the block's position
        assert_eq!(estimated_position_now(1000.0, false, 50.0, 48000.0, 0.02), 1000.0);
        // playing: 50 ms at 48 kHz and 0.02 ticks per sample
        assert!((estimated_position_now(1000.0, true, 50.0, 48000.0, 0.02) - 1048.0).abs() < 1e-9);
        // capped at 100 ms, and never negative
        assert!((estimated_position_now(0.0, true, 500.0, 48000.0, 0.02) - 96.0).abs() < 1e-9);
        assert_eq!(estimated_position_now(1000.0, true, -50.0, 48000.0, 0.02), 1000.0);
    }

    #[test]
    fn embedded_sample_file_name_keeps_the_audio_extension() {
        use super::embedded_sample_file_name;
        // round 190rm: a DAWproject's FLAC must not be saved as "x.flac-<hash>.wav"
        assert_eq!(embedded_sample_file_name("x.flac", "abc123"), "x-abc123.flac");
        assert_eq!(embedded_sample_file_name("x.MP3", "abc123"), "x-abc123.mp3");
        assert_eq!(embedded_sample_file_name("x.aiff", "abc123"), "x-abc123.aiff");
        assert_eq!(embedded_sample_file_name("x.wv", "abc123"), "x-abc123.wv");
        // .wave is the one extension that normalises, to .wav
        assert_eq!(embedded_sample_file_name("x.WAVE", "abc123"), "x-abc123.wav");
        assert_eq!(embedded_sample_file_name("x.wav", "abc123"), "x-abc123.wav");
        // no extension (FL's embedded samples have none) and a non-audio one both get .wav;
        // a non-audio suffix stays part of the stem
        assert_eq!(embedded_sample_file_name("Loop", "abc123"), "Loop-abc123.wav");
        assert_eq!(embedded_sample_file_name("x.txt", "abc123"), "x.txt-abc123.wav");
        // a dot at position 0 is not an extension separator (dot > 0 in the C++)
        assert_eq!(embedded_sample_file_name(".flac", "abc123"), ".flac-abc123.wav");
        assert_eq!(embedded_sample_file_name(".hidden", "abc123"), ".hidden-abc123.wav");
    }

    #[test]
    fn embedded_sample_file_name_reuses_one_hash_per_export_import_cycle() {
        use super::embedded_sample_file_name;
        // round 190rj's corpus: "Loop 90.wav-1012f59c-1012f59c" must collapse to one hash
        assert_eq!(embedded_sample_file_name("Loop 90.wav-1012f59c", "1012f59c"), "Loop 90-1012f59c.wav");
        assert_eq!(embedded_sample_file_name("Loop 90-1012f59c", "1012f59c"), "Loop 90-1012f59c.wav");
        assert_eq!(embedded_sample_file_name("x-11111111-22222222", "h"), "x-h.wav");
        // the type before the old hash goes only when it is an audio type
        assert_eq!(embedded_sample_file_name("x.flac-12345678", "h"), "x-h.wav");
        assert_eq!(embedded_sample_file_name("x.txt-12345678", "h"), "x.txt-h.wav");
        // not an earlier hash: wrong length, uppercase hex, or a dash at position 0
        assert_eq!(embedded_sample_file_name("x-1234567", "h"), "x-1234567-h.wav");
        assert_eq!(embedded_sample_file_name("x-123456789", "h"), "x-123456789-h.wav");
        assert_eq!(embedded_sample_file_name("x-ABCDEF12", "h"), "x-ABCDEF12-h.wav");
        assert_eq!(embedded_sample_file_name("-12345678", "h"), "-12345678-h.wav");
        assert_eq!(embedded_sample_file_name("x-1234567g", "h"), "x-1234567g-h.wav");
    }

    #[test]
    fn embedded_sample_file_name_sanitises_the_stem() {
        use super::embedded_sample_file_name;
        // JUCE createLegalFileName: illegal characters become '_', trailing dots/spaces go
        assert_eq!(embedded_sample_file_name("a/b:c*d", "h"), "a_b_c_d-h.wav");
        assert_eq!(embedded_sample_file_name("name...", "h"), "name-h.wav");
        assert_eq!(embedded_sample_file_name("name ", "h"), "name-h.wav");
        // the C string ends at the first NUL (String::fromUTF8 (name.c_str()))
        assert_eq!(embedded_sample_file_name("Loop\0ignored", "h"), "Loop-h.wav");
        assert_eq!(embedded_sample_file_name("", "h"), "-h.wav");
    }

    #[test]
    fn remote_fresh_targets_are_the_new_channel_and_effect_ids() {
        use super::remote_fresh_targets;
        use lynx_core::song::{ChannelDef, EffectSlot, MixerTrack};
        fn channel(id: u64) -> ChannelDef {
            let mut channel = ChannelDef::default();
            channel.instance.id = id;
            channel
        }
        fn track_with_effects(ids: &[u64]) -> MixerTrack {
            let mut track = MixerTrack::default();
            for &id in ids {
                let mut effect = EffectSlot::default();
                effect.instance.id = id;
                track.effects.push(effect);
            }
            track
        }
        let mut before = Song::default();
        before.channels.push(channel(1));
        before.channels.push(channel(2));
        before.mixer.push(track_with_effects(&[10, 11]));
        let mut after = before.clone();
        // the staged edit keeps 1 and 10, drops 2 and 11, and adds channel 3 (twice) and effect 12
        after.channels.clear();
        after.channels.push(channel(1));
        after.channels.push(channel(3));
        after.channels.push(channel(3));
        after.mixer.clear();
        after.mixer.push(track_with_effects(&[10, 12]));
        assert_eq!(remote_fresh_targets(&before, &after), std::collections::HashSet::from([3, 12]));
        // an unchanged song has no fresh targets, and neither do two empty ones
        assert!(remote_fresh_targets(&before, &before).is_empty());
        assert!(remote_fresh_targets(&Song::default(), &Song::default()).is_empty());
        // a channel id that only existed as an effect id in `before` is not fresh
        let mut recycled = Song::default();
        recycled.channels.push(channel(10));
        assert!(remote_fresh_targets(&before, &recycled).is_empty());
    }

    #[test]
    fn recording_settings_defaults_match_the_header() {
        use super::RecordingSettings;
        use lynx_engine::take_recording::SampleFormat;
        let settings = RecordingSettings::default();
        assert_eq!(settings.format, SampleFormat::Pcm24);
        assert!(settings.track_take_names);
        assert_eq!(settings.manual_offset, 0);
        assert!(settings.use_measured);
        assert!(settings.measured.is_empty());
        assert_eq!(settings.ping_output, 0);
        assert_eq!(settings.ping_input, 0);
    }

    #[test]
    fn recording_settings_parse_the_saved_file() {
        use super::{parse_recording_settings, recording_settings_text, RecordingSettings};
        use lynx_engine::take_recording::SampleFormat;
        let text = "format=float32\ntrackTakeNames=0\nmanualOffset=-250\nuseMeasured=1\npingOutput=2\npingInput=3\nmeasured=640\tdevice-a\n";
        let settings = parse_recording_settings(text);
        assert_eq!(settings.format, SampleFormat::Float32);
        assert!(!settings.track_take_names);
        assert_eq!(settings.manual_offset, -250);
        assert!(settings.use_measured);
        assert_eq!(settings.ping_output, 2);
        assert_eq!(settings.ping_input, 3);
        assert_eq!(settings.measured["device-a"], 640);
        // and the same bytes come back out (the file setRecordingSettings writes)
        assert_eq!(recording_settings_text(&settings), text);
        assert_eq!(parse_recording_settings(&recording_settings_text(&settings)), settings);
        // the default settings round-trip too
        let defaults = RecordingSettings::default();
        assert_eq!(parse_recording_settings(&recording_settings_text(&defaults)), defaults);
    }

    #[test]
    fn recording_settings_parse_clamps_and_tolerates_junk() {
        use super::parse_recording_settings;
        use lynx_engine::take_recording::SampleFormat;
        // an unknown format name falls back to pcm24, as the C++ ternary does
        assert_eq!(parse_recording_settings("format=banana\n").format, SampleFormat::Pcm24);
        assert_eq!(parse_recording_settings("format= pcm16 \n").format, SampleFormat::Pcm16);
        // the clamps: manual offset +-48000, ping channels 0..63
        let clamped = parse_recording_settings("manualOffset=999999\npingOutput=-2\npingInput=64\n");
        assert_eq!(clamped.manual_offset, 48000);
        assert_eq!(clamped.ping_output, 0);
        assert_eq!(clamped.ping_input, 63);
        assert_eq!(parse_recording_settings("manualOffset=-999999\n").manual_offset, -48000);
        // getIntValue: non-numeric is 0 (so the booleans switch off), a leading int is read
        let junk = parse_recording_settings("trackTakeNames=yes\nuseMeasured=\npingOutput=12ch\nmanualOffset= -40x\n");
        assert!(!junk.track_take_names);
        assert!(!junk.use_measured);
        assert_eq!(junk.ping_output, 12);
        assert_eq!(junk.manual_offset, -40);
        // unknown keys, keyless lines and a line with no '=' at all change nothing
        let untouched = parse_recording_settings("nonsense\nunknown=5\n=value\n\n");
        assert_eq!(untouched, super::RecordingSettings::default());
        // spaces around the key are trimmed; a repeated measured key overwrites
        let spaced = parse_recording_settings(" measured =1\tsetup\nmeasured=2\tsetup\n");
        assert_eq!(spaced.measured["setup"], 2);
        // a measured line without a tab: both JUCE halves are "" (returnWholeStringIfNotFound=false),
        // so it stores 0 under the empty setup key
        let tabless = parse_recording_settings("measured=77\n");
        assert_eq!(tabless.measured[""], 0);
        // CRLF line endings parse the same (StringArray::fromLines)
        assert_eq!(parse_recording_settings("pingInput=9\r\n").ping_input, 9);
    }

    #[test]
    fn recording_settings_text_lists_measured_in_key_order() {
        use super::{recording_settings_text, RecordingSettings};
        let mut settings = RecordingSettings::default();
        settings.measured.insert("b-setup".to_string(), 20);
        settings.measured.insert("a-setup".to_string(), 10);
        let text = recording_settings_text(&settings);
        assert!(text.ends_with("measured=10\ta-setup\nmeasured=20\tb-setup\n"));
    }

    #[test]
    fn song_sample_paths_follow_the_decode_list_rules() {
        use super::song_sample_paths;
        use lynx_core::song::mixer::MixerTrack;
        use lynx_core::song::{ChannelDef, EffectSlot, InstrumentKind, SampleZone};
        fn channel(kind: InstrumentKind, sample_path: &str) -> ChannelDef {
            let mut channel = ChannelDef::default();
            channel.instrument = kind;
            channel.sample_path = sample_path.to_string();
            channel
        }
        fn zone(path: &str) -> SampleZone {
            let mut zone = SampleZone::default();
            zone.path = path.to_string();
            zone
        }
        let mut song = Song::default();
        // a sampler's own sample counts; a synth's does not, but its zones always do
        song.channels.push(channel(InstrumentKind::Sampler, "kick.wav"));
        let mut synth = channel(InstrumentKind::Synth, "ignored.wav");
        synth.zones.push(zone("zone-a.wav"));
        synth.zones.push(zone("kick.wav")); // a duplicate keeps its first place
        synth.zones.push(zone("")); // empty paths are skipped
        song.channels.push(synth);
        song.channels.push(channel(InstrumentKind::AudioClip, "clip.wav"));
        song.channels.push(channel(InstrumentKind::Directwave, ""));
        song.channels.push(channel(InstrumentKind::Slicex, "slice.wav"));
        song.channels.push(channel(InstrumentKind::Sytrus, "also-ignored.wav"));
        // effects contribute their sample path, duplicates dropped
        let mut track = MixerTrack::default();
        let mut effect = EffectSlot::default();
        effect.sample_path = "fx.wav".to_string();
        track.effects.push(effect);
        let mut again = EffectSlot::default();
        again.sample_path = "kick.wav".to_string();
        track.effects.push(again);
        song.mixer.push(track);
        assert_eq!(song_sample_paths(&song), vec!["kick.wav", "zone-a.wav", "clip.wav", "slice.wav", "fx.wav"]);
        assert!(song_sample_paths(&Song::default()).is_empty());
    }

    #[test]
    fn save_embedded_once_writes_reuses_and_siblings_by_content() {
        use super::save_embedded_once;
        let dir = std::env::temp_dir().join(format!("lynx-engine-e-embedded-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("Loop.wav");
        let wav: Vec<u8> = (0..256).map(|i| i as u8).collect();
        // first save: written under the given name
        assert_eq!(save_embedded_once(&file, &wav), Some(file.clone()));
        assert_eq!(std::fs::read(&file).unwrap(), wav);
        // the same bytes again: the same file, and no sibling appears
        assert_eq!(save_embedded_once(&file, &wav), Some(file.clone()));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        // different bytes (same size): the original stays for its projects, the new bytes
        // go to "Loop-<full hash>.wav"
        let changed: Vec<u8> = wav.iter().map(|b| b.wrapping_add(1)).collect();
        let saved = save_embedded_once(&file, &changed).unwrap();
        let expected_name = format!("Loop-{:016x}.wav", crate::cache_check::hash(&changed));
        assert_eq!(saved.file_name().unwrap().to_string_lossy(), expected_name);
        assert_eq!(std::fs::read(&file).unwrap(), wav);
        assert_eq!(std::fs::read(&saved).unwrap(), changed);
        // and again: the sibling holding those bytes is reused, no third file
        assert_eq!(save_embedded_once(&file, &changed), Some(saved.clone()));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
        // a different size also goes to its own sibling (the verdict only differs in the log)
        let longer = [changed.clone(), vec![7u8]].concat();
        let saved_longer = save_embedded_once(&file, &longer).unwrap();
        assert_ne!(saved_longer, saved);
        assert_eq!(std::fs::read(&saved_longer).unwrap(), longer);
        // a name without an extension keeps it that way in the sibling
        let bare = dir.join("Bare");
        std::fs::write(&bare, b"one").unwrap();
        let saved_bare = save_embedded_once(&bare, b"two").unwrap();
        assert_eq!(saved_bare.file_name().unwrap().to_string_lossy(), format!("Bare-{:016x}", crate::cache_check::hash(b"two")));
        // an unwritable target (a regular file where the folder must go) reports failure
        let blocker = dir.join("blocker");
        std::fs::write(&blocker, b"x").unwrap();
        assert_eq!(save_embedded_once(&blocker.join("x.wav"), &wav), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

impl SampleReloader for std::sync::Mutex<AudioEngine> {
    /// The cross-engine reload on a shared engine: lock, forget the sample, rebuild its samplers.
    fn reload_sample_everywhere(&self, path: &str) -> (i32, bool) {
        let mut engine = self.lock().unwrap_or_else(|e| e.into_inner());
        (engine.reload_sample(path), false)
    }
}

impl AudioEngine {
    /// The `&mut` form of the cross-engine reload: forgets the sample and rebuilds its samplers now.
    pub fn reload_sample(&mut self, path: &str) -> i32 {
        SampleLibrary::forget_shared(Path::new(path));
        let mut rebuilt = 0;
        for i in 0..self.song.channels.size() {
            if self.song.channels[i].sample_path == path {
                self.instrument_keys[i] = String::new(); // force recreation on publish below
                rebuilt += 1;
            }
        }
        if rebuilt > 0 {
            self.publish_project();
        }
        rebuilt
    }
}

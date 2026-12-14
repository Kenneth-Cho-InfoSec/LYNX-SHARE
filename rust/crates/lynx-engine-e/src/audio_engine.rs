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

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use lynx_core::song::markerplan::{JumpKind, MarkerPlan, make_marker_plan, marker_step};
use lynx_core::song::pdc::DelayLine;
use lynx_core::song::scheduler::{EventBuffer, schedule_pattern_loop, schedule_song};
use lynx_core::song::project::PlayMode;
use lynx_core::song::scheduler::{EventType, NoteEvent};
use lynx_core::song::mixer::MixerTrack;
use lynx_core::song::{ChannelDef, EffectSlot, RecordSource, Song};

use lynx_engine::audio_capture::{AudioCapture, INPUT};
use lynx_engine::rack_render::{MixerGraph, apply_matrix, build_mixer_graph, mixer_matrix_stereo, pan_gains};
use lynx_engine::recorder::{
    AutomationWrite, NoteRecorder, RecordMode, RecordedEvent, RecordedValue, TakeQuantize, commit_automation_points,
    commit_event_points, commit_lane_points, commit_note_batch, punch_ranges as marker_punch_ranges,
    recorded_automation_destination, AutomationDestination, LayoutStyle,
};
use lynx_engine::take_recording::{
    self, Journal, LatencyPing, SampleFormat, TakeStream, WavTakeWriter, journal_text, place,
    repair_wav,
};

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
}

#[cfg(test)]
mod tests {
    use super::AudioEngine;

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

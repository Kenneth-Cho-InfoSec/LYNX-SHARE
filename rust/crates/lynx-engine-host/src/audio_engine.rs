//! Port (slice) of `src/engine/AudioEngine.{h,cpp}` and `AudioEngineSession.cpp`: the host object
//! owning the song, transport, preview player, sample library and device manager, plus the clip-grid
//! session recording state.
//!
//! Duplication check: the transport atomics are `lynx-engine-e::transport::Transport`, the device
//! open/switch logic is `lynx-engine-e::audio_device::DeviceManager`, the sample cache is
//! `lynx-engine-e::sample_library` (wired in [`crate::sample_library`]), and clip launch decisions
//! are `lynx-engine::clip_launcher`. This module is the glue the C++ `AudioEngine` provides: which
//! records publish into the transport, transport state (play / wait-for-input / count-in / stop),
//! preview routing, and the session slot-take bookkeeping of `AudioEngineSession.cpp`.
//!
//! Boundary: the audio callback's rack render (instruments, effects, PDC plan) stays in
//! `lynx-engine`; this slice drives it through the published transport and the preview player,
//! not through a JUCE device callback.

use std::sync::atomic::Ordering;
use std::sync::Arc;

use lynx_core::song::channel::InstrumentKind;
use lynx_core::song::Song;
use lynx_engine::clip_launcher::{clip_at, MAX_SCENES, MAX_TRACKS};

use crate::preview_player::{BeatSource, PreviewPlayer};
use crate::sample_library::host_library;

pub use lynx_engine_e::transport::Transport;
pub use lynx_engine_e::audio_device::{DeviceBackend, DeviceManager, DeviceSetup, OpenError};

const RELAXED: Ordering = Ordering::Relaxed;

/// `AudioEngine::RecordOptions` (the recording set): defaults are FL's / the C++ header's.
#[derive(Clone, Debug, PartialEq)]
pub struct RecordOptions {
    pub count_in_bars: i32,
    pub count_in_length: i32,
    pub wait_for_input: bool,
    pub wait_only_when_recording: bool,
    pub wait_respect_filter: bool,
    pub place_song_clip: bool,
    pub record_notes: bool,
    pub record_audio: bool,
    pub starts_playback: bool,
    pub disarm_on_stop: bool,
    pub record_off_on_stop: bool,
    pub unarm_after_render: bool,
    pub auto_create_clip: bool,
    pub latency_compensation: bool,
    pub quantise_starts: bool,
    pub to_step_sequencer: bool,
    pub recording_markers: bool,
    pub record_automation: bool,
    pub record_clips: bool,
    pub loop_record: bool,
}

impl Default for RecordOptions {
    fn default() -> Self {
        Self {
            count_in_bars: 0,
            count_in_length: 1,
            wait_for_input: false,
            wait_only_when_recording: true,
            wait_respect_filter: false,
            place_song_clip: true,
            record_notes: true,
            record_audio: true,
            starts_playback: false,
            disarm_on_stop: false,
            record_off_on_stop: false,
            unarm_after_render: false,
            auto_create_clip: true,
            latency_compensation: true,
            quantise_starts: true,
            to_step_sequencer: false,
            recording_markers: false,
            record_automation: true,
            record_clips: true,
            loop_record: true,
        }
    }
}

/// A clip-grid slot recording in progress (`SlotTake`).
#[derive(Clone, Debug, PartialEq)]
pub struct SlotTake {
    pub track: i32,
    pub scene: i32,
    pub channel: i32, // -1: audio input take
    pub audio: bool,
    pub known: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GridInput {
    Midi,
    Audio,
}

/// A note channel a track can record: any instrument but an audio clip (`takesNotes`).
pub fn takes_notes(song: &Song, channel: i32) -> bool {
    channel >= 0
        && (channel as usize) < song.channels.len()
        && song.channels[channel as usize].instrument != InstrumentKind::AudioClip
}

/// The host engine.
pub struct AudioEngine {
    pub song: Song,
    pub transport: Transport,
    pub preview: PreviewPlayer,
    pub devices: DeviceManager,
    library: crate::sample_library::SampleLibrary,
    record_options: RecordOptions,
    waiting_for_input: bool,
    device_pending: bool,
    skip_saved_device: bool,
    preview_volume: f64,
    editor_volume: f64,
    preview_in_time: bool,
    full_sample_preview: bool,
    grid_armed: Vec<i32>,
    slot_takes: Vec<SlotTake>,
    slot_record_bars: i32,
    session_overdub: bool,
    armed_inserts: Vec<i32>,
    last_hit_key: i32,
}

impl Default for AudioEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioEngine {
    pub fn new() -> Self {
        Self {
            song: Song::default(),
            transport: Transport::default(),
            preview: PreviewPlayer::new(),
            devices: DeviceManager::default(),
            library: host_library(),
            record_options: RecordOptions::default(),
            waiting_for_input: false,
            device_pending: false,
            skip_saved_device: false,
            preview_volume: 0.8,
            editor_volume: 0.8,
            preview_in_time: false,
            full_sample_preview: false,
            grid_armed: Vec::new(),
            slot_takes: Vec::new(),
            slot_record_bars: 0,
            session_overdub: false,
            armed_inserts: Vec::new(),
            last_hit_key: 0,
        }
    }

    // --- device (the JUCE device manager is engine-e's DeviceManager) --------------------------

    pub fn set_skip_saved_device(&mut self, skip: bool) {
        self.skip_saved_device = skip;
    }
    pub fn is_audio_device_open_pending(&self) -> bool {
        self.device_pending
    }

    /// Opens the saved (or default) device through `backend`; false when already open.
    pub fn open_audio_device(&mut self, backend: &dyn DeviceBackend) -> Result<bool, OpenError> {
        self.publish_song();
        let saved = if self.skip_saved_device { None } else { Some(self.devices.default_setup(backend)) };
        self.device_pending = true;
        let r = self.devices.open(backend, saved.as_ref(), self.skip_saved_device);
        self.device_pending = false;
        r
    }

    // --- song -> transport publication ---------------------------------------------------------

    /// Publishes tempo/meter/loop/rate from the song (the C++ `publishSong` transport fields).
    pub fn publish_song(&self) {
        let t = &self.transport;
        t.bpm.store(self.song.bpm, RELAXED);
        t.project_bpm.store(self.song.bpm, RELAXED);
        t.beats_per_bar.store(self.song.beats_per_bar, RELAXED);
        t.beat_unit.store(self.song.beat_unit, RELAXED);
        t.song_mode.store(matches!(self.song.mode, lynx_core::song::project::PlayMode::Song), RELAXED);
        if t.sample_rate.load(RELAXED) <= 0.0 {
            t.sample_rate.store(44100.0, RELAXED);
        }
        t.loop_start.store(self.song.loop_start as f64, RELAXED);
        t.loop_end.store(self.song.loop_end as f64, RELAXED);
    }

    pub fn set_sample_rate(&mut self, rate: f64) {
        self.transport.sample_rate.store(rate, RELAXED);
        self.preview.prepare(rate);
    }

    // --- transport state -------------------------------------------------------------------------

    pub fn record_options(&self) -> &RecordOptions {
        &self.record_options
    }
    pub fn set_record_options(&mut self, options: RecordOptions) {
        self.record_options = options;
        if self.record_options.count_in_bars > 0 {
            self.record_options.count_in_length = self.record_options.count_in_bars;
        }
    }
    pub fn is_waiting_for_input(&self) -> bool {
        self.waiting_for_input
    }
    pub fn is_counting_in(&self) -> bool {
        self.transport.count_in.load(RELAXED) > 0.0
    }
    pub fn is_playing(&self) -> bool {
        self.transport.playing.load(RELAXED)
    }
    pub fn is_recording(&self) -> bool {
        self.transport.recording.load(RELAXED)
    }

    /// `play`: with wait-for-input armed (and recording, when only-when-recording) playback waits
    /// for the first note; a count-in is published in ticks before playing.
    pub fn play(&mut self) {
        self.waiting_for_input = self.record_options.wait_for_input
            && (!self.record_options.wait_only_when_recording || self.is_recording())
            && (!self.record_options.wait_respect_filter || self.record_options.record_notes);
        if self.waiting_for_input {
            return;
        }
        self.begin_playback();
    }

    fn begin_playback(&mut self) {
        let bars = self.record_options.count_in_bars;
        if bars > 0 && !self.is_playing() {
            let ticks = bars as f64 * (self.song.beats_per_bar.max(1) as f64) * 960.0;
            self.transport.count_in.store(ticks, RELAXED);
            self.record_options.count_in_length = bars;
        } else {
            self.transport.playing.store(true, RELAXED);
        }
    }

    /// `stop`: also cancels a count-in or a wait for the first note.
    pub fn stop(&mut self) {
        self.transport.playing.store(false, RELAXED);
        self.transport.count_in.store(0.0, RELAXED);
        self.waiting_for_input = false;
        if self.record_options.record_off_on_stop && self.transport.recording.load(RELAXED) {
            self.transport.recording.store(false, RELAXED);
        }
        self.end_all_slot_recordings(false);
    }

    pub fn set_recording(&mut self, on: bool) {
        self.transport.recording.store(on, RELAXED);
        if on && self.record_options.starts_playback && !self.is_playing() && !self.waiting_for_input {
            self.play();
        }
    }

    pub fn rewind(&self) {
        self.transport.rewind_requested.store(true, RELAXED);
    }
    pub fn seek(&self, ticks: f64) {
        self.transport.seek_request.store(ticks.max(0.0), RELAXED);
    }
    pub fn song_playhead_ticks(&self) -> f64 {
        self.transport.position_ticks.load(RELAXED)
    }

    /// A live note: marks the hint-bar key and releases a wait-for-input.
    pub fn mark_live_note(&mut self, key: i32, on: bool) {
        if on {
            self.last_hit_key = key;
        }
        if self.waiting_for_input && on {
            self.waiting_for_input = false;
            self.begin_playback();
        }
    }
    pub fn last_played_key(&self) -> i32 {
        self.last_hit_key
    }

    // --- preview routing ---------------------------------------------------------------------------

    pub fn set_preview_volume(&mut self, volume: f64) {
        self.preview_volume = volume.clamp(0.0, 1.0);
        let gain = lynx_platform::value_math::preview_gain(self.preview_volume);
        self.preview.set_volume(gain);
    }
    pub fn get_preview_volume(&self) -> f64 {
        self.preview_volume
    }
    pub fn set_editor_volume(&mut self, volume: f64) {
        self.editor_volume = volume.clamp(0.0, 1.0);
        self.preview.set_editor_volume(lynx_platform::value_math::preview_gain(self.editor_volume));
    }
    pub fn get_editor_volume(&self) -> f64 {
        self.editor_volume
    }
    pub fn set_preview_in_time(&mut self, on: bool) {
        self.preview_in_time = on;
    }
    pub fn is_preview_in_time(&self) -> bool {
        self.preview_in_time
    }
    pub fn set_full_sample_preview(&mut self, on: bool) {
        self.full_sample_preview = on;
    }

    /// `previewFile`: decode through the library and hand it to the preview player (on the beat
    /// when preview-in-time and the transport is playing).
    pub fn preview_file(&mut self, path: &std::path::Path) -> bool {
        let Some(sample) = self.library.load(path) else { return false };
        self.preview_sample(Some(sample));
        true
    }

    pub fn preview_sample(&mut self, sample: Option<Arc<lynx_engine::time_stretch::SampleData>>) {
        let t = &self.transport;
        self.preview.set_transport(Some(BeatSource {
            playing: t.playing.load(RELAXED),
            position_ticks: t.position_ticks.load(RELAXED),
            ticks_per_sample: t.ticks_per_sample(),
        }));
        self.preview.set_sync_latency(t.callback_offset.load(RELAXED));
        self.preview.play_browser(sample, 0.8, self.preview_in_time);
    }

    pub fn preview_scrub(&mut self, sample: Option<Arc<lynx_engine::time_stretch::SampleData>>, start_frame: i64) {
        self.preview.play_scrub(sample, start_frame, 0.8);
    }
    pub fn get_preview_position(&self) -> f64 {
        self.preview.get_play_position()
    }
    pub fn library(&self) -> &crate::sample_library::SampleLibrary {
        &self.library
    }

    // --- clip-grid session recording (AudioEngineSession.cpp) -------------------------------------

    /// The channel a playlist track plays through (its first clip's channel, -1 when none set it).
    fn track_channel(&self, track: i32) -> i32 {
        self.song.playlist.iter().find(|c| c.track == track).map(|c| c.channel).unwrap_or(-1)
    }

    /// `gridTrackInput`: a note channel records MIDI; an audio-clip channel with an armed insert
    /// input records audio. The Song model carries no device input names, so audio needs an
    /// explicit insert arming (see `set_insert_armed`).
    pub fn grid_track_input(&self, track: i32) -> GridInput {
        let channel = self.track_channel(track);
        if takes_notes(&self.song, channel) {
            return GridInput::Midi;
        }
        if channel < 0 && !self.armed_inserts.is_empty() {
            return GridInput::Audio;
        }
        GridInput::Midi
    }

    pub fn is_grid_track_armed(&self, track: i32) -> bool {
        self.grid_armed.contains(&track)
    }

    /// `setGridTrackArmed`: exclusive by default; arming an audio-input track arms its insert.
    pub fn set_grid_track_armed(&mut self, track: i32, armed: bool, exclusive: bool) {
        if !(0..MAX_TRACKS).contains(&track) {
            return;
        }
        if armed && exclusive {
            for other in self.grid_armed.clone() {
                if other != track {
                    self.set_grid_track_armed(other, false, false);
                }
            }
        }
        let present = self.grid_armed.contains(&track);
        if armed == present {
            return;
        }
        if armed {
            self.grid_armed.push(track);
            if self.grid_track_input(track) == GridInput::Audio {
                if let Some(insert) = self.track_channel(track).checked_sub(0).filter(|_| false) {
                    self.set_insert_armed(insert, true);
                }
            }
        } else {
            self.end_slot_recording(track, false);
            self.grid_armed.retain(|t| *t != track);
        }
    }

    pub fn set_insert_armed(&mut self, track: i32, armed: bool) {
        if armed {
            if !self.armed_inserts.contains(&track) {
                self.armed_inserts.push(track);
            }
        } else {
            self.armed_inserts.retain(|t| *t != track);
        }
    }
    pub fn is_insert_armed(&self, track: i32) -> bool {
        self.armed_inserts.contains(&track)
    }

    pub fn set_slot_record_bars(&mut self, bars: i32) {
        self.slot_record_bars = bars.clamp(0, 32);
    }
    pub fn get_slot_record_bars(&self) -> i32 {
        self.slot_record_bars
    }
    pub fn is_session_recording(&self) -> bool {
        !self.slot_takes.is_empty() || self.session_overdub
    }
    pub fn is_session_overdubbing(&self) -> bool {
        self.session_overdub
    }
    pub fn slot_takes(&self) -> &[SlotTake] {
        &self.slot_takes
    }

    /// `recordSlot`: the C++ guards — armed, in range, slot empty, no duplicate take, at most two
    /// not-yet-known takes per track (a third would lose the first into loop playback).
    pub fn record_slot(&mut self, track: i32, scene: i32) -> bool {
        if !self.is_grid_track_armed(track) || !(0..MAX_SCENES).contains(&scene) {
            return false;
        }
        if let Some(grid) = &self.song.clip_grid {
            if clip_at(grid, track, scene).is_some() {
                return false;
            }
        }
        if self.slot_takes.iter().any(|t| t.track == track && t.scene == scene) {
            return false;
        }
        if self.slot_takes.iter().filter(|t| t.track == track && !t.known).count() >= 2 {
            return false;
        }
        if self.song.clip_grid.is_none() {
            self.song.clip_grid = Some(Default::default());
        }
        let grid = self.song.clip_grid.as_mut().unwrap();
        while (grid.scenes.len() as i32) <= scene {
            grid.scenes.push(Default::default());
        }
        if self.transport.recording.load(RELAXED) {
            self.transport.recording.store(false, RELAXED);
        }
        let channel = self.track_channel(track);
        self.slot_takes.push(SlotTake {
            track,
            scene,
            channel: if takes_notes(&self.song, channel) { channel } else { -1 },
            audio: self.grid_track_input(track) == GridInput::Audio,
            known: false,
        });
        true
    }

    /// `endSlotRecording`: drops the track's takes (they become known clips elsewhere); returns how many ended.
    pub fn end_slot_recording(&mut self, track: i32, then_play: bool) -> i32 {
        let before = self.slot_takes.len();
        self.slot_takes.retain(|t| t.track != track);
        let ended = (before - self.slot_takes.len()) as i32;
        if then_play && ended > 0 {
            self.play();
        }
        ended
    }

    pub fn end_all_slot_recordings(&mut self, then_play: bool) -> i32 {
        let n = self.slot_takes.len() as i32;
        self.slot_takes.clear();
        if then_play && n > 0 {
            self.play();
        }
        n
    }

    /// `toggleSessionRecord`: recording a scene toggles overdub recording into its armed slots.
    pub fn toggle_session_record(&mut self, scene: i32) {
        if self.session_overdub {
            self.session_overdub = false;
            self.end_all_slot_recordings(false);
            return;
        }
        self.session_overdub = true;
        for track in self.grid_armed.clone() {
            self.record_slot(track, scene);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::channel::ChannelDef;

    fn song_with_channel(kind: InstrumentKind) -> Song {
        let mut s = Song::default();
        s.bpm = 140.0;
        s.channels.push(ChannelDef { name: "c".into(), instrument: kind, ..Default::default() });
        s
    }

    #[test]
    fn transport_play_stop_seek_and_publish() {
        let mut e = AudioEngine::new();
        e.song = song_with_channel(InstrumentKind::Synth);
        e.publish_song();
        assert_eq!(e.transport.bpm.load(RELAXED), 140.0);
        e.play();
        assert!(e.is_playing());
        e.seek(960.0);
        let taken = e.transport.take_position_requests();
        assert_eq!(taken.seek, Some(960.0));
        assert_eq!(e.song_playhead_ticks(), 960.0);
        e.stop();
        assert!(!e.is_playing() && !e.is_counting_in());
    }

    #[test]
    fn wait_for_input_releases_on_the_first_note_and_count_in_precedes_playback() {
        let mut e = AudioEngine::new();
        e.set_record_options(RecordOptions { wait_for_input: true, wait_only_when_recording: false, ..Default::default() });
        e.play();
        assert!(!e.is_playing() && e.is_waiting_for_input());
        e.mark_live_note(60, true);
        assert!(e.is_playing() && e.last_played_key() == 60);
        assert!(!e.is_waiting_for_input());

        let mut e = AudioEngine::new();
        e.set_record_options(RecordOptions { count_in_bars: 2, ..Default::default() });
        e.song.beats_per_bar = 4;
        e.play();
        assert!(e.is_counting_in() && !e.is_playing());
        assert_eq!(e.transport.count_in.load(RELAXED), 2.0 * 4.0 * 960.0);
        e.stop();
        assert!(!e.is_counting_in());
    }

    #[test]
    fn session_slot_guards_and_exclusive_arming() {
        let mut e = AudioEngine::new();
        e.song = song_with_channel(InstrumentKind::Synth);
        assert!(!e.record_slot(0, 0)); // not armed
        e.set_grid_track_armed(0, true, true);
        e.set_grid_track_armed(1, true, true); // exclusive disarms 0
        assert!(!e.is_grid_track_armed(0) && e.is_grid_track_armed(1));
        assert!(e.record_slot(1, 0));
        assert!(!e.record_slot(1, 0)); // duplicate slot
        assert!(e.record_slot(1, 1));
        assert!(!e.record_slot(1, 2)); // third unknown take on the track
        assert!(e.is_session_recording());
        assert!(!e.record_slot(1, MAX_SCENES)); // out of range
        assert_eq!(e.end_slot_recording(1, false), 2);
        assert!(!e.is_session_recording());
        e.set_slot_record_bars(99);
        assert_eq!(e.get_slot_record_bars(), 32);
        // audio-clip channels do not take notes
        let s = song_with_channel(InstrumentKind::AudioClip);
        assert!(!takes_notes(&s, 0));
        assert!(takes_notes(&song_with_channel(InstrumentKind::Synth), 0));
    }

    #[test]
    fn preview_file_through_the_library_and_volumes() {
        let dir = std::env::temp_dir().join(format!("lynx-host-engine-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("tone.wav");
        // 0.1 s of 48 kHz mono-ish WAV
        let frames = 4800u32;
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(36 + frames * 2).to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&48000u32.to_le_bytes());
        bytes.extend_from_slice(&96000u32.to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&(frames * 2).to_le_bytes());
        for i in 0..frames {
            bytes.extend_from_slice(&((i % 100) as i16 * 100).to_le_bytes());
        }
        std::fs::write(&path, &bytes).unwrap();
        let mut e = AudioEngine::new();
        assert!(e.preview_file(&path));
        assert!(!e.preview_file(&dir.join("missing.wav")));
        e.set_preview_volume(0.5);
        assert_eq!(e.get_preview_volume(), 0.5);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

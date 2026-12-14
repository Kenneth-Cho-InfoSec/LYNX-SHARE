//! The ADR record / rehearse / playback cycle. Port of the state machine of `src/ui/AdrWindow.cpp`
//! without `AudioEngine`: the C++ calls the engine directly, here the transitions are planned as
//! [`CycleAction`]s the host performs.
//!
//! Host boundary: the engine transport and recording, the mixer insert arming, the song edits
//! (loop / mode / monitoring) and the take collection. The pure parts kept here are the cycle's
//! state, the record option overrides, the planned edits and which clips a pass added.

use std::collections::BTreeSet;

use lynx_core::adr::{self, AdrCue, AdrSettings};
use lynx_core::song::channel::{ChannelDef, InstrumentKind};
use lynx_core::song::clip::{Clip, ClipKind};
use lynx_core::song::meter::PPQ;
use lynx_core::song::project::PlayMode;
use lynx_core::song::session_ids;
use lynx_core::song::video::videotrack;
use lynx_core::song::Song;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Idle,
    Rehearse,
    Record,
    Playback,
}

/// The `AudioEngine::RecordOptions` fields the ADR cycle writes (the host applies them to the
/// options it saved).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RecordOverrides {
    pub record_audio: bool,
    pub record_notes: bool,
    pub record_automation: bool,
    pub ask_what_to_record: bool,
    pub count_in_bars: i32,
    pub wait_for_input: bool,
    pub pre_roll_seconds: f64,
    pub post_roll_seconds: f64,
    pub punch_loop_region: bool,
    pub loop_record: bool,
    pub pre_roll_bars: i32,
    pub post_roll_bars: i32,
}

impl RecordOverrides {
    pub fn for_record(st: &AdrSettings) -> Self {
        Self {
            record_audio: true,
            record_notes: false,
            record_automation: false,
            ask_what_to_record: false,
            count_in_bars: 0,
            wait_for_input: false,
            pre_roll_seconds: st.pre_roll,
            post_roll_seconds: if st.cycle { -1.0 } else { st.post_roll },
            punch_loop_region: !st.cycle,
            loop_record: st.cycle,
            pre_roll_bars: 0,
            post_roll_bars: 0,
        }
    }
}

/// What the host has to do for the cycle.
#[derive(Clone, Debug, PartialEq)]
pub enum CycleAction {
    Stop,
    /// A message for the status line.
    Status(&'static str),
    /// Save the engine's current record options (they are restored at the end).
    CaptureRecordOptions,
    ArmInsert(i32, bool),
    ApplyRecordOverrides(RecordOverrides),
    SetRecording(bool),
    Seek(i64),
    StartPlayback,
    Play,
    SetSongMode(PlayMode),
    EditLoop { start: i64, end: i64, mode: PlayMode },
    SetMonitoring(Mode),
    UnsetMonitoring,
    RestoreRecordOptions,
    RestoreLoop { start: i64, end: i64, mode: PlayMode },
    /// Collect the recorded clips as takes of the cue (the host refreshes the song).
    CollectTakes,
}

/// The record cycle's state.
#[derive(Clone, Debug, Default)]
pub struct RecordCycle {
    pub mode: Mode,
    pub was_playing: bool,
    pub stop_at: f64,
    pub armed_by_us: i32,
    saved_loop: (i64, i64),
    saved_mode: PlayMode,
    before: BTreeSet<u64>,
    before_count: usize,
    cue_id: String,
}

fn ticks_at(song: &Song, seconds: f64) -> i64 {
    videotrack::ticks_for_seconds(song, seconds.max(0.0)).round() as i64
}

impl RecordCycle {
    pub fn new() -> Self {
        Self { armed_by_us: -1, ..Default::default() }
    }

    /// The Rehearse / Record / Play button.
    pub fn start(
        &mut self,
        m: Mode,
        cue: Option<&AdrCue>,
        song: &Song,
        has_armed_inserts: bool,
        insert_armed: impl Fn(i32) -> bool,
    ) -> Vec<CycleAction> {
        use CycleAction::*;
        if self.mode != Mode::Idle {
            return vec![Stop];
        }
        let Some(cue) = cue else {
            return vec![Status("Add a cue first (Add cue, or Import CSV...)")];
        };
        let st = &song.adr.settings;
        self.cue_id = cue.id.clone();
        self.saved_loop = (song.loop_start, song.loop_end);
        self.saved_mode = song.mode;
        self.before = song.playlist.iter().map(|c| c.uid).collect();
        self.before_count = song.playlist.size();
        let mut out = vec![CaptureRecordOptions];
        if m == Mode::Record {
            if st.record_insert > 0 && !insert_armed(st.record_insert) {
                self.armed_by_us = st.record_insert;
                out.push(ArmInsert(st.record_insert, true));
            }
            // (the C++ re-reads the armed inserts after arming the record insert itself)
            if !has_armed_inserts && self.armed_by_us < 0 {
                out.push(Status("Arm a mixer insert for the actor's microphone (or choose \"Record through\")"));
                return out;
            }
        }
        out.push(SetMonitoring(m));
        let r#in = ticks_at(song, cue.r#in);
        let out_tick = ticks_at(song, cue.out);
        self.mode = m;
        if m == Mode::Record {
            out.push(ApplyRecordOverrides(RecordOverrides::for_record(st)));
            out.push(EditLoop { start: r#in, end: out_tick, mode: PlayMode::Song });
            out.push(SetRecording(true));
            out.push(Seek(r#in));
            out.push(StartPlayback);
        } else {
            out.push(SetSongMode(PlayMode::Song));
            out.push(Seek(ticks_at(song, cue.r#in - st.pre_roll)));
            out.push(Play);
        }
        self.stop_at = cue.out + st.post_roll;
        self.was_playing = false;
        out
    }

    /// The timer: stops at the cue's end (rehearse / playback) and finishes when the transport stops.
    pub fn tick(&mut self, playing: bool, song_seconds: f64) -> Vec<CycleAction> {
        if self.mode == Mode::Idle {
            return Vec::new();
        }
        if playing {
            self.was_playing = true;
        }
        if self.mode != Mode::Record && playing && song_seconds >= self.stop_at {
            return vec![CycleAction::Stop];
        }
        if self.was_playing && !playing {
            return self.finish();
        }
        Vec::new()
    }

    /// The end of a pass: restore everything and collect the takes.
    pub fn finish(&mut self) -> Vec<CycleAction> {
        use CycleAction::*;
        let m = self.mode;
        self.mode = Mode::Idle;
        let mut out = Vec::new();
        if m == Mode::Record {
            out.push(SetRecording(false));
        }
        out.push(RestoreRecordOptions);
        out.push(UnsetMonitoring);
        if self.armed_by_us > 0 {
            out.push(ArmInsert(self.armed_by_us, false));
            self.armed_by_us = -1;
        }
        out.push(RestoreLoop { start: self.saved_loop.0, end: self.saved_loop.1, mode: self.saved_mode });
        if m == Mode::Record {
            out.push(CollectTakes);
        }
        out
    }

    /// The clips a pass added (audio clips with a new uid, or new positions for uid 0).
    pub fn fresh_clips(&self, playlist: &[Clip]) -> Vec<usize> {
        playlist
            .iter()
            .enumerate()
            .filter(|(i, c)| {
                c.kind == ClipKind::Audio
                    && if c.uid == 0 { *i >= self.before_count } else { !self.before.contains(&c.uid) }
            })
            .map(|(i, _)| i)
            .collect()
    }

    pub fn cue_id(&self) -> &str {
        &self.cue_id
    }
}

/// The engine side of the cycle: the transport, the record options, the insert arming, the song
/// edits and the monitoring. The host implements it; [`perform`] runs a plan on it.
pub trait TransportHost {
    fn stop(&mut self);
    fn status(&mut self, _message: &str) {}
    fn capture_record_options(&mut self);
    fn arm_insert(&mut self, insert: i32, armed: bool);
    fn apply_record_overrides(&mut self, overrides: RecordOverrides);
    fn set_recording(&mut self, on: bool);
    fn seek(&mut self, ticks: i64);
    fn start_playback(&mut self);
    fn play(&mut self);
    fn set_song_mode(&mut self, mode: PlayMode);
    fn edit_loop(&mut self, start: i64, end: i64, mode: PlayMode);
    fn set_monitoring(&mut self, mode: Mode);
    fn unset_monitoring(&mut self);
    fn restore_record_options(&mut self);
    fn restore_loop(&mut self, start: i64, end: i64, mode: PlayMode);
    fn collect_takes(&mut self);
}

/// Runs a cycle plan on the host.
pub fn perform(actions: &[CycleAction], host: &mut dyn TransportHost) {
    for a in actions {
        match a {
            CycleAction::Stop => host.stop(),
            CycleAction::Status(m) => host.status(m),
            CycleAction::CaptureRecordOptions => host.capture_record_options(),
            CycleAction::ArmInsert(i, on) => host.arm_insert(*i, *on),
            CycleAction::ApplyRecordOverrides(o) => host.apply_record_overrides(*o),
            CycleAction::SetRecording(on) => host.set_recording(*on),
            CycleAction::Seek(t) => host.seek(*t),
            CycleAction::StartPlayback => host.start_playback(),
            CycleAction::Play => host.play(),
            CycleAction::SetSongMode(m) => host.set_song_mode(*m),
            CycleAction::EditLoop { start, end, mode } => host.edit_loop(*start, *end, *mode),
            CycleAction::SetMonitoring(m) => host.set_monitoring(*m),
            CycleAction::UnsetMonitoring => host.unset_monitoring(),
            CycleAction::RestoreRecordOptions => host.restore_record_options(),
            CycleAction::RestoreLoop { start, end, mode } => host.restore_loop(*start, *end, *mode),
            CycleAction::CollectTakes => host.collect_takes(),
        }
    }
}

/// The record options the cycle writes (`AudioEngine::RecordOptions` fields, at their engine
/// defaults). The host maps this onto its own options struct by field name.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RecordOptions {
    pub record_audio: bool,
    pub record_notes: bool,
    pub record_automation: bool,
    pub ask_what_to_record: bool,
    pub count_in_bars: i32,
    pub wait_for_input: bool,
    pub punch_loop_region: bool,
    pub loop_record: bool,
    pub pre_roll_seconds: f64,
    pub post_roll_seconds: f64,
    pub pre_roll_bars: i32,
    pub post_roll_bars: i32,
}

impl Default for RecordOptions {
    fn default() -> Self {
        Self {
            record_audio: true,
            record_notes: true,
            record_automation: true,
            ask_what_to_record: true,
            count_in_bars: 0,
            wait_for_input: false,
            punch_loop_region: false,
            loop_record: true,
            pre_roll_seconds: -1.0,
            post_roll_seconds: -1.0,
            pre_roll_bars: 0,
            post_roll_bars: 0,
        }
    }
}

impl RecordOptions {
    /// The saved options with the cycle's overrides written over them (the C++ `start`).
    pub fn applied(&self, o: &RecordOverrides) -> Self {
        Self {
            record_audio: o.record_audio,
            record_notes: o.record_notes,
            record_automation: o.record_automation,
            ask_what_to_record: o.ask_what_to_record,
            count_in_bars: o.count_in_bars,
            wait_for_input: o.wait_for_input,
            punch_loop_region: o.punch_loop_region,
            loop_record: o.loop_record,
            pre_roll_seconds: o.pre_roll_seconds,
            post_roll_seconds: o.post_roll_seconds,
            pre_roll_bars: o.pre_roll_bars,
            post_roll_bars: o.post_roll_bars,
        }
    }
}

/// What `apply_monitoring` changed, so `remove_monitoring` puts it back (the C++ `restoreGuide`
/// / `restoreBeepInsert` / `beepClips` / `beepChannel`).
#[derive(Clone, Debug, Default)]
pub struct MonitoringRestore {
    guide: Option<(i32, lynx_core::song::mixer::MixerTrack)>,
    beep_insert: i32,
    beep_insert_saved: Option<lynx_core::song::mixer::MixerTrack>,
    beep_channel: i32,
    beep_clips: Vec<u64>,
}

/// The monitoring edits of `AdrWindow::setMonitoring`: the guide insert muted (playback) or sent
/// to the headphone output alone (rehearse / record), and the beeps on a temporary channel.
pub fn apply_monitoring(song: &mut Song, mode: Mode, cue: &AdrCue, beep_path: Option<&str>) -> MonitoringRestore {
    use lynx_core::adr;
    use lynx_core::song::channel::{InstrumentKind, AUDIO_CLIP_DECLICK_MODE};
    use lynx_core::song::project::OutputMode;
    use lynx_core::song::session_ids;

    let st = song.adr.settings.clone();
    let mut restore = MonitoringRestore { beep_insert: -1, beep_channel: -1, ..Default::default() };
    let guide = st.guide_insert;
    if guide > 0 && (guide as usize) < song.mixer.size() {
        restore.guide = Some((guide, song.mixer[guide as usize].clone()));
        let g = &mut song.mixer[guide as usize];
        if mode == Mode::Playback {
            g.muted = true;
        } else if st.headphone_output >= 0 {
            g.to_master = false;
            g.sends.clear();
            g.output_channel = st.headphone_output;
            g.output_mode = OutputMode::Stereo;
        }
    }
    let beep_path = match beep_path {
        Some(p) if mode != Mode::Playback && st.beeps && !p.is_empty() => p,
        _ => return restore,
    };
    let mut ch = lynx_core::song::ChannelDef::default();
    ch.name = "ADR beeps".into();
    ch.instrument = InstrumentKind::AudioClip;
    ch.sampler.declick_mode = AUDIO_CLIP_DECLICK_MODE;
    ch.sample_path = beep_path.into();
    ch.mixer_track = song.claim_free_insert();
    restore.beep_insert = ch.mixer_track;
    if ch.mixer_track > 0 && (ch.mixer_track as usize) < song.mixer.size() {
        restore.beep_insert_saved = Some(song.mixer[ch.mixer_track as usize].clone());
        if st.headphone_output >= 0 {
            let mt = &mut song.mixer[ch.mixer_track as usize];
            mt.to_master = false;
            mt.output_channel = st.headphone_output;
        }
    }
    song.channels.push(ch);
    restore.beep_channel = song.channels.size() as i32 - 1;
    let track = song.playlist.iter().map(|c| c.track + 1).max().unwrap_or(0);
    let len = (ticks_at(song, adr::BEEP_LENGTH)).max(1);
    for t in adr::beep_times(cue.r#in) {
        if t < 0.0 {
            continue;
        }
        let mut clip = Clip::default();
        clip.kind = ClipKind::Audio;
        clip.channel = restore.beep_channel;
        clip.track = track;
        clip.start = ticks_at(song, t);
        clip.length = len;
        clip.uid = session_ids::next(song);
        restore.beep_clips.push(clip.uid);
        song.playlist.push(clip);
    }
    restore
}

/// Undoes `apply_monitoring` (`AdrWindow::unsetMonitoring`).
pub fn remove_monitoring(song: &mut Song, restore: &MonitoringRestore) {
    if let Some((insert, saved)) = &restore.guide {
        if *insert > 0 && (*insert as usize) < song.mixer.size() {
            song.mixer[*insert as usize] = saved.clone();
        }
    }
    if !restore.beep_clips.is_empty() {
        let beeps = &restore.beep_clips;
        song.playlist.edit().retain(|c| !beeps.contains(&c.uid));
    }
    let ch = restore.beep_channel;
    if ch >= 0 && (ch as usize) < song.channels.size() && song.channels[ch as usize].name == "ADR beeps" {
        song.remove_channel(ch);
        if let Some(saved) = &restore.beep_insert_saved {
            let insert = restore.beep_insert;
            if insert > 0 && (insert as usize) < song.mixer.size() {
                song.mixer[insert as usize] = saved.clone();
            }
        }
    }
}

fn clip_index_of(song: &Song, uid: u64) -> Option<usize> {
    if uid == 0 {
        return None; // (0 is no clip, as in the C++)
    }
    song.playlist.iter().position(|c| c.uid == uid)
}

/// `AdrWindow::collectTakes`' song edit: the fresh clips become takes of the cue (the others
/// muted, the last fresh one playing). Returns how many takes were collected.
pub fn collect_takes_on_song(song: &mut Song, cue_id: &str, fresh: &[usize]) -> usize {
    use lynx_core::adr::{self, Status};
    use lynx_core::song::session_ids;

    let valid: Vec<usize> = fresh
        .iter()
        .copied()
        .filter(|&i| i < song.playlist.size() && song.playlist[i].kind == ClipKind::Audio)
        .collect();
    if valid.is_empty() {
        return 0;
    }
    let Some(cue_idx) = song.adr.cues.iter().position(|c| c.id == cue_id) else { return 0 };
    let old: Vec<u64> = song.adr.cues[cue_idx].takes.iter().map(|t| t.clip).collect();
    for uid in old {
        if let Some(i) = clip_index_of(song, uid) {
            song.playlist[i].muted = true;
        }
    }
    let mut count = 0;
    for (k, &i) in valid.iter().enumerate() {
        if song.playlist[i].uid == 0 {
            let uid = session_ids::next(song);
            song.playlist[i].uid = uid;
        }
        let clip_uid = song.playlist[i].uid;
        let (number, name) = {
            let cue = &song.adr.cues[cue_idx];
            let number = adr::next_take_number(cue);
            let name = adr::take_name(cue, number);
            (number, name)
        };
        let channel = song.playlist[i].channel;
        if channel >= 0 && (channel as usize) < song.channels.size() {
            song.channels[channel as usize].name = name.clone();
        }
        song.playlist[i].muted = k + 1 < valid.len();
        let cue = &mut song.adr.cues[cue_idx];
        cue.takes.push(adr::AdrTake { number, name, clip: clip_uid, ..Default::default() });
        cue.selected = number;
        count += 1;
    }
    let cue = &mut song.adr.cues[cue_idx];
    cue.comp.clear();
    if cue.status == Status::Todo {
        cue.status = Status::Recorded;
    }
    count
}

/// The engine side of the cycle by its `AudioEngine` names: transport, record options, insert
/// arming and song edits. [`perform_engine`] runs a whole plan on this; [`TransportHost`] /
/// [`perform`] remain the plan-only boundary for hosts that do their own monitoring.
pub trait EngineHost {
    fn song(&self) -> &Song;
    fn edit_song(&mut self, edit: &mut dyn FnMut(&mut Song));
    fn stop(&mut self);
    fn play(&mut self);
    fn start_playback(&mut self);
    fn seek(&mut self, ticks: f64);
    fn set_recording(&mut self, on: bool);
    fn record_options(&self) -> RecordOptions;
    fn set_record_options(&mut self, options: RecordOptions);
    fn is_insert_armed(&self, insert: i32) -> bool;
    fn set_insert_armed(&mut self, insert: i32, armed: bool);
    fn status(&mut self, _message: &str) {}
}

/// The state `perform_engine` carries across one cycle (the C++ members).
#[derive(Clone, Debug, Default)]
pub struct EngineCycle {
    saved_options: Option<RecordOptions>,
    monitoring: MonitoringRestore,
    /// The beep WAV the host renders/caches, if any (the C++ writes it in `setMonitoring`).
    pub beep_path: Option<String>,
}

impl EngineCycle {
    pub fn new(beep_path: Option<String>) -> Self {
        Self { beep_path, ..Default::default() }
    }
}

/// Runs a cycle plan on an engine host, applying the monitoring and take collection to its song.
pub fn perform_engine(
    actions: &[CycleAction],
    host: &mut dyn EngineHost,
    cycle: &RecordCycle,
    cue: &AdrCue,
    state: &mut EngineCycle,
) {
    use CycleAction::*;
    for a in actions {
        match a {
            Stop => host.stop(),
            Status(m) => host.status(m),
            CaptureRecordOptions => state.saved_options = Some(host.record_options()),
            ArmInsert(i, on) => host.set_insert_armed(*i, *on),
            ApplyRecordOverrides(o) => {
                let base = state.saved_options.unwrap_or_default();
                host.set_record_options(base.applied(o));
            }
            SetRecording(on) => host.set_recording(*on),
            Seek(t) => host.seek(*t as f64),
            StartPlayback => host.start_playback(),
            Play => host.play(),
            SetSongMode(m) => {
                let m = *m;
                host.edit_song(&mut |s| s.mode = m);
            }
            EditLoop { start, end, mode } => {
                let (start, end, mode) = (*start, *end, *mode);
                host.edit_song(&mut |s| {
                    s.loop_start = start;
                    s.loop_end = end;
                    s.mode = mode;
                });
            }
            SetMonitoring(m) => {
                let (mode, cue, beep) = (*m, cue.clone(), state.beep_path.clone());
                let mut restore = MonitoringRestore::default();
                host.edit_song(&mut |s| restore = apply_monitoring(s, mode, &cue, beep.as_deref()));
                state.monitoring = restore;
            }
            UnsetMonitoring => {
                let restore = std::mem::take(&mut state.monitoring);
                host.edit_song(&mut |s| remove_monitoring(s, &restore));
            }
            RestoreRecordOptions => {
                if let Some(o) = state.saved_options.take() {
                    host.set_record_options(o);
                }
            }
            RestoreLoop { start, end, mode } => {
                let (start, end, mode) = (*start, *end, *mode);
                host.edit_song(&mut |s| {
                    s.loop_start = start;
                    s.loop_end = end;
                    s.mode = mode;
                });
            }
            CollectTakes => {
                let playlist: Vec<Clip> = host.song().playlist.iter().cloned().collect();
                let fresh = cycle.fresh_clips(&playlist);
                let cue_id = cycle.cue_id().to_string();
                let mut collected = 0;
                host.edit_song(&mut |s| collected = collect_takes_on_song(s, &cue_id, &fresh));
                if collected == 0 {
                    host.status("No take was recorded (is the insert's input set?)");
                } else {
                    let message = format!("{collected} new takes");
                    host.status(&message);
                }
            }
        }
    }
}

/// `AdrWindow::applyComp`: places copies of the takes' clips cut to their comp spans onto the
/// first take's track, mutes the takes, and replaces any previous comp clips. Returns the number
/// of spans in the comp.
pub fn apply_comp(song: &mut Song, cue_id: &str) -> usize {
    let Some(cue_idx) = song.adr.cues.iter().position(|c| c.id == cue_id) else {
        return 0;
    };
    if song.adr.cues[cue_idx].takes.is_empty() {
        return 0;
    }
    let spans = adr::comp_spans(&song.adr.cues[cue_idx]);
    let old_comp: Vec<u64> = std::mem::take(&mut song.adr.cues[cue_idx].comp_clips);
    if !old_comp.is_empty() {
        song.playlist.edit().retain(|c| !old_comp.contains(&c.uid));
    }
    let fade = (0.008 * song.bpm.max(1.0) / 60.0 * PPQ as f64).round() as i64;
    let takes: Vec<(i32, u64)> = song.adr.cues[cue_idx].takes.iter().map(|t| (t.number, t.clip)).collect();
    let mut track = -1;
    let mut made = Vec::new();
    for (number, clip_uid) in takes {
        let Some(i) = clip_index_of(song, clip_uid) else {
            continue;
        };
        song.playlist[i].muted = true;
        let take_clip = song.playlist[i].clone();
        if track < 0 {
            track = take_clip.track;
        }
        for sp in &spans {
            if sp.take != number {
                continue;
            }
            let a = take_clip.start.max(ticks_at(song, sp.from));
            let b = take_clip.end().min(ticks_at(song, sp.to));
            if b <= a {
                continue;
            }
            let mut part = take_clip.clone();
            part.muted = false;
            part.start = a;
            part.length = b - a;
            part.offset = take_clip.offset + (a - take_clip.start);
            let f = fade.min(part.length / 4);
            part.fade_in = f;
            part.fade_out = f;
            part.uid = session_ids::next(song);
            made.push(part);
        }
    }
    let mut comp_uids = Vec::with_capacity(made.len());
    for mut p in made {
        p.track = track;
        comp_uids.push(p.uid);
        song.playlist.push(p);
    }
    song.adr.cues[cue_idx].comp_clips = comp_uids;
    spans.len()
}

/// `AdrWindow::alignTake` guide lookup: the last audio clip playing through `guide_insert` that
/// overlaps `[cue.in, cue.out)`.
pub fn find_guide_clip(song: &Song, cue: &AdrCue) -> Option<usize> {
    let guide_insert = song.adr.settings.guide_insert;
    song.playlist.iter().rposition(|clip| {
        clip.kind == ClipKind::Audio
            && clip.channel >= 0
            && (clip.channel as usize) < song.channels.size()
            && song.channels[clip.channel as usize].mixer_track == guide_insert
            && song.seconds_for_ticks(clip.start) < cue.out
            && song.seconds_for_ticks(clip.end()) > cue.r#in
    })
}

/// `AdrWindow::clipAudio`: extracts mono audio for `clip` between song times `[from, to)` at
/// `sample_rate`.
pub fn clip_audio(
    song: &Song,
    clip: &Clip,
    left: &[f32],
    right: &[f32],
    sample_rate: f64,
    from: f64,
    to: f64,
) -> Vec<f32> {
    if left.is_empty() || sample_rate <= 0.0 {
        return Vec::new();
    }
    let clip_start = song.seconds_for_ticks(clip.start);
    let offset = clip.offset as f64 * 60.0 / (song.bpm.max(1.0) * PPQ as f64);
    let a = ((from - clip_start + offset) * sample_rate).round() as i64;
    let b = ((to - clip_start + offset) * sample_rate).round() as i64;
    let len = (b - a).max(0) as usize;
    let mut out = Vec::with_capacity(len);
    for k in a..b {
        let v = if k >= 0 && (k as usize) < left.len() {
            let idx = k as usize;
            if right.is_empty() {
                left[idx]
            } else {
                0.5 * (left[idx] + right[idx])
            }
        } else {
            0.0
        };
        out.push(v);
    }
    out
}

/// `AdrWindow::resample`: linear-interpolation resampling from `from` Hz to `to` Hz.
pub fn resample(x: &[f32], from: f64, to: f64) -> Vec<f32> {
    if (from - to).abs() < 1e-6 || x.is_empty() || from <= 0.0 || to <= 0.0 {
        return x.to_vec();
    }
    let n = (x.len() as f64 * to / from).floor().max(0.0) as usize;
    let mut y = Vec::with_capacity(n);
    let last = x.len() - 1;
    for i in 0..n {
        let pos = i as f64 * from / to;
        let k = pos as usize;
        let f = (pos - k as f64) as f32;
        let a = x[k.min(last)];
        let b = x[(k + 1).min(last)];
        y.push(a + (b - a) * f);
    }
    y
}

/// `AdrWindow::alignTake` worker: aligns `take` to `guide` at 16 kHz analysis rate and warps `take`
/// to `duration_seconds` at `take_rate`. Returns `None` if alignment produces an empty map.
pub fn align_take_audio(
    guide: &[f32],
    guide_rate: f64,
    take: &[f32],
    take_rate: f64,
    duration_seconds: f64,
) -> Option<Vec<f32>> {
    const ANALYSIS_RATE: f64 = 16000.0;
    let g = resample(guide, guide_rate, ANALYSIS_RATE);
    let t = resample(take, take_rate, ANALYSIS_RATE);
    let map = crate::dialogue_align::align(&g, &t, ANALYSIS_RATE, &crate::dialogue_align::Options::default());
    if map.is_empty() {
        return None;
    }
    let target_len = (duration_seconds * take_rate).round().max(0.0) as usize;
    Some(crate::dialogue_align::warp(take, take_rate, &map, target_len))
}

/// `AdrWindow::addTakeClip`: adds a new take channel and clip at `[from, to)` song seconds,
/// muting previous takes of the cue and selecting the new take.
#[allow(clippy::too_many_arguments)]
pub fn add_take_clip(
    song: &mut Song,
    cue_id: &str,
    path: &str,
    from: f64,
    to: f64,
    name: &str,
    track: i32,
    like_channel: i32,
    aligned: bool,
) -> bool {
    let Some(cue_idx) = song.adr.cues.iter().position(|c| c.id == cue_id) else {
        return false;
    };
    let mixer_track = if like_channel >= 0 && (like_channel as usize) < song.channels.size() {
        song.channels[like_channel as usize].mixer_track
    } else {
        song.claim_free_insert()
    };
    let mut ch = ChannelDef::default();
    ch.name = name.to_string();
    ch.instrument = InstrumentKind::AudioClip;
    ch.sampler.declick_mode = 1; // Song.h: audioClipDeclickMode = 1
    ch.sample_path = path.to_string();
    ch.mixer_track = mixer_track;
    song.channels.push(ch);
    let channel = song.channels.size() as i32 - 1;

    let start = ticks_at(song, from);
    let length = (ticks_at(song, to) - start).max(1);
    let uid = session_ids::next(song);
    let mut clip = Clip::default();
    clip.kind = ClipKind::Audio;
    clip.channel = channel;
    clip.track = track;
    clip.start = start;
    clip.length = length;
    clip.uid = uid;

    let old: Vec<u64> = song.adr.cues[cue_idx].takes.iter().map(|t| t.clip).collect();
    for old_uid in old {
        if let Some(i) = clip_index_of(song, old_uid) {
            song.playlist[i].muted = true;
        }
    }
    song.playlist.push(clip);

    let cue = &mut song.adr.cues[cue_idx];
    let number = adr::next_take_number(cue);
    cue.takes.push(adr::AdrTake {
        number,
        name: name.to_string(),
        clip: uid,
        aligned,
        ..Default::default()
    });
    cue.selected = number;
    cue.comp.clear();
    true
}

// ---------------------------------------------------------------------------------------------------------------
// The comp strip's geometry (`AdrWindow.cpp`, CompStrip): one lane per take over the cue.

pub const COMP_LABEL_WIDTH: i32 = 54;

/// One take's lane height (at least 12 px).
pub fn comp_lane_height(height: i32, takes: usize) -> i32 {
    // Clamp before the cast: a huge take count would wrap to 0 or negative and divide by zero.
    let takes = takes.clamp(1, i32::MAX as usize) as i32;
    (height / takes).max(12)
}

/// A cue time as an x in the strip (the label column excluded).
pub fn comp_x_of(cue_in: f64, cue_out: f64, width: i32, t: f64) -> i32 {
    if cue_out <= cue_in {
        return COMP_LABEL_WIDTH;
    }
    // In f64 and with a saturating span: width can be below the label column (or i32::MIN), and
    // the i32 arithmetic would overflow.
    let span = width.saturating_sub(COMP_LABEL_WIDTH) as f64;
    (COMP_LABEL_WIDTH as f64 + ((t - cue_in) / (cue_out - cue_in) * span).round()) as i32
}

/// An x in the strip as a cue time, kept inside the cue.
pub fn comp_seconds_at(cue_in: f64, cue_out: f64, width: i32, x: i32) -> f64 {
    if cue_out <= cue_in {
        return cue_in;
    }
    let w = width.saturating_sub(COMP_LABEL_WIDTH).max(1);
    let t = cue_in + (x as i64 - COMP_LABEL_WIDTH as i64) as f64 / w as f64 * (cue_out - cue_in);
    t.clamp(cue_in, cue_out)
}

/// A finished drag on a take's lane: the range it chose, when it is wider than 0.01 s.
pub fn comp_drag_range(from: f64, to: f64) -> Option<(f64, f64)> {
    if (to - from).abs() > 0.01 {
        Some((from.min(to), from.max(to)))
    } else {
        None
    }
}

/// A take's row label: its number, "(o)" when circled.
pub fn take_label(number: i32, circled: bool) -> String {
    if circled {
        format!("T{number} (o)")
    } else {
        format!("T{number}")
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The time texts and the take WAV (`AdrWindow.cpp`'s `tc`, `parseTc`, `clipIndexOf`, `writeWav`).

/// A song time as the project's timecode text.
pub fn timecode_text(settings: &lynx_core::song::video::VideoSettings, seconds: f64) -> String {
    lynx_core::videotime::format_seconds(videotrack::timecode_of(settings, seconds), &settings.rate)
}

/// The song time a typed timecode text means (the project's start timecode removed).
pub fn parse_timecode_text(settings: &lynx_core::song::video::VideoSettings, text: &str) -> Option<f64> {
    lynx_core::videotime::parse_seconds(text, &settings.rate).map(|t| videotrack::song_of(settings, t))
}

/// A take as a mono 24-bit PCM WAV (`writeWav`): the header, then each sample scaled to 24 bits.
pub fn wav24_from_mono(mono: &[f32], rate: f64) -> Vec<u8> {
    let rate = rate.max(1.0) as u32;
    let data_len = (mono.len() * 3) as u32;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&rate.saturating_mul(3).to_le_bytes());
    out.extend_from_slice(&3u16.to_le_bytes());
    out.extend_from_slice(&24u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for &s in mono {
        // 24-bit two's complement, the full-scale float clamped
        let v = (s.clamp(-1.0, 1.0) as f64 * 8_388_607.0).round() as i32;
        let b = (v as u32).to_le_bytes();
        out.extend_from_slice(&b[..3]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::clip::Clip;

    fn cue() -> AdrCue {
        AdrCue { id: "C1".into(), r#in: 2.0, out: 4.0, ..Default::default() }
    }

    fn song() -> Song {
        let mut s = Song::default();
        s.bpm = 120.0;
        s.adr.settings.pre_roll = 1.0;
        s.adr.settings.post_roll = 0.5;
        s
    }

    #[test]
    fn start_needs_a_cue_and_an_armed_insert() {
        let mut cycle = RecordCycle::new();
        assert_eq!(cycle.start(Mode::Record, None, &song(), true, |_| false), vec![CycleAction::Status("Add a cue first (Add cue, or Import CSV...)")]);
        assert_eq!(cycle.mode, Mode::Idle);

        // no insert to arm and none armed: the cycle stops at the status line
        let s = song();
        let out = cycle.start(Mode::Record, Some(&cue()), &s, false, |_| false);
        assert_eq!(out[0], CycleAction::CaptureRecordOptions);
        assert!(matches!(out[1], CycleAction::Status(_)));
        assert_eq!(cycle.mode, Mode::Idle);

        // arming the chosen record insert counts as an armed insert (the C++ re-reads them)
        let mut s = song();
        s.adr.settings.record_insert = 3;
        let out = cycle.start(Mode::Record, Some(&cue()), &s, false, |_| false);
        assert_eq!(out[0], CycleAction::CaptureRecordOptions);
        assert_eq!(out[1], CycleAction::ArmInsert(3, true));
        assert_eq!(cycle.mode, Mode::Record);
        assert_eq!(cycle.armed_by_us, 3);
        cycle.finish();
    }

    #[test]
    fn record_plans_the_loop_and_options() {
        let mut cycle = RecordCycle::new();
        let mut s = song();
        s.adr.settings.cycle = true;
        let out = cycle.start(Mode::Record, Some(&cue()), &s, true, |_| true);
        assert_eq!(cycle.mode, Mode::Record);
        assert!(out.contains(&CycleAction::SetRecording(true)));
        assert!(out.contains(&CycleAction::StartPlayback));
        // 2 s at 120 BPM = 4 beats = 4 * ppq ticks
        let in_ticks = (4.0 * lynx_core::song::meter::PPQ as f64) as i64;
        let out_ticks = (8.0 * lynx_core::song::meter::PPQ as f64) as i64;
        assert!(out.contains(&CycleAction::Seek(in_ticks)));
        assert!(out.contains(&CycleAction::EditLoop { start: in_ticks, end: out_ticks, mode: PlayMode::Song }));
        let overrides = out.iter().find_map(|a| match a { CycleAction::ApplyRecordOverrides(o) => Some(*o), _ => None }).unwrap();
        assert!(overrides.record_audio && overrides.loop_record && overrides.post_roll_seconds == -1.0 && !overrides.punch_loop_region);
        assert_eq!(cycle.stop_at, 4.5);
    }

    #[test]
    fn rehearse_seeks_with_preroll_and_stops_at_the_end() {
        let mut cycle = RecordCycle::new();
        let s = song();
        let out = cycle.start(Mode::Rehearse, Some(&cue()), &s, true, |_| true);
        // in - preRoll = 1 s = 2 beats
        assert!(out.contains(&CycleAction::Seek((2.0 * lynx_core::song::meter::PPQ as f64) as i64)));
        assert!(out.contains(&CycleAction::Play));
        assert!(!out.contains(&CycleAction::SetRecording(true)));
        // playing, then past the end: stop
        assert!(cycle.tick(true, 1.0).is_empty());
        assert_eq!(cycle.tick(true, 4.5), vec![CycleAction::Stop]);
        // stopped by the host: finish
        let done = cycle.tick(false, 4.5);
        assert!(done.contains(&CycleAction::UnsetMonitoring));
        assert!(!done.contains(&CycleAction::CollectTakes));
        assert_eq!(cycle.mode, Mode::Idle);
    }

    #[test]
    fn a_record_pass_restores_and_collects() {
        let mut cycle = RecordCycle::new();
        let s = song();
        cycle.start(Mode::Record, Some(&cue()), &s, true, |_| true);
        cycle.tick(true, 1.0);
        let done = cycle.tick(false, 4.0);
        assert!(done.contains(&CycleAction::SetRecording(false)));
        assert!(done.contains(&CycleAction::RestoreRecordOptions));
        assert!(done.contains(&CycleAction::RestoreLoop { start: s.loop_start, end: s.loop_end, mode: s.mode }));
        assert!(done.contains(&CycleAction::CollectTakes));
        assert_eq!(cycle.mode, Mode::Idle);
    }

    #[test]
    fn fresh_clips_are_the_new_audio_ones() {
        let mut s = song();
        s.playlist.push(Clip { kind: ClipKind::Audio, uid: 7, ..Default::default() });
        s.playlist.push(Clip { kind: ClipKind::Pattern, uid: 9, ..Default::default() });
        let mut cycle = RecordCycle::new();
        cycle.start(Mode::Record, Some(&cue()), &s, true, |_| true);
        let mut playlist: Vec<Clip> = s.playlist.iter().cloned().collect();
        playlist.push(Clip { kind: ClipKind::Audio, uid: 10, ..Default::default() }); // new
        playlist.push(Clip { kind: ClipKind::Audio, uid: 0, ..Default::default() }); // new, uid 0
        playlist.push(Clip { kind: ClipKind::Audio, uid: 7, ..Default::default() }); // the old one again
        assert_eq!(cycle.fresh_clips(&playlist), vec![2, 3]);
        assert_eq!(cycle.cue_id(), "C1");
    }

    #[derive(Default)]
    struct FakeTransport {
        log: Vec<String>,
    }

    impl TransportHost for FakeTransport {
        fn stop(&mut self) {
            self.log.push("stop".into());
        }
        fn status(&mut self, message: &str) {
            self.log.push(format!("status:{message}"));
        }
        fn capture_record_options(&mut self) {
            self.log.push("capture".into());
        }
        fn arm_insert(&mut self, insert: i32, armed: bool) {
            self.log.push(format!("arm:{insert}:{armed}"));
        }
        fn apply_record_overrides(&mut self, o: RecordOverrides) {
            self.log.push(format!("options:audio={},loop={},punch={}", o.record_audio, o.loop_record, o.punch_loop_region));
        }
        fn set_recording(&mut self, on: bool) {
            self.log.push(format!("recording:{on}"));
        }
        fn seek(&mut self, ticks: i64) {
            self.log.push(format!("seek:{ticks}"));
        }
        fn start_playback(&mut self) {
            self.log.push("start_playback".into());
        }
        fn play(&mut self) {
            self.log.push("play".into());
        }
        fn set_song_mode(&mut self, mode: PlayMode) {
            self.log.push(format!("mode:{mode:?}"));
        }
        fn edit_loop(&mut self, start: i64, end: i64, mode: PlayMode) {
            self.log.push(format!("loop:{start}:{end}:{mode:?}"));
        }
        fn set_monitoring(&mut self, mode: Mode) {
            self.log.push(format!("monitor:{mode:?}"));
        }
        fn unset_monitoring(&mut self) {
            self.log.push("unmonitor".into());
        }
        fn restore_record_options(&mut self) {
            self.log.push("restore_options".into());
        }
        fn restore_loop(&mut self, start: i64, end: i64, mode: PlayMode) {
            self.log.push(format!("restore_loop:{start}:{end}:{mode:?}"));
        }
        fn collect_takes(&mut self) {
            self.log.push("collect".into());
        }
    }

    #[test]
    fn the_plan_runs_on_a_transport_host() {
        let mut cycle = RecordCycle::new();
        let s = song();
        let mut host = FakeTransport::default();
        perform(&cycle.start(Mode::Record, Some(&cue()), &s, true, |_| true), &mut host);
        assert_eq!(host.log[0], "capture");
        assert!(host.log.contains(&"monitor:Record".to_string()));
        assert!(host.log.contains(&"recording:true".to_string()));
        assert!(host.log.iter().any(|l| l.starts_with("options:audio=true")));
        assert!(host.log.iter().any(|l| l.starts_with("seek:")));
        assert!(host.log.contains(&"start_playback".to_string()));
        cycle.tick(true, 1.0);
        let done = cycle.tick(false, 4.0);
        perform(&done, &mut host);
        assert!(host.log.contains(&"recording:false".to_string()));
        assert!(host.log.contains(&"restore_options".to_string()));
        assert!(host.log.contains(&"unmonitor".to_string()));
        assert!(host.log.contains(&"collect".to_string()));
        assert!(host.log.last().unwrap() == "collect");
    }

    struct FakeEngine {
        song: Song,
        options: RecordOptions,
        armed: BTreeSet<i32>,
        recording: bool,
        log: Vec<String>,
    }

    impl EngineHost for FakeEngine {
        fn song(&self) -> &Song {
            &self.song
        }
        fn edit_song(&mut self, edit: &mut dyn FnMut(&mut Song)) {
            edit(&mut self.song);
        }
        fn stop(&mut self) {
            self.log.push("stop".into());
        }
        fn play(&mut self) {
            self.log.push("play".into());
        }
        fn start_playback(&mut self) {
            self.log.push("start_playback".into());
        }
        fn seek(&mut self, ticks: f64) {
            self.log.push(format!("seek:{ticks}"));
        }
        fn set_recording(&mut self, on: bool) {
            self.recording = on;
        }
        fn record_options(&self) -> RecordOptions {
            self.options
        }
        fn set_record_options(&mut self, options: RecordOptions) {
            self.options = options;
        }
        fn is_insert_armed(&self, insert: i32) -> bool {
            self.armed.contains(&insert)
        }
        fn set_insert_armed(&mut self, insert: i32, armed: bool) {
            if armed {
                self.armed.insert(insert);
            } else {
                self.armed.remove(&insert);
            }
        }
        fn status(&mut self, message: &str) {
            self.log.push(format!("status:{message}"));
        }
    }

    #[test]
    fn a_record_pass_on_an_engine_restores_options_monitoring_and_loop() {
        use lynx_core::song::mixer::MixerTrack;

        let mut s = song();
        s.loop_start = 111;
        s.loop_end = 222;
        s.mode = PlayMode::Pattern;
        s.adr.settings.guide_insert = 1;
        s.adr.settings.headphone_output = 2;
        s.adr.settings.record_insert = 3;
        s.adr.cues.push(cue());
        // master + guide + headphone target + record insert
        for _ in 0..4 {
            s.mixer.push(MixerTrack::default());
        }
        let guide_before = s.mixer[1].clone();
        let saved_loop = (s.loop_start, s.loop_end);
        let mut engine = FakeEngine {
            song: s,
            options: RecordOptions { count_in_bars: 2, ..Default::default() },
            armed: BTreeSet::new(),
            recording: false,
            log: Vec::new(),
        };
        let original_options = engine.options;

        let mut cycle = RecordCycle::new();
        let c = cue();
        let mut state = EngineCycle::new(Some("beep.wav".into()));
        let start = cycle.start(
            Mode::Record,
            Some(&c),
            engine.song(),
            false,
            |i| engine.is_insert_armed(i),
        );
        perform_engine(&start, &mut engine, &cycle, &c, &mut state);

        assert!(engine.recording);
        assert!(engine.armed.contains(&3));
        assert!(engine.options.record_audio && !engine.options.record_notes && !engine.options.ask_what_to_record);
        assert_eq!(engine.options.count_in_bars, 0); // the cycle's override, not the saved 2
        assert_eq!(engine.song().mode, PlayMode::Song);
        assert_eq!((engine.song().loop_start, engine.song().loop_end), (4 * lynx_core::song::meter::PPQ as i64, 8 * lynx_core::song::meter::PPQ as i64));
        assert!(engine.log.iter().any(|l| l.starts_with("seek:")));
        assert!(engine.log.contains(&"start_playback".to_string()));
        // monitoring: guide to the headphones only, beeps on their own channel
        let guide = &engine.song().mixer[1];
        assert!(!guide.to_master && guide.sends.is_empty() && guide.output_channel == 2);
        let beep_ch = engine.song().channels.iter().position(|ch| ch.name == "ADR beeps").expect("beep channel");
        assert!(engine.song().playlist.iter().any(|cl| cl.channel == beep_ch as i32 && cl.kind == ClipKind::Audio));
        let beep_uids: Vec<u64> = engine.song().playlist.iter().filter(|cl| cl.channel == beep_ch as i32).map(|cl| cl.uid).collect();
        assert!(!beep_uids.is_empty());

        // the pass records one take (a fresh audio clip, uid still 0, on its own channel)
        engine.song.channels.push(lynx_core::song::ChannelDef::default());
        let take_ch = engine.song.channels.size() as i32 - 1;
        engine.song.playlist.push(Clip { kind: ClipKind::Audio, channel: take_ch, start: 100, length: 50, ..Default::default() });
        cycle.tick(true, 3.0);
        let done = cycle.tick(false, 4.0);
        perform_engine(&done, &mut engine, &cycle, &c, &mut state);

        assert!(!engine.recording);
        assert_eq!(engine.options, original_options); // restored, count-in included
        assert!(!engine.armed.contains(&3));
        assert_eq!((engine.song().loop_start, engine.song().loop_end), saved_loop);
        assert_eq!(engine.song().mode, PlayMode::Pattern);
        assert_eq!(engine.song().mixer[1], guide_before); // guide restored
        assert!(engine.song().channels.iter().all(|ch| ch.name != "ADR beeps")); // beep channel gone
        assert!(engine.song().playlist.iter().all(|cl| !beep_uids.contains(&cl.uid))); // beep clips gone
        // the take: collected on the cue, playing, channel renamed, status reported
        let cue = &engine.song().adr.cues[0];
        assert_eq!(cue.takes.len(), 1);
        assert_eq!(cue.selected, cue.takes[0].number);
        assert_eq!(cue.status, lynx_core::adr::Status::Recorded);
        let take_clip = engine.song().playlist.iter().find(|cl| cl.uid == cue.takes[0].clip).expect("take clip");
        assert!(!take_clip.muted);
        assert_eq!(engine.song().channels[0].name, cue.takes[0].name);
        assert!(engine.log.contains(&"status:1 new takes".to_string()));
        assert_eq!(cycle.mode, Mode::Idle);
    }

    #[test]
    fn playback_monitoring_mutes_the_guide_and_no_beeps_play() {
        use lynx_core::song::mixer::MixerTrack;

        let mut s = song();
        s.adr.settings.guide_insert = 1;
        s.adr.settings.headphone_output = 2;
        s.adr.cues.push(cue());
        for _ in 0..3 {
            s.mixer.push(MixerTrack::default());
        }
        let mut engine = FakeEngine { song: s, options: RecordOptions::default(), armed: BTreeSet::new(), recording: false, log: Vec::new() };
        let mut cycle = RecordCycle::new();
        let c = cue();
        let mut state = EngineCycle::new(Some("beep.wav".into()));
        let start = cycle.start(Mode::Playback, Some(&c), engine.song(), false, |_| false);
        perform_engine(&start, &mut engine, &cycle, &c, &mut state);
        assert!(engine.song().mixer[1].muted);
        assert!(engine.song().channels.is_empty());
        assert!(engine.log.contains(&"play".to_string()));
        let done = cycle.finish();
        perform_engine(&done, &mut engine, &cycle, &c, &mut state);
        assert!(!engine.song().mixer[1].muted);
    }

    #[test]
    fn apply_comp_slices_takes_onto_first_track_and_replaces_old_comp() {
        let mut s = song();
        let mut c = cue();
        c.takes = vec![
            adr::AdrTake { number: 1, name: "T1".into(), clip: 10, ..Default::default() },
            adr::AdrTake { number: 2, name: "T2".into(), clip: 20, ..Default::default() },
        ];
        c.comp = vec![
            adr::AdrCompPart { from: 2.0, to: 3.0, take: 1 },
            adr::AdrCompPart { from: 3.0, to: 4.0, take: 2 },
        ];
        s.adr.cues.push(c);
        s.playlist.push(Clip { kind: ClipKind::Audio, track: 3, start: ticks_at(&s, 2.0), length: ticks_at(&s, 2.0), offset: 50, uid: 10, ..Default::default() });
        s.playlist.push(Clip { kind: ClipKind::Audio, track: 5, start: ticks_at(&s, 2.0), length: ticks_at(&s, 2.0), offset: 100, uid: 20, ..Default::default() });

        assert_eq!(apply_comp(&mut s, "C1"), 2);
        assert!(s.playlist[0].muted && s.playlist[1].muted);
        assert_eq!(s.adr.cues[0].comp_clips.len(), 2);
        let p1 = s.playlist.iter().find(|cl| cl.uid == s.adr.cues[0].comp_clips[0]).unwrap();
        let p2 = s.playlist.iter().find(|cl| cl.uid == s.adr.cues[0].comp_clips[1]).unwrap();
        assert_eq!(p1.track, 3);
        assert_eq!(p2.track, 3);
        assert!(!p1.muted && !p2.muted);
        assert_eq!(p1.start, ticks_at(&s, 2.0));
        assert_eq!(p1.offset, 50);
        assert_eq!(p2.start, ticks_at(&s, 3.0));
        assert_eq!(p2.offset, 100 + ticks_at(&s, 3.0) - ticks_at(&s, 2.0));
        assert!(p1.fade_in > 0 && p1.fade_in == p1.fade_out);

        // re-applying replaces the old comp clips rather than duplicating them
        let old_uids = s.adr.cues[0].comp_clips.clone();
        assert_eq!(apply_comp(&mut s, "C1"), 2);
        for uid in old_uids {
            assert!(s.playlist.iter().all(|cl| cl.uid != uid));
        }
        assert_eq!(s.playlist.size(), 4);
    }

    #[test]
    fn find_guide_and_clip_audio_extracts_mono_window() {
        let mut s = song();
        s.adr.settings.guide_insert = 2;
        let mut ch0 = ChannelDef::default();
        ch0.mixer_track = 1;
        let mut ch1 = ChannelDef::default();
        ch1.mixer_track = 2;
        s.channels.push(ch0);
        s.channels.push(ch1);
        // wrong insert
        s.playlist.push(Clip { kind: ClipKind::Audio, channel: 0, start: ticks_at(&s, 2.0), length: ticks_at(&s, 2.0), ..Default::default() });
        // non-overlapping
        s.playlist.push(Clip { kind: ClipKind::Audio, channel: 1, start: ticks_at(&s, 5.0), length: ticks_at(&s, 1.0), ..Default::default() });
        // overlapping on guide_insert
        s.playlist.push(Clip { kind: ClipKind::Audio, channel: 1, start: ticks_at(&s, 1.5), length: ticks_at(&s, 3.0), ..Default::default() });
        assert_eq!(find_guide_clip(&s, &cue()), Some(2));

        let left = vec![0.2, 0.4, 0.6, 0.8];
        let right = vec![0.4, 0.6, 0.8, 1.0];
        let clip = Clip { kind: ClipKind::Audio, start: ticks_at(&s, 1.0), length: ticks_at(&s, 2.0), ..Default::default() };
        let mono = clip_audio(&s, &clip, &left, &right, 2.0, 0.5, 3.5);
        assert_eq!(mono.len(), 6);
        assert_eq!(mono[0], 0.0); // before clip start
        assert!((mono[1] - 0.3).abs() < 1e-6);
        assert!((mono[4] - 0.9).abs() < 1e-6);
        assert_eq!(mono[5], 0.0); // past sample end
    }

    #[test]
    fn resample_align_and_add_take_clip() {
        let r = resample(&[0.0, 1.0, 2.0, 3.0], 4.0, 2.0);
        assert_eq!(r, vec![0.0, 2.0]);
        assert_eq!(resample(&[1.0, 2.0], 16000.0, 16000.0), vec![1.0, 2.0]);

        let rate = 48000.0;
        let len = (1.5 * rate) as usize;
        let mut guide = vec![0.0f32; len];
        let mut take = vec![0.0f32; len];
        for i in 0..(0.4 * rate) as usize {
            let s = (2.0 * std::f32::consts::PI * 300.0 * i as f32 / rate as f32).sin();
            guide[(0.3 * rate) as usize + i] = s;
            take[(0.6 * rate) as usize + i] = s;
        }
        let warped = align_take_audio(&guide, rate, &take, rate, 1.5).expect("warped");
        assert_eq!(warped.len(), len);

        let mut s = song();
        s.adr.cues.push(cue());
        let mut like = ChannelDef::default();
        like.mixer_track = 4;
        s.channels.push(like);
        assert!(add_take_clip(&mut s, "C1", "aligned.wav", 1.5, 4.5, "C1-T1-aligned", 2, 0, true));
        assert_eq!(s.channels.size(), 2);
        assert_eq!(s.channels[1].instrument, InstrumentKind::AudioClip);
        assert_eq!(s.channels[1].sampler.declick_mode, 1);
        assert_eq!(s.channels[1].mixer_track, 4);
        assert_eq!(s.adr.cues[0].takes.len(), 1);
        assert!(s.adr.cues[0].takes[0].aligned);
        assert_eq!(s.adr.cues[0].selected, s.adr.cues[0].takes[0].number);
    }

    #[test]
    fn comp_strip_geometry_and_labels() {
        assert_eq!(comp_lane_height(100, 3), 33);
        assert_eq!(comp_lane_height(100, 7), 14);
        assert_eq!(comp_lane_height(100, 0), 100);
        assert_eq!(comp_lane_height(13, 1), 13);
        assert_eq!(comp_lane_height(13, 2), 12);
        assert_eq!(comp_lane_height(10, 3), 12); // the 12 px floor
        assert_eq!(comp_lane_height(0, 3), 12);
        // 2..4 s over a 254 px strip: the label column is 54, the rest 200 px
        assert_eq!(comp_x_of(2.0, 4.0, 254, 2.0), 54);
        assert_eq!(comp_x_of(2.0, 4.0, 254, 2.5), 104);
        assert_eq!(comp_x_of(2.0, 4.0, 254, 3.0), 154);
        assert_eq!(comp_x_of(2.0, 4.0, 254, 3.5), 204);
        assert_eq!(comp_x_of(2.0, 4.0, 254, 4.0), 254);
        assert_eq!(comp_x_of(2.0, 4.0, 254, 1.9), 44); // not clamped, as the C++ (only paint clamps)
        assert_eq!(comp_x_of(2.0, 4.0, 254, 4.1), 264);
        assert_eq!(comp_seconds_at(2.0, 4.0, 254, 54), 2.0);
        assert_eq!(comp_seconds_at(2.0, 4.0, 254, 104), 2.5);
        assert_eq!(comp_seconds_at(2.0, 4.0, 254, 154), 3.0);
        assert_eq!(comp_seconds_at(2.0, 4.0, 254, 254), 4.0);
        assert_eq!(comp_seconds_at(2.0, 4.0, 254, 0), 2.0); // kept inside the cue
        assert_eq!(comp_seconds_at(2.0, 4.0, 254, 53), 2.0);
        assert_eq!(comp_seconds_at(2.0, 4.0, 254, 999), 4.0);
        // a degenerate cue does not divide by zero
        assert_eq!(comp_x_of(2.0, 2.0, 254, 3.0), 54);
        assert_eq!(comp_seconds_at(2.0, 2.0, 254, 100), 2.0);
        assert_eq!(comp_drag_range(3.0, 2.0), Some((2.0, 3.0)));
        assert_eq!(comp_drag_range(2.0, 2.01), None);
        assert_eq!(comp_drag_range(5.0, 5.005), None);
        assert_eq!(comp_drag_range(5.0, 5.02), Some((5.0, 5.02)));
        assert_eq!(take_label(3, false), "T3");
        assert_eq!(take_label(3, true), "T3 (o)");
        assert_eq!(take_label(0, false), "T0");
        assert_eq!(take_label(12, true), "T12 (o)");

        // extreme sizes: no overflow, no division by zero
        assert_eq!(comp_lane_height(100, 1usize << 32), 12);
        assert_eq!(comp_lane_height(100, usize::MAX), 12);
        assert_eq!(comp_lane_height(i32::MIN, 1), 12);
        assert_eq!(comp_lane_height(i32::MAX, 1), i32::MAX);
        assert_eq!(comp_x_of(2.0, 4.0, 0, 3.0), 27); // a width under the label column
        assert_eq!(comp_x_of(2.0, 4.0, i32::MIN, 3.0), -1_073_741_770);
        assert_eq!(comp_seconds_at(2.0, 4.0, i32::MIN, 100), 4.0);
        assert_eq!(comp_seconds_at(2.0, 4.0, 0, 100), 4.0);
        assert_eq!(comp_seconds_at(2.0, 4.0, 254, i32::MIN), 2.0); // kept inside the cue
    }

    #[test]
    fn timecode_texts_and_clip_lookup() {
        let settings = lynx_core::song::video::VideoSettings::default(); // 25 fps
        assert_eq!(timecode_text(&settings, 0.0), "00:00:00:00");
        assert_eq!(timecode_text(&settings, 1.0), "00:00:01:00");
        assert_eq!(timecode_text(&settings, 0.04), "00:00:00:01");
        let t = parse_timecode_text(&settings, "00:00:02:00").unwrap();
        assert!((t - 2.0).abs() < 1e-9);
        assert!((parse_timecode_text(&settings, "00:00:00:01").unwrap() - 0.04).abs() < 1e-9);
        assert_eq!(parse_timecode_text(&settings, "not a time"), None);
        assert_eq!(parse_timecode_text(&settings, ""), None);
        assert_eq!(parse_timecode_text(&settings, "00:00:00:25"), None); // 25 fps has frames 0..24
        let mut s = settings.clone();
        s.start_timecode = 3600.0; // the start timecode is removed on the way back
        assert!((parse_timecode_text(&s, &timecode_text(&s, 5.0)).unwrap() - 5.0).abs() < 1e-9);

        let mut a = Clip::default();
        a.uid = 7;
        let mut b = Clip::default();
        b.uid = 9;
        let mut s = Song::default();
        s.playlist.push(a);
        s.playlist.push(b);
        assert_eq!(clip_index_of(&s, 9), Some(1));
        assert_eq!(clip_index_of(&s, 8), None);
        assert_eq!(clip_index_of(&s, 0), None); // 0 is no clip, even with a default-uid clip
    }

    #[test]
    fn take_wav_is_mono_24_bit() {
        let wav = wav24_from_mono(&[0.0, 0.5, -0.5, 2.0], 48000.0);
        assert_eq!(wav.len(), 44 + 4 * 3);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(u32::from_le_bytes([wav[4], wav[5], wav[6], wav[7]]), 36 + 12);
        assert_eq!(&wav[8..16], b"WAVEfmt ");
        assert_eq!(u32::from_le_bytes([wav[16], wav[17], wav[18], wav[19]]), 16);
        assert_eq!(u16::from_le_bytes([wav[20], wav[21]]), 1); // mono
        assert_eq!(u32::from_le_bytes([wav[24], wav[25], wav[26], wav[27]]), 48000);
        assert_eq!(u32::from_le_bytes([wav[28], wav[29], wav[30], wav[31]]), 48000 * 3); // byte rate
        assert_eq!(u16::from_le_bytes([wav[32], wav[33]]), 3); // block align
        assert_eq!(u16::from_le_bytes([wav[34], wav[35]]), 24);
        assert_eq!(&wav[36..40], b"data");
        assert_eq!(u32::from_le_bytes([wav[40], wav[41], wav[42], wav[43]]), 12);
        let sample = |i: usize| {
            let b = &wav[44 + i * 3..47 + i * 3];
            let v = (b[0] as i32) | ((b[1] as i32) << 8) | ((b[2] as i32) << 16);
            if v & 0x80_0000 != 0 { v - (1 << 24) } else { v }
        };
        assert_eq!(sample(0), 0);
        assert_eq!(sample(1), 4_194_304); // 0.5 of full scale
        assert_eq!(sample(2), -4_194_304);
        assert_eq!(sample(3), 8_388_607); // clipped
        // rounded, and clamped at both ends
        let round = wav24_from_mono(&[0.25, -0.25, 1.0, -1.0, -2.0], 48000.0);
        let s = |i: usize| {
            let b = &round[44 + i * 3..47 + i * 3];
            let v = (b[0] as i32) | ((b[1] as i32) << 8) | ((b[2] as i32) << 16);
            if v & 0x80_0000 != 0 { v - (1 << 24) } else { v }
        };
        assert_eq!(s(0), 2_097_152);
        assert_eq!(s(1), -2_097_152);
        assert_eq!(s(2), 8_388_607);
        assert_eq!(s(3), -8_388_607);
        assert_eq!(s(4), -8_388_607);
        // no samples: the 44-byte header alone; a zero rate becomes 1 Hz
        let empty = wav24_from_mono(&[], 48000.0);
        assert_eq!(empty.len(), 44);
        assert_eq!(u32::from_le_bytes([empty[40], empty[41], empty[42], empty[43]]), 0);
        let one = wav24_from_mono(&[0.0], 0.0);
        assert_eq!(u16::from_le_bytes([one[24], one[25]]), 1);
        assert_eq!(u32::from_le_bytes([one[28], one[29], one[30], one[31]]), 3);
        // an odd sample count: 3 bytes each, block align 3, no padding
        let odd = wav24_from_mono(&[0.1, -0.1, 0.2], 44100.0);
        assert_eq!(odd.len(), 44 + 9);
        assert_eq!(u32::from_le_bytes([odd[40], odd[41], odd[42], odd[43]]), 9);
        assert_eq!(u16::from_le_bytes([odd[32], odd[33]]), 3);
        assert_eq!(u32::from_le_bytes([odd[28], odd[29], odd[30], odd[31]]), 44100 * 3);
        // extreme and non-finite rates saturate instead of overflowing
        let huge = wav24_from_mono(&[0.0], f64::MAX);
        assert_eq!(u32::from_le_bytes([huge[24], huge[25], huge[26], huge[27]]), u32::MAX);
        assert_eq!(u32::from_le_bytes([huge[28], huge[29], huge[30], huge[31]]), u32::MAX);
        let nan = wav24_from_mono(&[0.0], f64::NAN);
        assert_eq!(u32::from_le_bytes([nan[24], nan[25], nan[26], nan[27]]), 1);
    }

    #[test]
    fn timecode_text_and_parse_round_trip() {
        use crate::test_util::Rng;
        use lynx_core::videotime::{frame_at, frame_start, rate_at, RATE_COUNT};

        let mut rng = Rng::new(0x5eed_1234);
        for ri in 0..RATE_COUNT as i32 {
            let rate = rate_at(ri);
            let mut settings = lynx_core::song::video::VideoSettings::default();
            settings.rate = rate;
            let max_frame = (rate.fps() * 3600.0 * 4.0) as u64; // up to four hours
            // a frame time formats and parses back to exactly the same frame
            for _ in 0..200 {
                let f = rng.below(max_frame) as i64;
                let sec = frame_start(f, &rate);
                let text = timecode_text(&settings, sec);
                let back = parse_timecode_text(&settings, &text).unwrap_or_else(|| panic!("rate {ri} frame {f}: {text:?}"));
                assert_eq!(frame_at(back, &rate), f, "rate {ri} frame {f} text {text:?}");
                assert_eq!(back, sec, "rate {ri} frame {f} text {text:?}");
                assert_eq!(timecode_text(&settings, back), text);
            }
            // any time parses back inside the frame that holds it, and re-formats the same
            for _ in 0..200 {
                let sec = rng.f64_in(0.0, 4.0 * 3600.0);
                let text = timecode_text(&settings, sec);
                let back = parse_timecode_text(&settings, &text).unwrap_or_else(|| panic!("rate {ri}: {text:?}"));
                assert_eq!(frame_at(back, &rate), frame_at(sec, &rate), "rate {ri} {sec}");
                assert_eq!(timecode_text(&settings, back), text);
            }
            // negative times too (the text carries the sign)
            for _ in 0..100 {
                let sec = -rng.f64_in(0.0, 3600.0);
                let text = timecode_text(&settings, sec);
                let back = parse_timecode_text(&settings, &text).unwrap_or_else(|| panic!("rate {ri}: {text:?}"));
                assert_eq!(frame_at(back, &rate), frame_at(sec, &rate), "rate {ri} {sec}");
            }
            // a start timecode shifts by whole frames, and the text still round-trips
            settings.start_timecode = frame_start(rng.below(max_frame) as i64, &rate);
            for _ in 0..100 {
                let sec = frame_start(rng.below(max_frame) as i64, &rate);
                let text = timecode_text(&settings, sec);
                let back = parse_timecode_text(&settings, &text).unwrap();
                assert!((back - sec).abs() <= 1.0 / rate.fps() + 1e-9, "rate {ri} {sec} -> {back}");
                assert_eq!(timecode_text(&settings, back), text);
            }
        }
    }

    #[test]
    fn comp_strip_geometry_is_consistent() {
        use crate::test_util::Rng;

        let mut rng = Rng::new(0xc0ff_ee42);
        for _ in 0..500 {
            let width = rng.below(2001) as i32;
            let cue_in = rng.f64_in(-100.0, 100.0);
            let cue_out = cue_in + rng.f64_in(0.001, 50.0);
            let t = rng.f64_in(cue_in, cue_out);
            let x = comp_x_of(cue_in, cue_out, width, t);
            // x grows with the time (a width under the label column has a negative span in the
            // C++ too, so monotonicity only holds from the label width up)
            let later = t + (cue_out - t) * rng.f64_in(0.0, 1.0);
            if width >= COMP_LABEL_WIDTH {
                assert!(comp_x_of(cue_in, cue_out, width, later) >= x);
            }
            // a time read off the strip always stays inside the cue
            let s = comp_seconds_at(cue_in, cue_out, width, x);
            assert!(s >= cue_in && s <= cue_out, "{cue_in} {cue_out} {width} {x} {s}");
            // and time grows with x
            let x2 = rng.below(width.max(1) as u64) as i32;
            let (a, b) = (x.min(x2), x.max(x2));
            assert!(comp_seconds_at(cue_in, cue_out, width, a) <= comp_seconds_at(cue_in, cue_out, width, b));
            if width > COMP_LABEL_WIDTH {
                // the two conversions invert each other within their rounding
                let per_px = (cue_out - cue_in) / (width - COMP_LABEL_WIDTH) as f64;
                assert!((s - t).abs() <= per_px * 0.5 + 1e-9);
                assert!((comp_x_of(cue_in, cue_out, width, s) - x).abs() <= 1);
                // the ends map to the ends
                assert_eq!(comp_x_of(cue_in, cue_out, width, cue_in), COMP_LABEL_WIDTH);
                assert_eq!(comp_x_of(cue_in, cue_out, width, cue_out), width);
                assert_eq!(comp_seconds_at(cue_in, cue_out, width, COMP_LABEL_WIDTH), cue_in);
                assert_eq!(comp_seconds_at(cue_in, cue_out, width, width), cue_out);
            }
        }
        // a lane never drops below 12 px, never shrinks as takes are added, and is the floor of
        // the height split when that is above the floor
        let mut last = i32::MAX;
        for takes in 0..64usize {
            let h = comp_lane_height(1000, takes);
            assert!(h >= 12);
            assert!(h <= last);
            last = h;
            assert_eq!(h, (1000 / takes.max(1) as i32).max(12));
        }
        for _ in 0..200 {
            let height = rng.below(4000) as i32;
            let takes = rng.usize_below(40);
            let h = comp_lane_height(height, takes);
            assert_eq!(h, (height / takes.max(1) as i32).max(12));
            assert!(h >= 12);
        }
    }
}

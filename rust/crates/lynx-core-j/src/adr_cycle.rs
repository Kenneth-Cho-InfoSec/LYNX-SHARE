//! The ADR record / rehearse / playback cycle. Port of the state machine of `src/ui/AdrWindow.cpp`
//! without `AudioEngine`: the C++ calls the engine directly, here the transitions are planned as
//! [`CycleAction`]s the host performs.
//!
//! Host boundary: the engine transport and recording, the mixer insert arming, the song edits
//! (loop / mode / monitoring) and the take collection. The pure parts kept here are the cycle's
//! state, the record option overrides, the planned edits and which clips a pass added.

use std::collections::BTreeSet;

use lynx_core::adr::{self, AdrCue, AdrSettings, AdrTake};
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

/// Whether the strip shows its placeholder text (`CompStrip::paint`): no cue, no takes, or an
/// empty cue span.
pub fn comp_placeholder(cue: Option<&AdrCue>) -> bool {
    match cue {
        None => true,
        Some(c) => c.takes.is_empty() || c.out <= c.r#in,
    }
}

/// A finished comp drag (`CompStrip::mouseUp`'s `onRange`): the chosen range and the lane
/// take's number.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CompRange {
    pub from: f64,
    pub to: f64,
    pub take: i32,
}

/// The comp strip's drag state (`CompStrip::mouseDown` / `mouseDrag` / `mouseUp`): a press
/// right of the label column on a cue with takes starts the drag on that lane; releasing
/// reports the chosen range (wider than 0.01 s) for that lane's take. Repaints are the host's.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CompDrag {
    dragging: bool,
    lane: usize,
    from: f64,
    to: f64,
}

impl CompDrag {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_dragging(&self) -> bool {
        self.dragging
    }

    pub fn lane(&self) -> usize {
        self.lane
    }

    pub fn from(&self) -> f64 {
        self.from
    }

    pub fn to(&self) -> f64 {
        self.to
    }

    /// `mouseDown`: starts the drag (true) unless there is no cue, no takes, or the press is
    /// in the label column. The lane is the press's row clamped into the takes.
    pub fn mouse_down(&mut self, cue: Option<&AdrCue>, x: i32, y: i32, height: i32, width: i32) -> bool {
        let Some(cue) = cue else {
            return false;
        };
        if cue.takes.is_empty() || x < COMP_LABEL_WIDTH {
            return false;
        }
        let lh = comp_lane_height(height, cue.takes.len());
        self.lane = (y / lh).clamp(0, cue.takes.len() as i32 - 1) as usize;
        self.from = comp_seconds_at(cue.r#in, cue.out, width, x);
        self.to = self.from;
        self.dragging = true;
        true
    }

    /// `mouseDrag`: moves the drag's end (true when dragging on a cue).
    pub fn mouse_drag(&mut self, cue: Option<&AdrCue>, x: i32, width: i32) -> bool {
        let Some(cue) = cue else {
            return false;
        };
        if !self.dragging {
            return false;
        }
        self.to = comp_seconds_at(cue.r#in, cue.out, width, x);
        true
    }

    /// `mouseUp`: ends the drag, reporting the chosen range when the drag was wider than
    /// 0.01 s, the lane still names a take, and a range callback exists.
    pub fn mouse_up(&mut self, cue: Option<&AdrCue>, has_on_range: bool) -> Option<CompRange> {
        let range = match (self.dragging, cue) {
            (true, Some(cue)) if has_on_range && self.lane < cue.takes.len() => {
                comp_drag_range(self.from, self.to).map(|(from, to)| CompRange { from, to, take: cue.takes[self.lane].number })
            }
            _ => None,
        };
        self.dragging = false;
        range
    }

    /// The drag selection's rectangle (`CompStrip::paint`): x, y, width, height while dragging
    /// on that cue.
    pub fn drag_rect(&self, cue: &AdrCue, height: i32, width: i32) -> Option<(i32, i32, i32, i32)> {
        if !self.dragging || cue.takes.is_empty() {
            return None;
        }
        let lh = comp_lane_height(height, cue.takes.len());
        let (a, b) = (self.from.min(self.to), self.from.max(self.to));
        let x0 = comp_x_of(cue.r#in, cue.out, width, a);
        let w = (comp_x_of(cue.r#in, cue.out, width, b) - x0).max(1);
        Some((x0, self.lane as i32 * lh, w, lh))
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The panel's model edits and paint decisions (`AdrPanel::editCue` / `editTake` / `renameTake`,
// the takes list's paint, the comp strip's lanes and the refresh getters).

/// `editCue`'s suppression: the current cue with `change` applied, or `None` when there is no
/// current cue or the change leaves it equal (the C++ then pushes no undo entry).
pub fn edit_cue(cue: Option<&AdrCue>, change: impl FnOnce(&mut AdrCue)) -> Option<AdrCue> {
    let original = cue?;
    let mut copy = original.clone();
    change(&mut copy);
    if &copy == original {
        None
    } else {
        Some(copy)
    }
}

/// `editTake`: `change` applied to every take whose number is `selected`, suppressed like
/// `editCue` (a selected number of 0 matches no take, as in the C++).
pub fn edit_take(cue: Option<&AdrCue>, selected: i32, mut change: impl FnMut(&mut AdrTake)) -> Option<AdrCue> {
    edit_cue(cue, |c| {
        for t in &mut c.takes {
            if t.number == selected {
                change(t);
            }
        }
    })
}

/// `editSettings`' suppression: the settings with `change` applied, or `None` when the change
/// leaves them equal (the C++ then pushes no undo entry).
pub fn edit_settings(settings: &AdrSettings, change: impl FnOnce(&mut AdrSettings)) -> Option<AdrSettings> {
    let mut copy = settings.clone();
    change(&mut copy);
    if &copy == settings {
        None
    } else {
        Some(copy)
    }
}

/// `renameTake`'s dialog request: the selected take to rename and its current name. `None`
/// without a current cue or a positive selected take number.
#[derive(Clone, Debug, PartialEq)]
pub struct TakeRename {
    pub number: i32,
    pub clip: u64,
    pub initial: String,
}

pub fn take_rename(cue: Option<&AdrCue>, selected: i32) -> Option<TakeRename> {
    if selected <= 0 {
        return None;
    }
    let cue = cue?;
    let t = cue.takes.iter().find(|t| t.number == selected)?;
    Some(TakeRename { number: t.number, clip: t.clip, initial: t.name.clone() })
}

/// `renameTake`'s accept: the trimmed name (empty: no edit) written to the takes with `number`
/// and to the channel of the take's clip.
pub fn rename_take(song: &mut Song, number: i32, clip: u64, text: &str) {
    let name = text.trim();
    if name.is_empty() {
        return;
    }
    if let Some(cue_idx) = current_cue_index(song.adr.current, song.adr.cues.len()) {
        for t in &mut song.adr.cues[cue_idx].takes {
            if t.number == number {
                t.name = name.to_string();
            }
        }
    }
    if let Some(i) = clip_index_of(song, clip) {
        let channel = song.playlist[i].channel;
        if channel >= 0 && (channel as usize) < song.channels.size() {
            song.channels[channel as usize].name = name.to_string();
        }
    }
}

/// A takes-list row's background (`TakesModel::paintListBoxItem`'s colour choice).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TakeRowBackground {
    Selected,
    Even,
    Odd,
}

/// A takes-list row's paint decisions: the row background, the play dot, the text and stars.
#[derive(Clone, Debug, PartialEq)]
pub struct TakeRowPaint {
    pub background: TakeRowBackground,
    /// The take plays the cue: the LED dot is on.
    pub plays: bool,
    /// The take's name, "(o) " prefixed when circled.
    pub text: String,
    /// The rating stars drawn.
    pub stars: usize,
}

pub fn take_row_paint(cue: Option<&AdrCue>, row: i32, selected: bool) -> Option<TakeRowPaint> {
    let cue = cue?;
    if row < 0 || row as usize >= cue.takes.len() {
        return None;
    }
    let t = &cue.takes[row as usize];
    Some(TakeRowPaint {
        background: if selected {
            TakeRowBackground::Selected
        } else if row % 2 == 0 {
            TakeRowBackground::Even
        } else {
            TakeRowBackground::Odd
        },
        plays: t.number == cue.selected,
        text: if t.circled { format!("(o) {}", t.name) } else { t.name.clone() },
        stars: t.rating.max(0) as usize,
    })
}

/// A cue-table row's background (`paintRowBackground`'s colour choice).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CueRowBackground {
    Selected,
    Even,
    Odd,
}

/// A cue-table row's paint decisions: the row background and the playhead bar at its left edge
/// (drawn only on the cue the playhead is in).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CueRowPaint {
    pub background: CueRowBackground,
    pub show_playhead_bar: bool,
}

pub fn cue_row_paint(cues: &[AdrCue], row: i32, selected: bool, seconds: f64) -> CueRowPaint {
    // (unlike the takes list, the C++ fills the background without a row guard; a negative odd
    // row is not even, so it takes the odd stripe)
    let background = if selected {
        CueRowBackground::Selected
    } else if row % 2 == 0 {
        CueRowBackground::Even
    } else {
        CueRowBackground::Odd
    };
    let show_playhead_bar = row >= 0 && (row as usize) < cues.len() && row == adr::cue_at(cues, seconds);
    CueRowPaint { background, show_playhead_bar }
}

/// A cue-table cell's paint decisions (`paintCell`): its text and whether it is drawn in the
/// disabled colour (an omitted cue's cells).
#[derive(Clone, Debug, PartialEq)]
pub struct CueCellPaint {
    pub text: String,
    pub disabled: bool,
}

pub fn cue_cell_paint(
    cues: &[AdrCue],
    row: i32,
    column: i32,
    settings: &lynx_core::song::video::VideoSettings,
) -> Option<CueCellPaint> {
    if row < 0 || row as usize >= cues.len() {
        return None;
    }
    let c = &cues[row as usize];
    let text = match column {
        1 => c.id.clone(),
        2 => timecode_text(settings, c.r#in),
        3 => timecode_text(settings, c.out),
        4 => c.character.clone(),
        // replaceCharacters ("\r\n", "  "): each carriage return / line feed becomes a space
        5 => c.line.chars().map(|ch| if ch == '\r' || ch == '\n' { ' ' } else { ch }).collect(),
        6 => adr::status_name(c.status).to_string(),
        7 => {
            if c.takes.is_empty() {
                String::new()
            } else {
                c.takes.len().to_string()
            }
        }
        _ => String::new(),
    };
    Some(CueCellPaint { text, disabled: c.status == adr::Status::Omit })
}

/// One take's lane in the comp strip's paint (`CompStrip::paint`): its row, stripe, label and
/// the comp spans drawn on it.
#[derive(Clone, Debug, PartialEq)]
pub struct CompLane {
    pub take: i32,
    pub y: i32,
    pub height: i32,
    /// Even rows use the first background, odd rows the second.
    pub even: bool,
    pub label: String,
    /// The take's comp spans as x ranges (from, to).
    pub spans: Vec<(i32, i32)>,
}

pub fn comp_lanes(cue: &AdrCue, height: i32, width: i32) -> Vec<CompLane> {
    let lh = comp_lane_height(height, cue.takes.len());
    let spans = adr::comp_spans(cue);
    cue.takes
        .iter()
        .enumerate()
        .map(|(i, t)| CompLane {
            take: t.number,
            y: (i.min(i32::MAX as usize) as i32).saturating_mul(lh),
            height: lh,
            even: i % 2 == 0,
            label: take_label(t.number, t.circled),
            spans: spans
                .iter()
                .filter(|s| s.take == t.number)
                .map(|s| (comp_x_of(cue.r#in, cue.out, width, s.from), comp_x_of(cue.r#in, cue.out, width, s.to)))
                .collect(),
        })
        .collect()
}

/// The playhead's x in the comp strip when it is inside the strip (`CompStrip::paint`): right
/// of the label column and left of the edge.
pub fn comp_playhead(cue: &AdrCue, width: i32, now: f64) -> Option<i32> {
    let x = comp_x_of(cue.r#in, cue.out, width, now);
    (x >= COMP_LABEL_WIDTH && x < width).then_some(x)
}

/// What `refresh`'s getters forward from the settings to the widgets: the two seconds combos'
/// selected ids and the four toggles.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SettingsForward {
    pub pre_roll_id: i32,
    pub post_roll_id: i32,
    pub beeps: bool,
    pub streamer: bool,
    pub punch: bool,
    pub cycle: bool,
}

/// A seconds combo's selected id for a setting: `round(s) + 1` (the C++ lists 0..10 s as ids
/// 1..11). An extreme value saturates where the C++ `lround` would overflow.
pub fn seconds_combo_id(seconds: f64) -> i32 {
    (seconds.round() as i32).saturating_add(1)
}

pub fn settings_forward(s: &AdrSettings) -> SettingsForward {
    SettingsForward {
        pre_roll_id: seconds_combo_id(s.pre_roll),
        post_roll_id: seconds_combo_id(s.post_roll),
        beeps: s.beeps,
        streamer: s.streamer,
        punch: s.punch,
        cycle: s.cycle,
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

// ---------------------------------------------------------------------------------------------------------------
// The panel's refresh and CSV completions (`AdrPanel::refresh`, `importCsv`, `exportCsv`,
// `timerCallback`'s shown cue): the combo contents, the selection and editor gates, and the
// import / export decisions. The widgets and file IO stay with the host; the CSV parse and
// format are `lynx_core::adr::{from_csv, to_csv}`.

/// `currentCue`: the current index when it names a cue.
pub fn current_cue_index(current: i32, cue_count: usize) -> Option<usize> {
    if current >= 0 && (current as usize) < cue_count {
        Some(current as usize)
    } else {
        None
    }
}

/// `selectedTake`: the selected takes-row's take number, or 0 without a cue or row.
pub fn selected_take_number(cues: &[AdrCue], current: i32, row: i32) -> i32 {
    let Some(cue) = current_cue_index(current, cues.len()).map(|i| &cues[i]) else {
        return 0;
    };
    if row >= 0 && (row as usize) < cue.takes.len() {
        cue.takes[row as usize].number
    } else {
        0
    }
}

/// `selectedRowsChanged`: a new row becomes the current cue (without an undo entry).
pub fn selected_row_changed(row: i32, current: i32) -> Option<i32> {
    if row >= 0 && row != current {
        Some(row)
    } else {
        None
    }
}

/// A combo box's entries and selected id (`fillInserts`, the phones box).
#[derive(Clone, Debug, PartialEq)]
pub struct ComboItems {
    pub items: Vec<(String, i32)>,
    pub selected_id: i32,
}

/// An insert combo (`fillInserts`): "(none)", then inserts 1.. with their mixer names; the
/// selected id is `current + 2` for a current insert, else 1.
pub fn insert_combo(mixer_names: &[String], current: i32) -> ComboItems {
    let mut items = vec![("(none)".to_string(), 1)];
    for i in 1..mixer_names.len() {
        let name = &mixer_names[i];
        let label = if name.is_empty() {
            format!("Insert {i}")
        } else {
            format!("Insert {i} - {name}")
        };
        items.push((label, i as i32 + 2));
    }
    ComboItems { items, selected_id: if current >= 1 { current + 2 } else { 1 } }
}

/// The headphone-output combo: "(none)", then the output channels in pairs ("L + R").
pub fn phones_combo(output_names: &[String], headphone_output: i32) -> ComboItems {
    let mut items = vec![("(none)".to_string(), 1)];
    let mut i = 0;
    while i + 1 < output_names.len() {
        items.push((format!("{} + {}", output_names[i], output_names[i + 1]), i as i32 + 2));
        i += 2;
    }
    ComboItems { items, selected_id: if headphone_output >= 0 { headphone_output + 2 } else { 1 } }
}

/// What `refresh` decides before touching widgets: the three combos, the table selection when
/// the current cue is not the selected row, and whether the cue controls are enabled.
#[derive(Clone, Debug, PartialEq)]
pub struct RefreshPlan {
    pub guide: ComboItems,
    pub input: ComboItems,
    pub phones: ComboItems,
    pub select_row: Option<i32>,
    pub controls_enabled: bool,
}

pub fn refresh_plan(
    settings: &AdrSettings,
    mixer_names: &[String],
    output_names: &[String],
    current: i32,
    cue_count: usize,
    selected_row: i32,
) -> RefreshPlan {
    let current_idx = current_cue_index(current, cue_count);
    RefreshPlan {
        guide: insert_combo(mixer_names, settings.guide_insert),
        input: insert_combo(mixer_names, settings.record_insert),
        phones: phones_combo(output_names, settings.headphone_output),
        select_row: match current_idx {
            Some(i) if selected_row != i as i32 => Some(i as i32),
            _ => None,
        },
        controls_enabled: current_idx.is_some(),
    }
}

/// One cue editor's text on refresh: left alone while it has the keyboard focus, else the cue's
/// text (empty without a cue).
pub fn editor_text(focused: bool, text: Option<&str>) -> Option<String> {
    if focused {
        None
    } else {
        Some(text.unwrap_or("").to_string())
    }
}

/// `timerCallback`'s shown-cue state (`shownCueAtPlayhead`, starting at -2): whether the cue at
/// the playhead changed (the table repaints then).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AdrPanelTimer {
    shown_cue: i32,
}

impl Default for AdrPanelTimer {
    fn default() -> Self {
        Self::new()
    }
}

impl AdrPanelTimer {
    pub fn new() -> Self {
        Self { shown_cue: -2 }
    }

    pub fn shown_cue(&self) -> i32 {
        self.shown_cue
    }

    pub fn tick(&mut self, cues: &[AdrCue], seconds: f64) -> bool {
        let now = adr::cue_at(cues, seconds);
        let changed = now != self.shown_cue;
        if changed {
            self.shown_cue = now;
        }
        changed
    }
}

/// The CSV choosers' titles, filters and the export default name (`importCsv`, `exportCsv`).
pub const IMPORT_CSV_TITLE: &str = "Import CSV...";
pub const IMPORT_CSV_FILTER: &str = "*.csv;*.txt;*.tsv";
pub const EXPORT_CSV_TITLE: &str = "Export CSV...";
pub const EXPORT_CSV_FILTER: &str = "*.csv";
pub const EXPORT_CSV_DEFAULT_NAME: &str = "ADR cues.csv";
/// The import warning when the file has no "In" column.
pub const IMPORT_CSV_WARNING: &str = "No \"In\" column was found in this file (Cue, In, Out, Character, Line, Notes, Status).";

/// What importing a CSV does (`importCsv`'s callback).
#[derive(Clone, Debug, PartialEq)]
pub enum CsvImportOutcome {
    /// The panel is gone.
    Gone,
    /// Cancelled, or the result is no existing file.
    NotAFile,
    /// The file has no "In" column (the host warns with [`IMPORT_CSV_WARNING`]).
    BadHeader,
    /// The cues merged (id clashes renumbered, sorted by time); `status` is the panel's text.
    Imported { added: i32, skipped: i32, status: String },
}

/// The import completion: parse the file text, merge its cues into `cues`, and report.
pub fn import_csv_finished(
    cues: &mut Vec<AdrCue>,
    alive: bool,
    exists_as_file: bool,
    text: &str,
    rate: &lynx_core::videotime::Rate,
    start_timecode: f64,
) -> CsvImportOutcome {
    if !alive {
        return CsvImportOutcome::Gone;
    }
    if !exists_as_file {
        return CsvImportOutcome::NotAFile;
    }
    let result = adr::from_csv(text, rate, start_timecode);
    if !result.error.is_empty() {
        return CsvImportOutcome::BadHeader;
    }
    let imported = result.cues.len() as i32;
    for mut c in result.cues {
        if cues.iter().any(|o| o.id == c.id) {
            c.id = adr::next_id(cues);
        }
        cues.push(c);
    }
    adr::sort_by_time(cues);
    let mut status = format!("{imported} cues imported");
    if result.skipped > 0 {
        status.push_str(&format!(", {} rows skipped (no in point)", result.skipped));
    }
    CsvImportOutcome::Imported { added: imported, skipped: result.skipped, status }
}

/// What exporting the cues to CSV does (`exportCsv`'s callback).
#[derive(Clone, Debug, PartialEq)]
pub enum CsvExportOutcome {
    /// The panel is gone.
    Gone,
    /// Cancelled (no result file).
    NoFile,
    /// Save the cues' CSV text there (the host writes `adr::to_csv`); `status` is the panel's text.
    Save { path: String, status: String },
}

/// The export completion: a chosen file gains the `.csv` extension when it has none.
pub fn export_csv_finished(alive: bool, chosen: Option<&str>) -> CsvExportOutcome {
    if !alive {
        return CsvExportOutcome::Gone;
    }
    let Some(chosen) = chosen.filter(|p| !p.is_empty()) else {
        return CsvExportOutcome::NoFile;
    };
    let name_start = chosen.rfind(['/', '\\']).map(|i| i + 1).unwrap_or(0);
    let path = match chosen[name_start..].rfind('.') {
        Some(dot) if chosen[name_start + dot + 1..].eq_ignore_ascii_case("csv") => chosen.to_string(),
        Some(dot) => format!("{}.csv", &chosen[..name_start + dot]),
        None => format!("{chosen}.csv"),
    };
    let status = format!("Saved {}", path.rsplit(['/', '\\']).next().unwrap_or(&path));
    CsvExportOutcome::Save { path, status }
}

// ---------------------------------------------------------------------------------------------------------------
// The cue table's cell decisions (`AdrPanel::cellDoubleClicked` / `cellClicked`, the takes
// list's double-click): column ids are the header's (1 Cue, 2 In, 3 Out, 4 Character, 5 Line,
// 6 Status, 7 Takes). The dialogs and menus stay with the host; the edits apply to a cue here
// and report whether they change it (the C++'s `editCue` suppresses an unchanged edit).

/// What a double-click on a cue cell does.
#[derive(Clone, Debug, PartialEq)]
pub enum CellDoubleClick {
    /// An invalid row.
    None,
    /// Column 6: the status menu (see [`status_menu`]).
    StatusMenu,
    /// Columns 2 / 3: seek to the in / out point (song ticks).
    SeekTicks(i64),
    /// Columns 1 / 4 / anything else: edit the cue id / character / line in a dialog.
    EditText { title: &'static str, current: String },
}

/// The text a double-click edit dialog starts from, and its title (`cellDoubleClicked`).
pub fn cell_edit_title(column: i32) -> &'static str {
    match column {
        1 => "Cue",
        4 => "Character",
        _ => "Line",
    }
}

/// `cellDoubleClicked`'s decision for a row and column id.
pub fn cell_double_click(cues: &[AdrCue], row: i32, column: i32, song: &Song) -> CellDoubleClick {
    let Some(cue) = current_cue_index(row, cues.len()).map(|i| &cues[i]) else {
        return CellDoubleClick::None;
    };
    match column {
        6 => CellDoubleClick::StatusMenu,
        2 => CellDoubleClick::SeekTicks(videotrack::ticks_for_seconds(song, cue.r#in).round() as i64),
        3 => CellDoubleClick::SeekTicks(videotrack::ticks_for_seconds(song, cue.out).round() as i64),
        _ => {
            let current = match column {
                1 => cue.id.clone(),
                4 => cue.character.clone(),
                _ => cue.line.clone(),
            };
            CellDoubleClick::EditText { title: cell_edit_title(column), current }
        }
    }
}

/// One status-menu entry (`cellDoubleClicked` column 6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StatusMenuEntry {
    pub label: &'static str,
    pub status: adr::Status,
    pub ticked: bool,
}

/// The status menu's entries, in order, ticked at the cue's status.
pub fn status_menu(cue: &AdrCue) -> Vec<StatusMenuEntry> {
    [adr::Status::Todo, adr::Status::Recorded, adr::Status::Approved, adr::Status::Omit]
        .iter()
        .map(|&status| StatusMenuEntry { label: adr::status_name(status), status, ticked: cue.status == status })
        .collect()
}

/// Applies a status-menu choice; true when the cue's status changes.
pub fn apply_status(cue: &mut AdrCue, status: adr::Status) -> bool {
    let changed = cue.status != status;
    cue.status = status;
    changed
}

/// Accepts a cell text edit (`cellDoubleClicked`'s dialog): column 1 is the id, 4 the
/// character, anything else the line; true when the cue changes.
pub fn cell_edit_accept(cue: &mut AdrCue, column: i32, value: &str) -> bool {
    let field = match column {
        1 => &mut cue.id,
        4 => &mut cue.character,
        _ => &mut cue.line,
    };
    let changed = field != value;
    *field = value.to_string();
    changed
}

/// The Alt-click time editor (`cellClicked`): its title, message and initial timecode text.
#[derive(Clone, Debug, PartialEq)]
pub struct AltTimeEditor {
    pub is_in: bool,
    pub title: &'static str,
    pub message: &'static str,
    pub initial: String,
}

/// The editor Alt-click opens on a time cell (columns 2 / 3 of a valid row), `None` otherwise.
pub fn alt_time_editor(cues: &[AdrCue], row: i32, column: i32, alt_down: bool, song: &Song) -> Option<AltTimeEditor> {
    if !alt_down || (column != 2 && column != 3) {
        return None;
    }
    let cue = &cues[current_cue_index(row, cues.len())?];
    let is_in = column == 2;
    Some(AltTimeEditor {
        is_in,
        title: if is_in { "In" } else { "Out" },
        message: "Timecode (hours:minutes:seconds:frames)",
        initial: timecode_text(&song.video, if is_in { cue.r#in } else { cue.out }),
    })
}

/// Accepts the Alt-click editor (`cellClicked`'s callback): the in point clamps at 0, and an
/// out at or before the in becomes in + 2 s. True when the cue changes. The C++ applies this to
/// the current cue (`editCue`), whatever row was clicked.
pub fn alt_time_accept(cue: &mut AdrCue, is_in: bool, parsed: Option<f64>) -> bool {
    let Some(t) = parsed else {
        return false;
    };
    let before = cue.clone();
    if is_in {
        cue.r#in = t.max(0.0);
    } else {
        cue.out = t;
    }
    if cue.out <= cue.r#in {
        cue.out = cue.r#in + 2.0;
    }
    *cue != before
}

/// The takes list's row count (`TakesModel::getNumRows`).
pub fn takes_row_count(cues: &[AdrCue], current: i32) -> usize {
    current_cue_index(current, cues.len()).map_or(0, |i| cues[i].takes.len())
}

/// The takes list's double-click (`listBoxItemDoubleClicked`): the row's take number to use,
/// or `None` without a current cue or a valid row.
pub fn take_double_click_use(cues: &[AdrCue], current: i32, row: i32) -> Option<i32> {
    let cue = &cues[current_cue_index(current, cues.len())?];
    if row >= 0 && (row as usize) < cue.takes.len() {
        Some(cue.takes[row as usize].number)
    } else {
        None
    }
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

    #[test]
    fn adr_panel_refresh_combos_selection_and_timer() {
        // current cue / selected take / row selection
        assert_eq!(current_cue_index(-1, 3), None);
        assert_eq!(current_cue_index(0, 0), None);
        assert_eq!(current_cue_index(2, 3), Some(2));
        assert_eq!(current_cue_index(3, 3), None);
        let cues = vec![AdrCue {
            id: "1".into(),
            takes: vec![
                lynx_core::adr::AdrTake { number: 5, ..Default::default() },
                lynx_core::adr::AdrTake { number: 7, ..Default::default() },
            ],
            ..Default::default()
        }];
        assert_eq!(selected_take_number(&cues, 0, 1), 7);
        assert_eq!(selected_take_number(&cues, 0, 2), 0);
        assert_eq!(selected_take_number(&cues, 0, -1), 0);
        assert_eq!(selected_take_number(&cues, 4, 0), 0);
        assert_eq!(selected_row_changed(2, 1), Some(2));
        assert_eq!(selected_row_changed(1, 1), None);
        assert_eq!(selected_row_changed(-1, 0), None);

        // insert combos: (none), inserts from 1 with names, id = index + 2
        let mixer: Vec<String> = ["Master", "Bus A", "", "Vox"].iter().map(|s| s.to_string()).collect();
        let combo = insert_combo(&mixer, 2);
        assert_eq!(
            combo.items,
            [
                ("(none)".to_string(), 1),
                ("Insert 1 - Bus A".to_string(), 3),
                ("Insert 2".to_string(), 4),
                ("Insert 3 - Vox".to_string(), 5),
            ]
        );
        assert_eq!(combo.selected_id, 4);
        assert_eq!(insert_combo(&mixer, 0).selected_id, 1);
        assert_eq!(insert_combo(&mixer, -1).selected_id, 1);
        assert_eq!(insert_combo(&mixer, 9).selected_id, 11); // the computed id, present or not
        assert_eq!(insert_combo(&[], -1).items, vec![("(none)".to_string(), 1)]);
        // phones: channel pairs
        let outs: Vec<String> = ["L", "R", "C"].iter().map(|s| s.to_string()).collect();
        let combo = phones_combo(&outs, 0);
        assert_eq!(combo.items, [("(none)".to_string(), 1), ("L + R".to_string(), 2)]);
        assert_eq!(combo.selected_id, 2);
        assert_eq!(phones_combo(&outs, -1).selected_id, 1);
        assert_eq!(phones_combo(&outs, 3).selected_id, 5);
        assert_eq!(phones_combo(&[], -1).items.len(), 1);

        // the plan: combos from the settings, selection follows a valid current, controls need a cue
        let settings = AdrSettings { guide_insert: 1, record_insert: 2, headphone_output: 0, ..Default::default() };
        let plan = refresh_plan(&settings, &mixer, &outs, 1, 2, 0);
        assert_eq!((plan.guide.selected_id, plan.input.selected_id, plan.phones.selected_id), (3, 4, 2));
        assert_eq!(plan.select_row, Some(1));
        assert!(plan.controls_enabled);
        assert_eq!(refresh_plan(&settings, &mixer, &outs, 1, 2, 1).select_row, None);
        let plan = refresh_plan(&settings, &mixer, &outs, 5, 2, 0);
        assert_eq!((plan.select_row, plan.controls_enabled), (None, false));
        // editor texts: focused editors keep their text; unfocused take the cue's (or empty)
        assert_eq!(editor_text(true, Some("typed")), None);
        assert_eq!(editor_text(false, Some("cue text")), Some("cue text".to_string()));
        assert_eq!(editor_text(false, None), Some(String::new()));

        // the shown-cue timer starts at -2 and repaints on cue changes only
        let cues = vec![
            AdrCue { r#in: 0.0, out: 10.0, ..Default::default() },
            AdrCue { r#in: 10.0, out: 20.0, ..Default::default() },
        ];
        let mut timer = AdrPanelTimer::new();
        assert_eq!(timer.shown_cue(), -2);
        assert!(timer.tick(&cues, 5.0) && timer.shown_cue() == 0);
        assert!(!timer.tick(&cues, 5.5));
        assert!(timer.tick(&cues, 15.0) && timer.shown_cue() == 1);
        assert!(timer.tick(&cues, 25.0) && timer.shown_cue() == -1);
        assert!(!timer.tick(&cues, 26.0));
    }

    #[test]
    fn adr_csv_import_export_completion() {
        use crate::test_util::Rng;
        let rate = lynx_core::videotime::Rate { num: 25, den: 1, drop: false };
        assert_eq!((IMPORT_CSV_TITLE, IMPORT_CSV_FILTER), ("Import CSV...", "*.csv;*.txt;*.tsv"));
        assert_eq!((EXPORT_CSV_TITLE, EXPORT_CSV_FILTER, EXPORT_CSV_DEFAULT_NAME), ("Export CSV...", "*.csv", "ADR cues.csv"));
        assert_eq!(IMPORT_CSV_WARNING, "No \"In\" column was found in this file (Cue, In, Out, Character, Line, Notes, Status).");

        let text = "Cue,In,Out,Character,Line,Notes,Status\nQ1,00:00:05:00,00:00:07:00,ANA,hello,,Todo\nQ2,,00:00:09:00,,,,\n";
        let mut cues = vec![AdrCue { id: "Q1".into(), r#in: 1.0, out: 3.0, ..Default::default() }];
        // gone / not a file / no In column: the cues are untouched
        assert_eq!(import_csv_finished(&mut cues, false, true, text, &rate, 0.0), CsvImportOutcome::Gone);
        assert_eq!(import_csv_finished(&mut cues, true, false, text, &rate, 0.0), CsvImportOutcome::NotAFile);
        assert_eq!(import_csv_finished(&mut cues, true, true, "a,b\n1,2\n", &rate, 0.0), CsvImportOutcome::BadHeader);
        assert_eq!(cues.len(), 1);
        // a good import: the id clash renumbers (Q1 -> Q2), rows sort by in point, one row skipped
        assert_eq!(
            import_csv_finished(&mut cues, true, true, text, &rate, 0.0),
            CsvImportOutcome::Imported { added: 1, skipped: 1, status: "1 cues imported, 1 rows skipped (no in point)".into() }
        );
        assert_eq!(cues.len(), 2);
        assert_eq!((cues[0].id.as_str(), cues[0].r#in), ("Q1", 1.0));
        assert_eq!((cues[1].id.as_str(), cues[1].r#in, cues[1].out), ("Q2", 5.0, 7.0));
        assert_eq!((cues[1].character.as_str(), cues[1].line.as_str()), ("ANA", "hello"));
        // no skipped rows: the plain status
        let mut cues = Vec::new();
        let one = "Cue,In,Out\nQ9,00:00:05:00,00:00:07:00\n";
        assert_eq!(
            import_csv_finished(&mut cues, true, true, one, &rate, 0.0),
            CsvImportOutcome::Imported { added: 1, skipped: 0, status: "1 cues imported".into() }
        );

        // export: gone / cancelled, then the .csv extension lands when missing
        assert_eq!(export_csv_finished(false, Some("/d/x")), CsvExportOutcome::Gone);
        assert_eq!(export_csv_finished(true, None), CsvExportOutcome::NoFile);
        assert_eq!(export_csv_finished(true, Some("")), CsvExportOutcome::NoFile);
        assert_eq!(
            export_csv_finished(true, Some("/docs/ADR cues")),
            CsvExportOutcome::Save { path: "/docs/ADR cues.csv".into(), status: "Saved ADR cues.csv".into() }
        );
        assert_eq!(
            export_csv_finished(true, Some("/d/x.txt")),
            CsvExportOutcome::Save { path: "/d/x.csv".into(), status: "Saved x.csv".into() }
        );
        assert_eq!(
            export_csv_finished(true, Some("/d/x.CSV")),
            CsvExportOutcome::Save { path: "/d/x.CSV".into(), status: "Saved x.CSV".into() }
        );
        assert_eq!(
            export_csv_finished(true, Some("/d/archive.tar.gz")),
            CsvExportOutcome::Save { path: "/d/archive.tar.csv".into(), status: "Saved archive.tar.csv".into() }
        );
        // property: export paths keep a .csv ending, and the outcome follows the gates
        let mut rng = Rng::new(0xc51a_1905);
        for _ in 0..200 {
            let alive = rng.below(2) == 0;
            let name = format!("f{}.{}", rng.below(100), ["", "txt", "csv", "CSV", "tar.gz"][rng.usize_below(5)]);
            let chosen = if rng.below(4) == 0 { None } else { Some(name.as_str()) };
            match export_csv_finished(alive, chosen) {
                CsvExportOutcome::Gone => assert!(!alive),
                CsvExportOutcome::NoFile => assert!(alive && chosen.is_none()),
                CsvExportOutcome::Save { path, status } => {
                    assert!(alive && path.to_lowercase().ends_with(".csv"), "{path}");
                    assert_eq!(status, format!("Saved {}", path.rsplit('/').next().unwrap()));
                }
            }
        }
    }

    #[test]
    fn adr_cell_double_click_decisions() {
        use crate::test_util::Rng;
        let mut song = Song::default();
        song.bpm = 120.0;
        let mut cue = AdrCue {
            id: "Q1".into(),
            r#in: 2.0,
            out: 5.0,
            character: "ANA".into(),
            line: "hello".into(),
            status: adr::Status::Recorded,
            takes: vec![
                adr::AdrTake { number: 5, ..Default::default() },
                adr::AdrTake { number: 7, ..Default::default() },
            ],
            ..Default::default()
        };
        let cues = vec![cue.clone()];
        // column 6 opens the status menu, ticked at the cue's status
        assert_eq!(cell_double_click(&cues, 0, 6, &song), CellDoubleClick::StatusMenu);
        let menu = status_menu(&cue);
        assert_eq!(
            menu.iter().map(|e| (e.label, e.ticked)).collect::<Vec<_>>(),
            [("To do", false), ("Recorded", true), ("Approved", false), ("Omit", false)]
        );
        assert!(apply_status(&mut cue, adr::Status::Approved));
        assert!(!apply_status(&mut cue, adr::Status::Approved)); // unchanged: no edit
        assert_eq!(cue.status, adr::Status::Approved);
        assert!(apply_status(&mut cue, adr::Status::Recorded));
        // time columns seek to the edge (2 s at 120 bpm / 960 ppq = 3840 ticks)
        assert_eq!(cell_double_click(&cues, 0, 2, &song), CellDoubleClick::SeekTicks(3840));
        assert_eq!(cell_double_click(&cues, 0, 3, &song), CellDoubleClick::SeekTicks(9600));
        // text columns edit: 1 id, 4 character, everything else the line
        assert_eq!(cell_double_click(&cues, 0, 1, &song), CellDoubleClick::EditText { title: "Cue", current: "Q1".into() });
        assert_eq!(cell_double_click(&cues, 0, 4, &song), CellDoubleClick::EditText { title: "Character", current: "ANA".into() });
        assert_eq!(cell_double_click(&cues, 0, 5, &song), CellDoubleClick::EditText { title: "Line", current: "hello".into() });
        assert_eq!(cell_double_click(&cues, 0, 7, &song), CellDoubleClick::EditText { title: "Line", current: "hello".into() });
        assert_eq!(cell_double_click(&cues, 0, 0, &song), CellDoubleClick::EditText { title: "Line", current: "hello".into() });
        // an invalid row never acts
        for row in [-1, 1, 99] {
            for column in [1, 2, 3, 4, 5, 6, 7] {
                assert_eq!(cell_double_click(&cues, row, column, &song), CellDoubleClick::None, "row {row} col {column}");
            }
        }
        // accepting a text edit changes only its field, and only when different
        assert!(cell_edit_accept(&mut cue, 1, "Q2") && cue.id == "Q2");
        assert!(!cell_edit_accept(&mut cue, 1, "Q2"));
        assert!(cell_edit_accept(&mut cue, 4, "BEN") && cue.character == "BEN");
        assert!(cell_edit_accept(&mut cue, 5, "bye") && cue.line == "bye");
        assert!(cell_edit_accept(&mut cue, 7, "again") && cue.line == "again"); // else-branch: the line
        assert_eq!(cell_edit_title(1), "Cue");
        assert_eq!(cell_edit_title(4), "Character");
        assert_eq!(cell_edit_title(5), "Line");

        // property: the double-click mapping over random rows/columns, written out
        let mut rng = Rng::new(0xce11_1905);
        let cues2 = vec![cue.clone()];
        for _ in 0..300 {
            let row = rng.below(5) as i32 - 1;
            let column = rng.below(10) as i32 - 1;
            let got = cell_double_click(&cues2, row, column, &song);
            let want = if row != 0 {
                CellDoubleClick::None
            } else {
                match column {
                    6 => CellDoubleClick::StatusMenu,
                    2 => CellDoubleClick::SeekTicks(3840),
                    3 => CellDoubleClick::SeekTicks(9600),
                    _ => CellDoubleClick::EditText {
                        title: cell_edit_title(column),
                        current: match column {
                            1 => "Q2".into(),
                            4 => "BEN".into(),
                            _ => "again".into(),
                        },
                    },
                }
            };
            assert_eq!(got, want, "row {row} col {column}");
        }
    }

    #[test]
    fn adr_cell_alt_time_and_take_double_click() {
        use crate::test_util::Rng;
        let song = Song::default();
        let cues = vec![AdrCue { r#in: 2.0, out: 5.0, ..Default::default() }];
        // only Alt on a time column of a valid row opens the editor
        assert_eq!(alt_time_editor(&cues, 0, 2, false, &song), None);
        assert_eq!(alt_time_editor(&cues, 0, 4, true, &song), None);
        assert_eq!(alt_time_editor(&cues, 1, 2, true, &song), None);
        assert_eq!(alt_time_editor(&cues, -1, 3, true, &song), None);
        let ed = alt_time_editor(&cues, 0, 2, true, &song).expect("in editor");
        assert_eq!((ed.is_in, ed.title, ed.message), (true, "In", "Timecode (hours:minutes:seconds:frames)"));
        assert_eq!(ed.initial, timecode_text(&song.video, 2.0));
        let ed = alt_time_editor(&cues, 0, 3, true, &song).expect("out editor");
        assert_eq!((ed.is_in, ed.title), (false, "Out"));
        assert_eq!(ed.initial, timecode_text(&song.video, 5.0));

        // accepting: in clamps at 0, out at/before in becomes in + 2 s, unchanged is no edit
        let mut cue = cues[0].clone();
        assert!(alt_time_accept(&mut cue, true, Some(4.0)));
        assert_eq!((cue.r#in, cue.out), (4.0, 5.0));
        assert!(alt_time_accept(&mut cue, true, Some(6.0)));
        assert_eq!((cue.r#in, cue.out), (6.0, 8.0)); // pushed out to in + 2
        assert!(!alt_time_accept(&mut cue, false, Some(3.0))); // 3 <= 6 -> out = 8, as it was
        assert_eq!((cue.r#in, cue.out), (6.0, 8.0));
        assert!(!alt_time_accept(&mut cue, false, None)); // unparseable: nothing
        assert!(alt_time_accept(&mut cue, true, Some(-1.0)));
        assert_eq!(cue.r#in, 0.0);
        assert!(!alt_time_accept(&mut cue, true, Some(0.0)));

        // property: accept against the rule written out
        let mut rng = Rng::new(0xa17e_1905);
        for _ in 0..300 {
            let mut cue = AdrCue { r#in: rng.f64_in(0.0, 20.0), out: rng.f64_in(20.0, 40.0), ..Default::default() };
            let is_in = rng.below(2) == 0;
            let parsed = if rng.below(4) == 0 { None } else { Some(rng.f64_in(-5.0, 45.0)) };
            let before = cue.clone();
            let changed = alt_time_accept(&mut cue, is_in, parsed);
            let mut want = before.clone();
            if let Some(t) = parsed {
                if is_in {
                    want.r#in = t.max(0.0);
                } else {
                    want.out = t;
                }
                if want.out <= want.r#in {
                    want.out = want.r#in + 2.0;
                }
            }
            assert_eq!(cue, want);
            assert_eq!(changed, want != before);
        }

        // the takes list: double-click uses the row's take
        let cues = vec![AdrCue {
            takes: vec![
                adr::AdrTake { number: 5, ..Default::default() },
                adr::AdrTake { number: 7, ..Default::default() },
            ],
            ..Default::default()
        }];
        assert_eq!(takes_row_count(&cues, 0), 2);
        assert_eq!(takes_row_count(&cues, 9), 0);
        assert_eq!(take_double_click_use(&cues, 0, 1), Some(7));
        assert_eq!(take_double_click_use(&cues, 0, 5), None);
        assert_eq!(take_double_click_use(&cues, 0, -1), None);
        assert_eq!(take_double_click_use(&cues, 9, 0), None);
    }

    #[test]
    fn comp_drag_state_laws() {
        use crate::test_util::Rng;
        let cue = AdrCue {
            r#in: 2.0,
            out: 12.0,
            takes: vec![
                adr::AdrTake { number: 5, ..Default::default() },
                adr::AdrTake { number: 7, ..Default::default() },
                adr::AdrTake { number: 9, ..Default::default() },
            ],
            ..Default::default()
        };
        // the placeholder: no cue, no takes, empty span
        assert!(comp_placeholder(None));
        assert!(comp_placeholder(Some(&AdrCue::default())));
        assert!(comp_placeholder(Some(&AdrCue { r#in: 5.0, out: 5.0, takes: cue.takes.clone(), ..Default::default() })));
        assert!(!comp_placeholder(Some(&cue)));

        let mut drag = CompDrag::new();
        assert!(!drag.is_dragging());
        // gates: no cue, no takes, press in the label column
        assert!(!drag.mouse_down(None, 100, 0, 120, 354));
        assert!(!drag.mouse_down(Some(&AdrCue::default()), 100, 0, 120, 354));
        assert!(!drag.mouse_down(Some(&cue), 53, 0, 120, 354));
        assert!(!drag.is_dragging());
        assert!(!drag.mouse_drag(Some(&cue), 200, 354)); // not dragging
        assert_eq!(drag.mouse_up(Some(&cue), true), None);
        // lane from y (lh = 120/3 = 40), clamped; from = to = the press time (x=54 -> cue in)
        assert!(drag.mouse_down(Some(&cue), 54, -5, 120, 354));
        assert_eq!((drag.lane(), drag.from(), drag.to()), (0, 2.0, 2.0));
        assert!(drag.mouse_down(Some(&cue), 204, 119, 120, 354));
        assert_eq!((drag.lane(), drag.from()), (2, 7.0)); // halfway across the strip
        assert!(drag.mouse_down(Some(&cue), 10000, 10000, 120, 354));
        assert_eq!((drag.lane(), drag.from()), (2, 12.0)); // clamped to the cue's ends
        // drag, then release backwards: the range comes back ordered, for the lane's take
        assert!(drag.mouse_down(Some(&cue), 204, 45, 120, 354));
        assert_eq!(drag.lane(), 1);
        assert!(drag.mouse_drag(Some(&cue), 104, 354));
        assert!((drag.to() - (2.0 + 50.0 / 300.0 * 10.0)).abs() < 1e-12);
        assert_eq!(drag.drag_rect(&cue, 120, 354), Some((104, 40, 100, 40)));
        assert_eq!(drag.mouse_up(Some(&cue), true), Some(CompRange { from: drag.to(), to: 7.0, take: 7 }));
        assert!(!drag.is_dragging());
        // a release within 0.01 s, a vanished cue, a shrunk take list, no callback: no range
        assert!(drag.mouse_down(Some(&cue), 204, 0, 120, 354));
        assert_eq!(drag.mouse_up(Some(&cue), true), None); // from == to
        assert!(drag.mouse_down(Some(&cue), 204, 0, 120, 354));
        assert!(drag.mouse_drag(Some(&cue), 300, 354));
        assert_eq!(drag.mouse_up(None, true), None);
        assert!(!drag.is_dragging());
        assert!(drag.mouse_down(Some(&cue), 204, 80, 120, 354));
        assert!(drag.mouse_drag(Some(&cue), 300, 354));
        let shrunk = AdrCue { takes: cue.takes[..1].to_vec(), ..cue.clone() };
        assert_eq!(drag.mouse_up(Some(&shrunk), true), None); // lane 2 no longer exists
        assert!(drag.mouse_down(Some(&cue), 204, 0, 120, 354));
        assert!(drag.mouse_drag(Some(&cue), 300, 354));
        assert_eq!(drag.mouse_up(Some(&cue), false), None); // no callback installed
        assert!(!drag.is_dragging());
        assert_eq!(CompDrag::new().drag_rect(&cue, 120, 354), None);

        // property: random press/drag/release sequences against the rules written out
        let mut rng = Rng::new(0xc0d9_1905);
        let mut drag = CompDrag::new();
        let (mut want_dragging, mut want_lane, mut want_from, mut want_to) = (false, 0usize, 0.0, 0.0);
        for _ in 0..400 {
            let x = rng.below(500) as i32 - 20;
            let y = rng.below(300) as i32 - 30;
            let present = rng.below(5) != 0;
            let cue_arg = if present { Some(&cue) } else { None };
            match rng.below(3) {
                0 => {
                    let started = drag.mouse_down(cue_arg, x, y, 120, 354);
                    let want = present && x >= COMP_LABEL_WIDTH;
                    assert_eq!(started, want);
                    if want {
                        want_dragging = true;
                        want_lane = (y / 40).clamp(0, 2) as usize;
                        want_from = comp_seconds_at(2.0, 12.0, 354, x);
                        want_to = want_from;
                    }
                }
                1 => {
                    let moved = drag.mouse_drag(cue_arg, x, 354);
                    assert_eq!(moved, want_dragging && present);
                    if moved {
                        want_to = comp_seconds_at(2.0, 12.0, 354, x);
                    }
                }
                _ => {
                    let has_cb = rng.below(2) == 0;
                    let got = drag.mouse_up(cue_arg, has_cb);
                    let want = if want_dragging && present && has_cb {
                        comp_drag_range(want_from, want_to).map(|(f, t)| CompRange { from: f, to: t, take: cue.takes[want_lane].number })
                    } else {
                        None
                    };
                    assert_eq!(got, want);
                    want_dragging = false;
                }
            }
            assert_eq!((drag.is_dragging(), drag.lane(), drag.from(), drag.to()), (want_dragging, want_lane, want_from, want_to));
        }
    }

    #[test]
    fn adr_edit_suppression_and_rename_take() {
        // editCue: no cue, unchanged, changed
        assert_eq!(edit_cue(None, |c| c.line = "x".into()), None);
        let c = AdrCue { id: "C1".into(), line: "a".into(), ..Default::default() };
        assert_eq!(edit_cue(Some(&c), |c| c.line = "a".into()), None);
        assert_eq!(edit_cue(Some(&c), |c| c.line = "b".into()), Some(AdrCue { line: "b".into(), ..c.clone() }));

        // editTake: every take of the selected number changes; no match or no change: suppressed
        let c = AdrCue {
            takes: vec![
                adr::AdrTake { number: 5, rating: 1, ..Default::default() },
                adr::AdrTake { number: 7, ..Default::default() },
                adr::AdrTake { number: 5, rating: 2, ..Default::default() },
            ],
            ..Default::default()
        };
        let changed = edit_take(Some(&c), 5, |t| t.circled = true).expect("a change");
        assert_eq!(changed.takes.iter().map(|t| t.circled).collect::<Vec<_>>(), vec![true, false, true]);
        assert_eq!(edit_take(Some(&c), 9, |t| t.circled = true), None);
        assert_eq!(edit_take(Some(&c), 5, |t| t.rating = t.rating), None); // no change
        assert_eq!(edit_take(Some(&c), 0, |t| t.circled = true), None);
        assert_eq!(edit_take(None, 5, |t| t.circled = true), None);

        // renameTake: the request is the selected take's number, clip and name
        let mut s = Song::default();
        s.adr.cues = vec![AdrCue {
            takes: vec![adr::AdrTake { number: 3, clip: 42, name: "old".into(), ..Default::default() }],
            ..Default::default()
        }];
        s.adr.current = 0;
        let mut ch = ChannelDef::default();
        ch.name = "old".into();
        s.channels.push(ch);
        let mut clip = Clip::default();
        clip.uid = 42;
        clip.channel = 0;
        s.playlist.push(clip);

        assert_eq!(take_rename(None, 3), None);
        assert_eq!(take_rename(Some(&s.adr.cues[0]), 0), None);
        assert_eq!(take_rename(Some(&s.adr.cues[0]), 4), None);
        let req = take_rename(Some(&s.adr.cues[0]), 3).expect("the selected take");
        assert_eq!((req.number, req.clip, req.initial.as_str()), (3, 42, "old"));

        // an empty or blank name is no edit
        rename_take(&mut s, 3, 42, "   ");
        assert_eq!((s.adr.cues[0].takes[0].name.as_str(), s.channels[0].name.as_str()), ("old", "old"));
        // the trimmed name goes to the take and to its clip's channel
        rename_take(&mut s, 3, 42, "  New Name ");
        assert_eq!((s.adr.cues[0].takes[0].name.as_str(), s.channels[0].name.as_str()), ("New Name", "New Name"));
        // no current cue: the take is left, the clip's channel still renamed
        s.adr.current = -1;
        rename_take(&mut s, 3, 42, "Late");
        assert_eq!((s.adr.cues[0].takes[0].name.as_str(), s.channels[0].name.as_str()), ("New Name", "Late"));
    }

    #[test]
    fn adr_paint_decisions() {
        // the takes list: background stripe / selection, play dot, circled text, stars
        let cue = AdrCue {
            selected: 7,
            takes: vec![
                adr::AdrTake { number: 5, name: "first".into(), rating: 2, circled: true, ..Default::default() },
                adr::AdrTake { number: 7, name: "second".into(), ..Default::default() },
                adr::AdrTake { number: 9, name: "third".into(), rating: 9, ..Default::default() },
            ],
            ..Default::default()
        };
        assert_eq!(take_row_paint(None, 0, false), None);
        assert_eq!(take_row_paint(Some(&cue), -1, false), None);
        assert_eq!(take_row_paint(Some(&cue), 3, false), None);
        let p = take_row_paint(Some(&cue), 0, true).expect("row 0");
        assert_eq!((p.background, p.plays, p.text.as_str(), p.stars), (TakeRowBackground::Selected, false, "(o) first", 2));
        let p = take_row_paint(Some(&cue), 1, false).expect("row 1");
        assert_eq!((p.background, p.plays, p.text.as_str(), p.stars), (TakeRowBackground::Odd, true, "second", 0));
        let p = take_row_paint(Some(&cue), 2, false).expect("row 2");
        assert_eq!((p.background, p.plays, p.stars), (TakeRowBackground::Even, false, 9));

        // the comp strip's lanes: y / stripe / label / the take's spans
        let cue = AdrCue {
            r#in: 2.0,
            out: 4.0,
            selected: 7,
            takes: vec![
                adr::AdrTake { number: 5, ..Default::default() },
                adr::AdrTake { number: 7, ..Default::default() },
                adr::AdrTake { number: 9, circled: true, ..Default::default() },
            ],
            comp: vec![
                adr::AdrCompPart { from: 2.0, to: 2.5, take: 7 },
                adr::AdrCompPart { from: 2.5, to: 3.0, take: 5 },
            ],
            ..Default::default()
        };
        let lanes = comp_lanes(&cue, 120, 254);
        assert_eq!(lanes.len(), 3);
        assert_eq!((lanes[0].take, lanes[0].y, lanes[0].height, lanes[0].even, lanes[0].label.as_str()), (5, 0, 40, true, "T5"));
        assert_eq!(lanes[0].spans, vec![(104, 154)]);
        assert_eq!((lanes[1].y, lanes[1].even), (40, false));
        assert_eq!(lanes[1].spans, vec![(54, 104), (154, 254)]); // the selected take fills the gaps
        assert_eq!((lanes[2].label.as_str(), lanes[2].spans.len()), ("T9 (o)", 0));
        assert!(comp_lanes(&AdrCue::default(), 120, 254).is_empty());

        // the playhead shows only inside the strip
        assert_eq!(comp_playhead(&cue, 254, 2.0), Some(54));
        assert_eq!(comp_playhead(&cue, 254, 3.0), Some(154));
        assert_eq!(comp_playhead(&cue, 254, 1.9), None);
        assert_eq!(comp_playhead(&cue, 254, 4.0), None); // the right edge is outside
        assert_eq!(comp_playhead(&cue, 254, 4.1), None);

        // refresh getters: seconds combos round to ids 1..11, toggles pass through
        assert_eq!(seconds_combo_id(0.0), 1);
        assert_eq!(seconds_combo_id(1.4), 2);
        assert_eq!(seconds_combo_id(1.5), 3);
        assert_eq!(seconds_combo_id(10.0), 11);
        assert_eq!(seconds_combo_id(f64::MAX), i32::MAX);
        let st = AdrSettings { pre_roll: 2.0, post_roll: 0.5, beeps: true, streamer: false, punch: true, cycle: false, ..Default::default() };
        assert_eq!(
            settings_forward(&st),
            SettingsForward { pre_roll_id: 3, post_roll_id: 2, beeps: true, streamer: false, punch: true, cycle: false }
        );
    }

    #[test]
    fn adr_cue_table_paint_and_edit_settings() {
        // editSettings: an unchanged edit is suppressed, a changed one is kept whole
        let st = AdrSettings::default();
        assert_eq!(edit_settings(&st, |s| s.pre_roll = s.pre_roll), None);
        let changed = edit_settings(&st, |s| s.cycle = !s.cycle).expect("a change");
        assert_eq!(changed.cycle, !st.cycle);
        assert_eq!(changed.pre_roll, st.pre_roll);

        // paintRowBackground: selected wins over the stripe; the playhead bar only on the cue
        // at the playhead (in inclusive, out exclusive, as adr::cueAt)
        let cues = vec![
            AdrCue { r#in: 2.0, out: 4.0, ..Default::default() },
            AdrCue { r#in: 5.0, out: 7.0, status: adr::Status::Omit, ..Default::default() },
            AdrCue { r#in: 9.0, out: 11.0, ..Default::default() },
        ];
        assert_eq!(cue_row_paint(&cues, 0, true, 2.5), CueRowPaint { background: CueRowBackground::Selected, show_playhead_bar: true });
        assert_eq!(cue_row_paint(&cues, 1, false, 2.5), CueRowPaint { background: CueRowBackground::Odd, show_playhead_bar: false });
        assert_eq!(cue_row_paint(&cues, 2, false, 10.0), CueRowPaint { background: CueRowBackground::Even, show_playhead_bar: true });
        assert!(!cue_row_paint(&cues, 0, false, 4.0).show_playhead_bar); // out is exclusive
        assert!(!cue_row_paint(&cues, 1, false, 4.5).show_playhead_bar); // between cues: none
        // no row guard in the C++ fill: odd negative / out-of-range rows still stripe, never bar
        assert_eq!(cue_row_paint(&cues, -1, false, 2.5), CueRowPaint { background: CueRowBackground::Odd, show_playhead_bar: false });
        assert_eq!(cue_row_paint(&cues, 3, false, 2.5), CueRowPaint { background: CueRowBackground::Odd, show_playhead_bar: false });
        assert_eq!(cue_row_paint(&[], 0, false, 0.0), CueRowPaint { background: CueRowBackground::Even, show_playhead_bar: false });

        // paintCell: the columns, the out-of-range row, and the omit colour
        let settings = lynx_core::song::video::VideoSettings::default();
        let cues = vec![AdrCue {
            id: "C7".into(),
            r#in: 2.0,
            out: 4.5,
            character: "ANA".into(),
            line: "one\r\ntwo\nthree".into(),
            status: adr::Status::Recorded,
            takes: vec![AdrTake::default(), AdrTake::default()],
            ..Default::default()
        }];
        assert_eq!(cue_cell_paint(&cues, -1, 1, &settings), None);
        assert_eq!(cue_cell_paint(&cues, 1, 1, &settings), None);
        assert_eq!(cue_cell_paint(&[], 0, 1, &settings), None);
        let cell = |column| cue_cell_paint(&cues, 0, column, &settings).expect("row 0");
        assert_eq!(cell(1).text, "C7");
        assert_eq!(cell(2).text, "00:00:02:00");
        assert_eq!(cell(3).text, "00:00:04:12"); // 4.5 s at 25 fps = frame 112 -> :12 frames
        assert_eq!(cell(4).text, "ANA");
        assert_eq!(cell(5).text, "one  two three"); // each of \r and \n becomes a space
        assert_eq!(cell(6).text, "Recorded");
        assert_eq!(cell(7).text, "2");
        assert_eq!(cell(0).text, "");
        assert_eq!(cell(8).text, "");
        assert_eq!(cell(-1).text, "");
        assert!(!cell(1).disabled);
        // no takes: the count cell is empty; an omitted cue disables every cell's colour
        let cues = vec![AdrCue { status: adr::Status::Omit, ..Default::default() }];
        let p = cue_cell_paint(&cues, 0, 7, &settings).expect("row 0");
        assert_eq!((p.text.as_str(), p.disabled), ("", true));
        assert_eq!(cue_cell_paint(&cues, 0, 6, &settings).expect("row 0").text, "Omit");
    }
}

//! The ADR record cycle's engine side. Port of the execution of `AdrPanel::start` / `setMonitoring`
//! / `unsetMonitoring` / `finish` in `src/ui/AdrWindow.cpp`, behind a host trait.
//!
//! `adr_cycle` decides (the plans); this applies them: the transport, the record options, the
//! beeps channel and the guide's routing. The widgets and the timers stay in the host.
//! `collect_plan` groups the recorded clips into takes.

use lynx_core::adr::{self, AdrCue, AdrSettings, AdrTake, Status};
use lynx_core::song::project::PlayMode;

use crate::adr_cycle::{
    finish, monitor_plan, start, timer_tick, CycleState, FinishPlan, GuideRoute, Mode, MonitorPlan, RecordOptions, StartEnv,
    StartOutcome, TimerAction,
};

pub trait AudioEngine {
    fn stop(&mut self);
    fn record_options(&self) -> RecordOptions;
    fn set_record_options(&mut self, o: RecordOptions);
    fn is_insert_armed(&self, insert: i32) -> bool;
    fn arm_insert(&mut self, insert: i32, armed: bool);
    fn armed_inserts(&self) -> Vec<i32>;
    fn edit_loop_and_mode(&mut self, loop_region: (i64, i64), mode: PlayMode);
    fn set_recording(&mut self, on: bool);
    fn seek(&mut self, ticks: i64);
    fn start_playback(&mut self);
    fn play(&mut self);
    fn playlist_uids(&self) -> Vec<u64>;
    fn loop_region(&self) -> (i64, i64);
    fn play_mode(&self) -> PlayMode;
    fn current_cue(&self) -> Option<AdrCue>;
    fn settings(&self) -> AdrSettings;
    fn in_ticks(&self) -> i64;
    fn out_ticks(&self) -> i64;
    fn play_seek_ticks(&self) -> i64;
    // monitoring
    fn mixer_insert_exists(&self, insert: i32) -> bool;
    fn save_mixer_insert(&mut self, insert: i32) -> u64;
    fn restore_mixer_insert(&mut self, insert: i32, token: u64);
    fn set_insert_muted(&mut self, insert: i32, muted: bool);
    fn route_insert_to_output(&mut self, insert: i32, output: i32);
    fn claim_free_insert(&mut self) -> i32;
    // The beep WAV in the cache (made if needed); None when it cannot be.
    fn beep_file(&mut self, frequency: f64) -> Option<String>;
    fn add_beep_channel(&mut self, path: &str, mixer: i32, headphone: i32) -> i32;
    fn max_clip_track(&self) -> i32;
    fn ticks_for_seconds(&self, seconds: f64) -> i64;
    fn add_beep_clip(&mut self, channel: i32, track: i32, start: i64, length: i64) -> u64;
    fn remove_clip(&mut self, uid: u64);
    fn remove_channel(&mut self, channel: i32);
    fn channel_name(&self, channel: i32) -> String;
}

#[derive(Default)]
pub struct EngineCycle {
    pub state: CycleState,
    restore_guide: Option<u64>,
    restore_beep_insert: Option<u64>,
    beep_clips: Vec<u64>,
    beep_channel: i32,
    beep_insert: i32,
}

impl EngineCycle {
    pub fn new() -> Self {
        Self { beep_channel: -1, beep_insert: -1, ..Default::default() }
    }

    // A transport button: starts the cycle (or stops the engine when one runs).
    pub fn begin(&mut self, requested: Mode, host: &mut dyn AudioEngine) -> StartOutcome {
        let settings = host.settings();
        let env = StartEnv {
            current_cue: host.current_cue(),
            settings: settings.clone(),
            record_options: host.record_options(),
            loop_region: host.loop_region(),
            play_mode: host.play_mode(),
            playlist_uids: host.playlist_uids(),
            record_insert_armed: settings.record_insert > 0 && host.is_insert_armed(settings.record_insert),
            any_insert_armed: !host.armed_inserts().is_empty(),
            in_ticks: host.in_ticks(),
            out_ticks: host.out_ticks(),
            play_seek_ticks: host.play_seek_ticks(),
        };
        let outcome = start(&mut self.state, requested, &env);
        match &outcome {
            StartOutcome::AlreadyRunning => {
                host.stop();
                return outcome;
            }
            StartOutcome::Record { seek_ticks, loop_region, options, arm_insert } => {
                if *arm_insert > 0 && !host.is_insert_armed(*arm_insert) {
                    host.arm_insert(*arm_insert, true);
                }
                host.set_record_options(options.clone());
                host.edit_loop_and_mode(*loop_region, PlayMode::Song);
                host.set_recording(true);
                host.seek(*seek_ticks);
                host.start_playback();
            }
            StartOutcome::Playback { seek_ticks } => {
                host.edit_loop_and_mode(env.loop_region, PlayMode::Song);
                host.seek(*seek_ticks);
                host.play();
            }
            StartOutcome::NoCue | StartOutcome::NeedsArmedInsert => return outcome,
        }
        self.set_monitoring(host, requested);
        outcome
    }

    // The guide to the headphones only (rehearse / record) or muted (playback); the beeps on a
    // temporary track.
    pub fn set_monitoring(&mut self, host: &mut dyn AudioEngine, mode: Mode) {
        self.restore_guide = None;
        self.restore_beep_insert = None;
        self.beep_clips.clear();
        self.beep_channel = -1;
        let settings = host.settings();
        let beep_file = if mode != Mode::Playback && settings.beeps {
            host.beep_file(settings.beep_frequency)
        } else {
            None
        };
        let plan = monitor_plan(mode, &settings, beep_file.is_some(), self.state.cue.r#in);

        if settings.guide_insert > 0 && host.mixer_insert_exists(settings.guide_insert) {
            self.restore_guide = Some(host.save_mixer_insert(settings.guide_insert));
            match plan.guide {
                GuideRoute::Mute => host.set_insert_muted(settings.guide_insert, true),
                GuideRoute::ToOutput(o) => host.route_insert_to_output(settings.guide_insert, o),
                GuideRoute::None => {}
            }
        }
        let Some(times) = plan.beep else { return };
        let Some(path) = beep_file else { return };
        let mixer = host.claim_free_insert();
        if mixer > 0 && host.mixer_insert_exists(mixer) {
            self.restore_beep_insert = Some(host.save_mixer_insert(mixer));
            if let Some(o) = plan.beep_output {
                host.route_insert_to_output(mixer, o);
            }
        }
        self.beep_insert = mixer;
        self.beep_channel = host.add_beep_channel(&path, mixer, settings.headphone_output);
        let track = host.max_clip_track() + 1;
        let length = host.ticks_for_seconds(lynx_core::adr::BEEP_LENGTH).max(1);
        for t in times {
            let uid = host.add_beep_clip(self.beep_channel, track, host.ticks_for_seconds(t), length);
            self.beep_clips.push(uid);
        }
    }

    pub fn unset_monitoring(&mut self, host: &mut dyn AudioEngine) {
        let guide_insert = host.settings().guide_insert;
        if let Some(token) = self.restore_guide.take() {
            if guide_insert > 0 && host.mixer_insert_exists(guide_insert) {
                host.restore_mixer_insert(guide_insert, token);
            }
        }
        for uid in std::mem::take(&mut self.beep_clips) {
            host.remove_clip(uid);
        }
        if self.beep_channel >= 0 && host.channel_name(self.beep_channel) == "ADR beeps" {
            host.remove_channel(self.beep_channel);
            if let Some(token) = self.restore_beep_insert.take() {
                if self.beep_insert > 0 && host.mixer_insert_exists(self.beep_insert) {
                    host.restore_mixer_insert(self.beep_insert, token);
                }
            }
        }
        self.restore_beep_insert = None;
        self.beep_channel = -1;
    }

    // Ends the cycle: transport, options, monitoring, the insert, then collect the takes.
    pub fn finish(&mut self, host: &mut dyn AudioEngine) -> FinishPlan {
        let saved = self.state.saved_options.clone();
        let plan = finish(&mut self.state);
        if plan.stop_recording {
            host.set_recording(false);
        }
        host.set_record_options(saved);
        self.unset_monitoring(host);
        if plan.disarm_insert > 0 {
            host.arm_insert(plan.disarm_insert, false);
        }
        host.edit_loop_and_mode(plan.restore_loop, plan.restore_mode);
        plan
    }

    // The 30 Hz tick: stop at the end, finish when the transport stops.
    pub fn tick(&mut self, host: &mut dyn AudioEngine, playing: bool, now_seconds: f64) -> TimerAction {
        let action = timer_tick(&mut self.state, playing, now_seconds);
        match action {
            TimerAction::Stop => host.stop(),
            TimerAction::Finish => {
                self.finish(host);
            }
            TimerAction::None => {}
        }
        action
    }
}

// One recorded clip grouped into a take: the C++ `collectTakes`.
#[derive(Clone, Debug, PartialEq)]
pub struct CollectedTake {
    pub clip_index: usize,
    pub clip_uid: u64,
    pub channel: Option<i32>,
    pub take_number: i32,
    pub take_name: String,
    pub muted: bool,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct CollectPlan {
    pub muted_takes: Vec<u64>,
    pub takes: Vec<CollectedTake>,
    pub recorded: bool,
}

// Groups the fresh recorded clips into takes of `cue`: every older take is muted, the last pass
// plays, each clip gets a take number and name, and the cue turns Recorded. `next_uid` numbers
// clips whose uid is still 0.
pub fn collect_plan(song: &Song, cue: &AdrCue, fresh: &[usize], mut next_uid: u64) -> CollectPlan {
    if fresh.is_empty() {
        return CollectPlan::default(); // (the C++ returns before touching the cue)
    }
    let muted_takes = cue.takes.iter().map(|t| t.clip).collect();
    let mut planned = cue.clone();
    let mut takes = Vec::new();
    for (k, &i) in fresh.iter().enumerate() {
        let Some(clip) = song.playlist.get(i) else { continue };
        let clip_uid = if clip.uid == 0 {
            next_uid += 1;
            next_uid
        } else {
            clip.uid
        };
        let take_number = adr::next_take_number(&planned);
        let take_name = adr::take_name(&planned, take_number);
        let channel = if clip.channel >= 0 && (clip.channel as usize) < song.channels.size() { Some(clip.channel) } else { None };
        takes.push(CollectedTake {
            clip_index: i,
            clip_uid,
            channel,
            take_number,
            take_name: take_name.clone(),
            muted: k + 1 < fresh.len(),
        });
        planned.takes.push(AdrTake { number: take_number, name: take_name, clip: clip_uid, ..Default::default() });
        planned.selected = take_number;
    }
    planned.comp.clear();
    CollectPlan { muted_takes, recorded: planned.status == Status::Todo, takes }
}

// The beeps' clip times (what monitoring adds), for a cue.
pub fn beep_times(cue_in: f64) -> Vec<f64> {
    lynx_core::adr::beep_times(cue_in).into_iter().filter(|&t| t >= 0.0).collect()
}

// The monitoring plan on its own (the UI's test of the routing).
pub fn plan_for(mode: Mode, settings: &AdrSettings, beep_available: bool, cue_in: f64) -> MonitorPlan {
    monitor_plan(mode, settings, beep_available, cue_in)
}

// --- the concrete engine ---------------------------------------------------------------------------

use lynx_core::adr::AdrSession;
use lynx_core::song::channel::{ChannelDef, InstrumentKind};
use lynx_core::song::clip::{Clip, ClipKind};
use lynx_core::song::mixer::MixerTrack;
use lynx_core::song::project::OutputMode;
use lynx_core::song::Song;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Transport {
    pub playing: bool,
    pub recording: bool,
    pub playhead_ticks: i64,
}

// The ADR window's engine as this crate can hold it: the song, the ADR session, the transport and
// the inserts saved while monitoring. It is the real `AudioEngine` (the host wraps its AudioEngine).
pub struct SongEngine {
    pub song: Song,
    pub adr: AdrSession,
    pub transport: Transport,
    pub record_options: RecordOptions,
    pub armed: Vec<i32>,
    pub cache_dir: PathBuf,
    saved_inserts: Vec<(i32, u64, MixerTrack)>,
    next_token: u64,
    beep_files: Vec<String>,
}

impl SongEngine {
    pub fn new(song: Song, adr: AdrSession, cache_dir: PathBuf) -> Self {
        Self {
            song,
            adr,
            transport: Transport::default(),
            record_options: RecordOptions::default(),
            armed: Vec::new(),
            cache_dir,
            saved_inserts: Vec::new(),
            next_token: 1,
            beep_files: Vec::new(),
        }
    }

    pub fn current(&self) -> Option<&AdrCue> {
        if self.adr.current >= 0 && (self.adr.current as usize) < self.adr.cues.len() {
            Some(&self.adr.cues[self.adr.current as usize])
        } else {
            None
        }
    }

    // The beep files written to the cache.
    pub fn beep_files(&self) -> &[String] {
        &self.beep_files
    }

    fn ticks(&self, seconds: f64) -> i64 {
        lynx_core::song::video::videotrack::ticks_for_seconds(&self.song, seconds.max(0.0)).round() as i64
    }
}

impl AudioEngine for SongEngine {
    fn stop(&mut self) {
        self.transport.playing = false;
    }
    fn record_options(&self) -> RecordOptions {
        self.record_options.clone()
    }
    fn set_record_options(&mut self, o: RecordOptions) {
        self.record_options = o;
    }
    fn is_insert_armed(&self, insert: i32) -> bool {
        self.armed.contains(&insert)
    }
    fn arm_insert(&mut self, insert: i32, armed: bool) {
        if armed {
            if !self.armed.contains(&insert) {
                self.armed.push(insert);
            }
        } else {
            self.armed.retain(|&i| i != insert);
        }
    }
    fn armed_inserts(&self) -> Vec<i32> {
        self.armed.clone()
    }
    fn edit_loop_and_mode(&mut self, loop_region: (i64, i64), mode: PlayMode) {
        self.song.loop_start = loop_region.0;
        self.song.loop_end = loop_region.1;
        self.song.mode = mode;
    }
    fn set_recording(&mut self, on: bool) {
        self.transport.recording = on;
    }
    fn seek(&mut self, ticks: i64) {
        self.transport.playhead_ticks = ticks;
    }
    fn start_playback(&mut self) {
        self.transport.playing = true;
    }
    fn play(&mut self) {
        self.transport.playing = true;
    }
    fn playlist_uids(&self) -> Vec<u64> {
        self.song.playlist.iter().map(|c| c.uid).collect()
    }
    fn loop_region(&self) -> (i64, i64) {
        (self.song.loop_start, self.song.loop_end)
    }
    fn play_mode(&self) -> PlayMode {
        self.song.mode
    }
    fn current_cue(&self) -> Option<AdrCue> {
        self.current().cloned()
    }
    fn settings(&self) -> AdrSettings {
        self.adr.settings.clone()
    }
    fn in_ticks(&self) -> i64 {
        self.current().map(|c| self.ticks(c.r#in)).unwrap_or(0)
    }
    fn out_ticks(&self) -> i64 {
        self.current().map(|c| self.ticks(c.out)).unwrap_or(0)
    }
    fn play_seek_ticks(&self) -> i64 {
        match self.current() {
            Some(c) => self.ticks(c.r#in - self.adr.settings.pre_roll),
            None => 0,
        }
    }
    fn mixer_insert_exists(&self, insert: i32) -> bool {
        insert >= 0 && (insert as usize) < self.song.mixer.size()
    }
    fn save_mixer_insert(&mut self, insert: i32) -> u64 {
        let token = self.next_token;
        self.next_token += 1;
        self.saved_inserts.push((insert, token, self.song.mixer[insert as usize].clone()));
        token
    }
    fn restore_mixer_insert(&mut self, insert: i32, token: u64) {
        if let Some(i) = self.saved_inserts.iter().position(|(t, k, _)| *t == insert && *k == token) {
            let (_, _, track) = self.saved_inserts.remove(i);
            if (insert as usize) < self.song.mixer.size() {
                self.song.mixer[insert as usize] = track;
            }
        }
    }
    fn set_insert_muted(&mut self, insert: i32, muted: bool) {
        if (insert as usize) < self.song.mixer.size() {
            self.song.mixer[insert as usize].muted = muted;
        }
    }
    fn route_insert_to_output(&mut self, insert: i32, output: i32) {
        if (insert as usize) < self.song.mixer.size() {
            let m = &mut self.song.mixer[insert as usize];
            m.to_master = false;
            m.sends.clear();
            m.output_channel = output;
            m.output_mode = OutputMode::Stereo;
        }
    }
    fn claim_free_insert(&mut self) -> i32 {
        self.song.claim_free_insert()
    }
    fn beep_file(&mut self, frequency: f64) -> Option<String> {
        let _ = std::fs::create_dir_all(&self.cache_dir);
        let path = self.cache_dir.join(format!("beep-{}.wav", frequency.round() as i32));
        if !path.exists() {
            std::fs::write(&path, crate::adr_align::beep_wav(frequency)).ok()?;
        }
        let p = path.to_string_lossy().into_owned();
        if !self.beep_files.contains(&p) {
            self.beep_files.push(p.clone());
        }
        Some(p)
    }
    fn add_beep_channel(&mut self, path: &str, mixer: i32, _headphone: i32) -> i32 {
        let ch = ChannelDef {
            name: "ADR beeps".into(),
            instrument: InstrumentKind::AudioClip,
            sample_path: path.to_string(),
            mixer_track: mixer,
            ..Default::default()
        };
        self.song.channels.push(ch);
        self.song.channels.size() as i32 - 1
    }
    fn max_clip_track(&self) -> i32 {
        self.song.playlist.iter().map(|c| c.track).max().unwrap_or(-1)
    }
    fn ticks_for_seconds(&self, seconds: f64) -> i64 {
        self.ticks(seconds)
    }
    fn add_beep_clip(&mut self, channel: i32, track: i32, start: i64, length: i64) -> u64 {
        let uid = self.song.playlist.iter().map(|c| c.uid).max().unwrap_or(0) + 1;
        self.song.playlist.push(Clip {
            kind: ClipKind::Audio,
            channel,
            track,
            start,
            length: length.max(1),
            uid,
            ..Default::default()
        });
        uid
    }
    fn remove_clip(&mut self, uid: u64) {
        let mut kept = Vec::new();
        for c in self.song.playlist.iter() {
            if c.uid != uid {
                kept.push(c.clone());
            }
        }
        self.song.playlist = kept.into();
    }
    fn remove_channel(&mut self, channel: i32) {
        self.song.remove_channel(channel);
    }
    fn channel_name(&self, channel: i32) -> String {
        if channel >= 0 && (channel as usize) < self.song.channels.size() {
            self.song.channels[channel as usize].name.clone()
        } else {
            String::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[derive(Default)]
    struct FakeEngine {
        calls: Vec<String>,
        armed: Vec<i32>,
        recording: bool,
        options: RecordOptions,
        loop_region: (i64, i64),
        mode: PlayMode,
        cue: Option<AdrCue>,
        settings: AdrSettings,
        inserts: BTreeMap<i32, String>,
        beep_clips: Vec<(i32, i32, i64, i64)>,
        channels: BTreeMap<i32, String>,
        next_uid: u64,
        claim_insert: i32,
        no_beep_file: bool,
    }

    impl FakeEngine {
        fn with_cue() -> Self {
            Self {
                cue: Some(AdrCue { id: "A".into(), r#in: 1.0, out: 3.0, ..Default::default() }),
                settings: AdrSettings::default(),
                inserts: [(1, "guide".to_string()), (2, "mic".to_string()), (3, "free".to_string())].into(),
                claim_insert: 3,
                ..Default::default()
            }
        }
    }

    impl AudioEngine for FakeEngine {
        fn stop(&mut self) {
            self.calls.push("stop".into());
        }
        fn record_options(&self) -> RecordOptions {
            self.options.clone()
        }
        fn set_record_options(&mut self, o: RecordOptions) {
            self.options = o;
            self.calls.push("options".into());
        }
        fn is_insert_armed(&self, insert: i32) -> bool {
            self.armed.contains(&insert)
        }
        fn arm_insert(&mut self, insert: i32, armed: bool) {
            if armed {
                self.armed.push(insert);
            } else {
                self.armed.retain(|&i| i != insert);
            }
            self.calls.push(format!("arm {insert} {armed}"));
        }
        fn armed_inserts(&self) -> Vec<i32> {
            self.armed.clone()
        }
        fn edit_loop_and_mode(&mut self, loop_region: (i64, i64), mode: PlayMode) {
            self.loop_region = loop_region;
            self.mode = mode;
            self.calls.push(format!("loop {loop_region:?} {mode:?}"));
        }
        fn set_recording(&mut self, on: bool) {
            self.recording = on;
            self.calls.push(format!("recording {on}"));
        }
        fn seek(&mut self, ticks: i64) {
            self.calls.push(format!("seek {ticks}"));
        }
        fn start_playback(&mut self) {
            self.calls.push("start_playback".into());
        }
        fn play(&mut self) {
            self.calls.push("play".into());
        }
        fn playlist_uids(&self) -> Vec<u64> {
            vec![1, 2]
        }
        fn loop_region(&self) -> (i64, i64) {
            self.loop_region
        }
        fn play_mode(&self) -> PlayMode {
            self.mode
        }
        fn current_cue(&self) -> Option<AdrCue> {
            self.cue.clone()
        }
        fn settings(&self) -> AdrSettings {
            self.settings.clone()
        }
        fn in_ticks(&self) -> i64 {
            100
        }
        fn out_ticks(&self) -> i64 {
            200
        }
        fn play_seek_ticks(&self) -> i64 {
            75
        }
        fn mixer_insert_exists(&self, insert: i32) -> bool {
            self.inserts.contains_key(&insert)
        }
        fn save_mixer_insert(&mut self, insert: i32) -> u64 {
            self.calls.push(format!("save {insert}"));
            insert as u64 * 10
        }
        fn restore_mixer_insert(&mut self, insert: i32, token: u64) {
            self.calls.push(format!("restore {insert} {token}"));
        }
        fn set_insert_muted(&mut self, insert: i32, muted: bool) {
            self.calls.push(format!("mute {insert} {muted}"));
        }
        fn route_insert_to_output(&mut self, insert: i32, output: i32) {
            self.calls.push(format!("route {insert} {output}"));
        }
        fn claim_free_insert(&mut self) -> i32 {
            self.claim_insert
        }
        fn beep_file(&mut self, frequency: f64) -> Option<String> {
            if self.no_beep_file {
                return None;
            }
            Some(format!("/cache/beep-{frequency}.wav"))
        }
        fn add_beep_channel(&mut self, path: &str, mixer: i32, headphone: i32) -> i32 {
            self.calls.push(format!("beep channel {path} {mixer} {headphone}"));
            self.channels.insert(4, "ADR beeps".into());
            4
        }
        fn max_clip_track(&self) -> i32 {
            2
        }
        fn ticks_for_seconds(&self, seconds: f64) -> i64 {
            (seconds * 960.0).round() as i64
        }
        fn add_beep_clip(&mut self, channel: i32, track: i32, start: i64, length: i64) -> u64 {
            self.next_uid += 1;
            self.beep_clips.push((channel, track, start, length));
            self.next_uid
        }
        fn remove_clip(&mut self, uid: u64) {
            self.calls.push(format!("remove clip {uid}"));
        }
        fn remove_channel(&mut self, channel: i32) {
            self.calls.push(format!("remove channel {channel}"));
        }
        fn channel_name(&self, channel: i32) -> String {
            self.channels.get(&channel).cloned().unwrap_or_default()
        }
    }

    #[test]
    fn recording_starts_and_ends() {
        let mut host = FakeEngine::with_cue();
        host.settings.record_insert = 2;
        host.settings.guide_insert = 1;
        host.settings.headphone_output = 1;
        let mut cycle = EngineCycle::new();
        match cycle.begin(Mode::Record, &mut host) {
            StartOutcome::Record { seek_ticks, loop_region, arm_insert, .. } => {
                assert_eq!(seek_ticks, 100);
                assert_eq!(loop_region, (100, 200));
                assert_eq!(arm_insert, 2);
            }
            other => panic!("{other:?}"),
        }
        assert!(host.recording && host.armed.contains(&2));
        assert_eq!(host.loop_region, (100, 200));
        assert!(host.calls.contains(&"start_playback".to_string()));
        // the guide went to the headphones; the beeps on a new track
        assert!(host.calls.contains(&"route 1 1".to_string()));
        assert_eq!(host.beep_clips.len(), 1); // only the 0 s beep is not before the song
        assert_eq!(host.beep_clips[0].1, 3);
        // recording does not stop at the cue's end (the loop does), it finishes when the transport stops
        assert_eq!(cycle.tick(&mut host, true, 10.0), TimerAction::None);
        assert_eq!(cycle.tick(&mut host, false, 10.0), TimerAction::Finish);
        assert!(!host.recording);
        assert!(host.armed.is_empty());
        assert!(host.calls.iter().any(|c| c.starts_with("restore 1")));
        assert!(host.calls.iter().any(|c| c == "remove channel 4"));
        assert!(host.calls.iter().any(|c| c.starts_with("remove clip")));
    }

    #[test]
    fn playback_mutes_the_guide_and_needs_no_beeps() {
        let mut host = FakeEngine::with_cue();
        host.settings.guide_insert = 1;
        let mut cycle = EngineCycle::new();
        assert_eq!(cycle.begin(Mode::Playback, &mut host), StartOutcome::Playback { seek_ticks: 75 });
        assert!(host.calls.contains(&"play".to_string()));
        assert!(host.calls.contains(&"mute 1 true".to_string()));
        assert!(host.beep_clips.is_empty());
        // playback stops at the cue's end
        assert_eq!(cycle.tick(&mut host, true, 10.0), TimerAction::Stop);
        assert!(host.calls.contains(&"stop".to_string()));
        cycle.unset_monitoring(&mut host);
        assert!(host.calls.iter().any(|c| c.starts_with("restore 1")));
    }

    #[test]
    fn already_running_stops_and_no_cue_does_nothing() {
        let mut host = FakeEngine::with_cue();
        let mut cycle = EngineCycle::new();
        cycle.state.mode = Mode::Rehearse;
        assert_eq!(cycle.begin(Mode::Record, &mut host), StartOutcome::AlreadyRunning);
        assert!(host.calls.contains(&"stop".to_string()));
        let mut empty = FakeEngine::default();
        let mut cycle = EngineCycle::new();
        assert_eq!(cycle.begin(Mode::Playback, &mut empty), StartOutcome::NoCue);
        assert!(empty.calls.is_empty());
    }

    #[test]
    fn the_concrete_engine_runs_a_cycle() {
        use lynx_core::adr::AdrSession;
        use lynx_core::song::Song;
        let dir = std::env::temp_dir().join(format!("lynx-ui-p-beeps-{}", std::process::id()));
        let mut adr = AdrSession::default();
        adr.cues = vec![AdrCue { id: "A".into(), r#in: 5.0, out: 7.0, ..Default::default() }];
        adr.current = 0;
        adr.settings.guide_insert = 1;
        adr.settings.record_insert = 2;
        adr.settings.headphone_output = 0;
        let mut host = SongEngine::new(Song::make_default(), adr, dir.clone());
        host.song.bpm = 120.0;
        let before_guide = host.song.mixer[1].clone();

        let mut cycle = EngineCycle::new();
        match cycle.begin(Mode::Record, &mut host) {
            StartOutcome::Record { .. } => {}
            other => panic!("{other:?}"),
        }
        assert!(host.transport.recording && host.transport.playing);
        assert!(host.armed.contains(&2));
        assert_eq!(host.song.mode, PlayMode::Song);
        assert_eq!(host.song.loop_start, host.in_ticks());
        // the guide goes to output 0
        assert!(!host.song.mixer[1].to_master);
        // the beep channel and three clips (cue in at 5 s: 2, 3 and 4 s)
        let beep_channel = host.song.channels.size() as i32 - 1;
        assert_eq!(host.channel_name(beep_channel), "ADR beeps");
        assert_eq!(host.song.playlist.iter().filter(|c| c.channel == beep_channel).count(), 3);
        // the beep WAV was written
        let path = host.beep_files()[0].clone();
        let wav = std::fs::read(&path).unwrap();
        assert_eq!(crate::adr_align::read_wav_24bit_mono(&wav).unwrap().len(), 1920);

        assert_eq!(cycle.tick(&mut host, true, 1.0), TimerAction::None);
        assert_eq!(cycle.tick(&mut host, false, 10.0), TimerAction::Finish);
        assert!(!host.transport.recording);
        assert!(!host.armed.contains(&2));
        assert_eq!(host.song.mixer[1], before_guide); // the guide's routing is back
        assert_eq!(host.channel_name(beep_channel), ""); // the beep channel is gone
        assert!(host.song.playlist.iter().all(|c| c.channel != beep_channel));
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn record_arm_and_monitoring_edges() {
        // the insert is already armed by someone else: nothing to arm
        let mut host = FakeEngine::with_cue();
        host.settings.record_insert = 2;
        host.armed = vec![2];
        let mut cycle = EngineCycle::new();
        match cycle.begin(Mode::Record, &mut host) {
            StartOutcome::Record { arm_insert, .. } => assert_eq!(arm_insert, -1), // armed already
            other => panic!("{other:?}"),
        }
        assert!(!host.calls.iter().any(|c| c == "arm 2 true"));

        // no insert chosen and none armed: stop before the transport or monitoring
        let mut empty = FakeEngine::with_cue();
        empty.settings.record_insert = -1;
        let mut cycle = EngineCycle::new();
        assert_eq!(cycle.begin(Mode::Record, &mut empty), StartOutcome::NeedsArmedInsert);
        assert!(empty.calls.is_empty());
        assert_eq!(empty.beep_clips.len(), 0);

        // a guide insert that does not exist is not saved or routed
        let mut missing = FakeEngine::with_cue();
        missing.settings.guide_insert = 9;
        missing.settings.record_insert = 2;
        let mut cycle = EngineCycle::new();
        let _ = cycle.begin(Mode::Rehearse, &mut missing);
        assert!(!missing.calls.iter().any(|c| c.starts_with("save 9") || c.starts_with("route 9")));

        // no headphone output: the beeps still play, but on no output
        let mut phones = FakeEngine::with_cue();
        phones.settings.guide_insert = 1;
        phones.settings.record_insert = 2;
        phones.settings.headphone_output = -1;
        let mut cycle = EngineCycle::new();
        let _ = cycle.begin(Mode::Rehearse, &mut phones);
        assert_eq!(phones.beep_clips.len(), 1);
        assert!(!phones.calls.iter().any(|c| c.starts_with("route 3")));

        // the beep channel renamed by the user stays; its insert is not restored
        let mut kept = FakeEngine::with_cue();
        kept.settings.guide_insert = 1;
        kept.settings.record_insert = 2;
        kept.settings.headphone_output = 0;
        let mut cycle = EngineCycle::new();
        let _ = cycle.begin(Mode::Rehearse, &mut kept);
        kept.channels.insert(4, "renamed".into());
        cycle.unset_monitoring(&mut kept);
        assert!(!kept.calls.iter().any(|c| c == "remove channel 4"));
        assert!(!kept.calls.iter().any(|c| c.starts_with("restore 3")));

        // finishing a rehearsal restores the options but does not stop recording or disarm
        let mut host = FakeEngine::with_cue();
        host.armed = vec![2];
        host.recording = true;
        let mut cycle = EngineCycle::new();
        cycle.state.mode = Mode::Rehearse;
        let plan = cycle.finish(&mut host);
        assert!(!plan.stop_recording && plan.disarm_insert == -1);
        assert!(!host.calls.iter().any(|c| c == "recording false"));
        assert!(host.calls.iter().any(|c| c == "options"));
    }

    #[test]
    fn fresh_recorded_clips_are_grouped_into_takes() {
        use lynx_core::adr::{AdrCompPart, AdrTake};
        use lynx_core::song::channel::ChannelDef;
        use lynx_core::song::clip::Clip;

        let mut song = Song::make_default();
        song.channels.push(ChannelDef { name: "mic".into(), ..Default::default() });
        song.playlist.push(Clip { uid: 1, channel: 0, ..Default::default() });
        song.playlist.push(Clip { uid: 0, channel: 0, ..Default::default() });
        song.playlist.push(Clip { uid: 9, channel: 99, ..Default::default() });
        let cue = AdrCue {
            id: "A".into(),
            r#in: 0.0,
            out: 2.0,
            takes: vec![AdrTake { number: 1, clip: 1, ..Default::default() }],
            comp: vec![AdrCompPart { from: 0.0, to: 1.0, take: 1 }],
            ..Default::default()
        };
        let plan = collect_plan(&song, &cue, &[1, 2], 100);
        assert_eq!(plan.muted_takes, vec![1]);
        assert_eq!(plan.takes.len(), 2);
        assert_eq!(plan.takes[0].clip_uid, 101); // the zero uid is numbered
        assert_eq!(plan.takes[0].take_number, 2);
        assert_eq!(plan.takes[0].take_name, "A_T2");
        assert_eq!(plan.takes[0].channel, Some(0));
        assert!(plan.takes[0].muted); // the last pass plays
        assert_eq!(plan.takes[1].clip_uid, 9);
        assert_eq!(plan.takes[1].take_number, 3);
        assert_eq!(plan.takes[1].take_name, "A_T3");
        assert_eq!(plan.takes[1].channel, None);
        assert!(!plan.takes[1].muted);
        assert!(plan.recorded);

        // an already recorded cue keeps its status; a missing index is skipped
        let mut recorded = cue.clone();
        recorded.status = Status::Approved;
        let plan = collect_plan(&song, &recorded, &[99], 0);
        assert!(!plan.recorded);
        assert!(plan.takes.is_empty());

        // no fresh clips: nothing is touched (the C++ returns before the edit)
        let plan = collect_plan(&song, &cue, &[], 0);
        assert!(plan.muted_takes.is_empty());
        assert!(plan.takes.is_empty());
        assert!(!plan.recorded);
    }

    #[test]
    fn a_record_cycle_restores_the_loop_and_disarms_its_insert() {
        let mut host = FakeEngine::with_cue();
        host.settings.record_insert = 2;
        host.settings.guide_insert = 1;
        host.settings.headphone_output = 0;
        let mut cycle = EngineCycle::new();
        let _ = cycle.begin(Mode::Record, &mut host);
        assert!(host.armed.contains(&2));
        let plan = cycle.finish(&mut host);
        assert!(plan.stop_recording);
        assert_eq!(plan.disarm_insert, 2);
        assert!(!host.armed.contains(&2));
        // the saved loop and mode are put back, and both inserts (guide, beeps) are restored
        assert!(host.calls.iter().any(|c| c.starts_with("loop (0, 0)")));
        assert!(host.calls.contains(&"restore 1 10".to_string()));
        assert!(host.calls.contains(&"restore 3 30".to_string()));
    }

    #[test]
    fn no_beep_wav_means_no_beep_channel_or_clips() {
        let mut host = FakeEngine::with_cue();
        host.no_beep_file = true;
        host.settings.guide_insert = 1;
        host.settings.record_insert = 2;
        host.settings.headphone_output = 0;
        let mut cycle = EngineCycle::new();
        let _ = cycle.begin(Mode::Rehearse, &mut host);
        assert!(host.beep_clips.is_empty());
        assert!(!host.calls.iter().any(|c| c.starts_with("beep channel")));
        // the guide is still routed
        assert!(host.calls.contains(&"route 1 0".to_string()));
    }

    #[test]
    fn a_free_insert_that_does_not_exist_is_not_routed() {
        let mut host = FakeEngine::with_cue();
        host.claim_insert = 9;
        host.settings.guide_insert = 1;
        host.settings.record_insert = 2;
        host.settings.headphone_output = 0;
        let mut cycle = EngineCycle::new();
        let _ = cycle.begin(Mode::Rehearse, &mut host);
        // the beeps are still made, on the channel, but there is no insert to save or route
        assert_eq!(host.beep_clips.len(), 1);
        assert!(!host.calls.iter().any(|c| c.starts_with("save 9") || c.starts_with("route 9")));
    }

    #[test]
    fn record_arms_the_chosen_insert_even_when_another_is_armed() {
        let mut host = FakeEngine::with_cue();
        host.settings.record_insert = 2;
        host.armed = vec![1];
        let mut cycle = EngineCycle::new();
        match cycle.begin(Mode::Record, &mut host) {
            StartOutcome::Record { arm_insert, .. } => assert_eq!(arm_insert, 2),
            other => panic!("{other:?}"),
        }
        assert!(host.armed.contains(&2));
        assert!(host.calls.contains(&"arm 2 true".to_string()));
    }

    #[test]
    fn the_beep_wav_is_written_once_per_frequency() {
        use lynx_core::adr::AdrSession;
        use lynx_core::song::Song;
        let dir = std::env::temp_dir().join(format!("lynx-ui-p-beepfile-{}", std::process::id()));
        let mut host = SongEngine::new(Song::make_default(), AdrSession::default(), dir.clone());
        // the file name has the rounded frequency
        let p1 = host.beep_file(1000.4).unwrap();
        assert!(p1.ends_with("beep-1000.wav"));
        // the same frequency again: one file, listed once
        assert_eq!(host.beep_file(1000.0).unwrap(), p1);
        assert_eq!(host.beep_files().len(), 1);
        let wav = std::fs::read(&p1).unwrap();
        assert_eq!(crate::adr_align::read_wav_24bit_mono(&wav).unwrap().len(), 1920);
        // an existing file is kept as it is
        std::fs::write(&p1, b"keep").unwrap();
        assert_eq!(host.beep_file(1000.0).unwrap(), p1);
        assert_eq!(std::fs::read(&p1).unwrap(), b"keep");
        // another frequency: another file
        let p2 = host.beep_file(500.0).unwrap();
        assert_ne!(p1, p2);
        assert_eq!(host.beep_files().len(), 2);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn the_play_seek_takes_off_the_pre_roll_and_no_cue_is_zero() {
        use lynx_core::adr::AdrSession;
        use lynx_core::song::video::videotrack;
        use lynx_core::song::Song;
        let mut song = Song::make_default();
        song.bpm = 120.0;
        let mut adr = AdrSession::default();
        adr.cues = vec![AdrCue { id: "A".into(), r#in: 5.0, out: 7.0, ..Default::default() }];
        adr.current = 0;
        adr.settings.pre_roll = 2.0;
        let host = SongEngine::new(song.clone(), adr, std::env::temp_dir());
        assert_eq!(host.in_ticks(), videotrack::ticks_for_seconds(&song, 5.0).round() as i64);
        assert_eq!(host.out_ticks(), videotrack::ticks_for_seconds(&song, 7.0).round() as i64);
        assert_eq!(host.play_seek_ticks(), videotrack::ticks_for_seconds(&song, 3.0).round() as i64);
        // the pre-roll never seeks before the song
        let mut early = AdrSession::default();
        early.cues = vec![AdrCue { id: "A".into(), r#in: 0.5, out: 2.0, ..Default::default() }];
        early.current = 0;
        early.settings.pre_roll = 2.0;
        assert_eq!(SongEngine::new(song, early, std::env::temp_dir()).play_seek_ticks(), 0);
        // no current cue: all zero
        let mut none = AdrSession::default();
        none.current = 3;
        let host = SongEngine::new(Song::make_default(), none, std::env::temp_dir());
        assert_eq!((host.in_ticks(), host.out_ticks(), host.play_seek_ticks()), (0, 0, 0));
    }
}

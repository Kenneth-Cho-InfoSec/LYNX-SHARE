//! The Song itself: every project's model. Port of the `Song` struct of `Song.h`.

use crate::adr::AdrSession;
use crate::cowvector::CowVector;

use super::automation::*;
use super::channel::*;
use super::clip::{Clip, ClipKind};
use super::links::*;
use super::marker::Marker;
use super::meter::{Meter, MAX_MIXER_TRACKS, PPQ, TICKS_PER_STEP, UNITY_FADER};
use super::mixer::*;
use super::pattern::Pattern;
use super::playlist::PlaylistTrack;
use super::project::*;
use super::tempomap;
use super::values::*;
use super::video::{VideoSettings, VideoTrack};
use crate::midigen;

// One arrangement's scale highlighting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScaleHighlight {
    pub scale: i32,
    pub root: i32,
}

impl Default for ScaleHighlight {
    fn default() -> Self {
        Self { scale: -2, root: 0 }
    }
}

// A target's initial value, reset when the song starts playing in song mode.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InitialValue {
    pub target: AutomationTarget,
    pub value: f32,
}

impl Default for InitialValue {
    fn default() -> Self {
        Self { target: AutomationTarget::default(), value: 0.0 }
    }
}

// The Fruity Send slots of an insert that send to another existing insert.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SlotSendTap {
    pub slot: i32,
    pub target: i32,
    pub output: i32,
    pub after_slot: bool,
}

pub const MAX_PLUGIN_CONNECTIONS: usize = MAX_SLOT_SENDS as usize;

// A hosted effect's Processing › Connections as the engine plays them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlotConnections {
    pub routed: bool,
    pub main_source: i32,
    pub side_source: i32,
    pub outputs: [i32; MAX_PLUGIN_CONNECTIONS],
}

impl Default for SlotConnections {
    fn default() -> Self {
        Self { routed: false, main_source: -1, side_source: -1, outputs: [-1; MAX_PLUGIN_CONNECTIONS] }
    }
}

#[derive(Clone, Debug)]
pub struct Song {
    pub bpm: f64,
    pub beats_per_bar: i32,
    pub fl_automation_ppq: i32,
    pub beat_unit: i32,
    pub swing: f32,
    pub chance_seed: u32,
    pub channel_groups: Vec<String>,
    pub master_pitch: f32,
    pub main_volume: f32,
    pub info: ProjectInfo,
    pub master_look: MasterLookSettings,
    pub tracker: TrackerSettings,
    pub project_id: String,
    pub next_uid: u64,
    pub session: SessionInfo,
    pub channels: CowVector<ChannelDef>,
    pub patterns: Vec<Pattern>,
    pub current_pattern: i32,
    pub playlist: CowVector<Clip>,
    pub pattern_blocks_on: bool,
    pub blocks: Vec<PatternBlock>,
    pub mode: PlayMode,
    pub loop_start: i64,
    pub loop_end: i64,
    pub loop_off: bool,
    pub track_range: TrackRange,
    pub automation_write_mode: i32,
    pub tempo_view_low: f64,
    pub tempo_view_high: f64,
    pub arrangements: Vec<Arrangement>,
    pub current_arrangement: i32,
    pub performance_mode: bool,
    pub automation_chunks: bool,
    pub clip_grid: Option<ClipGrid>,
    pub grooves: GroovePool,
    pub crossfader: f32,
    pub crossfade_curve: i32,
    pub mixer: CowVector<MixerTrack>,
    pub vcas: Vec<Vca>,
    pub mix_snapshots: Vec<MixSnapshot>,
    pub mix_snapshot_current: i32,
    pub mix_snapshot_previous: i32,
    pub substitutes_bypassed: bool,
    pub clean_mixer: bool,
    pub auto_crossfades: bool,
    pub link_tracks_to_mixer: bool,
    pub soundfont_mod_base_real: bool,
    pub comp_crossfade_ms: f32,
    pub audition_lane: i32,
    pub audition_comp: i32,
    pub play_truncated_notes: bool,
    pub mute_runs_effects: bool,
    pub slide_note_props: bool,
    pub export_markers: bool,
    pub pattern_clip_takeover: bool,
    pub muted_inserts_skip: bool,
    pub fast_declick: bool,
    pub pan_triangular: bool,
    pub fl_plugin_levels: bool,
    pub fl_trial_saved: bool,
    pub auto_pdc: bool,
    pub compensate_automations: bool,
    pub compensate_mixer_levels: bool,
    pub scene_tempo_hold: bool,
    pub time_signature_mode: bool,
    pub scale_highlight: ScaleHighlight,
    pub keyboard_chords: Vec<KeyboardChord>,
    pub midi_generate: midigen::Settings,
    pub data_folder: String,
    pub automations: CowVector<Automation>,
    pub clip_envelopes: Vec<ClipEnvelope>,
    pub clip_notes: Vec<String>,
    pub modulators: Vec<Modulator>,
    pub ara_documents: Vec<AraDocumentArchive>,
    pub playlist_tracks: Vec<PlaylistTrack>,
    pub playlist_row_height: i32,
    pub video_tracks: Vec<VideoTrack>,
    pub video: VideoSettings,
    pub adr: AdrSession,
    pub midi_links: Vec<MidiLink>,
    pub remote_mappings: Vec<RemoteMapping>,
    pub initial_values: Vec<InitialValue>,
}

impl Default for Song {
    fn default() -> Self {
        Self {
            bpm: 130.0,
            beats_per_bar: 4,
            fl_automation_ppq: 0,
            beat_unit: 4,
            swing: 0.0,
            chance_seed: 0,
            channel_groups: Vec::new(),
            master_pitch: 0.0,
            main_volume: UNITY_FADER,
            info: ProjectInfo::default(),
            master_look: MasterLookSettings::default(),
            tracker: TrackerSettings::default(),
            project_id: String::new(),
            next_uid: 0,
            session: SessionInfo::default(),
            channels: CowVector::new(),
            patterns: Vec::new(),
            current_pattern: 0,
            playlist: CowVector::new(),
            pattern_blocks_on: false,
            blocks: Vec::new(),
            mode: PlayMode::Pattern,
            loop_start: 0,
            loop_end: 0,
            loop_off: false,
            track_range: TrackRange::default(),
            automation_write_mode: 0,
            tempo_view_low: 0.0,
            tempo_view_high: 0.0,
            arrangements: vec![Arrangement::default()],
            current_arrangement: 0,
            performance_mode: false,
            automation_chunks: false,
            clip_grid: None,
            grooves: GroovePool::default(),
            crossfader: 0.0,
            crossfade_curve: 2,
            mixer: CowVector::new(),
            vcas: Vec::new(),
            mix_snapshots: Vec::new(),
            mix_snapshot_current: -1,
            mix_snapshot_previous: -1,
            substitutes_bypassed: false,
            clean_mixer: false,
            auto_crossfades: false,
            link_tracks_to_mixer: false,
            soundfont_mod_base_real: true,
            comp_crossfade_ms: Self::DEFAULT_COMP_CROSSFADE_MS,
            audition_lane: -1,
            audition_comp: -1,
            play_truncated_notes: false,
            mute_runs_effects: false,
            slide_note_props: false,
            export_markers: false,
            pattern_clip_takeover: false,
            muted_inserts_skip: false,
            fast_declick: false,
            pan_triangular: false,
            fl_plugin_levels: false,
            fl_trial_saved: false,
            auto_pdc: true,
            compensate_automations: true,
            compensate_mixer_levels: true,
            scene_tempo_hold: false,
            time_signature_mode: false,
            scale_highlight: ScaleHighlight::default(),
            keyboard_chords: Vec::new(),
            midi_generate: midigen::Settings::default(),
            data_folder: String::new(),
            automations: CowVector::new(),
            clip_envelopes: Vec::new(),
            clip_notes: Vec::new(),
            modulators: Vec::new(),
            ara_documents: Vec::new(),
            playlist_tracks: Vec::new(),
            playlist_row_height: Self::FL_DEFAULT_ROW_HEIGHT,
            video_tracks: Vec::new(),
            video: VideoSettings::default(),
            adr: AdrSession::default(),
            midi_links: Vec::new(),
            remote_mappings: Vec::new(),
            initial_values: Vec::new(),
        }
    }
}

impl Song {
    pub const FL_DEFAULT_ROW_HEIGHT: i32 = 48;
    pub const LEGACY_ROW_HEIGHT: i32 = 38;
    pub const DEFAULT_COMP_CROSSFADE_MS: f32 = 5.0;

    // ---- meter and loop ----

    pub fn meter(&self) -> Meter {
        Meter::new(self.beats_per_bar, self.beat_unit)
    }
    pub fn bar_ticks(&self) -> i64 {
        self.meter().bar()
    }
    pub fn beat_ticks(&self) -> i64 {
        self.meter().beat()
    }
    pub fn has_loop(&self) -> bool {
        self.loop_end > self.loop_start
    }
    pub fn loop_plays(&self) -> bool {
        self.has_loop() && !self.loop_off
    }

    // ---- arrangements ----

    fn ensure_arrangement(&mut self) {
        if self.arrangements.is_empty() {
            self.arrangements.push(Arrangement::default());
        }
    }

    fn current_arrangement_index(&self) -> usize {
        self.current_arrangement.clamp(0, self.arrangements.len() as i32 - 1) as usize
    }

    pub fn markers(&mut self) -> &mut Vec<Marker> {
        self.ensure_arrangement();
        let i = self.current_arrangement_index();
        &mut self.arrangements[i].markers
    }
    pub fn markers_ref(&self) -> &[Marker] {
        if self.arrangements.is_empty() {
            return &[];
        }
        &self.arrangements[self.current_arrangement_index()].markers
    }
    pub fn sections(&mut self) -> &mut Vec<SongSection> {
        self.ensure_arrangement();
        let i = self.current_arrangement_index();
        &mut self.arrangements[i].sections
    }
    pub fn sections_ref(&self) -> &[SongSection] {
        if self.arrangements.is_empty() {
            return &[];
        }
        &self.arrangements[self.current_arrangement_index()].sections
    }
    pub fn chords(&mut self) -> &mut Vec<SongChord> {
        self.ensure_arrangement();
        let i = self.current_arrangement_index();
        &mut self.arrangements[i].chords
    }
    pub fn chords_ref(&self) -> &[SongChord] {
        if self.arrangements.is_empty() {
            return &[];
        }
        &self.arrangements[self.current_arrangement_index()].chords
    }

    pub fn add_marker(&mut self, marker: Marker) {
        let list = self.markers();
        let at = list.partition_point(|m| m.tick <= marker.tick);
        list.insert(at, marker);
    }

    pub fn select_arrangement(&mut self, index: i32) {
        self.ensure_arrangement();
        let n = self.arrangements.len() as i32;
        self.current_arrangement = self.current_arrangement.clamp(0, n - 1);
        let index = index.clamp(0, n - 1);
        if index == self.current_arrangement {
            return;
        }
        let cur = self.current_arrangement as usize;
        let to = index as usize;

        self.arrangements[cur].clips = std::mem::take(&mut self.playlist);
        self.arrangements[cur].blocks = std::mem::take(&mut self.blocks);
        self.arrangements[cur].loop_start = self.loop_start;
        self.arrangements[cur].loop_end = self.loop_end;

        self.playlist = std::mem::take(&mut self.arrangements[to].clips);
        self.blocks = std::mem::take(&mut self.arrangements[to].blocks);
        self.loop_start = self.arrangements[to].loop_start;
        self.loop_end = self.arrangements[to].loop_end;
        self.track_range = TrackRange::default();
        self.current_arrangement = index;
    }

    pub fn add_arrangement(&mut self, name: &str, copy_current: bool) -> i32 {
        let mut a = Arrangement::default();
        a.name = name.to_string();
        if copy_current {
            a.clips = self.playlist.clone();
            a.blocks = self.blocks.clone();
            a.loop_start = self.loop_start;
            a.loop_end = self.loop_end;
            a.markers = self.markers_ref().to_vec();
            a.sections = self.sections_ref().to_vec();
            a.chords = self.chords_ref().to_vec();
        }
        self.arrangements.push(a);
        self.select_arrangement(self.arrangements.len() as i32 - 1);
        self.current_arrangement
    }

    pub fn remove_arrangement(&mut self, index: i32) {
        if self.arrangements.len() <= 1 || index < 0 || index >= self.arrangements.len() as i32 {
            return;
        }
        if index == self.current_arrangement {
            self.select_arrangement(if index == 0 { 1 } else { index - 1 });
        }
        self.arrangements.remove(index as usize);
        if self.current_arrangement > index {
            self.current_arrangement -= 1;
        }
        for t in &mut self.playlist_tracks {
            if !t.versions.is_empty() {
                if t.version_arrangement == index {
                    t.versions.clear();
                    t.active_version = 0;
                    t.version_arrangement = 0;
                } else if t.version_arrangement > index {
                    t.version_arrangement -= 1;
                }
            }
        }
    }

    // ---- passes over the model ----

    pub fn for_each_target<F: FnMut(&mut AutomationTarget)>(&mut self, mut f: F) {
        for a in self.automations.edit() {
            f(&mut a.target);
            for link in &mut a.links {
                f(&mut link.target);
            }
        }
        for l in &mut self.midi_links {
            f(&mut l.target);
        }
        for m in &mut self.remote_mappings {
            if m.action == RemoteAction::Parameter {
                f(&mut m.target);
            }
        }
        for v in &mut self.initial_values {
            f(&mut v.target);
        }
        for p in &mut self.patterns {
            for lane in &mut p.events {
                f(&mut lane.target);
            }
        }
        for m in &mut self.modulators {
            for r in &mut m.routes {
                f(&mut r.target);
            }
            f(&mut m.host);
            f(&mut m.input);
        }
    }

    pub fn for_each_clip_list<F: FnMut(&mut Vec<Clip>)>(&mut self, mut f: F) {
        f(self.playlist.edit());
        self.for_each_stored_clip_list(f);
    }

    pub fn for_each_stored_clip_list<F: FnMut(&mut Vec<Clip>)>(&mut self, mut f: F) {
        for i in 0..self.arrangements.len() {
            if i as i32 != self.current_arrangement {
                f(self.arrangements[i].clips.edit());
            }
        }
        if let Some(grid) = &mut self.clip_grid {
            f(&mut grid.clips);
        }
        for t in &mut self.playlist_tracks {
            for v in 0..t.versions.len() {
                if v as i32 != t.active_version {
                    f(&mut t.versions[v].clips);
                }
            }
        }
    }

    pub fn for_each_block_list<F: FnMut(&mut Vec<PatternBlock>)>(&mut self, mut f: F) {
        f(&mut self.blocks);
        for i in 0..self.arrangements.len() {
            if i as i32 != self.current_arrangement {
                f(&mut self.arrangements[i].blocks);
            }
        }
    }

    // ---- performance ----

    pub fn performance_zone_end(&self) -> i64 {
        if !self.performance_mode {
            return 0;
        }
        for m in self.markers_ref() {
            if m.action == Marker::START {
                return m.tick.max(0);
            }
        }
        0
    }

    pub fn in_performance_zone(&self, clip: &Clip) -> bool {
        self.performance_mode && clip.start < self.performance_zone_end()
    }

    // ---- tracks ----

    pub fn is_track_muted(&self, track: i32) -> bool {
        track >= 0 && track < self.playlist_tracks.len() as i32 && self.playlist_tracks[track as usize].muted
    }

    // ---- effect slots ----

    pub fn slot_active(&self, slot: &EffectSlot) -> bool {
        slot.enabled && !(self.substitutes_bypassed && slot.is_substitute())
    }

    pub fn slot_active_on(&self, track: &MixerTrack, slot: &EffectSlot) -> bool {
        track.effects_on && self.slot_active(slot)
    }

    // ---- initial values ----

    pub fn find_initial_value(&self, target: &AutomationTarget) -> i32 {
        self.initial_values.iter().position(|v| &v.target == target).map(|i| i as i32).unwrap_or(-1)
    }

    pub fn set_initial_value(&mut self, target: AutomationTarget, value: f32) {
        if let Some(v) = self.initial_values.iter_mut().find(|v| v.target == target) {
            v.value = value;
            return;
        }
        self.initial_values.push(InitialValue { target, value });
    }

    pub fn remove_initial_value(&mut self, target: &AutomationTarget) {
        self.initial_values.retain(|v| &v.target != target);
    }

    // ---- patterns ----

    // FL's invariant: a project always has a pattern and the current one is in range. True when it changed.
    pub fn keep_one_pattern(&mut self) -> bool {
        let mut changed = false;
        if self.patterns.is_empty() {
            self.patterns.push(Pattern { name: "Pattern 1".to_string(), ..Default::default() });
            changed = true;
        }
        let clamped = self.current_pattern.clamp(0, self.patterns.len() as i32 - 1);
        changed |= clamped != self.current_pattern;
        self.current_pattern = clamped;
        changed
    }

    // The current pattern; an empty one when the song has none (never out of range).
    pub fn active_pattern(&self) -> &Pattern {
        static NONE: std::sync::OnceLock<Pattern> = std::sync::OnceLock::new();
        if self.patterns.is_empty() {
            return NONE.get_or_init(Pattern::default);
        }
        &self.patterns[self.current_pattern.clamp(0, self.patterns.len() as i32 - 1) as usize]
    }

    // The current pattern to edit: keeps one first.
    pub fn active_pattern_mut(&mut self) -> &mut Pattern {
        self.keep_one_pattern();
        let i = self.current_pattern as usize;
        &mut self.patterns[i]
    }

    // The pattern lengths, for following a pattern's clips after an edit.
    pub fn pattern_lengths(&self) -> Vec<i64> {
        self.patterns.iter().map(|p| p.effective_length(self.meter())).collect()
    }

    // ---- channels ----

    // Removes a channel along with its notes and audio clips, and reindexes the others.
    pub fn remove_channel(&mut self, index: i32) {
        if index < 0 || index >= self.channels.size() as i32 {
            return;
        }
        self.channels.erase(index as usize);

        for p in &mut self.patterns {
            p.notes.edit().retain(|n| n.channel != index);
            for n in p.notes.edit() {
                if n.channel > index {
                    n.channel -= 1;
                }
            }
            p.channel_loops.retain(|l| l.channel != index);
            for l in &mut p.channel_loops {
                if l.channel > index {
                    l.channel -= 1;
                }
            }
        }

        self.for_each_clip_list(|clips| {
            clips.retain(|c| !(c.kind == ClipKind::Audio && c.channel == index));
            for c in clips.iter_mut() {
                if c.kind == ClipKind::Audio && c.channel > index {
                    c.channel -= 1;
                }
            }
        });

        self.for_each_target(|t| {
            let on_channel = matches!(
                t.kind,
                AutomationTargetKind::ChannelVolume
                    | AutomationTargetKind::ChannelPan
                    | AutomationTargetKind::ChannelParam
                    | AutomationTargetKind::ChannelAdjust
            );
            if on_channel && t.index == index {
                t.kind = AutomationTargetKind::None;
            } else if on_channel && t.index > index {
                t.index -= 1;
            }
        });

        for t in &mut self.playlist_tracks {
            if t.channel == index {
                t.channel = -1;
                if t.mode == PlaylistTrackMode::Instrument {
                    t.mode = PlaylistTrackMode::Unassigned;
                    t.mixer_track = -1;
                }
            } else if t.channel > index {
                t.channel -= 1;
            }
        }

        for automation in self.automations.edit() {
            if automation.source.channel == index {
                automation.source.channel = -1;
                automation.target.kind = AutomationTargetKind::None;
            } else if automation.source.channel > index {
                automation.source.channel -= 1;
            }
        }
        for automation in self.automations.edit() {
            if automation.rack_slot > index {
                automation.rack_slot -= 1;
            }
        }

        for c in self.channels.edit() {
            c.layer.children.retain(|&k| k != index);
            for k in &mut c.layer.children {
                if *k > index {
                    *k -= 1;
                }
            }
        }

        self.remove_dead_midi_links();
    }

    pub fn remove_dead_midi_links(&mut self) {
        self.midi_links.retain(|l| l.target.kind != AutomationTargetKind::None);
        self.initial_values.retain(|v| v.target.kind != AutomationTargetKind::None);
        self.remote_mappings
            .retain(|m| !(m.action == RemoteAction::Parameter && m.target.kind == AutomationTargetKind::None));
    }

    // ---- automation values and time ----

    // The value of `target` at `tick` from the automation clips (the rule playback uses); NaN without clips.
    pub fn target_value_at(&self, target: &AutomationTarget, tick: f64) -> f32 {
        let mut playing: Option<&Clip> = None;
        let mut ended: Option<&Clip> = None;
        for c in self.playlist.iter() {
            if c.kind != ClipKind::Automation
                || c.automation < 0
                || (c.automation as usize) >= self.automations.size()
                || c.length <= 0
                || c.muted
                || self.is_track_muted(c.track)
                || &self.automations[c.automation as usize].target != target
                || tick < c.start as f64
            {
                continue;
            }
            if tick < c.end() as f64 {
                if playing.is_none()
                    || c.start > playing.unwrap().start
                    || (c.start == playing.unwrap().start && c.automation < playing.unwrap().automation)
                {
                    playing = Some(c);
                }
            } else if ended.is_none()
                || c.end() > ended.unwrap().end()
                || (c.end() == ended.unwrap().end() && c.start > ended.unwrap().start)
            {
                ended = Some(c);
            }
        }
        if let Some(c) = playing {
            return self.automations[c.automation as usize].play_at(tick - c.start as f64 + c.offset as f64, tick);
        }
        if let Some(c) = ended {
            return self.automations[c.automation as usize]
                .play_at((c.length + c.offset) as f64, c.end() as f64);
        }
        f32::NAN
    }

    // The tempo (BPM) at `tick`, with tempo automation and pattern Tempo events.
    pub fn tempo_at(&self, tick: f64) -> f64 {
        tempomap::tempo_at(self, tick)
    }

    // The duration in seconds of the first `ticks` of the song, integrating the tempo.
    pub fn seconds_for_ticks(&self, ticks: i64) -> f64 {
        if !tempomap::active(self) {
            return ticks as f64 * 60.0 / (self.bpm.max(1.0) * PPQ as f64);
        }
        let mut seconds = 0.0;
        let step = TICKS_PER_STEP;
        let clips = tempomap::tempo_clips(self);
        let mut t = 0;
        while t < ticks {
            let n = step.min(ticks - t);
            seconds += n as f64 * 60.0 / (tempomap::tempo_at_in(self, &clips, t as f64).max(1.0) * PPQ as f64);
            t += step;
        }
        seconds
    }

    pub fn default_mixer(inserts: i32) -> Vec<MixerTrack> {
        let mut mixer = vec![MixerTrack::default(); (inserts + 1).clamp(1, MAX_MIXER_TRACKS) as usize];
        mixer[0].name = "Master".to_string();
        for (i, m) in mixer.iter_mut().enumerate().skip(1) {
            m.name = format!("Insert {i}");
        }
        mixer
    }

    // Whether anything uses insert `t` (Master is always in use).
    pub fn insert_in_use(&self, t: i32) -> bool {
        if t <= 0 || t >= self.mixer.size() as i32 {
            return t == 0 && !self.mixer.is_empty();
        }
        let used = |t: i32| -> bool {
            let m = &self.mixer[t as usize];
            if !m.effects.is_empty()
                || !m.to_master
                || m.input_channel >= 0
                || !m.sends.is_empty()
                || (!m.name.is_empty() && m.name != format!("Insert {t}"))
            {
                return true;
            }
            if self.channels.iter().any(|c| c.mixer_track == t) {
                return true;
            }
            if self.mixer.iter().any(|o| o.sends.iter().any(|s| s.target == t)) {
                return true;
            }
            self.playlist_tracks.iter().any(|p| p.mixer_track == t)
        };
        if used(t) {
            return true;
        }
        // a fader, pan, mute or colour moved by hand, or automation on it, counts too
        let m = &self.mixer[t as usize];
        if m.volume != UNITY_FADER
            || m.pan != 0.0
            || m.muted
            || m.solo
            || m.colour != 0
            || m.stereo != 0.0
            || m.eq.has_boost_or_cut()
            || m.output_channel != OUTPUT_DEFAULT
        {
            return true;
        }
        if self.mixer.iter().any(|o| {
            o.effects.iter().any(|e| {
                e.sidechain == t || e.sidechain2 == t || e.send_tracks[0] == t || e.send_tracks[1] == t
            })
        }) {
            return true;
        }
        self.automations.iter().any(|a| {
            let on_track = matches!(
                a.target.kind,
                AutomationTargetKind::MixerVolume
                    | AutomationTargetKind::MixerPan
                    | AutomationTargetKind::EffectParam
                    | AutomationTargetKind::EffectMix
                    | AutomationTargetKind::MixerSend
            );
            a.source.track == t || (on_track && a.target.index == t)
        })
    }

    // First insert nothing uses (0 = Master if none).
    pub fn next_free_insert(&self) -> i32 {
        if let Some(me) = self.session.self_participant() {
            if me.insert_count > 0 {
                for t in me.insert_first..(me.insert_first + me.insert_count).min(self.mixer.size() as i32) {
                    if t > 0 && !self.insert_in_use(t) {
                        return t;
                    }
                }
            }
        }
        for t in 1..self.mixer.size() as i32 {
            if !self.insert_in_use(t) && !self.session.reserved_for_other(true, t) {
                return t;
            }
        }
        0
    }

    // nextFreeInsert, growing the mixer when every insert is in use (0 only when it is full).
    pub fn claim_free_insert(&mut self) -> i32 {
        if let Some(me) = self.session.self_participant() {
            if me.insert_count > 0 && !self.mixer.is_empty() {
                let first = me.insert_first.max(1);
                let last = (me.insert_first + me.insert_count).min(MAX_MIXER_TRACKS);
                for t in first..last {
                    while self.mixer.size() as i32 <= t {
                        self.mixer.push(MixerTrack { name: format!("Insert {}", self.mixer.size()), ..Default::default() });
                    }
                    if !self.insert_in_use(t) {
                        return t;
                    }
                }
            }
        }
        let t = self.next_free_insert();
        if t > 0 {
            return t;
        }
        if self.mixer.is_empty() || self.mixer.size() as i32 >= MAX_MIXER_TRACKS {
            return 0;
        }
        while (self.mixer.size() as i32) < MAX_MIXER_TRACKS {
            let name = format!("Insert {}", self.mixer.size());
            self.mixer.push(MixerTrack { name, ..Default::default() });
            let t = self.mixer.size() as i32 - 1;
            if !self.session.reserved_for_other(true, t) {
                return t;
            }
        }
        0
    }
}

// FL's swing: delays off-beat sixteenth notes.
pub fn swing_delay(start: i64, swing: f32, channel_mix: f32) -> i64 {
    if swing <= 0.0 || channel_mix <= 0.0 {
        return 0;
    }
    let s = TICKS_PER_STEP;
    let k = (start + s / 2) / s;
    if k % 2 == 0 {
        return 0;
    }
    let w = s - 2 * (start - k * s).abs();
    (w as f64 * swing.clamp(0.0, 1.0) as f64 * channel_mix.clamp(0.0, 1.0) as f64 * 0.5).round() as i64
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::note::Note;
    use crate::song::pattern::ChannelLoop;
    #[test]
    fn song_defaults() {
        let s = Song::default();
        assert_eq!(s.bpm, 130.0);
        assert_eq!(s.beats_per_bar, 4);
        assert_eq!(s.beat_unit, 4);
        assert_eq!(s.meter(), Meter::default());
        assert_eq!(s.bar_ticks(), PPQ * 4);
        assert_eq!(s.beat_ticks(), PPQ);
        assert_eq!(s.main_volume, UNITY_FADER);
        assert_eq!(s.mode, PlayMode::Pattern);
        assert_eq!(s.arrangements.len(), 1);
        assert_eq!(s.arrangements[0].name, "Arrangement 1");
        assert_eq!(s.playlist_row_height, Song::FL_DEFAULT_ROW_HEIGHT);
        assert_eq!(s.comp_crossfade_ms, Song::DEFAULT_COMP_CROSSFADE_MS);
        assert_eq!(s.crossfade_curve, 2);
        assert!(s.auto_pdc);
        assert!(s.soundfont_mod_base_real);
        assert_eq!(s.scale_highlight, ScaleHighlight { scale: -2, root: 0 });
        assert_eq!(s.find_initial_value(&AutomationTarget::default()), -1);
    }

    #[test]
    fn loops() {
        let mut s = Song::default();
        assert!(!s.has_loop());
        assert!(!s.loop_plays());
        s.loop_end = 100;
        assert!(s.has_loop());
        assert!(s.loop_plays());
        s.loop_off = true;
        assert!(s.has_loop());
        assert!(!s.loop_plays());
    }

    #[test]
    fn arrangements_switch_and_carry_their_content() {
        let mut s = Song::default();
        s.playlist.push(Clip::default());
        let loops = s.loop_start;
        let _ = loops;
        let i = s.add_arrangement("Second", false);
        assert_eq!(i, 1);
        assert_eq!(s.current_arrangement, 1);
        assert!(s.playlist.is_empty());
        assert_eq!(s.arrangements[0].clips.size(), 1);
        s.select_arrangement(0);
        assert_eq!(s.playlist.size(), 1);
        s.remove_arrangement(1);
        assert_eq!(s.arrangements.len(), 1);
    }

    #[test]
    fn markers_are_ordered() {
        let mut s = Song::default();
        let m = |tick| Marker { tick, ..Default::default() };
        s.add_marker(m(100));
        s.add_marker(m(0));
        s.add_marker(m(50));
        let ticks: Vec<i64> = s.markers_ref().iter().map(|m| m.tick).collect();
        assert_eq!(ticks, vec![0, 50, 100]);
    }

    #[test]
    fn performance_zone_starts_at_the_start_marker() {
        let mut s = Song::default();
        assert_eq!(s.performance_zone_end(), 0);
        s.performance_mode = true;
        s.add_marker(Marker { tick: 3840, action: Marker::START, ..Default::default() });
        assert_eq!(s.performance_zone_end(), 3840);
        assert!(s.in_performance_zone(&Clip { start: 100, ..Default::default() }));
        assert!(!s.in_performance_zone(&Clip { start: 4000, ..Default::default() }));
    }

    #[test]
    fn initial_values_are_set_replaced_and_removed() {
        let mut s = Song::default();
        let t = AutomationTarget { kind: AutomationTargetKind::MixerVolume, index: 1, ..Default::default() };
        s.set_initial_value(t, 0.25);
        assert_eq!(s.find_initial_value(&t), 0);
        s.set_initial_value(t, 0.5);
        assert_eq!(s.initial_values.len(), 1);
        assert_eq!(s.initial_values[0].value, 0.5);
        s.remove_initial_value(&t);
        assert_eq!(s.find_initial_value(&t), -1);
    }

    #[test]
    fn slot_activity() {
        let s = Song::default();
        let mut slot = EffectSlot::default();
        assert!(s.slot_active(&slot));
        slot.enabled = false;
        assert!(!s.slot_active(&slot));
        let mut s = Song::default();
        s.substitutes_bypassed = true;
        let sub = EffectSlot {
            substitute_for: PluginRef { id: "x".into(), ..Default::default() },
            ..Default::default()
        };
        assert!(!s.slot_active(&sub));
        let track = MixerTrack::default();
        assert!(!s.slot_active_on(&track, &sub));
        assert!(s.slot_active_on(&track, &EffectSlot::default()));
        let mut off = MixerTrack::default();
        off.effects_on = false;
        assert!(!s.slot_active_on(&off, &EffectSlot::default()));
    }

    #[test]
    fn mutes_and_target_passes() {
        let mut s = Song::default();
        assert!(!s.is_track_muted(0));
        s.playlist_tracks.push(PlaylistTrack { muted: true, ..Default::default() });
        assert!(s.is_track_muted(0));
        assert!(!s.is_track_muted(-1));
        assert!(!s.is_track_muted(1));
        s.modulators.push(Modulator { host: AutomationTarget { index: 7, ..Default::default() }, ..Default::default() });
        let mut hosts = Vec::new();
        s.for_each_target(|t| hosts.push(t.index));
        assert!(hosts.contains(&7));
    }

    #[test]
    fn patterns_keep_one_and_clamp() {
        let mut s = Song::default();
        assert!(s.patterns.is_empty());
        assert_eq!(s.active_pattern().name, "");
        assert!(s.keep_one_pattern());
        assert_eq!(s.patterns.len(), 1);
        assert_eq!(s.patterns[0].name, "Pattern 1");
        s.current_pattern = 5;
        assert!(s.keep_one_pattern());
        assert_eq!(s.current_pattern, 0);
        s.active_pattern_mut().name = "Edited".into();
        assert_eq!(s.patterns[0].name, "Edited");
        assert_eq!(s.pattern_lengths(), vec![s.meter().bar()]);
    }

    #[test]
    fn swing_delays_off_beats_only() {
        assert_eq!(swing_delay(0, 1.0, 1.0), 0);
        assert_eq!(swing_delay(TICKS_PER_STEP, 0.0, 1.0), 0);
        assert_eq!(swing_delay(TICKS_PER_STEP, 1.0, 0.0), 0);
        assert!(swing_delay(TICKS_PER_STEP, 1.0, 1.0) > 0);
        assert!(swing_delay(2 * TICKS_PER_STEP, 1.0, 1.0) == 0);
    }

    #[test]
    fn removing_a_channel_fixes_the_rest() {
        let mut s = Song::default();
        s.channels.push(ChannelDef { name: "a".into(), ..Default::default() });
        s.channels.push(ChannelDef { name: "b".into(), ..Default::default() });
        s.channels.push(ChannelDef { name: "c".into(), ..Default::default() });
        s.patterns.push(Pattern::default());
        s.patterns[0].notes.push(Note { channel: 0, ..Default::default() });
        s.patterns[0].notes.push(Note { channel: 2, ..Default::default() });
        s.patterns[0].channel_loops.push(ChannelLoop { channel: 2, setting: -1 });
        s.playlist.push(Clip { kind: ClipKind::Audio, channel: 2, ..Default::default() });
        s.playlist_tracks.push(PlaylistTrack { channel: 2, mode: PlaylistTrackMode::Instrument, mixer_track: 3, ..Default::default() });
        s.channels.edit()[0].layer.children = vec![2, 0];
        s.midi_links.push(MidiLink { target: AutomationTarget { kind: AutomationTargetKind::None, ..Default::default() }, ..Default::default() });

        s.remove_channel(1);

        assert_eq!(s.channels.size(), 2);
        assert_eq!(s.channels[0].name, "a");
        assert_eq!(s.channels[1].name, "c");
        assert_eq!(s.patterns[0].notes.size(), 2);
        assert_eq!(s.patterns[0].notes[0].channel, 0);
        assert_eq!(s.patterns[0].notes[1].channel, 1);
        assert_eq!(s.patterns[0].channel_loops[0].channel, 1);
        assert_eq!(s.playlist[0].channel, 1);
        assert_eq!(s.playlist_tracks[0].channel, 1);
        assert_eq!(s.playlist_tracks[0].mode, PlaylistTrackMode::Instrument);
        assert_eq!(s.channels[0].layer.children, vec![1, 0]);
        assert!(s.midi_links.is_empty());
        s.remove_channel(-1);
        s.remove_channel(9);
        assert_eq!(s.channels.size(), 2);
    }

    #[test]
    fn seconds_follow_the_tempo() {
        let s = Song::default();
        assert!((s.seconds_for_ticks(960) - 60.0 / 130.0).abs() < 1e-9);
        assert_eq!(s.tempo_at(0.0), 130.0);
        assert_eq!(s.target_value_at(&AutomationTarget::default(), 0.0).is_nan(), true);

        let mut s = Song::default();
        s.mode = PlayMode::Song;
        s.automations.push(Automation {
            target: AutomationTarget { kind: AutomationTargetKind::Tempo, ..Default::default() },
            points: CowVector::from_vec(vec![AutomationPoint { tick: 0, value: 1.0, ..Default::default() }]),
            ..Default::default()
        });
        s.playlist.push(Clip { kind: ClipKind::Automation, automation: 0, start: 0, length: 9600, ..Default::default() });
        assert!((s.tempo_at(100.0) - 522.0).abs() < 1e-6);
        // at 522 BPM a bar is faster than at 130
        assert!(s.seconds_for_ticks(960) < 60.0 / 130.0);
        assert_eq!(s.target_value_at(&s.automations[0].target, 100.0), 1.0);
    }

    #[test]
    fn default_mixer_and_free_inserts() {
        let mut s = Song::default();
        assert_eq!(s.next_free_insert(), 0); // (no mixer)
        s.mixer = CowVector::from_vec(Song::default_mixer(4));
        assert_eq!(s.mixer.size(), 5);
        assert_eq!(s.mixer[0].name, "Master");
        assert_eq!(s.mixer[3].name, "Insert 3");
        assert!(s.insert_in_use(0));
        assert!(!s.insert_in_use(1));
        assert_eq!(s.next_free_insert(), 1);
        assert_eq!(s.claim_free_insert(), 1);
        s.mixer.edit()[1].volume = 0.5;
        assert!(s.insert_in_use(1));
        assert_eq!(s.next_free_insert(), 2);
        // every insert in use: the mixer grows
        for i in 1..s.mixer.size() {
            s.mixer.edit()[i].pan = 0.25;
        }
        assert_eq!(s.next_free_insert(), 0);
        assert_eq!(s.claim_free_insert(), 5);
        assert_eq!(s.mixer.size(), 6);
    }

    #[test]
    fn an_insert_is_used_by_channels_sends_and_automation() {
        let mut s = Song::default();
        s.mixer = CowVector::from_vec(Song::default_mixer(3));
        s.channels.push(ChannelDef { mixer_track: 2, ..Default::default() });
        assert!(s.insert_in_use(2));
        s.channels.edit()[0].mixer_track = 0;
        assert!(!s.insert_in_use(2));
        s.mixer.edit()[1].sends.push(MixerSend { target: 2, ..Default::default() });
        assert!(s.insert_in_use(2));
        s.mixer.edit()[1].sends.clear();
        s.automations.push(Automation {
            target: AutomationTarget { kind: AutomationTargetKind::MixerVolume, index: 2, ..Default::default() },
            ..Default::default()
        });
        assert!(s.insert_in_use(2));
        s.automations.edit()[0].target.kind = AutomationTargetKind::ChannelVolume;
        assert!(!s.insert_in_use(2));
        s.automations.edit()[0].source.track = 2;
        assert!(s.insert_in_use(2));
    }
}

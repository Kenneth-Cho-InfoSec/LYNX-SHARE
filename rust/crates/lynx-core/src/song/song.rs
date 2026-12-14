//! The Song itself: every project's model. Port of the `Song` struct of `Song.h`.

use crate::adr::AdrSession;
use crate::cowvector::CowVector;

use super::automation::*;
use super::channel::*;
use super::clip::{Clip, ClipKind};
use super::links::*;
use super::marker::Marker;
use super::meter::{Meter, MAX_FADER_GAIN, MAX_MIXER_TRACKS, PPQ, TICKS_PER_STEP, UNITY_FADER};
use super::mixer::*;
use super::pattern::Pattern;
use super::patternblocks;
use super::playlist::PlaylistTrack;
use super::project::*;
use super::samplerparam;
use super::synthparams as synthparam;
use super::tempomap;
use super::voltage;
use super::values::*;
use super::video::{videotrack, VideoSettings, VideoTrack};
use crate::midigen;
use crate::midiout;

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

    // ---- bars ----

    // The bars between two ticks, cut by time-signature markers.
    pub fn bars_between(&self, from: i64, to: i64) -> Vec<Bar> {
        fn bar_length(numerator: i32, denominator: i32) -> i64 {
            (PPQ as i64 * 4 * numerator.max(1) as i64 / denominator.max(1) as i64).max(1)
        }
        let mut bars = Vec::new();
        let mut bar = Bar { tick: 0, length: bar_length(self.beats_per_bar, self.beat_unit), number: 1 };
        let list = self.markers_ref();
        let mut next = 0usize;

        while bar.tick < to {
            // time signature changes falling at the start of this bar apply to it
            while next < list.len() && (!list[next].is_signature() || list[next].tick <= bar.tick) {
                if list[next].is_signature() {
                    bar.length = bar_length(list[next].numerator, list[next].denominator);
                }
                next += 1;
            }
            // the next change cuts this bar short and starts a new one there
            let end =
                if next < list.len() { (bar.tick + bar.length).min(list[next].tick) } else { bar.tick + bar.length };
            if end > from {
                bars.push(Bar { tick: bar.tick, length: end - bar.tick, number: bar.number });
            }
            bar = Bar { tick: end, length: bar.length, number: bar.number + 1 };

            // no changes ahead: the rest is arithmetic (avoids walking bar by bar up to `from`)
            if bar.tick < from && next >= list.len() {
                let skip = (from - bar.tick) / bar.length;
                bar.tick += skip * bar.length;
                bar.number += skip as i32;
            }
        }
        bars
    }

    pub fn bar_at(&self, tick: i64) -> Bar {
        let tick = tick.max(0);
        self.bars_between(tick, tick + 1)
            .into_iter()
            .next()
            .unwrap_or(Bar { tick: 0, length: self.bar_ticks(), number: 1 })
    }

    // ---- length ----

    pub fn song_length(&self) -> i64 {
        let bar = self.bar_ticks();
        let mut end = 0i64;

        for c in self.playlist.iter() {
            end = end.max(c.end());
        }
        // Pattern Blocks play with the clips
        let blocks_end = patternblocks::end(self);
        end = end.max(blocks_end);
        // a project with only its picture so far plays to the picture's end, not one bar
        let mut video_end_ticks = 0i64;
        let video_seconds = videotrack::video_end(&self.video_tracks);
        if video_seconds > 0.0 {
            video_end_ticks = (videotrack::ticks_for_seconds(self, video_seconds) - 1e-6).ceil() as i64;
        }
        end = end.max(video_end_ticks);
        let arranged = !self.playlist.is_empty() || blocks_end > 0 || video_end_ticks > 0;

        // an empty Playlist loops the current pattern's length, not one bar
        if !arranged && self.current_pattern >= 0 && (self.current_pattern as usize) < self.patterns.len() {
            end = self.patterns[self.current_pattern as usize].effective_length(self.meter());
        }

        // Song mode loops at the exact end of the last clip, not at the bar end
        if arranged && end > 0 {
            return end;
        }
        bar.max((end + bar - 1) / bar * bar)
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

    // ---- routing ----

    pub fn routes(&self, from: i32, to: i32) -> bool {
        if from <= 0 || from >= self.mixer.size() as i32 {
            return false;
        }
        let t = &self.mixer[from as usize];
        if to == 0 {
            return t.to_master;
        }
        t.sends.iter().any(|s| s.target == to)
    }

    pub fn route_level(&self, from: i32, to: i32) -> f32 {
        if !self.routes(from, to) {
            return 0.0;
        }
        let t = &self.mixer[from as usize];
        if to == 0 {
            return t.master_level;
        }
        t.sends.iter().find(|s| s.target == to).map(|s| s.level).unwrap_or(0.0)
    }

    pub fn set_route_level(&mut self, from: i32, to: i32, level: f32) {
        if !self.routes(from, to) {
            return;
        }
        let v = level.clamp(0.0, MAX_FADER_GAIN);
        let t = &mut self.mixer.edit()[from as usize];
        if to == 0 {
            t.master_level = v;
        } else {
            for s in t.sends.iter_mut() {
                if s.target == to {
                    s.level = v;
                }
            }
        }
    }

    pub fn send_pre(&self, from: i32, to: i32) -> bool {
        if to <= 0 || !self.routes(from, to) {
            return false;
        }
        self.mixer[from as usize].sends.iter().find(|s| s.target == to).map(|s| s.pre).unwrap_or(false)
    }

    pub fn set_send_pre(&mut self, from: i32, to: i32, pre: bool) {
        if to <= 0 || !self.routes(from, to) {
            return;
        }
        for s in self.mixer.edit()[from as usize].sends.iter_mut() {
            if s.target == to {
                s.pre = pre;
            }
        }
    }

    // Whether a route from `from` to `to` would not close a cycle.
    pub fn can_route(&self, from: i32, to: i32) -> bool {
        let n = self.mixer.size() as i32;
        if from <= 0 || from >= n || to < 0 || to >= n || from == to {
            return false;
        }
        if to == 0 {
            return true;
        }
        let mut stack = vec![to];
        let mut seen = vec![false; n as usize];
        while let Some(t) = stack.pop() {
            if t == from {
                return false;
            }
            if seen[t as usize] {
                continue;
            }
            seen[t as usize] = true;
            for s in &self.mixer[t as usize].sends {
                if s.target > 0 && s.target < n {
                    stack.push(s.target);
                }
            }
            for fx in self.mixer[t as usize].effects.iter() {
                for o in 0..MAX_SLOT_SENDS {
                    let target = slot_send_target(fx, o);
                    if target > 0 && target < n {
                        stack.push(target);
                    }
                }
            }
            // an effect listening to `t` as its sidechain needs `t` first (mixerOrder's edge)
            for u in 1..n {
                if u != t && !seen[u as usize] {
                    for fx in self.mixer[u as usize].effects.iter() {
                        if fx.sidechain == t || fx.sidechain2 == t {
                            stack.push(u);
                            break;
                        }
                    }
                }
            }
        }
        true
    }

    pub fn set_route(&mut self, from: i32, to: i32, enabled: bool, level: f32) {
        if from <= 0 || from >= self.mixer.size() as i32 || to < 0 || to >= self.mixer.size() as i32 {
            return;
        }
        if to == 0 {
            self.mixer.edit()[from as usize].to_master = enabled;
            return;
        }
        let at = self.mixer[from as usize].sends.iter().position(|s| s.target == to);
        match at {
            Some(i) if enabled => self.mixer.edit()[from as usize].sends[i].level = level.clamp(0.0, MAX_FADER_GAIN),
            Some(i) => {
                self.mixer.edit()[from as usize].sends.remove(i);
            }
            None if enabled && self.can_route(from, to) => {
                self.mixer.edit()[from as usize].sends.push(MixerSend { target: to, level: level.clamp(0.0, MAX_FADER_GAIN), pre: false });
            }
            None => {}
        }
    }

    // The inserts in processing order (sends and sidechains first).
    pub fn mixer_order(&self) -> Vec<i32> {
        let n = self.mixer.size() as i32;
        let mut incoming = vec![0i32; n.max(0) as usize];
        let mut next: Vec<Vec<i32>> = vec![Vec::new(); n.max(0) as usize];
        for t in 1..n {
            for s in &self.mixer[t as usize].sends {
                if s.target > 0 && s.target < n {
                    next[t as usize].push(s.target);
                }
            }
            for fx in self.mixer[t as usize].effects.iter() {
                for o in 0..MAX_SLOT_SENDS {
                    let target = slot_send_target(fx, o);
                    if target > 0 && target < n && target != t {
                        next[t as usize].push(target);
                    }
                }
            }
            for fx in self.mixer[t as usize].effects.iter() {
                for source in [fx.sidechain, fx.sidechain2] {
                    if source > 0 && source < n && source != t {
                        next[source as usize].push(t);
                    }
                }
            }
        }
        for t in 1..n {
            for k in 0..next[t as usize].len() {
                let target = next[t as usize][k];
                incoming[target as usize] += 1;
            }
        }

        // Kahn: start with the tracks nothing feeds
        let mut order = Vec::new();
        let mut ready = Vec::new();
        for t in (1..n).rev() {
            if incoming[t as usize] == 0 {
                ready.push(t);
            }
        }
        while let Some(t) = ready.pop() {
            order.push(t);
            for k in 0..next[t as usize].len() {
                let target = next[t as usize][k];
                incoming[target as usize] -= 1;
                if incoming[target as usize] == 0 {
                    // keep numeric order among those that become ready together (ready is descending)
                    let pos = ready.partition_point(|&x| x > target);
                    ready.insert(pos, target);
                }
            }
        }

        // cycle (corrupt file): the leftovers go at the end
        for t in 1..n {
            if !order.contains(&t) {
                order.push(t);
            }
        }
        order
    }

    // Which inserts are audible: everything without a solo, or the soloed tracks and their signal paths.
    pub fn solo_audible(&self) -> Vec<bool> {
        let n = self.mixer.size();
        let mut audible = vec![true; n];
        let soloed: Vec<i32> = (1..n as i32).filter(|&t| self.mixer[t as usize].solo).collect();
        if soloed.is_empty() {
            return audible;
        }
        audible = vec![false; n];
        if n > 0 {
            audible[0] = true;
        }

        // downstream: the signal path from the soloed tracks to Master; a locked track's path stays too
        let mut stack = soloed.clone();
        for t in 1..n as i32 {
            if self.mixer[t as usize].lock_state && !self.mixer[t as usize].solo {
                stack.push(t);
            }
        }
        while let Some(t) = stack.pop() {
            if audible[t as usize] {
                continue;
            }
            audible[t as usize] = true;
            for s in &self.mixer[t as usize].sends {
                if s.target > 0 && s.target < n as i32 {
                    stack.push(s.target);
                }
            }
            for fx in self.mixer[t as usize].effects.iter() {
                for o in 0..MAX_SLOT_SENDS {
                    let target = slot_send_target(fx, o);
                    if target > 0 && target < n as i32 {
                        stack.push(target);
                    }
                }
            }
        }

        // upstream: whoever feeds the soloed tracks (those soloed with their sources)
        let mut feeds = vec![false; n];
        let mut stack: Vec<i32> = soloed.iter().copied().filter(|&t| self.mixer[t as usize].solo_sources).collect();
        while let Some(t) = stack.pop() {
            for src in 1..n as i32 {
                if !feeds[src as usize]
                    && (self.routes(src, t)
                        || self.mixer[src as usize]
                            .effects
                            .iter()
                            .any(|fx| slot_send_target(fx, 0) == t || slot_send_target(fx, 1) == t))
                {
                    feeds[src as usize] = true;
                    audible[src as usize] = true;
                    stack.push(src);
                }
            }
        }
        audible
    }

    // ---- effect slot edits and instances ----
    // Gives every channel and effect slot its own instance id (a shared list may hold copies).
    pub fn unique_instances(&mut self) {
        use std::collections::HashSet;
        let mut seen = HashSet::new();
        let mut clean = true;
        for c in self.channels.iter() {
            clean = clean && seen.insert(c.instance.id);
        }
        if !clean {
            seen.clear();
            for c in self.channels.edit() {
                if !seen.insert(c.instance.id) {
                    c.instance.renew();
                    seen.insert(c.instance.id);
                }
            }
        }
        seen.clear();
        clean = true;
        for t in self.mixer.iter() {
            for slot in t.effects.iter() {
                clean = clean && seen.insert(slot.instance.id);
            }
        }
        if !clean {
            seen.clear();
            for t in self.mixer.edit() {
                for slot in t.effects.edit() {
                    if !seen.insert(slot.instance.id) {
                        slot.instance.renew();
                        seen.insert(slot.instance.id);
                    }
                }
            }
        }
    }

    pub fn swap_effect_slots(&mut self, track: i32, a: i32, b: i32) {
        if track < 0 || track >= self.mixer.size() as i32 {
            return;
        }
        let len = self.mixer[track as usize].effects.size() as i32;
        if a < 0 || b < 0 || a >= len || b >= len {
            return;
        }
        self.mixer.edit()[track as usize].effects.edit().swap(a as usize, b as usize);
        for automation in self.automations.edit() {
            if automation.source.track == track {
                let slot = automation.source.slot;
                automation.source.slot = if slot == a { b } else if slot == b { a } else { slot };
            }
        }
        self.for_each_target(|t| {
            if matches!(t.kind, AutomationTargetKind::EffectParam | AutomationTargetKind::EffectMix) && t.index == track {
                t.slot = if t.slot == a { b } else if t.slot == b { a } else { t.slot };
            }
        });
    }

    pub fn remove_effect_slot(&mut self, track: i32, slot: i32) {
        if track < 0
            || track >= self.mixer.size() as i32
            || slot < 0
            || slot >= self.mixer[track as usize].effects.size() as i32
        {
            return;
        }
        self.mixer.edit()[track as usize].effects.erase(slot as usize);
        for automation in self.automations.edit() {
            if automation.source.track == track {
                if automation.source.slot == slot {
                    automation.source.track = -1;
                    automation.target.kind = AutomationTargetKind::None; // the source is gone
                } else if automation.source.slot > slot {
                    automation.source.slot -= 1;
                }
            }
        }
        self.for_each_target(|t| {
            if matches!(t.kind, AutomationTargetKind::EffectParam | AutomationTargetKind::EffectMix) && t.index == track {
                if t.slot == slot {
                    t.kind = AutomationTargetKind::None;
                } else if t.slot > slot {
                    t.slot -= 1;
                }
            }
        });
        self.remove_dead_midi_links();
    }

    pub fn remove_automation(&mut self, index: i32) {
        if index < 0 || index >= self.automations.size() as i32 {
            return;
        }
        self.automations.erase(index as usize);

        // its steps / notes go, the later automations' follow
        for p in &mut self.patterns {
            if !p.auto_notes.is_empty() {
                p.auto_notes.edit().retain(|n| n.channel != index);
                for n in p.auto_notes.edit() {
                    if n.channel > index {
                        n.channel -= 1;
                    }
                }
            }
        }

        // lanes follow the renumbering; the removed one's lane goes
        for track in &mut self.playlist_tracks {
            track.lanes.retain(|l| l.automation != index);
            for l in &mut track.lanes {
                if l.automation > index {
                    l.automation -= 1;
                }
            }
            for v in &mut track.versions {
                v.lanes.retain(|l| l.automation != index);
                for l in &mut v.lanes {
                    if l.automation > index {
                        l.automation -= 1;
                    }
                }
            }
        }

        self.for_each_clip_list(|clips| {
            clips.retain(|c| !(c.kind == ClipKind::Automation && c.automation == index));
            for c in clips.iter_mut() {
                if c.kind == ClipKind::Automation && c.automation > index {
                    c.automation -= 1;
                }
            }
        });
    }

    pub fn remove_modulator(&mut self, index: i32) {
        if index < 0 || index >= self.modulators.len() as i32 {
            return;
        }
        self.modulators.remove(index as usize);
        self.for_each_target(|t| {
            if t.kind != AutomationTargetKind::ModulatorMacro {
                return;
            }
            if t.index == index {
                *t = AutomationTarget::default();
            } else if t.index > index {
                t.index -= 1;
            }
        });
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

    // Removes a pattern: its clips, blocks, loop-starter links and automation references follow.
    pub fn remove_pattern(&mut self, index: i32) {
        if index < 0 || index >= self.patterns.len() as i32 {
            return;
        }
        self.patterns.remove(index as usize);

        self.for_each_clip_list(|clips| {
            clips.retain(|c| !(c.kind == ClipKind::Pattern && c.pattern == index));
            for c in clips.iter_mut() {
                if c.kind == ClipKind::Pattern && c.pattern > index {
                    c.pattern -= 1;
                }
            }
        });

        patternblocks::remove_pattern(self, index);

        // Loop Starter channels follow their pattern
        for c in self.channels.edit() {
            if c.loop_starter_pattern == index {
                c.loop_starter_pattern = -1;
            } else if c.loop_starter_pattern > index {
                c.loop_starter_pattern -= 1;
            }
        }

        if self.current_pattern > index {
            self.current_pattern -= 1;
        }
        self.keep_one_pattern(); // (the last one: an empty "Pattern 1" stays, as in FL)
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

    // The current value of a target, 0..1, or −1 when it has none.
    pub fn target_value(&self, t: &AutomationTarget) -> f32 {
        let valid_channel = t.index >= 0 && (t.index as usize) < self.channels.size();
        let valid_track = t.index >= 0 && (t.index as usize) < self.mixer.size();

        match t.kind {
            AutomationTargetKind::ChannelVolume => {
                if valid_channel {
                    self.channels[t.index as usize].volume
                } else {
                    -1.0
                }
            }
            AutomationTargetKind::ChannelPan => {
                if valid_channel {
                    (self.channels[t.index as usize].pan + 1.0) * 0.5
                } else {
                    -1.0
                }
            }
            AutomationTargetKind::ChannelAdjust => {
                if !valid_channel || !leveladjust::valid(t.param) {
                    return -1.0;
                }
                let l = self.channels[t.index as usize].misc.levels;
                if t.param == leveladjust::VOLUME {
                    l.volume * 0.5
                } else {
                    let x = if t.param == leveladjust::PAN {
                        l.pan
                    } else if t.param == leveladjust::MOD_X {
                        l.mod_x
                    } else {
                        l.mod_y
                    };
                    (x + 1.0) * 0.5
                }
            }
            AutomationTargetKind::MixerVolume => {
                if valid_track {
                    self.mixer[t.index as usize].volume
                } else {
                    -1.0
                }
            }
            AutomationTargetKind::MixerPan => {
                if valid_track {
                    (self.mixer[t.index as usize].pan + 1.0) * 0.5
                } else {
                    -1.0
                }
            }
            AutomationTargetKind::EffectParam => {
                if valid_track
                    && t.slot >= 0
                    && (t.slot as usize) < self.mixer[t.index as usize].effects.size()
                    && self.mixer[t.index as usize].effects[t.slot as usize].kind != EffectKind::Plugin
                    && t.param >= 0
                    && (t.param as usize) < MAX_EFFECT_PARAMS
                {
                    return self.mixer[t.index as usize].effects[t.slot as usize].params[t.param as usize];
                }
                if valid_track {
                    0.5 // plugin parameter: the value lives in the plugin
                } else {
                    -1.0
                }
            }
            AutomationTargetKind::ChannelParam => {
                if valid_channel && t.param == CHANNEL_PITCH_PARAM {
                    return channel_pitch_value(&self.channels[t.index as usize]);
                }
                if !valid_channel {
                    return -1.0;
                }
                let c = &self.channels[t.index as usize];
                // a Dashboard's output k (its control's value)
                if c.instrument == InstrumentKind::Dashboard {
                    if let Some(v) = surface_output_value(&c.patcher.surface, t.param) {
                        return v;
                    }
                }
                // a Voltage Controller's offsets / scales
                if c.instrument == InstrumentKind::Voltage && t.param >= 0 && t.param < voltage::PARAM_COUNT {
                    if let Some(vs) = voltage::parse(c.plugin_state.vec()) {
                        return voltage::param_value(&vs, t.param);
                    }
                }
                // the Sampler's knobs
                if c.instrument == InstrumentKind::Sampler && t.param >= 0 && t.param < samplerparam::COUNT {
                    return samplerparam::get(&c.sampler, t.param);
                }
                // LYNX Synth's knobs
                if c.instrument == InstrumentKind::Synth && synthparam::valid(t.param) {
                    return synthparam::get(&c.synth, synthparam::index_of(t.param));
                }
                // a MIDI Out's patch and knobs
                if c.instrument == InstrumentKind::MidiOut && t.param >= 0 && t.param <= midiout::CONTROL_COUNT as i32 {
                    return midiout::param_value(&midiout::state_of(c.plugin_state.vec()), t.param);
                }
                0.5
            }
            AutomationTargetKind::MixerSend => {
                if valid_track && self.routes(t.index, t.slot) {
                    fader_position(self.route_level(t.index, t.slot))
                } else {
                    -1.0
                }
            }
            AutomationTargetKind::EffectMix => {
                if valid_track && t.slot >= 0 && (t.slot as usize) < self.mixer[t.index as usize].effects.size() {
                    self.mixer[t.index as usize].effects[t.slot as usize].mix
                } else {
                    -1.0
                }
            }
            AutomationTargetKind::Tempo => value_from_tempo(self.bpm),
            AutomationTargetKind::Crossfader => ((self.crossfader + 1.0) * 0.5).clamp(0.0, 1.0),
            AutomationTargetKind::ModulatorMacro => {
                if t.index >= 0
                    && (t.index as usize) < self.modulators.len()
                    && self.modulators[t.index as usize].kind == ModKind::Macro
                {
                    self.modulators[t.index as usize].macro_value
                } else {
                    -1.0
                }
            }
            AutomationTargetKind::VcaLevel => {
                if t.index >= 0 && (t.index as usize) < self.vcas.len() {
                    self.vcas[t.index as usize].level
                } else {
                    -1.0
                }
            }
            AutomationTargetKind::None => -1.0,
        }
    }

    // The base a modulator moves: the target's value, with a legacy Soundfont read.
    pub fn modulation_base(&self, t: &AutomationTarget) -> f32 {
        if !self.soundfont_mod_base_real
            && t.kind == AutomationTargetKind::ChannelParam
            && t.index >= 0
            && (t.index as usize) < self.channels.size()
            && self.channels[t.index as usize].instrument == InstrumentKind::Soundfont
        {
            return 0.5; // (a project saved before round 190he: every Soundfont knob's value read 0.5 then)
        }
        self.target_value(t)
    }

    // Sets a target's value (0..1); false when the target has none here.
    pub fn set_target_value(&mut self, t: &AutomationTarget, v: f32) -> bool {
        let v = v.clamp(0.0, 1.0);
        let valid_channel = t.index >= 0 && (t.index as usize) < self.channels.size();
        let valid_track = t.index >= 0 && (t.index as usize) < self.mixer.size();

        match t.kind {
            AutomationTargetKind::ChannelVolume => {
                if !valid_channel {
                    return false;
                }
                self.channels.edit()[t.index as usize].volume = v;
                true
            }
            AutomationTargetKind::ChannelPan => {
                if !valid_channel {
                    return false;
                }
                self.channels.edit()[t.index as usize].pan = v * 2.0 - 1.0;
                true
            }
            AutomationTargetKind::ChannelAdjust => {
                if !valid_channel || !leveladjust::valid(t.param) {
                    return false;
                }
                let l = &mut self.channels.edit()[t.index as usize].misc.levels;
                if t.param == leveladjust::VOLUME {
                    l.volume = v;
                } else {
                    let x = v * 2.0 - 1.0;
                    if t.param == leveladjust::PAN {
                        l.pan = x;
                    } else if t.param == leveladjust::MOD_X {
                        l.mod_x = x;
                    } else {
                        l.mod_y = x;
                    }
                }
                true
            }
            AutomationTargetKind::MixerVolume => {
                if !valid_track {
                    return false;
                }
                self.mixer.edit()[t.index as usize].volume = v;
                true
            }
            AutomationTargetKind::MixerPan => {
                if !valid_track {
                    return false;
                }
                self.mixer.edit()[t.index as usize].pan = v * 2.0 - 1.0;
                true
            }
            AutomationTargetKind::Tempo => {
                self.bpm = tempo_from_value(v);
                true
            }
            AutomationTargetKind::Crossfader => {
                self.crossfader = v * 2.0 - 1.0;
                true
            }
            AutomationTargetKind::ModulatorMacro => {
                if t.index < 0
                    || (t.index as usize) >= self.modulators.len()
                    || self.modulators[t.index as usize].kind != ModKind::Macro
                {
                    return false;
                }
                self.modulators[t.index as usize].macro_value = v;
                true
            }
            AutomationTargetKind::VcaLevel => {
                if t.index < 0 || (t.index as usize) >= self.vcas.len() {
                    return false;
                }
                self.vcas[t.index as usize].level = v;
                true
            }
            AutomationTargetKind::MixerSend => {
                if !valid_track || !self.routes(t.index, t.slot) {
                    return false;
                }
                self.set_route_level(t.index, t.slot, fader_gain(v));
                true
            }
            AutomationTargetKind::EffectMix => {
                if !valid_track || t.slot < 0 || (t.slot as usize) >= self.mixer[t.index as usize].effects.size() {
                    return false;
                }
                self.mixer.edit()[t.index as usize].effects.edit()[t.slot as usize].mix = v;
                true
            }
            AutomationTargetKind::EffectParam => {
                if valid_track
                    && t.slot >= 0
                    && (t.slot as usize) < self.mixer[t.index as usize].effects.size()
                    && self.mixer[t.index as usize].effects[t.slot as usize].kind != EffectKind::Plugin
                    && t.param >= 0
                    && (t.param as usize) < MAX_EFFECT_PARAMS
                {
                    self.mixer.edit()[t.index as usize].effects.edit()[t.slot as usize].params[t.param as usize] = v;
                    return true;
                }
                false
            }
            AutomationTargetKind::ChannelParam => {
                if valid_channel && t.param == CHANNEL_PITCH_PARAM {
                    let c = &mut self.channels.edit()[t.index as usize];
                    c.sampler.pitch = channel_pitch_shift(c) + channel_pitch_semitones(v);
                    return true;
                }
                if valid_channel && self.channels[t.index as usize].instrument == InstrumentKind::Dashboard {
                    if let Some(value) = surface_output_value_mut(&mut self.channels.edit()[t.index as usize].patcher.surface, t.param) {
                        *value = v;
                        return true;
                    }
                }
                if valid_channel
                    && self.channels[t.index as usize].instrument == InstrumentKind::Voltage
                    && t.param >= 0
                    && t.param < voltage::PARAM_COUNT
                {
                    let ch = &mut self.channels.edit()[t.index as usize];
                    if let Some(mut vs) = voltage::parse(ch.plugin_state.vec()) {
                        voltage::set_param_value(&mut vs, t.param, v);
                        ch.plugin_state = CowVector::from_vec(voltage::write(&vs));
                        return true;
                    }
                }
                if valid_channel
                    && self.channels[t.index as usize].instrument == InstrumentKind::Sampler
                    && t.param >= 0
                    && t.param < samplerparam::COUNT
                {
                    samplerparam::set(&mut self.channels.edit()[t.index as usize].sampler, t.param, v);
                    return true;
                }
                if valid_channel
                    && self.channels[t.index as usize].instrument == InstrumentKind::Synth
                    && synthparam::valid(t.param)
                {
                    synthparam::set(&mut self.channels.edit()[t.index as usize].synth, synthparam::index_of(t.param), v);
                    return true;
                }
                if valid_channel
                    && self.channels[t.index as usize].instrument == InstrumentKind::MidiOut
                    && t.param >= 0
                    && t.param <= midiout::CONTROL_COUNT as i32
                {
                    let ch = &mut self.channels.edit()[t.index as usize];
                    let mut ms = midiout::state_of(ch.plugin_state.vec());
                    midiout::set_param_value(&mut ms, t.param, v);
                    ch.plugin_state = CowVector::from_vec(midiout::write(&ms));
                    return true;
                }
                false
            }
            AutomationTargetKind::None => false,
        }
    }

    // Writes every target's initial value; what cannot be set here goes to `plugin`.
    pub fn apply_initial_values(&mut self, mut plugin: impl FnMut(&AutomationTarget, f32)) {
        for i in 0..self.initial_values.len() {
            let target = self.initial_values[i].target;
            let value = self.initial_values[i].value;
            if !self.set_target_value(&target, value) {
                plugin(&target, value);
            }
        }
    }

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

    // ---- templates, export and bounce ----

    // FL's template song: a few channels, a limiter on Master, a first pattern.
    pub fn make_default() -> Song {
        let mut song = Song::default();
        song.mixer = CowVector::from_vec(Song::default_mixer(16));
        let channel = |name: &str, kind: InstrumentKind, volume: f32, pan: f32| ChannelDef {
            name: name.to_string(),
            instrument: kind,
            volume,
            pan,
            ..Default::default()
        };
        song.channels = CowVector::from_vec(vec![
            channel("Kick", InstrumentKind::Kick, 0.9, 0.0),
            channel("Clap", InstrumentKind::Clap, 0.8, 0.0),
            channel("Hat", InstrumentKind::Hat, 0.7, 0.1),
            channel("Snare", InstrumentKind::Snare, 0.8, 0.0),
            channel("Synth", InstrumentKind::Synth, 0.78, 0.0),
        ]);
        for (i, c) in song.channels.edit().iter_mut().enumerate() {
            c.mixer_track = i as i32 + 1;
        }

        // like FL's template: a limiter on Master (transparent up to -0.3 dB)
        let mut limiter = EffectSlot { kind: EffectKind::Limiter, ..Default::default() };
        limiter.params[0] = 11.7 / 12.0;
        limiter.params[1] = 0.0;
        limiter.params[2] = 0.5;
        song.mixer.edit()[0].effects.push(limiter);

        let mut p = Pattern { name: "Pattern 1".to_string(), ..Default::default() };
        for step in [0, 4, 8, 12] {
            p.toggle_step(0, step, false);
        }
        for step in [4, 12] {
            p.toggle_step(1, step, false);
        }
        for step in [2, 6, 10, 14] {
            p.toggle_step(2, step, false);
        }
        song.patterns.push(p);
        song
    }

    // A copy to render: Pattern Blocks expanded, the current pattern as one clip (or the whole song),
    // an optional tail. Returns the copy and the music's length.
    pub fn make_export_song(song: &Song, whole_song: bool, tail_ticks: i64) -> (Song, i64) {
        let mut out = song.clone();
        patternblocks::expand_song(&mut out); // Pattern Blocks become clips

        if out.patterns.is_empty() {
            out.patterns.push(Pattern { name: "Pattern 1".to_string(), ..Default::default() });
        }

        let music_length;
        if !whole_song || out.playlist.is_empty() {
            let index = out.current_pattern.clamp(0, out.patterns.len() as i32 - 1);
            let clip = Clip {
                pattern: index,
                length: out.patterns[index as usize].effective_length(out.meter()),
                ..Default::default()
            };
            music_length = clip.length;
            out.playlist = CowVector::from_vec(vec![clip]);
        } else {
            music_length = out.playlist.iter().map(|c| c.end()).max().unwrap_or(0);
        }

        // empty pattern in the tail: extends the song without playing anything. One extra bar of
        // slack because the last rendered block goes slightly past the end and must not wrap.
        if tail_ticks > 0 {
            let tail_ticks = tail_ticks + out.bar_ticks();
            out.patterns.push(Pattern { name: "(tail)".to_string(), ..Default::default() });
            out.playlist.push(Clip {
                pattern: out.patterns.len() as i32 - 1,
                start: music_length,
                length: tail_ticks,
                ..Default::default()
            });
        }

        out.mode = PlayMode::Song;
        out.loop_start = 0; // export ignores the loop region
        out.loop_end = 0;
        (out, music_length)
    }

    // A copy that plays only `track` (and what it needs: sources, keys): a stem render.
    pub fn make_bounce_song(song: &Song, track: i32) -> Song {
        let mut out = song.clone();
        if track <= 0 || track >= out.mixer.size() as i32 {
            return out;
        }

        for t in out.mixer.edit() {
            t.solo = false;
        }
        {
            let insert = &mut out.mixer.edit()[track as usize];
            insert.sends.clear();
            insert.to_master = true;
            insert.master_level = 1.0; // the insert's own output: its route level to Master is the route's
            insert.muted = false;
            insert.solo = true; // it and whatever feeds it are audible
        }

        // What the insert's effects listen to plays too, unheard, so the stems add up to the mix.
        let n = out.mixer.size() as i32;
        let heard = out.solo_audible();
        let mut in_set = vec![false; n as usize];
        let mut stack = Vec::new();
        for u in 1..n {
            if heard[u as usize] {
                for k in bounce_keys_of(&out, u) {
                    if !heard[k as usize] && !in_set[k as usize] {
                        in_set[k as usize] = true;
                        stack.push(k);
                    }
                }
            }
        }
        while let Some(u) = stack.pop() {
            let mut more = bounce_feeders_of(&out, u);
            more.extend(bounce_keys_of(&out, u));
            for src in more {
                if !in_set[src as usize] && !heard[src as usize] {
                    in_set[src as usize] = true;
                    stack.push(src);
                }
            }
        }
        if in_set.iter().any(|&c| c) {
            for u in 1..n {
                if in_set[u as usize] {
                    let m = &mut out.mixer.edit()[u as usize];
                    m.solo = true;
                    m.solo_sources = true;
                }
            }
            // the newly heard inserts send nowhere outside the keys' set
            for _pass in 0..4 {
                let now = out.solo_audible();
                let mut changed = false;
                for u in 1..n {
                    if !now[u as usize] || heard[u as usize] {
                        continue;
                    }
                    let m = &mut out.mixer.edit()[u as usize];
                    changed = changed || m.to_master;
                    m.to_master = false;
                    let before = m.sends.len();
                    m.sends.retain(|s| s.target > 0 && s.target < n && in_set[s.target as usize]);
                    changed = changed || m.sends.len() != before;
                }
                if !changed {
                    break;
                }
            }
        }

        // the Master neutral: nothing of it may be in the file
        {
            let master = &mut out.mixer.edit()[0];
            master.effects.clear();
            master.volume = UNITY_FADER;
            master.pan = 0.0;
            master.muted = false;
            master.stereo = 0.0;
            master.invert_phase = false;
            master.swap_channels = false;
            master.eq = TrackEq::default();
        }
        let on_master = |t: &AutomationTarget| super::session_ids::refs::targets_insert(t) && t.index == 0;
        for a in out.automations.edit() {
            if on_master(&a.target) {
                a.target = AutomationTarget::default();
            }
        }
        for p in &mut out.patterns {
            p.events.retain(|lane| !on_master(&lane.target));
        }
        out.initial_values.retain(|v| !on_master(&v.target));
        out.mode = PlayMode::Song;
        out
    }

    // Turns a bounce's audio into a new insert + audio clip channel; returns the new insert, or -1.
    pub fn apply_bounce(song: &mut Song, track: i32, sample_path: &str, length: i64) -> i32 {
        if track <= 0 || track >= song.mixer.size() as i32 || song.mixer.size() as i32 >= MAX_MIXER_TRACKS {
            return -1;
        }

        let original = &song.mixer[track as usize];
        let copy = MixerTrack {
            name: format!("{} (audio)", original.name),
            to_master: original.to_master,
            master_level: original.master_level,
            sends: original.sends.clone(),
            ..Default::default()
        };
        song.mixer.edit()[track as usize].muted = true;
        song.mixer.push(copy);
        let new_track = song.mixer.size() as i32 - 1;

        let c = ChannelDef {
            name: song.mixer[new_track as usize].name.clone(),
            instrument: InstrumentKind::AudioClip,
            sampler: SamplerSettings { declick_mode: AUDIO_CLIP_DECLICK_MODE, ..Default::default() },
            sample_path: sample_path.to_string(),
            mixer_track: new_track,
            volume: AUDIO_CLIP_UNITY_VOLUME,
            ..Default::default()
        };
        song.channels.push(c);

        let mut lane = 0;
        for clip in song.playlist.iter() {
            lane = lane.max(clip.track + 1);
        }
        song.playlist.push(Clip {
            kind: ClipKind::Audio,
            channel: song.channels.size() as i32 - 1,
            track: lane,
            length,
            ..Default::default()
        });
        new_track
    }
}

// The channel PITCH knob: the sampler's pitch as a 0..1 value around the channel's own shift.
pub fn channel_pitch_shift(c: &ChannelDef) -> f32 {
    (60 - c.misc.root_note) as f32 + if c.sampler.keep_pitch { c.sampler.fl_stretch_pitch as f32 / 100.0 } else { 0.0 }
}
pub fn channel_pitch_value(c: &ChannelDef) -> f32 {
    (((c.sampler.pitch - channel_pitch_shift(c)) / 48.0 + 1.0) * 0.5).clamp(0.0, 1.0)
}
pub fn channel_pitch_semitones(v: f32) -> f32 {
    (v.clamp(0.0, 1.0) * 2.0 - 1.0) * 48.0 // (the knob's range does not hold it)
}

// FL's fader law: position 0..1 ↔ gain.
pub fn fader_gain(position: f32) -> f32 {
    let v = position.clamp(0.0, 1.0) * 1.25;
    (11.0f32.powf(v) - 1.0) / 10.0
}
pub fn fader_position(gain: f32) -> f32 {
    if !(gain > 0.0) {
        return 0.0;
    }
    ((10.0 * gain as f64 + 1.0).ln() / 11.0f64.ln() / 1.25) as f32
}

// The value field behind output k of a panel (a Dashboard's control, an XY pad's X then Y).
fn surface_output_value(controls: &[SurfaceControl], mut k: i32) -> Option<f32> {
    if k < 0 {
        return None;
    }
    for c in controls {
        if k < c.outputs() {
            return Some(if k == 0 { c.value } else { c.value_y });
        }
        k -= c.outputs();
    }
    None
}
fn surface_output_value_mut(controls: &mut [SurfaceControl], mut k: i32) -> Option<&mut f32> {
    if k < 0 {
        return None;
    }
    for c in controls {
        let n = c.outputs();
        if k < n {
            return Some(if k == 0 { &mut c.value } else { &mut c.value_y });
        }
        k -= n;
    }
    None
}

fn bounce_feeders_of(out: &Song, u: i32) -> Vec<i32> {
    let n = out.mixer.size() as i32;
    let mut f = Vec::new();
    for src in 1..n {
        if src == u {
            continue;
        }
        let mut feeds = out.routes(src, u);
        for fx in out.mixer[src as usize].effects.iter() {
            for o in 0..MAX_SLOT_SENDS {
                if !feeds {
                    feeds = slot_send_target(fx, o) == u;
                }
            }
        }
        for tap in fruity_sends_of(out, src) {
            feeds = feeds || tap.target == u;
        }
        if feeds {
            f.push(src);
        }
    }
    f
}

fn bounce_keys_of(out: &Song, u: i32) -> Vec<i32> {
    let n = out.mixer.size() as i32;
    let mut k = Vec::new();
    for fx in out.mixer[u as usize].effects.iter() {
        let c = slot_connections(out, u, fx);
        for source in [
            fx.sidechain,
            fx.sidechain2,
            if c.routed { c.main_source } else { -1 },
            if c.routed { c.side_source } else { -1 },
        ] {
            if source > 0 && source < n && source != u {
                k.push(source);
            }
        }
    }
    k
}

// ---- sends and hosted connections ----

// Every insert a track's slots send to (Fruity Send / Transmitter / Patcher / a hosted effect's Connections).
pub fn fruity_sends_of(song: &Song, track: i32) -> Vec<SlotSendTap> {
    let mut out = Vec::new();
    let n = song.mixer.size() as i32;
    if track <= 0 || track >= n {
        return out;
    }
    let slots = &song.mixer[track as usize].effects;
    for s in 0..(slots.size() as i32).min(MAX_EFFECT_SLOTS as i32) {
        let slot = &slots[s as usize];
        if slot.kind == EffectKind::Plugin {
            // a hosted effect's output pairs that its Connections send elsewhere, after its processing
            let c = slot_connections(song, track, slot);
            for o in 0..MAX_PLUGIN_CONNECTIONS as i32 {
                if !c.routed {
                    break;
                }
                let target = c.outputs[o as usize];
                if target >= 0 && target < n && target != track {
                    out.push(SlotSendTap { slot: s, target, output: o, after_slot: true });
                }
            }
            continue;
        }
        for o in 0..MAX_SLOT_SENDS {
            let target = slot_send_target(slot, o);
            if target > 0 && target < n && target != track {
                out.push(SlotSendTap {
                    slot: s,
                    target,
                    output: o,
                    after_slot: slot.kind == EffectKind::Transmitter || slot.kind == EffectKind::Equo,
                });
            }
        }
    }
    out
}

pub fn insert_input_list(song: &Song, track: i32) -> Vec<i32> {
    let mut list = vec![track];
    for from in 1..song.mixer.size() as i32 {
        if from != track && song.routes(from, track) {
            list.push(from);
        }
    }
    list
}

pub fn insert_output_list(song: &Song, track: i32) -> Vec<i32> {
    let mut list = vec![track];
    if track <= 0 || track >= song.mixer.size() as i32 {
        return list;
    }
    for to in 0..song.mixer.size() as i32 {
        if to != track && song.routes(track, to) {
            list.push(to);
        }
    }
    list
}

fn connection_source(song: &Song, track: i32, k: i32, sources: &mut Vec<i32>) -> i32 {
    if k <= 0 {
        return -1;
    }
    if sources.is_empty() {
        *sources = insert_input_list(song, track);
    }
    if (k as usize) < sources.len() {
        sources[k as usize]
    } else {
        -1
    }
}

// A hosted effect's Processing › Connections as the engine plays them.
pub fn slot_connections(song: &Song, track: i32, slot: &EffectSlot) -> SlotConnections {
    let mut c = SlotConnections::default();
    let n = song.mixer.size() as i32;
    let r = &slot.plugin;
    if slot.kind != EffectKind::Plugin || track <= 0 || track >= n || (r.inputs.is_empty() && r.outputs.is_empty()) {
        return c;
    }
    c.routed = true;
    // an inactive input / output: silent, unless "Process inactive inputs and outputs" (on by default)
    let on = |route: &PluginOutputRoute| route.is_active(true) || r.process_inactive;
    let at = |list: &[PluginOutputRoute], k: usize| list.get(k).copied().unwrap_or_default();

    // index k = entry k of the inputs list; 0 or past the list = the slot's own input
    let mut sources = Vec::new();
    let in1 = at(&r.inputs, 0);
    let in2 = at(&r.inputs, 1);
    c.main_source = if on(&in1) { connection_source(song, track, in1.offset, &mut sources) } else { -2 };
    // input 2: the slot's side input source (the SC picker), else its index
    if !on(&in2) {
        c.side_source = -2;
    } else if slot.sidechain > 0 && slot.sidechain != track && slot.sidechain < n {
        c.side_source = slot.sidechain;
    } else {
        c.side_source = connection_source(song, track, in2.offset, &mut sources);
    }

    // outputs: index 0 = into the insert; k = entry k of the outputs list, past its end the last one
    let mut targets = Vec::new();
    for o in 0..MAX_PLUGIN_CONNECTIONS as i32 {
        let route = r.output_route(o);
        if !on(&route) {
            c.outputs[o as usize] = -2;
        } else if route.offset < 0 {
            c.outputs[o as usize] = 0;
        } else if route.offset > 0 {
            if targets.is_empty() {
                targets = insert_output_list(song, track);
            }
            if targets.len() > 1 {
                let idx = (route.offset as usize).min(targets.len() - 1);
                c.outputs[o as usize] = targets[idx];
            }
        }
    }
    c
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

// After a pattern edit, its clips follow its length: a clip that was auto-sized to the old
// length (offset 0) takes the new one.
pub fn follow_pattern_lengths(before: &[i64], song: &mut Song) {
    if before.len() != song.patterns.len() {
        return; // patterns added, removed or moved: their clips are handled by that edit
    }
    for (i, &old) in before.iter().enumerate() {
        let now = song.patterns[i].effective_length(song.meter());
        if now == old || old <= 0 {
            continue;
        }
        // a draft length (a clip drawn to write into) never shrinks its clips
        if song.patterns[i].draft_length && now < old {
            continue;
        }
        let i = i as i32;
        song.for_each_clip_list(|clips| {
            for c in clips.iter_mut() {
                if c.kind == ClipKind::Pattern && c.pattern == i && c.offset == 0 && c.length == old {
                    c.length = now;
                }
            }
        });
    }
}

// The first channel (rack order) with notes in pattern `pattern`, or −1.
pub fn first_channel_with_notes(song: &Song, pattern: i32) -> i32 {
    if pattern < 0 || pattern >= song.patterns.len() as i32 {
        return -1;
    }
    let mut first = -1;
    for n in song.patterns[pattern as usize].notes.iter() {
        if n.channel >= 0
            && n.channel < song.channels.size() as i32
            && (first < 0 || n.channel < first)
        {
            first = n.channel;
        }
    }
    first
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
    fn bars_follow_the_meter_and_signature_changes() {
        let mut s = Song::default();
        s.beats_per_bar = 6;
        s.beat_unit = 8;
        let bars = s.bars_between(0, 9 * PPQ);
        assert_eq!(bars.len(), 3);
        assert_eq!(bars[0].length, 3 * PPQ);
        assert_eq!(bars[1].tick, 3 * PPQ);
        assert_eq!(bars[2].tick, 6 * PPQ);
        assert_eq!(bars[2].number, 3);
        assert_eq!(s.bar_at(7 * PPQ).number, 3);
        assert_eq!(s.bar_at(7 * PPQ).tick, 6 * PPQ);

        s.add_marker(Marker { tick: 6 * PPQ, numerator: 4, denominator: 4, ..Default::default() });
        let mixed = s.bars_between(0, 14 * PPQ);
        assert_eq!(mixed.len(), 4);
        assert_eq!(mixed[2].tick, 6 * PPQ);
        assert_eq!(mixed[2].length, 4 * PPQ);
        assert_eq!(mixed[3].tick, 10 * PPQ);
    }

    #[test]
    fn song_length_follows_clips_blocks_and_the_pattern() {
        let mut s = Song::default();
        let bar = s.bar_ticks();
        assert_eq!(s.song_length(), bar); // (empty: one bar)
        s.patterns.push(Pattern::default());
        s.patterns[0].notes.push(Note { start: 2 * bar, length: 10, ..Default::default() });
        assert_eq!(s.song_length(), 3 * bar); // (the current pattern's length)
        s.playlist.push(Clip { length: bar + 5, ..Default::default() });
        assert_eq!(s.song_length(), bar + 5); // (a clip: its exact end)
        s.pattern_blocks_on = true;
        s.blocks.push(PatternBlock { pattern: 0, start: 5 * bar, muted: false });
        assert_eq!(s.song_length(), 8 * bar); // (the block plays to 5 bars + 3)
    }

    #[test]
    fn song_length_follows_video_clips() {
        let mut s = Song::default();
        let bar = s.bar_ticks();
        s.video_tracks.push(VideoTrack {
            clips: vec![crate::song::video::VideoClip { start: 0.0, length: 4.0, ..Default::default() }],
            ..Default::default()
        });
        // 4 s at the default tempo, past the first bar
        let ticks = (videotrack::ticks_for_seconds(&s, 4.0) - 1e-6).ceil() as i64;
        assert!(ticks > bar);
        assert_eq!(s.song_length(), ticks);
    }

    #[test]
    fn removing_a_pattern_moves_everything_after_it() {
        let mut s = Song::default();
        s.patterns.push(Pattern::default());
        s.patterns.push(Pattern::default());
        s.patterns.push(Pattern::default());
        s.current_pattern = 2;
        s.playlist.push(Clip { kind: ClipKind::Pattern, pattern: 1, ..Default::default() });
        s.playlist.push(Clip { kind: ClipKind::Pattern, pattern: 2, ..Default::default() });
        s.playlist.push(Clip { kind: ClipKind::Audio, pattern: 2, ..Default::default() });
        s.blocks.push(PatternBlock { pattern: 2, start: 0, muted: false });
        s.channels.push(ChannelDef { loop_starter_pattern: 2, ..Default::default() });
        s.remove_pattern(1);
        assert_eq!(s.patterns.len(), 2);
        assert_eq!(s.current_pattern, 1);
        assert_eq!(s.playlist.size(), 2);
        assert_eq!(s.playlist[0].kind, ClipKind::Pattern);
        assert_eq!(s.playlist[0].pattern, 1); // (the old pattern 2)
        assert_eq!(s.playlist[1].kind, ClipKind::Audio);
        assert_eq!(s.playlist[1].pattern, 2); // (an audio clip's pattern field is untouched)
        assert_eq!(s.blocks[0].pattern, 1);
        assert_eq!(s.channels[0].loop_starter_pattern, 1);
    }

    #[test]
    fn routes_sends_and_levels() {
        let mut s = Song::default();
        s.mixer = CowVector::from_vec(Song::default_mixer(3));
        assert!(s.routes(1, 0)); // (to Master by default)
        assert!(!s.routes(0, 1)); // (Master has no sends)
        assert_eq!(s.route_level(1, 0), 1.0);
        s.set_route_level(1, 0, 0.5);
        assert_eq!(s.route_level(1, 0), 0.5);
        assert!(s.can_route(1, 2));
        s.set_route(1, 2, true, 0.25);
        assert!(s.routes(1, 2));
        assert_eq!(s.route_level(1, 2), 0.25);
        assert!(!s.send_pre(1, 2));
        s.set_send_pre(1, 2, true);
        assert!(s.send_pre(1, 2));
        s.set_route_level(1, 2, 2.0);
        assert_eq!(s.route_level(1, 2), MAX_FADER_GAIN);
        s.set_route(1, 2, false, 0.0);
        assert!(!s.routes(1, 2));
        // a cycle is refused
        s.set_route(2, 1, true, 1.0);
        assert!(!s.can_route(1, 2));
        s.set_route(1, 2, true, 1.0);
        assert!(!s.routes(1, 2));
    }

    #[test]
    fn hosted_connections_and_sends() {
        let mut s = Song::default();
        s.mixer = CowVector::from_vec(Song::default_mixer(3)); // tracks 0..3
        s.set_route(2, 1, true, 1.0);
        assert_eq!(insert_input_list(&s, 1), vec![1, 2]);
        assert_eq!(insert_output_list(&s, 1), vec![1, 0]); // (Master by default)
        assert_eq!(insert_input_list(&s, 0), vec![0, 1, 2, 3]); // (every insert reaches Master)

        let mut slot = EffectSlot { kind: EffectKind::Plugin, ..Default::default() };
        slot.plugin.id = "x".into();
        slot.plugin.inputs = vec![PluginOutputRoute { offset: 1, active: 1 }, PluginOutputRoute::default()];
        slot.plugin.outputs = vec![PluginOutputRoute { offset: 1, active: 1 }];
        let c = slot_connections(&s, 1, &slot);
        assert!(c.routed);
        assert_eq!(c.main_source, 2); // (the second insert feeding track 1)
        assert_eq!(c.side_source, -1); // (index 0: the slot's own input)
        assert_eq!(c.outputs[0], 0); // (the second output target: Master)
        assert_eq!(c.outputs[1], -1);
        slot.sidechain = 3;
        assert_eq!(slot_connections(&s, 1, &slot).side_source, 3);
        slot.plugin.process_inactive = true;
        slot.plugin.inputs[0].active = 0;
        assert_eq!(slot_connections(&s, 1, &slot).main_source, 2);

        let mut send = EffectSlot { kind: EffectKind::FruitySend, ..Default::default() };
        send.params[3] = 2.0 / (MAX_MIXER_TRACKS - 1) as f32;
        s.mixer.edit()[1].effects.push(send);
        let taps = fruity_sends_of(&s, 1);
        assert_eq!(taps, vec![SlotSendTap { slot: 0, target: 2, output: 0, after_slot: false }]);
        s.mixer.edit()[1].effects.push(EffectSlot { kind: EffectKind::Transmitter, send_tracks: [3, 0], ..Default::default() });
        let taps = fruity_sends_of(&s, 1);
        assert!(taps.iter().any(|t| t.slot == 1 && t.target == 3 && t.after_slot));
        assert!(fruity_sends_of(&s, 0).is_empty());
    }

    #[test]
    fn mixer_order_follows_sends() {
        let mut s = Song::default();
        s.mixer = CowVector::from_vec(Song::default_mixer(3));
        assert_eq!(s.mixer_order(), vec![1, 2, 3]);
        s.set_route(1, 3, true, 1.0);
        assert_eq!(s.mixer_order(), vec![1, 2, 3]);
        // a cycle leaves the leftovers at the end, in numeric order
        s.mixer.edit()[3].sends.push(MixerSend { target: 1, ..Default::default() });
        let order = s.mixer_order();
        assert_eq!(order.len(), 3);
        assert!(order.contains(&1) && order.contains(&2) && order.contains(&3));
    }

    #[test]
    fn solo_keeps_its_signal_path() {
        let mut s = Song::default();
        s.mixer = CowVector::from_vec(Song::default_mixer(3));
        assert_eq!(s.solo_audible(), vec![true, true, true, true]);
        s.mixer.edit()[2].solo = true;
        assert_eq!(s.solo_audible(), vec![true, false, true, false]);
        // its source plays when it is soloed with its sources
        s.set_route(1, 2, true, 1.0);
        assert_eq!(s.solo_audible(), vec![true, true, true, false]);
        s.mixer.edit()[2].solo_sources = false;
        assert_eq!(s.solo_audible(), vec![true, false, true, false]);
        // a locked track is not silenced
        s.mixer.edit()[3].lock_state = true;
        assert_eq!(s.solo_audible(), vec![true, false, true, true]);
    }

    #[test]
    fn effect_slots_swap_and_remove_with_their_automation() {
        use crate::song::automation::AutomationLiveSource;
        let mut s = Song::default();
        s.mixer = CowVector::from_vec(Song::default_mixer(2));
        s.mixer.edit()[1].effects.push(EffectSlot { title: "a".into(), ..Default::default() });
        s.mixer.edit()[1].effects.push(EffectSlot { title: "b".into(), ..Default::default() });
        s.automations.push(Automation {
            target: AutomationTarget { kind: AutomationTargetKind::EffectParam, index: 1, slot: 0, ..Default::default() },
            source: AutomationLiveSource { track: 1, slot: 0, ..Default::default() },
            ..Default::default()
        });
        s.swap_effect_slots(1, 0, 1);
        assert_eq!(s.mixer[1].effects[0].title, "b");
        assert_eq!(s.automations[0].source.slot, 1);
        assert_eq!(s.automations[0].target.slot, 1);
        s.remove_effect_slot(1, 0);
        assert_eq!(s.mixer[1].effects.size(), 1);
        assert_eq!(s.automations[0].source.slot, 0);
        assert_eq!(s.automations[0].target.slot, 0);
        s.remove_effect_slot(1, 0);
        assert!(s.mixer[1].effects.is_empty());
        assert_eq!(s.automations[0].source.track, -1);
        assert_eq!(s.automations[0].target.kind, AutomationTargetKind::None);
    }

    #[test]
    fn shared_instances_get_their_own() {
        use crate::song::values::InstanceTag;
        let mut s = Song::default();
        let shared = InstanceTag::default();
        s.channels.push(ChannelDef { instance: shared.clone(), ..Default::default() });
        s.channels.push(ChannelDef { instance: shared.clone(), ..Default::default() });
        s.mixer = CowVector::from_vec(Song::default_mixer(1));
        s.mixer.edit()[0].effects.push(EffectSlot { instance: shared.clone(), ..Default::default() });
        s.mixer.edit()[0].effects.push(EffectSlot { instance: shared.clone(), ..Default::default() });
        s.unique_instances();
        assert_ne!(s.channels[0].instance.id, s.channels[1].instance.id);
        assert_ne!(s.mixer[0].effects[0].instance.id, s.mixer[0].effects[1].instance.id);
        // already unique: unchanged
        let ids = (s.channels[0].instance.id, s.channels[1].instance.id);
        s.unique_instances();
        assert_eq!((s.channels[0].instance.id, s.channels[1].instance.id), ids);
    }

    #[test]
    fn removing_an_automation_moves_its_followers() {
        let mut s = Song::default();
        s.automations.push(Automation::default());
        s.automations.push(Automation::default());
        s.automations.push(Automation::default());
        s.patterns.push(Pattern::default());
        s.patterns[0].auto_notes.push(Note { channel: 2, ..Default::default() });
        s.playlist_tracks.push(PlaylistTrack { lanes: vec![AutomationLane { automation: 1, ..Default::default() }], ..Default::default() });
        s.playlist.push(Clip { kind: ClipKind::Automation, automation: 2, ..Default::default() });
        s.remove_automation(0);
        assert_eq!(s.automations.size(), 2);
        assert_eq!(s.patterns[0].auto_notes[0].channel, 1);
        assert_eq!(s.playlist_tracks[0].lanes[0].automation, 0);
        assert_eq!(s.playlist[0].automation, 1);
    }

    #[test]
    fn removing_a_modulator_clears_its_targets() {
        let mut s = Song::default();
        s.modulators.push(Modulator::default());
        s.modulators.push(Modulator::default());
        s.midi_links.push(MidiLink {
            target: AutomationTarget { kind: AutomationTargetKind::ModulatorMacro, index: 1, ..Default::default() },
            ..Default::default()
        });
        s.remove_modulator(0);
        assert_eq!(s.modulators.len(), 1);
        assert_eq!(s.midi_links[0].target.index, 0);
    }

    #[test]
    fn default_song_has_a_template() {
        let s = Song::make_default();
        assert_eq!(s.mixer.size(), 17);
        assert_eq!(s.channels.size(), 5);
        assert_eq!(s.channels[0].name, "Kick");
        assert_eq!(s.channels[0].mixer_track, 1);
        assert_eq!(s.mixer[0].effects.size(), 1);
        assert_eq!(s.mixer[0].effects[0].kind, EffectKind::Limiter);
        assert_eq!(s.patterns.len(), 1);
        assert_eq!(s.patterns[0].name, "Pattern 1");
        assert!(s.patterns[0].has_step(0, 0));
        assert!(s.patterns[0].has_step(2, 2));
        assert!(!s.patterns[0].has_step(3, 0));
    }

    #[test]
    fn export_copy_expands_blocks_and_adds_a_tail() {
        let mut s = Song::default();
        s.patterns.push(Pattern::default());
        let (out, music) = Song::make_export_song(&s, false, 0);
        assert_eq!(out.playlist.size(), 1);
        assert_eq!(music, out.playlist[0].length);
        assert_eq!(out.mode, PlayMode::Song);
        // whole song: the clip end
        s.playlist.push(Clip { start: 0, length: 3 * s.bar_ticks(), ..Default::default() });
        let (out, music) = Song::make_export_song(&s, true, 0);
        assert_eq!(music, 3 * s.bar_ticks());
        assert_eq!(out.playlist.size(), 1);
        // a tail extends it with an empty pattern
        let (out, music) = Song::make_export_song(&s, true, 100);
        assert_eq!(out.patterns.len(), 2);
        assert_eq!(out.playlist.size(), 2);
        assert_eq!(out.playlist[1].start, music);
        assert_eq!(out.playlist[1].length, 100 + s.bar_ticks());
        // pattern blocks become clips
        s.pattern_blocks_on = true;
        s.blocks.push(PatternBlock { pattern: 0, start: 0, muted: false });
        let (out, _) = Song::make_export_song(&s, true, 0);
        assert!(!out.pattern_blocks_on && out.blocks.is_empty());
        assert!(out.playlist.iter().any(|c| c.track == patternblocks::BLOCK_TRACK));
    }

    #[test]
    fn bounce_soloes_the_stem_and_neutralizes_master() {
        let mut s = Song::default();
        s.mixer = CowVector::from_vec(Song::default_mixer(3));
        s.mixer.edit()[0].volume = 0.5;
        s.mixer.edit()[0].effects.push(EffectSlot::default());
        s.mixer.edit()[1].sends.push(MixerSend { target: 2, ..Default::default() });
        let out = Song::make_bounce_song(&s, 1);
        assert!(out.mixer[1].solo);
        assert!(out.mixer[1].sends.is_empty());
        assert!(out.mixer[1].to_master);
        assert_eq!(out.mixer[0].volume, UNITY_FADER);
        assert!(out.mixer[0].effects.is_empty());
        assert_eq!(out.mode, PlayMode::Song);
        // an invalid track: unchanged
        let same = Song::make_bounce_song(&s, 0);
        assert!(!same.mixer[1].solo);
    }

    #[test]
    fn apply_bounce_makes_an_audio_insert_and_clip() {
        let mut s = Song::default();
        s.mixer = CowVector::from_vec(Song::default_mixer(2));
        s.playlist.push(Clip { track: 4, ..Default::default() });
        let insert = Song::apply_bounce(&mut s, 1, "/tmp/x.wav", 960);
        assert_eq!(insert, 3);
        assert!(s.mixer[1].muted);
        assert_eq!(s.mixer[3].name, "Insert 1 (audio)");
        assert_eq!(s.channels.size(), 1);
        assert_eq!(s.channels[0].instrument, InstrumentKind::AudioClip);
        assert_eq!(s.channels[0].sample_path, "/tmp/x.wav");
        assert_eq!(s.channels[0].mixer_track, 3);
        assert_eq!(s.channels[0].volume, AUDIO_CLIP_UNITY_VOLUME);
        assert_eq!(s.playlist[1].kind, ClipKind::Audio);
        assert_eq!(s.playlist[1].track, 5);
        assert_eq!(s.playlist[1].length, 960);
        assert_eq!(Song::apply_bounce(&mut s, 0, "", 0), -1);
    }

    #[test]
    fn target_values_read_and_write_the_model() {
        let mut s = Song::default();
        s.channels.push(ChannelDef { volume: 0.4, pan: -0.5, ..Default::default() });
        s.mixer = CowVector::from_vec(Song::default_mixer(2));
        let vol = AutomationTarget { kind: AutomationTargetKind::ChannelVolume, index: 0, ..Default::default() };
        assert_eq!(s.target_value(&vol), 0.4);
        assert!(s.set_target_value(&vol, 0.75));
        assert_eq!(s.channels[0].volume, 0.75);
        let pan = AutomationTarget { kind: AutomationTargetKind::ChannelPan, index: 0, ..Default::default() };
        assert_eq!(s.target_value(&pan), 0.25);
        assert!(s.set_target_value(&pan, 0.0));
        assert_eq!(s.channels[0].pan, -1.0);
        let bad = AutomationTarget { kind: AutomationTargetKind::ChannelVolume, index: 9, ..Default::default() };
        assert_eq!(s.target_value(&bad), -1.0);
        assert!(!s.set_target_value(&bad, 0.5));

        let tempo = AutomationTarget { kind: AutomationTargetKind::Tempo, ..Default::default() };
        assert!(s.set_target_value(&tempo, 0.5));
        assert!((s.target_value(&tempo) - 0.5).abs() < 1e-5);
        let xf = AutomationTarget { kind: AutomationTargetKind::Crossfader, ..Default::default() };
        assert!(s.set_target_value(&xf, 0.0));
        assert_eq!(s.crossfader, -1.0);

        s.set_route(1, 2, true, 1.0);
        let send = AutomationTarget { kind: AutomationTargetKind::MixerSend, index: 1, slot: 2, ..Default::default() };
        assert!(s.target_value(&send) >= 0.0);
        assert!(s.set_target_value(&send, 0.5));
        assert!((s.route_level(1, 2) - fader_gain(0.5)).abs() < 1e-6);

        s.mixer.edit()[1].effects.push(EffectSlot { mix: 0.2, ..Default::default() });
        s.mixer.edit()[1].effects.edit()[0].params[3] = 0.6;
        let ep = AutomationTarget { kind: AutomationTargetKind::EffectParam, index: 1, slot: 0, param: 3, ..Default::default() };
        assert_eq!(s.target_value(&ep), 0.6);
        assert!(s.set_target_value(&ep, 0.9));
        assert_eq!(s.mixer[1].effects[0].params[3], 0.9);
        let em = AutomationTarget { kind: AutomationTargetKind::EffectMix, index: 1, slot: 0, ..Default::default() };
        assert_eq!(s.target_value(&em), 0.2);

        s.vcas.push(Vca::default());
        let vca = AutomationTarget { kind: AutomationTargetKind::VcaLevel, index: 0, ..Default::default() };
        assert!(s.set_target_value(&vca, 0.3));
        assert_eq!(s.vcas[0].level, 0.3);
    }

    #[test]
    fn channel_pitch_and_sampler_knobs_are_targets() {
        let mut s = Song::default();
        s.channels.push(ChannelDef { instrument: InstrumentKind::Sampler, ..Default::default() });
        let pitch = AutomationTarget { kind: AutomationTargetKind::ChannelParam, index: 0, param: CHANNEL_PITCH_PARAM, ..Default::default() };
        assert_eq!(s.target_value(&pitch), 0.5);
        assert!(s.set_target_value(&pitch, 0.75));
        assert!((s.channels[0].sampler.pitch - 24.0).abs() < 1e-5);
        let attack = AutomationTarget { kind: AutomationTargetKind::ChannelParam, index: 0, param: samplerparam::ATTACK, ..Default::default() };
        assert!(s.set_target_value(&attack, 0.5));
        assert!((s.target_value(&attack) - 0.5).abs() < 1e-5);
        // a synth's knobs
        s.channels.edit()[0].instrument = InstrumentKind::Synth;
        let cutoff = AutomationTarget {
            kind: AutomationTargetKind::ChannelParam,
            index: 0,
            param: synthparam::target(synthparam::CUTOFF),
            ..Default::default()
        };
        assert!(s.set_target_value(&cutoff, 0.5));
        assert!((s.channels[0].synth.cutoff - 1000.0).abs() < 0.05);
        assert!((s.target_value(&cutoff) - 0.5).abs() < 1e-4);
        // a dashboard's output k
        s.channels.edit()[0].instrument = InstrumentKind::Dashboard;
        s.channels.edit()[0].patcher.surface.push(SurfaceControl { value: 0.3, ..Default::default() });
        let out = AutomationTarget { kind: AutomationTargetKind::ChannelParam, index: 0, param: 0, ..Default::default() };
        assert_eq!(s.target_value(&out), 0.3);
        assert!(s.set_target_value(&out, 0.8));
        assert_eq!(s.channels[0].patcher.surface[0].value, 0.8);
    }

    #[test]
    fn initial_values_apply_or_go_to_the_plugin() {
        let mut s = Song::default();
        s.mixer = CowVector::from_vec(Song::default_mixer(1));
        s.set_initial_value(AutomationTarget { kind: AutomationTargetKind::MixerVolume, index: 1, ..Default::default() }, 0.25);
        s.set_initial_value(AutomationTarget { kind: AutomationTargetKind::EffectMix, index: 9, ..Default::default() }, 0.5);
        let mut sent = Vec::new();
        s.apply_initial_values(|t, v| sent.push((t.kind, v)));
        assert_eq!(s.mixer[1].volume, 0.25);
        assert_eq!(sent, vec![(AutomationTargetKind::EffectMix, 0.5)]);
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
    fn patterns_keep_one_and_clamp() {        let mut s = Song::default();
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

    #[test]
    fn pattern_clips_follow_their_pattern_length() {
        let mut s = Song::default();
        s.patterns.push(Pattern::default());
        let before = s.pattern_lengths();
        assert_eq!(before, vec![s.meter().bar()]);
        s.playlist.push(Clip { pattern: 0, offset: 0, length: before[0], ..Default::default() });
        s.playlist.push(Clip { pattern: 0, offset: 10, length: before[0], ..Default::default() });
        s.playlist.push(Clip { pattern: 0, offset: 0, length: 123, ..Default::default() });
        let bar = s.meter().bar();
        s.patterns[0].notes.push(Note { start: 2 * bar, length: 10, ..Default::default() });
        follow_pattern_lengths(&before, &mut s);
        assert_eq!(s.playlist[0].length, 3 * bar);
        assert_eq!(s.playlist[1].length, before[0]); // (not at the pattern's start)
        assert_eq!(s.playlist[2].length, 123); // (resized by hand)
        // a draft length does not shrink its clips
        let mut d = Song::default();
        d.patterns.push(Pattern { draft_length: true, length_ticks: 2 * d.meter().bar(), ..Default::default() });
        let before = d.pattern_lengths();
        d.playlist.push(Clip { pattern: 0, offset: 0, length: before[0], ..Default::default() });
        d.patterns[0].notes.push(Note::default());
        follow_pattern_lengths(&before, &mut d);
        assert_eq!(d.playlist[0].length, before[0]);
        // a different pattern count is left alone
        follow_pattern_lengths(&[1], &mut d);
        assert_eq!(d.playlist[0].length, before[0]);
    }

    #[test]
    fn first_channel_with_notes_is_the_lowest() {
        let mut s = Song::default();
        s.channels.push(ChannelDef::default());
        s.channels.push(ChannelDef::default());
        s.patterns.push(Pattern::default());
        assert_eq!(first_channel_with_notes(&s, 0), -1);
        s.patterns[0].notes.push(Note { channel: 1, ..Default::default() });
        s.patterns[0].notes.push(Note { channel: 0, ..Default::default() });
        assert_eq!(first_channel_with_notes(&s, 0), 0);
        assert_eq!(first_channel_with_notes(&s, 1), -1);
        assert_eq!(first_channel_with_notes(&s, -1), -1);
        // a note of a channel that no longer exists is skipped
        s.patterns[0].notes.push(Note { channel: 9, ..Default::default() });
        assert_eq!(first_channel_with_notes(&s, 0), 0);
    }
}

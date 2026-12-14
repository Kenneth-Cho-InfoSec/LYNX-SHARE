//! The boundary between the format modules and the engine's song model.
//!
//! The C++ importers build a `lynx::Song`; the exporters read one. The full `Song` (core/Song.h) belongs to the
//! engine crate, so the format modules here talk to these two traits instead. `MemoryProject` is a complete
//! in-memory implementation so every format can be tested end to end without the engine.
//!
//! `ProjectSink` is what an importer needs (it only adds), `ProjectSource` what an exporter needs (it only reads).

use std::collections::BTreeMap;

pub type TrackId = usize;
pub type ChannelId = usize;
pub type PatternId = usize;
pub type SampleId = usize;
pub type InstrumentId = usize;

/// A named parameter of an imported instrument or effect. The importer keeps the source's own value
/// (FL's normalized 0..1, Ableton's raw value, ...) under the source's own name, so nothing is lost even
/// when the engine has no matching parameter.
#[derive(Clone, Debug, PartialEq)]
pub enum ParamValue {
    Float(f64),
    Int(i64),
    Bool(bool),
    Text(String),
    Bytes(Vec<u8>),
}

impl ParamValue {
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Float(v) => Some(*v),
            Self::Int(v) => Some(*v as f64),
            Self::Bool(v) => Some(if *v { 1.0 } else { 0.0 }),
            _ => None,
        }
    }
}

pub type Params = BTreeMap<String, ParamValue>;

#[derive(Clone, Debug, PartialEq)]
pub struct SongInfo {
    pub title: String,
    pub artist: String,
    pub genre: String,
    pub comments: String,
    pub url: String,
    pub bpm: f64,
    pub numerator: i32,
    pub denominator: i32,
    pub key_root: i32,
    pub key_minor: bool,
}

impl Default for SongInfo {
    fn default() -> Self {
        Self {
            title: String::new(),
            artist: String::new(),
            genre: String::new(),
            comments: String::new(),
            url: String::new(),
            bpm: 120.0,
            numerator: 4,
            denominator: 4,
            key_root: -1,
            key_minor: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum MarkerAction {
    #[default]
    Normal,
    TimeSignature,
    Tempo(u32), // BPM x 1000, as FL's tempo automation
    Loop,
    // FL's marker actions, kept by number so an exporter can write them back.
    MarkerLoop,
    MarkerSkip,
    MarkerPause,
    Start,
    PatternLength,
    BarOverride,
    PunchIn,
    PunchOut,
    LoopLength,
    KeyScale,
}

impl MarkerAction {
    /// FL's marker type (the `.flp` marker's action number).
    pub fn fl_code(self) -> i32 {
        match self {
            Self::Normal => 0,
            Self::MarkerLoop => 1,
            Self::MarkerSkip => 2,
            Self::MarkerPause => 3,
            Self::Loop => 4,
            Self::Start => 5,
            Self::PatternLength => 6,
            Self::BarOverride => 7,
            Self::TimeSignature => 8,
            Self::PunchIn => 9,
            Self::PunchOut => 10,
            Self::LoopLength => 11,
            Self::KeyScale => 12,
            Self::Tempo(_) => 0,
        }
    }

    pub fn from_fl_code(code: i32) -> Self {
        match code {
            1 => Self::MarkerLoop,
            2 => Self::MarkerSkip,
            3 => Self::MarkerPause,
            4 => Self::Loop,
            5 => Self::Start,
            6 => Self::PatternLength,
            7 => Self::BarOverride,
            8 => Self::TimeSignature,
            9 => Self::PunchIn,
            10 => Self::PunchOut,
            11 => Self::LoopLength,
            12 => Self::KeyScale,
            _ => Self::Normal,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct MarkerInfo {
    pub tick: i64,
    pub name: String,
    pub numerator: i32,
    pub denominator: i32,
    pub action: MarkerAction,
    /// Which arrangement the marker belongs to (0 for formats with a single arrangement).
    pub arrangement: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TrackKind {
    #[default]
    Generic,
    Instrument,
    Sampler,
    Drums,
    Audio,
    /// A folder / group track (Live's GroupTrack, FL's filter group, ...): other tracks route into it.
    Group,
}

#[derive(Clone, Debug)]
pub struct TrackInfo {
    pub name: String,
    pub audio: bool,
    pub muted: bool,
    pub kind: TrackKind,
    /// Which arrangement the track belongs to (0 for formats with a single arrangement).
    pub arrangement: usize,
}

impl Default for TrackInfo {
    fn default() -> Self {
        Self { name: String::new(), audio: false, muted: false, kind: TrackKind::Generic, arrangement: 0 }
    }
}

#[derive(Clone, Debug)]
pub struct SampleInfo {
    pub name: String,
    /// Where the sample was written, when an importer has a path for it.
    pub path: Option<String>,
    /// The raw sample bytes, when the importer could decode them.
    pub data: Option<Vec<u8>>,
    pub loop_start: Option<u32>,
    pub loop_end: Option<u32>,
    /// Bits per second of the sample data (0 = unknown).
    pub sample_rate: f64,
    pub bits: u16,
    pub channels: u16,
}

impl Default for SampleInfo {
    fn default() -> Self {
        Self {
            name: String::new(),
            path: None,
            data: None,
            loop_start: None,
            loop_end: None,
            sample_rate: 0.0,
            bits: 8,
            channels: 1,
        }
    }
}

#[derive(Clone, Debug)]
pub struct ZoneInfo {
    pub sample: SampleId,
    pub root_key: i32,
    pub low_key: i32,
    pub high_key: i32,
    pub low_velocity: i32,
    pub high_velocity: i32,
    /// Cents.
    pub tune: f32,
    /// −1..1.
    pub pan: f32,
}

impl Default for ZoneInfo {
    fn default() -> Self {
        Self { sample: 0, root_key: 60, low_key: 0, high_key: 127, low_velocity: 0, high_velocity: 127, tune: 0.0, pan: 0.0 }
    }
}

#[derive(Clone, Debug, Default)]
pub struct EnvelopeInfo {
    /// (tick, value 0..64) points.
    pub points: Vec<(i32, i32)>,
    pub sustain: i32,
    pub loop_start: i32,
    pub loop_end: i32,
    pub enabled: bool,
}

/// A named effect in a mixer insert: the source plugin's name, the engine kind it maps to (or the
/// source's own name when there is no equivalent), its raw state and every parameter the importer read.
#[derive(Clone, Debug, Default)]
pub struct EffectInfo {
    pub name: String,
    pub kind: String,
    pub enabled: bool,
    pub state: Vec<u8>,
    pub parameters: Params,
}

/// One mixer insert. `volume` / `pan` are 0..1 and −1..1 (fader position); `routes` are sends as
/// (target insert, level 0..1).
#[derive(Clone, Debug, Default)]
pub struct MixerInsertInfo {
    pub index: usize,
    pub name: String,
    pub colour: u32,
    pub muted: bool,
    pub solo: bool,
    pub invert_phase: bool,
    pub swap_channels: bool,
    pub effects_on: bool,
    pub output: i32,
    pub routes: Vec<(usize, f32)>,
    pub volume: f32,
    pub pan: f32,
    pub effects: Vec<EffectInfo>,
}

#[derive(Clone, Debug, Default)]
pub struct InstrumentInfo {
    pub name: String,
    /// The engine instrument kind this maps to ("sampler", "synth", "fpc", "layer", "patcher", ...),
    /// or the source's own generator name when there is no equivalent.
    pub kind: String,
    pub zones: Vec<ZoneInfo>,
    /// A named built-in preset, when the importer maps the patch to one.
    pub preset: Option<String>,
    pub volume_envelope: Option<EnvelopeInfo>,
    pub panning_envelope: Option<EnvelopeInfo>,
    /// Every parameter read from the source patch, under the source's own name.
    pub parameters: Params,
}

#[derive(Clone, Debug)]
pub struct ChannelInfo {
    pub name: String,
    pub instrument: Option<InstrumentId>,
    pub sample_path: String,
    pub mixer_track: i32,
    /// 0xRRGGBB.
    pub colour: u32,
    pub muted: bool,
    pub solo: bool,
    /// 0..1 fader position, −1..1 pan.
    pub volume: f32,
    pub pan: f32,
    /// The source channel type ("sampler", "audio_clip", "layer", ...), kept for the exporter.
    pub kind: String,
}

impl Default for ChannelInfo {
    fn default() -> Self {
        Self {
            name: String::new(),
            instrument: None,
            sample_path: String::new(),
            mixer_track: -1,
            colour: 0,
            muted: false,
            solo: false,
            volume: 1.0,
            pan: 0.0,
            kind: String::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct NoteInfo {
    pub start: i64,
    pub length: i64,
    pub key: i32,
    /// 0..1.
    pub velocity: f32,
    /// −1..1.
    pub pan: f32,
    pub channel: ChannelId,
    /// Cents.
    pub fine_pitch: f32,
    /// 0..1.
    pub release: f32,
    /// Where the sample starts playing, in sample frames (0 = its start).
    pub sample_offset: i64,
    /// 0..1.
    pub mod_x: f32,
    /// 0..1.
    pub mod_y: f32,
    pub group: u16,
    pub muted: bool,
    pub slide: bool,
    pub porta: bool,
}

#[derive(Clone, Debug, Default)]
pub struct PatternInfo {
    pub name: String,
    pub colour: Option<u32>,
    pub length_ticks: i64,
    pub notes: Vec<NoteInfo>,
}

impl PatternInfo {
    pub fn sort_notes(&mut self) {
        self.notes.sort_by_key(|n| n.start);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipKind {
    Pattern,
    Audio,
    Automation,
}

#[derive(Clone, Debug)]
pub struct ClipInfo {
    pub kind: ClipKind,
    pub track: TrackId,
    pub pattern: Option<PatternId>,
    pub channel: Option<ChannelId>,
    /// Index into `automations`, for `ClipKind::Automation`.
    pub automation: Option<usize>,
    pub start: i64,
    pub length: i64,
    pub offset: i64,
    pub offset_fraction: f32,
    pub muted: bool,
    pub gain: f32,
    pub pitch: f32,
    pub reversed: bool,
    pub stretch: f64,
    pub fade_in: i64,
    pub fade_out: i64,
    pub fade_in_tension: f32,
    pub fade_out_tension: f32,
    /// Which arrangement the clip belongs to (0 for formats with a single arrangement).
    pub arrangement: usize,
}

impl Default for ClipInfo {
    fn default() -> Self {
        Self {
            kind: ClipKind::Pattern,
            track: 0,
            pattern: None,
            channel: None,
            automation: None,
            start: 0,
            length: 0,
            offset: 0,
            offset_fraction: 0.0,
            muted: false,
            gain: 1.0,
            pitch: 0.0,
            reversed: false,
            stretch: 1.0,
            fade_in: 0,
            fade_out: 0,
            fade_in_tension: 0.0,
            fade_out_tension: 0.0,
            arrangement: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct MixerValue {
    pub channel: ChannelId,
    /// 0..1, the fader position (the engine's own curve).
    pub volume: f32,
    /// −1..1.
    pub pan: f32,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct TrackMixerValue {
    pub track: TrackId,
    /// 0..1, the fader position.
    pub volume: f32,
    /// −1..1.
    pub pan: f32,
}

/// What an automation lane drives. `ChannelParam` is the default when only `channel` is known.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AutomationTarget {
    ChannelParam { channel: ChannelId, param: u32 },
    EffectParam { insert: usize, slot: usize, param: u32 },
    MixerVolume { insert: usize },
    MixerPan { insert: usize },
    Tempo,
}

impl Default for AutomationTarget {
    fn default() -> Self {
        Self::ChannelParam { channel: 0, param: 0 }
    }
}

#[derive(Clone, Debug, Default)]
pub struct AutomationLane {
    pub channel: ChannelId,
    pub name: String,
    pub target: AutomationTarget,
    pub muted: bool,
    /// (tick, value).
    pub points: Vec<(i64, f32)>,
}

#[derive(Clone, Debug, Default)]
pub struct SectionInfo {
    pub start: i64,
    pub length: i64,
    pub name: String,
}

/// What an importer adds to a project. Implemented by the engine's song adapter and by `MemoryProject`.
pub trait ProjectSink {
    fn set_info(&mut self, info: SongInfo);
    fn add_marker(&mut self, marker: MarkerInfo);
    fn add_track(&mut self, track: TrackInfo) -> TrackId;
    fn set_track_muted(&mut self, track: TrackId, muted: bool);
    fn set_track_mixer(&mut self, value: TrackMixerValue);
    fn add_sample(&mut self, sample: SampleInfo) -> SampleId;
    fn add_instrument(&mut self, instrument: InstrumentInfo) -> InstrumentId;
    fn add_channel(&mut self, channel: ChannelInfo) -> ChannelId;
    fn set_mixer(&mut self, value: MixerValue);
    fn set_mixer_insert(&mut self, insert: MixerInsertInfo);
    fn add_pattern(&mut self, pattern: PatternInfo) -> PatternId;
    fn replace_pattern(&mut self, pattern: PatternId, content: PatternInfo);
    fn add_clip(&mut self, clip: ClipInfo);
    fn remove_pattern_clips(&mut self, track: TrackId);
    fn add_automation(&mut self, lane: AutomationLane);
    /// The automation lanes added so far: an automation clip points at the next one's index. A sink that keeps
    /// lanes should override it.
    fn automation_count(&self) -> usize {
        0
    }
    fn add_section(&mut self, section: SectionInfo);
}

/// What an exporter reads from a project. Implemented by the engine's song adapter and by `MemoryProject`.
pub trait ProjectSource {
    fn info(&self) -> &SongInfo;
    fn markers(&self) -> &[MarkerInfo];
    fn tracks(&self) -> &[TrackInfo];
    fn track_mixer(&self) -> &[TrackMixerValue];
    fn samples(&self) -> &[SampleInfo];
    fn instruments(&self) -> &[InstrumentInfo];
    fn channels(&self) -> &[ChannelInfo];
    fn mixer(&self) -> &[MixerValue];
    fn mixer_inserts(&self) -> &[MixerInsertInfo];
    fn patterns(&self) -> &[PatternInfo];
    fn clips(&self) -> &[ClipInfo];
    fn automations(&self) -> &[AutomationLane];
    fn sections(&self) -> &[SectionInfo];
}

/// A complete in-memory project: every operation of both traits is implemented and keeps its data.
#[derive(Clone, Debug, Default)]
pub struct MemoryProject {
    pub info: SongInfo,
    pub markers: Vec<MarkerInfo>,
    pub tracks: Vec<TrackInfo>,
    pub track_mixer: Vec<TrackMixerValue>,
    pub samples: Vec<SampleInfo>,
    pub instruments: Vec<InstrumentInfo>,
    pub channels: Vec<ChannelInfo>,
    pub mixer: Vec<MixerValue>,
    pub mixer_inserts: Vec<MixerInsertInfo>,
    pub patterns: Vec<PatternInfo>,
    pub clips: Vec<ClipInfo>,
    pub automations: Vec<AutomationLane>,
    pub sections: Vec<SectionInfo>,
}

impl MemoryProject {
    pub fn new() -> Self {
        Self::default()
    }

    /// Indices of the clips on a track, in playlist order.
    pub fn clips_on(&self, track: TrackId) -> Vec<usize> {
        self.clips.iter().enumerate().filter(|(_, c)| c.track == track).map(|(i, _)| i).collect()
    }

    pub fn sorted_clips(&self) -> Vec<&ClipInfo> {
        let mut v: Vec<&ClipInfo> = self.clips.iter().collect();
        v.sort_by_key(|c| c.start);
        v
    }
}

impl ProjectSink for MemoryProject {
    fn set_info(&mut self, info: SongInfo) {
        self.info = info;
    }
    fn add_marker(&mut self, marker: MarkerInfo) {
        self.markers.push(marker);
    }
    fn add_track(&mut self, track: TrackInfo) -> TrackId {
        self.tracks.push(track);
        self.tracks.len() - 1
    }
    fn set_track_muted(&mut self, track: TrackId, muted: bool) {
        if let Some(t) = self.tracks.get_mut(track) {
            t.muted = muted;
        }
    }
    fn set_track_mixer(&mut self, value: TrackMixerValue) {
        if let Some(m) = self.track_mixer.iter_mut().find(|m| m.track == value.track) {
            *m = value;
        } else {
            self.track_mixer.push(value);
        }
    }
    fn add_sample(&mut self, sample: SampleInfo) -> SampleId {
        self.samples.push(sample);
        self.samples.len() - 1
    }
    fn add_instrument(&mut self, instrument: InstrumentInfo) -> InstrumentId {
        self.instruments.push(instrument);
        self.instruments.len() - 1
    }
    fn add_channel(&mut self, channel: ChannelInfo) -> ChannelId {
        self.channels.push(channel);
        self.channels.len() - 1
    }
    fn set_mixer(&mut self, value: MixerValue) {
        if let Some(m) = self.mixer.iter_mut().find(|m| m.channel == value.channel) {
            *m = value;
        } else {
            self.mixer.push(value);
        }
    }
    fn set_mixer_insert(&mut self, insert: MixerInsertInfo) {
        if let Some(m) = self.mixer_inserts.iter_mut().find(|m| m.index == insert.index) {
            *m = insert;
        } else {
            self.mixer_inserts.push(insert);
        }
    }
    fn add_pattern(&mut self, pattern: PatternInfo) -> PatternId {
        self.patterns.push(pattern);
        self.patterns.len() - 1
    }
    fn replace_pattern(&mut self, pattern: PatternId, content: PatternInfo) {
        if pattern < self.patterns.len() {
            self.patterns[pattern] = content;
        }
    }
    fn add_clip(&mut self, clip: ClipInfo) {
        self.clips.push(clip);
    }
    fn remove_pattern_clips(&mut self, track: TrackId) {
        self.clips.retain(|c| !(c.track == track && c.kind == ClipKind::Pattern));
    }
    fn add_automation(&mut self, lane: AutomationLane) {
        self.automations.push(lane);
    }
    fn automation_count(&self) -> usize {
        self.automations.len()
    }
    fn add_section(&mut self, section: SectionInfo) {
        self.sections.push(section);
    }
}

impl ProjectSource for MemoryProject {
    fn info(&self) -> &SongInfo {
        &self.info
    }
    fn markers(&self) -> &[MarkerInfo] {
        &self.markers
    }
    fn tracks(&self) -> &[TrackInfo] {
        &self.tracks
    }
    fn track_mixer(&self) -> &[TrackMixerValue] {
        &self.track_mixer
    }
    fn samples(&self) -> &[SampleInfo] {
        &self.samples
    }
    fn instruments(&self) -> &[InstrumentInfo] {
        &self.instruments
    }
    fn channels(&self) -> &[ChannelInfo] {
        &self.channels
    }
    fn mixer(&self) -> &[MixerValue] {
        &self.mixer
    }
    fn mixer_inserts(&self) -> &[MixerInsertInfo] {
        &self.mixer_inserts
    }
    fn patterns(&self) -> &[PatternInfo] {
        &self.patterns
    }
    fn clips(&self) -> &[ClipInfo] {
        &self.clips
    }
    fn automations(&self) -> &[AutomationLane] {
        &self.automations
    }
    fn sections(&self) -> &[SectionInfo] {
        &self.sections
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_project_keeps_everything() {
        let mut p = MemoryProject::new();
        p.set_info(SongInfo { title: "T".into(), bpm: 140.0, ..Default::default() });
        let t = p.add_track(TrackInfo { name: "Drums".into(), ..Default::default() });
        let s = p.add_sample(SampleInfo { name: "kick".into(), data: Some(vec![1, 2, 3]), ..Default::default() });
        let i = p.add_instrument(InstrumentInfo {
            name: "kit".into(),
            zones: vec![ZoneInfo { sample: s, ..Default::default() }],
            ..Default::default()
        });
        let c = p.add_channel(ChannelInfo { name: "Kick".into(), instrument: Some(i), ..Default::default() });
        let pat = p.add_pattern(PatternInfo {
            name: "P".into(),
            length_ticks: 96,
            notes: vec![NoteInfo { start: 0, length: 24, key: 36, velocity: 1.0, channel: c, ..Default::default() }],
            ..Default::default()
        });
        p.add_clip(ClipInfo { track: t, pattern: Some(pat), ..Default::default() });
        p.set_mixer(MixerValue { channel: c, volume: 0.5, pan: -0.25 });
        p.set_track_mixer(TrackMixerValue { track: t, volume: 0.75, pan: 0.5 });
        p.add_automation(AutomationLane { channel: c, points: vec![(0, 1.0)], ..Default::default() });
        p.add_marker(MarkerInfo { tick: 96, action: MarkerAction::TimeSignature, numerator: 3, denominator: 4, ..Default::default() });
        p.add_section(SectionInfo { start: 0, length: 96, name: "Intro".into() });

        // through the source side, the same data comes back
        assert_eq!(p.info().title, "T");
        assert_eq!(p.info().bpm, 140.0);
        assert_eq!(p.tracks().len(), 1);
        assert_eq!(p.samples()[0].data.as_deref(), Some(&[1, 2, 3][..]));
        assert_eq!(p.instruments()[0].zones[0].sample, s);
        assert_eq!(p.channels()[0].instrument, Some(i));
        assert_eq!(p.patterns()[0].notes[0].channel, c);
        assert_eq!(p.clips()[0].pattern, Some(pat));
        assert_eq!(p.mixer()[0].pan, -0.25);
        assert_eq!(p.track_mixer()[0].volume, 0.75);
        assert_eq!(p.automations()[0].points[0], (0, 1.0));
        assert_eq!(p.markers()[0].numerator, 3);
        assert_eq!(p.sections()[0].name, "Intro");

        // replace / remove
        p.replace_pattern(pat, PatternInfo { name: "Q".into(), ..Default::default() });
        assert_eq!(p.patterns()[pat].name, "Q");
        p.remove_pattern_clips(t);
        assert!(p.clips().is_empty());
    }
}

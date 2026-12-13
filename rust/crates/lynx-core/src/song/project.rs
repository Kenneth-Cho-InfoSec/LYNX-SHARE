//! Project-level Song types: arrangements, grooves, the clip grid, session info and view settings.
//! Port of the matching structs of `Song.h`.

use crate::cowvector::CowVector;

use super::automation::AutomationPoint;
use super::clip::Clip;
use super::marker::Marker;
use super::meter::PPQ;

// How an insert's stereo output reaches its hardware output target.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum OutputMode {
    #[default]
    Stereo,
    MonoSum,
    MonoLeft,
    MonoRight,
}

pub const OUTPUT_DEFAULT: i32 = -2; // Master: the device's first output pair; inserts: none
pub const OUTPUT_NONE: i32 = -1; // no hardware output

// FL's PAT / SONG switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum PlayMode {
    #[default]
    Pattern,
    Song,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bar {
    pub tick: i64,
    pub length: i64,
    pub number: i32,
}

impl Default for Bar {
    fn default() -> Self {
        Self { tick: 0, length: 0, number: 1 }
    }
}

// FL's legacy Pattern Blocks: a whole instance of a pattern starting on a bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct PatternBlock {
    pub pattern: i32,
    pub start: i64,
    pub muted: bool,
}

// A song section of the Sections lane: [start, start + length) on whole bars.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct SongSection {
    pub start: i64,
    pub length: i64,
    pub name: String,
    pub colour: u32,
    pub uid: u64,
}

impl SongSection {
    pub fn end(&self) -> i64 {
        self.start + self.length
    }
}

// A time range on chosen Playlist tracks only, or on one automation lane.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrackRange {
    pub from: i64,
    pub to: i64,
    pub tracks: Vec<i32>,
    pub lane_automation: i32,
}

impl TrackRange {
    pub fn empty(&self) -> bool {
        self.to <= self.from || self.tracks.is_empty()
    }
    pub fn covers(&self, track: i32) -> bool {
        self.tracks.binary_search(&track).is_ok()
    }
    pub fn top(&self) -> i32 {
        self.tracks.first().copied().unwrap_or(0)
    }
}

impl Default for TrackRange {
    fn default() -> Self {
        Self { from: 0, to: 0, tracks: Vec::new(), lane_automation: -1 }
    }
}

// A chord of the Chord lane.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SongChord {
    pub start: i64,
    pub length: i64,
    pub root: i32,
    pub quality: i32,
    pub extensions: Vec<i32>,
    pub bass: i32, // pitch class, -1 = the root
    pub uid: u64,
}

impl Default for SongChord {
    fn default() -> Self {
        Self { start: 0, length: 0, root: 0, quality: 0, extensions: Vec::new(), bass: -1, uid: 0 }
    }
}

impl SongChord {
    pub fn end(&self) -> i64 {
        self.start + self.length
    }
}

// A Playlist arrangement (FL allows several per project).
#[derive(Clone, Debug, PartialEq)]
pub struct Arrangement {
    pub name: String,
    pub clips: CowVector<Clip>,
    pub loop_start: i64,
    pub loop_end: i64,
    pub markers: Vec<Marker>,
    pub uid: u64,
    pub blocks: Vec<PatternBlock>,
    pub sections: Vec<SongSection>,
    pub chords: Vec<SongChord>,
}

impl Default for Arrangement {
    fn default() -> Self {
        Self {
            name: "Arrangement 1".to_string(),
            clips: CowVector::default(),
            loop_start: 0,
            loop_end: 0,
            markers: Vec::new(),
            uid: 0,
            blocks: Vec::new(),
            sections: Vec::new(),
            chords: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum GrooveBase {
    Quarter,
    Eighth,
    EighthTriplet,
    #[default]
    Sixteenth,
    SixteenthTriplet,
    ThirtySecond,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GroovePoint {
    pub tick: i64,
    pub velocity: f32,
}

impl Default for GroovePoint {
    fn default() -> Self {
        Self { tick: 0, velocity: 1.0 }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Groove {
    pub id: u32,
    pub name: String,
    pub base: GrooveBase,
    pub quantize: f32,
    pub timing: f32,
    pub random: f32,
    pub velocity: f32,
    pub length: i64,
    pub points: Vec<GroovePoint>,
}

impl Default for Groove {
    fn default() -> Self {
        Self {
            id: 0,
            name: String::new(),
            base: GrooveBase::Sixteenth,
            quantize: 0.0,
            timing: 1.0,
            random: 0.0,
            velocity: 0.0,
            length: 4 * PPQ,
            points: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct GroovePool {
    pub grooves: Vec<Groove>,
    pub amount: f32,
}

impl Default for GroovePool {
    fn default() -> Self {
        Self { grooves: Vec::new(), amount: 1.0 }
    }
}

// The clip grid of the Clip-launch workflow.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum LaunchQuant {
    #[default]
    Global,
    None,
    Bars8,
    Bars4,
    Bars2,
    Bar,
    Half,
    HalfTriplet,
    Quarter,
    QuarterTriplet,
    Eighth,
    EighthTriplet,
    Sixteenth,
    SixteenthTriplet,
    ThirtySecond,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum LaunchMode {
    #[default]
    Trigger,
    Gate,
    Toggle,
    Repeat,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum FollowKind {
    #[default]
    None,
    Stop,
    PlayAgain,
    Previous,
    Next,
    First,
    Last,
    Any,
    Other,
    Jump,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ClipFollow {
    pub enabled: bool,
    pub a: FollowKind,
    pub b: FollowKind,
    pub chance_a: i32,
    pub chance_b: i32,
    pub jump_a: i32,
    pub jump_b: i32,
    pub linked: bool,
    pub iterations: i32,
    pub ticks: i64,
}

impl Default for ClipFollow {
    fn default() -> Self {
        Self {
            enabled: false,
            a: FollowKind::Next,
            b: FollowKind::None,
            chance_a: 100,
            chance_b: 0,
            jump_a: 0,
            jump_b: 0,
            linked: true,
            iterations: 1,
            ticks: 4 * PPQ,
        }
    }
}

// What a clip of the grid keeps besides the Clip itself.
#[derive(Clone, Debug, PartialEq)]
pub struct ClipGridSlot {
    pub scene: i32,
    pub name: String,
    pub colour: u32,
    pub mode: LaunchMode,
    pub quant: LaunchQuant,
    pub legato: bool,
    pub r#loop: bool,
    pub no_stop: bool,
    pub blank_name: bool,
    pub follow: ClipFollow,
    pub groove: u32,
    pub start_marker: i64,
    pub own_scale: bool,
    pub scale_on: bool,
    pub scale_root: i8,
    pub scale_index: i16,
    pub active: bool,
}

impl Default for ClipGridSlot {
    fn default() -> Self {
        Self {
            scene: 0,
            name: String::new(),
            colour: 0,
            mode: LaunchMode::Trigger,
            quant: LaunchQuant::Global,
            legato: false,
            r#loop: true,
            no_stop: false,
            blank_name: false,
            follow: ClipFollow::default(),
            groove: 0,
            start_marker: 0,
            own_scale: false,
            scale_on: true,
            scale_root: 0,
            scale_index: 0,
            active: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ClipGridScene {
    pub name: String,
    pub colour: u32,
    pub tempo: f64,
    pub beats_per_bar: i32,
    pub beat_unit: i32,
    pub follow: ClipFollow,
}

impl Default for ClipGridScene {
    fn default() -> Self {
        Self {
            name: String::new(),
            colour: 0,
            tempo: 0.0,
            beats_per_bar: 0,
            beat_unit: 4,
            follow: ClipFollow::default(),
        }
    }
}

// The Session mixer under the clip grid.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionMixerView {
    pub shown: bool,
    pub io: bool,
    pub sends: bool,
    pub volume: bool,
    pub track_options: bool,
    pub returns: bool,
    pub crossfader: bool,
}

impl Default for SessionMixerView {
    fn default() -> Self {
        Self { shown: true, io: true, sends: true, volume: true, track_options: false, returns: true, crossfader: false }
    }
}

// The Main track's Solo/Cue Mode switch, Cue Out and Cue Volume.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionCue {
    pub cue_mode: bool,
    pub out: i32,
    pub out_mode: OutputMode,
    pub volume: f32,
}

impl Default for SessionCue {
    fn default() -> Self {
        Self { cue_mode: false, out: OUTPUT_DEFAULT, out_mode: OutputMode::Stereo, volume: 0.85 }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ClipGrid {
    pub clips: Vec<Clip>,
    pub slots: Vec<ClipGridSlot>,
    pub scenes: Vec<ClipGridScene>,
    pub global_quant: LaunchQuant,
    pub follow_actions: bool,
    pub back_on_stop: bool,
    pub mixer_view: SessionMixerView,
    pub cue: SessionCue,
}

impl Default for ClipGrid {
    fn default() -> Self {
        Self {
            clips: Vec::new(),
            slots: Vec::new(),
            scenes: Vec::new(),
            global_quant: LaunchQuant::Bar,
            follow_actions: true,
            back_on_stop: false,
            mixer_view: SessionMixerView::default(),
            cue: SessionCue::default(),
        }
    }
}

// The project's credits (FL's Settings › Info page).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProjectInfo {
    pub title: String,
    pub author: String,
    pub genre: String,
    pub url: String,
    pub comments: String,
    pub show_on_open: bool,
    pub created: f64,
    pub work_seconds: f64,
}

impl ProjectInfo {
    pub fn empty(&self) -> bool {
        self.title.is_empty()
            && self.author.is_empty()
            && self.genre.is_empty()
            && self.url.is_empty()
            && self.comments.is_empty()
            && !self.show_on_open
            && self.created == 0.0
            && self.work_seconds == 0.0
    }
    pub fn reset_work_time(&mut self, now_seconds: f64) {
        reset_work_time(self, now_seconds);
    }
    pub fn clear_project_clock(&mut self) {
        clear_project_clock(self);
    }
}

// FL's Project info › "Reset working time".
pub fn reset_work_time(info: &mut ProjectInfo, now_seconds: f64) {
    info.created = now_seconds;
    info.work_seconds = 0.0;
}

// A template is where a project starts, not part of its history.
pub fn clear_project_clock(info: &mut ProjectInfo) {
    info.created = 0.0;
    info.work_seconds = 0.0;
}

pub mod session {
    pub const MAX_PARTICIPANTS: i32 = 4;
    pub const HOST_TAG: u32 = 1;
    pub const INSERTS_PER_GUEST: i32 = 20;
    pub const ROWS_PER_GUEST: i32 = 16;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionParticipant {
    pub tag: u32,
    pub name: String,
    pub colour: u32,
    pub insert_first: i32,
    pub insert_count: i32,
    pub row_first: i32,
    pub row_count: i32,
    pub keep_full: bool,
}

impl Default for SessionParticipant {
    fn default() -> Self {
        Self {
            tag: 0,
            name: String::new(),
            colour: 0,
            insert_first: 0,
            insert_count: 0,
            row_first: 0,
            row_count: 0,
            keep_full: false,
        }
    }
}

impl SessionParticipant {
    pub fn owns_insert(&self, t: i32) -> bool {
        self.insert_count > 0 && t >= self.insert_first && t < self.insert_first + self.insert_count
    }
    pub fn owns_row(&self, r: i32) -> bool {
        self.row_count > 0 && r >= self.row_first && r < self.row_first + self.row_count
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionInfo {
    pub me: u32,
    pub participants: Vec<SessionParticipant>,
}

impl Default for SessionInfo {
    fn default() -> Self {
        Self { me: session::HOST_TAG, participants: Vec::new() }
    }
}

impl SessionInfo {
    pub fn find(&self, tag: u32) -> Option<&SessionParticipant> {
        self.participants.iter().find(|p| p.tag == tag)
    }
    pub fn find_mut(&mut self, tag: u32) -> Option<&mut SessionParticipant> {
        self.participants.iter_mut().find(|p| p.tag == tag)
    }
    pub fn self_participant(&self) -> Option<&SessionParticipant> {
        self.find(self.me)
    }
    pub fn is_guest_copy(&self) -> bool {
        self.me != session::HOST_TAG
    }
    pub fn reserved_for_other(&self, insert: bool, i: i32) -> bool {
        self.participants
            .iter()
            .any(|p| p.tag != self.me && (if insert { p.owns_insert(i) } else { p.owns_row(i) }))
    }
    pub fn empty(&self) -> bool {
        self.me == session::HOST_TAG && self.participants.is_empty()
    }
}

// The Master look the Finish dock last applied; id 0 = none.
#[derive(Clone, Debug, PartialEq)]
pub struct MasterLookSettings {
    pub id: i32,
    pub intensity: f32,
    pub tone: [f32; 3],
    pub input_db: f32,
}

impl Default for MasterLookSettings {
    fn default() -> Self {
        Self { id: 0, intensity: 0.5, tone: [0.0; 3], input_db: 0.0 }
    }
}

impl MasterLookSettings {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct TrackerGroup {
    pub name: String,
    pub channels: Vec<u64>,
}

// The tracker editor's settings for this project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrackerSettings {
    pub rows_per_beat: i32,
    pub show_pan: bool,
    pub show_delay: bool,
    pub show_fx: bool,
    pub groups: Vec<TrackerGroup>,
}

impl TrackerSettings {
    pub const MIN_ROWS_PER_BEAT: i32 = 1;
    pub const MAX_ROWS_PER_BEAT: i32 = 16;

    pub fn is_default(&self) -> bool {
        *self == TrackerSettings::default()
    }
}

impl Default for TrackerSettings {
    fn default() -> Self {
        Self { rows_per_beat: 4, show_pan: false, show_delay: true, show_fx: true, groups: Vec::new() }
    }
}

// A clip envelope's points are AutomationPoints in clip time; the alias keeps the name of the header.
pub type ClipEnvelopePoints = Vec<AutomationPoint>;

// FL's Piano Roll scale highlighting (Song::ScaleHighlight).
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

// FL's "initialized controls": values the targets are reset to when the song starts playing (Song::InitialValue).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InitialValue {
    pub target: super::automation::AutomationTarget,
    pub value: f32,
}

impl Default for InitialValue {
    fn default() -> Self {
        Self { target: super::automation::AutomationTarget::default(), value: 0.0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrangement_defaults() {
        let a = Arrangement::default();
        assert_eq!(a.name, "Arrangement 1");
        assert!(a.clips.is_empty());
        assert_eq!((a.loop_start, a.loop_end), (0, 0));
    }

    #[test]
    fn track_range_invariants() {
        let mut r = TrackRange::default();
        assert!(r.empty());
        assert_eq!(r.top(), 0);
        r.from = 10;
        r.to = 20;
        r.tracks = vec![1, 3, 5];
        assert!(!r.empty());
        assert!(r.covers(3) && !r.covers(2));
        assert_eq!(r.top(), 1);
        r.to = 10;
        assert!(r.empty());
        r.to = 20;
        r.tracks.clear();
        assert!(r.empty());
    }

    #[test]
    fn sections_and_chords_have_ends() {
        let s = SongSection { start: 100, length: 20, ..Default::default() };
        assert_eq!(s.end(), 120);
        let c = SongChord { start: 5, length: 10, ..Default::default() };
        assert_eq!(c.end(), 15);
    }

    #[test]
    fn groove_and_grid_defaults() {
        let g = Groove::default();
        assert_eq!(g.base, GrooveBase::Sixteenth);
        assert_eq!(g.length, 4 * PPQ);
        assert_eq!(g.timing, 1.0);
        let pool = GroovePool::default();
        assert!(pool.grooves.is_empty() && pool.amount == 1.0);
        let grid = ClipGrid::default();
        assert_eq!(grid.global_quant, LaunchQuant::Bar);
        assert!(grid.follow_actions && !grid.back_on_stop);
        assert_eq!(ClipGridSlot::default().quant, LaunchQuant::Global);
        assert_eq!(ClipFollow::default().ticks, 4 * PPQ);
    }

    #[test]
    fn session_participants_and_ranges() {
        let host = SessionParticipant { tag: 1, insert_first: 0, insert_count: 10, ..Default::default() };
        let guest = SessionParticipant { tag: 2, insert_first: 10, insert_count: 5, row_first: 4, row_count: 2, ..Default::default() };
        let info = SessionInfo { me: 2, participants: vec![host, guest] };
        assert!(info.is_guest_copy());
        assert_eq!(info.self_participant().unwrap().tag, 2);
        assert!(info.find(1).is_some());
        assert!(info.find(9).is_none());
        assert!(info.reserved_for_other(true, 3));
        assert!(!info.reserved_for_other(true, 12));
        assert!(!info.reserved_for_other(false, 5)); // (the guest's own rows are not "other")
        assert!(!info.reserved_for_other(false, 9));
        assert!(SessionInfo::default().empty());
        assert!(!info.empty());
    }

    #[test]
    fn scale_highlight_and_initial_value_defaults() {
        assert_eq!(ScaleHighlight::default(), ScaleHighlight { scale: -2, root: 0 });
        let v = InitialValue::default();
        assert_eq!(v.value, 0.0);
        assert_eq!(v.target, super::super::automation::AutomationTarget::default());
        let set = InitialValue { value: 0.75, ..v };
        assert_eq!(set.value, 0.75);
    }

    #[test]
    fn project_info_clock() {
        let mut i = ProjectInfo::default();
        assert!(i.empty());
        i.title = "x".into();
        assert!(!i.empty());
        reset_work_time(&mut i, 1000.0);
        assert_eq!((i.created, i.work_seconds), (1000.0, 0.0));
        i.work_seconds = 30.0;
        clear_project_clock(&mut i);
        assert_eq!((i.created, i.work_seconds), (0.0, 0.0));
    }

    #[test]
    fn tracker_settings() {
        let t = TrackerSettings::default();
        assert!(t.is_default());
        assert_eq!(t.rows_per_beat, 4);
        assert!(t.show_delay && t.show_fx);
        assert!(!TrackerSettings { rows_per_beat: 8, ..Default::default() }.is_default());
    }

    #[test]
    fn settings_and_info_helpers() {
        let mut look = MasterLookSettings::default();
        assert!(look.is_default());
        look.intensity = 0.9;
        assert!(!look.is_default());

        let mut i = ProjectInfo { title: "song".into(), ..Default::default() };
        assert!(!i.empty());
        i.reset_work_time(123.0);
        assert_eq!((i.created, i.work_seconds), (123.0, 0.0));
        i.work_seconds = 5.0;
        i.clear_project_clock();
        assert!(i.created == 0.0 && i.work_seconds == 0.0);
    }
}

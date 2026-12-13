//! Controller links, remote mappings, performance settings, automation lanes and modulation
//! routes of the Song model. Port of the matching structs of `Song.h`.

use super::automation::{AutomationPoint, AutomationTarget};

// MIDI controller (CC) linked to a parameter.
#[derive(Clone, Debug, PartialEq)]
pub struct MidiLink {
    pub cc: i32,      // 0..127
    pub channel: i32, // MIDI channel 0..15, -1 = any
    pub target: AutomationTarget,
    pub port: i32,
    pub formula: String,
    pub smooth: bool,
    pub smoothing: i32,
    pub omni: bool,
    pub mode: i32,
    pub min: f32,
    pub max: f32,
}

impl Default for MidiLink {
    fn default() -> Self {
        Self {
            cc: 0,
            channel: -1,
            target: AutomationTarget::default(),
            port: -1,
            formula: String::new(),
            smooth: false,
            smoothing: 469,
            omni: false,
            mode: 0,
            min: 0.0,
            max: 1.0,
        }
    }
}

impl MidiLink {
    pub fn new(controller: i32, midi_channel: i32, control: AutomationTarget) -> Self {
        Self { cc: controller, channel: midi_channel, target: control, ..Default::default() }
    }

    // Has the link anything a plain learned link lacks?
    pub fn has_settings(&self) -> bool {
        self.port >= 0
            || !self.formula.is_empty()
            || self.smooth
            || self.smoothing != 469
            || self.omni
            || self.mode != 0
            || self.min != 0.0
            || self.max != 1.0
    }
}

// FL's controller numbers: 0...127 continuous controllers, 256 + n note n.
pub const LINK_NOTE_BASE: i32 = 256;
pub const LINK_NOTE_LAST: i32 = LINK_NOTE_BASE + 127;

pub fn is_note_link(number: i32) -> bool {
    (LINK_NOTE_BASE..=LINK_NOTE_LAST).contains(&number)
}

// The same hardware control (FL compares port, channel and controller number as one id).
pub fn same_controller(a: &MidiLink, b: &MidiLink) -> bool {
    a.port == b.port && a.channel == b.channel && a.cc == b.cc
}

// What a mapping that is not a MIDI link drives.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum RemoteAction {
    #[default]
    Parameter,
    ClipSlot,
    SceneLaunch,
    TrackStop,
    StopAllClips,
    Play,
    Stop,
    Record,
    SessionRecord,
    Metronome,
    CrossfaderLeft,
    CrossfaderCentre,
    CrossfaderRight,
    SceneUp,
    SceneDown,
    LaunchSelectedScene,
    CancelLaunch,
    LaunchSelectedClip,
    Overdub,
    LoopSwitch,
    PunchIn,
    PunchOut,
}

// A mapping of a computer key, or of a MIDI controller / key to something other than a parameter.
#[derive(Clone, Debug, PartialEq)]
pub struct RemoteMapping {
    pub source: RemoteSource,
    pub channel: i32,
    pub number: i32,
    pub port: i32,
    pub key: i32,
    pub action: RemoteAction,
    pub target: AutomationTarget,
    pub track: i32,
    pub scene: i32,
    pub min: f32,
    pub max: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum RemoteSource {
    #[default]
    Midi,
    Key,
}

impl Default for RemoteMapping {
    fn default() -> Self {
        Self {
            source: RemoteSource::Midi,
            channel: -1,
            number: -1,
            port: -1,
            key: 0,
            action: RemoteAction::Parameter,
            target: AutomationTarget::default(),
            track: -1,
            scene: -1,
            min: 0.0,
            max: 1.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum PlaylistTrackMode {
    #[default]
    Unassigned,
    Audio,
    Instrument,
}

// FL's Performance mode track settings: how a clip launched in the performance zone plays.
#[derive(Clone, Debug, PartialEq)]
pub struct TrackPerformance {
    pub press: Press,
    pub motion: Motion,
    pub trigger_sync: Sync,
    pub queue: bool,
    pub tolerant: bool,
    pub position_sync: Sync,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Press {
    #[default]
    Retrigger,
    HoldStop,
    HoldMotion,
    Latch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Motion {
    #[default]
    Stay,
    OneShot,
    MarchWrap,
    MarchStay,
    MarchStop,
    Random,
    ExclusiveRandom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Sync {
    #[default]
    Off,
    QuarterBeat,
    HalfBeat,
    Beat,
    TwoBeats,
    FourBeats,
    AutoLength,
}

impl Default for TrackPerformance {
    fn default() -> Self {
        Self {
            press: Press::Retrigger,
            motion: Motion::Stay,
            trigger_sync: Sync::FourBeats,
            queue: false,
            tolerant: true,
            position_sync: Sync::Off,
        }
    }
}

impl TrackPerformance {
    pub fn is_default(&self) -> bool {
        *self == TrackPerformance::default()
    }
}

// An optional automation lane under a Playlist track.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AutomationLane {
    pub automation: i32,
    pub height: i32,
}

impl Default for AutomationLane {
    fn default() -> Self {
        Self { automation: -1, height: 0 }
    }
}

// An audio clip's own volume and pan envelopes (points in CLIP time).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ClipEnvelope {
    pub volume: Vec<AutomationPoint>,
    pub pan: Vec<AutomationPoint>,
    pub shown: u8,
}

// One chord of a keyboard chord set.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct KeyboardChord {
    pub root: i32,
    pub quality: i32,
    pub octave: i32,
    pub extensions: Vec<i32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ModShape {
    #[default]
    Sine,
    Triangle,
    SawUp,
    SawDown,
    Square,
    Random,
    SmoothRandom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum ModKind {
    #[default]
    Lfo = 0,
    Follower = 1,
    Envelope = 2,
    Steps = 3,
    Random = 4,
    Macro = 5,
    Keytrack = 6,
    Velocity = 7,
}
pub const MOD_KIND_COUNT: i32 = 8;

// A modulator's route to a target.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModRoute {
    pub target: AutomationTarget,
    pub depth: f32,
    pub base: f32,
}

impl Default for ModRoute {
    fn default() -> Self {
        Self { target: AutomationTarget::default(), depth: 0.25, base: -1.0 }
    }
}

// LYNX's modulator: a source moving its targets around their own value.
#[derive(Clone, Debug, PartialEq)]
pub struct Modulator {
    pub name: String,
    pub shape: ModShape,
    pub sync: bool,
    pub beats: f64,
    pub hz: f64,
    pub phase: f32,
    pub unipolar: bool,
    pub seed: u32,
    pub routes: Vec<ModRoute>,
    pub kind: ModKind,
    pub host: AutomationTarget,
    pub input: AutomationTarget,
    pub attack: f32,
    pub decay: f32,
    pub sustain: f32,
    pub release: f32,
    pub gain: f32,
    pub steps: Vec<f32>,
    pub glide: f32,
    pub smooth: f32,
    pub macro_value: f32,
}

impl Default for Modulator {
    fn default() -> Self {
        Self {
            name: String::new(),
            shape: ModShape::Sine,
            sync: true,
            beats: 4.0,
            hz: 1.0,
            phase: 0.0,
            unipolar: false,
            seed: 1,
            routes: Vec::new(),
            kind: ModKind::Lfo,
            host: AutomationTarget::default(),
            input: AutomationTarget::default(),
            attack: 10.0,
            decay: 300.0,
            sustain: 0.6,
            release: 250.0,
            gain: 0.0,
            steps: Vec::new(),
            glide: 0.0,
            smooth: 0.0,
            macro_value: 0.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::automation::AutomationTargetKind;

    #[test]
    fn midi_link_settings_and_identity() {
        let mut l = MidiLink::new(74, 2, AutomationTarget { kind: AutomationTargetKind::MixerVolume, index: 1, ..Default::default() });
        assert!(!l.has_settings());
        l.smoothing = 500;
        assert!(l.has_settings());
        let other = MidiLink { port: 3, ..l.clone() };
        assert!(!same_controller(&l, &other));
        let same = MidiLink { target: AutomationTarget::default(), ..l.clone() };
        assert!(same_controller(&l, &same));
        assert!(is_note_link(LINK_NOTE_BASE));
        assert!(is_note_link(LINK_NOTE_LAST));
        assert!(!is_note_link(127));
        assert!(!is_note_link(LINK_NOTE_LAST + 1));
    }

    #[test]
    fn performance_defaults_and_lanes() {
        let p = TrackPerformance::default();
        assert!(p.is_default());
        assert_eq!(p.trigger_sync, Sync::FourBeats);
        assert!(p.tolerant && !p.queue);
        let mut q = p.clone();
        q.queue = true;
        assert!(!q.is_default());
        assert_eq!(AutomationLane::default().automation, -1);
        assert_eq!(KeyboardChord::default().octave, 0);
        assert_eq!(ModRoute::default().base, -1.0);
        assert_eq!(ModKind::default(), ModKind::Lfo);
        assert_eq!(RemoteMapping::default().action, RemoteAction::Parameter);
    }
}

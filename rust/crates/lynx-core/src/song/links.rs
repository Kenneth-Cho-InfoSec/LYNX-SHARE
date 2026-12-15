//! Controller links, remote mappings, performance settings, automation lanes and modulation
//! routes of the Song model. Port of the matching structs of `Song.h`.

use super::automation::{AutomationPoint, AutomationTarget, AutomationTargetKind};
use super::channel::InstrumentKind;
use super::mixer::EffectKind;
use super::song::Song;
use crate::midicontrols::is_midi_param;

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

// a hash of (seed, step) to -1..1: the same output at the same song position, whatever was played before
fn mod_noise(seed: u32, step: i64) -> f32 {
    let mut x = (step as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (((seed as u64) << 32) | ((step >> 32) as u32 as u64));
    x ^= x >> 30;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 27;
    x = x.wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    (((x >> 11) as f64) / 9007199254740992.0 * 2.0 - 1.0) as f32
}

impl Modulator {
    // The output at `cycles` (cycles since the song start, or since the modulator started when free).
    pub fn output(&self, cycles: f64) -> f32 {
        let c = cycles + self.phase as f64;
        let whole = c.floor();
        let f = (c - whole) as f32; // 0..1 within the cycle
        let y = match self.shape {
            ModShape::Sine => (f * 6.28318530718f32).sin(),
            ModShape::Triangle => {
                if f < 0.25 { f * 4.0 } else if f < 0.75 { 2.0 - f * 4.0 } else { f * 4.0 - 4.0 }
            }
            ModShape::SawUp => f * 2.0 - 1.0,
            ModShape::SawDown => 1.0 - f * 2.0,
            ModShape::Square => {
                if f < 0.5 { 1.0 } else { -1.0 }
            }
            ModShape::Random => mod_noise(self.seed, whole as i64),
            ModShape::SmoothRandom => {
                let a = mod_noise(self.seed, whole as i64);
                let b = mod_noise(self.seed, whole as i64 + 1);
                let s = f * f * (3.0 - 2.0 * f);
                a + (b - a) * s
            }
        };
        if self.unipolar { (y + 1.0) * 0.5 } else { y }
    }

    // The step sequencer's and the random source's output at `steps_in` steps (a step = `beats` / 1 / hz).
    pub fn step_output(&self, steps_in: f64) -> f32 {
        let c = steps_in + self.phase as f64;
        let whole = c.floor();
        let f = (c - whole) as f32; // 0..1 within the step
        let mut y = 0.0f32;
        if self.kind == ModKind::Steps {
            let count = self.steps.len() as i64;
            if count == 0 {
                return 0.0;
            }
            let at = |k: i64| self.steps[(((k % count) + count) % count) as usize].clamp(-1.0, 1.0);
            let a = at(whole as i64);
            y = a;
            // glide: the last `glide` of the step slides to the next value (an S curve, no click at either end)
            if self.glide > 0.0 && f > 1.0 - self.glide {
                let u = (f - (1.0 - self.glide)) / self.glide;
                let s = u * u * (3.0 - 2.0 * u);
                y = a + (at(whole as i64 + 1) - a) * s;
            }
        } else {
            // random: sample and hold, `smooth` of each step spent moving to the next value (1 = a smooth curve)
            let a = mod_noise(self.seed, whole as i64);
            y = a;
            if self.smooth > 0.0 && f > 1.0 - self.smooth {
                let u = (f - (1.0 - self.smooth)) / self.smooth;
                let s = u * u * (3.0 - 2.0 * u);
                y = a + (mod_noise(self.seed, whole as i64 + 1) - a) * s;
            }
        }
        if self.unipolar { (y + 1.0) * 0.5 } else { y }
    }

    // Whether its output follows the song position alone (LFO, steps, random synced; macro): an export can bake it.
    pub fn deterministic(&self) -> bool {
        match self.kind {
            ModKind::Lfo | ModKind::Steps | ModKind::Random => self.sync,
            ModKind::Macro => true,
            ModKind::Follower | ModKind::Envelope | ModKind::Keytrack | ModKind::Velocity => false,
        }
    }

    pub fn kind_name(kind: ModKind) -> &'static str {
        match kind {
            ModKind::Lfo => "LFO",
            ModKind::Follower => "Envelope follower",
            ModKind::Envelope => "ADSR envelope",
            ModKind::Steps => "Steps",
            ModKind::Random => "Random",
            ModKind::Macro => "Macro",
            ModKind::Keytrack => "Keytrack",
            ModKind::Velocity => "Velocity",
        }
    }

    // A new modulator of `kind` with that kind's defaults ("Steps 1": 8 steps of 1/16...).
    pub fn make(kind: ModKind) -> Self {
        let mut m = Modulator::default();
        m.kind = kind;
        match kind {
            ModKind::Lfo | ModKind::Keytrack => {}
            ModKind::Follower | ModKind::Envelope | ModKind::Macro | ModKind::Velocity => m.unipolar = true,
            ModKind::Steps => {
                m.beats = 0.25; // 1/16 per step
                m.steps = vec![1.0, -0.5, 0.5, -1.0, 0.75, -0.25, 0.25, -0.75];
            }
            ModKind::Random => m.beats = 0.25,
        }
        m
    }

    // A hosted plugin's (or a Patcher's published) parameter: its base lives in ModRoute::base.
    pub fn is_hosted_target(song: &Song, t: &AutomationTarget) -> bool {
        if t.kind == AutomationTargetKind::EffectParam
            && t.index >= 0
            && t.index < song.mixer.size() as i32
            && t.slot >= 0
            && t.slot < song.mixer[t.index as usize].effects.size() as i32
        {
            let kind = song.mixer[t.index as usize].effects[t.slot as usize].kind;
            return kind == EffectKind::Plugin || kind == EffectKind::Patcher;
        }
        if t.kind == AutomationTargetKind::ChannelParam && t.index >= 0 && t.index < song.channels.size() as i32 {
            let kind = song.channels[t.index as usize].instrument;
            return kind == InstrumentKind::Plugin || kind == InstrumentKind::Patcher;
        }
        false
    }

    pub fn can_modulate(song: &Song, t: &AutomationTarget) -> bool {
        // a hosted plugin's parameters too (the base is kept host-side, ModRoute::base); not their MIDI
        // controls (a CC per block), not a missing plugin's stand-in, not a macro (a modulator does not drive another)
        if t.kind == AutomationTargetKind::ModulatorMacro {
            return false;
        }
        if Self::is_hosted_target(song, t) {
            if t.param < 0 || is_midi_param(t.param) {
                return false;
            }
            if t.kind == AutomationTargetKind::EffectParam
                && song.mixer[t.index as usize].effects[t.slot as usize].is_substitute()
            {
                return false;
            }
            return true;
        }
        // LYNX's own controls: not the tempo
        if t.kind == AutomationTargetKind::None || t.kind == AutomationTargetKind::Tempo || song.target_value(t) < 0.0 {
            return false;
        }
        if t.kind == AutomationTargetKind::EffectParam
            && t.index >= 0
            && t.index < song.mixer.size() as i32
            && t.slot >= 0
            && t.slot < song.mixer[t.index as usize].effects.size() as i32
        {
            let kind = song.mixer[t.index as usize].effects[t.slot as usize].kind;
            return kind != EffectKind::Plugin && kind != EffectKind::Patcher;
        }
        if t.kind == AutomationTargetKind::ChannelParam && t.index >= 0 && t.index < song.channels.size() as i32 {
            let kind = song.channels[t.index as usize].instrument;
            return kind != InstrumentKind::Plugin && kind != InstrumentKind::Patcher && !is_midi_param(t.param);
        }
        true
    }
}

// The ADSR / follower state the renderer keeps per modulator (audio thread). `advance` moves it by `seconds`.
// Port of `modenv` in `core/Song.h` / `Song.cpp` (round 190ox).
pub mod modenv {
    use super::Modulator;

    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub struct State {
        pub level: f32,
        pub stage: u8, // envelope: 0 idle, 1 attack, 2 decay, 3 sustain, 4 release
        pub notes_seen: u32,
        pub last_key: f32,
        pub last_velocity: f32,
        pub smoothed: f32,
        pub primed: bool,
        pub primed_smooth: bool,
    }

    impl State {
        pub fn new() -> Self {
            Self { last_key: 60.0, ..Default::default() }
        }
    }

    // a one-pole's share of the way to its target after `seconds` with time constant `ms` (0 ms: all of it)
    fn approach(ms: f32, seconds: f64) -> f32 {
        if ms <= 0.05 { 1.0 } else { (1.0 - (-seconds * 1000.0 / ms as f64).exp()) as f32 }
    }

    // The envelope over `seconds` with the notes held or not (`gate`), retriggered when `trigger`.
    pub fn envelope(m: &Modulator, s: &mut State, gate: bool, trigger: bool, seconds: f64) {
        if trigger {
            s.stage = 1;
        } else if !gate && (1..=3).contains(&s.stage) {
            s.stage = 4;
        }
        // linear attack (to 1 in `attack` ms), exponential decay and release (time constants), as the synths' own
        match s.stage {
            1 => {
                let step = if m.attack <= 0.05 { 1.0 } else { (seconds * 1000.0 / m.attack as f64) as f32 };
                s.level = (s.level + step).min(1.0);
                if s.level >= 1.0 {
                    s.stage = 2;
                }
            }
            2 | 3 => {
                let target = m.sustain.clamp(0.0, 1.0);
                s.level += (target - s.level) * approach(m.decay, seconds);
                if (s.level - target).abs() < 1.0e-4 {
                    s.level = target;
                    s.stage = 3;
                }
            }
            4 => {
                s.level += (0.0 - s.level) * approach(m.release, seconds);
                if s.level < 1.0e-5 {
                    s.level = 0.0;
                    s.stage = 0;
                }
            }
            _ => {}
        }
    }

    // The follower towards `peak` (linear, after the gain) over `seconds`.
    pub fn follow(m: &Modulator, s: &mut State, peak: f32, seconds: f64) {
        let inp = (peak * 10f32.powf(m.gain / 20.0)).clamp(0.0, 1.0);
        s.level += (inp - s.level) * approach(if inp > s.level { m.attack } else { m.release }, seconds);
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

    // mod190ox_steps_random_reference (the reference-curve half)
    #[test]
    fn steps_random_reference() {
        let mut steps = Modulator::make(ModKind::Steps);
        assert_eq!(steps.steps.len(), 8);
        assert_eq!(steps.beats, 0.25);
        assert!(steps.deterministic());
        steps.steps = vec![1.0, -1.0, 0.5];
        assert_eq!(steps.step_output(0.2), 1.0);
        assert_eq!(steps.step_output(1.5), -1.0);
        assert_eq!(steps.step_output(2.9), 0.5);
        assert_eq!(steps.step_output(3.1), 1.0); // (it loops)
        steps.glide = 0.5; // the second half of a step slides to the next value: half way at 3/4, S-shaped
        assert_eq!(steps.step_output(0.4), 1.0);
        assert!((steps.step_output(0.75) - 0.0).abs() < 1.0e-5);
        assert!((steps.step_output(0.999) + 1.0).abs() < 1.0e-3);
        steps.unipolar = true;
        assert_eq!(steps.step_output(0.2), 1.0);
        assert!((steps.step_output(1.2) - 0.0).abs() < 1.0e-6);

        let mut random = Modulator::make(ModKind::Random);
        let a = random.step_output(5.1);
        let b = random.step_output(5.9);
        let c = random.step_output(6.1);
        assert_eq!(a, b); // sample and hold: one value a step
        assert_ne!(a, c);
        assert!((-1.0..=1.0).contains(&a));
        let again = random.clone();
        assert_eq!(again.step_output(5.5), a); // (by song position, whatever played before)
        random.smooth = 1.0; // smooth: continuous over the step's edge
        assert!((random.step_output(6.0 - 1.0e-6) - random.step_output(6.0)).abs() < 1.0e-3);
        // the output shapes agree with the C++ reference curves
        let mut tri = Modulator::make(ModKind::Lfo);
        tri.shape = ModShape::Triangle;
        assert_eq!(tri.output(0.0), 0.0);
        assert_eq!(tri.output(0.25), 1.0);
        assert_eq!(tri.output(0.5), 0.0);
        assert_eq!(tri.output(0.75), -1.0);
        assert!((Modulator::default().output(0.25) - 1.0).abs() < 1.0e-6); // sine default shape
        random.sync = false;
        assert!(!random.deterministic());
        assert!(Modulator::make(ModKind::Macro).deterministic());
        assert!(!Modulator::make(ModKind::Follower).deterministic());
        assert_eq!(Modulator::kind_name(ModKind::Envelope), "ADSR envelope");
        assert_eq!(Modulator::kind_name(ModKind::Follower), "Envelope follower");
        assert_eq!(Modulator::kind_name(ModKind::Lfo), "LFO");
    }

    // mod190ox_hosted_plugin_parameter (the target-classification half)
    #[test]
    fn hosted_and_modulatable_targets() {
        use crate::song::mixer::EffectSlot;
        let mut song = Song::make_default();
        song.mixer = crate::cowvector::CowVector::from_vec(Song::default_mixer(3));
        song.mixer.edit()[1].effects.push(EffectSlot { kind: EffectKind::Plugin, ..Default::default() });
        let param = AutomationTarget { kind: AutomationTargetKind::EffectParam, index: 1, slot: 0, param: 0 };
        assert!(Modulator::is_hosted_target(&song, &param));
        assert!(Modulator::can_modulate(&song, &param));
        let cc = AutomationTarget { param: crate::midicontrols::CC_BASE + 1, ..param };
        assert!(!Modulator::can_modulate(&song, &cc)); // (a CC per block: not modulatable)
        let knob = AutomationTarget { kind: AutomationTargetKind::ModulatorMacro, index: 0, slot: 0, param: 0 };
        assert!(!Modulator::can_modulate(&song, &knob)); // (a modulator doesn't drive another)
        let own = AutomationTarget { kind: AutomationTargetKind::MixerVolume, index: 1, slot: 0, param: 0 };
        assert!(!Modulator::is_hosted_target(&song, &own) && Modulator::can_modulate(&song, &own));
        let gone = AutomationTarget { kind: AutomationTargetKind::MixerVolume, index: 99, slot: 0, param: 0 };
        assert!(!Modulator::can_modulate(&song, &gone));
        let tempo = AutomationTarget { kind: AutomationTargetKind::Tempo, index: 0, slot: 0, param: 0 };
        assert!(!Modulator::can_modulate(&song, &tempo));
    }

    // mod190ox_envelope_and_follower_reference
    #[test]
    fn envelope_and_follower_reference() {
        use modenv::{envelope, follow, State};
        let mut env = Modulator::make(ModKind::Envelope);
        env.attack = 10.0;
        env.decay = 100.0;
        env.sustain = 0.5;
        env.release = 50.0;
        let mut s = State::new();
        assert_eq!(s.last_key, 60.0);
        // attack: linear, 1 in 10 ms (here 1 ms steps)
        envelope(&env, &mut s, true, true, 0.001);
        assert!((s.level - 0.1).abs() < 1.0e-5 && s.stage == 1);
        for _ in 0..4 {
            envelope(&env, &mut s, true, false, 0.001);
        }
        assert!((s.level - 0.5).abs() < 1.0e-4);
        for _ in 0..5 {
            envelope(&env, &mut s, true, false, 0.001);
        }
        assert_eq!(s.level, 1.0);
        assert_eq!(s.stage, 2);
        // decay: exponential towards the sustain, time constant 100 ms
        envelope(&env, &mut s, true, false, 0.1);
        assert!((s.level - (0.5 + 0.5 * (-1.0f32).exp())).abs() < 1.0e-4);
        for _ in 0..100 {
            envelope(&env, &mut s, true, false, 0.05);
        }
        assert!((s.level - 0.5).abs() < 1.0e-3);
        // release: towards 0 with 50 ms; then idle
        envelope(&env, &mut s, false, false, 0.05);
        assert_eq!(s.stage, 4);
        assert!((s.level - 0.5 * (-1.0f32).exp()).abs() < 2.0e-3);
        for _ in 0..40 {
            envelope(&env, &mut s, false, false, 0.05);
        }
        assert_eq!(s.level, 0.0);
        assert_eq!(s.stage, 0);
        // a new note retriggers from where it is
        envelope(&env, &mut s, true, true, 0.005);
        assert_eq!(s.stage, 1);
        assert!((s.level - 0.5).abs() < 1.0e-4);

        let mut f = Modulator::make(ModKind::Follower);
        f.attack = 10.0;
        f.release = 100.0;
        f.gain = 6.0; // (+6 dB: 0.25 reads ~0.5)
        let mut fs = State::new();
        follow(&f, &mut fs, 0.25, 0.01);
        let inp = 0.25f32 * 10f32.powf(6.0 / 20.0);
        assert!((fs.level - inp * (1.0 - (-1.0f32).exp())).abs() < 1.0e-4); // one attack time constant
        for _ in 0..50 {
            follow(&f, &mut fs, 0.25, 0.01);
        }
        assert!((fs.level - inp).abs() < 1.0e-4);
        let top = fs.level;
        follow(&f, &mut fs, 0.0, 0.1);
        assert!((fs.level - top * (-1.0f32).exp()).abs() < 1.0e-4); // one release time constant
        // a zero attack / decay time constant reaches its target in one step
        let mut instant = Modulator::make(ModKind::Envelope);
        instant.attack = 0.0;
        instant.decay = 0.0;
        instant.sustain = 0.25;
        let mut is = State::new();
        envelope(&instant, &mut is, true, true, 0.001);
        assert_eq!((is.level, is.stage), (1.0, 2));
        envelope(&instant, &mut is, true, false, 0.001);
        assert_eq!((is.level, is.stage), (0.25, 3));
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

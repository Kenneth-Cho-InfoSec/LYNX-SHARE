//! Port of `src/core/RemoteMap.{h,cpp}`: MIDI Map Mode / Key Map Mode targets,
//! assignment, ranges, the Mapping Browser rows and global ("every project")
//! mappings for the Clip-launch layout.
//!
//! The C++ free functions that are overloaded are split by name here:
//! `midi_fires` / `midi_fires_with_global`, `used_numbers` /
//! `used_numbers_with_global`, `midi_of` / `midi_of_with_prefs`.

use lynx_core::preferences::{GlobalLink, GlobalMapping, MidiPrefs};
use lynx_core::song::automation::{AutomationTarget, AutomationTargetKind};
use lynx_core::song::links::{
    LINK_NOTE_BASE, MidiLink, RemoteAction, RemoteMapping, RemoteSource, is_note_link,
};
use lynx_core::song::song::Song;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Off,
    Midi,
    Key,
}

/// What a mapping drives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    pub action: RemoteAction,
    /// parameter
    pub param: AutomationTarget,
    /// clipSlot: both; trackStop / launchSelectedClip: track
    pub track: i32,
    /// clipSlot / sceneLaunch
    pub scene: i32,
}

impl Target {
    pub fn parameter(target: AutomationTarget) -> Self {
        Self { action: RemoteAction::Parameter, param: target, ..Default::default() }
    }

    pub fn slot(track: i32, scene: i32) -> Self {
        Self { action: RemoteAction::ClipSlot, track, scene, ..Default::default() }
    }

    pub fn scene_launch(scene: i32) -> Self {
        Self { action: RemoteAction::SceneLaunch, scene, ..Default::default() }
    }

    pub fn track_stop(track: i32) -> Self {
        Self { action: RemoteAction::TrackStop, track, ..Default::default() }
    }

    pub fn of(action: RemoteAction) -> Self {
        Self { action, ..Default::default() }
    }

    pub fn selected_clip(track: i32) -> Self {
        Self { action: RemoteAction::LaunchSelectedClip, track, ..Default::default() }
    }
}

impl Default for Target {
    fn default() -> Self {
        Self {
            action: RemoteAction::Parameter,
            param: AutomationTarget::default(),
            track: -1,
            scene: -1,
        }
    }
}

pub fn valid(target: &Target) -> bool {
    match target.action {
        RemoteAction::Parameter => target.param.kind != AutomationTargetKind::None,
        RemoteAction::ClipSlot => target.track >= 0 && target.scene >= 0,
        RemoteAction::SceneLaunch => target.scene >= 0,
        RemoteAction::TrackStop | RemoteAction::LaunchSelectedClip => target.track >= 0,
        RemoteAction::CrossfaderLeft
        | RemoteAction::CrossfaderCentre
        | RemoteAction::CrossfaderRight
        | RemoteAction::SceneUp
        | RemoteAction::SceneDown
        | RemoteAction::LaunchSelectedScene
        | RemoteAction::CancelLaunch
        | RemoteAction::StopAllClips
        | RemoteAction::Play
        | RemoteAction::Stop
        | RemoteAction::Record
        | RemoteAction::SessionRecord
        | RemoteAction::Metronome
        | RemoteAction::Overdub
        | RemoteAction::LoopSwitch
        | RemoteAction::PunchIn
        | RemoteAction::PunchOut => true,
    }
}

pub fn target_of(mapping: &RemoteMapping) -> Target {
    let mut target = Target { action: mapping.action, ..Default::default() };
    if mapping.action == RemoteAction::Parameter {
        target.param = mapping.target;
    }
    if matches!(
        mapping.action,
        RemoteAction::ClipSlot | RemoteAction::TrackStop | RemoteAction::LaunchSelectedClip
    ) {
        target.track = mapping.track;
    }
    if matches!(mapping.action, RemoteAction::ClipSlot | RemoteAction::SceneLaunch) {
        target.scene = mapping.scene;
    }
    target
}

/// A button: its press / release acts (a parameter moves to a value instead).
pub fn is_button(target: &Target) -> bool {
    target.action != RemoteAction::Parameter
}

fn clamp01(value: f32) -> f32 {
    if value.is_finite() { value.clamp(0.0, 1.0) } else { 0.0 }
}

/// The control's position for a controller at `x` (0..1): Min + (Max − Min) · x
/// (Min above Max: inverted).
pub fn apply_range(x: f32, min: f32, max: f32) -> f32 {
    clamp01(min + (max - min) * clamp01(x))
}

/// A key (or button) mapped to a parameter toggles between Min and Max.
pub fn key_toggle(current: f32, min: f32, max: f32) -> f32 {
    // Live 12.4.16: from anywhere but Min the first press goes to Min, then Max, then Min.
    if (current - min).abs() < 1.0e-4 {
        clamp01(max)
    } else {
        clamp01(min)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Edge {
    #[default]
    None,
    Press,
    Release,
}

/// A MIDI key (number ≥ LINK_NOTE_BASE): velocity above 0 presses, 0 releases.
/// A controller presses at 64 and above, releases below (`previous` < 0:
/// nothing seen yet, as if released).
pub fn midi_edge(number: i32, value: i32, previous: i32) -> Edge {
    if is_note_link(number) {
        return if value > 0 { Edge::Press } else { Edge::Release };
    }
    let was_down = previous >= 64;
    let is_down = value >= 64;
    if is_down == was_down {
        Edge::None
    } else if is_down {
        Edge::Press
    } else {
        Edge::Release
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct MidiControl {
    pub channel: i32,
    pub number: i32,
    pub port: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Refusal {
    #[default]
    None,
    /// the control already launches another slot of the same track
    SameTrack,
    /// the control already launches a clip slot: not for a scene too
    UsedBySlot,
    /// nothing to map
    Invalid,
}

fn same_control(mapping: &RemoteMapping, control: &MidiControl) -> bool {
    mapping.source == RemoteSource::Midi
        && mapping.number == control.number
        && mapping.channel == control.channel
        && mapping.port == control.port
}

fn is_for(mapping: &RemoteMapping, target: &Target) -> bool {
    target_of(mapping) == *target
}

/// Assign the next MIDI control to `target`: a parameter gets a MidiLink (its
/// earlier links go), anything else a RemoteMapping (its earlier MIDI mapping
/// goes).
pub fn assign_midi(song: &mut Song, target: &Target, control: MidiControl) -> Refusal {
    if !valid(target) || control.number < 0 || !(control.number < 128 || is_note_link(control.number)) {
        return Refusal::Invalid;
    }
    if target.action == RemoteAction::Parameter {
        song.midi_links.retain(|link| link.target != target.param);
        let mut link = MidiLink::new(control.number, control.channel, target.param);
        link.port = control.port;
        song.midi_links.push(link);
        return Refusal::None;
    }
    for mapping in &song.remote_mappings {
        if !same_control(mapping, &control) || is_for(mapping, target) {
            continue;
        }
        if target.action == RemoteAction::ClipSlot
            && mapping.action == RemoteAction::ClipSlot
            && mapping.track == target.track
        {
            return Refusal::SameTrack;
        }
        if target.action == RemoteAction::SceneLaunch && mapping.action == RemoteAction::ClipSlot {
            return Refusal::UsedBySlot;
        }
    }
    unmap(song, target, Mode::Midi);
    song.remote_mappings.push(RemoteMapping {
        source: RemoteSource::Midi,
        channel: control.channel,
        number: control.number,
        port: control.port,
        action: target.action,
        track: target.track,
        scene: target.scene,
        ..Default::default()
    });
    Refusal::None
}

/// The same for a computer key.
pub fn assign_key(song: &mut Song, target: &Target, key: i32) -> Refusal {
    if !valid(target) || key == 0 {
        return Refusal::Invalid;
    }
    for mapping in &song.remote_mappings {
        if mapping.source != RemoteSource::Key || mapping.key != key || is_for(mapping, target) {
            continue;
        }
        if target.action == RemoteAction::ClipSlot
            && mapping.action == RemoteAction::ClipSlot
            && mapping.track == target.track
        {
            return Refusal::SameTrack;
        }
        if target.action == RemoteAction::SceneLaunch && mapping.action == RemoteAction::ClipSlot {
            return Refusal::UsedBySlot;
        }
    }
    unmap(song, target, Mode::Key);
    let mut mapping = RemoteMapping {
        source: RemoteSource::Key,
        key,
        action: target.action,
        track: target.track,
        scene: target.scene,
        ..Default::default()
    };
    if target.action == RemoteAction::Parameter {
        mapping.target = target.param;
    }
    song.remote_mappings.push(mapping);
    Refusal::None
}

/// Remove the target's mappings of one kind (MIDI: its links too). Returns how
/// many went.
pub fn unmap(song: &mut Song, target: &Target, kind: Mode) -> i32 {
    if kind == Mode::Off {
        return 0;
    }
    let source = if kind == Mode::Midi { RemoteSource::Midi } else { RemoteSource::Key };
    let before = song.remote_mappings.len() + song.midi_links.len();
    song.remote_mappings
        .retain(|mapping| !(mapping.source == source && is_for(mapping, target)));
    if kind == Mode::Midi && target.action == RemoteAction::Parameter {
        song.midi_links.retain(|link| link.target != target.param);
    }
    (before - song.remote_mappings.len() - song.midi_links.len()) as i32
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Assigned {
    pub found: bool,
    pub channel: i32,
    pub number: i32,
    pub key: i32,
}

impl Assigned {
    fn midi(channel: i32, number: i32) -> Self {
        Self { found: true, channel, number, key: 0 }
    }
}

pub fn midi_of(song: &Song, target: &Target) -> Assigned {
    if target.action == RemoteAction::Parameter {
        for link in &song.midi_links {
            if link.target == target.param {
                return Assigned::midi(link.channel, link.cc);
            }
        }
        return Assigned::default();
    }
    for mapping in &song.remote_mappings {
        if mapping.source == RemoteSource::Midi && is_for(mapping, target) {
            return Assigned::midi(mapping.channel, mapping.number);
        }
    }
    Assigned::default()
}

pub fn key_of(song: &Song, target: &Target) -> Assigned {
    for mapping in &song.remote_mappings {
        if mapping.source == RemoteSource::Key && is_for(mapping, target) {
            return Assigned { found: true, channel: -1, number: -1, key: mapping.key };
        }
    }
    Assigned::default()
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Row {
    /// a MidiLink (Song::midi_links[index]) or a RemoteMapping (Song::remote_mappings[index])
    pub link: bool,
    pub index: i32,
    pub channel: i32,
    pub number: i32,
    pub key: i32,
    pub target: Target,
    pub min: f32,
    pub max: f32,
    /// parameters: Min and Max can be edited
    pub has_range: bool,
    /// a mapping kept for every project
    pub global: bool,
    /// this project maps the same control or target itself
    pub overridden: bool,
}

/// The rows of one map mode, in the order they were made (MIDI: the links of
/// the project, then the other MIDI mappings).
pub fn rows(song: &Song, kind: Mode) -> Vec<Row> {
    let mut out = Vec::new();
    if kind == Mode::Midi {
        for (index, link) in song.midi_links.iter().enumerate() {
            out.push(Row {
                link: true,
                index: index as i32,
                channel: link.channel,
                number: link.cc,
                target: Target::parameter(link.target),
                min: link.min,
                max: link.max,
                has_range: true,
                ..Default::default()
            });
        }
    }
    let source = if kind == Mode::Midi { RemoteSource::Midi } else { RemoteSource::Key };
    if kind != Mode::Off {
        for (index, mapping) in song.remote_mappings.iter().enumerate() {
            if mapping.source != source {
                continue;
            }
            out.push(Row {
                index: index as i32,
                channel: mapping.channel,
                number: mapping.number,
                key: mapping.key,
                target: target_of(mapping),
                min: mapping.min,
                max: mapping.max,
                has_range: mapping.action == RemoteAction::Parameter,
                ..Default::default()
            });
        }
    }
    out
}

pub fn set_range(song: &mut Song, row: &Row, min: f32, max: f32) -> bool {
    if !row.has_range {
        return false;
    }
    let min = clamp01(min);
    let max = clamp01(max);
    if row.link {
        if row.index < 0 || row.index as usize >= song.midi_links.len() {
            return false;
        }
        let link = &mut song.midi_links[row.index as usize];
        link.min = min;
        link.max = max;
        return true;
    }
    if row.index < 0 || row.index as usize >= song.remote_mappings.len() {
        return false;
    }
    let mapping = &mut song.remote_mappings[row.index as usize];
    mapping.min = min;
    mapping.max = max;
    true
}

pub fn invert_range(song: &mut Song, row: &Row) -> bool {
    set_range(song, row, row.max, row.min)
}

pub fn remove_row(song: &mut Song, row: &Row) -> bool {
    if row.link {
        if row.index < 0 || row.index as usize >= song.midi_links.len() {
            return false;
        }
        song.midi_links.remove(row.index as usize);
        return true;
    }
    if row.index < 0 || row.index as usize >= song.remote_mappings.len() {
        return false;
    }
    song.remote_mappings.remove(row.index as usize);
    true
}

const NOTE_NAMES: [&str; 12] =
    ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

/// The reference's octave numbering: middle C (60) = C3.
pub fn note_text(note: i32) -> String {
    let note = note.clamp(0, 127);
    format!("{}{}", NOTE_NAMES[note as usize % 12], note / 12 - 2)
}

pub fn control_text(number: i32) -> String {
    if is_note_link(number) {
        return note_text(number - LINK_NOTE_BASE);
    }
    if (0..128).contains(&number) {
        return format!("CC {number}");
    }
    String::new()
}

// --- conversions for the saved preferences (the C++ enums' numbers) -------------------------------

fn action_from_i32(value: i32) -> RemoteAction {
    match value {
        0 => RemoteAction::Parameter,
        1 => RemoteAction::ClipSlot,
        2 => RemoteAction::SceneLaunch,
        3 => RemoteAction::TrackStop,
        4 => RemoteAction::StopAllClips,
        5 => RemoteAction::Play,
        6 => RemoteAction::Stop,
        7 => RemoteAction::Record,
        8 => RemoteAction::SessionRecord,
        9 => RemoteAction::Metronome,
        10 => RemoteAction::CrossfaderLeft,
        11 => RemoteAction::CrossfaderCentre,
        12 => RemoteAction::CrossfaderRight,
        13 => RemoteAction::SceneUp,
        14 => RemoteAction::SceneDown,
        15 => RemoteAction::LaunchSelectedScene,
        16 => RemoteAction::CancelLaunch,
        17 => RemoteAction::LaunchSelectedClip,
        18 => RemoteAction::Overdub,
        19 => RemoteAction::LoopSwitch,
        20 => RemoteAction::PunchIn,
        21 => RemoteAction::PunchOut,
        _ => RemoteAction::Parameter,
    }
}

fn action_to_i32(action: RemoteAction) -> i32 {
    match action {
        RemoteAction::Parameter => 0,
        RemoteAction::ClipSlot => 1,
        RemoteAction::SceneLaunch => 2,
        RemoteAction::TrackStop => 3,
        RemoteAction::StopAllClips => 4,
        RemoteAction::Play => 5,
        RemoteAction::Stop => 6,
        RemoteAction::Record => 7,
        RemoteAction::SessionRecord => 8,
        RemoteAction::Metronome => 9,
        RemoteAction::CrossfaderLeft => 10,
        RemoteAction::CrossfaderCentre => 11,
        RemoteAction::CrossfaderRight => 12,
        RemoteAction::SceneUp => 13,
        RemoteAction::SceneDown => 14,
        RemoteAction::LaunchSelectedScene => 15,
        RemoteAction::CancelLaunch => 16,
        RemoteAction::LaunchSelectedClip => 17,
        RemoteAction::Overdub => 18,
        RemoteAction::LoopSwitch => 19,
        RemoteAction::PunchIn => 20,
        RemoteAction::PunchOut => 21,
    }
}

fn target_kind_from_i32(value: i32) -> AutomationTargetKind {
    match value {
        0 => AutomationTargetKind::None,
        1 => AutomationTargetKind::ChannelVolume,
        2 => AutomationTargetKind::ChannelPan,
        3 => AutomationTargetKind::ChannelParam,
        4 => AutomationTargetKind::MixerVolume,
        5 => AutomationTargetKind::MixerPan,
        6 => AutomationTargetKind::EffectParam,
        7 => AutomationTargetKind::Tempo,
        8 => AutomationTargetKind::EffectMix,
        9 => AutomationTargetKind::MixerSend,
        10 => AutomationTargetKind::VcaLevel,
        11 => AutomationTargetKind::ChannelAdjust,
        12 => AutomationTargetKind::Crossfader,
        13 => AutomationTargetKind::ModulatorMacro,
        _ => AutomationTargetKind::None,
    }
}

fn target_kind_to_i32(kind: AutomationTargetKind) -> i32 {
    match kind {
        AutomationTargetKind::None => 0,
        AutomationTargetKind::ChannelVolume => 1,
        AutomationTargetKind::ChannelPan => 2,
        AutomationTargetKind::ChannelParam => 3,
        AutomationTargetKind::MixerVolume => 4,
        AutomationTargetKind::MixerPan => 5,
        AutomationTargetKind::EffectParam => 6,
        AutomationTargetKind::Tempo => 7,
        AutomationTargetKind::EffectMix => 8,
        AutomationTargetKind::MixerSend => 9,
        AutomationTargetKind::VcaLevel => 10,
        AutomationTargetKind::ChannelAdjust => 11,
        AutomationTargetKind::Crossfader => 12,
        AutomationTargetKind::ModulatorMacro => 13,
    }
}

fn from_global(mapping: &GlobalMapping) -> RemoteMapping {
    let action = action_from_i32(mapping.action);
    RemoteMapping {
        source: RemoteSource::Midi,
        channel: mapping.channel,
        number: mapping.number,
        port: mapping.port,
        action,
        scene: if action == RemoteAction::SceneLaunch { mapping.scene } else { -1 },
        ..Default::default()
    }
}

fn target_of_global(link: &GlobalLink) -> AutomationTarget {
    AutomationTarget {
        kind: target_kind_from_i32(link.kind),
        index: link.index,
        slot: link.slot,
        param: link.param,
    }
}

fn scene_exists(song: &Song, scene: i32) -> bool {
    scene >= 0
        && song
            .clip_grid
            .as_ref()
            .is_some_and(|grid| scene < grid.scenes.len() as i32)
}

fn project_overrides(song: &Song, target: &Target, channel: i32, number: i32, port: i32) -> bool {
    let same_control = |ch: i32, num: i32, p: i32| {
        num == number && p == port && (ch < 0 || channel < 0 || ch == channel)
    };
    for link in &song.midi_links {
        if same_control(link.channel, link.cc, link.port)
            || (target.action == RemoteAction::Parameter && link.target == target.param)
        {
            return true;
        }
    }
    for mapping in &song.remote_mappings {
        if mapping.source == RemoteSource::Midi
            && (same_control(mapping.channel, mapping.number, mapping.port)
                || target_of(mapping) == *target)
        {
            return true;
        }
    }
    false
}

pub fn can_be_global(target: &Target) -> bool {
    match target.action {
        RemoteAction::Parameter => target.param.kind != AutomationTargetKind::None,
        RemoteAction::SceneLaunch => target.scene >= 0,
        RemoteAction::StopAllClips
        | RemoteAction::Play
        | RemoteAction::Stop
        | RemoteAction::Record
        | RemoteAction::SessionRecord
        | RemoteAction::Metronome
        | RemoteAction::CrossfaderLeft
        | RemoteAction::CrossfaderCentre
        | RemoteAction::CrossfaderRight
        | RemoteAction::SceneUp
        | RemoteAction::SceneDown
        | RemoteAction::LaunchSelectedScene
        | RemoteAction::CancelLaunch
        | RemoteAction::Overdub
        | RemoteAction::LoopSwitch
        | RemoteAction::PunchIn
        | RemoteAction::PunchOut => true,
        RemoteAction::ClipSlot | RemoteAction::TrackStop | RemoteAction::LaunchSelectedClip => {
            false
        }
    }
}

/// The MIDI rows of the global mappings (after the project's in the Browser),
/// `overridden` set from the song.
pub fn global_rows(song: &Song, prefs: &MidiPrefs) -> Vec<Row> {
    let mut out = Vec::new();
    for (index, link) in prefs.global_links.iter().enumerate() {
        let target = Target::parameter(target_of_global(link));
        out.push(Row {
            link: true,
            global: true,
            index: index as i32,
            channel: link.channel,
            number: link.cc,
            target,
            min: link.min,
            max: link.max,
            has_range: true,
            overridden: project_overrides(song, &target, link.channel, link.cc, link.port),
            ..Default::default()
        });
    }
    for (index, global) in prefs.global_mappings.iter().enumerate() {
        let mapping = from_global(global);
        let target = target_of(&mapping);
        out.push(Row {
            global: true,
            index: index as i32,
            channel: mapping.channel,
            number: mapping.number,
            target,
            overridden: project_overrides(
                song,
                &target,
                mapping.channel,
                mapping.number,
                mapping.port,
            ),
            ..Default::default()
        });
    }
    out
}

pub fn can_move(song: &Song, prefs: &MidiPrefs, row: &Row, to_every_project: bool) -> bool {
    if row.index < 0 {
        return false;
    }
    if to_every_project {
        if row.global || !can_be_global(&row.target) {
            return false;
        }
        if row.link {
            return (row.index as usize) < song.midi_links.len();
        }
        return (row.index as usize) < song.remote_mappings.len()
            && song.remote_mappings[row.index as usize].source == RemoteSource::Midi;
    }
    if !row.global {
        return false;
    }
    if row.link {
        return (row.index as usize) < prefs.global_links.len();
    }
    if row.index as usize >= prefs.global_mappings.len() {
        return false;
    }
    let mapping = from_global(&prefs.global_mappings[row.index as usize]);
    mapping.action != RemoteAction::SceneLaunch || scene_exists(song, mapping.scene)
}

pub fn move_to_every_project(song: &mut Song, prefs: &mut MidiPrefs, row: &Row) -> bool {
    if !can_move(song, prefs, row, true) {
        return false;
    }
    if row.link {
        if row.index < 0 || row.index as usize >= song.midi_links.len() {
            return false;
        }
        let link = song.midi_links[row.index as usize].clone();
        let global = GlobalLink {
            cc: link.cc,
            channel: link.channel,
            kind: target_kind_to_i32(link.target.kind),
            index: link.target.index,
            slot: link.target.slot,
            param: link.target.param,
            port: link.port,
            formula: link.formula.clone(),
            smooth: link.smooth,
            smoothing: link.smoothing,
            mode: link.mode,
            min: link.min,
            max: link.max,
        };
        prefs.global_links.retain(|other| {
            !(target_of_global(other) == link.target
                || (other.cc == global.cc
                    && other.channel == global.channel
                    && other.port == global.port))
        });
        prefs.global_links.push(global);
        song.midi_links.remove(row.index as usize);
        return true;
    }
    if row.index < 0 || row.index as usize >= song.remote_mappings.len() {
        return false;
    }
    let mapping = song.remote_mappings[row.index as usize].clone();
    if mapping.source != RemoteSource::Midi {
        return false;
    }
    let global = GlobalMapping {
        channel: mapping.channel,
        number: mapping.number,
        port: mapping.port,
        action: action_to_i32(mapping.action),
        scene: if mapping.action == RemoteAction::SceneLaunch { mapping.scene } else { -1 },
    };
    prefs.global_mappings.retain(|other| {
        !(target_of(&from_global(other)) == target_of(&mapping)
            || (other.number == global.number
                && other.channel == global.channel
                && other.port == global.port))
    });
    prefs.global_mappings.push(global);
    song.remote_mappings.remove(row.index as usize);
    true
}

pub fn move_to_this_project(song: &mut Song, prefs: &mut MidiPrefs, row: &Row) -> bool {
    if !can_move(song, prefs, row, false) {
        return false;
    }
    if row.link {
        if row.index < 0 || row.index as usize >= prefs.global_links.len() {
            return false;
        }
        let global = prefs.global_links[row.index as usize].clone();
        let mut link = MidiLink::new(global.cc, global.channel, target_of_global(&global));
        link.port = global.port;
        link.formula = global.formula.clone();
        link.smooth = global.smooth;
        link.smoothing = global.smoothing;
        link.mode = global.mode;
        link.min = global.min;
        link.max = global.max;
        song.midi_links.retain(|other| other.target != link.target);
        song.midi_links.push(link);
        prefs.global_links.remove(row.index as usize);
        return true;
    }
    if row.index < 0 || row.index as usize >= prefs.global_mappings.len() {
        return false;
    }
    let mapping = from_global(&prefs.global_mappings[row.index as usize]);
    if mapping.action == RemoteAction::SceneLaunch && !scene_exists(song, mapping.scene) {
        return false;
    }
    unmap(song, &target_of(&mapping), Mode::Midi);
    song.remote_mappings.push(mapping);
    prefs.global_mappings.remove(row.index as usize);
    true
}

pub fn remove_global_row(prefs: &mut MidiPrefs, row: &Row) -> bool {
    if !row.global {
        return false;
    }
    if row.link {
        if row.index < 0 || row.index as usize >= prefs.global_links.len() {
            return false;
        }
        prefs.global_links.remove(row.index as usize);
        return true;
    }
    if row.index < 0 || row.index as usize >= prefs.global_mappings.len() {
        return false;
    }
    prefs.global_mappings.remove(row.index as usize);
    true
}

pub fn set_global_range(prefs: &mut MidiPrefs, row: &Row, min: f32, max: f32) -> bool {
    if !row.global || !row.link || row.index < 0 || row.index as usize >= prefs.global_links.len() {
        return false;
    }
    let link = &mut prefs.global_links[row.index as usize];
    link.min = clamp01(min);
    link.max = clamp01(max);
    true
}

/// The global mappings the project does not override (the ones that act in it).
pub fn active_global_mappings(song: &Song, prefs: &MidiPrefs) -> Vec<RemoteMapping> {
    let mut out = Vec::new();
    for global in &prefs.global_mappings {
        let mapping = from_global(global);
        let target = target_of(&mapping);
        if !valid(&target)
            || !can_be_global(&target)
            || (mapping.action == RemoteAction::SceneLaunch && !scene_exists(song, mapping.scene))
        {
            continue;
        }
        if !project_overrides(song, &target, mapping.channel, mapping.number, mapping.port) {
            out.push(mapping);
        }
    }
    out
}

/// What a mapped element shows: its project mapping, else its global one.
pub fn midi_of_with_prefs(song: &Song, prefs: &MidiPrefs, target: &Target) -> Assigned {
    let own = midi_of(song, target);
    if own.found {
        return own;
    }
    if target.action == RemoteAction::Parameter {
        for link in &prefs.global_links {
            if target_of_global(link) == target.param
                && !project_overrides(song, target, link.channel, link.cc, link.port)
            {
                return Assigned::midi(link.channel, link.cc);
            }
        }
        return Assigned::default();
    }
    for mapping in active_global_mappings(song, prefs) {
        if target_of(&mapping) == *target {
            return Assigned::midi(mapping.channel, mapping.number);
        }
    }
    Assigned::default()
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Fire {
    pub target: Target,
    pub edge: Edge,
    pub min: f32,
    pub max: f32,
}

fn same_midi(mapping: &RemoteMapping, channel: i32, number: i32, port: i32) -> bool {
    mapping.source == RemoteSource::Midi
        && mapping.number == number
        && (mapping.channel < 0 || mapping.channel == channel)
        && mapping.port == port
}

/// `midi_fires` including the global mappings that act in this project.
pub fn midi_fires_with_global(
    song: &Song,
    global: &[RemoteMapping],
    channel: i32,
    number: i32,
    value: i32,
    previous: i32,
    port: i32,
) -> Vec<Fire> {
    let mut out = midi_fires(song, channel, number, value, previous, port);
    let edge = midi_edge(number, value, previous);
    if edge == Edge::None {
        return out;
    }
    for mapping in global {
        if mapping.action != RemoteAction::Parameter && same_midi(mapping, channel, number, port) {
            out.push(Fire {
                target: target_of(mapping),
                edge,
                min: mapping.min,
                max: mapping.max,
            });
        }
    }
    out
}

/// `used_numbers` including the global mappings.
pub fn used_numbers_with_global(
    global: &[RemoteMapping],
    ccs: &mut [u64; 2],
    notes: &mut [u64; 2],
) {
    for mapping in global {
        if (0..128).contains(&mapping.number) {
            ccs[(mapping.number >> 6) as usize] |= 1u64 << (mapping.number & 63);
        } else if is_note_link(mapping.number) {
            let note = mapping.number - LINK_NOTE_BASE;
            notes[(note >> 6) as usize] |= 1u64 << (note & 63);
        }
    }
}

pub fn scenes_inserted(song: &mut Song, at: i32) {
    for mapping in &mut song.remote_mappings {
        if matches!(mapping.action, RemoteAction::ClipSlot | RemoteAction::SceneLaunch)
            && mapping.scene >= at
        {
            mapping.scene += 1;
        }
    }
}

pub fn scene_removed(song: &mut Song, scene: i32) {
    song.remote_mappings.retain(|mapping| {
        !(matches!(mapping.action, RemoteAction::ClipSlot | RemoteAction::SceneLaunch)
            && mapping.scene == scene)
    });
    for mapping in &mut song.remote_mappings {
        if matches!(mapping.action, RemoteAction::ClipSlot | RemoteAction::SceneLaunch)
            && mapping.scene > scene
        {
            mapping.scene -= 1;
        }
    }
}

/// The RemoteMappings a MIDI event fires (parameters excluded: their MIDI
/// mappings are links), with the edge it makes.
pub fn midi_fires(
    song: &Song,
    channel: i32,
    number: i32,
    value: i32,
    previous: i32,
    port: i32,
) -> Vec<Fire> {
    let mut out = Vec::new();
    let edge = midi_edge(number, value, previous);
    if edge == Edge::None {
        return out;
    }
    for mapping in &song.remote_mappings {
        if mapping.action != RemoteAction::Parameter && same_midi(mapping, channel, number, port) {
            out.push(Fire {
                target: target_of(mapping),
                edge,
                min: mapping.min,
                max: mapping.max,
            });
        }
    }
    out
}

/// The mappings of a computer key (every kind of target; parameters toggle on
/// a press).
pub fn key_fires(song: &Song, key: i32, down: bool) -> Vec<Fire> {
    let mut out = Vec::new();
    for mapping in &song.remote_mappings {
        if mapping.source == RemoteSource::Key && mapping.key == key {
            out.push(Fire {
                target: target_of(mapping),
                edge: if down { Edge::Press } else { Edge::Release },
                min: mapping.min,
                max: mapping.max,
            });
        }
    }
    out
}

/// The MIDI numbers the mappings take (bits as AudioEngine::linkedCcs /
/// linkedNotes): their messages go to the mappings instead of the instruments.
pub fn used_numbers(song: &Song, ccs: &mut [u64; 2], notes: &mut [u64; 2]) {
    for mapping in &song.remote_mappings {
        if mapping.source != RemoteSource::Midi {
            continue;
        }
        if (0..128).contains(&mapping.number) {
            ccs[(mapping.number >> 6) as usize] |= 1u64 << (mapping.number & 63);
        } else if is_note_link(mapping.number) {
            let note = mapping.number - LINK_NOTE_BASE;
            notes[(note >> 6) as usize] |= 1u64 << (note & 63);
        }
    }
}

//! Port of `core/RemoteMap.{h,cpp}` (local/project part): MIDI Map / Key Map
//! mode for the clip launcher and the Mapping Browser. A parameter's MIDI
//! mapping is a `MidiLink` (Song::midi_links); everything else is a
//! `RemoteMapping` (Song::remote_mappings).

use super::automation::{AutomationTarget, AutomationTargetKind};
use super::links::{is_note_link, MidiLink, RemoteAction, RemoteMapping, RemoteSource, LINK_NOTE_BASE};
use super::song::Song;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Off,
    Midi,
    Key,
}

/// What a mapping drives.
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub action: RemoteAction,
    pub param: AutomationTarget, // parameter
    pub track: i32,
    pub scene: i32, // clipSlot: both; trackStop: track; sceneLaunch: scene
}

impl Default for Target {
    fn default() -> Self {
        Self { action: RemoteAction::Parameter, param: AutomationTarget::default(), track: -1, scene: -1 }
    }
}

impl Target {
    pub fn parameter(t: AutomationTarget) -> Self {
        Self { action: RemoteAction::Parameter, param: t, track: -1, scene: -1 }
    }
    pub fn slot(track: i32, scene: i32) -> Self {
        Self { action: RemoteAction::ClipSlot, param: AutomationTarget::default(), track, scene }
    }
    pub fn scene_launch(scene: i32) -> Self {
        Self { action: RemoteAction::SceneLaunch, param: AutomationTarget::default(), track: -1, scene }
    }
    pub fn track_stop(track: i32) -> Self {
        Self { action: RemoteAction::TrackStop, param: AutomationTarget::default(), track, scene: -1 }
    }
    pub fn of(action: RemoteAction) -> Self {
        Self { action, param: AutomationTarget::default(), track: -1, scene: -1 }
    }
    pub fn selected_clip(track: i32) -> Self {
        Self { action: RemoteAction::LaunchSelectedClip, param: AutomationTarget::default(), track, scene: -1 }
    }
}

pub fn valid(t: &Target) -> bool {
    match t.action {
        RemoteAction::Parameter => t.param.kind != AutomationTargetKind::None,
        RemoteAction::ClipSlot => t.track >= 0 && t.scene >= 0,
        RemoteAction::SceneLaunch => t.scene >= 0,
        RemoteAction::TrackStop | RemoteAction::LaunchSelectedClip => t.track >= 0,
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

pub fn target_of(m: &RemoteMapping) -> Target {
    let mut t = Target { action: m.action, ..Default::default() };
    if m.action == RemoteAction::Parameter {
        t.param = m.target.clone();
    }
    if matches!(m.action, RemoteAction::ClipSlot | RemoteAction::TrackStop | RemoteAction::LaunchSelectedClip) {
        t.track = m.track;
    }
    if matches!(m.action, RemoteAction::ClipSlot | RemoteAction::SceneLaunch) {
        t.scene = m.scene;
    }
    t
}

pub fn is_button(t: &Target) -> bool {
    t.action != RemoteAction::Parameter
}

fn clamp01(v: f32) -> f32 {
    let v = if v.is_finite() { v } else { 0.0 };
    v.clamp(0.0, 1.0)
}

/// The control's position for a controller at `x` (0..1): Min + (Max - Min) * x.
pub fn apply_range(x: f32, min: f32, max: f32) -> f32 {
    clamp01(min + (max - min) * clamp01(x))
}

/// A key (or button) mapped to a parameter toggles between Min and Max.
pub fn key_toggle(current: f32, min: f32, max: f32) -> f32 {
    if (current - min).abs() < 1.0e-4 {
        clamp01(max)
    } else {
        clamp01(min)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    None,
    Press,
    Release,
}

/// A MIDI key (number >= LINK_NOTE_BASE): velocity > 0 presses, 0 releases.
/// A controller presses at >= 64 and releases below (`previous` < 0: as if released).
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MidiControl {
    pub channel: i32,
    pub number: i32,
    pub port: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    None,
    SameTrack,  // control already launches another slot of the same track
    UsedBySlot, // control already launches a clip slot: not for a scene too
    Invalid,
}

fn same_control(m: &RemoteMapping, c: MidiControl) -> bool {
    m.source == RemoteSource::Midi && m.number == c.number && m.channel == c.channel && m.port == c.port
}

fn is_for(m: &RemoteMapping, t: &Target) -> bool {
    target_of(m) == *t
}

pub fn assign_midi(song: &mut Song, target: &Target, control: MidiControl) -> Refusal {
    if !valid(target) || control.number < 0 || !(control.number < 128 || is_note_link(control.number)) {
        return Refusal::Invalid;
    }
    if target.action == RemoteAction::Parameter {
        song.midi_links.retain(|l| l.target != target.param);
        let mut link = MidiLink::new(control.number, control.channel, target.param.clone());
        link.port = control.port;
        song.midi_links.push(link);
        return Refusal::None;
    }
    for m in &song.remote_mappings {
        if !same_control(m, control) || is_for(m, target) {
            continue;
        }
        if target.action == RemoteAction::ClipSlot && m.action == RemoteAction::ClipSlot && m.track == target.track {
            return Refusal::SameTrack;
        }
        if target.action == RemoteAction::SceneLaunch && m.action == RemoteAction::ClipSlot {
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

pub fn assign_key(song: &mut Song, target: &Target, key: i32) -> Refusal {
    if !valid(target) || key == 0 {
        return Refusal::Invalid;
    }
    for m in &song.remote_mappings {
        if m.source != RemoteSource::Key || m.key != key || is_for(m, target) {
            continue;
        }
        if target.action == RemoteAction::ClipSlot && m.action == RemoteAction::ClipSlot && m.track == target.track {
            return Refusal::SameTrack;
        }
        if target.action == RemoteAction::SceneLaunch && m.action == RemoteAction::ClipSlot {
            return Refusal::UsedBySlot;
        }
    }
    unmap(song, target, Mode::Key);
    let mut m = RemoteMapping {
        source: RemoteSource::Key,
        key,
        action: target.action,
        track: target.track,
        scene: target.scene,
        ..Default::default()
    };
    if target.action == RemoteAction::Parameter {
        m.target = target.param.clone();
    }
    song.remote_mappings.push(m);
    Refusal::None
}

/// Removes the target's mappings of one kind. Returns how many went.
pub fn unmap(song: &mut Song, target: &Target, kind: Mode) -> usize {
    if kind == Mode::Off {
        return 0;
    }
    let source = match kind { Mode::Midi => RemoteSource::Midi, Mode::Key => RemoteSource::Key, Mode::Off => return 0 };
    let before = song.remote_mappings.len() + song.midi_links.len();
    song.remote_mappings.retain(|m| !(m.source == source && is_for(m, target)));
    if kind == Mode::Midi && target.action == RemoteAction::Parameter {
        song.midi_links.retain(|l| l.target != target.param);
    }
    before - song.remote_mappings.len() - song.midi_links.len()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Assigned {
    pub found: bool,
    pub channel: i32,
    pub number: i32,
    pub key: i32,
}

pub fn midi_of(song: &Song, target: &Target) -> Assigned {
    if target.action == RemoteAction::Parameter {
        for l in &song.midi_links {
            if l.target == target.param {
                return Assigned { found: true, channel: l.channel, number: l.cc, key: 0 };
            }
        }
        return Assigned::default();
    }
    for m in &song.remote_mappings {
        if m.source == RemoteSource::Midi && is_for(m, target) {
            return Assigned { found: true, channel: m.channel, number: m.number, key: 0 };
        }
    }
    Assigned::default()
}

pub fn key_of(song: &Song, target: &Target) -> Assigned {
    for m in &song.remote_mappings {
        if m.source == RemoteSource::Key && is_for(m, target) {
            return Assigned { found: true, channel: -1, number: -1, key: m.key };
        }
    }
    Assigned::default()
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub link: bool, // a MidiLink (song.midi_links[index]) or a RemoteMapping
    pub index: usize,
    pub channel: i32,
    pub number: i32,
    pub key: i32,
    pub target: Target,
    pub min: f32,
    pub max: f32,
    pub has_range: bool,
}

pub fn rows(song: &Song, kind: Mode) -> Vec<Row> {
    let mut out = Vec::new();
    if kind == Mode::Midi {
        for (i, l) in song.midi_links.iter().enumerate() {
            out.push(Row {
                link: true,
                index: i,
                channel: l.channel,
                number: l.cc,
                key: 0,
                target: Target::parameter(l.target.clone()),
                min: l.min,
                max: l.max,
                has_range: true,
            });
        }
    }
    let source = match kind {
        Mode::Midi => Some(RemoteSource::Midi),
        Mode::Key => Some(RemoteSource::Key),
        Mode::Off => None,
    };
    if let Some(source) = source {
        for (i, m) in song.remote_mappings.iter().enumerate() {
            if m.source != source {
                continue;
            }
            out.push(Row {
                link: false,
                index: i,
                channel: m.channel,
                number: m.number,
                key: m.key,
                target: target_of(m),
                min: m.min,
                max: m.max,
                has_range: m.action == RemoteAction::Parameter,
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
        let Some(l) = song.midi_links.get_mut(row.index) else { return false };
        l.min = min;
        l.max = max;
        return true;
    }
    let Some(m) = song.remote_mappings.get_mut(row.index) else { return false };
    m.min = min;
    m.max = max;
    true
}

pub fn invert_range(song: &mut Song, row: &Row) -> bool {
    set_range(song, row, row.max, row.min)
}

pub fn remove_row(song: &mut Song, row: &Row) -> bool {
    if row.link {
        if row.index >= song.midi_links.len() { return false; }
        song.midi_links.remove(row.index);
        return true;
    }
    if row.index >= song.remote_mappings.len() { return false; }
    song.remote_mappings.remove(row.index);
    true
}

pub fn note_text(note: i32) -> String {
    const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    let note = note.clamp(0, 127) as usize;
    format!("{}{}", NAMES[note % 12], (note / 12) as i32 - 2)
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

// --- scene rows move -------------------------------------------------------

pub fn scenes_inserted(song: &mut Song, at: i32) {
    for m in &mut song.remote_mappings {
        if m.scene >= at && matches!(m.action, RemoteAction::ClipSlot | RemoteAction::SceneLaunch) {
            m.scene += 1;
        }
    }
}

pub fn scene_removed(song: &mut Song, scene: i32) {
    song.remote_mappings.retain(|m| {
        !((m.action == RemoteAction::SceneLaunch && m.scene == scene)
            || (m.action == RemoteAction::ClipSlot && m.scene == scene))
    });
    for m in &mut song.remote_mappings {
        if m.scene > scene && matches!(m.action, RemoteAction::ClipSlot | RemoteAction::SceneLaunch) {
            m.scene -= 1;
        }
    }
}

// --- acting ----------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct Fire {
    pub target: Target,
    pub edge: Edge,
    pub min: f32,
    pub max: f32,
}

fn same_midi(m: &RemoteMapping, channel: i32, number: i32, port: i32) -> bool {
    m.source == RemoteSource::Midi && m.number == number && (m.channel < 0 || m.channel == channel) && m.port == port
}

pub fn midi_fires(song: &Song, channel: i32, number: i32, value: i32, previous: i32, port: i32) -> Vec<Fire> {
    let mut out = Vec::new();
    for m in &song.remote_mappings {
        if !same_midi(m, channel, number, port) || m.action == RemoteAction::Parameter {
            continue;
        }
        let edge = midi_edge(number, value, previous);
        if edge == Edge::None {
            continue;
        }
        out.push(Fire { target: target_of(m), edge, min: m.min, max: m.max });
    }
    out
}

pub fn key_fires(song: &Song, key: i32, down: bool) -> Vec<Fire> {
    let mut out = Vec::new();
    for m in &song.remote_mappings {
        if m.source != RemoteSource::Key || m.key != key {
            continue;
        }
        out.push(Fire {
            target: target_of(m),
            edge: if down { Edge::Press } else { Edge::Release },
            min: m.min,
            max: m.max,
        });
    }
    out
}

/// The MIDI numbers the mappings take (bits as AudioEngine::linked_ccs/linked_notes).
pub fn used_numbers(song: &Song, ccs: &mut [u64; 2], notes: &mut [u64; 2]) {
    ccs.fill(0);
    notes.fill(0);
    let mut mark = |number: i32| {
        if (0..128).contains(&number) {
            ccs[(number / 64) as usize] |= 1u64 << (number % 64);
        } else if is_note_link(number) {
            let n = number - LINK_NOTE_BASE;
            if (0..128).contains(&n) {
                notes[(n / 64) as usize] |= 1u64 << (n % 64);
            }
        }
    };
    // The engine's own links (MidiLink, parameter) are reported by it; the
    // other MIDI mappings are only here.
    for m in &song.remote_mappings {
        if m.source == RemoteSource::Midi {
            mark(m.number);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::automation::{AutomationTarget, AutomationTargetKind};

    fn param_target(index: i32) -> Target {
        Target::parameter(AutomationTarget { kind: AutomationTargetKind::ChannelVolume, index, ..Default::default() })
    }

    #[test]
    fn range_toggle_and_edge() {
        assert!((apply_range(0.25, 0.2, 0.6) - 0.3).abs() < 1e-6);
        assert!((apply_range(0.25, 1.0, 0.0) - 0.75).abs() < 1e-6); // inverted
        assert_eq!(key_toggle(0.0, 0.0, 1.0), 1.0);
        assert_eq!(key_toggle(1.0, 0.0, 1.0), 0.0);
        assert_eq!(key_toggle(0.5, 0.2, 0.8), 0.2); // not at min -> min

        assert_eq!(midi_edge(10, 100, 0), Edge::Press);
        assert_eq!(midi_edge(10, 10, 100), Edge::Release);
        assert_eq!(midi_edge(10, 100, 100), Edge::None);
        assert_eq!(midi_edge(10, 10, 0), Edge::None);
        // note: velocity>0 press, 0 release
        assert_eq!(midi_edge(LINK_NOTE_BASE + 60, 90, 0), Edge::Press);
        assert_eq!(midi_edge(LINK_NOTE_BASE + 60, 0, 90), Edge::Release);
    }

    #[test]
    fn control_and_note_text() {
        assert_eq!(note_text(60), "C3");
        assert_eq!(control_text(74), "CC 74");
        assert_eq!(control_text(LINK_NOTE_BASE + 60), "C3");
        assert_eq!(control_text(-1), "");
    }

    #[test]
    fn assign_midi_parameter_replaces_target_link() {
        let mut song = Song::default();
        let t = param_target(1);
        assert_eq!(assign_midi(&mut song, &t, MidiControl { channel: 0, number: 74, port: 2 }), Refusal::None);
        assert_eq!(song.midi_links.len(), 1);
        assert_eq!(song.midi_links[0].cc, 74);
        assert_eq!(song.midi_links[0].channel, 0);
        assert_eq!(song.midi_links[0].port, 2);
        // reassign same target -> replaces
        assert_eq!(assign_midi(&mut song, &t, MidiControl { channel: 1, number: 10, port: 0 }), Refusal::None);
        assert_eq!(song.midi_links.len(), 1);
        assert_eq!(song.midi_links[0].cc, 10);

        let a = midi_of(&song, &t);
        assert!(a.found && a.number == 10 && a.channel == 1);
        assert_eq!(unmap(&mut song, &t, Mode::Midi), 1);
        assert!(song.midi_links.is_empty());
    }

    #[test]
    fn slot_rules_same_track_and_scene_conflict() {
        let mut song = Song::default();
        let s00 = Target::slot(0, 0);
        let s01 = Target::slot(0, 1); // same track
        let s10 = Target::slot(1, 0); // different track
        let scene0 = Target::scene_launch(0);
        let c = MidiControl { channel: -1, number: 20, port: 0 };

        assert_eq!(assign_midi(&mut song, &s00, c), Refusal::None);
        // same control, same track different slot -> refused
        assert_eq!(assign_midi(&mut song, &s01, c), Refusal::SameTrack);
        // different track is allowed (one control may launch several slots on different tracks)
        assert_eq!(assign_midi(&mut song, &s10, c), Refusal::None);
        assert_eq!(song.remote_mappings.len(), 2);

        // control already assigned to a clip slot cannot be assigned to a scene
        assert_eq!(assign_midi(&mut song, &scene0, c), Refusal::UsedBySlot);
    }

    #[test]
    fn key_mapping_and_key_fires() {
        let mut song = Song::default();
        let t = Target::of(RemoteAction::Play);
        assert_eq!(assign_key(&mut song, &t, 32), Refusal::None);
        let a = key_of(&song, &t);
        assert!(a.found && a.key == 32);
        let fires = key_fires(&song, 32, true);
        assert_eq!(fires.len(), 1);
        assert_eq!(fires[0].target.action, RemoteAction::Play);
        assert_eq!(fires[0].edge, Edge::Press);
        let fires_up = key_fires(&song, 32, false);
        assert_eq!(fires_up[0].edge, Edge::Release);
        assert_eq!(unmap(&mut song, &t, Mode::Key), 1);
    }

    #[test]
    fn midi_fires_and_used_numbers() {
        let mut song = Song::default();
        let t = Target::of(RemoteAction::StopAllClips);
        song.remote_mappings.push(RemoteMapping {
            source: RemoteSource::Midi,
            channel: -1,
            number: 16,
            port: 0,
            action: RemoteAction::StopAllClips,
            ..Default::default()
        });
        let _ = t;
        let fires = midi_fires(&song, 0, 16, 127, 0, 0);
        assert_eq!(fires.len(), 1);
        assert_eq!(fires[0].edge, Edge::Press);
        assert_eq!(fires[0].target.action, RemoteAction::StopAllClips);
        // no fire when value stays down
        assert!(midi_fires(&song, 0, 16, 127, 127, 0).is_empty());

        let mut ccs = [0u64; 2];
        let mut notes = [0u64; 2];
        used_numbers(&song, &mut ccs, &mut notes);
        assert_eq!(ccs[0] & (1u64 << 16), 1u64 << 16);
        assert_eq!(notes[0], 0);
    }

    #[test]
    fn rows_set_range_remove_and_scene_moves() {
        let mut song = Song::default();
        let t = param_target(2);
        assign_midi(&mut song, &t, MidiControl { channel: -1, number: 5, port: 0 });
        let mut rs = rows(&song, Mode::Midi);
        assert_eq!(rs.len(), 1);
        assert!(rs[0].has_range && rs[0].link);
        assert!(set_range(&mut song, &rs[0], 0.8, 0.2));
        rs = rows(&song, Mode::Midi);
        assert!((rs[0].min - 0.8).abs() < 1e-6 && (rs[0].max - 0.2).abs() < 1e-6);
        assert!(invert_range(&mut song, &rs[0])); // swaps back
        rs = rows(&song, Mode::Midi);
        assert!((rs[0].min - 0.2).abs() < 1e-6);
        assert!(remove_row(&mut song, &rs[0]));
        assert!(rows(&song, Mode::Midi).is_empty());

        // scene insert/remove keeps mappings on their slots/scenes
        song.remote_mappings.push(RemoteMapping { action: RemoteAction::ClipSlot, track: 0, scene: 1, ..Default::default() });
        song.remote_mappings.push(RemoteMapping { action: RemoteAction::SceneLaunch, scene: 1, ..Default::default() });
        song.remote_mappings.push(RemoteMapping { action: RemoteAction::ClipSlot, track: 0, scene: 0, ..Default::default() });
        scenes_inserted(&mut song, 1);
        assert_eq!(song.remote_mappings[0].scene, 2);
        assert_eq!(song.remote_mappings[1].scene, 2);
        assert_eq!(song.remote_mappings[2].scene, 0);
        scene_removed(&mut song, 2);
        assert_eq!(song.remote_mappings.len(), 1);
        assert_eq!(song.remote_mappings[0].scene, 0);
    }
}

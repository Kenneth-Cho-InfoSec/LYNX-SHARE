//! Track versions: named alternate versions of a whole Playlist track (its clips, its automation
//! lanes and, when the track has an insert of its own, that insert's effects). One version is
//! active and is the track itself; the others are kept in `PlaylistTrack::versions` and play
//! nothing. Port of `src/core/TrackVersions.{h,cpp}`. `deactivate::unitsOfTrack` is
//! `song::trackstates::deactivate::units_of_track`; `takecleanup::automationUses` is kept local.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::cowvector::CowVector;

use super::automation::Automation;
use super::channel::ChannelDef;
use super::clip::{split_clip, Clip, ClipKind};
use super::links::AutomationLane;
use super::mixer::EffectSlot;
use super::pattern::Pattern;
use super::playlist::PlaylistTrack;
use super::song::Song;

// Settings › LYNX extras "Track versions in the Playlist track menu": the Pattern layout's track
// menu offers "Track versions" only while it is on, or for a track that already has some.
static PATTERN_MENUS: AtomicBool = AtomicBool::new(false);

pub fn pattern_menus() -> bool {
    PATTERN_MENUS.load(Ordering::Relaxed)
}

pub fn set_pattern_menus(on: bool) {
    PATTERN_MENUS.store(on, Ordering::Relaxed);
}

fn track_of(song: &Song, track: i32) -> Option<&PlaylistTrack> {
    if track >= 0 {
        song.playlist_tracks.get(track as usize)
    } else {
        None
    }
}

fn track_of_mut(song: &mut Song, track: i32) -> Option<&mut PlaylistTrack> {
    if track >= 0 {
        song.playlist_tracks.get_mut(track as usize)
    } else {
        None
    }
}

// Read-only pass over every clip list, in Song::forEachClipList's order.
fn for_each_clip_list_ref<F: FnMut(&[Clip])>(song: &Song, mut f: F) {
    f(song.playlist.as_slice());
    for (i, a) in song.arrangements.iter().enumerate() {
        if i as i32 != song.current_arrangement {
            f(a.clips.as_slice());
        }
    }
    if let Some(grid) = &song.clip_grid {
        f(&grid.clips);
    }
    for t in &song.playlist_tracks {
        for (v, version) in t.versions.iter().enumerate() {
            if v as i32 != t.active_version {
                f(&version.clips);
            }
        }
    }
}


// How many clips (every arrangement and the clip grid) and lanes play automation `index`
// (TakeCleanup.h `automationUses`).
fn automation_uses(song: &Song, index: i32) -> i32 {
    let mut uses = 0;
    for_each_clip_list_ref(song, |clips| {
        uses += clips.iter().filter(|c| c.kind == ClipKind::Automation && c.automation == index).count() as i32;
    });
    for t in &song.playlist_tracks {
        uses += t.lanes.iter().filter(|l| l.automation == index).count() as i32;
        for v in &t.versions {
            uses += v.lanes.iter().filter(|l| l.automation == index).count() as i32;
        }
    }
    uses
}

fn remove_unused_automations(song: &mut Song, curves: &[i32]) {
    let mut list: Vec<i32> = curves.to_vec();
    list.sort();
    list.dedup();
    list.reverse(); // (from the last: the indices before stay valid)
    for a in list {
        if a >= 0 && (a as usize) < song.automations.size() && automation_uses(song, a) == 0 {
            song.remove_automation(a);
        }
    }
}

// --- content swap ---------------------------------------------------------------------------------

// The active content of the track goes into version `version`: its clips (of the current
// arrangement), its lanes and, when `insert` is its own insert, that insert's effects.
fn take_content(song: &mut Song, track: i32, insert: i32, version: usize) {
    let mut clips = Vec::new();
    let mut rest = Vec::with_capacity(song.playlist.size());
    for c in song.playlist.as_slice() {
        if c.track == track {
            clips.push(c.clone());
        } else {
            rest.push(c.clone());
        }
    }
    song.playlist.assign(rest);
    let lanes = std::mem::take(&mut song.playlist_tracks[track as usize].lanes);
    let has_chain = insert > 0 && (insert as usize) < song.mixer.size();
    let chain: Vec<EffectSlot> = if has_chain {
        song.mixer.as_slice()[insert as usize].effects.as_slice().to_vec()
    } else {
        Vec::new()
    };
    let v = &mut song.playlist_tracks[track as usize].versions[version];
    v.clips = clips;
    v.lanes = lanes;
    v.has_chain = has_chain;
    v.chain = chain;
}

// The stored content of `version` becomes the track's (and the version keeps only its name).
fn put_content(song: &mut Song, track: i32, insert: i32, version: usize) {
    let clips = song.playlist_tracks[track as usize].versions[version].clips.clone();
    for mut c in clips {
        c.track = track;
        song.playlist.push(c);
    }
    let lanes = std::mem::take(&mut song.playlist_tracks[track as usize].versions[version].lanes);
    song.playlist_tracks[track as usize].lanes = lanes;
    let has_chain = song.playlist_tracks[track as usize].versions[version].has_chain;
    if has_chain && insert > 0 && (insert as usize) < song.mixer.size() {
        let chain = std::mem::take(&mut song.playlist_tracks[track as usize].versions[version].chain);
        song.mixer.edit()[insert as usize].effects.assign(chain);
    }
    let v = &mut song.playlist_tracks[track as usize].versions[version];
    v.clips.clear();
    v.lanes.clear();
    v.chain.clear();
    v.has_chain = false;
}

// A copy of an effect chain that is a chain of its own (new running instances).
fn fresh_chain(chain: &[EffectSlot]) -> Vec<EffectSlot> {
    let mut chain = chain.to_vec();
    for slot in &mut chain {
        slot.instance.renew();
    }
    chain
}

// Every clip anywhere (all lists) that plays pattern `p` and is not on track `track`.
fn pattern_used_elsewhere(song: &Song, track: i32, p: i32) -> bool {
    let mut used = false;
    for_each_clip_list_ref(song, |clips| {
        used |= clips.iter().any(|c| c.kind == ClipKind::Pattern && c.pattern == p && c.track != track);
    });
    used
}

fn automation_used_elsewhere(song: &Song, track: i32, a: i32) -> bool {
    let mut used = false;
    for_each_clip_list_ref(song, |clips| {
        used |= clips.iter().any(|c| c.kind == ClipKind::Automation && c.automation == a && c.track != track);
    });
    // The C++ assigns (not `|=`) the lane answer per track and stops at the first hit, so the
    // clip-list answer only survives when the song has no Playlist tracks.
    for t in &song.playlist_tracks {
        if used {
            break;
        }
        used = t.lanes.iter().any(|l| l.automation == a);
        used |= t.versions.iter().any(|v| v.lanes.iter().any(|l| l.automation == a));
    }
    used
}

fn with_version_name(base: &str, version: &str) -> String {
    if base.is_empty() {
        String::new()
    } else {
        format!("{base} ({version})")
    }
}

// --- queries --------------------------------------------------------------------------------------

// Versions of track `track`: 0 when it has none (the track as always), else at least 2.
pub fn count(song: &Song, track: i32) -> i32 {
    track_of(song, track).map(|t| t.versions.len() as i32).unwrap_or(0)
}

// The active version's index (0 when the track has none).
pub fn active(song: &Song, track: i32) -> i32 {
    match track_of(song, track) {
        Some(t) if !t.versions.is_empty() => t.active_version.clamp(0, t.versions.len() as i32 - 1),
        _ => 0,
    }
}

// Its name ("" for a track without versions, or an out-of-range version).
pub fn name_of(song: &Song, track: i32, version: i32) -> String {
    match track_of(song, track) {
        Some(t) if version >= 0 && (version as usize) < t.versions.len() => t.versions[version as usize].name.clone(),
        _ => String::new(),
    }
}

// True when the track has versions and they belong to the arrangement shown now.
pub fn in_current_arrangement(song: &Song, track: i32) -> bool {
    match track_of(song, track) {
        Some(t) => !t.versions.is_empty() && t.version_arrangement == song.current_arrangement,
        None => false,
    }
}

// True when any track has versions.
pub fn any(song: &Song) -> bool {
    song.playlist_tracks.iter().any(|t| !t.versions.is_empty())
}

// The insert whose effects are a version's device chain: the track's own insert, -1 when it has none.
pub fn chain_insert(song: &Song, track: i32) -> i32 {
    super::trackstates::deactivate::units_of_track(song, track).inserts.first().copied().unwrap_or(-1)
}

// A version name that no other version of the track has: `base`, else "base 2", "base 3"...
pub fn free_name(song: &Song, track: i32, base: &str) -> String {
    let taken = |n: &str| match track_of(song, track) {
        Some(t) => t.versions.iter().any(|v| v.name == n),
        None => false,
    };
    if !taken(base) {
        return base.to_string();
    }
    for i in 2.. {
        let n = format!("{base} {i}");
        if !taken(&n) {
            return n;
        }
    }
    String::new()
}

// --- edits ----------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    Empty,     // no clips and no lanes; the device chain as it is now (a copy)
    Duplicate, // a copy of the active version: its clips, lanes and chain
}

// Adds a version named `name` after the others and makes it active; a track without versions first
// gets version 1, named `first_name`, for its present content. A duplicate copies the patterns and
// automation clips that only this track plays, and every track-clip pattern, so editing the new
// version leaves the others as they were. Returns the new index, -1 when the track can't have
// versions now (another arrangement is shown, or the track is out of range).
pub fn add(song: &mut Song, track: i32, start: Start, name: &str, first_name: &str) -> i32 {
    if track < 0 || track >= 10000 {
        return -1;
    }
    if song.playlist_tracks.len() <= track as usize {
        song.playlist_tracks.resize(track as usize + 1, PlaylistTrack::default());
    }
    if track_of(song, track).is_some_and(|t| !t.versions.is_empty() && t.version_arrangement != song.current_arrangement) {
        return -1;
    }
    if track_of(song, track).is_some_and(|t| t.versions.is_empty()) {
        let current = song.current_arrangement;
        let t = track_of_mut(song, track).unwrap();
        t.versions.push(super::playlist::TrackVersion {
            name: if first_name.is_empty() { "Version 1".to_string() } else { first_name.to_string() },
            ..Default::default()
        });
        t.active_version = 0;
        t.version_arrangement = current;
    }
    let insert = chain_insert(song, track);
    let label = if name.is_empty() {
        let n = track_of(song, track).map(|t| t.versions.len()).unwrap_or(0);
        free_name(song, track, &format!("Version {}", n + 1))
    } else {
        name.to_string()
    };

    // The version that starts: a copy of the active content, or nothing with the chain as it is.
    let mut made = super::playlist::TrackVersion { name: label.clone(), ..Default::default() };
    if start == Start::Duplicate {
        let mut patterns: HashMap<i32, i32> = HashMap::new();
        let mut automations: HashMap<i32, i32> = HashMap::new();
        let clips: Vec<Clip> = song.playlist.as_slice().iter().filter(|c| c.track == track).cloned().collect();
        for c in &clips {
            let mut copy = c.clone();
            copy.uid = 0;
            if c.kind == ClipKind::Pattern && c.pattern >= 0 && (c.pattern as usize) < song.patterns.len() {
                let p: Pattern = song.patterns[c.pattern as usize].clone();
                if p.track_clip || !pattern_used_elsewhere(song, track, c.pattern) {
                    if !patterns.contains_key(&c.pattern) {
                        let mut np = p.clone();
                        np.uid = 0;
                        np.name = with_version_name(&p.name, &label);
                        patterns.insert(c.pattern, song.patterns.len() as i32);
                        song.patterns.push(np);
                    }
                    copy.pattern = patterns[&c.pattern];
                }
            } else if c.kind == ClipKind::Automation
                && c.automation >= 0
                && (c.automation as usize) < song.automations.size()
                && !automation_used_elsewhere(song, track, c.automation)
            {
                if !automations.contains_key(&c.automation) {
                    let mut na: Automation = song.automations.as_slice()[c.automation as usize].clone();
                    na.uid = 0;
                    na.name = with_version_name(&na.name.clone(), &label);
                    automations.insert(c.automation, song.automations.size() as i32);
                    song.automations.push(na);
                }
                copy.automation = automations[&c.automation];
            }
            made.clips.push(copy);
        }
        // The lanes' curves are copied: a lane is the track's own.
        let lanes = track_of(song, track).map(|t| t.lanes.clone()).unwrap_or_default();
        for l in &lanes {
            if l.automation >= 0 && (l.automation as usize) < song.automations.size() {
                let mut na: Automation = song.automations.as_slice()[l.automation as usize].clone();
                na.uid = 0;
                let idx = song.automations.size() as i32;
                song.automations.push(na);
                made.lanes.push(AutomationLane { automation: idx, height: l.height });
            }
        }
    }
    made.has_chain = insert > 0;
    if made.has_chain {
        made.chain = fresh_chain(song.mixer.as_slice()[insert as usize].effects.as_slice());
    }

    // The active content goes into its version, the new one comes out.
    let was = {
        let t = track_of(song, track).unwrap();
        t.active_version.clamp(0, t.versions.len() as i32 - 1) as usize
    };
    take_content(song, track, insert, was);
    let t = track_of_mut(song, track).unwrap();
    t.versions.push(made);
    t.active_version = t.versions.len() as i32 - 1;
    let new_index = t.active_version as usize;
    put_content(song, track, insert, new_index);
    new_index as i32
}

// Makes `version` the active one. False when nothing changed.
pub fn switch_to(song: &mut Song, track: i32, version: i32) -> bool {
    if !in_current_arrangement(song, track) {
        return false;
    }
    let t = track_of(song, track).unwrap();
    if version < 0 || version >= t.versions.len() as i32 || version == t.active_version {
        return false;
    }
    let was = t.active_version.clamp(0, t.versions.len() as i32 - 1) as usize;
    let insert = chain_insert(song, track);
    take_content(song, track, insert, was);
    track_of_mut(song, track).unwrap().active_version = version;
    put_content(song, track, insert, version as usize);
    true
}

pub fn rename(song: &mut Song, track: i32, version: i32, name: &str) -> bool {
    let t = match track_of_mut(song, track) {
        Some(t) => t,
        None => return false,
    };
    if version < 0 || version >= t.versions.len() as i32 || name.is_empty() || t.versions[version as usize].name == name {
        return false;
    }
    t.versions[version as usize].name = name.to_string();
    true
}

// Removes a version. Removing the active one makes its neighbour active first (the next, else the
// previous). When one version is left, the track has no versions any more: its content stays.
pub fn remove(song: &mut Song, track: i32, version: i32) -> bool {
    let t = match track_of(song, track) {
        Some(t) => t,
        None => return false,
    };
    if version < 0 || version >= t.versions.len() as i32 {
        return false;
    }
    if version == t.active_version {
        if !in_current_arrangement(song, track) {
            return false;
        }
        let next = if version + 1 < t.versions.len() as i32 { version + 1 } else { version - 1 };
        switch_to(song, track, next);
    }
    let curves: Vec<i32> = track_of(song, track).unwrap().versions[version as usize].lanes.iter().map(|l| l.automation).collect();
    let t = track_of_mut(song, track).unwrap();
    t.versions.remove(version as usize);
    if t.active_version > version {
        t.active_version -= 1;
    }
    if t.versions.len() == 1 {
        t.versions.clear();
        t.active_version = 0;
        t.version_arrangement = 0;
    }
    remove_unused_automations(song, &curves);
    true
}

// Pro Tools' "copy selection to main playlist": the part [from, to) of version `version` (not the
// active one) replaces that part of the active version (clips cut at the range's edges; a gap in
// the version clears the active there). Returns how many clips were copied in; -1 when nothing changed.
pub fn promote(song: &mut Song, track: i32, version: i32, from: i64, to: i64) -> i32 {
    if !in_current_arrangement(song, track) || to <= from {
        return -1;
    }
    let t = track_of(song, track).unwrap();
    if version < 0 || version >= t.versions.len() as i32 || version == t.active_version {
        return -1;
    }

    // The active version's clips: the parts outside [from, to) stay.
    let mut kept: Vec<Clip> = Vec::new();
    let mut outside: Vec<Clip> = Vec::new();
    let mut changed = false;
    for c in song.playlist.as_slice() {
        if c.track != track || c.start + c.length <= from || c.start >= to {
            outside.push(c.clone());
            continue;
        }
        changed = true;
        let mut clip = c.clone();
        if clip.start < from {
            let mut head = clip.clone();
            let rest = split_clip(&mut head, from, 0);
            kept.push(head);
            clip = rest;
        }
        if clip.start + clip.length > to {
            let mut rest = split_clip(&mut clip, to, 0);
            rest.uid = 0;
            kept.push(rest);
        }
    }
    outside.extend(kept);
    song.playlist.assign(outside);

    // The version's clips: their parts inside [from, to).
    let mut copied = 0;
    let version_clips = song.playlist_tracks[track as usize].versions[version as usize].clips.clone();
    for c in version_clips {
        if c.start + c.length <= from || c.start >= to {
            continue;
        }
        let mut c = c;
        if c.start < from {
            c = split_clip(&mut c, from, 0);
        }
        if c.start + c.length > to {
            split_clip(&mut c, to, 0);
        }
        c.track = track;
        c.uid = 0;
        song.playlist.push(c);
        copied += 1;
    }
    if changed || copied > 0 {
        copied
    } else {
        -1
    }
}

// Every track keeps only its active version (the exports and a copy for an older LYNX): the other
// versions' clips go, and the automations only their lanes used. Returns how many versions were left out.
pub fn keep_active_only(song: &mut Song) -> i32 {
    let mut dropped = 0;
    let mut curves = Vec::new();
    for t in &mut song.playlist_tracks {
        if t.versions.is_empty() {
            continue;
        }
        for (v, version) in t.versions.iter().enumerate() {
            if v as i32 != t.active_version {
                dropped += 1;
                curves.extend(version.lanes.iter().map(|l| l.automation));
            }
        }
        t.versions.clear();
        t.active_version = 0;
        t.version_arrangement = 0;
    }
    remove_unused_automations(song, &curves);
    dropped
}

// How many lanes of versions that are not active play automation `index`.
pub fn lane_uses(song: &Song, index: i32) -> i32 {
    let mut uses = 0;
    for t in &song.playlist_tracks {
        for (v, version) in t.versions.iter().enumerate() {
            if v as i32 != t.active_version {
                uses += version.lanes.iter().filter(|l| l.automation == index).count() as i32;
            }
        }
    }
    uses
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::automation::{AutomationPoint, AutomationTarget, AutomationTargetKind};
    use crate::song::channel::InstrumentKind;
    use crate::song::meter::PPQ;
    use crate::song::mixer::EffectKind;
    use crate::song::note::Note;
    use crate::song::project::PlayMode;

    fn channel(name: &str, kind: InstrumentKind, sample: &str, insert: i32) -> ChannelDef {
        ChannelDef {
            name: name.to_string(),
            instrument: kind,
            sample_path: sample.to_string(),
            mixer_track: insert,
            ..Default::default()
        }
    }

    fn point(tick: i64, value: f32) -> AutomationPoint {
        AutomationPoint { tick, value, tension: 0.0, mode: 0 }
    }

    // tracks190pe::song(): track 0 "Drums" (a pattern of the Kick sampler, insert 1), track 1 "Vox"
    // (an audio clip, insert 2 with an EQ, and a volume lane), track 2 an automation clip.
    fn test_song() -> Song {
        let mut s = Song::default();
        s.bpm = 120.0;
        s.mode = PlayMode::Song;
        s.mixer = CowVector::from_vec(Song::default_mixer(8));
        s.channels.push(channel("Kick", InstrumentKind::Sampler, "kick.wav", 1));
        s.channels.push(channel("Vox", InstrumentKind::AudioClip, "vox.wav", 2));
        let mut p = Pattern::default();
        p.name = "Beat".to_string();
        for b in 0..4 {
            p.notes.push(Note { start: b * PPQ, length: PPQ / 2, channel: 0, ..Default::default() });
        }
        s.patterns.push(p);
        s.playlist.push(Clip { pattern: 0, track: 0, start: 0, length: 4 * PPQ, ..Default::default() });
        s.playlist.push(Clip {
            kind: ClipKind::Audio,
            channel: 1,
            track: 1,
            start: 0,
            length: 8 * PPQ,
            ..Default::default()
        });
        s.mixer.edit()[2].effects.push(EffectSlot { kind: EffectKind::Eq, ..Default::default() });
        s.mixer.edit()[2].effects.edit()[0].params[0] = 0.25;
        s.mixer.edit()[2].name = "Vox bus".to_string();
        s.playlist_tracks.resize(3, PlaylistTrack::default());
        s.playlist_tracks[0].name = "Drums".to_string();
        s.playlist_tracks[1].name = "Vox".to_string();
        let mut lane = Automation::default();
        lane.name = "Vox volume".to_string();
        lane.target = AutomationTarget { kind: AutomationTargetKind::MixerVolume, index: 2, slot: 0, param: 0 };
        lane.points.assign(vec![point(0, 0.8), point(8 * PPQ, 0.4)]);
        s.automations.push(lane);
        s.playlist_tracks[1].lanes.push(AutomationLane { automation: 0, height: 0 });
        let mut clip_auto = Automation::default();
        clip_auto.name = "Kick volume".to_string();
        clip_auto.target = AutomationTarget { kind: AutomationTargetKind::ChannelVolume, index: 0, slot: 0, param: 0 };
        clip_auto.points.assign(vec![point(0, 1.0), point(4 * PPQ, 0.5)]);
        s.automations.push(clip_auto);
        s.playlist.push(Clip {
            kind: ClipKind::Automation,
            automation: 1,
            track: 2,
            length: 4 * PPQ,
            ..Default::default()
        });
        s
    }

    fn kind_rank(c: &Clip) -> i32 {
        match c.kind {
            ClipKind::Pattern => 0,
            ClipKind::Audio => 1,
            ClipKind::Automation => 2,
        }
    }

    fn clips_of(s: &Song, track: i32) -> Vec<Clip> {
        let mut out: Vec<Clip> = s.playlist.as_slice().iter().filter(|c| c.track == track).cloned().collect();
        out.sort_by(|a, b| (a.start, kind_rank(a), a.pattern).cmp(&(b.start, kind_rank(b), b.pattern)));
        out
    }

    // tracks190pe_versions_switch_swaps_clips_lanes_and_chain_exactly
    #[test]
    fn switch_swaps_clips_lanes_and_chain() {
        let mut s = test_song();
        let before_lanes = s.playlist_tracks[1].lanes.clone();
        let vox_clips = clips_of(&s, 1);
        let drums_before = clips_of(&s, 0);
        let track2_before = clips_of(&s, 2);
        let original_instance = s.mixer.as_slice()[2].effects.as_slice()[0].instance.id;
        assert_eq!((count(&s, 1), chain_insert(&s, 1)), (0, 2));

        // A duplicate: the same content, its own copies, active at once.
        let v = add(&mut s, 1, Start::Duplicate, "Take B", "Take A");
        assert_eq!(v, 1);
        assert_eq!((count(&s, 1), active(&s, 1), name_of(&s, 1, 0)), (2, 1, "Take A".to_string()));
        assert_eq!(clips_of(&s, 1).len(), vox_clips.len());
        assert_eq!(s.playlist_tracks[1].lanes.len(), 1);
        assert_ne!(s.playlist_tracks[1].lanes[0].automation, 0); // (a copy of the curve)
        assert_eq!(s.automations.size(), 3);
        assert_eq!((s.mixer.as_slice()[2].effects.size(), s.mixer.as_slice()[2].effects.as_slice()[0].params[0]), (1, 0.25));
        // the copy is its own running instance, as freshChain makes it
        assert_ne!(s.mixer.as_slice()[2].effects.as_slice()[0].instance.id, original_instance);
        // the inactive version holds the lane the copy came from
        assert_eq!(lane_uses(&s, 0), 1);
        assert_eq!(lane_uses(&s, s.playlist_tracks[1].lanes[0].automation), 0);

        // Version B changes: its clip shorter, its EQ another setting, its lane gone.
        for c in s.playlist.edit() {
            if c.track == 1 && c.kind == ClipKind::Audio {
                c.length = 2 * PPQ;
            }
        }
        s.mixer.edit()[2].effects.edit()[0].params[0] = 0.75;
        s.playlist_tracks[1].lanes.clear();
        let b_clips = clips_of(&s, 1);

        // Back to A: exactly what was there.
        assert!(switch_to(&mut s, 1, 0));
        assert_eq!(clips_of(&s, 1), vox_clips);
        assert_eq!(s.playlist_tracks[1].lanes, before_lanes);
        assert_eq!(s.mixer.as_slice()[2].effects.as_slice()[0].params[0], 0.25);
        assert_eq!(clips_of(&s, 0), drums_before);
        assert_eq!(clips_of(&s, 2), track2_before);
        // And B again.
        assert!(switch_to(&mut s, 1, 1));
        assert_eq!(clips_of(&s, 1), b_clips);
        assert_eq!(s.mixer.as_slice()[2].effects.as_slice()[0].params[0], 0.75);
        assert!(s.playlist_tracks[1].lanes.is_empty());
        assert!(!switch_to(&mut s, 1, 1)); // (already active)

        // Removing the active one: A plays again, the track has no versions any more.
        let automations_with_b = s.automations.size();
        assert!(remove(&mut s, 1, 1));
        assert_eq!(count(&s, 1), 0);
        assert_eq!(clips_of(&s, 1), vox_clips);
        assert_eq!(s.mixer.as_slice()[2].effects.as_slice()[0].params[0], 0.25);
        assert!(s.automations.size() == automations_with_b || s.automations.size() + 1 == automations_with_b);
    }

    // tracks190pe_versions_follow_renumbering_and_promote (the model half; no rendering)
    #[test]
    fn versions_follow_renumbering_and_promote() {
        let mut s = test_song();
        assert_eq!(add(&mut s, 0, Start::Duplicate, "B", "A"), 1); // Drums: its pattern copied
        assert_eq!(s.patterns.len(), 2);
        assert_eq!(s.patterns[1].name, "Beat (B)");
        let stored = s.playlist_tracks[0].versions[0].clips.clone();
        assert_eq!((stored.len(), stored[0].pattern), (1, 0));

        // A track moved above it: the stored clips follow the track.
        super::super::noteedit::insert_track(&mut s, 0);
        assert_eq!(s.playlist_tracks[1].versions.len(), 2);
        assert_eq!(s.playlist_tracks[1].versions[0].clips[0].track, 1);

        // The pattern of version A removed: its stored clip goes with it, B's takes index 0.
        s.remove_pattern(0);
        assert!(s.playlist_tracks[1].versions[0].clips.is_empty());
        let vox = clips_of(&s, 1);
        assert_eq!((vox.len(), vox[0].pattern), (1, 0));

        // Promote: bars 2-3 of version A replace that part of the active one.
        let mut p = test_song();
        assert_eq!(add(&mut p, 1, Start::Empty, "Empty", "Full"), 1);
        assert!(clips_of(&p, 1).is_empty());
        let bar = 4 * PPQ;
        assert_eq!(promote(&mut p, 1, 0, bar / 2, bar + bar / 2), 1);
        let now = clips_of(&p, 1);
        assert_eq!(now.len(), 1);
        assert_eq!((now[0].start, now[0].length, now[0].offset), (bar / 2, bar, bar / 2));
        assert_eq!(promote(&mut p, 1, 1, 0, bar), -1); // (the active one)
        assert_eq!(promote(&mut p, 1, 0, bar, bar), -1); // (an empty range)
    }

    #[test]
    fn names_keep_active_only_and_arrangement_guard() {
        let mut s = test_song();
        assert!(!any(&s));
        assert_eq!(add(&mut s, 1, Start::Duplicate, "Take B", "Take A"), 1);
        assert!(any(&s));
        assert_eq!(free_name(&s, 1, "Take A"), "Take A 2");
        assert_eq!(free_name(&s, 1, "Other"), "Other");
        assert!(!rename(&mut s, 1, 0, "Take A")); // (unchanged)
        assert!(!rename(&mut s, 1, 0, ""));
        assert!(rename(&mut s, 1, 0, "Main"));
        assert_eq!(name_of(&s, 1, 0), "Main");
        assert_eq!(name_of(&s, 1, 9), "");
        assert_eq!(count(&s, -1), 0);
        assert_eq!(add(&mut s, -1, Start::Empty, "x", "y"), -1);
        assert_eq!(add(&mut s, 10000, Start::Empty, "x", "y"), -1);

        // keepActiveOnly: one version left out, its lane curve goes with it.
        let vox = clips_of(&s, 1);
        assert_eq!(keep_active_only(&mut s), 1);
        assert!(!any(&s));
        assert_eq!(count(&s, 1), 0);
        assert_eq!(clips_of(&s, 1), vox);
        assert_eq!(s.automations.size(), 2); // (the lane copy and the Kick volume clip)
        assert_eq!(s.playlist_tracks[1].lanes[0].automation, 1); // (renumbered after the removal)

        // Versions of another arrangement can't be switched or extended.
        let mut s2 = test_song();
        assert_eq!(add(&mut s2, 1, Start::Empty, "Empty", "Full"), 1);
        s2.playlist_tracks[1].version_arrangement = 7;
        assert!(!in_current_arrangement(&s2, 1));
        assert!(!switch_to(&mut s2, 1, 0));
        assert_eq!(add(&mut s2, 1, Start::Empty, "More", ""), -1);
        assert!(!remove(&mut s2, 1, 1)); // (removing the active one there moves nothing)

        // A track past the end grows the rows, as the C++ resize does.
        let mut s3 = test_song();
        assert_eq!(add(&mut s3, 5, Start::Empty, "V2", "V1"), 1);
        assert_eq!((count(&s3, 5), name_of(&s3, 5, 0)), (2, "V1".to_string()));

        // The Pattern-layout menu switch.
        assert!(!pattern_menus());
        set_pattern_menus(true);
        assert!(pattern_menus());
        set_pattern_menus(false);
    }
}

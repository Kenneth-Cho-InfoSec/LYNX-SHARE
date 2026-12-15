//! Hide tracks and Deactivate tracks (LYNX extras, round 190op). Port of `src/core/TrackStates.h`:
//! the `trackstates` namespace (Hide) and the `deactivate` namespace. JUCE-free; every edit runs
//! inside AudioEngine::editSong (one undo step).
//!
//! Hide (`PlaylistTrack::hidden`): a view state — a hidden track has no row until "Show hidden
//! tracks" is on; it still plays.
//!
//! Deactivate (`ChannelDef::deactivated`, `MixerTrack::deactivated`): the instrument / effects are
//! not loaded at all and the unit carries silence; the settings stay in the project, so Reactivate
//! brings the same sound back. A unit that plays only into a deactivated insert is deactivated
//! with it (`deactivate::effective`). The engine plays the projection `deactivate::project` makes;
//! the UI keeps the song itself.
//!
//! `units_of_track` uses the pure part of `detailchain::forTrack` (`core/DetailChain.h`), kept
//! local below as `for_track`.

use std::sync::atomic::{AtomicBool, Ordering};

use super::automation::{AutomationTarget, AutomationTargetKind};
use super::channel::{ChannelDef, InstrumentKind};
use super::clip::{Clip, ClipKind};
use super::links::PlaylistTrackMode;
use super::mixer::MixerTrack;
use super::playlist::PlaylistTrack;
use super::song::Song;

// Settings › LYNX extras "Hide and deactivate tracks": the Pattern layout's menus offer Hide track
// / Deactivate only while it is on; the Clip-launch and Simple layouts always do. A project that
// holds hidden tracks always offers "Show hidden tracks", whatever the switch.
static PATTERN_MENUS: AtomicBool = AtomicBool::new(false);

pub fn pattern_menus() -> bool {
    PATTERN_MENUS.load(Ordering::Relaxed)
}

pub fn set_pattern_menus(on: bool) {
    PATTERN_MENUS.store(on, Ordering::Relaxed);
}

// --- Hide -----------------------------------------------------------------------------------------

pub fn is_hidden(song: &Song, track: i32) -> bool {
    track >= 0 && (track as usize) < song.playlist_tracks.len() && song.playlist_tracks[track as usize].hidden
}

pub fn hidden_count(song: &Song) -> i32 {
    song.playlist_tracks.iter().filter(|t| t.hidden).count() as i32
}

// Hides or shows `tracks` (rows are added up to the highest one hidden). Returns how many changed.
pub fn set_hidden(song: &mut Song, tracks: &[i32], hidden: bool) -> i32 {
    let mut changed = 0;
    for &t in tracks {
        if t < 0 || t >= 10000 {
            continue;
        }
        if t as usize >= song.playlist_tracks.len() {
            if !hidden {
                continue;
            }
            song.playlist_tracks.resize(t as usize + 1, PlaylistTrack::default());
        }
        let row = &mut song.playlist_tracks[t as usize];
        if row.hidden != hidden {
            row.hidden = hidden;
            changed += 1;
        }
    }
    changed
}

// Every hidden track shown again. Returns how many changed.
pub fn show_all(song: &mut Song) -> i32 {
    let mut changed = 0;
    for t in &mut song.playlist_tracks {
        if t.hidden {
            t.hidden = false;
            changed += 1;
        }
    }
    changed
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

// The tracks that hold a clip in any arrangement or in the clip grid (by index; sized to cover them all).
pub fn tracks_with_clips(song: &Song) -> Vec<u8> {
    let mut used = vec![0u8; song.playlist_tracks.len()];
    for_each_clip_list_ref(song, |clips| {
        for c in clips {
            if c.track >= 0 && c.track < 10000 {
                let t = c.track as usize;
                if t >= used.len() {
                    used.resize(t + 1, 0);
                }
                used[t] = 1;
            }
        }
    });
    used
}

// "Hide unused tracks": the tracks above the last used one with no clip in any arrangement or the
// clip grid, no automation lanes, and no part in a group (a header, a member, a comp, a take
// lane). The empty rows below the last used track stay. Returns how many were hidden.
pub fn hide_unused(song: &mut Song) -> i32 {
    let used = tracks_with_clips(song);
    let mut last: i32 = -1;
    for t in 0..used.len() as i32 {
        if used[t as usize] != 0
            || ((t as usize) < song.playlist_tracks.len() && !song.playlist_tracks[t as usize].lanes.is_empty())
        {
            last = t;
        }
    }
    if last < 0 {
        return 0;
    }
    if (song.playlist_tracks.len() as i32) <= last {
        song.playlist_tracks.resize(last as usize + 1, PlaylistTrack::default());
    }
    let mut changed = 0;
    for t in 0..last as usize {
        let in_group = {
            let row = &song.playlist_tracks[t];
            row.grouped
                || row.comp_track
                || row.take_lane
                || song.playlist_tracks.get(t + 1).is_some_and(|next| next.grouped)
        };
        let row = &mut song.playlist_tracks[t];
        if row.hidden || in_group || used.get(t).copied().unwrap_or(0) != 0 || !row.lanes.is_empty() {
            continue;
        }
        row.hidden = true;
        changed += 1;
    }
    changed
}

// --- the track's chain (DetailChain.h `forTrack`, pure part) ---------------------------------------

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Chain {
    pub channel: i32, // the instrument shown first (-1: none)
    pub insert: i32,  // the mixer insert whose effects follow (-1: none; 0 = Master)
    pub channels: Vec<i32>, // every channel the track plays, ascending
    pub inserts: Vec<i32>,  // every insert those channels play through, ascending
    pub from_track_mode: bool, // decided by the track's own mode, not by its clips
}

impl Chain {
    pub fn empty(&self) -> bool {
        self.channel < 0 && self.insert < 0
    }
}

// The channels a clip plays: an audio clip its channel, a pattern clip each channel with notes in
// the pattern, each channel once per clip.
fn channels_of_clip(song: &Song, clip: &Clip, out: &mut Vec<i32>) {
    if clip.kind == ClipKind::Audio {
        if clip.channel >= 0 && (clip.channel as usize) < song.channels.size() {
            out.push(clip.channel);
        }
        return;
    }
    if clip.kind != ClipKind::Pattern || clip.pattern < 0 || (clip.pattern as usize) >= song.patterns.len() {
        return;
    }
    let first = out.len();
    let mut last = -1; // (a pattern's notes come in runs of one channel)
    for n in song.patterns[clip.pattern as usize].notes.as_slice() {
        if n.channel != last && n.channel >= 0 && (n.channel as usize) < song.channels.size() {
            last = n.channel;
            if !out[first..].contains(&n.channel) {
                out.push(n.channel);
            }
        }
    }
}

fn insert_of_channel(song: &Song, channel: i32) -> i32 {
    if channel < 0 || (channel as usize) >= song.channels.size() {
        return -1;
    }
    let t = song.channels.as_slice()[channel as usize].mixer_track;
    if t >= 0 && (t as usize) < song.mixer.size() {
        t
    } else {
        -1
    }
}

// The chain of Playlist track `track`: 1. an instrument track shows its channel, then the insert
// it plays through (else the track's linked insert); 2. an audio track shows its linked insert;
// 3. otherwise the clips decide (one channel = that channel and its insert; several channels on
// one insert = that insert alone; several inserts = nothing chosen).
pub fn for_track(song: &Song, track: i32) -> Chain {
    let mut c = Chain { channel: -1, insert: -1, ..Default::default() };
    if track < 0 {
        return c;
    }
    let valid_insert = |t: i32| if t >= 0 && (t as usize) < song.mixer.size() { t } else { -1 };
    if let Some(pt) = song.playlist_tracks.get(track as usize) {
        if pt.mode == PlaylistTrackMode::Instrument && pt.channel >= 0 && (pt.channel as usize) < song.channels.size() {
            c.channel = pt.channel;
            c.insert = insert_of_channel(song, pt.channel);
            if c.insert < 0 {
                c.insert = valid_insert(pt.mixer_track);
            }
            c.from_track_mode = true;
        } else if pt.mode == PlaylistTrackMode::Audio && valid_insert(pt.mixer_track) >= 0 {
            c.insert = pt.mixer_track;
            c.from_track_mode = true;
        }
    }
    let mut scan = |clips: &[Clip]| {
        for clip in clips {
            if clip.track == track && clip.length > 0 {
                channels_of_clip(song, clip, &mut c.channels);
            }
        }
    };
    scan(song.playlist.as_slice());
    if let Some(grid) = &song.clip_grid {
        scan(&grid.clips);
    }
    c.channels.sort();
    c.channels.dedup();
    for ch in c.channels.clone() {
        let t = insert_of_channel(song, ch);
        if t >= 0 {
            c.inserts.push(t);
        }
    }
    c.inserts.sort();
    c.inserts.dedup();
    if c.from_track_mode {
        return c;
    }
    if c.channels.len() == 1 {
        c.channel = c.channels[0];
        c.insert = insert_of_channel(song, c.channel);
    } else if c.inserts.len() == 1 {
        c.insert = c.inserts[0];
    }
    c
}

// --- Deactivate ------------------------------------------------------------------------------------

pub mod deactivate {
    use super::*;

    // Which units are deactivated, the ones switched off by hand and the ones that play only
    // into a deactivated insert.
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct Effective {
        pub channels: Vec<u8>,
        pub inserts: Vec<u8>,
        pub any: bool,
    }

    impl Effective {
        pub fn channel(&self, c: i32) -> bool {
            c >= 0 && (c as usize) < self.channels.len() && self.channels[c as usize] != 0
        }
        pub fn insert(&self, t: i32) -> bool {
            t >= 0 && (t as usize) < self.inserts.len() && self.inserts[t as usize] != 0
        }
    }

    // The quick answer for almost every project: nothing switched off by hand.
    pub fn any_marked(song: &Song) -> bool {
        song.channels.as_slice().iter().any(|c| c.deactivated)
            || song.mixer.as_slice().iter().any(|t| t.deactivated)
    }

    pub fn effective(song: &Song) -> Effective {
        let mut e = Effective::default();
        if !any_marked(song) {
            return e;
        }
        let tracks = song.mixer.size();
        e.inserts = vec![0; tracks];
        e.channels = vec![0; song.channels.size()];
        for t in 1..tracks {
            e.inserts[t] = if song.mixer.as_slice()[t].deactivated { 1 } else { 0 };
        }
        // An insert whose every route leads into deactivated inserts (no route to the Master) is
        // silent: deactivated too; repeated until nothing changes (chains of inserts).
        let mut changed = true;
        while changed {
            changed = false;
            for t in 1..tracks {
                let m = &song.mixer.as_slice()[t];
                if e.inserts[t] != 0 || m.to_master || m.sends.is_empty() || m.current {
                    continue;
                }
                let all_off = m.sends.iter().all(|s| {
                    s.target > 0 && (s.target as usize) < tracks && e.inserts[s.target as usize] != 0
                });
                if all_off {
                    e.inserts[t] = 1;
                    changed = true;
                }
            }
        }
        for c in 0..song.channels.size() {
            let ch = &song.channels.as_slice()[c];
            e.channels[c] = if ch.deactivated
                || (ch.mixer_track > 0
                    && (ch.mixer_track as usize) < tracks
                    && e.inserts[ch.mixer_track as usize] != 0)
            {
                1
            } else {
                0
            };
        }
        e.any = e.inserts.iter().any(|v| *v != 0) || e.channels.iter().any(|v| *v != 0);
        e
    }

    // What a deactivated channel becomes for the engine: a muted, empty audio clip channel on the
    // same insert; its place, name, colour and id stay so every index and link still holds.
    pub fn silent_channel(c: &ChannelDef) -> ChannelDef {
        ChannelDef {
            name: c.name.clone(),
            instrument: InstrumentKind::AudioClip,
            mixer_track: c.mixer_track,
            colour: c.colour,
            group: c.group,
            uid: c.uid,
            muted: true,
            deactivated: true,
            ..Default::default()
        }
    }

    // The song the engine plays: deactivated channels are silent placeholders, deactivated inserts
    // have no effects and are muted.
    pub fn project_units(channels: &mut [ChannelDef], mixer: &mut [MixerTrack], e: &Effective) {
        if !e.any {
            return;
        }
        for (c, ch) in channels.iter_mut().enumerate() {
            if e.channel(c as i32) {
                *ch = silent_channel(ch);
            }
        }
        for (t, m) in mixer.iter_mut().enumerate().skip(1) {
            if e.insert(t as i32) {
                m.effects.assign(Vec::new());
                m.muted = true;
                m.solo = false;
                m.stand_ins.clear();
                m.deactivated = true;
            }
        }
    }

    pub fn project(song: &mut Song, e: &Effective) {
        if !e.any {
            return;
        }
        project_units(song.channels.edit(), song.mixer.edit(), e);
        song.for_each_target(|target: &mut AutomationTarget| {
            let gone = match target.kind {
                AutomationTargetKind::ChannelParam => e.channel(target.index),
                AutomationTargetKind::EffectParam | AutomationTargetKind::EffectMix => e.insert(target.index),
                _ => false,
            };
            if gone {
                *target = AutomationTarget::default();
            }
        });
    }

    pub fn projected(song: &Song) -> Song {
        let mut s = song.clone();
        project(&mut s, &effective(song));
        s
    }

    // Sets the flag on channels / inserts. Returns how many changed.
    pub fn set_channels(song: &mut Song, channels: &[i32], off: bool) -> i32 {
        let mut changed = 0;
        for &c in channels {
            if c >= 0 && (c as usize) < song.channels.size() {
                let ch = &mut song.channels.edit()[c as usize];
                if ch.deactivated != off {
                    ch.deactivated = off;
                    changed += 1;
                }
            }
        }
        changed
    }

    pub fn set_inserts(song: &mut Song, inserts: &[i32], off: bool) -> i32 {
        let mut changed = 0;
        for &t in inserts {
            if t > 0 && (t as usize) < song.mixer.size() {
                let m = &mut song.mixer.edit()[t as usize];
                if !m.current && m.deactivated != off {
                    m.deactivated = off;
                    changed += 1;
                }
            }
        }
        changed
    }

    // A Playlist / clip grid track's units: the channels it plays (detailchain::forTrack) and its
    // insert when nothing else plays into that insert (a shared insert stays on).
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct TrackUnits {
        pub channels: Vec<i32>,
        pub inserts: Vec<i32>,
    }

    impl TrackUnits {
        pub fn empty(&self) -> bool {
            self.channels.is_empty() && self.inserts.is_empty()
        }
    }

    pub fn units_of_track(song: &Song, track: i32) -> TrackUnits {
        let mut u = TrackUnits::default();
        let chain = super::for_track(song, track);
        u.channels = chain.channels;
        if chain.channel >= 0 && !u.channels.contains(&chain.channel) {
            u.channels.push(chain.channel);
        }
        u.channels.sort();
        let insert = chain.insert;
        if insert > 0 && (insert as usize) < song.mixer.size() && !song.mixer.as_slice()[insert as usize].current {
            let own = song.channels.as_slice().iter().enumerate().all(|(i, c)| {
                c.mixer_track != insert || u.channels.binary_search(&(i as i32)).is_ok()
            });
            if own {
                u.inserts.push(insert);
            }
        }
        u
    }

    // The track counts as deactivated when its own insert is, or every channel it plays is.
    pub fn track_deactivated(song: &Song, u: &TrackUnits) -> bool {
        for &t in &u.inserts {
            if t > 0 && (t as usize) < song.mixer.size() && song.mixer.as_slice()[t as usize].deactivated {
                return true;
            }
        }
        !u.channels.is_empty()
            && u.channels.iter().all(|&c| {
                c >= 0 && (c as usize) < song.channels.size() && song.channels.as_slice()[c as usize].deactivated
            })
    }
}

// (a track's units are what Hide's neighbour items act on: the same names in this namespace)
pub use deactivate::{track_deactivated, units_of_track, TrackUnits};

#[cfg(test)]
mod tests {
    use super::deactivate;
    use super::*;
    use crate::cowvector::CowVector;
    use crate::song::automation::{Automation, AutomationTarget};
    use crate::song::clip::Clip;
    use crate::song::links::AutomationLane;
    use crate::song::meter::PPQ;
    use crate::song::mixer::EffectKind;
    use crate::song::mixer::EffectSlot;
    use crate::song::note::Note;
    use crate::song::pattern::Pattern;
    use crate::song::project::ClipGrid;
    use crate::song::values::MixerSend;

    fn clip_on(track: i32, start: i64) -> Clip {
        Clip { pattern: 0, track, start, length: 4 * PPQ, ..Default::default() }
    }

    // Lead on insert 1, Bass on insert 2, Pad on insert 3; insert 4 sends only into insert 3.
    fn mix_song() -> Song {
        let mut s = Song::default();
        s.mixer = CowVector::from_vec(Song::default_mixer(6));
        for (i, name) in ["Lead", "Bass", "Pad"].iter().enumerate() {
            let mut d = ChannelDef::default();
            d.name = name.to_string();
            d.mixer_track = i as i32 + 1;
            s.channels.push(d);
        }
        s.mixer.edit()[4].to_master = false;
        s.mixer.edit()[4].sends.push(MixerSend { target: 3, level: 1.0, pre: false });
        s.patterns.resize(1, Pattern::default());
        s
    }

    // trackstates190op_hide_and_hide_unused
    #[test]
    fn hide_and_hide_unused() {
        let mut s = Song::default();
        s.patterns.resize(1, Pattern::default());
        assert_eq!((hidden_count(&s), is_hidden(&s, 3), is_hidden(&s, -1)), (0, false, false));
        assert_eq!(set_hidden(&mut s, &[3, 5], true), 2);
        assert_eq!((hidden_count(&s), is_hidden(&s, 5), s.playlist_tracks.len()), (2, true, 6));
        assert_eq!(set_hidden(&mut s, &[3], true), 0); // (already hidden)
        assert_eq!(set_hidden(&mut s, &[40], false), 0); // (showing adds no rows)
        assert_eq!(s.playlist_tracks.len(), 6);
        assert_eq!(show_all(&mut s), 2);
        assert_eq!(hidden_count(&s), 0);

        // Clips on 0 and 4, a grid clip on 9; a group: header 2, member 3; lanes on 6.
        s.playlist.push(clip_on(0, 0));
        s.playlist.push(clip_on(4, 0));
        s.clip_grid = Some(ClipGrid::default());
        s.clip_grid.as_mut().unwrap().clips.push(clip_on(9, 0));
        s.playlist_tracks.resize(10, PlaylistTrack::default());
        s.playlist_tracks[3].grouped = true;
        s.playlist_tracks[6].lanes.push(AutomationLane { automation: 0, height: 0 });
        assert_eq!(hide_unused(&mut s), 4); // 1, 5, 7, 8
        for t in 0..12 {
            assert_eq!(is_hidden(&s, t), t == 1 || t == 5 || t == 7 || t == 8, "track {t}");
        }
        assert_eq!(hide_unused(&mut s), 0);

        // A clip in another arrangement counts as used.
        let mut a = Song::default();
        a.patterns.resize(1, Pattern::default());
        a.playlist.push(clip_on(3, 0));
        a.add_arrangement("Second", false);
        a.playlist.push(clip_on(0, 0));
        assert_eq!(hide_unused(&mut a), 2); // 1, 2 (3 holds a clip in the first arrangement)
        assert!(!is_hidden(&a, 0) && is_hidden(&a, 1) && is_hidden(&a, 2) && !is_hidden(&a, 3));

        assert!(!pattern_menus());
        set_pattern_menus(true);
        assert!(pattern_menus());
        set_pattern_menus(false);
    }

    // trackstates190op_effective_units
    #[test]
    fn effective_units() {
        let mut s = mix_song();
        assert!(!deactivate::any_marked(&s) && !deactivate::effective(&s).any);
        assert_eq!(deactivate::set_channels(&mut s, &[1], true), 1);
        let e = deactivate::effective(&s);
        assert!(e.any && e.channel(1) && !e.channel(0) && !e.channel(2) && !e.insert(2));
        assert_eq!(deactivate::set_inserts(&mut s, &[3, 0], true), 1); // (the Master never)
        let e = deactivate::effective(&s);
        assert!(e.insert(3) && e.insert(4) && e.channel(2) && !e.insert(0) && !e.insert(1));
        // Insert 4 also routed to the Master: it plays on.
        s.mixer.edit()[4].to_master = true;
        assert!(!deactivate::effective(&s).insert(4));
        // Reactivated: nothing.
        deactivate::set_channels(&mut s, &[1], false);
        deactivate::set_inserts(&mut s, &[3], false);
        assert!(!deactivate::effective(&s).any);
    }

    // trackstates190op_projection
    #[test]
    fn projection() {
        let mut s = mix_song();
        s.channels.edit()[0].instrument = InstrumentKind::Plugin;
        s.channels.edit()[0].plugin.id = "vst3:Some Synth".to_string();
        *s.channels.edit()[0].plugin.state.edit() = "AQID".to_string();
        s.channels.edit()[0].uid = 77;
        s.mixer.edit()[2].effects.push(EffectSlot { kind: EffectKind::Plugin, ..Default::default() });
        s.mixer.edit()[2].effects.edit()[0].plugin.id = "vst3:Some Verb".to_string();
        s.mixer.edit()[1].effects.push(EffectSlot::default());
        let auto = |kind, index, slot, param| {
            let mut a = Automation::default();
            a.target = AutomationTarget { kind, index, slot, param };
            a
        };
        let lead_volume = auto(AutomationTargetKind::ChannelVolume, 0, 0, 0);
        let other_fx = auto(AutomationTargetKind::EffectParam, 1, 0, 1);
        s.automations.assign(vec![
            auto(AutomationTargetKind::ChannelParam, 0, 0, 5),
            auto(AutomationTargetKind::EffectParam, 2, 0, 1),
            lead_volume.clone(),
            other_fx.clone(),
        ]);
        s.channels.edit()[0].deactivated = true;
        s.mixer.edit()[2].deactivated = true;
        let before_channels = s.channels.as_slice().to_vec();
        let before_mixer = s.mixer.as_slice().to_vec();
        let p = deactivate::projected(&s);
        // The song itself is not touched.
        assert_eq!(s.channels.as_slice(), before_channels.as_slice());
        assert_eq!(s.mixer.as_slice(), before_mixer.as_slice());
        assert_eq!((p.channels.size(), p.mixer.size()), (s.channels.size(), s.mixer.size()));
        let ch0 = &p.channels.as_slice()[0];
        assert_eq!(ch0.instrument, InstrumentKind::AudioClip);
        assert!(ch0.plugin.id.is_empty() && ch0.muted && ch0.deactivated);
        assert_eq!((ch0.mixer_track, ch0.name.as_str(), ch0.uid), (1, "Lead", 77));
        // Bass plays only into insert 2: a silent placeholder too.
        let ch1 = &p.channels.as_slice()[1];
        assert_eq!(ch1.instrument, InstrumentKind::AudioClip);
        assert!(ch1.muted);
        assert_eq!(p.channels.as_slice()[2], s.channels.as_slice()[2]);
        assert!(p.mixer.as_slice()[2].effects.is_empty() && p.mixer.as_slice()[2].muted);
        assert_eq!(p.mixer.as_slice()[1].effects.size(), 1);
        assert!(!p.mixer.as_slice()[1].muted);
        assert_eq!(p.automations.as_slice()[0].target.kind, AutomationTargetKind::None);
        assert_eq!(p.automations.as_slice()[1].target.kind, AutomationTargetKind::None);
        assert_eq!(p.automations.as_slice()[2].target, lead_volume.target);
        assert_eq!(p.automations.as_slice()[3].target, other_fx.target);
        // The saved state stays for Reactivate.
        assert_eq!(s.channels.as_slice()[0].plugin.state.str(), "AQID");
        // A project without any: the same song.
        let plain = mix_song();
        let same = deactivate::projected(&plain);
        assert_eq!(same.channels.as_slice(), plain.channels.as_slice());
        assert_eq!(same.mixer.as_slice(), plain.mixer.as_slice());
    }

    // trackstates190op_track_units
    #[test]
    fn track_units() {
        let mut s = mix_song();
        s.patterns[0].notes.push(Note { channel: 1, ..Default::default() });
        s.playlist.push(clip_on(2, 0));
        let u = units_of_track(&s, 2);
        assert_eq!((u.channels.clone(), u.inserts.clone()), (vec![1], vec![2]));
        assert!(!track_deactivated(&s, &u));
        s.channels.edit()[1].deactivated = true;
        assert!(track_deactivated(&s, &u));
        s.channels.edit()[1].deactivated = false;
        s.mixer.edit()[2].deactivated = true;
        assert!(track_deactivated(&s, &u));
        // Lead shares insert 2 now: the insert is not the track's own.
        s.mixer.edit()[2].deactivated = false;
        s.channels.edit()[0].mixer_track = 2;
        let u = units_of_track(&s, 2);
        assert_eq!(u.channels, vec![1]);
        assert!(u.inserts.is_empty());
        assert!(units_of_track(&s, 7).empty());
    }
}

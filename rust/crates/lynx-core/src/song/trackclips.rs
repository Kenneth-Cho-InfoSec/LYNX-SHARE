//! Track clips: instrument tracks whose clips own their notes. Port of `src/core/TrackClips.{h,cpp}`.

use std::sync::atomic::{AtomicBool, Ordering};

use super::channel::{ChannelDef, InstrumentKind, CHANNEL_PITCH_PARAM};
use super::clip::{Clip, ClipKind};
use super::links::PlaylistTrackMode;
use super::pattern::{ChannelLoop, Pattern};
use super::project::PatternBlock;
use super::song::Song;
use crate::layoutstyle;

pub const FL_PATTERN_LIMIT: i32 = 999;

static SHOWN_IN_SELECTOR: AtomicBool = AtomicBool::new(false);

pub fn shown_in_selector() -> bool {
    SHOWN_IN_SELECTOR.load(Ordering::Relaxed)
}
pub fn set_shown_in_selector(on: bool) {
    SHOWN_IN_SELECTOR.store(on, Ordering::Relaxed);
}

fn track_of(song: &Song, track: i32) -> Option<&super::playlist::PlaylistTrack> {
    if track >= 0 { song.playlist_tracks.get(track as usize) } else { None }
}

fn name_taken(song: &Song, name: &str) -> bool {
    song.patterns.iter().any(|p| p.name == name)
}

fn copy_for(song: &Song, mut p: Pattern, track: i32) -> Pattern {
    p.track_clip = true;
    p.uid = 0;
    if track >= 0 {
        p.name = new_clip_name(song, track);
    }
    p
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

pub fn default_on() -> bool {
    layoutstyle::current() != layoutstyle::Style::Pattern || trackonly::enabled()
}

pub fn owns(song: &Song, track: i32) -> bool {
    track_of(song, track).map(|t| t.own_clips && t.mode == PlaylistTrackMode::Instrument).unwrap_or(false)
}

pub fn pencil_makes_new_clip(song: &Song, track: i32) -> bool {
    if owns(song, track) {
        return true;
    }
    match track_of(song, track) {
        Some(t) => {
            t.mode == PlaylistTrackMode::Instrument
                && t.channel >= 0
                && (t.channel as usize) < song.channels.size()
                && (trackonly::active() || layoutstyle::current() == layoutstyle::Style::Simple)
        }
        None => false,
    }
}

pub fn is_track_clip(song: &Song, pattern: i32) -> bool {
    pattern >= 0 && (pattern as usize) < song.patterns.len() && song.patterns[pattern as usize].track_clip
}

pub fn count(song: &Song) -> i32 {
    song.patterns.iter().filter(|p| p.track_clip).count() as i32
}

pub fn listed_in_selector(song: &Song, pattern: i32) -> bool {
    pattern >= 0
        && (pattern as usize) < song.patterns.len()
        && (!song.patterns[pattern as usize].track_clip || shown_in_selector())
}

pub fn step_listed(song: &Song, delta: i32) -> i32 {
    let n = song.patterns.len() as i32;
    if n == 0 {
        return 0;
    }
    let from = song.current_pattern.clamp(0, n - 1);
    if delta == 0 {
        return from;
    }
    let mut at = from;
    let dir = if delta > 0 { 1 } else { -1 };
    for _ in 0..delta.abs() {
        let mut next = at + dir;
        while next >= 0 && next < n && !listed_in_selector(song, next) {
            next += dir;
        }
        if next < 0 || next >= n {
            break;
        }
        at = next;
    }
    at
}

pub fn track_label(song: &Song, track: i32) -> String {
    if let Some(t) = track_of(song, track) {
        if !t.name.is_empty() {
            return t.name.clone();
        }
        if t.mode == PlaylistTrackMode::Instrument
            && t.channel >= 0
            && (t.channel as usize) < song.channels.size()
            && !song.channels[t.channel as usize].name.is_empty()
        {
            return song.channels[t.channel as usize].name.clone();
        }
    }
    format!("Track {}", track + 1)
}

pub fn new_clip_name(song: &Song, track: i32) -> String {
    let base = format!("{} \u{b7} clip ", track_label(song, track));
    let mut n = 1;
    loop {
        let name = format!("{base}{n}");
        if !name_taken(song, &name) {
            return name;
        }
        n += 1;
    }
}

pub fn track_colour(song: &Song, track: i32) -> u32 {
    if let Some(t) = track_of(song, track) {
        if t.colour != 0 {
            return t.colour;
        }
        if t.channel >= 0 && (t.channel as usize) < song.channels.size() {
            return song.channels[t.channel as usize].colour;
        }
    }
    0
}

pub fn new_clip(song: &mut Song, track: i32, length: i64) -> i32 {
    let p = Pattern {
        name: new_clip_name(song, track),
        colour: track_colour(song, track),
        length_ticks: length.max(1),
        draft_length: true,
        track_clip: true,
        ..Default::default()
    };
    song.patterns.push(p);
    song.patterns.len() as i32 - 1
}

pub fn clone(song: &mut Song, pattern: i32, track: i32) -> i32 {
    if pattern < 0 || pattern as usize >= song.patterns.len() {
        return -1;
    }
    let copy = copy_for(song, song.patterns[pattern as usize].clone(), track);
    song.patterns.push(copy);
    song.patterns.len() as i32 - 1
}

pub fn make_copies_unique_in_playlist(song: &mut Song, clips: &[i32]) -> i32 {
    let mut made: std::collections::BTreeMap<i32, i32> = Default::default();
    for &i in clips {
        if i < 0 || i as usize >= song.playlist.size() {
            continue;
        }
        let c = song.playlist[i as usize].clone();
        if c.kind != ClipKind::Pattern || !is_track_clip(song, c.pattern) {
            continue;
        }
        let copy = *made.entry(c.pattern).or_insert_with(|| clone(song, c.pattern, c.track));
        song.playlist.edit()[i as usize].pattern = copy;
    }
    made.len() as i32
}

pub fn make_copies_unique(song: &mut Song, clips: &mut [Clip]) -> i32 {
    let mut made: std::collections::BTreeMap<i32, i32> = Default::default();
    for c in clips.iter_mut() {
        if c.kind != ClipKind::Pattern || !is_track_clip(song, c.pattern) {
            continue;
        }
        let copy = *made.entry(c.pattern).or_insert_with(|| clone(song, c.pattern, c.track));
        c.pattern = copy;
    }
    made.len() as i32
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Carried {
    pub patterns: Vec<(i32, Pattern)>,
}

impl Carried {
    pub fn empty(&self) -> bool {
        self.patterns.is_empty()
    }
}

pub fn carry(song: &Song, clips: &[Clip]) -> Carried {
    let mut out = Carried::default();
    for c in clips {
        if c.kind == ClipKind::Pattern
            && is_track_clip(song, c.pattern)
            && !out.patterns.iter().any(|(i, _)| *i == c.pattern)
        {
            out.patterns.push((c.pattern, song.patterns[c.pattern as usize].clone()));
        }
    }
    out
}

pub fn materialize(song: &mut Song, clips: &mut [Clip], carried: &Carried) {
    if carried.empty() {
        return;
    }
    let mut made: std::collections::BTreeMap<i32, i32> = Default::default();
    for c in clips.iter_mut() {
        if c.kind != ClipKind::Pattern {
            continue;
        }
        let Some((_, source)) = carried.patterns.iter().find(|(i, _)| *i == c.pattern) else {
            continue;
        };
        let copy = *made.entry(c.pattern).or_insert_with(|| {
            let p = copy_for(song, source.clone(), c.track);
            song.patterns.push(p);
            song.patterns.len() as i32 - 1
        });
        c.pattern = copy;
    }
}

pub fn uses(song: &Song) -> Vec<i32> {
    let mut n = vec![0; song.patterns.len()];
    let mut add = |p: i32| {
        if p >= 0 && (p as usize) < n.len() {
            n[p as usize] += 1;
        }
    };
    for_each_clip_list_ref(song, |clips| {
        for c in clips {
            if c.kind == ClipKind::Pattern {
                add(c.pattern);
            }
        }
    });
    for b in &song.blocks {
        add(b.pattern);
    }
    for a in &song.arrangements {
        for b in &a.blocks {
            add(b.pattern);
        }
    }
    for c in song.channels.iter() {
        add(c.loop_starter_pattern);
    }
    n
}

pub fn collect(song: &mut Song, removed: Option<&mut Vec<i32>>) -> i32 {
    if !song.patterns.iter().any(|p| p.track_clip) {
        return 0;
    }
    let n = uses(song);
    let mut doomed = Vec::new();
    for p in 0..song.patterns.len() {
        if song.patterns[p].track_clip && n[p] == 0 {
            doomed.push(p as i32);
        }
    }
    for &p in doomed.iter().rev() {
        song.remove_pattern(p);
    }
    if let Some(removed) = removed {
        *removed = doomed.clone();
    }
    doomed.len() as i32
}

pub fn owner_track(song: &Song, pattern: i32) -> i32 {
    let mut owner = -1;
    for_each_clip_list_ref(song, |clips| {
        if owner >= 0 {
            return;
        }
        for c in clips {
            if c.kind == ClipKind::Pattern && c.pattern == pattern {
                owner = c.track;
                return;
            }
        }
    });
    owner
}

pub fn owner_tracks(song: &Song) -> Vec<i32> {
    let mut owner = vec![-1; song.patterns.len()];
    for_each_clip_list_ref(song, |clips| {
        for c in clips {
            if c.kind == ClipKind::Pattern && c.pattern >= 0 && (c.pattern as usize) < owner.len() && owner[c.pattern as usize] < 0 {
                owner[c.pattern as usize] = c.track;
            }
        }
    });
    owner
}

pub fn adopt(song: &mut Song, track: i32) -> i32 {
    let Some(t) = track_of(song, track) else {
        return 0;
    };
    let channel = if t.mode == PlaylistTrackMode::Instrument { t.channel } else { -1 };
    let mut where_ = vec![0u8; song.patterns.len()];
    for_each_clip_list_ref(song, |clips| {
        for c in clips {
            if c.kind == ClipKind::Pattern && c.pattern >= 0 && (c.pattern as usize) < where_.len() {
                let w = &mut where_[c.pattern as usize];
                *w = if c.track == track && *w != 2 { 1 } else { 2 };
            }
        }
    });
    let mut elsewhere = |p: i32| {
        if p >= 0 && (p as usize) < where_.len() {
            where_[p as usize] = 2;
        }
    };
    for b in &song.blocks {
        elsewhere(b.pattern);
    }
    for a in &song.arrangements {
        for b in &a.blocks {
            elsewhere(b.pattern);
        }
    }
    for c in song.channels.iter() {
        elsewhere(c.loop_starter_pattern);
    }
    let mut made = 0;
    for p in 0..song.patterns.len() {
        let pattern = &mut song.patterns[p];
        if where_[p] != 1 || pattern.track_clip {
            continue;
        }
        if channel >= 0 && !pattern.notes.iter().all(|n| n.channel == channel) {
            continue;
        }
        pattern.track_clip = true;
        made += 1;
    }
    made
}

pub fn release(song: &mut Song, track: i32) -> i32 {
    let mut freed = 0;
    let mut mine = vec![false; song.patterns.len()];
    for_each_clip_list_ref(song, |clips| {
        for c in clips {
            if c.kind == ClipKind::Pattern && c.track == track && c.pattern >= 0 && (c.pattern as usize) < mine.len() {
                mine[c.pattern as usize] = true;
            }
        }
    });
    for (p, &is_mine) in mine.iter().enumerate() {
        if is_mine && song.patterns[p].track_clip {
            song.patterns[p].track_clip = false;
            freed += 1;
        }
    }
    freed
}

pub fn set_own_clips(song: &mut Song, track: i32, on: bool) {
    if !(0..500).contains(&track) {
        return;
    }
    if song.playlist_tracks.len() <= track as usize {
        song.playlist_tracks.resize(track as usize + 1, Default::default());
    }
    song.playlist_tracks[track as usize].own_clips = on;
    if on {
        adopt(song, track);
    } else {
        release(song, track);
    }
}

pub fn same_content(a: &Pattern, b: &Pattern) -> bool {
    a.notes.as_slice() == b.notes.as_slice()
        && a.set_length() == b.set_length()
        && a.events == b.events
        && a.loop_on == b.loop_on
        && a.loop_mode == b.loop_mode
        && a.channel_loops == b.channel_loops
        && a.markers == b.markers
        && a.loop_starter_genre == b.loop_starter_genre
        && a.auto_notes.as_slice() == b.auto_notes.as_slice()
}

pub fn merge_identical(song: &mut Song) -> i32 {
    let n = song.patterns.len();
    let mut target: Vec<i32> = (0..n as i32).collect();
    let mut duplicates = Vec::new();
    for a in 0..n {
        if !song.patterns[a].track_clip || target[a] != a as i32 {
            continue;
        }
        for b in a + 1..n {
            if song.patterns[b].track_clip && target[b] == b as i32 && same_content(&song.patterns[a], &song.patterns[b]) {
                target[b] = a as i32;
                duplicates.push(b as i32);
            }
        }
    }
    if duplicates.is_empty() {
        return 0;
    }
    song.for_each_clip_list(|clips| {
        for c in clips {
            if c.kind == ClipKind::Pattern && c.pattern >= 0 && (c.pattern as usize) < n {
                c.pattern = target[c.pattern as usize];
            }
        }
    });
    song.for_each_block_list(|blocks| {
        for b in blocks {
            if b.pattern >= 0 && (b.pattern as usize) < n {
                b.pattern = target[b.pattern as usize];
            }
        }
    });
    for c in song.channels.edit() {
        if c.loop_starter_pattern >= 0 && (c.loop_starter_pattern as usize) < n {
            c.loop_starter_pattern = target[c.loop_starter_pattern as usize];
        }
    }
    if song.current_pattern >= 0 && (song.current_pattern as usize) < n {
        song.current_pattern = target[song.current_pattern as usize];
    }
    duplicates.sort();
    for &p in duplicates.iter().rev() {
        song.remove_pattern(p);
    }
    duplicates.len() as i32
}

pub fn bus_sources(song: &Song, track: i32) -> i32 {
    let Some(t) = track_of(song, track) else {
        return 0;
    };
    if t.mode != PlaylistTrackMode::Audio || t.mixer_track <= 0 || t.mixer_track as usize >= song.mixer.size() {
        return 0;
    }
    let insert = t.mixer_track;
    (1..song.mixer.size() as i32).filter(|&m| m != insert && song.routes(m, insert)).count() as i32
}

pub fn is_bus_track(song: &Song, track: i32) -> bool {
    bus_sources(song, track) > 0
}

// ---- Track-only mode --------------------------------------------------------------
// Its two app flags are here; the full module (TrackOnly.h) is a later port.

pub mod trackonly {
    use super::*;
    use crate::song::playlistops::trackmodes;

    static ENABLED: AtomicBool = AtomicBool::new(false);
    static ACTIVE: AtomicBool = AtomicBool::new(false);

    pub fn enabled() -> bool {
        ENABLED.load(Ordering::Relaxed)
    }
    pub fn set_enabled(on: bool) {
        ENABLED.store(on, Ordering::Relaxed);
    }
    pub fn active() -> bool {
        ACTIVE.load(Ordering::Relaxed)
    }
    pub fn set_active(on: bool) {
        ACTIVE.store(on, Ordering::Relaxed);
    }

    pub fn follow_tracks(song: &mut Song, moved: &[i32]) -> i32 {
        let only_channel = |song: &Song, pattern: i32| -> i32 {
            let notes = &song.patterns[pattern as usize].notes;
            let Some(first) = notes.as_slice().first() else {
                return -1;
            };
            let channel = first.channel;
            if notes.iter().all(|n| n.channel == channel) { channel } else { -1 }
        };
        let mut groups: std::collections::BTreeMap<(i32, i32), Vec<i32>> = Default::default();
        for &i in moved {
            if i < 0 || i as usize >= song.playlist.size() {
                continue;
            }
            let c = &song.playlist[i as usize];
            if c.kind != ClipKind::Pattern
                || c.pattern < 0
                || (c.pattern as usize) >= song.patterns.len()
                || c.track < 0
                || (c.track as usize) >= song.playlist_tracks.len()
            {
                continue;
            }
            let track = &song.playlist_tracks[c.track as usize];
            if track.mode != PlaylistTrackMode::Instrument || !trackmodes::can_be_instrument_track(song, track.channel) {
                continue;
            }
            let from = only_channel(song, c.pattern);
            if from >= 0 && from != track.channel {
                groups.entry((c.pattern, track.channel)).or_default().push(i);
            }
        }
        let used = super::uses(song);
        let mut followed = 0;
        for ((source, to), clips) in groups {
            let mut pattern = source;
            if used[source as usize] as usize > clips.len() {
                let mut copy = song.patterns[source as usize].clone();
                copy.uid = 0;
                if copy.track_clip {
                    copy.name = super::new_clip_name(song, song.playlist[clips[0] as usize].track);
                } else {
                    let mut n = 2;
                    loop {
                        let name = format!("{} #{n}", song.patterns[source as usize].name);
                        if !song.patterns.iter().any(|p| p.name == name) {
                            copy.name = name;
                            break;
                        }
                        n += 1;
                    }
                }
                song.patterns.push(copy);
                pattern = song.patterns.len() as i32 - 1;
            }
            let p = &mut song.patterns[pattern as usize];
            let from = p.notes.as_slice().first().map(|n| n.channel).unwrap_or(-1);
            for n in p.notes.edit() {
                n.channel = to;
            }
            let loop_taken = p.channel_loops.iter().any(|l| l.channel == to);
            for l in &mut p.channel_loops {
                if l.channel == from && !loop_taken {
                    l.channel = to;
                }
            }
            let targets: Vec<usize> = (0..p.events.len())
                .filter(|&k| {
                    let target = &p.events[k].target;
                    let knob = matches!(
                        target.kind,
                        super::super::automation::AutomationTargetKind::ChannelVolume
                            | super::super::automation::AutomationTargetKind::ChannelPan
                            | super::super::automation::AutomationTargetKind::ChannelAdjust
                    ) || (target.kind == super::super::automation::AutomationTargetKind::ChannelParam
                        && target.param == CHANNEL_PITCH_PARAM);
                    knob && target.index == from
                })
                .collect();
            for k in targets {
                let mut target = p.events[k].target.clone();
                target.index = to;
                if !p.events.iter().any(|e| e.target == target) {
                    p.events[k].target = target;
                }
            }
            for i in clips {
                song.playlist.edit()[i as usize].pattern = pattern;
                followed += 1;
            }
        }
        followed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::channel::ChannelDef;
    use crate::song::note::Note;
    use crate::song::playlist::PlaylistTrack;

    fn pattern(name: &str) -> Pattern {
        Pattern { name: name.into(), ..Default::default() }
    }

    #[test]
    fn track_clip_listing_and_names() {
        let mut s = Song::default();
        s.playlist_tracks.resize(1, PlaylistTrack::default());
        s.playlist_tracks[0].name = "drums".into();
        s.patterns.push(Pattern { track_clip: true, ..pattern("a") });
        s.patterns.push(pattern("b"));
        assert_eq!(count(&s), 1);
        assert!(is_track_clip(&s, 0) && !is_track_clip(&s, 1));
        assert!(!listed_in_selector(&s, 0));
        assert!(listed_in_selector(&s, 1));
        set_shown_in_selector(true);
        assert!(listed_in_selector(&s, 0));
        set_shown_in_selector(false);
        assert_eq!(track_label(&s, 0), "drums");
        assert_eq!(track_label(&s, 4), "Track 5");
        assert_eq!(new_clip_name(&s, 0), "drums \u{b7} clip 1");
        s.patterns.push(pattern("drums \u{b7} clip 1"));
        assert_eq!(new_clip_name(&s, 0), "drums \u{b7} clip 2");
    }

    #[test]
    fn new_clip_and_clone_are_track_clips() {
        let mut s = Song::default();
        s.playlist_tracks.resize(1, PlaylistTrack::default());
        s.playlist_tracks[0].colour = 0xff112233;
        let i = new_clip(&mut s, 0, 0);
        assert!(s.patterns[i as usize].track_clip);
        assert!(s.patterns[i as usize].draft_length);
        assert_eq!(s.patterns[i as usize].length_ticks, 1);
        assert_eq!(s.patterns[i as usize].colour, 0xff112233);
        let c = clone(&mut s, i, 0);
        assert_ne!(c, i);
        assert_eq!(clone(&mut s, 99, 0), -1);
    }

    #[test]
    fn copies_are_made_unique_per_source() {
        let mut s = Song::default();
        s.playlist_tracks.resize(1, PlaylistTrack::default());
        s.patterns.push(Pattern { track_clip: true, ..pattern("a") });
        s.playlist.push(Clip { kind: ClipKind::Pattern, pattern: 0, track: 0, ..Default::default() });
        s.playlist.push(Clip { kind: ClipKind::Pattern, pattern: 0, track: 0, ..Default::default() });
        s.playlist.push(Clip { kind: ClipKind::Pattern, pattern: 0, track: 0, ..Default::default() });
        assert_eq!(make_copies_unique_in_playlist(&mut s, &[0, 1]), 1);
        assert_eq!(s.playlist[0].pattern, s.playlist[1].pattern);
        assert_ne!(s.playlist[0].pattern, 0);
        assert_eq!(s.playlist[2].pattern, 0);
    }

    #[test]
    fn carried_clips_come_back_as_copies() {
        let mut s = Song::default();
        s.playlist_tracks.resize(1, PlaylistTrack::default());
        s.patterns.push(Pattern { track_clip: true, ..pattern("a") });
        let clip = Clip { kind: ClipKind::Pattern, pattern: 0, track: 0, ..Default::default() };
        let carried = carry(&s, std::slice::from_ref(&clip));
        assert_eq!(carried.patterns.len(), 1);
        let mut pasted = vec![clip];
        materialize(&mut s, &mut pasted, &carried);
        assert_eq!(s.patterns.len(), 2);
        assert_ne!(pasted[0].pattern, 0);
        assert!(s.patterns[pasted[0].pattern as usize].track_clip);
    }

    #[test]
    fn collect_removes_only_unused_track_clips() {
        let mut s = Song::default();
        s.patterns.push(Pattern { track_clip: true, ..pattern("a") });
        s.patterns.push(Pattern { track_clip: true, ..pattern("b") });
        s.patterns.push(pattern("ordinary"));
        s.playlist.push(Clip { kind: ClipKind::Pattern, pattern: 1, ..Default::default() });
        let mut removed = Vec::new();
        assert_eq!(collect(&mut s, Some(&mut removed)), 1);
        assert_eq!(removed, vec![0]);
        assert_eq!(s.patterns.len(), 2);
        assert_eq!(s.patterns[0].name, "b");
    }

    #[test]
    fn adopt_and_release_follow_the_track() {
        let mut s = Song::default();
        s.playlist_tracks.resize(2, PlaylistTrack::default());
        s.playlist_tracks[0].mode = PlaylistTrackMode::Instrument;
        s.playlist_tracks[0].channel = 0;
        s.channels.push(ChannelDef::default());
        s.patterns.push(Pattern {
            notes: crate::cowvector::CowVector::from_vec(vec![Note { channel: 0, ..Default::default() }]),
            ..pattern("mine")
        });
        s.patterns.push(Pattern {
            notes: crate::cowvector::CowVector::from_vec(vec![Note { channel: 7, ..Default::default() }]),
            ..pattern("other")
        });
        s.playlist.push(Clip { kind: ClipKind::Pattern, pattern: 0, track: 0, ..Default::default() });
        s.playlist.push(Clip { kind: ClipKind::Pattern, pattern: 1, track: 0, ..Default::default() });
        set_own_clips(&mut s, 0, true);
        assert!(s.patterns[0].track_clip);
        assert!(!s.patterns[1].track_clip); // (another instrument's notes)
        set_own_clips(&mut s, 0, false);
        assert!(!s.patterns[0].track_clip);
    }

    #[test]
    fn owners_and_uses() {
        let mut s = Song::default();
        s.patterns.push(pattern("a"));
        s.playlist.push(Clip { kind: ClipKind::Pattern, pattern: 0, track: 4, ..Default::default() });
        assert_eq!(owner_track(&s, 0), 4);
        assert_eq!(owner_tracks(&s)[0], 4);
        assert_eq!(uses(&s)[0], 1);
        assert_eq!(owner_track(&s, 1), -1);
    }

    #[test]
    fn identical_track_clips_merge() {
        let mut s = Song::default();
        s.patterns.push(Pattern { track_clip: true, name: "a".into(), ..Default::default() });
        s.patterns.push(Pattern { track_clip: true, name: "b".into(), ..Default::default() });
        s.patterns.push(Pattern { name: "c".into(), ..Default::default() });
        s.playlist.push(Clip { kind: ClipKind::Pattern, pattern: 1, ..Default::default() });
        assert_eq!(merge_identical(&mut s), 1);
        assert_eq!(s.playlist[0].pattern, 0);
        assert_eq!(s.patterns.len(), 2);
    }

    #[test]
    fn bus_tracks_count_sources() {
        let mut s = Song::default();
        s.mixer = crate::cowvector::CowVector::from_vec(Song::default_mixer(3));
        s.playlist_tracks.resize(1, PlaylistTrack::default());
        s.playlist_tracks[0].mode = PlaylistTrackMode::Audio;
        s.playlist_tracks[0].mixer_track = 2;
        assert_eq!(bus_sources(&s, 0), 0);
        s.set_route(1, 2, true, 1.0);
        assert_eq!(bus_sources(&s, 0), 1);
        assert!(is_bus_track(&s, 0));
    }

    #[test]
    fn track_only_follow_moves_the_channel() {
        let mut s = Song::default();
        s.playlist_tracks.resize(1, PlaylistTrack::default());
        s.playlist_tracks[0].mode = PlaylistTrackMode::Instrument;
        s.playlist_tracks[0].channel = 1;
        s.channels.push(ChannelDef::default());
        s.channels.push(ChannelDef::default());
        s.patterns.push(Pattern {
            notes: crate::cowvector::CowVector::from_vec(vec![Note { channel: 0, ..Default::default() }]),
            ..Default::default()
        });
        s.playlist.push(Clip { kind: ClipKind::Pattern, pattern: 0, track: 0, ..Default::default() });
        s.playlist.push(Clip { kind: ClipKind::Pattern, pattern: 0, track: 0, ..Default::default() });
        // another clip still plays it: the moved one gets a copy
        let before = s.patterns.len();
        assert_eq!(trackonly::follow_tracks(&mut s, &[0]), 1);
        assert!(s.patterns.len() > before);
        assert_ne!(s.playlist[0].pattern, s.playlist[1].pattern);
        assert_eq!(s.patterns[s.playlist[0].pattern as usize].notes[0].channel, 1);
        assert_eq!(s.patterns[s.playlist[1].pattern as usize].notes[0].channel, 0);
    }
}

//! Arrangement commands: the loop switch, the time commands, crop, folded tracks, automation
//! following clips and track groups as buses. Port of `core/ArrangeOps.h`.

use super::automation::{automation_curve_at, AutomationPoint};
use super::chordlane;
use super::clip::{split_clip, Clip, ClipKind};
use super::links::PlaylistTrackMode;
use super::marker::Marker;
use super::meter::PPQ;
use super::mixer::MixerSend;
use super::noteedit;
use super::sections;
use super::song::Song;

// ---- the loop switch ----

// The loop's length times `factor`, from its start; never under `minimum` ticks.
pub fn scale_loop(song: &mut Song, factor: f64, minimum: i64) -> bool {
    if !song.has_loop() || !(factor > 0.0) {
        return false;
    }
    let length = (((song.loop_end - song.loop_start) as f64) * factor).round() as i64;
    let length = length.max(minimum);
    if length == song.loop_end - song.loop_start {
        return false;
    }
    song.loop_end = song.loop_start + length;
    true
}

// The loop given by its start and length; a length of 0 or less removes it.
pub fn set_loop(song: &mut Song, start: i64, length: i64) {
    song.loop_start = start.max(0);
    song.loop_end = if length > 0 { song.loop_start + length } else { song.loop_start };
    if song.loop_end <= song.loop_start {
        song.loop_start = 0;
        song.loop_end = 0;
    }
}

// ---- lane automation in time ----

// The automations that sit in a lane of `track` (-1: of any track), each once.
pub fn lane_automations(song: &Song, track: i32) -> Vec<i32> {
    let mut out = Vec::new();
    for t in 0..song.playlist_tracks.len() {
        if track >= 0 && t as i32 != track {
            continue;
        }
        for lane in &song.playlist_tracks[t].lanes {
            if lane.automation >= 0
                && (lane.automation as usize) < song.automations.size()
                && !out.contains(&lane.automation)
            {
                out.push(lane.automation);
            }
        }
    }
    out
}

pub mod detail {
    use super::*;

    pub fn sort_points(p: &mut [AutomationPoint]) {
        p.sort_by_key(|x| x.tick);
    }
    pub fn has_point_at(p: &[AutomationPoint], tick: i64) -> bool {
        p.iter().any(|x| x.tick == tick)
    }
    // the curve between `from` and `to` as points counted from `from`, with a point on each edge
    pub fn piece(p: &[AutomationPoint], from: i64, to: i64) -> Vec<AutomationPoint> {
        let mut out = Vec::new();
        if p.is_empty() || to <= from {
            return out;
        }
        out.push(AutomationPoint { tick: 0, value: automation_curve_at(p, from as f64), tension: 0.0, ..Default::default() });
        for x in p {
            if x.tick > from && x.tick < to {
                out.push(AutomationPoint { tick: x.tick - from, ..*x });
            } else if x.tick == from {
                out[0] = AutomationPoint { tick: 0, ..*x };
            }
        }
        out.push(AutomationPoint { tick: to - from, value: automation_curve_at(p, to as f64), tension: 0.0, ..Default::default() });
        out
    }
    // `piece` laid over [at, at + its length]: what was there goes, the curve outside keeps its values up to the edges
    pub fn lay(p: &mut Vec<AutomationPoint>, at: i64, piece: &[AutomationPoint]) {
        if piece.len() < 2 {
            return;
        }
        let end = at + piece.last().unwrap().tick;
        let before = if p.is_empty() { piece[0].value } else { automation_curve_at(p, at as f64) };
        let after = if p.is_empty() { piece.last().unwrap().value } else { automation_curve_at(p, end as f64) };
        let had_before = p.iter().any(|x| x.tick < at);
        let had_after = p.iter().any(|x| x.tick > end);
        p.retain(|x| !(x.tick >= at - 1 && x.tick <= end + 1));
        if had_before && at > 0 {
            p.push(AutomationPoint { tick: at - 1, value: before, ..Default::default() });
        }
        for x in piece {
            p.push(AutomationPoint { tick: at + x.tick, ..*x });
        }
        if had_after {
            p.push(AutomationPoint { tick: end + 1, value: after, ..Default::default() });
        }
        sort_points(p);
    }
    pub fn clamp_fades(c: &mut Clip) {
        c.fade_in = c.fade_in.clamp(0, c.length);
        c.fade_out = c.fade_out.clamp(0, c.length - c.fade_in);
    }
}

// `length` ticks open at `at` in every lane: points from there on move right, the value at `at` holds.
pub fn insert_lane_time(song: &mut Song, at: i64, length: i64) {
    if length <= 0 {
        return;
    }
    for a in lane_automations(song, -1) {
        let p = song.automations.edit()[a as usize].points.edit();
        let crossing = p.iter().any(|x| x.tick < at) && p.iter().any(|x| x.tick >= at);
        let value = if p.is_empty() { 0.0 } else { automation_curve_at(p, at as f64) };
        let had = detail::has_point_at(p, at);
        for x in p.iter_mut() {
            if x.tick >= at {
                x.tick += length;
            }
        }
        if crossing {
            p.push(AutomationPoint { tick: at, value, ..Default::default() });
            if !had {
                p.push(AutomationPoint { tick: at + length, value, ..Default::default() });
            }
            detail::sort_points(p);
        }
    }
}

// [from, to) leaves every lane.
pub fn delete_lane_time(song: &mut Song, from: i64, to: i64) {
    if to <= from {
        return;
    }
    for a in lane_automations(song, -1) {
        let p = song.automations.edit()[a as usize].points.edit();
        if p.is_empty() {
            continue;
        }
        let inside = p.iter().any(|x| x.tick >= from && x.tick < to);
        let left = automation_curve_at(p, from as f64);
        let right = automation_curve_at(p, to as f64);
        let had_before = p.iter().any(|x| x.tick < from);
        let had_after = p.iter().any(|x| x.tick >= to);
        p.retain(|x| !(x.tick >= from && x.tick < to));
        for x in p.iter_mut() {
            if x.tick >= to {
                x.tick -= to - from;
            }
        }
        if inside || (had_before && had_after) {
            if had_before && from > 0 && !detail::has_point_at(p, from - 1) && inside {
                p.push(AutomationPoint { tick: from - 1, value: left, ..Default::default() });
            }
            if !detail::has_point_at(p, from) && (had_after || inside) {
                p.push(AutomationPoint { tick: from, value: right, ..Default::default() });
            }
            detail::sort_points(p);
        }
    }
}

// ---- time commands ----

// The part of `c` inside [from, to), or nothing. A cut edge loses its fade.
pub fn cropped(c: &Clip, from: i64, to: i64) -> Option<Clip> {
    if c.length <= 0 || c.end() <= from || c.start >= to || to <= from {
        return None;
    }
    let mut x = c.clone();
    if x.start < from {
        x = split_clip(&mut x, from, 0);
        x.fade_in = 0;
    }
    if x.end() > to {
        let _ = split_clip(&mut x, to, 0);
        x.fade_out = 0;
    }
    x.crossfade_in = 0;
    x.crossfade_out = 0;
    detail::clamp_fades(&mut x);
    Some(x)
}

// A stretch of the arrangement: what Cut Time and Copy Time keep and Paste Time inserts.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TimeClip {
    pub clips: Vec<Clip>,     // starts count from the range's start
    pub markers: Vec<Marker>, // ticks likewise
    pub lanes: Vec<Lane>,
    pub chords: Vec<super::project::SongChord>,
    pub length: i64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lane {
    pub automation: i32,
    pub points: Vec<AutomationPoint>, // from the range's start, with a point on each edge
}

impl TimeClip {
    pub fn empty(&self) -> bool {
        self.length <= 0
    }
}

pub fn copy_time(song: &Song, from: i64, to: i64) -> TimeClip {
    let mut out = TimeClip::default();
    if to <= from {
        return out;
    }
    out.length = to - from;
    for c in song.playlist.iter() {
        if let Some(mut x) = cropped(c, from, to) {
            x.start -= from;
            x.uid = 0;
            out.clips.push(x);
        }
    }
    for m in song.markers_ref() {
        if m.tick >= from && m.tick < to {
            let mut m = m.clone();
            m.tick -= from;
            out.markers.push(m);
        }
    }
    for a in lane_automations(song, -1) {
        let points = detail::piece(song.automations[a as usize].points.vec(), from, to);
        if !points.is_empty() {
            out.lanes.push(Lane { automation: a, points });
        }
    }
    out.chords = chordlane::piece(song.chords_ref(), from, to);
    out
}

// Paste Time: `time` is inserted at `at`; the clips crossing `at` are cut there and everything later moves right.
pub fn paste_time(song: &mut Song, at: i64, time: &TimeClip) {
    if time.empty() || at < 0 {
        return;
    }
    {
        let mut markers = std::mem::take(song.markers());
        noteedit::slice_insert_time(song.playlist.edit(), &mut markers, at, time.length);
        *song.markers() = markers;
    }
    insert_lane_time(song, at, time.length);
    sections::insert_time(song.sections(), at, time.length);
    chordlane::insert_time(song.chords(), at, time.length);
    chordlane::paste_piece(song.chords(), at, &time.chords);
    for c0 in &time.clips {
        let valid = match c0.kind {
            ClipKind::Pattern => c0.pattern >= 0 && (c0.pattern as usize) < song.patterns.len(),
            ClipKind::Audio => c0.channel >= 0 && (c0.channel as usize) < song.channels.size(),
            ClipKind::Automation => c0.automation >= 0 && (c0.automation as usize) < song.automations.size(),
        };
        if !valid {
            continue;
        }
        let mut c = c0.clone();
        c.start += at;
        song.playlist.push(c);
    }
    for m in &time.markers {
        let mut m = m.clone();
        m.tick += at;
        song.add_marker(m);
    }
    for lane in &time.lanes {
        if lane.automation >= 0 && (lane.automation as usize) < song.automations.size() {
            detail::lay(song.automations.edit()[lane.automation as usize].points.edit(), at, &lane.points);
        }
    }
    song.playlist.edit().sort_by_key(|c| c.start);
}

// Delete Time with the lanes.
pub fn delete_time(song: &mut Song, from: i64, to: i64) {
    if to <= from {
        return;
    }
    {
        let mut markers = std::mem::take(song.markers());
        noteedit::delete_time(song.playlist.edit(), &mut markers, from, to);
        *song.markers() = markers;
    }
    delete_lane_time(song, from, to);
    sections::delete_time(song.sections(), from, to);
    chordlane::delete_time(song.chords(), from, to);
}

// Cut Time: Copy Time, then Delete Time.
pub fn cut_time(song: &mut Song, from: i64, to: i64) -> TimeClip {
    let out = copy_time(song, from, to);
    delete_time(song, from, to);
    out
}

// Duplicate Time: the range is repeated right after itself. Its plain markers are repeated too.
pub fn duplicate_time(song: &mut Song, from: i64, to: i64) {
    let mut time = copy_time(song, from, to);
    time.markers.retain(|m| !m.is_signature() && m.action == Marker::NONE);
    paste_time(song, to, &time);
}

// Crop: each of `clips` (Playlist indices) that reaches into [from, to) keeps only its part inside it.
pub fn crop_clips(song: &mut Song, clips: &[i32], from: i64, to: i64) -> i32 {
    let mut changed = 0;
    for &i in clips {
        if i < 0 || (i as usize) >= song.playlist.size() {
            continue;
        }
        if let Some(x) = cropped(&song.playlist[i as usize], from, to) {
            if x.start != song.playlist[i as usize].start || x.length != song.playlist[i as usize].length {
                song.playlist.edit()[i as usize] = x;
                changed += 1;
            }
        }
    }
    changed
}

// ---- folded tracks ----

pub fn is_folded(song: &Song, track: i32) -> bool {
    track >= 0 && (track as usize) < song.playlist_tracks.len() && song.playlist_tracks[track as usize].folded
}

// Folds or unfolds `tracks` (rows are added up to the highest one). How many changed.
pub fn set_folded(song: &mut Song, tracks: &[i32], folded: bool) -> i32 {
    let mut changed = 0;
    for &t in tracks {
        if t < 0 {
            continue;
        }
        if t as usize >= song.playlist_tracks.len() {
            if !folded {
                continue;
            }
            song.playlist_tracks.resize(t as usize + 1, Default::default());
        }
        let was = std::mem::replace(&mut song.playlist_tracks[t as usize].folded, folded);
        changed += i32::from(was != folded);
    }
    changed
}

pub fn set_all_folded(song: &mut Song, folded: bool) -> i32 {
    let mut changed = 0;
    for t in &mut song.playlist_tracks {
        changed += i32::from(std::mem::replace(&mut t.folded, folded) != folded);
    }
    changed
}

// ---- automation follows clips ----

// A clip of `track` that spanned [from, to) moved by `delta` ticks (or was copied there): the lane
// automation under it goes with it. Returns how many lanes changed.
pub fn carry_lane_automation(song: &mut Song, track: i32, from: i64, to: i64, delta: i64, copy: bool) -> i32 {
    if to <= from || delta == 0 || from + delta < 0 {
        return 0;
    }
    let mut changed = 0;
    for a in lane_automations(song, track) {
        let p = song.automations.edit()[a as usize].points.edit();
        if p.is_empty() {
            continue;
        }
        let piece = detail::piece(p, from, to);
        if !copy {
            let flat = [
                AutomationPoint { tick: 0, value: piece.first().unwrap().value, ..Default::default() },
                AutomationPoint { tick: to - from, value: piece.last().unwrap().value, ..Default::default() },
            ];
            p.retain(|x| !(x.tick >= from && x.tick <= to));
            for x in flat {
                p.push(AutomationPoint { tick: from + x.tick, ..x });
            }
            detail::sort_points(p);
        }
        detail::lay(p, from + delta, &piece);
        changed += 1;
    }
    changed
}

// ---- a track group as a bus ----

// The header of the group `track` belongs to, and its last member; invalid when the track is in no group.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Group {
    pub header: i32,
    pub last: i32,
}

impl Group {
    pub fn valid(&self) -> bool {
        self.header >= 0 && self.last > self.header
    }
}

pub fn group_of(song: &Song, track: i32) -> Group {
    if track < 0 || (track as usize) >= song.playlist_tracks.len() {
        return Group::default();
    }
    let header = noteedit::group_header_of(song, track);
    if header < 0 {
        return Group::default();
    }
    let last = noteedit::folder_end(song, header);
    if last > header { Group { header, last } } else { Group::default() }
}

// The insert a Playlist track plays through: an audio track's mixer track, an instrument track's channel's; -1 = none.
pub fn insert_of(song: &Song, track: i32) -> i32 {
    if track < 0 || (track as usize) >= song.playlist_tracks.len() {
        return -1;
    }
    let t = &song.playlist_tracks[track as usize];
    let insert = match t.mode {
        PlaylistTrackMode::Audio => t.mixer_track,
        PlaylistTrackMode::Instrument => {
            if t.channel >= 0 && (t.channel as usize) < song.channels.size() {
                song.channels[t.channel as usize].mixer_track
            } else {
                t.mixer_track
            }
        }
        PlaylistTrackMode::Unassigned => -1,
    };
    if insert > 0 && (insert as usize) < song.mixer.size() { insert } else { -1 }
}

// The tracks whose inserts sum into a folder's bus: its direct members, and the members of a sub-folder whose header
// has no insert of its own.
pub fn bus_members(song: &Song, header: i32, out: &mut Vec<i32>) {
    for c in noteedit::folder_children(song, header) {
        out.push(c);
        if noteedit::is_group_header(song, c) && insert_of(song, c) <= 0 {
            bus_members(song, c, out);
        }
    }
}

// The bus of the group `track` belongs to: the header's insert, when every member insert plays only into it.
pub fn group_bus(song: &Song, track: i32) -> i32 {
    let g = group_of(song, track);
    if !g.valid() {
        return -1;
    }
    let bus = insert_of(song, g.header);
    if bus <= 0 {
        return -1;
    }
    let mut members = 0;
    let mut tracks = Vec::new();
    bus_members(song, g.header, &mut tracks);
    for t in tracks {
        let i = insert_of(song, t);
        if i > 0 && i != bus {
            let m = &song.mixer[i as usize];
            if m.to_master || m.sends.is_empty() || m.sends[0].target != bus {
                return -1;
            }
            members += 1;
        }
    }
    if members > 0 { bus } else { -1 }
}

// Makes the group of `track` a bus (Live's group track). Returns the bus insert, or -1.
pub fn make_group_bus(song: &mut Song, track: i32) -> i32 {
    let g = group_of(song, track);
    if !g.valid() {
        return -1;
    }
    let mut members: Vec<i32> = Vec::new();
    let mut tracks = Vec::new();
    bus_members(song, g.header, &mut tracks);
    for t in tracks {
        let i = insert_of(song, t);
        if i > 0 && !members.contains(&i) {
            members.push(i);
        }
    }
    if members.is_empty() {
        return -1;
    }
    let mut bus = insert_of(song, g.header);
    if bus > 0 && members.contains(&bus) {
        return -1; // (the header shares an insert with a member)
    }
    if bus <= 0 {
        if super::mixerops::room_for_inserts(song) < 1 {
            return -1;
        }
        bus = super::mixerops::ensure_insert(song, (song.mixer.size() as i32).max(1));
        let header = &song.playlist_tracks[g.header as usize];
        let name = if header.name.is_empty() { "Group".to_string() } else { header.name.clone() };
        let colour = header.colour;
        song.mixer.edit()[bus as usize].name = name;
        song.mixer.edit()[bus as usize].colour = colour;
        song.playlist_tracks[g.header as usize].mode = PlaylistTrackMode::Audio;
        song.playlist_tracks[g.header as usize].mixer_track = bus;
    }
    let mut routed = 0;
    for i in members {
        if !song.routes(i, bus) && !song.can_route(i, bus) {
            continue; // (it would feed itself)
        }
        song.set_route(i, bus, true, 1.0);
        song.mixer.edit()[i as usize].to_master = false;
        // the bus first: groupBus and the Mixer read a summing group from the first send
        let sends = &mut song.mixer.edit()[i as usize].sends;
        if let Some(pos) = sends.iter().position(|s| s.target == bus) {
            sends[..=pos].rotate_right(1);
        }
        routed += 1;
    }
    if routed > 0 { bus } else { -1 }
}

// A member leaves its group's bus: its insert plays into the Master again.
pub fn leave_group_bus(song: &mut Song, insert: i32, bus: i32) -> bool {
    if insert <= 0 || (insert as usize) >= song.mixer.size() || bus <= 0 {
        return false;
    }
    let m = &mut song.mixer.edit()[insert as usize];
    let before = m.sends.len();
    m.sends.retain(|s| s.target != bus);
    if m.sends.len() == before {
        return false;
    }
    m.to_master = true;
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cowvector::CowVector;
    use crate::song::project::SongChord;

    #[test]
    fn loop_scaling_and_setting() {
        let mut s = Song::default();
        assert!(!scale_loop(&mut s, 2.0, PPQ as i64 / 4));
        s.loop_end = 100;
        assert!(scale_loop(&mut s, 2.0, 1));
        assert_eq!(s.loop_end, 200);
        assert!(!scale_loop(&mut s, 1.0, 1));
        set_loop(&mut s, -5, 0);
        assert_eq!((s.loop_start, s.loop_end), (0, 0));
        set_loop(&mut s, 10, 5);
        assert_eq!((s.loop_start, s.loop_end), (10, 15));
    }

    #[test]
    fn cropped_and_time_commands() {
        let c = Clip { start: 100, length: 100, offset: 0, ..Default::default() };
        assert!(cropped(&c, 200, 300).is_none());
        let x = cropped(&c, 150, 250).unwrap();
        assert_eq!((x.start, x.length), (150, 50));
        assert_eq!(x.offset, 50);

        let mut s = Song::default();
        s.patterns.push(Default::default());
        s.playlist.push(Clip { start: 0, length: 100, pattern: 0, ..Default::default() });
        s.add_marker(Marker { tick: 50, ..Default::default() });
        s.playlist_tracks.push(Default::default());
        s.playlist_tracks[0].lanes.push(crate::song::links::AutomationLane { automation: 0, height: 0 });
        s.automations.push(Default::default());
        s.automations.edit()[0].points = CowVector::from_vec(vec![
            AutomationPoint { tick: 0, value: 0.0, ..Default::default() },
            AutomationPoint { tick: 100, value: 1.0, ..Default::default() },
        ]);
        s.chords().push(SongChord { start: 25, length: 50, ..Default::default() });

        let time = copy_time(&s, 25, 75);
        assert_eq!(time.length, 50);
        assert_eq!(time.clips.len(), 1);
        assert_eq!(time.clips[0].start, 0);
        assert_eq!(time.markers.len(), 1);
        assert_eq!(time.markers[0].tick, 25);
        assert_eq!(time.lanes.len(), 1);
        assert_eq!(time.chords.len(), 1);

        delete_time(&mut s, 25, 75);
        // the clip is cut in two
        assert_eq!(s.playlist.size(), 2);
        assert_eq!((s.playlist[0].start, s.playlist[0].length), (0, 25));
        assert_eq!((s.playlist[1].start, s.playlist[1].length), (25, 25));
        assert_eq!(s.markers_ref().len(), 0);
        assert_eq!(s.chords_ref().len(), 0);

        // paste inserts the time again
        paste_time(&mut s, 25, &time);
        assert_eq!(s.playlist.iter().filter(|c| c.pattern == 0).count(), 3);
        assert!(s.playlist.iter().any(|c| c.start == 25 && c.length == 50));
        assert_eq!(s.markers_ref().len(), 1);
        assert_eq!(s.markers_ref()[0].tick, 50);
    }

    #[test]
    fn duplicate_keeps_plain_markers_only() {
        let mut s = Song::default();
        s.patterns.push(Default::default());
        s.add_marker(Marker { tick: 0, ..Default::default() });
        s.add_marker(Marker { tick: 0, numerator: 3, ..Default::default() });
        duplicate_time(&mut s, 0, 100);
        assert_eq!(s.markers_ref().iter().filter(|m| m.tick == 100).count(), 1);
    }

    #[test]
    fn folded_tracks() {
        let mut s = Song::default();
        s.playlist_tracks.resize(2, Default::default());
        assert_eq!(set_folded(&mut s, &[0, 1], true), 2);
        assert_eq!(set_folded(&mut s, &[0], true), 0);
        assert!(is_folded(&s, 0));
        assert_eq!(set_all_folded(&mut s, false), 2);
        assert!(!is_folded(&s, 1));
        assert_eq!(set_folded(&mut s, &[-1, 5], true), 1); // (adds rows for the valid one)
        assert_eq!(s.playlist_tracks.len(), 6);
    }

    #[test]
    fn a_group_can_become_a_bus() {
        let mut s = Song::default();
        s.mixer = CowVector::from_vec(Song::default_mixer(4));
        s.playlist_tracks.resize(3, Default::default());
        s.playlist_tracks[1].grouped = true;
        s.playlist_tracks[2].grouped = true;
        // header plays insert 1, members 2 and 3
        s.playlist_tracks[0].mode = PlaylistTrackMode::Audio;
        s.playlist_tracks[0].mixer_track = 1;
        s.playlist_tracks[1].mode = PlaylistTrackMode::Audio;
        s.playlist_tracks[1].mixer_track = 2;
        s.playlist_tracks[2].mode = PlaylistTrackMode::Audio;
        s.playlist_tracks[2].mixer_track = 3;
        assert_eq!(insert_of(&s, 0), 1);
        assert_eq!(group_bus(&s, 1), -1);
        assert_eq!(make_group_bus(&mut s, 1), 1);
        assert!(!s.mixer[2].to_master && s.mixer[2].sends[0].target == 1);
        assert!(!s.mixer[3].to_master && s.mixer[3].sends[0].target == 1);
        assert_eq!(group_bus(&s, 2), 1);
        assert!(leave_group_bus(&mut s, 2, 1));
        assert!(s.mixer[2].to_master);
        assert!(!leave_group_bus(&mut s, 2, 1));
    }
}

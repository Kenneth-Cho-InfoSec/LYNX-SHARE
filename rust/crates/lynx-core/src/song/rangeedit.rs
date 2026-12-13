//! Range edits on chosen tracks (razor edits): a time range over some Playlist tracks, and
//! cut / copy / paste / delete / duplicate / split / move on just that part. Port of
//! `core/RangeEdit.h`.

use std::sync::atomic::{AtomicBool, Ordering};

use super::arrangeops;
use super::automation::{automation_curve_at, AutomationPoint};
use super::clip::{split_clip, Clip, ClipKind};
use super::project::TrackRange;
use super::song::Song;
use crate::cowvector::CowVector;

pub type Range = TrackRange;

// A range made from two corners (the tracks between and including them; the ticks in either order).
pub fn from_corners(tick_a: i64, tick_b: i64, track_a: i32, track_b: i32, lane_automation: i32) -> Range {
    let mut r = Range::default();
    r.from = tick_a.min(tick_b).max(0);
    r.to = tick_a.max(tick_b).max(0);
    for t in track_a.min(track_b).max(0)..=track_a.max(track_b) {
        r.tracks.push(t);
    }
    r.lane_automation = if track_a == track_b { lane_automation } else { -1 };
    r
}

// The automations whose lanes the range holds: every lane of its tracks, or the one lane.
pub fn lane_automations(song: &Song, r: &Range) -> Vec<i32> {
    let mut out = Vec::new();
    if r.lane_automation >= 0 {
        if (r.lane_automation as usize) < song.automations.size() {
            out.push(r.lane_automation);
        }
        return out;
    }
    for &t in &r.tracks {
        for a in arrangeops::lane_automations(song, t) {
            if !out.contains(&a) {
                out.push(a);
            }
        }
    }
    out
}

// The lane automation's owner track (the first track whose lanes hold it), -1: none.
pub fn lane_owner(song: &Song, automation: i32) -> i32 {
    for (t, track) in song.playlist_tracks.iter().enumerate() {
        if track.lanes.iter().any(|l| l.automation == automation) {
            return t as i32;
        }
    }
    -1
}

// What a range copy holds; clip starts count from the range's start, tracks from its top track.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RangeClip {
    pub length: i64,
    pub track_count: i32,
    pub clips: Vec<Clip>,
    pub lanes: Vec<Lane>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lane {
    pub automation: i32,
    pub track: i32, // from the top track
    pub points: Vec<AutomationPoint>, // from the range's start, a point on each edge
}

impl RangeClip {
    pub fn empty(&self) -> bool {
        self.length <= 0 || (self.clips.is_empty() && self.lanes.is_empty())
    }
}

pub fn in_range(r: &Range, c: &Clip) -> bool {
    r.lane_automation < 0 && r.covers(c.track) && c.length > 0 && c.start < r.to && c.end() > r.from
}

pub fn copy_range(song: &Song, r: &Range) -> RangeClip {
    let mut out = RangeClip::default();
    if r.empty() {
        return out;
    }
    out.length = r.to - r.from;
    out.track_count = r.tracks.last().unwrap() - r.tracks[0] + 1;
    for c in song.playlist.iter() {
        if in_range(r, c) {
            if let Some(mut x) = arrangeops::cropped(c, r.from, r.to) {
                x.start -= r.from;
                x.track -= r.top();
                x.uid = 0;
                out.clips.push(x);
            }
        }
    }
    for a in lane_automations(song, r) {
        let points = song.automations[a as usize].points.vec();
        if points.is_empty() {
            continue;
        }
        let piece = arrangeops::detail::piece(points, r.from, r.to);
        if !piece.is_empty() {
            out.lanes.push(Lane { automation: a, track: (lane_owner(song, a) - r.top()).max(0), points: piece });
        }
    }
    out
}

pub mod detail {
    use super::*;

    // [from, to) of one curve is cleared: the points inside go, a point on each edge keeps the curve outside as it was.
    pub fn clear_curve(p: &mut Vec<AutomationPoint>, from: i64, to: i64) -> bool {
        if p.is_empty() || to <= from {
            return false;
        }
        let inside = p.iter().any(|x| x.tick > from && x.tick < to);
        if !inside {
            return false;
        }
        let left = automation_curve_at(p, from as f64);
        let right = automation_curve_at(p, to as f64);
        let had_left = arrangeops::detail::has_point_at(p, from);
        let had_right = arrangeops::detail::has_point_at(p, to);
        p.retain(|x| !(x.tick > from && x.tick < to));
        if !had_left {
            p.push(AutomationPoint { tick: from, value: left, ..Default::default() });
        }
        if !had_right {
            p.push(AutomationPoint { tick: to, value: right, ..Default::default() });
        }
        arrangeops::detail::sort_points(p);
        true
    }

    pub fn track_exists(song: &Song, track: i32) -> bool {
        track >= 0 && track < 500.max(song.playlist_tracks.len() as i32) // (FL's Playlist has 500 rows)
    }
}

// Delete: what the range holds goes (clips cut at its edges, lane curves cleared inside). How many clips and lanes changed.
pub fn clear_range(song: &mut Song, r: &Range) -> i32 {
    if r.empty() {
        return 0;
    }
    let mut changed = 0;
    let mut kept = Vec::with_capacity(song.playlist.size() + 4);
    for c in song.playlist.iter() {
        if !in_range(r, c) {
            kept.push(c.clone());
            continue;
        }
        changed += 1;
        if c.start < r.from {
            if let Some(mut left) = arrangeops::cropped(c, c.start, r.from) {
                left.crossfade_in = c.crossfade_in;
                left.uid = c.uid;
                kept.push(left);
            }
        }
        if c.end() > r.to {
            if let Some(mut right) = arrangeops::cropped(c, r.to, c.end()) {
                right.crossfade_out = c.crossfade_out;
                right.uid = if c.start < r.from { 0 } else { c.uid };
                kept.push(right);
            }
        }
    }
    song.playlist = CowVector::from_vec(kept);
    for a in lane_automations(song, r) {
        if detail::clear_curve(song.automations.edit()[a as usize].points.edit(), r.from, r.to) {
            changed += 1;
        }
    }
    song.playlist.edit().sort_by_key(|c| c.start);
    changed
}

// Cut: a copy, then Delete.
pub fn cut_range(song: &mut Song, r: &Range) -> RangeClip {
    let out = copy_range(song, r);
    clear_range(song, r);
    out
}

// The range a paste of `clip` at `at` onto `top_track` covers.
pub fn pasted_range(clip: &RangeClip, at: i64, top_track: i32) -> Range {
    let mut r = Range::default();
    r.from = at.max(0);
    r.to = r.from + clip.length;
    for t in 0..clip.track_count.max(1) {
        r.tracks.push(top_track.max(0) + t);
    }
    if clip.clips.is_empty() && clip.lanes.len() == 1 && clip.track_count <= 1 {
        r.lane_automation = clip.lanes[0].automation;
    }
    r
}

// Paste: `clip` is laid at `at` with its top track on `top_track`; what the place held goes first.
pub fn paste_range(song: &mut Song, at: i64, top_track: i32, clip: &RangeClip, skipped_lanes: Option<&mut i32>) -> Range {
    let target = pasted_range(clip, at, top_track);
    if clip.empty() {
        if let Some(s) = skipped_lanes {
            *s = 0;
        }
        return target;
    }
    // the lanes that land: the same automation on the target track
    let mut landing: Vec<Lane> = Vec::new();
    let mut skipped = 0;
    for lane in &clip.lanes {
        let track = target.top() + lane.track;
        let ok = lane.automation >= 0
            && (lane.automation as usize) < song.automations.size()
            && lane_owner(song, lane.automation) == track;
        if ok {
            landing.push(lane.clone());
        } else {
            skipped += 1;
        }
    }
    if let Some(s) = skipped_lanes {
        *s = skipped;
    }
    // the place is cleared: the clips of the target tracks, and the lanes that receive a curve
    if target.lane_automation < 0 {
        let lanes_before = lane_automations(song, &target);
        let saved: Vec<CowVector<AutomationPoint>> =
            lanes_before.iter().map(|&a| song.automations[a as usize].points.clone()).collect();
        clear_range(song, &target);
        for (i, a) in lanes_before.iter().enumerate() {
            song.automations.edit()[*a as usize].points = saved[i].clone();
        }
    }
    for c0 in &clip.clips {
        let valid = match c0.kind {
            ClipKind::Pattern => c0.pattern >= 0 && (c0.pattern as usize) < song.patterns.len(),
            ClipKind::Audio => c0.channel >= 0 && (c0.channel as usize) < song.channels.size(),
            ClipKind::Automation => c0.automation >= 0 && (c0.automation as usize) < song.automations.size(),
        };
        let mut c = c0.clone();
        c.track += target.top();
        if !valid || !detail::track_exists(song, c.track) {
            continue;
        }
        c.start += target.from;
        c.uid = 0;
        song.playlist.push(c);
    }
    for lane in &landing {
        let p = song.automations.edit()[lane.automation as usize].points.edit();
        arrangeops::detail::lay(p, target.from, &lane.points);
    }
    song.playlist.edit().sort_by_key(|c| c.start);
    target
}

// Duplicate: the range is repeated right after itself on its tracks.
pub fn duplicate_range(song: &mut Song, r: &Range) -> Range {
    if r.empty() {
        return r.clone();
    }
    let copy = copy_range(song, r);
    let mut out = paste_range(song, r.to, r.top(), &copy, None);
    out.tracks = r.tracks.clone(); // (a range over tracks 1 and 3 repeats over 1 and 3)
    out.lane_automation = r.lane_automation;
    out
}

// Split: the clips of the range's tracks that cross its edges are cut there. How many cuts.
pub fn split_at_range(song: &mut Song, r: &Range) -> i32 {
    if r.empty() || r.lane_automation >= 0 {
        return 0;
    }
    let mut cuts = 0;
    for edge in [r.from, r.to] {
        let mut i = 0;
        while i < song.playlist.size() {
            let c = &song.playlist[i];
            if !r.covers(c.track) || c.length <= 0 || c.start >= edge || c.end() <= edge {
                i += 1;
                continue;
            }
            let mut right = split_clip(&mut song.playlist.edit()[i], edge, 0);
            right.uid = 0;
            song.playlist.push(right);
            cuts += 1;
            i += 1;
        }
    }
    song.playlist.edit().sort_by_key(|c| c.start);
    cuts
}

// Move: the range's content goes `delta_ticks` later and `delta_tracks` lower.
pub fn move_range(song: &mut Song, r: &Range, delta_ticks: i64, delta_tracks: i32) -> Range {
    if r.empty() || (delta_ticks == 0 && delta_tracks == 0) {
        return r.clone();
    }
    let delta_ticks = delta_ticks.max(-r.from);
    let delta_tracks = delta_tracks.max(-r.top());
    let mut copy = copy_range(song, r);
    if delta_tracks != 0 {
        copy.lanes.clear();
        let lanes = lane_automations(song, r);
        let saved: Vec<CowVector<AutomationPoint>> =
            lanes.iter().map(|&a| song.automations[a as usize].points.clone()).collect();
        clear_range(song, r);
        for (i, a) in lanes.iter().enumerate() {
            song.automations.edit()[*a as usize].points = saved[i].clone();
        }
    } else {
        clear_range(song, r);
    }
    let mut out = paste_range(song, r.from + delta_ticks, r.top() + delta_tracks, &copy, None);
    out.tracks.clear();
    for &t in &r.tracks {
        out.tracks.push(t + delta_tracks);
    }
    out.lane_automation = if delta_tracks == 0 { r.lane_automation } else { -1 };
    out
}

// What a range holds that a render can play: its tracks' unmuted pattern and audio clips crossing it.
pub fn render_clips(song: &Song, r: &Range) -> Vec<i32> {
    let mut out = Vec::new();
    for (i, c) in song.playlist.iter().enumerate() {
        if in_range(r, c) && c.kind != ClipKind::Automation && !c.muted && !song.is_track_muted(c.track) {
            out.push(i as i32);
        }
    }
    out
}

// The Playlist's switch for drawing ranges in the Pattern layout (a LYNX extra, off by default).
static PATTERN_LAYOUT_ON: AtomicBool = AtomicBool::new(false);
pub fn pattern_layout_on() -> bool {
    PATTERN_LAYOUT_ON.load(Ordering::Relaxed)
}
pub fn set_pattern_layout_on(on: bool) {
    PATTERN_LAYOUT_ON.store(on, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::automation::Automation;
    use crate::song::links::AutomationLane;
    use crate::song::pattern::Pattern;

    // Tracks 0..3, a 12-bar clip on each of 1 and 2, a ramp on track 1's lane.
    fn range_song() -> Song {
        let mut s = Song::default();
        s.patterns.resize(4, Pattern::default());
        s.playlist_tracks.resize(4, Default::default());
        let bar = s.bar_ticks();
        s.playlist.push(Clip { pattern: 0, track: 0, start: 0, length: 4 * bar, ..Default::default() });
        s.playlist.push(Clip { pattern: 1, track: 1, start: 0, length: 12 * bar, ..Default::default() });
        s.playlist.push(Clip { pattern: 2, track: 2, start: 0, length: 12 * bar, ..Default::default() });
        s.playlist.push(Clip { pattern: 3, track: 3, start: 0, length: 4 * bar, ..Default::default() });
        s.automations.push(Automation {
            points: CowVector::from_vec(
                (0..=16)
                    .map(|i| AutomationPoint { tick: i as i64 * bar, value: i as f32 / 16.0, ..Default::default() })
                    .collect(),
            ),
            ..Default::default()
        });
        s.playlist_tracks[1].lanes.push(AutomationLane { automation: 0, height: 0 });
        s
    }

    #[test]
    fn delete_on_chosen_tracks() {
        let mut s = range_song();
        let before = s.clone();
        let bar = s.bar_ticks();
        let r = from_corners(8 * bar, 4 * bar, 2, 1, -1);
        assert_eq!((r.from, r.to), (4 * bar, 8 * bar));
        assert_eq!(r.tracks, vec![1, 2]);
        assert_eq!(r.lane_automation, -1);
        assert_eq!(lane_automations(&s, &r), vec![0]);
        assert_eq!(clear_range(&mut s, &r), 3); // (two clips and one lane)
        // track 0 and 3 are untouched
        assert_eq!(s.playlist.iter().filter(|c| c.track == 0).count(), 1);
        assert_eq!(s.playlist.iter().filter(|c| c.track == 3).count(), 1);
        // each cut track keeps a head and a tail
        for t in [1, 2] {
            let clips: Vec<&Clip> = s.playlist.iter().filter(|c| c.track == t).collect();
            assert_eq!(clips.len(), 2);
            assert_eq!((clips[0].start, clips[0].length), (0, 4 * bar));
            assert_eq!((clips[1].start, clips[1].length), (8 * bar, 4 * bar));
        }
        // the lane keeps its ramp outside and joins its edge values inside
        let lane = &s.automations[0];
        assert!((lane.value_at(2.0 * bar as f64) - before.automations[0].value_at(2.0 * bar as f64)).abs() < 1e-5);
        assert!((lane.value_at(6.0 * bar as f64) - 0.375).abs() < 1e-5);
        assert!(!lane.points.vec().iter().any(|p| p.tick > 4 * bar && p.tick < 8 * bar));
        // nothing in range: nothing changes
        let mut t = range_song();
        assert_eq!(clear_range(&mut t, &from_corners(20 * bar, 24 * bar, 0, 3, -1)), 0);
        assert_eq!(clear_range(&mut t, &Range::default()), 0);
    }

    #[test]
    fn copy_paste_duplicate() {
        let mut s = range_song();
        let bar = s.bar_ticks();
        let r = from_corners(4 * bar, 8 * bar, 1, 2, -1);
        let copy = copy_range(&s, &r);
        assert_eq!(copy.length, 4 * bar);
        assert_eq!(copy.track_count, 2);
        assert_eq!(copy.clips.len(), 2);
        assert_eq!(copy.lanes.len(), 1);
        assert_eq!((copy.clips[0].start, copy.clips[0].length), (0, 4 * bar));
        assert_eq!((copy.lanes[0].track, copy.lanes[0].automation), (0, 0));

        let mut skipped = -1;
        let pasted = paste_range(&mut s, 20 * bar, 1, &copy, Some(&mut skipped));
        assert_eq!(skipped, 0);
        assert_eq!((pasted.from, pasted.to), (20 * bar, 24 * bar));
        assert_eq!(pasted.tracks, vec![1, 2]);
        assert_eq!(s.playlist.iter().filter(|c| c.track == 1 && c.start == 20 * bar).count(), 1);
        assert!((s.automations[0].value_at(22.0 * bar as f64) - 0.375).abs() < 1e-5);

        // one track lower: the clips move, the lane of track 1 has no place
        let mut t = range_song();
        let mut skipped = -1;
        paste_range(&mut t, 0, 2, &copy, Some(&mut skipped));
        assert_eq!(skipped, 1);
        assert_eq!(t.playlist.iter().filter(|c| c.track == 3).count(), 1);
        assert_eq!(t.automations[0].points, range_song().automations[0].points);

        // duplicate: repeated right after itself
        let mut d = range_song();
        let next = duplicate_range(&mut d, &r);
        assert_eq!((next.from, next.to), (8 * bar, 12 * bar));
        assert_eq!(next.tracks, r.tracks);
        assert_eq!(d.playlist.iter().filter(|c| c.track == 1).count(), 2);
    }

    #[test]
    fn split_move_and_render() {
        let mut s = range_song();
        let bar = s.bar_ticks();
        let r = from_corners(4 * bar, 8 * bar, 1, 2, -1);
        assert_eq!(split_at_range(&mut s, &r), 4);
        assert_eq!(s.playlist.iter().filter(|c| c.track == 1).count(), 3);
        assert_eq!(split_at_range(&mut s, &r), 0); // (already cut there)

        let mut m = range_song();
        let moved = move_range(&mut m, &r, 8 * bar, 0);
        assert_eq!((moved.from, moved.to), (12 * bar, 16 * bar));
        assert!((m.automations[0].value_at(14.0 * bar as f64) - 0.375).abs() < 1e-5);

        let mut down = range_song();
        let lower = move_range(&mut down, &r, 0, 1);
        assert_eq!(lower.tracks, vec![2, 3]);
        assert_eq!(down.automations[0].points, range_song().automations[0].points);

        // one lane only: its curve, no clip
        let mut l = range_song();
        let lane_only = from_corners(4 * bar, 8 * bar, 1, 1, 0);
        assert_eq!(lane_only.lane_automation, 0);
        assert_eq!(from_corners(4 * bar, 8 * bar, 0, 1, 0).lane_automation, -1);
        assert_eq!(clear_range(&mut l, &lane_only), 1);
        assert_eq!(split_at_range(&mut l, &lane_only), 0);
        let lane_copy = copy_range(&range_song(), &lane_only);
        assert!(lane_copy.clips.is_empty());
        assert_eq!(lane_copy.lanes.len(), 1);

        // render: the range's playing clips
        let mut q = range_song();
        q.playlist.edit()[2].muted = true;
        let clips = render_clips(&q, &r);
        assert_eq!(clips.len(), 1);
        assert_eq!(q.playlist[clips[0] as usize].track, 1);
        assert!(!pattern_layout_on());
        set_pattern_layout_on(true);
        assert!(pattern_layout_on());
        set_pattern_layout_on(false);
    }
}

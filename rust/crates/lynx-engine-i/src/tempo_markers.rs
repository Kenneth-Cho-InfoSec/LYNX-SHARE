//! Tempo markers on the Playlist ruler (round 190hq, slice B11).
//! Port of `core/TempoMarkers.h`.
//!
//! The markers ARE a tempo automation clip, so they write the tempo map every other part of LYNX
//! already plays (`core/TempoMap.h`): one automation flagged `tempoMarkers`, one clip of it from
//! the song's start, a point per marker. The first point (tick 0) is the tempo before the first
//! marker; each marker's point holds its tempo until the next (FL's Hold curve), or the segment
//! before it ramps into it ("glide", a straight Single curve). After the clip's end the last tempo
//! holds, as after any tempo clip. Older LYNX releases, the .flp export and FL itself read the
//! clip as a plain tempo automation clip, so a project plays the same there.

use lynx_core::flcurve;
use lynx_core::song::automation::{
    tempo_from_value, value_from_tempo, Automation, AutomationPoint, AutomationTarget, AutomationTargetKind, MAX_TEMPO,
    MIN_TEMPO,
};
use lynx_core::song::clip::{Clip, ClipKind};
use lynx_core::song::playlistops::trackmodes;
use lynx_core::song::song::Song;

/// `ppq`: ticks per quarter note (re-exported for the tests and callers).
pub use lynx_core::song::meter::PPQ;

/// The largest / smallest tempo the markers clamp to (FL's 10…522).
pub const MAX_TEMPO_BPM: f64 = MAX_TEMPO;
pub const MIN_TEMPO_BPM: f64 = MIN_TEMPO;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mark {
    pub tick: i64, // song position
    pub bpm: f64,
    pub glide: bool, // the tempo ramps from the previous marker into this one
}

impl Default for Mark {
    fn default() -> Self {
        Self { tick: 0, bpm: 120.0, glide: false }
    }
}

// The automation that holds the markers, or −1.
pub fn automation_index(song: &Song) -> i32 {
    for i in 0..song.automations.len() {
        let a = &song.automations[i];
        if a.tempo_markers && a.target.kind == AutomationTargetKind::Tempo {
            return i as i32;
        }
    }
    -1
}

// Its clip in the current arrangement, or None.
pub fn clip_of(song: &Song, automation: i32) -> Option<&Clip> {
    song.playlist
        .iter()
        .find(|c| c.kind == ClipKind::Automation && c.automation == automation)
}

pub fn clip_of_mut(song: &mut Song, automation: i32) -> Option<&mut Clip> {
    song.playlist
        .edit()
        .iter_mut()
        .find(|c| c.kind == ClipKind::Automation && c.automation == automation)
}

// The markers (song positions, sorted), without the start point; empty when there are none.
pub fn list(song: &Song) -> Vec<Mark> {
    let mut out = Vec::new();
    let a = automation_index(song);
    let clip = if a >= 0 { clip_of(song, a) } else { None };
    let Some(clip) = clip else {
        return out;
    };
    let points = &song.automations[a as usize].points;
    for i in 1..points.len() {
        out.push(Mark {
            tick: clip.start - clip.offset + points[i].tick,
            bpm: tempo_from_value(points[i].value),
            glide: points[i - 1].mode != flcurve::HOLD as u8,
        });
    }
    out
}

// The tempo before the first marker (the start point), or the song's tempo without markers.
pub fn start_tempo(song: &Song) -> f64 {
    let a = automation_index(song);
    if a < 0 || song.automations[a as usize].points.is_empty() {
        return song.bpm;
    }
    tempo_from_value(song.automations[a as usize].points[0].value)
}

pub mod detail {
    use super::*;

    pub fn clamp_tempo(bpm: f64) -> f64 {
        bpm.clamp(MIN_TEMPO, MAX_TEMPO)
    }

    // The clip reaches one bar past the last marker (the tempo then holds anyway; the bar keeps
    // the last tag on the clip).
    pub fn fit_clip(song: &mut Song, a: i32) {
        if a < 0 {
            return;
        }
        let last = {
            let points = &song.automations[a as usize].points;
            points.back().map_or(0, |p| p.tick)
        };
        let bar = song.bar_ticks();
        if let Some(clip) = clip_of_mut(song, a) {
            clip.offset = 0;
            clip.length = bar.max(last + bar);
        }
    }

    // the segment that ends at point `i` (≥ 1): Hold, or a straight ramp
    pub fn set_segment(points: &mut lynx_core::cowvector::CowVector<AutomationPoint>, i: usize, glide: bool) {
        if i == 0 || i >= points.len() {
            return;
        }
        let v = points.edit();
        v[i - 1].mode = if glide { flcurve::SINGLE_CURVE as u8 } else { flcurve::HOLD as u8 };
        v[i - 1].tension = 0.0;
    }

    pub fn sort_points(points: &mut lynx_core::cowvector::CowVector<AutomationPoint>) {
        let v = points.edit();
        if !v.is_empty() {
            v[1..].sort_by(|x, y| x.tick.cmp(&y.tick));
        }
    }
}

use detail::clamp_tempo;

// The markers' automation and clip, made when missing: a clip at the song's start on the first
// free Playlist track, starting at the song's tempo. Returns the automation's index.
pub fn ensure(song: &mut Song) -> i32 {
    let a = automation_index(song);
    if a >= 0 {
        if clip_of(song, a).is_none() {
            // (its clip was deleted: put it back at the start)
            let track = trackmodes::first_free_track(song).max(0);
            let mut c = Clip::default();
            c.kind = ClipKind::Automation;
            c.automation = a;
            c.track = track;
            song.playlist.push(c);
            detail::fit_clip(song, a);
        }
        return a;
    }
    let mut a = Automation::default();
    a.name = "Tempo markers".into();
    a.target = AutomationTarget { kind: AutomationTargetKind::Tempo, index: 0, slot: 0, param: 0 };
    a.tempo_markers = true;
    let start = AutomationPoint { tick: 0, value: value_from_tempo(clamp_tempo(song.bpm)), mode: flcurve::HOLD as u8, ..Default::default() };
    a.points.push(start);
    song.automations.push(a);
    let index = song.automations.len() as i32 - 1;
    let track = trackmodes::first_free_track(song).max(0);
    let mut c = Clip::default();
    c.kind = ClipKind::Automation;
    c.automation = index;
    c.track = track;
    c.start = 0;
    song.playlist.push(c);
    detail::fit_clip(song, index);
    index
}

// A tempo change at `tick` (a marker already there takes the new tempo). Returns the marker's
// index in `list()`.
pub fn add(song: &mut Song, tick: i64, bpm: f64, glide: bool) -> i32 {
    let a = ensure(song);
    let clip_offset = clip_of(song, a).map_or(0, |c| c.start - c.offset);
    let at = (tick - clip_offset).max(0);
    let value = value_from_tempo(clamp_tempo(bpm));
    let index = {
        let points = &mut song.automations[a as usize].points;
        if at == 0 {
            // on the song's start: the start tempo
            points.edit()[0].value = value;
            return -1;
        }
        let mut found = (1..points.len()).find(|&i| points[i].tick == at);
        if found.is_none() {
            points.push(AutomationPoint { tick: at, value, mode: flcurve::HOLD as u8, ..Default::default() });
            detail::sort_points(points);
            found = (1..points.len()).find(|&i| points[i].tick == at);
        }
        let i = found.unwrap_or(0);
        points.edit()[i].value = value;
        detail::set_segment(points, i, glide);
        // the segment after it keeps its own mode; a new last point holds
        if i + 1 == points.len() {
            points.edit()[i].mode = flcurve::HOLD as u8;
        }
        i
    };
    detail::fit_clip(song, a);
    index as i32 - 1
}

pub fn valid(song: &Song, marker: i32) -> bool {
    let a = automation_index(song);
    a >= 0 && marker >= 0 && marker + 1 < song.automations[a as usize].points.len() as i32
}

pub fn set_tempo(song: &mut Song, marker: i32, bpm: f64) {
    if !valid(song, marker) {
        return;
    }
    let a = automation_index(song);
    let points = &mut song.automations[a as usize].points;
    points.edit()[(marker + 1) as usize].value = value_from_tempo(clamp_tempo(bpm));
}

pub fn set_start_tempo(song: &mut Song, bpm: f64) {
    let a = automation_index(song);
    if a >= 0 && !song.automations[a as usize].points.is_empty() {
        let points = &mut song.automations[a as usize].points;
        points.edit()[0].value = value_from_tempo(clamp_tempo(bpm));
    }
}

pub fn set_glide(song: &mut Song, marker: i32, glide: bool) {
    if !valid(song, marker) {
        return;
    }
    let a = automation_index(song);
    let points = &mut song.automations[a as usize].points;
    detail::set_segment(points, (marker + 1) as usize, glide);
}

// Moves a marker to `tick` (after the song's start; onto another marker: it takes that one's
// place). Returns its new index in `list()`.
pub fn move_marker(song: &mut Song, marker: i32, tick: i64) -> i32 {
    if !valid(song, marker) {
        return marker;
    }
    let a = automation_index(song);
    let clip_offset = clip_of(song, a).map_or(0, |c| c.start - c.offset);
    let at = (tick - clip_offset).max(1);
    let new_index = {
        let points = &mut song.automations[a as usize].points;
        let moved = points[(marker + 1) as usize];
        let glide = points[marker as usize].mode != flcurve::HOLD as u8;
        let next_glide = (marker as usize + 2) < points.len() && points[(marker + 1) as usize].mode != flcurve::HOLD as u8;
        points.erase((marker + 1) as usize);
        // (the segment that ended at it now ends at the next marker, with that marker's own glide)
        if (marker as usize + 1) < points.len() {
            detail::set_segment(points, marker as usize + 1, next_glide);
        }
        {
            let v = points.edit();
            let mut i = 1;
            while i < v.len() {
                if v[i].tick == at {
                    v.remove(i);
                } else {
                    i += 1;
                }
            }
        }
        let mut p = moved;
        p.tick = at;
        points.push(p);
        detail::sort_points(points);
        let i = (1..points.len()).find(|&i| points[i].tick == at).unwrap_or(0);
        detail::set_segment(points, i, glide);
        if i + 1 == points.len() {
            points.edit()[i].mode = flcurve::HOLD as u8;
        }
        i
    };
    detail::fit_clip(song, a);
    new_index as i32 - 1
}

// Removes a marker; the last one takes the automation and its clip away (the song's tempo is
// then the start tempo).
pub fn remove(song: &mut Song, marker: i32) {
    if !valid(song, marker) {
        return;
    }
    let a = automation_index(song);
    let bpm = {
        let points = &mut song.automations[a as usize].points;
        let next_glide = (marker as usize + 2) < points.len() && points[(marker + 1) as usize].mode != flcurve::HOLD as u8;
        points.erase((marker + 1) as usize);
        if (marker as usize + 1) < points.len() {
            // (the next marker keeps its own glide)
            detail::set_segment(points, marker as usize + 1, next_glide);
        }
        if points.len() <= 1 {
            let value = points.front().map_or_else(|| value_from_tempo(song.bpm), |p| p.value);
            Some(tempo_from_value(value))
        } else {
            points.edit().last_mut().unwrap().mode = flcurve::HOLD as u8;
            None
        }
    };
    match bpm {
        Some(bpm) => {
            song.bpm = bpm;
            song.remove_automation(a);
        }
        None => detail::fit_clip(song, a),
    }
}

// The marker whose tag is nearest `tick` within `slack` ticks, or −1.
pub fn near(song: &Song, tick: i64, slack: i64) -> i32 {
    let marks = list(song);
    let mut best = -1;
    let mut distance = slack + 1;
    for (i, m) in marks.iter().enumerate() {
        let d = (m.tick - tick).abs();
        if d < distance {
            distance = d;
            best = i as i32;
        }
    }
    best
}

// "128 BPM", "92.5 BPM" (the tag's text: at most two decimals, no trailing zeros)
pub fn tempo_text(bpm: f64) -> String {
    let mut s = format!("{bpm:.2}");
    while s.ends_with('0') {
        s.pop();
    }
    if s.ends_with('.') {
        s.pop();
    }
    s + " BPM"
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::project::PlayMode;
    use lynx_core::song::tempomap;

    // tests/TempoMarkers190hqTests.inc: tempomarkers190hq_edit_the_tempo_map
    #[test]
    fn edit_the_tempo_map() {
        let mut s = Song::default();
        s.bpm = 120.0;
        s.mode = PlayMode::Song;
        assert!(list(&s).is_empty() && automation_index(&s) < 0);

        // a marker at bar 2 (90 BPM), one at bar 3 gliding up to 140: one tempo automation,
        // one clip from the song's start
        assert_eq!(add(&mut s, 4 * PPQ, 90.0, false), 0);
        assert_eq!(add(&mut s, 8 * PPQ, 140.0, true), 1);
        let a = automation_index(&s);
        assert_eq!(a, 0);
        assert_eq!(s.automations.len(), 1);
        assert!(s.automations[0].tempo_markers);
        assert_eq!(s.automations[0].points.len(), 3);
        let clip = clip_of(&s, a).expect("clip");
        assert_eq!(clip.start, 0);
        assert_eq!(clip.length, 8 * PPQ + s.bar_ticks());
        let mut marks = list(&s);
        assert_eq!(marks.len(), 2);
        assert_eq!(marks[0], Mark { tick: 4 * PPQ, bpm: marks[0].bpm, glide: false });
        assert!(marks[1].glide);
        assert!((marks[0].bpm - 90.0).abs() < 0.01);
        assert!((marks[1].bpm - 140.0).abs() < 0.01);
        assert!((start_tempo(&s) - 120.0).abs() < 0.01);

        // the tempo map: 120 to bar 2, then a straight ramp from 90 into the gliding 140 at
        // bar 3, then 140 for ever
        assert!((s.tempo_at(2.0 * PPQ as f64) - 120.0).abs() < 0.01);
        assert!((s.tempo_at(4.0 * PPQ as f64) - 90.0).abs() < 0.01);
        assert!((s.tempo_at(6.0 * PPQ as f64) - 115.0).abs() < 0.5);
        assert!((s.tempo_at(100.0 * PPQ as f64) - 140.0).abs() < 0.01);
        assert!(tempomap::active(&s));

        // the same tick again: that marker takes the new tempo; tick 0 is the start tempo
        assert_eq!(add(&mut s, 4 * PPQ, 100.0, false), 0);
        assert_eq!(list(&s).len(), 2);
        assert_eq!(add(&mut s, 0, 110.0, false), -1);
        assert!((start_tempo(&s) - 110.0).abs() < 0.01);

        // moving the 140 marker before the first one: the list stays sorted and it keeps its
        // glide; the one it passed keeps its own
        assert_eq!(move_marker(&mut s, 1, 2 * PPQ), 0);
        marks = list(&s);
        assert_eq!(marks.len(), 2);
        assert_eq!(marks[0].tick, 2 * PPQ);
        assert!(marks[0].glide);
        assert!((marks[0].bpm - 140.0).abs() < 0.01);
        assert_eq!(marks[1].tick, 4 * PPQ);
        assert!(!marks[1].glide);
        assert!((marks[1].bpm - 100.0).abs() < 0.01);
        assert_eq!(clip_of(&s, a).unwrap().length, 4 * PPQ + s.bar_ticks());

        // glide on / off, a tempo typed in (clamped to FL's 10…522)
        set_glide(&mut s, 0, false);
        set_tempo(&mut s, 1, 9000.0);
        marks = list(&s);
        assert!(!marks[0].glide);
        assert!((marks[1].bpm - MAX_TEMPO).abs() < 0.01);
        assert_eq!(near(&s, 4 * PPQ + 10, 20), 1);
        assert_eq!(near(&s, 3 * PPQ, 20), -1);

        // removing every marker takes the automation and its clip away; the song keeps the
        // start tempo
        remove(&mut s, 0);
        remove(&mut s, 0);
        assert!(automation_index(&s) < 0);
        assert!(s.automations.is_empty());
        assert!(s.playlist.is_empty());
        assert!((s.bpm - 110.0).abs() < 0.01);
        assert!(!tempomap::active(&s));

        // another automation before the markers' one is renumbered with it when it goes
        let mut other = Automation::default();
        other.target = AutomationTarget { kind: AutomationTargetKind::MixerVolume, index: 1, slot: 0, param: 0 };
        s.automations.push(other);
        add(&mut s, PPQ, 80.0, false);
        assert_eq!(automation_index(&s), 1);
        assert!(clip_of(&s, 1).is_some());
        remove(&mut s, 0);
        assert_eq!(s.automations.len(), 1);
        assert!(s.playlist.is_empty());

        // a deleted clip comes back with the next marker
        add(&mut s, PPQ, 80.0, false);
        s.playlist.clear();
        assert!(list(&s).is_empty());
        add(&mut s, 2 * PPQ, 70.0, false);
        assert_eq!(list(&s).len(), 2);

        assert_eq!(tempo_text(128.0), "128 BPM");
        assert_eq!(tempo_text(92.5), "92.5 BPM");
        assert_eq!(tempo_text(99.126), "99.13 BPM");
    }

    #[test]
    fn start_tempo_clamps_and_remove_keeps_the_last_tempo() {
        let mut s = Song::default();
        s.bpm = 120.0;
        add(&mut s, PPQ, 300.0, false);
        set_start_tempo(&mut s, 1.0);
        assert!((start_tempo(&s) - MIN_TEMPO).abs() < 0.01);
        // removing the only marker leaves the front tempo on the song
        remove(&mut s, 0);
        assert!((s.bpm - MIN_TEMPO).abs() < 0.01);
        assert!(s.automations.is_empty());
    }

    // The glide segment: a marker's glide is the curve of the segment that ends at it, so it
    // changes both the flag in `list()` and the tempo map's ramp.
    #[test]
    fn glide_segments_toggle_the_ramp_before_a_marker() {
        let mut s = Song::default();
        s.bpm = 120.0;
        s.mode = PlayMode::Song;
        add(&mut s, 4 * PPQ, 90.0, false);
        add(&mut s, 8 * PPQ, 140.0, true);
        let mut marks = list(&s);
        assert!(!marks[0].glide && marks[1].glide);
        // a gliding 140 ramps from 90; halfway is 115
        assert!((s.tempo_at(6.0 * PPQ as f64) - 115.0).abs() < 0.5);

        set_glide(&mut s, 1, false);
        marks = list(&s);
        assert!(!marks[1].glide);
        assert!((s.tempo_at(6.0 * PPQ as f64) - 90.0).abs() < 0.01); // holds now

        // glide on the first marker ramps from the start tempo (120) into 90
        set_glide(&mut s, 0, true);
        marks = list(&s);
        assert!(marks[0].glide);
        assert!((s.tempo_at(2.0 * PPQ as f64) - 105.0).abs() < 1.0);

        // the start point has no segment before it, and an out-of-range marker is ignored
        set_glide(&mut s, -1, true);
        set_glide(&mut s, 9, true);
        assert_eq!(list(&s), marks);
    }

    // The clip reaches one bar past the last marker; a move refits it, and fit resets an offset.
    #[test]
    fn clip_fit_follows_the_last_marker() {
        let mut s = Song::default();
        s.bpm = 120.0;
        add(&mut s, 4 * PPQ, 90.0, false);
        let a = automation_index(&s);
        let bar = s.bar_ticks();
        assert_eq!(clip_of(&s, a).unwrap().length, 4 * PPQ + bar);

        move_marker(&mut s, 0, 12 * PPQ);
        assert_eq!(clip_of(&s, a).unwrap().length, 12 * PPQ + bar);

        if let Some(c) = clip_of_mut(&mut s, a) {
            c.offset = 7;
        }
        detail::fit_clip(&mut s, a);
        let c = clip_of(&s, a).unwrap();
        assert_eq!((c.offset, c.length), (0, 12 * PPQ + bar));

        // a negative automation index changes nothing
        detail::fit_clip(&mut s, -1);
        assert_eq!(clip_of(&s, a).unwrap().length, 12 * PPQ + bar);
    }

    // Nearest tag: exact, on the slack boundary, a tie (the earlier marker wins) and none.
    #[test]
    fn nearest_marker_respects_slack_and_ties() {
        let mut s = Song::default();
        s.bpm = 120.0;
        assert_eq!(near(&s, 0, 100), -1); // no markers
        add(&mut s, 4 * PPQ, 90.0, false);
        add(&mut s, 8 * PPQ, 100.0, false);
        assert_eq!(near(&s, 4 * PPQ, 0), 0);
        assert_eq!(near(&s, 4 * PPQ + 20, 20), 0); // exactly slack away still counts
        assert_eq!(near(&s, 4 * PPQ + 21, 20), -1);
        assert_eq!(near(&s, 6 * PPQ, 2 * PPQ + 1), 0); // equidistant: the earlier marker
        assert_eq!(near(&s, 6 * PPQ, 2 * PPQ), 0);
        assert_eq!(near(&s, 8 * PPQ - 5, 5), 1);
    }

    #[test]
    fn tempo_text_drops_trailing_zeros() {
        assert_eq!(tempo_text(128.0), "128 BPM");
        assert_eq!(tempo_text(92.5), "92.5 BPM");
        assert_eq!(tempo_text(99.126), "99.13 BPM");
        assert_eq!(tempo_text(120.0), "120 BPM");
        assert_eq!(tempo_text(MIN_TEMPO), "10 BPM");
        assert_eq!(tempo_text(99.999), "100 BPM"); // rounds up, then the zeros go
    }

    // Move clamps to tick 1 (never the start point), lands on another marker by replacing it,
    // and an invalid marker is a no-op. Remove keeps the next marker's own glide.
    #[test]
    fn move_and_remove_edges() {
        let mut s = Song::default();
        s.bpm = 120.0;
        assert_eq!(move_marker(&mut s, 0, 4 * PPQ), 0); // invalid: returns the marker
        remove(&mut s, 0); // invalid: no-op
        assert!(s.automations.is_empty());

        add(&mut s, 4 * PPQ, 90.0, false);
        assert_eq!(move_marker(&mut s, 0, 0), 0);
        let marks = list(&s);
        assert_eq!(marks.len(), 1);
        assert_eq!(marks[0].tick, 1); // clamped after the start point

        move_marker(&mut s, 0, 4 * PPQ);
        add(&mut s, 8 * PPQ, 140.0, false);
        assert_eq!(move_marker(&mut s, 1, 4 * PPQ), 0); // onto the first: one marker left
        let marks = list(&s);
        assert_eq!(marks.len(), 1);
        assert_eq!(marks[0].tick, 4 * PPQ);
        assert!((marks[0].bpm - 140.0).abs() < 0.01);

        add(&mut s, 6 * PPQ, 100.0, false);
        add(&mut s, 10 * PPQ, 110.0, true);
        remove(&mut s, 1); // the middle one; the gliding next keeps its glide
        let marks = list(&s);
        assert_eq!(marks.len(), 2);
        assert_eq!(marks[1].tick, 10 * PPQ);
        assert!(marks[1].glide);

        remove(&mut s, 1); // the last one; the tempo list is down to one
        assert_eq!(list(&s).len(), 1);
        remove(&mut s, 0); // the last marker takes the automation away
        assert!(automation_index(&s) < 0);
        assert!(s.automations.is_empty() && s.playlist.is_empty());
        assert!((s.bpm - 120.0).abs() < 0.01); // the start tempo stays on the song
    }

    // The pure setup of tempomarkers190hq_resampled_audio_stays_on_the_beat: markers at beat 2
    // (150) and beat 5 (100) over a 120 BPM song. Without glide each tempo holds until the next
    // marker, so the stretched clip's beats land in the right tempo regions.
    #[test]
    fn markers_hold_their_tempo_between_points() {
        let mut s = Song::default();
        s.bpm = 120.0;
        s.mode = PlayMode::Song;
        add(&mut s, 2 * PPQ, 150.0, false);
        add(&mut s, 5 * PPQ, 100.0, false);
        assert!((start_tempo(&s) - 120.0).abs() < 0.01);
        assert_eq!(list(&s).len(), 2);
        assert!((s.tempo_at(0.0) - 120.0).abs() < 0.01);
        assert!((s.tempo_at(1.5 * PPQ as f64) - 120.0).abs() < 0.01);
        assert!((s.tempo_at(2.0 * PPQ as f64) - 150.0).abs() < 0.01);
        assert!((s.tempo_at(4.0 * PPQ as f64) - 150.0).abs() < 0.01);
        assert!((s.tempo_at(5.0 * PPQ as f64) - 100.0).abs() < 0.01);
        assert!((s.tempo_at(8.0 * PPQ as f64) - 100.0).abs() < 0.01);
        assert!(tempomap::active(&s));
    }

    // The pure setup of tempomarkers190hq_a_launched_scene_tempo_holds_the_markers: a marker at
    // tick 0 is the start tempo, not a list marker; the marker at bar 1 then rules the map.
    #[test]
    fn a_marker_at_zero_sets_the_start_tempo() {
        let mut s = Song::default();
        s.bpm = 120.0;
        s.mode = PlayMode::Song;
        assert_eq!(add(&mut s, 0, 120.0, false), -1);
        assert_eq!(add(&mut s, PPQ, 90.0, false), 0);
        let marks = list(&s);
        assert_eq!(marks.len(), 1);
        assert_eq!(marks[0].tick, PPQ);
        assert!((start_tempo(&s) - 120.0).abs() < 0.01);
        assert!((s.tempo_at(0.0) - 120.0).abs() < 0.01);
        assert!((s.tempo_at(PPQ as f64) - 90.0).abs() < 0.01);
        assert!((s.tempo_at(2.0 * PPQ as f64) - 90.0).abs() < 0.01);
    }
}

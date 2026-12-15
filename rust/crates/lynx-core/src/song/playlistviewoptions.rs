//! Three Playlist view options (LYNX extras, round 190jq; FL's look and behaviour stay the
//! default): the draggable track header width, the pointer-click switch, and automation clips
//! drawn as foldable child lanes under the track that owns their control (`cliplanes`), plus
//! round PR #344's pattern-clip-open extra. Port of `src/core/PlaylistViewOptions.h`.
//!
//! `cliplanes::owner_of_track` uses `laneview::owner_track` (`core/LaneView.h`).

use super::automation::AutomationTarget;
use super::clip::{Clip, ClipKind};
use super::links::PlaylistTrackMode;
use super::noteedit;
use super::song::Song;

// The editors' tools (the strip in their toolbar), from `core/EditorGestures.h` — only the enum
// type; the gesture grammar itself is not ported here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditTool {
    Pencil,    // add, move and resize (the default gestures)
    Brush,     // drag lays a run of notes / clips
    DrumPaint, // Piano Roll only: drag lays one short note per grid cell
    Eraser,    // click or drag deletes
    Mute,      // click or drag mutes / unmutes
    Knife,     // drag a line to cut through notes / clips; a click cuts at the cursor
    Lasso,     // click selects, drag draws a selection box (Shift adds)
    Zoom,      // drag a range to zoom into it; a click zooms back out
    Listen,    // click or drag to hear notes (Piano Roll) or play from there (Playlist)
    Slip,      // Playlist only: drag inside a clip to move its content under it
}

pub mod headerwidth {
    use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

    static DRAGGABLE: AtomicBool = AtomicBool::new(false);
    static EXTRA: AtomicI32 = AtomicI32::new(0);

    pub const MAX_EXTRA: i32 = 360;
    // The grip: 1 px of the selection strip and 3 px of the arrangement past the column's right edge.
    pub const GRIP_INSIDE: i32 = 1;
    pub const GRIP_OUTSIDE: i32 = 3;

    pub fn draggable() -> bool {
        DRAGGABLE.load(Ordering::Relaxed)
    }
    pub fn set_draggable(on: bool) {
        DRAGGABLE.store(on, Ordering::Relaxed);
    }
    pub fn extra() -> i32 {
        EXTRA.load(Ordering::Relaxed)
    }
    pub fn set_extra(px: i32) {
        EXTRA.store(px, Ordering::Relaxed);
    }

    pub fn clamp_extra(px: i32) -> i32 {
        px.clamp(0, MAX_EXTRA)
    }

    // The column's width for a layout whose own width is `base`.
    pub fn width_of(base: i32) -> i32 {
        if draggable() {
            base + clamp_extra(extra())
        } else {
            base
        }
    }

    pub fn on_grip(x: i32, header_width: i32) -> bool {
        draggable() && x >= header_width - GRIP_INSIDE && x < header_width + GRIP_OUTSIDE
    }

    // A drag that started with `start_extra` and moved `dx` px; the column never takes more than
    // half of the Playlist.
    pub fn dragged(start_extra: i32, dx: i32, base: i32, playlist_width: i32) -> i32 {
        let most = MAX_EXTRA.min(playlist_width / 2 - base).max(0);
        (start_extra + dx).clamp(0, most)
    }
}

pub mod pointerclick {
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::EditTool;

    static BUTTON_SHOWN: AtomicBool = AtomicBool::new(false);
    static ON: AtomicBool = AtomicBool::new(false);

    pub fn button_shown() -> bool {
        BUTTON_SHOWN.load(Ordering::Relaxed)
    }
    pub fn on() -> bool {
        ON.load(Ordering::Relaxed)
    }

    // Turning the extra on shows the switch, lit; turning it off hides it and ends the mode.
    pub fn set_button_shown(shown: bool) {
        BUTTON_SHOWN.store(shown, Ordering::Relaxed);
        ON.store(shown, Ordering::Relaxed);
    }

    // The switch (toolbar button, Playlist menu, key): on also shows the button.
    pub fn set_on(value: bool) {
        ON.store(value, Ordering::Relaxed);
        if value {
            BUTTON_SHOWN.store(true, Ordering::Relaxed);
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum EmptyPress {
        Place,
        Pointer,
    }

    // A left press on an empty spot of the arrangement (no clip, no Ctrl / Shift: those select in
    // every tool).
    pub fn on_empty(switch_on: bool, tool: EditTool, clicks: i32) -> EmptyPress {
        if !switch_on || (tool != EditTool::Pencil && tool != EditTool::Brush) {
            return EmptyPress::Place;
        }
        if clicks >= 2 {
            EmptyPress::Place
        } else {
            EmptyPress::Pointer
        }
    }
}

pub mod cliplanes {
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::super::automation::{AutomationTarget, AutomationTargetKind};
    use super::super::clip::{Clip, ClipKind};
    use super::super::links::PlaylistTrackMode;
    use super::super::noteedit;
    use super::super::song::Song;

    static PATTERN_ON: AtomicBool = AtomicBool::new(false); // clipLanesPattern (FL: clips on own tracks)
    static LIVE_ON: AtomicBool = AtomicBool::new(true); // clipLanesLive (Live: lanes under each track)
    static FOLDED_ON_OPEN: AtomicBool = AtomicBool::new(false); // clipLanesFoldedLive (round 190oo)

    pub fn pattern_on() -> bool {
        PATTERN_ON.load(Ordering::Relaxed)
    }
    pub fn set_pattern_on(on: bool) {
        PATTERN_ON.store(on, Ordering::Relaxed);
    }
    pub fn live_on() -> bool {
        LIVE_ON.load(Ordering::Relaxed)
    }
    pub fn set_live_on(on: bool) {
        LIVE_ON.store(on, Ordering::Relaxed);
    }
    pub fn folded_on_open() -> bool {
        FOLDED_ON_OPEN.load(Ordering::Relaxed)
    }
    pub fn set_folded_on_open(on: bool) {
        FOLDED_ON_OPEN.store(on, Ordering::Relaxed);
    }

    pub fn shown_in(clip_launch: bool, simple: bool) -> bool {
        !simple && if clip_launch { live_on() } else { pattern_on() }
    }

    pub fn set_shown_in(clip_launch: bool, value: bool) {
        if clip_launch {
            set_live_on(value);
        } else {
            set_pattern_on(value);
        }
    }

    // The rows as drawn: `order[row]` = the track on that row, `row_of[track]` = its row,
    // `owner[track]` = the track it is drawn under as a lane (-1: an ordinary row),
    // `children[track]` = how many lanes are drawn under it.
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct Projection {
        pub order: Vec<i32>,
        pub row_of: Vec<i32>,
        pub owner: Vec<i32>,
        pub children: Vec<i32>,
    }

    impl Projection {
        pub fn any(&self) -> bool {
            self.owner.iter().any(|&o| o >= 0)
        }
        pub fn is_child(&self, track: i32) -> bool {
            track >= 0 && (track as usize) < self.owner.len() && self.owner[track as usize] >= 0
        }
        pub fn owner_of(&self, track: i32) -> i32 {
            if self.is_child(track) {
                self.owner[track as usize]
            } else {
                -1
            }
        }
        pub fn child_count(&self, track: i32) -> i32 {
            if track >= 0 && (track as usize) < self.children.len() {
                self.children[track as usize]
            } else {
                0
            }
        }
        pub fn row(&self, track: i32) -> i32 {
            if track >= 0 && (track as usize) < self.row_of.len() {
                self.row_of[track as usize]
            } else {
                track
            }
        }
        pub fn track_at(&self, r: i32) -> i32 {
            if r >= 0 && (r as usize) < self.order.len() {
                self.order[r as usize]
            } else {
                r
            }
        }
    }

    // The owner a track is drawn under: every clip of the track's arrangement is an automation
    // clip (not a live recording), and all their controls belong to the same other track. Group
    // headers, grouped tracks and instrument / audio tracks stay where they are. -1: none.
    // `owner_cache` holds -2 (uncomputed) or the owner per automation.
    pub fn owner_of_track(song: &Song, track: i32, owner_cache: &mut Vec<i32>) -> i32 {
        if track < 0 {
            return -1;
        }
        if let Some(t) = song.playlist_tracks.get(track as usize) {
            if t.grouped || t.mode != PlaylistTrackMode::Unassigned {
                return -1;
            }
        }
        if noteedit::is_group_header(song, track) {
            return -1;
        }
        let mut owner = -1;
        let mut any = false;
        for c in song.playlist.as_slice() {
            if c.track != track || c.grid_slot >= 0 {
                continue;
            }
            if c.kind != ClipKind::Automation || c.automation < 0 || (c.automation as usize) >= song.automations.size() {
                return -1;
            }
            let cached = &mut owner_cache[c.automation as usize];
            if *cached == -2 {
                let a = &song.automations.as_slice()[c.automation as usize];
                *cached = if a.is_live() { -1 } else { super::super::laneview::owner_track(song, &a.target) };
            }
            let cached = *cached;
            if cached < 0 || cached == track || (any && cached != owner) {
                return -1;
            }
            owner = cached;
            any = true;
        }
        if any {
            owner
        } else {
            -1
        }
    }

    // The projection of `tracks` rows. Off (`on` false) or nothing to move: every track on its
    // own row.
    pub fn project(song: &Song, tracks: i32, on: bool) -> Projection {
        let tracks = tracks.max(0);
        let mut p = Projection {
            order: (0..tracks).collect(),
            row_of: (0..tracks).collect(),
            owner: vec![-1; tracks as usize],
            children: vec![0; tracks as usize],
        };
        if !on || tracks == 0 {
            return p;
        }
        let mut cache = vec![-2; song.automations.size()];
        let mut wanted = vec![-1; tracks as usize];
        let mut any_wanted = false;
        for t in 0..tracks {
            let o = owner_of_track(song, t, &mut cache);
            if o >= 0 && o < tracks {
                wanted[t as usize] = o;
                any_wanted = true;
            }
        }
        if !any_wanted {
            return p;
        }
        // One level: a track that is itself drawn as a lane holds no lanes (its would-be children
        // stay where they are).
        for t in 0..tracks as usize {
            let o = wanted[t];
            if o >= 0 && wanted[o as usize] < 0 {
                p.owner[t] = o;
                p.children[o as usize] += 1;
            }
        }
        let mut r = 0;
        for t in 0..tracks {
            if p.owner[t as usize] >= 0 {
                continue;
            }
            p.order[r] = t;
            r += 1;
            if p.children[t as usize] > 0 {
                for c in 0..tracks {
                    // (its lanes in their own order)
                    if p.owner[c as usize] == t {
                        p.order[r] = c;
                        r += 1;
                    }
                }
            }
        }
        for i in 0..tracks as usize {
            p.row_of[p.order[i] as usize] = i as i32;
        }
        p
    }

    // For each track drawn as a lane (`p`), the automation clips of its arrangement in time
    // order (indices into Song::playlist). Empty for every other track.
    pub fn lane_clip_lists(song: &Song, p: &Projection, tracks: i32) -> Vec<Vec<i32>> {
        let mut lists = vec![Vec::new(); tracks.max(0) as usize];
        for (i, c) in song.playlist.as_slice().iter().enumerate() {
            if c.track >= 0
                && c.track < tracks
                && p.is_child(c.track)
                && c.kind == ClipKind::Automation
                && c.grid_slot < 0
                && c.length > 0
                && c.automation >= 0
                && (c.automation as usize) < song.automations.size()
            {
                lists[c.track as usize].push(i as i32);
            }
        }
        for list in &mut lists {
            list.sort_by_key(|&i| song.playlist.as_slice()[i as usize].start);
        }
        lists
    }

    // The value an automation clip starts / ends on (0..1, with its LFO), in its own clip time.
    pub fn clip_start_value(song: &Song, c: &Clip) -> f32 {
        song.automations.as_slice()[c.automation as usize].play_at(c.offset as f64, c.start as f64)
    }

    pub fn clip_end_value(song: &Song, c: &Clip) -> f32 {
        let last = (c.length - 1).max(0) as f64;
        song.automations.as_slice()[c.automation as usize].play_at(c.offset as f64 + last, c.start as f64 + last)
    }

    // The tracks whose lanes start folded — every track with automation clip lanes drawn under it
    // (`p`) and, while round 177b's lanes are shown (`lane_tracks`), every track with lanes of
    // its own. Tracks already folded are left out.
    pub fn tracks_to_fold(song: &Song, p: &Projection, lane_tracks: bool) -> Vec<i32> {
        let mut out = Vec::new();
        for (t, track) in song.playlist_tracks.iter().enumerate() {
            if !track.lanes_folded && (p.child_count(t as i32) > 0 || (lane_tracks && !track.lanes.is_empty())) {
                out.push(t as i32);
            }
        }
        out
    }

    // A vertical move of clips by `rows` drawn rows: the track each original lands on, or -1
    // when the move is refused (a lane's clips stay in their lane, and no other clip lands in a
    // lane: the projection would change under the mouse).
    pub fn moved_track(p: &Projection, from_track: i32, rows: i32, tracks: i32) -> i32 {
        if rows == 0 {
            return from_track;
        }
        if p.is_child(from_track) {
            return -1;
        }
        let target = p.row(from_track) + rows;
        if target < 0 {
            return -1;
        }
        let track = if target < tracks { p.track_at(target) } else { target }; // past the rows: free tracks below
        if p.is_child(track) {
            -1
        } else {
            track
        }
    }
}

// PR #344: "Pattern clips always open the Piano Roll" (off by default).
pub mod patternclipopen {
    use std::sync::atomic::{AtomicBool, Ordering};

    static ENABLED: AtomicBool = AtomicBool::new(false);

    pub fn enabled() -> bool {
        ENABLED.load(Ordering::Relaxed)
    }
    pub fn set_enabled(on: bool) {
        ENABLED.store(on, Ordering::Relaxed);
    }

    // What a double click opens: true = the Piano roll, false = the Channel rack.
    // `edit_patterns_in`: 0 Automatic, 1 Channel rack, 2 Piano roll; `other`: Alt on a clip.
    pub fn opens_piano_roll(edit_patterns_in: i32, has_notes: bool, other: bool) -> bool {
        let piano_roll = enabled() || edit_patterns_in == 2 || (edit_patterns_in == 0 && has_notes);
        if other {
            !piano_roll
        } else {
            piano_roll
        }
    }
}

#[cfg(test)]
mod tests {
    use super::cliplanes;
    use super::*;
    use crate::song::automation::{Automation, AutomationPoint, AutomationTargetKind};
    use crate::song::channel::ChannelDef;
    use crate::song::clip::Clip;
    use crate::song::meter::PPQ;
    use crate::song::playlist::PlaylistTrack;

    fn point(tick: i64, value: f32) -> AutomationPoint {
        AutomationPoint { tick, value, tension: 0.0, mode: 0 }
    }

    // playlist190jq_header_width
    #[test]
    fn header_width() {
        let (was_draggable, was_extra) = (headerwidth::draggable(), headerwidth::extra());
        headerwidth::set_draggable(false);
        headerwidth::set_extra(80);
        assert_eq!(headerwidth::width_of(106), 106);
        assert!(!headerwidth::on_grip(106, 106));
        headerwidth::set_draggable(true);
        assert_eq!((headerwidth::width_of(106), headerwidth::width_of(152)), (186, 232));
        assert!(headerwidth::on_grip(185, 186) && headerwidth::on_grip(186, 186) && headerwidth::on_grip(188, 186));
        assert!(!headerwidth::on_grip(184, 186) && !headerwidth::on_grip(189, 186));
        assert_eq!(headerwidth::dragged(0, 50, 106, 1600), 50);
        assert_eq!(headerwidth::dragged(40, -100, 106, 1600), 0);
        assert_eq!(headerwidth::dragged(0, 900, 106, 1600), headerwidth::MAX_EXTRA);
        assert_eq!(headerwidth::dragged(0, 900, 106, 500), 250 - 106);
        assert_eq!(headerwidth::dragged(0, 50, 106, 150), 0);
        headerwidth::set_extra(9999);
        assert_eq!(headerwidth::width_of(96), 96 + headerwidth::MAX_EXTRA);
        headerwidth::set_draggable(was_draggable);
        headerwidth::set_extra(was_extra);
    }

    // playlist190jq_pointer_click
    #[test]
    fn pointer_click() {
        use pointerclick::EmptyPress::{Place, Pointer};
        let (was_shown, was_on) = (pointerclick::button_shown(), pointerclick::on());
        assert_eq!(pointerclick::on_empty(false, EditTool::Pencil, 1), Place);
        assert_eq!(pointerclick::on_empty(false, EditTool::Brush, 1), Place);
        assert_eq!(pointerclick::on_empty(true, EditTool::Pencil, 1), Pointer);
        assert_eq!(pointerclick::on_empty(true, EditTool::Brush, 1), Pointer);
        assert_eq!(pointerclick::on_empty(true, EditTool::Pencil, 2), Place);
        assert_eq!(pointerclick::on_empty(true, EditTool::Lasso, 1), Place);
        assert_eq!(pointerclick::on_empty(true, EditTool::Knife, 1), Place);
        pointerclick::set_button_shown(true);
        assert!(pointerclick::button_shown() && pointerclick::on());
        pointerclick::set_on(false);
        assert!(pointerclick::button_shown() && !pointerclick::on());
        pointerclick::set_button_shown(false);
        assert!(!pointerclick::button_shown() && !pointerclick::on());
        pointerclick::set_on(true);
        assert!(pointerclick::button_shown() && pointerclick::on());
        pointerclick::set_button_shown(was_shown);
        pointerclick::set_on(was_on);
        if !was_on {
            pointerclick::set_button_shown(was_shown);
        }
    }

    // playlist190jq::songWithEnvelopes: Lead (channel 0) on instrument track 1; its volume
    // envelope as clips on tracks 5 (twice) and 7; a tempo clip on 6; volume+tempo mixed on 8.
    fn song_with_envelopes() -> Song {
        let mut s = Song::default();
        s.channels.push(ChannelDef { name: "Lead".to_string(), ..Default::default() });
        s.playlist_tracks.resize(12, PlaylistTrack::default());
        s.playlist_tracks[1].mode = PlaylistTrackMode::Instrument;
        s.playlist_tracks[1].channel = 0;
        let mut vol = Automation::default();
        vol.name = "Lead volume".to_string();
        vol.target = AutomationTarget { kind: AutomationTargetKind::ChannelVolume, index: 0, slot: 0, param: 0 };
        vol.points.assign(vec![point(0, 0.2), point(4 * PPQ, 0.9)]);
        let mut pan = vol.clone();
        pan.name = "Lead pan".to_string();
        pan.target.kind = AutomationTargetKind::ChannelPan;
        let mut tempo = Automation::default();
        tempo.name = "Tempo".to_string();
        tempo.target = AutomationTarget { kind: AutomationTargetKind::Tempo, index: 0, slot: 0, param: 0 };
        tempo.points.assign(vec![point(0, 0.5)]);
        s.automations.assign(vec![vol, pan, tempo]);
        let mut clip = |s: &mut Song, kind: ClipKind, source: i32, track: i32, bar: i64| {
            let mut c = Clip { kind, track, start: bar * 4 * PPQ, length: 4 * PPQ, ..Default::default() };
            if kind == ClipKind::Automation {
                c.automation = source;
            } else {
                c.pattern = source;
            }
            s.playlist.push(c);
        };
        clip(&mut s, ClipKind::Pattern, 0, 0, 0);
        clip(&mut s, ClipKind::Automation, 0, 5, 0);
        clip(&mut s, ClipKind::Automation, 0, 5, 2);
        clip(&mut s, ClipKind::Automation, 1, 7, 0);
        clip(&mut s, ClipKind::Automation, 2, 6, 0);
        clip(&mut s, ClipKind::Automation, 0, 8, 0);
        clip(&mut s, ClipKind::Automation, 2, 8, 1);
        s
    }

    // playlist190jq_clip_lanes_projection
    #[test]
    fn clip_lanes_projection() {
        let s = song_with_envelopes();
        let p = cliplanes::project(&s, 12, false);
        assert!(!p.any() && p.row(5) == 5 && p.track_at(5) == 5);
        let p = cliplanes::project(&s, 12, true);
        assert!(p.any());
        assert_eq!((p.owner_of(5), p.owner_of(7), p.child_count(1)), (1, 1, 2));
        assert!(!p.is_child(6) && !p.is_child(8) && !p.is_child(0) && !p.is_child(1));
        assert_eq!(p.order, vec![0, 1, 5, 7, 2, 3, 4, 6, 8, 9, 10, 11]);
        for t in 0..12 {
            assert_eq!(p.track_at(p.row(t)), t);
        }
        assert_eq!((s.playlist.as_slice()[1].track, s.playlist.as_slice()[3].track), (5, 7));
        // A grouped track stays where it is (track 8 grouped: track 7 heads a group).
        let mut g = s.clone();
        g.playlist_tracks[8].grouped = true;
        let q = cliplanes::project(&g, 12, true);
        assert_eq!(q.owner_of(5), 1);
        assert!(!q.is_child(7));
        // A live recording's envelope is not drawn as a lane.
        let mut l = s.clone();
        l.automations.edit()[1].source.track = 3;
        let q = cliplanes::project(&l, 12, true);
        assert!(q.is_child(5) && !q.is_child(7));
        // The per-layout switch.
        let (was_pattern, was_live) = (cliplanes::pattern_on(), cliplanes::live_on());
        cliplanes::set_pattern_on(false);
        cliplanes::set_live_on(true);
        assert!(cliplanes::shown_in(true, false) && !cliplanes::shown_in(false, false) && !cliplanes::shown_in(true, true));
        cliplanes::set_shown_in(false, true);
        assert!(cliplanes::pattern_on() && cliplanes::shown_in(false, false) && !cliplanes::shown_in(false, true));
        cliplanes::set_pattern_on(was_pattern);
        cliplanes::set_live_on(was_live);
        // Lane clip lists, values and folded targets.
        let lists = cliplanes::lane_clip_lists(&s, &p, 12);
        assert_eq!((lists[5].clone(), lists[7].clone()), (vec![1, 2], vec![3]));
        assert!(lists[6].is_empty() && lists[8].is_empty());
        assert_eq!(cliplanes::tracks_to_fold(&s, &p, false), vec![1]);
    }

    // playlist190jq_clip_lanes_moves
    #[test]
    fn clip_lanes_moves() {
        let s = song_with_envelopes();
        let p = cliplanes::project(&s, 12, true);
        assert_eq!(cliplanes::moved_track(&p, 0, 0, 12), 0);
        assert_eq!((cliplanes::moved_track(&p, 5, 1, 12), cliplanes::moved_track(&p, 7, -2, 12)), (-1, -1));
        assert_eq!(cliplanes::moved_track(&p, 0, 1, 12), 1);
        assert_eq!(cliplanes::moved_track(&p, 0, 2, 12), -1);
        assert_eq!(cliplanes::moved_track(&p, 0, 4, 12), 2);
        assert_eq!(cliplanes::moved_track(&p, 2, -1, 12), -1);
        assert_eq!(cliplanes::moved_track(&p, 2, -3, 12), 1);
        assert_eq!(cliplanes::moved_track(&p, 8, 5, 12), 13);
        assert_eq!(cliplanes::moved_track(&p, 0, -1, 12), -1);
        let off = cliplanes::project(&s, 12, false);
        assert_eq!((cliplanes::moved_track(&off, 0, 2, 12), cliplanes::moved_track(&off, 5, 1, 12)), (2, 6));
    }

    // playlistview190so_pr344_pattern_double_click_follows_edit_patterns_in_and_the_extra
    #[test]
    fn pattern_double_click() {
        let was = patternclipopen::enabled();
        patternclipopen::set_enabled(false);
        assert!(patternclipopen::opens_piano_roll(0, true, false));
        assert!(!patternclipopen::opens_piano_roll(0, false, false));
        assert!(patternclipopen::opens_piano_roll(0, false, true));
        assert!(!patternclipopen::opens_piano_roll(1, true, false));
        assert!(patternclipopen::opens_piano_roll(1, true, true));
        assert!(patternclipopen::opens_piano_roll(2, false, false));
        assert!(!patternclipopen::opens_piano_roll(2, false, true));
        patternclipopen::set_enabled(true);
        assert!(patternclipopen::opens_piano_roll(0, false, false));
        assert!(patternclipopen::opens_piano_roll(1, true, false));
        assert!(!patternclipopen::opens_piano_roll(1, false, true));
        patternclipopen::set_enabled(was);
    }
}

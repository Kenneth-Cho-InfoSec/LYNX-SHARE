//! Port of `src/core/PlaylistViewOptions.h` and `src/core/PinnedTracks.h`: the Playlist's view options (draggable
//! header width, pointer click, automation clips drawn as lanes) and its pinned tracks. No drawing: the Playlist's
//! mouse, repaint and JUCE widgets are the host. Tests from `tests/Playlist190jqTests.inc` and
//! `tests/PlaylistView190soTests.inc`.

use lynx_core::song::links::PlaylistTrackMode;
use lynx_core::song::noteedit;
use lynx_core::song::playlistops::autolanes;
use lynx_core::song::{Clip, ClipKind, Song};

pub mod headerwidth {
    use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

    pub const MAX_EXTRA: i32 = 360;
    // The grip: 1 px of the selection strip and 3 px of the arrangement past the column's right edge.
    pub const GRIP_INSIDE: i32 = 1;
    pub const GRIP_OUTSIDE: i32 = 3;

    static DRAGGABLE: AtomicBool = AtomicBool::new(false);
    static EXTRA: AtomicI32 = AtomicI32::new(0);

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

    /// The column's width for a layout whose own width is `base`.
    pub fn width_of(base: i32) -> i32 {
        if draggable() { base + clamp_extra(extra()) } else { base }
    }

    pub fn on_grip(x: i32, header_width: i32) -> bool {
        draggable() && x >= header_width - GRIP_INSIDE && x < header_width + GRIP_OUTSIDE
    }

    /// A drag that started with `start_extra` and moved `dx` px; the column never takes more than half of the Playlist.
    pub fn dragged(start_extra: i32, dx: i32, base: i32, playlist_width: i32) -> i32 {
        let most = MAX_EXTRA.min(playlist_width / 2 - base).max(0);
        (start_extra + dx).clamp(0, most)
    }
}

pub mod pointerclick {
    use std::sync::atomic::{AtomicBool, Ordering};

    use lynx_platform::ruler_gestures::EditTool;

    static BUTTON_SHOWN: AtomicBool = AtomicBool::new(false);
    static ON: AtomicBool = AtomicBool::new(false);

    pub fn button_shown() -> bool {
        BUTTON_SHOWN.load(Ordering::Relaxed)
    }
    pub fn on() -> bool {
        ON.load(Ordering::Relaxed)
    }

    /// Turning the extra on shows the switch, lit; turning it off hides it and ends the mode.
    pub fn set_button_shown(shown: bool) {
        BUTTON_SHOWN.store(shown, Ordering::Relaxed);
        ON.store(shown, Ordering::Relaxed);
    }
    /// The switch: on also shows the button, so the state is always visible.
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

    /// A left press on an empty spot of the arrangement (no Ctrl / Shift: those select in every tool).
    pub fn on_empty(switch_on: bool, tool: EditTool, clicks: i32) -> EmptyPress {
        if !switch_on || (tool != EditTool::Pencil && tool != EditTool::Brush) {
            return EmptyPress::Place;
        }
        if clicks >= 2 { EmptyPress::Place } else { EmptyPress::Pointer }
    }
}

pub mod cliplanes {
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;

    static PATTERN_ON: AtomicBool = AtomicBool::new(false);
    static LIVE_ON: AtomicBool = AtomicBool::new(true);
    static FOLDED_ON_OPEN: AtomicBool = AtomicBool::new(false);

    pub fn pattern_on() -> bool {
        PATTERN_ON.load(Ordering::Relaxed)
    }
    pub fn live_on() -> bool {
        LIVE_ON.load(Ordering::Relaxed)
    }
    pub fn set_pattern_on(on: bool) {
        PATTERN_ON.store(on, Ordering::Relaxed);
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

    /// The rows as drawn: `order[row]` = the track on that row, `row_of[track]` = its row, `owner[track]` = the track it
    /// is drawn under as a lane (-1: an ordinary row), `children[track]` = how many lanes are drawn under it.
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
            if self.is_child(track) { self.owner[track as usize] } else { -1 }
        }
        pub fn child_count(&self, track: i32) -> i32 {
            if track >= 0 && (track as usize) < self.children.len() { self.children[track as usize] } else { 0 }
        }
        pub fn row(&self, track: i32) -> i32 {
            if track >= 0 && (track as usize) < self.row_of.len() { self.row_of[track as usize] } else { track }
        }
        pub fn track_at(&self, row: i32) -> i32 {
            if row >= 0 && (row as usize) < self.order.len() { self.order[row as usize] } else { row }
        }
    }

    /// The owner a track is drawn under: every clip of the track's arrangement is an automation clip (not a live
    /// recording), and all their controls belong to the same other track. Group headers, grouped tracks and instrument /
    /// audio tracks stay where they are. -1: none.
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
        for c in song.playlist.iter() {
            if c.track != track || c.grid_slot >= 0 {
                continue;
            }
            if c.kind != ClipKind::Automation || c.automation < 0 || c.automation as usize >= song.automations.size() {
                return -1;
            }
            let index = c.automation as usize;
            if owner_cache.len() <= index {
                owner_cache.resize(song.automations.size().max(index + 1), -2);
            }
            if owner_cache[index] == -2 {
                let a = &song.automations[index];
                owner_cache[index] = if a.is_live() { -1 } else { autolanes::owner_track(song, c.automation) };
            }
            let cached = owner_cache[index];
            if cached < 0 || cached == track || (any && cached != owner) {
                return -1;
            }
            owner = cached;
            any = true;
        }
        if any { owner } else { -1 }
    }

    /// The projection of `tracks` rows. Off, or nothing to move: every track on its own row.
    pub fn project(song: &Song, tracks: i32, on: bool) -> Projection {
        let tracks = tracks.max(0) as usize;
        let mut p = Projection {
            order: (0..tracks as i32).collect(),
            row_of: (0..tracks as i32).collect(),
            owner: vec![-1; tracks],
            children: vec![0; tracks],
        };
        if !on || tracks == 0 {
            return p;
        }
        let mut cache = vec![-2; song.automations.size()];
        let mut wanted = vec![-1; tracks];
        let mut any_wanted = false;
        for t in 0..tracks as i32 {
            let o = owner_of_track(song, t, &mut cache);
            if o >= 0 && (o as usize) < tracks {
                wanted[t as usize] = o;
                any_wanted = true;
            }
        }
        if !any_wanted {
            return p;
        }
        // one level: a track that is itself drawn as a lane holds no lanes
        for t in 0..tracks {
            let o = wanted[t];
            if o >= 0 && wanted[o as usize] < 0 {
                p.owner[t] = o;
                p.children[o as usize] += 1;
            }
        }
        let mut r = 0;
        for t in 0..tracks {
            if p.owner[t] >= 0 {
                continue;
            }
            p.order[r] = t as i32;
            r += 1;
            if p.children[t] > 0 {
                for c in 0..tracks {
                    // (its lanes in their own order)
                    if p.owner[c] == t as i32 {
                        p.order[r] = c as i32;
                        r += 1;
                    }
                }
            }
        }
        for i in 0..tracks {
            p.row_of[p.order[i] as usize] = i as i32;
        }
        p
    }

    /// A vertical move of clips by `rows` drawn rows: the track each original lands on, or -1 when the move is refused (a
    /// lane's clips stay in their lane, and no other clip lands in a lane).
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
        let track = if target < tracks { p.track_at(target) } else { target };
        if p.is_child(track) { -1 } else { track }
    }

    /// Automation clips on each lane track (`p.is_child`), sorted by clip start tick.
    pub fn lane_clip_lists(song: &Song, p: &Projection, tracks: i32) -> Vec<Vec<i32>> {
        let mut lists = vec![Vec::new(); tracks.max(0) as usize];
        for (i, c) in song.playlist.iter().enumerate() {
            if c.track >= 0
                && c.track < tracks
                && p.is_child(c.track)
                && c.kind == ClipKind::Automation
                && c.grid_slot < 0
                && c.length > 0
                && c.automation >= 0
                && (c.automation as usize) < song.automations.len()
            {
                lists[c.track as usize].push(i as i32);
            }
        }
        for list in &mut lists {
            list.sort_by_key(|&i| song.playlist[i as usize].start);
        }
        lists
    }

    /// The value an automation clip starts on (0..1, with its LFO), in its own clip time.
    pub fn clip_start_value(song: &Song, c: &Clip) -> f32 {
        let Some(auto) = usize::try_from(c.automation).ok().and_then(|i| song.automations.get(i)) else {
            return 0.0;
        };
        auto.play_at(c.offset as f64, c.start as f64)
    }

    /// The value an automation clip ends on (0..1, with its LFO), in its own clip time.
    pub fn clip_end_value(song: &Song, c: &Clip) -> f32 {
        let Some(auto) = usize::try_from(c.automation).ok().and_then(|i| song.automations.get(i)) else {
            return 0.0;
        };
        let last = (c.length - 1).max(0) as f64;
        auto.play_at(c.offset as f64 + last, c.start as f64 + last)
    }

    /// Tracks whose lanes start folded: every track with automation clip lanes drawn under it
    /// (`p`) and, while lane tracks are shown (`lane_tracks`), every track with lanes of its own.
    /// Tracks already folded are left out, so an empty result means there is nothing to change.
    pub fn tracks_to_fold(song: &Song, p: &Projection, lane_tracks: bool) -> Vec<i32> {
        let mut out = Vec::new();
        for (t, track) in song.playlist_tracks.iter().enumerate() {
            let ti = t as i32;
            if !track.lanes_folded && (p.child_count(ti) > 0 || (lane_tracks && !track.lanes.is_empty())) {
                out.push(ti);
            }
        }
        out
    }
}

/// PR #344: "Pattern clips always open the Piano Roll" (off by default).
pub mod patternclipopen {
    use std::sync::atomic::{AtomicBool, Ordering};

    static ENABLED: AtomicBool = AtomicBool::new(false);

    pub fn enabled() -> bool {
        ENABLED.load(Ordering::Relaxed)
    }
    pub fn set_enabled(on: bool) {
        ENABLED.store(on, Ordering::Relaxed);
    }

    /// What a double click opens: `true` = Piano roll, `false` = Channel rack.
    /// `edit_patterns_in`: 0 Automatic (Piano roll when the pattern has notes, else Channel rack),
    /// 1 Channel rack, 2 Piano roll. `other`: Alt on a clip (the Picker passes `false`).
    pub fn opens_piano_roll(edit_patterns_in: i32, has_notes: bool, other: bool) -> bool {
        let piano_roll = enabled() || edit_patterns_in == 2 || (edit_patterns_in == 0 && has_notes);
        if other { !piano_roll } else { piano_roll }
    }
}

pub mod pinned {
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::cliplanes::Projection;
    use super::*;

    static ENABLED: AtomicBool = AtomicBool::new(true);

    /// Settings › LYNX extras "Pinned tracks": on = pinned tracks stay at the top.
    pub fn enabled() -> bool {
        ENABLED.load(Ordering::Relaxed)
    }
    pub fn set_enabled(on: bool) {
        ENABLED.store(on, Ordering::Relaxed);
    }

    pub fn is_pinned(song: &Song, track: i32) -> bool {
        track >= 0 && (track as usize) < song.playlist_tracks.len() && song.playlist_tracks[track as usize].pinned
    }

    pub fn pinned_count(song: &Song) -> i32 {
        song.playlist_tracks.iter().filter(|t| t.pinned).count() as i32
    }

    /// The tracks "Pin to top" / "Unpin" changes for a press on `track`: the track, and when it is a group header every
    /// track of its group.
    pub fn pin_targets(song: &Song, track: i32) -> Vec<i32> {
        let mut out = Vec::new();
        if track < 0 {
            return out;
        }
        out.push(track);
        if !noteedit::is_group_header(song, track) {
            return out;
        }
        let depth = noteedit::folder_depth(song, track);
        for t in track + 1..song.playlist_tracks.len() as i32 {
            if !song.playlist_tracks[t as usize].grouped || noteedit::folder_depth(song, t) <= depth {
                break;
            }
            out.push(t);
        }
        out
    }

    /// Moves the rows of pinned tracks (a pinned track and the lanes drawn under it) to the front of the drawn order,
    /// keeping the order inside each part. Returns how many rows are pinned.
    pub fn pin_first(song: &Song, p: &mut Projection) -> i32 {
        if !enabled() {
            return 0;
        }
        let rows = p.order.len();
        let order = p.order.clone();
        let pinned_flags: Vec<bool> = order
            .iter()
            .map(|&track| {
                let owner = p.owner_of(track);
                is_pinned(song, if owner >= 0 { owner } else { track })
            })
            .collect();
        if !pinned_flags.iter().any(|&x| x) {
            return 0;
        }
        let mut indices: Vec<usize> = (0..rows).collect();
        indices.sort_by_key(|&i| !pinned_flags[i]); // stable: pinned first, order kept inside each part
        p.order = indices.iter().map(|&i| order[i]).collect();
        let mut count = 0;
        for r in 0..rows {
            let t = p.order[r];
            if t >= 0 && (t as usize) < p.row_of.len() {
                p.row_of[t as usize] = r as i32;
            }
            if pinned_flags[indices[r]] {
                count = r as i32 + 1;
            }
        }
        count
    }

    /// The band's height: the pinned rows' total, at most 40 % of the view.
    pub fn band_height(pinned_rows_total: i32, view_height: i32) -> i32 {
        let most = (view_height * 2 / 5).max(0);
        pinned_rows_total.clamp(0, most)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::links::AutomationLane;
    use lynx_core::song::{Automation, AutomationPoint, ChannelDef, Clip, PlaylistTrack};
    use lynx_platform::ruler_gestures::EditTool;

    #[test]
    fn header_width_drag_and_grip() {
        headerwidth::set_draggable(false);
        headerwidth::set_extra(80);
        assert_eq!(headerwidth::width_of(106), 106);
        assert!(!headerwidth::on_grip(106, 106));
        headerwidth::set_draggable(true);
        assert_eq!(headerwidth::width_of(106), 186);
        assert_eq!(headerwidth::width_of(152), 232);
        assert!(headerwidth::on_grip(185, 186) && headerwidth::on_grip(186, 186) && headerwidth::on_grip(188, 186));
        assert!(!headerwidth::on_grip(184, 186) && !headerwidth::on_grip(189, 186));
        assert_eq!(headerwidth::dragged(0, 50, 106, 1600), 50);
        assert_eq!(headerwidth::dragged(40, -100, 106, 1600), 0);
        assert_eq!(headerwidth::dragged(0, 900, 106, 1600), headerwidth::MAX_EXTRA);
        assert_eq!(headerwidth::dragged(0, 900, 106, 500), 250 - 106);
        assert_eq!(headerwidth::dragged(0, 50, 106, 150), 0);
        headerwidth::set_extra(9999);
        assert_eq!(headerwidth::width_of(96), 96 + headerwidth::MAX_EXTRA);
        headerwidth::set_draggable(false);
        headerwidth::set_extra(0);
    }

    #[test]
    fn pointer_click_on_empty_space() {
        use pointerclick::EmptyPress::{Place, Pointer};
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
        pointerclick::set_button_shown(false);
    }

    fn song_with_envelopes() -> Song {
        let mut s = Song::default();
        s.playlist.assign(Vec::new());
        s.channels.assign(vec![ChannelDef { name: "Lead".into(), ..Default::default() }]);
        s.automations.assign(vec![
            Automation { name: "Lead volume".into(), ..Default::default() },
            Automation { name: "Lead pan".into(), ..Default::default() },
            Automation { name: "Tempo".into(), ..Default::default() },
        ]);
        let mut clip = |kind: ClipKind, source: i32, track: i32, bar: i64| {
            let mut c = Clip { kind, track, start: bar * 4 * 96, length: 4 * 96, ..Default::default() };
            match kind {
                ClipKind::Automation => c.automation = source,
                _ => c.pattern = source,
            }
            s.playlist.push(c);
        };
        clip(ClipKind::Pattern, 0, 0, 0);
        clip(ClipKind::Automation, 0, 5, 0);
        clip(ClipKind::Automation, 0, 5, 2);
        clip(ClipKind::Automation, 1, 7, 0);
        clip(ClipKind::Automation, 2, 6, 0);
        clip(ClipKind::Automation, 0, 8, 0);
        clip(ClipKind::Automation, 2, 8, 1);
        // the Lead volume / pan controls belong to track 1, tempo to track 6
        s.playlist_tracks.resize(12, PlaylistTrack::default());
        s.playlist_tracks[1].lanes.push(AutomationLane { automation: 0, ..Default::default() });
        s.playlist_tracks[1].lanes.push(AutomationLane { automation: 1, ..Default::default() });
        s.playlist_tracks[6].lanes.push(AutomationLane { automation: 2, ..Default::default() });
        s
    }

    #[test]
    fn automation_clips_project_as_lanes() {
        let s = song_with_envelopes();
        {
            let p = cliplanes::project(&s, 12, false);
            assert!(!p.any() && p.row(5) == 5 && p.track_at(5) == 5);
        }
        let p = cliplanes::project(&s, 12, true);
        assert!(p.any());
        assert!(p.owner_of(5) == 1 && p.owner_of(7) == 1 && p.child_count(1) == 2);
        assert!(!p.is_child(6) && !p.is_child(8) && !p.is_child(0) && !p.is_child(1));
        assert_eq!(p.order, vec![0, 1, 5, 7, 2, 3, 4, 6, 8, 9, 10, 11]);
        for t in 0..12 {
            assert_eq!(p.track_at(p.row(t)), t);
        }
        // the song is not touched
        assert!(s.playlist[1].track == 5 && s.playlist[3].track == 7);
        // a grouped track stays where it is
        {
            let mut g = s.clone();
            g.playlist_tracks[8].grouped = true;
            let q = cliplanes::project(&g, 12, true);
            assert!(q.owner_of(5) == 1 && !q.is_child(7));
        }
        // a live recording's envelope is not drawn as a lane
        {
            let mut l = s.clone();
            l.automations.edit()[1].source.track = 3;
            let q = cliplanes::project(&l, 12, true);
            assert!(q.is_child(5) && !q.is_child(7));
        }
        // the per-layout switch
        cliplanes::set_pattern_on(false);
        cliplanes::set_live_on(true);
        assert!(cliplanes::shown_in(true, false) && !cliplanes::shown_in(false, false) && !cliplanes::shown_in(true, true));
        cliplanes::set_shown_in(false, true);
        assert!(cliplanes::pattern_on() && cliplanes::shown_in(false, false) && !cliplanes::shown_in(false, true));
        cliplanes::set_pattern_on(false);
        cliplanes::set_live_on(true);
    }

    #[test]
    fn clip_lane_moves() {
        let s = song_with_envelopes();
        let p = cliplanes::project(&s, 12, true);
        assert_eq!(cliplanes::moved_track(&p, 0, 0, 12), 0);
        assert_eq!(cliplanes::moved_track(&p, 5, 1, 12), -1);
        assert_eq!(cliplanes::moved_track(&p, 7, -2, 12), -1);
        assert_eq!(cliplanes::moved_track(&p, 0, 1, 12), 1);
        assert_eq!(cliplanes::moved_track(&p, 0, 2, 12), -1);
        assert_eq!(cliplanes::moved_track(&p, 0, 4, 12), 2);
        assert_eq!(cliplanes::moved_track(&p, 2, -1, 12), -1);
        assert_eq!(cliplanes::moved_track(&p, 2, -3, 12), 1);
        assert_eq!(cliplanes::moved_track(&p, 8, 5, 12), 13);
        assert_eq!(cliplanes::moved_track(&p, 0, -1, 12), -1);
        let off = cliplanes::project(&s, 12, false);
        assert_eq!(cliplanes::moved_track(&off, 0, 2, 12), 2);
        assert_eq!(cliplanes::moved_track(&off, 5, 1, 12), 6);
    }

    #[test]
    fn pinned_rows_and_band() {
        pinned::set_enabled(true);
        let mut song = Song::default();
        song.playlist_tracks.resize(8, PlaylistTrack::default());
        let mut p = cliplanes::project(&song, 8, false);
        assert_eq!(pinned::pin_first(&song, &mut p), 0);
        for t in 0..8 {
            assert_eq!(p.track_at(t), t);
        }
        song.playlist_tracks[5].pinned = true;
        song.playlist_tracks[2].pinned = true;
        p = cliplanes::project(&song, 8, false);
        assert_eq!(pinned::pin_first(&song, &mut p), 2);
        assert_eq!(p.track_at(0), 2);
        assert_eq!(p.track_at(1), 5);
        assert_eq!(p.track_at(2), 0);
        for t in 0..8 {
            assert_eq!(p.track_at(p.row(t)), t);
        }
        assert_eq!(pinned::pinned_count(&song), 2);
        pinned::set_enabled(false);
        p = cliplanes::project(&song, 8, false);
        assert_eq!(pinned::pin_first(&song, &mut p), 0);
        assert_eq!(p.track_at(0), 0);
        pinned::set_enabled(true);

        // a pinned track takes its automation lanes
        let mut lane_song = Song::default();
        lane_song.playlist_tracks.resize(6, PlaylistTrack::default());
        lane_song.playlist_tracks[1].pinned = true;
        let mut lane_p = cliplanes::Projection {
            order: vec![0, 1, 4, 2, 3, 5],
            row_of: vec![0, 1, 3, 4, 2, 5],
            owner: vec![-1, -1, -1, -1, 1, -1],
            children: vec![0, 1, 0, 0, 0, 0],
        };
        assert_eq!(pinned::pin_first(&lane_song, &mut lane_p), 2);
        assert_eq!(lane_p.track_at(0), 1);
        assert_eq!(lane_p.track_at(1), 4);
        assert_eq!(lane_p.track_at(2), 0);

        // a group header takes its grouped tracks
        let mut grouped = Song::default();
        grouped.playlist_tracks.resize(6, PlaylistTrack::default());
        grouped.playlist_tracks[3].grouped = true;
        grouped.playlist_tracks[4].grouped = true;
        assert_eq!(pinned::pin_targets(&grouped, 2), vec![2, 3, 4]);
        assert_eq!(pinned::pin_targets(&grouped, 3), vec![3]);
        assert_eq!(pinned::pin_targets(&grouped, 5), vec![5]);

        assert_eq!(pinned::band_height(60, 600), 60);
        assert_eq!(pinned::band_height(900, 600), 240);
        assert_eq!(pinned::band_height(0, 600), 0);
        assert!(pinned::band_height(100, 30) <= 12);
        pinned::set_enabled(true);
    }

    #[test]
    fn clip_lanes_lists_values_and_fold_targets() {
        let mut s = song_with_envelopes();
        let p = cliplanes::project(&s, 12, true);
        let lists = cliplanes::lane_clip_lists(&s, &p, 12);
        assert_eq!(lists[5], vec![1, 2]);
        assert_eq!(lists[7], vec![3]);
        assert!(lists[6].is_empty());
        assert!(lists[8].is_empty());

        // Add points to automation 0 and verify start/end values in clip time.
        s.automations[0].points = vec![
            AutomationPoint { tick: 0, value: 0.2, ..Default::default() },
            AutomationPoint { tick: 100, value: 0.8, ..Default::default() },
        ]
        .into();
        s.playlist[1].start = 200;
        s.playlist[1].offset = 0;
        s.playlist[1].length = 101;
        assert!((cliplanes::clip_start_value(&s, &s.playlist[1]) - 0.2).abs() < 1e-5);
        assert!((cliplanes::clip_end_value(&s, &s.playlist[1]) - 0.8).abs() < 1e-5);

        s.playlist_tracks.resize(12, PlaylistTrack::default());
        assert_eq!(cliplanes::tracks_to_fold(&s, &p, false), vec![1]);
        s.playlist_tracks[1].lanes_folded = true;
        assert!(cliplanes::tracks_to_fold(&s, &p, false).is_empty());
    }

    #[test]
    fn pattern_double_click_follows_edit_patterns_in_and_the_extra() {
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

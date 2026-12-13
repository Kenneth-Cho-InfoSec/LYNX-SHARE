//! Port of the geometry, hit testing and command state of `src/ui/PlaylistRange190pa.inc` (the Playlist's range / razor
//! edit) against `lynx-core`'s `TrackRange` and `rangeedit`. The PlaylistComponent's JUCE painting and its engine calls
//! are the host; [`PlaylistGeometry`] is what the maths needs from it.

use crate::window_places::Rect;
use lynx_core::song::rangeedit;
use lynx_core::song::project::TrackRange;
use lynx_core::song::Song;

/// A point in the Playlist's coordinates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

/// The lane under a point (`track` -1: not on a lane row).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Lane {
    pub track: i32,
    pub lane: i32,
}

/// What the range maths reads from the Playlist view.
pub trait PlaylistGeometry {
    fn lane_at(&self, p: Point) -> Lane;
    fn track_at_y(&self, y: i32) -> i32;
    fn grid_area(&self) -> Rect;
    fn view_width(&self) -> i32;
    fn x_to_tick(&self, x: i32) -> f64;
    fn tick_to_x(&self, tick: f64) -> f64;
    fn snap_line(&self, tick: f64) -> i64;
    fn lane_automation(&self, track: i32, lane: i32) -> i32;
    fn track_row(&self, track: i32) -> Rect;
    fn lane_row(&self, track: i32, lane: i32) -> Rect;
    fn height_of(&self, track: i32) -> i32;
    fn lane_block_height(&self, track: i32) -> i32;
    fn track_count(&self) -> i32;
}

fn tick_of(g: &dyn PlaylistGeometry, x: i32) -> i64 {
    let grid = g.grid_area();
    let x = x.clamp(grid.x, grid.x + grid.w);
    g.snap_line(g.x_to_tick(x)).max(0)
}

/// The range between two drag corners (the tracks between them; one automation lane when the drag stays on it).
pub fn range_at(g: &dyn PlaylistGeometry, a: Point, b: Point) -> TrackRange {
    let lane_a = g.lane_at(a);
    let lane_b = g.lane_at(b);
    let track_a = if lane_a.track >= 0 { lane_a.track } else { g.track_at_y(a.y) };
    let track_b = if lane_b.track >= 0 { lane_b.track } else { g.track_at_y(b.y) };
    let one_lane = if lane_a.track >= 0 && lane_b.track == lane_a.track && lane_b.lane == lane_a.lane {
        g.lane_automation(lane_a.track, lane_a.lane)
    } else {
        -1
    };
    rangeedit::from_corners(tick_of(g, a.x), tick_of(g, b.x), track_a, track_b, one_lane)
}

/// One rectangle per track the range crosses, clipped to the grid (the band the C++ paints).
pub fn range_rects(g: &dyn PlaylistGeometry, song: &Song, r: &TrackRange) -> Vec<Rect> {
    let mut out = Vec::new();
    if r.empty() {
        return out;
    }
    let grid = g.grid_area();
    let x0 = g.tick_to_x(r.from as f64).floor() as i32;
    let x1 = g.tick_to_x(r.to as f64).ceil() as i32;
    if x1 <= grid.x || x0 >= grid.x + grid.w {
        return out;
    }
    for &t in &r.tracks {
        if t < 0 || t >= g.track_count() {
            continue;
        }
        let mut row = Rect::default();
        if r.lane_automation >= 0 {
            if t as usize >= song.playlist_tracks.len() {
                continue;
            }
            let track = &song.playlist_tracks[t as usize];
            for (i, lane) in track.lanes.iter().enumerate() {
                if lane.automation == r.lane_automation {
                    row = g.lane_row(t, i as i32);
                }
            }
            if row.is_empty() {
                // (lanes folded or off: the track's row)
                let tr = g.track_row(t);
                row = Rect::new(0, tr.y, g.view_width(), g.height_of(t));
            }
        } else {
            let tr = g.track_row(t);
            row = Rect::new(0, tr.y, g.view_width(), g.height_of(t) + g.lane_block_height(t));
        }
        let row = Rect::new(x0, row.y, x1 - x0, row.h);
        // intersection with the grid
        let x = row.x.max(grid.x);
        let y = row.y.max(grid.y);
        let right = (row.x + row.w).min(grid.x + grid.w);
        let bottom = (row.y + row.h).min(grid.y + grid.h);
        if right > x && bottom > y {
            out.push(Rect::new(x, y, right - x, bottom - y));
        }
    }
    out
}

pub fn range_hit(rects: &[Rect], p: Point) -> bool {
    rects.iter().any(|r| r.w > 0 && r.h > 0 && p.x >= r.x && p.x < r.x + r.w && p.y >= r.y && p.y < r.y + r.h)
}

/// A drag inside the range moves it: the deltas already clamped so neither edge goes before 0 and no track above 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MoveDelta {
    pub ticks: i64,
    pub tracks: i32,
}

pub fn drag_move(r: &TrackRange, down: Point, now: Point, g: &dyn PlaylistGeometry) -> MoveDelta {
    let dt = (-r.from).max(g.snap_line(g.x_to_tick(now.x)) - g.snap_line(g.x_to_tick(down.x)));
    let dtr = (-r.top()).max(g.track_at_y(now.y) - g.track_at_y(down.y));
    MoveDelta { ticks: dt, tracks: dtr }
}

/// The draft the C++ shows while moving: the range shifted (the lane mark is dropped when the tracks move).
pub fn moved_draft(r: &TrackRange, d: MoveDelta) -> TrackRange {
    let mut out = r.clone();
    out.from += d.ticks;
    out.to += d.ticks;
    for t in &mut out.tracks {
        *t += d.tracks;
    }
    if d.tracks != 0 {
        out.lane_automation = -1;
    }
    out
}

/// What the range's keys do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RangeCommand {
    Cut,
    Copy,
    Paste,
    Clear,
    Duplicate,
    Split,
    Render,
    Deselect,
}

/// The keys the range reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RangeKey {
    Delete,
    Escape,
    Letter(char),
}

/// The modifiers of a key press.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub command: bool,
    pub shift: bool,
    pub alt: bool,
    pub any: bool,
}

/// The command a key does, or None. Paste also works with an empty range when a range was copied last.
pub fn range_key_command(range_empty: bool, clipboard_empty: bool, clipboard_newest: bool, mods: Mods, key: RangeKey) -> Option<RangeCommand> {
    let cmd = mods.command && !mods.shift && !mods.alt;
    if range_empty {
        if cmd && key == RangeKey::Letter('V') && clipboard_newest && !clipboard_empty {
            return Some(RangeCommand::Paste);
        }
        return None;
    }
    if key == RangeKey::Delete && !mods.any {
        return Some(RangeCommand::Clear);
    }
    if key == RangeKey::Escape && !mods.any {
        return Some(RangeCommand::Deselect);
    }
    if !cmd {
        return None;
    }
    match key {
        RangeKey::Letter('C') => Some(RangeCommand::Copy),
        RangeKey::Letter('X') => Some(RangeCommand::Cut),
        RangeKey::Letter('V') => Some(RangeCommand::Paste),
        RangeKey::Letter('B') | RangeKey::Letter('D') => Some(RangeCommand::Duplicate),
        RangeKey::Letter('E') => Some(RangeCommand::Split),
        _ => None,
    }
}

/// One row of the range's context menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RangeMenuItem {
    pub text: &'static str,
    pub key: Option<char>,
    pub enabled: bool,
    pub command: RangeCommand,
}

/// The context menu's rows, in order (the C++ `makeRangeMenu`).
pub fn range_menu(has_range: bool, lane: bool, clipboard_empty: bool) -> Vec<RangeMenuItem> {
    let item = |text, key, enabled, command| RangeMenuItem { text, key, enabled, command };
    vec![
        item("Cut range", Some('X'), has_range, RangeCommand::Cut),
        item("Copy range", Some('C'), has_range, RangeCommand::Copy),
        item("Paste range here", Some('V'), !clipboard_empty, RangeCommand::Paste),
        item("Delete what the range holds", None, has_range, RangeCommand::Clear),
        item("Duplicate range", Some('B'), has_range, RangeCommand::Duplicate),
        item("Split clips at the range's edges", Some('E'), has_range && !lane, RangeCommand::Split),
        item("Render range to an audio clip...", None, has_range && !lane, RangeCommand::Render),
        item("Clear the range selection", None, has_range, RangeCommand::Deselect),
    ]
}

/// Whether the range edits are on: not with Simple headers, and in the Clip-launch layout or the Pattern layout with
/// the extra on.
pub fn range_edits_on(simple_headers: bool, clip_launch: bool, pattern_layout_on: bool) -> bool {
    !simple_headers && (clip_launch || pattern_layout_on)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::links::AutomationLane;
    use lynx_core::song::PlaylistTrack;

    struct Fake {
        grid: Rect,
        ticks_per_px: f64,
        snap: i64,
        lane_rows: Vec<(i32, i32, i32)>, // track, lane, automation
    }

    impl PlaylistGeometry for Fake {
        fn lane_at(&self, p: Point) -> Lane {
            for (track, lane, _) in &self.lane_rows {
                let y = 50 + track * 30 + lane * 20;
                if p.y >= y && p.y < y + 20 {
                    return Lane { track: *track, lane: *lane };
                }
            }
            Lane { track: -1, lane: -1 }
        }
        fn track_at_y(&self, y: i32) -> i32 {
            ((y - self.grid.y) / 30).clamp(0, 4)
        }
        fn grid_area(&self) -> Rect {
            self.grid
        }
        fn view_width(&self) -> i32 {
            1000
        }
        fn x_to_tick(&self, x: i32) -> f64 {
            (x - self.grid.x) as f64 * self.ticks_per_px
        }
        fn tick_to_x(&self, tick: f64) -> f64 {
            self.grid.x as f64 + tick / self.ticks_per_px
        }
        fn snap_line(&self, tick: f64) -> i64 {
            (tick / self.snap as f64).round() as i64 * self.snap
        }
        fn lane_automation(&self, track: i32, lane: i32) -> i32 {
            self.lane_rows.iter().find(|(t, l, _)| *t == track && *l == lane).map(|(_, _, a)| *a).unwrap_or(-1)
        }
        fn track_row(&self, track: i32) -> Rect {
            Rect::new(0, self.grid.y + track * 30, 1000, 30)
        }
        fn lane_row(&self, track: i32, lane: i32) -> Rect {
            Rect::new(0, self.grid.y + track * 30 + lane * 20, 1000, 20)
        }
        fn height_of(&self, _track: i32) -> i32 {
            30
        }
        fn lane_block_height(&self, _track: i32) -> i32 {
            40
        }
        fn track_count(&self) -> i32 {
            5
        }
    }

    fn fake() -> Fake {
        Fake { grid: Rect::new(100, 50, 800, 400), ticks_per_px: 10.0, snap: 40, lane_rows: vec![(0, 0, 7)] }
    }

    fn song_with_lane() -> Song {
        let mut song = Song::default();
        let mut track = PlaylistTrack::default();
        track.lanes.push(AutomationLane { automation: 7, ..Default::default() });
        song.playlist_tracks.push(track);
        song
    }

    #[test]
    fn the_range_between_corners() {
        let g = fake();
        let r = range_at(&g, Point { x: 200, y: 80 }, Point { x: 400, y: 140 });
        assert_eq!((r.from, r.to), (1000, 3000));
        assert_eq!(r.tracks, vec![1, 2, 3]);
        assert_eq!(r.lane_automation, -1);
        // the ticks clamp to the grid and snap
        let r = range_at(&g, Point { x: 0, y: 80 }, Point { x: 9999, y: 80 });
        assert_eq!((r.from, r.to), (0, 8000));
        assert_eq!(r.tracks, vec![1]);
        // a drag that stays on one lane holds it
        let r = range_at(&g, Point { x: 200, y: 55 }, Point { x: 400, y: 65 });
        assert_eq!(r.lane_automation, 7);
        assert_eq!(r.tracks, vec![0]);
        // different lanes: no lane mark
        let r = range_at(&g, Point { x: 200, y: 55 }, Point { x: 400, y: 200 });
        assert_eq!(r.lane_automation, -1);
        assert_eq!(r.tracks, vec![0, 1, 2, 3, 4]);
    }

    #[test]
    fn the_rects_and_hit_test() {
        let g = fake();
        let song = song_with_lane();
        let r = TrackRange { from: 1000, to: 3000, tracks: vec![0, 2, 9], lane_automation: -1 };
        let rects = range_rects(&g, &song, &r);
        assert_eq!(rects.len(), 2); // track 9 is past the count
        assert_eq!(rects[0], Rect::new(200, 50, 200, 70));
        assert_eq!(rects[1], Rect::new(200, 110, 200, 70));
        assert!(range_hit(&rects, Point { x: 250, y: 60 }));
        assert!(!range_hit(&rects, Point { x: 150, y: 60 }));
        assert!(!range_hit(&rects, Point { x: 250, y: 200 }));
        // one lane: its row
        let r = TrackRange { from: 1000, to: 3000, tracks: vec![0], lane_automation: 7 };
        assert_eq!(range_rects(&g, &song, &r), vec![Rect::new(200, 50, 200, 20)]);
        // a missing lane row falls back to the track's row
        let r = TrackRange { from: 1000, to: 3000, tracks: vec![0], lane_automation: 8 };
        assert_eq!(range_rects(&g, &song, &r), vec![Rect::new(200, 50, 200, 30)]);
        // off the grid: nothing
        let r = TrackRange { from: 9000, to: 9100, tracks: vec![0], lane_automation: -1 };
        assert!(range_rects(&g, &song, &r).is_empty());
        assert!(range_rects(&g, &song, &TrackRange::default()).is_empty());
    }

    #[test]
    fn moving_the_range() {
        let g = fake();
        let r = TrackRange { from: 1000, to: 3000, tracks: vec![2, 3], lane_automation: 7 };
        let d = drag_move(&r, Point { x: 200, y: 110 }, Point { x: 240, y: 140 }, &g);
        assert_eq!(d, MoveDelta { ticks: 400, tracks: 1 });
        let moved = moved_draft(&r, d);
        assert_eq!((moved.from, moved.to), (1400, 3400));
        assert_eq!(moved.tracks, vec![3, 4]);
        assert_eq!(moved.lane_automation, -1);
        // clamped so the range does not leave the song
        let near = TrackRange { from: 100, to: 200, tracks: vec![0], lane_automation: 3 };
        let d = drag_move(&near, Point { x: 400, y: 50 }, Point { x: 0, y: 10 }, &g);
        assert_eq!(d.ticks, -100);
        assert_eq!(d.tracks, 0);
        assert_eq!(moved_draft(&near, d).lane_automation, 3); // no track move: the lane stays
    }

    #[test]
    fn keys_and_the_menu() {
        let none = Mods::default();
        let cmd = Mods { command: true, ..Mods::default() };
        let any = Mods { any: true, ..Mods::default() };
        assert_eq!(range_key_command(true, true, true, cmd, RangeKey::Letter('V')), None);
        assert_eq!(range_key_command(true, false, true, cmd, RangeKey::Letter('V')), Some(RangeCommand::Paste));
        assert_eq!(range_key_command(true, false, false, cmd, RangeKey::Letter('V')), None);
        assert_eq!(range_key_command(true, false, true, none, RangeKey::Letter('V')), None);
        assert_eq!(range_key_command(false, false, false, none, RangeKey::Delete), Some(RangeCommand::Clear));
        assert_eq!(range_key_command(false, false, false, any, RangeKey::Delete), None);
        assert_eq!(range_key_command(false, false, false, none, RangeKey::Escape), Some(RangeCommand::Deselect));
        assert_eq!(range_key_command(false, false, false, none, RangeKey::Letter('C')), None);
        for (letter, want) in [('C', RangeCommand::Copy), ('X', RangeCommand::Cut), ('V', RangeCommand::Paste), ('B', RangeCommand::Duplicate), ('D', RangeCommand::Duplicate), ('E', RangeCommand::Split)] {
            assert_eq!(range_key_command(false, false, false, cmd, RangeKey::Letter(letter)), Some(want));
        }
        let menu = range_menu(true, false, true);
        assert_eq!(menu.len(), 8);
        assert_eq!(menu[0].command, RangeCommand::Cut);
        assert!(menu[0].enabled && menu[0].key == Some('X'));
        assert!(!menu[2].enabled); // paste: the clipboard is empty here
        assert!(range_menu(true, false, false)[2].enabled);
        let menu = range_menu(false, true, true);
        assert!(!menu[0].enabled && !menu[2].enabled);
        assert!(!menu[5].enabled); // split needs a range and no lane
        assert!(range_edits_on(false, true, false));
        assert!(range_edits_on(false, false, true));
        assert!(!range_edits_on(true, true, true));
        assert!(!range_edits_on(false, false, false));
    }
}

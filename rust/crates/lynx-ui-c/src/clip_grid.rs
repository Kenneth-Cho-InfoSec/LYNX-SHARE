//! Slice of `src/ui/ClipGridComponent.cpp`: the drag descriptions between the grid, the Playlist and
//! the Detail View, whether a drag still holds the clip it started with, and the rectangle/track
//! selection shapes. The grid itself stays host glue.

use crate::render::Rect;
use lynx_core::song::cliplauncher::MAX_TRACKS;
use lynx_core::song::sessionops::{scene_beats_dragged, scene_tempo_dragged, scene_unit_dragged};
use lynx_core::song::song::Song;
use std::collections::BTreeSet;

/// The fewest columns the grid shows, even when the project has fewer tracks.
pub const MIN_COLUMNS: i32 = 8;

/// What a pick on the grid tells the Detail View.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GridPick {
    Select,
    OpenClip,
    OpenTrack,
}

pub const GRID_DRAG_TAG: &str = "lynx-grid-clip";
pub const PLAYLIST_DRAG_TAG: &str = "lynx-playlist-clip";

/// A grid clip's drag description: `lynx-grid-clip|track|scene[|uid-hex]`.
pub fn grid_drag_description(track: i32, scene: i32, uid: u64) -> String {
    if uid != 0 {
        format!("{GRID_DRAG_TAG}|{track}|{scene}|{uid:x}")
    } else {
        format!("{GRID_DRAG_TAG}|{track}|{scene}")
    }
}

/// Parses a grid drag description into (track, scene, uid); uid 0 = none carried.
pub fn parse_grid_drag(description: &str) -> Option<(i32, i32, u64)> {
    let parts: Vec<&str> = description.split('|').collect();
    if parts.first() != Some(&GRID_DRAG_TAG) || !(parts.len() == 3 || parts.len() == 4) {
        return None;
    }
    let track = parts[1].parse::<i32>().ok()?;
    let scene = parts[2].parse::<i32>().ok()?;
    if track < 0 || scene < 0 {
        return None;
    }
    let uid = if parts.len() == 4 { u64::from_str_radix(parts[3], 16).ok()? } else { 0 };
    Some((track, scene, uid))
}

/// The grid clip at (track, scene) in the song's session grid, if any.
pub fn session_clip(song: &Song, track: i32, scene: i32) -> Option<&lynx_core::song::clip::Clip> {
    song.clip_grid.as_ref()?.clips.iter().find(|c| c.track == track && c.grid_slot == scene as i16)
}

/// The slot still holds the clip that was dragged out of it (by uid; a description without a uid
/// holds; a song replaced meanwhile — undo, a session guest — does not).
pub fn grid_drag_holds(song: &Song, description: &str) -> bool {
    let Some((track, scene, uid)) = parse_grid_drag(description) else { return false };
    if uid == 0 {
        return true;
    }
    session_clip(song, track, scene).is_some_and(|c| c.uid == uid)
}

/// A Playlist clip's drag description: `lynx-playlist-clip|index[|uid-hex]`.
pub fn playlist_drag_description(index: i32, uid: u64) -> String {
    if uid != 0 {
        format!("{PLAYLIST_DRAG_TAG}|{index}|{uid:x}")
    } else {
        format!("{PLAYLIST_DRAG_TAG}|{index}")
    }
}

/// Parses a Playlist clip drag description (index, uid); uid 0 = none carried.
pub fn parse_playlist_drag(description: &str) -> Option<(i32, u64)> {
    let parts: Vec<&str> = description.split('|').collect();
    if parts.first() != Some(&PLAYLIST_DRAG_TAG) || parts.len() < 2 {
        return None;
    }
    let index = parts[1].parse::<i32>().ok()?;
    if index < 0 {
        return None;
    }
    let uid = if parts.len() >= 3 { u64::from_str_radix(parts[2], 16).unwrap_or(0) } else { 0 };
    Some((index, uid))
}

/// The Playlist clip at the description's index is still the one dragged (by uid; true without one,
/// false when the index is out of range).
pub fn playlist_drag_holds(song: &Song, description: &str) -> bool {
    let Some((index, uid)) = parse_playlist_drag(description) else { return false };
    let Some(clip) = song.playlist.get(index as usize) else { return false };
    uid == 0 || clip.uid == uid
}

/// A rectangle selection's normalized corners (t0 <= t1, s0 <= s1).
pub fn rect_corners(t0: i32, s0: i32, t1: i32, s1: i32) -> (i32, i32, i32, i32) {
    (t0.min(t1), s0.min(s1), t0.max(t1), s0.max(s1))
}

/// How many slots a rectangle selects.
pub fn rect_slot_count(t0: i32, s0: i32, t1: i32, s1: i32) -> i32 {
    let (a, b, c, d) = rect_corners(t0, s0, t1, s1);
    (c - a + 1).max(0) * (d - b + 1).max(0)
}

/// The tracks selected together (Shift/Ctrl+click on the titles): the set, or just the selected
/// track when fewer than two are in it.
pub fn selected_tracks(track_set: &[i32], selected: i32) -> Vec<i32> {
    if track_set.len() < 2 {
        vec![selected]
    } else {
        let mut v: Vec<i32> = track_set.to_vec();
        v.sort_unstable();
        v.dedup();
        v
    }
}

// ---- the grid's columns (ClipGridComponent::ColumnMap) ----

/// A comp group: the comp track and its lanes `[first, last]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CompGroup {
    pub comp: i32,
    pub first: i32,
    pub last: i32,
}

impl CompGroup {
    /// The group has lanes (the C++ `Group::valid`).
    pub fn valid(self) -> bool {
        self.comp >= 0 && self.first == self.comp + 1 && self.last >= self.first
    }

    pub fn is_lane(self, track: i32) -> bool {
        self.valid() && track >= self.first && track <= self.last
    }
}

impl Default for CompGroup {
    fn default() -> Self {
        Self { comp: -1, first: -1, last: -1 }
    }
}

/// The comp group `track` belongs to; invalid when the track has no lanes (the C++ `comp::groupOf`).
pub fn comp_group(song: &Song, track: i32) -> CompGroup {
    let count = song.playlist_tracks.len() as i32;
    if track < 0 || track >= count {
        return CompGroup::default();
    }
    let mut header = track;
    while header > 0 && song.playlist_tracks[header as usize].grouped {
        header -= 1;
    }
    if song.playlist_tracks[header as usize].grouped {
        return CompGroup::default();
    }
    let mut g = CompGroup { comp: header, first: header + 1, last: header };
    while g.last + 1 < count && song.playlist_tracks[(g.last + 1) as usize].grouped {
        g.last += 1;
    }
    if g.last < g.first {
        return CompGroup::default();
    }
    g
}

/// Is Playlist track `track` a take lane? A grouped track under a comp track, or an imported lane
/// (`PlaylistTrack::take_lane`) still in its group. The grid and the Session mixer skip them.
pub fn is_take_lane(song: &Song, track: i32) -> bool {
    if track < 0 || track >= song.playlist_tracks.len() as i32 {
        return false;
    }
    let t = &song.playlist_tracks[track as usize];
    if !t.grouped {
        return false;
    }
    if t.take_lane {
        return true;
    }
    let g = comp_group(song, track);
    g.is_lane(track) && song.playlist_tracks[g.comp as usize].comp_track
}

/// A hidden Playlist track has no row, and no column until "Show hidden tracks" is on. It still plays.
pub fn is_hidden(song: &Song, track: i32) -> bool {
    track >= 0 && (track as usize) < song.playlist_tracks.len() && song.playlist_tracks[track as usize].hidden
}

/// The grid's columns: `column_tracks[c]` is the Playlist track of column `c`,
/// `track_columns[t]` is the column of track `t` (−1: a take lane or a hidden track, no column).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ColumnMap {
    pub column_tracks: Vec<i32>,
    pub track_columns: Vec<i32>,
}

impl ColumnMap {
    /// The tracks the grid covers, lanes included: they have no column.
    pub fn column_count(&self) -> i32 {
        self.track_columns.len() as i32
    }

    /// The columns on screen (the tracks without the lanes).
    pub fn shown_columns(&self) -> i32 {
        self.column_tracks.len() as i32
    }

    pub fn track_of_column(&self, c: i32) -> i32 {
        if c >= 0 && c < self.shown_columns() {
            self.column_tracks[c as usize]
        } else {
            -1
        }
    }

    pub fn column_of_track(&self, t: i32) -> i32 {
        if t >= 0 && t < self.column_count() {
            self.track_columns[t as usize]
        } else {
            -1
        }
    }

    /// The shown track next to `t` (step −1 / +1), or `t` at an end.
    pub fn step_track(&self, t: i32, step: i32) -> i32 {
        let c = self.column_of_track(t);
        if c < 0 {
            let first = self.track_of_column(0);
            return if first >= 0 { first } else { t };
        }
        let next = self.track_of_column((c + step).clamp(0, self.shown_columns() - 1));
        if next >= 0 { next } else { t }
    }

    /// The first track shown at the grid's left edge for `scroll_x`.
    pub fn first_column(&self, scroll_x: i32, column_width: i32) -> i32 {
        let t = self.track_of_column((scroll_x / column_width.max(1)).max(0));
        if t >= 0 { t } else { self.column_count() }
    }

    /// The shown track after `t` (past the last: `column_count()`).
    pub fn next_shown(&self, t: i32) -> i32 {
        let c = self.column_of_track(t);
        if c < 0 {
            return t + 1;
        }
        let next = self.track_of_column(c + 1);
        if next >= 0 { next } else { self.column_count() }
    }
}

/// Works out the grid's columns for `song` (the C++ `columnMap`): take lanes have no column unless
/// they hold grid clips; hidden tracks have none unless `show_hidden`. Always at least
/// [`MIN_COLUMNS`] columns.
pub fn column_map(song: &Song, show_hidden: bool) -> ColumnMap {
    let mut m = ColumnMap::default();
    let mut bound = song.playlist_tracks.len() as i32;
    let mut holds_clips = vec![false; MAX_TRACKS as usize];
    if let Some(grid) = &song.clip_grid {
        for c in &grid.clips {
            if c.track >= 0 && c.track < MAX_TRACKS {
                bound = bound.max(c.track + 1);
                holds_clips[c.track as usize] = true;
            }
        }
    }
    let mut t = 0;
    while t < MAX_TRACKS && (t < bound || m.column_tracks.len() < MIN_COLUMNS as usize) {
        // A lane that holds grid clips keeps its column: nothing in the grid is ever out of reach.
        let lane = (!holds_clips[t as usize] && is_take_lane(song, t)) || (!show_hidden && is_hidden(song, t));
        m.track_columns.push(if lane { -1 } else { m.column_tracks.len() as i32 });
        if !lane {
            m.column_tracks.push(t);
        }
        t += 1;
    }
    m
}

// ---- the grid on screen: its sizes, hit testing, selection and press decisions ----
// (ClipGridComponent's LookMetric constants, cell rectangles, hitTestCell, the selection rectangle,
// the launch / stop / record decisions and the scene fields' boxes.)

pub const FOOTER_HEIGHT: i32 = 30;
pub const MIN_ROWS: i32 = 8;
pub const ARM_WIDTH: i32 = 22;
pub const MAP_STRIP_HEIGHT: i32 = 19;
pub const SCENE_FIELD_TEMPO_WIDTH: i32 = 46;
pub const SCENE_FIELD_SIGNATURE_WIDTH: i32 = 42;
pub const SCENE_FIELDS_WIDTH: i32 = SCENE_FIELD_TEMPO_WIDTH + SCENE_FIELD_SIGNATURE_WIDTH + 4;

/// The grid's sizes in round 181a's look (`live` false) and Live's (`live` true).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GridMetrics {
    pub live: bool,
    /// View › Scene Tempo And Time Signature.
    pub scene_fields: bool,
}

impl GridMetrics {
    pub const fn new(live: bool, scene_fields: bool) -> Self {
        Self { live, scene_fields }
    }

    pub fn header_height(self) -> i32 {
        if self.live { 19 } else { 26 }
    }

    pub fn row_height(self) -> i32 {
        if self.live { 18 } else { 24 }
    }

    pub fn column_width(self) -> i32 {
        if self.live { 76 } else { 104 }
    }

    pub fn launch_zone(self) -> i32 {
        if self.live { 17 } else { 20 }
    }

    pub fn status_height(self) -> i32 {
        if self.live { 19 } else { 22 }
    }

    pub fn scene_base_width(self) -> i32 {
        if self.live { 86 } else { 128 }
    }

    pub fn scene_width(self) -> i32 {
        self.scene_base_width() + if self.scene_fields { SCENE_FIELDS_WIDTH } else { 0 }
    }

    /// The status row's press: the arm button (its right end, while the Session mixer shows no arm),
    /// the track's stop button (its left end), or nothing.
    pub fn status_press(self, x: i32, armed: bool, arms_shown: bool, command: bool) -> StatusPress {
        if x >= self.column_width() - ARM_WIDTH - 6 && !arms_shown {
            StatusPress::Arm { on: !armed, exclusive: !command }
        } else if x < self.launch_zone() {
            StatusPress::StopTrack
        } else {
            StatusPress::None
        }
    }
}

/// A slot on the grid: track and scene, both −1 when there is none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    pub track: i32,
    pub scene: i32,
}

impl Default for Cell {
    fn default() -> Self {
        Self { track: -1, scene: -1 }
    }
}

impl Cell {
    pub fn slot(self) -> bool {
        self.track >= 0 && self.scene >= 0
    }
}

/// The grid's on-screen geometry: everything hitTestCell, the scene fields and the footer read.
#[derive(Clone, Debug)]
pub struct GridLayout {
    pub metrics: GridMetrics,
    pub width: i32,
    pub height: i32,
    pub scroll_x: i32,
    pub scroll_y: i32,
    pub row_count: i32,
    pub columns: ColumnMap,
    /// Live's return tracks as columns between the slots and the Main column.
    pub return_columns: i32,
    pub button_row: bool,
    pub map_strip: bool,
    pub pool_height: i32,
    pub mixer_height: i32,
}

impl Default for GridLayout {
    fn default() -> Self {
        Self {
            metrics: GridMetrics::default(),
            width: 0,
            height: 0,
            scroll_x: 0,
            scroll_y: 0,
            row_count: MIN_ROWS,
            columns: ColumnMap::default(),
            return_columns: 0,
            button_row: true,
            map_strip: false,
            pool_height: 0,
            mixer_height: 0,
        }
    }
}

impl GridLayout {
    pub fn rows_for(scenes: i32) -> i32 {
        MIN_ROWS.max(scenes)
    }

    pub fn footer_now(&self) -> i32 {
        if self.button_row { FOOTER_HEIGHT } else { 0 }
    }

    pub fn returns_width(&self) -> i32 {
        self.return_columns * self.metrics.column_width()
    }

    pub fn map_strip_now(&self) -> i32 {
        if self.map_strip { MAP_STRIP_HEIGHT } else { 0 }
    }

    /// The slots' area: under the header, left of the scene column and the returns, above the status
    /// row, the map strip, the pool, the mixer and the footer.
    pub fn cell_area(&self) -> Rect {
        let w = (self.width - self.metrics.scene_width() - self.returns_width()).max(0);
        let h = (self.height
            - self.metrics.header_height()
            - self.footer_now()
            - self.metrics.status_height()
            - self.map_strip_now()
            - self.pool_height
            - self.mixer_height)
            .max(0);
        Rect::new(0, self.metrics.header_height(), w, h)
    }

    pub fn scene_x(&self) -> i32 {
        self.cell_area().right() + self.returns_width()
    }

    pub fn x_of_column(&self, c: i32) -> i32 {
        c * self.metrics.column_width() - self.scroll_x
    }

    /// The left of track `t`'s column; a lane (no column) is far left of the screen.
    pub fn column_x(&self, t: i32) -> i32 {
        let c = self.columns.column_of_track(t);
        if c >= 0 {
            c * self.metrics.column_width() - self.scroll_x
        } else if t >= 0 && t >= self.columns.column_count() {
            (self.columns.shown_columns() + t - self.columns.column_count()) * self.metrics.column_width() - self.scroll_x
        } else {
            -(1 << 24)
        }
    }

    pub fn row_y(&self, r: i32) -> i32 {
        self.metrics.header_height() + r * self.metrics.row_height() - self.scroll_y
    }

    pub fn first_column(&self) -> i32 {
        let t = self.columns.track_of_column((self.scroll_x / self.metrics.column_width().max(1)).max(0));
        if t >= 0 { t } else { self.columns.column_count() }
    }

    pub fn next_shown(&self, t: i32) -> i32 {
        self.columns.next_shown(t)
    }

    pub fn first_row(&self) -> i32 {
        (self.scroll_y / self.metrics.row_height()).max(0)
    }

    /// The track whose column is at `x` (any height), or −1.
    pub fn track_at_x(&self, x: i32) -> i32 {
        if x < 0 || x >= self.cell_area().right() {
            return -1;
        }
        self.columns.track_of_column((x + self.scroll_x) / self.metrics.column_width())
    }

    /// The track whose status cell (stop and arm buttons) is at `p`, or −1.
    pub fn status_track_at(&self, p: (i32, i32)) -> i32 {
        let cells = self.cell_area();
        if p.1 < cells.bottom()
            || p.1 >= cells.bottom() + self.metrics.status_height()
            || p.0 < 0
            || p.0 >= cells.right()
        {
            return -1;
        }
        self.columns.track_of_column((p.0 + self.scroll_x) / self.metrics.column_width())
    }

    /// The track whose column title is at `p`, or −1.
    pub fn header_track_at(&self, p: (i32, i32)) -> i32 {
        if p.1 < 0 || p.1 >= self.metrics.header_height() || p.0 < 0 || p.0 >= self.cell_area().right() {
            return -1;
        }
        self.columns.track_of_column((p.0 + self.scroll_x) / self.metrics.column_width())
    }

    pub fn hit_test_cell(&self, p: (i32, i32)) -> Cell {
        let mut out = Cell::default();
        let cells = self.cell_area();
        if p.1 < self.metrics.header_height() || p.1 >= cells.bottom() {
            return out;
        }
        let r = (p.1 - self.metrics.header_height() + self.scroll_y) / self.metrics.row_height();
        if r >= 0 && r < self.row_count {
            out.scene = r;
        }
        if p.0 >= cells.right() && p.0 < self.scene_x() {
            // the return columns hold no slots
            out.scene = -1;
        }
        if p.0 < cells.right() {
            let t = self.columns.track_of_column((p.0 + self.scroll_x) / self.metrics.column_width());
            if t >= 0 {
                out.track = t;
            }
        }
        out
    }

    pub fn slot_rect(&self, track: i32, scene: i32) -> Rect {
        Rect::new(self.column_x(track), self.row_y(scene), self.metrics.column_width(), self.metrics.row_height())
    }

    pub fn status_rect(&self, track: i32) -> Rect {
        Rect::new(self.column_x(track), self.cell_area().bottom(), self.metrics.column_width(), self.metrics.status_height())
    }

    pub fn scene_rect(&self, scene: i32) -> Rect {
        Rect::new(self.scene_x(), self.row_y(scene), self.metrics.scene_width(), self.metrics.row_height())
    }

    /// The cell a snapshot asks for: 0 a slot, 1 a track's status cell, 2 a scene cell.
    pub fn cell_for(&self, kind: i32, track: i32, scene: i32) -> Rect {
        match kind {
            1 => self.status_rect(track),
            2 => self.scene_rect(scene),
            _ => self.slot_rect(track, scene),
        }
    }

    /// Stop All Clips in the scene column's status cell while the button row is hidden.
    pub fn stop_all_box(&self) -> Rect {
        let cells = self.cell_area();
        let size = self.metrics.status_height() - 6;
        Rect::new(self.scene_x() + 6, cells.bottom() + 3, size, size)
    }

    pub fn stop_all_pressed(&self, p: (i32, i32)) -> bool {
        !self.button_row && self.stop_all_box().expanded(3, 3).contains(p.0, p.1)
    }

    pub fn scene_field_box(&self, scene: i32, field: i32) -> Rect {
        scene_field_box(self.scene_rect(scene), field)
    }

    /// The field of scene `scene` at `p`: 0 none, 1 tempo, 2 the time signature's numerator, 3 its
    /// denominator.
    pub fn scene_field_at(&self, p: (i32, i32), scene: i32) -> i32 {
        if !self.metrics.scene_fields || scene < 0 {
            return 0;
        }
        let r = self.scene_rect(scene);
        if scene_field_box(r, 1).contains(p.0, p.1) {
            return 1;
        }
        let box2 = scene_field_box(r, 2);
        if box2.contains(p.0, p.1) {
            return if p.0 < box2.x + box2.w / 2 { 2 } else { 3 };
        }
        0
    }

    /// The drop target at `p`: a track and scene only when both hit (`-1, -1` otherwise).
    pub fn drop_cell_at(&self, p: (i32, i32)) -> (i32, i32) {
        let hit = self.hit_test_cell(p);
        let t = if hit.slot() { hit.track } else { -1 };
        (t, if t >= 0 { hit.scene } else { -1 })
    }
}

/// The tempo / signature box in a scene cell (`field` 1 tempo, 2 or 3 the signature).
pub fn scene_field_box(r: Rect, field: i32) -> Rect {
    let right = r.right() - 3;
    if field >= 2 {
        Rect::new(right - SCENE_FIELD_SIGNATURE_WIDTH, r.y, SCENE_FIELD_SIGNATURE_WIDTH, r.h)
    } else {
        Rect::new(right - SCENE_FIELD_SIGNATURE_WIDTH - 2 - SCENE_FIELD_TEMPO_WIDTH, r.y, SCENE_FIELD_TEMPO_WIDTH, r.h)
    }
}

/// A clip's drag starts at 4 px, and only with the clip the press took still under it.
pub fn clip_drag_can_start(distance: i32, held_uid: Option<u64>, drag_uid: u64) -> bool {
    distance >= 4 && held_uid == Some(drag_uid)
}

/// The scene a track records into, or waits to (−1: none).
pub fn recording_scene(recording: i32, record_pending: i32) -> i32 {
    if recording >= 0 { recording } else { record_pending }
}

/// What a press on a slot does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotPress {
    Launch,
    StopTrack,
    Record,
    RecordEnd,
    BeginDrag,
    Select,
}

pub fn slot_press(in_launch_zone: bool, filled: bool, armed: bool, recording_scene: i32, scene: i32) -> SlotPress {
    if in_launch_zone {
        if recording_scene == scene {
            SlotPress::RecordEnd
        } else if filled {
            SlotPress::Launch
        } else if armed {
            SlotPress::Record
        } else {
            SlotPress::StopTrack
        }
    } else if filled {
        SlotPress::BeginDrag
    } else {
        SlotPress::Select
    }
}

/// What a press on a track's status cell does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusPress {
    StopTrack,
    Arm { on: bool, exclusive: bool },
    None,
}

/// The tracks selected together (Shift / Ctrl+click on the titles); returns the clicked track.
pub fn track_click_set(set: &mut BTreeSet<i32>, selected: i32, clicked: i32, shift: bool, ctrl: bool) -> i32 {
    if shift && selected >= 0 {
        set.clear();
        for k in selected.min(clicked)..=selected.max(clicked) {
            set.insert(k);
        }
    } else if ctrl {
        if set.is_empty() && selected >= 0 {
            set.insert(selected);
        }
        if !set.remove(&clicked) {
            set.insert(clicked);
        }
    } else {
        set.clear();
    }
    clicked
}

/// The selection the grid holds: the selected slot, or the rectangle from its first corner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GridSelection {
    pub track: i32,
    pub scene: i32,
    pub scene_selected: bool,
    pub title_selected: bool,
    pub field: i32,
    pub range_track0: i32,
    pub range_scene0: i32,
    pub range_end_track: i32,
    pub range_end_scene: i32,
}

impl Default for GridSelection {
    fn default() -> Self {
        Self {
            track: -1,
            scene: -1,
            scene_selected: false,
            title_selected: false,
            field: 0,
            range_track0: -1,
            range_scene0: -1,
            range_end_track: -1,
            range_end_scene: -1,
        }
    }
}

impl GridSelection {
    pub fn range_live(&self) -> bool {
        self.range_track0 >= 0
            && !self.scene_selected
            && self.range_end_track == self.track
            && self.range_end_scene == self.scene
    }

    pub fn mark_range_end(&mut self) {
        self.range_end_track = self.track;
        self.range_end_scene = self.scene;
    }

    pub fn in_range(&self, t: i32, row: i32) -> bool {
        if !self.range_live() {
            return t == self.track && row == self.scene && !self.scene_selected;
        }
        t >= self.range_track0.min(self.track)
            && t <= self.range_track0.max(self.track)
            && row >= self.range_scene0.min(self.scene)
            && row <= self.range_scene0.max(self.scene)
    }

    pub fn clear_range(&mut self) {
        self.range_track0 = -1;
        self.range_scene0 = -1;
    }

    /// A plain slot click: a new selection, no rectangle.
    pub fn select_slot(&mut self, track: i32, scene: i32) {
        self.clear_range();
        self.scene_selected = false;
        self.title_selected = false;
        self.track = track;
        self.scene = scene;
    }

    /// Shift+click: extends from the selected slot (or from the rectangle's first corner).
    pub fn extend_range_to(&mut self, track: i32, scene: i32) {
        if !self.range_live() {
            self.range_track0 = self.track;
            self.range_scene0 = self.scene;
        }
        self.track = track;
        self.scene = scene;
        self.mark_range_end();
    }

    /// The rectangle a snapshot selects: tracks `t0..t1` (clamped to the columns), scenes `s0..s1`.
    pub fn select_rectangle(&mut self, t0: i32, s0: i32, t1: i32, s1: i32, column_count: i32) {
        let t1 = t1.min(column_count - 1);
        self.scene_selected = false;
        self.title_selected = false;
        self.range_track0 = t0;
        self.range_scene0 = s0;
        self.track = t0.max(t1);
        self.scene = s1;
        self.mark_range_end();
    }

    pub fn select_track(&mut self, track: i32) {
        self.track = track;
        self.scene_selected = false;
        self.title_selected = true;
    }

    pub fn select_scene(&mut self, scene: i32, field: i32) {
        self.scene = scene;
        self.scene_selected = true;
        self.title_selected = false;
        self.field = field;
    }

    pub fn range_count(&self, column_count: i32, row_count: i32) -> i32 {
        let mut n = 0;
        for t in 0..column_count {
            for r in 0..row_count {
                if self.in_range(t, r) {
                    n += 1;
                }
            }
        }
        n
    }

    /// The rectangle around (track, scene), when it covers more than one slot.
    pub fn range_around(&self, track: i32, scene: i32) -> Option<(i32, i32, i32, i32)> {
        if !self.range_live() || !self.in_range(track, scene) {
            return None;
        }
        let t0 = self.range_track0.min(self.track);
        let t1 = self.range_track0.max(self.track);
        let s0 = self.range_scene0.min(self.scene);
        let s1 = self.range_scene0.max(self.scene);
        (t0 != t1 || s0 != s1).then_some((t0, s0, t1, s1))
    }
}

/// A launched scene's pulse until its clips start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QueuedScenePulse {
    pub scene: i32,
    pub seen: bool,
    pub ticks: i32,
    pub blink: u32,
}

impl Default for QueuedScenePulse {
    fn default() -> Self {
        Self { scene: -1, seen: false, ticks: 0, blink: 0 }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct QueuedSceneStep {
    pub ended: bool,
    pub repaint: bool,
}

impl QueuedScenePulse {
    pub fn launch(&mut self, scene: i32, blink: u32) {
        self.scene = scene;
        self.seen = false;
        self.ticks = 0;
        self.blink = blink;
    }

    pub fn queued(&self) -> bool {
        self.scene >= 0
    }

    /// One grid tick: ends once the scene's clips started (or after a few ticks when it had none).
    pub fn step(&mut self, pending: &[i32], blink: u32) -> QueuedSceneStep {
        if self.scene < 0 {
            return QueuedSceneStep::default();
        }
        let waiting = pending.iter().any(|&p| p == self.scene);
        self.seen = self.seen || waiting;
        self.ticks += 1;
        if !waiting && (self.seen || self.ticks > 6) {
            self.scene = -1;
            return QueuedSceneStep { ended: true, repaint: true };
        }
        if blink != self.blink {
            self.blink = blink;
            return QueuedSceneStep { ended: false, repaint: true };
        }
        QueuedSceneStep::default()
    }
}

/// Where a scene field's drag starts and the other half of its pair.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SceneFieldDrag {
    pub start: f64,
    pub other: f64,
}

/// `fieldStart` / `fieldOtherPart` at the start of a scene-field drag (tempo, then beats / unit).
pub fn scene_field_drag_start(
    field: i32,
    scene_tempo: f64,
    scene_beats: i32,
    scene_unit: i32,
    song_bpm: f64,
    song_beats: i32,
) -> SceneFieldDrag {
    let on = scene_beats > 0;
    let beats = if on { scene_beats } else { song_beats };
    let unit = if on { scene_unit } else { 4 };
    let start = match field {
        1 => {
            if scene_tempo > 0.0 { scene_tempo } else { song_bpm }
        }
        2 => beats as f64,
        _ => unit as f64,
    };
    SceneFieldDrag { start, other: if field == 2 { unit as f64 } else { beats as f64 } }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SceneFieldValue {
    Tempo(f64),
    Signature { beats: i32, unit: i32 },
}

/// A scene-field drag's new value: `dy` is the upward distance (`-distanceY`); Ctrl is the fine tempo.
pub fn scene_field_drag_value(field: i32, drag: SceneFieldDrag, dy: f64, fine: bool) -> SceneFieldValue {
    if field == 1 {
        SceneFieldValue::Tempo(if fine { drag.start + dy * 0.01 } else { scene_tempo_dragged(drag.start, dy) })
    } else {
        let beats = if field == 2 { scene_beats_dragged(drag.start as i32, dy) } else { drag.other as i32 };
        let unit = if field == 3 { scene_unit_dragged(drag.start as i32, dy) } else { drag.other as i32 };
        SceneFieldValue::Signature { beats, unit }
    }
}

/// Whether a scene field already is at its default (nothing to return to).
pub fn scene_field_is_default(field: i32, scene_tempo: f64, scene_beats: i32) -> bool {
    if field == 1 { scene_tempo <= 0.0 } else { scene_beats <= 0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::clip::Clip;

    fn song_with(uid: u64) -> Song {
        let mut song = Song::default();
        let mut grid = lynx_core::song::project::ClipGrid::default();
        grid.clips.push(Clip { track: 2, grid_slot: 1, uid, ..Clip::default() });
        song.clip_grid = Some(grid);
        song.playlist.edit().push(Clip { uid: 77, ..Clip::default() });
        song
    }

    #[test]
    fn drag_descriptions_round_trip() {
        assert_eq!(grid_drag_description(2, 1, 0), "lynx-grid-clip|2|1");
        assert_eq!(parse_grid_drag("lynx-grid-clip|2|1|ff"), Some((2, 1, 255)));
        assert_eq!(parse_grid_drag("lynx-grid-clip|-1|1"), None);
        assert_eq!(parse_grid_drag("lynx-grid-clip|2"), None);
        assert_eq!(parse_grid_drag("other|2|1"), None);
        assert_eq!(parse_playlist_drag(&playlist_drag_description(3, 0xabc)), Some((3, 0xabc)));
        assert_eq!(parse_playlist_drag("lynx-playlist-clip|3"), Some((3, 0)));
    }

    #[test]
    fn drag_holds_by_uid() {
        let song = song_with(42);
        assert!(grid_drag_holds(&song, &grid_drag_description(2, 1, 42)));
        assert!(!grid_drag_holds(&song, &grid_drag_description(2, 1, 43)), "replaced under the drag");
        assert!(grid_drag_holds(&song, &grid_drag_description(2, 1, 0)), "no uid carried: holds");
        assert!(!grid_drag_holds(&song, "garbage"));
        assert!(!grid_drag_holds(&song, &grid_drag_description(9, 1, 42)), "no clip there now");
        assert!(playlist_drag_holds(&song, &playlist_drag_description(0, 77)));
        assert!(!playlist_drag_holds(&song, &playlist_drag_description(0, 78)));
        assert!(!playlist_drag_holds(&song, &playlist_drag_description(5, 0)));
    }

    #[test]
    fn rectangle_and_track_selection() {
        assert_eq!(rect_corners(3, 5, 1, 2), (1, 2, 3, 5));
        assert_eq!(rect_slot_count(3, 5, 1, 2), 12);
        assert_eq!(rect_slot_count(1, 1, 1, 1), 1);
        assert_eq!(selected_tracks(&[4], 4), vec![4]);
        assert_eq!(selected_tracks(&[5, 2, 5], 5), vec![2, 5]);
        assert_eq!(selected_tracks(&[], 0), vec![0]);
    }

    fn row(grouped: bool, nest: i32) -> lynx_core::song::playlist::PlaylistTrack {
        lynx_core::song::playlist::PlaylistTrack { grouped, nest, ..Default::default() }
    }

    #[test]
    fn take_lanes_are_told_from_tracks() {
        // the C++ test qafix190kq_take_lanes_are_told_from_tracks
        let mut s = Song::default();
        s.playlist_tracks = (0..9).map(|_| row(false, 0)).collect();
        s.playlist_tracks[0].comp_track = true;
        s.playlist_tracks[1].grouped = true;
        s.playlist_tracks[2].grouped = true;
        s.playlist_tracks[4].grouped = true; // an ordinary FL group member: a real track
        s.playlist_tracks[6].grouped = true;
        s.playlist_tracks[7].grouped = true;
        s.playlist_tracks[7].nest = 1;
        s.playlist_tracks[1].take_lane = true;
        s.playlist_tracks[2].take_lane = true;
        s.playlist_tracks[7].take_lane = true;
        s.playlist_tracks[8].take_lane = true; // ungrouped: no lane any more
        let want = [false, true, true, false, false, false, false, true, false];
        for (t, want) in want.iter().enumerate() {
            assert_eq!(is_take_lane(&s, t as i32), *want, "track {t}");
        }
        assert!(!is_take_lane(&s, -1));
        assert!(!is_take_lane(&s, 9));
        // a comp made in LYNX: lanes without the import's flag are lanes too
        s.playlist_tracks[1].take_lane = false;
        s.playlist_tracks[2].take_lane = false;
        assert!(is_take_lane(&s, 1) && is_take_lane(&s, 2));
        assert_eq!(comp_group(&s, 2), CompGroup { comp: 0, first: 1, last: 2 });
        assert_eq!(comp_group(&s, 8), CompGroup::default(), "no group: invalid");
    }

    #[test]
    fn columns_skip_take_lanes_and_hidden_tracks() {
        let mut s = Song::default();
        s.playlist_tracks = vec![row(false, 0), row(false, 0), row(false, 0)];
        s.playlist_tracks[0].comp_track = true;
        s.playlist_tracks[1].grouped = true; // a lane under the comp track
        let m = column_map(&s, false);
        assert_eq!(&m.column_tracks[..4], &[0, 2, 3, 4]);
        assert_eq!(&m.track_columns[..4], &[0, -1, 1, 2]);
        assert_eq!(m.shown_columns(), 8, "the grid always shows at least 8 columns");
        assert_eq!(m.track_of_column(1), 2);
        assert_eq!(m.column_of_track(1), -1, "a lane has no column");
        assert_eq!(m.column_of_track(2), 1);

        // a hidden track has no column until Show hidden tracks (it still plays)
        s.playlist_tracks[2].hidden = true;
        assert!(is_hidden(&s, 2));
        assert_eq!(column_map(&s, false).track_columns[2], -1);
        assert_eq!(column_map(&s, true).track_columns[2], 1, "the column after the lane");
        assert!(!is_hidden(&s, -1) && !is_hidden(&s, 99));

        // a lane that holds grid clips keeps its column
        let mut grid = lynx_core::song::project::ClipGrid::default();
        grid.clips.push(Clip { track: 1, ..Clip::default() });
        s.clip_grid = Some(grid);
        assert_eq!(column_map(&s, false).track_columns[1], 1);
    }

    #[test]
    fn columns_reach_grid_clips_past_the_playlist_tracks() {
        let mut s = Song::default();
        let mut grid = lynx_core::song::project::ClipGrid::default();
        grid.clips.push(Clip { track: 10, ..Clip::default() });
        s.clip_grid = Some(grid);
        let m = column_map(&s, false);
        assert_eq!(m.column_count(), 11, "up to the highest track holding a grid clip");
        assert_eq!(m.column_tracks.last(), Some(&10));
        assert_eq!(column_map(&Song::default(), false).column_count(), MIN_COLUMNS);
    }

    #[test]
    fn column_navigation_skips_lanes() {
        let mut s = Song::default();
        s.playlist_tracks = vec![row(false, 0), row(false, 0), row(false, 0)];
        s.playlist_tracks[0].comp_track = true;
        s.playlist_tracks[1].grouped = true;
        let m = column_map(&s, false);
        // columnTracks 0,2,3,..; trackColumns 0,-1,1,..
        assert_eq!(m.step_track(0, 1), 2);
        assert_eq!(m.step_track(2, -1), 0);
        assert_eq!(m.step_track(0, -1), 0, "clamped at the first column");
        assert_eq!(m.step_track(1, 1), 0, "a lane steps to the first shown track");
        assert_eq!(m.first_column(0, 76), 0);
        assert_eq!(m.first_column(76, 76), 2);
        assert_eq!(m.first_column(1_000_000, 76), m.column_count());
        assert_eq!(m.next_shown(0), 2);
        assert_eq!(m.next_shown(1), 2, "a lane's next is the track after it");
        assert_eq!(m.next_shown(8), m.column_count(), "past the last column");
        assert_eq!(m.track_of_column(99), -1);
        assert_eq!(m.column_of_track(99), -1);
    }

    fn columns() -> ColumnMap {
        ColumnMap {
            column_tracks: vec![0, 2, 3, 4, 5, 6, 7, 8],
            track_columns: vec![0, -1, 1, 2, 3, 4, 5, 6, 7],
        }
    }

    fn layout() -> GridLayout {
        GridLayout { width: 800, height: 600, columns: columns(), ..Default::default() }
    }

    #[test]
    fn metrics_follow_the_look() {
        let classic = GridMetrics::new(false, false);
        assert_eq!(
            (classic.header_height(), classic.row_height(), classic.column_width(), classic.launch_zone(), classic.status_height()),
            (26, 24, 104, 20, 22)
        );
        assert_eq!(classic.scene_base_width(), 128);
        assert_eq!(classic.scene_width(), 128);
        let live = GridMetrics::new(true, false);
        assert_eq!(
            (live.header_height(), live.row_height(), live.column_width(), live.launch_zone(), live.status_height()),
            (19, 18, 76, 17, 19)
        );
        assert_eq!(live.scene_base_width(), 86);
        // View › Scene Tempo And Time Signature grows the scene column by both fields
        assert_eq!(GridMetrics::new(true, true).scene_width(), 86 + SCENE_FIELDS_WIDTH);
        assert_eq!(GridMetrics::new(false, true).scene_width(), 128 + SCENE_FIELDS_WIDTH);
    }

    #[test]
    fn cell_area_leaves_room_for_scene_returns_status_footer_and_strips() {
        let mut l = layout();
        assert_eq!(l.footer_now(), FOOTER_HEIGHT);
        assert_eq!(l.cell_area(), Rect::new(0, 26, 672, 522), "600 - header - footer - status");
        l.return_columns = 2;
        assert_eq!(l.returns_width(), 208);
        assert_eq!(l.cell_area(), Rect::new(0, 26, 464, 522));
        assert_eq!(l.scene_x(), 672, "the returns between the slots and Main");
        l.map_strip = true;
        assert_eq!(l.cell_area().h, 503, "the map strip takes its row");
        l.button_row = false;
        assert_eq!(l.footer_now(), 0);
        assert_eq!(l.cell_area().h, 533);
        l.pool_height = 40;
        l.mixer_height = 100;
        assert_eq!(l.cell_area().h, 393);
    }

    #[test]
    fn hit_test_finds_slots_header_status_scene_and_returns() {
        let mut l = layout();
        assert_eq!(l.hit_test_cell((10, 30)), Cell { track: 0, scene: 0 });
        assert_eq!(l.hit_test_cell((10, 10)), Cell::default(), "the header holds no slots");
        assert_eq!(l.hit_test_cell((10, 26 + 522)), Cell::default(), "the status row is below the slots");
        assert_eq!(l.hit_test_cell((10, 26 + 3 * 24 + 1)), Cell { track: 0, scene: 3 });
        assert_eq!(l.hit_test_cell((110, 30)), Cell { track: 2, scene: 0 }, "a lane has no column");
        assert_eq!(l.hit_test_cell((680, 30)), Cell { track: -1, scene: 0 }, "the scene column");
        assert_eq!(l.hit_test_cell((700, 30)), Cell { track: -1, scene: 0 }, "Main's scene cells");
        assert_eq!(l.header_track_at((110, 10)), 2);
        assert_eq!(l.header_track_at((110, 30)), -1);
        assert_eq!(l.status_track_at((110, 26 + 522 + 1)), 2);
        assert_eq!(l.status_track_at((110, 26 + 522 + 22)), -1);
        assert_eq!(l.track_at_x(-1), -1);
        assert_eq!(l.track_at_x(1), 0);

        l.return_columns = 2; // the return columns hold no slots
        assert_eq!(l.hit_test_cell((500, 30)), Cell::default());
        assert_eq!(l.hit_test_cell((700, 30)), Cell { track: -1, scene: 0 });
    }

    #[test]
    fn hit_test_scrolls_and_navigation_skips_lanes() {
        let mut l = layout();
        l.scroll_x = 104;
        l.scroll_y = 48;
        assert_eq!(l.hit_test_cell((10, 27)), Cell { track: 2, scene: 2 });
        assert_eq!(l.first_column(), 2);
        assert_eq!(l.first_row(), 2);
        assert_eq!(l.next_shown(0), 2);
        assert_eq!(l.next_shown(1), 2, "a lane's next is the track after it");
        assert_eq!(l.next_shown(8), l.columns.column_count(), "past the last column");
        assert_eq!(l.column_x(1), -(1 << 24), "a lane is far left of the screen");
        assert_eq!(l.x_of_column(2), 208 - 104);
    }

    #[test]
    fn scene_fields_hit_their_boxes() {
        let mut l = layout();
        l.metrics = GridMetrics::new(true, true);
        assert_eq!(l.scene_x(), 800 - 178);
        let r = l.scene_rect(0);
        assert_eq!(r, Rect::new(622, 19, 178, 18));
        assert_eq!(scene_field_box(r, 1), Rect::new(707, 19, 46, 18));
        assert_eq!(scene_field_box(r, 2), Rect::new(755, 19, 42, 18));
        assert_eq!(l.scene_field_at((710, 20), 0), 1, "tempo");
        assert_eq!(l.scene_field_at((760, 20), 0), 2, "the numerator, left of /");
        assert_eq!(l.scene_field_at((790, 20), 0), 3, "the denominator, right of /");
        assert_eq!(l.scene_field_at((700, 20), 0), 0);
        assert_eq!(l.scene_field_at((710, 20), -1), 0);
        l.metrics.scene_fields = false;
        assert_eq!(l.scene_field_at((710, 20), 0), 0, "fields off");
    }

    #[test]
    fn footer_stop_all_is_only_the_hidden_button_row() {
        let mut l = layout();
        let centre_of = |l: &GridLayout| {
            let b = l.stop_all_box();
            (b.x + b.w / 2, b.y + b.h / 2)
        };
        assert!(!l.stop_all_pressed(centre_of(&l)), "the button row has its own button");
        l.button_row = false;
        assert!(l.stop_all_pressed(centre_of(&l)));
        let b = l.stop_all_box();
        assert_eq!((b.w, b.h), (16, 16));
        assert!(!l.stop_all_pressed((b.right() + 3, b.y)), "expanded by 3, not 4");
    }

    #[test]
    fn selection_reaches_a_rectangle_and_counts_it() {
        let mut sel = GridSelection::default();
        assert!(!sel.range_live());
        sel.select_slot(2, 3);
        assert!(sel.in_range(2, 3));
        assert!(!sel.in_range(1, 3));
        sel.extend_range_to(4, 5);
        assert!(sel.range_live());
        assert!(sel.in_range(2, 3) && sel.in_range(3, 4) && sel.in_range(4, 5));
        assert!(!sel.in_range(5, 5));
        assert_eq!(sel.range_count(8, 8), 9, "3 tracks x 3 scenes");
        assert_eq!(sel.range_around(3, 4), Some((2, 3, 4, 5)));
        assert_eq!(sel.range_around(5, 5), None);
        sel.select_scene(4, 0);
        assert!(!sel.range_live(), "a scene selection ends the rectangle");
        assert!(!sel.in_range(3, 4));

        let mut rect = GridSelection::default();
        rect.select_rectangle(1, 2, 99, 4, 8);
        assert_eq!(rect.track, 7, "clamped to the last column");
        assert_eq!(rect.range_count(8, 8), 21, "7 tracks x 3 scenes");
    }

    #[test]
    fn track_click_set_follows_shift_and_ctrl() {
        let mut set = BTreeSet::new();
        assert_eq!(track_click_set(&mut set, 4, 7, true, false), 7);
        assert_eq!(set.iter().copied().collect::<Vec<_>>(), vec![4, 5, 6, 7]);
        track_click_set(&mut set, 7, 2, false, true);
        assert_eq!(set.iter().copied().collect::<Vec<_>>(), vec![2, 4, 5, 6, 7]);
        track_click_set(&mut set, 2, 5, false, true);
        assert_eq!(set.iter().copied().collect::<Vec<_>>(), vec![2, 4, 6, 7]);
        track_click_set(&mut set, 2, 9, false, false);
        assert!(set.is_empty(), "a plain click clears");
        assert_eq!(selected_tracks(&[5, 2, 5], 5), vec![2, 5]);
    }

    #[test]
    fn slot_press_decides_launch_stop_and_record() {
        assert_eq!(recording_scene(-1, -1), -1);
        assert_eq!(recording_scene(3, 2), 3, "recording first");
        assert_eq!(recording_scene(-1, 2), 2, "then the queued slot");
        assert_eq!(slot_press(true, true, true, 5, 5), SlotPress::RecordEnd);
        assert_eq!(slot_press(true, true, true, 4, 5), SlotPress::Launch);
        assert_eq!(slot_press(true, false, true, -1, 5), SlotPress::Record);
        assert_eq!(slot_press(true, false, false, -1, 5), SlotPress::StopTrack);
        assert_eq!(slot_press(false, true, false, -1, 5), SlotPress::BeginDrag);
        assert_eq!(slot_press(false, false, true, -1, 5), SlotPress::Select);
    }

    #[test]
    fn status_press_arms_or_stops() {
        let m = GridMetrics::new(false, false);
        assert_eq!(m.status_press(100, false, false, false), StatusPress::Arm { on: true, exclusive: true });
        assert_eq!(m.status_press(100, true, false, true), StatusPress::Arm { on: false, exclusive: false });
        assert_eq!(m.status_press(100, false, true, false), StatusPress::None, "the mixer shows the arm");
        assert_eq!(m.status_press(10, false, false, false), StatusPress::StopTrack);
        assert_eq!(m.status_press(50, false, false, false), StatusPress::None);
    }

    #[test]
    fn queued_scene_pulse_ends_when_its_clips_start() {
        let mut q = QueuedScenePulse::default();
        assert!(!q.queued());
        assert_eq!(q.step(&[], 0), QueuedSceneStep::default());
        q.launch(3, 10);
        assert!(q.queued());
        assert_eq!(q.step(&[3], 10), QueuedSceneStep::default(), "waiting, same blink");
        assert_eq!(q.step(&[3], 11), QueuedSceneStep { ended: false, repaint: true }, "a blink repaints");
        assert_eq!(q.step(&[], 11), QueuedSceneStep { ended: true, repaint: true });
        assert!(!q.queued());
        // a scene with nothing to start ends after a few ticks
        q.launch(5, 0);
        for _ in 0..6 {
            assert!(!q.step(&[], 0).ended);
        }
        assert!(q.step(&[], 0).ended);
    }

    #[test]
    fn drag_targets_and_clip_drag_start() {
        assert!(!clip_drag_can_start(3, Some(7), 7), "4 px start");
        assert!(clip_drag_can_start(4, Some(7), 7));
        assert!(!clip_drag_can_start(4, Some(8), 7), "the clip changed under the drag");
        assert!(!clip_drag_can_start(4, None, 7));
        assert!(clip_drag_can_start(4, Some(0), 0));
        let l = layout();
        assert_eq!(l.drop_cell_at((10, 30)), (0, 0));
        assert_eq!(l.drop_cell_at((680, 30)), (-1, -1), "the scene column is no slot");
        assert_eq!(l.drop_cell_at((10, 10)), (-1, -1), "the header is no slot");
    }

    #[test]
    fn scene_field_drag_uses_the_scene_or_the_song() {
        let d = scene_field_drag_start(1, 0.0, 0, 0, 120.0, 4);
        assert_eq!(d, SceneFieldDrag { start: 120.0, other: 4.0 });
        assert_eq!(scene_field_drag_value(1, d, 10.0, false), SceneFieldValue::Tempo(148.0));
        let SceneFieldValue::Tempo(fine) = scene_field_drag_value(1, d, 10.0, true) else { panic!("a tempo") };
        assert!((fine - 120.1).abs() < 1e-9);

        let beats = scene_field_drag_start(2, 0.0, 6, 8, 120.0, 4);
        assert_eq!(beats, SceneFieldDrag { start: 6.0, other: 8.0 });
        assert_eq!(scene_field_drag_value(2, beats, 1.0, false), SceneFieldValue::Signature { beats: 11, unit: 8 });
        let unit = scene_field_drag_start(3, 0.0, 6, 8, 120.0, 4);
        assert_eq!(unit, SceneFieldDrag { start: 8.0, other: 6.0 });
        assert_eq!(scene_field_drag_value(3, unit, 10.0, false), SceneFieldValue::Signature { beats: 6, unit: 16 });

        assert!(scene_field_is_default(1, 0.0, 4));
        assert!(!scene_field_is_default(1, 120.0, 0));
        assert!(scene_field_is_default(2, 0.0, 0));
        assert!(!scene_field_is_default(2, 0.0, 4));
    }
}

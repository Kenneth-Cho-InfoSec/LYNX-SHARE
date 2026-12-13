//! Port of the layout, hit-testing and track-height decisions of `src/ui/PlaylistComponent.cpp` and the Playlist part of
//! `src/core/EditorPolish.h`: track rows, tick <-> pixel, lane rows and bodies, clip rectangles and edge hit testing,
//! header indenting and track height edits. The JUCE component, painting and the engine edits stay the host; the rows
//! are computed from the real `lynx-core` `Song`.

use crate::window_places::Rect;
use lynx_core::song::noteedit;
use lynx_core::song::project::TrackRange;
use lynx_core::song::{Clip, Song};

// --- track heights (core/EditorPolish.h) ---

pub const MIN_TRACK_HEIGHT: i32 = 16;
pub const MAX_TRACK_HEIGHT: i32 = MIN_TRACK_HEIGHT + 512;
pub const DEFAULT_TRACK_HEIGHT: i32 = 38;
pub const FOLDED_HEIGHT: i32 = 7; // a member of a collapsed group: a thin row of clip bars
pub const LIVE_FOLDED_HEIGHT: i32 = 17;
pub const LIVE_TRACK_HEIGHT: i32 = 38;
pub const LIVE_COLLAPSED_HEIGHT: i32 = 19;
pub const GROUP_INDENT: i32 = 8;
pub const FL_MAX_ZOOM_LEVEL: i32 = 132;

pub fn clamp_track_height(h: i32) -> i32 {
    h.clamp(MIN_TRACK_HEIGHT, MAX_TRACK_HEIGHT)
}

pub fn even_track_height(h: i32) -> i32 {
    clamp_track_height(h) & !1
}

/// FL's size factor (0.333 … 2) to LYNX's px at 100 % zoom.
pub fn height_for_fl_size(size: f64, base: i32) -> i32 {
    let size = if size >= 0.0 { size } else { 1.0 };
    even_track_height(MIN_TRACK_HEIGHT + ((base - MIN_TRACK_HEIGHT) as f64 * size).round() as i32)
}

pub fn fl_size_for_height(height: i32, base: i32) -> f32 {
    if height <= 0 {
        return 1.0;
    }
    (clamp_track_height(height) - MIN_TRACK_HEIGHT) as f32 / (base - MIN_TRACK_HEIGHT) as f32
}

/// FL's Playlist vertical zoom: 16 + 2·v px, within LYNX's limits.
pub fn fl_row_height_for_zoom(zoom: i32) -> i32 {
    clamp_track_height(MIN_TRACK_HEIGHT + 2 * zoom.max(0))
}

pub fn fl_zoom_for_row_height(height: i32) -> i32 {
    (clamp_track_height(height) - MIN_TRACK_HEIGHT) / 2
}

/// Heights of tracks 0..n-1 laid out top to bottom (0 or missing = the fallback).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrackLayout {
    pub heights: Vec<i32>,
    pub fallback: i32,
}

impl TrackLayout {
    pub fn height_of(&self, track: i32) -> i32 {
        let h = if track >= 0 && (track as usize) < self.heights.len() { self.heights[track as usize] } else { 0 };
        if h > 0 { clamp_track_height(h) } else { self.fallback }
    }

    pub fn top(&self, track: i32) -> i32 {
        (0..track.max(0)).map(|t| self.height_of(t)).sum()
    }

    /// The track under `y`, clamped to 0..count-1.
    pub fn track_at(&self, y: i32, count: i32) -> i32 {
        if count <= 0 {
            return -1;
        }
        let mut top = 0;
        for t in 0..count {
            let h = self.height_of(t);
            if y < top + h {
                return t;
            }
            top += h;
        }
        count - 1
    }

    /// The track tops (the C++ `trackTops`).
    pub fn tops(&self, count: i32) -> Vec<i32> {
        let mut out = Vec::with_capacity(count.max(0) as usize);
        let mut y = 0;
        for t in 0..count.max(0) {
            out.push(y);
            y += self.height_of(t);
        }
        out
    }
}

/// The Playlist's projection: a folded lane belongs to an owner track, and rows may be drawn out of order.
pub trait TrackProjection {
    fn owner_of(&self, _track: i32) -> i32 {
        -1
    }
    fn lane_hidden(&self, _owner: i32) -> bool {
        false
    }
    fn row(&self, track: i32) -> i32 {
        track
    }
    fn track_at(&self, row: i32) -> i32 {
        row
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Identity;

impl TrackProjection for Identity {}

/// How the rows are shown (the Playlist's layout switches).
#[derive(Clone, Copy, Debug)]
pub struct HeightOptions {
    pub hide_collapsed_groups: bool,
    pub simple_headers: bool,
    pub show_hidden_tracks: bool,
    pub live_style: bool,
    pub tall_live_lanes: bool,
    pub simple_track_height: i32,
    pub live_track_height: i32,
    pub live_collapsed_height: i32,
    /// the UI's track zoom (`trackZoom`)
    pub track_zoom: f32,
}

impl Default for HeightOptions {
    fn default() -> Self {
        Self {
            hide_collapsed_groups: false,
            simple_headers: false,
            show_hidden_tracks: false,
            live_style: false,
            tall_live_lanes: false,
            simple_track_height: 38,
            live_track_height: LIVE_TRACK_HEIGHT,
            live_collapsed_height: LIVE_COLLAPSED_HEIGHT,
            track_zoom: 1.0,
        }
    }
}

pub fn scaled_height(stored: i32, zoom: f32) -> i32 {
    ((stored as f32 * zoom).round() as i32).clamp(8, 640)
}

pub fn base_row_height(song: &Song, o: &HeightOptions) -> i32 {
    if o.simple_headers {
        return o.simple_track_height;
    }
    if o.live_style {
        return if o.tall_live_lanes { o.live_track_height } else { o.live_collapsed_height };
    }
    clamp_track_height(song.playlist_row_height)
}

/// The height of one Playlist row (0: hidden), as the C++ `heightOf`.
pub fn height_of(song: &Song, track: i32, o: &HeightOptions, projection: &dyn TrackProjection) -> i32 {
    let tracks = &song.playlist_tracks;
    if let Some(owner) = (projection.owner_of(track) >= 0).then(|| projection.owner_of(track)) {
        if projection.lane_hidden(owner) {
            return 0;
        }
    }
    let any_hidden = tracks.iter().any(|t| t.hidden);
    if any_hidden && !o.show_hidden_tracks && track >= 0 && (track as usize) < tracks.len() && tracks[track as usize].hidden {
        return 0;
    }
    if noteedit::is_folded_away(song, track) {
        return if o.hide_collapsed_groups { 0 } else { FOLDED_HEIGHT };
    }
    if o.simple_headers && track >= 0 && (track as usize) < tracks.len() && tracks[track as usize].take_lane && tracks[track as usize].grouped {
        return 0;
    }
    if lynx_core::song::arrangeops::is_folded(song, track) {
        return LIVE_FOLDED_HEIGHT;
    }
    let track_def = track >= 0 && (track as usize) < tracks.len();
    if track_def && tracks[track as usize].locked_height > 0 {
        return clamp_track_height(tracks[track as usize].locked_height);
    }
    let h = if track_def { tracks[track as usize].height } else { 0 };
    scaled_height(if h > 0 { clamp_track_height(h) } else { base_row_height(song, o) }, o.track_zoom)
}

/// The heights of every track, as the Playlist keeps them.
pub fn track_layout(song: &Song, o: &HeightOptions, projection: &dyn TrackProjection, count: i32) -> TrackLayout {
    TrackLayout { heights: (0..count.max(0)).map(|t| height_of(song, t, o, projection)).collect(), fallback: base_row_height(song, o) }
}

/// A header's left edge: one step per folder level (FL's groups: 2 px for a header, 8 for a member).
pub fn header_indent(song: &Song, track: i32) -> i32 {
    let depth = noteedit::folder_depth(song, track);
    if depth > 0 { GROUP_INDENT * depth } else { 2 }
}

/// Sets the height of some tracks (a resize drag / the Size menu), unlocking them; 0 when it is the base height.
pub fn set_track_heights(song: &mut Song, tracks: &[i32], height: i32, base: i32) {
    for &t in tracks {
        if t < 0 {
            continue;
        }
        if song.playlist_tracks.len() <= t as usize {
            song.playlist_tracks.resize(t as usize + 1, Default::default());
        }
        let track = &mut song.playlist_tracks[t as usize];
        track.height = if height == base { 0 } else { clamp_track_height(height) };
        track.locked_height = -1; // a new size unlocks it (FL's Size menu)
    }
}

// --- the view ---

/// The Playlist's scrolling frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlaylistView {
    pub header_width: i32,
    pub tracks_top: i32,
    pub header_height: i32,
    pub grid: Rect,
    pub scroll_y: i32,
    pub scroll_ticks: f64,
    pub pixels_per_tick: f64,
    pub layout: TrackLayout,
    /// the drawn row heights when they include lane blocks (empty: the layout's heights)
    pub row_blocks: Vec<i32>,
    pub track_count: i32,
    pub projection: Identity,
}

impl PlaylistView {
    fn block_height(&self, track: i32) -> i32 {
        self.row_blocks.get(track.max(0) as usize).copied().unwrap_or_else(|| self.layout.height_of(track))
    }

    fn block_top(&self, track: i32) -> i32 {
        (0..track.max(0)).map(|t| self.block_height(t)).sum()
    }

    pub fn track_to_y(&self, track: i32) -> i32 {
        self.tracks_top + self.block_top(track) - self.scroll_y
    }

    pub fn y_to_track(&self, y: i32) -> i32 {
        if self.track_count <= 0 {
            return -1;
        }
        let offset = y - self.tracks_top + self.scroll_y;
        let mut top = 0;
        for t in 0..self.track_count {
            let h = self.block_height(t);
            if offset < top + h {
                return t;
            }
            top += h;
        }
        self.track_count - 1
    }

    pub fn tick_to_x(&self, tick: f64) -> f64 {
        self.header_width as f64 + (tick - self.scroll_ticks) * self.pixels_per_tick
    }

    pub fn x_to_tick(&self, x: i32) -> f64 {
        (x - self.header_width) as f64 / self.pixels_per_tick + self.scroll_ticks
    }

    pub fn scroll_ticks_by(&mut self, ticks: f64) {
        self.scroll_ticks = (self.scroll_ticks + ticks).max(0.0);
    }

    /// Clamps the scroll to the content, as updateScrollBars does.
    pub fn clamp_scroll(&mut self, content_height: i32) {
        self.scroll_y = self.scroll_y.clamp(0, (content_height - self.grid.h).max(0));
        self.scroll_ticks = self.scroll_ticks.max(0.0);
    }

    pub fn lane_height_of(&self, lane_height: i32, zoom: f32) -> i32 {
        scaled_height(if lane_height > 0 { clamp_track_height(lane_height) } else { 34 }, zoom)
    }

    /// The total height of a track's automation lanes (0: none shown).
    pub fn lane_block_height(&self, song: &Song, track: i32, lanes_shown: bool, simple_auto_on: &dyn Fn(i32) -> bool, zoom: f32) -> i32 {
        if !lanes_shown || track < 0 || (track as usize) >= song.playlist_tracks.len() || simple_auto_on(track) {
            return 0;
        }
        let t = &song.playlist_tracks[track as usize];
        if t.lanes.is_empty() || t.lanes_folded || t.folded || noteedit::is_folded_away(song, track) || (t.hidden && !true) {
            return 0;
        }
        t.lanes.iter().map(|l| self.lane_height_of(l.height, zoom)).sum()
    }

    /// One lane's row: the track's own row in the Simple automation view, else under the track's row.
    pub fn lane_row(
        &self,
        song: &Song,
        track: i32,
        lane: i32,
        simple_auto_on: &dyn Fn(i32) -> bool,
        simple_auto_lane: &dyn Fn(i32) -> i32,
        lanes_shown: bool,
        zoom: f32,
    ) -> Rect {
        if simple_auto_on(track) {
            return if lane >= 0 && lane == simple_auto_lane(track) {
                Rect::new(0, self.track_to_y(track), self.grid.x + self.grid.w, self.layout.height_of(track))
            } else {
                Rect::default()
            };
        }
        if self.lane_block_height(song, track, lanes_shown, simple_auto_on, zoom) <= 0 {
            return Rect::default();
        }
        let lanes = &song.playlist_tracks[track as usize].lanes;
        if lane < 0 || lane as usize >= lanes.len() {
            return Rect::default();
        }
        let mut y = self.track_to_y(track) + self.layout.height_of(track);
        for l in &lanes[..lane as usize] {
            y += self.lane_height_of(l.height, zoom);
        }
        Rect::new(0, y, self.grid.x + self.grid.w, self.lane_height_of(lanes[lane as usize].height, zoom))
    }

    pub fn lane_body(&self, row: Rect) -> crate::delete_fade::RectF {
        crate::delete_fade::RectF::new(self.grid.x as f32, row.y as f32 + 4.0, self.grid.w as f32, ((row.h - 8) as f32).max(2.0))
    }

    /// The automation lane under a point (`track` -1: none).
    pub fn lane_at(&self, song: &Song, p: (i32, i32), lanes_shown: bool, simple_automation: bool, simple_auto_on: &dyn Fn(i32) -> bool, simple_auto_lane: &dyn Fn(i32) -> i32, zoom: f32) -> (i32, i32) {
        let (x, y) = p;
        if simple_automation && x >= self.header_width && y >= self.tracks_top && y < self.grid.y + self.grid.h {
            let track = self.y_to_track(y);
            if simple_auto_on(track) {
                let lane = simple_auto_lane(track);
                return if lane >= 0 { (track, lane) } else { (-1, -1) };
            }
        }
        if !lanes_shown || y < self.header_height || y >= self.grid.y + self.grid.h {
            return (-1, -1);
        }
        let track = self.y_to_track(y);
        if track < 0 || (track as usize) >= song.playlist_tracks.len() {
            return (-1, -1);
        }
        if self.lane_block_height(song, track, lanes_shown, simple_auto_on, zoom) <= 0 || y < self.track_to_y(track) + self.layout.height_of(track) {
            return (-1, -1);
        }
        let lanes = &song.playlist_tracks[track as usize].lanes;
        for i in 0..lanes.len() {
            let row = self.lane_row(song, track, i as i32, simple_auto_on, simple_auto_lane, lanes_shown, zoom);
            if y >= row.y && y < row.y + row.h {
                return (track, i as i32);
            }
        }
        (-1, -1)
    }

    /// The automation of a lane, when it exists.
    pub fn lane_automation(song: &Song, track: i32, lane: i32) -> i32 {
        if track < 0 || (track as usize) >= song.playlist_tracks.len() {
            return -1;
        }
        let lanes = &song.playlist_tracks[track as usize].lanes;
        if lane < 0 || lane as usize >= lanes.len() {
            return -1;
        }
        let a = lanes[lane as usize].automation;
        if a >= 0 && (a as usize) < song.automations.size() { a } else { -1 }
    }
}

/// The Playlist's clip drawing style.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipStyle {
    Live,
    Fl,
    Lynx,
}

/// The rectangle of a clip body (the C++ `clipRectAt`).
pub fn clip_rect_at(x0: f32, x1: f32, y: f32, track_height: i32, style: ClipStyle) -> crate::delete_fade::RectF {
    use crate::delete_fade::RectF;
    match style {
        ClipStyle::Live => RectF::new(x0, y, (x1 - x0).max(3.0), track_height as f32 - 2.0),
        ClipStyle::Fl => RectF::new(x0, y, (x1 - x0 - 1.0).max(3.0), track_height as f32 - 1.0),
        ClipStyle::Lynx => RectF::new(x0, y + 1.0, (x1 - x0 - 1.0).max(3.0), track_height as f32 - 3.0),
    }
}

/// A clip's bounds in the view.
pub fn clip_bounds(view: &PlaylistView, index: usize, song: &Song, style: ClipStyle) -> Rect {
    let Some(c) = song.playlist.get(index) else { return Rect::default() };
    let x0 = view.tick_to_x(c.start as f64) as f32;
    let x1 = view.tick_to_x(c.end() as f64) as f32;
    let r = clip_rect_at(x0, x1, view.track_to_y(c.track) as f32, view.layout.height_of(c.track), style);
    r.smallest_integer_container()
}

/// Where on an item spanning `[x0, x1)` a mouse at `x` is (core/EditorGestures.h).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zone {
    Outside,
    Body,
    LeftEdge,
    RightEdge,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EdgeRules {
    pub grab: f64,
    pub minimum_hit: f64,
    pub minimum_for_left: f64,
    pub allow_left: bool,
}

impl Default for EdgeRules {
    fn default() -> Self {
        Self { grab: 6.0, minimum_hit: 4.0, minimum_for_left: 16.0, allow_left: true }
    }
}

pub fn zone_at(x: f64, x0: f64, x1: f64, rules: EdgeRules) -> Zone {
    let right = x1.max(x0 + rules.minimum_hit);
    if x < x0 || x >= right {
        return Zone::Outside;
    }
    let width = right - x0;
    let edge = (width / 4.0).clamp(2.0, rules.grab);
    if x >= right - edge {
        return Zone::RightEdge;
    }
    if rules.allow_left && width >= rules.minimum_for_left && x < x0 + edge {
        return Zone::LeftEdge;
    }
    Zone::Body
}

/// The clip under a point: index, and whether it is on its right / left edge (the topmost clip wins).
pub fn clip_at(view: &PlaylistView, song: &Song, x: i32, y: i32, allow_left: bool) -> Option<(usize, bool, bool)> {
    let track = view.y_to_track(y);
    for i in (0..song.playlist.size()).rev() {
        let c = &song.playlist[i];
        if c.track != track {
            continue;
        }
        // the left edge only on clips wide enough to still be grabbed in the middle
        let rules = EdgeRules { minimum_for_left: 24.0, allow_left, ..EdgeRules::default() };
        match zone_at(x as f64, view.tick_to_x(c.start as f64), view.tick_to_x(c.end() as f64), rules) {
            Zone::Outside => {}
            zone => return Some((i, zone == Zone::RightEdge, zone == Zone::LeftEdge)),
        }
    }
    None
}

/// A sample drop on an audio-clip track: the clip index, or None; `nothing` is FL's "no channel behind a pattern clip".
pub fn sample_drop_target(
    view: &PlaylistView,
    song: &Song,
    p: (i32, i32),
    is_sample_file: bool,
    is_video_file: bool,
    shift_down: bool,
    pattern_layout: bool,
    simple_headers: bool,
) -> (Option<usize>, bool) {
    if simple_headers
        || !pattern_layout
        || p.0 < view.header_width
        || p.1 < view.tracks_top
        || p.1 >= view.grid.y + view.grid.h
        || p.0 >= view.grid.x + view.grid.w
        || !is_sample_file
        || is_video_file
        || shift_down
    {
        return (None, false);
    }
    let Some((index, _, _)) = clip_at(view, song, p.0, p.1, true) else { return (None, false) };
    let Some(clip) = song.playlist.get(index) else { return (None, false) };
    if clip.kind == lynx_core::song::clip::ClipKind::Pattern {
        return (None, true);
    }
    let channel = clip.channel;
    if clip.kind != lynx_core::song::clip::ClipKind::Audio
        || channel < 0
        || (channel as usize) >= song.channels.size()
        || song.channels[channel as usize].instrument != lynx_core::song::channel::InstrumentKind::AudioClip
    {
        return (None, false);
    }
    (Some(index), false)
}

/// The range a Playlist key command acts on: a helper for the host's selected track range.
pub fn range_in_song(r: &TrackRange) -> bool {
    !r.empty()
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::channel::InstrumentKind;
    use lynx_core::song::clip::ClipKind;
    use lynx_core::song::links::AutomationLane;
    use lynx_core::song::PlaylistTrack;

    fn song() -> Song {
        let mut s = Song::default();
        s.playlist_tracks = vec![PlaylistTrack::default(), PlaylistTrack::default(), PlaylistTrack::default()];
        s.playlist_tracks[0].height = 40;
        s.playlist_tracks[1].height = 20;
        s.playlist_tracks[2].height = 60;
        s
    }

    fn view() -> PlaylistView {
        PlaylistView {
            header_width: 100,
            tracks_top: 50,
            header_height: 30,
            grid: Rect::new(100, 50, 800, 400),
            scroll_y: 0,
            scroll_ticks: 0.0,
            pixels_per_tick: 0.1,
            layout: TrackLayout { heights: vec![40, 20, 60], fallback: 38 },
            row_blocks: Vec::new(),
            track_count: 3,
            projection: Identity,
        }
    }

    #[test]
    fn track_heights_and_layouts() {
        assert_eq!(clamp_track_height(1), 16);
        assert_eq!(clamp_track_height(9999), 528);
        assert_eq!(even_track_height(21), 20);
        assert_eq!(height_for_fl_size(1.0, DEFAULT_TRACK_HEIGHT), 38);
        assert_eq!(height_for_fl_size(2.0, DEFAULT_TRACK_HEIGHT), 60);
        assert_eq!(height_for_fl_size(f64::NAN, DEFAULT_TRACK_HEIGHT), 38); // (not >= 0: 1.0)
        assert!((fl_size_for_height(38, DEFAULT_TRACK_HEIGHT) - 1.0).abs() < 1e-6);
        assert_eq!(fl_size_for_height(0, DEFAULT_TRACK_HEIGHT), 1.0);
        assert_eq!(fl_row_height_for_zoom(16), 48);
        assert_eq!(fl_row_height_for_zoom(-5), 16);
        assert_eq!(fl_zoom_for_row_height(48), 16);
        let l = TrackLayout { heights: vec![40, 0, 20], fallback: 38 };
        assert_eq!(l.height_of(0), 40);
        assert_eq!(l.height_of(1), 38);
        assert_eq!(l.height_of(9), 38);
        assert_eq!(l.top(2), 78);
        assert_eq!(l.track_at(0, 3), 0);
        assert_eq!(l.track_at(39, 3), 0);
        assert_eq!(l.track_at(40, 3), 1);
        assert_eq!(l.track_at(1000, 3), 2);
        assert_eq!(l.track_at(10, 0), -1);
        assert_eq!(l.tops(3), vec![0, 40, 78]);
    }

    #[test]
    fn the_row_height_rules() {
        let mut s = song();
        let o = HeightOptions::default();
        assert_eq!(base_row_height(&s, &o), clamp_track_height(s.playlist_row_height));
        assert_eq!(height_of(&s, 0, &o, &Identity), 40);
        assert_eq!(height_of(&s, 1, &o, &Identity), 20);
        assert_eq!(height_of(&s, 9, &o, &Identity), base_row_height(&s, &o));
        // a locked height wins
        s.playlist_tracks[1].locked_height = 100;
        assert_eq!(height_of(&s, 1, &o, &Identity), 100);
        // hidden
        s.playlist_tracks[2].hidden = true;
        assert_eq!(height_of(&s, 2, &o, &Identity), 0);
        let shown = HeightOptions { show_hidden_tracks: true, ..o };
        assert_eq!(height_of(&s, 2, &shown, &Identity), 60);
        // a folded group member
        s.playlist_tracks[0].grouped = true;
        s.playlist_tracks[1].grouped = true;
        s.playlist_tracks[0].collapsed = true;
        assert_eq!(height_of(&s, 1, &o, &Identity), FOLDED_HEIGHT);
        assert_eq!(height_of(&s, 1, &HeightOptions { hide_collapsed_groups: true, ..o }, &Identity), 0);
        // the zoom is applied to the stored height and clamped
        assert_eq!(scaled_height(40, 2.0), 80);
        assert_eq!(scaled_height(40, 0.0), 8);
        assert_eq!(scaled_height(1000, 2.0), 640);
        // a lane of a hidden owner is 0
        struct HideOwner;
        impl TrackProjection for HideOwner {
            fn owner_of(&self, t: i32) -> i32 { if t == 1 { 0 } else { -1 } }
            fn lane_hidden(&self, owner: i32) -> bool { owner == 0 }
        }
        assert_eq!(height_of(&s, 1, &o, &HideOwner), 0);
        // the layout
        let l = track_layout(&s, &o, &Identity, 3);
        assert_eq!(l.heights.len(), 3);
        assert_eq!(header_indent(&s, 0), 2);
    }

    #[test]
    fn setting_heights() {
        let mut s = song();
        set_track_heights(&mut s, &[1], 38, 38);
        assert_eq!(s.playlist_tracks[1].height, 0);
        set_track_heights(&mut s, &[1], 100, 38);
        assert_eq!(s.playlist_tracks[1].height, 100);
        assert_eq!(s.playlist_tracks[1].locked_height, -1);
        set_track_heights(&mut s, &[5], 50, 38);
        assert_eq!(s.playlist_tracks.len(), 6);
        assert_eq!(s.playlist_tracks[5].height, 50);
        set_track_heights(&mut s, &[-1], 50, 38); // ignored
    }

    #[test]
    fn the_view_maps_ticks_and_tracks() {
        let mut v = view();
        assert_eq!(v.track_to_y(0), 50);
        assert_eq!(v.track_to_y(1), 90);
        assert_eq!(v.track_to_y(2), 110);
        assert_eq!(v.y_to_track(50), 0);
        assert_eq!(v.y_to_track(89), 0);
        assert_eq!(v.y_to_track(90), 1);
        assert_eq!(v.y_to_track(109), 1);
        assert_eq!(v.y_to_track(110), 2);
        assert_eq!(v.y_to_track(9999), 2);
        v.scroll_y = 30;
        assert_eq!(v.track_to_y(1), 60);
        assert_eq!(v.y_to_track(60), 1);
        assert_eq!(v.tick_to_x(100.0), 110.0);
        assert_eq!(v.tick_to_x(0.0), 100.0);
        assert_eq!(v.x_to_tick(110), 100.0);
        v.scroll_ticks_by(-500.0);
        assert_eq!(v.scroll_ticks, 0.0);
        v.scroll_ticks_by(200.0);
        assert_eq!(v.scroll_ticks, 200.0);
        v.clamp_scroll(500);
        assert_eq!(v.scroll_y, 30);
        v.scroll_y = 1000;
        v.clamp_scroll(500);
        assert_eq!(v.scroll_y, 100); // grid height 400, content 500
    }

    #[test]
    fn lanes() {
        let mut s = song();
        s.playlist_tracks[0].lanes.push(AutomationLane { automation: 3, height: 30 });
        s.playlist_tracks[0].lanes.push(AutomationLane { automation: 4, height: 0 });
        let mut v = view();
        v.row_blocks = vec![104, 20, 60];
        assert_eq!(v.lane_height_of(30, 1.0), 30);
        assert_eq!(v.lane_height_of(0, 1.0), 34);
        assert_eq!(v.lane_block_height(&s, 0, true, &|_| false, 1.0), 64);
        assert_eq!(v.lane_block_height(&s, 0, false, &|_| false, 1.0), 0);
        assert_eq!(v.lane_block_height(&s, 0, true, &|_| true, 1.0), 0); // the Simple view draws it on the track's row
        s.playlist_tracks[0].lanes_folded = true;
        assert_eq!(v.lane_block_height(&s, 0, true, &|_| false, 1.0), 0);
        s.playlist_tracks[0].lanes_folded = false;
        let row = v.lane_row(&s, 0, 0, &|_| false, &|_| -1, true, 1.0);
        assert_eq!(row, Rect::new(0, 90, 900, 30));
        let row = v.lane_row(&s, 0, 1, &|_| false, &|_| -1, true, 1.0);
        assert_eq!(row, Rect::new(0, 120, 900, 34));
        let body = v.lane_body(row);
        assert_eq!((body.x, body.y, body.w, body.h), (100.0, 124.0, 800.0, 26.0));
        assert_eq!(v.lane_row(&s, 0, 2, &|_| false, &|_| -1, true, 1.0), Rect::default());
        // the Simple automation view: the track's own row
        assert_eq!(v.lane_row(&s, 0, 1, &|_| true, &|_| 1, true, 1.0), Rect::new(0, 50, 900, 40));
        assert_eq!(v.lane_row(&s, 0, 0, &|_| true, &|_| 1, true, 1.0), Rect::default());
        // lane hit testing
        assert_eq!(v.lane_at(&s, (200, 95), true, false, &|_| false, &|_| -1, 1.0), (0, 0));
        assert_eq!(v.lane_at(&s, (200, 125), true, false, &|_| false, &|_| -1, 1.0), (0, 1));
        assert_eq!(v.lane_at(&s, (200, 45), true, false, &|_| false, &|_| -1, 1.0), (-1, -1)); // above the rows
        assert_eq!(v.lane_at(&s, (200, 95), false, false, &|_| false, &|_| -1, 1.0), (-1, -1)); // lanes off
        assert_eq!(v.lane_at(&s, (200, 95), true, true, &|_| true, &|_| 0, 1.0), (0, 0)); // Simple view
        assert_eq!(v.lane_at(&s, (200, 95), true, true, &|_| true, &|_| -1, 1.0), (-1, -1));
        s.automations.edit().resize(4, Default::default());
        assert_eq!(PlaylistView::lane_automation(&s, 0, 0), 3);
        assert_eq!(PlaylistView::lane_automation(&s, 0, 9), -1);
        assert_eq!(PlaylistView::lane_automation(&s, 9, 0), -1);
    }

    #[test]
    fn clip_rectangles_and_hit_testing() {
        let mut s = song();
        s.playlist.push(Clip { track: 1, start: 100, length: 500, ..Default::default() });
        s.playlist.push(Clip { track: 1, start: 300, length: 900, ..Default::default() });
        let v = view();
        assert_eq!(clip_rect_at(0.0, 100.0, 10.0, 20, ClipStyle::Lynx), crate::delete_fade::RectF::new(0.0, 11.0, 99.0, 17.0));
        assert_eq!(clip_rect_at(0.0, 1.0, 10.0, 20, ClipStyle::Fl).w, 3.0); // at least 3 px
        let bounds = clip_bounds(&v, 0, &s, ClipStyle::Fl);
        assert_eq!(bounds, Rect::new(110, 90, 49, 19)); // tick 100 = x 110, end 600 = x 160, row 90 h 20
        // the later clip is on top
        let hit = clip_at(&v, &s, 140, 95, true).unwrap();
        assert_eq!(hit.0, 1);
        assert!(!hit.1 && !hit.2); // the body
        let hit = clip_at(&v, &s, 219, 95, true).unwrap();
        assert_eq!(hit.0, 1);
        assert!(hit.1); // the right edge
        // the body of the earlier clip where the later one does not reach
        let hit = clip_at(&v, &s, 120, 95, true).unwrap();
        assert_eq!(hit.0, 0);
        assert_eq!(zone_at(50.0, 0.0, 100.0, EdgeRules::default()), Zone::Body);
        assert_eq!(zone_at(99.0, 0.0, 100.0, EdgeRules::default()), Zone::RightEdge);
        assert_eq!(zone_at(1.0, 0.0, 100.0, EdgeRules::default()), Zone::LeftEdge);
        assert_eq!(zone_at(1.0, 0.0, 15.0, EdgeRules::default()), Zone::Body); // too narrow for a left edge
        assert_eq!(zone_at(-1.0, 0.0, 100.0, EdgeRules::default()), Zone::Outside);
        assert_eq!(zone_at(100.0, 0.0, 100.0, EdgeRules::default()), Zone::Outside);
        // the left edge can be turned off
        assert_eq!(zone_at(1.0, 0.0, 100.0, EdgeRules { allow_left: false, ..EdgeRules::default() }), Zone::Body);
        // a clip of another track is not found
        assert_eq!(clip_at(&v, &s, 140, 200, true), None);
    }

    #[test]
    fn sample_drops() {
        let mut s = song();
        s.channels.push(Default::default());
        s.channels[0].instrument = InstrumentKind::AudioClip;
        s.playlist.push(Clip { track: 1, start: 100, length: 500, channel: 0, kind: ClipKind::Audio, ..Default::default() });
        s.playlist.push(Clip { track: 1, start: 800, length: 100, channel: 0, kind: ClipKind::Pattern, ..Default::default() });
        let v = view();
        assert_eq!(sample_drop_target(&v, &s, (120, 95), true, false, false, true, false), (Some(0), false));
        // a pattern clip: FL's "nothing" and no target
        assert_eq!(sample_drop_target(&v, &s, (185, 95), true, false, false, true, false), (None, true));
        // refusals
        assert_eq!(sample_drop_target(&v, &s, (120, 95), false, false, false, true, false), (None, false)); // not a sample
        assert_eq!(sample_drop_target(&v, &s, (120, 95), true, true, false, true, false), (None, false)); // a video
        assert_eq!(sample_drop_target(&v, &s, (120, 95), true, false, true, true, false), (None, false)); // Shift
        assert_eq!(sample_drop_target(&v, &s, (120, 95), true, false, false, false, false), (None, false)); // not Pattern layout
        assert_eq!(sample_drop_target(&v, &s, (120, 95), true, false, false, true, true), (None, false)); // Simple headers
        assert_eq!(sample_drop_target(&v, &s, (10, 95), true, false, false, true, false), (None, false)); // the header
        // an audio clip whose channel is not an AudioClip channel
        s.channels[0].instrument = InstrumentKind::Sampler;
        assert_eq!(sample_drop_target(&v, &s, (120, 95), true, false, false, true, false), (None, false));
        assert!(range_in_song(&TrackRange { from: 0, to: 10, tracks: vec![0], lane_automation: -1 }));
        assert!(!range_in_song(&TrackRange::default()));
    }

    #[test]
    fn track_style_clip_rects() {
        let live = clip_rect_at(0.0, 100.0, 10.0, 20, ClipStyle::Live);
        assert_eq!((live.w, live.h), (100.0, 18.0));
        let fl = clip_rect_at(0.0, 100.0, 10.0, 20, ClipStyle::Fl);
        assert_eq!((fl.w, fl.h), (99.0, 19.0));
        let lynx = clip_rect_at(0.0, 100.0, 10.0, 20, ClipStyle::Lynx);
        assert_eq!((lynx.y, lynx.w, lynx.h), (11.0, 99.0, 17.0));
    }
}

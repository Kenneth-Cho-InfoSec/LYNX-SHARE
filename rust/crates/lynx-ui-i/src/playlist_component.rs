//! Pure decisions of `src/ui/PlaylistComponent.cpp` that the JUCE component only applies: the tracks a track menu acts
//! on, the clip keys a selection is kept by, the clip keys of an undo step, the cached picture's shift decision and the
//! scroll limits. No drawing, no widgets: the Playlist's painting and JUCE controls stay with the host.

use lynx_core::song::{Clip, ClipKind};
use lynx_platform::playlist_view::{fl_row_height_for_zoom, fl_zoom_for_row_height, FL_MAX_ZOOM_LEVEL, MIN_TRACK_HEIGHT};
use lynx_platform::value_control::Hint;
use lynx_platform::window_places::Rect;
use crate::gesture::{wheel_zoom_factor, zone_at, EdgeRules, Zone};

// --- the track menu's tracks ------------------------------------------------------------------------------------------

/// The menu's track and, when it is one of them, the other selected tracks (sorted).
pub fn menu_tracks(track: i32, track_selected: bool, selected_tracks: &[i32]) -> Vec<i32> {
    if !track_selected || selected_tracks.len() < 2 {
        return vec![track];
    }
    let mut out = selected_tracks.to_vec();
    if !out.contains(&track) {
        out.push(track);
    }
    out.sort_unstable();
    out
}

// --- the clip under the mouse ----------------------------------------------------------------------------------------

/// What `clip_at` reads from the Playlist: its rows, its clips and the view.
pub trait ClipHitGeometry {
    fn clip_count(&self) -> i32;
    fn clip_track(&self, index: i32) -> i32;
    fn clip_start(&self, index: i32) -> i64;
    fn clip_end(&self, index: i32) -> i64;
    fn track_at_y(&self, y: i32) -> i32;
    fn tick_to_x(&self, tick: f64) -> f64;
    /// FL's Edit › "Allow resizing from left".
    fn left_resizing(&self) -> bool;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClipHit {
    pub index: i32,
    pub right_edge: bool,
    pub left_edge: bool,
}

/// The clip under `(x, y)`: the last drawn one (the C++ loops from the end), on the row's track, with
/// its edge zones. The left edge only on clips wide enough to still be grabbed in the middle (24 px),
/// and only when left resizing is on.
pub fn clip_at(g: &dyn ClipHitGeometry, x: i32, y: i32) -> Option<ClipHit> {
    let track = g.track_at_y(y);
    for i in (0..g.clip_count()).rev() {
        if g.clip_track(i) != track {
            continue;
        }
        let rules = EdgeRules { minimum_for_left: 24.0, allow_left: g.left_resizing(), ..Default::default() };
        let zone = zone_at(x as f64, g.tick_to_x(g.clip_start(i) as f64), g.tick_to_x(g.clip_end(i) as f64), rules);
        if zone != Zone::Outside {
            return Some(ClipHit { index: i, right_edge: zone == Zone::RightEdge, left_edge: zone == Zone::LeftEdge });
        }
    }
    None
}

/// The pattern clips whose pattern is in `patterns` (FL's "Select by pattern"): their indices, in
/// Playlist order. Audio and automation clips never match.
pub fn clips_of_patterns(clips: &[Clip], patterns: &[i32]) -> Vec<i32> {
    let mut found = Vec::new();
    for (i, c) in clips.iter().enumerate() {
        if c.kind == ClipKind::Pattern && patterns.contains(&c.pattern) {
            found.push(i as i32);
        }
    }
    found
}

/// How many clips play a track clip (`PlaylistComponent::trackClipUseCount`), counted once per
/// song: the published uses, and only when the song has track clips at all. Out of range: 0.
pub fn track_clip_use_count(song: &lynx_core::song::Song, pattern: i32) -> i32 {
    let uses = if lynx_core::song::trackclips::count(song) > 0 {
        lynx_core::song::trackclips::uses(song)
    } else {
        Vec::new()
    };
    if pattern >= 0 && (pattern as usize) < uses.len() {
        uses[pattern as usize]
    } else {
        0
    }
}

/// The link-tracks plan's text (`PlaylistComponent::describeLinkPlan`): the changes, the repeating
/// tracks, at most 24 lines, and the undo note.
pub fn describe_link_plan(report: &lynx_core::song::playlistops::autolink::Report) -> String {
    use lynx_core::song::playlistops::autolink::ChangeKind;
    let insert = |m: i32| if m <= 0 { "Master".to_string() } else { format!("Insert {m}") };
    let named = |name: &str| if name.is_empty() { String::new() } else { format!(" ({name})") };
    let bullet = "\u{2022}  ";
    let mut lines = Vec::new();
    for c in &report.changes {
        let line = match c.kind {
            ChangeKind::LinkTrack => {
                let mut line = format!("Track {} is linked to insert {}", c.to, c.to);
                if !c.name.is_empty() {
                    line += &format!(" ({})", c.name);
                }
                line
            }
            ChangeKind::MoveInsert => {
                format!("{}{} moves to insert {}, with its effects and routing", insert(c.from), named(&c.name), c.to)
            }
            ChangeKind::RouteInsert => {
                format!("{}{} sends into insert {} instead of the Master", insert(c.from), named(&c.name), c.to)
            }
            ChangeKind::RouteChannel => {
                let mut line = format!("{}: {} \u{2192} insert {}", c.name, insert(c.from), c.to);
                if c.changes_sound {
                    line += "  (its sound changes: the effects or settings of the insert it leaves or joins apply)";
                }
                line
            }
        };
        lines.push(format!("{bullet}{line}"));
    }
    for (track, home) in &report.repeats {
        lines.push(format!(
            "{bullet}Track {} only repeats Track {}'s instruments: it stays unlinked and plays through insert {}",
            track + 1,
            home + 1,
            home + 1
        ));
    }
    const SHOWN: usize = 24;
    if lines.len() > SHOWN {
        let more = lines.len() - SHOWN;
        lines.truncate(SHOWN);
        lines.push(format!("...and {more} more"));
    }
    format!(
        "Playlist track N becomes mixer insert N: what a track's own instruments and samples play goes through its insert, and its header's M, S, volume and pan are the insert's. This changes:\n\n{}\n\nIt is one step: Edit \u{203a} Undo takes it all back.",
        lines.join("\n")
    )
}

// --- the activity strips -----------------------------------------------------------------------------------------------

/// Each pattern's mixer inserts: its notes' channels' mixer tracks, sorted and without duplicates
/// (`PlaylistComponent::activityLevelOf`'s per-song table).
pub fn pattern_inserts(song: &lynx_core::song::Song) -> Vec<Vec<i32>> {
    let mut out = Vec::with_capacity(song.patterns.len());
    for p in &song.patterns {
        let mut list = Vec::new();
        for n in p.notes.iter() {
            if n.channel >= 0 && (n.channel as usize) < song.channels.len() {
                list.push(song.channels[n.channel as usize].mixer_track);
            }
        }
        list.sort_unstable();
        list.dedup();
        out.push(list);
    }
    out
}

/// The activity strip's brightness step 1..4 for a level (-1: no audio, full). FL's -9 / -18 / -30 dB.
pub fn activity_step(level: f32) -> i8 {
    if level < 0.0 {
        return 4;
    }
    let db = if level > 0.0 { (20.0 * level.log10()).max(-100.0) } else { -100.0 };
    if db > -9.0 {
        4
    } else if db > -18.0 {
        3
    } else if db > -30.0 {
        2
    } else {
        1
    }
}

/// A picker drag's text (`PlaylistComponent::pickerDragDescription`): `lynx-picker|<kind>|<entries>`.
pub fn picker_drag_description(kind: ClipKind, entries: &[i32]) -> String {
    let list: Vec<String> = entries.iter().map(|e| e.to_string()).collect();
    format!("lynx-picker|{}|{}", kind_code(kind), list.join(","))
}

fn kind_code(kind: ClipKind) -> i32 {
    match kind {
        ClipKind::Pattern => 0,
        ClipKind::Audio => 1,
        ClipKind::Automation => 2,
    }
}

fn kind_of(code: i32) -> Option<ClipKind> {
    match code {
        0 => Some(ClipKind::Pattern),
        1 => Some(ClipKind::Audio),
        2 => Some(ClipKind::Automation),
        _ => None,
    }
}

/// JUCE's `String::getIntValue`: the leading integer, 0 when there is none.
fn int_value(s: &str) -> i32 {
    let s = s.trim_start();
    let bytes = s.as_bytes();
    let mut i = 0;
    if i < bytes.len() && (bytes[i] == b'-' || bytes[i] == b'+') {
        i += 1;
    }
    let start = i;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i == start {
        return 0;
    }
    s[..i].parse().unwrap_or(0)
}

/// The picker drag's kind and entries (`PlaylistComponent::pickerDrag`): the prefix, three parts, a
/// known kind, and at least one non-empty entry.
pub fn parse_picker_drag(text: &str) -> Option<(ClipKind, Vec<i32>)> {
    if !text.starts_with("lynx-picker|") {
        return None;
    }
    let parts: Vec<&str> = text.split('|').collect();
    if parts.len() != 3 {
        return None;
    }
    let kind = kind_of(int_value(parts[1]))?;
    let entries: Vec<i32> = parts[2].split(',').filter(|e| !e.is_empty()).map(int_value).collect();
    if entries.is_empty() {
        return None;
    }
    Some((kind, entries))
}

// --- clip keys (a selection kept by content over undo / redo) ---------------------------------------------------------

/// A clip's content key: what `selkeep::remap` compares. `source` is the pattern, the audio channel or the automation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ClipKey {
    pub track: i32,
    pub kind: i32,
    pub source: i32,
    pub start: i64,
    pub length: i64,
}

pub fn clip_key(c: &Clip) -> ClipKey {
    ClipKey {
        track: c.track,
        kind: match c.kind {
            ClipKind::Pattern => 0,
            ClipKind::Audio => 1,
            ClipKind::Automation => 2,
        },
        source: match c.kind {
            ClipKind::Audio => c.channel,
            ClipKind::Automation => c.automation,
            ClipKind::Pattern => c.pattern,
        },
        start: c.start,
        length: c.length,
    }
}

/// Every clip's key, in Playlist order.
pub fn clip_keys_in_order(clips: &[Clip]) -> Vec<ClipKey> {
    clips.iter().map(clip_key).collect()
}

/// The keys of `indices` (out of range skipped), sorted.
pub fn clip_keys(clips: &[Clip], indices: &[i32]) -> Vec<ClipKey> {
    let mut keys: Vec<ClipKey> = indices.iter().filter_map(|&i| clips.get(i as usize)).map(clip_key).collect();
    keys.sort_unstable();
    keys
}

// --- the cached picture -----------------------------------------------------------------------------------------------

/// What the cached picture depends on beyond what repaints say (round 174e2).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CacheView {
    pub scroll_ticks: f64,
    pub scroll_y: i32,
    pub pixels_per_tick: f64,
    pub tracks_height: i32,
    pub tracks: i32,
    /// The Ripple / Performance tags in the grid's corner (they do not scroll).
    pub overlays: bool,
    pub width: i32,
    pub height: i32,
}

impl Default for CacheView {
    fn default() -> Self {
        Self {
            scroll_ticks: -1.0,
            scroll_y: -1,
            pixels_per_tick: 0.0,
            tracks_height: 0,
            tracks: 0,
            overlays: false,
            width: 0,
            height: 0,
        }
    }
}

/// `cacheView()`: the unpinned rows' scroll plus the pinned band's own scroll and height, folded into the y key.
#[allow(clippy::too_many_arguments)]
pub fn cache_view(
    scroll_ticks: f64,
    scroll_y: i32,
    band_scroll: i32,
    pinned_rows: i32,
    pixels_per_tick: f64,
    tracks_height: i32,
    tracks: i32,
    overlays: bool,
    width: i32,
    height: i32,
) -> CacheView {
    CacheView {
        scroll_ticks,
        scroll_y: scroll_y + band_scroll * 1_000_003 + pinned_rows * 7919,
        pixels_per_tick,
        tracks_height,
        tracks,
        overlays,
        width,
        height,
    }
}

/// The picture of view `from` shown as `to` by shifting it: the area that moves and by how much (whole pixels).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CacheShift {
    pub area: Rect,
    /// The pattern blocks under the grid.
    pub also_changed: Rect,
    pub dx: i32,
    pub dy: i32,
}

/// The component geometry `cacheShift` reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CacheGeometry {
    pub grid: Rect,
    pub header_width: i32,
    pub ruler_top: i32,
    /// The rows of the pinned band (they do not move with the rows).
    pub pinned_rows: i32,
    /// The component's height.
    pub height: i32,
}

fn whole(d: i32, scale: f32) -> bool {
    let v = d as f32 * scale;
    (v - v.round()).abs() < 0.01
}

fn right(r: Rect) -> i32 {
    r.x + r.w
}

fn bottom(r: Rect) -> i32 {
    r.y + r.h
}

/// The picture of view `from` shown as `to` by shifting it: the area that moves and by how much (whole physical
/// pixels). Horizontal: the ruler and the lanes (the headers stay); vertical: the headers and the lanes (the ruler
/// stays). `None`: not a plain scroll (zoom, resize, track heights, both directions at once, the corner tags).
///
/// The sticky titles and held header bands are the host's drawing repair (they need the clip's title font and its
/// painted header); this is the picture's area and shift.
pub fn cache_shift(from: &CacheView, to: &CacheView, scale: f32, geometry: &CacheGeometry) -> Option<CacheShift> {
    if from.pixels_per_tick != to.pixels_per_tick
        || from.tracks_height != to.tracks_height
        || from.tracks != to.tracks
        || from.overlays
        || to.overlays
        || from.width != to.width
        || from.height != to.height
    {
        return None;
    }
    let grid = geometry.grid;
    let dx_exact = (from.scroll_ticks - to.scroll_ticks) * to.pixels_per_tick;
    let dx = dx_exact.round() as i32;
    let dy = from.scroll_y - to.scroll_y;
    if dy != 0 && geometry.pinned_rows > 0 {
        return None;
    }
    if (dx_exact - dx as f64).abs() > 0.01 || (dx != 0 && dy != 0) || !whole(dx, scale) || !whole(dy, scale) {
        return None;
    }
    let mut shift = CacheShift { dx, dy, ..Default::default() };
    if dx != 0 {
        shift.area = Rect::new(geometry.header_width, geometry.ruler_top, right(grid) - geometry.header_width, bottom(grid) - geometry.ruler_top);
        shift.also_changed = Rect::new(geometry.header_width, bottom(grid), grid.w, geometry.height - bottom(grid));
    } else {
        shift.area = Rect::new(0, grid.y, right(grid), grid.h);
    }
    if dx.abs() >= shift.area.w || dy.abs() >= shift.area.h {
        return None;
    }
    Some(shift)
}

// --- scroll limits and the glide -------------------------------------------------------------------------------------

/// What `updateScrollBars` leaves: the bars' ranges and the clamped scroll.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollLimits {
    pub total_ticks: f64,
    pub view_ticks: f64,
    pub overview_min_length: f64,
    pub content_height: i32,
    pub view_height: i32,
    pub scroll_ticks: f64,
    pub scroll_y: i32,
}

#[allow(clippy::too_many_arguments)]
pub fn scroll_limits(
    song_length: i64,
    bar_ticks: i64,
    grid: Rect,
    pixels_per_tick: f64,
    tracks_height: i32,
    pinned_total: i32,
    mixer_extra: i32,
    band_height: i32,
    max_pixels_per_tick: f64,
    scroll_ticks: f64,
    scroll_y: i32,
) -> ScrollLimits {
    let view_ticks = grid.w as f64 / pixels_per_tick;
    let total_ticks = (song_length as f64 + 16.0 * bar_ticks as f64).max(view_ticks);
    let content_height = tracks_height - pinned_total + mixer_extra;
    let view_height = grid.h - band_height;
    ScrollLimits {
        total_ticks,
        view_ticks,
        overview_min_length: grid.w as f64 / max_pixels_per_tick,
        content_height,
        view_height,
        scroll_ticks: scroll_ticks.clamp(0.0, (total_ticks - view_ticks).max(0.0)),
        scroll_y: scroll_y.clamp(0, (content_height - view_height).max(0)),
    }
}

/// The horizontal glide target (`glideBy`): clamped to the content, and on a whole pixel when it moves.
pub fn glide_target_x(target: f64, ticks: f64, pixels_per_tick: f64, maximum_range_limit: f64, grid_width: i32) -> f64 {
    let mut t = (target + ticks).clamp(0.0, (maximum_range_limit - grid_width as f64 / pixels_per_tick).max(0.0));
    if ticks != 0.0 {
        t = (t * pixels_per_tick).round() / pixels_per_tick;
    }
    t
}

/// The vertical glide target: clamped to the tracks.
pub fn glide_target_y(target: f64, pixels: f64, tracks_height: i32, grid_height: i32) -> f64 {
    (target + pixels).clamp(0.0, (tracks_height - grid_height).max(0) as f64)
}

// --- FL vertical zoom levels (round 190td) and Shift+5 track fitting (round 190tc) -------------------------------

/// FL's levels apply in the Pattern look only (not Live, not Simple).
pub fn fl_zoom_levels(live_style: bool, simple_headers: bool) -> bool {
    !live_style && !simple_headers
}

/// The level of the current default row: `round((row - min) / 2)`, clamped to 0..132 (26 px is level 5: round 190td).
pub fn fl_zoom_level(default_row_height: i32) -> i32 {
    (((default_row_height - MIN_TRACK_HEIGHT) as f64) / 2.0).round().clamp(0.0, FL_MAX_ZOOM_LEVEL as f64) as i32
}

/// A level stepped by `levels` notches, clamped to 0..132.
pub fn stepped_fl_zoom_level(level: i32, levels: i32) -> i32 {
    (level + levels).clamp(0, FL_MAX_ZOOM_LEVEL)
}

/// The `trackZoom` a level sets: `(min + 2 * level) / base`, the level clamped first (the C++ `stepFlZoomLevel`).
pub fn track_zoom_for_fl_level(level: i32, base_row_height: i32) -> f64 {
    let level = level.clamp(0, FL_MAX_ZOOM_LEVEL);
    (MIN_TRACK_HEIGHT + 2 * level) as f64 / base_row_height.max(1) as f64
}

/// The vertical zoom's top: 4x, or FL's tallest row (level 132: 280 px) over this base row when that is more.
pub fn max_track_zoom(base_row_height: i32) -> f64 {
    (fl_row_height_for_zoom(FL_MAX_ZOOM_LEVEL) as f64 / base_row_height.max(1) as f64).max(4.0)
}

/// Every vertical zoom clamped to 0.5..`max_track_zoom` (`setTrackZoom`).
pub fn clamp_track_zoom(zoom: f64, base_row_height: i32) -> f64 {
    zoom.clamp(0.5, max_track_zoom(base_row_height))
}

/// A zoom gesture is still recent for 400 ms after it ends (or while it runs).
pub fn zoom_recent(now_ms: f64, zoom_end_ms: f64, zoom_gesture: bool) -> bool {
    zoom_gesture || now_ms - zoom_end_ms < 400.0
}

/// What Alt+wheel over the tracks does (the caller's Alt-without-Shift branch): FL steps 3 levels a notch on a
/// notched wheel in the Pattern look; anything else is the smooth factor of `gesture::wheel_zoom_factor`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TrackWheelZoom {
    FlLevels(i32),
    Factor(f64),
}

pub fn track_wheel_zoom(delta_y: f64, smooth: bool, live_style: bool, simple_headers: bool) -> TrackWheelZoom {
    if fl_zoom_levels(live_style, simple_headers) && !smooth && delta_y != 0.0 {
        TrackWheelZoom::FlLevels(if delta_y > 0.0 { 3 } else { -3 })
    } else {
        TrackWheelZoom::Factor(wheel_zoom_factor(delta_y, smooth))
    }
}

/// The hint `setTrackZoom` posts: FL's level in the Pattern look, the percentage otherwise.
pub fn track_zoom_hint(fl_levels: bool, level: i32, track_zoom: f64) -> Hint {
    if fl_levels {
        Hint { text: format!("Zoom level {level}"), ..Default::default() }
    } else {
        Hint { text: "Track height (vertical zoom)".to_string(), value: format!("{}%", (track_zoom * 100.0).round() as i32), ..Default::default() }
    }
}

// --- `setTrackZoom` anchoring and the zoom settle (rounds 174f / 190td) ------------------------------------------

/// How close a clamped zoom must be to the current one to count as no change.
pub const TRACK_ZOOM_EPSILON: f64 = 1.0e-4;

/// The vertical zoom `setTrackZoom` applies, or `None` when the clamped wanted zoom is within epsilon of the
/// current one (the C++ early return, before any scroll or hint).
pub fn track_zoom_change(current_zoom: f64, wanted_zoom: f64, base_row_height: i32) -> Option<f64> {
    let zoom = clamp_track_zoom(wanted_zoom, base_row_height);
    if (zoom - current_zoom).abs() < TRACK_ZOOM_EPSILON { None } else { Some(zoom) }
}

/// The anchor clamped into the grid's track area: `tracksTop .. max(tracksTop, gridBottom - 1)`.
pub fn clamped_anchor_y(anchor_y: i32, tracks_top: i32, grid_bottom: i32) -> i32 {
    anchor_y.clamp(tracks_top, tracks_top.max(grid_bottom - 1))
}

/// Where in its track the anchor sits, as a fraction of the track's height (0 for a heightless track).
pub fn anchor_within(anchor_y: i32, track_top: i32, track_height: i32) -> f64 {
    if track_height > 0 { (anchor_y - track_top) as f64 / track_height as f64 } else { 0.0 }
}

/// The scroll after the zoom that keeps the anchor's track under the anchor: the track's content top plus the
/// anchor's offset in the refreshed layout, less where the anchor sits, never before 0.
pub fn anchored_scroll_y(track_top_after: i32, scroll_y_before: i32, tracks_top: i32, within: f64, track_height_after: i32, anchor_y: i32) -> i32 {
    let top = track_top_after + scroll_y_before - tracks_top; // the track's top in the content
    (top + (within * track_height_after as f64).round() as i32 - (anchor_y - tracks_top)).max(0)
}

/// Phase one of `setTrackZoom`: the new zoom, the track under the clamped anchor and where in it the anchor sits,
/// all measured before the layout refresh. The host sets its zoom to `zoom`, refreshes, then calls
/// `scroll_y_after` with the refreshed track top and height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrackZoomAnchor {
    pub zoom: f64,
    pub track: i32,
    pub within: f64,
    pub anchor_y: i32,
    pub tracks_top: i32,
    pub scroll_y_before: i32,
}

impl TrackZoomAnchor {
    pub fn scroll_y_after(&self, track_top_after: i32, track_height_after: i32) -> i32 {
        anchored_scroll_y(track_top_after, self.scroll_y_before, self.tracks_top, self.within, track_height_after, self.anchor_y)
    }
}

/// `None` when the zoom does not change (`track_zoom_change`); otherwise the anchor measured at the old layout,
/// `layout_of(track) -> (top, height)` being the host's `trackToY` / `heightOf` pair.
pub fn begin_track_zoom(
    current_zoom: f64,
    wanted_zoom: f64,
    base_row_height: i32,
    anchor_y: i32,
    tracks_top: i32,
    grid_bottom: i32,
    scroll_y_before: i32,
    track_at: impl Fn(i32) -> i32,
    layout_of: impl Fn(i32) -> (i32, i32),
) -> Option<TrackZoomAnchor> {
    let zoom = track_zoom_change(current_zoom, wanted_zoom, base_row_height)?;
    let anchor_y = clamped_anchor_y(anchor_y, tracks_top, grid_bottom);
    let track = track_at(anchor_y);
    let (top, height) = layout_of(track);
    Some(TrackZoomAnchor { zoom, track, within: anchor_within(anchor_y, top, height), anchor_y, tracks_top, scroll_y_before })
}

/// How long a continuous zoom must be still before the lanes are painted exactly again (round 174f).
pub const ZOOM_SETTLE_MS: f64 = 120.0;

/// The zoom-gesture settle state: a zoom step begins (or restarts) the gesture, settling ends it and stamps
/// when. The host owns the timer and the repaint; `recent` is `zoomRecent` over this state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ZoomSettle {
    pub gesture: bool,
    pub end_ms: f64,
}

impl Default for ZoomSettle {
    fn default() -> Self {
        Self { gesture: false, end_ms: -1.0e9 }
    }
}

impl ZoomSettle {
    /// A zoom step: the gesture runs until `now_ms + ZOOM_SETTLE_MS` (the returned deadline).
    pub fn begin(&mut self, now_ms: f64) -> f64 {
        self.gesture = true;
        now_ms + ZOOM_SETTLE_MS
    }

    /// The timer expired: ends the gesture and stamps `now_ms`. False when no gesture was running (no repaint).
    pub fn settle(&mut self, now_ms: f64) -> bool {
        if !self.gesture {
            return false;
        }
        self.gesture = false;
        self.end_ms = now_ms;
        true
    }

    pub fn recent(&self, now_ms: f64) -> bool {
        zoom_recent(now_ms, self.end_ms, self.gesture)
    }
}

/// The margin Shift+5 leaves under the grid (`flShift5Margin`).
pub const FL_SHIFT5_MARGIN: i32 = 26;

/// The sorted, deduplicated tracks of the selected clips (out-of-range indices skipped), as Shift+5 collects them.
pub fn tracks_of_selected_clips(clips: &[Clip], selection: &[i32]) -> Vec<i32> {
    let mut tracks: Vec<i32> = selection.iter().filter_map(|&i| clips.get(i as usize)).map(|c| c.track).collect();
    tracks.sort_unstable();
    tracks.dedup();
    tracks
}

/// Shift+5's first level guess: the largest level whose row fits `avail_height` over `span_now` rows measured at
/// the current zoom, at most 132. `None` when nothing is spanned.
pub fn fit_fl_zoom_level(base_row_height: i32, track_zoom: f64, avail_height: i32, span_now: i32) -> Option<i32> {
    if span_now <= 0 {
        return None;
    }
    let height = (base_row_height.max(1) as f64 * track_zoom * avail_height as f64 / span_now as f64).floor() as i32;
    Some(fl_zoom_for_row_height(height).min(FL_MAX_ZOOM_LEVEL))
}

/// Shift+5's fit loop: from the guessed level, set its zoom and re-measure the span (`span_at`), dropping one
/// level until it fits, at most 4 tries (the C++, including the level it reports after the last failed try).
/// Returns (level, track zoom); `None` when nothing is spanned.
pub fn fit_zoom_level_to_span(
    base_row_height: i32,
    track_zoom: f64,
    avail_height: i32,
    span_now: i32,
    span_at: impl Fn(f64) -> i32,
) -> Option<(i32, f64)> {
    let mut level = fit_fl_zoom_level(base_row_height, track_zoom, avail_height, span_now)?;
    let mut zoom = clamp_track_zoom(track_zoom_for_fl_level(level, base_row_height), base_row_height);
    for _ in 0..4 {
        zoom = clamp_track_zoom(track_zoom_for_fl_level(level, base_row_height), base_row_height);
        if span_at(zoom) <= avail_height || level <= 0 {
            break;
        }
        level -= 1;
    }
    Some((level, zoom))
}

/// The scroll that centres a span in the grid: the span's content top less half the slack, never before 0.
pub fn centered_span_scroll(content_top: i32, grid_height: i32, span: i32) -> i32 {
    (content_top - ((grid_height - span) / 2).max(0)).max(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(track: i32, kind: ClipKind, source: i32, start: i64, length: i64) -> Clip {
        Clip {
            track,
            kind,
            pattern: if kind == ClipKind::Pattern { source } else { 0 },
            channel: if kind == ClipKind::Audio { source } else { 0 },
            automation: if kind == ClipKind::Automation { source } else { 0 },
            start,
            length,
            ..Default::default()
        }
    }

    #[test]
    fn a_track_menu_acts_on_the_selected_tracks() {
        assert_eq!(menu_tracks(3, false, &[1, 3]), vec![3]);
        assert_eq!(menu_tracks(3, true, &[3]), vec![3]);
        assert_eq!(menu_tracks(3, true, &[3, 1]), vec![1, 3]);
        assert_eq!(menu_tracks(3, true, &[5, 1]), vec![1, 3, 5]); // (the menu's track is added)
        assert_eq!(menu_tracks(3, true, &[5, 1]), menu_tracks(3, true, &[1, 5]));
    }

    #[test]
    fn clip_hit_edges_follow_fl() {
        struct G {
            clips: Vec<(i32, i64, i64)>,
            allow_left: bool,
        }
        impl ClipHitGeometry for G {
            fn clip_count(&self) -> i32 {
                self.clips.len() as i32
            }
            fn clip_track(&self, index: i32) -> i32 {
                self.clips[index as usize].0
            }
            fn clip_start(&self, index: i32) -> i64 {
                self.clips[index as usize].1
            }
            fn clip_end(&self, index: i32) -> i64 {
                self.clips[index as usize].2
            }
            fn track_at_y(&self, y: i32) -> i32 {
                y / 100
            }
            fn tick_to_x(&self, tick: f64) -> f64 {
                tick
            }
            fn left_resizing(&self) -> bool {
                self.allow_left
            }
        }
        let mut g = G { clips: vec![(0, 0, 100), (0, 50, 80), (1, 200, 240)], allow_left: true };
        // the last drawn clip on the track wins (50..80 over 0..100)
        assert_eq!(clip_at(&g, 60, 0), Some(ClipHit { index: 1, right_edge: false, left_edge: false }));
        // the right edge of the wide clip; the left edge needs 24 px of clip
        assert_eq!(clip_at(&g, 99, 0), Some(ClipHit { index: 0, right_edge: true, left_edge: false }));
        assert_eq!(clip_at(&g, 1, 0), Some(ClipHit { index: 0, right_edge: false, left_edge: true }));
        assert_eq!(clip_at(&g, 150, 0), None);
        // another track
        assert_eq!(clip_at(&g, 205, 100), Some(ClipHit { index: 2, right_edge: false, left_edge: true }));
        // a narrow clip has no left edge (20 px < 24), and left resizing off makes it the body
        let narrow = G { clips: vec![(0, 0, 20)], allow_left: true };
        assert_eq!(clip_at(&narrow, 0, 0), Some(ClipHit { index: 0, right_edge: false, left_edge: false }));
        g.allow_left = false;
        assert_eq!(clip_at(&g, 1, 0), Some(ClipHit { index: 0, right_edge: false, left_edge: false }));
    }

    #[test]
    fn link_plan_text_lists_changes_and_repeats() {
        use lynx_core::song::playlistops::autolink::{Change, ChangeKind, Report};
        let mut report = Report::default();
        report.changes = vec![
            Change { kind: ChangeKind::LinkTrack, to: 3, name: "Bass".into(), ..Default::default() },
            Change { kind: ChangeKind::MoveInsert, from: 2, to: 4, name: "Pad".into(), ..Default::default() },
            Change { kind: ChangeKind::RouteInsert, from: 0, to: 5, ..Default::default() },
            Change { kind: ChangeKind::RouteChannel, from: 1, to: 2, name: "Lead".into(), changes_sound: true, ..Default::default() },
        ];
        report.repeats = vec![(6, 2)];
        let text = describe_link_plan(&report);
        assert!(text.contains("\u{2022}  Track 3 is linked to insert 3 (Bass)"));
        assert!(text.contains("\u{2022}  Insert 2 (Pad) moves to insert 4, with its effects and routing"));
        assert!(text.contains("\u{2022}  Master sends into insert 5 instead of the Master"));
        assert!(text.contains("\u{2022}  Lead: Insert 1 \u{2192} insert 2  (its sound changes:"));
        assert!(text.contains("\u{2022}  Track 7 only repeats Track 3's instruments: it stays unlinked and plays through insert 3"));
        assert!(text.ends_with("It is one step: Edit \u{203a} Undo takes it all back."));
        // at most 24 lines, then how many were left out
        let many = Report {
            changes: (0..25).map(|i| Change { kind: ChangeKind::LinkTrack, to: i, name: format!("c{i}"), ..Default::default() }).collect(),
            repeats: Vec::new(),
        };
        let text = describe_link_plan(&many);
        assert!(text.contains("(c23)") && !text.contains("(c24)"));
        assert!(text.contains("...and 1 more"));
    }

    #[test]
    fn activity_strips_read_the_patterns_and_levels() {
        use lynx_core::song::pattern::Pattern;
        use lynx_core::song::{ChannelDef, Note, Song};
        let mut s = Song::default();
        s.channels = vec![
            ChannelDef { mixer_track: 5, ..Default::default() },
            ChannelDef { mixer_track: 2, ..Default::default() },
            ChannelDef { mixer_track: 5, ..Default::default() },
        ]
        .into();
        s.patterns.push(Pattern::default());
        s.patterns[0].notes = vec![
            Note { channel: 0, ..Default::default() },
            Note { channel: 2, ..Default::default() },
            Note { channel: 1, ..Default::default() },
            Note { channel: -1, ..Default::default() },
            Note { channel: 9, ..Default::default() },
        ]
        .into();
        assert_eq!(pattern_inserts(&s), vec![vec![2, 5]]);
        // the brightness steps: -9 / -18 / -30 dB, and no audio is full
        let gain = |db: f32| 10f32.powf(db / 20.0);
        assert_eq!(activity_step(-1.0), 4);
        assert_eq!(activity_step(1.0), 4);
        assert_eq!(activity_step(gain(-8.0)), 4);
        assert_eq!(activity_step(gain(-9.0)), 3);
        assert_eq!(activity_step(gain(-17.9)), 3);
        assert_eq!(activity_step(gain(-18.0)), 2);
        assert_eq!(activity_step(gain(-29.0)), 2);
        assert_eq!(activity_step(gain(-30.0)), 1);
        assert_eq!(activity_step(0.0), 1);
    }

    #[test]
    fn track_clip_use_counts_each_clip_once_per_song() {
        let mut s = lynx_core::song::Song::default();
        s.patterns.push(lynx_core::song::pattern::Pattern::default());
        s.patterns.push(lynx_core::song::pattern::Pattern::default());
        s.patterns[0].track_clip = true;
        s.playlist = vec![
            clip(0, ClipKind::Pattern, 0, 0, 100),
            clip(1, ClipKind::Pattern, 0, 100, 100),
            clip(0, ClipKind::Pattern, 1, 200, 100),
            clip(0, ClipKind::Audio, 1, 300, 100),
        ]
        .into();
        assert_eq!(track_clip_use_count(&s, 0), 2);
        assert_eq!(track_clip_use_count(&s, 1), 1);
        assert_eq!(track_clip_use_count(&s, 2), 0);
        assert_eq!(track_clip_use_count(&s, -1), 0);
        // no track clip in the song: nothing is counted
        s.patterns[0].track_clip = false;
        assert_eq!(track_clip_use_count(&s, 0), 0);
    }

    #[test]
    fn picker_drags_round_trip() {
        assert_eq!(picker_drag_description(ClipKind::Audio, &[3, 4]), "lynx-picker|1|3,4");
        assert_eq!(parse_picker_drag("lynx-picker|1|3,4"), Some((ClipKind::Audio, vec![3, 4])));
        assert_eq!(parse_picker_drag("lynx-picker|2|7"), Some((ClipKind::Automation, vec![7])));
        // empty tokens are skipped, but one entry is needed
        assert_eq!(parse_picker_drag("lynx-picker|0|,5,"), Some((ClipKind::Pattern, vec![5])));
        assert_eq!(parse_picker_drag("lynx-picker|0|"), None);
        // wrong prefix, part count or kind
        assert_eq!(parse_picker_drag("other|0|5"), None);
        assert_eq!(parse_picker_drag("lynx-picker|0"), None);
        assert_eq!(parse_picker_drag("lynx-picker|0|1|2"), None);
        assert_eq!(parse_picker_drag("lynx-picker|3|5"), None);
        // JUCE's leading integer: "2x" is 2, "x" is 0
        assert_eq!(parse_picker_drag("lynx-picker|1x|5"), Some((ClipKind::Audio, vec![5])));
        assert_eq!(parse_picker_drag("lynx-picker|x|5"), Some((ClipKind::Pattern, vec![5])));
    }

    #[test]
    fn pattern_clips_are_selected_by_pattern() {
        let clips = vec![
            clip(0, ClipKind::Pattern, 2, 0, 100),
            clip(0, ClipKind::Audio, 2, 100, 100),
            clip(1, ClipKind::Pattern, 5, 0, 100),
            clip(2, ClipKind::Pattern, 2, 200, 100),
            clip(2, ClipKind::Automation, 2, 0, 100),
        ];
        assert_eq!(clips_of_patterns(&clips, &[2]), vec![0, 3]);
        assert_eq!(clips_of_patterns(&clips, &[5, 2]), vec![0, 2, 3]);
        assert_eq!(clips_of_patterns(&clips, &[7]), Vec::<i32>::new());
        assert_eq!(clips_of_patterns(&[], &[2]), Vec::<i32>::new());
    }

    #[test]
    fn clip_keys_are_content_in_playlist_order() {
        let clips = vec![
            clip(0, ClipKind::Pattern, 2, 0, 384),
            clip(2, ClipKind::Audio, 1, 384, 192),
            clip(1, ClipKind::Automation, 4, 0, 96),
        ];
        assert_eq!(clip_keys_in_order(&clips), vec![clip_key(&clips[0]), clip_key(&clips[1]), clip_key(&clips[2])]);
        // a source is the kind's own: pattern, channel or automation
        assert_eq!(clip_keys_in_order(&clips)[1].source, 1);
        assert_eq!(clip_keys_in_order(&clips)[2].source, 4);
        assert_eq!(clip_keys(&clips, &[2, 0, 9, -1]), vec![clip_key(&clips[0]), clip_key(&clips[2])]);
        assert!(clip_keys(&clips, &[]).is_empty());
    }

    #[test]
    fn the_cached_picture_shifts_only_by_whole_pixels() {
        let grid = Rect::new(100, 40, 800, 400);
        let geo = CacheGeometry { grid, header_width: 100, ruler_top: 30, pinned_rows: 0, height: 600 };
        let view = CacheView { scroll_ticks: 0.0, scroll_y: 0, pixels_per_tick: 1.0, tracks_height: 500, tracks: 5, overlays: false, width: 900, height: 600 };
        // no scroll: a shift of nothing, the whole grid's rows
        let same = cache_shift(&view, &view, 1.0, &geo).unwrap();
        assert_eq!((same.dx, same.dy), (0, 0));
        assert_eq!(same.area, Rect::new(0, 40, 900, 400));

        // a horizontal scroll of whole pixels: the ruler and the lanes from the header on
        let left = CacheView { scroll_ticks: 10.0, ..view };
        let s = cache_shift(&view, &left, 1.0, &geo).unwrap();
        assert_eq!((s.dx, s.dy), (-10, 0));
        assert_eq!(s.area, Rect::new(100, 30, 800, 410));
        assert_eq!(s.also_changed, Rect::new(100, 440, 800, 160));
        // a fractional pixel: no plain shift
        assert_eq!(cache_shift(&view, &CacheView { scroll_ticks: 10.5, ..view }, 1.0, &geo), None);
        // a vertical scroll: the ruler stays, the headers and lanes move
        let down = CacheView { scroll_y: 25, ..view };
        let s = cache_shift(&view, &down, 1.0, &geo).unwrap();
        assert_eq!((s.dx, s.dy), (0, -25)); // (the picture moves up as the rows scroll down)
        assert_eq!(s.area, Rect::new(0, 40, 900, 400));
        // both at once: no
        assert_eq!(cache_shift(&view, &CacheView { scroll_ticks: 10.0, scroll_y: 25, ..view }, 1.0, &geo), None);
        // pinned rows do not move with the rows
        let pinned = CacheGeometry { pinned_rows: 2, ..geo };
        assert_eq!(cache_shift(&view, &down, 1.0, &pinned), None);
        // a zoom, a height change, an overlay: no
        assert_eq!(cache_shift(&view, &CacheView { pixels_per_tick: 2.0, ..view }, 1.0, &geo), None);
        assert_eq!(cache_shift(&view, &CacheView { tracks_height: 501, ..view }, 1.0, &geo), None);
        assert_eq!(cache_shift(&view, &CacheView { overlays: true, ..view }, 1.0, &geo), None);
        // at half scale an odd shift is a half physical pixel: no; at scale 2 every whole pixel stays whole
        assert_eq!(cache_shift(&view, &CacheView { scroll_ticks: 1.0, ..view }, 0.5, &geo), None);
        assert!(cache_shift(&view, &CacheView { scroll_ticks: 1.0, ..view }, 2.0, &geo).is_some());
        // a shift of the whole area or more: no
        assert_eq!(cache_shift(&view, &CacheView { scroll_ticks: -900.0, ..view }, 1.0, &geo), None);
        // the band's scroll and the pinned rows are part of the y key
        let a = cache_view(0.0, 10, 0, 0, 1.0, 500, 5, false, 900, 600);
        let b = cache_view(0.0, 0, 1, 0, 1.0, 500, 5, false, 900, 600);
        let c = cache_view(0.0, 0, 0, 1, 1.0, 500, 5, false, 900, 600);
        assert_ne!(a.scroll_y, b.scroll_y);
        assert_ne!(b.scroll_y, c.scroll_y);
    }

    #[test]
    fn scroll_limits_follow_the_content() {
        let grid = Rect::new(100, 40, 800, 400);
        // a short song: the view's own width is the range
        let l = scroll_limits(100, 10, grid, 1.0, 500, 0, 0, 0, 8.0, 0.0, 0);
        assert_eq!(l.total_ticks, 800.0);
        assert_eq!(l.view_ticks, 800.0);
        assert_eq!(l.content_height, 500);
        assert_eq!(l.view_height, 400);
        assert_eq!(l.scroll_ticks, 0.0);
        assert_eq!(l.overview_min_length, 100.0);
        // a long song: song length plus 16 bars, the scroll clamped to what is left
        let l = scroll_limits(100_000, 384, grid, 1.0, 500, 0, 0, 0, 8.0, 99_000.0, 400);
        assert_eq!(l.total_ticks, 100_000.0 + 16.0 * 384.0);
        assert_eq!(l.scroll_ticks, 99_000.0);
        assert_eq!(l.scroll_y, 100);
        let l = scroll_limits(100_000, 384, grid, 1.0, 500, 0, 0, 0, 8.0, 1.0e9, 1_000);
        assert_eq!(l.scroll_ticks, l.total_ticks - 800.0);
        assert_eq!(l.scroll_y, 100);
        // the pinned band takes its height from the view and its rows from the scrolled content
        let l = scroll_limits(100_000, 384, grid, 1.0, 500, 120, 0, 120, 8.0, 0.0, 0);
        assert_eq!(l.content_height, 380);
        assert_eq!(l.view_height, 280);
        assert_eq!(l.scroll_y, 0);
        // the unpinned mixer rows add content
        assert_eq!(scroll_limits(100_000, 384, grid, 1.0, 500, 0, 80, 0, 8.0, 0.0, 0).content_height, 580);
        // zoomed in, a short song still scrolls as far as the view needs
        let l = scroll_limits(1000, 384, grid, 4.0, 500, 0, 0, 0, 8.0, 0.0, 0);
        assert_eq!(l.view_ticks, 200.0);
        assert_eq!(l.total_ticks, 1000.0 + 16.0 * 384.0);
    }

    #[test]
    fn the_glide_stops_at_the_content_and_on_whole_pixels() {
        assert_eq!(glide_target_x(0.0, 100.0, 1.0, 10_000.0, 800), 100.0);
        assert_eq!(glide_target_x(0.0, -100.0, 1.0, 10_000.0, 800), 0.0);
        assert_eq!(glide_target_x(0.0, 100.3, 1.0, 10_000.0, 800), 100.0); // (a whole pixel from the start)
        assert_eq!(glide_target_x(0.0, 100.3, 2.0, 10_000.0, 800), 100.5);
        assert_eq!(glide_target_x(0.0, 0.0, 1.0, 10_000.0, 800), 0.0); // (no move: not rounded)
        assert_eq!(glide_target_x(0.0, 100.0, 1.0, 500.0, 800), 0.0); // (the range is shorter than the view)
        assert_eq!(glide_target_y(10.0, 100.0, 600, 400), 110.0);
        assert_eq!(glide_target_y(10.0, -100.0, 500, 400), 0.0);
        assert_eq!(glide_target_y(90.0, 100.0, 500, 400), 100.0); // (at most the tracks past the view)
    }

    fn fl_clip(track: i32) -> Clip {
        Clip { track, ..Default::default() }
    }

    #[test]
    fn fl_zoom_levels_follow_the_pattern_look_only() {
        // round 190td: level = round((row - 16) / 2) clamped to 0..132 (26 px = 5, new FL project 48 px = 16)
        assert!(fl_zoom_levels(false, false));
        assert!(!fl_zoom_levels(true, false) && !fl_zoom_levels(false, true) && !fl_zoom_levels(true, true));
        assert_eq!(fl_zoom_level(26), 5);
        assert_eq!(fl_zoom_level(48), 16);
        assert_eq!(fl_zoom_level(38), 11); // (Pat6_190ooTests: flZoomForRowHeight (38) == 11)
        assert_eq!(fl_zoom_level(16), 0);
        assert_eq!(fl_zoom_level(0), 0);
        assert_eq!(fl_zoom_level(280), 132);
        assert_eq!(fl_zoom_level(10_000), 132);
        assert_eq!(fl_zoom_level(27), 6); // roundToInt: 5.5 rounds away from zero
        // a notch is 3 levels (Details190tdCheck: 26 px, one notch)
        assert_eq!(stepped_fl_zoom_level(5, 3), 8);
        assert_eq!(stepped_fl_zoom_level(5, -3), 2);
        assert_eq!(stepped_fl_zoom_level(131, 3), 132);
        assert_eq!(stepped_fl_zoom_level(1, -3), 0);
        // the zoom a level sets on a 26 px base row: level 8 is a 32 px row
        assert!((track_zoom_for_fl_level(8, 26) - 32.0 / 26.0).abs() < 1e-12);
        assert!((track_zoom_for_fl_level(999, 26) - 280.0 / 26.0).abs() < 1e-12); // clamped to 132
        assert!((track_zoom_for_fl_level(5, 0) - 26.0).abs() < 1e-12); // base at least 1
    }

    #[test]
    fn track_zoom_is_clamped_and_recent_for_400ms() {
        // 132 levels are 280 px: over a 48 px base that tops 4x, over a 100 px base 4x stays the top
        assert!((max_track_zoom(48) - 280.0 / 48.0).abs() < 1e-12);
        assert_eq!(max_track_zoom(100), 4.0);
        assert_eq!(clamp_track_zoom(0.1, 48), 0.5);
        assert!((clamp_track_zoom(99.0, 48) - 280.0 / 48.0).abs() < 1e-12);
        assert_eq!(clamp_track_zoom(2.0, 48), 2.0);
        // zoomRecent: the gesture itself, or under 400 ms since it settled
        assert!(zoom_recent(10_000.0, 0.0, true));
        assert!(zoom_recent(399.0, 0.0, false));
        assert!(!zoom_recent(400.0, 0.0, false));
        assert!(!zoom_recent(401.0, 0.0, false));
    }

    #[test]
    fn alt_wheel_steps_levels_and_the_hint_says_so() {
        assert_eq!(track_wheel_zoom(1.0, false, false, false), TrackWheelZoom::FlLevels(3));
        assert_eq!(track_wheel_zoom(-1.0, false, false, false), TrackWheelZoom::FlLevels(-3));
        // smooth wheel, the Live look and the Simple look all take the factor instead
        assert_eq!(track_wheel_zoom(1.0, true, false, false), TrackWheelZoom::Factor(wheel_zoom_factor(1.0, true)));
        assert_eq!(track_wheel_zoom(1.0, false, true, false), TrackWheelZoom::Factor(1.2));
        assert_eq!(track_wheel_zoom(-1.0, false, false, true), TrackWheelZoom::Factor(1.0 / 1.2));
        assert_eq!(track_wheel_zoom(0.0, false, false, false), TrackWheelZoom::Factor(1.0));
        assert_eq!(track_zoom_hint(true, 5, 1.0), Hint { text: "Zoom level 5".to_string(), ..Default::default() });
        assert_eq!(
            track_zoom_hint(false, 5, 1.25),
            Hint { text: "Track height (vertical zoom)".to_string(), value: "125%".to_string(), ..Default::default() }
        );
    }

    #[test]
    fn track_zoom_anchor_keeps_the_track_under_the_mouse() {
        // the clamp and the epsilon of `setTrackZoom`
        assert_eq!(track_zoom_change(1.0, 1.0, 48), None);
        assert_eq!(track_zoom_change(1.0, 1.0 + 5.0e-5, 48), None);
        assert_eq!(track_zoom_change(1.0, 1.0 + 2.0e-4, 48), Some(1.0 + 2.0e-4));
        assert_eq!(track_zoom_change(1.0, 0.0, 48), Some(0.5)); // clamped at the floor
        assert!((track_zoom_change(1.0, 99.0, 48).unwrap() - 280.0 / 48.0).abs() < 1e-12);

        // the anchor clamped into the tracks area, even when the grid is degenerate
        assert_eq!(clamped_anchor_y(50, 100, 500), 100);
        assert_eq!(clamped_anchor_y(9_999, 100, 500), 499);
        assert_eq!(clamped_anchor_y(220, 100, 500), 220);
        assert_eq!(clamped_anchor_y(9_999, 100, 50), 100);

        // where in the track, including a heightless one
        assert!((anchor_within(220, 196, 48) - 0.5).abs() < 1e-12);
        assert_eq!(anchor_within(220, 196, 0), 0.0);
        assert_eq!(anchor_within(220, 196, -3), 0.0);

        // zooming 1x -> 2x on a 48 px row, anchor mid track 2: the same point stays under the mouse
        let begin = begin_track_zoom(1.0, 2.0, 48, 220, 100, 500, 0, |_| 2, |t| if t == 2 { (196, 48) } else { (100, 48) }).unwrap();
        assert_eq!(begin.zoom, 2.0);
        assert_eq!(begin.track, 2);
        assert!((begin.within - 0.5).abs() < 1e-12);
        // after the refresh the row is 96 px: its top at 292, the anchor point back at y = 220
        let scroll = begin.scroll_y_after(292, 96);
        assert_eq!(scroll, 120);
        assert_eq!(100 + (292 - 100 - scroll) + 48, 220); // (tracksTop + content offset + half the row)
        // no change in zoom: no anchor at all
        assert_eq!(begin_track_zoom(2.0, 2.0, 48, 220, 100, 500, 0, |_| 2, |_| (196, 48)), None);

        // the scroll never goes before the start, and rounds the in-track offset (lround)
        assert_eq!(anchored_scroll_y(100, 0, 100, 0.0, 48, 400), 0);
        assert_eq!(anchored_scroll_y(292, 0, 100, 0.25, 96, 220), 192 + 24 - 120);
    }

    #[test]
    fn zoom_settle_stamps_when_the_gesture_ends() {
        let mut s = ZoomSettle::default();
        assert!(!s.recent(0.0)); // never zoomed: end is long past
        assert!(!s.settle(10.0)); // nothing running: no repaint
        assert_eq!(s.begin(1_000.0), 1_000.0 + ZOOM_SETTLE_MS);
        assert!(s.recent(5_000.0)); // still running
        assert_eq!(s.begin(2_000.0), 2_000.0 + ZOOM_SETTLE_MS); // a new step restarts the settle
        assert!(s.settle(2_500.0));
        assert!(!s.gesture && s.end_ms == 2_500.0);
        assert!(s.recent(2_899.0));
        assert!(!s.recent(2_900.0)); // 400 ms on: no longer recent
        assert!(!s.settle(3_000.0));
    }

    #[test]
    fn shift5_fits_the_span_and_centres_it() {
        // the selected clips' tracks, sorted and deduplicated, out-of-range skipped
        let clips = vec![fl_clip(5), fl_clip(2), fl_clip(5), fl_clip(9)];
        assert_eq!(tracks_of_selected_clips(&clips, &[3, 0, 2, 99, -1, 1]), vec![2, 5, 9]);
        assert!(tracks_of_selected_clips(&clips, &[]).is_empty());
        assert!(tracks_of_selected_clips(&clips, &[42]).is_empty());

        // first guess: floor (base * zoom * avail / span) through the FL row law, capped at 132
        assert_eq!(fit_fl_zoom_level(48, 1.0, 500, 200), Some(52)); // a 120 px row over 200 rows
        assert_eq!(fit_fl_zoom_level(48, 1.0, 500, 1), Some(132)); // one clip: FL's top level, 280 px rows (190tc)
        assert_eq!(fit_fl_zoom_level(48, 2.0, 500, 200), Some(112)); // at 200 % the same span starts higher
        assert_eq!(fit_fl_zoom_level(48, 1.0, 500, 0), None);
        assert_eq!(fit_fl_zoom_level(48, 1.0, 500, -3), None);

        // the loop: level 40 (a 96 px row, zoom 2 over a 48 px base) already fits a 200 px span in 200 px
        let fit = fit_zoom_level_to_span(48, 1.0, 200, 100, |z| (100.0 * z) as i32).unwrap();
        assert_eq!(fit.0, 40);
        assert!((fit.1 - 2.0).abs() < 1e-12);
        // never fitting: 4 tries, the reported level is one past the zoom's (the C++ loop's own count)
        let fit = fit_zoom_level_to_span(48, 1.0, 200, 100, |_| 1_000_000).unwrap();
        assert_eq!(fit.0, 36);
        assert!((fit.1 - 90.0 / 48.0).abs() < 1e-12); // the zoom of level 37, the last try's
        assert_eq!(fit_zoom_level_to_span(48, 1.0, 200, 0, |_| 0), None);

        // centred: half the slack over the span's top, never before the song's start
        assert_eq!(centered_span_scroll(500, 400, 200), 400);
        assert_eq!(centered_span_scroll(50, 400, 200), 0);
        assert_eq!(centered_span_scroll(500, 400, 500), 500); // no slack: the span's top
        assert_eq!(centered_span_scroll(500, 400, 401), 500);
    }
}

//! The Playlist's routing-cable gutter, laid out. Port of the pure logic in
//! `src/ui/RoutingCablesView.cpp` (issue #292, round 190sw; the cables themselves are
//! `routing_cables.rs` from `src/core/RoutingCables.h`).
//!
//! A socket sits on each visible Playlist row that shows an insert (and on the selected track);
//! the Master and return rows have sockets too. The selected track's cables leave its socket,
//! run down or up their lane and enter the other end's socket, or a numbered tag at the
//! gutter's foot when that insert has no row in view. Painting, the hint bar's translated text
//! and the mouse actions stay host glue; the geometry and hit tests are here.

use lynx_core::song::playlistops::autolink;
use lynx_core::song::Song;

use crate::routing_cables::{self, Cable};

const SOCKET_RADIUS: f32 = 4.0;
const TAG_HEIGHT: f32 = 14.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

impl Point {
    pub fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    pub fn distance_from(self, o: Point) -> f32 {
        ((self.x - o.x).powi(2) + (self.y - o.y).powi(2)).sqrt()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    pub fn right(self) -> i32 {
        self.x + self.w
    }

    pub fn bottom(self) -> i32 {
        self.y + self.h
    }

    pub fn translated(self, dx: i32, dy: i32) -> Self {
        Self { x: self.x + dx, y: self.y + dy, ..self }
    }

    /// JUCE's `Rectangle::getIntersection`: an empty rectangle at the overlap's corner when none.
    pub fn intersection(self, o: Rect) -> Self {
        let x = self.x.max(o.x);
        let y = self.y.max(o.y);
        let right = self.right().min(o.right());
        let bottom = self.bottom().min(o.bottom());
        Self::new(x, y, (right - x).max(0), (bottom - y).max(0))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl RectF {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn right(self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(self) -> f32 {
        self.y + self.h
    }

    pub fn centre_y(self) -> f32 {
        self.y + self.h * 0.5
    }

    pub fn expanded(self, by: f32) -> Self {
        Self::new(self.x - by, self.y - by, self.w + by * 2.0, self.h + by * 2.0)
    }

    /// JUCE's `Rectangle::contains (Point)`: half-open, as its integer version.
    pub fn contains(self, p: Point) -> bool {
        p.x >= self.x && p.x < self.right() && p.y >= self.y && p.y < self.bottom()
    }
}

/// What the view reads from the Playlist. The C++ holds a real `PlaylistComponent`; a host
/// implements this over it and the tests use a fake.
pub trait PlaylistView {
    fn song(&self) -> &Song;

    fn view_width(&self) -> i32;
    fn view_height(&self) -> i32;
    fn view_y(&self) -> i32;
    fn playlist_y(&self) -> i32;
    fn playlist_height(&self) -> i32;

    fn scroll_y(&self) -> i32;
    fn band_scroll(&self) -> i32;
    fn pinned_rows(&self) -> i32;
    fn current_track(&self) -> i32;
    fn selected_tracks(&self) -> &[i32];
    fn track_tops(&self) -> &[i32];
    fn tracks_top(&self) -> i32;
    /// `gridArea().getBottom()`.
    fn grid_bottom(&self) -> i32;
    /// `pinnedBand()`.
    fn pinned_band(&self) -> i32;

    fn num_tracks(&self) -> i32;
    /// `projection.isChild (track)`.
    fn is_child(&self, track: i32) -> bool;
    /// `projection.row (track)`.
    fn row(&self, track: i32) -> i32;
    fn height_of(&self, track: i32) -> i32;
    fn track_to_y(&self, track: i32) -> i32;

    /// The width of a tag's text (the C++ measures it with `GlyphArrangement` and the theme's
    /// 10 px bold font). Font metrics are the host's; the tests fix a width per character.
    fn tag_text_width(&self, text: &str) -> f32;

    // The Mixer's rows shown beside the Playlist (none: the defaults).
    fn mixer_rows_visible(&self) -> bool {
        false
    }
    fn mixer_rows_y(&self) -> i32 {
        0
    }
    fn mixer_rows_height(&self) -> i32 {
        0
    }
    fn mixer_rows_content_offset(&self) -> i32 {
        0
    }
    fn mixer_rows_inserts(&self) -> Vec<i32> {
        Vec::new()
    }
    fn mixer_rows_row_area(&self, row: i32) -> Rect {
        let _ = row;
        Rect::default()
    }
    fn mixer_rows_bounds(&self) -> Rect {
        Rect::default()
    }
}

/// One end of a cable or a socket, laid out (local coordinates).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Socket {
    /// A Playlist track (-1: a mixer row or a tag).
    pub track: i32,
    /// The insert it shows (-1: an unlinked track).
    pub insert: i32,
    pub at: Point,
    /// An insert with no row: a numbered tag.
    pub tag: bool,
    pub tag_bounds: RectF,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PathSegment {
    Line { from: Point, to: Point },
    Quad { from: Point, ctrl: Point, to: Point },
}

impl PathSegment {
    fn nearest_point(self, p: Point) -> (f32, Point) {
        match self {
            Self::Line { from, to } => {
                let d = Point::new(to.x - from.x, to.y - from.y);
                let len2 = d.x * d.x + d.y * d.y;
                let t = if len2 <= f32::EPSILON {
                    0.0
                } else {
                    (((p.x - from.x) * d.x + (p.y - from.y) * d.y) / len2).clamp(0.0, 1.0)
                };
                let q = Point::new(from.x + d.x * t, from.y + d.y * t);
                (q.distance_from(p), q)
            }
            Self::Quad { from, ctrl, to } => {
                let at = |t: f32| {
                    let u = 1.0 - t;
                    Point::new(
                        u * u * from.x + 2.0 * u * t * ctrl.x + t * t * to.x,
                        u * u * from.y + 2.0 * u * t * ctrl.y + t * t * to.y,
                    )
                };
                // a dense sample, then a ternary search in the best sample's neighbourhood
                const N: usize = 24;
                let mut best_t = 0.0;
                let mut best_d = f32::INFINITY;
                for i in 0..=N {
                    let t = i as f32 / N as f32;
                    let d = at(t).distance_from(p);
                    if d < best_d {
                        best_d = d;
                        best_t = t;
                    }
                }
                let step = 1.0 / N as f32;
                let (mut lo, mut hi) = ((best_t - step).max(0.0), (best_t + step).min(1.0));
                for _ in 0..24 {
                    let m1 = lo + (hi - lo) / 3.0;
                    let m2 = hi - (hi - lo) / 3.0;
                    if at(m1).distance_from(p) < at(m2).distance_from(p) {
                        hi = m2;
                    } else {
                        lo = m1;
                    }
                }
                let t = (lo + hi) * 0.5;
                let q = at(t);
                (q.distance_from(p), q)
            }
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CablePath {
    pub segments: Vec<PathSegment>,
}

impl CablePath {
    pub fn start(&self) -> Option<Point> {
        self.segments.first().map(|s| match *s {
            PathSegment::Line { from, .. } | PathSegment::Quad { from, .. } => from,
        })
    }

    pub fn end(&self) -> Option<Point> {
        self.segments.last().map(|s| match *s {
            PathSegment::Line { to, .. } | PathSegment::Quad { to, .. } => to,
        })
    }

    /// The point on the path nearest `p` (JUCE's `Path::getNearestPoint`).
    pub fn nearest_point(&self, p: Point) -> Option<Point> {
        let mut best: Option<(f32, Point)> = None;
        for &s in &self.segments {
            let (d, q) = s.nearest_point(p);
            if best.map_or(true, |(bd, _)| d < bd) {
                best = Some((d, q));
            }
        }
        best.map(|(_, q)| q)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LaidCable {
    pub cable: Cable,
    pub path: CablePath,
    pub arrow_tip: Point,
    pub arrow_right: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    pub sockets: Vec<Socket>,
    pub cables: Vec<LaidCable>,
    /// Index into `sockets` of the selected track's socket (-1: none shown).
    pub source: i32,
    /// The selected track (-1: none).
    pub source_track: i32,
}

/// The layout of the gutter (the C++ `RoutingCablesView::layout`).
pub fn layout(view: &dyn PlaylistView) -> Layout {
    let mut l = Layout { source: -1, ..Layout::default() };
    let song = view.song();
    let dy = (view.playlist_y() - view.view_y()) as f32;
    let socket_x = view.view_width() as f32 - 9.0;
    let band_top = view.tracks_top();
    let scrolled_top = band_top + view.pinned_band();
    let bottom = view.grid_bottom();

    // the selected track: the current one, else a lone selection
    let mut selected = view.current_track();
    if selected < 0 && view.selected_tracks().len() == 1 {
        selected = view.selected_tracks()[0];
    }
    l.source_track = selected;

    // the Playlist rows: a socket on each row that shows an insert, and on the selected one
    let mut socket_of_track = vec![-1; view.num_tracks().max(0) as usize];
    for t in 0..view.num_tracks() {
        if view.is_child(t) {
            continue;
        }
        let h = view.height_of(t);
        if h < 8 {
            continue;
        }
        let y = view.track_to_y(t);
        let pinned = view.pinned_rows() > 0 && view.row(t) < view.pinned_rows();
        let centre = y + h.min(48) / 2;
        if if pinned { centre < band_top || centre >= scrolled_top } else { centre < scrolled_top || centre >= bottom } {
            continue;
        }
        let insert = autolink::linked_insert_of(song, t);
        if insert < 0 && t != selected {
            continue;
        }
        socket_of_track[t as usize] = l.sockets.len() as i32;
        l.sockets.push(Socket {
            track: t,
            insert,
            at: Point::new(socket_x, centre as f32 + dy),
            tag: false,
            tag_bounds: RectF::default(),
        });
    }
    // the Master and return rows (#294)
    let mut row_sockets: Vec<(i32, i32)> = Vec::new(); // insert, socket
    if view.mixer_rows_visible() {
        let rows = view.mixer_rows_inserts();
        for (r, &insert) in rows.iter().enumerate() {
            // (issue #410, round 190vm: the part of the section in view; its rows may lie above or below it)
            let area = view
                .mixer_rows_row_area(r as i32)
                .translated(0, view.mixer_rows_y() - view.mixer_rows_content_offset())
                .intersection(view.mixer_rows_bounds());
            let top = area.y;
            if area.bottom() <= top {
                continue;
            }
            let centre = top as f32 + ((area.bottom() - top).min(48) / 2) as f32;
            row_sockets.push((insert, l.sockets.len() as i32));
            l.sockets.push(Socket {
                track: -1,
                insert,
                at: Point::new(socket_x, centre + dy),
                tag: false,
                tag_bounds: RectF::default(),
            });
        }
    }

    if selected < 0
        || selected as usize >= socket_of_track.len()
        || socket_of_track[selected as usize] < 0
    {
        return l;
    }
    l.source = socket_of_track[selected as usize];

    // the other end of each cable: a row that shows the insert, else a tag
    let cables = routing_cables::cables_of(song, selected);
    let mut ends: Vec<i32> = Vec::new();
    let mut tag_bottom = bottom as f32 + dy - 3.0;
    let mut tags: Vec<(i32, i32)> = Vec::new(); // insert, socket
    for c in &cables {
        let mut end = -1;
        if c.insert > 0 {
            let t = routing_cables::track_of_insert(song, c.insert, |track| {
                track < socket_of_track.len() as i32
                    && socket_of_track[track as usize] >= 0
                    && track != selected
            });
            if t >= 0 {
                end = socket_of_track[t as usize];
            }
        }
        if end < 0 {
            for &(insert, socket) in &row_sockets {
                if insert == c.insert {
                    end = socket;
                }
            }
        }
        if end < 0 {
            for &(insert, socket) in &tags {
                if insert == c.insert {
                    end = socket;
                }
            }
        }
        if end < 0 {
            // an insert with no row in view: a numbered tag at the foot of the tracks, stacked upwards
            let label = if c.insert == 0 { "M".to_string() } else { c.insert.to_string() };
            let w = TAG_HEIGHT.max(view.tag_text_width(&label) + 8.0);
            let bounds = RectF::new(view.view_width() as f32 - 3.0 - w, tag_bottom - TAG_HEIGHT, w, TAG_HEIGHT);
            tag_bottom -= TAG_HEIGHT + 3.0;
            tags.push((c.insert, l.sockets.len() as i32));
            end = l.sockets.len() as i32;
            l.sockets.push(Socket {
                track: -1,
                insert: c.insert,
                at: Point::new(bounds.x, bounds.centre_y()),
                tag: true,
                tag_bounds: bounds,
            });
        }
        ends.push(end);
    }

    // lanes: shorter cables nearer the headers
    let from = l.sockets[l.source as usize].at;
    let spans: Vec<i32> = ends
        .iter()
        .map(|&e| (l.sockets[e as usize].at.y - from.y).abs() as i32)
        .collect();
    let lane = routing_cables::lanes(&spans);
    // the lanes use the gutter's width: the first 10 px left of the sockets, the last 3 px from its left edge
    let n = cables.len() as f32;
    let step = if n > 1.0 { ((socket_x - 13.0) / (n - 1.0)).clamp(2.0, 6.0) } else { 0.0 };
    for (k, c) in cables.iter().enumerate() {
        let other = &l.sockets[ends[k] as usize];
        // outgoing: from the selected socket to the other end; incoming: the other way
        let (a, b) = if c.outgoing() { (from, other.at) } else { (other.at, from) };
        let a_tag = !c.outgoing() && other.tag;
        let b_tag = c.outgoing() && other.tag;
        let lane_x = 2.0f32.max(socket_x - 10.0 - step * lane[k] as f32);
        let start_x = if a_tag { a.x } else { a.x - SOCKET_RADIUS - 1.0 };
        let end_x = if b_tag { b.x - 1.0 } else { b.x - SOCKET_RADIUS - 2.0 };
        let dy_ab = b.y - a.y;
        let r = 5.0f32
            .min(dy_ab.abs() * 0.5)
            .min((start_x.min(end_x) - lane_x).max(0.0));
        let sgn = if dy_ab >= 0.0 { 1.0 } else { -1.0 };
        let p = CablePath {
            segments: vec![
                PathSegment::Line { from: Point::new(start_x, a.y), to: Point::new(lane_x + r, a.y) },
                PathSegment::Quad {
                    from: Point::new(lane_x + r, a.y),
                    ctrl: Point::new(lane_x, a.y),
                    to: Point::new(lane_x, a.y + sgn * r),
                },
                PathSegment::Line { from: Point::new(lane_x, a.y + sgn * r), to: Point::new(lane_x, b.y - sgn * r) },
                PathSegment::Quad {
                    from: Point::new(lane_x, b.y - sgn * r),
                    ctrl: Point::new(lane_x, b.y),
                    to: Point::new(lane_x + r, b.y),
                },
                PathSegment::Line { from: Point::new(lane_x + r, b.y), to: Point::new(end_x, b.y) },
            ],
        };
        l.cables.push(LaidCable {
            cable: *c,
            path: p,
            arrow_tip: Point::new(end_x, b.y),
            arrow_right: true,
        });
    }
    l
}

/// The cable nearest `p`, nearer than 4.5 px (the C++ `laidCableAt`).
pub fn laid_cable_at(l: &Layout, p: Point) -> Option<usize> {
    let mut best = None;
    let mut best_distance = 4.5f32;
    for (i, c) in l.cables.iter().enumerate() {
        if let Some(on) = c.path.nearest_point(p) {
            let d = on.distance_from(p);
            if d < best_distance {
                best_distance = d;
                best = Some(i);
            }
        }
    }
    best
}

/// The socket under `p`: a tag inside its box (1 px out), or within 7 px of its centre.
pub fn socket_at(l: &Layout, p: Point) -> Option<usize> {
    l.sockets.iter().position(|s| {
        if s.tag {
            s.tag_bounds.expanded(1.0).contains(p)
        } else {
            s.at.distance_from(p) <= SOCKET_RADIUS + 3.0
        }
    })
}

/// The insert a double click at `p` opens in the Mixer (the C++ `mouseDoubleClick`).
pub fn insert_at(l: &Layout, p: Point) -> Option<i32> {
    let insert = if let Some(c) = laid_cable_at(l, p) {
        l.cables[c].cable.insert
    } else if let Some(s) = socket_at(l, p) {
        l.sockets[s].insert
    } else {
        -1
    };
    (insert >= 0).then_some(insert)
}

/// The repaint hash: the cables' signature plus everything the view's placement reads
/// (the C++ `cableSignature`).
pub fn cable_signature(view: &dyn PlaylistView) -> u64 {
    let mut h = routing_cables::signature(view.song());
    let mut mix = |v: i64| {
        h = (h ^ v as u64).wrapping_mul(1099511628211);
    };
    mix(view.scroll_y() as i64);
    mix(view.band_scroll() as i64);
    mix(view.pinned_rows() as i64);
    mix(view.current_track() as i64);
    mix(view.selected_tracks().len() as i64);
    mix(view.track_tops().last().copied().unwrap_or(0) as i64);
    mix(view.track_tops().len() as i64);
    mix(view.tracks_top() as i64);
    mix((view.playlist_y() - view.view_y()) as i64);
    mix(view.playlist_height() as i64);
    mix(view.view_height() as i64);
    if view.mixer_rows_visible() {
        mix(view.mixer_rows_y() as i64);
        mix(view.mixer_rows_height() as i64);
        mix(view.mixer_rows_content_offset() as i64); // (issue #410)
        for i in view.mixer_rows_inserts() {
            mix(i as i64);
        }
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    use lynx_core::cowvector::CowVector;
    use lynx_core::song::links::PlaylistTrackMode;
    use lynx_core::song::{MixerSend, PlaylistTrack, Song};

    struct Mixer {
        y: i32,
        height: i32,
        content_offset: i32,
        inserts: Vec<i32>,
        row_areas: Vec<Rect>,
        bounds: Rect,
    }

    struct Fake {
        song: Song,
        width: i32,
        height: i32,
        view_y: i32,
        playlist_y: i32,
        playlist_height: i32,
        scroll_y: i32,
        band_scroll: i32,
        pinned_rows: i32,
        current_track: i32,
        selected: Vec<i32>,
        track_tops: Vec<i32>,
        tracks_top: i32,
        grid_bottom: i32,
        pinned_band: i32,
        num_tracks: i32,
        children: Vec<i32>,
        rows: Vec<i32>,
        heights: Vec<i32>,
        ys: Vec<i32>,
        tag_char: f32,
        mixer: Option<Mixer>,
    }

    impl Default for Fake {
        fn default() -> Self {
            Self {
                song: Song::default(),
                width: 300,
                height: 600,
                view_y: 0,
                playlist_y: 0,
                playlist_height: 500,
                scroll_y: 0,
                band_scroll: 0,
                pinned_rows: 0,
                current_track: -1,
                selected: Vec::new(),
                track_tops: vec![20, 80, 140, 200],
                tracks_top: 20,
                grid_bottom: 500,
                pinned_band: 0,
                num_tracks: 4,
                children: Vec::new(),
                rows: vec![0, 1, 2, 3],
                heights: vec![60, 60, 60, 60],
                ys: vec![20, 80, 140, 200],
                tag_char: 6.0,
                mixer: None,
            }
        }
    }

    impl PlaylistView for Fake {
        fn song(&self) -> &Song {
            &self.song
        }
        fn view_width(&self) -> i32 {
            self.width
        }
        fn view_height(&self) -> i32 {
            self.height
        }
        fn view_y(&self) -> i32 {
            self.view_y
        }
        fn playlist_y(&self) -> i32 {
            self.playlist_y
        }
        fn playlist_height(&self) -> i32 {
            self.playlist_height
        }
        fn scroll_y(&self) -> i32 {
            self.scroll_y
        }
        fn band_scroll(&self) -> i32 {
            self.band_scroll
        }
        fn pinned_rows(&self) -> i32 {
            self.pinned_rows
        }
        fn current_track(&self) -> i32 {
            self.current_track
        }
        fn selected_tracks(&self) -> &[i32] {
            &self.selected
        }
        fn track_tops(&self) -> &[i32] {
            &self.track_tops
        }
        fn tracks_top(&self) -> i32 {
            self.tracks_top
        }
        fn grid_bottom(&self) -> i32 {
            self.grid_bottom
        }
        fn pinned_band(&self) -> i32 {
            self.pinned_band
        }
        fn num_tracks(&self) -> i32 {
            self.num_tracks
        }
        fn is_child(&self, track: i32) -> bool {
            self.children.contains(&track)
        }
        fn row(&self, track: i32) -> i32 {
            self.rows.get(track as usize).copied().unwrap_or(track)
        }
        fn height_of(&self, track: i32) -> i32 {
            self.heights.get(track as usize).copied().unwrap_or(0)
        }
        fn track_to_y(&self, track: i32) -> i32 {
            self.ys.get(track as usize).copied().unwrap_or(0)
        }
        fn tag_text_width(&self, text: &str) -> f32 {
            text.chars().count() as f32 * self.tag_char
        }
        fn mixer_rows_visible(&self) -> bool {
            self.mixer.is_some()
        }
        fn mixer_rows_y(&self) -> i32 {
            self.mixer.as_ref().map_or(0, |m| m.y)
        }
        fn mixer_rows_height(&self) -> i32 {
            self.mixer.as_ref().map_or(0, |m| m.height)
        }
        fn mixer_rows_content_offset(&self) -> i32 {
            self.mixer.as_ref().map_or(0, |m| m.content_offset)
        }
        fn mixer_rows_inserts(&self) -> Vec<i32> {
            self.mixer.as_ref().map_or_else(Vec::new, |m| m.inserts.clone())
        }
        fn mixer_rows_row_area(&self, row: i32) -> Rect {
            self.mixer.as_ref().and_then(|m| m.row_areas.get(row as usize).copied()).unwrap_or_default()
        }
        fn mixer_rows_bounds(&self) -> Rect {
            self.mixer.as_ref().map_or(Rect::default(), |m| m.bounds)
        }
    }

    // 8 inserts; Playlist tracks 0..3 linked to 4, 5, 6, 7. Insert 4 sends to 5, 6 and 7
    // (the last a sidechain) and gets a send back from 8; its Master route too.
    fn song() -> Song {
        let mut s = Song::default();
        s.mixer = CowVector::from_vec(Song::default_mixer(8));
        s.mixer.edit()[4].sends = vec![
            MixerSend { target: 5, level: 0.5, pre: false },
            MixerSend { target: 6, level: 0.25, pre: true },
            MixerSend { target: 7, level: 0.0, pre: false },
        ];
        s.mixer.edit()[4].master_level = 0.8;
        s.mixer.edit()[8].sends = vec![MixerSend { target: 4, level: 1.0, pre: false }];
        s.playlist_tracks.resize(4, PlaylistTrack::default());
        for (t, insert) in [4, 5, 6, 7].into_iter().enumerate() {
            s.playlist_tracks[t].mode = PlaylistTrackMode::Audio;
            s.playlist_tracks[t].mixer_track = insert;
        }
        s
    }

    fn fake() -> Fake {
        Fake { song: song(), ..Fake::default() }
    }

    #[test]
    fn rows_show_sockets_for_their_inserts_and_the_selected_track() {
        let mut f = fake();
        f.heights[1] = 7; // too short: no socket
        f.children = vec![3]; // a child row: no socket
        let l = layout(&f);
        assert_eq!(l.sockets.len(), 2);
        assert_eq!((l.sockets[0].track, l.sockets[0].insert), (0, 4));
        assert_eq!((l.sockets[1].track, l.sockets[1].insert), (2, 6));
        assert_eq!(l.sockets[0].at, Point::new(291.0, 44.0)); // 20 + min(60,48)/2
        assert_eq!(l.source, -1);
        assert_eq!(l.source_track, -1);
        assert!(l.cables.is_empty());

        // an unlinked track has a socket only while it is the selected one
        f.heights[1] = 60;
        f.song.playlist_tracks[1] = PlaylistTrack::default();
        f.current_track = 1;
        let l = layout(&f);
        assert!(l.sockets.iter().any(|s| s.track == 1 && s.insert == -1));
        assert_eq!(l.source, 1);
        assert_eq!(l.source_track, 1);
    }

    #[test]
    fn a_lone_selection_stands_in_for_the_current_track() {
        let mut f = fake();
        f.selected = vec![2];
        let l = layout(&f);
        assert_eq!(l.source_track, 2);
        assert_eq!(l.source, 2);
        // two selected: nothing
        f.selected = vec![2, 0];
        assert_eq!(layout(&f).source_track, -1);
        // the current track wins over the selection
        f.current_track = 0;
        assert_eq!(layout(&f).source_track, 0);
    }

    #[test]
    fn pinned_rows_use_the_band_and_the_tracks_below_the_scroll_top() {
        let mut f = fake();
        f.pinned_rows = 2;
        f.pinned_band = 40; // the pinned band ends at 60
        f.rows = vec![0, 1, 2, 3];
        f.track_tops = vec![20];
        // row 0 (pinned) centre 44 < 20: skipped; row 1 (pinned) centre 104 >= 60: skipped
        // (the pinned rows are only shown between tracksTop and tracksTop + band)
        f.ys = vec![0, 0, 140, 200];
        f.heights = vec![20, 20, 60, 60];
        let l = layout(&f);
        assert_eq!(l.sockets.iter().filter(|s| !s.tag).count(), 2);
        assert!(l.sockets.iter().any(|s| s.track == 2));
        assert!(l.sockets.iter().any(|s| s.track == 3));
    }

    #[test]
    fn cables_end_on_rows_tags_stack_upwards_and_tags_are_reused() {
        let mut f = fake();
        f.current_track = 0;
        let l = layout(&f);
        assert_eq!(l.source, 0);
        assert_eq!(l.cables.len(), 5);
        // the Master has no row: tag "M"; insert 8 has none either: a tag above it
        let tags: Vec<&Socket> = l.sockets.iter().filter(|s| s.tag).collect();
        assert_eq!(tags.len(), 2);
        assert_eq!(tags[0].insert, 0);
        assert_eq!(tags[1].insert, 8);
        assert!(tags[0].tag_bounds.y > tags[1].tag_bounds.y); // stacked upwards
        assert_eq!(tags[0].tag_bounds.centre_y(), tags[0].at.y);
        // the Master's cable is incoming to no row? it is outgoing from the selected socket
        assert!(l.cables[0].cable.outgoing());
        assert_eq!(l.cables[0].arrow_tip, Point::new(tags[0].at.x - 1.0, tags[0].at.y));
        // every cable has its other end: 4 row sockets and 2 tags
        assert_eq!(l.sockets.len(), 4 + 2);
    }

    #[test]
    fn incoming_cables_run_from_the_other_end_to_the_selected_socket() {
        let mut f = fake();
        f.current_track = 0;
        let l = layout(&f);
        let incoming = l.cables.iter().find(|c| !c.cable.outgoing()).expect("insert 8's send in");
        assert_eq!(incoming.cable.insert, 8);
        // the selected socket is the end of an incoming cable
        let source = l.sockets[l.source as usize].at;
        assert_eq!(incoming.path.end().unwrap(), Point::new(source.x - SOCKET_RADIUS - 2.0, source.y));
        assert_eq!(incoming.arrow_tip, Point::new(source.x - SOCKET_RADIUS - 2.0, source.y));
    }

    #[test]
    fn lanes_put_the_shorter_cable_nearer_the_headers() {
        let mut f = fake();
        f.current_track = 0;
        let l = layout(&f);
        // the vertical part of each path sits at its lane's x
        let lane_x = |c: &LaidCable| match c.path.segments[2] {
            PathSegment::Line { from, .. } => from.x,
            _ => unreachable!(),
        };
        // spans: Master tag near the foot, 5/6/7 rows above it, 8's tag highest
        let master = &l.cables[0];
        let row5 = l.cables.iter().find(|c| c.cable.insert == 5).unwrap();
        assert!(lane_x(row5) > lane_x(master), "a nearer row's cable has a nearer lane");
        // one cable: no spread
        let mut one = fake();
        one.current_track = 0;
        one.song = Song::default();
        one.song.mixer = CowVector::from_vec(Song::default_mixer(8));
        one.song.mixer.edit()[4].to_master = true;
        one.song.playlist_tracks = vec![PlaylistTrack { mode: PlaylistTrackMode::Audio, mixer_track: 4, ..Default::default() }];
        one.num_tracks = 1;
        one.ys = vec![20];
        one.heights = vec![60];
        one.rows = vec![0];
        let l = layout(&one);
        assert_eq!(l.cables.len(), 1);
        match l.cables[0].path.segments[2] {
            PathSegment::Line { from, .. } => assert_eq!(from.x, one.width as f32 - 19.0),
            _ => unreachable!(),
        }
    }

    #[test]
    fn mixer_rows_add_sockets_only_for_the_part_in_view() {
        let mut f = fake();
        f.mixer = Some(Mixer {
            y: 10,
            height: 200,
            content_offset: 20,
            inserts: vec![4, 5],
            row_areas: vec![Rect::new(0, 30, 100, 40), Rect::new(0, 70, 100, 40)],
            bounds: Rect::new(0, 10, 100, 100), // row 0: 10..50, row 1: 50..90
        });
        let l = layout(&f);
        let rows: Vec<&Socket> = l.sockets.iter().filter(|s| s.track == -1 && !s.tag).collect();
        assert_eq!(rows.len(), 2);
        // (30 + 10 - 20) = 20, centre 20 + min(40,48)/2 = 40
        assert_eq!(rows[0].at, Point::new(291.0, 40.0 + 0.0));
        assert_eq!(rows[0].insert, 4);
        // a row entirely above the shown part is skipped
        let mut m = f.mixer.take().unwrap();
        m.row_areas = vec![Rect::new(0, 0, 100, 10)];
        f.mixer = Some(m);
        let l = layout(&f);
        assert_eq!(l.sockets.iter().filter(|s| s.track == -1 && !s.tag).count(), 0);
    }

    #[test]
    fn hit_tests_find_sockets_tags_cables_and_their_insert() {
        let mut f = fake();
        f.current_track = 0;
        let l = layout(&f);
        let s = &l.sockets[0];
        assert_eq!(socket_at(&l, s.at), Some(0));
        assert_eq!(socket_at(&l, Point::new(s.at.x + 7.0, s.at.y)), Some(0));
        assert_eq!(socket_at(&l, Point::new(s.at.x + 8.0, s.at.y)), None);
        let tag = l.sockets.iter().position(|x| x.tag).unwrap();
        let t = l.sockets[tag].tag_bounds;
        assert_eq!(socket_at(&l, Point::new(t.x + 1.0, t.y + 1.0)), Some(tag));
        assert_eq!(socket_at(&l, Point::new(t.x - 2.0, t.y)), None);

        let c = &l.cables[1];
        let on = match c.path.segments[2] {
            PathSegment::Line { from, to } => Point::new(from.x, (from.y + to.y) * 0.5),
            _ => unreachable!(),
        };
        let hit = laid_cable_at(&l, on).expect("a point on the path");
        assert_eq!(hit, 1);
        assert_eq!(insert_at(&l, on), Some(c.cable.insert));
        let row = l.sockets.iter().find(|x| x.track == 1).unwrap();
        assert_eq!(insert_at(&l, row.at), Some(row.insert));
        assert_eq!(insert_at(&l, Point::new(1.0, 1.0)), None);
    }

    #[test]
    fn the_signature_follows_the_cables_and_the_placement() {
        let mut f = fake();
        let h = cable_signature(&f);
        assert_eq!(cable_signature(&f), h);
        f.scroll_y += 1;
        assert_ne!(cable_signature(&f), h);
        f.scroll_y -= 1;
        assert_eq!(cable_signature(&f), h);
        f.song.mixer.edit()[4].sends[0].level = 0.6;
        let h2 = cable_signature(&f);
        assert_ne!(h2, h);
        f.song.mixer.edit()[4].sends[0].level = 0.5;
        assert_eq!(cable_signature(&f), h);
        // the Mixer's rows count only while they are visible
        f.mixer = Some(Mixer { y: 1, height: 2, content_offset: 3, inserts: vec![7], row_areas: vec![], bounds: Rect::default() });
        assert_ne!(cable_signature(&f), h);
        f.mixer = None;
        assert_eq!(cable_signature(&f), h);
    }
}

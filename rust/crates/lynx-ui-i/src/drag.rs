//! The Playlist's drag state from `src/ui/PlaylistComponent.h` / `.cpp`, as pure state machines: the fade handle and
//! fade tension, warp / stretch marker drags (with the audio sliding under the marker) and the knife line. The
//! `Drag` enum is the component's; only the transitions that change the song are here, the rest (mouse capture,
//! repaint, hints) is the host.

use lynx_core::song::clipops;
use lynx_core::song::clip::Clip;
use lynx_core::song::meter::PPQ;
use lynx_core::song::noteedit;
use lynx_core::song::WarpPoint;
use lynx_platform::ruler_gestures::{self as ruler, Range};
use crate::gesture::MuteSweep;
use crate::warp_markers::{clip_tick_of_beat, seconds_at, MIN_BEAT_GAP, MIN_SECOND_GAP};

/// The Playlist's drag kinds (PlaylistComponent.h).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Drag {
    #[default]
    None,
    Move,
    Resize,
    TrimLeft,
    Slip,
    Erase,
    Seek,
    Loop,
    Select,
    FadeIn,
    FadeOut,
    Paint,
    Muting,
    Knife,
    ZoomRange,
    Listen,
    Pan,
    TimeMove,
    TimeShift,
    AutoPoint,
    AutoTension,
    LanePoint,
    LaneTension,
    LaneDraw,
    TrackResize,
    HeaderSelect,
    Preview,
    TrackZoom,
    HeightZoom,
    TimeZoom,
    PerfLaunch,
    ClipGain,
    Swipe,
    WarpMarker,
    StretchGrip,
    TempoMarker,
    Marker,
    HeaderMove,
    RegionLoop,
    HeaderWidth,
    FadeTension,
    PointBand,
    PointsMove,
    Pen,
    Range,
    RangeMove,
}

fn clamped_stretch(clip: &Clip) -> f64 {
    clip.stretch.clamp(0.01, 100.0)
}

/// The tension change of one pixel of vertical drag (ClipOps.h).
pub const FADE_TENSION_PER_PIXEL: f64 = 1.0 / 174.0;

/// The fade length a handle drag wants: from the clip's edge to `tick`, inside the clip.
pub fn fade_drag_length(clip: &Clip, fade_in: bool, tick: i64) -> i64 {
    let length = if fade_in { tick - clip.start } else { clip.end() - tick };
    length.clamp(0, clip.length)
}

/// Sets one side's fade (held so the two fit the clip) and FL's manual bit. Returns whether the clip changed.
pub fn apply_fade(clip: &mut Clip, fade_in: bool, length: i64) -> bool {
    let length = length.min(clip.length - if fade_in { clip.fade_out } else { clip.fade_in }).max(0);
    if (if fade_in { clip.fade_in } else { clip.fade_out }) == length && clipops::manual_fade(clip, if fade_in { 0 } else { 1 }) {
        return false;
    }
    if fade_in {
        clip.fade_in = length;
    } else {
        clip.fade_out = length;
    }
    clipops::set_manual_fade(clip, if fade_in { 0 } else { 1 }, true);
    true
}

/// FL's tension drag: `start` at the press, `dy` pixels up, clamped to -1..1; the stored raw value.
pub fn fade_tension_value(start: f32, start_y: i32, y: i32) -> f32 {
    let v = (start as f64 + (start_y - y) as f64 * FADE_TENSION_PER_PIXEL).clamp(-1.0, 1.0) as f32;
    clipops::fade_tension_from_handle(v as f64)
}

/// FL's tension hint: the stored tension with its sign flipped ("Tension: 40%").
pub fn tension_text(tension: f32) -> String {
    format!("Tension: {}%", (-tension * 100.0).round() as i32)
}

/// FL's fade length hint: minutes'seconds.milliseconds'' ("Fade in: 0'15.750''"), from ticks at `bpm`.
pub fn fade_length_text(ticks: i64, bpm: f64) -> String {
    let ms = (ticks.max(0) as f64 * 60000.0 / (bpm.max(1.0) * PPQ as f64)).round() as i64;
    format!("{}'{:02}.{:03}''", ms / 60000, (ms / 1000) % 60, ms % 1000)
}

/// A warp marker's new beat while it is dragged to `tick` (snapped to the grid when `snap_on`), between its neighbours.
pub fn warp_drag_beats(
    clip: &Clip,
    markers: &[WarpPoint],
    index: i32,
    tick: f64,
    snap_on: bool,
    snap: impl Fn(f64) -> i64,
) -> f64 {
    if index <= 0 || index as usize >= markers.len() {
        return 0.0;
    }
    let tick = if snap_on { snap(tick + 0.5) as f64 } else { tick };
    let beats = (tick - clip_tick_of_beat(clip, 0.0)) / (PPQ as f64 * clamped_stretch(clip));
    let i = index as usize;
    let lo = markers[i - 1].beats + MIN_BEAT_GAP;
    let hi = if i + 1 < markers.len() { markers[i + 1].beats - MIN_BEAT_GAP } else { 1.0e6 };
    beats.clamp(lo, hi.max(lo))
}

/// The stretch-marker drag that slides the audio under the marker (issue #314): the file second the dragged marker
/// takes, between its neighbours and the file's end.
pub fn warp_slide_seconds(before: &[WarpPoint], index: i32, delta_beats: f64, file_seconds: f64) -> f64 {
    if index <= 0 || index as usize >= before.len() {
        return 0.0;
    }
    let i = index as usize;
    let lo = before[i - 1].seconds + MIN_SECOND_GAP;
    let hi = if i + 1 < before.len() { before[i + 1].seconds - MIN_SECOND_GAP } else { file_seconds };
    seconds_at(before, before[i].beats - delta_beats).clamp(lo, hi.max(lo))
}

/// The knife's line while it is dragged: its end point, Shift slants it, Alt frees it from the grid.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KnifeDrag {
    pub to_x: i32,
    pub to_y: i32,
    pub slanted: bool,
    pub snaps: bool,
}

pub fn knife_drag(x: i32, y: i32, shift: bool, alt: bool) -> KnifeDrag {
    KnifeDrag { to_x: x, to_y: y, slanted: shift, snaps: !alt }
}

/// A tick snapped to the grid (the press's half step rounds to the nearest line).
pub fn snap_tick(tick: f64, grid: i64, on: bool) -> i64 {
    if on && grid > 0 {
        ((tick + grid as f64 / 2.0) / grid as f64).floor() as i64 * grid
    } else {
        tick as i64
    }
}

/// A tick snapped down to the grid line (FL's plain `snap`; the drags that want the nearest add a half step first).
pub fn snap_down(tick: f64, grid: i64, on: bool) -> i64 {
    if on && grid > 0 {
        (tick / grid as f64).floor() as i64 * grid
    } else {
        tick.floor() as i64
    }
}

fn minimum_length(grid: i64, snap_on: bool) -> i64 {
    if snap_on { grid.max(10) } else { 10 }
}

/// The grabbed clip's length when its right edge is dragged to `pointer_tick`.
pub fn resize_length(clip: &Clip, pointer_tick: f64, grid: i64, snap_on: bool) -> i64 {
    (snap_tick(pointer_tick, grid, snap_on) - clip.start).max(minimum_length(grid, snap_on))
}

/// Every dragged clip's length when the grabbed one (`grabbed` in `originals`) is resized: the same delta, each at its
/// own minimum.
pub fn resize_lengths(originals: &[Clip], grabbed: usize, pointer_tick: f64, grid: i64, snap_on: bool) -> Vec<i64> {
    let Some(g) = originals.get(grabbed) else { return Vec::new() };
    let minimum = minimum_length(grid, snap_on);
    let delta = resize_length(g, pointer_tick, grid, snap_on) - g.length;
    originals.iter().map(|c| (c.length + delta).max(minimum)).collect()
}

/// The grabbed clip's new start when its left edge is dragged to `pointer_tick` (the content stays put).
pub fn trim_left_start(clip: &Clip, pointer_tick: f64, grid: i64, snap_on: bool) -> i64 {
    let minimum = minimum_length(grid, snap_on);
    let delta = snap_tick(pointer_tick, grid, snap_on) - clip.start;
    let mut probe = clip.clone();
    noteedit::trim_start(&mut probe, clip.start + delta, minimum);
    probe.start
}

/// The content shift of a slip drag.
pub fn slip_delta(down_tick: f64, pointer_tick: f64, grid: i64, snap_on: bool) -> i64 {
    snap_tick(pointer_tick, grid, snap_on) - snap_tick(down_tick, grid, snap_on)
}

/// The time / track delta of a move of the grabbed clip (`grabbed` in `originals`), clamped so the group keeps its shape.
pub fn move_delta(originals: &[Clip], grabbed: usize, wanted_start: i64, wanted_track: i32) -> (i64, i32) {
    let Some(g) = originals.get(grabbed) else { return (0, 0) };
    let mut dt = wanted_start - g.start;
    let mut dtr = wanted_track - g.track;
    for c in originals {
        dt = dt.max(-c.start);
        dtr = dtr.clamp(-c.track, 499 - c.track);
    }
    (dt, dtr)
}

/// The gain drag's dB per pixel (ClipOps.h).
pub const CLIP_GAIN_DB_PER_PIXEL: f64 = 0.05;

/// A clip's gain while its bottom handle is dragged from `start_db` at `start_y` to `y`.
pub fn clip_gain(start_db: f64, start_y: i32, y: i32) -> f32 {
    clipops::clip_gain_from_db(start_db + (start_y - y) as f64 * CLIP_GAIN_DB_PER_PIXEL)
}

/// The gain handle's hint value (ClipOps.h `gainText`): plain dB, or -INF at the floor.
pub fn clip_gain_text(gain: f32) -> String {
    let db = clipops::clip_gain_to_db(gain);
    if db <= clipops::CLIP_GAIN_MIN_DB + 1.0e-6 {
        "-INF dB".to_string()
    } else {
        format!("{db:.1} dB")
    }
}

/// The clip-gain drag (round 166e): on a selected clip every selected audio clip follows; the others
/// are left alone. Each clip's gain at the press is remembered; a move sets them all by the same delta.
#[derive(Clone, Debug, Default)]
pub struct ClipGainDrag {
    pub indices: Vec<usize>,
    start_db: Vec<f64>,
    start_y: i32,
}

impl ClipGainDrag {
    /// The press on clip `hit` at `y`: the candidates are the selection when the hit clip is in it,
    /// else just the hit clip; only audio clips take part.
    pub fn start(playlist: &[Clip], hit: usize, selection: &[usize], hit_selected: bool, y: i32) -> Self {
        let mut drag = Self { start_y: y, ..Self::default() };
        let candidates: &[usize] = if hit_selected { selection } else { std::slice::from_ref(&hit) };
        for &i in candidates {
            if let Some(c) = playlist.get(i) {
                if c.kind == lynx_core::song::clip::ClipKind::Audio {
                    drag.indices.push(i);
                    drag.start_db.push(clipops::clip_gain_to_db(c.gain));
                }
            }
        }
        drag
    }

    /// The gains a move to `y` sets: (clip, new gain), in press order.
    pub fn gains_at(&self, y: i32) -> Vec<(usize, f32)> {
        self.indices
            .iter()
            .zip(&self.start_db)
            .map(|(&i, &db)| (i, clip_gain(db, self.start_y, y)))
            .collect()
    }

    /// Apply a move to `y`.
    pub fn apply(&self, playlist: &mut [Clip], y: i32) -> Vec<(usize, f32)> {
        let gains = self.gains_at(y);
        for &(i, g) in &gains {
            if let Some(c) = playlist.get_mut(i) {
                c.gain = g;
            }
        }
        gains
    }

    /// The drag hint (`Clip gain: drag up / down (N clip(s))`, value `Gain: ...` of the dragged clip).
    pub fn hint(&self, clip: &Clip) -> (String, String) {
        (
            format!("Clip gain: drag up / down ({} clip(s))", self.indices.len()),
            format!("Gain: {}", clip_gain_text(clip.gain)),
        )
    }
}

// ---- take-lane swipe (`Drag::swipe`, round 177c; `Comping.h`'s swipe styles) ----

use lynx_core::song::PlaylistTrack;

/// How a take lane is comped (`comp::SwipeStyle`): a drag on a lane clip's body swipes, and/or a time
/// selection on a lane goes to its comp. The user's choice (2026-11-07) is `Both`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SwipeStyle {
    QuickSwipe,
    LiveSelectEnter,
    #[default]
    Both,
}

/// The song's swipe style (`comp::swipeStyle`).
pub const SWIPE_STYLE: SwipeStyle = SwipeStyle::Both;

/// Whether a drag swipes with this tool (`draw_tool`: the brush, Live's Draw mode; else the pencil).
pub fn drag_swipes(style: SwipeStyle, draw_tool: bool) -> bool {
    style != SwipeStyle::LiveSelectEnter || draw_tool
}

/// Whether a time selection can be sent to the comp under this style.
pub fn selection_swipes(style: SwipeStyle) -> bool {
    style != SwipeStyle::QuickSwipe
}

/// A comp group: the comp track and its lanes `[first, last]` (`comp::Group`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CompGroup {
    pub comp: i32,
    pub first: i32,
    pub last: i32,
}

impl Default for CompGroup {
    /// The C++ `Group{}`: no comp track. (Derived `0, 0, 0` would differ from the spec.)
    fn default() -> Self {
        Self { comp: -1, first: -1, last: -1 }
    }
}

impl CompGroup {
    pub fn valid(self) -> bool {
        self.comp >= 0 && self.first == self.comp + 1 && self.last >= self.first
    }
    pub fn is_lane(self, track: i32) -> bool {
        self.valid() && track >= self.first && track <= self.last
    }
    /// How many lanes the group has (the C++ `Group::lanes`).
    pub fn lanes(self) -> i32 {
        if self.valid() { self.last - self.first + 1 } else { 0 }
    }
}

/// The group `track` belongs to, from the tracks' grouped flags (`comp::groupOf`); invalid when the
/// track has no lanes (or its header is itself grouped, which the walk still reports empty).
pub fn comp_group_of(tracks: &[PlaylistTrack], track: i32) -> CompGroup {
    let count = tracks.len() as i32;
    if track < 0 || track >= count {
        return CompGroup::default();
    }
    let mut header = track;
    while header > 0 && tracks[header as usize].grouped {
        header -= 1;
    }
    if tracks[header as usize].grouped {
        return CompGroup::default();
    }
    let mut last = header;
    while last + 1 < count && tracks[(last + 1) as usize].grouped {
        last += 1;
    }
    let g = CompGroup { comp: header, first: header + 1, last };
    if !g.valid() {
        return CompGroup::default();
    }
    g
}

/// Whether `track` heads a comp (`comp::isComp`): a valid group whose header is marked a comp track.
pub fn is_comp(tracks: &[PlaylistTrack], track: i32) -> bool {
    let g = comp_group_of(tracks, track);
    g.valid() && g.comp == track && tracks[track as usize].comp_track
}

/// Whether `track` is a lane of a comp track (`groupOf(track).isLane(track)` and `isComp(group.comp)`).
pub fn is_comp_lane(tracks: &[PlaylistTrack], track: i32) -> bool {
    let g = comp_group_of(tracks, track);
    g.is_lane(track) && is_comp(tracks, g.comp)
}

/// The song's time selection exists (`exportopts::hasSelection`): `loopEnd > loopStart >= 0`.
pub fn has_time_selection(loop_start: i64, loop_end: i64) -> bool {
    loop_end > loop_start && loop_start >= 0
}

/// What a press on a clip body must satisfy for the swipe drag to start instead of a move
/// (`mouseDown`, round 177c): a hit clip, neither edge, no Ctrl, this tool swipes, an audio clip on a
/// comp lane, and below the clip's title (the title still moves it, the edges still resize).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SwipePress {
    pub hit: bool,
    pub right_edge: bool,
    pub left_edge: bool,
    pub ctrl: bool,
    pub draw_tool: bool,
    pub audio: bool,
    pub comp_lane: bool,
    pub below_title: bool,
}

pub fn swipe_press_starts(press: &SwipePress, style: SwipeStyle) -> bool {
    press.hit
        && !press.right_edge
        && !press.left_edge
        && !press.ctrl
        && drag_swipes(style, press.draw_tool)
        && press.audio
        && press.comp_lane
        && press.below_title
}

/// The tick a swipe press/drag point snaps to: a half grid line is added first when snapping, so a
/// press half-way into a cell lands in the next one (the component's `snap(xToTick + grid/2, snapOn)`).
pub fn swipe_tick(tick: f64, snap_on: bool, grid_ticks: i64, snap: impl Fn(f64, bool) -> i64) -> i64 {
    snap(tick + if snap_on { grid_ticks as f64 / 2.0 } else { 0.0 }, snap_on)
}

/// What releasing a swipe drag hands the host: `comp::swipe(song, lane, from, to)` (and `sortClips()`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SwipeOutcome {
    pub lane: i32,
    pub from: i64,
    pub to: i64,
}

/// The swipe drag's state (`swipeLane` / `swipeAnchor` / `swipeEnd`): the press clears the clip
/// selection (the host's), a move updates the end (held at 0, Alt unsnapped), and releasing swipes the
/// normalized range when it moved. The comp edit itself stays with the host's `comp::swipe`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SwipeEdit {
    pub lane: i32,
    pub anchor: i64,
    pub end: i64,
    pub active: bool,
}

impl Default for SwipeEdit {
    /// No lane (`swipeLane = -1` in the component), nothing anchored.
    fn default() -> Self {
        Self { lane: -1, anchor: 0, end: 0, active: false }
    }
}

impl SwipeEdit {
    /// The press on lane `lane` at the already-snapped `anchor` tick (see [`swipe_tick`]).
    pub fn start(lane: i32, anchor: i64) -> Self {
        Self { lane, anchor, end: anchor, active: true }
    }

    /// One drag move to the (unsnapped) song `tick` at the pointer: snapped like the press, held at 0.
    pub fn update(&mut self, tick: f64, snap_on: bool, grid_ticks: i64, snap: impl Fn(f64, bool) -> i64) {
        if self.active {
            self.end = swipe_tick(tick, snap_on, grid_ticks, snap).max(0);
        }
    }

    /// The normalized `(from, to)` while dragging, or `None` when it has not moved (nothing is painted).
    pub fn range(&self) -> Option<(i64, i64)> {
        if self.active && self.lane >= 0 && self.end != self.anchor {
            Some((self.anchor.min(self.end), self.anchor.max(self.end)))
        } else {
            None
        }
    }

    /// The painted band's x span, from the range's ends through `tick_to_x`.
    pub fn painted(&self, tick_to_x: impl Fn(i64) -> f32) -> Option<(f32, f32)> {
        self.range().map(|(from, to)| (tick_to_x(from), tick_to_x(to)))
    }

    /// Releasing the drag: the swipe to apply, when the range moved; the lane is always cleared.
    pub fn up(&mut self) -> Option<SwipeOutcome> {
        let out = self.range().map(|(from, to)| SwipeOutcome { lane: self.lane, from, to });
        *self = Self::default();
        out
    }

    /// The drag hint.
    pub fn hint(&self) -> &'static str {
        "Swiping this range to the comp  [Alt] no snap"
    }
}

/// "Send the time selection to the comp" (`swipeTimeSelectionToComp`): the `(lane, loopStart, loopEnd)`
/// it swipes, when the style allows it, `lane` is a comp lane, and the song has a time selection.
/// The host clears the clip selection and applies `comp::swipeSelection`.
pub fn swipe_selection_target(
    tracks: &[PlaylistTrack],
    lane: i32,
    loop_start: i64,
    loop_end: i64,
    style: SwipeStyle,
) -> Option<SwipeOutcome> {
    if selection_swipes(style) && is_comp_lane(tracks, lane) && has_time_selection(loop_start, loop_end) {
        Some(SwipeOutcome { lane, from: loop_start, to: loop_end })
    } else {
        None
    }
}

/// What the knife's line reads from the Playlist.
pub trait SliceGeometry {
    fn clip_at(&self, x: i32, y: i32) -> Option<usize>;
    fn x_to_tick(&self, x: i32) -> f64;
    fn track_to_y(&self, track: i32) -> i32;
    fn height_of(&self, track: i32) -> i32;
    fn y_to_track(&self, y: i32) -> i32;
    fn snap(&self, tick: f64, on: bool) -> i64;
    fn grid_ticks(&self) -> i64;
}

/// The cuts a knife gesture makes: (clip index, tick). A click cuts the clip under it, a plain drag every clip on the
/// tracks from the press to the pointer at the pointer's x, a slanted (Shift) line every track it crosses at its middle.
pub fn knife_cuts(playlist: &[Clip], g: &dyn SliceGeometry, from: (i32, i32), to: (i32, i32), snap_on: bool, slanted: bool) -> Vec<(usize, i64)> {
    let mut cuts = Vec::new();
    let round = if snap_on { g.grid_ticks() as f64 / 2.0 } else { 0.0 };
    if (from.0 - to.0).abs() + (from.1 - to.1).abs() < 3 {
        if let Some(hit) = g.clip_at(from.0, from.1) {
            let tick = g.snap(g.x_to_tick(from.0) + round, snap_on);
            let c = &playlist[hit];
            if tick > c.start && tick < c.end() {
                cuts.push((hit, tick));
            }
        }
    } else if !slanted {
        let (first, last) = (g.y_to_track(from.1).min(g.y_to_track(to.1)), g.y_to_track(from.1).max(g.y_to_track(to.1)));
        let top = g.track_to_y(first);
        let bottom = g.track_to_y(last) + g.height_of(last);
        let tick = g.snap(g.x_to_tick(to.0) + round, snap_on);
        for (i, c) in playlist.iter().enumerate() {
            let row_y = g.track_to_y(c.track) + g.height_of(c.track) / 2;
            if row_y >= top && row_y < bottom && tick > c.start && tick < c.end() {
                cuts.push((i, tick));
            }
        }
    } else {
        let (top, bottom) = (from.1.min(to.1), from.1.max(to.1));
        for (i, c) in playlist.iter().enumerate() {
            let track_height = g.height_of(c.track);
            let row_y = g.track_to_y(c.track) + track_height / 2;
            if row_y < top - track_height / 2 || row_y > bottom + track_height / 2 {
                continue;
            }
            let y = row_y.clamp(top, bottom);
            let x = if from.1 == to.1 {
                from.0 as f64
            } else {
                from.0 as f64 + (y - from.1) as f64 * (to.0 - from.0) as f64 / (to.1 - from.1) as f64
            };
            let tick = g.snap(g.x_to_tick(x.round() as i32) + round, snap_on);
            if tick > c.start && tick < c.end() {
                cuts.push((i, tick));
            }
        }
    }
    cuts
}

/// Applies the knife's cuts (the left pieces stay, the right ones are appended). Returns how many clips were split.
pub fn apply_knife(song: &mut lynx_core::song::Song, cuts: &[(usize, i64)]) -> usize {
    use lynx_core::song::playlistops::splitat;
    let mut split = 0;
    for &(i, tick) in cuts {
        let pieces = splitat::split(song.playlist.edit(), &[i as i32], tick);
        split += pieces.len() / 2;
    }
    split
}

// ---- the clip paint (Pencil / Brush) ----

/// The paint loop's guard: one update places at most this many copies (FL's own loop bound).
pub const PAINT_GUARD: usize = 64;

/// A paint drag: the template and the tick of the next copy. The copies placed are the component's to append.
#[derive(Clone, Debug)]
pub struct PaintDrag {
    pub template: Clip,
    pub next_tick: i64,
}

impl PaintDrag {
    /// The press places the first clip; the next copy starts one stride after it.
    pub fn start(template: Clip, snap_on: bool, grid: i64) -> Self {
        let stride = noteedit::paint_stride(template.length, if snap_on { grid } else { 1 });
        Self { next_tick: template.start + stride, template }
    }

    /// One mouse move: while the snapped pointer has passed the next copy's tick, place it on `track`.
    /// A copy on a child (automation-clip lane) row, or one that would stack on its source, is skipped but
    /// still advances. Returns the copies to append, in order.
    pub fn update(
        &mut self,
        pointer_tick: f64,
        track: i32,
        snap_on: bool,
        grid: i64,
        is_child: impl Fn(i32) -> bool,
        playlist: &[Clip],
    ) -> Vec<Clip> {
        let tick = snap_down(pointer_tick, grid, snap_on);
        let stride = noteedit::paint_stride(self.template.length, if snap_on { grid } else { 1 });
        let mut placed: Vec<Clip> = Vec::new();
        for _ in 0..PAINT_GUARD {
            if tick < self.next_tick {
                break;
            }
            let mut c = self.template.clone();
            c.start = self.next_tick;
            c.track = track;
            self.next_tick += stride;
            if is_child(track) {
                continue;
            }
            if noteedit::paint_would_stack(playlist, &c) || noteedit::paint_would_stack(&placed, &c) {
                continue; // (FL: no copy over a clip of the same source)
            }
            placed.push(c);
        }
        placed
    }
}

// ---- the erase drag ----

/// How long a right press on empty space is held before it turns into the temporary knife, and how far it
/// may move before the hold stops counting.
pub const ERASE_HOLD_MS: i64 = 350;
pub const ERASE_HOLD_SLOP: i32 = 3;

/// What one erase-drag update decides.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EraseUpdate {
    /// The clip under the pointer to delete, if any.
    pub erase: Option<usize>,
    /// The held right press became the temporary knife.
    pub knife: bool,
}

/// The right-press-and-hold erase: on empty space it becomes the knife when held still; the sweep deletes
/// every clip it crosses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EraseDrag {
    pub started_on_empty: bool,
    pub erased_something: bool,
    pub hold_expired: bool,
}

impl EraseDrag {
    /// A press: the clip under it goes at once (the component fades it out), on empty space nothing does.
    pub fn start(hit: Option<usize>, started_on_empty: bool) -> (Self, Option<usize>) {
        let mut d = Self { started_on_empty, ..Self::default() };
        if hit.is_some() {
            d.erased_something = true;
        }
        (d, hit)
    }

    /// A move: the held press may turn into the knife; otherwise the clip crossed is erased.
    pub fn update(&mut self, right_button: bool, press_ms: i64, distance: i32, hit: Option<usize>) -> EraseUpdate {
        if right_button && self.started_on_empty && !self.erased_something && !self.hold_expired {
            if press_ms >= ERASE_HOLD_MS {
                return EraseUpdate { erase: None, knife: true };
            }
            if distance > ERASE_HOLD_SLOP {
                self.hold_expired = true;
            }
        }
        if hit.is_some() {
            self.erased_something = true;
        }
        EraseUpdate { erase: hit, knife: false }
    }

    /// Esc or a song swap under the drag: nothing of the gesture is kept.
    pub fn cancel(&mut self) {
        *self = Self::default();
    }
}

// ---- the Mute sweep ----

/// The Mute drag: the sweep's shared state and the clips already touched (each one once).
#[derive(Clone, Debug, Default)]
pub struct MuteDrag {
    pub sweep: MuteSweep,
    pub touched: Vec<usize>,
}

/// What a Mute press or move sets: (clip, new muted state).
pub type MuteWrite = (usize, bool);

impl MuteDrag {
    /// A press: on a clip it is toggled and decides the sweep; on empty space the sweep mutes.
    pub fn start(&mut self, hit: Option<usize>, clip_muted: bool) -> Option<MuteWrite> {
        self.touched.clear();
        self.sweep = MuteSweep::default();
        match hit {
            Some(i) => {
                self.touched.push(i);
                Some((i, self.sweep.touch(clip_muted)))
            }
            None => {
                self.sweep.touch(false);
                None
            }
        }
    }

    /// A move: a clip not touched yet takes the sweep's state.
    pub fn update(&mut self, hit: Option<usize>, clip_muted: bool) -> Option<MuteWrite> {
        let i = hit?;
        if self.touched.contains(&i) {
            return None;
        }
        self.touched.push(i);
        Some((i, self.sweep.touch(clip_muted)))
    }

    pub fn cancel(&mut self) {
        *self = Self::default();
    }
}

// ---- the time selection ----

/// The time range a ruler drag draws: [anchor, snapped pointer], both at or after the song's start.
pub fn loop_drag(anchor: i64, pointer_tick: f64, snap_on: bool, grid: i64) -> (i64, i64) {
    let round = if snap_on { grid as f64 / 2.0 } else { 0.0 };
    let here = snap_down(pointer_tick + round, grid, snap_on).max(0);
    (anchor.min(here), anchor.max(here))
}

/// Shift+drag on the ruler: the time selection moved, its length kept and nothing before 0.
pub fn time_shift_drag(from: i64, to: i64, anchor: i64, pointer_tick: f64, snap_on: bool, grid: i64) -> Range {
    let here = snap_down(pointer_tick, grid, snap_on).max(0);
    ruler::moved(from, to, here - anchor)
}

/// Shift+Ctrl+drag on the ruler: how far the selection's clips move (the selection's start is the floor).
pub fn time_move_delta(from: i64, anchor: i64, pointer_tick: f64, snap_on: bool, grid: i64) -> i64 {
    let here = snap_down(pointer_tick, grid, snap_on).max(0);
    (here - anchor).max(-from)
}

/// What releasing a ruler drag does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RangeRelease {
    #[default]
    None,
    /// A plain click on the song position (the LYNX extra's edge press released in place).
    Seek,
    /// A click with no drag clears the time selection (and the clips, unless Shift).
    Clear { deselect_clips: bool },
    /// A right click in place opens the ruler menu.
    Menu,
    /// A double click in place goes to the loop's start.
    JumpToLoopStart,
}

/// The release decision of a `Drag::Loop` / `Drag::TimeShift` gesture.
pub fn range_release(
    dragging_time_selection: bool,
    dragging_selection_move: bool,
    distance: i32,
    right: bool,
    shift: bool,
    selection_extra_press: bool,
    menu_on_click: bool,
    double_drag: bool,
    has_loop: bool,
    is_click: bool,
) -> RangeRelease {
    if selection_extra_press && (dragging_time_selection || dragging_selection_move) && distance < 3 {
        return if dragging_selection_move { RangeRelease::Seek } else { RangeRelease::None };
    }
    if dragging_time_selection && distance < 3 && !right {
        return RangeRelease::Clear { deselect_clips: !shift };
    }
    if dragging_time_selection && menu_on_click && is_click {
        return RangeRelease::Menu;
    }
    if dragging_time_selection && double_drag && has_loop {
        return RangeRelease::JumpToLoopStart;
    }
    RangeRelease::None
}

// ---- the clip selection box ----

/// The Select tool's rubber band over the clips: the press's tick and selection, the box's add/remove mode
/// (the first clip met decides it) and the clips inside.
#[derive(Clone, Debug, Default)]
pub struct BoxSelect {
    pub down_tick: i64,
    pub down_row: i32,
    pub selection_before: Vec<usize>,
    /// 0: not decided yet, 1: add, -1: remove.
    pub mode: i32,
}

impl BoxSelect {
    pub fn start(down_tick: i64, down_row: i32, selection_before: Vec<usize>) -> Self {
        Self { down_tick, down_row, selection_before, mode: 0 }
    }

    /// One move: the selection with every clip whose time and row are in the box added (or removed).
    /// `row_top` / `row_bottom` are the box's drawn rows; `pixels_per_tick` weighs time against rows
    /// when the first clip decides the mode.
    #[allow(clippy::too_many_arguments)]
    pub fn update(
        &mut self,
        pointer_tick: f64,
        row_top: i32,
        row_bottom: i32,
        clips: &[Clip],
        row_of: impl Fn(i32) -> i32,
        pixels_per_tick: f64,
        drag_distance: i32,
        rubber_empty: bool,
    ) -> Vec<usize> {
        if drag_distance < 3 && rubber_empty {
            return self.selection_before.clone();
        }
        let t0 = (self.down_tick as f64).min(pointer_tick);
        let t1 = (self.down_tick as f64).max(pointer_tick);
        let in_box: Vec<usize> = clips
            .iter()
            .enumerate()
            .filter(|(_, c)| {
                let row = row_of(c.track);
                (c.end() as f64) > t0 && (c.start as f64) < t1 && row >= row_top && row <= row_bottom
            })
            .map(|(i, _)| i)
            .collect();

        if self.mode == 0 && !in_box.is_empty() {
            // the first one met: of those taken in at once, the nearest to the press
            let mut first = in_box[0];
            let mut best = f64::MAX;
            for &i in &in_box {
                let c = &clips[i];
                let dt = if self.down_tick < c.start {
                    (c.start - self.down_tick) as f64
                } else if self.down_tick > c.end() {
                    (self.down_tick - c.end()) as f64
                } else {
                    0.0
                };
                let d = dt * pixels_per_tick + 1000.0 * (row_of(c.track) - self.down_row).abs() as f64;
                if d < best {
                    best = d;
                    first = i;
                }
            }
            self.mode = if self.selection_before.contains(&first) { -1 } else { 1 };
        }

        let mut s = self.selection_before.clone();
        for i in in_box {
            if self.mode < 0 {
                s.retain(|&x| x != i);
            } else if !s.contains(&i) {
                s.push(i);
            }
        }
        s
    }

    pub fn cancel(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::Song;

    fn clip() -> Clip {
        Clip { start: 100, length: 400, ..Default::default() }
    }

    #[test]
    fn fade_lengths_are_held_inside_the_clip() {
        let c = clip();
        assert_eq!(fade_drag_length(&c, true, 250), 150);
        assert_eq!(fade_drag_length(&c, false, 250), 250);
        assert_eq!(fade_drag_length(&c, true, 50), 0);
        assert_eq!(fade_drag_length(&c, false, 900), 0);
        let mut c = clip();
        assert!(apply_fade(&mut c, true, 150));
        assert_eq!(c.fade_in, 150);
        assert!(clipops::manual_fade(&c, 0));
        // the second side keeps the first
        apply_fade(&mut c, false, 400);
        assert_eq!(c.fade_out, 250);
        assert!(!apply_fade(&mut c, true, 150)); // no change
    }

    #[test]
    fn fade_tension_reads_the_drag() {
        let raw = fade_tension_value(0.0, 100, 50);
        assert!((clipops::fade_tension_handle(raw) - 50.0 / 174.0).abs() < 1e-6);
        let held = fade_tension_value(0.5, 100, 0);
        assert!((clipops::fade_tension_handle(held) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn fade_texts_follow_fl() {
        // 15.75 s at 120 BPM (960 PPQ): 30240 ticks
        assert_eq!(fade_length_text(30240, 120.0), "0'15.750''");
        // 61.001 s
        assert_eq!(fade_length_text(117122, 120.0), "1'01.001''");
        assert_eq!(fade_length_text(-5, 120.0), "0'00.000''");
        // FL's sign: a positive stored tension shows as a minus
        assert_eq!(tension_text(0.4), "Tension: -40%");
        assert_eq!(tension_text(-0.4), "Tension: 40%");
        assert_eq!(tension_text(0.0), "Tension: 0%");
    }

    #[test]
    fn warp_marker_drags() {
        let c = Clip { start: 0, length: 1000, stretch: 1.0, ..Default::default() };
        let m = vec![WarpPoint { seconds: 0.0, beats: 0.0 }, WarpPoint { seconds: 1.0, beats: 1.0 }, WarpPoint { seconds: 2.0, beats: 2.0 }];
        // to beat 1.5 (tick 1.5 * 96)
        let b = warp_drag_beats(&c, &m, 1, 1.5 * PPQ as f64, false, |t| t as i64);
        assert!((b - 1.5).abs() < 1e-9);
        // clamped by the next marker
        let b = warp_drag_beats(&c, &m, 1, 5.0 * PPQ as f64, false, |t| t as i64);
        assert!((b - (2.0 - MIN_BEAT_GAP)).abs() < 1e-9);
        // snapped
        let b = warp_drag_beats(&c, &m, 1, 1.4 * PPQ as f64, true, |_| PPQ);
        assert!((b - 1.0).abs() < 1e-9);
        // the start marker never moves
        assert_eq!(warp_drag_beats(&c, &m, 0, 500.0, false, |t| t as i64), 0.0);
        // sliding: half a beat earlier / later than it plays now
        let s = warp_slide_seconds(&m, 1, 0.5, 2.0);
        assert!((s - 0.5).abs() < 1e-9);
        let s = warp_slide_seconds(&m, 1, -0.5, 2.0);
        assert!((s - 1.5).abs() < 1e-9);
        let s = warp_slide_seconds(&m, 1, 100.0, 2.0);
        assert!((s - MIN_SECOND_GAP).abs() < 1e-9);
    }

    #[test]
    fn the_knife_line() {
        assert_eq!(knife_drag(10, 20, false, false), KnifeDrag { to_x: 10, to_y: 20, slanted: false, snaps: true });
        assert_eq!(knife_drag(10, 20, true, true), KnifeDrag { to_x: 10, to_y: 20, slanted: true, snaps: false });
    }

    #[test]
    fn knife_cuts_and_clip_gain() {
        struct Fake;
        impl SliceGeometry for Fake {
            fn clip_at(&self, x: i32, y: i32) -> Option<usize> {
                playlist().iter().position(|c| {
                    let (track, start, length) = (c.track, c.start, c.length);
                    y >= 40 + track * 40 && y < 40 + track * 40 + 40 && x >= 100 + (start as f64 * 0.1) as i32 && x < 100 + ((start + length) as f64 * 0.1) as i32
                })
            }
            fn x_to_tick(&self, x: i32) -> f64 {
                (x - 100) as f64 / 0.1
            }
            fn track_to_y(&self, track: i32) -> i32 {
                40 + track * 40
            }
            fn height_of(&self, _track: i32) -> i32 {
                40
            }
            fn y_to_track(&self, y: i32) -> i32 {
                ((y - 40) / 40).clamp(0, 1)
            }
            fn snap(&self, tick: f64, on: bool) -> i64 {
                if on { (tick / 96.0).floor() as i64 * 96 } else { tick as i64 }
            }
            fn grid_ticks(&self) -> i64 {
                96
            }
        }
        fn playlist() -> Vec<Clip> {
            vec![
                Clip { track: 0, start: 0, length: 960, ..Default::default() },
                Clip { track: 1, start: 960, length: 960, ..Default::default() },
            ]
        }
        // a click cuts the clip under it
        let cuts = knife_cuts(&playlist(), &Fake, (110, 50), (110, 50), true, false);
        assert_eq!(cuts, vec![(0, 96)]);
        // a plain drag cuts every clip on the crossed tracks at the pointer's x
        let cuts = knife_cuts(&playlist(), &Fake, (110, 50), (150, 90), true, false);
        assert_eq!(cuts.len(), 1); // only the clip under the cut tick
        assert!(cuts.iter().all(|&(_, tick)| tick == 480));
        // a slanted line cuts where it crosses each row's middle
        let cuts = knife_cuts(&playlist(), &Fake, (110, 50), (210, 90), false, true);
        assert_eq!(cuts.len(), 2);
        // applying appends the right pieces
        let mut song = Song::default();
        song.playlist.assign(playlist());
        assert_eq!(apply_knife(&mut song, &[(0, 480)]), 1);
        assert_eq!(song.playlist.size(), 3);
        assert_eq!(song.playlist[0].length, 480);
        assert_eq!(song.playlist[2].start, 480);
        assert_eq!(song.playlist[2].length, 480);
        // the gain drag: monotone, clamped by the core's range
        assert_eq!(clip_gain(0.0, 100, 100), clipops::clip_gain_from_db(0.0));
        assert!(clip_gain(0.0, 100, 50) > clip_gain(0.0, 100, 100));
        assert_eq!(clip_gain(30.0, 0, 1000), clipops::clip_gain_from_db(-20.0));
    }

    #[test]
    fn clip_gain_drag_follows_every_selected_audio_clip() {
        use lynx_core::song::clip::ClipKind;
        let mut clips = vec![
            Clip { kind: ClipKind::Audio, gain: 1.0, ..Default::default() },
            Clip { kind: ClipKind::Audio, gain: clipops::clip_gain_from_db(-6.0), ..Default::default() },
            Clip { kind: ClipKind::Pattern, gain: 1.0, ..Default::default() },
            Clip { kind: ClipKind::Audio, gain: 1.0, ..Default::default() },
        ];
        // pressed on a selected clip: the selection's audio clips follow (the pattern clip does not)
        let d = ClipGainDrag::start(&clips, 0, &[0, 1, 2], true, 100);
        assert_eq!(d.indices, vec![0, 1]);
        let gains = d.apply(&mut clips, 50); // 50 px up = +2.5 dB each
        assert_eq!(gains.len(), 2);
        assert!((clipops::clip_gain_to_db(clips[0].gain) - 2.5).abs() < 1e-5);
        assert!((clipops::clip_gain_to_db(clips[1].gain) - (-3.5)).abs() < 1e-5);
        assert_eq!(clips[2].gain, 1.0);
        assert_eq!(clips[3].gain, 1.0); // not selected, untouched
        // from the press each time, not cumulative
        let gains = d.gains_at(100);
        assert_eq!(gains[0].1, 1.0);
        // pressed on an unselected clip: only it follows, however selected the others are
        let d = ClipGainDrag::start(&clips, 3, &[0, 1], false, 100);
        assert_eq!(d.indices, vec![3]);
        // a pattern clip pressed: nothing to drag
        let d = ClipGainDrag::start(&clips, 2, &[], false, 100);
        assert!(d.indices.is_empty());
        assert_eq!(d.hint(&clips[2]).0, "Clip gain: drag up / down (0 clip(s))");
        // the hint text, and the floor
        assert_eq!(clip_gain_text(1.0), "0.0 dB");
        assert_eq!(clip_gain_text(0.0), "-INF dB");
        assert_eq!(d.hint(&clips[0]).1, "Gain: 2.5 dB");
    }

    #[test]
    fn paint_places_copies_on_the_grid() {
        let template = Clip { start: 0, length: 100, ..Default::default() };
        let mut d = PaintDrag::start(template.clone(), true, 100);
        assert_eq!(d.next_tick, 100); // one stride after the pressed clip
        let placed = d.update(350.0, 2, true, 100, |_| false, &[]);
        assert_eq!(placed.iter().map(|c| c.start).collect::<Vec<_>>(), vec![100, 200, 300]);
        assert!(placed.iter().all(|c| c.track == 2 && c.length == 100));
        assert_eq!(d.next_tick, 400); // the pointer has not passed the next one

        // no snap: end to end
        let mut d = PaintDrag::start(Clip { start: 0, length: 100, ..Default::default() }, false, 100);
        assert_eq!(d.update(250.0, 0, false, 100, |_| false, &[]).len(), 2);
    }

    #[test]
    fn paint_skips_child_lanes_and_stacking() {
        let template = Clip { start: 0, length: 100, pattern: 7, ..Default::default() };
        // a child row takes no copy, but the next tick still advances
        let mut d = PaintDrag::start(template.clone(), true, 100);
        assert!(d.update(150.0, 3, true, 100, |t| t == 3, &[]).is_empty());
        assert_eq!(d.next_tick, 200);

        // the same source under it: no copy
        let under = vec![Clip { track: 0, start: 100, length: 100, pattern: 7, ..Default::default() }];
        let mut d = PaintDrag::start(template.clone(), true, 100);
        assert!(d.update(150.0, 0, true, 100, |_| false, &under).is_empty());
        // another pattern there: the copy goes
        let other = vec![Clip { track: 0, start: 100, length: 100, pattern: 8, ..Default::default() }];
        let mut d = PaintDrag::start(template, true, 100);
        assert_eq!(d.update(150.0, 0, true, 100, |_| false, &other).len(), 1);
    }

    #[test]
    fn paint_stops_at_the_guard() {
        let mut d = PaintDrag::start(Clip { start: 0, length: 10, ..Default::default() }, true, 10);
        let placed = d.update(1.0e9, 0, true, 10, |_| false, &[]);
        assert_eq!(placed.len(), PAINT_GUARD);
        assert_eq!(d.next_tick, 10 + PAINT_GUARD as i64 * 10);
    }

    #[test]
    fn erase_becomes_the_knife_only_when_held_still() {
        // a press on a clip erases it and never turns the sweep into the knife
        let (mut d, first) = EraseDrag::start(Some(3), false);
        assert_eq!(first, Some(3));
        assert!(d.erased_something);
        assert_eq!(d.update(true, 400, 10, Some(4)), EraseUpdate { erase: Some(4), knife: false });

        // an empty press held 350 ms with the mouse still: the knife
        let (mut d, first) = EraseDrag::start(None, true);
        assert_eq!(first, None);
        assert!(!d.erased_something);
        assert_eq!(d.update(true, ERASE_HOLD_MS, 1, None), EraseUpdate { erase: None, knife: true });

        // moved more than the slop first: the hold expires, the clip crossed is still erased
        let (mut d, _) = EraseDrag::start(None, true);
        assert_eq!(d.update(true, 100, ERASE_HOLD_SLOP + 1, Some(2)), EraseUpdate { erase: Some(2), knife: false });
        assert!(d.hold_expired);
        assert!(!d.update(true, 400, 1, None).knife); // too late

        // not the right button: no knife
        let (mut d, _) = EraseDrag::start(None, true);
        assert!(!d.update(false, 400, 0, None).knife);

        d.cancel();
        assert_eq!(d, EraseDrag::default());
    }

    #[test]
    fn the_mute_sweep_touches_each_clip_once() {
        let mut d = MuteDrag::default();
        assert_eq!(d.start(Some(0), false), Some((0, true))); // unmuted first: mute the sweep
        assert_eq!(d.update(Some(1), true), Some((1, true)));
        assert_eq!(d.update(Some(1), true), None); // already touched
        assert_eq!(d.update(Some(2), false), Some((2, true)));
        assert_eq!(d.touched, vec![0, 1, 2]);

        // started on empty space: the sweep mutes, the first clip crossed keeps that
        let mut e = MuteDrag::default();
        assert_eq!(e.start(None, false), None);
        assert_eq!(e.update(Some(0), false), Some((0, true)));

        // first clip muted: the sweep unmutes
        let mut u = MuteDrag::default();
        assert_eq!(u.start(Some(0), true), Some((0, false)));
        assert_eq!(u.update(Some(1), false), Some((1, false)));

        u.cancel();
        assert!(u.touched.is_empty() && !u.sweep.decided);
    }

    fn box_clips() -> Vec<Clip> {
        vec![
            Clip { track: 0, start: 0, length: 200, ..Default::default() },
            Clip { track: 0, start: 150, length: 250, ..Default::default() },
            Clip { track: 1, start: 100, length: 100, ..Default::default() },
        ]
    }

    #[test]
    fn the_selection_box_adds_or_takes_out_by_the_first_clip() {
        let clips = box_clips();
        let row = |t: i32| t;

        // nothing selected: the first clip met is added: the box adds every clip in it
        let mut b = BoxSelect::start(100, 0, vec![]);
        assert_eq!(b.update(300.0, 0, 0, &clips, row, 1.0, 10, false), vec![0, 1]);
        assert_eq!(b.mode, 1);

        // the first clip met was selected: the box takes out
        let mut b = BoxSelect::start(100, 0, vec![0]);
        assert_eq!(b.update(300.0, 0, 0, &clips, row, 1.0, 10, false), vec![]);
        assert_eq!(b.mode, -1);
        // the mode stays for the rest of the drag
        b.update(300.0, 0, 0, &clips, row, 1.0, 10, false);
        assert_eq!(b.mode, -1);

        // the rows limit the box
        let mut b = BoxSelect::start(0, 0, vec![]);
        assert_eq!(b.update(300.0, 1, 1, &clips, row, 1.0, 10, false), vec![2]);

        // a clip that only touches the box's edge is out (start < t1, end > t0)
        let mut b = BoxSelect::start(0, 0, vec![]);
        assert_eq!(b.update(150.0, 0, 0, &clips, row, 1.0, 10, false), vec![0]);

        // under 3 px with no box yet: nothing changes
        let mut b = BoxSelect::start(100, 0, vec![2]);
        assert_eq!(b.update(300.0, 0, 0, &clips, row, 1.0, 2, true), vec![2]);

        b.cancel();
        assert_eq!(b.mode, 0);
        assert!(b.selection_before.is_empty());
    }

    #[test]
    fn time_selection_drags_clamp_at_zero() {
        assert_eq!(loop_drag(500, 100.0, false, 96), (100, 500));
        assert_eq!(loop_drag(500, 100.0, true, 96), (96, 500)); // snapped down
        assert_eq!(loop_drag(500, -100.0, false, 96), (0, 500));

        // Shift+drag moves the selection, length kept
        assert_eq!(time_shift_drag(100, 300, 200, 500.0, false, 96), Range { from: 400, to: 600 });
        assert_eq!(time_shift_drag(100, 300, 200, -1000.0, false, 96), Range { from: 0, to: 200 });
        // Shift+Ctrl+drag moves the clips by the same delta, never before 0
        assert_eq!(time_move_delta(100, 200, 500.0, false, 96), 300);
        assert_eq!(time_move_delta(100, 200, 50.0, false, 96), -100);
        assert_eq!(time_move_delta(0, 200, 50.0, false, 96), 0); // never before the song's start
    }

    #[test]
    fn ruler_release_decisions() {
        // the LYNX extra's edge press, released in place
        assert_eq!(range_release(false, true, 2, false, false, true, false, false, false, false), RangeRelease::Seek);
        assert_eq!(range_release(true, false, 2, false, false, true, false, false, false, false), RangeRelease::None);
        // a plain click clears the time selection and the clips (Shift keeps them)
        assert_eq!(range_release(true, false, 2, false, false, false, false, false, false, false), RangeRelease::Clear { deselect_clips: true });
        assert_eq!(range_release(true, false, 2, false, true, false, false, false, false, false), RangeRelease::Clear { deselect_clips: false });
        // a right click in place opens the menu; a double click goes to the loop start
        assert_eq!(range_release(true, false, 2, true, false, false, true, false, false, true), RangeRelease::Menu);
        assert_eq!(range_release(true, false, 2, true, false, false, true, false, false, false), RangeRelease::None);
        assert_eq!(range_release(true, false, 10, false, false, false, false, true, true, false), RangeRelease::JumpToLoopStart);
        assert_eq!(range_release(true, false, 10, false, false, false, false, true, false, false), RangeRelease::None);
    }

    #[test]
    fn resize_trim_slip_and_move() {
        let c = Clip { start: 100, length: 400, track: 3, ..Default::default() };
        // snapped to a 96 grid at the press's half step
        assert_eq!(snap_tick(140.0, 96, true), 96);
        assert_eq!(snap_tick(140.0, 96, false), 140);
        assert_eq!(resize_length(&c, 340.0, 96, true), 284); // 340 snaps to 384
        assert_eq!(resize_length(&c, 110.0, 96, true), 96); // the minimum is one grid step
        assert_eq!(resize_length(&c, 110.0, 96, false), 10);
        let originals = vec![c.clone(), Clip { start: 600, length: 200, ..Default::default() }];
        assert_eq!(resize_lengths(&originals, 0, 500.0, 96, false), vec![400, 200]);
        // trimming the left edge keeps the content: start moves, length shrinks
        assert_eq!(trim_left_start(&c, 200.0, 96, false), 200);
        assert_eq!(trim_left_start(&c, 50.0, 96, false), 100); // no content before the offset
        // slip and move
        assert_eq!(slip_delta(100.0, 250.0, 96, true), 192);
        assert_eq!(slip_delta(100.0, 250.0, 96, false), 150);
        assert_eq!(move_delta(&originals, 0, -50, 900), (-100, 496));
        assert_eq!(move_delta(&originals, 1, 900, -5), (300, 0));
    }

    // ---- take-lane swipe (round 177c): C++ spec in PlaylistComponent.cpp mouseDown/mouseMove/
    // mouseUp/paint + Comping.h; behaviour from tests/Comp177Tests.inc (comp177_three_ways_to_swipe,
    // comp177_groups_and_loop_takes) and comp::swipeSelection's guards in Comping.cpp. ----

    /// The Comp177 fixture's row shape: comp track 0, lanes 1..=3, then an ungrouped track 4.
    fn comp_tracks() -> Vec<PlaylistTrack> {
        let mut t = PlaylistTrack { comp_track: true, ..Default::default() };
        let _ = &mut t;
        vec![
            PlaylistTrack { comp_track: true, ..Default::default() },
            PlaylistTrack { grouped: true, ..Default::default() },
            PlaylistTrack { grouped: true, ..Default::default() },
            PlaylistTrack { grouped: true, ..Default::default() },
            PlaylistTrack::default(),
        ]
    }

    #[test]
    fn swipe_styles_follow_comp177_three_ways() {
        // CHECK (comp::swipeStyle == comp::SwipeStyle::both)
        assert_eq!(SWIPE_STYLE, SwipeStyle::Both);
        // a plain drag (pencil) and a Draw-mode drag (brush) both swipe under `both`
        assert!(drag_swipes(SwipeStyle::Both, false) && drag_swipes(SwipeStyle::Both, true));
        // Live's own way would leave the pencil alone, but the brush (Draw mode) swipes
        assert!(!drag_swipes(SwipeStyle::LiveSelectEnter, false) && drag_swipes(SwipeStyle::LiveSelectEnter, true));
        // quickSwipe drags always swipe; only the time-selection route is off
        assert!(drag_swipes(SwipeStyle::QuickSwipe, false) && drag_swipes(SwipeStyle::QuickSwipe, true));
        // CHECK (comp::selectionSwipes (comp::swipeStyle) && ! comp::selectionSwipes (comp::SwipeStyle::quickSwipe))
        assert!(selection_swipes(SwipeStyle::Both) && !selection_swipes(SwipeStyle::QuickSwipe));
        assert!(selection_swipes(SwipeStyle::LiveSelectEnter));
        // the drag hint, verbatim from postDragHint (two spaces before [Alt])
        assert_eq!(SwipeEdit::default().hint(), "Swiping this range to the comp  [Alt] no snap");
    }

    #[test]
    fn comp_groups_follow_comp177_groups() {
        let tracks = comp_tracks();
        // CHECK (g.valid() && g.comp == 0 && g.first == 1 && g.last == 3 && g.lanes() == 3) for a lane
        let g = comp_group_of(&tracks, 2);
        assert_eq!(g, CompGroup { comp: 0, first: 1, last: 3 });
        assert!(g.valid() && g.lanes() == 3);
        // CHECK (groupOf (song, 0).comp == 0 && groupOf (song, 0).isLane (3) && ! groupOf (song, 0).isLane (0))
        let g0 = comp_group_of(&tracks, 0);
        assert_eq!(g0.comp, 0);
        assert!(g0.is_lane(3) && !g0.is_lane(0));
        // CHECK (! comp::groupOf (song, 4).valid() && ! comp::groupOf (song, -1).valid())
        assert!(!comp_group_of(&tracks, 4).valid() && !comp_group_of(&tracks, -1).valid());
        assert!(!comp_group_of(&tracks, 99).valid());
        // the C++ no-group value is Group{} = {-1, -1, -1}, not {0, 0, 0}
        assert_eq!(comp_group_of(&tracks, 4), CompGroup::default());
        assert_eq!(CompGroup::default(), CompGroup { comp: -1, first: -1, last: -1 });
        assert_eq!(CompGroup::default().lanes(), 0);
        // a header that is itself grouped: the walk reports no group (Comping.cpp groupOf)
        let mut grouped_header = comp_tracks();
        grouped_header[0].grouped = true;
        assert_eq!(comp_group_of(&grouped_header, 1), CompGroup::default());
        assert_eq!(comp_group_of(&grouped_header, 0), CompGroup::default());
        // CHECK (comp::isComp (song, 0)); a lane is not a comp
        assert!(is_comp(&tracks, 0));
        assert!(!is_comp(&tracks, 1) && !is_comp(&tracks, 4));
        // the same rows as an ordinary group: no comp mark, no comp lane (Comp177 `plain`)
        let mut plain = comp_tracks();
        plain[0].comp_track = false;
        assert!(!is_comp(&plain, 0) && !is_comp_lane(&plain, 1));
        assert!(is_comp_lane(&tracks, 1) && is_comp_lane(&tracks, 3));
        assert!(!is_comp_lane(&tracks, 0) && !is_comp_lane(&tracks, 4));
    }

    #[test]
    fn swipe_press_requires_every_177c_condition() {
        // mouseDown: hit, neither edge, no Ctrl, this tool swipes, audio clip on a comp lane,
        // below the title (the title moves, the edges resize)
        let base = SwipePress { hit: true, draw_tool: false, audio: true, comp_lane: true, below_title: true, ..Default::default() };
        assert!(swipe_press_starts(&base, SWIPE_STYLE));
        for flip in [
            SwipePress { hit: false, ..base },
            SwipePress { right_edge: true, ..base },
            SwipePress { left_edge: true, ..base },
            SwipePress { ctrl: true, ..base },
            SwipePress { audio: false, ..base },
            SwipePress { comp_lane: false, ..base },
            SwipePress { below_title: false, ..base },
        ] {
            assert!(!swipe_press_starts(&flip, SWIPE_STYLE), "{flip:?}");
        }
        // style x tool: LiveSelectEnter leaves the pencil to a move; the brush still swipes
        assert!(!swipe_press_starts(&base, SwipeStyle::LiveSelectEnter));
        assert!(swipe_press_starts(&SwipePress { draw_tool: true, ..base }, SwipeStyle::LiveSelectEnter));
        assert!(swipe_press_starts(&base, SwipeStyle::QuickSwipe));
    }

    #[test]
    fn swipe_tick_adds_a_half_grid_only_when_snapping() {
        let snap = |t: f64, on: bool| snap_down(t, 96, on);
        // snap(xToTick + grid/2, snapOn): halfway into a cell lands in the next one
        assert_eq!(swipe_tick(47.0, true, 96, snap), 0);
        assert_eq!(swipe_tick(48.0, true, 96, snap), 96);
        assert_eq!(swipe_tick(140.0, true, 96, snap), 96); // 140 + 48 = 188 -> 96
        assert_eq!(swipe_tick(150.0, true, 96, snap), 192); // 150 + 48 = 198 -> 192
        // snap off (Alt): no half step, the tick itself (truncated by snap, as in the component)
        assert_eq!(swipe_tick(150.9, false, 96, snap), 150);
        assert_eq!(swipe_tick(47.0, false, 96, snap), 47);
    }

    #[test]
    fn swipe_drag_normalizes_paints_and_releases_like_177c() {
        let snap = |t: f64, on: bool| snap_down(t, 96, on);
        let mut e = SwipeEdit::start(1, 1200);
        // no move yet: nothing painted, nothing to release (swipeEnd == swipeAnchor)
        assert_eq!(e.range(), None);
        assert_eq!(e.painted(|t| t as f32 * 0.1), None);
        // forward drag: normalize (min, max), paint from tickToX(min) to tickToX(max)
        e.update(1500.9, false, 96, snap);
        assert_eq!(e.end, 1500);
        assert_eq!(e.range(), Some((1200, 1500)));
        assert_eq!(e.painted(|t| t as f32 * 0.1), Some((120.0, 150.0)));
        // release: comp::swipe(song, lane, from, to); the lane is always cleared (swipeLane = -1)
        assert_eq!(e.up(), Some(SwipeOutcome { lane: 1, from: 1200, to: 1500 }));
        assert_eq!(e, SwipeEdit::default());
        assert_eq!(e.lane, -1);
        assert_eq!(e.up(), None);
        // a backwards drag normalizes the same way
        let mut e = SwipeEdit::start(2, 1500);
        e.update(1200.0, false, 96, snap);
        assert_eq!(e.up(), Some(SwipeOutcome { lane: 2, from: 1200, to: 1500 }));
        // moving back onto the anchor: to == from, nothing swipes, lane still cleared
        let mut e = SwipeEdit::start(1, 1200);
        e.update(1400.0, false, 96, snap);
        e.update(1200.0, false, 96, snap);
        assert_eq!(e.up(), None);
        assert_eq!(e.lane, -1);
        // snapped move: the half-grid step applies; Alt (snap off) is unsnapped
        let mut e = SwipeEdit::start(1, 0);
        e.update(150.0, true, 96, snap);
        assert_eq!(e.end, 192);
        e.update(140.9, false, 96, snap);
        assert_eq!(e.end, 140);
        // the end is held at 0 (jmax (0, snap(...)) in mouseMove)
        let mut e = SwipeEdit::start(1, 100);
        e.update(-50.0, false, 96, snap);
        assert_eq!(e.end, 0);
        assert_eq!(e.range(), Some((0, 100)));
        // an inactive edit ignores moves and releases nothing
        let mut e = SwipeEdit::default();
        e.update(500.0, false, 96, snap);
        assert_eq!(e.range(), None);
        assert_eq!(e.up(), None);
    }

    #[test]
    fn swipe_selection_target_matches_comp177_guards() {
        let tracks = comp_tracks();
        // the same edit as a swipe of the range (Comp177 bySelection vs bySwipe: loop 1200..1500, g.first)
        assert_eq!(
            swipe_selection_target(&tracks, 1, 1200, 1500, SwipeStyle::Both),
            Some(SwipeOutcome { lane: 1, from: 1200, to: 1500 })
        );
        // CHECK (! comp::swipeSelection (none, g.first)): no time selection
        assert_eq!(swipe_selection_target(&tracks, 1, 0, 0, SwipeStyle::Both), None);
        assert_eq!(swipe_selection_target(&tracks, 1, 1500, 1500, SwipeStyle::Both), None);
        assert_eq!(swipe_selection_target(&tracks, 1, 1500, 1200, SwipeStyle::Both), None);
        // hasSelection: loopEnd > loopStart && loopStart >= 0
        assert!(!has_time_selection(-5, 10) && has_time_selection(0, 1));
        // CHECK (! comp::swipeSelection (onComp, c)): the comp track itself is not a lane
        assert_eq!(swipe_selection_target(&tracks, 0, 1200, 1500, SwipeStyle::Both), None);
        // an ordinary group (no comp mark): nothing happens (Comp177 `plain`)
        let mut plain = comp_tracks();
        plain[0].comp_track = false;
        assert_eq!(swipe_selection_target(&plain, 1, 1200, 1500, SwipeStyle::Both), None);
        // no such lane, and quickSwipe never takes the selection route
        assert_eq!(swipe_selection_target(&tracks, 7, 1200, 1500, SwipeStyle::Both), None);
        assert_eq!(swipe_selection_target(&tracks, 1, 1200, 1500, SwipeStyle::QuickSwipe), None);
        assert!(swipe_selection_target(&tracks, 1, 1200, 1500, SwipeStyle::LiveSelectEnter).is_some());
    }
}

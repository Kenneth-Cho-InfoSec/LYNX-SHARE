//! Port of the non-drawing decisions of `src/ui/PlaylistComponent.cpp`: the view (pixels per tick, scroll), the clip
//! selection, the time selection and zoom. The track / clip geometry comes from `lynx-platform`'s `playlist_view`.

use lynx_core::song::ClipKind;
use lynx_core::song::Song;
use lynx_platform::playlist_view::{self, PlaylistView};
use lynx_platform::ruler_gestures::{self, EditTool, Press};

pub const MAX_PIXELS_PER_TICK: f64 = 8.0;

#[derive(Clone, Debug, PartialEq)]
pub struct PlaylistState {
    pub view: PlaylistView,
    /// The selected clip indices (sorted, unique).
    pub selection: Vec<i32>,
    /// The time selection in ticks (from <= to; equal = none).
    pub time_from: i64,
    pub time_to: i64,
    pub drag: DragState,
    pub ruler: RulerDrag,
    /// The Simple layout's region-loop handle drag.
    pub region_drag: crate::region_loop::RegionDrag,
}

impl Default for PlaylistState {
    fn default() -> Self {
        Self {
            view: PlaylistView {
                header_width: 100,
                tracks_top: 40,
                header_height: 30,
                grid: lynx_platform::window_places::Rect::new(100, 40, 800, 400),
                scroll_y: 0,
                scroll_ticks: 0.0,
                pixels_per_tick: 96.0 / (4.0 * lynx_core::song::meter::PPQ as f64),
                layout: Default::default(),
                row_blocks: Vec::new(),
                track_count: 0,
                projection: Default::default(),
            },
            selection: Vec::new(),
            time_from: 0,
            time_to: 0,
            drag: DragState::default(),
            ruler: RulerDrag::default(),
            region_drag: crate::region_loop::RegionDrag::default(),
        }
    }
}

impl PlaylistState {
    pub fn is_selected(&self, index: i32) -> bool {
        self.selection.binary_search(&index).is_ok()
    }

    /// Sorts, dedups; returns whether the selection changed.
    pub fn set_selection(&mut self, mut indices: Vec<i32>) -> bool {
        indices.sort_unstable();
        indices.dedup();
        let changed = indices != self.selection;
        self.selection = indices;
        changed
    }

    /// The clips of `patterns` (in any order), selected; returns how many.
    pub fn select_pattern_clips(&mut self, song: &Song, patterns: &[i32]) -> usize {
        let found: Vec<i32> = (0..song.playlist.size() as i32)
            .filter(|&i| {
                let c = &song.playlist[i as usize];
                c.kind == ClipKind::Pattern && patterns.contains(&c.pattern)
            })
            .collect();
        let n = found.len();
        self.set_selection(found);
        n
    }

    pub fn scroll_ticks_by(&mut self, ticks: f64) {
        self.view.scroll_ticks_by(ticks);
    }

    /// `first_bar` / `first_track` and a pixels-per-bar view (the C++ `setViewForSnapshot`).
    pub fn set_view(&mut self, song: &Song, pixels_per_bar: f64, first_bar: i32, first_track: i32, row_height: i32) {
        let bar = song.bar_ticks() as f64;
        self.view.pixels_per_tick = pixels_per_bar / bar;
        self.view.scroll_ticks = first_bar as f64 * bar;
        self.view.scroll_y = first_track.max(0) * row_height;
    }

    /// Zooms to a tick range, at most the whole range and no wider than the grid.
    pub fn zoom_to_ticks(&mut self, from: f64, to: f64) {
        if to - from >= 1.0 {
            self.view.pixels_per_tick = (self.view.grid.w as f64 / (to - from)).clamp(4.0 / (4.0 * lynx_core::song::meter::PPQ as f64), MAX_PIXELS_PER_TICK);
            self.view.scroll_ticks = from.max(0.0);
        }
    }

    /// FL's "Zoom all": the whole song.
    pub fn zoom_all(&mut self, song: &Song) {
        self.zoom_to_ticks(0.0, song.song_length() as f64);
    }

    /// The loop when there is one and nothing is selected, else the selection's extent, else the whole song.
    pub fn zoom_to_selection(&mut self, song: &Song) {
        if song.has_loop() && self.selection.is_empty() {
            self.zoom_to_ticks(song.loop_start as f64, song.loop_end as f64);
            return;
        }
        if !self.selection.is_empty() {
            let mut from = i64::MAX;
            let mut to = i64::MIN;
            for &i in &self.selection {
                if let Some(c) = song.playlist.get(i as usize) {
                    from = from.min(c.start);
                    to = to.max(c.end());
                }
            }
            if to > from {
                self.zoom_to_ticks(from as f64, to as f64);
                return;
            }
        }
        self.zoom_to_ticks(0.0, song.song_length() as f64);
    }

    pub fn set_time_selection(&mut self, from: i64, to: i64) {
        self.time_from = from.min(to).max(0);
        self.time_to = from.max(to).max(0);
    }

    pub fn has_time_selection(&self) -> bool {
        self.time_to > self.time_from
    }

    pub fn track_at(&self, y: i32) -> i32 {
        self.view.y_to_track(y)
    }

    pub fn track_y(&self, track: i32) -> i32 {
        self.view.track_to_y(track)
    }

    pub fn clip_at(&self, song: &Song, x: i32, y: i32, allow_left: bool) -> Option<(usize, bool, bool)> {
        playlist_view::clip_at(&self.view, song, x, y, allow_left)
    }

    /// The clip under a point when it is in the selection, else the selection's first clip.
    pub fn primary_selected(&self) -> Option<i32> {
        self.selection.first().copied()
    }

    // --- the clip drag state machine ------------------------------------------------------------------------------

    /// A press on the grid with a tool and modifiers.
    pub fn press(&mut self, song: &Song, at: (i32, i32), tool: EditTool, mods: Mods, snap: bool) -> DragMode {
        self.drag.begin(song, &self.view, at, tool, mods, snap, &self.selection)
    }

    /// The drag under the mouse; edits go into the song as they are dragged (one undo step per drag, as FL).
    pub fn drag_to(&mut self, song: &mut Song, at: (i32, i32)) -> DragResult {
        let r = self.drag.update(song, &self.view, at);
        if let DragResult::Selection(rows) = &r {
            let mut rows = rows.clone();
            rows.sort_unstable();
            rows.dedup();
            self.selection = rows;
        }
        r
    }

    /// The mouse release: the last update, then the drag ends.
    pub fn release(&mut self, song: &mut Song, at: (i32, i32)) -> DragResult {
        let r = self.drag.release(song, &self.view, at);
        if let DragResult::Selection(rows) = &r {
            let mut rows = rows.clone();
            rows.sort_unstable();
            rows.dedup();
            self.selection = rows;
        }
        r
    }
}

/// What a drag on the ruler is doing to the time selection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RulerMode {
    #[default]
    None,
    Select,
    AdjustStart,
    AdjustEnd,
    Move,
}

/// The ruler's time selection drag: the anchor and the range it started from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RulerDrag {
    pub mode: RulerMode,
    pub anchor: i64,
    pub from: i64,
    pub to: i64,
}

impl RulerDrag {
    /// Starts a drag from the ruler's press rule; returns the action.
    pub fn press(&mut self, p: &Press, tick: i64, selection: (i64, i64)) -> ruler_gestures::Action {
        let action = ruler_gestures::press(p);
        self.anchor = tick;
        self.from = selection.0;
        self.to = selection.1;
        self.mode = match action {
            ruler_gestures::Action::Select => RulerMode::Select,
            ruler_gestures::Action::Adjust => {
                // the anchor is the edge that stays; the other one moves
                if ruler_gestures::adjust_anchor(self.from, self.to, tick) == self.from { RulerMode::AdjustEnd } else { RulerMode::AdjustStart }
            }
            ruler_gestures::Action::MoveSelection | ruler_gestures::Action::MoveWithClips => RulerMode::Move,
            _ => RulerMode::None,
        };
        action
    }

    /// The selection while the mouse is at `tick`.
    pub fn drag(&mut self, tick: i64) -> Option<(i64, i64)> {
        let out = match self.mode {
            RulerMode::None => return None,
            RulerMode::Select => (self.anchor.min(tick).max(0), self.anchor.max(tick).max(0)),
            RulerMode::AdjustStart => (tick.clamp(0, self.to).min(self.to), self.to),
            RulerMode::AdjustEnd => (self.from, tick.max(self.from)),
            RulerMode::Move => {
                let r = ruler_gestures::moved(self.from, self.to, tick - self.anchor);
                (r.from, r.to)
            }
        };
        (self.from, self.to) = out;
        self.anchor = tick;
        Some(out)
    }

    pub fn release(&mut self) -> Option<(i64, i64)> {
        let r = if self.mode == RulerMode::None { None } else { Some((self.from, self.to)) };
        self.mode = RulerMode::None;
        r
    }
}

impl PlaylistState {
    /// A press on the ruler: the time selection follows the ruler's gesture rule.
    pub fn ruler_press(&mut self, p: &Press, tick: i64) -> ruler_gestures::Action {
        let action = self.ruler.press(p, tick, (self.time_from, self.time_to));
        match action {
            ruler_gestures::Action::Select => self.set_time_selection(tick, tick),
            ruler_gestures::Action::Adjust | ruler_gestures::Action::MoveSelection | ruler_gestures::Action::MoveWithClips => {}
            _ => {}
        }
        action
    }

    /// The drag on the ruler; returns the new time selection.
    pub fn ruler_drag(&mut self, tick: i64) -> Option<(i64, i64)> {
        let r = self.ruler.drag(tick)?;
        self.set_time_selection(r.0, r.1);
        Some(r)
    }

    pub fn ruler_release(&mut self) -> Option<(i64, i64)> {
        self.ruler.release()
    }

    // --- the region-loop handle drag ------------------------------------------------------------------------------

    /// Presses `clip`'s loop handle (the selection clears, as in the C++).
    pub fn region_press(&mut self, song: &Song, clip: i32) -> bool {
        let pressed = self.region_drag.press(song, clip);
        if pressed {
            self.selection.clear();
        }
        pressed
    }

    /// Drags the handle to `tick`, snapped to the grid step when `snap` (Alt turns snap off in the C++).
    pub fn region_drag_to(&mut self, song: &mut Song, tick: i64, snap: bool) -> i64 {
        let tick = if snap {
            let step = lynx_core::song::meter::TICKS_PER_STEP as i64;
            (tick + step / 2) / step * step
        } else {
            tick
        };
        self.region_drag.drag_to(song, tick)
    }

    pub fn region_release(&mut self) {
        self.region_drag.release();
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DragMode {
    #[default]
    None,
    Move,
    Resize,
    TrimLeft,
    Slip,
    Stretch,
    Select,
    Lasso,
    ZoomRange,
    FadeIn,
    FadeOut,
    Crossfade,
    Duplicate,
    Clone,
    Paint,
    Knife,
    Erase,
    Mute,
}

#[derive(Clone, Debug, PartialEq)]
pub enum DragResult {
    None,
    /// The clips the drag changed.
    Edit(Vec<i32>),
    /// The clips a band / lasso selects.
    Selection(Vec<i32>),
    /// A zoom range in ticks.
    Zoom(i64, i64),
    /// The clips a paint gesture added.
    Painted(Vec<i32>),
    /// The clips a duplicate / clone gesture made.
    Copied(Vec<i32>),
}

/// The clip drag: the press, its mode and the clips as they were at the press.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DragState {
    pub mode: DragMode,
    pub clip: Option<usize>,
    pub down: (i32, i32),
    pub down_tick: i64,
    pub down_track: i32,
    pub snap: bool,
    pub originals: Vec<(usize, lynx_core::song::Clip)>,
    pub moved: bool,
    /// A duplicate / clone's new clips (made at the release).
    pub copies: Vec<usize>,
    pub painted: Vec<usize>,
    pub delta_tick: i64,
    pub delta_track: i32,
}

impl DragState {
    fn tick_of(view: &PlaylistView, x: i32) -> i64 {
        view.x_to_tick(x).round() as i64
    }

    fn track_of(view: &PlaylistView, y: i32) -> i32 {
        view.y_to_track(y).max(0)
    }

    fn snapped(tick: i64, snap: bool) -> i64 {
        if snap {
            let step = lynx_core::song::meter::TICKS_PER_STEP as i64;
            ((tick + step / 2) / step) * step
        } else {
            tick
        }
    }

    pub fn begin(
        &mut self,
        song: &Song,
        view: &PlaylistView,
        at: (i32, i32),
        tool: EditTool,
        mods: Mods,
        snap: bool,
        selection: &[i32],
    ) -> DragMode {
        *self = DragState { down: at, down_tick: Self::tick_of(view, at.0), down_track: Self::track_of(view, at.1), snap, ..Default::default() };
        let hit = playlist_view::clip_at(view, song, at.0, at.1, true);
        self.clip = hit.map(|h| h.0);
        use EditTool as T;
        if let Some((index, _, _)) = hit {
            let c = &song.playlist[index];
            let zone = playlist_view::zone_at(
                at.0 as f64,
                view.tick_to_x(c.start as f64),
                view.tick_to_x(c.end() as f64),
                playlist_view::EdgeRules::default(),
            );
            self.mode = match tool {
                T::Eraser => DragMode::Erase,
                T::Mute => DragMode::Mute,
                T::Knife => DragMode::Knife,
                T::Zoom => DragMode::ZoomRange,
                T::Lasso => DragMode::Lasso,
                T::Slip => DragMode::Slip,
                _ if mods.shift && mods.ctrl && zone == playlist_view::Zone::RightEdge => DragMode::Stretch,
                _ if mods.alt => DragMode::Duplicate,
                _ if mods.ctrl => DragMode::Clone,
                _ if mods.shift && zone == playlist_view::Zone::LeftEdge => DragMode::FadeIn,
                _ if mods.shift && zone == playlist_view::Zone::RightEdge => DragMode::FadeOut,
                _ if mods.shift => DragMode::Crossfade,
                _ => match zone {
                    playlist_view::Zone::LeftEdge => DragMode::TrimLeft,
                    playlist_view::Zone::RightEdge => DragMode::Resize,
                    _ => DragMode::Move,
                },
            };
            let rows: Vec<usize> = if selection.contains(&(index as i32)) {
                selection.iter().filter(|&&r| r >= 0).map(|&r| r as usize).collect()
            } else {
                vec![index]
            };
            self.originals = rows.iter().filter_map(|&r| song.playlist.get(r).map(|c| (r, c.clone()))).collect();
            if self.originals.is_empty() {
                self.originals.push((index, c.clone()));
            }
        } else {
            self.mode = match tool {
                T::Brush => DragMode::Paint,
                T::Lasso => DragMode::Lasso,
                T::Zoom => DragMode::ZoomRange,
                T::Eraser => DragMode::Erase,
                _ => DragMode::Select,
            };
        }
        self.mode
    }

    pub fn update(&mut self, song: &mut Song, view: &PlaylistView, at: (i32, i32)) -> DragResult {
        if self.mode == DragMode::None {
            return DragResult::None;
        }
        let tick = Self::snapped(Self::tick_of(view, at.0), self.snap);
        let track = Self::track_of(view, at.1);
        match self.mode {
            DragMode::Duplicate | DragMode::Clone => {
                // the originals stay; the copies are made at the release
                self.delta_tick = tick - self.down_tick;
                self.delta_track = track - self.down_track;
                DragResult::None
            }
            DragMode::Move => {
                let d_tick = tick - self.down_tick;
                let d_track = track - self.down_track;
                let count = song.playlist_tracks.len() as i32;
                let mut changed = Vec::new();
                for (i, original) in self.originals.clone() {
                    if i < song.playlist.size() { let c = &mut song.playlist[i];
                        c.start = (original.start + d_tick).max(0);
                        c.track = (original.track + d_track).clamp(0, (count - 1).max(0));
                        changed.push(i as i32);
                    }
                }
                self.moved = d_tick != 0 || d_track != 0;
                DragResult::Edit(changed)
            }
            DragMode::Resize => {
                let mut changed = Vec::new();
                for (i, original) in self.originals.clone() {
                    if i < song.playlist.size() { let c = &mut song.playlist[i];
                        c.length = (tick - original.start).max(lynx_core::song::meter::TICKS_PER_STEP as i64);
                        changed.push(i as i32);
                    }
                }
                DragResult::Edit(changed)
            }
            DragMode::TrimLeft => {
                let mut changed = Vec::new();
                for (i, original) in self.originals.clone() {
                    if i < song.playlist.size() { let c = &mut song.playlist[i];
                        let end = original.start + original.length;
                        let start = tick.clamp(0, end - 1);
                        c.start = start;
                        c.length = end - start;
                        c.offset = (original.offset + (start - original.start)).max(0);
                        changed.push(i as i32);
                    }
                }
                DragResult::Edit(changed)
            }
            DragMode::Slip => {
                let d = tick - self.down_tick;
                let mut changed = Vec::new();
                for (i, original) in self.originals.clone() {
                    if i < song.playlist.size() { let c = &mut song.playlist[i];
                        c.offset = (original.offset - d).max(0);
                        changed.push(i as i32);
                    }
                }
                DragResult::Edit(changed)
            }
            DragMode::Stretch => {
                let mut changed = Vec::new();
                for (i, original) in self.originals.clone() {
                    if i < song.playlist.size() { let c = &mut song.playlist[i];
                        let length = (tick - c.start).max(lynx_core::song::meter::TICKS_PER_STEP as i64);
                        c.length = length;
                        if original.length > 0 {
                            c.stretch = original.stretch * length as f64 / original.length as f64;
                        }
                        changed.push(i as i32);
                    }
                }
                DragResult::Edit(changed)
            }
            DragMode::FadeIn | DragMode::FadeOut | DragMode::Crossfade => {
                let mut changed = Vec::new();
                for (i, original) in self.originals.clone() {
                    if i < song.playlist.size() { let c = &mut song.playlist[i];
                        let end = original.start + original.length;
                        match self.mode {
                            DragMode::FadeIn => c.fade_in = (tick - original.start).clamp(0, original.length),
                            DragMode::FadeOut => c.fade_out = (end - tick).clamp(0, original.length),
                            _ => {
                                c.crossfade_in = (tick - original.start).clamp(0, original.length);
                                c.crossfade_out = (end - tick).clamp(0, original.length);
                            }
                        }
                        changed.push(i as i32);
                    }
                }
                DragResult::Edit(changed)
            }
            DragMode::Select | DragMode::Lasso => {
                let x0 = self.down.0.min(at.0);
                let x1 = self.down.0.max(at.0);
                let y0 = self.down.1.min(at.1);
                let y1 = self.down.1.max(at.1);
                let band = crate::geom::Rect::new(x0, y0, x1 - x0, y1 - y0);
                let rows: Vec<i32> = (0..song.playlist.size() as i32)
                    .filter(|&i| {
                        let b = playlist_view::clip_bounds(view, i as usize, song, playlist_view::ClipStyle::Lynx);
                        band.intersects(crate::geom::Rect::new(b.x, b.y, b.w, b.h))
                    })
                    .collect();
                DragResult::Selection(rows)
            }
            DragMode::ZoomRange => DragResult::Zoom(self.down_tick.min(tick), self.down_tick.max(tick)),
            DragMode::Paint => {
                let track = track;
                let step = tick / lynx_core::song::meter::TICKS_PER_STEP as i64 * lynx_core::song::meter::TICKS_PER_STEP as i64;
                let exists = song.playlist.iter().any(|c| c.track == track && c.start == step);
                if !exists {
                    song.playlist.push(lynx_core::song::Clip { track, start: step, length: lynx_core::song::meter::TICKS_PER_STEP as i64, ..Default::default() });
                    self.painted.push(song.playlist.size() - 1);
                }
                DragResult::Painted(self.painted.iter().map(|&i| i as i32).collect())
            }
            DragMode::Knife => {
                let cut = tick;
                let rows: Vec<usize> = (0..song.playlist.size())
                    .filter(|&i| {
                        let c = &song.playlist[i];
                        cut > c.start && cut < c.end() && self.clip == Some(i)
                    })
                    .collect();
                for i in rows {
                    let c = song.playlist[i].clone();
                    let end = c.end();
                    song.playlist[i].length = cut - c.start;
                    let mut right = c;
                    right.start = cut;
                    right.length = end - cut;
                    right.offset += cut - song.playlist[i].start;
                    song.playlist.push(right);
                }
                DragResult::Edit(vec![self.clip.unwrap_or(0) as i32])
            }
            DragMode::Erase => {
                if let Some(i) = self.clip {
                    song.playlist.erase(i);
                    self.clip = None;
                    return DragResult::Edit(vec![i as i32]);
                }
                DragResult::None
            }
            DragMode::Mute => {
                if let Some(i) = self.clip {
                    if i < song.playlist.size() { let c = &mut song.playlist[i];
                        c.muted = !c.muted;
                    }
                    return DragResult::Edit(vec![i as i32]);
                }
                DragResult::None
            }
            DragMode::None => DragResult::None,
        }
    }

    pub fn release(&mut self, song: &mut Song, view: &PlaylistView, at: (i32, i32)) -> DragResult {
        let mut result = self.update(song, view, at);
        if matches!(self.mode, DragMode::Duplicate | DragMode::Clone) {
            let count = song.playlist_tracks.len() as i32;
            let mut copies = Vec::new();
            for (_, original) in self.originals.clone() {
                let mut c = original;
                c.start = (c.start + self.delta_tick).max(0);
                c.track = (c.track + self.delta_track).clamp(0, (count - 1).max(0));
                song.playlist.push(c);
                copies.push((song.playlist.size() - 1) as i32);
            }
            self.copies = copies.iter().map(|&i| i as usize).collect();
            if !copies.is_empty() {
                result = DragResult::Copied(copies);
            }
        }
        self.mode = DragMode::None;
        self.clip = None;
        self.originals.clear();
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::clip::Clip;

    fn song() -> Song {
        let mut s = Song::default();
        s.patterns.push(Default::default());
        s.patterns.push(Default::default());
        s.playlist.push(Clip { kind: ClipKind::Pattern, pattern: 0, start: 0, length: 960, ..Default::default() });
        s.playlist.push(Clip { kind: ClipKind::Pattern, pattern: 1, start: 1920, length: 960, ..Default::default() });
        s.playlist.push(Clip { kind: ClipKind::Audio, pattern: 0, start: 3840, length: 480, ..Default::default() });
        s
    }

    #[test]
    fn selection_sorts_and_dedups() {
        let mut p = PlaylistState::default();
        assert!(p.set_selection(vec![3, 1, 3, 2]));
        assert_eq!(p.selection, vec![1, 2, 3]);
        assert!(!p.set_selection(vec![3, 2, 1]));
        assert!(p.is_selected(2) && !p.is_selected(0));
        assert_eq!(p.primary_selected(), Some(1));
    }

    #[test]
    fn pattern_clips_select_by_pattern() {
        let s = song();
        let mut p = PlaylistState::default();
        assert_eq!(p.select_pattern_clips(&s, &[1]), 1);
        assert_eq!(p.selection, vec![1]);
        assert_eq!(p.select_pattern_clips(&s, &[0, 1]), 2);
        assert_eq!(p.selection, vec![0, 1]);
        assert_eq!(p.select_pattern_clips(&s, &[5]), 0);
        assert!(p.selection.is_empty());
    }

    #[test]
    fn scrolling_never_goes_negative() {
        let mut p = PlaylistState::default();
        p.scroll_ticks_by(100.0);
        assert_eq!(p.view.scroll_ticks, 100.0);
        p.scroll_ticks_by(-250.0);
        assert_eq!(p.view.scroll_ticks, 0.0);
    }

    #[test]
    fn zoom_fits_the_range_into_the_grid() {
        let mut p = PlaylistState::default();
        p.view.grid.w = 800;
        p.zoom_to_ticks(0.0, 400.0);
        assert_eq!(p.view.pixels_per_tick, 2.0);
        assert_eq!(p.view.scroll_ticks, 0.0);
        p.zoom_to_ticks(1000.0, 1400.0);
        assert_eq!(p.view.scroll_ticks, 1000.0);
        p.zoom_to_ticks(0.0, 0.5); // too small a range: unchanged
        assert_eq!(p.view.pixels_per_tick, 2.0);
        p.zoom_to_ticks(0.0, 1.0e9);
        assert_eq!(p.view.pixels_per_tick, 4.0 / (4.0 * lynx_core::song::meter::PPQ as f64));
    }

    #[test]
    fn view_maps_bars_and_tracks() {
        let s = song();
        let mut p = PlaylistState::default();
        p.set_view(&s, 192.0, 2, 3, 20);
        assert_eq!(p.view.scroll_ticks, 2.0 * s.bar_ticks() as f64);
        assert_eq!(p.view.pixels_per_tick, 192.0 / s.bar_ticks() as f64);
        assert_eq!(p.view.scroll_y, 60);
    }

    #[test]
    fn zoom_all_and_to_selection() {
        let s = song();
        let mut p = PlaylistState::default();
        p.view.grid.w = 800;
        p.zoom_all(&s);
        assert_eq!(p.view.scroll_ticks, 0.0);
        p.set_selection(vec![1]);
        p.zoom_to_selection(&s);
        assert_eq!(p.view.scroll_ticks, 1920.0);
        p.set_selection(vec![]);
        let mut l = s.clone();
        l.loop_start = 960;
        l.loop_end = 2880;
        l.loop_off = false;
        assert!(l.has_loop());
        p.zoom_to_selection(&l);
        assert_eq!(p.view.scroll_ticks, 960.0);
    }

    #[test]
    fn time_selection_is_normalised() {
        let mut p = PlaylistState::default();
        assert!(!p.has_time_selection());
        p.set_time_selection(960, 480);
        assert_eq!((p.time_from, p.time_to), (480, 960));
        assert!(p.has_time_selection());
        p.set_time_selection(-5, 10);
        assert_eq!((p.time_from, p.time_to), (0, 10));
    }

    // --- the drag modes ---

    fn drag_song() -> Song {
        let mut s = Song::default();
        s.playlist_tracks = vec![Default::default(), Default::default()];
        s.playlist.push(Clip { start: 0, length: 960, track: 0, ..Default::default() });
        s.playlist.push(Clip { start: 0, length: 960, track: 1, offset: 500, ..Default::default() });
        s
    }

    fn drag_view() -> PlaylistView {
        PlaylistView {
            header_width: 100,
            tracks_top: 40,
            header_height: 30,
            grid: lynx_platform::window_places::Rect::new(100, 40, 800, 400),
            scroll_y: 0,
            scroll_ticks: 0.0,
            pixels_per_tick: 0.1,
            layout: lynx_platform::playlist_view::TrackLayout { heights: vec![40, 40], fallback: 38 },
            row_blocks: Vec::new(),
            track_count: 2,
            projection: Default::default(),
        }
    }

    #[test]
    fn a_body_press_moves_the_clip_snapped() {
        let mut s = drag_song();
        let mut p = PlaylistState { view: drag_view(), ..Default::default() };
        assert_eq!(p.press(&s, (150, 50), EditTool::Pencil, Mods::default(), true), DragMode::Move);
        p.drag_to(&mut s, (200, 50));
        assert_eq!(s.playlist[0].start, 460); // the press was 500 ticks in; 1000 snapped to 960
        p.release(&mut s, (200, 50));
        assert_eq!(p.drag.mode, DragMode::None);
    }

    #[test]
    fn the_edges_resize_and_trim() {
        let mut s = drag_song();
        let mut p = PlaylistState { view: drag_view(), ..Default::default() };
        assert_eq!(p.press(&s, (194, 50), EditTool::Pencil, Mods::default(), true), DragMode::Resize);
        p.drag_to(&mut s, (250, 50));
        assert_eq!(s.playlist[0].length, 1440);
        p.release(&mut s, (250, 50));

        let mut s = drag_song();
        assert_eq!(p.press(&s, (101, 50), EditTool::Pencil, Mods::default(), true), DragMode::TrimLeft);
        p.drag_to(&mut s, (150, 50));
        assert_eq!((s.playlist[0].start, s.playlist[0].length, s.playlist[0].offset), (480, 480, 480));
        p.release(&mut s, (150, 50));
    }

    #[test]
    fn slip_stretch_and_fades() {
        let mut s = drag_song();
        let mut p = PlaylistState { view: drag_view(), ..Default::default() };
        assert_eq!(p.press(&s, (150, 90), EditTool::Slip, Mods::default(), true), DragMode::Slip);
        p.drag_to(&mut s, (100, 90));
        assert_eq!(s.playlist[1].offset, 1000);
        p.release(&mut s, (100, 90));

        let mut s = drag_song();
        assert_eq!(p.press(&s, (194, 50), EditTool::Pencil, Mods { shift: true, ctrl: true, alt: false }, true), DragMode::Stretch);
        p.drag_to(&mut s, (148, 50));
        assert_eq!(s.playlist[0].length, 480);
        assert!((s.playlist[0].stretch - 0.5).abs() < 1e-9);
        p.release(&mut s, (148, 50));

        let mut s = drag_song();
        assert_eq!(p.press(&s, (101, 50), EditTool::Pencil, Mods { shift: true, ..Default::default() }, true), DragMode::FadeIn);
        p.drag_to(&mut s, (130, 50));
        assert_eq!(s.playlist[0].fade_in, 240);
        p.release(&mut s, (130, 50));
        assert_eq!(p.press(&s, (150, 50), EditTool::Pencil, Mods { shift: true, ..Default::default() }, true), DragMode::Crossfade);
        p.drag_to(&mut s, (170, 50));
        assert!(s.playlist[0].crossfade_in > 0);
        p.release(&mut s, (170, 50));
    }

    #[test]
    fn a_band_selects_and_a_zoom_range_reports() {
        let mut s = drag_song();
        let mut p = PlaylistState { view: drag_view(), ..Default::default() };
        assert_eq!(p.press(&s, (400, 45), EditTool::Pencil, Mods::default(), true), DragMode::Select);
        assert_eq!(p.drag_to(&mut s, (190, 75)), DragResult::Selection(vec![0]));
        assert_eq!(p.selection, vec![0]);
        p.release(&mut s, (190, 75));

        let mut p = PlaylistState { view: drag_view(), ..Default::default() };
        assert_eq!(p.press(&s, (400, 45), EditTool::Zoom, Mods::default(), true), DragMode::ZoomRange);
        assert_eq!(p.drag_to(&mut s, (200, 75)), DragResult::Zoom(960, 3000));
    }

    #[test]
    fn paint_adds_clips_on_each_step() {
        let mut s = drag_song();
        let mut p = PlaylistState { view: drag_view(), ..Default::default() };
        assert_eq!(p.press(&s, (300, 50), EditTool::Brush, Mods::default(), true), DragMode::Paint);
        p.drag_to(&mut s, (320, 50));
        let first = s.playlist.size();
        p.drag_to(&mut s, (400, 50));
        assert!(s.playlist.size() > first);
        p.drag_to(&mut s, (402, 50)); // the same step: no second clip
        assert_eq!(s.playlist.size(), first + 1);
        assert!(matches!(p.release(&mut s, (402, 50)), DragResult::Painted(_)));
        assert!(s.playlist.iter().any(|c| c.track == 0 && c.start == 3120));
    }

    #[test]
    fn alt_drag_duplicates_and_leaves_the_original() {
        let mut s = drag_song();
        let mut p = PlaylistState { view: drag_view(), ..Default::default() };
        assert_eq!(p.press(&s, (150, 50), EditTool::Pencil, Mods { alt: true, ..Default::default() }, true), DragMode::Duplicate);
        p.drag_to(&mut s, (200, 50));
        assert_eq!(s.playlist[0].start, 0); // not moved
        let r = p.release(&mut s, (200, 50));
        assert!(matches!(r, DragResult::Copied(_)));
        assert_eq!(s.playlist.size(), 3);
        assert_eq!(s.playlist[0].start, 0);
        assert_eq!(s.playlist[2].start, 460);
    }

    #[test]
    fn knife_splits_and_eraser_and_mute_touch_the_clip() {
        let mut s = drag_song();
        let mut p = PlaylistState { view: drag_view(), ..Default::default() };
        assert_eq!(p.press(&s, (150, 50), EditTool::Knife, Mods::default(), true), DragMode::Knife);
        p.release(&mut s, (150, 50));
        assert_eq!(s.playlist.size(), 3); // only the pressed one split
        assert_eq!((s.playlist[0].length, s.playlist[2].start), (480, 480));

        let mut s = drag_song();
        assert_eq!(p.press(&s, (150, 50), EditTool::Mute, Mods::default(), true), DragMode::Mute);
        p.drag_to(&mut s, (150, 50));
        assert!(s.playlist[0].muted);
        p.release(&mut s, (150, 50));

        let mut s = drag_song();
        assert_eq!(p.press(&s, (150, 50), EditTool::Eraser, Mods::default(), true), DragMode::Erase);
        p.drag_to(&mut s, (150, 50));
        assert_eq!(s.playlist.size(), 1);
        assert_eq!(s.playlist[0].track, 1);
    }

    #[test]
    fn the_ruler_gestures_drive_the_time_selection() {
        use lynx_platform::ruler_gestures::Action;
        let mut p = PlaylistState::default();
        let mut press = Press::default();
        press.mods.left = true;
        assert_eq!(p.ruler_press(&press, 100), Action::Seek);
        assert_eq!(p.ruler_drag(200), None);
        press.mods.ctrl = true;
        assert_eq!(p.ruler_press(&press, 100), Action::Select);
        assert_eq!(p.ruler_drag(300), Some((100, 300)));
        assert_eq!((p.time_from, p.time_to), (100, 300));
        assert_eq!(p.ruler_release(), Some((100, 300)));

        // a press inside the selection with Shift moves it, keeping its length
        let mut p = PlaylistState::default();
        p.set_time_selection(100, 300);
        let mut press = Press::default();
        press.mods.left = true;
        press.mods.shift = true;
        press.has_selection = true;
        press.inside_selection = true;
        assert_eq!(p.ruler_press(&press, 200), Action::MoveSelection);
        assert_eq!(p.ruler_drag(250), Some((150, 350)));
        p.ruler_release();

        // the LYNX extra: a plain drag on an edge adjusts it
        let mut p = PlaylistState::default();
        p.set_time_selection(100, 300);
        let mut press = Press::default();
        press.mods.left = true;
        press.has_selection = true;
        press.selection_drag = true;
        press.part = lynx_platform::ruler_gestures::SelectionPart::EndEdge as i32;
        assert_eq!(p.ruler_press(&press, 300), Action::Adjust);
        assert_eq!(p.ruler_drag(400), Some((100, 400)));
        p.ruler_release();
    }

    #[test]
    fn the_region_loop_handle_drag_repeats_the_clip() {
        let mut s = Song::default();
        s.patterns.push(Default::default());
        s.playlist.push(Clip { kind: ClipKind::Pattern, pattern: 0, track: 0, start: 0, length: 1920, ..Default::default() });
        let mut p = PlaylistState::default();
        p.selection = vec![0];
        assert!(p.region_press(&s, 0));
        assert!(p.selection.is_empty()); // the press clears the selection
        assert_eq!(p.region_drag_to(&mut s, 5000, true), 5040); // snapped to the nearest step
        assert_eq!(crate::region_loop::run_of(&s, 0).end, 5040);
        p.region_release();
        assert_eq!(p.region_drag_to(&mut s, 1920, false), -1);
    }
}

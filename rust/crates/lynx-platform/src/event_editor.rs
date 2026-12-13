//! The event editor's editable model: the grid, the time / value geometry, snapping, the selection, the drawing
//! gestures (cells, lines, scale, LFO), the gesture start / commit pair that makes one undo step, and the conversion to
//! automation points. Port of the JUCE-free logic of `src/ui/EventEditor.cpp`; the window's widgets and painting are
//! host glue. The lane commands are `lynx_core::song::eventedit`.

use crate::window_places::Rect;
use lynx_core::song::automation::{AutomationTarget, AutomationTargetKind, PatternEvents};
use lynx_core::song::eventedit::{self, Lfo};
use lynx_core::song::meter::{TICKS_PER_STEP, PPQ};
use lynx_core::song::Song;

pub const RULER_HEIGHT: i32 = 18;

/// The grid combo box's choices: a step (or the bar).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Grid {
    HalfStep,
    Step,
    HalfBeat,
    Beat,
    #[default]
    Bar,
}

impl Grid {
    pub fn from_index(index: i32) -> Grid {
        match index {
            0 => Grid::HalfStep,
            1 => Grid::Step,
            2 => Grid::HalfBeat,
            3 => Grid::Beat,
            _ => Grid::Bar,
        }
    }

    pub fn ticks(self, meter: lynx_core::song::meter::Meter) -> i64 {
        match self {
            Grid::HalfStep => TICKS_PER_STEP / 2,
            Grid::Step => TICKS_PER_STEP,
            Grid::HalfBeat => PPQ as i64 / 2,
            Grid::Beat => PPQ as i64,
            Grid::Bar => meter.bar(),
        }
    }
}

/// The time / value mapping of the lane's plot area.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geometry {
    pub canvas: Rect,
    pub scroll: f64,
    pub pixels_per_tick: f64,
    pub view_low: f32,
    pub view_high: f32,
}

impl Default for Geometry {
    fn default() -> Self {
        Self { canvas: Rect::new(0, 0, 900, 400), scroll: 0.0, pixels_per_tick: 0.05, view_low: 0.0, view_high: 1.0 }
    }
}

impl Geometry {
    pub fn plot_area(&self) -> Rect {
        Rect::new(self.canvas.x, self.canvas.y + RULER_HEIGHT, self.canvas.w, (self.canvas.h - RULER_HEIGHT).max(0))
    }

    pub fn tick_to_x(&self, tick: f64) -> f64 {
        self.plot_area().x as f64 + (tick - self.scroll) * self.pixels_per_tick
    }

    pub fn x_to_tick(&self, x: i32) -> f64 {
        self.scroll + (x - self.plot_area().x) as f64 / self.pixels_per_tick
    }

    pub fn value_to_y(&self, v: f32) -> f32 {
        let a = self.plot_area();
        let inner = Rect::new(a.x, a.y + 6, a.w, (a.h - 12).max(1));
        (inner.y + inner.h) as f32 - (v - self.view_low) / (self.view_high - self.view_low) * inner.h as f32
    }

    pub fn y_to_value(&self, y: i32) -> f32 {
        let a = self.plot_area();
        let inner = Rect::new(a.x, a.y + 6, a.w, (a.h - 12).max(1));
        let in_view = (((inner.y + inner.h) - y) as f32 / inner.h.max(1) as f32).clamp(0.0, 1.0);
        self.view_low + in_view * (self.view_high - self.view_low)
    }

    /// Ctrl+wheel zooms around the pointer; a plain wheel scrolls.
    pub fn wheel(&mut self, x: i32, delta_y: f32, delta_x: f32, ctrl: bool) {
        if ctrl {
            let at = self.x_to_tick(x);
            self.pixels_per_tick = (self.pixels_per_tick * if delta_y > 0.0 { 1.2 } else { 1.0 / 1.2 })
                .clamp(2.0 / TICKS_PER_STEP as f64, 80.0 / TICKS_PER_STEP as f64);
            self.scroll = (at - (x - self.plot_area().x) as f64 / self.pixels_per_tick).max(0.0);
        } else {
            let amount = (delta_y + delta_x) as f64 * 400.0 / (self.pixels_per_tick * TICKS_PER_STEP as f64) * TICKS_PER_STEP as f64 / 16.0;
            self.scroll = (self.scroll - amount).max(0.0);
        }
    }

    /// A pinch zooms as Ctrl+wheel does, around the pointer (the pinch factor is the host's).
    pub fn magnify(&mut self, x: i32, factor: f64) {
        let at = self.x_to_tick(x);
        self.pixels_per_tick = (self.pixels_per_tick * factor).clamp(2.0 / TICKS_PER_STEP as f64, 80.0 / TICKS_PER_STEP as f64);
        self.scroll = (at - (x - self.plot_area().x) as f64 / self.pixels_per_tick).max(0.0);
    }
}

pub fn pattern_length(song: &Song) -> i64 {
    let meter = song.meter();
    song.active_pattern().effective_length(meter).max(TICKS_PER_STEP)
}

pub fn grid_ticks(song: &Song, grid: Grid) -> i64 {
    grid.ticks(song.meter())
}

pub fn snap(tick: f64, grid: i64) -> i64 {
    ((tick / grid as f64).floor() as i64 * grid).max(0)
}

/// A target is bipolar when its range goes both ways (the baseline is the middle).
pub fn bipolar(target: &AutomationTarget) -> bool {
    matches!(
        target.kind,
        AutomationTargetKind::ChannelPan | AutomationTargetKind::MixerPan
    )
}

/// The lane of a target in the active pattern (created when missing).
pub fn lane_for<'a>(song: &'a mut Song, target: &AutomationTarget) -> &'a mut PatternEvents {
    eventedit::lane_for(song.active_pattern_mut(), target)
}

pub fn lane_events<'a>(song: &'a Song, target: &AutomationTarget) -> Option<&'a PatternEvents> {
    eventedit::find_lane(song.active_pattern(), target)
}

/// The last event's tick (0 without events).
pub fn last_event_tick(song: &Song, target: &AutomationTarget) -> i64 {
    lane_events(song, target).and_then(|l| l.events.last()).map(|e| e.tick).unwrap_or(0)
}

/// The span an edit without a selection works on: the whole pattern, at least to the last event.
pub fn whole_span(song: &Song, target: &AutomationTarget, selection: (i64, i64)) -> (i64, i64) {
    if selection.1 > selection.0 {
        (selection.0, selection.1)
    } else {
        (0, pattern_length(song).max(last_event_tick(song, target) + 1))
    }
}

/// Draws cells from one point to another (the pencil / eraser stroke), one event per grid step.
pub fn draw_cells(song: &mut Song, target: &AutomationTarget, from: (i64, f32), to: (i64, f32), erase: bool, step: i64) {
    let a = from.0.min(to.0);
    let b = from.0.max(to.0);
    let va = if from.0 <= to.0 { from.1 } else { to.1 };
    let vb = if from.0 <= to.0 { to.1 } else { from.1 };
    let lane = lane_for(song, target);
    if erase {
        eventedit::erase(lane, a, b + step);
    } else {
        eventedit::line(lane, a, b + step, va, vb, step);
    }
}

/// The line tool's release: a line between two points, either direction.
pub fn draw_line(song: &mut Song, target: &AutomationTarget, from: (i64, f32), to: (i64, f32), step: i64) {
    let lane = lane_for(song, target);
    if to.0 >= from.0 {
        eventedit::line(lane, from.0, to.0 + step, from.1, to.1, step);
    } else {
        eventedit::line(lane, to.0, from.0 + step, to.1, from.1, step);
    }
}

/// The events at the gesture's start: a scale / LFO drag previews from here and commits once.
#[derive(Clone, Debug, Default)]
pub struct Gesture {
    pub start: Option<Vec<PatternEvents>>,
}

impl Gesture {
    pub fn begin(&mut self, song: &Song) {
        if self.start.is_none() {
            self.start = Some(song.active_pattern().events.clone());
        }
    }

    /// Replaces the live lane by `f` applied to the gesture's starting state.
    pub fn preview_from_start(&self, song: &mut Song, target: &AutomationTarget, f: impl FnOnce(&mut PatternEvents)) {
        let Some(start) = &self.start else {
            return;
        };
        song.active_pattern_mut().events = start.clone();
        let lane = eventedit::lane_for(song.active_pattern_mut(), target);
        f(lane);
    }

    pub fn commit(&mut self, song: &mut Song) -> bool {
        let Some(before) = self.start.take() else {
            return false;
        };
        let after = song.active_pattern().events.clone();
        song.active_pattern_mut().events = before;
        song.active_pattern_mut().events = after;
        eventedit::remove_empty_lanes(song.active_pattern_mut());
        true
    }
}

/// The scale sliders' preview: factor and offset over the span (from the gesture's start).
pub fn scale_preview(gesture: &Gesture, song: &mut Song, target: &AutomationTarget, span: (i64, i64), factor: f32, offset: f32) {
    let bipolar = bipolar(target);
    gesture.preview_from_start(song, target, |lane| {
        eventedit::scale(lane, span.0, span.1, factor, offset, bipolar);
    });
}

/// FL's LFO options: a shape, a period in beats and a phase.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LfoOptions {
    pub shape: i32,
    pub period_beats: f64,
    pub phase: f64,
}

impl Default for LfoOptions {
    fn default() -> Self {
        Self { shape: 0, period_beats: 4.0, phase: 0.0 }
    }
}

impl LfoOptions {
    /// FL's speed wheel for the period: beat x 2^(7 - speed/4096).
    pub fn speed(&self) -> i32 {
        ((7.0 - self.period_beats.max(1.0e-9).log2()) * 4096.0).round() as i32
    }

    pub fn from_speed(speed: i32, shape: i32, phase: f64) -> Self {
        Self { shape, period_beats: 2f64.powf(7.0 - speed as f64 / 4096.0), phase }
    }

    pub fn value_at(&self, tick: i64, ppq: i64) -> f32 {
        let period = (self.period_beats * ppq as f64).max(1.0);
        let u = ((tick as f64 / period) + self.phase).rem_euclid(1.0);
        let v = match self.shape.rem_euclid(6) {
            0 => (u * std::f64::consts::TAU).sin(),
            1 => (u * std::f64::consts::TAU).cos(),
            2 => 1.0 - 4.0 * (u - 0.5).abs(), // triangle
            3 => if u < 0.5 { 1.0 } else { -1.0 }, // square
            4 => u * 2.0 - 1.0,               // saw
            _ => if u < 0.5 { u * 4.0 - 1.0 } else { 3.0 - u * 4.0 }, // pulse
        };
        ((v + 1.0) * 0.5).clamp(0.0, 1.0) as f32
    }
}

impl Lfo for LfoOptions {
    fn curve(&self, length: i64) -> Vec<f32> {
        (0..length.max(1)).map(|t| self.value_at(t, PPQ as i64)).collect()
    }
}

/// Writes the LFO over the span, one event per step.
pub fn apply_lfo(song: &mut Song, target: &AutomationTarget, span: (i64, i64), options: LfoOptions, step: i64) {
    let lane = lane_for(song, target);
    eventedit::apply_lfo(lane, span.0, span.1, &options, step);
}

/// The events as automation points (the "To automation..." window's count and result).
pub fn automation_points(song: &Song, target: &AutomationTarget, sensitivity: f32) -> usize {
    lane_events(song, target).map(|l| eventedit::to_automation_points(l, sensitivity).len()).unwrap_or(0)
}

/// The points and the length the automation clip gets (the pattern's, or the last point's).
pub fn automation_conversion(song: &Song, target: &AutomationTarget, sensitivity: f32) -> Option<(Vec<lynx_core::song::automation::AutomationPoint>, i64)> {
    let lane = lane_events(song, target)?;
    if lane.events.is_empty() {
        return None;
    }
    let mut points = eventedit::to_automation_points(lane, sensitivity);
    let length = pattern_length(song).max(points.last().map(|p| p.tick + 1).unwrap_or(1));
    if points.last().map(|p| p.tick).unwrap_or(0) < length {
        let last = *points.last().unwrap();
        points.push(lynx_core::song::automation::AutomationPoint { tick: length, value: last.value, tension: 0.0, mode: last.mode });
    }
    Some((points, length))
}

/// Erases everything in the lane (after converting it).
pub fn clear_lane(song: &mut Song, target: &AutomationTarget) {
    let lane = lane_for(song, target);
    eventedit::erase(lane, 0, i64::MAX);
    eventedit::remove_empty_lanes(song.active_pattern_mut());
}

/// One undoable edit of the selection (or the whole pattern).
pub fn edit_selection(song: &mut Song, target: &AutomationTarget, selection: (i64, i64), f: impl FnOnce(&mut PatternEvents, i64, i64)) {
    let (from, to) = whole_span(song, target, selection);
    let lane = lane_for(song, target);
    f(lane, from, to);
}

/// The lane's event at or before a tick (the value held there), for the hint.
pub fn value_at(song: &Song, target: &AutomationTarget, tick: f64) -> f32 {
    lane_events(song, target).map(|l| l.value_at(tick)).unwrap_or(0.5)
}

/// The event bars: (start, end, value) of each event, the last held to the pattern's end.
pub fn event_bars(song: &Song, target: &AutomationTarget) -> Vec<(i64, i64, f32)> {
    let length = pattern_length(song);
    let Some(lane) = lane_events(song, target) else {
        return Vec::new();
    };
    lane.events
        .iter()
        .enumerate()
        .map(|(i, e)| (e.tick, lane.events.get(i + 1).map(|n| n.tick).unwrap_or(length.max(e.tick + 1)), e.value))
        .collect()
}

/// The pattern's notes on a channel, for the faint strip under the lane.
pub fn channel_notes(song: &Song, channel: i32) -> Vec<(i64, i64)> {
    song.active_pattern().notes.iter().filter(|n| n.channel == channel).map(|n| (n.start, n.start + n.length)).collect()
}

/// The channel targets a lane can edit (volume / pan of the selected channel).
pub fn channel_targets(song: &Song, channel: i32) -> Vec<AutomationTarget> {
    if channel < 0 || channel as usize >= song.channels.size() {
        return Vec::new();
    }
    vec![
        AutomationTarget { kind: AutomationTargetKind::ChannelVolume, index: channel, ..AutomationTarget::default() },
        AutomationTarget { kind: AutomationTargetKind::ChannelPan, index: channel, ..AutomationTarget::default() },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::automation::AutomationTargetKind;

    fn song() -> Song {
        let mut s = Song::default();
        s.patterns.resize(1, Default::default());
        s.channels.resize(1, Default::default());
        s
    }

    fn target() -> AutomationTarget {
        AutomationTarget { kind: AutomationTargetKind::ChannelVolume, index: 0, ..AutomationTarget::default() }
    }

    #[test]
    fn grid_and_snap() {
        let s = song();
        assert_eq!(grid_ticks(&s, Grid::Step), TICKS_PER_STEP);
        assert_eq!(grid_ticks(&s, Grid::HalfBeat), PPQ as i64 / 2);
        assert_eq!(grid_ticks(&s, Grid::Bar), s.meter().bar());
        assert_eq!(Grid::from_index(0), Grid::HalfStep);
        assert_eq!(Grid::from_index(4), Grid::Bar);
        assert_eq!(Grid::from_index(99), Grid::Bar);
        assert_eq!(snap(100.0, 60), 60);
        assert_eq!(snap(59.9, 60), 0);
        assert_eq!(snap(-5.0, 60), 0);
    }

    #[test]
    fn geometry_round_trips() {
        let mut g = Geometry::default();
        assert_eq!(g.plot_area(), Rect::new(0, 18, 900, 382));
        assert_eq!(g.tick_to_x(100.0), 5.0);
        assert!((g.x_to_tick(5) - 100.0).abs() < 1.0e-9);
        assert!((g.y_to_value(g.value_to_y(0.75) as i32) - 0.75).abs() < 0.02);
        // the zoom keeps the tick under the pointer
        let at = g.x_to_tick(300);
        g.wheel(300, 1.0, 0.0, true);
        assert!((g.x_to_tick(300) - at).abs() < 1.0e-6);
        let zoomed = g.pixels_per_tick;
        g.wheel(300, 1.0, 0.0, false);
        assert_eq!(g.pixels_per_tick, zoomed);
        assert!(g.scroll >= 0.0);
        g.magnify(100, 2.0);
        assert!(g.pixels_per_tick > zoomed);
    }

    #[test]
    fn drawing_cells_and_lines() {
        let mut s = song();
        let t = target();
        draw_cells(&mut s, &t, (0, 0.2), (4 * TICKS_PER_STEP, 0.8), false, TICKS_PER_STEP);
        let lane = lane_events(&s, &t).unwrap();
        assert_eq!(lane.events.len(), 5);
        assert_eq!(lane.events[0].tick, 0);
        assert!(lane.events[0].value < 0.3 && lane.events[4].value > 0.7);
        // erasing takes the span
        draw_cells(&mut s, &t, (0, 0.5), (2 * TICKS_PER_STEP, 0.5), true, TICKS_PER_STEP);
        assert_eq!(lane_events(&s, &t).unwrap().events.len(), 2);
        // a line either direction
        draw_line(&mut s, &t, (10 * TICKS_PER_STEP, 0.9), (6 * TICKS_PER_STEP, 0.1), TICKS_PER_STEP);
        let lane = lane_events(&s, &t).unwrap();
        assert!(lane.events.iter().any(|e| e.tick == 6 * TICKS_PER_STEP));
        assert!(lane.events.iter().any(|e| e.tick == 10 * TICKS_PER_STEP));
    }

    #[test]
    fn gesture_previews_from_its_start_and_commits_once() {
        let mut s = song();
        let t = target();
        draw_cells(&mut s, &t, (0, 0.5), (4 * TICKS_PER_STEP, 0.5), false, TICKS_PER_STEP);
        let mut gesture = Gesture::default();
        gesture.begin(&s);
        scale_preview(&gesture, &mut s, &t, (0, i64::MAX), 2.0, 0.0);
        let scaled: Vec<_> = lane_events(&s, &t).unwrap().events.iter().map(|e| e.value).collect();
        assert!(scaled.iter().all(|v| *v > 0.9));
        // a second preview from the start does not double the factor
        scale_preview(&gesture, &mut s, &t, (0, i64::MAX), 2.0, 0.0);
        let again: Vec<_> = lane_events(&s, &t).unwrap().events.iter().map(|e| e.value).collect();
        assert_eq!(scaled, again);
        assert!(gesture.commit(&mut s));
        assert!(!gesture.commit(&mut s));
    }

    #[test]
    fn lfo_curve_and_apply() {
        let o = LfoOptions { shape: 0, period_beats: 4.0, phase: 0.0 };
        let curve = o.curve(PPQ as i64 * 4);
        assert_eq!(curve.len(), PPQ as usize * 4);
        assert!(curve.iter().all(|v| (0.0..=1.0).contains(v)));
        assert!(curve.iter().any(|v| *v > 0.99) && curve.iter().any(|v| *v < 0.01));
        let back = LfoOptions::from_speed(o.speed(), o.shape, o.phase);
        assert!((back.period_beats - 4.0).abs() < 1.0e-9);
        let mut s = song();
        let t = target();
        apply_lfo(&mut s, &t, (0, 4 * TICKS_PER_STEP), o, TICKS_PER_STEP);
        assert_eq!(lane_events(&s, &t).unwrap().events.len(), 4);
    }

    #[test]
    fn automation_conversion_holds_the_last_point() {
        let mut s = song();
        let t = target();
        draw_cells(&mut s, &t, (0, 0.0), (3 * TICKS_PER_STEP, 1.0), false, TICKS_PER_STEP);
        assert!(automation_points(&s, &t, 0.5) >= 2);
        let (points, length) = automation_conversion(&s, &t, 0.5).unwrap();
        assert_eq!(points.last().unwrap().tick, length);
        assert_eq!(length, pattern_length(&s));
        // clearing leaves no lane
        clear_lane(&mut s, &t);
        assert!(lane_events(&s, &t).is_none());
        assert_eq!(automation_points(&s, &t, 0.5), 0);
    }

    #[test]
    fn selection_span_and_bars() {
        let mut s = song();
        let t = target();
        draw_cells(&mut s, &t, (0, 0.0), (2 * TICKS_PER_STEP, 1.0), false, TICKS_PER_STEP);
        assert_eq!(whole_span(&s, &t, (0, 0)), (0, pattern_length(&s)));
        assert_eq!(whole_span(&s, &t, (5, 20)), (5, 20));
        let bars = event_bars(&s, &t);
        assert_eq!(bars.len(), 3);
        assert_eq!(bars.last().unwrap().1, pattern_length(&s));
        edit_selection(&mut s, &t, (0, 10), |lane, from, to| eventedit::erase(lane, from, to));
        assert!(lane_events(&s, &t).unwrap().events.iter().all(|e| e.tick >= 10));
        assert_eq!(value_at(&s, &t, 1.0), 0.5); // the event before 10 went
        assert!(bipolar(&AutomationTarget { kind: AutomationTargetKind::ChannelPan, ..AutomationTarget::default() }));
        assert!(!bipolar(&t));
        assert_eq!(channel_targets(&s, 0).len(), 2);
        assert!(channel_targets(&s, 99).is_empty());
    }
}

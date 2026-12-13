//! The Clip-launch layout's MPE tab (Live 12.4's note expression editor) and the per-note curve
//! lanes' gestures. Port of `src/core/MpeTab.h` and the `mpe*` parts of
//! `src/ui/PianoRollComponent.cpp`; the curves themselves live in `lynx_core::notecurves`.

use lynx_core::notecurves::{self, NoteCurveLane};
use lynx_core::song::pattern::Pattern;
use lynx_core::song::Note;

use crate::pianoroll::{LaneProperty, PianoRoll};

// ---- the lanes the "Show Lane:" menu checks (its order is also the stacking order) ------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MpeLane {
    Slide,
    Pressure,
    Velocity,
    ReleaseVelocity,
}

impl MpeLane {
    pub const ALL: [MpeLane; 4] = [MpeLane::Slide, MpeLane::Pressure, MpeLane::Velocity, MpeLane::ReleaseVelocity];
    pub const fn bit(self) -> u8 {
        1u8 << self as u8
    }
    pub fn name(self) -> &'static str {
        match self {
            MpeLane::Slide => "Slide",
            MpeLane::Pressure => "Pressure",
            MpeLane::Velocity => "Velocity",
            MpeLane::ReleaseVelocity => "Release Velocity",
        }
    }
    /// The lane-property id the editor gives it (C++ `mpeLaneIdOf`).
    pub fn lane_id(self) -> i32 {
        match self {
            MpeLane::Slide => LANE_MPE_SLIDE,
            MpeLane::Pressure => LANE_MPE_PRESSURE,
            MpeLane::Velocity => LANE_VELOCITY,
            MpeLane::ReleaseVelocity => LANE_RELEASE,
        }
    }
}

/// Lane ids (C++ `laneVelocity` … `laneMpePressure`).
pub const LANE_VELOCITY: i32 = 1;
pub const LANE_RELEASE: i32 = 4;
pub const LANE_MPE_PITCH: i32 = 9;
pub const LANE_MPE_SLIDE: i32 = 10;
pub const LANE_MPE_PRESSURE: i32 = 11;

pub fn is_mpe_lane(id: i32) -> bool {
    (LANE_MPE_PITCH..=LANE_MPE_PRESSURE).contains(&id)
}

pub type LaneSet = u8;
pub const DEFAULT_LANES: LaneSet = MpeLane::Slide.bit() | MpeLane::Pressure.bit();
pub const ALL_LANES: LaneSet = 0xF;

pub fn shows(set: LaneSet, lane: MpeLane) -> bool {
    set & lane.bit() != 0
}

/// The menu's check item: toggles the lane. The last lane shown stays.
pub fn toggled(set: LaneSet, lane: MpeLane) -> LaneSet {
    let next = (set ^ lane.bit()) & ALL_LANES;
    if next == 0 { set } else { next }
}

pub fn shown_lanes(set: LaneSet) -> Vec<MpeLane> {
    MpeLane::ALL.into_iter().filter(|l| shows(set, *l)).collect()
}

pub fn count_of(set: LaneSet) -> i32 {
    MpeLane::ALL.iter().filter(|l| shows(set, **l)).count() as i32
}

/// 0 means the default set (the snapshot entry point, `setMpeLanesForSnapshot`).
pub fn lanes_or_default(set: LaneSet) -> LaneSet {
    if set == 0 { DEFAULT_LANES } else { set & ALL_LANES }
}

// ---- layout -----------------------------------------------------------------------------------

pub const LANE_HEIGHT: i32 = 40;
pub const MIN_LANE_HEIGHT: i32 = 22;
pub const FOOTER_HEIGHT: i32 = 18;

/// The lane area's height (lanes + footer) for `lanes` lanes in a dock `available` px tall below
/// the ruler: 40 px a lane, at most half the dock, at least 22 px a lane.
pub fn area_height(lanes: i32, available: i32) -> i32 {
    let lanes = lanes.max(1);
    let wanted = lanes * LANE_HEIGHT + FOOTER_HEIGHT;
    let least = lanes * MIN_LANE_HEIGHT + FOOTER_HEIGHT;
    least.max(wanted.min(available / 2))
}

// ---- hit tests in a lane (pixels) -------------------------------------------------------------

pub const POINT_RADIUS: f32 = 5.0;
pub const LINE_REACH: f32 = 4.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Px {
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    None,
    Point,
    Line,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HitResult {
    pub hit: Hit,
    pub index: i32,
    pub line_y: f32,
}

impl Default for HitResult {
    fn default() -> Self {
        Self { hit: Hit::None, index: -1, line_y: 0.0 }
    }
}

/// The line's y at x for a polyline (held flat before the first and after the last point).
pub fn line_y_at(line: &[Px], x: f32) -> f32 {
    if line.is_empty() {
        return 0.0;
    }
    if x <= line[0].x {
        return line[0].y;
    }
    if x >= line[line.len() - 1].x {
        return line[line.len() - 1].y;
    }
    for i in 1..line.len() {
        if x <= line[i].x {
            let (a, b) = (line[i - 1], line[i]);
            let span = b.x - a.x;
            return if span <= 0.0 { b.y } else { a.y + (b.y - a.y) * (x - a.x) / span };
        }
    }
    line[line.len() - 1].y
}

/// A breakpoint wins over the line; outside the span nothing is hit.
pub fn hit_test(points: &[Px], line: &[Px], x0: f32, x1: f32, mouse: Px) -> HitResult {
    let mut r = HitResult::default();
    let mut best = POINT_RADIUS + 0.001;
    for (k, p) in points.iter().enumerate() {
        let d = (p.x - mouse.x).abs().max((p.y - mouse.y).abs());
        if d < best {
            best = d;
            r.hit = Hit::Point;
            r.index = k as i32;
        }
    }
    if r.hit == Hit::Point {
        return r;
    }
    if mouse.x < x0 || mouse.x > x1 || line.is_empty() {
        return r;
    }
    let y = line_y_at(line, mouse.x);
    if (y - mouse.y).abs() <= LINE_REACH {
        r.hit = Hit::Line;
        r.line_y = y;
    }
    r
}

// ---- pitch on the notes -----------------------------------------------------------------------

/// A pitch breakpoint dragged by `dy` px from `start_cents`: one key row a semitone, in whole
/// semitones (Live's), or whole cents while Shift is held. Clamped to ±48 st.
pub fn bend_cents(start_cents: f32, dy: f32, row_height: f32, fine: bool) -> f32 {
    let cents = start_cents - dy / row_height.max(1.0) * 100.0;
    let v = if fine { cents.round() } else { (cents / 100.0).round() * 100.0 };
    v.clamp(-4800.0, 4800.0)
}

// ---- the Mod X / Mod Y laws (core/Mpe.h) ------------------------------------------------------

pub fn timbre_of_mod_x(mod_x: f32) -> i32 {
    let x = if mod_x.is_finite() { mod_x.clamp(0.0, 1.0) } else { 0.5 };
    (if x >= 0.5 { 64.0 + (x - 0.5) * 126.0 } else { x * 128.0 }).round().clamp(0.0, 127.0) as i32
}

pub fn pressure_of_mod_y(mod_y: f32) -> f32 {
    if mod_y.is_finite() { (mod_y - 0.5) * 2.0 } else { 0.0 }.clamp(0.0, 1.0)
}

// ---- lane values (the component's mpe* helpers) ------------------------------------------------

pub fn norm(lane: i32, value: f32, range: f32) -> f32 {
    if lane == LANE_MPE_PITCH {
        (0.5 + value / (2.0 * range)).clamp(0.0, 1.0)
    } else {
        value.clamp(0.0, 1.0)
    }
}

pub fn value(lane: i32, norm: f32, range: f32) -> f32 {
    let norm = norm.clamp(0.0, 1.0);
    if lane != LANE_MPE_PITCH {
        return norm;
    }
    let cents = (norm - 0.5) * 2.0 * range;
    if cents.abs() < range * 0.015 { 0.0 } else { cents.round() }
}

/// The lane's value without a curve.
pub fn base(lane: i32, n: &Note) -> f32 {
    match lane {
        LANE_MPE_PITCH => 0.0,
        LANE_MPE_SLIDE => n.mod_x,
        _ => pressure_of_mod_y(n.mod_y),
    }
}

/// The pitch lane's half range: ±12 st, or ±24 / ±48 when a shown note's curve goes further.
pub fn pitch_range(notes: &[Note], shown: &[usize]) -> f32 {
    let mut reach = 0.0f32;
    for &i in shown {
        if let Some(c) = notes[i].curves.get() {
            for p in c.lane(NoteCurveLane::Pitch) {
                reach = reach.max(p.value.abs());
            }
        }
    }
    if reach <= 1200.0 { 1200.0 } else if reach <= 2400.0 { 2400.0 } else { notecurves::MAX_PITCH_CENTS }
}

/// Velocity / Release Velocity lane values, and their setters (whole 1/127 steps, as Live's).
pub fn value_lane_value(lane: i32, n: &Note) -> f32 {
    if lane == LANE_RELEASE { n.release } else { n.velocity }
}

pub fn set_value_lane_value(lane: i32, n: &mut Note, v: f32) {
    let v = (v.clamp(0.0, 1.0) * 127.0).round() / 127.0;
    if lane == LANE_RELEASE {
        n.release = v;
    } else {
        n.velocity = v.max(1.0 / 127.0);
    }
}

/// The note an MPE lane edits at `tick`: a selected one first, else the latest started covering it
/// (the component's `mpeNoteAt`, on pattern indices; `shown` is the channel's notes).
pub fn note_at_tick(pattern: &Pattern, shown: &[usize], selected: &[usize], tick: f64) -> Option<usize> {
    let covering = |i: usize| {
        let n = &pattern.notes[i];
        tick >= n.start as f64 && tick < (n.start + n.length) as f64
    };
    if let Some(&i) = selected.iter().rev().find(|&&i| covering(i)) {
        return Some(i);
    }
    shown.iter().copied().filter(|&i| covering(i)).max_by_key(|&i| pattern.notes[i].start)
}

/// The queue of curve points of `note` in `lane` as drawn in a lane of `area_bottom`/`area_height`
/// px: points beyond the note's end are not drawn (nor hit).
pub fn lane_points(note: &Note, lane: NoteCurveLane, tick_to_x: impl Fn(f64) -> f64, start_tick: i64, area_bottom: f32, area_height: i32, range: f32) -> (Vec<Px>, Vec<Px>) {
    let lane_id = LANE_MPE_PITCH + lane as i32;
    let usable = (area_height as f32 - 8.0).max(1.0);
    let y_of = |v: f32| area_bottom - 2.0 - usable * norm(lane_id, v, range);
    let x0 = tick_to_x(start_tick as f64) as f32;
    let x1 = tick_to_x((start_tick + note.length) as f64) as f32;
    let (mut points, mut line) = (Vec::new(), Vec::new());
    if let Some(c) = note.curves.get() {
        let q = c.lane(lane);
        if !q.is_empty() {
            line.push(Px { x: x0, y: y_of(q[0].value) });
            for k in q {
                if k.tick as f64 > note.length as f64 {
                    break;
                }
                let px = Px { x: tick_to_x(start_tick as f64 + k.tick as f64) as f32, y: y_of(k.value) };
                points.push(px);
                line.push(px);
            }
            line.push(Px { x: x1, y: y_of(c.value_at(lane, note.length as f64, base(lane_id, note))) });
            return (points, line);
        }
    }
    let b = base(lane_id, note);
    line = vec![Px { x: x0, y: y_of(b) }, Px { x: x1, y: y_of(b) }];
    (points, line)
}

// ---- gestures on a pattern ---------------------------------------------------------------------

/// A click on a selected note adds a pitch point there at the curve's value; returns its index.
pub fn add_pitch_point_at(pattern: &mut Pattern, index: usize, tick_in_note: f64) -> i32 {
    let n = &mut pattern.notes[index];
    let tick = tick_in_note.clamp(0.0, n.length as f64);
    let v = n.curves.get().map(|c| c.value_at(NoteCurveLane::Pitch, tick, 0.0)).unwrap_or(0.0);
    notecurves::add_point(&mut n.curves, NoteCurveLane::Pitch, tick, v, 0.0)
}

/// Drags a pitch point by `dy` px (whole semitones, or cents when `fine`).
pub fn drag_pitch_point(pattern: &mut Pattern, index: usize, point: i32, start_cents: f32, dy: f32, row_height: f32, fine: bool) {
    let v = bend_cents(start_cents, dy, row_height, fine);
    let n = &mut pattern.notes[index];
    let tick = n.curves.get().and_then(|c| c.lane(NoteCurveLane::Pitch).get(point as usize)).map(|p| p.tick as f64).unwrap_or(0.0);
    notecurves::move_point(&mut n.curves, NoteCurveLane::Pitch, point, tick, v);
}

pub fn remove_pitch_point(pattern: &mut Pattern, index: usize, point: i32) {
    notecurves::remove_point(&mut pattern.notes[index].curves, NoteCurveLane::Pitch, point);
}

/// The pitch point under a point (px), among the selected notes with curves; (-1, -1) when none.
pub fn pitch_point_at(pattern: &Pattern, selected: &[usize], mouse: Px, tick_to_x: impl Fn(f64) -> f64, key_y: impl Fn(&Note) -> f32, row_height: f32) -> (i32, i32) {
    for &i in selected {
        let n = &pattern.notes[i];
        let Some(c) = n.curves.get() else { continue };
        let centre = key_y(n) + row_height * 0.5;
        let points: Vec<Px> = c
            .lane(NoteCurveLane::Pitch)
            .iter()
            .filter(|k| k.tick as f64 <= n.length as f64)
            .map(|k| Px { x: tick_to_x(n.start as f64 + k.tick as f64) as f32, y: centre - (n.fine_pitch + k.value) / 100.0 * row_height })
            .collect();
        let hit = hit_test(&points, &[], 0.0, 0.0, mouse);
        if hit.hit == Hit::Point {
            return (i as i32, hit.index);
        }
    }
    (-1, -1)
}

/// Adds a breakpoint on a lane's line at `tick_in_note` with `value` (clamped by the curve law).
pub fn add_lane_point(pattern: &mut Pattern, index: usize, lane: NoteCurveLane, tick_in_note: f64, value: f32) -> i32 {
    let n = &mut pattern.notes[index];
    let b = base(LANE_MPE_PITCH + lane as i32, n);
    notecurves::add_point(&mut n.curves, lane, tick_in_note.clamp(0.0, n.length as f64), value, b)
}

/// The ghost text over a lane's line: Slide reads as a CC74 value, the others as 0..127.
pub fn ghost_text(lane: i32, v: f32) -> i32 {
    if lane == LANE_MPE_SLIDE {
        timbre_of_mod_x(v)
    } else {
        (v * 127.0).round().clamp(0.0, 127.0) as i32
    }
}

// ---- the PianoRoll's MPE tab state --------------------------------------------------------------

impl PianoRoll {
    /// Switches the MPE tab (the dock's stacked lanes); leaving it restores the compact lane height.
    pub fn set_mpe_view(&mut self, on: bool) {
        crate::layouts::set_mpe_view(self, on);
    }

    pub fn set_mpe_lanes(&mut self, set: LaneSet) {
        self.mpe_shown_lanes = lanes_or_default(set);
    }

    /// The lanes shown now: (top, height, lane id) stacked over the footer. Empty outside the MPE tab.
    pub fn mpe_lane_areas(&self) -> Vec<(i32, i32, i32)> {
        crate::layouts::mpe_lane_areas(self)
    }

    /// The lane id under `y` in the MPE tab (0 = none / the footer).
    pub fn mpe_lane_at(&self, y: i32) -> i32 {
        self.mpe_lane_areas().iter().find(|&&(top, h, _)| y >= top && y < top + h).map(|a| a.2).unwrap_or(0)
    }

    /// Toggles a lane in the "Show Lane:" menu; the focused lane follows (the last shown stays focused).
    pub fn toggle_mpe_lane(&mut self, lane: MpeLane) {
        self.mpe_shown_lanes = toggled(self.mpe_shown_lanes, lane);
        let id = lane.lane_id();
        if shows(self.mpe_shown_lanes, lane) {
            self.mpe_focus_lane = id;
        } else if self.mpe_focus_lane == id {
            if let Some(last) = shown_lanes(self.mpe_shown_lanes).last() {
                self.mpe_focus_lane = last.lane_id();
            }
        }
    }

    pub fn mpe_focus_lane_name(&self) -> &'static str {
        match self.mpe_focus_lane {
            LANE_MPE_SLIDE => "Slide",
            LANE_RELEASE => "Release Velocity",
            LANE_VELOCITY => "Velocity",
            _ => "Pressure",
        }
    }

    /// The bottom lane's property as a lane id (for the value lanes of the MPE tab).
    pub fn lane_property_id(p: LaneProperty) -> i32 {
        crate::layouts::lane_id(p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::notecurves::NoteCurveLane as CL;

    fn pat() -> Pattern {
        let mut p = Pattern::default();
        for (i, key) in [60, 64, 67].iter().enumerate() {
            p.notes.push(Note { start: i as i64 * 480, length: 240, key: *key, ..Default::default() });
        }
        p
    }

    #[test]
    fn lanes_menu_and_layout() {
        // tests/Livefix190jdBTests.inc livefix190jd_mpe_tab_lanes
        assert!(shows(DEFAULT_LANES, MpeLane::Slide) && shows(DEFAULT_LANES, MpeLane::Pressure));
        assert!(!shows(DEFAULT_LANES, MpeLane::Velocity));
        assert_eq!(count_of(DEFAULT_LANES), 2);
        let mut set = toggled(DEFAULT_LANES, MpeLane::ReleaseVelocity);
        set = toggled(set, MpeLane::Velocity);
        assert_eq!(shown_lanes(set), MpeLane::ALL.to_vec());
        set = toggled(toggled(toggled(set, MpeLane::Slide), MpeLane::Pressure), MpeLane::Velocity);
        assert_eq!(set, MpeLane::ReleaseVelocity.bit());
        assert_eq!(toggled(set, MpeLane::ReleaseVelocity), set); // the last shown stays
        assert_eq!(area_height(2, 600), 2 * 40 + FOOTER_HEIGHT);
        assert_eq!(area_height(4, 600), 4 * 40 + FOOTER_HEIGHT);
        assert_eq!(area_height(4, 200), 4 * 22 + FOOTER_HEIGHT);
        assert_eq!(area_height(2, 150), 75);
        assert_eq!(lanes_or_default(0), DEFAULT_LANES);
    }

    #[test]
    fn lane_hits() {
        // livefix190jd_mpe_tab_hits
        let points = [Px { x: 100.0, y: 50.0 }, Px { x: 150.0, y: 30.0 }];
        let line = [Px { x: 100.0, y: 50.0 }, Px { x: 100.0, y: 50.0 }, Px { x: 150.0, y: 30.0 }, Px { x: 200.0, y: 30.0 }];
        let r = hit_test(&points, &line, 100.0, 200.0, Px { x: 151.0, y: 33.0 });
        assert_eq!((r.hit, r.index), (Hit::Point, 1));
        let r = hit_test(&points, &line, 100.0, 200.0, Px { x: 125.0, y: 41.0 });
        assert_eq!(r.hit, Hit::Line);
        assert!((r.line_y - 40.0).abs() < 0.01);
        assert_eq!(hit_test(&points, &line, 100.0, 200.0, Px { x: 125.0, y: 60.0 }).hit, Hit::None);
        assert_eq!(hit_test(&points, &line, 100.0, 200.0, Px { x: 220.0, y: 30.0 }).hit, Hit::None);
        let r = hit_test(&points, &line, 100.0, 200.0, Px { x: 190.0, y: 28.0 });
        assert_eq!(r.hit, Hit::Line);
        assert!((r.line_y - 30.0).abs() < 0.01);
        let r = hit_test(&[], &[Px { x: 100.0, y: 70.0 }, Px { x: 200.0, y: 70.0 }], 100.0, 200.0, Px { x: 160.0, y: 73.0 });
        assert_eq!(r.hit, Hit::Line);
        assert!((r.line_y - 70.0).abs() < 0.01);
    }

    #[test]
    fn bend_and_pitch_points() {
        // livefix190jd_mpe_tab_pitch_on_notes
        assert_eq!(bend_cents(0.0, 0.0, 14.0, false), 0.0);
        assert_eq!(bend_cents(0.0, -14.0, 14.0, false), 100.0);
        assert_eq!(bend_cents(0.0, -20.0, 14.0, false), 100.0);
        assert_eq!(bend_cents(0.0, -22.0, 14.0, false), 200.0);
        assert_eq!(bend_cents(0.0, 70.0, 14.0, false), -500.0);
        assert_eq!(bend_cents(0.0, -7.0, 14.0, true), 50.0);
        assert_eq!(bend_cents(0.0, -14.0 * 60.0, 14.0, false), 4800.0);

        let mut p = pat();
        let added = add_pitch_point_at(&mut p, 0, 480.0); // clamped to the note's length... see below
        assert!(added >= 0);
        let at_end = add_pitch_point_at(&mut p, 1, 120.0);
        drag_pitch_point(&mut p, 1, at_end, 0.0, -28.0, 14.0, false);
        let c = p.notes[1].curves.get().unwrap();
        assert_eq!(c.lane(CL::Pitch)[at_end as usize].value, 200.0);
        assert_eq!(c.value_at(CL::Pitch, 60.0, 0.0), 100.0);
        remove_pitch_point(&mut p, 1, at_end);
        assert_eq!(p.notes[1].curves.get().unwrap().lane(CL::Pitch).len(), 1);
        let _ = p;
    }

    #[test]
    fn norms_bases_and_ranges() {
        let n = Note { mod_x: 0.25, mod_y: 0.75, ..Default::default() };
        assert_eq!(base(LANE_MPE_PITCH, &n), 0.0);
        assert_eq!(base(LANE_MPE_SLIDE, &n), 0.25);
        assert!((base(LANE_MPE_PRESSURE, &n) - 0.5).abs() < 1e-6);
        assert_eq!(norm(LANE_MPE_PITCH, 1200.0, 1200.0), 1.0);
        assert_eq!(norm(LANE_MPE_PITCH, -1200.0, 1200.0), 0.0);
        assert_eq!(value(LANE_MPE_PITCH, 0.5, 1200.0), 0.0);
        assert_eq!(value(LANE_MPE_PITCH, 0.75, 1200.0), 600.0);
        assert_eq!(value(LANE_MPE_SLIDE, 0.25, 1200.0), 0.25);
        assert_eq!(timbre_of_mod_x(0.5), 64);
        assert_eq!(timbre_of_mod_x(0.0), 0);
        assert_eq!(timbre_of_mod_x(1.0), 127);
        assert!((pressure_of_mod_y(0.5)).abs() < 1e-6);
        assert!((pressure_of_mod_y(1.0) - 1.0).abs() < 1e-6);

        let mut p = pat();
        assert_eq!(pitch_range(&p.notes.iter().cloned().collect::<Vec<_>>(), &[0, 1, 2]), 1200.0);
        add_pitch_point_at(&mut p, 0, 10.0);
        let n0 = &mut p.notes[0];
        notecurves::move_point(&mut n0.curves, CL::Pitch, 1, 10.0, 2400.0);
        let all: Vec<Note> = p.notes.iter().cloned().collect();
        assert_eq!(pitch_range(&all, &[0]), 2400.0);
        let all2: Vec<Note> = p.notes.iter().cloned().collect();
        let _ = all2;
        // value lanes: whole steps, velocity keeps at least 1/127
        let mut m = Note::default();
        set_value_lane_value(LANE_VELOCITY, &mut m, 0.0);
        assert!((m.velocity - 1.0 / 127.0).abs() < 1e-6);
        set_value_lane_value(LANE_VELOCITY, &mut m, 0.5);
        assert!((m.velocity - 64.0 / 127.0).abs() < 1e-6);
        set_value_lane_value(LANE_RELEASE, &mut m, 0.0);
        assert_eq!(m.release, 0.0);
        assert_eq!(value_lane_value(LANE_RELEASE, &m), 0.0);
        assert_eq!(ghost_text(LANE_MPE_SLIDE, 0.5), 64);
        assert_eq!(ghost_text(LANE_MPE_PRESSURE, 0.5), 64);
    }

    #[test]
    fn lane_points_no_curve_is_flat_base_line() {
        let n = Note { length: 240, ..Default::default() };
        let (pts, line) = lane_points(&n, CL::Pressure, |t| t * 0.1, 0, 100.0, 40, 1200.0);
        assert!(pts.is_empty());
        assert_eq!(line.len(), 2);
        assert!((line[0].x - 0.0).abs() < 1e-4);
        assert!((line[1].x - 24.0).abs() < 1e-4);
        assert!((line[0].y - line[1].y).abs() < 1e-4);
        // base pressure (mod_y default 0.5) maps to 0.0 pressure
        assert!((line[0].y - (100.0 - 2.0)).abs() < 0.1);
    }

    #[test]
    fn note_at_tick_prefers_selected_then_latest() {
        let mut p = pat();
        p.notes.push(Note { start: 100, length: 400, key: 72, ..Default::default() });
        let shown = vec![0, 1, 2, 3];
        assert_eq!(note_at_tick(&p, &shown, &[0], 150.0), Some(0)); // selected first
        assert_eq!(note_at_tick(&p, &shown, &[], 150.0), Some(3)); // latest started covering
        assert_eq!(note_at_tick(&p, &shown, &[], 5000.0), None);
        let pitch = add_lane_point(&mut p, 2, CL::Pressure, 30.0, 0.75);
        assert!(pitch >= 0);
        assert_eq!(p.notes[2].curves.get().unwrap().value_at(CL::Pressure, 30.0, 0.0), 0.75);
    }
}

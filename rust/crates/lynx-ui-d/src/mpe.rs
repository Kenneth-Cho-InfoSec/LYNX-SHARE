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
    let v = if mod_y.is_finite() { (mod_y - 0.5) * 2.0 } else { 0.0 };
    v.clamp(0.0, 1.0)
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

// ---- MPE input / output (core/Mpe.h) ----------------------------------------------------------

/// The controller side of MPE: a member channel's MIDI in, one member channel per note out, and the
/// laws between MIDI values and the piano roll's per-note data.
pub mod input {
    pub const MAX_MEMBERS: i32 = 15;
    /// Semitones, the specification's default for member channels.
    pub const DEFAULT_BEND_RANGE: f32 = 48.0;

    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Zone {
        pub on: bool,
        /// Member channels 2 … 1 + members.
        pub members: i32,
        /// Per-note pitch bend range (semitones).
        pub bend_range: f32,
    }

    impl Default for Zone {
        fn default() -> Self {
            Self { on: false, members: MAX_MEMBERS, bend_range: DEFAULT_BEND_RANGE }
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Expr {
        Pitch,
        Timbre,
        Pressure,
    }

    // ---- the laws ----

    pub fn bend_cents(bend14: i32, range_semitones: f32) -> f32 {
        let v = bend14.clamp(0, 16383) - 8192;
        // (the top of the wheel is 8191: it reaches the full range, as the bottom does)
        (if v >= 0 { v as f32 / 8191.0 } else { v as f32 / 8192.0 }) * range_semitones * 100.0
    }

    pub fn bend_value(cents: f32, range_semitones: f32) -> i32 {
        if !cents.is_finite() || range_semitones <= 0.0 {
            return 8192;
        }
        let x = (cents / (range_semitones * 100.0)).clamp(-1.0, 1.0);
        8192 + (if x >= 0.0 { x * 8191.0 } else { x * 8192.0 }).round() as i32
    }

    /// CC 74: 64 is the centre, Mod X 0.5.
    pub fn mod_x_of_timbre(cc: i32) -> f32 {
        let v = cc.clamp(0, 127);
        if v >= 64 { 0.5 + (v - 64) as f32 / 126.0 } else { v as f32 / 128.0 }
    }

    /// Pressure 0..1 <-> Mod Y 0.5..1 (a note nobody pressed keeps the neutral Mod Y).
    pub fn mod_y_of_pressure(pressure: f32) -> f32 {
        0.5 + 0.5 * pressure.clamp(0.0, 1.0)
    }

    /// The piano roll's fine pitch holds −120 … +120 cents.
    pub fn fine_pitch_of_cents(cents: f32) -> f32 {
        if cents.is_finite() { cents.clamp(-120.0, 120.0) } else { 0.0 }
    }

    pub use super::{pressure_of_mod_y, timbre_of_mod_x};

    // ---- input ----

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum InEventType {
        /// Not the zone's per-note data: handle the message as an ordinary one.
        Plain,
        NoteOn,
        NoteOff,
        /// A sounding note's expression changed.
        Expr,
    }

    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct InEvent {
        pub kind: InEventType,
        /// The MIDI channel, 0-based.
        pub channel: i32,
        pub key: i32,
        /// The note's velocity, or its release velocity.
        pub velocity: f32,
        pub expr: Expr,
        pub value: f32,
        pub cents: f32,
        pub timbre: f32,
        pub pressure: f32,
    }

    impl Default for InEvent {
        fn default() -> Self {
            Self {
                kind: InEventType::Plain,
                channel: 0,
                key: 60,
                velocity: 0.0,
                expr: Expr::Pitch,
                value: 0.0,
                cents: 0.0,
                timbre: 0.5,
                pressure: 0.0,
            }
        }
    }

    #[derive(Clone, Copy, Debug, Default)]
    struct Sounding {
        key: u8,
        cents: f32,
        timbre: f32,
        peak: f32,
    }

    #[derive(Clone, Copy, Debug)]
    struct Channel {
        bend: u16,
        timbre: f32,
        pressure: f32,
        rpn_msb: u8,
        rpn_lsb: u8,
        count: i32,
        notes: [Sounding; Input::MAX_PER_CHANNEL],
    }

    impl Default for Channel {
        fn default() -> Self {
            Self {
                bend: 8192,
                timbre: 0.5,
                pressure: 0.0,
                rpn_msb: 127,
                rpn_lsb: 127,
                count: 0,
                notes: [Sounding { key: 0, cents: 0.0, timbre: 0.5, peak: 0.0 }; Input::MAX_PER_CHANNEL],
            }
        }
    }

    /// A controller's MIDI -> note ons / offs with their expression, and expression changes per
    /// sounding note.
    #[derive(Clone, Debug, Default)]
    pub struct Input {
        zone: Zone,
        channels: [Channel; 16],
    }

    impl Input {
        /// Notes sounding on one member channel.
        pub const MAX_PER_CHANNEL: usize = 8;

        pub fn set_zone(&mut self, z: Zone) {
            self.zone = z;
            self.zone.members = self.zone.members.clamp(1, MAX_MEMBERS);
            self.zone.bend_range = self.zone.bend_range.clamp(1.0, 96.0);
        }

        pub fn current_zone(&self) -> Zone {
            self.zone
        }

        pub fn reset(&mut self) {
            self.channels = [Channel::default(); 16];
        }

        fn member(&self, ch: i32) -> bool {
            ch >= 1 && ch <= self.zone.members
        }

        fn plain() -> Vec<InEvent> {
            vec![InEvent::default()]
        }

        fn cents(c: &Channel, zone: &Zone) -> f32 {
            bend_cents(c.bend as i32, zone.bend_range)
        }

        /// The RPN messages the zone reads: 6 on the master channel = its member count, 0 on a member
        /// channel = the per-note bend range. `Some` = handled (possibly with no event).
        fn rpn(&mut self, ch: usize, d1: i32, d2: i32) -> Option<Vec<InEvent>> {
            let member = self.member(ch as i32);
            let c = &mut self.channels[ch];
            let (mut msb, mut lsb) = (c.rpn_msb, c.rpn_lsb);
            match d1 {
                101 => {
                    msb = d2 as u8;
                    c.rpn_msb = msb;
                }
                100 => {
                    lsb = d2 as u8;
                    c.rpn_lsb = lsb;
                }
                _ => {}
            }
            if d1 == 6 && msb == 0 && lsb == 6 && ch == 0 {
                if d2 >= 1 && d2 <= MAX_MEMBERS {
                    self.zone.members = d2;
                }
                return Some(Vec::new());
            }
            if d1 == 6 && msb == 0 && lsb == 0 && member {
                if d2 >= 1 {
                    self.zone.bend_range = d2.min(96) as f32;
                }
                return Some(Vec::new());
            }
            if member || (ch == 0 && msb == 0 && lsb == 6) {
                return Some(Vec::new());
            }
            Some(Self::plain())
        }

        fn remove(c: &mut Channel, key: i32) {
            for i in 0..c.count as usize {
                if c.notes[i].key as i32 == key {
                    for k in i + 1..c.count as usize {
                        c.notes[k - 1] = c.notes[k];
                    }
                    c.count -= 1;
                    return;
                }
            }
        }

        fn each(c: &mut Channel, ch: i32, expr: Expr, value: f32, only_key: i32) -> Vec<InEvent> {
            let mut out = Vec::new();
            for i in 0..c.count as usize {
                let s = &mut c.notes[i];
                if only_key >= 0 && s.key as i32 != only_key {
                    continue;
                }
                if expr == Expr::Pressure {
                    s.peak = s.peak.max(value);
                }
                out.push(InEvent {
                    kind: InEventType::Expr,
                    channel: ch,
                    key: s.key as i32,
                    expr,
                    value,
                    ..InEvent::default()
                });
            }
            out
        }

        /// One channel voice message (status + data). An empty result = the message was the zone's
        /// own configuration, or changed nothing that sounds.
        pub fn feed(&mut self, bytes: &[u8]) -> Vec<InEvent> {
            if bytes.len() < 2 || bytes[0] < 0x80 || bytes[0] >= 0xf0 {
                return Self::plain();
            }
            let status = bytes[0] & 0xf0;
            let ch = (bytes[0] & 0x0f) as usize;
            let d1 = (bytes[1] & 0x7f) as i32;
            let d2 = if bytes.len() > 2 { (bytes[2] & 0x7f) as i32 } else { 0 };
            if !self.zone.on {
                return Self::plain();
            }
            if status == 0xb0 && matches!(d1, 101 | 100 | 6 | 38) {
                if let Some(events) = self.rpn(ch, d1, d2) {
                    return events;
                }
            }
            if !self.member(ch as i32) {
                return Self::plain();
            }
            let zone = self.zone;
            let c = &mut self.channels[ch];
            match status {
                0x90 if d2 > 0 => {
                    Self::remove(c, d1); // (a note struck again without its off)
                    if c.count as usize == Self::MAX_PER_CHANNEL {
                        let key = c.notes[0].key as i32;
                        Self::remove(c, key);
                    }
                    let n = Sounding { key: d1 as u8, cents: Self::cents(c, &zone), timbre: c.timbre, peak: c.pressure };
                    c.notes[c.count as usize] = n;
                    c.count += 1;
                    vec![InEvent {
                        kind: InEventType::NoteOn,
                        channel: ch as i32,
                        key: d1,
                        velocity: d2 as f32 / 127.0,
                        cents: n.cents,
                        timbre: n.timbre,
                        pressure: n.peak,
                        ..InEvent::default()
                    }]
                }
                0x90 | 0x80 => {
                    let mut e = InEvent {
                        kind: InEventType::NoteOff,
                        channel: ch as i32,
                        key: d1,
                        velocity: if status == 0x80 { d2 as f32 / 127.0 } else { 0.0 },
                        ..InEvent::default()
                    };
                    for i in 0..c.count as usize {
                        if c.notes[i].key as i32 == d1 {
                            e.cents = c.notes[i].cents;
                            e.timbre = c.notes[i].timbre;
                            e.pressure = c.notes[i].peak;
                        }
                    }
                    Self::remove(c, d1);
                    vec![e]
                }
                0xe0 => {
                    c.bend = (d1 | (d2 << 7)) as u16;
                    let value = Self::cents(c, &zone);
                    Self::each(c, ch as i32, Expr::Pitch, value, -1)
                }
                0xd0 => {
                    c.pressure = d1 as f32 / 127.0;
                    let value = c.pressure;
                    Self::each(c, ch as i32, Expr::Pressure, value, -1)
                }
                0xa0 => {
                    // (polyphonic key pressure: that key alone)
                    Self::each(c, ch as i32, Expr::Pressure, d2 as f32 / 127.0, d1)
                }
                0xb0 if d1 == 74 => {
                    c.timbre = mod_x_of_timbre(d2);
                    let value = c.timbre;
                    Self::each(c, ch as i32, Expr::Timbre, value, -1)
                }
                _ => Self::plain(),
            }
        }
    }

    // ---- output: one member channel per note ----

    #[derive(Clone, Copy, Debug, Default)]
    struct Key {
        channels: [u8; 4],
        count: i32,
    }

    /// Notes going out to a hosted plugin: one member channel per note (channel rotation).
    #[derive(Clone, Debug)]
    pub struct Allocator {
        members: i32,
        counts: [i32; 16],
        released: [u32; 16],
        keys: [Key; 128],
        clock: u32,
    }

    impl Default for Allocator {
        fn default() -> Self {
            Self { members: MAX_MEMBERS, counts: [0; 16], released: [0; 16], keys: [Key::default(); 128], clock: 0 }
        }
    }

    impl Allocator {
        pub fn set_members(&mut self, n: i32) {
            self.members = n.clamp(1, MAX_MEMBERS);
        }

        pub fn reset(&mut self) {
            self.counts = [0; 16];
            self.released = [0; 16];
            self.keys = [Key::default(); 128];
            self.clock = 0;
        }

        /// The member channel (1 … members, 0-based MIDI channel) the note goes out on: a free one, the
        /// longest released first; with every channel busy, the one with the fewest notes.
        pub fn note_on(&mut self, key: i32) -> i32 {
            let mut best = 1;
            for ch in 2..=self.members as usize {
                let a = self.counts[ch];
                let b = self.counts[best as usize];
                if a < b || (a == b && self.released[ch] < self.released[best as usize]) {
                    best = ch as i32;
                }
            }
            self.counts[best as usize] += 1;
            self.clock = self.clock.wrapping_add(1);
            self.released[best as usize] = self.clock; // (a busy channel counts as just used)
            let k = &mut self.keys[key.clamp(0, 127) as usize];
            if (k.count as usize) < k.channels.len() {
                k.channels[k.count as usize] = best as u8;
                k.count += 1;
            }
            best
        }

        /// The channel the key's oldest note went out on (−1 = none sounds): its note off goes there.
        pub fn note_off(&mut self, key: i32) -> i32 {
            let k = &mut self.keys[key.clamp(0, 127) as usize];
            if k.count == 0 {
                return -1;
            }
            let ch = k.channels[0] as i32;
            for i in 1..k.count as usize {
                k.channels[i - 1] = k.channels[i];
            }
            k.count -= 1;
            self.counts[ch as usize] = (self.counts[ch as usize] - 1).max(0);
            self.clock = self.clock.wrapping_add(1);
            self.released[ch as usize] = self.clock;
            ch
        }

        /// The channel of the key's newest sounding note (−1 = none).
        pub fn channel_of(&self, key: i32) -> i32 {
            let k = &self.keys[key.clamp(0, 127) as usize];
            if k.count > 0 { k.channels[k.count as usize - 1] as i32 } else { -1 }
        }

        pub fn sounding(&self, channel: i32) -> i32 {
            self.counts[channel.clamp(0, 15) as usize]
        }
    }

    /// The messages that tell a plugin about the zone, before its first note: the MPE Configuration
    /// Message on the master channel, then the per-note bend range (RPN 0) on each member channel.
    pub fn zone_setup(members: i32, bend_range: i32, mut emit: impl FnMut(i32, i32, i32)) {
        let members = members.clamp(1, MAX_MEMBERS);
        let bend_range = bend_range.clamp(1, 96);
        emit(0xb0, 101, 0);
        emit(0xb0, 100, 6);
        emit(0xb0, 6, members);
        for ch in 1..=members {
            emit(0xb0 | ch, 101, 0);
            emit(0xb0 | ch, 100, 0);
            emit(0xb0 | ch, 6, bend_range);
            emit(0xb0 | ch, 38, 0);
        }
    }

    /// A member channel's MIDI as a note expression for every note on it (CLAP: tuning in
    /// semitones, brightness 0..1, pressure 0..1).
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub struct NoteExpression {
        pub expr: Expr,
        pub channel: i32,
        /// Pitch: semitones.
        pub value: f64,
    }

    impl Default for Expr {
        fn default() -> Self {
            Expr::Pitch
        }
    }

    pub fn to_note_expression(bytes: &[u8], bend_range: f32) -> Option<NoteExpression> {
        if bytes.len() < 2 || bytes[0] & 0x0f == 0 {
            return None;
        }
        let mut out = NoteExpression { channel: (bytes[0] & 0x0f) as i32, ..Default::default() };
        match bytes[0] & 0xf0 {
            0xe0 => {
                if bytes.len() < 3 {
                    return None;
                }
                out.expr = Expr::Pitch;
                let bend = (bytes[1] & 0x7f) as i32 | ((bytes[2] & 0x7f) as i32) << 7;
                out.value = bend_cents(bend, bend_range) as f64 / 100.0;
                Some(out)
            }
            0xd0 => {
                out.expr = Expr::Pressure;
                out.value = (bytes[1] & 0x7f) as f64 / 127.0;
                Some(out)
            }
            0xb0 => {
                if bytes.len() < 3 || bytes[1] & 0x7f != 74 {
                    return None;
                }
                out.expr = Expr::Timbre;
                out.value = (bytes[2] & 0x7f) as f64 / 127.0;
                Some(out)
            }
            _ => None,
        }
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

    fn near(a: f32, b: f32, tolerance: f32) -> bool {
        (a - b).abs() <= tolerance
    }

    // tests/Mpe190bbTests.inc: mpe190bb_laws_bend_timbre_pressure
    #[test]
    fn mpe_laws_bend_timbre_pressure() {
        use input::{bend_cents, bend_value, fine_pitch_of_cents, mod_x_of_timbre, mod_y_of_pressure, timbre_of_mod_x};
        assert_eq!(bend_cents(8192, 48.0), 0.0);
        assert!(near(bend_cents(16383, 48.0), 4800.0, 0.01) && near(bend_cents(0, 48.0), -4800.0, 0.01));
        assert!(near(bend_cents(16383, 2.0), 200.0, 0.01));
        for cents in [-4800.0f32, -1234.0, -50.0, 0.0, 33.0, 700.0, 4800.0] {
            assert!(near(bend_cents(bend_value(cents, 48.0), 48.0), cents, 0.6)); // (14 bits over 96 semitones: 0.59 c steps)
        }
        assert_eq!(bend_value(99999.0, 48.0), 16383);
        assert_eq!(bend_value(-99999.0, 48.0), 0);
        assert_eq!(bend_value(f32::NAN, 48.0), 8192);
        // CC 74: 64 is the centre = Mod X 0.5 (a note nobody touched keeps the piano roll's default)
        assert_eq!(mod_x_of_timbre(64), 0.5);
        assert_eq!(mod_x_of_timbre(0), 0.0);
        assert_eq!(mod_x_of_timbre(127), 1.0);
        for cc in 0..128 {
            assert_eq!(timbre_of_mod_x(mod_x_of_timbre(cc)), cc);
        }
        assert_eq!(timbre_of_mod_x(0.5), 64);
        // pressure: none = Mod Y 0.5 (the default), full = 1; Mod Y under 0.5 sends none
        assert_eq!(mod_y_of_pressure(0.0), 0.5);
        assert_eq!(mod_y_of_pressure(1.0), 1.0);
        assert_eq!(pressure_of_mod_y(0.5), 0.0);
        assert_eq!(pressure_of_mod_y(0.2), 0.0);
        assert!(near(pressure_of_mod_y(mod_y_of_pressure(0.37)), 0.37, 1.0e-6));
        assert_eq!(fine_pitch_of_cents(700.0), 120.0);
        assert_eq!(fine_pitch_of_cents(-700.0), -120.0);
        assert_eq!(fine_pitch_of_cents(35.0), 35.0);
    }

    fn feed(inp: &mut input::Input, bytes: &[u8]) -> Vec<input::InEvent> {
        inp.feed(bytes)
    }

    // tests/Mpe190bbTests.inc: mpe190bb_input_decodes_a_member_channels_notes
    #[test]
    fn mpe_input_decodes_a_member_channels_notes() {
        use input::{Expr, InEventType};
        let mut inp = input::Input::default();
        // off: every message is an ordinary one
        assert_eq!(feed(&mut inp, &[0x91, 60, 100])[0].kind, InEventType::Plain);
        inp.set_zone(input::Zone { on: true, members: 15, bend_range: 48.0 });

        // channel 2: the bend and the timbre come before the note on (as the specification asks), then the note
        assert!(feed(&mut inp, &[0xe1, 0x00, 0x50]).is_empty()); // 10240: +2048 of 8191 -> +1200.1 cents; nothing sounds yet
        assert!(feed(&mut inp, &[0xb1, 74, 127]).is_empty());
        let on = feed(&mut inp, &[0x91, 60, 100]);
        assert_eq!(on.len(), 1);
        assert_eq!(on[0].kind, InEventType::NoteOn);
        assert_eq!((on[0].key, on[0].channel), (60, 1));
        assert!(near(on[0].velocity, 100.0 / 127.0, 1e-6) && near(on[0].cents, 1200.15, 0.1));
        assert_eq!((on[0].timbre, on[0].pressure), (1.0, 0.0));

        // channel 3: another note with nothing sent before it: centre values
        let on = feed(&mut inp, &[0x92, 64, 80]);
        assert_eq!(on.len(), 1);
        assert_eq!(on[0].kind, InEventType::NoteOn);
        assert_eq!(on[0].cents, 0.0);
        assert_eq!(on[0].timbre, 0.5);

        // channel 2's pressure and bend move its note only
        let x = feed(&mut inp, &[0xd1, 96]);
        assert_eq!(x.len(), 1);
        assert_eq!((x[0].kind, x[0].expr, x[0].key), (InEventType::Expr, Expr::Pressure, 60));
        assert!(near(x[0].value, 96.0 / 127.0, 1e-6));
        feed(&mut inp, &[0xd1, 40]); // (the pressure falls again: the peak stays for the note's Mod Y)
        let x = feed(&mut inp, &[0xe1, 0x00, 0x30]); // 6144: −2048 / 8192 → −1200 cents
        assert_eq!(x.len(), 1);
        assert_eq!((x[0].expr, x[0].key), (Expr::Pitch, 60));
        assert!(near(x[0].value, -1200.0, 0.1));
        let x = feed(&mut inp, &[0xb2, 74, 0]);
        assert_eq!(x.len(), 1);
        assert_eq!((x[0].expr, x[0].key, x[0].value), (Expr::Timbre, 64, 0.0));

        // the master channel and other controllers are ordinary messages
        assert_eq!(feed(&mut inp, &[0xe0, 0x00, 0x60])[0].kind, InEventType::Plain);
        assert_eq!(feed(&mut inp, &[0x90, 48, 90])[0].kind, InEventType::Plain);
        assert_eq!(feed(&mut inp, &[0xb1, 1, 50])[0].kind, InEventType::Plain);
        assert_eq!(feed(&mut inp, &[0xb1, 64, 127])[0].kind, InEventType::Plain);

        // the note off carries what the note started with and its peak pressure
        let off = feed(&mut inp, &[0x81, 60, 64]);
        assert_eq!(off.len(), 1);
        assert_eq!((off[0].kind, off[0].key), (InEventType::NoteOff, 60));
        assert!(near(off[0].cents, 1200.15, 0.1) && off[0].timbre == 1.0 && near(off[0].pressure, 96.0 / 127.0, 1e-6));
        assert!(near(off[0].velocity, 64.0 / 127.0, 1e-6));
        let off = feed(&mut inp, &[0x92, 64, 0]); // (a note on with velocity 0 is a note off)
        assert_eq!(off.len(), 1);
        assert_eq!((off[0].kind, off[0].key, off[0].timbre), (InEventType::NoteOff, 64, 0.5));
        assert!(feed(&mut inp, &[0xd1, 100]).is_empty()); // nothing sounds on the channel any more

        // two notes on one channel share its bend; polyphonic key pressure is one key's
        feed(&mut inp, &[0xe4, 0x00, 0x40]);
        feed(&mut inp, &[0x94, 50, 100]);
        feed(&mut inp, &[0x94, 53, 100]);
        let x = feed(&mut inp, &[0xe4, 0x7f, 0x7f]);
        assert_eq!(x.len(), 2);
        assert_eq!((x[0].key, x[1].key), (50, 53));
        assert!(near(x[1].value, 4800.0, 0.1));
        let x = feed(&mut inp, &[0xa4, 53, 127]);
        assert_eq!(x.len(), 1);
        assert_eq!((x[0].key, x[0].expr, x[0].value), (53, Expr::Pressure, 1.0));
        assert_eq!(feed(&mut inp, &[0x84, 50, 0])[0].pressure, 0.0);
        assert_eq!(feed(&mut inp, &[0x84, 53, 0])[0].pressure, 1.0);
    }

    // tests/Mpe190bbTests.inc: mpe190bb_input_follows_the_zone_configuration
    #[test]
    fn mpe_input_follows_the_zone_configuration() {
        let mut inp = input::Input::default();
        inp.set_zone(input::Zone { on: true, members: 15, bend_range: 48.0 });
        // the per-note bend range (RPN 0 on a member channel): 24 semitones
        assert!(feed(&mut inp, &[0xb1, 101, 0]).is_empty());
        assert!(feed(&mut inp, &[0xb1, 100, 0]).is_empty());
        assert!(feed(&mut inp, &[0xb1, 6, 24]).is_empty());
        assert!(feed(&mut inp, &[0xb1, 38, 0]).is_empty());
        assert_eq!(inp.current_zone().bend_range, 24.0);
        feed(&mut inp, &[0xe3, 0x7f, 0x7f]);
        assert!(near(feed(&mut inp, &[0x93, 60, 100])[0].cents, 2400.0, 0.1));
        // the MPE Configuration Message on the master channel: 3 member channels (2 … 4)
        feed(&mut inp, &[0xb0, 101, 0]);
        assert!(feed(&mut inp, &[0xb0, 100, 6]).is_empty());
        assert!(feed(&mut inp, &[0xb0, 6, 3]).is_empty());
        assert_eq!(inp.current_zone().members, 3);
        assert_eq!(feed(&mut inp, &[0x93, 62, 100])[0].kind, input::InEventType::NoteOn);
        assert_eq!(feed(&mut inp, &[0x94, 62, 100])[0].kind, input::InEventType::Plain); // channel 5 is outside the zone now
        assert_eq!(feed(&mut inp, &[0xe4, 0, 0])[0].kind, input::InEventType::Plain);
        // the settings clamp
        inp.set_zone(input::Zone { on: true, members: 40, bend_range: 500.0 });
        assert_eq!(inp.current_zone().members, 15);
        assert_eq!(inp.current_zone().bend_range, 96.0);
        // malformed input never reads past what it was given
        let e = feed(&mut inp, &[0x91]);
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].kind, input::InEventType::Plain);
        let e = feed(&mut inp, &[0xf8]);
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].kind, input::InEventType::Plain);
    }

    // tests/Mpe190bbTests.inc: mpe190bb_allocator_gives_each_note_its_channel
    #[test]
    fn mpe_allocator_gives_each_note_its_channel() {
        use std::collections::BTreeSet;
        let mut a = input::Allocator::default();
        let mut used = BTreeSet::new();
        for k in 0..15 {
            used.insert(a.note_on(40 + k));
        }
        assert_eq!(used.len(), 15);
        assert_eq!(*used.iter().next().unwrap(), 1);
        assert_eq!(*used.iter().next_back().unwrap(), 15); // never the master channel (0)
        let shared = a.note_on(70); // a 16th note shares a channel
        assert!((1..=15).contains(&shared));
        assert_eq!(a.sounding(shared), 2);
        assert_eq!(a.note_off(70), shared);
        assert_eq!(a.sounding(shared), 1);
        // a note off goes to the channel its note on took; the channel released longest ago is taken first
        let c45 = a.channel_of(45);
        let c41 = a.channel_of(41);
        assert_eq!(a.note_off(45), c45);
        assert_eq!(a.note_off(41), c41);
        assert_eq!(a.channel_of(45), -1);
        assert_eq!(a.note_off(45), -1);
        assert_eq!(a.note_on(80), c45);
        assert_eq!(a.note_on(81), c41);
        // the same key twice: two channels, released oldest first
        a.reset();
        let first = a.note_on(60);
        let second = a.note_on(60);
        assert!(first != second);
        assert_eq!(a.channel_of(60), second);
        assert_eq!(a.note_off(60), first);
        assert_eq!(a.note_off(60), second);
        a.set_members(2);
        a.reset();
        assert_eq!(a.note_on(1), 1);
        assert_eq!(a.note_on(2), 2);
        assert_eq!(a.note_on(3), 1);
    }

    // tests/Mpe190bbTests.inc: mpe190bb_member_channel_messages_as_note_expressions
    #[test]
    fn mpe_member_channel_messages_as_note_expressions() {
        use input::{to_note_expression, Expr};
        let bend = [0xe2u8, 0x7f, 0x7f];
        let timbre = [0xb3u8, 74, 127];
        let pressure = [0xd4u8, 64];
        let x = to_note_expression(&bend, 48.0).unwrap();
        assert_eq!((x.expr, x.channel), (Expr::Pitch, 2));
        assert!((x.value - 48.0).abs() < 1.0e-3);
        let x = to_note_expression(&timbre, 48.0).unwrap();
        assert_eq!((x.expr, x.channel, x.value), (Expr::Timbre, 3, 1.0));
        let x = to_note_expression(&pressure, 48.0).unwrap();
        assert_eq!((x.expr, x.channel), (Expr::Pressure, 4));
        assert!((x.value - 64.0 / 127.0).abs() < 1.0e-9);
        // the master channel's and everything else stay MIDI
        assert!(to_note_expression(&[0xe0, 0, 0x40], 48.0).is_none());
        assert!(to_note_expression(&[0xb2, 1, 5], 48.0).is_none());
        assert!(to_note_expression(&[0x92, 60, 100], 48.0).is_none());
        // the zone's setup: the configuration message, then the bend range on each member channel
        let mut sent: Vec<[i32; 3]> = Vec::new();
        input::zone_setup(15, 48, |s, a, b| sent.push([s, a, b]));
        assert_eq!(sent.len(), 3 + 15 * 4);
        assert_eq!(sent[0], [0xb0, 101, 0]);
        assert_eq!(sent[1], [0xb0, 100, 6]);
        assert_eq!(sent[2], [0xb0, 6, 15]);
        assert_eq!(sent[5], [0xb1, 6, 48]);
        assert_eq!(*sent.last().unwrap(), [0xbf, 38, 0]);
        // … which an MPE input reads back
        let mut inp = input::Input::default();
        inp.set_zone(input::Zone { on: true, members: 4, bend_range: 12.0 });
        for m in &sent {
            feed(&mut inp, &[m[0] as u8, m[1] as u8, m[2] as u8]);
        }
        assert_eq!(inp.current_zone().members, 15);
        assert_eq!(inp.current_zone().bend_range, 48.0);
    }
}

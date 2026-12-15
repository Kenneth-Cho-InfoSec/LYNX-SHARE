//! Port of the point editing logic of `AutomationEditor` in `src/ui/AutomationUi.cpp`: which lane the editor edits
//! (the clip's points, or the LFO's amplitude points in LFO mode), the curve it evaluates there, the snap rules of a
//! click / right-click / drag, adding a point with FL's remembered mode and tension, the tension drag's memory, the
//! guarded delete and copy / paste, the dragged point's neighbour limit and locks, the whole-curve transforms, the
//! drawn LFO curve, the playhead over the clip under it and the LFO flag toggles. The JUCE component stays host glue.

use lynx_core::flcurve;
use lynx_core::song::automation::{
    automation_curve_at, erase_automation_point, insert_automation_point, set_automation_segment_tension, tempo_from_value,
    Automation, AutomationLfo, AutomationPoint,
};
use lynx_core::song::clip::{Clip, ClipKind};
use lynx_core::song::project::PlayMode;
use lynx_core::song::Song;
use lynx_platform::drag_song_watch::DragSongWatch;

use crate::automation::{point_value_text, PointMemory};

/// The points the editor edits: the LFO's amplitude points in LFO mode, else the clip's own.
pub fn edited_points(a: &Automation) -> &[AutomationPoint] {
    if a.lfo.on {
        &a.lfo.amp
    } else {
        a.points.vec()
    }
}

/// The same lane for writing.
pub fn edited_points_mut(a: &mut Automation) -> &mut Vec<AutomationPoint> {
    if a.lfo.on {
        &mut a.lfo.amp
    } else {
        a.points.edit()
    }
}

/// The curve at `tick` in the lane being edited (FL's `AutomationEditor::curveAt`).
pub fn curve_at(a: &Automation, tick: f64) -> f32 {
    automation_curve_at(edited_points(a), tick)
}

/// The hovered point's value text: the LFO's amplitude in LFO mode, else the target's own point text.
pub fn value_text(a: &Automation, v: f32) -> String {
    if a.lfo.on {
        format!("LFO amplitude {}%", (v * 100.0).round() as i32)
    } else {
        point_value_text(&a.target, v)
    }
}

/// The y of the drawn curve: the LFO alone around the middle (half the swing × the amplitude) in LFO mode, else the
/// clip's curve.
pub fn drawn_curve_y(a: &Automation, tick: f64) -> f32 {
    if a.lfo.on {
        0.5 + 0.25 * a.lfo.output(tick, tick)
    } else {
        curve_at(a, tick)
    }
}

/// A plain click adds a point: Shift turns snap off.
pub fn snap_add(tick: f64, shift: bool, ticks_per_step: i64) -> i64 {
    crate::editor::snap(tick, !shift, ticks_per_step)
}

/// A right-click adds a point: Alt turns snap off.
pub fn snap_menu_add(tick: f64, alt: bool, ticks_per_step: i64) -> i64 {
    crate::editor::snap(tick, !alt, ticks_per_step)
}

/// Dragging a point: Shift or Alt turns snap off.
pub fn snap_drag(tick: f64, shift: bool, alt: bool, ticks_per_step: i64) -> i64 {
    crate::editor::snap(tick, !shift && !alt, ticks_per_step)
}

/// The segment under `tick` (the point on its left holds the tension), or -1.
pub fn segment_at(points: &[AutomationPoint], tick: f64) -> i32 {
    for i in 0..points.len().saturating_sub(1) {
        if tick >= points[i].tick as f64 && tick < points[i + 1].tick as f64 {
            return i as i32;
        }
    }
    -1
}

/// FL's point memory takes the segment's mode (0 when it is not a menu mode) and tension.
pub fn remember_segment(memory: &mut PointMemory, p: &AutomationPoint) {
    memory.mode = if (p.mode as i32) < flcurve::MODE_COUNT { p.mode as i32 } else { 0 };
    memory.tension = p.tension;
}

/// Picking a mode in the point menu remembers it for the next new point.
pub fn choose_mode(memory: &mut PointMemory, mode: i32) {
    memory.mode = mode;
}

/// A new point with the remembered mode and tension (a split segment keeps its curve after the point).
pub fn insert_point_with_memory(points: &mut Vec<AutomationPoint>, p: AutomationPoint, memory: PointMemory) -> i32 {
    insert_automation_point(points, p, memory.mode, memory.tension)
}

/// The tension drag: the handle follows the mouse up / down (Ctrl finer), and the memory takes the result.
pub fn drag_tension(memory: &mut PointMemory, start: f32, sign: f32, dy: f32, fine: bool) -> f32 {
    let tension = crate::editor::dragged_tension(start, sign, dy, fine);
    memory.tension = tension;
    tension
}

/// The point menu's Delete: never the last point, and false when there is no such point.
pub fn delete_point(points: &mut Vec<AutomationPoint>, point: i32) -> bool {
    if points.len() <= 1 || point < 0 || point as usize >= points.len() {
        return false;
    }
    erase_automation_point(points, point);
    true
}

/// FL's copied point value, shared by the editor and the in-clip editing: -1 means nothing copied.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CopiedValue(f32);

impl Default for CopiedValue {
    fn default() -> Self {
        Self(-1.0)
    }
}

impl CopiedValue {
    pub fn get(&self) -> f32 {
        self.0
    }

    pub fn copy(&mut self, value: f32) {
        self.0 = value;
    }

    /// Paste is offered only after a real value was copied.
    pub fn can_paste(&self) -> bool {
        self.0 >= 0.0
    }

    /// Writes the copied value into `point`; false when nothing was copied or the point is gone.
    pub fn paste(&self, points: &mut [AutomationPoint], point: i32) -> bool {
        if !self.can_paste() {
            return false;
        }
        let Some(p) = points.get_mut(point.max(0) as usize).filter(|_| point >= 0) else {
            return false;
        };
        p.value = self.0;
        true
    }
}

/// The modifier state of a drag; `down` is the state at the press.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DragLocks {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
}

/// A dragged point's new tick and value: snapped (Shift or Alt off), kept between its neighbours, and Shift / Ctrl
/// pressed after the click lock the time / the value.
pub fn drag_point(
    points: &[AutomationPoint],
    index: i32,
    raw_tick: f64,
    value: f32,
    mods: DragLocks,
    down: DragLocks,
    ticks_per_step: i64,
) -> (i64, f32) {
    let mut tick = crate::editor::clamp_drag_tick(
        points,
        index,
        snap_drag(raw_tick, mods.shift, mods.alt, ticks_per_step),
    );
    let mut value = value;
    if let Some(p) = points.get(index.max(0) as usize).filter(|_| index >= 0) {
        if mods.shift && !down.shift {
            tick = p.tick;
        }
        if mods.ctrl && !down.ctrl {
            value = p.value;
        }
    }
    (tick, value)
}

/// The whole-curve "Flip the values upside down".
pub fn flip_values(points: &mut [AutomationPoint]) {
    for p in points {
        p.value = 1.0 - p.value;
    }
}

/// The whole-curve "All segments straight".
pub fn all_segments_straight(points: &mut [AutomationPoint]) {
    for i in 0..points.len() as i32 {
        set_automation_segment_tension(points, i, 0.0);
    }
}

/// The "Scale the values into a range" command: the lowest point goes to `lo`, the highest to `hi` (both 0..1).
pub fn rerange_values(points: &mut [AutomationPoint], lo: f32, hi: f32) {
    let values: Vec<f32> = points.iter().map(|p| p.value).collect();
    for (p, v) in points.iter_mut().zip(crate::menus::scaled_values(&values, lo, hi)) {
        p.value = v;
    }
}

/// The playhead inside an automation clip under `position`: the clip's own tick (its start and offset), if one of
/// `automation`'s clips contains it.
pub fn playhead_tick(clips: &[Clip], automation: i32, position: f64) -> Option<f64> {
    // FL walks the whole Playlist and keeps the last clip that contains the position: overlapping clips of the same
    // automation resolve to the last one, not the first.
    clips
        .iter()
        .rev()
        .find(|c| {
            c.kind == ClipKind::Automation
                && c.automation == automation
                && position >= c.start as f64
                && position < c.end() as f64
        })
        .map(|c| position - c.start as f64 + c.offset as f64)
}

/// The LFO options' "Bipolar LFO tension" toggle (flags bit 2).
pub fn toggle_bipolar(flags: i32) -> i32 {
    flags ^ 4
}

/// The LFO options' "Frozen LFO": sets bit 3 and the global-phase bit 1, or clears bit 3.
pub fn toggle_frozen(flags: i32) -> i32 {
    if flags & 8 != 0 {
        flags & !8
    } else {
        flags | 8 | 2
    }
}

/// The MUL light is lit when the LFO multiplies (`add` is off); pressing it toggles that.
pub fn toggle_mul(add: bool) -> bool {
    !add
}

/// The paint loop's hovered-point text (in `AutomationEditor::paint`, distinct from `value_text`): a tempo target
/// outside LFO mode shows `"{bpm:.1} BPM"`, everything else a whole percent. LFO mode therefore shows a plain
/// percent here even though the hint bar says "LFO amplitude …%".
pub fn hover_point_text(a: &Automation, v: f32) -> String {
    use lynx_core::song::automation::AutomationTargetKind;
    if a.target.kind == AutomationTargetKind::Tempo && !a.lfo.on {
        format!("{:.1} BPM", tempo_from_value(v))
    } else {
        format!("{}%", (v * 100.0).round() as i32)
    }
}

/// One knob of the editor's LFO panel (`AutomationEditor::buildLfoPanel`): its name, short name and range/default.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LfoKnobSpec {
    pub name: &'static str,
    pub short_name: &'static str,
    pub minimum: f64,
    pub maximum: f64,
    pub default: f64,
}

/// The five LFO knobs in panel order. The clip's PHASE has no knob (FL shows none for it).
pub const LFO_KNOBS: [LfoKnobSpec; 5] = [
    LfoKnobSpec { name: "LFO speed", short_name: "SPD", minimum: 512.0, maximum: 65536.0, default: 45819.0 },
    LfoKnobSpec { name: "LFO tension", short_name: "TNS", minimum: -128.0, maximum: 128.0, default: 0.0 },
    LfoKnobSpec { name: "LFO skew", short_name: "SKEW", minimum: -128.0, maximum: 128.0, default: 0.0 },
    LfoKnobSpec { name: "LFO pulse width", short_name: "PW", minimum: -112.0, maximum: 112.0, default: 0.0 },
    LfoKnobSpec { name: "LFO amount", short_name: "AMNT", minimum: -128.0, maximum: 128.0, default: 64.0 },
];

/// A knob's plain text: the value truncated to an int (the C++ `String ((int) v)`).
pub fn plain_lfo_knob_text(v: f64) -> String {
    format!("{}", v as i32)
}

/// A knob's text by panel index: the speed knob speaks `lfo_speed_text`, the rest are plain ints. An out-of-range
/// index is a plain int (the host only builds the five real knobs).
pub fn lfo_knob_text(index: usize, v: f64) -> String {
    if index == 0 {
        crate::editor::lfo_speed_text(v as i32)
    } else {
        plain_lfo_knob_text(v)
    }
}

/// A knob's current value from the LFO (0 for an unknown knob).
pub fn lfo_knob_value(lfo: &AutomationLfo, index: usize) -> f64 {
    match index {
        0 => lfo.speed as f64,
        1 => lfo.tension as f64,
        2 => lfo.skew as f64,
        3 => lfo.pulse_width as f64,
        4 => lfo.level as f64,
        _ => 0.0,
    }
}

/// A knob turning writes its value truncated to an int into its field (`(int) v` in the C++ setters). An unknown
/// knob writes nothing.
pub fn set_lfo_knob(lfo: &mut AutomationLfo, index: usize, v: f64) {
    let v = v as i32;
    match index {
        0 => lfo.speed = v,
        1 => lfo.tension = v,
        2 => lfo.skew = v,
        3 => lfo.pulse_width = v,
        4 => lfo.level = v,
        _ => {}
    }
}

/// The LFO panel's toggle states (`refreshLfoPanel`): whether the LFO is on (the knobs/MUL/options show), the LFO
/// button lit, and the MUL light lit (`!add`). No clip: all off, and MUL reads off even though `!add` of a default
/// would be on in C++ it guards on `a != nullptr` first.
pub fn lfo_panel_state(a: Option<&Automation>) -> (bool, bool, bool) {
    let on = a.is_some_and(|a| a.lfo.on);
    let mul = a.is_some_and(|a| !a.lfo.add);
    (on, on, mul)
}

/// The editor playhead's tick (`AutomationEditor::playheadStep`'s tick decision, without the repaint): -1 when none.
/// Song mode: the song position (plus the host's advance) inside one of this automation's clips (the last such clip
/// in the Playlist wins, as the C++ loop does not break). Otherwise, when the clip has note/step triggers, the
/// trigger time in Pattern mode (transport position) as well as Song mode (`rackautomation::triggered_at`).
pub fn editor_playhead_tick(
    song: &Song,
    automation: i32,
    playing: bool,
    showing: bool,
    song_position: f64,
    transport_position: f64,
    advance: f64,
) -> f64 {
    let mut tick = -1.0;
    if playing && showing && song.mode == PlayMode::Song {
        let position = song_position + advance;
        let mut found = -1.0;
        for c in song.playlist.iter() {
            if c.kind == ClipKind::Automation
                && c.automation == automation
                && position >= c.start as f64
                && position < c.end() as f64
            {
                found = position - c.start as f64 + c.offset as f64;
            }
        }
        tick = found;
    }
    if playing && showing && tick < 0.0 && lynx_core::rackautomation::has_triggers(song, automation) {
        let base = if song.mode == PlayMode::Song { song_position } else { transport_position };
        tick = lynx_core::rackautomation::triggered_at(song, automation, base + advance);
    }
    tick
}

/// The buttons / modifiers a press on the automation plot carries.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PressMods {
    pub popup: bool,
    pub middle: bool,
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
}

impl PressMods {
    fn locks(&self) -> DragLocks {
        DragLocks { shift: self.shift, ctrl: self.ctrl, alt: self.alt }
    }
}

/// What a press on the plot decides (`AutomationEditor::mouseDown`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EditorDownAction {
    /// Outside the plot (or no clip): nothing, and the drag watch is not armed.
    None,
    /// Middle-drag panning began from `pan_start` (the plot's scroll then).
    Pan { pan_start: f64 },
    /// Right-click on a point: its menu opens (nothing mutated).
    PointMenu(i32),
    /// Right-click on a tension handle: that segment is straightened and the remembered tension cleared.
    StraightenSegment(i32),
    /// A point was inserted (and is now the dragged point) at this index.
    AddedPoint(i32),
    /// Dragging the point at this index.
    DragPoint(i32),
    /// Dragging the tension of the segment starting at this point.
    DragTension { segment: i32, start: f32, sign: f32 },
}

/// What a drag step did (`AutomationEditor::mouseDrag`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EditorDragAction {
    None,
    /// The view panned to this scroll.
    Pan(f64),
    /// The point moved (already written into the lane).
    MovedPoint { index: i32, tick: i64, value: f32 },
    /// The segment's tension was bent (already written, and remembered).
    BentTension { segment: i32, tension: f32 },
}

fn in_plot(geom: &crate::editor::Geometry, x: i32, y: i32) -> bool {
    let a = geom.area;
    x >= a.x && x < a.x + a.w && y >= a.y && y < a.y + a.h
}

/// The automation editor's mouse state machine (`mouseDown` / `mouseDrag` / `mouseMove` / `mouseUp` and the
/// 190rw held-points guard), without JUCE: the host passes geometry, pixel positions and the song stamp, and the
/// gesture mutates the edited lane in place. `stamp` is the host song stamp the `DragSongWatch` arms/marks.
#[derive(Clone, Debug, Default)]
pub struct EditorGesture {
    pub drag_point: i32,
    pub tension_point: i32,
    pub hover_point: i32,
    pub hover_handle: i32,
    pub panning: bool,
    pub pan_start: f64,
    pub tension_start: f32,
    pub tension_sign: f32,
    down_mods: DragLocks,
    watch: DragSongWatch,
    held_uid: u64,
    held_count: usize,
}

impl EditorGesture {
    pub fn new() -> Self {
        Self { drag_point: -1, tension_point: -1, hover_point: -1, hover_handle: -1, tension_start: 0.0, tension_sign: 1.0, ..Default::default() }
    }

    fn note_held(&mut self, a: Option<&Automation>, stamp: u64, arm: bool) {
        if arm {
            self.watch.arm(stamp);
        } else {
            self.watch.mark(stamp);
        }
        self.held_uid = a.map(|a| a.uid).unwrap_or(0);
        self.held_count = a.map(|a| edited_points(a).len()).unwrap_or(0);
    }

    /// `noteHeldPoints` / `heldPointsGone`: after a foreign song change the drag continues only on the same clip
    /// (same uid) with the same number of edited points; otherwise it ends with no write. Returns true when gone.
    pub fn held_points_gone(&mut self, a: Option<&Automation>, stamp: u64) -> bool {
        if !self.watch.foreign(stamp) {
            return false;
        }
        if a.is_some_and(|a| a.uid == self.held_uid && edited_points(a).len() == self.held_count) {
            self.note_held(a, stamp, false);
            return false;
        }
        self.drag_point = -1;
        self.tension_point = -1;
        self.watch.disarm();
        true
    }

    fn begin_tension(&mut self, a: &Automation, segment: i32, memory: &mut PointMemory) -> EditorDownAction {
        let p = &edited_points(a)[segment as usize];
        remember_segment(memory, p);
        self.tension_point = segment;
        self.tension_start = p.tension;
        self.tension_sign = crate::editor::tension_sign(edited_points(a), segment);
        EditorDownAction::DragTension { segment, start: self.tension_start, sign: self.tension_sign }
    }

    fn add_and_drag(&mut self, a: &mut Automation, tick: i64, value: f32, memory: PointMemory) -> EditorDownAction {
        let p = AutomationPoint { tick, value, ..Default::default() };
        let added = insert_point_with_memory(edited_points_mut(a), p, memory);
        self.drag_point = added;
        if added >= 0 {
            EditorDownAction::AddedPoint(added)
        } else {
            EditorDownAction::None
        }
    }

    /// A press inside the plot. `pos` is the pixel position for hit tests; `x`/`y` the integer mouse point the
    /// C++ takes ticks and values from.
    pub fn mouse_down(
        &mut self,
        geom: &crate::editor::Geometry,
        a: &mut Automation,
        pos: (f32, f32),
        x: i32,
        y: i32,
        mods: PressMods,
        ticks_per_step: i64,
        memory: &mut PointMemory,
        stamp: u64,
    ) -> EditorDownAction {
        if !in_plot(geom, x, y) {
            return EditorDownAction::None;
        }
        self.down_mods = mods.locks();
        let action = self.decide_down(geom, a, pos, x, y, mods, ticks_per_step, memory);
        // the C++ arms the watch as the press handler returns, after its own edits
        self.note_held(Some(a), stamp, true);
        action
    }

    fn decide_down(
        &mut self,
        geom: &crate::editor::Geometry,
        a: &mut Automation,
        pos: (f32, f32),
        x: i32,
        y: i32,
        mods: PressMods,
        ticks_per_step: i64,
        memory: &mut PointMemory,
    ) -> EditorDownAction {
        if mods.middle {
            self.panning = true;
            self.pan_start = geom.scroll;
            return EditorDownAction::Pan { pan_start: self.pan_start };
        }
        let hit = geom.point_at(edited_points(a), pos);
        let handle = if hit < 0 { geom.handle_at(edited_points(a), pos) } else { -1 };
        if mods.popup {
            if hit >= 0 {
                return EditorDownAction::PointMenu(hit);
            }
            if handle >= 0 {
                memory.tension = 0.0;
                set_automation_segment_tension(edited_points_mut(a), handle, 0.0);
                return EditorDownAction::StraightenSegment(handle);
            }
            let tick = snap_menu_add(geom.x_to_tick(x as f64), mods.alt, ticks_per_step);
            let value = if mods.shift { curve_at(a, tick as f64) } else { geom.y_to_value(y) };
            return self.add_and_drag(a, tick, value, *memory);
        }
        if hit >= 0 && mods.alt {
            self.drag_point = hit;
            return EditorDownAction::DragPoint(hit);
        }
        if handle >= 0 {
            return self.begin_tension(a, handle, memory);
        }
        if mods.alt {
            let segment = segment_at(edited_points(a), geom.x_to_tick(x as f64));
            if segment >= 0 {
                return self.begin_tension(a, segment, memory);
            }
            return EditorDownAction::None;
        }
        if hit >= 0 {
            self.drag_point = hit;
            return EditorDownAction::DragPoint(hit);
        }
        let tick = snap_add(geom.x_to_tick(x as f64), mods.shift, ticks_per_step);
        self.add_and_drag(a, tick, geom.y_to_value(y), *memory)
    }

    /// A drag step. A foreign song change ends it (see `held_points_gone`); the watch is marked as the step
    /// returns, so the gesture's own writes are never foreign.
    #[allow(clippy::too_many_arguments)]
    pub fn mouse_drag(
        &mut self,
        geom: &crate::editor::Geometry,
        a: &mut Automation,
        x: i32,
        y: i32,
        distance_x: f32,
        distance_y: f32,
        mods: PressMods,
        ticks_per_step: i64,
        memory: &mut PointMemory,
        stamp: u64,
    ) -> EditorDragAction {
        if self.held_points_gone(Some(a), stamp) {
            return EditorDragAction::None;
        }
        let action = self.decide_drag(geom, a, x, y, distance_x, distance_y, mods, ticks_per_step, memory);
        self.note_held(Some(a), stamp, false);
        action
    }

    #[allow(clippy::too_many_arguments)]
    fn decide_drag(
        &mut self,
        geom: &crate::editor::Geometry,
        a: &mut Automation,
        x: i32,
        y: i32,
        distance_x: f32,
        distance_y: f32,
        mods: PressMods,
        ticks_per_step: i64,
        memory: &mut PointMemory,
    ) -> EditorDragAction {
        if self.panning {
            return EditorDragAction::Pan(crate::editor::pan_scroll(self.pan_start, distance_x as f64, geom.pixels_per_tick));
        }
        if self.tension_point >= 0 && (self.tension_point as usize) < edited_points(a).len() {
            let segment = self.tension_point;
            let tension = drag_tension(memory, self.tension_start, self.tension_sign, distance_y, mods.ctrl);
            set_automation_segment_tension(edited_points_mut(a), segment, tension);
            return EditorDragAction::BentTension { segment, tension };
        }
        if self.drag_point < 0 || (self.drag_point as usize) >= edited_points(a).len() {
            return EditorDragAction::None;
        }
        let index = self.drag_point;
        let (tick, value) = drag_point(
            edited_points(a),
            index,
            geom.x_to_tick(x as f64),
            geom.y_to_value(y),
            mods.locks(),
            self.down_mods,
            ticks_per_step,
        );
        let p = &mut edited_points_mut(a)[index as usize];
        p.tick = tick;
        p.value = value;
        EditorDragAction::MovedPoint { index, tick, value }
    }

    /// The press ended (`mouseUp`): the drags and the pan end.
    pub fn mouse_up(&mut self) {
        self.drag_point = -1;
        self.tension_point = -1;
        self.panning = false;
    }

    /// Hover (`mouseMove`): the point/handle under `pos` and whether the hover lit changed (a repaint).
    pub fn mouse_move(&mut self, geom: &crate::editor::Geometry, a: &Automation, pos: (f32, f32)) -> (bool, i32, i32) {
        let hit = geom.point_at(edited_points(a), pos);
        let handle = if hit < 0 { geom.handle_at(edited_points(a), pos) } else { -1 };
        let changed = hit != self.hover_point || handle != self.hover_handle;
        self.hover_point = hit;
        self.hover_handle = handle;
        (changed, hit, handle)
    }

    /// The cursor after a modifier change (`modifierKeysChanged`): nothing while a drag or pan is held.
    pub fn modifier_cursor(&self, in_plot_now: bool, alt: bool) -> Option<crate::editor::Cursor> {
        if self.drag_point >= 0 || self.tension_point >= 0 || self.panning {
            return None;
        }
        Some(crate::editor::cursor_for(
            in_plot_now,
            self.hover_point >= 0,
            alt,
            self.hover_handle >= 0,
            false,
        ))
    }
}

/// The hint bar's content at a plot position (`AutomationEditor::hintAt`): empty outside the plot, else the text for
/// what a press would do, whether a menu is available, and the value under the mouse (or of the hovered point).
#[derive(Clone, Debug, PartialEq)]
pub struct EditorHint {
    pub text: String,
    pub has_menu: bool,
    pub value: String,
}

pub const HINT_POINT: &str = "Point: [LMB] drag moves, then [Shift] keeps time, [Ctrl] keeps value  [Alt] no snap  [RMB] menu";
pub const HINT_HANDLE: &str = "Tension: [LMB] drag up / down bends the segment ([Ctrl] fine)  [RMB] straight";
pub const HINT_ALT_SEGMENT: &str = "[Alt][LMB] drag up / down bends this segment";
pub const HINT_EMPTY: &str = "[LMB] or [RMB] new point (hold and drag)  [Shift][RMB] point on the curve  [Alt][LMB] bend  [Ctrl][Wheel] zoom  [MMB] scroll";

pub fn hint_at(
    geom: &crate::editor::Geometry,
    a: Option<&Automation>,
    pos: (f32, f32),
    x: i32,
    y: i32,
    alt: bool,
) -> EditorHint {
    if !in_plot(geom, x, y) {
        return EditorHint { text: String::new(), has_menu: false, value: String::new() };
    }
    let (point, handle) = match a {
        Some(a) => {
            let p = geom.point_at(edited_points(a), pos);
            let h = if p < 0 { geom.handle_at(edited_points(a), pos) } else { -1 };
            (p, h)
        }
        None => (-1, -1),
    };
    let text = if point >= 0 {
        HINT_POINT
    } else if handle >= 0 {
        HINT_HANDLE
    } else if alt {
        HINT_ALT_SEGMENT
    } else {
        HINT_EMPTY
    };
    let value = match a {
        Some(a) => {
            let v = if point >= 0 {
                edited_points(a)[point as usize].value
            } else {
                geom.y_to_value(y)
            };
            value_text(a, v)
        }
        None => String::new(),
    };
    EditorHint { text: text.to_string(), has_menu: true, value }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::cowvector::CowVector;
    use lynx_core::song::automation::{AutomationLfo, AutomationTarget, AutomationTargetKind};

    fn point(tick: i64, value: f32) -> AutomationPoint {
        AutomationPoint { tick, value, ..Default::default() }
    }

    fn shaped(tick: i64, value: f32, mode: u8, tension: f32) -> AutomationPoint {
        AutomationPoint { tick, value, mode, tension }
    }

    fn with_points(points: Vec<AutomationPoint>) -> Automation {
        Automation { points: CowVector::from_vec(points), ..Default::default() }
    }

    #[test]
    fn the_edited_lane_follows_the_lfo_mode() {
        let mut a = with_points(vec![point(0, 0.1), point(10, 0.2)]);
        a.lfo = AutomationLfo { amp: vec![point(0, 0.7), point(10, 0.8)], ..Default::default() };
        assert_eq!(edited_points(&a), &a.points.vec()[..]);
        a.lfo.on = true;
        assert_eq!(edited_points(&a), &a.lfo.amp[..]);
        edited_points_mut(&mut a)[0].value = 0.9;
        assert_eq!(a.lfo.amp[0].value, 0.9);
        assert_eq!(a.points.vec()[0].value, 0.1);
        a.lfo.on = false;
        edited_points_mut(&mut a)[1].value = 0.3;
        assert_eq!(a.points.vec()[1].value, 0.3);
        assert_eq!(a.lfo.amp[1].value, 0.8);
    }

    #[test]
    fn the_curve_and_text_read_the_edited_lane() {
        let mut a = with_points(vec![point(0, 0.25), point(10, 0.75)]);
        a.lfo = AutomationLfo { on: true, amp: vec![point(0, 0.9), point(10, 0.2)], ..Default::default() };
        assert_eq!(curve_at(&a, 5.0), automation_curve_at(&a.lfo.amp, 5.0));
        assert_ne!(curve_at(&a, 5.0), automation_curve_at(&a.points.vec(), 5.0));
        assert_eq!(value_text(&a, 0.456), "LFO amplitude 46%");
        a.lfo.on = false;
        a.target = AutomationTarget { kind: AutomationTargetKind::Tempo, ..Default::default() };
        assert_eq!(value_text(&a, 0.0), "10.00 BPM");
        assert_eq!(value_text(&a, 0.5), "266.00 BPM");
    }

    #[test]
    fn the_lfo_is_drawn_alone_around_the_middle() {
        let mut a = with_points(vec![point(0, 0.75), point(100, 0.75)]);
        assert_eq!(drawn_curve_y(&a, 50.0), 0.75);
        // a flat amplitude of 0.5 swings nothing: the wave sits on the middle
        a.lfo = AutomationLfo { on: true, amp: vec![point(0, 0.5), point(100, 0.5)], ..Default::default() };
        assert_eq!(drawn_curve_y(&a, 50.0), 0.5);
        // with a real amplitude it is half the swing around 0.5, not the clip's points
        a.lfo.amp = vec![point(0, 1.0), point(100, 1.0)];
        let y = drawn_curve_y(&a, 50.0);
        assert!((0.25..=0.75).contains(&y));
        assert_ne!(y, 0.75);
    }

    #[test]
    fn snapping_turns_off_with_the_modifier() {
        // 6 ticks on a 4-tick grid rounds to 8
        assert_eq!(snap_add(6.0, false, 4), 8);
        assert_eq!(snap_add(6.0, true, 4), 6);
        assert_eq!(snap_menu_add(6.0, false, 4), 8);
        assert_eq!(snap_menu_add(6.0, true, 4), 6);
        assert_eq!(snap_drag(6.0, false, false, 4), 8);
        assert_eq!(snap_drag(6.0, true, false, 4), 6);
        assert_eq!(snap_drag(6.0, false, true, 4), 6);
    }

    #[test]
    fn a_new_point_takes_the_remembered_mode_and_tension() {
        let mut points = vec![shaped(0, 0.2, flcurve::SMOOTH as u8, 0.0), shaped(10, 0.8, flcurve::SINGLE_CURVE as u8, 0.3)];
        let memory = PointMemory { mode: flcurve::HOLD, tension: 0.4 };
        let at = insert_point_with_memory(&mut points, point(5, 0.5), memory);
        assert_eq!(at, 1);
        assert_eq!(points.len(), 3);
        // the segment before the new point gets the remembered curve
        assert_eq!((points[0].mode as i32, points[0].tension), (flcurve::HOLD, 0.4));
        // the new point keeps the split segment's old curve, so the part after it is unchanged
        assert_eq!((points[1].mode as i32, points[1].tension), (flcurve::SMOOTH, 0.0));
        assert_eq!((points[2].mode as i32, points[2].tension), (flcurve::SINGLE_CURVE, 0.3));
    }

    #[test]
    fn remembering_a_segment_ignores_a_non_menu_mode() {
        let mut memory = PointMemory::default();
        remember_segment(&mut memory, &shaped(0, 0.5, flcurve::HOLD as u8, -0.25));
        assert_eq!(memory, PointMemory { mode: flcurve::HOLD, tension: -0.25 });
        remember_segment(&mut memory, &shaped(0, 0.5, AutomationPoint::LEGACY_CURVE, 0.5));
        assert_eq!(memory, PointMemory { mode: 0, tension: 0.5 });
    }

    #[test]
    fn picking_a_mode_remembers_it() {
        let mut memory = PointMemory::default();
        choose_mode(&mut memory, flcurve::PULSE);
        assert_eq!(memory.mode, flcurve::PULSE);
    }

    #[test]
    fn a_tension_drag_remembers_its_result() {
        let mut memory = PointMemory::default();
        // a rising segment: dragging up (dy < 0) gives a negative tension
        let t = drag_tension(&mut memory, 0.0, -1.0, -50.0, false);
        assert!((t + 0.5).abs() < 1e-6);
        assert_eq!(memory.tension, t);
        // Ctrl is finer
        let fine = drag_tension(&mut memory, 0.0, -1.0, -50.0, true);
        assert!((fine + 0.125).abs() < 1e-6);
        assert_eq!(memory.tension, fine);
        // the segment follows the mouse but stays in -1..1, and the memory keeps the clamped result
        assert_eq!(drag_tension(&mut memory, 0.9, 1.0, -100.0, false), 1.0);
        assert_eq!(memory.tension, 1.0);
        assert_eq!(drag_tension(&mut memory, -0.9, 1.0, 100.0, false), -1.0);
        assert_eq!(memory.tension, -1.0);
        // a falling segment bends the other way
        let mut memory = PointMemory::default();
        assert_eq!(drag_tension(&mut memory, 0.0, 1.0, -100.0, false), 1.0);
    }

    #[test]
    fn the_hover_text_is_fls() {
        let mut a = with_points(vec![point(0, 0.25), point(10, 0.75)]);
        a.lfo = AutomationLfo { on: true, amp: vec![point(0, 1.0)], ..Default::default() };
        assert_eq!(value_text(&a, 0.0), "LFO amplitude 0%");
        assert_eq!(value_text(&a, 1.0), "LFO amplitude 100%");
        assert_eq!(value_text(&a, 0.456), "LFO amplitude 46%");
        a.lfo.on = false;
        assert_eq!(value_text(&a, 0.123), "12.3%");
        a.target = AutomationTarget { kind: AutomationTargetKind::Tempo, ..Default::default() };
        assert_eq!(value_text(&a, 0.0), "10.00 BPM");
        assert_eq!(value_text(&a, 1.0), "522.00 BPM");
    }

    #[test]
    fn the_curve_reads_the_edited_lane_at_its_ends() {
        let mut a = with_points(vec![point(0, 0.2), point(10, 0.8)]);
        assert_eq!(curve_at(&a, -5.0), 0.2);
        assert_eq!(curve_at(&a, 0.0), 0.2);
        assert!((curve_at(&a, 5.0) - 0.5).abs() < 1e-6);
        assert_eq!(curve_at(&a, 10.0), 0.8);
        assert_eq!(curve_at(&a, 50.0), 0.8);
        // LFO mode reads the amplitude points, an empty lane included
        a.lfo = AutomationLfo { on: true, amp: Vec::new(), ..Default::default() };
        assert_eq!(edited_points(&a), &[]);
        assert_eq!(curve_at(&a, 5.0), 0.5);
        edited_points_mut(&mut a).push(point(0, 1.0));
        assert_eq!(a.lfo.amp.len(), 1);
        assert_eq!(a.points.vec().len(), 2);
    }

    #[test]
    fn delete_never_removes_the_last_point() {
        let mut one = vec![point(0, 0.5)];
        assert!(!delete_point(&mut one, 0));
        assert_eq!(one.len(), 1);
        let mut two = vec![point(0, 0.2), shaped(10, 0.8, flcurve::HOLD as u8, 0.3)];
        assert!(delete_point(&mut two, 1));
        assert_eq!(two.len(), 1);
        // deleting the last point straightens the one before it
        assert_eq!((two[0].mode, two[0].tension), (0, 0.0));
    }

    #[test]
    fn paste_needs_a_copied_value() {
        let mut points = vec![point(0, 0.5)];
        let mut copied = CopiedValue::default();
        assert_eq!(copied.get(), -1.0);
        assert!(!copied.can_paste());
        assert!(!copied.paste(&mut points, 0));
        copied.copy(0.3);
        assert!(copied.can_paste());
        assert!(copied.paste(&mut points, 0));
        assert_eq!(points[0].value, 0.3);
        assert!(!copied.paste(&mut points, 9));
    }

    #[test]
    fn the_segment_under_the_mouse_owns_the_tension() {
        let points = vec![point(0, 0.0), point(10, 0.5), point(20, 1.0)];
        assert_eq!(segment_at(&points, 0.0), 0);
        assert_eq!(segment_at(&points, 9.9), 0);
        assert_eq!(segment_at(&points, 10.0), 1);
        assert_eq!(segment_at(&points, 19.9), 1);
        assert_eq!(segment_at(&points, 20.0), -1);
        assert_eq!(segment_at(&[], 0.0), -1);
    }

    #[test]
    fn a_dragged_point_stays_between_its_neighbours_and_honours_late_locks() {
        let points = vec![point(0, 0.2), point(10, 0.5), point(20, 0.8)];
        let none = DragLocks::default();
        // snapped to the 4-tick grid, then clamped to the right neighbour
        assert_eq!(drag_point(&points, 1, 25.0, 0.6, none, none, 4), (20, 0.6));
        // Shift pressed after the click keeps the time
        let shift = DragLocks { shift: true, ..none };
        assert_eq!(drag_point(&points, 1, 12.0, 0.6, shift, none, 4), (10, 0.6));
        // Ctrl pressed after the click keeps the value
        let ctrl = DragLocks { ctrl: true, ..none };
        assert_eq!(drag_point(&points, 1, 12.0, 0.6, ctrl, none, 4), (12, 0.5));
        // held from the click on, they only turn snap off
        assert_eq!(drag_point(&points, 1, 12.0, 0.6, shift, shift, 4), (12, 0.6));
        // Alt turns snap off too
        let alt = DragLocks { alt: true, ..none };
        assert_eq!(drag_point(&points, 1, 13.0, 0.6, alt, none, 4), (13, 0.6));
    }

    #[test]
    fn the_whole_curve_transforms() {
        let mut points = vec![
            shaped(0, 0.2, flcurve::HOLD as u8, 0.5),
            shaped(10, 0.6, flcurve::SINGLE_CURVE as u8, -0.5),
            shaped(20, 0.8, flcurve::WAVE as u8, 0.2),
        ];
        flip_values(&mut points);
        let flipped: Vec<f32> = points.iter().map(|p| p.value).collect();
        for (got, want) in flipped.iter().zip([0.8, 0.4, 0.2]) {
            assert!((got - want).abs() < 1e-6);
        }
        all_segments_straight(&mut points);
        assert!(points.iter().all(|p| p.tension == 0.0));
        // the modes stay: only the tension was reset
        assert_eq!(points[1].mode as i32, flcurve::SINGLE_CURVE);
    }

    #[test]
    fn scaling_puts_the_lowest_at_the_minimum_and_the_highest_at_the_maximum() {
        let mut points = vec![point(0, 0.2), point(10, 0.4), point(20, 0.8)];
        rerange_values(&mut points, 0.1, 0.9);
        assert!((points[0].value - 0.1).abs() < 1e-6);
        assert!((points[2].value - 0.9).abs() < 1e-6);
        assert!((points[1].value - (0.1 + 0.2 / 0.6 * 0.8)).abs() < 1e-6);
        // a flat curve goes to the minimum
        let mut flat = vec![point(0, 0.5), point(10, 0.5)];
        rerange_values(&mut flat, 0.2, 0.7);
        assert_eq!(flat.iter().map(|p| p.value).collect::<Vec<_>>(), vec![0.2, 0.2]);
        // the dialog's values are clamped to 0..1
        let mut clamped = vec![point(0, 0.0), point(10, 1.0)];
        rerange_values(&mut clamped, -1.0, 2.0);
        assert_eq!(clamped.iter().map(|p| p.value).collect::<Vec<_>>(), vec![0.0, 1.0]);
    }

    #[test]
    fn the_playhead_sits_inside_the_clip_under_it() {
        let clips = vec![
            Clip { kind: ClipKind::Automation, automation: 2, start: 10, length: 20, offset: 4, ..Default::default() },
            Clip { kind: ClipKind::Automation, automation: 3, start: 40, length: 10, ..Default::default() },
        ];
        assert_eq!(playhead_tick(&clips, 2, 15.0), Some(9.0));
        assert_eq!(playhead_tick(&clips, 2, 10.0), Some(4.0));
        assert_eq!(playhead_tick(&clips, 2, 9.0), None);
        // the clip's end is exclusive
        assert_eq!(playhead_tick(&clips, 2, 30.0), None);
        assert_eq!(playhead_tick(&clips, 3, 45.0), Some(5.0));
        assert_eq!(playhead_tick(&clips, 3, 15.0), None);
    }

    #[test]
    fn the_lfo_flags_toggle_as_fls_options_do() {
        assert_eq!(toggle_bipolar(0), 4);
        assert_eq!(toggle_bipolar(4), 0);
        assert_eq!(toggle_frozen(0), 8 | 2);
        assert_eq!(toggle_frozen(8 | 2), 2);
        assert_eq!(toggle_mul(false), true);
        assert_eq!(toggle_mul(true), false);
    }

    #[test]
    fn the_lfo_toggles_keep_every_other_flag() {
        // Bipolar is bit 2 only; Frozen sets bit 3 and the global-phase bit 1, and clears only bit 3.
        assert_eq!(toggle_bipolar(1 | 2 | 8), 1 | 2 | 8 | 4);
        assert_eq!(toggle_bipolar(1 | 2 | 8 | 4), 1 | 2 | 8);
        assert_eq!(toggle_frozen(1 | 2), 1 | 2 | 8);
        assert_eq!(toggle_frozen(1 | 2 | 4 | 8), 1 | 2 | 4);
        assert_eq!(toggle_frozen(0), 8 | 2);
        assert_eq!(toggle_frozen(8 | 2), 2);
        assert_eq!(toggle_mul(false), true);
        assert_eq!(toggle_mul(true), false);
    }

    #[test]
    fn snapping_uses_fls_rounding_for_every_gesture() {
        // std::round: exact halves go away from zero, for negative ticks too
        assert_eq!(snap_add(6.0, false, 4), 8);
        assert_eq!(snap_add(2.0, false, 4), 4);
        assert_eq!(snap_add(-2.0, false, 4), -4);
        assert_eq!(snap_add(-6.0, false, 4), -8);
        // Shift turns a left-click's snap off, and only that gesture's
        assert_eq!(snap_add(6.0, true, 4), 6);
        assert_eq!(snap_menu_add(6.0, false, 4), 8);
        assert_eq!(snap_menu_add(6.0, true, 4), 6);
        // a drag is unsnapped by Shift or Alt, either one
        assert_eq!(snap_drag(6.0, false, false, 4), 8);
        assert_eq!(snap_drag(6.0, true, false, 4), 6);
        assert_eq!(snap_drag(6.0, false, true, 4), 6);
        assert_eq!(snap_drag(6.0, true, true, 4), 6);
        // a one-tick grid snaps nothing
        assert_eq!(snap_add(6.4, false, 1), 6);
    }

    #[test]
    fn a_drag_snaps_clamps_then_applies_the_late_locks() {
        let points = vec![point(0, 0.2), point(10, 0.5), point(20, 0.8)];
        let none = DragLocks::default();
        let shift = DragLocks { shift: true, ..none };
        let ctrl = DragLocks { ctrl: true, ..none };
        let alt = DragLocks { alt: true, ..none };
        // the order is snap, then the neighbour clamp, then the locks
        assert_eq!(drag_point(&points, 1, 25.0, 0.6, none, none, 4), (20, 0.6));
        assert_eq!(drag_point(&points, 1, -5.0, 0.6, none, none, 4), (0, 0.6));
        assert_eq!(drag_point(&points, 0, -5.0, 0.6, none, none, 4), (0, 0.6));
        assert_eq!(drag_point(&points, 2, 999.0, 0.6, none, none, 4), (1000, 0.6));
        // Shift pressed after the click keeps the time, whatever the snap and clamp gave
        assert_eq!(drag_point(&points, 1, 12.0, 0.6, shift, none, 4), (10, 0.6));
        // Ctrl pressed after the click keeps the value
        assert_eq!(drag_point(&points, 1, 12.0, 0.6, ctrl, none, 4), (12, 0.5));
        // both at once
        let both = DragLocks { shift: true, ctrl: true, ..none };
        assert_eq!(drag_point(&points, 1, 12.0, 0.6, both, none, 4), (10, 0.5));
        // held from the click on they only turn snap off: no lock
        assert_eq!(drag_point(&points, 1, 12.0, 0.6, shift, shift, 4), (12, 0.6));
        assert_eq!(drag_point(&points, 1, 12.0, 0.6, ctrl, ctrl, 4), (12, 0.6));
        // Alt turns snap off but never locks
        assert_eq!(drag_point(&points, 1, 13.0, 0.6, alt, none, 4), (13, 0.6));
    }

    #[test]
    fn the_copied_value_sentinel_is_minus_one() {
        let mut points = vec![point(0, 0.5), point(10, 0.7)];
        let mut copied = CopiedValue::default();
        assert_eq!(copied.get(), -1.0);
        assert!(!copied.can_paste());
        assert!(!copied.paste(&mut points, 0));
        // zero is a real copied value: the sentinel is -1, not "not positive"
        copied.copy(0.0);
        assert!(copied.can_paste());
        assert!(copied.paste(&mut points, 0));
        assert_eq!(points[0].value, 0.0);
        // a point outside the curve is refused and changes nothing
        copied.copy(0.3);
        assert!(!copied.paste(&mut points, -1));
        assert!(!copied.paste(&mut points, 2));
        assert_eq!(points[1].value, 0.7);
        assert!(copied.paste(&mut points, 1));
        assert_eq!(points[1].value, 0.3);
        // copying the sentinel back disables Paste again
        copied.copy(-1.0);
        assert!(!copied.can_paste());
    }

    #[test]
    fn flip_and_straight_are_exact() {
        let mut points = vec![
            shaped(0, 0.0, flcurve::HOLD as u8, 0.5),
            shaped(10, 1.0, flcurve::SINGLE_CURVE as u8, -0.5),
            shaped(20, 0.5, AutomationPoint::LEGACY_CURVE, 0.25),
        ];
        flip_values(&mut points);
        assert_eq!(points.iter().map(|p| p.value).collect::<Vec<_>>(), vec![1.0, 0.0, 0.5]);
        // only the value moves
        assert_eq!((points[0].tick, points[0].mode, points[0].tension), (0, flcurve::HOLD as u8, 0.5));
        flip_values(&mut points);
        assert_eq!(points.iter().map(|p| p.value).collect::<Vec<_>>(), vec![0.0, 1.0, 0.5]);
        // every segment's tension, the last point's included, and a legacy bend becomes a plain curve
        all_segments_straight(&mut points);
        assert!(points.iter().all(|p| p.tension == 0.0));
        assert_eq!(points[0].mode as i32, flcurve::HOLD);
        assert_eq!(points[1].mode as i32, flcurve::SINGLE_CURVE);
        assert_eq!(points[2].mode, 0);
    }

    #[test]
    fn scaling_keeps_fls_boundaries() {
        // empty: nothing to do
        let mut empty: Vec<AutomationPoint> = Vec::new();
        rerange_values(&mut empty, 0.0, 1.0);
        assert!(empty.is_empty());
        // one point (no span) goes to the minimum
        let mut one = vec![point(0, 0.7)];
        rerange_values(&mut one, 0.2, 0.7);
        assert_eq!(one[0].value, 0.2);
        // a span of 1e-7 is not > 1e-6: the minimum
        let mut tiny = vec![point(0, 0.5), point(10, 0.5 + 1e-7)];
        rerange_values(&mut tiny, 0.25, 0.75);
        assert_eq!(tiny.iter().map(|p| p.value).collect::<Vec<_>>(), vec![0.25, 0.25]);
        // minimum and maximum may come in the other order, and the ends are clamped to 0..1
        let mut down = vec![point(0, 0.0), point(10, 1.0)];
        rerange_values(&mut down, 2.0, -1.0);
        assert_eq!(down.iter().map(|p| p.value).collect::<Vec<_>>(), vec![1.0, 0.0]);
        let mut clamped = vec![point(0, 0.0), point(10, 1.0)];
        rerange_values(&mut clamped, -1.0, 2.0);
        assert_eq!(clamped.iter().map(|p| p.value).collect::<Vec<_>>(), vec![0.0, 1.0]);
        // the middle keeps its proportion
        let mut mid = vec![point(0, 0.2), point(10, 0.5), point(20, 0.8)];
        rerange_values(&mut mid, 0.0, 0.5);
        let want = [0.0, 0.25, 0.5];
        assert!(mid.iter().zip(want).all(|(p, w)| (p.value - w).abs() < 1e-6));
    }

    #[test]
    fn the_segment_under_a_step_tick_is_the_later_one() {
        // two points on one tick: the zero-width segment owns nothing
        let points = vec![point(0, 0.2), point(10, 0.2), point(10, 0.7), point(20, 0.7)];
        assert_eq!(segment_at(&points, 9.999), 0);
        assert_eq!(segment_at(&points, 10.0), 2);
        assert_eq!(segment_at(&points, 19.999), 2);
        assert_eq!(segment_at(&points, 20.0), -1);
        assert_eq!(segment_at(&points, -1.0), -1);
        assert_eq!(segment_at(&[point(0, 0.5)], 0.0), -1);
    }

    #[test]
    fn the_point_memory_keeps_only_menu_modes() {
        let mut memory = PointMemory::default();
        remember_segment(&mut memory, &shaped(0, 0.5, (flcurve::MODE_COUNT - 1) as u8, -0.75));
        assert_eq!(memory, PointMemory { mode: flcurve::MODE_COUNT - 1, tension: -0.75 });
        remember_segment(&mut memory, &shaped(0, 0.5, flcurve::MODE_COUNT as u8, 0.5));
        assert_eq!(memory, PointMemory { mode: 0, tension: 0.5 });
        remember_segment(&mut memory, &shaped(0, 0.5, AutomationPoint::LEGACY_CURVE, -0.1));
        assert_eq!(memory, PointMemory { mode: 0, tension: -0.1 });
        // a picked mode is stored as given (the menu only offers real ones)
        choose_mode(&mut memory, flcurve::WAVE);
        assert_eq!(memory.mode, flcurve::WAVE);
    }

    #[test]
    fn inserting_with_memory_clamps_it_and_keeps_the_split_curve() {
        let mut points = vec![
            shaped(0, 0.2, flcurve::SMOOTH as u8, 0.0),
            shaped(10, 0.8, flcurve::SINGLE_CURVE as u8, 0.3),
        ];
        let at = insert_point_with_memory(
            &mut points,
            point(5, 0.5),
            PointMemory { mode: flcurve::MODE_COUNT + 4, tension: 2.0 },
        );
        assert_eq!(at, 1);
        assert_eq!((points[0].mode as i32, points[0].tension), (flcurve::MODE_COUNT - 1, 1.0));
        assert_eq!((points[1].mode as i32, points[1].tension), (flcurve::SMOOTH, 0.0));
        assert_eq!((points[2].mode as i32, points[2].tension), (flcurve::SINGLE_CURVE, 0.3));
        // before the first point there is no segment to shape: the memory is not used
        let mut front = vec![shaped(10, 0.8, flcurve::HOLD as u8, 0.4)];
        assert_eq!(insert_point_with_memory(&mut front, point(0, 0.2), PointMemory { mode: flcurve::PULSE, tension: 0.6 }), 0);
        assert_eq!((front[0].mode, front[0].tension), (0, 0.0));
        assert_eq!((front[1].mode as i32, front[1].tension), (flcurve::HOLD, 0.4));
        // at the end the last segment takes it, and the new point starts a plain one
        let mut back = vec![shaped(0, 0.2, flcurve::SMOOTH as u8, 0.0)];
        assert_eq!(insert_point_with_memory(&mut back, point(10, 0.8), PointMemory { mode: flcurve::HOLD, tension: -0.5 }), 1);
        assert_eq!((back[0].mode as i32, back[0].tension), (flcurve::HOLD, -0.5));
        assert_eq!((back[1].mode, back[1].tension), (0, 0.0));
    }

    #[test]
    fn deleting_joins_the_curve_as_fl_does() {
        // never the last point
        let mut one = vec![point(0, 0.5)];
        assert!(!delete_point(&mut one, 0));
        assert_eq!(one.len(), 1);
        // a middle point: the one before takes its curve
        let mut mid = vec![
            shaped(0, 0.0, flcurve::SMOOTH as u8, 0.1),
            shaped(10, 0.5, flcurve::HOLD as u8, 0.6),
            shaped(20, 1.0, flcurve::WAVE as u8, -0.2),
        ];
        assert!(delete_point(&mut mid, 1));
        assert_eq!(mid.len(), 2);
        assert_eq!((mid[0].mode as i32, mid[0].tension), (flcurve::HOLD, 0.6));
        // the last point: the one before is straightened
        assert!(delete_point(&mut mid, 1));
        assert_eq!(mid.len(), 1);
        assert_eq!((mid[0].mode, mid[0].tension), (0, 0.0));
    }

    #[test]
    fn the_playhead_takes_the_last_clip_that_contains_it() {
        // FL walks the whole Playlist: on overlapping clips of the same automation the later one wins
        let clips = vec![
            Clip { kind: ClipKind::Automation, automation: 2, start: 10, length: 20, offset: 4, ..Default::default() },
            Clip { kind: ClipKind::Automation, automation: 2, start: 15, length: 10, offset: 1, ..Default::default() },
            Clip { kind: ClipKind::Automation, automation: 3, start: 40, length: 10, ..Default::default() },
        ];
        assert_eq!(playhead_tick(&clips, 2, 17.0), Some(3.0));
        assert_eq!(playhead_tick(&clips, 2, 12.0), Some(6.0));
        assert_eq!(playhead_tick(&clips, 2, 10.0), Some(4.0));
        assert_eq!(playhead_tick(&clips, 2, 24.5), Some(10.5));
        assert_eq!(playhead_tick(&clips, 2, 25.0), Some(19.0)); // the first clip still holds it
        assert_eq!(playhead_tick(&clips, 2, 30.0), None); // the clip's end is exclusive
        assert_eq!(playhead_tick(&clips, 3, 45.0), Some(5.0));
        assert_eq!(playhead_tick(&clips, 3, 45.5), Some(5.5));
    }

    // ---- seeded property tests: no proptest dependency, a fixed-seed xorshift drives every case ----

    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            let mut x = self.0;
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            self.0 = x;
            x.wrapping_mul(0x2545_F491_4F6C_DD1D)
        }
        fn below(&mut self, n: u64) -> u64 {
            self.next() % n
        }
        fn unit(&mut self) -> f32 {
            (self.next() >> 40) as f32 / (1u64 << 24) as f32
        }
        fn spread(&mut self, lo: i64, hi: i64) -> i64 {
            lo + self.below((hi - lo + 1) as u64) as i64
        }
        fn locks(&mut self) -> DragLocks {
            DragLocks { shift: self.below(2) == 1, ctrl: self.below(2) == 1, alt: self.below(2) == 1 }
        }
    }

    fn lane(rng: &mut Rng, ticks: &[i64]) -> Vec<AutomationPoint> {
        ticks
            .iter()
            .map(|&t| shaped(t, rng.unit(), rng.below(flcurve::MODE_COUNT as u64) as u8, rng.unit() * 2.0 - 1.0))
            .collect()
    }

    fn assert_lane_invariants(points: &[AutomationPoint]) {
        for w in points.windows(2) {
            assert!(w[0].tick <= w[1].tick, "ticks stay sorted (FL allows equal ticks): {points:?}");
        }
        for p in points {
            assert!(p.tick >= 0, "tick below the lane start: {p:?}");
            assert!((0.0..=1.0).contains(&p.value), "value out of 0..1: {p:?}");
            assert!((-1.0..=1.0).contains(&p.tension), "tension out of -1..1: {p:?}");
            assert!(p.mode as i32 == AutomationPoint::LEGACY_CURVE as i32 || (p.mode as i32) < flcurve::MODE_COUNT, "mode not a menu mode: {p:?}");
        }
    }

    #[test]
    fn prop_op_sequences_keep_the_lane_sorted_and_in_range() {
        for seed in [1u64, 7, 0x5EED] {
            let mut rng = Rng(seed);
            let mut points = lane(&mut rng, &[0, 37, 100]);
            let mut copied = CopiedValue::default();
            let mut memory = PointMemory::default();
            for _ in 0..300 {
                match rng.below(7) {
                    0 => {
                        choose_mode(&mut memory, rng.below(flcurve::MODE_COUNT as u64) as i32);
                        insert_point_with_memory(
                            &mut points,
                            point(rng.spread(0, 120), rng.unit()),
                            PointMemory { mode: memory.mode, tension: rng.unit() * 4.0 - 2.0 },
                        );
                    }
                    1 => {
                        let at = rng.spread(-1, points.len() as i64 + 1) as i32;
                        let before = points.len();
                        let removed = delete_point(&mut points, at);
                        assert_eq!(removed, points.len() + 1 == before, "delete reports exactly a real removal");
                    }
                    2 => flip_values(&mut points),
                    3 => all_segments_straight(&mut points),
                    4 => rerange_values(&mut points, rng.unit() * 3.0 - 1.0, rng.unit() * 3.0 - 1.0),
                    5 => {
                        if !points.is_empty() {
                            let at = rng.below(points.len() as u64) as i32;
                            let (tick, value) = drag_point(&points, at, rng.spread(-50, 150) as f64, rng.unit(), rng.locks(), rng.locks(), [1, 2, 4, 96][rng.below(4) as usize]);
                            points[at as usize].tick = tick;
                            points[at as usize].value = value;
                        }
                    }
                    _ => {
                        let at = rng.spread(-1, points.len() as i64) as i32;
                        if rng.below(2) == 0 && at >= 0 && (at as usize) < points.len() {
                            copied.copy(points[at as usize].value);
                        } else {
                            copied.paste(&mut points, at);
                        }
                    }
                }
                assert_lane_invariants(&points);
                if copied.can_paste() {
                    assert!((0.0..=1.0).contains(&copied.get()), "copied {}", copied.get());
                }
            }
        }
        // FL's insert (upper_bound) allows a second point on one tick; with only fresh ticks the lane stays strict
        let mut rng = Rng(99);
        let mut strict = lane(&mut rng, &[0, 50, 100]);
        for _ in 0..200 {
            match rng.below(5) {
                0 => {
                    let tick = (0..50).map(|_| rng.spread(1, 119)).find(|t| !strict.iter().any(|p| p.tick == *t));
                    if let Some(tick) = tick {
                        insert_point_with_memory(&mut strict, point(tick, rng.unit()), PointMemory::default());
                    }
                }
                1 => {
                    let idx = rng.spread(-1, strict.len() as i64) as i32;
                    delete_point(&mut strict, idx);
                }
                2 => flip_values(&mut strict),
                3 => all_segments_straight(&mut strict),
                _ => rerange_values(&mut strict, rng.unit(), rng.unit()),
            }
            assert_lane_invariants(&strict);
            for w in strict.windows(2) {
                assert!(w[0].tick < w[1].tick, "strict lane lost strictness: {strict:?}");
            }
        }
    }

    #[test]
    fn prop_flip_rerange_and_straighten_idempotence() {
        let mut rng = Rng(1234);
        for _ in 0..100 {
            let n = rng.below(6) as usize;
            let ticks: Vec<i64> = (0..n).map(|i| i as i64 * 10).collect();
            let orig = lane(&mut rng, &ticks);
            // flip twice is the identity (to a float ULP), and touches nothing but the value
            let mut p = orig.clone();
            flip_values(&mut p);
            for (a, b) in p.iter().zip(&orig) {
                assert!((a.value - (1.0 - b.value)).abs() < 1e-6);
                assert_eq!((a.tick, a.mode, a.tension), (b.tick, b.mode, b.tension));
            }
            flip_values(&mut p);
            for (a, b) in p.iter().zip(&orig) {
                assert!((a.value - b.value).abs() < 1e-6, "flip/flip drift at {} vs {}", a.value, b.value);
            }
            // straighten is exact and idempotent, flat or not
            all_segments_straight(&mut p);
            let once = p.clone();
            all_segments_straight(&mut p);
            assert_eq!(p, once);
            assert!(p.iter().all(|q| q.tension == 0.0));
            // rerange twice with the same range is a no-op (to a float ULP); it preserves tick/order,
            // sends min->lo and max->hi, and keeps every value inside the clamped range
            let (lo, hi) = (rng.unit(), rng.unit());
            let mut p = orig.clone();
            rerange_values(&mut p, lo, hi);
            let (clo, chi) = (lo.clamp(0.0, 1.0), hi.clamp(0.0, 1.0));
            for (a, b) in p.iter().zip(&orig) {
                assert_eq!((a.tick, a.mode, a.tension), (b.tick, b.mode, b.tension));
                assert!((clo.min(chi) - 1e-6..=clo.max(chi) + 1e-6).contains(&a.value), "reranged {} outside {clo}..{chi}", a.value);
            }
            if !orig.is_empty() {
                let (min, max) = orig.iter().fold((f32::MAX, f32::MIN), |(lo, hi), q| (lo.min(q.value), hi.max(q.value)));
                let span = max - min;
                for (a, o) in p.iter().zip(&orig) {
                    let orig_v = o.value;
                    if span > 1e-6 {
                        if (orig_v - min).abs() < 1e-9 {
                            assert!((a.value - clo).abs() < 1e-6, "min {} -> {}", orig_v, a.value);
                        }
                        if (max - orig_v).abs() < 1e-9 {
                            assert!((a.value - chi).abs() < 1e-6, "max {} -> {}", orig_v, a.value);
                        }
                    } else {
                        assert_eq!(a.value, clo, "a flat lane reranges to the minimum");
                    }
                }
            }
            // order is preserved in the range's direction
            for (i, w) in p.windows(2).enumerate() {
                let (x, y) = (orig[i].value, orig[i + 1].value);
                if clo <= chi {
                    assert!((x <= y) == (w[0].value <= w[1].value) || (x - y).abs() < 1e-6, "rerange reversed order");
                } else {
                    assert!((x <= y) == (w[0].value >= w[1].value) || (x - y).abs() < 1e-6, "rerange kept order");
                }
            }
            // a second rerange keeps the range: the ends map to themselves; interior points may
            // move, because the first call already normalised the span
            rerange_values(&mut p, lo, hi);
            if !p.is_empty() {
                let flat = orig.iter().all(|q| (q.value - orig[0].value).abs() < 1e-6);
                if !flat {
                    let (mn, mx) = p.iter().fold((f32::MAX, f32::MIN), |(a, b), q| (a.min(q.value), b.max(q.value)));
                    assert!((mn - clo.min(chi)).abs() < 1e-5 && (mx - clo.max(chi)).abs() < 1e-5, "range {mn}..{mx} != {clo}..{chi}");
                }
                assert!(p.iter().all(|q| (clo.min(chi) - 1e-6..=clo.max(chi) + 1e-6).contains(&q.value)));
            }
        }
    }

    #[test]
    fn prop_empty_and_single_point_lanes_never_panic() {
        let lanes: Vec<Vec<AutomationPoint>> = vec![Vec::new(), vec![shaped(10, 0.5, flcurve::HOLD as u8, 0.4)]];
        for lane0 in &lanes {
            for i in [-2i32, -1, 0, 1, 2, 99] {
                let mut p = lane0.clone();
                flip_values(&mut p);
                all_segments_straight(&mut p);
                rerange_values(&mut p, 0.25, 0.75);
                // empty / single-point lanes refuse every delete and change nothing
                assert!(!delete_point(&mut p, i), "delete {i} on a {}-point lane", lane0.len());
                assert_eq!(segment_at(&p, -5.0), -1);
                assert_eq!(segment_at(&p, 10.0), -1);
                assert_eq!(segment_at(&p, 1e9), -1);
                for tick in [-100.0, 0.0, 10.0, 1e9] {
                    let (t, v) = drag_point(&p, i, tick, 0.5, DragLocks::default(), DragLocks::default(), 4);
                    assert!(t >= 0, "drag from index {i} gave {t}");
                    assert!((0.0..=1.0).contains(&v));
                }
                assert_eq!(crate::editor::tension_sign(&p, i), 1.0);
                let curve_points: Vec<crate::curve_editor::CurvePoint> =
                    p.iter().map(|q| crate::curve_editor::CurvePoint::new(q.tick as f64, q.value)).collect();
                assert_eq!(crate::curve_editor::tension_sign(&curve_points, i), 1.0);
                let mut copied = CopiedValue::default();
                assert!(!copied.paste(&mut p, i));
            }
            // single-point lane: drag of the point itself is clamped below by 0 and locks hold
            if lane0.len() == 1 {
                let (t, v) = drag_point(lane0, 0, -100.0, 0.9, DragLocks::default(), DragLocks::default(), 4);
                assert_eq!((t, v), (0, 0.9));
                let shift = DragLocks { shift: true, ..Default::default() };
                assert_eq!(drag_point(lane0, 0, 500.0, 0.9, shift, DragLocks::default(), 4).0, 10);
            }
            // insert into empty / single never panics and stays sorted
            let mut p = lane0.clone();
            insert_point_with_memory(&mut p, point(5, 0.5), PointMemory::default());
            insert_point_with_memory(&mut p, point(5, 0.6), PointMemory::default());
            assert_lane_invariants(&p);
        }
        // snap with a degenerate grid is whole ticks, never a panic
        for tps in [-4i64, 0, 1] {
            assert_eq!(snap_add(6.4, false, tps), 6);
            assert_eq!(snap_add(-6.4, false, tps), -6);
        }
    }

    #[test]
    fn prop_drag_clamps_between_neighbours_and_snaps() {
        let mut rng = Rng(42);
        for _ in 0..200 {
            let n = 1 + rng.below(6) as usize;
            let mut tick = 0i64;
            let ticks: Vec<i64> = (0..n)
                .map(|_| {
                    tick += rng.spread(1, 30);
                    tick
                })
                .collect();
            let points = lane(&mut rng, &ticks);
            let at = rng.below(n as u64) as i32;
            let (mods, down) = (rng.locks(), rng.locks());
            let tps = [1i64, 2, 4, 96][rng.below(4) as usize];
            let (t, v) = drag_point(&points, at, rng.spread(-500, 500) as f64, rng.unit(), mods, down, tps);
            let p = &points[at as usize];
            let lo = if at > 0 { points[at as usize - 1].tick } else { 0 };
            assert!(t >= lo, "drag tick {t} below neighbour {lo}");
            if let Some(next) = points.get(at as usize + 1) {
                assert!(t <= next.tick, "drag tick {t} past neighbour {}", next.tick);
            }
            if mods.shift && !down.shift {
                assert_eq!(t, p.tick, "late Shift locks the time");
            }
            if mods.ctrl && !down.ctrl {
                assert_eq!(v, p.value, "late Ctrl locks the value");
            }
            // snapped and strictly inside the neighbours: on the grid
            let inside = t > lo && points.get(at as usize + 1).map(|nx| t < nx.tick).unwrap_or(true);
            let snapped = !mods.shift && !mods.alt;
            let locked = mods.shift && !down.shift;
            if snapped && inside && !locked && tps > 0 {
                assert_eq!(t % tps, 0, "tick {t} off the {tps} grid");
            }
        }
    }

    #[test]
    fn prop_copied_sentinel_never_collides_with_a_point_value() {
        let mut rng = Rng(7);
        // valid point values are 0..=1: the sentinel -1 can never be one, and every one pastes
        for _ in 0..200 {
            let v = rng.unit();
            let mut copied = CopiedValue::default();
            assert_eq!(copied.get(), -1.0);
            assert!(!copied.can_paste());
            let mut points = lane(&mut rng, &[0, 10, 20]);
            let before = points.clone();
            assert!(!copied.paste(&mut points, 1));
            assert_eq!(points, before);
            copied.copy(v);
            assert!(copied.can_paste(), "valid value {v} refused");
            assert_eq!(copied.get(), v);
            assert!(copied.paste(&mut points, 1));
            assert_eq!(points[1].value, v);
            assert_eq!(points[0].value, before[0].value);
            assert_eq!(points[2].value, before[2].value);
        }
        // anything below zero (and NaN) is the sentinel's side: paste is never offered
        for v in [-1.0f32, -0.5, -100.0, f32::NEG_INFINITY, f32::NAN] {
            let mut copied = CopiedValue::default();
            copied.copy(v);
            assert!(!copied.can_paste(), "value {v} offered for paste");
            let mut points = vec![point(0, 0.5)];
            assert!(!copied.paste(&mut points, 0));
            assert_eq!(points[0].value, 0.5);
        }
        // 0.0 is a real value, at the sentinel's opposite end
        let mut copied = CopiedValue::default();
        copied.copy(0.0);
        assert!(copied.can_paste());
    }
}

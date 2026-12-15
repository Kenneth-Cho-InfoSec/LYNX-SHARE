//! Pure mouse decisions for the Playlist's point/pen edits (`PlaylistPoints190lw.inc`). The component owns the drag
//! state and the actual point edits; this only decides which action a press/release means.
//!
//! [`PointEdit`] is the rest of that state machine (the pen / band / group-move drags and the point keys): it owns
//! the selection, the press snapshot and the point clipboard, and edits a curve handed to it. Pixel->tick/value
//! mapping, spot finding, clip selection and repaint stay host glue.

/// Which tool is active (only the ones point editing cares about).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tool {
    #[default]
    Other,
    Pencil,
    Brush,
    Lasso,
}

impl Tool {
    pub fn is_drawing(self) -> bool {
        matches!(self, Self::Pencil | Self::Brush | Self::Lasso)
    }
}

/// Inputs for a point mouse-down decision.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DownInput {
    pub spot_valid: bool,
    pub lane: bool,
    pub tool: Tool,
    pub pen_modifier: bool,   // already evaluated for the lane/mods
    pub on_point: bool,
    pub draw_mode: bool,
    pub on_automation_handle: bool, // clip-only: a fade/gain handle owns the press
    pub same_spot: bool,      // spot == current pointSpot
    pub has_selection: bool,
    pub point_at_press_selected: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub left: bool,
    pub middle: bool,
    pub clip_launch: bool,
    pub near_lane_line: bool,
}

/// What the point mouse-down should do.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DownAction {
    /// Not a point gesture.
    #[default]
    PassThrough,
    /// Start the freehand pen.
    StartPen,
    /// Start moving the selected points.
    StartPointsMove,
    /// Start the rubber-band point selection.
    StartBand { adds: bool, whole_height: bool },
    /// Clear the point selection, then pass through.
    ClearSelectionAndPassThrough,
}

/// Decide the point-edit action for a mouse down (matches `pointMouseDown`).
pub fn mouse_down(i: DownInput) -> DownAction {
    if i.left && i.spot_valid && i.tool.is_drawing() && i.pen_modifier && !i.on_point
        && !(i.lane && i.draw_mode)
        && (i.lane || !i.on_automation_handle)
    {
        return DownAction::StartPen;
    }
    if i.left && i.spot_valid && i.same_spot && i.has_selection && !i.ctrl && !i.alt && i.point_at_press_selected {
        return DownAction::StartPointsMove;
    }
    let live_background = i.lane
        && i.clip_launch
        && !i.draw_mode
        && !i.on_point
        && !i.ctrl
        && !i.alt
        && !i.near_lane_line;
    if i.left && i.spot_valid && !i.ctrl && !i.alt && (i.tool == Tool::Lasso || live_background) {
        let adds = i.shift && i.same_spot;
        let whole_height = live_background && i.tool != Tool::Lasso;
        return DownAction::StartBand { adds, whole_height };
    }
    if i.has_selection && !i.middle {
        return DownAction::ClearSelectionAndPassThrough;
    }
    DownAction::PassThrough
}

/// What a point-band mouse-up should do.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BandUpAction {
    /// A click on a point: select just that point.
    #[default]
    SelectPoint,
    /// A click with no point: clear points and select the clicked clip (toggle/add handled by host).
    SelectClip { shift: bool },
    /// A real drag: keep the band selection.
    KeepBand,
}

/// Decide the point-band mouse-up action.
pub fn band_mouse_up(band_w: i32, band_h: i32, point_at_press: bool, whole_height: bool, shift: bool) -> BandUpAction {
    let clicked = band_w < 3 && band_h < 3;
    if !clicked {
        return BandUpAction::KeepBand;
    }
    if point_at_press && !whole_height {
        BandUpAction::SelectPoint
    } else {
        BandUpAction::SelectClip { shift }
    }
}

/// A pen drag only starts after this distance (px) from the press.
pub const PEN_START_DISTANCE: i32 = 3;

pub fn pen_started(distance: i32) -> bool {
    distance >= PEN_START_DISTANCE
}

/// The pen tolerance of a freehand stroke, clamped as the C++ does (1.5 px of the body, 0.4%..2% of the range).
pub fn pen_tolerance(body_height: f32) -> f32 {
    (1.5 / body_height.max(1.0)).clamp(0.004, 0.02)
}

// ---- the drag / key state machine (`pointMouseDrag/Up`, `pointKeyPressed`) ----

use lynx_core::song::autopoints::{self, Clipboard};
use lynx_core::song::clip::Clip;
use lynx_core::song::drawmode;
use lynx_core::song::AutomationPoint;
use lynx_platform::delete_fade::RectF;
use lynx_platform::playlist_points::{band_selection, moved_points, BandInput, DragMods};
use lynx_platform::window_places::Rect;

/// The curve being edited (PlaylistComponent.h's `CurveSpot`): a clip's curve, or an automation lane's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Spot {
    pub clip: i32,
    pub track: i32,
    pub lane: i32,
}

impl Spot {
    pub fn for_clip(clip: i32) -> Self {
        Self { clip, track: -1, lane: -1 }
    }
    pub fn valid(self) -> bool {
        self.clip >= 0 || (self.track >= 0 && self.lane >= 0)
    }
}

/// Which point drag is running.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PointDrag {
    #[default]
    None,
    Pen,
    Band,
    Move,
}

/// What releasing a pen drag does (the clip toggle is the host's `setSelection`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PenUp {
    /// The click never became a stroke: toggle this clip in/out of the clip selection.
    ToggleClip(i32),
    /// The stroke was thinned on release; this many points went.
    Thinned(i32),
    None,
}

/// What releasing a point band does to the clip selection (the host applies it). `Clear` is also
/// what a kept band does when points are selected: points, not clips, are the selection then.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ClipSelectionAfterBand {
    #[default]
    None,
    Clear,
    Select { clip: i32, shift: bool },
}

/// The key kinds `pointKeyPressed` reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointKey {
    Delete,
    Backspace,
    Escape,
    Letter(char),
}

/// The modifiers of a point key press.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeyMods {
    pub command: bool,
    pub shift: bool,
    pub alt: bool,
    pub any: bool,
}

/// Where a point paste lands, worked out by the host (`curveSpotAt` at the mouse; the tick is the
/// snapped song tick turned into the spot's own time and held at 0, as the C++ does).
#[derive(Clone, Debug)]
pub struct PasteSpot {
    pub spot: Spot,
    pub tick: i64,
    /// Points another LYNX window published (issue #232): they replace the local clipboard first.
    pub incoming: Option<Clipboard>,
}

/// What a point key press did.
#[derive(Clone, Debug, PartialEq)]
pub enum PointKeyOutcome {
    NotHandled,
    /// Delete/Backspace erased this many selected points (the selection is cleared here).
    Erased(i32),
    /// Escape cleared the point selection.
    Cleared,
    /// Cmd+C (cut = false) or Cmd+X copied the selection (the host publishes it to other windows);
    /// a cut also erased the points and cleared the selection here.
    Copied { cut: bool },
    /// Cmd+V pasted; these are the pasted points' indices, now the selection on the paste's spot.
    Pasted(Vec<i32>),
}

/// The point selection's whole state: spot, selected points, press snapshot, band and clipboard.
#[derive(Clone, Debug, Default)]
pub struct PointEdit {
    pub spot: Spot,
    pub selected: Vec<i32>,
    pub clipboard: Clipboard,
    pub drag: PointDrag,
    press: (i32, i32),
    points_before: Vec<AutomationPoint>,
    grabbed: i32,
    band: Rect,
    band_adds: bool,
    band_whole_height: bool,
    pen_started: bool,
    pen_tick: i64,
    pen_lo: i64,
    pen_hi: i64,
    pen_value: f32,
    down_shift: bool,
    down_ctrl: bool,
}

impl PointEdit {
    /// `clearPointSelection`: nothing happens (and false is returned) when there is nothing to clear.
    pub fn clear_selection(&mut self) -> bool {
        if self.selected.is_empty() && self.drag != PointDrag::Band {
            return false;
        }
        self.selected.clear();
        self.band = Rect::default();
        self.spot = Spot::default();
        true
    }

    pub fn is_selected(&self, spot: Spot, point: i32) -> bool {
        spot == self.spot && self.selected.binary_search(&point).is_ok()
    }

    // -- the pen --

    /// A pen press: the old point selection goes, the spot/press are remembered; the curve itself is
    /// only snapshotted once the stroke actually starts (3 px from the press).
    pub fn start_pen(&mut self, spot: Spot, press: (i32, i32), press_tick: i64, press_value: f32) {
        self.clear_selection();
        self.spot = spot;
        self.press = press;
        self.pen_started = false;
        self.pen_tick = press_tick;
        self.pen_value = press_value;
        self.drag = PointDrag::Pen;
    }

    /// One pen move: `(tick, value)` is the spot's time/value at the pointer. Returns whether the
    /// curve was drawn on.
    pub fn pen_update(&mut self, points: &mut Vec<AutomationPoint>, x: i32, y: i32, tick: i64, value: f32) -> bool {
        if self.drag != PointDrag::Pen {
            return false;
        }
        if !self.pen_started {
            let dx = (x - self.press.0) as f64;
            let dy = (y - self.press.1) as f64;
            if dx * dx + dy * dy < 9.0 {
                return false;
            }
            self.pen_started = true;
            self.points_before = points.clone();
            self.pen_lo = self.pen_tick;
            self.pen_hi = self.pen_tick;
        }
        drawmode::draw_line(points, self.pen_tick, self.pen_value, tick, value);
        self.pen_lo = self.pen_lo.min(tick);
        self.pen_hi = self.pen_hi.max(tick);
        self.pen_tick = tick;
        self.pen_value = value;
        true
    }

    /// Releasing the pen: a click toggles the clip (FL's Ctrl+click on a clip curve), a stroke is thinned
    /// within the tolerance of `body_height` (1.5 px, clamped 0.4%..2%).
    pub fn pen_up(&mut self, points: &mut Vec<AutomationPoint>, body_height: f32) -> PenUp {
        if self.drag != PointDrag::Pen {
            return PenUp::None;
        }
        self.drag = PointDrag::None;
        let clip = self.spot.clip;
        self.spot = Spot::default();
        if !self.pen_started {
            return if clip >= 0 { PenUp::ToggleClip(clip) } else { PenUp::None };
        }
        let removed = autopoints::thin(points, self.pen_lo, self.pen_hi, pen_tolerance(body_height));
        PenUp::Thinned(removed)
    }

    // -- the rubber band --

    /// A band press: unless Shift adds on the same spot, the old selection goes first.
    pub fn start_band(&mut self, spot: Spot, press: (i32, i32), adds: bool, whole_height: bool) {
        if !adds {
            self.selected.clear();
        }
        self.spot = spot;
        self.press = press;
        self.band = Rect::default();
        self.band_adds = adds;
        self.band_whole_height = whole_height;
        self.drag = PointDrag::Band;
    }

    /// One band move over `band` (already the press->pointer rectangle): the selection becomes the points
    /// inside, merged with the old one when adding, kept whole when that would shrink an adding band.
    pub fn band_update(
        &mut self,
        points: &[AutomationPoint],
        band: Rect,
        body: RectF,
        tick_at: &dyn Fn(f32) -> i64,
        value_at: &dyn Fn(f32) -> f32,
    ) {
        if self.drag != PointDrag::Band {
            return;
        }
        self.band = band;
        self.selected = band_selection(&BandInput {
            points,
            band,
            body,
            whole_height: self.band_whole_height,
            tick_at,
            value_at,
            adds: self.band_adds,
            selected: &self.selected.clone(),
        });
    }

    /// Releasing the band. A click picks the point under the press (or, with no point, selects the clip:
    /// Shift adds it); a real drag keeps the band selection. The spot is forgotten when nothing is
    /// selected afterwards.
    pub fn band_up(&mut self, point_at_press: i32, shift: bool) -> ClipSelectionAfterBand {
        if self.drag != PointDrag::Band {
            return ClipSelectionAfterBand::None;
        }
        let clicked = self.band.w < 3 && self.band.h < 3;
        self.drag = PointDrag::None;
        self.band = Rect::default();
        let mut after = ClipSelectionAfterBand::None;
        if clicked {
            if point_at_press >= 0 && !self.band_whole_height {
                self.selected = vec![point_at_press];
            } else {
                self.selected.clear();
                if self.spot.clip >= 0 {
                    after = ClipSelectionAfterBand::Select { clip: self.spot.clip, shift };
                }
            }
        }
        if self.selected.is_empty() {
            self.spot = Spot::default();
        } else if after == ClipSelectionAfterBand::None {
            after = ClipSelectionAfterBand::Clear;
        }
        after
    }

    // -- the group move --

    /// A press on a selected point: the curve as it stands is the move's origin.
    pub fn start_move(&mut self, spot: Spot, press: (i32, i32), points: &[AutomationPoint], grabbed: i32, down_shift: bool, down_ctrl: bool) {
        self.spot = spot;
        self.press = press;
        self.points_before = points.to_vec();
        self.grabbed = grabbed;
        self.down_shift = down_shift;
        self.down_ctrl = down_ctrl;
        self.drag = PointDrag::Move;
    }

    /// One move drag: the grabbed point wants the (already snapped) song tick / value; Shift pressed
    /// after the click keeps the time, Ctrl the value, and the group stays between its neighbours.
    pub fn move_update(
        &mut self,
        points: &mut Vec<AutomationPoint>,
        wanted_song_tick: i64,
        clip: Option<&Clip>,
        wanted_value: f32,
        now_shift: bool,
        now_ctrl: bool,
    ) {
        if self.drag != PointDrag::Move || self.grabbed < 0 || self.grabbed as usize >= self.points_before.len() {
            return;
        }
        *points = moved_points(
            &self.points_before,
            &self.selected.clone(),
            self.grabbed as usize,
            wanted_song_tick,
            clip,
            wanted_value,
            DragMods { shift: now_shift, ctrl: now_ctrl },
            DragMods { shift: self.down_shift, ctrl: self.down_ctrl },
        );
    }

    pub fn move_up(&mut self) {
        if self.drag == PointDrag::Move {
            self.drag = PointDrag::None;
        }
    }

    /// The drag hint (`makePointDragHint`): the pen has none until the stroke starts.
    pub fn hint(&self) -> Option<(String, Option<String>)> {
        match self.drag {
            PointDrag::Pen if self.pen_started => Some((
                "Pen: drawing the curve freehand (thinned when you let go)".to_string(),
                Some(format!("{}%", (self.pen_value * 100.0).round() as i32)),
            )),
            PointDrag::Band => Some((format!("Selecting points: {}  [Shift] adds", self.selected.len()), None)),
            PointDrag::Move => Some((
                format!("Moving {} point(s): then [Shift] keeps time  [Ctrl] keeps value  [Alt] no snap", self.selected.len()),
                None,
            )),
            _ => None,
        }
    }

    // -- keys (`pointKeyPressed`) --

    /// One key press on the point selection. `paste` is where a paste would land (the host's mouse spot);
    /// it is only consulted for Cmd+V.
    pub fn key(&mut self, points: &mut Vec<AutomationPoint>, key: PointKey, mods: KeyMods, paste: Option<PasteSpot>) -> PointKeyOutcome {
        let have_selection = self.spot.valid() && !self.selected.is_empty();
        if have_selection && !mods.any && matches!(key, PointKey::Delete | PointKey::Backspace) {
            let removed = autopoints::erase(points, self.selected.clone(), 1);
            self.clear_selection();
            return PointKeyOutcome::Erased(removed);
        }
        if have_selection && key == PointKey::Escape {
            self.clear_selection();
            return PointKeyOutcome::Cleared;
        }
        let cmd = mods.command && !mods.shift && !mods.alt;
        if have_selection && cmd && matches!(key, PointKey::Letter('C' | 'X')) {
            let cut = key == PointKey::Letter('X');
            self.clipboard = autopoints::copy(points, &self.selected);
            if cut {
                autopoints::erase(points, self.selected.clone(), 1);
                self.clear_selection();
            }
            return PointKeyOutcome::Copied { cut };
        }
        if cmd && key == PointKey::Letter('V') {
            let Some(paste) = paste else { return PointKeyOutcome::NotHandled };
            if let Some(incoming) = paste.incoming {
                if !incoming.empty() {
                    self.clipboard = incoming;
                }
            }
            if self.clipboard.empty() {
                return PointKeyOutcome::NotHandled;
            }
            let pasted = autopoints::paste(points, &self.clipboard.clone(), paste.tick);
            self.spot = paste.spot;
            self.selected = pasted.clone();
            return PointKeyOutcome::Pasted(pasted);
        }
        PointKeyOutcome::NotHandled
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> DownInput {
        DownInput { spot_valid: true, left: true, tool: Tool::Pencil, pen_modifier: true, ..Default::default() }
    }

    #[test]
    fn pen_starts_on_empty_curve() {
        assert_eq!(mouse_down(base()), DownAction::StartPen);
        assert_eq!(mouse_down(DownInput { on_point: true, ..base() }), DownAction::PassThrough);
        assert_eq!(mouse_down(DownInput { pen_modifier: false, ..base() }), DownAction::PassThrough);
        // lane draw mode blocks pen in lane, but not on clip
        assert_eq!(mouse_down(DownInput { lane: true, draw_mode: true, ..base() }), DownAction::PassThrough);
        assert_eq!(mouse_down(DownInput { lane: false, draw_mode: true, ..base() }), DownAction::StartPen);
        // automation handle on clip blocks
        assert_eq!(mouse_down(DownInput { on_automation_handle: true, ..base() }), DownAction::PassThrough);
    }

    #[test]
    fn selected_point_drag() {
        let i = DownInput { spot_valid: true, left: true, same_spot: true, has_selection: true, point_at_press_selected: true, ..Default::default() };
        assert_eq!(mouse_down(i), DownAction::StartPointsMove);
        assert_eq!(mouse_down(DownInput { ctrl: true, ..i }), DownAction::ClearSelectionAndPassThrough); // ctrl means not move, but has selection -> clear
    }

    #[test]
    fn band_selection_starts() {
        let i = DownInput { spot_valid: true, left: true, tool: Tool::Lasso, ..Default::default() };
        assert_eq!(mouse_down(i), DownAction::StartBand { adds: false, whole_height: false });
        // shift adds when same spot
        let i2 = DownInput { shift: true, same_spot: true, has_selection: true, ..i };
        // has_selection + point_at_press_selected false means band (not move, since not point_at_press_selected)
        assert_eq!(mouse_down(DownInput { point_at_press_selected: false, ..i2 }), DownAction::StartBand { adds: true, whole_height: false });
    }

    #[test]
    fn live_lane_background_band() {
        let i = DownInput { spot_valid: true, left: true, lane: true, clip_launch: true, tool: Tool::Pencil, ..Default::default() };
        assert_eq!(mouse_down(i), DownAction::StartBand { adds: false, whole_height: true });
        // lasso tool means not whole height
        assert_eq!(mouse_down(DownInput { tool: Tool::Lasso, ..i }), DownAction::StartBand { adds: false, whole_height: false });
        // near lane line blocks
        assert_eq!(mouse_down(DownInput { near_lane_line: true, ..i }), DownAction::PassThrough);
    }

    #[test]
    fn clears_selection_when_clicking_away() {
        let i = DownInput { spot_valid: false, left: true, has_selection: true, ..Default::default() };
        assert_eq!(mouse_down(i), DownAction::ClearSelectionAndPassThrough);
        assert_eq!(mouse_down(DownInput { middle: true, ..i }), DownAction::PassThrough);
    }

    #[test]
    fn band_mouse_up_decision() {
        assert_eq!(band_mouse_up(10, 10, false, false, false), BandUpAction::KeepBand);
        assert_eq!(band_mouse_up(1, 1, true, false, false), BandUpAction::SelectPoint);
        assert_eq!(band_mouse_up(1, 1, false, false, false), BandUpAction::SelectClip { shift: false });
        assert_eq!(band_mouse_up(1, 1, false, false, true), BandUpAction::SelectClip { shift: true });
        // whole-height click never picks a point
        assert_eq!(band_mouse_up(1, 1, true, true, false), BandUpAction::SelectClip { shift: false });
    }

    fn pt(tick: i64, value: f32) -> AutomationPoint {
        AutomationPoint { tick, value, ..Default::default() }
    }

    // tests/Issues190lwTests.inc's five points
    fn five() -> Vec<AutomationPoint> {
        vec![pt(0, 0.1), pt(100, 0.5), pt(200, 0.9), pt(300, 0.4), pt(400, 0.2)]
    }

    #[test]
    fn pen_stroke_starts_at_3px_and_thins_on_release() {
        // a straight rise 0->1 over 0..1000 then a fall back to 0 by 2000 (the C++ test's stroke)
        let mut points: Vec<AutomationPoint> = (0..=1000).step_by(10).map(|t| pt(t, t as f32 / 1000.0)).collect();
        points.extend((1010..=2000).step_by(10).map(|t| pt(t, (2000 - t) as f32 / 1000.0)));
        let mut e = PointEdit::default();
        e.start_pen(Spot::for_clip(2), (0, 10), 0, 0.0);
        // under 3 px: nothing drawn yet, and no hint
        assert!(!e.pen_update(&mut points, 1, 11, 5, 0.01));
        assert_eq!(e.hint(), None);
        // a real stroke: a mouse event every 10 ticks along the rise, then the fall
        for t in (10..=1000).step_by(10) {
            assert!(e.pen_update(&mut points, t as i32, 10, t, t as f32 / 1000.0));
        }
        for t in (1010..=2000).step_by(10) {
            assert!(e.pen_update(&mut points, t as i32, 10, t, (2000 - t) as f32 / 1000.0));
        }
        match e.hint() {
            Some((text, value)) => {
                assert!(text.starts_with("Pen: drawing"));
                assert_eq!(value.as_deref(), Some("0%"));
            }
            None => panic!("pen hint expected"),
        }
        // 150 px body -> tolerance 1.5/150 = 0.01: only the ends and the corner survive
        match e.pen_up(&mut points, 150.0) {
            PenUp::Thinned(removed) => assert!(removed > 150, "removed {removed}"),
            other => panic!("expected Thinned, got {other:?}"),
        }
        assert_eq!(points.len(), 3);
        assert_eq!(points[1].tick, 1000);
        assert_eq!(e.spot, Spot::default());
    }

    #[test]
    fn pen_click_toggles_the_clip_only_on_a_clip_spot() {
        let mut points = five();
        let mut e = PointEdit::default();
        e.selected = vec![1];
        e.start_pen(Spot::for_clip(4), (0, 0), 0, 0.0); // a press clears the old point selection
        assert!(e.selected.is_empty());
        assert_eq!(e.pen_up(&mut points, 100.0), PenUp::ToggleClip(4));
        // on a lane there is no clip to toggle
        e.start_pen(Spot { clip: -1, track: 1, lane: 0 }, (0, 0), 0, 0.0);
        assert_eq!(e.pen_up(&mut points, 100.0), PenUp::None);
        assert_eq!(points, five());
    }

    #[test]
    fn band_drag_selects_points_and_a_click_picks_one() {
        let points = five();
        let body = RectF::new(0.0, 0.0, 1000.0, 100.0);
        let tick_at = |x: f32| x as i64;
        let value_at = |y: f32| (100.0 - y) / 100.0;
        let mut e = PointEdit::default();
        e.start_band(Spot::for_clip(0), (90, 0), false, false);
        // x 90..310, y 0..70 -> ticks 90..310, values 0.3..1 (Issues190lw: {1,2,3})
        e.band_update(&points, Rect::new(90, 0, 220, 70), body, &tick_at, &value_at);
        assert_eq!(e.selected, vec![1, 2, 3]);
        assert_eq!(e.hint().map(|h| h.0), Some("Selecting points: 3  [Shift] adds".to_string()));
        // a real drag keeps the band and clears the clip selection
        assert_eq!(e.band_up(-1, false), ClipSelectionAfterBand::Clear);
        assert_eq!(e.selected, vec![1, 2, 3]);
        assert!(e.is_selected(Spot::for_clip(0), 2));

        // a click on a point selects just it
        e.start_band(Spot::for_clip(0), (200, 10), false, false);
        e.band_update(&points, Rect::new(200, 10, 1, 1), body, &tick_at, &value_at);
        assert_eq!(e.band_up(2, false), ClipSelectionAfterBand::Clear);
        assert_eq!(e.selected, vec![2]);

        // a click with no point selects the clip (Shift would add it; the host applies that)
        e.start_band(Spot::for_clip(7), (200, 10), false, false);
        assert_eq!(e.band_up(-1, true), ClipSelectionAfterBand::Select { clip: 7, shift: true });
        assert!(e.selected.is_empty());
        assert_eq!(e.spot, Spot::default()); // nothing selected: the spot is forgotten
    }

    #[test]
    fn group_move_follows_the_grabbed_point_and_the_constraints() {
        let mut points = five();
        let mut e = PointEdit::default();
        e.spot = Spot::for_clip(0);
        e.selected = vec![1, 2];
        e.start_move(Spot::for_clip(0), (100, 50), &points, 1, false, false);
        e.move_update(&mut points, 150, None, 0.55, false, false);
        assert_eq!((points[1].tick, points[2].tick), (150, 250));
        assert!((points[1].value - 0.55).abs() < 1e-6);
        assert_eq!(points[0].tick, 0);
        // Shift pressed after the click keeps the time
        e.move_update(&mut points, 150, None, 0.55, true, false);
        assert_eq!(points[1].tick, 100);
        // Ctrl pressed after the click keeps the value
        e.move_update(&mut points, 150, None, 0.55, false, true);
        assert_eq!(points[1].value, 0.5);
        // from the snapshot each time, never past the next unselected point (300)
        e.move_update(&mut points, 900, None, 0.5, false, false);
        assert_eq!(points[2].tick, 300);
        e.move_up();
        assert_eq!(e.drag, PointDrag::None);
        // a bad grabbed index draws nothing
        let mut other = five();
        e.start_move(Spot::for_clip(0), (0, 0), &other, 9, false, false);
        e.move_update(&mut other, 500, None, 0.0, false, false);
        assert_eq!(other, five());
    }

    #[test]
    fn point_keys_delete_escape_copy_cut_paste() {
        let cmd = KeyMods { command: true, ..Default::default() };
        let none = KeyMods::default();
        let mut e = PointEdit::default();
        e.spot = Spot::for_clip(0);
        e.selected = vec![1, 3];
        let mut points = five();
        // Delete with a modifier is not ours
        assert_eq!(e.key(&mut points, PointKey::Delete, KeyMods { any: true, ..none }, None), PointKeyOutcome::NotHandled);
        assert_eq!(e.key(&mut points, PointKey::Delete, none, None), PointKeyOutcome::Erased(2));
        assert_eq!(points.iter().map(|p| p.tick).collect::<Vec<_>>(), vec![0, 200, 400]);
        assert!(e.selected.is_empty());

        // Escape clears without touching the curve
        e.selected = vec![0];
        let before = points.clone();
        assert_eq!(e.key(&mut points, PointKey::Escape, none, None), PointKeyOutcome::Cleared);
        assert_eq!(points, before);

        // Cmd+C copies (ticks from the first copied point), Cmd+X copies and erases
        let mut points = five();
        e.spot = Spot::for_clip(0);
        e.selected = vec![1, 2];
        assert_eq!(e.key(&mut points, PointKey::Letter('C'), cmd, None), PointKeyOutcome::Copied { cut: false });
        assert_eq!(points, five());
        assert_eq!(e.clipboard.span, 100);
        assert_eq!(e.key(&mut points, PointKey::Letter('X'), cmd, None), PointKeyOutcome::Copied { cut: true });
        assert_eq!(points.iter().map(|p| p.tick).collect::<Vec<_>>(), vec![0, 300, 400]);

        // plain C (no command) and Shift+Cmd+C do nothing
        assert_eq!(e.key(&mut points, PointKey::Letter('C'), none, None), PointKeyOutcome::NotHandled);
        assert_eq!(e.key(&mut points, PointKey::Letter('C'), KeyMods { shift: true, ..cmd }, None), PointKeyOutcome::NotHandled);

        // Cmd+V pastes at the spot's tick, replacing the span (Issues190lw: paste at 350 -> {4,5})
        let mut points = five();
        e.clipboard = autopoints::copy(&five(), &[1, 2]);
        let pasted = e.key(&mut points, PointKey::Letter('V'), cmd, Some(PasteSpot { spot: Spot::for_clip(3), tick: 350, incoming: None }));
        assert_eq!(pasted, PointKeyOutcome::Pasted(vec![4, 5]));
        assert_eq!(e.selected, vec![4, 5]);
        assert_eq!(e.spot, Spot::for_clip(3));
        assert_eq!((points[4].tick, points[5].tick), (350, 450));
        // no spot under the mouse: not handled; an incoming clipboard replaces ours
        assert_eq!(e.key(&mut points, PointKey::Letter('V'), cmd, None), PointKeyOutcome::NotHandled);
        let incoming = autopoints::copy(&five(), &[0]);
        let mut points = five();
        assert_eq!(
            e.key(&mut points, PointKey::Letter('V'), cmd, Some(PasteSpot { spot: Spot::for_clip(0), tick: 1000, incoming: Some(incoming) })),
            PointKeyOutcome::Pasted(vec![5])
        );
    }

    #[test]
    fn pen_start_and_tolerance() {
        assert!(!pen_started(2));
        assert!(pen_started(3));
        assert!((pen_tolerance(100.0) - 0.015).abs() < 1e-6);
        assert!((pen_tolerance(1000.0) - 0.004).abs() < 1e-6); // clamped min
        assert!((pen_tolerance(10.0) - 0.02).abs() < 1e-6); // clamped max
        assert!((pen_tolerance(0.0) - 0.02).abs() < 1e-6);
    }
}

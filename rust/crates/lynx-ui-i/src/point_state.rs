//! Pure mouse decisions for the Playlist's point/pen edits (`PlaylistPoints190lw.inc`). The component owns the drag
//! state and the actual point edits; this only decides which action a press/release means.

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

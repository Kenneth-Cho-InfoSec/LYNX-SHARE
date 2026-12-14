//! Port of `src/core/EditorGestures.h`: the hit testing of an item's edges, what a left press does with each tool, and
//! the cursor it shows. The Playlist's mouse handling is the host; this decides. Tests from
//! `tests/Playlist189gTests.inc`.

use lynx_platform::ruler_gestures::EditTool;

/// Where on an item (note or clip) spanning [x0, x1) pixels the mouse is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zone {
    Outside,
    Body,
    LeftEdge,
    RightEdge,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EdgeRules {
    pub grab: f64,
    pub minimum_hit: f64,
    pub minimum_for_left: f64,
    pub allow_left: bool,
}

impl Default for EdgeRules {
    fn default() -> Self {
        Self { grab: 6.0, minimum_hit: 4.0, minimum_for_left: 16.0, allow_left: true }
    }
}

/// The edge zone shrinks with the item (a quarter of its width, at most `grab`); the right edge wins over the left.
pub fn zone_at(x: f64, x0: f64, x1: f64, rules: EdgeRules) -> Zone {
    let right = x1.max(x0 + rules.minimum_hit);
    if x < x0 || x >= right {
        return Zone::Outside;
    }
    let width = right - x0;
    let edge = (width / 4.0).clamp(2.0, rules.grab);
    if x >= right - edge {
        return Zone::RightEdge;
    }
    if rules.allow_left && width >= rules.minimum_for_left && x < x0 + edge {
        return Zone::LeftEdge;
    }
    Zone::Body
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Empty,
    Item,
    LeftEdge,
    RightEdge,
    FadeHandle,
    FadeTension,
    GainHandle,
    AutoPoint,
    AutoCurve,
    AutoTension,
    ClipMenu,
}

pub fn target_for(zone: Zone) -> Target {
    match zone {
        Zone::Body => Target::Item,
        Zone::LeftEdge => Target::LeftEdge,
        Zone::RightEdge => Target::RightEdge,
        Zone::Outside => Target::Empty,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    None,
    Create,
    Paint,
    Move,
    CopyMove,
    ResizeRight,
    ResizeLeft,
    SlipContent,
    ToggleSelect,
    BoxSelect,
    Erase,
    ToggleMute,
    Slice,
    ZoomRange,
    Listen,
    Fade,
    FadeTension,
    ClipGain,
    MovePoint,
    AddPoint,
    BendSegment,
    OpenMenu,
}

/// FL 2026 [SHOT, round 165z-b]: a double right-click is the second press of a Mute sweep: same spot, within 500 ms.
pub fn is_double_click(last_ms: u32, now_ms: u32, distance_pixels: f64) -> bool {
    last_ms != 0 && now_ms.wrapping_sub(last_ms) < 500 && distance_pixels < 6.0
}

/// The state a Mute sweep gives each clip it crosses; the first clip crossed decides (mute or unmute).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MuteSweep {
    pub decided: bool,
    pub target: bool,
}

impl MuteSweep {
    /// The mute state a clip crossed by the sweep gets.
    pub fn touch(&mut self, clip_muted: bool) -> bool {
        if !self.decided {
            self.target = !clip_muted;
            self.decided = true;
        }
        self.target
    }
}

/// Issue #273 (round 190sr): the extra "editing.selectToolResizes" (off by default).
pub fn select_resizes_at(tool: EditTool, extra_on: bool, on_edge: bool, shift: bool, ctrl: bool) -> bool {
    tool == EditTool::Lasso && extra_on && on_edge && !shift && !ctrl
}

/// The action of a left press with `tool` on `target`. `playlist` selects the Playlist's extras.
pub fn left_action(tool: EditTool, target: Target, mods: Mods, playlist: bool, select_tool_resizes: bool) -> Action {
    let on_item = target != Target::Empty;

    if target == Target::ClipMenu {
        return Action::OpenMenu;
    }
    if mods.ctrl {
        return if on_item && mods.shift { Action::ToggleSelect } else { Action::BoxSelect };
    }
    let painter = tool == EditTool::Brush || tool == EditTool::DrumPaint;
    if select_resizes_at(tool, select_tool_resizes, target == Target::RightEdge || target == Target::LeftEdge, mods.shift, mods.ctrl) {
        return if target == Target::RightEdge { Action::ResizeRight } else { Action::ResizeLeft };
    }
    if playlist && !on_item && mods.shift && tool == EditTool::Pencil {
        return Action::Paint;
    }
    if tool == EditTool::Lasso || (!on_item && mods.shift && !painter && !(playlist && tool == EditTool::Knife)) {
        return Action::BoxSelect;
    }
    match tool {
        EditTool::Eraser => return Action::Erase,
        EditTool::Mute => return Action::ToggleMute,
        EditTool::Knife => return Action::Slice,
        EditTool::Zoom => return Action::ZoomRange,
        EditTool::Listen => return Action::Listen,
        EditTool::Slip => return if playlist && on_item { Action::SlipContent } else { Action::None },
        _ => {}
    }
    if playlist {
        match target {
            Target::AutoPoint if !mods.shift => return Action::MovePoint,
            Target::AutoTension if !mods.shift => return Action::BendSegment,
            Target::AutoCurve if !mods.shift => return Action::AddPoint,
            Target::FadeHandle => return Action::Fade,
            Target::FadeTension => return Action::FadeTension,
            Target::GainHandle => return Action::ClipGain,
            Target::Item if mods.alt && mods.shift => return Action::SlipContent,
            _ => {}
        }
    }
    match target {
        Target::Item | Target::AutoPoint | Target::AutoCurve | Target::AutoTension | Target::FadeHandle | Target::FadeTension | Target::GainHandle => {
            if mods.shift { Action::CopyMove } else { Action::Move }
        }
        Target::RightEdge => Action::ResizeRight,
        Target::LeftEdge => Action::ResizeLeft,
        Target::Empty => if painter { Action::Paint } else { Action::Create },
        Target::ClipMenu => Action::None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cursor {
    Normal,
    Draw,
    Paint,
    Move,
    Copy,
    ResizeH,
    ResizeV,
    Erase,
    Mute,
    Slice,
    Select,
    Zoom,
    Listen,
    Slip,
    Point,
    Pan,
}

pub fn cursor_for(action: Action, tool: EditTool) -> Cursor {
    match action {
        Action::Create => return Cursor::Draw,
        Action::Paint => return Cursor::Paint,
        Action::Move => return Cursor::Move,
        Action::CopyMove => return Cursor::Copy,
        Action::ResizeRight | Action::ResizeLeft | Action::Fade => return Cursor::ResizeH,
        Action::ClipGain | Action::FadeTension => return Cursor::ResizeV,
        Action::SlipContent => return Cursor::Slip,
        Action::ToggleSelect | Action::BoxSelect => return Cursor::Select,
        Action::Erase => return Cursor::Erase,
        Action::ToggleMute => return Cursor::Mute,
        Action::Slice => return Cursor::Slice,
        Action::ZoomRange => return Cursor::Zoom,
        Action::Listen => return Cursor::Listen,
        Action::MovePoint | Action::AddPoint | Action::BendSegment | Action::OpenMenu => return Cursor::Point,
        Action::None => {}
    }
    if tool == EditTool::Slip { Cursor::Slip } else { Cursor::Normal }
}

/// The zoom after a wheel event: the tick under the mouse (`anchor_pixels` from the grid's left) stays.
pub fn zoom_anchored(scroll_ticks: f64, old_pixels_per_tick: f64, new_pixels_per_tick: f64, anchor_pixels: f64) -> f64 {
    if old_pixels_per_tick <= 0.0 || new_pixels_per_tick <= 0.0 {
        return scroll_ticks;
    }
    let anchor_tick = scroll_ticks + anchor_pixels / old_pixels_per_tick;
    (anchor_tick - anchor_pixels / new_pixels_per_tick).max(0.0)
}

/// The zoom factor of one wheel event: notched wheels step by 1.2, smooth ones in proportion to the delta.
pub fn wheel_zoom_factor(delta_y: f64, smooth: bool) -> f64 {
    if delta_y == 0.0 {
        return 1.0;
    }
    if !smooth {
        return if delta_y > 0.0 { 1.2 } else { 1.0 / 1.2 };
    }
    1.2f64.powf(delta_y.clamp(-1.0, 1.0) * 7.0)
}

/// Esc on a docked or floating panel (Playlist, Channel rack, Piano roll, Mixer) that nothing else used.
pub fn esc_closes_panel(on: bool, pattern_layout: bool, panel_shown: bool) -> bool {
    on && pattern_layout && panel_shown
}

/// Whether Esc clears the selection before it closes the window (the LYNX extra is on by default).
pub fn esc_clears_selection(has_selection: bool, clears_first: bool, closes_on: bool, pattern_layout: bool) -> bool {
    has_selection && (clears_first || !closes_on || !pattern_layout)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn left_resizing_off_makes_the_left_edge_move_the_clip() {
        let mut rules = EdgeRules { minimum_for_left: 24.0, ..EdgeRules::default() };
        assert_eq!(zone_at(101.0, 100.0, 300.0, rules), Zone::LeftEdge);
        rules.allow_left = false;
        assert_eq!(zone_at(101.0, 100.0, 300.0, rules), Zone::Body);
        assert_eq!(zone_at(299.0, 100.0, 300.0, rules), Zone::RightEdge);
    }

    #[test]
    fn edge_zones_shrink_with_the_item() {
        let rules = EdgeRules::default();
        // a 10 px item: edge = 2.5 px, the right edge wins
        assert_eq!(zone_at(0.0, 0.0, 10.0, rules), Zone::Body); // too narrow for a left edge
        assert_eq!(zone_at(0.0, 0.0, 40.0, rules), Zone::LeftEdge);
        assert_eq!(zone_at(14.0, 0.0, 40.0, rules), Zone::Body);
        assert_eq!(zone_at(8.0, 0.0, 10.0, rules), Zone::RightEdge);
        // a very short one is at least minimumHit wide to the mouse
        assert_eq!(zone_at(3.0, 0.0, 1.0, rules), Zone::RightEdge);
        assert_eq!(zone_at(5.0, 0.0, 1.0, rules), Zone::Outside);
    }

    #[test]
    fn the_left_press_actions() {
        let none = Mods::default();
        assert_eq!(left_action(EditTool::Pencil, Target::Item, none, true, false), Action::Move);
        assert_eq!(left_action(EditTool::Pencil, Target::Empty, none, true, false), Action::Create);
        assert_eq!(left_action(EditTool::Brush, Target::Empty, none, true, false), Action::Paint);
        assert_eq!(left_action(EditTool::Eraser, Target::Item, none, true, false), Action::Erase);
        assert_eq!(left_action(EditTool::Knife, Target::Item, none, true, false), Action::Slice);
        assert_eq!(left_action(EditTool::Slip, Target::Item, none, true, false), Action::SlipContent);
        assert_eq!(left_action(EditTool::Slip, Target::Item, none, false, false), Action::None);
        // Ctrl: a box, or a toggle on an item with Shift
        assert_eq!(left_action(EditTool::Pencil, Target::Item, Mods { ctrl: true, ..none }, true, false), Action::BoxSelect);
        assert_eq!(left_action(EditTool::Pencil, Target::Item, Mods { ctrl: true, shift: true, ..none }, true, false), Action::ToggleSelect);
        // Shift on an item copies, on empty space with the Pencil paints
        assert_eq!(left_action(EditTool::Pencil, Target::Item, Mods { shift: true, ..none }, true, false), Action::CopyMove);
        assert_eq!(left_action(EditTool::Pencil, Target::Empty, Mods { shift: true, ..none }, true, false), Action::Paint);
        // the Playlist's handles
        assert_eq!(left_action(EditTool::Pencil, Target::FadeHandle, none, true, false), Action::Fade);
        assert_eq!(left_action(EditTool::Pencil, Target::FadeTension, none, true, false), Action::FadeTension);
        assert_eq!(left_action(EditTool::Pencil, Target::GainHandle, none, true, false), Action::ClipGain);
        assert_eq!(left_action(EditTool::Pencil, Target::ClipMenu, none, true, false), Action::OpenMenu);
        // Alt+Shift on the body slips the content
        assert_eq!(left_action(EditTool::Pencil, Target::Item, Mods { alt: true, shift: true, ..none }, true, false), Action::SlipContent);
        // the Select tool's resize extra
        assert_eq!(left_action(EditTool::Lasso, Target::RightEdge, none, true, false), Action::BoxSelect);
        assert_eq!(left_action(EditTool::Lasso, Target::RightEdge, none, true, true), Action::ResizeRight);
        assert_eq!(left_action(EditTool::Lasso, Target::LeftEdge, none, true, true), Action::ResizeLeft);
    }

    #[test]
    fn cursors_and_zoom() {
        assert_eq!(cursor_for(Action::Create, EditTool::Pencil), Cursor::Draw);
        assert_eq!(cursor_for(Action::Move, EditTool::Pencil), Cursor::Move);
        assert_eq!(cursor_for(Action::ResizeLeft, EditTool::Pencil), Cursor::ResizeH);
        assert_eq!(cursor_for(Action::ClipGain, EditTool::Pencil), Cursor::ResizeV);
        assert_eq!(cursor_for(Action::None, EditTool::Slip), Cursor::Slip);
        assert_eq!(cursor_for(Action::None, EditTool::Pencil), Cursor::Normal);
        assert_eq!(zoom_anchored(100.0, 1.0, 2.0, 50.0), 125.0);
        assert_eq!(zoom_anchored(0.0, 1.0, 0.5, 50.0), 0.0);
        assert_eq!(wheel_zoom_factor(0.0, false), 1.0);
        assert!((wheel_zoom_factor(1.0, false) - 1.2).abs() < 1e-12);
        assert!((wheel_zoom_factor(-1.0, false) - 1.0 / 1.2).abs() < 1e-12);
        assert!((wheel_zoom_factor(0.5, true) - 1.2f64.powf(3.5)).abs() < 1e-12);
    }

    #[test]
    fn double_right_click_and_mute_sweep() {
        // tests/Audit165zbTests.inc
        assert!(!is_double_click(0, 100, 0.0)); // no earlier click
        assert!(is_double_click(1000, 1300, 2.0));
        assert!(!is_double_click(1000, 1600, 2.0)); // too slow
        assert!(!is_double_click(1000, 1300, 9.0)); // moved away

        let mut from_unmuted = MuteSweep::default();
        assert!(from_unmuted.touch(false)); // first clip unmuted: the sweep mutes
        assert!(from_unmuted.touch(true)); // an already-muted clip stays muted
        assert!(from_unmuted.touch(false));

        let mut from_muted = MuteSweep::default();
        assert!(!from_muted.touch(true)); // first clip muted: the sweep unmutes
        assert!(!from_muted.touch(false));
        assert!(!from_muted.touch(true));

        // the clip the first right-click deleted stays deleted: nothing under the mouse, the next clip decides
        let mut from_empty = MuteSweep::default();
        assert!(!from_empty.decided);
        assert!(!from_empty.touch(true) && from_empty.decided);
    }

    #[test]
    fn esc_clears_then_closes() {
        assert!(esc_closes_panel(true, true, true));
        assert!(!esc_closes_panel(true, false, true)); // the Clip-launch and Simple layouts keep their views
        assert!(esc_clears_selection(true, true, true, true));
        assert!(!esc_clears_selection(true, false, true, true)); // FL: it closes at once
        assert!(esc_clears_selection(true, false, false, true)); // Esc closes nothing: it still clears
        assert!(esc_clears_selection(true, false, true, false));
        assert!(!esc_clears_selection(false, true, true, true));
    }
}

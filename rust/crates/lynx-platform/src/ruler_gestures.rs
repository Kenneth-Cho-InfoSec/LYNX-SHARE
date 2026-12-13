//! Port of `src/core/RulerGestures.h`: what a press on the Playlist's ruler does, FL Studio 2026's rules.

use crate::modmap::Fl;
use std::sync::atomic::{AtomicBool, Ordering};

/// The editor tools that matter to the ruler (core/EditorGestures.h).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EditTool {
    #[default]
    Pencil,
    Brush,
    DrumPaint,
    Eraser,
    Mute,
    Knife,
    Lasso,
    Zoom,
    Listen,
    Slip,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// scrub the song position
    Seek,
    /// the marker under the mouse
    Marker,
    /// the menu of the marker under the mouse
    MarkerMenu,
    /// time selection from this marker to the next one
    MarkerSpan,
    /// a new time selection, anchored at the press
    Select,
    /// the nearer edge of the selection follows the mouse
    Adjust,
    /// the time selection moves, keeping its length
    MoveSelection,
    /// LYNX: the time selection moves with the clips in it
    MoveWithClips,
    /// a range that the view zooms to on release
    ZoomRange,
}

#[derive(Clone, Copy, Debug)]
pub struct Press {
    pub mods: Fl,
    /// 2 = the second press of a double click
    pub clicks: i32,
    pub tool: EditTool,
    pub on_marker_tag: bool,
    pub has_selection: bool,
    pub inside_selection: bool,
    /// #227: the LYNX extra is on
    pub any_tool_seeks: bool,
    /// #409: selectionDragsIn (the layout) — the plain drag moves / resizes
    pub selection_drag: bool,
    /// #409: the SelectionPart under the press, as its integer value
    pub part: i32,
}

impl Default for Press {
    fn default() -> Self {
        Self {
            mods: Fl::default(),
            clicks: 1,
            tool: EditTool::Pencil,
            on_marker_tag: false,
            has_selection: false,
            inside_selection: false,
            any_tool_seeks: false,
            selection_drag: false,
            part: 0,
        }
    }
}

fn flag(slot: &'static AtomicBool) -> bool {
    slot.load(Ordering::Relaxed)
}

/// #227, a LYNX extra, off by default: "A click on the ruler moves the song position with every tool".
pub fn seek_with_any_tool() -> bool {
    flag(&SEEK_WITH_ANY_TOOL)
}
pub fn set_seek_with_any_tool(on: bool) {
    SEEK_WITH_ANY_TOOL.store(on, Ordering::Relaxed);
}
static SEEK_WITH_ANY_TOOL: AtomicBool = AtomicBool::new(false);

/// Issue #409, a LYNX extra: "Drag a time selection on the ruler: move it, or resize it at its edges".
pub fn time_selection_drag() -> bool {
    flag(&TIME_SELECTION_DRAG)
}
pub fn set_time_selection_drag(on: bool) {
    TIME_SELECTION_DRAG.store(on, Ordering::Relaxed);
}
static TIME_SELECTION_DRAG: AtomicBool = AtomicBool::new(false);

pub fn selection_drags_in(pattern_layout: bool) -> bool {
    !pattern_layout || time_selection_drag()
}

/// The edge handles' reach in px.
pub const EDGE_HANDLE_REACH: i32 = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectionPart {
    None,
    Inside,
    StartEdge,
    EndEdge,
}

/// Which part of the selection [from_x, to_x) a press at `x` is on.
pub fn selection_part_at(x: f64, from_x: f64, to_x: f64) -> SelectionPart {
    if to_x <= from_x {
        return SelectionPart::None;
    }
    let reach = (EDGE_HANDLE_REACH as f64).min((to_x - from_x) / 4.0);
    let d_start = (x - from_x).abs();
    let d_end = (x - to_x).abs();
    if d_start <= reach && d_start <= d_end {
        return SelectionPart::StartEdge;
    }
    if d_end <= reach {
        return SelectionPart::EndEdge;
    }
    if x >= from_x && x < to_x { SelectionPart::Inside } else { SelectionPart::None }
}

pub fn press(p: &Press) -> Action {
    let select_tool = p.tool == EditTool::Lasso;
    let zoom_tool = p.tool == EditTool::Zoom;

    // #409: the extra's plain drag on the selection or its edges
    if p.selection_drag && p.has_selection && !p.mods.right && !p.mods.ctrl && !p.mods.shift && p.clicks < 2 && !zoom_tool && !p.on_marker_tag {
        if p.part == SelectionPart::StartEdge as i32 || p.part == SelectionPart::EndEdge as i32 {
            return Action::Adjust;
        }
        if p.part == SelectionPart::Inside as i32 {
            return Action::MoveSelection;
        }
    }

    if p.any_tool_seeks && (select_tool || zoom_tool) && !p.mods.right {
        // #227: as with every other tool
        return press(&Press { tool: EditTool::Pencil, any_tool_seeks: false, ..*p });
    }

    if p.mods.right {
        if p.mods.ctrl || zoom_tool {
            return Action::ZoomRange;
        }
        if p.on_marker_tag && !select_tool && !zoom_tool {
            return Action::MarkerMenu;
        }
        return if p.has_selection { Action::Adjust } else { Action::Select };
    }

    if zoom_tool {
        return Action::ZoomRange;
    }

    if p.mods.ctrl || p.mods.shift || p.clicks >= 2 || select_tool {
        if p.mods.shift && p.has_selection {
            return if p.mods.ctrl && p.inside_selection { Action::MoveWithClips } else { Action::MoveSelection };
        }
        if p.on_marker_tag {
            return Action::MarkerSpan;
        }
        return Action::Select;
    }

    if p.on_marker_tag { Action::Marker } else { Action::Seek }
}

/// The anchor of an `adjust` press at `tick`: the selection's edge farther from it.
pub fn adjust_anchor(from: i64, to: i64, tick: i64) -> i64 {
    let to_start = (tick - from).abs();
    let to_end = (tick - to).abs();
    if to_end < to_start { from } else { to }
}

/// The time selection after moving [from, to) by `delta` ticks: never before the song's start, length kept.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Range {
    pub from: i64,
    pub to: i64,
}

pub fn moved(from: i64, to: i64, delta: i64) -> Range {
    let d = delta.max(-from);
    Range { from: from + d, to: to + d }
}

/// A right press released within `slop` pixels counts as a click (no drag).
pub fn is_click(dx: i32, dy: i32, slop: i32) -> bool {
    dx * dx + dy * dy < slop * slop
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modmap::{self, Os};

    fn ruler_press(left: bool, right: bool, ctrl: bool, shift: bool, clicks: i32) -> Press {
        Press {
            mods: Fl { left, right, ctrl, shift, popup: right, ..Fl::default() },
            clicks,
            ..Press::default()
        }
    }

    // tests/Sel168tTests.inc: sel168t_ruler_left_gestures_follow_fl
    #[test]
    fn ruler_left_gestures_follow_fl() {
        assert_eq!(press(&ruler_press(true, false, false, false, 1)), Action::Seek);
        assert_eq!(press(&ruler_press(true, false, true, false, 1)), Action::Select); // Ctrl+drag
        assert_eq!(press(&ruler_press(true, false, false, false, 2)), Action::Select); // double click held
        assert_eq!(press(&ruler_press(true, false, false, true, 1)), Action::Select); // Shift, no selection yet
        let mut p = ruler_press(true, false, false, false, 1);
        p.tool = EditTool::Lasso; // FL's Select tool: a plain drag selects time
        assert_eq!(press(&p), Action::Select);
        p.tool = EditTool::Zoom;
        assert_eq!(press(&p), Action::ZoomRange);
        p = ruler_press(true, false, false, true, 1);
        p.has_selection = true;
        assert_eq!(press(&p), Action::MoveSelection); // FL: Shift+drag moves the selection, inside or not
        p.mods.ctrl = true;
        assert_eq!(press(&p), Action::MoveSelection);
        p.inside_selection = true;
        assert_eq!(press(&p), Action::MoveWithClips); // LYNX's extra: Ctrl+Shift inside moves the clips too
        p = ruler_press(true, false, false, false, 1);
        p.on_marker_tag = true;
        assert_eq!(press(&p), Action::Marker);
        p.mods.ctrl = true;
        assert_eq!(press(&p), Action::MarkerSpan);
    }

    // sel168t_ruler_right_gestures_follow_fl
    #[test]
    fn ruler_right_gestures_follow_fl() {
        // right-drag = a time selection (before 168t: always the ruler menu, and on a Mac Ctrl+drag became it too)
        assert_eq!(press(&ruler_press(false, true, false, false, 1)), Action::Select);
        let mut p = ruler_press(false, true, false, false, 1);
        p.has_selection = true;
        assert_eq!(press(&p), Action::Adjust);
        p.mods.ctrl = true;
        assert_eq!(press(&p), Action::ZoomRange);
        p = ruler_press(false, true, false, false, 1);
        p.on_marker_tag = true;
        assert_eq!(press(&p), Action::MarkerMenu);
        p.tool = EditTool::Lasso; // FL: the Select / Zoom tools never open the marker menu
        assert_eq!(press(&p), Action::Select);
        p.tool = EditTool::Zoom;
        assert_eq!(press(&p), Action::ZoomRange);
    }

    // sel168t_ruler_mac_ctrl_drag_makes_a_time_selection
    #[test]
    fn ruler_mac_ctrl_drag_makes_a_time_selection() {
        for key in 0..2 {
            let mut r = modmap::Raw { left: true, ..modmap::Raw::default() };
            if key == 0 {
                r.control = true;
            } else {
                r.command = true;
            }
            let p = Press { mods: modmap::map(r, Os::Mac), ..Press::default() };
            assert_eq!(press(&p), Action::Select);
        }
    }

    // sel168t_ruler_adjust_and_move_maths
    #[test]
    fn ruler_adjust_and_move_maths() {
        // the nearer edge follows: the farther one is the anchor
        assert_eq!(adjust_anchor(960, 3840, 1200), 3840);
        assert_eq!(adjust_anchor(960, 3840, 3500), 960);
        assert_eq!(adjust_anchor(960, 3840, 100), 3840);
        assert_eq!(adjust_anchor(960, 3840, 9000), 960);
        // moving keeps the length and never goes before the start
        assert_eq!(moved(960, 3840, 480), Range { from: 1440, to: 4320 });
        assert_eq!(moved(960, 3840, -5000), Range { from: 0, to: 2880 });
        assert!(is_click(1, 1, 3));
        assert!(!is_click(4, 0, 3));
    }

    // issues190nq_227_ruler_click_moves_the_song_position_with_every_tool (the ruler half)
    #[test]
    fn any_tool_seeks() {
        let mut p = Press { mods: Fl { left: true, ..Fl::default() }, tool: EditTool::Lasso, ..Press::default() };
        assert_eq!(press(&p), Action::Select);
        p.tool = EditTool::Zoom;
        assert_eq!(press(&p), Action::ZoomRange);
        p.any_tool_seeks = true; // the LYNX extra
        assert_eq!(press(&p), Action::Seek);
        p.tool = EditTool::Lasso;
        assert_eq!(press(&p), Action::Seek);
        p.mods.ctrl = true; // Ctrl+drag still selects a range
        assert_eq!(press(&p), Action::Select);
        p.mods.ctrl = false;
        p.clicks = 2; // and a double-click drag
        assert_eq!(press(&p), Action::Select);
        p.clicks = 1;
        p.on_marker_tag = true;
        assert_eq!(press(&p), Action::Marker);
        let r = Press { mods: Fl { right: true, ..Fl::default() }, tool: EditTool::Lasso, any_tool_seeks: true, ..Press::default() };
        assert_eq!(press(&r), Action::Select); // the right button keeps its range
        assert!(!seek_with_any_tool()); // off by default
    }

    // #409: the plain drag on the selection or its edges
    #[test]
    fn selection_drag_extra() {
        let mut p = Press { mods: Fl { left: true, ..Fl::default() }, has_selection: true, selection_drag: true, ..Press::default() };
        p.part = SelectionPart::Inside as i32;
        assert_eq!(press(&p), Action::MoveSelection);
        p.part = SelectionPart::StartEdge as i32;
        assert_eq!(press(&p), Action::Adjust);
        p.part = SelectionPart::EndEdge as i32;
        assert_eq!(press(&p), Action::Adjust);
        p.mods.shift = true;
        assert_eq!(press(&p), Action::MoveSelection);
        assert_eq!(selection_part_at(2.0, 0.0, 200.0), SelectionPart::StartEdge);
        assert_eq!(selection_part_at(199.0, 0.0, 200.0), SelectionPart::EndEdge);
        assert_eq!(selection_part_at(100.0, 0.0, 200.0), SelectionPart::Inside);
        assert_eq!(selection_part_at(250.0, 0.0, 200.0), SelectionPart::None);
        assert_eq!(selection_part_at(5.0, 0.0, 2.0), SelectionPart::None);
    }
}

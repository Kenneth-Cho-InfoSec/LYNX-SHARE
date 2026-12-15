//! The remaining widget and painting decisions of `src/ui/AutomationUi.cpp` as data: the editor's control
//! rectangles, the Target links panel's boxes, and the curve / point paint facts. The JUCE drawing stays host glue.

use lynx_platform::window_places::Rect;

use crate::editor::{lfo_bar_height, point_radius, LFO_ARROW_ROW, TAB_ROW_HEIGHT, EDITOR_CAPTION_WIDTH};
use crate::menus::{button_bounds, CAPTION_HEIGHT, ROW_HEIGHT};

fn take_top(r: &mut Rect, h: i32) -> Rect {
    let out = Rect::new(r.x, r.y, r.w, h.min(r.h).max(0));
    r.y += out.h;
    r.h -= out.h;
    out
}

fn take_bottom(r: &mut Rect, h: i32) -> Rect {
    let h = h.min(r.h).max(0);
    let out = Rect::new(r.x, r.y + r.h - h, r.w, h);
    r.h -= h;
    out
}

fn take_left(r: &mut Rect, w: i32) -> Rect {
    let out = Rect::new(r.x, r.y, w.min(r.w).max(0), r.h);
    r.x += out.w;
    r.w -= out.w;
    out
}

fn reduced(r: Rect, dx: i32, dy: i32) -> Rect {
    Rect::new(r.x + dx, r.y + dy, (r.w - 2 * dx).max(0), (r.h - 2 * dy).max(0))
}

fn centred(r: Rect, w: i32, h: i32) -> Rect {
    Rect::new(r.x + (r.w - w) / 2, r.y + (r.h - h) / 2, w.min(r.w), h.min(r.h))
}

/// The automation editor's controls.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EditorLayout {
    pub tab_row: Rect,
    pub lfo_button: Rect,
    pub lfo_bar: Rect,
    pub lfo_options: Rect,
    pub lfo_knobs: [Rect; 5],
    pub mul_button: Rect,
}

/// FL's layout: the "Automation editor | LFO" row above the grid; in LFO mode the small knobs, MUL and the options
/// arrow sit under the grid, bottom-left.
pub fn editor_layout(bounds: Rect, lfo_on: bool) -> EditorLayout {
    let mut b = bounds;
    let mut out = EditorLayout::default();
    let mut top = reduced(take_top(&mut b, TAB_ROW_HEIGHT), 8, 2);
    take_left(&mut top, EDITOR_CAPTION_WIDTH);
    out.lfo_button = take_left(&mut top, 64);
    out.tab_row = top;

    let mut bar = reduced(take_bottom(&mut b, lfo_bar_height(lfo_on)), 8, 2);
    out.lfo_bar = bar;
    let mut row = take_bottom(&mut bar, LFO_ARROW_ROW);
    out.lfo_options = centred(take_left(&mut row, 38), 10, 8);
    for knob in &mut out.lfo_knobs {
        *knob = take_left(&mut bar, 38);
    }
    take_left(&mut bar, 4);
    out.mul_button = centred(take_left(&mut bar, 40), 40, 14);
    out
}

/// The Target links panel's boxes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TargetLinksLayout {
    pub caption: Rect,
    pub buttons: [Rect; 7],
    pub list: Rect,
}

pub fn target_links_layout(panel: Rect) -> TargetLinksLayout {
    let mut buttons = [Rect::default(); 7];
    for (b, out) in buttons.iter_mut().enumerate() {
        let (x, y, w, h) = button_bounds(b);
        *out = Rect::new(panel.x + x, panel.y + y, w, h);
    }
    let list = Rect::new(panel.x + 8, panel.y + CAPTION_HEIGHT + 8, (panel.w - 16).max(0), (panel.h - CAPTION_HEIGHT - 8 - 7).max(0));
    TargetLinksLayout { caption: Rect::new(panel.x, panel.y, panel.w, CAPTION_HEIGHT), buttons, list }
}

/// The row `i` of the Target links list.
pub fn target_row_bounds(list: Rect, i: i32) -> Rect {
    Rect::new(list.x + 1, list.y + 1 + i * ROW_HEIGHT, (list.w - 2).max(0), ROW_HEIGHT)
}

/// The row index hit by a panel-local point inside `list`, or `None`.
pub fn target_row_at(list: Rect, x: i32, y: i32, count: usize) -> Option<usize> {
    let inside = x >= list.x && y >= list.y && x < list.x + list.w && y < list.y + list.h;
    if !inside || count == 0 {
        return None;
    }
    let row = (y - list.y - 1) / ROW_HEIGHT;
    if row >= 0 && (row as usize) < count { Some(row as usize) } else { None }
}

/// A point's paint sizes: its radius and the background halo.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointPaint {
    pub radius: f32,
    pub halo: f32,
}

pub fn point_paint(lfo: bool) -> PointPaint {
    let radius = point_radius(lfo);
    PointPaint { radius, halo: radius + 1.5 }
}

/// The tension handle's ellipse and stroke.
pub const HANDLE_DIAMETER: f32 = 9.0;
pub const HANDLE_STROKE: f32 = 1.5;

/// The alphas of the curve's extras.
pub const REGION_ALPHA: f32 = 0.07;
pub const FILL_ALPHA: f32 = 0.10;
pub const AMP_ALPHA: f32 = 0.45;

/// What the curve drawing does in each mode.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CurvePaint {
    pub fill_under: bool,
    pub amp_line: bool,
    pub amp_region: bool,
    pub stroke_width: f32,
}

pub fn curve_paint(lfo: bool) -> CurvePaint {
    CurvePaint {
        fill_under: !lfo, // FL draws the wave alone in LFO mode
        amp_line: lfo,
        amp_region: lfo,
        stroke_width: if lfo { crate::editor::LFO_CURVE_WIDTH } else { crate::editor::CURVE_WIDTH },
    }
}

/// The colour roles of a point (the theme supplies the colours).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaintRole {
    Background,
    Automation,
    TextPrimary,
    TextSecondary,
}

pub fn point_roles(active: bool, lfo: bool) -> (PaintRole, PaintRole) {
    let inner = if active {
        PaintRole::TextPrimary
    } else if lfo {
        PaintRole::TextSecondary
    } else {
        PaintRole::Automation
    };
    (PaintRole::Background, inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_editor_controls_sit_where_fl_puts_them() {
        let bounds = Rect::new(0, 0, 760, 330);
        let off = editor_layout(bounds, false);
        assert_eq!(off.lfo_button, Rect::new(128, 2, 64, 20)); // top row reduced by (8, 2), after the 120 caption
        assert_eq!(off.tab_row, Rect::new(192, 2, 560, 20));
        assert!(off.lfo_bar.is_empty());
        assert!(off.mul_button.is_empty());
        assert!(off.lfo_knobs.iter().all(|k| k.is_empty()));

        let on = editor_layout(bounds, true);
        assert_eq!(on.lfo_bar, Rect::new(8, 272, 744, 56));
        // the options row is the bar's bottom 16 px, its 38 left px centred to 10 × 8
        assert_eq!(on.lfo_options, Rect::new(8 + 14, 312 + 4, 10, 8));
        assert_eq!(on.lfo_knobs[0], Rect::new(8, 272, 38, 40));
        assert_eq!(on.lfo_knobs[4], Rect::new(8 + 4 * 38, 272, 38, 40));
        // 4 px gap, then MUL 40 × 14 centred in the rest of the bar
        assert_eq!(on.mul_button, Rect::new(8 + 5 * 38 + 4, 272 + 13, 40, 14));
    }

    #[test]
    fn the_target_links_boxes() {
        let panel = Rect::new(10, 20, 545, 90);
        let l = target_links_layout(panel);
        assert_eq!(l.caption, Rect::new(10, 20, 545, 20));
        assert_eq!(l.buttons[0], Rect::new(86, 20, 22, 20));
        assert_eq!(l.buttons[6], Rect::new(86 + 6 * 22, 20, 22, 20));
        assert_eq!(l.list, Rect::new(18, 48, 529, 55));
        assert_eq!(target_row_bounds(l.list, 0), Rect::new(19, 49, 527, 18));
        assert_eq!(target_row_bounds(l.list, 2).y, 49 + 36);

        // hit tests (panel-local coords, as the C++ uses)
        assert_eq!(target_row_at(l.list, 19, 49, 3), Some(0));
        assert_eq!(target_row_at(l.list, 19, 66, 3), Some(0));
        assert_eq!(target_row_at(l.list, 19, 67, 3), Some(1));
        assert_eq!(target_row_at(l.list, 19, 49, 0), None);
        assert_eq!(target_row_at(l.list, 19, 200, 3), None); // below the list
        assert_eq!(target_row_at(l.list, 0, 49, 3), None); // left of the list
    }

    #[test]
    fn tiny_bounds_never_go_negative() {
        for bounds in [Rect::new(0, 0, 50, 30), Rect::new(3, 4, 1, 1), Rect::new(0, 0, 0, 0)] {
            for lfo in [false, true] {
                let l = editor_layout(bounds, lfo);
                let rects = [l.tab_row, l.lfo_button, l.lfo_bar, l.lfo_options, l.mul_button]
                    .into_iter()
                    .chain(l.lfo_knobs);
                assert!(rects.clone().all(|r| r.w >= 0 && r.h >= 0), "{bounds:?} {lfo}");
            }
            let p = target_links_layout(bounds);
            assert!(p.caption.w >= 0 && p.list.w >= 0 && p.list.h >= 0);
            assert!(p.buttons.iter().all(|b| b.w == 22 && b.h == CAPTION_HEIGHT));
            assert_eq!(target_row_bounds(p.list, 0).w, (p.list.w - 2).max(0));
            assert_eq!(target_row_at(p.list, p.list.x, p.list.y, 3), if p.list.w > 0 && p.list.h > 0 { Some(0) } else { None });
        }
    }

    #[test]
    fn row_hit_tests_keep_the_cpp_integer_division() {
        let list = Rect::new(0, 0, 100, 55);
        // (y - list.y - 1) / rowHeight truncates toward zero: y == list.y is row 0, as in the C++
        assert_eq!(target_row_at(list, 0, 0, 3), Some(0));
        assert_eq!(target_row_at(list, 0, 1, 3), Some(0));
        assert_eq!(target_row_at(list, 0, 18, 3), Some(0));
        assert_eq!(target_row_at(list, 0, 19, 3), Some(1));
        assert_eq!(target_row_at(list, 0, 36, 3), Some(1));
        assert_eq!(target_row_at(list, 0, 37, 3), Some(2));
        assert_eq!(target_row_at(list, 0, 54, 3), Some(2));
        // outside the list, or a row past the count
        assert_eq!(target_row_at(list, 0, 55, 3), None);
        assert_eq!(target_row_at(list, 0, 54, 2), None);
        assert_eq!(target_row_at(list, 100, 1, 3), None);
        assert_eq!(target_row_at(list, -1, 1, 3), None);
        assert_eq!(target_row_at(list, 0, 1, 0), None);
    }

    #[test]
    fn paint_decisions() {
        let p = point_paint(false);
        assert_eq!(p, PointPaint { radius: 4.5, halo: 6.0 });
        assert_eq!(point_paint(true).radius, 3.5);
        assert_eq!(point_roles(true, false), (PaintRole::Background, PaintRole::TextPrimary));
        assert_eq!(point_roles(false, true), (PaintRole::Background, PaintRole::TextSecondary));
        assert_eq!(point_roles(false, false), (PaintRole::Background, PaintRole::Automation));
        let normal = curve_paint(false);
        assert!(normal.fill_under && !normal.amp_line && !normal.amp_region);
        let lfo = curve_paint(true);
        assert!(!lfo.fill_under && lfo.amp_line && lfo.amp_region);
        assert!(lfo.stroke_width < normal.stroke_width);
        assert!(REGION_ALPHA < FILL_ALPHA && FILL_ALPHA < AMP_ALPHA);
        assert_eq!(HANDLE_DIAMETER, 9.0);
        assert_eq!(HANDLE_STROKE, 1.5);
    }
}

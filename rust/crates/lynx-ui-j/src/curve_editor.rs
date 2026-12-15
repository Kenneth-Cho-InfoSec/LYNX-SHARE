//! The Maximus compression curve editor's editing logic from `src/ui/MaximusCurveEditor.inc`: the curve points, the
//! graph's value mapping, hit testing, the tension handle, adding / moving / removing points, the tension drag, the
//! played segment shapes (FL's shared envelope law from `lynx-core::flcurve`) and the axis level text. The drawing and
//! the FL state layout (`maximusfx::curveForEditing` / `withCurve`) stay with the host until `MaximusFx` is ported.

use lynx_core::flcurve;

/// One editable point of a band's curve.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CurvePoint {
    pub x: f64,
    pub y: f32,
    pub tension: f32,
    pub mode: i32,
}

impl CurvePoint {
    pub fn new(x: f64, y: f32) -> Self {
        Self { x, y, tension: 0.0, mode: 0 }
    }
}

/// A float rectangle (JUCE's `Rectangle<float>`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Area {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
}

/// The segment mode LYNX's Maximus engine plays (FL's single curve and single curve 2).
pub fn curve_type_supported(mode: i32) -> bool {
    mode == 0 || mode == 7
}

/// The curve's level at `x`, with FL's segment law when every segment mode is played, else straight lines.
pub fn level_at(points: &[CurvePoint], x: f64) -> f32 {
    if points.iter().skip(1).all(|p| curve_type_supported(p.mode)) {
        return shape_at(points, x);
    }
    for i in 1..points.len() {
        if x <= points[i].x {
            let w = points[i].x - points[i - 1].x;
            return if w <= 0.0 {
                points[i].y
            } else {
                points[i - 1].y + (points[i].y - points[i - 1].y) * ((x - points[i - 1].x) / w) as f32
            };
        }
    }
    points.last().map(|p| p.y).unwrap_or(0.0)
}

// FL's shared envelope law: the segment that ends at point k uses that point's mode and tension.
fn shape_at(points: &[CurvePoint], x: f64) -> f32 {
    if points.is_empty() {
        return 0.0;
    }
    if x <= points[0].x {
        return points[0].y;
    }
    for k in 1..points.len() {
        let (x0, x1) = (points[k - 1].x, points[k].x);
        if x <= x1 {
            if x1 <= x0 {
                return points[k].y;
            }
            let u = (x - x0) / (x1 - x0);
            let s = flcurve::shape(points[k].mode, points[k].tension, u) as f32;
            return points[k - 1].y + (points[k].y - points[k - 1].y) * s;
        }
    }
    points[points.len() - 1].y
}

/// The curve as the engine plays it: `n + 1` samples over x 0…1 (empty when a segment mode is not played).
pub fn curve_shape(points: &[CurvePoint], n: i32) -> Vec<f32> {
    if points.is_empty() || n < 1 || points.iter().skip(1).any(|p| !curve_type_supported(p.mode)) {
        return Vec::new();
    }
    (0..=n).map(|i| shape_at(points, i as f64 / n as f64)).collect()
}

/// The curve's axes as levels: 0.5 = 0 dBFS, 1 = +9.5 dB; "-inf dB" at 0.
pub fn curve_level_text(v: f64) -> String {
    let level = (3.0f64.powf(2.0 * v.max(0.0)) - 1.0) * 0.5;
    if level <= 1.0e-6 {
        return "-inf dB".into();
    }
    let mut db = 20.0 * level.log10();
    if db.abs() < 0.05 {
        db = 0.0;
    }
    format!("{db:+.1} dB")
}

/// A point's place in the graph: x across, y up.
pub fn position(a: Area, x: f64, y: f32) -> (f32, f32) {
    (a.x + a.w * x as f32, a.bottom() - a.h * y.clamp(0.0, 1.0))
}

/// The (x, y) under the mouse.
pub fn mouse_value(a: Area, p: (f32, f32)) -> (f64, f32) {
    (
        (((p.0 - a.x) / a.w.max(1.0)) as f64).clamp(0.0, 1.0),
        ((a.bottom() - p.1) / a.h.max(1.0)).clamp(0.0, 1.0),
    )
}

fn distance(a: (f32, f32), b: (f32, f32)) -> f32 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
}

/// The nearest point within `radius` px.
pub fn point_at(a: Area, points: &[CurvePoint], p: (f32, f32), radius: f32) -> i32 {
    let mut best = -1;
    let mut best_d = radius;
    for (i, pt) in points.iter().enumerate() {
        let d = distance(position(a, pt.x, pt.y), p);
        if d <= best_d {
            best = i as i32;
            best_d = d;
        }
    }
    best
}

/// The tension handle of the segment that ends at point `i` (none on a segment narrower than 14 px).
pub fn handle_position(a: Area, points: &[CurvePoint], i: i32) -> Option<(f32, f32)> {
    if i < 1 || i as usize >= points.len() {
        return None;
    }
    let (x0, x1) = (points[i as usize - 1].x, points[i as usize].x);
    if (x1 - x0) * (a.w as f64) < 14.0 {
        return None;
    }
    let xm = 0.5 * (x0 + x1);
    Some(position(a, xm, level_at(points, xm)))
}

pub fn handle_at(a: Area, points: &[CurvePoint], p: (f32, f32)) -> i32 {
    for i in 1..points.len() as i32 {
        if let Some(h) = handle_position(a, points, i) {
            if distance(h, p) <= 6.0 {
                return i;
            }
        }
    }
    -1
}

/// Adds a point at (x, y), keeping the list sorted by x; its index (the endpoints stay at 0 and 1).
pub fn add_point(points: &mut Vec<CurvePoint>, x: f64, y: f32, tension: f32, mode: i32) -> i32 {
    if points.len() < 2 {
        return -1;
    }
    let x = x.clamp(points[0].x, points[points.len() - 1].x);
    let at = points.partition_point(|p| p.x <= x).max(1).min(points.len() - 1);
    points.insert(at, CurvePoint { x, y: y.clamp(0.0, 1.0), tension: tension.clamp(-1.0, 1.0), mode });
    at as i32
}

/// A right-click on empty space: the mouse value, with y stuck to the curve when it is within 8 px of it (or Shift is
/// held), then the point added with the last used tension. `None` when the curve has no interior to insert into.
pub fn add_point_at(a: Area, points: &mut Vec<CurvePoint>, p: (f32, f32), shift: bool, tension: f32) -> Option<i32> {
    let (x, mut y) = mouse_value(a, p);
    let on_curve = level_at(points, x);
    if shift || (position(a, x, on_curve).1 - p.1).abs() < 8.0 {
        y = on_curve;
    }
    let added = add_point(points, x, y, tension, 0);
    (added >= 0).then_some(added)
}

/// The point menu's header: "Point 2/3: In +0.0 dB  Out -3.2 dB".
pub fn point_menu_header(points: &[CurvePoint], point: i32) -> Option<String> {
    let p = points.get(point.max(0) as usize).filter(|_| point >= 0)?;
    Some(format!(
        "Point {}/{}: In {}  Out {}",
        point + 1,
        points.len(),
        curve_level_text(p.x),
        curve_level_text(p.y as f64)
    ))
}

/// "Type in value..." for a point: the dialog's text as percent, and the value it writes back (clamped to 0..1).
pub fn type_value_text(y: f32) -> String {
    format!("{:.1}", y * 100.0)
}

pub fn typed_value(text: &str) -> f32 {
    (text.trim().parse::<f32>().unwrap_or(0.0) / 100.0).clamp(0.0, 1.0)
}

/// Moves point `i` to (x, y): the first and last points keep their x and never pass their neighbours.
pub fn move_point(points: &mut [CurvePoint], i: i32, x: f64, y: f32) -> i32 {
    if i < 0 || i as usize >= points.len() {
        return -1;
    }
    let k = i as usize;
    let y = y.clamp(0.0, 1.0);
    if k == 0 || k + 1 == points.len() {
        points[k].y = y;
        return i;
    }
    let lo = points[k - 1].x;
    let hi = points[k + 1].x;
    points[k].x = x.clamp(lo, hi);
    points[k].y = y;
    i
}

/// Removes point `i`; the first and the last stay (the curve's ends at x = 0 and x = 1).
pub fn remove_point(points: &mut Vec<CurvePoint>, i: i32) -> bool {
    if i <= 0 || i as usize + 1 >= points.len() {
        return false;
    }
    points.remove(i as usize);
    true
}

/// Which way a positive tension change bends the curve at the handle.
/// No such handle: the neutral sign.
pub fn tension_sign(points: &[CurvePoint], handle: i32) -> f32 {
    if handle < 1 || handle as usize >= points.len() {
        return 1.0;
    }
    let k = handle as usize;
    let mut bent = points.to_vec();
    let start = points[k].tension;
    bent[k].tension = (start + if start > 0.8 { -0.1 } else { 0.1 }).clamp(-1.0, 1.0);
    let xm = 0.5 * (points[k - 1].x + points[k].x);
    let up = (level_at(&bent, xm) - level_at(points, xm)) * (bent[k].tension - start);
    if up < 0.0 { -1.0 } else { 1.0 }
}

/// FL's Maximus graph is the item whose display name is `"maxcurve"` (the `mx168` root cause: it was not
/// hit-tested, so it never took the mouse).
pub fn is_maximus_curve(display: Option<&str>) -> bool {
    display == Some("maxcurve")
}

/// The band the editor shows: the page clamped to Maximus' four bands.
pub fn band_for_page(page: i32) -> i32 {
    page.clamp(0, 3)
}

/// The value tip over a point: `"In …  Out …"` in the axes' dB text.
pub fn tip_text(x: f64, y: f32) -> String {
    format!("In {}  Out {}", curve_level_text(x), curve_level_text(y as f64))
}

/// The graph's hint bars, in FL's order: over a point, over a tension handle, else over the graph.
pub const HINT_POINT: &str = "Point: [LMB] drag moves  [RMB] shape, value, delete  [Alt][RMB] delete";
pub const HINT_HANDLE: &str = "Tension: [LMB] drag up / down bends the segment ([Ctrl] fine)  [RMB] straight";
pub const HINT_GRAPH: &str =
    "Compression curve (input across, output up): [RMB] add a point (hold and drag to place it)  [LMB] drag a point";

/// `mxWrite` writes a curve back only with at least the two endpoints.
pub fn writable(points: &[CurvePoint]) -> bool {
    points.len() >= 2
}

/// The point menu's mode entries: FL's wave-shaper order, keeping only the modes the Maximus engine plays
/// (Single curve, Single curve 2), ticked on the point's mode. Empty for the first point (no segment ends there).
pub fn point_menu_modes(point: &CurvePoint, index: i32) -> Vec<(&'static str, i32, bool)> {
    if index <= 0 {
        return Vec::new();
    }
    const ORDER: [i32; 13] = [0, 2, 10, 7, 11, 1, 8, 12, 9, 3, 4, 5, 6];
    ORDER
        .into_iter()
        .filter(|&m| curve_type_supported(m))
        .map(|m| (flcurve::mode_name(m), m, point.mode == m))
        .collect()
}

/// What the Maximus point menu shows for a point: its header, whether Delete / Paste are enabled, its modes.
#[derive(Clone, Debug, PartialEq)]
pub struct PointMenu {
    pub header: String,
    pub can_delete: bool,
    pub can_paste: bool,
    pub modes: Vec<(&'static str, i32, bool)>,
}

pub fn point_menu(points: &[CurvePoint], point: i32, copied_value: f32) -> Option<PointMenu> {
    let header = point_menu_header(points, point)?;
    let p = points[point as usize];
    Some(PointMenu {
        header,
        // the first point can't be removed (FL); LYNX also keeps the last (it holds the end at x = 1)
        can_delete: point > 0 && point + 1 < points.len() as i32,
        can_paste: copied_value >= 0.0,
        modes: point_menu_modes(&p, point),
    })
}

/// The mouse buttons / modifiers a press carries.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub popup: bool,
    pub alt: bool,
    pub shift: bool,
}

/// What a press on the graph decides (JUCE's mouse events stay host glue around this).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DownAction {
    None,
    DragPoint(i32),
    DragTension { handle: i32, start: f32, sign: f32 },
    AddedPoint(i32),
    DeletedPoint(i32),
    DefaultTension(i32),
    PointMenu(i32),
}

/// What a drag step changed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DragAction {
    MovedPoint { index: i32, x: f64, y: f32 },
    BentTension { handle: i32, tension: f32 },
}

/// The cursor over the graph.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HoverCursor {
    DraggingHand,
    UpDownResize,
    Crosshair,
}

/// The graph's gesture state (`mxMouseDown` / `mxMouseDrag` / `mxMouseMove` / `mxMouseUp`): the point or
/// tension handle being dragged, the drag copy of the points (shown at once while the edit travels to the
/// engine), FL's last-used tension for a new point, and the shared copied value (-1 = none).
#[derive(Clone, Debug, PartialEq)]
pub struct Gesture {
    pub drag_point: i32,
    pub drag_tension: i32,
    pub dragging: bool,
    pub drag_points: Vec<CurvePoint>,
    pub tension_start: f32,
    pub tension_sign: f32,
    pub last_tension: f32,
    pub copied_value: f32,
    pub hover_point: i32,
    pub hover_handle: i32,
}

impl Default for Gesture {
    fn default() -> Self {
        Self {
            drag_point: -1,
            drag_tension: -1,
            dragging: false,
            drag_points: Vec::new(),
            tension_start: 0.0,
            tension_sign: 1.0,
            last_tension: 0.0,
            copied_value: -1.0,
            hover_point: -1,
            hover_handle: -1,
        }
    }
}

impl Gesture {
    /// The points to show: the drag copy while dragging, the stored curve otherwise (`mxPoints`).
    pub fn shown<'a>(&'a self, stored: &'a [CurvePoint]) -> &'a [CurvePoint] {
        if self.dragging { &self.drag_points } else { stored }
    }

    fn begin_drag(&mut self, points: &[CurvePoint]) {
        self.drag_points = points.to_vec();
        self.dragging = true;
    }

    /// A press on the graph. `points` is the host's working copy; the non-drag actions report what changed
    /// there (the caller writes it back through `writable`).
    pub fn mouse_down(&mut self, a: Area, points: &mut Vec<CurvePoint>, p: (f32, f32), mods: Mods) -> DownAction {
        if points.len() < 2 {
            return DownAction::None;
        }
        let point = point_at(a, points, p, 7.0);
        let handle = if point < 0 { handle_at(a, points, p) } else { -1 };
        if mods.popup {
            if point >= 0 && mods.alt { // FL: Alt+right-click deletes the point
                return if remove_point(points, point) {
                    DownAction::DeletedPoint(point)
                } else {
                    DownAction::None
                };
            }
            if point >= 0 {
                return DownAction::PointMenu(point);
            }
            if handle >= 0 { // FL: right-click a tension handle = default tension
                return self.default_tension(points, handle);
            }
            match add_point_at(a, points, p, mods.shift, self.last_tension) {
                Some(at) => {
                    self.drag_point = at;
                    self.begin_drag(points);
                    DownAction::AddedPoint(at)
                }
                None => DownAction::None,
            }
        } else if handle >= 0 && mods.alt { // FL: Alt+click on a handle = default tension
            self.default_tension(points, handle)
        } else if point >= 0 {
            self.drag_point = point;
            self.begin_drag(points);
            DownAction::DragPoint(point)
        } else if handle >= 0 {
            self.drag_tension = handle;
            self.tension_start = points[handle as usize].tension;
            self.tension_sign = tension_sign(points, handle);
            self.begin_drag(points);
            DownAction::DragTension { handle, start: self.tension_start, sign: self.tension_sign }
        } else {
            DownAction::None
        }
    }

    fn default_tension(&mut self, points: &mut [CurvePoint], handle: i32) -> DownAction {
        points[handle as usize].tension = 0.0;
        self.last_tension = 0.0;
        DownAction::DefaultTension(handle)
    }

    /// A drag step: bends the tension handle or moves the point in the drag copy.
    pub fn mouse_drag(&mut self, a: Area, p: (f32, f32), dy_from_start: f32, fine: bool) -> Option<DragAction> {
        if !self.dragging {
            return None;
        }
        if self.drag_tension >= 0 && (self.drag_tension as usize) < self.drag_points.len() {
            let t = dragged_tension(self.tension_start, self.tension_sign, dy_from_start, fine);
            self.drag_points[self.drag_tension as usize].tension = t;
            self.last_tension = t;
            Some(DragAction::BentTension { handle: self.drag_tension, tension: t })
        } else if self.drag_point >= 0 && (self.drag_point as usize) < self.drag_points.len() {
            let (x, y) = mouse_value(a, p);
            move_point(&mut self.drag_points, self.drag_point, x, y);
            Some(DragAction::MovedPoint { index: self.drag_point, x, y })
        } else {
            None
        }
    }

    /// The press ended: no drag follows, whatever was held.
    pub fn mouse_up(&mut self) {
        self.dragging = false;
        self.drag_point = -1;
        self.drag_tension = -1;
    }

    /// Hover over the graph: the point / handle under the mouse and its cursor. Returns whether the hover
    /// changed (a repaint). Leaving the graph: `clear_hover`.
    pub fn mouse_move(&mut self, a: Area, points: &[CurvePoint], p: (f32, f32)) -> (bool, HoverCursor) {
        let point = point_at(a, points, p, 7.0);
        let handle = if point < 0 { handle_at(a, points, p) } else { -1 };
        let changed = point != self.hover_point || handle != self.hover_handle;
        self.hover_point = point;
        self.hover_handle = handle;
        let cursor = if point >= 0 {
            HoverCursor::DraggingHand
        } else if handle >= 0 {
            HoverCursor::UpDownResize
        } else {
            HoverCursor::Crosshair
        };
        (changed, cursor)
    }

    /// The mouse left the graph: clears the hover, reporting whether anything was lit.
    pub fn clear_hover(&mut self) -> bool {
        let changed = self.hover_point >= 0 || self.hover_handle >= 0;
        self.hover_point = -1;
        self.hover_handle = -1;
        changed
    }

    /// The hint bar text for a place in the graph.
    pub fn hint(&self, a: Area, points: &[CurvePoint], p: (f32, f32)) -> &'static str {
        if point_at(a, points, p, 7.0) >= 0 {
            HINT_POINT
        } else if handle_at(a, points, p) >= 0 {
            HINT_HANDLE
        } else {
            HINT_GRAPH
        }
    }

    /// "Copy value": remembers the point's y (the shared copied value).
    pub fn copy_value(&mut self, points: &[CurvePoint], point: i32) {
        if point >= 0 && (point as usize) < points.len() {
            self.copied_value = points[point as usize].y;
        }
    }

    /// "Paste value": writes the copied y into the point; refused while the sentinel (-1) is copied.
    pub fn paste_value(&self, points: &mut [CurvePoint], point: i32) -> bool {
        if self.copied_value >= 0.0 && point >= 0 && (point as usize) < points.len() {
            points[point as usize].y = self.copied_value;
            true
        } else {
            false
        }
    }
}

/// The tension after dragging `dy` pixels up (Ctrl: finer).
pub fn dragged_tension(start: f32, sign: f32, dy: f32, fine: bool) -> f32 {
    let d = -dy / if fine { 600.0 } else { 150.0 };
    (start + sign * d).clamp(-1.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn points() -> Vec<CurvePoint> {
        vec![CurvePoint::new(0.0, 0.0), CurvePoint::new(0.5, 0.5), CurvePoint::new(1.0, 1.0)]
    }

    #[test]
    fn the_level_interpolates_between_points() {
        let p = points();
        assert_eq!(level_at(&p, 0.0), 0.0);
        assert_eq!(level_at(&p, 0.5), 0.5);
        assert_eq!(level_at(&p, 0.75), 0.75);
        assert_eq!(level_at(&p, 2.0), 1.0);
        assert_eq!(level_at(&[], 0.5), 0.0);
        // a flat segment does not divide by zero (FL's law starts at the first point)
        let p = vec![CurvePoint::new(0.0, 0.2), CurvePoint::new(0.0, 0.8)];
        assert_eq!(level_at(&p, 0.0), 0.2);
    }

    #[test]
    fn mouse_mapping_is_clamped() {
        let a = Area::new(10.0, 20.0, 100.0, 50.0);
        assert_eq!(mouse_value(a, (60.0, 45.0)), (0.5, 0.5));
        assert_eq!(mouse_value(a, (-10.0, 1000.0)), (0.0, 0.0));
        assert_eq!(mouse_value(a, (1000.0, -1000.0)), (1.0, 1.0));
        assert_eq!(position(a, 0.5, 0.5), (60.0, 45.0));
    }

    #[test]
    fn hit_tests_and_handles() {
        let a = Area::new(0.0, 0.0, 400.0, 200.0);
        let p = points();
        assert_eq!(point_at(a, &p, position(a, 0.5, 0.5), 7.0), 1);
        assert_eq!(point_at(a, &p, (200.0, 0.0), 7.0), -1);
        let h = handle_position(a, &p, 1).unwrap();
        assert_eq!(h.0, 100.0);
        assert_eq!(handle_at(a, &p, h), 1);
        assert_eq!(handle_at(a, &p, (100.0, 0.0)), -1);
        assert!(handle_position(a, &p, 0).is_none());
        let narrow = Area::new(0.0, 0.0, 10.0, 200.0);
        assert!(handle_position(narrow, &p, 1).is_none());
    }

    #[test]
    fn points_are_added_moved_and_removed() {
        let mut p = points();
        let at = add_point(&mut p, 0.25, 0.45, 0.3, 0);
        assert_eq!(at, 1);
        assert_eq!(p.len(), 4);
        assert_eq!(p[1].x, 0.25);
        assert_eq!(p[1].tension, 0.3);
        assert_eq!(move_point(&mut p, 1, 0.9, 0.4), 1);
        assert_eq!(p[1].x, 0.5); // never passes the next point
        assert_eq!(p[1].y, 0.4);
        assert_eq!(move_point(&mut p, 0, 0.3, 0.1), 0);
        assert_eq!(p[0].x, 0.0); // the ends keep their x
        assert_eq!(p[0].y, 0.1);
        assert_eq!(move_point(&mut p, 3, 0.2, 0.7), 3);
        assert_eq!(p[3].x, 1.0);
        assert!(!remove_point(&mut p, 0));
        assert!(!remove_point(&mut p, 3));
        assert!(remove_point(&mut p, 1));
        assert_eq!(p.len(), 3);
        assert_eq!(move_point(&mut p, 9, 0.0, 0.0), -1);
        assert_eq!(add_point(&mut Vec::new(), 0.5, 0.5, 0.0, 0), -1);
    }

    #[test]
    fn mx168_curve_points_move_and_remove() {
        // From tests/Maximus168xTests.inc (the editor's side of it; the FL layout is maximusfx's).
        let mut pts = vec![
            CurvePoint::new(0.0, 0.0),
            CurvePoint::new(0.25, 0.45),
            CurvePoint::new(0.5, 0.5),
            CurvePoint::new(1.0, 0.5),
        ];
        // "move point": can't pass its neighbours; the ends stay at x = 0 and x = 1
        assert_eq!(move_point(&mut pts, 1, 0.9, 0.4), 1);
        assert_eq!((pts[1].x, pts[1].y), (0.5, 0.4));
        move_point(&mut pts, 0, 0.3, 0.1);
        assert_eq!((pts[0].x, pts[0].y), (0.0, 0.1));
        move_point(&mut pts, 3, 0.2, 0.7);
        assert_eq!((pts[3].x, pts[3].y), (1.0, 0.7));
        // "delete point": FL refuses the first one; LYNX keeps the last too
        assert!(!remove_point(&mut pts, 0) && !remove_point(&mut pts, 3));
        assert!(remove_point(&mut pts, 1) && pts.len() == 3);
    }

    #[test]
    fn segment_shapes_follow_fls_law() {
        let straight = points();
        let shape = curve_shape(&straight, 8);
        assert_eq!(shape.len(), 9);
        assert!((shape[4] - 0.5).abs() < 1e-6);
        let mut bent = straight.clone();
        bent[1].tension = 0.4;
        let curved = curve_shape(&bent, 8);
        assert_eq!(curved.len(), 9);
        assert!((curved[0] - 0.0).abs() < 1e-6);
        assert!((curved[4] - 0.5).abs() < 1e-6); // the points themselves don't move
        assert!((curved[2] - shape[2]).abs() > 0.01);
        // a mode the Maximus engine doesn't play gives no shape (and level_at falls back to a line)
        let mut unplayed = straight.clone();
        unplayed[1].mode = flcurve::HOLD;
        assert!(curve_shape(&unplayed, 8).is_empty());
        assert!((level_at(&unplayed, 0.25) - 0.25).abs() < 1e-6);
    }

    #[test]
    fn levels_read_as_db() {
        assert_eq!(curve_level_text(0.5), "+0.0 dB");
        assert_eq!(curve_level_text(0.0), "-inf dB");
        assert!(curve_level_text(1.0).ends_with("dB"));
        assert!(curve_level_text(-1.0) == "-inf dB");
    }

    #[test]
    fn a_new_point_sticks_to_the_curve_within_8_px_or_with_shift() {
        let a = Area::new(0.0, 0.0, 100.0, 100.0);
        let mut pts = vec![CurvePoint::new(0.0, 0.0), CurvePoint::new(1.0, 1.0)];
        // x = 0.5, the curve is at y = 0.5 (y px 50); 5 px away sticks
        let at = add_point_at(a, &mut pts, (50.0, 45.0), false, 0.25).unwrap();
        assert_eq!(at, 1);
        assert!((pts[1].y - 0.5).abs() < 1e-6, "stuck to the curve");
        assert_eq!(pts[1].tension, 0.25);
        // 20 px away does not stick
        let mut pts = vec![CurvePoint::new(0.0, 0.0), CurvePoint::new(1.0, 1.0)];
        add_point_at(a, &mut pts, (50.0, 30.0), false, 0.0).unwrap();
        assert!((pts[1].y - 0.7).abs() < 1e-6);
        // Shift always sticks
        let mut pts = vec![CurvePoint::new(0.0, 0.0), CurvePoint::new(1.0, 1.0)];
        add_point_at(a, &mut pts, (50.0, 30.0), true, 0.0).unwrap();
        assert!((pts[1].y - 0.5).abs() < 1e-6);
        // fewer than two points: nothing to insert into
        let mut one = vec![CurvePoint::new(0.0, 0.0)];
        assert_eq!(add_point_at(a, &mut one, (50.0, 50.0), false, 0.0), None);
    }

    #[test]
    fn the_point_menu_header_and_typed_value() {
        let pts = points();
        assert_eq!(point_menu_header(&pts, 1).unwrap(), "Point 2/3: In +0.0 dB  Out +0.0 dB");
        assert!(point_menu_header(&pts, 9).is_none());
        assert!(point_menu_header(&pts, -1).is_none());
        assert_eq!(type_value_text(0.456), "45.6");
        assert!((typed_value("45.6") - 0.456).abs() < 1e-6);
        assert_eq!(typed_value("150"), 1.0);
        assert_eq!(typed_value("-5"), 0.0);
        assert_eq!(typed_value("abc"), 0.0);
    }

    #[test]
    fn the_graph_presses_follow_fls_envelope_editor() {
        // mxMouseDown, from MaximusCurveEditor.inc: right-click adds / menus / deletes, left-drag moves,
        // Alt on a handle straightens. A press with fewer than two points does nothing.
        let a = Area::new(0.0, 0.0, 400.0, 200.0);
        let mut g = Gesture::default();
        assert_eq!(g.copied_value, -1.0);
        let mut empty: Vec<CurvePoint> = Vec::new();
        assert_eq!(g.mouse_down(a, &mut empty, (200.0, 100.0), Mods::default()), DownAction::None);

        let mut pts = points();
        // left press on the middle point drags it; the drag copy is what is shown while dragging
        assert_eq!(g.mouse_down(a, &mut pts, position(a, 0.5, 0.5), Mods::default()), DownAction::DragPoint(1));
        assert!(g.dragging && g.shown(&pts).len() == 3);
        let moved = g.mouse_drag(a, position(a, 0.25, 0.25), 0.0, false).unwrap();
        assert_eq!(moved, DragAction::MovedPoint { index: 1, x: 0.25, y: 0.25 });
        assert_eq!(g.shown(&pts)[1].x, 0.25); // the stored curve is untouched until write-back
        g.mouse_up();
        assert!(!g.dragging && g.drag_point == -1 && g.drag_tension == -1);
        assert_eq!(g.shown(&pts), pts.as_slice());

        // right press on a point opens its menu; Alt+right deletes an interior point but never the ends
        assert_eq!(g.mouse_down(a, &mut pts, position(a, 0.5, 0.5), Mods { popup: true, ..Default::default() }), DownAction::PointMenu(1));
        let alt_right = Mods { popup: true, alt: true, ..Default::default() };
        assert_eq!(g.mouse_down(a, &mut pts, position(a, 0.0, 0.0), alt_right), DownAction::None);
        assert_eq!(pts.len(), 3);
        assert_eq!(g.mouse_down(a, &mut pts, position(a, 0.5, 0.5), alt_right), DownAction::DeletedPoint(1));
        assert_eq!(pts.len(), 2);

        // right press on empty space adds a point with the last tension, dragged while held
        g.last_tension = 0.3;
        let at = g.mouse_down(a, &mut pts, (200.0, 90.0), Mods { popup: true, ..Default::default() });
        assert_eq!(at, DownAction::AddedPoint(1));
        assert_eq!(pts[1].tension, 0.3);
        g.mouse_up();

        // left press on the tension handle bends it; Alt+press (or right press) on it straightens it,
        // and straightening also clears the remembered tension
        pts = points();
        let h = handle_position(a, &pts, 1).unwrap();
        assert_eq!(g.mouse_down(a, &mut pts, h, Mods::default()), DownAction::DragTension { handle: 1, start: 0.0, sign: 1.0 });
        let bent = g.mouse_drag(a, h, -75.0, false).unwrap();
        assert_eq!(bent, DragAction::BentTension { handle: 1, tension: 0.5 });
        assert_eq!(g.last_tension, 0.5);
        g.mouse_up();
        assert_eq!(g.mouse_down(a, &mut pts, h, Mods { alt: true, ..Default::default() }), DownAction::DefaultTension(1));
        assert_eq!(pts[1].tension, 0.0);
        assert_eq!(g.last_tension, 0.0);
    }

    #[test]
    fn hover_hint_tip_and_the_point_menu() {
        let a = Area::new(0.0, 0.0, 400.0, 200.0);
        let pts = points();
        let mut g = Gesture::default();
        // mxMouseMove: a point takes the hand, a handle the up/down cursor, empty graph the crosshair
        assert_eq!(g.mouse_move(a, &pts, position(a, 0.5, 0.5)), (true, HoverCursor::DraggingHand));
        assert_eq!(g.mouse_move(a, &pts, position(a, 0.5, 0.5)).0, false); // unchanged: no repaint
        let h = handle_position(a, &pts, 1).unwrap();
        assert_eq!(g.mouse_move(a, &pts, h), (true, HoverCursor::UpDownResize));
        assert_eq!(g.mouse_move(a, &pts, (200.0, 170.0)), (true, HoverCursor::Crosshair));
        assert!(!g.clear_hover()); // the crosshair move already cleared the hover
        // mxHint, in its order
        assert_eq!(g.hint(a, &pts, position(a, 0.5, 0.5)), HINT_POINT);
        assert_eq!(g.hint(a, &pts, h), HINT_HANDLE);
        assert_eq!(g.hint(a, &pts, (200.0, 170.0)), HINT_GRAPH);
        // mxShowTip
        assert_eq!(tip_text(0.5, 0.5), "In +0.0 dB  Out +0.0 dB");
        // mxPointMenu: header, Delete (never the ends), the modes the engine plays, Paste gated on a copy
        let menu = point_menu(&pts, 1, -1.0).unwrap();
        assert_eq!(menu.header, "Point 2/3: In +0.0 dB  Out +0.0 dB");
        assert!(menu.can_delete && !menu.can_paste);
        assert_eq!(menu.modes, vec![("Single curve", 0, true), ("Single curve 2", 7, false)]);
        let first = point_menu(&pts, 0, 0.25).unwrap();
        assert!(!first.can_delete && first.can_paste && first.modes.is_empty());
        assert!(point_menu(&pts, 9, -1.0).is_none());
        // copy / paste round-trips through the shared copied value
        g.copy_value(&pts, 1);
        assert_eq!(g.copied_value, 0.5);
        let mut moved = pts.clone();
        moved[1].y = 0.1;
        assert!(g.paste_value(&mut moved, 1) && moved[1].y == 0.5);
        assert!(!g.paste_value(&mut moved, 9));
        // the graph identity and band clamp, and the write-back guard
        assert!(is_maximus_curve(Some("maxcurve")) && !is_maximus_curve(Some("waveshaper")) && !is_maximus_curve(None));
        assert_eq!((band_for_page(-1), band_for_page(2), band_for_page(9)), (0, 2, 3));
        assert!(!writable(&pts[..1]) && writable(&pts));
    }

    #[test]
    fn the_played_modes_and_shape_edges() {
        let a = Area::new(1.0, 2.0, 3.0, 4.0);
        assert_eq!(a.bottom(), 6.0);
        // only FL's single curve and single curve 2 are played
        for mode in 0..=12 {
            assert_eq!(curve_type_supported(mode), mode == 0 || mode == 7, "{mode}");
        }
        // the mode block: none for the first point, else the played modes in FL's order, the point's ticked
        let mut p = CurvePoint::new(0.5, 0.5);
        p.mode = 7;
        assert!(point_menu_modes(&p, -1).is_empty() && point_menu_modes(&p, 0).is_empty());
        assert_eq!(point_menu_modes(&p, 1), vec![("Single curve", 0, false), ("Single curve 2", 7, true)]);
        assert_eq!(point_menu_modes(&CurvePoint::new(0.5, 0.5), 2), vec![("Single curve", 0, true), ("Single curve 2", 7, false)]);
        // the sampled shape: n + 1 points, empty for no points or n < 1
        let pts = points();
        assert!(curve_shape(&pts, 0).is_empty());
        assert!(curve_shape(&pts, -1).is_empty());
        assert_eq!(curve_shape(&pts, 1).len(), 2);
        assert!(curve_shape(&[], 8).is_empty());
        // the first point ends no segment, so its mode does not matter; a later unplayed mode empties the shape
        let mut first_unplayed = pts.clone();
        first_unplayed[0].mode = flcurve::HOLD;
        assert!(!curve_shape(&first_unplayed, 8).is_empty());
        let mut later_unplayed = pts.clone();
        later_unplayed[2].mode = flcurve::HOLD;
        assert!(curve_shape(&later_unplayed, 8).is_empty());
    }

    #[test]
    fn hit_test_boundaries_are_inclusive() {
        let a = Area::new(0.0, 0.0, 100.0, 100.0);
        let pts = vec![CurvePoint::new(0.0, 0.0), CurvePoint::new(1.0, 1.0)];
        let at = position(a, 0.5, 0.5);
        let p1 = position(a, 1.0, 1.0);
        // the C++ uses <= for both the point radius and the handle distance
        assert_eq!(point_at(a, &pts, (p1.0 + 7.0, p1.1), 7.0), 1);
        assert_eq!(point_at(a, &pts, (p1.0 + 7.1, p1.1), 7.0), -1);
        // equal distances: the later point wins
        let dup = vec![CurvePoint::new(0.5, 0.5), CurvePoint::new(0.5, 0.5)];
        assert_eq!(point_at(a, &dup, at, 7.0), 1);
        let h = handle_position(a, &pts, 1).unwrap();
        assert_eq!(handle_at(a, &pts, (h.0 + 6.0, h.1)), 1);
        assert_eq!(handle_at(a, &pts, (h.0 + 6.1, h.1)), -1);
        // a segment narrower than 14 px has no handle
        let narrow = vec![CurvePoint::new(0.0, 0.0), CurvePoint::new(0.139, 1.0)];
        assert!(handle_position(a, &narrow, 1).is_none());
        let wide = vec![CurvePoint::new(0.0, 0.0), CurvePoint::new(0.15, 1.0)];
        assert!(handle_position(a, &wide, 1).is_some());
    }

    #[test]
    fn points_stay_sorted_and_clamped_when_added() {
        let mut p = points();
        assert_eq!(add_point(&mut p, -1.0, 2.0, -3.0, 5), 1);
        assert_eq!(p[1], CurvePoint { x: 0.0, y: 1.0, tension: -1.0, mode: 5 });
        // an equal x goes after the existing ones, before the next larger x
        let mut p = points();
        assert_eq!(add_point(&mut p, 0.5, 0.2, 0.0, 0), 2);
        assert_eq!(p.iter().map(|q| q.x).collect::<Vec<_>>(), vec![0.0, 0.5, 0.5, 1.0]);
        // past the end clamps to the last endpoint and inserts before it
        assert_eq!(add_point(&mut p, 2.0, 0.5, 0.0, 0), 3);
        assert_eq!((p[3].x, p[4].x), (1.0, 1.0));
    }

    #[test]
    fn hover_and_copied_value_edges() {
        let a = Area::new(0.0, 0.0, 400.0, 200.0);
        let pts = points();
        let mut g = Gesture::default();
        assert!(!g.clear_hover()); // nothing lit
        assert_eq!(g.mouse_move(a, &pts, position(a, 0.5, 0.5)), (true, HoverCursor::DraggingHand));
        assert_eq!(g.hover_point, 1);
        assert!(g.clear_hover());
        assert!(!g.clear_hover());
        // the sentinel -1 refuses; 0 is a real copied value
        let mut moved = pts.clone();
        assert!(!g.paste_value(&mut moved, 1));
        g.copy_value(&pts, 1);
        assert_eq!(g.copied_value, 0.5);
        assert!(g.paste_value(&mut moved, 1) && moved[1].y == 0.5);
        let mut zero = pts.clone();
        zero[1].y = 0.0;
        g.copy_value(&zero, 1);
        assert_eq!(g.copied_value, 0.0);
        assert!(g.paste_value(&mut moved, 1) && moved[1].y == 0.0);
        // an out-of-range point copies nothing
        g.copy_value(&pts, 9);
        assert_eq!(g.copied_value, 0.0);
        assert!(!g.paste_value(&mut moved, 9));
    }

    #[test]
    fn add_point_sticks_only_under_8_px() {
        let a = Area::new(0.0, 0.0, 100.0, 100.0);
        let fresh = || vec![CurvePoint::new(0.0, 0.0), CurvePoint::new(1.0, 1.0)];
        // x = 0.5, the curve is at y = 0.5 (y px 50)
        let mut pts = fresh();
        add_point_at(a, &mut pts, (50.0, 58.0), false, 0.0).unwrap();
        assert!((pts[1].y - 0.42).abs() < 1e-6, "exactly 8 px does not stick");
        let mut pts = fresh();
        add_point_at(a, &mut pts, (50.0, 57.9), false, 0.0).unwrap();
        assert!((pts[1].y - 0.5).abs() < 1e-6, "just under 8 px sticks");
        // Shift sticks at any distance
        let mut pts = fresh();
        add_point_at(a, &mut pts, (50.0, 58.0), true, 0.0).unwrap();
        assert!((pts[1].y - 0.5).abs() < 1e-6);
    }

    #[test]
    fn guards_and_the_handle_menu_at_the_edges() {
        let a = Area::new(0.0, 0.0, 400.0, 200.0);
        let pts = points();
        assert!(writable(&pts[..2]));
        assert!(!writable(&[]));
        assert_eq!((band_for_page(i32::MIN), band_for_page(i32::MAX)), (0, 3));
        assert!(is_maximus_curve(Some("maxcurve")));
        assert!(!is_maximus_curve(Some("MaxCurve")));
        // Paste is gated on the sentinel -1; 0 is a real copied value
        assert!(point_menu(&pts, 1, 0.0).unwrap().can_paste);
        assert!(!point_menu(&pts, 1, -1.0).unwrap().can_paste);
        assert!(point_menu(&pts, 0, 0.0).unwrap().modes.is_empty());

        // right-click on a tension handle: FL's default tension also clears the remembered one
        let mut pts = points();
        pts[1].tension = 0.5;
        let mut g = Gesture { last_tension: 0.5, ..Default::default() };
        let h = handle_position(a, &pts, 1).unwrap();
        assert_eq!(g.mouse_down(a, &mut pts, h, Mods { popup: true, ..Default::default() }), DownAction::DefaultTension(1));
        assert_eq!((pts[1].tension, g.last_tension), (0.0, 0.0));
        // a drag after the press ended does nothing
        g.mouse_up();
        assert_eq!(g.mouse_drag(a, h, -10.0, false), None);
    }

    #[test]
    fn prop_gesture_sequences_keep_the_curve_sorted_and_in_range() {
        // seeded xorshift (no proptest dependency), same discipline as point_edit's property tests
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
        }
        fn assert_curve(points: &[CurvePoint]) {
            for w in points.windows(2) {
                assert!(w[0].x <= w[1].x, "curve x unsorted: {points:?}");
            }
            for p in points {
                assert!((0.0..=1.0).contains(&p.x), "x out of 0..1: {p:?}");
                assert!((0.0..=1.0).contains(&p.y), "y out of 0..1: {p:?}");
                assert!((-1.0..=1.0).contains(&p.tension), "tension out of -1..1: {p:?}");
            }
        }
        let a = Area::new(0.0, 0.0, 400.0, 200.0);
        for seed in [3u64, 11] {
            let mut rng = Rng(seed);
            let mut pts = vec![CurvePoint::new(0.0, 0.0), CurvePoint::new(0.5, 0.5), CurvePoint::new(1.0, 0.5)];
            let mut g = Gesture::default();
            // the sentinel starts unpasted: paste writes nothing until a real value is copied
            assert!(!g.paste_value(&mut pts, 1));
            assert_eq!(pts[1].y, 0.5);
            for _ in 0..200 {
                let pos = (rng.unit() * 440.0 - 20.0, rng.unit() * 240.0 - 20.0);
                let mods = Mods { popup: rng.below(2) == 1, alt: rng.below(2) == 1, shift: rng.below(2) == 1 };
                match rng.below(4) {
                    0 => {
                        g.mouse_down(a, &mut pts, pos, mods);
                    }
                    1 => {
                        g.mouse_drag(a, pos, rng.unit() * 400.0 - 200.0, rng.below(2) == 1);
                        if g.dragging {
                            pts = g.drag_points.clone();
                        }
                    }
                    2 => g.mouse_up(),
                    _ => {
                        let at = rng.below(4) as i32 - 1;
                        if rng.below(2) == 0 {
                            g.copy_value(&pts, at);
                        } else {
                            g.paste_value(&mut pts, at);
                        }
                        g.mouse_move(a, &pts, pos);
                    }
                }
                assert_curve(&pts);
                assert_curve(g.shown(&pts));
                if g.dragging {
                    assert_curve(&g.drag_points);
                }
            }
        }
        // empty / single-point curves: every gesture helper is total
        let mut g = Gesture::default();
        for mut pts in [Vec::new(), vec![CurvePoint::new(0.0, 0.5)]] {
            assert_eq!(g.mouse_down(a, &mut pts, (10.0, 10.0), Mods::default()), DownAction::None);
            assert!(g.mouse_drag(a, (10.0, 10.0), 10.0, false).is_none());
            assert_eq!(tension_sign(&pts, -1), 1.0);
            assert_eq!(tension_sign(&pts, 0), 1.0);
            assert_eq!(tension_sign(&pts, 99), 1.0);
            assert!(!writable(&pts));
            assert!(point_menu(&pts, 0, -1.0).is_none() || !pts.is_empty());
        }
    }

    #[test]
    fn tension_drag() {
        let p = points();
        assert_eq!(tension_sign(&p, 1), 1.0);
        assert!((dragged_tension(0.0, 1.0, -75.0, false) - 0.5).abs() < 1e-6);
        assert!((dragged_tension(0.0, 1.0, -75.0, true) - 0.125).abs() < 1e-6);
        assert_eq!(dragged_tension(0.9, 1.0, -150.0, false), 1.0);
    }
}

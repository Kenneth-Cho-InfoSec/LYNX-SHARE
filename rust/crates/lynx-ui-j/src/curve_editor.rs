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
pub fn tension_sign(points: &[CurvePoint], handle: i32) -> f32 {
    let k = handle as usize;
    let mut bent = points.to_vec();
    let start = points[k].tension;
    bent[k].tension = (start + if start > 0.8 { -0.1 } else { 0.1 }).clamp(-1.0, 1.0);
    let xm = 0.5 * (points[k - 1].x + points[k].x);
    let up = (level_at(&bent, xm) - level_at(points, xm)) * (bent[k].tension - start);
    if up < 0.0 { -1.0 } else { 1.0 }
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
    fn tension_drag() {
        let p = points();
        assert_eq!(tension_sign(&p, 1), 1.0);
        assert!((dragged_tension(0.0, 1.0, -75.0, false) - 0.5).abs() < 1e-6);
        assert!((dragged_tension(0.0, 1.0, -75.0, true) - 0.125).abs() < 1e-6);
        assert_eq!(dragged_tension(0.9, 1.0, -150.0, false), 1.0);
    }
}

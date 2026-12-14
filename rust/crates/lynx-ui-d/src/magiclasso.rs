//! FL Studio 2026's Playlist / Piano roll "Magic lasso": the mouse trail and the polygon tests.
//! Port of `src/core/MagicLasso.h`, pure geometry.

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LassoRect {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

pub fn distance(a: Point, b: Point) -> f64 {
    ((a.x - b.x).powi(2) + (a.y - b.y).powi(2)).sqrt()
}

pub fn point_segment_distance(p: Point, a: Point, b: Point) -> f64 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let len2 = dx * dx + dy * dy;
    if len2 <= 0.0 {
        return distance(p, a);
    }
    let t = (((p.x - a.x) * dx + (p.y - a.y) * dy) / len2).clamp(0.0, 1.0);
    distance(p, Point { x: a.x + t * dx, y: a.y + t * dy })
}

fn cross(o: Point, p: Point, q: Point) -> f64 {
    (p.x - o.x) * (q.y - o.y) - (p.y - o.y) * (q.x - o.x)
}

pub fn segments_cross(a: Point, b: Point, c: Point, d: Point) -> bool {
    let d1 = cross(c, d, a);
    let d2 = cross(c, d, b);
    let d3 = cross(a, b, c);
    let d4 = cross(a, b, d);
    ((d1 > 0.0) != (d2 > 0.0)) && ((d3 > 0.0) != (d4 > 0.0)) && d1 != 0.0 && d2 != 0.0 && d3 != 0.0 && d4 != 0.0
}

/// The shortest distance between segments `ab` and `cd` (0 when they cross).
pub fn segment_distance(a: Point, b: Point, c: Point, d: Point) -> f64 {
    if segments_cross(a, b, c, d) {
        return 0.0;
    }
    point_segment_distance(a, c, d)
        .min(point_segment_distance(b, c, d))
        .min(point_segment_distance(c, a, b))
        .min(point_segment_distance(d, a, b))
}

/// Non-zero winding.
pub fn inside_polygon(poly: &[Point], p: Point) -> bool {
    let mut winding = 0;
    let n = poly.len();
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        let side = (b.x - a.x) * (p.y - a.y) - (p.x - a.x) * (b.y - a.y);
        if a.y <= p.y {
            if b.y > p.y && side > 0.0 {
                winding += 1;
            }
        } else if b.y <= p.y && side < 0.0 {
            winding -= 1;
        }
    }
    winding != 0
}

/// The rectangle lies wholly in the polygon: its corners are inside and no polygon edge crosses it.
pub fn rect_inside_polygon(poly: &[Point], r: LassoRect) -> bool {
    if poly.len() < 3 {
        return false;
    }
    let corners = [
        Point { x: r.left, y: r.top },
        Point { x: r.right, y: r.top },
        Point { x: r.right, y: r.bottom },
        Point { x: r.left, y: r.bottom },
    ];
    for c in corners {
        if !inside_polygon(poly, c) {
            return false;
        }
    }
    let n = poly.len();
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        if (a.x > r.left && a.x < r.right && a.y > r.top && a.y < r.bottom)
            || (b.x > r.left && b.x < r.right && b.y > r.top && b.y < r.bottom)
        {
            return false;
        }
        for k in 0..4 {
            if segments_cross(a, b, corners[k], corners[(k + 1) % 4]) {
                return false;
            }
        }
    }
    true
}

/// FL's test rectangle of a clip: the bounds inset so the trail has to go around its middle.
pub fn inner_rect(clip: LassoRect) -> LassoRect {
    let w = (clip.right - clip.left - 6.0).max(0.0);
    let h = (clip.bottom - clip.top - 6.0).max(0.0);
    let dx = (16.0f64.max((w / 8.0).floor())).min((w / 2.0).floor());
    let dy = (8.0f64.max((h / 4.0).floor())).min((h / 2.0).floor());
    let mut r = LassoRect {
        left: (clip.left + dx).max(0.0),
        top: clip.top + dy,
        right: clip.right - dx,
        bottom: clip.bottom - dy,
    };
    r.right = r.right.max(r.left + 1.0);
    r.bottom = r.bottom.max(r.top + 1.0);
    r
}

/// The mouse trail; a move returns the polygon when the trail just closed.
#[derive(Clone, Debug, Default)]
pub struct Trail {
    points: Vec<Point>,
    last_ms: u32,
    has_last: bool,
}

impl Trail {
    pub fn clear(&mut self) {
        self.points.clear();
    }

    pub fn points(&self) -> &[Point] {
        &self.points
    }

    /// A mouse move at `ms`; `captured`: a button is down. Returns the closed loop (empty otherwise).
    pub fn move_to(&mut self, p: Point, ms: u32, captured: bool) -> Vec<Point> {
        if captured || (self.has_last && ms.wrapping_sub(self.last_ms) > 200) {
            self.points.clear();
        }
        self.has_last = true;
        self.last_ms = ms;
        let mut out = Vec::new();
        if let Some(last) = self.points.last() {
            if last.x == p.x && last.y == p.y {
                return out;
            }
        }
        let mut step = 1.0e9;
        if let Some(last) = self.points.last() {
            step = distance(*last, p);
            if step < 4.0 {
                return out;
            }
        }
        self.points.push(p);
        let n = self.points.len();
        if n > 10 {
            let a = self.points[n - 2];
            let b = self.points[n - 1];
            let (min_x, max_x) = (a.x.min(b.x) - 18.0, a.x.max(b.x) + 18.0);
            let (min_y, max_y) = (a.y.min(b.y) - 18.0, a.y.max(b.y) + 18.0);
            let mut i = 0;
            while i + 8 <= n {
                let c = self.points[i];
                let d = self.points[i + 1];
                if c.x.max(d.x) > min_x
                    && c.x.min(d.x) < max_x
                    && c.y.max(d.y) > min_y
                    && c.y.min(d.y) < max_y
                    && segment_distance(a, b, c, d) < 18.0
                {
                    out = self.points[i..].to_vec();
                    break;
                }
                i += 1;
            }
        }
        if step < 12.0 && !self.points.is_empty() {
            self.points.pop();
        }
        if self.points.len() > 275 {
            let keep = self.points.len() - 250;
            self.points.drain(..keep);
        }
        out
    }
}

/// What a closed loop does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Result {
    #[default]
    Nothing,
    Select,
    ZoomToSelection,
}

/// `shift` held or nothing selected: add the enclosed to the selection; otherwise zoom when the loop
/// encloses exactly the selected ones.
pub fn decide(enclosed: &[usize], shift: bool, selected_count: usize, enclosed_selected: &[bool]) -> Result {
    let count = enclosed.len() + usize::from(shift);
    if shift || selected_count == 0 {
        return if count > 1 { Result::Select } else { Result::Nothing };
    }
    if enclosed.len() < 2 || enclosed.len() != selected_count {
        return Result::Nothing;
    }
    if enclosed_selected.iter().all(|&b| b) {
        Result::ZoomToSelection
    } else {
        Result::Nothing
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(s: f64) -> Vec<Point> {
        vec![
            Point { x: 0.0, y: 0.0 },
            Point { x: s, y: 0.0 },
            Point { x: s, y: s },
            Point { x: 0.0, y: s },
        ]
    }

    #[test]
    fn geometry() {
        assert_eq!(segment_distance(Point { x: 0.0, y: 0.0 }, Point { x: 10.0, y: 0.0 }, Point { x: 5.0, y: 5.0 }, Point { x: 5.0, y: -5.0 }), 0.0);
        assert!((segment_distance(Point { x: 0.0, y: 0.0 }, Point { x: 10.0, y: 0.0 }, Point { x: 5.0, y: 5.0 }, Point { x: 5.0, y: 9.0 }) - 5.0).abs() < 1e-9);
        assert!(inside_polygon(&square(10.0), Point { x: 5.0, y: 5.0 }));
        assert!(!inside_polygon(&square(10.0), Point { x: 15.0, y: 5.0 }));
        assert!(rect_inside_polygon(&square(100.0), LassoRect { left: 10.0, top: 10.0, right: 20.0, bottom: 20.0 }));
        assert!(!rect_inside_polygon(&square(100.0), LassoRect { left: 90.0, top: 10.0, right: 110.0, bottom: 20.0 }));
        let inner = inner_rect(LassoRect { left: 0.0, top: 0.0, right: 100.0, bottom: 100.0 });
        assert!(inner.left >= 16.0 && inner.right <= 84.0);
    }

    #[test]
    fn trail_closes_on_itself() {
        let mut t = Trail::default();
        let mut ms = 0;
        let mut closed = Vec::new();
        // go round a 100 px square in 20 px steps (points under 12 px from the last kept one are dropped,
        // and the loop test needs more than 10 points: MagicLasso.h) and come back near the first leg
        let mut path: Vec<(f64, f64)> = Vec::new();
        for i in 0..=5 { path.push((i as f64 * 20.0, 0.0)); }
        for i in 1..=5 { path.push((100.0, i as f64 * 20.0)); }
        for i in 1..=5 { path.push((100.0 - i as f64 * 20.0, 100.0)); }
        for i in 1..=4 { path.push((0.0, 100.0 - i as f64 * 20.0)); }
        path.push((0.0, 10.0));
        for (x, y) in path {
            ms += 10;
            let loop_ = t.move_to(Point { x, y }, ms, false);
            if !loop_.is_empty() {
                closed = loop_;
            }
        }
        assert!(!closed.is_empty());
        // a capture clears the trail (the captured move's own point starts the new one)
        t.move_to(Point { x: 50.0, y: 50.0 }, ms + 10, true);
        assert_eq!(t.points(), &[Point { x: 50.0, y: 50.0 }]);
    }

    #[test]
    fn decisions() {
        assert_eq!(decide(&[1, 2], false, 0, &[false, false]), Result::Select);
        assert_eq!(decide(&[1], false, 0, &[false]), Result::Nothing);
        assert_eq!(decide(&[1], true, 0, &[false]), Result::Select); // Shift counts
        assert_eq!(decide(&[1, 2], false, 2, &[true, true]), Result::ZoomToSelection);
        assert_eq!(decide(&[1, 2], false, 2, &[true, false]), Result::Nothing);
        assert_eq!(decide(&[1, 2], false, 3, &[true, true]), Result::Nothing);
    }
}

//! Port of `src/core/MagicLasso.h`: FL's Playlist "Magic lasso" (the trail the mouse leaves with no button down,
//! the polygon it closes into and what the loop does with the clips). Pure geometry; the Playlist applies it.
//! Tests from `tests/Playlist189gTests.inc`.

use std::f64::consts::TAU;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

pub fn distance(a: Point, b: Point) -> f64 {
    (a.x - b.x).hypot(a.y - b.y)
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
    let (d1, d2, d3, d4) = (cross(c, d, a), cross(c, d, b), cross(a, b, c), cross(a, b, d));
    ((d1 > 0.0) != (d2 > 0.0)) && ((d3 > 0.0) != (d4 > 0.0)) && d1 != 0.0 && d2 != 0.0 && d3 != 0.0 && d4 != 0.0
}

/// The shortest distance between segments ab and cd (0 when they cross).
pub fn segment_distance(a: Point, b: Point, c: Point, d: Point) -> f64 {
    if segments_cross(a, b, c, d) {
        return 0.0;
    }
    point_segment_distance(a, c, d)
        .min(point_segment_distance(b, c, d))
        .min(point_segment_distance(c, a, b))
        .min(point_segment_distance(d, a, b))
}

/// Non-zero winding (FL's CreatePolygonRgn WINDING).
pub fn inside_polygon(poly: &[Point], p: Point) -> bool {
    let mut winding = 0;
    let n = poly.len();
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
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
pub fn rect_inside_polygon(poly: &[Point], r: Rect) -> bool {
    if poly.len() < 3 {
        return false;
    }
    let corners = [
        Point { x: r.left, y: r.top },
        Point { x: r.right, y: r.top },
        Point { x: r.right, y: r.bottom },
        Point { x: r.left, y: r.bottom },
    ];
    for &c in &corners {
        if !inside_polygon(poly, c) {
            return false;
        }
    }
    let n = poly.len();
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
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

/// FL's test rectangle of a clip: the clip's bounds inset so the trail has to go around its middle.
pub fn inner_rect(clip: Rect) -> Rect {
    let w = (clip.right - clip.left - 6.0).max(0.0);
    let h = (clip.bottom - clip.top - 6.0).max(0.0);
    let dx = (w / 8.0).floor().max(16.0).min((w / 2.0).floor());
    let dy = (h / 4.0).floor().max(8.0).min((h / 2.0).floor());
    let mut r = Rect {
        left: (clip.left + dx).max(0.0),
        top: clip.top + dy,
        right: clip.right - dx,
        bottom: clip.bottom - dy,
    };
    r.right = r.right.max(r.left + 1.0);
    r.bottom = r.bottom.max(r.top + 1.0);
    r
}

/// The trail of the mouse: closes into a loop and keeps its last 250 points.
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

    /// A mouse move at `ms`; `captured`: a button is down. Returns the polygon when the trail just closed.
    pub fn moved(&mut self, p: Point, ms: u32, captured: bool) -> Vec<Point> {
        if captured || (self.has_last && ms.wrapping_sub(self.last_ms) > 200) {
            self.points.clear();
        }
        self.has_last = true;
        self.last_ms = ms;
        let mut done = Vec::new();
        if let Some(last) = self.points.last() {
            if last.x == p.x && last.y == p.y {
                return done;
            }
        }
        let mut step = 1.0e9;
        if let Some(last) = self.points.last() {
            step = distance(*last, p);
            if step < 4.0 {
                return done;
            }
        }
        self.points.push(p);
        let n = self.points.len();
        if n > 10 {
            let (a, b) = (self.points[n - 2], self.points[n - 1]);
            let (min_x, max_x) = (a.x.min(b.x) - 18.0, a.x.max(b.x) + 18.0);
            let (min_y, max_y) = (a.y.min(b.y) - 18.0, a.y.max(b.y) + 18.0);
            for i in 0..=n - 8 {
                let (c, d) = (self.points[i], self.points[i + 1]);
                if c.x.max(d.x) <= min_x || c.x.min(d.x) >= max_x || c.y.max(d.y) <= min_y || c.y.min(d.y) >= max_y {
                    continue;
                }
                if segment_distance(a, b, c, d) < 18.0 {
                    done = self.points[i..].to_vec();
                    break;
                }
            }
        }
        if step < 12.0 {
            self.points.pop();
        }
        if self.points.len() > 275 {
            let from = self.points.len() - 250;
            self.points.drain(..from);
        }
        done
    }
}

/// What a closed loop does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Result {
    Nothing,
    Select,
    ZoomToSelection,
}

/// `shift` held or nothing selected = add the enclosed clips; otherwise, when the loop encloses exactly the selected
/// clips, zoom to the selection's time.
pub fn decide(enclosed: &[i32], shift: bool, selected_count: i32, enclosed_selected: &[bool]) -> Result {
    let count = enclosed.len() as i32 + if shift { 1 } else { 0 };
    if shift || selected_count == 0 {
        return if count > 1 { Result::Select } else { Result::Nothing };
    }
    if enclosed.len() < 2 || enclosed.len() as i32 != selected_count {
        return Result::Nothing;
    }
    if enclosed_selected.iter().all(|&b| b) { Result::ZoomToSelection } else { Result::Nothing }
}

/// A circle of `n` trail points around (cx, cy), one every 20 ms (the test's helper).
pub fn circle(cx: f64, cy: f64, radius: f64, n: usize) -> Vec<Point> {
    (0..n)
        .map(|i| {
            let a = TAU * i as f64 / (n as f64 - 4.0);
            Point { x: cx + radius * a.cos(), y: cy + radius * a.sin() }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closes_a_loop_and_ignores_pauses() {
        let mut trail = Trail::default();
        let mut ms = 1000;
        let mut closed = Vec::new();
        for p in circle(200.0, 100.0, 80.0, 30) {
            ms += 20;
            let l = trail.moved(p, ms, false);
            if !l.is_empty() && closed.is_empty() {
                closed = l;
            }
        }
        assert!(closed.len() >= 10);
        assert!(inside_polygon(&closed, Point { x: 200.0, y: 100.0 }));
        assert!(!inside_polygon(&closed, Point { x: 400.0, y: 100.0 }));

        // the same circle with a pause of more than 200 ms half way never closes
        let mut paused = Trail::default();
        let mut closed = false;
        ms = 5000;
        for (i, p) in circle(200.0, 100.0, 80.0, 30).into_iter().enumerate() {
            ms += if i == 15 { 250 } else { 20 };
            closed = !paused.moved(p, ms, false).is_empty() || closed;
        }
        assert!(!closed);

        // a button down (a drag) never draws a trail
        let mut dragged = Trail::default();
        let mut closed = false;
        for p in circle(200.0, 100.0, 80.0, 30) {
            ms += 20;
            closed = !dragged.moved(p, ms, true).is_empty() || closed;
        }
        assert!(!closed && dragged.points().len() <= 1);
    }

    #[test]
    fn needs_the_clip_middle_inside() {
        let square = vec![Point { x: 0.0, y: 0.0 }, Point { x: 300.0, y: 0.0 }, Point { x: 300.0, y: 200.0 }, Point { x: 0.0, y: 200.0 }];
        let inner = inner_rect(Rect { left: 50.0, top: 50.0, right: 250.0, bottom: 90.0 });
        assert_eq!((inner.left, inner.right, inner.top, inner.bottom), (74.0, 226.0, 58.0, 82.0));
        assert!(rect_inside_polygon(&square, inner));
        assert!(rect_inside_polygon(&square, inner_rect(Rect { left: -10.0, top: 50.0, right: 190.0, bottom: 90.0 })));
        assert!(!rect_inside_polygon(&square, inner_rect(Rect { left: 200.0, top: 50.0, right: 400.0, bottom: 90.0 })));
        let notch = vec![
            Point { x: 0.0, y: 0.0 },
            Point { x: 300.0, y: 0.0 },
            Point { x: 300.0, y: 200.0 },
            Point { x: 160.0, y: 200.0 },
            Point { x: 160.0, y: 60.0 },
            Point { x: 140.0, y: 60.0 },
            Point { x: 140.0, y: 200.0 },
            Point { x: 0.0, y: 200.0 },
        ];
        assert!(!rect_inside_polygon(&notch, inner_rect(Rect { left: 50.0, top: 50.0, right: 250.0, bottom: 90.0 })));
    }

    #[test]
    fn selects_two_clips_or_zooms_to_the_selection() {
        assert_eq!(decide(&[3, 4], false, 0, &[false, false]), Result::Select);
        assert_eq!(decide(&[3], false, 0, &[false]), Result::Nothing);
        assert_eq!(decide(&[3], true, 2, &[false]), Result::Select);
        assert_eq!(decide(&[3, 4], false, 2, &[true, true]), Result::ZoomToSelection);
        assert_eq!(decide(&[3, 4], false, 3, &[true, true]), Result::Nothing);
        assert_eq!(decide(&[3, 4], false, 2, &[true, false]), Result::Nothing);
    }
}

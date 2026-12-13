//! Wave Traveller's editor: the curve's points, the mute strip, the key strip and the segment types.
//!
//! Port of the non-drawing logic of `src/ui/WaveTravellerEditor.cpp`, over the patch model of
//! [`crate::wave_traveller`]. JUCE widgets are host glue.

use crate::wave_traveller::{KEY_COUNT, Mute, Patch, Point, default_patch, new_point};

/// The segment types FL's table builder knows, with our names.
pub const SEGMENT_TYPES: [(i32, &str); 7] = [
    (1, "Linear"),
    (2, "Smooth (cosine)"),
    (3, "Bezier"),
    (4, "Sine"),
    (5, "Ease in"),
    (6, "Tension"),
    (8, "Silence (zero)"),
];

/// A key's name (FL's, C0 … B9).
pub fn key_name(key: i32) -> String {
    const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    format!("{}{}", NAMES[(key % 12) as usize], key / 12)
}

/// Whether a patch differs from the default one (the key strip's mark).
pub fn customised(p: &Patch) -> bool {
    let d = default_patch();
    fn same_points(a: &[Point], b: &[Point]) -> bool {
        a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.x == y.x && x.y == y.y && x.r#type == y.r#type)
    }
    !p.name.is_empty()
        || !same_points(&p.wave, &d.wave)
        || !same_points(&p.vol, &d.vol)
        || p.speed_beats != d.speed_beats
        || p.abs_speed != d.abs_speed
        || p.attack_ms != d.attack_ms
        || p.release_ms != d.release_ms
        || p.start != d.start
        || p.end != d.end
        || p.spline_type != d.spline_type
        || p.mutes.len() != d.mutes.len()
}

/// A rectangle (x, y, width, height) as the editor lays its parts out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn contains(&self, p: (f32, f32)) -> bool {
        p.0 >= self.x && p.0 < self.x + self.w && p.1 >= self.y && p.1 < self.y + self.h
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
}

/// The curve's area in a `width` × `height` view.
pub fn curve_area(width: f32, height: f32) -> Rect {
    Rect { x: 8.0, y: 8.0, w: (width - 16.0).max(0.0), h: (height - 22.0 - 16.0).max(0.0) }
}

/// The mute strip's area in a `width` × `height` view.
pub fn mute_area(width: f32, height: f32) -> Rect {
    Rect { x: 8.0, y: height - 20.0 + 2.0, w: (width - 16.0).max(0.0), h: 16.0 }
}

/// A curve value at screen coordinates.
pub fn to_screen(area: Rect, x: f32, y: f32) -> (f32, f32) {
    (area.x + area.w * x, area.bottom() - area.h * y)
}

/// The curve value of a screen point.
pub fn from_screen(area: Rect, s: (f32, f32)) -> (f32, f32) {
    (((s.0 - area.x) / area.w.max(1.0)).clamp(0.0, 1.0), (area.bottom() - s.1) / area.h.max(1.0))
}

/// The index of the point nearest a screen point (7 px reach), or none.
pub fn point_at(points: &[Point], screen: (f32, f32), area: Rect) -> i32 {
    let mut best = -1;
    let mut best_d = 7.0f32;
    for (i, p) in points.iter().enumerate() {
        let s = to_screen(area, p.x, p.y);
        let d = ((s.0 - screen.0).powi(2) + (s.1 - screen.1).powi(2)).sqrt();
        if d < best_d {
            best = i as i32;
            best_d = d;
        }
    }
    best
}

/// Where a dragged point goes: the ends stay at x 0 and 1, the others between their neighbours; y in 0 … 1.
pub fn drag_point(points: &[Point], index: i32, screen: (f32, f32), area: Rect) -> Option<Point> {
    if index < 0 || index as usize >= points.len() {
        return None;
    }
    let (mut x, y) = from_screen(area, screen);
    let i = index as usize;
    if i == 0 {
        x = 0.0;
    } else if i == points.len() - 1 {
        x = 1.0;
    } else {
        x = x.clamp(points[i - 1].x, points[i + 1].x);
    }
    let mut p = points[i];
    p.x = x;
    p.y = y.clamp(0.0, 1.0);
    Some(p)
}

/// A double click's effect on the curve.
#[derive(Clone, Debug, PartialEq)]
pub enum DoubleClick {
    Remove(usize),
    Insert(usize, Point),
    None,
}

/// Removes the point (only an inner one), or adds one where it splits a segment, with the segment's type.
pub fn double_click(points: &[Point], screen: (f32, f32), area: Rect) -> DoubleClick {
    if !area.contains(screen) {
        return DoubleClick::None;
    }
    let i = point_at(points, screen, area);
    if i > 0 && i < points.len() as i32 - 1 {
        return DoubleClick::Remove(i as usize);
    }
    let (x, y) = from_screen(area, screen);
    // the first point after x
    let at = points.iter().position(|q| q.x > x).unwrap_or(points.len());
    if at == 0 || at == points.len() {
        return DoubleClick::None;
    }
    let mut q = new_point(x, y.clamp(0.0, 1.0));
    q.r#type = points[at - 1].r#type; // the new point continues the segment it splits
    DoubleClick::Insert(at, q)
}

/// A click on the mute strip.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MuteClick {
    /// A right click near this switch removes it.
    Remove(usize),
    /// A left click adds this switch.
    Add(Mute),
    None,
}

/// The mute strip's click at x: right click removes the nearest switch (6 px), a left click switches the state there
/// from x on.
pub fn mute_click(mutes: &[Mute], x: f32, strip: Rect, right_click: bool) -> MuteClick {
    let at = ((x - strip.x) / strip.w.max(1.0)).clamp(0.0, 1.0);
    if right_click {
        let mut best = None;
        let mut best_d = 6.0f32;
        for (i, m) in mutes.iter().enumerate() {
            let d = (strip.x + strip.w * m.at - x).abs();
            if d < best_d {
                best = Some(i);
                best_d = d;
            }
        }
        return best.map_or(MuteClick::None, MuteClick::Remove);
    }
    // the state there, switched from here on
    let mut on = true;
    let mut from = -1.0f32;
    for m in mutes {
        if m.at <= at && m.at >= from {
            on = m.on;
            from = m.at;
        }
    }
    MuteClick::Add(Mute { on: !on, at })
}

/// The key under x in a `width` wide key strip.
pub fn key_at(x: f32, width: f32) -> i32 {
    ((x / width.max(1.0) * KEY_COUNT as f32) as i32).clamp(0, KEY_COUNT as i32 - 1)
}

/// The mutes sorted by position (the strip draws them in order).
pub fn sorted_mutes(mutes: &[Mute]) -> Vec<Mute> {
    let mut v = mutes.to_vec();
    v.sort_by(|a, b| a.at.partial_cmp(&b.at).unwrap_or(std::cmp::Ordering::Equal));
    v
}

/// The spans the strip shades (a switched-off stretch): from each off switch to the next, the last to the end.
pub fn muted_spans(mutes: &[Mute]) -> Vec<(f32, f32)> {
    let ms = sorted_mutes(mutes);
    let mut out = Vec::new();
    for (i, m) in ms.iter().enumerate() {
        if !m.on {
            let to = ms.get(i + 1).map_or(1.0, |n| n.at);
            out.push((m.at.clamp(0.0, 1.0), to.clamp(0.0, 1.0)));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area() -> Rect {
        curve_area(200.0, 100.0)
    }

    #[test]
    fn names_types_and_the_customised_mark() {
        assert_eq!(key_name(0), "C0");
        assert_eq!(key_name(60), "C5");
        assert_eq!(key_name(61), "C#5");
        assert_eq!(SEGMENT_TYPES[0], (1, "Linear"));
        assert!(!customised(&default_patch()));
        let mut p = default_patch();
        p.name = "Preset".into();
        assert!(customised(&p));
        let mut p = default_patch();
        p.wave[0].x = 0.1;
        assert!(customised(&p));
        let mut p = default_patch();
        p.mutes.push(Mute { on: false, at: 0.5 });
        assert!(customised(&p));
    }

    #[test]
    fn the_layout_areas() {
        let a = area();
        assert_eq!((a.x, a.y), (8.0, 8.0));
        assert_eq!(a.w, 184.0);
        assert_eq!(a.h, 100.0 - 22.0 - 16.0);
        let m = mute_area(200.0, 100.0);
        assert_eq!((m.x, m.y, m.w, m.h), (8.0, 82.0, 184.0, 16.0));
        // screen ↔ curve: y up
        let (sx, sy) = to_screen(a, 0.0, 0.0);
        assert_eq!((sx, sy), (a.x, a.bottom()));
        let (sx, sy) = to_screen(a, 1.0, 1.0);
        assert_eq!((sx, sy), (a.right(), a.y));
        let (x, y) = from_screen(a, (sx, sy));
        assert!((x - 1.0).abs() < 1e-6 && (y - 1.0).abs() < 1e-6);
    }

    #[test]
    fn point_hit_test_and_drag() {
        let points = vec![new_point(0.0, 0.0), new_point(0.5, 0.5), new_point(1.0, 1.0)];
        let a = area();
        let s = to_screen(a, 0.5, 0.5);
        assert_eq!(point_at(&points, s, a), 1);
        assert_eq!(point_at(&points, (a.right(), a.bottom()), a), -1); // 8 px away from the corner point: too far
        // the ends keep x; an inner point stays between its neighbours and y in 0…1
        let p = drag_point(&points, 0, (a.x + 50.0, a.y), a).unwrap();
        assert_eq!(p.x, 0.0);
        let p = drag_point(&points, 2, (a.x, a.bottom() - 1000.0), a).unwrap();
        assert_eq!((p.x, p.y), (1.0, 1.0));
        let p = drag_point(&points, 1, (a.right(), a.bottom()), a).unwrap();
        assert_eq!((p.x, p.y), (1.0, 0.0)); // x held at the next point
        let p = drag_point(&points, 1, (a.x, a.bottom()), a).unwrap();
        assert_eq!((p.x, p.y), (0.0, 0.0)); // x held at the previous point
        assert!(drag_point(&points, 7, (0.0, 0.0), a).is_none());
    }

    #[test]
    fn double_click_removes_an_inner_point_and_inserts_on_a_segment() {
        let points = vec![new_point(0.0, 0.0), new_point(0.5, 0.5), new_point(1.0, 1.0)];
        let a = area();
        assert_eq!(double_click(&points, to_screen(a, 0.5, 0.5), a), DoubleClick::Remove(1));
        // on the first segment: a point inserted before the second, of the first's type
        let mut p = points.clone();
        p[0].r#type = 4;
        match double_click(&p, to_screen(a, 0.25, 0.1), a) {
            DoubleClick::Insert(i, q) => {
                assert_eq!(i, 1);
                assert!((q.x - 0.25).abs() < 1e-6 && q.r#type == 4);
            }
            other => panic!("{other:?}"),
        }
        // outside the area, or beyond the ends: nothing
        assert_eq!(double_click(&points, (0.0, 0.0), a), DoubleClick::None);
        let flat = vec![new_point(0.5, 0.0), new_point(0.6, 1.0)];
        assert_eq!(double_click(&flat, to_screen(a, 0.0, 0.5), a), DoubleClick::None);
    }

    #[test]
    fn mute_clicks_and_spans() {
        let strip = mute_area(200.0, 100.0);
        let mutes = vec![Mute { on: true, at: 0.0 }];
        // a left click at 30 %: the state there (on) becomes off from there
        assert_eq!(mute_click(&mutes, strip.x + strip.w * 0.3, strip, false), MuteClick::Add(Mute { on: false, at: 0.3 }));
        // after an off switch, a click turns it back on
        let mutes = vec![Mute { on: true, at: 0.0 }, Mute { on: false, at: 0.5 }];
        match mute_click(&mutes, strip.x + strip.w * 0.7, strip, false) {
            MuteClick::Add(m) => assert!(m.on),
            other => panic!("{other:?}"),
        }
        // a right click near a switch removes it
        assert_eq!(mute_click(&mutes, strip.x + strip.w * 0.5 + 2.0, strip, true), MuteClick::Remove(1));
        assert_eq!(mute_click(&mutes, strip.x, strip, true), MuteClick::Remove(0));
        assert_eq!(mute_click(&mutes, strip.x + strip.w - 1.0, strip, true), MuteClick::None);
        // the shaded spans run from an off switch to the next
        assert_eq!(muted_spans(&mutes), vec![(0.5, 1.0)]);
    }

    #[test]
    fn the_key_strip() {
        assert_eq!(key_at(0.0, 600.0), 0);
        assert_eq!(key_at(300.0, 600.0), 60);
        assert_eq!(key_at(599.0, 600.0), 119);
        assert_eq!(key_at(1000.0, 600.0), 119);
        assert_eq!(key_at(-5.0, 600.0), 0);
    }
}

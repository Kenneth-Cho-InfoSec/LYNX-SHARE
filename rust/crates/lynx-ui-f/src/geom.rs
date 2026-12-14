//! Rectangle arithmetic for the mixer models: JUCE's `Rectangle<int>` rules on `lynx-platform`'s [`Rect`].

use lynx_platform::window_places::Rect;

pub fn right(r: Rect) -> i32 {
    r.x + r.w
}

pub fn bottom(r: Rect) -> i32 {
    r.y + r.h
}

pub fn centre(r: Rect) -> (i32, i32) {
    (r.x + r.w / 2, r.y + r.h / 2)
}

/// JUCE's `contains`: an empty rectangle holds nothing, the right and bottom edges are outside.
pub fn contains(r: Rect, x: i32, y: i32) -> bool {
    !r.is_empty() && x >= r.x && x < right(r) && y >= r.y && y < bottom(r)
}

pub fn trimmed_left(r: Rect, n: i32) -> Rect {
    Rect::new(r.x + n, r.y, r.w - n, r.h)
}

pub fn trimmed_right(r: Rect, n: i32) -> Rect {
    Rect::new(r.x, r.y, r.w - n, r.h)
}

pub fn remove_from_right(r: Rect, n: i32) -> Rect {
    Rect::new(r.x + r.w - n, r.y, n, r.h)
}

pub fn remove_from_left(r: Rect, n: i32) -> Rect {
    Rect::new(r.x, r.y, n, r.h)
}

pub fn expanded(r: Rect, dx: i32, dy: i32) -> Rect {
    Rect::new(r.x - dx, r.y - dy, r.w + 2 * dx, r.h + 2 * dy)
}

/// JUCE's `reduced`: inset by `dx` on each side horizontally and `dy` vertically.
pub fn reduced(r: Rect, dx: i32, dy: i32) -> Rect {
    expanded(r, -dx, -dy)
}

pub fn with_width(r: Rect, w: i32) -> Rect {
    Rect::new(r.x, r.y, w, r.h)
}

pub fn with_x(r: Rect, x: i32) -> Rect {
    Rect::new(x, r.y, r.w, r.h)
}

pub fn with_y(r: Rect, y: i32) -> Rect {
    Rect::new(r.x, y, r.w, r.h)
}

pub fn translated(r: Rect, dx: i32, dy: i32) -> Rect {
    Rect::new(r.x + dx, r.y + dy, r.w, r.h)
}

/// JUCE's `getUnion`: the smallest rectangle holding both (an empty one is ignored).
pub fn union(a: Rect, b: Rect) -> Rect {
    if a.is_empty() {
        return b;
    }
    if b.is_empty() {
        return a;
    }
    let x = a.x.min(b.x);
    let y = a.y.min(b.y);
    Rect::new(x, y, right(a).max(right(b)) - x, bottom(a).max(bottom(b)) - y)
}

/// JUCE's `getIntersection`: the overlap, empty (never negative) when they miss.
pub fn intersection(a: Rect, b: Rect) -> Rect {
    let nx = a.x.max(b.x);
    let ny = a.y.max(b.y);
    let nw = right(a).min(right(b)) - nx;
    let nh = bottom(a).min(bottom(b)) - ny;
    Rect::new(nx, ny, nw.max(0), nh.max(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rectangles_as_juce() {
        let r = Rect::new(10, 20, 30, 40);
        assert_eq!(right(r), 40);
        assert_eq!(bottom(r), 60);
        assert_eq!(centre(r), (25, 40));
        assert!(contains(r, 10, 20) && contains(r, 39, 59));
        assert!(!contains(r, 40, 30) && !contains(r, 30, 60)); // the edges are outside
        let empty = Rect::new(5, 5, 0, 10);
        assert!(!contains(empty, 5, 5));
        assert_eq!(trimmed_left(r, 4), Rect::new(14, 20, 26, 40));
        assert_eq!(trimmed_right(r, 4), Rect::new(10, 20, 26, 40));
        assert_eq!(remove_from_right(r, 4), Rect::new(36, 20, 4, 40));
        assert_eq!(remove_from_left(r, 4), Rect::new(10, 20, 4, 40));
        assert_eq!(expanded(r, 1, 2), Rect::new(9, 18, 32, 44));
        assert_eq!(reduced(r, 2, 4), Rect::new(12, 24, 26, 32));
        assert_eq!(with_width(r, 5), Rect::new(10, 20, 5, 40));
        assert_eq!(with_x(r, 1), Rect::new(1, 20, 30, 40));
        assert_eq!(with_y(r, 1), Rect::new(10, 1, 30, 40));
        assert_eq!(translated(r, 2, 3), Rect::new(12, 23, 30, 40));
        assert_eq!(union(r, Rect::new(0, 0, 20, 30)), Rect::new(0, 0, 40, 60));
        assert_eq!(union(r, Rect::new(0, 0, 0, 0)), r); // an empty rectangle is ignored
        assert_eq!(union(Rect::new(0, 0, 0, 0), r), r);
        assert_eq!(intersection(r, Rect::new(0, 0, 20, 30)), Rect::new(10, 20, 10, 10));
        let miss = intersection(r, Rect::new(0, 0, 5, 5));
        assert_eq!(miss, Rect::new(10, 20, 0, 0));
        assert!(miss.is_empty());
    }
}

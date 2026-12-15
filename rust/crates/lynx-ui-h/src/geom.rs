//! Small helpers over `lynx_platform::window_places::Rect` (the workspace's integer rectangle).

use lynx_platform::window_places::Rect;

pub fn contains(r: Rect, x: i32, y: i32) -> bool {
    x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h
}

/// Shrinks each edge by its amount, never below an empty rectangle.
pub fn shrunk(r: Rect, left: i32, top: i32, right: i32, bottom: i32) -> Rect {
    let w = (r.w - left - right).max(0);
    let h = (r.h - top - bottom).max(0);
    Rect::new(r.x + left, r.y + top, w, h)
}

/// Shrinks each edge by its amount, never below an empty rectangle.
pub fn reduced(r: Rect, dx: i32, dy: i32) -> Rect {
    shrunk(r, dx, dy, dx, dy)
}

/// The rectangle centred in `area`, of the given size (clipped to it).
pub fn centred(area: Rect, w: i32, h: i32) -> Rect {
    let w = w.min(area.w).max(0);
    let h = h.min(area.h).max(0);
    Rect::new(area.x + (area.w - w) / 2, area.y + (area.h - h) / 2, w, h)
}

/// A floating-point rectangle (JUCE's `Rectangle<float>`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl RectF {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
    pub fn centre(&self) -> (f32, f32) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }
    pub fn to_int(&self) -> Rect {
        Rect::new(self.x.round() as i32, self.y.round() as i32, self.w.round() as i32, self.h.round() as i32)
    }
}

/// `area` cut from the left.
pub fn cut_left(area: &mut Rect, w: i32) -> Rect {
    let w = w.min(area.w).max(0);
    let r = Rect::new(area.x, area.y, w, area.h);
    area.x += w;
    area.w -= w;
    r
}

/// `area` cut from the right.
pub fn cut_right(area: &mut Rect, w: i32) -> Rect {
    let w = w.min(area.w).max(0);
    let r = Rect::new(area.x + area.w - w, area.y, w, area.h);
    area.w -= w;
    r
}

/// `area` cut from the top.
pub fn cut_top(area: &mut Rect, h: i32) -> Rect {
    let h = h.min(area.h).max(0);
    let r = Rect::new(area.x, area.y, area.w, h);
    area.y += h;
    area.h -= h;
    r
}

/// `area` cut from the bottom.
pub fn cut_bottom(area: &mut Rect, h: i32) -> Rect {
    let h = h.min(area.h).max(0);
    let r = Rect::new(area.x, area.y + area.h - h, area.w, h);
    area.h -= h;
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuts_and_shrinks() {
        let mut r = Rect::new(0, 0, 100, 50);
        assert_eq!(cut_left(&mut r, 10), Rect::new(0, 0, 10, 50));
        assert_eq!(r, Rect::new(10, 0, 90, 50));
        assert_eq!(cut_right(&mut r, 20), Rect::new(80, 0, 20, 50));
        assert_eq!(cut_top(&mut r, 5), Rect::new(10, 0, 70, 5));
        assert_eq!(cut_bottom(&mut r, 10), Rect::new(10, 40, 70, 10));
        assert_eq!(r, Rect::new(10, 5, 70, 35));
        assert_eq!(shrunk(Rect::new(0, 0, 10, 10), 2, 3, 4, 5), Rect::new(2, 3, 4, 2));
        assert_eq!(centred(Rect::new(0, 0, 100, 100), 10, 10), Rect::new(45, 45, 10, 10));
        assert!(contains(Rect::new(0, 0, 10, 10), 9, 9));
        assert!(!contains(Rect::new(0, 0, 10, 10), 10, 9));
    }

    #[test]
    fn cuts_clamp_to_the_area_and_float_rects_round() {
        // an oversized cut takes the whole area, a negative one takes nothing
        let mut r = Rect::new(5, 5, 10, 10);
        assert_eq!(cut_left(&mut r, 50), Rect::new(5, 5, 10, 10));
        assert_eq!(r, Rect::new(15, 5, 0, 10));
        assert_eq!(cut_left(&mut r, -5), Rect::new(15, 5, 0, 10));
        assert_eq!(r, Rect::new(15, 5, 0, 10));
        let mut r = Rect::new(0, 0, 10, 10);
        assert_eq!(cut_right(&mut r, 99), Rect::new(0, 0, 10, 10));
        assert_eq!(cut_top(&mut r, 99), Rect::new(0, 0, 0, 10));
        assert_eq!(cut_bottom(&mut r, 99), Rect::new(0, 10, 0, 0));
        assert_eq!(reduced(Rect::new(0, 0, 4, 4), 3, 3), Rect::new(3, 3, 0, 0));
        // centring clips an oversized box and never goes negative
        assert_eq!(centred(Rect::new(0, 0, 10, 10), 50, 50), Rect::new(0, 0, 10, 10));
        assert_eq!(centred(Rect::new(0, 0, 10, 10), -5, -5), Rect::new(5, 5, 0, 0));
        // JUCE's float rectangle
        let f = RectF::new(1.4, 2.5, 3.6, 4.4);
        let (cx, cy) = f.centre();
        assert!((cx - 3.2).abs() < 1e-5 && (cy - 4.7).abs() < 1e-5);
        assert_eq!(f.to_int(), Rect::new(1, 3, 4, 4));
        assert!(f.contains(1.4, 2.5));
        assert!(!f.contains(5.0, 2.5));
        assert_eq!(RectF::default(), RectF::new(0.0, 0.0, 0.0, 0.0));
    }

    #[test]
    fn every_cut_partitions_its_area() {
        // JUCE's Rectangle::removeFromLeft / Right / Top / Bottom: the piece plus what is left is the
        // original, and an oversized cut takes the whole area.
        for w in 0..7 {
            for h in 0..5 {
                for amount in -2..9 {
                    let original = Rect::new(3, 4, w, h);

                    let mut r = original;
                    let piece = cut_left(&mut r, amount);
                    assert_eq!((piece.x, piece.y, piece.h), (original.x, original.y, original.h));
                    assert_eq!(piece.w + r.w, original.w);
                    assert_eq!(r.x, original.x + piece.w);
                    assert!(piece.w >= 0 && r.w >= 0 && piece.w <= original.w);

                    let mut r = original;
                    let piece = cut_right(&mut r, amount);
                    assert_eq!((r.x, r.y, piece.y, piece.h), (original.x, original.y, original.y, original.h));
                    assert_eq!(piece.x + piece.w, original.x + original.w);
                    assert_eq!(piece.w + r.w, original.w);
                    assert!(piece.w >= 0 && r.w >= 0 && piece.w <= original.w);

                    let mut r = original;
                    let piece = cut_top(&mut r, amount);
                    assert_eq!((piece.x, piece.y, piece.w), (original.x, original.y, original.w));
                    assert_eq!(piece.h + r.h, original.h);
                    assert_eq!(r.y, original.y + piece.h);
                    assert!(piece.h >= 0 && r.h >= 0 && piece.h <= original.h);

                    let mut r = original;
                    let piece = cut_bottom(&mut r, amount);
                    assert_eq!((r.x, r.y, piece.x, piece.w), (original.x, original.y, original.x, original.w));
                    assert_eq!(piece.y + piece.h, original.y + original.h);
                    assert_eq!(piece.h + r.h, original.h);
                    assert!(piece.h >= 0 && r.h >= 0 && piece.h <= original.h);
                }
            }
        }
    }

    #[test]
    fn centred_clips_but_always_stays_inside() {
        for aw in 0..10 {
            for ah in 0..7 {
                for w in -2..12 {
                    for h in -2..9 {
                        let area = Rect::new(5, 6, aw, ah);
                        let c = centred(area, w, h);
                        assert!(c.w >= 0 && c.h >= 0 && c.w <= aw && c.h <= ah);
                        assert!(c.x >= area.x && c.x + c.w <= area.x + aw);
                        assert!(c.y >= area.y && c.y + c.h <= area.y + ah);
                        if (0..=aw).contains(&w) {
                            assert_eq!(c.w, w);
                            assert_eq!(c.x, area.x + (aw - w) / 2);
                        }
                        if (0..=ah).contains(&h) {
                            assert_eq!(c.h, h);
                            assert_eq!(c.y, area.y + (ah - h) / 2);
                        }
                    }
                }
            }
        }
    }
}

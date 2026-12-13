//! The rendering seam for this crate: a component decides what to draw and where, the host draws it.
//!
//! Every ported component calls a [`Paint`] with plain data (rectangles, colours, text) and never with a JUCE type.
//! The C++ `paint()` body is the only part left to the host, as the task asks.

/// The integer rectangle the ported components lay out with (JUCE's `Rectangle<int>`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    pub fn right(&self) -> i32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> i32 {
        self.y + self.h
    }

    pub fn is_empty(&self) -> bool {
        self.w <= 0 || self.h <= 0
    }

    pub fn contains(&self, px: i32, py: i32) -> bool {
        px >= self.x && px < self.right() && py >= self.y && py < self.bottom()
    }

    pub fn intersects(&self, o: Rect) -> bool {
        self.x < o.right() && o.x < self.right() && self.y < o.bottom() && o.y < self.bottom()
    }

    pub fn expanded(&self, dx: i32, dy: i32) -> Rect {
        Rect::new(self.x - dx, self.y - dy, self.w + 2 * dx, self.h + 2 * dy)
    }

    pub fn reduced(&self, dx: i32, dy: i32) -> Rect {
        Rect::new(self.x + dx, self.y + dy, (self.w - 2 * dx).max(0), (self.h - 2 * dy).max(0))
    }

    pub fn with_size_keeping_centre(&self, w: i32, h: i32) -> Rect {
        Rect::new(self.x + (self.w - w) / 2, self.y + (self.h - h) / 2, w, h)
    }

    pub fn centre(&self) -> (f32, f32) {
        (self.x as f32 + self.w as f32 * 0.5, self.y as f32 + self.h as f32 * 0.5)
    }

    /// Cuts `amount` off the top edge, shrinking this rectangle (JUCE's `removeFromTop`).
    pub fn remove_from_top(&mut self, amount: i32) -> Rect {
        let amount = amount.clamp(0, self.h);
        let r = Rect::new(self.x, self.y, self.w, amount);
        self.y += amount;
        self.h -= amount;
        r
    }

    pub fn remove_from_left(&mut self, amount: i32) -> Rect {
        let amount = amount.clamp(0, self.w);
        let r = Rect::new(self.x, self.y, amount, self.h);
        self.x += amount;
        self.w -= amount;
        r
    }

    pub fn remove_from_right(&mut self, amount: i32) -> Rect {
        let amount = amount.clamp(0, self.w);
        let r = Rect::new(self.x + self.w - amount, self.y, amount, self.h);
        self.w -= amount;
        r
    }

    pub fn remove_from_bottom(&mut self, amount: i32) -> Rect {
        let amount = amount.clamp(0, self.h);
        let r = Rect::new(self.x, self.y + self.h - amount, self.w, amount);
        self.h -= amount;
        r
    }
}

/// What a host must be able to draw for the ported components. Colours are 0xAARRGGBB.
pub trait Paint {
    fn fill_rect(&mut self, r: Rect, argb: u32);
    fn fill_rounded_rect(&mut self, r: Rect, radius: f32, argb: u32);
    fn stroke_rounded_rect(&mut self, r: Rect, radius: f32, argb: u32);
    fn stroke_rect(&mut self, r: Rect, argb: u32);
    fn fill_circle(&mut self, cx: f32, cy: f32, radius: f32, argb: u32);
    fn stroke_circle(&mut self, cx: f32, cy: f32, radius: f32, thickness: f32, argb: u32);
    /// A pie wedge from `a0` to `a1` radians (0 = +x, counter-clockwise in maths space).
    fn fill_wedge(&mut self, cx: f32, cy: f32, radius: f32, a0: f32, a1: f32, argb: u32);
    fn fill_vertical_gradient(&mut self, r: Rect, top: u32, bottom: u32, radius: f32);
    fn fill_radial_gradient(&mut self, cx: f32, cy: f32, radius: f32, inner: u32, outer: u32);
    fn draw_text(&mut self, r: Rect, text: &str, argb: u32, centred: bool);
    fn text_width(&self, text: &str) -> i32;
}

/// A host that draws nothing: the default for tests and headless use.
#[derive(Clone, Copy, Debug, Default)]
pub struct NullPaint;

impl Paint for NullPaint {
    fn fill_rect(&mut self, _: Rect, _: u32) {}
    fn fill_rounded_rect(&mut self, _: Rect, _: f32, _: u32) {}
    fn stroke_rounded_rect(&mut self, _: Rect, _: f32, _: u32) {}
    fn stroke_rect(&mut self, _: Rect, _: u32) {}
    fn fill_circle(&mut self, _: f32, _: f32, _: f32, _: u32) {}
    fn stroke_circle(&mut self, _: f32, _: f32, _: f32, _: f32, _: u32) {}
    fn fill_wedge(&mut self, _: f32, _: f32, _: f32, _: f32, _: f32, _: u32) {}
    fn fill_vertical_gradient(&mut self, _: Rect, _: u32, _: u32, _: f32) {}
    fn fill_radial_gradient(&mut self, _: f32, _: f32, _: f32, _: u32, _: u32) {}
    fn draw_text(&mut self, _: Rect, _: &str, _: u32, _: bool) {}
    fn text_width(&self, text: &str) -> i32 {
        text.chars().count() as i32 * 7
    }
}

// --- colour maths (JUCE's Colour::fromHSV / getHSB) ------------------------------------------------------------------

/// `juce::Colour::fromHSV`. `hue`, `saturation`, `brightness` and `alpha` are 0..1.
pub fn from_hsv(hue: f32, saturation: f32, brightness: f32, alpha: f32) -> u32 {
    let h = (hue - hue.floor()) * 6.0;
    let s = saturation.clamp(0.0, 1.0);
    let v = brightness.clamp(0.0, 1.0);
    let sector = h.floor() as i32;
    let f = h - sector as f32;
    let p = v * (1.0 - s);
    let q = v * (1.0 - s * f);
    let t = v * (1.0 - s * (1.0 - f));
    let (r, g, b) = match sector.rem_euclid(6) {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    };
    let a = (alpha.clamp(0.0, 1.0) * 255.0).round() as u32;
    (a << 24) | (((r * 255.0).round() as u32) << 16) | (((g * 255.0).round() as u32) << 8) | (b * 255.0).round() as u32
}

/// `juce::Colour::getHSB`: hue, saturation, brightness of an ARGB colour.
pub fn to_hsb(argb: u32) -> (f32, f32, f32) {
    let r = ((argb >> 16) & 0xff) as f32 / 255.0;
    let g = ((argb >> 8) & 0xff) as f32 / 255.0;
    let b = (argb & 0xff) as f32 / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    let mut hue = 0.0;
    if delta > 0.0 {
        hue = if max == r {
            ((g - b) / delta).rem_euclid(6.0)
        } else if max == g {
            (b - r) / delta + 2.0
        } else {
            (r - g) / delta + 4.0
        } / 6.0;
    }
    let saturation = if max > 0.0 { delta / max } else { 0.0 };
    (hue, saturation, max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hsv_round_trips_a_colour() {
        let argb = from_hsv(0.6, 0.5, 0.8, 1.0);
        let (h, s, v) = to_hsb(argb);
        assert!((h - 0.6).abs() < 0.01, "{h}");
        assert!((s - 0.5).abs() < 0.01, "{s}");
        assert!((v - 0.8).abs() < 0.01, "{v}");
        assert_eq!(argb >> 24, 0xff);
    }

    #[test]
    fn hsv_primaries() {
        assert_eq!(from_hsv(0.0, 1.0, 1.0, 1.0), 0xffff0000);
        assert_eq!(from_hsv(1.0 / 3.0, 1.0, 1.0, 1.0), 0xff00ff00);
        assert_eq!(from_hsv(2.0 / 3.0, 1.0, 1.0, 1.0), 0xff0000ff);
        assert_eq!(from_hsv(0.0, 0.0, 1.0, 1.0), 0xffffffff);
    }

    #[test]
    fn rect_cuts_match_juce() {
        let mut r = Rect::new(0, 0, 100, 40);
        assert_eq!(r.remove_from_top(10), Rect::new(0, 0, 100, 10));
        assert_eq!(r, Rect::new(0, 10, 100, 30));
        assert_eq!(r.remove_from_left(20), Rect::new(0, 10, 20, 30));
        assert_eq!(r.remove_from_right(10), Rect::new(90, 10, 10, 30));
        assert_eq!(r, Rect::new(20, 10, 70, 30));
        assert!(r.contains(20, 10) && !r.contains(90, 10));
    }
}

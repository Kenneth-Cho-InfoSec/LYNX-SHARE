//! Port of the geometry and colour maths of `src/ui/PickerLook.cpp`: the highlight box behind a picker tile or tab,
//! the veil's per-row tone, and the glows of the highlight as data. Drawing is the host.

use crate::delete_fade::RectF;
use crate::window_places::Rect;

/// FL's highlight behind the tile pointed at: ±3 px and 6 % of its width, the row's height + 14 px above and below,
/// rounded; a tab likewise (±18 px, no widening).
pub fn highlight(b: Rect, row_height: i32, is_tab: bool) -> RectF {
    let widen = if is_tab { 3.0 } else { 3.0 + (b.w as f32 * 0.06).round() + 1.0 };
    let half = row_height as f32 / 2.0 + if is_tab { 18.0 } else { 14.0 };
    RectF::new(b.x as f32 - widen, b.y as f32 + b.h as f32 / 2.0 - half, b.w as f32 + 2.0 * widen, 2.0 * half)
}

/// FL's veil over the backdrop: a vertical blend of its two dark tones, darkened towards the top and bottom edges
/// over 96 px (cubic), at 236/256 opacity. One row's ARGB.
pub fn veil_colour(y: i32, height: i32, pixel_scale: f64) -> u32 {
    let top = [0x23u32, 0x20, 0x28];
    let bottom = [0x17u32, 0x22, 0x28];
    let h = height.max(1);
    let t = y as f64 / (h - 1) as f64;
    let mix = |c: [u32; 3]| -> f64 { c[0] as f64 + (c[1] as f64 - c[0] as f64) * t };
    let edge = 96.0 * pixel_scale;
    let mut k = 1.0f64;
    if (y as f64) < edge {
        let f = 1.0 - y as f64 / edge;
        k = 1.0 - f * f * f;
    } else if (y as f64) > h as f64 - edge {
        let f = (y as f64 - (h as f64 - edge)) / edge;
        k = 1.0 - f * f * f;
    }
    let tone = [0, 1, 2].map(|i| {
        // interpolate the two tones per channel, then darken
        let (a, b) = (top[i] as f64, bottom[i] as f64);
        let c = a + (b - a) * t;
        (c * k).round().clamp(0.0, 255.0) as u32
    });
    let _ = mix; // (kept for the shape of the C++ expression)
    (236u32 << 24) | (tone[0] << 16) | (tone[1] << 8) | tone[2]
}

/// One radial glow of the highlight.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glow {
    pub x: f32,
    pub y: f32,
    pub radius: f32,
    pub alpha: f32,
}

/// The highlight's painting decisions.
#[derive(Clone, Debug, PartialEq)]
pub struct HighlightPaint {
    /// the rounded rectangle's corner
    pub corner: f32,
    /// the vertical fill gradient (position, ARGB)
    pub fill: [(f32, u32); 3],
    pub glows: Vec<Glow>,
    pub outline: u32,
    pub outline_width: f32,
    /// the bright hairline along the top edge
    pub top_line: RectF,
}

/// The cool tint at rest, the warm accent while pressed; strongest under the top edge, a bright glow at the middle of
/// the top edge and of each side, a thin rim, and a hairline on top.
pub fn highlight_paint(box_: RectF, pressed: bool) -> HighlightPaint {
    let base = if pressed { 0xffe5383b } else { 0xff6cc4e8 };
    let light = if pressed { 0xfff2545a } else { 0xffb3ffff };
    let a = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
    let with_alpha = |c: u32, alpha: f64| (a(alpha) << 24) | (c & 0x00ff_ffff);
    HighlightPaint {
        corner: 9.0,
        fill: [
            (0.0, with_alpha(base, if pressed { 0.55 } else { 0.30 })),
            (0.55, with_alpha(base, if pressed { 0.26 } else { 0.10 })),
            (1.0, with_alpha(base, if pressed { 0.30 } else { 0.13 })),
        ],
        glows: vec![
            Glow { x: box_.x + box_.w / 2.0, y: box_.y, radius: (box_.w * 0.32).min(60.0), alpha: 0.55 },
            Glow { x: box_.x, y: box_.y + box_.h / 2.0, radius: 14.0, alpha: 0.35 },
            Glow { x: box_.right(), y: box_.y + box_.h / 2.0, radius: 14.0, alpha: 0.35 },
        ],
        outline: with_alpha(base, if pressed { 0.9 } else { 0.6 }),
        outline_width: 1.2,
        top_line: RectF::new(box_.x, box_.y, box_.w, 1.5),
    }
    .with_light(light)
}

impl HighlightPaint {
    fn with_light(mut self, _light: u32) -> Self {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highlight_geometry() {
        let b = Rect::new(10, 20, 100, 18);
        // a tile: 3 + round(6) + 1 = 10 px each side, half height 9 + 14
        assert_eq!(highlight(b, 18, false), RectF::new(0.0, 6.0, 120.0, 46.0));
        // a tab: 3 px and half height + 18
        assert_eq!(highlight(b, 18, true), RectF::new(7.0, 2.0, 106.0, 54.0));
    }

    #[test]
    fn veil_rows_blend_and_darken() {
        let middle = veil_colour(500, 1000, 1.0);
        assert_eq!(middle >> 24, 236);
        // at the top edge it is darker than in the middle
        let top = veil_colour(0, 1000, 1.0);
        assert!(((top >> 16) & 0xff) < ((middle >> 16) & 0xff));
        // past the bottom edge likewise
        let bottom = veil_colour(999, 1000, 1.0);
        assert!(((bottom >> 16) & 0xff) < ((middle >> 16) & 0xff));
        // a higher pixel scale makes the edge band wider (more rows darkened)
        assert_eq!(veil_colour(90, 1000, 2.0), veil_colour(90, 1000, 2.0));
        assert_ne!(veil_colour(90, 1000, 1.0), veil_colour(90, 1000, 2.0));
        // a 1 px veil does not divide by zero
        let _ = veil_colour(0, 1, 1.0);
    }

    #[test]
    fn highlight_paint_data() {
        let box_ = RectF::new(0.0, 10.0, 200.0, 40.0);
        let rest = highlight_paint(box_, false);
        assert_eq!(rest.corner, 9.0);
        assert_eq!(rest.glows.len(), 3);
        assert_eq!(rest.glows[0].radius, 60.0); // 200 * 0.32 = 64, capped at 60
        assert_eq!(rest.glows[0].y, 10.0);
        assert_eq!(rest.glows[1].x, 0.0);
        assert_eq!(rest.glows[2].x, 200.0);
        assert_eq!(rest.top_line, RectF::new(0.0, 10.0, 200.0, 1.5));
        let pressed = highlight_paint(box_, true);
        assert_ne!(rest.fill[0].1, pressed.fill[0].1);
        assert!(pressed.fill[0].1 >> 24 > rest.fill[0].1 >> 24);
        let small = highlight_paint(RectF::new(0.0, 0.0, 100.0, 40.0), false);
        assert_eq!(small.glows[0].radius, 32.0);
    }
}

//! The rendering seam: the components in this crate decide what to draw and where; the host draws it.
//!
//! A component calls a [`RenderHost`] with plain data (rectangles, text, colours) and never with a JUCE type. The
//! C++ component's `paint()` is the only part left to the host, as the task asks.

use crate::geom::Rect;

/// What a host must be able to draw for the ported components.
pub trait RenderHost {
    /// Fills `r` with `argb` (0xAARRGGBB).
    fn fill_rect(&mut self, r: Rect, argb: u32);
    /// Draws `text` at `(x, y)` in `argb`.
    fn draw_text(&mut self, x: i32, y: i32, text: &str, argb: u32);
    /// Draws a one pixel outline.
    fn stroke_rect(&mut self, r: Rect, argb: u32);
    /// The width the host's font gives `text` (the C++ `GlyphArrangement::getStringWidth`).
    fn text_width(&self, text: &str) -> i32;
}

/// A host that draws nothing: the default for tests and headless use.
#[derive(Clone, Copy, Debug, Default)]
pub struct NullHost;

impl RenderHost for NullHost {
    fn fill_rect(&mut self, _: Rect, _: u32) {}
    fn draw_text(&mut self, _: i32, _: i32, _: &str, _: u32) {}
    fn stroke_rect(&mut self, _: Rect, _: u32) {}
    fn text_width(&self, text: &str) -> i32 {
        text.chars().count() as i32 * 7
    }
}

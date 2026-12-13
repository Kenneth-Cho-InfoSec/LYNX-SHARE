//! The rendering seam: every component in this crate decides what to draw and where; the host draws it.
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

/// One drawing command: the paint decisions as data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Draw {
    FillRect(Rect, u32),
    StrokeRect(Rect, u32),
    Text { x: i32, y: i32, text: String, argb: u32 },
}

/// A host that records what a component would draw, so the drawing itself is a list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DisplayList {
    pub commands: Vec<Draw>,
    /// The font's width, as the host measures it (7 px a character by default).
    pub char_width: i32,
}

impl DisplayList {
    pub fn new(char_width: i32) -> Self {
        Self { commands: Vec::new(), char_width }
    }
}

impl RenderHost for DisplayList {
    fn fill_rect(&mut self, r: Rect, argb: u32) {
        self.commands.push(Draw::FillRect(r, argb));
    }
    fn draw_text(&mut self, x: i32, y: i32, text: &str, argb: u32) {
        self.commands.push(Draw::Text { x, y, text: text.to_string(), argb });
    }
    fn stroke_rect(&mut self, r: Rect, argb: u32) {
        self.commands.push(Draw::StrokeRect(r, argb));
    }
    fn text_width(&self, text: &str) -> i32 {
        text.chars().count() as i32 * self.char_width
    }
}

/// A window as data: what the host creates (the JUCE window / alert itself stays the host).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowSpec {
    pub title: String,
    pub width: i32,
    pub height: i32,
    pub resizable: bool,
    pub modal: bool,
}

impl WindowSpec {
    pub fn tool_window(title: impl Into<String>, width: i32, height: i32) -> Self {
        Self { title: title.into(), width, height, resizable: true, modal: false }
    }

    pub fn alert(title: impl Into<String>, width: i32, height: i32) -> Self {
        Self { title: title.into(), width, height, resizable: false, modal: true }
    }
}

/// Runs a recorded display list on a host (the JUCE `paint()` execution).
pub fn execute_paint(commands: &[Draw], host: &mut dyn RenderHost) {
    for c in commands {
        match c {
            Draw::FillRect(r, argb) => host.fill_rect(*r, *argb),
            Draw::StrokeRect(r, argb) => host.stroke_rect(*r, *argb),
            Draw::Text { x, y, text, argb } => host.draw_text(*x, *y, text, *argb),
        }
    }
}

/// The window / message seam: the host creates the JUCE window or alert (the port only hands it data).
pub trait WindowHost {
    fn open_window(&mut self, spec: WindowSpec);
    fn show_message(&mut self, title: &str, body: &str);
}

/// A fake host for tests: records every window, message and paint command instead of drawing them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FakeHost {
    pub windows: Vec<WindowSpec>,
    pub messages: Vec<(String, String)>,
    pub painted: DisplayList,
}

impl FakeHost {
    pub fn new(char_width: i32) -> Self {
        Self { painted: DisplayList::new(char_width), ..Default::default() }
    }
}

impl RenderHost for FakeHost {
    fn fill_rect(&mut self, r: Rect, argb: u32) {
        self.painted.fill_rect(r, argb);
    }
    fn draw_text(&mut self, x: i32, y: i32, text: &str, argb: u32) {
        self.painted.draw_text(x, y, text, argb);
    }
    fn stroke_rect(&mut self, r: Rect, argb: u32) {
        self.painted.stroke_rect(r, argb);
    }
    fn text_width(&self, text: &str) -> i32 {
        self.painted.text_width(text)
    }
}

impl WindowHost for FakeHost {
    fn open_window(&mut self, spec: WindowSpec) {
        self.windows.push(spec);
    }
    fn show_message(&mut self, title: &str, body: &str) {
        self.messages.push((title.into(), body.into()));
    }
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

impl WindowHost for NullHost {
    fn open_window(&mut self, _: WindowSpec) {}
    fn show_message(&mut self, _: &str, _: &str) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paint_execution_replays_the_display_list_on_the_host() {
        let mut src = DisplayList::new(7);
        src.fill_rect(Rect::new(0, 0, 10, 5), 0xff000000);
        src.stroke_rect(Rect::new(1, 1, 3, 3), 0xffffffff);
        src.draw_text(2, 3, "Kick", 0xff00ff00);
        let mut fake = FakeHost::new(7);
        execute_paint(&src.commands, &mut fake);
        assert_eq!(fake.painted.commands, src.commands);
        assert_eq!(fake.text_width("Kick"), 28);
    }

    #[test]
    fn windows_and_messages_are_recorded_by_the_fake_host() {
        let mut fake = FakeHost::default();
        fake.open_window(WindowSpec::tool_window("Euclidean fill: Kick", 380, 345));
        fake.show_message("Can't freeze Kick", "There is no such channel.");
        assert_eq!(fake.windows.len(), 1);
        assert_eq!(fake.windows[0].title, "Euclidean fill: Kick");
        assert_eq!(fake.messages, vec![("Can't freeze Kick".into(), "There is no such channel.".into())]);
        let mut null = NullHost;
        null.open_window(WindowSpec::alert("x", 1, 1));
        null.show_message("x", "y");
    }
}

//! What a host must draw for the ported channel windows. Every decision (ranges, texts, layout,
//! enabled states, what a click does) lives in the modules of this crate; the final JUCE calls are the
//! host's, behind this trait.

use lynx_platform::window_places::Rect;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Centre,
    Right,
}

/// An item of a popup menu (the host shows it; the crate decides its text, state and action).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuItem {
    pub label: String,
    pub enabled: bool,
    pub checked: bool,
}

impl MenuItem {
    pub fn new(label: impl Into<String>) -> Self {
        Self { label: label.into(), enabled: true, checked: false }
    }
    pub fn enabled(mut self, on: bool) -> Self {
        self.enabled = on;
        self
    }
    pub fn checked(mut self, on: bool) -> Self {
        self.checked = on;
        self
    }
}

/// The final drawing a channel window needs.
pub trait RenderHost {
    fn fill_rect(&mut self, area: Rect, colour: u32);
    fn stroke_rect(&mut self, area: Rect, colour: u32);
    fn draw_text(&mut self, text: &str, area: Rect, align: Align, colour: u32);
    fn draw_knob(&mut self, area: Rect, value: f32, accent: u32);
    fn draw_led(&mut self, area: Rect, on: bool, colour: u32);
    /// The waveform between two normalised positions.
    fn draw_waveform(&mut self, area: Rect, start: f32, end: f32, colour: u32);
    fn show_menu(&mut self, items: &[MenuItem]);

    /// A tab of the header strip: its title, raised and lit when shown.
    fn draw_tab(&mut self, area: Rect, title: &str, shown: bool) {
        self.fill_rect(area, if shown { 0xff3a3f47 } else { 0xff2b2f35 });
        self.draw_text(title, area, Align::Centre, if shown { 0xff9be36b } else { 0xff9a9ea8 });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_items_build() {
        let item = MenuItem::new("General").checked(true).enabled(false);
        assert_eq!(item.label, "General");
        assert!(item.checked);
        assert!(!item.enabled);
    }

    #[derive(Default)]
    struct Recorder {
        fills: Vec<(Rect, u32)>,
        texts: Vec<(String, Align, u32)>,
    }

    impl RenderHost for Recorder {
        fn fill_rect(&mut self, area: Rect, colour: u32) {
            self.fills.push((area, colour));
        }
        fn stroke_rect(&mut self, _area: Rect, _colour: u32) {}
        fn draw_text(&mut self, text: &str, _area: Rect, align: Align, colour: u32) {
            self.texts.push((text.to_owned(), align, colour));
        }
        fn draw_knob(&mut self, _area: Rect, _value: f32, _accent: u32) {}
        fn draw_led(&mut self, _area: Rect, _on: bool, _colour: u32) {}
        fn draw_waveform(&mut self, _area: Rect, _start: f32, _end: f32, _colour: u32) {}
        fn show_menu(&mut self, _items: &[MenuItem]) {}
    }

    #[test]
    fn a_tab_lights_when_shown() {
        let mut r = Recorder::default();
        r.draw_tab(Rect::new(0, 0, 44, 20), "Sample", true);
        r.draw_tab(Rect::new(44, 0, 44, 20), "Misc", false);
        assert_eq!(r.fills, vec![(Rect::new(0, 0, 44, 20), 0xff3a3f47), (Rect::new(44, 0, 44, 20), 0xff2b2f35)]);
        assert_eq!(
            r.texts,
            vec![
                ("Sample".to_owned(), Align::Centre, 0xff9be36b),
                ("Misc".to_owned(), Align::Centre, 0xff9a9ea8),
            ]
        );
    }
}

//! Port of `src/ui/ColourPicker.cpp`: the H/S/V model, hex entry, wheel/strip hit maths, the before/after preview
//! geometry, the picker pop-up's button state machine and the "Change color" menu data. The final `paint()` bodies
//! are host glue over [`Paint`].

use crate::render::{from_hsv, to_hsb, Paint, Rect};
use lynx_core::song::rackops::lynx_palette;
use lynx_platform::theme_palette::{default_palette, parse_hex, readable_text_on, to_hex};

pub const PREFERRED_WIDTH: i32 = 360;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    Hue,
    Saturation,
    Brightness,
}

/// The picker's laid-out child rectangles, as `resized()` computes them.
#[derive(Clone, Copy, Debug, Default)]
pub struct Layout {
    pub wheel: Rect,
    pub strip: Rect,
    pub preview: Rect,
    pub hue_label: Rect,
    pub hue_slider: Rect,
    pub saturation_label: Rect,
    pub saturation_slider: Rect,
    pub brightness_label: Rect,
    pub brightness_slider: Rect,
    pub hex_label: Rect,
    pub hex_field: Rect,
}

#[derive(Clone, Debug)]
pub struct ColourPicker {
    pub hue: f32,
    pub saturation: f32,
    pub brightness: f32,
    pub original: u32,
    pub compact: bool,
    pub updating: bool,
    /// The text in the hex field (the C++ `hexField`).
    pub hex_text: String,
    pub hex_focused: bool,
    pub layout: Layout,
}

impl ColourPicker {
    pub fn new(initial: u32, compact: bool) -> Self {
        let mut p = Self {
            hue: 0.0,
            saturation: 1.0,
            brightness: 1.0,
            original: initial,
            compact,
            updating: false,
            hex_text: String::new(),
            hex_focused: false,
            layout: Layout::default(),
        };
        p.set_colour(initial, false);
        p.resize(PREFERRED_WIDTH, p.preferred_height());
        p
    }

    pub fn preferred_height(&self) -> i32 {
        if self.compact {
            150
        } else {
            176
        }
    }

    pub fn colour(&self) -> u32 {
        from_hsv(self.hue, self.saturation, self.brightness, 1.0)
    }

    pub fn set_original(&mut self, argb: u32) {
        self.original = argb;
    }

    /// `setColour`: a grey keeps the hue the user had.
    pub fn set_colour(&mut self, argb: u32, notify: bool) -> Option<u32> {
        let (h, s, v) = to_hsb(argb);
        if s > 0.0 {
            self.hue = h;
        }
        self.saturation = s;
        self.brightness = v;
        self.update(notify, None)
    }

    /// `update(notify, source)`: syncs the sliders and hex field, then reports the colour when `notify`.
    fn update(&mut self, notify: bool, source: Option<Axis>) -> Option<u32> {
        {
            self.updating = true;
            if source != Some(Axis::Hue) {
                // the slider is 0..359, rounded
                let _ = (self.hue * 360.0).round().min(359.0);
            }
            if !self.hex_focused || source.is_none() {
                self.hex_text = to_hex(self.colour());
            }
            self.updating = false;
        }
        if notify {
            Some(self.colour())
        } else {
            None
        }
    }

    /// The H / S / V sliders' current values (the C++ rounds them for display).
    pub fn slider_values(&self) -> (f32, f32, f32) {
        let h = (self.hue * 360.0).round();
        (if h >= 360.0 { 0.0 } else { h }, (self.saturation * 100.0).round(), (self.brightness * 100.0).round())
    }

    /// A slider's `onValueChange`: `value` is in the slider's own range (360 / 100 / 100).
    pub fn slider_changed(&mut self, axis: Axis, value: f32) -> Option<u32> {
        if self.updating {
            return None;
        }
        match axis {
            Axis::Hue => self.hue = value / 360.0,
            Axis::Saturation => self.saturation = value / 100.0,
            Axis::Brightness => self.brightness = value / 100.0,
        }
        self.update(true, Some(axis))
    }

    /// The hex field's Enter / focus-lost action. `true` when the colour was applied.
    pub fn apply_hex(&mut self) -> bool {
        match parse_hex(&self.hex_text.clone()) {
            Some(argb) => {
                self.set_colour(argb, true);
                true
            }
            None => {
                self.update(false, None); // back to the current value
                false
            }
        }
    }

    /// A click / drag on the wheel. `p` is local to the wheel's bounds.
    pub fn wheel_pick(&mut self, x: f32, y: f32) -> Option<u32> {
        let size = self.layout.wheel.w.min(self.layout.wheel.h) as f32;
        if size <= 4.0 {
            return None;
        }
        let (cx, cy) = self.layout.wheel.centre();
        let dx = x - cx;
        let dy = y - cy;
        let radius = size * 0.5 - 1.0;
        let mut angle = (-dy).atan2(dx);
        if angle < 0.0 {
            angle += std::f32::consts::TAU;
        }
        self.hue = angle / std::f32::consts::TAU;
        self.saturation = (dx.hypot(dy) / radius).clamp(0.0, 1.0);
        self.update(true, None)
    }

    /// A click / drag on the brightness strip (`y` local to the strip).
    pub fn strip_pick(&mut self, y: f32) -> Option<u32> {
        let r = self.layout.strip.reduced(1, 2);
        self.brightness = (1.0 - (y - r.y as f32) / r.h.max(1) as f32).clamp(0.0, 1.0);
        self.update(true, None)
    }

    /// `resized()`: the wheel, strip, preview, three slider rows and the hex row.
    pub fn resize(&mut self, width: i32, height: i32) {
        let mut area = Rect::new(0, 0, width, height);
        let wheel_size = area.h.min(if self.compact { 140 } else { 168 });
        self.layout.wheel = area.remove_from_left(wheel_size).with_size_keeping_centre(wheel_size, wheel_size);
        area.remove_from_left(8);
        self.layout.strip = area.remove_from_left(16).with_size_keeping_centre(16, wheel_size);
        area.remove_from_left(12);

        let row_h = if self.compact { 24 } else { 28 };
        self.layout.preview = area.remove_from_top(row_h).reduced(0, 2);
        area.remove_from_top(if self.compact { 4 } else { 8 });
        let mut row = area.remove_from_top(row_h);
        self.layout.hue_label = row.remove_from_left(70);
        self.layout.hue_slider = row;
        let mut row = area.remove_from_top(row_h);
        self.layout.saturation_label = row.remove_from_left(70);
        self.layout.saturation_slider = row;
        let mut row = area.remove_from_top(row_h);
        self.layout.brightness_label = row.remove_from_left(70);
        self.layout.brightness_slider = row;
        area.remove_from_top(4);
        let mut row = area.remove_from_top(row_h);
        self.layout.hex_label = row.remove_from_left(70);
        self.layout.hex_field = row.remove_from_left(100).reduced(0, 1);
    }

    /// `paint()`: the before / after preview.
    pub fn paint(&self, p: &mut impl Paint) {
        if self.layout.preview.is_empty() {
            return;
        }
        let palette = default_palette();
        let r = self.layout.preview;
        let half = Rect::new(r.x, r.y, r.w / 2, r.h);
        p.fill_rounded_rect(half, 4.0, self.original);
        p.fill_rounded_rect(Rect::new(half.right(), r.y, half.w, r.h), 4.0, self.colour());
        p.draw_text(half, "Before", readable_text_on(self.original), true);
        p.draw_text(Rect::new(half.right(), r.y, half.w, r.h), "New", readable_text_on(self.colour()), true);
        p.stroke_rounded_rect(r, 4.0, palette.border_strong);

        // the wheel: 360 pure-hue wedges with a grey fading out from the centre
        if !self.layout.wheel.is_empty() {
            let size = self.layout.wheel.w.min(self.layout.wheel.h) as f32;
            if size > 4.0 {
                let (cx, cy) = self.layout.wheel.centre();
                let radius = size * 0.5 - 1.0;
                const WEDGES: i32 = 360;
                for i in 0..WEDGES {
                    let a0 = std::f32::consts::TAU * i as f32 / WEDGES as f32;
                    let a1 = std::f32::consts::TAU * (i + 2) as f32 / WEDGES as f32;
                    p.fill_wedge(cx, cy, radius + 0.5, a0, a1, from_hsv((i as f32 + 0.5) / WEDGES as f32, 1.0, self.brightness, 1.0));
                }
                let grey = from_hsv(0.0, 0.0, self.brightness, 1.0);
                p.fill_radial_gradient(cx, cy, radius, grey, grey & 0x00ffffff);
                // the marker
                let angle = self.hue * std::f32::consts::TAU;
                let mx = cx + angle.cos() * self.saturation * radius;
                let my = cy - angle.sin() * self.saturation * radius;
                p.stroke_circle(mx, my, 6.0, 3.0, 0x99000000);
                p.stroke_circle(mx, my, 6.0, 1.5, 0xffffffff);
            }
        }

        // the brightness strip
        if !self.layout.strip.is_empty() {
            let r = self.layout.strip.reduced(1, 2);
            p.fill_vertical_gradient(r, from_hsv(self.hue, self.saturation, 1.0, 1.0), 0xff000000, 3.0);
            p.stroke_rounded_rect(r, 3.0, palette.border_strong);
            let y = r.y as f32 + (1.0 - self.brightness) * r.h as f32;
            p.fill_rect(Rect::new(r.x - 1, (y - 1.5) as i32, r.w + 2, 3), 0xffffffff);
        }

        // the slider labels
        let palette = default_palette();
        for (r, text) in [
            (self.layout.hue_label, "Hue"),
            (self.layout.saturation_label, "Saturation"),
            (self.layout.brightness_label, "Brightness"),
            (self.layout.hex_label, "Hex"),
        ] {
            p.draw_text(r, text, palette.text_secondary, false);
        }
    }
}

// --- the pop-up -------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leave {
    Ok,
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Escape,
    Return,
    Other,
}

/// The `PickerPopup` state machine: OK keeps the colour, Cancel / Escape drops it, closing it any other way keeps it.
#[derive(Clone, Debug)]
pub struct PickerPopup {
    pub picker: ColourPicker,
    pub finished: bool,
    pub has_reset: bool,
}

impl PickerPopup {
    pub fn new(initial: u32, has_reset: bool) -> Self {
        Self { picker: ColourPicker::new(initial, false), finished: false, has_reset }
    }

    pub fn preferred_size(&self) -> (i32, i32) {
        (PREFERRED_WIDTH + 24, self.picker.preferred_height() + 90)
    }

    /// `keyPressed`: returns the result when a key finishes the pop-up.
    pub fn key(&mut self, key: Key) -> Option<Leave> {
        match key {
            Key::Escape => Some(self.finish(false)),
            Key::Return => Some(self.finish(true)),
            Key::Other => None,
        }
    }

    /// `finish(keep)`. `Ok` / `Cancel` is returned once, then nothing.
    pub fn finish(&mut self, keep: bool) -> Leave {
        self.finished = true;
        if keep {
            Leave::Ok
        } else {
            Leave::Cancel
        }
    }

    /// The destructor: closed by clicking outside keeps the colour.
    pub fn closing(&mut self) -> Option<Leave> {
        if !self.finished {
            Some(self.finish(true))
        } else {
            None
        }
    }

    /// The button row: Reset on the left, Cancel, then OK in the accent at the far right.
    pub fn button_bounds(&self) -> (Rect, Rect, Rect) {
        let mut area = Rect::new(0, 0, self.preferred_size().0, self.preferred_size().1).reduced(12, 10);
        area.remove_from_top(22);
        area.remove_from_top(6);
        area.remove_from_top(self.picker.preferred_height());
        area.remove_from_top(10);
        let mut buttons = area.remove_from_top(28);
        let ok = buttons.remove_from_right(90);
        buttons.remove_from_right(8);
        let cancel = buttons.remove_from_right(90);
        let reset = buttons.remove_from_left(80);
        (reset, cancel, ok)
    }
}

// --- the "Change color" menu ------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColourMenuItem {
    Default { ticked: bool },
    Separator,
    Swatch { argb: u32, ticked: bool },
    Custom { ticked: bool },
}

/// `colourMenu(current, ...)` as data: Default, the LYNX palette, then "Custom color...".
pub fn colour_menu_items(current: u32) -> Vec<ColourMenuItem> {
    let mut items = vec![ColourMenuItem::Default { ticked: current == 0 }, ColourMenuItem::Separator];
    for &c in lynx_palette().iter() {
        items.push(ColourMenuItem::Swatch { argb: c, ticked: current == c });
    }
    items.push(ColourMenuItem::Separator);
    let custom = current != 0 && !lynx_palette().contains(&current);
    items.push(ColourMenuItem::Custom { ticked: custom });
    items
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::NullPaint;

    #[test]
    fn set_colour_keeps_the_hue_of_a_grey() {
        let mut p = ColourPicker::new(0xffff0000, false);
        assert!((p.hue - 0.0).abs() < 0.01);
        p.set_colour(0xff808080, false);
        assert_eq!(p.hue, 0.0, "a grey keeps the hue");
        assert!((p.saturation - 0.0).abs() < 0.01);
        assert!((p.brightness - 0.5).abs() < 0.01);
    }

    #[test]
    fn hex_apply_and_reject() {
        let mut p = ColourPicker::new(0xff000000, false);
        p.hex_text = "#123456".into();
        assert!(p.apply_hex());
        assert_eq!(p.colour() & 0x00ffffff, 0x123456);
        p.hex_text = "not a colour".into();
        assert!(!p.apply_hex());
        assert_eq!(p.colour() & 0x00ffffff, 0x123456, "a bad hex restores the current value");
        assert_eq!(p.hex_text, to_hex(p.colour()));
    }

    #[test]
    fn wheel_pick_maps_position_to_hue_and_saturation() {
        let mut p = ColourPicker::new(0xff000000, false);
        p.resize(360, 176);
        let (cx, cy) = p.layout.wheel.centre();
        let radius = p.layout.wheel.w.min(p.layout.wheel.h) as f32 * 0.5 - 1.0;
        // right of centre: hue 0, full saturation
        p.wheel_pick(cx + radius, cy);
        assert!((p.hue - 0.0).abs() < 0.02 || (p.hue - 1.0).abs() < 0.02);
        assert!((p.saturation - 1.0).abs() < 0.02);
        // above centre: a quarter turn
        p.wheel_pick(cx, cy - radius * 0.5);
        assert!((p.hue - 0.25).abs() < 0.02, "{}", p.hue);
        assert!((p.saturation - 0.5).abs() < 0.02);
        // the centre is unsaturated
        p.wheel_pick(cx, cy);
        assert!(p.saturation < 0.02);
    }

    #[test]
    fn strip_pick_is_inverted() {
        let mut p = ColourPicker::new(0xff000000, false);
        p.resize(360, 176);
        let r = p.layout.strip.reduced(1, 2);
        p.strip_pick(r.y as f32);
        assert!((p.brightness - 1.0).abs() < 0.01);
        p.strip_pick(r.bottom() as f32);
        assert!(p.brightness < 0.01);
    }

    #[test]
    fn slider_change_sets_the_axis() {
        let mut p = ColourPicker::new(0xff000000, false);
        assert_eq!(p.slider_changed(Axis::Hue, 180.0), Some(p.colour()));
        assert!((p.hue - 0.5).abs() < 0.01);
        p.slider_changed(Axis::Brightness, 25.0);
        assert!((p.brightness - 0.25).abs() < 0.01);
    }

    #[test]
    fn layout_is_top_to_bottom() {
        let p = ColourPicker::new(0xff000000, false);
        assert!(p.layout.wheel.x < p.layout.strip.x);
        assert!(p.layout.strip.x < p.layout.preview.x);
        assert!(p.layout.preview.y < p.layout.hue_slider.y);
        assert!(p.layout.hue_slider.y < p.layout.saturation_slider.y);
        assert!(p.layout.saturation_slider.y < p.layout.brightness_slider.y);
        assert!(p.layout.brightness_slider.y < p.layout.hex_field.y);
        assert_eq!(p.layout.hue_label.w, 70);
    }

    #[test]
    fn popup_key_and_close_rules() {
        let mut popup = PickerPopup::new(0xff112233, true);
        assert_eq!(popup.key(Key::Return), Some(Leave::Ok));
        assert_eq!(popup.closing(), None, "already finished");
        let mut popup = PickerPopup::new(0xff112233, false);
        assert_eq!(popup.key(Key::Escape), Some(Leave::Cancel));
        let mut popup = PickerPopup::new(0xff112233, false);
        assert_eq!(popup.closing(), Some(Leave::Ok), "clicked outside keeps the colour");
        let (reset, cancel, ok) = popup.button_bounds();
        assert_eq!(reset.x, 12);
        assert!(cancel.x < ok.x);
        assert_eq!(ok.w, 90);
    }

    #[test]
    fn menu_lists_default_palette_and_custom() {
        let items = colour_menu_items(0);
        assert_eq!(items[0], ColourMenuItem::Default { ticked: true });
        assert_eq!(items.iter().filter(|i| matches!(i, ColourMenuItem::Swatch { .. })).count(), 12);
        assert!(matches!(items.last(), Some(ColourMenuItem::Custom { ticked: false })));
        let custom = colour_menu_items(0xff010203);
        assert!(matches!(custom.last(), Some(ColourMenuItem::Custom { ticked: true })));
        let palette = colour_menu_items(lynx_palette()[0]);
        assert!(matches!(palette.last(), Some(ColourMenuItem::Custom { ticked: false })));
    }

    #[test]
    fn paint_runs_on_the_null_host() {
        let p = ColourPicker::new(0xff336699, true);
        p.paint(&mut NullPaint);
        let popup = PickerPopup::new(0xff336699, true);
        popup.picker.paint(&mut NullPaint);
    }
}

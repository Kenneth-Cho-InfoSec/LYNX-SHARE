//! The colour picker's pure logic: HSV state and ARGB conversion, the wheel and brightness strip hit mapping, the
//! slider / hex fields, the before / after preview split and the colour menu's items. Port of the JUCE-free logic of
//! `src/ui/ColourPicker.cpp`; painting the wheel and the widgets is host glue.

use crate::theme_palette;

/// Hue, saturation and brightness (hue 0..1).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hsv {
    pub hue: f32,
    pub saturation: f32,
    pub brightness: f32,
}

impl Hsv {
    pub fn argb(self) -> u32 {
        0xFF00_0000 | (hsv_to_rgb(self.hue, self.saturation, self.brightness) & 0x00FF_FFFF)
    }

    /// From a colour; a grey keeps the hue that was there.
    pub fn from_argb(argb: u32, previous_hue: f32) -> Hsv {
        let (h, s, v) = rgb_to_hsv(argb);
        Hsv { hue: if s > 0.0 { h } else { previous_hue }, saturation: s, brightness: v }
    }
}

pub fn hsv_to_rgb(h: f32, s: f32, v: f32) -> u32 {
    let h = h.rem_euclid(1.0) * 6.0;
    let i = h.floor() as i32;
    let f = h - i as f32;
    let p = v * (1.0 - s);
    let q = v * (1.0 - s * f);
    let t = v * (1.0 - s * (1.0 - f));
    let (r, g, b) = match i.rem_euclid(6) {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    };
    let c = |x: f32| (x.clamp(0.0, 1.0) * 255.0).round() as u32;
    (c(r) << 16) | (c(g) << 8) | c(b)
}

pub fn rgb_to_hsv(argb: u32) -> (f32, f32, f32) {
    let r = ((argb >> 16) & 0xFF) as f32 / 255.0;
    let g = ((argb >> 8) & 0xFF) as f32 / 255.0;
    let b = (argb & 0xFF) as f32 / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let h = if d <= 0.0 {
        0.0
    } else if max == r {
        ((g - b) / d).rem_euclid(6.0) / 6.0
    } else if max == g {
        (((b - r) / d) + 2.0) / 6.0
    } else {
        (((r - g) / d) + 4.0) / 6.0
    };
    (h, if max > 0.0 { d / max } else { 0.0 }, max)
}

/// The wheel: a square of `size` in `origin`, its marker at hue / saturation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WheelGeometry {
    pub origin: (f32, f32),
    pub size: f32,
}

impl WheelGeometry {
    pub fn new(width: i32, height: i32) -> Self {
        let size = width.min(height) as f32;
        Self { origin: ((width - size as i32) as f32 / 2.0, (height - size as i32) as f32 / 2.0), size }
    }

    pub fn centre(&self) -> (f32, f32) {
        (self.origin.0 + self.size / 2.0, self.origin.1 + self.size / 2.0)
    }

    pub fn radius(&self) -> f32 {
        self.size * 0.5 - 1.0
    }

    /// Where the marker is drawn.
    pub fn marker(&self, hsv: Hsv) -> (f32, f32) {
        let angle = hsv.hue * std::f32::consts::TAU;
        let (cx, cy) = self.centre();
        (cx + angle.cos() * hsv.saturation * self.radius(), cy - angle.sin() * hsv.saturation * self.radius())
    }

    /// A click inside the wheel: hue from the angle, saturation from the distance.
    pub fn pick(&self, p: (f32, f32)) -> Hsv {
        let (cx, cy) = self.centre();
        let (dx, dy) = (p.0 - cx, p.1 - cy);
        let mut angle = (-dy).atan2(dx);
        if angle < 0.0 {
            angle += std::f32::consts::TAU;
        }
        Hsv {
            hue: angle / std::f32::consts::TAU,
            saturation: ((dx * dx + dy * dy).sqrt() / self.radius().max(1.0)).clamp(0.0, 1.0),
            ..Hsv::default()
        }
    }
}

/// The brightness strip's inner rectangle.
pub fn strip_rect(width: i32, height: i32) -> (f32, f32, f32, f32) {
    let w = (width as f32 - 2.0).max(0.0);
    let h = (height as f32 - 4.0).max(0.0);
    (1.0, 2.0, w, h)
}

/// A y in the strip: 1 at its top, 0 at its bottom.
pub fn strip_pick(y: f32, height: i32) -> f32 {
    let (_, top, _, h) = strip_rect(0, height);
    (1.0 - (y - top) / h.max(1.0)).clamp(0.0, 1.0)
}

/// The slider values of an HSV state: hue in degrees (359.5 rounds to 0), saturation and brightness in percent.
pub fn slider_values(hsv: Hsv) -> (f64, f64, f64) {
    let mut degrees = (hsv.hue * 360.0).round() as f64;
    if degrees >= 360.0 {
        degrees = 0.0;
    }
    (degrees, (hsv.saturation * 100.0).round() as f64, (hsv.brightness * 100.0).round() as f64)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slider {
    Hue,
    Saturation,
    Brightness,
}

/// A slider moved: the new state.
pub fn from_slider(which: Slider, value: f64, hsv: Hsv) -> Hsv {
    match which {
        Slider::Hue => Hsv { hue: (value / 360.0) as f32, ..hsv },
        Slider::Saturation => Hsv { saturation: (value / 100.0) as f32, ..hsv },
        Slider::Brightness => Hsv { brightness: (value / 100.0) as f32, ..hsv },
    }
}

/// The hex field's text.
pub fn hex_text(argb: u32) -> String {
    theme_palette::to_hex(argb)
}

/// The hex field parsed (#RRGGBB or #AARRGGBB).
pub fn parse_hex(text: &str) -> Option<u32> {
    theme_palette::parse_hex(text)
}

/// The before / after halves of the preview row.
pub fn preview_split(area: (i32, i32, i32, i32)) -> ((i32, i32, i32, i32), (i32, i32, i32, i32)) {
    let (x, y, w, h) = area;
    let half = w / 2;
    ((x, y, half, h), (x + half, y, w - half, h))
}

/// One item of the colour menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ColourItem {
    pub argb: u32,
    pub ticked: bool,
}

/// The colour menu's items: Default, the palette, then Custom (ticked when the colour is neither 0 nor in the palette).
pub fn colour_menu(current: u32, palette: &[u32]) -> Vec<ColourItem> {
    let mut out = vec![ColourItem { argb: 0, ticked: current == 0 }];
    for &c in palette {
        out.push(ColourItem { argb: c, ticked: current == c });
    }
    let custom = current != 0 && !palette.contains(&current);
    out.push(ColourItem { argb: current, ticked: custom });
    out
}

/// The picker's own size.
pub const PREFERRED_WIDTH: i32 = 360;
pub fn preferred_height(compact: bool) -> i32 {
    if compact { 150 } else { 176 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hsv_and_argb_round_trip() {
        for argb in [0xFFFF_0000u32, 0xFF00_FF00, 0xFF00_00FF, 0xFF12_3456, 0xFFFF_FFFF, 0xFF80_8080] {
            let hsv = Hsv::from_argb(argb, 0.25);
            let back = hsv.argb();
            let (r0, g0, b0) = ((argb >> 16) & 0xFF, (argb >> 8) & 0xFF, argb & 0xFF);
            let (r1, g1, b1) = ((back >> 16) & 0xFF, (back >> 8) & 0xFF, back & 0xFF);
            assert!((r0 as i32 - r1 as i32).abs() <= 1 && (g0 as i32 - g1 as i32).abs() <= 1 && (b0 as i32 - b1 as i32).abs() <= 1);
        }
        // a grey keeps the hue it had
        assert_eq!(Hsv::from_argb(0xFF80_8080, 0.4).hue, 0.4);
        assert_eq!(Hsv { hue: 0.0, saturation: 1.0, brightness: 1.0 }.argb(), 0xFFFF_0000);
        assert_eq!(Hsv { hue: 1.0, saturation: 1.0, brightness: 1.0 }.argb(), 0xFFFF_0000);
    }

    #[test]
    fn the_wheel_maps_angle_and_distance() {
        let g = WheelGeometry::new(200, 100);
        assert_eq!((g.origin.0, g.size), (50.0, 100.0));
        assert_eq!(g.centre(), (100.0, 50.0));
        assert_eq!(g.radius(), 49.0);
        let right = g.pick((g.centre().0 + 10.0, g.centre().1));
        assert!((right.hue - 0.0).abs() < 1.0e-6);
        let up = g.pick((g.centre().0, g.centre().1 - 10.0));
        assert!((up.hue - 0.25).abs() < 1.0e-6);
        let left = g.pick((g.centre().0 - 10.0, g.centre().1));
        assert!((left.hue - 0.5).abs() < 1.0e-6);
        let far = g.pick((g.centre().0 + 1000.0, g.centre().1));
        assert_eq!(far.saturation, 1.0);
        let marker = g.marker(Hsv { hue: 0.0, saturation: 0.5, brightness: 1.0 });
        assert!((marker.0 - (100.0 + 24.5)).abs() < 1.0e-4 && (marker.1 - 50.0).abs() < 1.0e-4);
    }

    #[test]
    fn the_strip_is_brightness_top_to_bottom() {
        assert_eq!(strip_pick(2.0, 100), 1.0);
        assert_eq!(strip_pick(98.0, 100), 0.0);
        assert!((strip_pick(50.0, 100) - 0.5).abs() < 0.02);
        assert_eq!(strip_rect(16, 100), (1.0, 2.0, 14.0, 96.0));
    }

    #[test]
    fn sliders_map_both_ways() {
        let hsv = Hsv { hue: 0.5, saturation: 0.25, brightness: 0.75 };
        assert_eq!(slider_values(hsv), (180.0, 25.0, 75.0));
        assert_eq!(slider_values(Hsv { hue: 0.9999, ..hsv }).0, 0.0);
        assert_eq!(from_slider(Slider::Hue, 90.0, hsv), Hsv { hue: 0.25, ..hsv });
        assert_eq!(from_slider(Slider::Saturation, 50.0, hsv).saturation, 0.5);
        assert_eq!(from_slider(Slider::Brightness, 10.0, hsv).brightness, 0.1);
    }

    #[test]
    fn the_hex_field_and_the_menu() {
        assert_eq!(hex_text(0xFF12_3456), "#123456");
        assert_eq!(parse_hex("#123456"), Some(0xFF12_3456));
        assert_eq!(parse_hex("nope"), None);
        let palette = [0xFF11_1111u32, 0xFF22_2222];
        let menu = colour_menu(0, &palette);
        assert_eq!(menu.len(), 4); // Default + 2 + Custom
        assert!(menu[0].ticked && menu[1].ticked == false);
        assert!(colour_menu(0xFF11_1111, &palette)[1].ticked);
        let custom = colour_menu(0xFFAB_CDEF, &palette);
        assert!(custom.last().unwrap().ticked);
        assert_eq!(custom.last().unwrap().argb, 0xFFAB_CDEF);
        assert_eq!(preview_split((10, 20, 101, 30)), ((10, 20, 50, 30), (60, 20, 51, 30)));
        assert_eq!((PREFERRED_WIDTH, preferred_height(false), preferred_height(true)), (360, 176, 150));
    }
}

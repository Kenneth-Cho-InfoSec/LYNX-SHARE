//! Port of the pure colour helpers of `src/ui/Theme.h` / `Theme.cpp`: spacing, note colours, shading, contrast,
//! menu metrics and the menu key column. JUCE drawing calls stay in the C++ UI.

use crate::theme_palette::{from_hsv, to_hsv, Palette, Hsv};

pub mod space {
    pub const XS: i32 = 2;
    pub const SM: i32 = 4;
    pub const MD: i32 = 8;
    pub const LG: i32 = 12;
    pub const XL: i32 = 16;
}

pub mod radius {
    pub const SM: f32 = 3.0;
    pub const MD: f32 = 4.0;
    pub const LG: f32 = 6.0;
}

fn alpha(c: u32) -> u32 {
    (c >> 24) & 0xff
}
fn red(c: u32) -> i32 {
    ((c >> 16) & 0xff) as i32
}
fn green(c: u32) -> i32 {
    ((c >> 8) & 0xff) as i32
}
fn blue(c: u32) -> i32 {
    (c & 0xff) as i32
}
fn argb(a: u32, r: i32, g: i32, b: i32) -> u32 {
    ((a & 0xff) << 24) | ((r.clamp(0, 255) as u32) << 16) | ((g.clamp(0, 255) as u32) << 8) | b.clamp(0, 255) as u32
}

pub fn with_alpha(c: u32, a: f32) -> u32 {
    let a = (a.clamp(0.0, 1.0) * 255.0).round() as u32;
    (c & 0x00ffffff) | (a << 24)
}

pub fn with_brightness(c: u32, brightness: f64) -> u32 {
    let mut x = to_hsv(c);
    x.v = brightness.clamp(0.0, 1.0);
    from_hsv(x, c)
}

pub fn with_saturation(c: u32, saturation: f64) -> u32 {
    let mut x = to_hsv(c);
    x.s = saturation.clamp(0.0, 1.0);
    from_hsv(x, c)
}

pub fn brightness(c: u32) -> f64 {
    to_hsv(c).v
}

/// The Soft look's muted user colours: saturation down to 62 %, brightness at or under 0.5.
pub fn softened(c: u32, soft: bool) -> u32 {
    if !soft || alpha(c) == 0 {
        return c;
    }
    with_brightness(with_saturation(c, to_hsv(c).s * 0.62), brightness(c).min(0.5))
}

/// FL's alternating groups of 4 steps.
pub fn step_off(step: i32, p: &Palette) -> u32 {
    if (step / 4) % 2 == 0 { p.step_off } else { p.step_off_alt }
}

/// Every `group` steps (FL's beat groups: 16 / the meter's denominator).
pub fn step_off_grouped(step: i32, group: i32, p: &Palette) -> u32 {
    if (step / group.max(1)) % 2 == 0 { p.step_off } else { p.step_off_alt }
}

pub fn mute_led(muted: bool, led_on: u32, p: &Palette) -> u32 {
    if muted { p.led_off } else { led_on }
}

/// Piano Roll note colour by velocity (soft = dark rose, hard = bright red).
pub fn note_colour(velocity: f32, p: &Palette) -> u32 {
    interpolate(p.note_soft, p.note_hard, velocity.clamp(0.0, 1.0) as f64)
}

fn interpolate(a: u32, b: u32, amount: f64) -> u32 {
    let t = amount.clamp(0.0, 1.0);
    let ch = |x: i32, y: i32| (x as f64 + (y - x) as f64 * t).round() as i32;
    argb(
        (alpha(a) as f64 + (alpha(b) as f64 - alpha(a) as f64) * t).round() as u32,
        ch(red(a), red(b)),
        ch(green(a), green(b)),
        ch(blue(a), blue(b)),
    )
}

/// Group 0 is LYNX's note colour; groups 1..15 LYNX's own hue wheel.
pub fn note_group_hue(group: i32) -> u32 {
    if group <= 0 {
        return 0xffff6b6e; // noteHard
    }
    let hue = (0.02 + group as f64 / 16.0).rem_euclid(1.0);
    from_hsv(Hsv { h: hue * 360.0, s: 0.62, v: 0.95 }, 0xff000000)
}

pub fn note_group_colour(group: i32, velocity: f32, p: &Palette) -> u32 {
    if group <= 0 {
        return note_colour(velocity, p);
    }
    let hue = note_group_hue(group);
    with_brightness(hue, brightness(hue) * (0.68 + 0.32 * velocity.clamp(0.0, 1.0) as f64))
}

/// A user/channel colour toned down to sit on the dark surfaces.
pub fn tame(c: u32) -> u32 {
    with_brightness(with_saturation(c, to_hsv(c).s * 0.8), brightness(c).min(0.72))
}

/// Live derives every shade of a clip from its colour by multiplying the RGB channels.
pub fn live_shade(c: u32, k: f32) -> u32 {
    let m = |v: i32| (v as f32 * k).round().clamp(0.0, 255.0) as i32;
    argb(alpha(c), m(red(c)), m(green(c)), m(blue(c)))
}

/// WCAG contrast ratio of two colours (1 … 21).
pub fn contrast(a: u32, b: u32) -> f32 {
    let lum = |c: u32| {
        let lin = |v: f32| if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
        0.2126 * lin(red(c) as f32 / 255.0) + 0.7152 * lin(green(c) as f32 / 255.0) + 0.0722 * lin(blue(c) as f32 / 255.0)
    };
    let (la, lb) = (lum(a), lum(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// Live's marks on a clip or track colour: the colour × k when that reaches `ratio` on the fill, else `light`.
pub fn live_mark_on(fill: u32, k: f32, ratio: f32, light: u32) -> u32 {
    let opaque = with_alpha(fill, 1.0);
    let dark = live_shade(opaque, k);
    if contrast(dark, opaque) >= ratio { dark } else { light }
}

/// A user colour as FL fills a button or a header band with it: its brightness held in [lo, hi].
pub fn colour_fill(c: u32, lo: f32, hi: f32, soft: bool) -> u32 {
    let c = softened(c, soft);
    with_brightness(c, brightness(c).clamp(lo as f64, hi as f64))
}

/// FL's light tint of a track colour for its name; `fallback` when the tint reads below 4.5:1 on `background`.
pub fn light_tint(c: u32, background: u32, fallback: u32) -> u32 {
    let tint = with_brightness(with_saturation(c, to_hsv(c).s * 0.45), 0.95);
    if contrast(tint, background) >= 4.5 { tint } else { fallback }
}

// --- menus --------------------------------------------------------------------------------------------------------

pub fn menu_item_height(compact: bool) -> i32 {
    if compact { 21 } else { 26 }
}

pub fn menu_header_height(compact: bool) -> i32 {
    if compact { 17 } else { 22 }
}

pub fn menu_separator_height(compact: bool) -> i32 {
    if compact { 5 } else { 9 }
}

/// A menu row's label and key column: "Open...\tCtrl+O" splits at the tab; a shortcut key description wins over
/// the text after the tab.
pub fn split_key_column(text: &str, shortcut_key_description: &str) -> (String, String) {
    let Some(tab) = text.find('\t') else {
        return (text.to_owned(), shortcut_key_description.to_owned());
    };
    let keys = text[tab + 1..].trim();
    let label = text[..tab].trim_end();
    let keys = if shortcut_key_description.is_empty() { keys.to_owned() } else { shortcut_key_description.to_owned() };
    (label.to_owned(), keys)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme_palette::default_palette;

    #[test]
    fn step_colours_alternate() {
        let p = default_palette();
        assert_eq!(step_off(0, &p), p.step_off);
        assert_eq!(step_off(3, &p), p.step_off);
        assert_eq!(step_off(4, &p), p.step_off_alt);
        assert_eq!(step_off(8, &p), p.step_off);
        assert_eq!(step_off_grouped(4, 4, &p), p.step_off_alt);
        assert_eq!(step_off_grouped(8, 4, &p), p.step_off);
        assert_eq!(mute_led(true, 0xff00ff00, &p), p.led_off);
        assert_eq!(mute_led(false, 0xff00ff00, &p), 0xff00ff00);
    }

    #[test]
    fn note_colours() {
        let p = default_palette();
        assert_eq!(note_colour(0.0, &p), p.note_soft);
        assert_eq!(note_colour(1.0, &p), p.note_hard);
        assert_eq!(note_colour(-1.0, &p), p.note_soft);
        assert_eq!(note_group_hue(0), 0xffff6b6e);
        assert_ne!(note_group_hue(1), note_group_hue(2));
        assert_eq!(note_group_colour(0, 0.5, &p), note_colour(0.5, &p));
        let bright = note_group_colour(3, 1.0, &p);
        let dark = note_group_colour(3, 0.0, &p);
        assert!(brightness(bright) > brightness(dark));
    }

    #[test]
    fn shading_and_contrast() {
        assert_eq!(live_shade(0xff804020, 0.5), 0xff402010);
        assert_eq!(alpha(live_shade(0x80804020, 0.5)), 0x80); // alpha kept
        assert!((contrast(0xff000000, 0xffffffff) - 21.0).abs() < 1e-4);
        assert_eq!(contrast(0xff123456, 0xff123456), 1.0);
        assert_eq!(live_mark_on(0xffffffff, 0.15, 3.0, 0xff000000), {
            let dark = live_shade(0xffffffff, 0.15);
            if contrast(dark, 0xffffffff) >= 3.0 { dark } else { 0xff000000 }
        });
        // a white fill's dark mark reads; a black fill falls back to the light mark
        assert_ne!(live_mark_on(0xffffffff, 0.15, 3.0, 0xff000000), 0xff000000);
        assert_eq!(live_mark_on(0xff000000, 0.15, 3.0, 0xffabcdef), 0xffabcdef);
    }

    #[test]
    fn fills_and_tints() {
        let c = 0xff808080; // mid grey
        let f = colour_fill(c, 0.2, 0.8, false);
        assert!((brightness(f) - 0.502).abs() < 0.01);
        let dark = colour_fill(0xff202020, 0.5, 1.0, false);
        assert!((brightness(dark) - 0.5).abs() < 0.01);
        // the soft look mutes first
        let soft = colour_fill(0xffe5383b, 0.0, 1.0, true);
        assert!(to_hsv(soft).s <= to_hsv(0xffe5383b).s);
        let tint = light_tint(0xff224466, 0xff000000, 0xff123456);
        assert_ne!(tint, 0xff123456);
        assert!(contrast(tint, 0xff000000) >= 4.5);
        let fallback = light_tint(0xff101010, 0xffffffff, 0xffabcdef);
        assert_eq!(fallback, 0xffabcdef);
        assert_eq!(tame(0xffffffff), with_brightness(with_saturation(0xffffffff, 0.0), 0.72));
    }

    #[test]
    fn menu_metrics_and_key_column() {
        assert_eq!(menu_item_height(true), 21);
        assert_eq!(menu_item_height(false), 26);
        assert_eq!(menu_header_height(true), 17);
        assert_eq!(menu_separator_height(false), 9);
        assert_eq!(split_key_column("Open...", "Ctrl+O"), ("Open...".into(), "Ctrl+O".into()));
        assert_eq!(split_key_column("Open...\tCtrl+O", ""), ("Open...".into(), "Ctrl+O".into()));
        assert_eq!(split_key_column("Open...\tCtrl+O", "Cmd+O"), ("Open...".into(), "Cmd+O".into()));
        assert_eq!(split_key_column("Save  \t  Ctrl+S  ", ""), ("Save".into(), "Ctrl+S".into()));
    }
}

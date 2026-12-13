//! Port of the pure options and colour maths of `src/ui/SimpleLook.h`: "Large controls", the project name at the top,
//! the px() choice, and WCAG luminance / contrast / readable ink.

use std::sync::atomic::{AtomicBool, Ordering};

static LARGE_CONTROLS: AtomicBool = AtomicBool::new(false);
static PROJECT_NAME_SHOWN: AtomicBool = AtomicBool::new(true);

/// View › Large controls (Simple layout only), off by default.
pub fn large_controls() -> bool {
    LARGE_CONTROLS.load(Ordering::Relaxed)
}

pub fn set_large_controls(on: bool) {
    LARGE_CONTROLS.store(on, Ordering::Relaxed);
}

/// The project's name at the top of the Simple layout (on by default).
pub fn project_name_shown() -> bool {
    PROJECT_NAME_SHOWN.load(Ordering::Relaxed)
}

pub fn set_project_name_shown(on: bool) {
    PROJECT_NAME_SHOWN.store(on, Ordering::Relaxed);
}

/// `normal`, or `large` with Large controls on.
pub fn px_i(normal: i32, large: i32) -> i32 {
    if large_controls() { large } else { normal }
}

pub fn px_f(normal: f32, large: f32) -> f32 {
    if large_controls() { large } else { normal }
}

/// WCAG relative luminance (sRGB).
pub fn luminance(c: u32) -> f32 {
    let lin = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    let r = ((c >> 16) & 0xff) as f32 / 255.0;
    let g = ((c >> 8) & 0xff) as f32 / 255.0;
    let b = (c & 0xff) as f32 / 255.0;
    0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
}

/// WCAG contrast ratio (1 … 21).
pub fn contrast(a: u32, b: u32) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

fn interpolate(a: u32, b: u32, t: f32) -> u32 {
    let ch = |shift: u32| {
        let x = ((a >> shift) & 0xff) as f32;
        let y = ((b >> shift) & 0xff) as f32;
        (x + (y - x) * t).round() as u32
    };
    (a & 0xff00_0000) | (ch(16) << 16) | (ch(8) << 8) | ch(0)
}

/// `ink` lightened (on a dark ground) or darkened (on a light one) until it reads at `ratio`:1.
pub fn readable_on(mut ink: u32, ground: u32, ratio: f32) -> u32 {
    let lighten = luminance(ground) < 0.18;
    for _ in 0..12 {
        if contrast(ink, ground) >= ratio {
            break;
        }
        ink = if lighten { interpolate(ink, 0xffffffff, 0.18) } else { interpolate(ink, 0xff000000, 0.18) };
    }
    ink
}

/// The label colour on a coloured fill: black on a light fill, white on a dark one, whichever reads better.
pub fn ink_on(fill: u32) -> u32 {
    if contrast(0xffffffff, fill) >= contrast(0xff000000, fill) { 0xffffffff } else { 0xff000000 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_and_sizes() {
        let was = large_controls();
        set_large_controls(false);
        assert_eq!(px_i(10, 20), 10);
        assert_eq!(px_f(1.5, 2.5), 1.5);
        set_large_controls(true);
        assert_eq!(px_i(10, 20), 20);
        assert_eq!(px_f(1.5, 2.5), 2.5);
        set_large_controls(was);
        let shown = project_name_shown();
        set_project_name_shown(!shown);
        assert_eq!(project_name_shown(), !shown);
        set_project_name_shown(shown);
    }

    #[test]
    fn luminance_and_contrast() {
        assert_eq!(luminance(0xff000000), 0.0);
        assert!((luminance(0xffffffff) - 1.0).abs() < 1e-6);
        assert!((contrast(0xff000000, 0xffffffff) - 21.0).abs() < 1e-4);
        assert!((contrast(0xff123456, 0xff123456) - 1.0).abs() < 1e-6);
        // symmetric
        assert_eq!(contrast(0xff102030, 0xffe0d0c0), contrast(0xffe0d0c0, 0xff102030));
    }

    #[test]
    fn readable_ink_and_ink_on() {
        // a dark ink on a dark ground is lightened to the ratio
        let ink = readable_on(0xff202020, 0xff000000, 4.5);
        assert!(contrast(ink, 0xff000000) >= 4.5);
        assert!(luminance(ink) > luminance(0xff202020));
        // on a light ground it is darkened
        let ink = readable_on(0xffe0e0e0, 0xffffffff, 4.5);
        assert!(contrast(ink, 0xffffffff) >= 4.5);
        assert!(luminance(ink) < luminance(0xffe0e0e0));
        // an already readable ink is unchanged
        assert_eq!(readable_on(0xffffffff, 0xff000000, 4.5), 0xffffffff);
        assert_eq!(ink_on(0xffffffff), 0xff000000);
        assert_eq!(ink_on(0xff000000), 0xffffffff);
        assert_eq!(ink_on(0xffff8800), 0xff000000);
    }
}

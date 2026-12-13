//! Port of the non-drawing parts of `src/ui/LiveLook.h` (round 190jn): the geometry of Live 12.4's
//! open-ring knobs, the power disc / title-bar wells and the small down marker, plus their colours.
//! The JUCE `Graphics` calls stay in the host.
//!
//! No `*.inc` test covers this header (`LiveLook190jnTests.inc` is the `?` key binding, already ported
//! with the key map), so the tests below follow the measured numbers in the source.

use lynx_platform::delete_fade::RectF;

// Live's colours used by these painters (Theme.h's `theme::livelook` and the shared knob ring).
pub const KNOB_RING: u32 = 0xff111111;
pub const KNOB_VALUE: u32 = 0xff03c3d5;
pub const NEEDLE: u32 = 0xff181818;
pub const WELL_RIM: u32 = 0xff121212;
pub const WELL: u32 = 0xff1e1e1e;
pub const WELL_DISABLED: u32 = 0xff757575;
pub const PAD_NAME: u32 = 0xffb5b5b5;
pub const ON: u32 = 0xffffad56;
pub const SURFACE: u32 = 0xff363636;
pub const INK: u32 = 0xff070707;
pub const TEXT: u32 = 0xffb5b5b5;

fn clamp01(v: f32) -> f32 {
    v.clamp(0.0, 1.0)
}

/// A point on a circle, as JUCE's `Point::getPointOnCircumference`.
fn point_on_circumference(centre: (f32, f32), radius: f32, angle: f32) -> (f32, f32) {
    (centre.0 + angle.sin() * radius, centre.1 - angle.cos() * radius)
}

/// Live's knob: the open ring, the value arc (from the default to the value), the needle and the
/// small marker over the ring at the default when that is not the start.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KnobGeometry {
    pub centre: (f32, f32),
    pub radius: f32,
    pub thickness: f32,
    /// The ring's start angle and span (radians).
    pub start: f32,
    pub range: f32,
    /// The value arc's `(from, to)` angles when it is longer than the source's 0.001 test.
    pub value_arc: Option<(f32, f32)>,
    pub needle: ((f32, f32), (f32, f32)),
    pub needle_width: f32,
    /// The default marker's triangle.
    pub default_marker: Option<[(f32, f32); 3]>,
}

/// `None` when the knob is too small to draw (`size <= 6`).
pub fn knob_geometry(bounds: RectF, value01: f32, default01: f32) -> Option<KnobGeometry> {
    let size = bounds.w.min(bounds.h) - 2.0;
    if size <= 6.0 {
        return None;
    }
    let centre = (bounds.x + bounds.w * 0.5, bounds.y + bounds.h * 0.5 + 1.0); // (room for the marker above)
    let thickness = (size * 0.09).clamp(1.6, 3.0);
    let radius = size * 0.5 - thickness * 0.5 - 1.0;
    let pi = std::f32::consts::PI;
    let start = -pi * (145.0 / 180.0);
    let range = pi * (290.0 / 180.0);
    let value = clamp01(value01);
    let home = clamp01(default01);
    let from = start + range * home;
    let to = start + range * value;
    let value_arc = if (to - from).abs() > 0.001 { Some((from.min(to), from.max(to))) } else { None };
    let tip = radius + thickness * 0.5;
    let needle = (centre, (centre.0 + to.sin() * tip, centre.1 - to.cos() * tip));
    let default_marker = (home > 0.001).then(|| {
        let r = radius + thickness * 0.5 + 1.0; // (its tip just off the ring, pointing at the centre)
        let a = from;
        let tip = (centre.0 + a.sin() * r, centre.1 - a.cos() * r);
        let base = (centre.0 + a.sin() * (r + 3.5), centre.1 - a.cos() * (r + 3.5));
        let side = (a.cos() * 3.5, a.sin() * 3.5);
        [(base.0 - side.0, base.1 - side.1), (base.0 + side.0, base.1 + side.1), tip]
    });
    Some(KnobGeometry {
        centre,
        radius,
        thickness,
        start,
        range,
        value_arc,
        needle,
        needle_width: 1.5,
        default_marker,
    })
}

/// The Session mixer's knob: an open ring open at the bottom (from -135° to +135°) and a needle from
/// the centre to the rim (no value arc).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MixerKnobGeometry {
    pub centre: (f32, f32),
    pub radius: f32,
    pub from: f32,
    pub to: f32,
    pub angle: f32,
    pub needle_tip: (f32, f32),
    pub thickness: f32,
}

pub fn mixer_knob_geometry(area: RectF, value01: f32) -> MixerKnobGeometry {
    let centre = (area.x + area.w * 0.5, area.y + area.h * 0.5);
    let radius = area.w * 0.5 - 1.5;
    let from = -std::f32::consts::PI * 0.75;
    let to = std::f32::consts::PI * 0.75;
    let angle = from + clamp01(value01) * (to - from);
    MixerKnobGeometry {
        centre,
        radius,
        from,
        to,
        angle,
        needle_tip: point_on_circumference(centre, radius + 1.0, angle),
        thickness: 3.0,
    }
}

/// A small down marker (`width` px across its top, odd) as rows of whole pixels from `top`: no path to
/// build and crisp.
pub fn down_mark_rows(centre_x: f32, top: f32, width: i32) -> Vec<RectF> {
    let left = (centre_x - width as f32 * 0.5).round();
    let mut rows = Vec::new();
    let mut row = 0;
    while width - 2 * row > 0 {
        rows.push(RectF::new(left + row as f32, top.round() + row as f32, (width - 2 * row) as f32, 1.0));
        row += 1;
    }
    rows
}

/// The power disc's `(rim, fill)`: 13 px with a 1 px rim, filled while on or dark while off.
pub fn power_colours(on: bool) -> (u32, u32) {
    (WELL_RIM, if on { ON } else { WELL })
}

/// A round well's `(rim, fill, glyph)`: lit = on, disabled = grey; the glyph colour for its icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WellColours {
    pub rim: u32,
    pub fill: u32,
    pub glyph: u32,
}

pub fn well_colours(lit: bool, enabled: bool) -> WellColours {
    WellColours {
        rim: WELL_RIM,
        fill: if !enabled { WELL_DISABLED } else if lit { ON } else { WELL },
        glyph: if !enabled { SURFACE } else if lit { INK } else { TEXT },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f32, b: f32, tol: f32) -> bool {
        (a - b).abs() <= tol
    }

    #[test]
    fn knob_ring_and_value_arc() {
        let g = knob_geometry(RectF::new(0.0, 0.0, 25.0, 25.0), 0.5, 0.0).unwrap();
        // 25 px: size 23, thickness 2.07, radius 9.465, centre (12.5, 13.5)
        assert!(near(g.thickness, 23.0 * 0.09, 1e-5));
        assert!(near(g.radius, 23.0 * 0.5 - g.thickness * 0.5 - 1.0, 1e-5));
        assert_eq!(g.centre, (12.5, 13.5));
        assert!(near(g.start, -std::f32::consts::PI * 145.0 / 180.0, 1e-5));
        assert!(near(g.range, std::f32::consts::PI * 290.0 / 180.0, 1e-5));
        // default at the start: the value arc runs from the start to the middle, no marker
        let (from, to) = g.value_arc.unwrap();
        assert!(near(from, g.start, 1e-5));
        assert!(near(to, g.start + g.range * 0.5, 1e-5));
        assert!(g.default_marker.is_none());
        // the needle at the middle points straight up
        let (_, (nx, ny)) = g.needle;
        assert!(near(nx, 12.5, 1e-4));
        assert!(near(ny, 13.5 - (g.radius + g.thickness * 0.5), 1e-4));

        // a default away from the start draws the marker, and the arc grows from it
        let g = knob_geometry(RectF::new(0.0, 0.0, 25.0, 25.0), 0.75, 0.5).unwrap();
        let (from, to) = g.value_arc.unwrap();
        assert!(near(from, g.start + g.range * 0.5, 1e-5));
        assert!(near(to, g.start + g.range * 0.75, 1e-5));
        assert!(g.default_marker.is_some());

        // values are clamped; equal value and default: no arc
        let a = knob_geometry(RectF::new(0.0, 0.0, 40.0, 40.0), 2.0, -1.0).unwrap();
        let b = knob_geometry(RectF::new(0.0, 0.0, 40.0, 40.0), 1.0, 0.0).unwrap();
        assert_eq!(a, b);
        assert!(knob_geometry(RectF::new(0.0, 0.0, 40.0, 40.0), 0.5, 0.5).unwrap().value_arc.is_none());

        // too small: nothing
        assert!(knob_geometry(RectF::new(0.0, 0.0, 8.0, 8.0), 0.5, 0.0).is_none());
        assert!(knob_geometry(RectF::new(0.0, 0.0, 30.0, 7.0), 0.5, 0.0).is_none());
    }

    #[test]
    fn mixer_knob_geometry_data() {
        let g = mixer_knob_geometry(RectF::new(0.0, 0.0, 27.0, 27.0), 0.5);
        assert_eq!(g.centre, (13.5, 13.5));
        assert!(near(g.radius, 12.0, 1e-6));
        assert!(near(g.from, -std::f32::consts::PI * 0.75, 1e-6));
        assert!(near(g.to, std::f32::consts::PI * 0.75, 1e-6));
        assert!(near(g.angle, 0.0, 1e-6)); // the middle: straight up
        assert!(near(g.needle_tip.0, 13.5, 1e-5));
        assert!(near(g.needle_tip.1, 13.5 - 13.0, 1e-5));
        // clamped
        assert_eq!(mixer_knob_geometry(RectF::new(0.0, 0.0, 27.0, 27.0), 2.0), mixer_knob_geometry(RectF::new(0.0, 0.0, 27.0, 27.0), 1.0));
    }

    #[test]
    fn down_mark_rows_data() {
        let rows = down_mark_rows(10.0, 5.0, 5);
        assert_eq!(
            rows,
            vec![RectF::new(8.0, 5.0, 5.0, 1.0), RectF::new(9.0, 6.0, 3.0, 1.0), RectF::new(10.0, 7.0, 1.0, 1.0)]
        );
        assert!(down_mark_rows(0.0, 0.0, 0).is_empty());
        assert_eq!(down_mark_rows(1.6, 2.4, 1), vec![RectF::new(1.0, 2.0, 1.0, 1.0)]);
    }

    #[test]
    fn colours_data() {
        assert_eq!(power_colours(true), (WELL_RIM, ON));
        assert_eq!(power_colours(false), (WELL_RIM, WELL));
        assert_eq!(well_colours(true, true), WellColours { rim: WELL_RIM, fill: ON, glyph: INK });
        assert_eq!(well_colours(false, true), WellColours { rim: WELL_RIM, fill: WELL, glyph: TEXT });
        assert_eq!(well_colours(true, false), WellColours { rim: WELL_RIM, fill: WELL_DISABLED, glyph: SURFACE });
        assert_eq!((KNOB_RING, KNOB_VALUE, NEEDLE), (0xff111111, 0xff03c3d5, 0xff181818));
        assert_eq!((PAD_NAME, WELL_DISABLED), (0xffb5b5b5, 0xff757575));
    }
}
